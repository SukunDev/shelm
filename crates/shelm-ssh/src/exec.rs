//! Menjalankan perintah non-interaktif (exec channel) untuk snippet multi-host.

use std::sync::{Arc, Mutex};

use anyhow::Result;
use russh::ChannelMsg;

use crate::Connection;

/// Jalankan `cmd` di shell login server. Output (stdout + stderr) ditambahkan
/// ke `out` secara langsung agar UI bisa menampilkan progres. Mengembalikan
/// exit status bila server mengirimnya.
pub async fn exec(conn: &Connection, cmd: &str, out: Arc<Mutex<Vec<u8>>>) -> Result<Option<u32>> {
    let mut ch = conn.channel_open_session().await?;
    ch.exec(true, cmd).await?;
    let mut status = None;
    while let Some(msg) = ch.wait().await {
        match msg {
            ChannelMsg::Data { data } | ChannelMsg::ExtendedData { data, .. } => {
                out.lock().unwrap().extend_from_slice(&data);
            }
            ChannelMsg::ExitStatus { exit_status } => status = Some(exit_status),
            ChannelMsg::Close => break,
            _ => {}
        }
    }
    Ok(status)
}
