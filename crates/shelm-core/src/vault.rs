//! Vault rahasia terenkripsi (`vault.shelm`).
//!
//! Format file (little-endian):
//! ```text
//! magic "SHELMVLT" | versi u8 | m_cost u32 | t_cost u32 | p_cost u32 | salt [16]
//! | nonce [24] | panjang index u32 | index (JSON array nama entri) | ciphertext
//! ```
//! Semua byte sebelum ciphertext dipakai sebagai AAD, sehingga header dan index
//! tidak bisa diubah tanpa terdeteksi. Index (nama entri, mis.
//! `host/web/password`) sengaja tidak dienkripsi agar shelm tahu apakah
//! sebuah rahasia tersimpan tanpa meminta master password.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::time::Instant;

use anyhow::{Context, Result, anyhow, bail};
use argon2::{Algorithm, Argon2, Params, Version};
use chacha20poly1305::aead::{Aead, Payload};
use chacha20poly1305::{KeyInit, XChaCha20Poly1305, XNonce};
use zeroize::{Zeroize, Zeroizing};

const MAGIC: &[u8; 8] = b"SHELMVLT";
const VERSION: u8 = 1;
const SALT_LEN: usize = 16;
const NONCE_LEN: usize = 24;
const HEADER_FIXED: usize = 8 + 1 + 12 + SALT_LEN + NONCE_LEN + 4;

/// Kunci simetris hasil derivasi master password.
pub type VaultKey = Zeroizing<[u8; 32]>;

/// Parameter Argon2id.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KdfParams {
    /// Memori dalam KiB.
    pub m_cost: u32,
    pub t_cost: u32,
    pub p_cost: u32,
}

impl Default for KdfParams {
    /// 64 MiB, 3 iterasi, 1 lane.
    fn default() -> Self {
        Self {
            m_cost: 64 * 1024,
            t_cost: 3,
            p_cost: 1,
        }
    }
}

/// Bahan untuk menurunkan kunci di luar thread UI (operasi lambat).
#[derive(Debug, Clone)]
pub struct KdfInput {
    pub params: KdfParams,
    pub salt: [u8; SALT_LEN],
}

