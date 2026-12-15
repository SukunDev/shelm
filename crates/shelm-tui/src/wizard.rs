//! Wizard "Host baru": membuat host langkah demi langkah dengan penjelasan
//! di setiap langkah. Edit host tetap memakai form lengkap.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use shelm_core::keys::VAULT_PREFIX;
use shelm_core::{Host, HostsFile, IdentitiesFile, KeysFile};

use crate::app::{App, Modal};
use crate::hostlist::Source;
use crate::textinput::LineInput;
use crate::vault_ui::VaultModal;

pub const STEPS: [&str; 5] = ["Server", "Login", "Organisasi", "Lanjutan", "Ringkasan"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Auth {
    Password,
    Keychain,
    NewKey,
    KeyFile,
    Identity,
}

pub const AUTHS: [(Auth, &str); 5] = [
    (Auth::Password, "Password / ikut grup"),
    (Auth::Keychain, "Key dari keychain"),
    (Auth::NewKey, "Buat key baru"),
    (Auth::KeyFile, "Key file di komputer ini"),
    (Auth::Identity, "Pakai identitas"),
];

impl Auth {
    pub fn explain(self) -> &'static str {
        match self {
            Auth::Password => {
                "Tanpa key khusus untuk host ini. Bila grup atau default punya key/identitas, itu yang dipakai; bila tidak, password ditanyakan saat connect (bisa dicentang \"simpan ke vault\" agar tidak ditanya lagi)."
            }
            Auth::Keychain => {
                "Pakai private key yang sudah ada di keychain shelm. Paling praktis: tidak perlu mengetik password dan tidak bergantung pada file di ~/.ssh."
            }
            Auth::NewKey => {
                "shelm membuat key ed25519 baru dan menyimpannya di keychain (vault). Setelah itu salin public key-nya ke ~/.ssh/authorized_keys di server (cukup sekali)."
            }
            Auth::KeyFile => {
                "Pakai private key dari file di komputer ini, mis. ~/.ssh/id_ed25519. File itu harus tetap ada setiap kali connect."
            }
            Auth::Identity => {
                "Pakai identitas (user + key) yang sudah dibuat lewat menu i. Cocok bila banyak server memakai akun yang sama: ubah sekali, berlaku untuk semua."
            }
        }
    }
}

/// Field yang bisa difokus di setiap langkah.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Field {
    Name,
    Address,
    Port,
    User,
    Method,
    KeyPick,
    NewKeyName,
    KeyPath,
    IdentityPick,
    Group,
    NewGroup,
    Tags,
    Jump,
    Startup,
}

pub struct HostWizard {
    pub step: usize,
    pub focus: usize,
    pub name: LineInput,
    pub address: LineInput,
    pub port: LineInput,
    pub user: LineInput,
    pub method: usize,
    pub key_sel: usize,
    pub new_key_name: LineInput,
    pub key_path: LineInput,
    pub identity_sel: usize,
    /// 0 = tanpa grup, 1..=n = grup, n+1 = grup baru.
    pub group_sel: usize,
    pub new_group: LineInput,
    pub tags: LineInput,
    /// 0 = langsung, 1..=n = host.
    pub jump_sel: usize,
    pub startup: LineInput,
    pub error: Option<String>,
    /// Key yang dibuat wizard ini (id keychain).
    pub generated: Option<String>,
}

/// Pilihan daftar yang dipakai wizard (diurutkan seperti di layar).
pub struct Choices {
    pub keys: Vec<(String, String)>,
    pub identities: Vec<(String, String)>,
    pub groups: Vec<(String, String)>,
    pub hosts: Vec<(String, String)>,
}

impl Choices {
    pub fn from(file: &HostsFile, ids: &IdentitiesFile, keys: &KeysFile) -> Self {
        let sorted = |mut v: Vec<(String, String)>| {
            v.sort_by_key(|(_, n)| n.to_lowercase());
            v
        };
        Self {
            keys: sorted(
                keys.keys
                    .iter()
                    .map(|(id, k)| (id.clone(), k.name.clone()))
                    .collect(),
            ),
            identities: sorted(
                ids.identities
                    .keys()
                    .map(|id| (id.clone(), ids.display(id).to_string()))
                    .collect(),
            ),
            groups: sorted(
                file.groups
                    .keys()
                    .map(|id| (id.clone(), file.group_name(id).to_string()))
                    .collect(),
            ),
            hosts: sorted(
                file.hosts
                    .iter()
                    .map(|(id, h)| (id.clone(), h.name.clone()))
                    .collect(),
            ),
        }
    }
}

