//! Lapisan SSH shelm di atas `russh`.

mod auth;
pub mod exec;
pub mod files;
pub mod forward;
mod handler;
pub mod keys;
mod prompt;
mod proxy;
pub mod release;
mod shell;
pub mod verify;

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result};
use russh::client;
use shelm_core::HostTarget;

pub use handler::ClientHandler;
pub use prompt::{Prompt, PromptReply, PromptRequest, Prompter};
pub use russh::ChannelMsg;
pub use shell::{ShellChannel, ShellOpts, ShellReader, ShellWriter};

/// Handle russh untuk satu hop.
pub type Handle = client::Handle<ClientHandler>;

/// Koneksi SSH yang sudah terautentikasi. Bila lewat jump host, koneksi ke
/// tiap hop disimpan agar tetap hidup selama koneksi utama dipakai.
pub struct Connection {
    handle: Handle,
    hops: Vec<Handle>,
    /// Remote forward (-R) yang aktif di koneksi ini.
    pub(crate) remote_forwards: forward::RemoteRegistry,
    /// Proses proxy command hop pertama, bila dipakai.
    proxy: Option<proxy::ProxyProc>,
}

impl std::ops::Deref for Connection {
    type Target = Handle;
    fn deref(&self) -> &Handle {
        &self.handle
    }
}

impl Connection {
    /// Jumlah jump host yang dilewati.
    pub fn hop_count(&self) -> usize {
        self.hops.len()
    }

    /// `true` bila koneksi SSH sudah terputus.
    pub fn is_closed(&self) -> bool {
        self.handle.is_closed()
    }
}

fn client_config() -> Arc<client::Config> {
    Arc::new(client::Config {
        keepalive_interval: Some(Duration::from_secs(30)),
        nodelay: true,
        ..Default::default()
    })
}

const CONNECT_TIMEOUT: Duration = Duration::from_secs(20);

/// Hubungkan ke `target`, melewati `target.jumps` secara berurutan. Tiap hop
/// diverifikasi host key-nya dan diautentikasi sendiri. Interaksi dengan user
/// (fingerprint, passphrase, password) lewat `prompter`.
///
/// `known_hosts` = file milik shelm (dibaca + ditulis). `~/.ssh/known_hosts`
/// tidak dipakai sama sekali.
pub async fn connect(
    target: &HostTarget,
    known_hosts: PathBuf,
    prompter: Prompter,
) -> Result<Connection> {
    let chain: Vec<&HostTarget> = target.jumps.iter().chain(std::iter::once(target)).collect();
    let mut hops: Vec<Handle> = Vec::new();
    let mut last_registry = forward::RemoteRegistry::default();
    let mut prev: Option<Handle> = None;
    let mut proxy_proc: Option<proxy::ProxyProc> = None;
    for (i, t) in chain.iter().enumerate() {
        if i > 0 && t.proxy_command.is_some() {
            anyhow::bail!(
                "proxy command on {}:{} can't be used behind a jump host",
                t.host,
                t.port
            );
        }
        let label = if i + 1 < chain.len() {
            "jump host "
        } else {
            ""
        };
        let registry = forward::RemoteRegistry::default();
        let handler = ClientHandler::new(
            t.host.clone(),
            t.port,
            t.host_key_alias.clone(),
            known_hosts.clone(),
            prompter.clone(),
            registry.clone(),
        );
        let step = async {
            match &prev {
                None if t.proxy_command.is_some() => {
                    let cmd = t.proxy_command_expanded().unwrap_or_default();
                    let (stream, p) = proxy::spawn(&cmd)?;
                    let res = client::connect_stream(client_config(), stream, handler).await;
                    let res = res.map_err(|e| p.explain(e));
                    proxy_proc = Some(p);
                    res
                }
                None => client::connect(client_config(), (t.host.as_str(), t.port), handler).await,
                Some(via) => {
                    let ch = via
                        .channel_open_direct_tcpip(t.host.clone(), t.port as u32, "127.0.0.1", 0)
                        .await
                        .with_context(|| {
                            format!("jump host refused to forward to {}:{}", t.host, t.port)
                        })?;
                    client::connect_stream(client_config(), ch.into_stream(), handler).await
                }
            }
        };
        let mut handle = tokio::time::timeout(CONNECT_TIMEOUT, step)
            .await
            .map_err(|_| anyhow::anyhow!("timed out connecting to {label}{}:{}", t.host, t.port))?
            .with_context(|| format!("failed to connect to {label}{}:{}", t.host, t.port))?;
        auth::authenticate(&mut handle, t, &prompter)
            .await
            .with_context(|| format!("login to {label}{}@{} failed", t.user, t.host))?;
        if let Some(p) = prev.take() {
            hops.push(p);
        }
        prev = Some(handle);
        last_registry = registry;
    }
    let handle = prev.expect("chain contains at least the target");
    Ok(Connection {
        handle,
        hops,
        remote_forwards: last_registry,
        proxy: proxy_proc,
    })
}

/// Tutup koneksi dengan sopan, dari target ke hop pertama (error diabaikan).
pub async fn disconnect(conn: &Connection) {
    // Proxy command dihentikan lebih dulu: pemanggil (mis. saat keluar)
    // membatasi waktu disconnect, jadi langkah di akhir bisa tidak sempat
    // jalan. Pesan disconnect ke server lewat proxy itu memang ikut hilang.
    if let Some(p) = &conn.proxy {
        p.kill();
    }
    let _ = conn
        .handle
        .disconnect(russh::Disconnect::ByApplication, "", "en")
        .await;
    for hop in conn.hops.iter().rev() {
        let _ = hop
            .disconnect(russh::Disconnect::ByApplication, "", "en")
            .await;
    }
}
