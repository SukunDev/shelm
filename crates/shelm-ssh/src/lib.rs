//! Lapisan SSH shelm di atas `russh`.

mod auth;
mod handler;
mod prompt;
mod shell;

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result};
use russh::client;
use shelm_core::HostTarget;

pub use handler::ClientHandler;
pub use prompt::{Prompt, PromptReply, PromptRequest, Prompter};
pub use russh::ChannelMsg;
pub use shell::{ShellChannel, ShellReader, ShellWriter};

/// Handle koneksi SSH yang sudah terautentikasi.
pub type Connection = client::Handle<ClientHandler>;

/// Buka koneksi TCP + handshake SSH + autentikasi. Interaksi dengan user
/// (fingerprint, passphrase, password) lewat `prompter`.
///
/// `known_hosts` = file milik shelm (dibaca + ditulis). `~/.ssh/known_hosts`
/// juga dibaca, tetapi tidak pernah diubah.
pub async fn connect(
    target: &HostTarget,
    known_hosts: PathBuf,
    prompter: Prompter,
) -> Result<Connection> {
    let config = Arc::new(client::Config {
        keepalive_interval: Some(Duration::from_secs(30)),
        nodelay: true,
        ..Default::default()
    });
    let handler = ClientHandler::new(
        target.host.clone(),
        target.port,
        known_hosts,
        prompter.clone(),
    );
    let addr = (target.host.as_str(), target.port);
    let mut handle = tokio::time::timeout(
        Duration::from_secs(20),
        client::connect(config, addr, handler),
    )
    .await
    .map_err(|_| anyhow::anyhow!("timeout saat menghubungi {}:{}", target.host, target.port))?
    .with_context(|| format!("gagal terhubung ke {}:{}", target.host, target.port))?;
    auth::authenticate(&mut handle, target, &prompter).await?;
    Ok(handle)
}

/// Tutup koneksi dengan sopan (error diabaikan: koneksi mungkin sudah putus).
pub async fn disconnect(conn: &Connection) {
    let _ = conn
        .disconnect(russh::Disconnect::ByApplication, "", "en")
        .await;
}