impl Default for HostWizard {
    fn default() -> Self {
        Self {
            step: 0,
            focus: 0,
            name: LineInput::default(),
            address: LineInput::default(),
            port: LineInput::new("22"),
            user: LineInput::default(),
            method: 0,
            key_sel: 0,
            new_key_name: LineInput::default(),
            key_path: LineInput::new("~/.ssh/id_ed25519"),
            identity_sel: 0,
            group_sel: 0,
            new_group: LineInput::default(),
            tags: LineInput::default(),
            jump_sel: 0,
            startup: LineInput::default(),
            error: None,
            generated: None,
        }
    }
}

fn val(i: &LineInput) -> Option<String> {
    let v = i.text().trim();
    (!v.is_empty()).then(|| v.to_string())
}

impl HostWizard {
    pub fn auth(&self) -> Auth {
        AUTHS[self.method].0
    }

    /// Field yang tampil di langkah aktif, berurutan.
    pub fn fields(&self, c: &Choices) -> Vec<Field> {
        match self.step {
            0 => vec![Field::Name, Field::Address, Field::Port],
            1 => {
                let mut f = Vec::new();
                if self.auth() != Auth::Identity {
                    f.push(Field::User);
                }
                f.push(Field::Method);
                match self.auth() {
                    Auth::Keychain if !c.keys.is_empty() => f.push(Field::KeyPick),
                    Auth::NewKey if self.generated.is_none() => f.push(Field::NewKeyName),
                    Auth::KeyFile => f.push(Field::KeyPath),
                    Auth::Identity if !c.identities.is_empty() => f.push(Field::IdentityPick),
                    _ => {}
                }
                f
            }
            2 => {
                let mut f = vec![Field::Group];
                if self.group_sel == c.groups.len() + 1 {
                    f.push(Field::NewGroup);
                }
                f.push(Field::Tags);
                f
            }
            3 => vec![Field::Jump, Field::Startup],
            _ => Vec::new(),
        }
    }

    pub fn focused(&self, c: &Choices) -> Option<Field> {
        self.fields(c).get(self.focus).copied()
    }

    fn input_mut(&mut self, f: Field) -> Option<&mut LineInput> {
        Some(match f {
            Field::Name => &mut self.name,
            Field::Address => &mut self.address,
            Field::Port => &mut self.port,
            Field::User => &mut self.user,
            Field::NewKeyName => &mut self.new_key_name,
            Field::KeyPath => &mut self.key_path,
            Field::NewGroup => &mut self.new_group,
            Field::Tags => &mut self.tags,
            Field::Startup => &mut self.startup,
            _ => return None,
        })
    }

    /// Validasi satu langkah.
    pub fn validate_step(&self, step: usize, c: &Choices) -> Result<(), String> {
        match step {
            0 => {
                let addr =
                    val(&self.address).ok_or("Alamat server wajib diisi (IP atau domain)")?;
                if addr.contains(char::is_whitespace) {
                    return Err("Alamat tidak boleh mengandung spasi".into());
                }
                match self.port.text().trim().parse::<u16>() {
                    Ok(p) if p > 0 => Ok(()),
                    _ => Err("Port harus angka 1–65535 (biasanya 22)".into()),
                }
            }
            1 => match self.auth() {
                Auth::Keychain if c.keys.is_empty() => {
                    Err("Keychain masih kosong. Pilih \"Buat key baru\" atau metode lain".into())
                }
                Auth::NewKey if self.generated.is_none() && val(&self.new_key_name).is_none() => {
                    Err("Beri nama untuk key baru".into())
                }
                Auth::KeyFile if val(&self.key_path).is_none() => Err("Isi path file key".into()),
                Auth::Identity if c.identities.is_empty() => Err(
                    "Belum ada identitas. Buat dulu lewat menu i, atau pilih metode lain".into(),
                ),
                _ => Ok(()),
            },
            2 if self.group_sel == c.groups.len() + 1 && val(&self.new_group).is_none() => {
                Err("Isi nama grup baru, atau pilih grup lain".into())
            }
            _ => Ok(()),
        }
    }

