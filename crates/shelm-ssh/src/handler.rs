use std::path::PathBuf;

use russh::client;
use russh::keys::{self, HashAlg, PublicKeyOrCertificate};
use tracing::{info, warn};

use crate::forward::RemoteRegistry;
use crate::prompt::{Prompt, PromptReply, Prompter};

/// Handler russh: memverifikasi host key terhadap known_hosts OpenSSH
/// (read-only) dan known_hosts milik shelm.
pub struct ClientHandler {
    host: String,
    port: u16,
    known_hosts: PathBuf,
    prompter: Prompter,
    remote_forwards: RemoteRegistry,
}

impl ClientHandler {
    pub fn new(
        host: String,
        port: u16,
        known_hosts: PathBuf,
        prompter: Prompter,
        remote_forwards: RemoteRegistry,
    ) -> Self {
        Self {
            host,
            port,
            known_hosts,
            prompter,
            remote_forwards,
        }
    }
}

/// Hasil pemeriksaan satu file known_hosts.
enum Check {
    Match,
    Unknown,
    Changed(usize),
}

fn check(host: &str, port: u16, key: &keys::PublicKey, path: Option<PathBuf>) -> Check {
    let Some(path) = path else {
        return Check::Unknown;
    };
    match keys::check_known_hosts_path(host, port, key, path) {
        Ok(true) => Check::Match,
        Err(keys::Error::KeyChanged { line }) => Check::Changed(line),
        Ok(false) => Check::Unknown,
        Err(e) => {
            warn!(error = %e, "gagal membaca known_hosts");
            Check::Unknown
        }
    }
}

impl client::Handler for ClientHandler {
    type Error = anyhow::Error;

    async fn server_channel_open_forwarded_tcpip(
        &mut self,
        channel: russh::Channel<client::Msg>,
        _connected_address: &str,
        connected_port: u32,
        _originator_address: &str,
        _originator_port: u32,
        reply: client::ChannelOpenHandle,
        _session: &mut client::Session,
    ) -> Result<(), Self::Error> {
        crate::forward::accept_remote(&self.remote_forwards, channel, connected_port, reply).await;
        Ok(())
    }

    async fn check_server_key(
        &mut self,
        server_key: &PublicKeyOrCertificate,
    ) -> Result<bool, Self::Error> {
        let key = match server_key {
            PublicKeyOrCertificate::PublicKey { key, .. } => key.clone(),
            PublicKeyOrCertificate::Certificate(cert) => {
                keys::PublicKey::new(cert.public_key().clone(), "")
            }
        };
        let fingerprint = key.fingerprint(HashAlg::Sha256).to_string();
        let openssh = Some(shelm_core::expand_tilde("~/.ssh/known_hosts"));

        let mut unknown = true;
        for (label, path) in [
            ("shelm", Some(self.known_hosts.clone())),
            ("openssh", openssh),
        ] {
            match check(&self.host, self.port, &key, path) {
                Check::Match => {
                    info!(host = %self.host, source = label, "host key cocok");
                    unknown = false;
                    break;
                }
                Check::Changed(line) => {
                    anyhow::bail!(
                        "HOST KEY BERUBAH untuk {} (known_hosts {label} baris {line}). \
                         Kemungkinan serangan man-in-the-middle — koneksi ditolak. Fingerprint baru: {fingerprint}",
                        self.host
                    );
                }
                Check::Unknown => {}
            }
        }
        if !unknown {
            return Ok(true);
        }

        let reply = self
            .prompter
            .ask(Prompt::UnknownHostKey {
                host: self.host.clone(),
                port: self.port,
                algorithm: key.algorithm().to_string(),
                fingerprint,
            })
            .await?;
        match reply {
            PromptReply::Accept { save } => {
                if save
                    && let Err(e) = keys::known_hosts::learn_known_hosts_path(
                        &self.host,
                        self.port,
                        &key,
                        &self.known_hosts,
                    )
                {
                    warn!(error = %e, "gagal menyimpan host key");
                }
                Ok(true)
            }
            _ => anyhow::bail!("host key ditolak"),
        }
    }
}
