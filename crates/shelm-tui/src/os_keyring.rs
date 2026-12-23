//! Kunci vault di keyring OS lewat Secret Service (GNOME Keyring, KWallet),
//! M43. Opt-in lewat `vault_keyring = true` di `settings.toml`.
//!
//! Yang disimpan adalah **kunci vault hasil Argon2id (32 byte)**, bukan master
//! password. Format `vault.shelm` tidak berubah: kunci dari keyring hanya
//! menggantikan langkah "ketik master password". Item keyring dikenali dari
//! atribut `application = shelm`, `type = vault-key`, dan `vault = <path>`,
//! sehingga beberapa instalasi shelm (HOME berbeda) tidak saling menimpa.
//!
//! Semua panggilan D-Bus diberi batas waktu agar UI tidak pernah menggantung
//! (mis. tanpa sesi D-Bus di server SSH). Sesi Secret Service dienkripsi
//! (Diffie-Hellman), jadi kunci tidak lewat bus dalam bentuk polos.

use std::collections::HashMap;
use std::path::Path;
use std::time::Duration;

use secret_service::{EncryptionType, Error, SecretService};
use shelm_core::vault::VaultKey;
use zeroize::Zeroizing;

/// Batas waktu mengambil / menghapus (tanpa dialog dari keyring).
const QUICK: Duration = Duration::from_secs(5);
/// Batas waktu menyimpan: keyring yang terkunci bisa menampilkan dialog
/// unlock di desktop dan menunggu user.
const STORE: Duration = Duration::from_secs(60);
const LABEL: &str = "shelm vault key";

fn attrs(vault: &str) -> HashMap<&str, &str> {
    HashMap::from([
        ("application", "shelm"),
        ("type", "vault-key"),
        ("vault", vault),
    ])
}

/// Pesan untuk UI (Inggris, huruf kecil).
fn describe(e: &Error) -> String {
    match e {
        Error::Unavailable | Error::Zbus(_) | Error::ZbusFdo(_) => {
            "system keyring not available".into()
        }
        Error::Locked => "system keyring is locked".into(),
        Error::Prompt | Error::PromptDisconnected => "system keyring unlock canceled".into(),
        Error::NoResult => "no default keyring found".into(),
        Error::Crypto(m) => format!("system keyring error: {m}"),
        other => format!("system keyring error: {other}"),
    }
}

async fn timed<T>(
    limit: Duration,
    f: impl std::future::Future<Output = Result<T, Error>>,
) -> Result<T, String> {
    match tokio::time::timeout(limit, f).await {
        Ok(r) => r.map_err(|e| {
            tracing::warn!(error = %e, "keyring");
            describe(&e)
        }),
        Err(_) => Err("system keyring did not respond".into()),
    }
}

/// Simpan (atau ganti) kunci vault `vault`.
pub async fn store(vault: &Path, key: VaultKey) -> Result<(), String> {
    let vault = vault.display().to_string();
    timed(STORE, async {
        let ss = SecretService::connect(EncryptionType::Dh).await?;
        let col = ss.get_default_collection().await?;
        // Dialog unlock (bila koleksi terkunci) ditangani oleh keyring.
        col.ensure_unlocked().await?;
        col.create_item(
            LABEL,
            attrs(&vault),
            key.as_ref(),
            true,
            "application/octet-stream",
        )
        .await?;
        Ok(())
    })
    .await
}

/// Ambil kunci vault. `Ok(None)` = tidak ada item yang bisa dibaca tanpa
/// dialog (belum disimpan, atau keyring terkunci).
pub async fn fetch(vault: &Path) -> Result<Option<VaultKey>, String> {
    let vault = vault.display().to_string();
    timed(QUICK, async {
        let ss = SecretService::connect(EncryptionType::Dh).await?;
        let found = ss.search_items(attrs(&vault)).await?;
        let Some(item) = found.unlocked.first() else {
            return Ok(None);
        };
        let secret = Zeroizing::new(item.get_secret().await?);
        Ok(to_key(&secret))
    })
    .await
}

/// Hapus semua item kunci untuk vault ini; mengembalikan jumlahnya.
pub async fn forget(vault: &Path) -> Result<usize, String> {
    let vault = vault.display().to_string();
    timed(QUICK, async {
        let ss = SecretService::connect(EncryptionType::Dh).await?;
        let found = ss.search_items(attrs(&vault)).await?;
        let mut n = 0;
        for item in found.unlocked.iter().chain(found.locked.iter()) {
            item.delete().await?;
            n += 1;
        }
        Ok(n)
    })
    .await
}

/// Isi item menjadi kunci; panjang selain 32 byte = bukan kunci shelm.
fn to_key(secret: &[u8]) -> Option<VaultKey> {
    let arr: [u8; 32] = secret.try_into().ok()?;
    Some(Zeroizing::new(arr))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_32_byte_secrets_are_keys() {
        assert!(to_key(&[1u8; 32]).is_some());
        assert!(to_key(&[1u8; 31]).is_none());
        assert!(to_key(b"master password").is_none());
        assert_eq!(*to_key(&[7u8; 32]).unwrap(), [7u8; 32]);
    }

    #[test]
    fn errors_are_short_ui_text() {
        assert_eq!(
            describe(&Error::Unavailable),
            "system keyring not available"
        );
        assert_eq!(describe(&Error::Locked), "system keyring is locked");
    }
}
