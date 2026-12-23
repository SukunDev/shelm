use std::path::Path;
use std::sync::Arc;

use anyhow::{Result, bail};
use russh::client::{AuthResult, KeyboardInteractiveAuthResponse as KbdResponse};
use russh::keys::{self, PrivateKey, PrivateKeyWithHashAlg};
use russh::{MethodKind, MethodSet};
use shelm_core::auth::{self, AuthMethod, DEFAULT_ORDER};
use shelm_core::{HostTarget, KeyRef};
use tracing::{debug, info};

use crate::Handle;
use crate::prompt::{Prompt, Prompter};

/// Muat key file; minta passphrase bila terenkripsi (maks 3 percobaan).
async fn load_file_key(path: &Path, prompter: &Prompter) -> Result<Option<PrivateKey>> {
    match keys::load_secret_key(path, None) {
        Ok(k) => Ok(Some(k)),
        Err(keys::Error::KeyIsEncrypted) => {
            let vault_key = Some(format!("keyfile:{}/passphrase", path.display()));
            for attempt in 0..3 {
                let prompt = Prompt::Passphrase {
                    path: path.display().to_string(),
                    retry: attempt > 0,
                    vault_key: vault_key.clone(),
                };
                let Some(pass) = prompter.secret(prompt).await? else {
                    return Ok(None);
                };
                match keys::load_secret_key(path, Some(&pass)) {
                    Ok(k) => return Ok(Some(k)),
                    Err(e) => debug!(error = %e, "passphrase salah"),
                }
            }
            Ok(None)
        }
        Err(e) => {
            debug!(error = %e, path = %path.display(), "gagal membaca key file");
            Ok(None)
        }
    }
}

/// Ambil private key dari keychain (vault) lewat UI.
async fn load_vault_key(id: &str, prompter: &Prompter) -> Result<Option<PrivateKey>> {
    let prompt = Prompt::VaultKey {
        name: id.to_string(),
        vault_key: KeyRef::vault_entry(id),
    };
    match prompter.secret(prompt).await? {
        Some(pem) => Ok(Some(crate::keys::parse_private(&pem)?)),
        None => {
            bail!("key \"{id}\" unavailable: unlock the vault or check the keychain")
        }
    }
}

/// Metode yang masih diizinkan server; `None` = belum diketahui (anggap boleh).
struct Allowed(Option<MethodSet>);

impl Allowed {
    fn can(&self, m: MethodKind) -> bool {
        self.0.as_ref().is_none_or(|set| set.contains(&m))
    }