    /// Bangun Host. Grup baru dibuat di `file`. `NewKey` harus sudah dibuat.
    pub fn build(&self, file: &mut HostsFile, c: &Choices) -> Result<Host, String> {
        for s in 0..4 {
            self.validate_step(s, c)?;
        }
        let address = val(&self.address).unwrap_or_default();
        let port: u16 = self.port.text().trim().parse().unwrap_or(22);
        let (key, identity) = match self.auth() {
            Auth::Password => (None, None),
            Auth::Keychain => (
                c.keys
                    .get(self.key_sel)
                    .map(|(id, _)| format!("{VAULT_PREFIX}{id}")),
                None,
            ),
            Auth::NewKey => match &self.generated {
                Some(id) => (Some(format!("{VAULT_PREFIX}{id}")), None),
                None => return Err("Key baru belum dibuat".into()),
            },
            Auth::KeyFile => (val(&self.key_path), None),
            Auth::Identity => (
                None,
                c.identities
                    .get(self.identity_sel)
                    .map(|(id, _)| id.clone()),
            ),
        };
        let group = match self.group_sel {
            0 => None,
            n if n <= c.groups.len() => Some(c.groups[n - 1].0.clone()),
            _ => val(&self.new_group).and_then(|g| file.ensure_group(&g)),
        };
        let jump = (self.jump_sel > 0)
            .then(|| c.hosts.get(self.jump_sel - 1).map(|(id, _)| id.clone()))
            .flatten();
        Ok(Host {
            name: val(&self.name).unwrap_or_else(|| address.clone()),
            address,
            port: (port != 22).then_some(port),
            user: val(&self.user),
            key,
            identity,
            group,
            tags: self
                .tags
                .text()
                .split(',')
                .map(|t| t.trim().to_string())
                .filter(|t| !t.is_empty())
                .collect(),
            jump,
            startup: val(&self.startup),
        })
    }
}

impl App {
    pub(crate) fn open_wizard(&mut self) {
        self.wizard = Some(HostWizard::default());
    }

    pub(crate) fn wizard_choices(&self) -> Choices {
        Choices::from(&self.file, &self.ids, &self.keys)
    }

    pub(crate) fn wizard_paste(&mut self, text: &str) {
        let c = self.wizard_choices();
        let Some(w) = &mut self.wizard else { return };
        if let Some(f) = w.focused(&c)
            && let Some(inp) = w.input_mut(f)
        {
            for ch in text.lines().next().unwrap_or("").chars() {
                inp.handle_key(&KeyEvent::from(KeyCode::Char(ch)));
            }
        }
    }

