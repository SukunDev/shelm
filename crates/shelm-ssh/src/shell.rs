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

impl ShellChannel {
    pub async fn open(conn: &Connection, cols: u16, rows: u16) -> Result<Self> {
        let channel = conn.channel_open_session().await?;
        // Butuh AcceptEnv di server; abaikan bila ditolak.
        let _ = channel.set_env(false, "COLORTERM", "truecolor").await;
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
        channel.request_shell(true).await?;
        let (reader, writer) = channel.split();
        Ok(Self { reader, writer })
    }
}