    /// Daftar untuk pesan error, mis. `publickey, keyboard-interactive`.
    fn describe(&self) -> Option<String> {
        let set = self.0.as_ref()?;
        let names: Vec<&str> = set
            .iter()
            .filter(|m| **m != MethodKind::None)
            .map(<&'static str>::from)
            .collect();
        (!names.is_empty()).then(|| names.join(", "))
    }
}

/// Pertanyaan keyboard-interactive yang berupa password (bukan kode 2FA):
/// tidak ditampilkan saat diketik, menyebut "password", dan tidak menyebut
/// kode / OTP / token. Hanya jawaban seperti ini yang boleh disimpan di vault.
fn is_password_prompt(text: &str, echo: bool) -> bool {
    let t = text.to_lowercase();
    !echo
        && (t.contains("password") || t.contains("passphrase"))
        && ![
            "code",
            "otp",
            "token",
            "verification",
            "one-time",
            "2fa",
            "pin",
        ]
        .iter()
        .any(|w| t.contains(w))
}

/// Batas pertanyaan beruntun dalam satu sesi keyboard-interactive.
const MAX_KBD_REQUESTS: usize = 10;

/// Error akhir bila semua metode gagal, dengan daftar metode server dan
/// urutan login bila diatur. `none_usable` = tidak ada metode di urutan yang
/// bisa dicoba sama sekali.
fn all_failed(target: &HostTarget, allowed: &Allowed, none_usable: bool) -> anyhow::Error {
    let (user, host) = (&target.user, &target.host);
    let order = target.auth_order();
    let custom = order != DEFAULT_ORDER;
    let head = match (none_usable, custom) {
        (true, true) => format!("no method in the login order can be used for {user}@{host}"),
        (true, false) => format!("no login method can be used for {user}@{host}"),
        (false, _) => format!("all authentication methods failed for {user}@{host}"),
    };
    let mut notes = Vec::new();
    if let Some(m) = allowed.describe() {
        notes.push(format!("server allows: {m}"));
    }
    // Key ada di urutan dan diizinkan server, tetapi host tidak punya key.
    if order.contains(&AuthMethod::PublicKey)
        && target.key.is_none()
        && allowed.0.is_some()
        && allowed.can(MethodKind::PublicKey)
    {
        notes.push("no key set".to_string());
    }
    if custom {
        notes.push(format!("login order: {}", auth::display(order)));
    }
    if notes.is_empty() {
        anyhow::anyhow!(head)
    } else {
        anyhow::anyhow!("{head} ({})", notes.join("; "))
    }
}

/// Hasil satu putaran keyboard-interactive.
enum KbdRound {
    Success,
    /// Ditolak; `partial` = metode ini diterima tapi server minta langkah lain.
    Failed {
        partial: bool,
    },
}

/// Satu sesi keyboard-interactive: jawab setiap pertanyaan server lewat UI
/// sampai berhasil atau ditolak.
async fn kbd_round(
    handle: &mut Handle,
    target: &HostTarget,
    prompter: &Prompter,
    retry: bool,
    allowed: &mut Allowed,
) -> Result<KbdRound> {
    let user = target.user.as_str();
    let mut resp = handle
        .authenticate_keyboard_interactive_start(user, None)
        .await?;
    // Server yang terus bertanya tanpa henti dihentikan.
    for _ in 0..MAX_KBD_REQUESTS {
        match resp {
            KbdResponse::Success => return Ok(KbdRound::Success),
            KbdResponse::Failure {
                remaining_methods,
                partial_success,
            } => {
                allowed.0 = Some(remaining_methods);
                return Ok(KbdRound::Failed {
                    partial: partial_success,
                });
            }
            KbdResponse::InfoRequest {
                name,
                instructions,
                prompts,
            } => {
                let mut answers = Vec::with_capacity(prompts.len());
                for q in prompts {
                    let vault_key = is_password_prompt(&q.prompt, q.echo)
                        .then(|| target.password_key())
                        .flatten();
                    let prompt = Prompt::KbdInteractive {
                        user: user.into(),
                        host: target.host.clone(),
                        name: name.clone(),
                        instructions: instructions.clone(),
                        text: q.prompt,
                        echo: q.echo,
                        retry,
                        vault_key,
                    };
                    let Some(answer) = prompter.secret(prompt).await? else {
                        bail!("login canceled");
                    };
                    answers.push(answer);
                }
                resp = handle
                    .authenticate_keyboard_interactive_respond(answers)
                    .await?;
            }
        }
    }
    bail!("login stopped after {MAX_KBD_REQUESTS} rounds of server questions")
}

/// Hasil satu metode login.
enum Step {
    Success,
    /// Ditolak, atau diterima sebagian (server minta langkah lain);
    /// `allowed` sudah diperbarui. Lanjut ke metode berikutnya.
    Next,
    /// Berhenti tanpa mencoba metode lain.
    Stop,
}

/// Autentikasi mengikuti urutan `target.auth_order()` (M41). Bawaan:
/// private key (file atau keychain) → password → keyboard-interactive (M26).
/// Hanya metode yang ada di urutan dan masih diizinkan server yang dicoba,
/// masing-masing sekali. ssh-agent sistem sengaja tidak dipakai agar shelm
/// terisolasi dari SSH lokal.
///
/// Keyboard-interactive dipakai bila server tidak menerima password (mis.
/// `PasswordAuthentication no` dengan PAM), atau sebagai langkah kedua setelah
/// key / password diterima sebagian (2FA: `AuthenticationMethods`).
pub async fn authenticate(
    handle: &mut Handle,
    target: &HostTarget,
    prompter: &Prompter,
) -> Result<()> {
    let user = target.user.as_str();
    let order = target.auth_order();
    let rsa_hash = handle.best_supported_rsa_hash().await?.flatten();
    let mut allowed = Allowed(None);
    let mut tried: Vec<AuthMethod> = Vec::new();

    // Key di urutan pertama: langsung dicoba. Selain itu tanyakan metode yang
    // diizinkan server lebih dulu (`none`).
    let first_key = if order.first() == Some(&AuthMethod::PublicKey) && target.key.is_some() {
        tried.push(AuthMethod::PublicKey);
        load_key(target, prompter).await?
    } else {
        None
    };
    let first = match first_key {
        Some(key) => {
            handle
                .authenticate_publickey(user, PrivateKeyWithHashAlg::new(Arc::new(key), rsa_hash))
                .await?
        }
        None => handle.authenticate_none(user).await?,
    };
    match first {
        AuthResult::Success => {
            info!("auth berhasil tanpa password");
            return Ok(());
        }
        AuthResult::Failure {
            remaining_methods,
            partial_success,
        } => {
            // `partial_success` = key diterima, server minta langkah kedua;
            // langkah itu ditentukan oleh `remaining_methods`.
            debug!(?remaining_methods, partial_success, "metode yang tersisa");
            allowed.0 = Some(remaining_methods);
        }
    }

    loop {
        let next = order.iter().copied().find(|m| {
            !tried.contains(m)
                && allowed.can(kind(*m))
                && (*m != AuthMethod::PublicKey || target.key.is_some())
        });
        let Some(method) = next else {
            return Err(all_failed(target, &allowed, tried.is_empty()));
        };
        tried.push(method);
        let step = match method {
            AuthMethod::PublicKey => {
                let Some(key) = load_key(target, prompter).await? else {
                    continue;
                };
                match handle
                    .authenticate_publickey(
                        user,
                        PrivateKeyWithHashAlg::new(Arc::new(key), rsa_hash),
                    )
                    .await?
                {
                    AuthResult::Success => Step::Success,
                    AuthResult::Failure {
                        remaining_methods, ..
                    } => {
                        allowed.0 = Some(remaining_methods);
                        Step::Next
                    }
                }
            }
            AuthMethod::Password => password_step(handle, target, prompter, &mut allowed).await?,
            AuthMethod::KeyboardInteractive => {
                kbd_step(handle, target, prompter, &mut allowed).await?
            }
        };
        match step {
            Step::Success => {
                info!(method = method.name(), "auth berhasil");
                return Ok(());
            }
            Step::Next => {}
            Step::Stop => return Err(all_failed(target, &allowed, false)),
        }
    }
}

fn kind(m: AuthMethod) -> MethodKind {
    match m {
        AuthMethod::PublicKey => MethodKind::PublicKey,
        AuthMethod::Password => MethodKind::Password,
        AuthMethod::KeyboardInteractive => MethodKind::KeyboardInteractive,
    }
}

/// Private key host (file atau keychain); `None` bila batal / gagal dibaca.
async fn load_key(target: &HostTarget, prompter: &Prompter) -> Result<Option<PrivateKey>> {
    match &target.key {
        Some(KeyRef::File(path)) => load_file_key(path, prompter).await,
        Some(KeyRef::Vault(id)) => load_vault_key(id, prompter).await,
        None => Ok(None),
    }
}

/// Password, maksimal 3 percobaan. Ditolak 3 kali = berhenti: jangan tanya
/// lagi lewat keyboard-interactive (biasanya PAM menanyakan password yang sama).
async fn password_step(
    handle: &mut Handle,
    target: &HostTarget,
    prompter: &Prompter,
    allowed: &mut Allowed,
) -> Result<Step> {
    let user = target.user.as_str();
    for attempt in 0..3 {
        let prompt = Prompt::Password {
            user: user.into(),
            host: target.host.clone(),
            retry: attempt > 0,
            vault_key: target.password_key(),
        };
        let Some(pass) = prompter.secret(prompt).await? else {
            bail!("login canceled");
        };
        match handle.authenticate_password(user, pass).await? {
            AuthResult::Success => return Ok(Step::Success),
            AuthResult::Failure {
                remaining_methods,
                partial_success,
            } => {
                allowed.0 = Some(remaining_methods);
                if partial_success {
                    return Ok(Step::Next);
                }
            }
        }
    }
    Ok(Step::Stop)
}

/// Keyboard-interactive, maksimal 3 putaran.
async fn kbd_step(
    handle: &mut Handle,
    target: &HostTarget,
    prompter: &Prompter,
    allowed: &mut Allowed,
) -> Result<Step> {
    // `retry` hanya setelah benar-benar ditolak, bukan setelah langkah
    // yang diterima sebagian (mis. password benar, lanjut kode 2FA).
    let mut retry = false;
    for round in 0..3 {
        match kbd_round(handle, target, prompter, retry, allowed).await? {
            KbdRound::Success => return Ok(Step::Success),
            KbdRound::Failed { partial: true } if allowed.can(MethodKind::KeyboardInteractive) => {
                // Langkah berikutnya juga keyboard-interactive (mis. kode 2FA).
                debug!("keyboard-interactive diterima sebagian");
                retry = false;
            }
            KbdRound::Failed { partial: true } => return Ok(Step::Next),
            KbdRound::Failed { partial: false } => {
                debug!(round, "keyboard-interactive ditolak");
                retry = true;
            }
        }
    }
    Ok(Step::Next)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn password_prompt_detection() {
        assert!(is_password_prompt("Password: ", false));
        assert!(is_password_prompt("tester@host's password:", false));
        assert!(
            !is_password_prompt("Password: ", true),
            "echo = bukan rahasia"
        );
        assert!(!is_password_prompt("Verification code: ", false));
        assert!(!is_password_prompt("One-time password (OTP): ", false));
        assert!(!is_password_prompt("Enter PIN for token: ", false));
        assert!(!is_password_prompt("Username: ", true));
    }

    #[test]
    fn allowed_methods() {
        let unknown = Allowed(None);
        assert!(unknown.can(MethodKind::Password));
        assert_eq!(unknown.describe(), None);
        let set = Allowed(Some(MethodSet::from(
            &[MethodKind::PublicKey, MethodKind::KeyboardInteractive][..],
        )));
        assert!(!set.can(MethodKind::Password));
        assert!(set.can(MethodKind::KeyboardInteractive));
        assert_eq!(
            set.describe().as_deref(),
            Some("publickey, keyboard-interactive")
        );
    }
}