    pub(crate) fn wizard_key(&mut self, k: KeyEvent) {
        let c = self.wizard_choices();
        let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
        let Some(w) = &mut self.wizard else { return };
        let fields = w.fields(&c);
        let focused = fields.get(w.focus).copied();
        let last = STEPS.len() - 1;

        // Langkah ringkasan.
        if w.step == last {
            match k.code {
                KeyCode::Esc | KeyCode::Left => {
                    w.step -= 1;
                    w.focus = 0;
                }
                KeyCode::Enter => self.wizard_save(false),
                KeyCode::Char('c') => self.wizard_save(true),
                KeyCode::Char('p') => self.wizard_copy_public(),
                KeyCode::Char(d @ '1'..='4') => {
                    w.step = d as usize - '1' as usize;
                    w.focus = 0;
                }
                _ => {}
            }
            return;
        }

        match k.code {
            KeyCode::Char('s') if ctrl => self.wizard_save(false),
            KeyCode::Esc => {
                if w.step == 0 {
                    self.wizard = None;
                } else {
                    w.step -= 1;
                    w.focus = 0;
                    w.error = None;
                }
            }
            KeyCode::Enter => self.wizard_next(),
            KeyCode::Tab => w.focus = (w.focus + 1) % fields.len().max(1),
            KeyCode::BackTab => w.focus = (w.focus + fields.len().max(1) - 1) % fields.len().max(1),
            KeyCode::Up | KeyCode::Down => {
                let down = k.code == KeyCode::Down;
                let step = |v: usize, n: usize| {
                    if down {
                        (v + 1).min(n.saturating_sub(1))
                    } else {
                        v.saturating_sub(1)
                    }
                };
                match focused {
                    Some(Field::Method) => {
                        w.method = step(w.method, AUTHS.len());
                        w.error = None;
                    }
                    Some(Field::KeyPick) => w.key_sel = step(w.key_sel, c.keys.len()),
                    Some(Field::IdentityPick) => {
                        w.identity_sel = step(w.identity_sel, c.identities.len())
                    }
                    Some(Field::Group) => w.group_sel = step(w.group_sel, c.groups.len() + 2),
                    Some(Field::Jump) => w.jump_sel = step(w.jump_sel, c.hosts.len() + 1),
                    _ => {
                        // Di field teks, panah = pindah field.
                        let n = fields.len().max(1);
                        w.focus = if down {
                            (w.focus + 1).min(n - 1)
                        } else {
                            w.focus.saturating_sub(1)
                        };
                    }
                }
            }
            _ => {
                if let Some(f) = focused
                    && let Some(inp) = w.input_mut(f)
                {
                    inp.handle_key(&k);
                    w.error = None;
                }
            }
        }
        // Daftar field bisa berubah (mis. metode login); jaga fokus tetap valid.
        if let Some(w) = &mut self.wizard {
            let n = w.fields(&c).len().max(1);
            w.focus = w.focus.min(n - 1);
        }
    }

    fn wizard_next(&mut self) {
        let c = self.wizard_choices();
        let Some(w) = &mut self.wizard else { return };
        if let Err(e) = w.validate_step(w.step, &c) {
            w.error = Some(e);
            return;
        }
        // Langkah Login + "Buat key baru": buat key sekarang (butuh vault).
        if w.step == 1 && w.auth() == Auth::NewKey && w.generated.is_none() {
            let name = val(&w.new_key_name).unwrap_or_default();
            if !self.vault.is_unlocked() {
                let create = !self.vault.exists();
                self.modal = Some(Modal::Vault(VaultModal::new(create, Vec::new())));
                self.flash(
                    "Key disimpan di vault: buka/buat vault dulu, lalu tekan Enter lagi",
                    false,
                );
                return;
            }
            match shelm_ssh::keys::generate_ed25519(&name) {
                Ok(mat) => match self.store_key(mat, Some(())) {
                    Some(id) => {
                        self.flash("Key baru dibuat. Salin public key (p di ringkasan) ke ~/.ssh/authorized_keys server", false);
                        if let Some(w) = &mut self.wizard {
                            w.generated = Some(id);
                        }
                    }
                    None => return,
                },
                Err(e) => {
                    if let Some(w) = &mut self.wizard {
                        w.error = Some(format!("{e:#}"));
                    }
                    return;
                }
            }
        }
        if let Some(w) = &mut self.wizard {
            w.step += 1;
            w.focus = 0;
            w.error = None;
        }
    }

    fn wizard_copy_public(&mut self) {
        let id = self.wizard.as_ref().and_then(|w| w.generated.clone());
        let Some(public) = id.and_then(|id| self.keys.keys.get(&id).map(|k| k.public.clone()))
        else {
            return;
        };
        self.clipboard_out.push(crate::copy::osc52(&public));
        self.flash(
            "Public key disalin. Tempel ke ~/.ssh/authorized_keys di server",
            false,
        );
    }

