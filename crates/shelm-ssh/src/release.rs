//! Verifikasi tanda tangan rilis shelm (M22): `SHA256SUMS.sig` dibuat oleh
//! workflow rilis dengan `ssh-keygen -Y sign -n shelm-release`.

use anyhow::{Context, Result, bail};
use russh::keys::ssh_key::{PublicKey, SshSig};

/// Namespace tanda tangan rilis; harus sama dengan workflow.
pub const NAMESPACE: &str = "shelm-release";

/// Public key rilis resmi yang ditanam di binary.
pub const RELEASE_KEY: &str = include_str!("../../../packaging/release-key.pub");

/// Pastikan `sig_pem` adalah tanda tangan sah atas `msg` oleh `pubkey`
/// (format OpenSSH) dengan namespace [`NAMESPACE`].
pub fn verify(pubkey: &str, msg: &[u8], sig_pem: &[u8]) -> Result<()> {
    let key = PublicKey::from_openssh(pubkey.trim()).context("invalid release key")?;
    let sig = SshSig::from_pem(sig_pem).context("invalid signature file")?;
    // Kunci di dalam tanda tangan harus kunci kita; verify() saja tidak
    // cukup bila kuncinya tertanam di tanda tangan.
    if sig.public_key() != key.key_data() {
        bail!("signed by an unknown key");
    }
    key.verify(NAMESPACE, msg, &sig)
        .map_err(|_| anyhow::anyhow!("does not match SHA256SUMS"))
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEY: &str = include_str!("../tests/fixtures/release/testkey.pub");
    const SUMS: &[u8] = include_bytes!("../tests/fixtures/release/SUMS");
    const GOOD: &[u8] = include_bytes!("../tests/fixtures/release/good.sig");
    const OTHER: &[u8] = include_bytes!("../tests/fixtures/release/other.sig");
    const NS: &[u8] = include_bytes!("../tests/fixtures/release/ns.sig");

    #[test]
    fn accepts_our_signature() {
        verify(KEY, SUMS, GOOD).unwrap();
    }

    #[test]
    fn rejects_tampering_other_keys_and_namespace() {
        let mut bad = SUMS.to_vec();
        bad[0] ^= 1;
        assert_eq!(
            verify(KEY, &bad, GOOD).unwrap_err().to_string(),
            "does not match SHA256SUMS"
        );
        assert_eq!(
            verify(KEY, SUMS, OTHER).unwrap_err().to_string(),
            "signed by an unknown key"
        );
        assert!(verify(KEY, SUMS, NS).is_err());
        assert!(verify(KEY, SUMS, b"not a signature").is_err());
        assert!(verify("ssh-ed25519 garbage", SUMS, GOOD).is_err());
    }

    #[test]
    fn release_key_is_valid() {
        PublicKey::from_openssh(RELEASE_KEY.trim()).unwrap();
        // Tanda tangan test tidak boleh lolos dengan kunci rilis.
        assert!(verify(RELEASE_KEY, SUMS, GOOD).is_err());
    }
}
