use anyhow::Result;
use russh::{ChannelReadHalf, ChannelWriteHalf, Pty, client};

use crate::Connection;

pub type ShellReader = ChannelReadHalf;
pub type ShellWriter = ChannelWriteHalf<client::Msg>;

/// Channel shell interaktif dengan PTY, sudah dipecah jadi read/write half.
pub struct ShellChannel {
    pub reader: ShellReader,
    pub writer: ShellWriter,
}

/// Opsi tambahan saat membuka shell.
#[derive(Debug, Clone, Default)]
pub struct ShellOpts {
    /// Variabel environment (butuh `AcceptEnv` di server; `LC_*` biasanya lolos).
    pub env: Vec<(String, String)>,
    /// Buka shell di direktori ini (fallback ke home bila tidak ada).
    pub cwd: Option<String>,
}

/// Path yang aman ditulis langsung di dalam `"..."` pada skrip `sh -c '…'`
/// untuk shell login apa pun (sh/bash/zsh/fish).
fn safe_literal(path: &str) -> bool {
    !path.is_empty()
        && path
            .chars()
            .all(|c| c.is_alphanumeric() || "/._-+@,:= ~".contains(c))
}

/// Perintah exec: masuk ke `cwd`, lalu jalankan shell login user. Path yang
/// tidak aman diteruskan lewat env `LC_SHELM_CWD` agar tidak perlu di-quote.
pub fn cwd_command(cwd: &str) -> String {
    let dir = if safe_literal(cwd) {
        cwd.to_string()
    } else {
        "$LC_SHELM_CWD".to_string()
    };
    format!(
        "sh -c 'd=\"{dir}\"; case $d in \"~\"*) d=$HOME${{d#\"~\"}};; esac; cd -- \"$d\" 2>/dev/null || cd; exec \"${{SHELL:-/bin/sh}}\" -l'"
    )
}

impl ShellChannel {
    pub async fn open(conn: &Connection, cols: u16, rows: u16, opts: &ShellOpts) -> Result<Self> {
        let channel = conn.channel_open_session().await?;
        // Butuh AcceptEnv di server; abaikan bila ditolak.
        let _ = channel.set_env(false, "COLORTERM", "truecolor").await;
        for (k, v) in &opts.env {
            let _ = channel.set_env(false, k.as_str(), v.as_str()).await;
        }
        if let Some(cwd) = &opts.cwd {
            let _ = channel.set_env(false, "LC_SHELM_CWD", cwd.as_str()).await;
        }
        channel
            .request_pty(
                false,
                "xterm-256color",
                cols as u32,
                rows as u32,
                0,
                0,
                &[(Pty::IUTF8, 1)],
            )
            .await?;
        match &opts.cwd {
            Some(cwd) => channel.exec(true, cwd_command(cwd)).await?,
            None => channel.request_shell(true).await?,
        }
        let (reader, writer) = channel.split();
        Ok(Self { reader, writer })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cwd_command_quotes_safely() {
        let c = cwd_command("/var/www/app");
        assert!(c.contains("d=\"/var/www/app\""), "{c}");
        assert_eq!(c.matches('\'').count(), 2);
        let c = cwd_command("/tmp/it's $HOME");
        assert!(c.contains("d=\"$LC_SHELM_CWD\""), "{c}");
        assert!(!c.contains("it's"));
        assert!(cwd_command("~/proj").contains("d=\"~/proj\""));
    }
}