    fn wizard_save(&mut self, connect: bool) {
        let c = self.wizard_choices();
        let Some(w) = &mut self.wizard else { return };
        if w.auth() == Auth::NewKey && w.generated.is_none() {
            w.step = 1;
            w.error = Some("Tekan Enter di langkah Login untuk membuat key baru dulu".into());
            return;
        }
        let mut file = self.file.clone();
        let host = match w.build(&mut file, &c) {
            Ok(h) => h,
            Err(e) => {
                // Kembali ke langkah pertama yang bermasalah.
                w.step = (0..4)
                    .find(|&s| w.validate_step(s, &c).is_err())
                    .unwrap_or(w.step);
                w.focus = 0;
                w.error = Some(e);
                return;
            }
        };
        let id = file.new_host_id(&host.name);
        let name = host.name.clone();
        file.hosts.insert(id.clone(), host);
        if let Err(e) = file.save(&self.paths.hosts_file()) {
            w.error = Some(format!("Gagal menyimpan: {e:#}"));
            return;
        }
        self.wizard = None;
        self.file = file;
        self.search.clear();
        self.list.set_query("");
        self.reload_entries(Some(Source::Shelm(id)));
        self.flash(format!("Host \"{name}\" tersimpan"), false);
        if connect {
            self.connect_selected_pub();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn choices() -> Choices {
        let file: HostsFile = toml::from_str(
            "[groups.prod]\nname = \"Production\"\n[hosts.bastion]\nname = \"Bastion\"\naddress = \"b\"\n",
        )
        .unwrap();
        let ids: IdentitiesFile =
            toml::from_str("[identities.deploy]\nname = \"Deploy\"\nuser = \"deploy\"\n").unwrap();
        let mut keys = KeysFile::default();
        keys.keys.insert(
            "laptop".into(),
            shelm_core::KeyMeta {
                name: "Laptop".into(),
                ..Default::default()
            },
        );
        Choices::from(&file, &ids, &keys)
    }

    #[test]
    fn step_validation() {
        let c = choices();
        let mut w = HostWizard::default();
        assert!(w.validate_step(0, &c).unwrap_err().contains("Alamat"));
        w.address = LineInput::new("203.0.113.10");
        w.port = LineInput::new("abc");
        assert!(w.validate_step(0, &c).unwrap_err().contains("Port"));
        w.port = LineInput::new("22");
        assert!(w.validate_step(0, &c).is_ok());
        assert!(w.validate_step(1, &c).is_ok()); // user kosong = ikut grup/default
        w.method = 4;
        assert!(w.validate_step(1, &c).is_ok());
        w.method = 2; // key baru tanpa nama
        w.user = LineInput::new("root");
        assert!(w.validate_step(1, &c).unwrap_err().contains("nama"));
        w.group_sel = c.groups.len() + 1; // grup baru tanpa nama
        assert!(w.validate_step(2, &c).is_err());
    }

    #[test]
    fn fields_follow_choices() {
        let c = choices();
        let mut w = HostWizard {
            step: 1,
            ..Default::default()
        };
        assert_eq!(w.fields(&c), [Field::User, Field::Method]);
        w.method = 1;
        assert_eq!(w.fields(&c), [Field::User, Field::Method, Field::KeyPick]);
        w.method = 4;
        assert_eq!(w.fields(&c), [Field::Method, Field::IdentityPick]);
        w.step = 2;
        w.group_sel = c.groups.len() + 1;
        assert_eq!(w.fields(&c), [Field::Group, Field::NewGroup, Field::Tags]);
    }

    #[test]
    fn build_host() {
        let c = choices();
        let mut file = HostsFile::default();
        let mut w = HostWizard {
            address: LineInput::new("10.0.0.5"),
            port: LineInput::new("2222"),
            user: LineInput::new("root"),
            method: 1,
            group_sel: c.groups.len() + 1,
            new_group: LineInput::new("Staging"),
            tags: LineInput::new("web, api"),
            jump_sel: 1,
            startup: LineInput::new("cd /srv"),
            ..Default::default()
        };
        let h = w.build(&mut file, &c).unwrap();
        assert_eq!(
            (h.name.as_str(), h.port, h.user.as_deref()),
            ("10.0.0.5", Some(2222), Some("root"))
        );
        assert_eq!(h.key.as_deref(), Some("vault:laptop"));
        assert_eq!(h.group.as_deref(), Some("staging"));
        assert_eq!(h.jump.as_deref(), Some("bastion"));
        assert_eq!(h.tags, ["web", "api"]);
        w.method = 0;
        w.port = LineInput::new("22");
        w.group_sel = 1;
        let h = w.build(&mut file, &c).unwrap();
        assert_eq!(
            (h.key, h.port, h.group.as_deref()),
            (None, None, Some("prod"))
        );
        w.method = 2; // key baru belum dibuat
        w.new_key_name = LineInput::new("x");
        assert!(w.build(&mut file, &c).is_err());
    }
}
