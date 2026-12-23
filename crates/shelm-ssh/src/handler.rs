use std::path::PathBuf;

use russh::client;
use russh::keys::{self, HashAlg, PublicKeyOrCertificate};
use tracing::{info, warn};

use crate::forward::RemoteRegistry;
use crate::prompt::{Prompt, PromptReply, Prompter};

/// Handler russh: memverifikasi host key hanya terhadap known_hosts milik
/// shelm (terisolasi dari `~/.ssh/known_hosts`), dan menerima channel remote
/// forward.
pub struct ClientHandler {
    host: String,
    port: u16,
    /// `HostKeyAlias` (M42): nama di known_hosts menggantikan host:port.
    alias: Option<String>,
    known_hosts: PathBuf,
    prompter: Prompter,
    remote_forwards: RemoteRegistry,
}

impl ClientHandler {
    pub fn new(
        host: String,
        port: u16,
        alias: Option<String>,
        known_hosts: PathBuf,
        prompter: Prompter,
        remote_forwards: RemoteRegistry,
    ) -> Self {
        Self {
            host,
            port,
            alias,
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
        let key = crate::forward::RemoteKey::Port(connected_port);
        crate::forward::accept_remote(&self.remote_forwards, channel, key, reply).await;
        Ok(())
    }

    async fn server_channel_open_forwarded_streamlocal(
        &mut self,
        channel: russh::Channel<client::Msg>,
        socket_path: &str,
        reply: client::ChannelOpenHandle,
        _session: &mut client::Session,
    ) -> Result<(), Self::Error> {
        let key = crate::forward::RemoteKey::Path(socket_path.to_string());
        crate::forward::accept_remote(&self.remote_forwards, channel, key, reply).await;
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

        // Dengan alias: baris known_hosts `alias` (tanpa port), seperti OpenSSH.
        let (kh_host, kh_port) = match &self.alias {
            Some(a) => (a.clone(), 22),
            None => (self.host.clone(), self.port),
        };
        let mut unknown = true;
        // Hanya known_hosts milik shelm: terisolasi dari ~/.ssh/known_hosts.
        for (label, path) in [("shelm", Some(self.known_hosts.clone()))] {
            match check(&kh_host, kh_port, &key, path) {
                Check::Match => {
                    info!(host = %self.host, source = label, "host key cocok");
                    unknown = false;
                    break;
                }
                Check::Changed(line) => {
                    anyhow::bail!(
                        "HOST KEY CHANGED for {kh_host} (known_hosts {label} line {line}). \
                         Connection refused, possible MITM attack. New fingerprint: {fingerprint}"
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
                alias: self.alias.clone(),
                algorithm: key.algorithm().to_string(),
                fingerprint,
            })
            .await?;
        match reply {
            PromptReply::Accept { save } => {
                if save
                    && let Err(e) = keys::known_hosts::learn_known_hosts_path(
                        &kh_host,
                        kh_port,
                        &key,
                        &self.known_hosts,
                    )
                {
                    warn!(error = %e, "gagal menyimpan host key");
                }
                Ok(true)
            }
            _ => anyhow::bail!("host key rejected"),
        }
    }
}