impl KdfInput {
    pub fn derive(&self, master: &str) -> Result<VaultKey> {
        let p = self.params;
        let params = Params::new(p.m_cost, p.t_cost, p.p_cost, Some(32))
            .map_err(|e| anyhow!("invalid KDF parameters: {e}"))?;
        let mut key = Zeroizing::new([0u8; 32]);
        Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
            .hash_password_into(master.as_bytes(), &self.salt, key.as_mut())
            .map_err(|e| anyhow!("KDF failed: {e}"))?;
        Ok(key)
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum UnlockError {
    WrongPassword,
    Other(String),
}

impl std::fmt::Display for UnlockError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::WrongPassword => write!(f, "wrong master password"),
            Self::Other(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for UnlockError {}

struct Unlocked {
    key: VaultKey,
    secrets: BTreeMap<String, Zeroizing<String>>,
}

pub struct Vault {
    path: PathBuf,
    /// `None` = file vault belum ada.
    kdf: Option<KdfInput>,
    index: BTreeSet<String>,
    unlocked: Option<Unlocked>,
    last_used: Instant,
}

fn random<const N: usize>() -> Result<[u8; N]> {
    let mut b = [0u8; N];
    getrandom::fill(&mut b).map_err(|e| anyhow!("RNG: {e}"))?;
    Ok(b)
}

struct Parsed {
    kdf: KdfInput,
    nonce: [u8; NONCE_LEN],
    index: BTreeSet<String>,
    header_len: usize,
}

fn parse_header(bytes: &[u8]) -> Result<Parsed> {
    if bytes.len() < HEADER_FIXED || &bytes[..8] != MAGIC {
        bail!("not a shelm vault file");
    }
    if bytes[8] != VERSION {
        bail!("vault version {} not supported", bytes[8]);
    }
    let u32_at = |o: usize| u32::from_le_bytes(bytes[o..o + 4].try_into().unwrap());
    let params = KdfParams {
        m_cost: u32_at(9),
        t_cost: u32_at(13),
        p_cost: u32_at(17),
    };
    let mut o = 21;
    let salt: [u8; SALT_LEN] = bytes[o..o + SALT_LEN].try_into().unwrap();
    o += SALT_LEN;
    let nonce: [u8; NONCE_LEN] = bytes[o..o + NONCE_LEN].try_into().unwrap();
    o += NONCE_LEN;
    let index_len = u32_at(o) as usize;
    o += 4;
    let index_bytes = bytes
        .get(o..o + index_len)
        .context("vault file truncated")?;
    let index: BTreeSet<String> =
        serde_json::from_slice(index_bytes).context("vault index corrupted")?;
    Ok(Parsed {
        kdf: KdfInput { params, salt },
        nonce,
        index,
        header_len: o + index_len,
    })
}

fn build_header(
    kdf: &KdfInput,
    nonce: &[u8; NONCE_LEN],
    index: &BTreeSet<String>,
) -> Result<Vec<u8>> {
    let index = serde_json::to_vec(index)?;
    let mut h = Vec::with_capacity(HEADER_FIXED + index.len());
    h.extend_from_slice(MAGIC);
    h.push(VERSION);
    for v in [kdf.params.m_cost, kdf.params.t_cost, kdf.params.p_cost] {
        h.extend_from_slice(&v.to_le_bytes());
    }
    h.extend_from_slice(&kdf.salt);
    h.extend_from_slice(nonce);
    h.extend_from_slice(&(index.len() as u32).to_le_bytes());
    h.extend_from_slice(&index);
    Ok(h)
}

impl Vault {
    /// Baca header & index saja (tanpa master password).
    pub fn open(path: &Path) -> Result<Self> {
        let (kdf, index) = match std::fs::read(path) {
            Ok(bytes) => {
                let p =
                    parse_header(&bytes).with_context(|| format!("vault {}", path.display()))?;
                (Some(p.kdf), p.index)
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => (None, BTreeSet::new()),
            Err(e) => return Err(e).with_context(|| format!("failed to read {}", path.display())),
        };
        Ok(Self {
            path: path.to_path_buf(),
            kdf,
            index,
            unlocked: None,
            last_used: Instant::now(),
        })
    }

    /// Path file vault.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Salinan kunci vault yang sedang terbuka; untuk keyring OS (M43).
    pub fn current_key(&self) -> Option<VaultKey> {
        self.unlocked.as_ref().map(|u| u.key.clone())
    }

    pub fn exists(&self) -> bool {
        self.kdf.is_some()
    }

    pub fn is_unlocked(&self) -> bool {
        self.unlocked.is_some()
    }

    pub fn contains(&self, name: &str) -> bool {
        self.index.contains(name)
    }

    pub fn len(&self) -> usize {
        self.index.len()
    }

    pub fn is_empty(&self) -> bool {
        self.index.is_empty()
    }

    /// Bahan KDF untuk unlock (`None` bila vault belum ada).
    pub fn kdf_input(&self) -> Option<KdfInput> {
        self.kdf.clone()
    }

    /// Bahan KDF baru (salt acak) untuk membuat vault.
    pub fn new_kdf_input(params: KdfParams) -> Result<KdfInput> {
        Ok(KdfInput {
            params,
            salt: random()?,
        })
    }

    /// Dekripsi file vault di disk dengan `key` (tanpa mengubah state).
    #[allow(clippy::type_complexity)]
    fn decrypt_file(
        &self,
        key: &VaultKey,
    ) -> std::result::Result<(Parsed, BTreeMap<String, Zeroizing<String>>), UnlockError> {
        let bytes = std::fs::read(&self.path).map_err(|e| UnlockError::Other(e.to_string()))?;
        let p = parse_header(&bytes).map_err(|e| UnlockError::Other(e.to_string()))?;
        let cipher = XChaCha20Poly1305::new_from_slice(key.as_ref())
            .map_err(|e| UnlockError::Other(e.to_string()))?;
        let nonce =
            XNonce::try_from(&p.nonce[..]).map_err(|_| UnlockError::Other("nonce".into()))?;
        let mut plain = cipher
            .decrypt(
                &nonce,
                Payload {
                    msg: &bytes[p.header_len..],
                    aad: &bytes[..p.header_len],
                },
            )
            .map_err(|_| UnlockError::WrongPassword)?;
        let parsed: std::result::Result<BTreeMap<String, String>, _> =
            serde_json::from_slice(&plain);
        plain.zeroize();
        let secrets = parsed
            .map_err(|e| UnlockError::Other(format!("vault contents corrupted: {e}")))?
            .into_iter()
            .map(|(k, v)| (k, Zeroizing::new(v)))
            .collect();
        Ok((p, secrets))
    }

    /// Buka vault dengan kunci yang sudah diturunkan.
    pub fn unlock_with_key(&mut self, key: VaultKey) -> std::result::Result<(), UnlockError> {
        let (p, secrets) = self.decrypt_file(&key)?;
        self.kdf = Some(p.kdf);
        self.index = p.index;
        self.unlocked = Some(Unlocked { key, secrets });
        self.last_used = Instant::now();
        Ok(())
    }

    /// Ganti master password. `old` diverifikasi terhadap **file** (bukan
    /// state di memori), jadi password lama selalu wajib walau vault terbuka.
    /// Semua entri dienkripsi ulang dengan salt baru; setelah berhasil vault
    /// terbuka dengan kunci baru dan backup lama (`.bak`, masih bisa dibuka
    /// password lama) dihapus. Bila gagal menulis, state lama dipulihkan.
    pub fn rekey(
        &mut self,
        old: VaultKey,
        new_kdf: KdfInput,
        new: VaultKey,
    ) -> std::result::Result<(), UnlockError> {
        if !self.exists() {
            return Err(UnlockError::Other("vault not created yet".into()));
        }
        let (p, secrets) = self.decrypt_file(&old)?;
        drop(old);
        let prev_kdf = self.kdf.replace(new_kdf);
        let prev_index = std::mem::replace(&mut self.index, p.index);
        let prev_unlocked = self.unlocked.replace(Unlocked { key: new, secrets });
        if let Err(e) = self.write() {
            self.kdf = prev_kdf;
            self.index = prev_index;
            self.unlocked = prev_unlocked;
            return Err(UnlockError::Other(format!("{e:#}")));
        }
        let _ = std::fs::remove_file(self.path.with_extension("shelm.bak"));
        self.last_used = Instant::now();
        Ok(())
    }

    /// Buat vault baru yang kosong dan langsung terbuka.
    pub fn create_with_key(&mut self, kdf: KdfInput, key: VaultKey) -> Result<()> {
        if self.exists() {
            bail!("vault already exists");
        }
        self.kdf = Some(kdf);
        self.index.clear();
        self.unlocked = Some(Unlocked {
            key,
            secrets: BTreeMap::new(),
        });
        self.write()
    }

    pub fn lock(&mut self) {
        self.unlocked = None;
    }

    /// Kunci otomatis bila tidak dipakai selama `idle`.
    pub fn lock_if_idle(&mut self, idle: std::time::Duration) -> bool {
        if self.unlocked.is_some() && self.last_used.elapsed() >= idle {
            self.lock();
            return true;
        }
        false
    }

    pub fn get(&mut self, name: &str) -> Option<String> {
        let u = self.unlocked.as_ref()?;
        let v = u.secrets.get(name).map(|s| s.to_string());
        self.last_used = Instant::now();
        v
    }

    pub fn set(&mut self, name: &str, value: &str) -> Result<()> {
        let u = self.unlocked.as_mut().context("vault is locked")?;
        u.secrets
            .insert(name.to_string(), Zeroizing::new(value.to_string()));
        self.index.insert(name.to_string());
        self.last_used = Instant::now();
        self.write()
    }

    /// Hapus entri. Butuh vault terbuka bila entri ada.
    pub fn remove(&mut self, name: &str) -> Result<bool> {
        if !self.index.contains(name) {
            return Ok(false);
        }
        let u = self.unlocked.as_mut().context("vault is locked")?;
        u.secrets.remove(name);
        self.index.remove(name);
        self.write()?;
        Ok(true)
    }

    fn write(&self) -> Result<()> {
        let u = self.unlocked.as_ref().context("vault is locked")?;
        let kdf = self.kdf.as_ref().context("vault not created yet")?;
        let nonce_bytes: [u8; NONCE_LEN] = random()?;
        let header = build_header(kdf, &nonce_bytes, &self.index)?;
        let plain: BTreeMap<&str, &str> = u
            .secrets
            .iter()
            .map(|(k, v)| (k.as_str(), v.as_str()))
            .collect();
        let plain = Zeroizing::new(serde_json::to_vec(&plain)?);
        let cipher =
            XChaCha20Poly1305::new_from_slice(u.key.as_ref()).map_err(|e| anyhow!("{e}"))?;
        let nonce = XNonce::try_from(&nonce_bytes[..]).map_err(|_| anyhow!("nonce"))?;
        let ct = cipher
            .encrypt(
                &nonce,
                Payload {
                    msg: &plain,
                    aad: &header,
                },
            )
            .map_err(|_| anyhow!("encryption failed"))?;

        if self.path.exists() {
            let _ = std::fs::copy(&self.path, self.path.with_extension("shelm.bak"));
        }
        crate::persist::write_private_atomic(&self.path, &[&header, &ct])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FAST: KdfParams = KdfParams {
        m_cost: 64,
        t_cost: 1,
        p_cost: 1,
    };

    fn new_vault(dir: &Path, master: &str) -> Vault {
        let mut v = Vault::open(&dir.join("vault.shelm")).unwrap();
        assert!(!v.exists());
        let kdf = Vault::new_kdf_input(FAST).unwrap();
        let key = kdf.derive(master).unwrap();
        v.create_with_key(kdf, key).unwrap();
        v
    }

    fn unlock(path: &Path, master: &str) -> (Vault, std::result::Result<(), UnlockError>) {
        let mut v = Vault::open(path).unwrap();
        let key = v.kdf_input().unwrap().derive(master).unwrap();
        let r = v.unlock_with_key(key);
        (v, r)
    }

    #[test]
    fn rekey_requires_old_password_and_replaces_it() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("vault.shelm");
        let mut v = new_vault(dir.path(), "lama-12345");
        v.set("host/web/password", "p@ss").unwrap();
        v.set("key/deploy", "PEM").unwrap();
        assert!(path.with_extension("shelm.bak").exists());
        let old_salt = v.kdf_input().unwrap().salt;
        let before = std::fs::read(&path).unwrap();

        // Password lama salah: ditolak, file tidak berubah, vault tetap terbuka.
        let wrong = v.kdf_input().unwrap().derive("salah-12345").unwrap();
        let new_kdf = Vault::new_kdf_input(FAST).unwrap();
        let new_key = new_kdf.derive("baru-67890").unwrap();
        assert_eq!(
            v.rekey(wrong, new_kdf.clone(), new_key.clone()),
            Err(UnlockError::WrongPassword)
        );
        assert_eq!(std::fs::read(&path).unwrap(), before);
        assert!(v.is_unlocked());

        // Benar, dari keadaan terkunci.
        v.lock();
        let old = v.kdf_input().unwrap().derive("lama-12345").unwrap();
        v.rekey(old, new_kdf, new_key).unwrap();
        assert!(v.is_unlocked());
        assert_eq!(v.get("key/deploy").as_deref(), Some("PEM"));
        assert_ne!(v.kdf_input().unwrap().salt, old_salt);
        assert!(!path.with_extension("shelm.bak").exists());

        let (_, r) = unlock(&path, "lama-12345");
        assert_eq!(r, Err(UnlockError::WrongPassword));
        let (mut v2, r) = unlock(&path, "baru-67890");
        r.unwrap();
        assert_eq!(v2.get("host/web/password").as_deref(), Some("p@ss"));
        assert!(v2.contains("key/deploy") && v2.len() == 2);

        // Dari keadaan terbuka juga bisa.
        let old = v2.kdf_input().unwrap().derive("baru-67890").unwrap();
        let kdf3 = Vault::new_kdf_input(FAST).unwrap();
        let key3 = kdf3.derive("ketiga-000").unwrap();
        v2.rekey(old, kdf3, key3).unwrap();
        unlock(&path, "ketiga-000").1.unwrap();
    }

    #[test]
    fn roundtrip_and_index_without_unlock() {
        let dir = tempfile::tempdir().unwrap();
        let mut v = new_vault(dir.path(), "rahasia-utama");
        v.set("host/web/password", "p@ss").unwrap();
        v.set("host/db/password", "x").unwrap();
        assert!(v.remove("host/db/password").unwrap());

        let path = dir.path().join("vault.shelm");
        let locked = Vault::open(&path).unwrap();
        assert!(locked.exists() && !locked.is_unlocked());
        assert!(locked.contains("host/web/password"));
        assert!(!locked.contains("host/db/password"));

        let (mut v2, r) = unlock(&path, "rahasia-utama");
        r.unwrap();
        assert_eq!(v2.get("host/web/password").as_deref(), Some("p@ss"));
        v2.lock();
        assert_eq!(v2.get("host/web/password"), None);
    }

    #[test]
    fn wrong_password_rejected() {
        let dir = tempfile::tempdir().unwrap();
        let mut v = new_vault(dir.path(), "benar");
        v.set("a", "b").unwrap();
        let (_, r) = unlock(&dir.path().join("vault.shelm"), "salah");
        assert!(matches!(r, Err(UnlockError::WrongPassword)));
    }

    #[test]
    fn tampered_index_detected() {
        let dir = tempfile::tempdir().unwrap();
        let mut v = new_vault(dir.path(), "m");
        v.set("host/a/password", "1").unwrap();
        let path = dir.path().join("vault.shelm");
        let mut bytes = std::fs::read(&path).unwrap();
        let pos = bytes.windows(6).position(|w| w == b"host/a").unwrap();
        bytes[pos + 5] = b'b';
        std::fs::write(&path, &bytes).unwrap();
        let (_, r) = unlock(&path, "m");
        assert!(matches!(r, Err(UnlockError::WrongPassword)));
    }

    #[test]
    fn plaintext_not_in_file_and_private_mode() {
        let dir = tempfile::tempdir().unwrap();
        let mut v = new_vault(dir.path(), "m");
        v.set("host/a/password", "SANGAT-RAHASIA").unwrap();
        let path = dir.path().join("vault.shelm");
        let bytes = std::fs::read(&path).unwrap();
        assert!(!bytes.windows(14).any(|w| w == b"SANGAT-RAHASIA"));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                std::fs::metadata(&path).unwrap().permissions().mode() & 0o777,
                0o600
            );
        }
        // Setiap penulisan memakai nonce baru.
        v.set("x", "y").unwrap();
        assert!(dir.path().join("vault.shelm.bak").exists());
    }

    #[test]
    fn idle_lock_and_locked_errors() {
        let dir = tempfile::tempdir().unwrap();
        let mut v = new_vault(dir.path(), "m");
        assert!(v.lock_if_idle(std::time::Duration::ZERO));
        assert!(v.set("a", "b").is_err());
        assert!(!v.remove("tidak-ada").unwrap());
    }

    #[test]
    fn rejects_garbage_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("vault.shelm");
        std::fs::write(&path, b"bukan vault").unwrap();
        assert!(Vault::open(&path).is_err());
    }
}
