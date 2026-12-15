//! Session task: satu per terminal. Memompa data antara channel SSH dan emulator.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use shelm_ssh::{ChannelMsg, Connection, ShellChannel};
use shelm_term::{TermEvent, TerminalBackend};
use tokio::sync::mpsc::{self, UnboundedReceiver};
use tokio::time::{Instant, sleep_until};
use tracing::{debug, warn};

pub use crate::layout::PaneId;

/// Hasil koneksi yang berhasil.
pub struct Connected {
    pub session: SessionHandle,
    /// Dipakai bersama oleh semua pane ke host yang sama (split).
    pub conn: Arc<Connection>,
}

/// Event untuk UI.
pub enum AppEvent {
    /// Ada output baru di tab ini.
    Dirty(PaneId),
    Term(PaneId, TermEvent),
    /// Channel tertutup. Berisi exit status bila server mengirimnya.
    Closed(PaneId, Option<u32>),
    Connected(PaneId, Box<Connected>),
    ConnectFailed(PaneId, String),
    /// Subsystem SFTP siap untuk pane ini.
    SftpReady(PaneId, Box<crate::sftp_ui::SftpReady>),
    /// Hasil operasi async SFTP (daftar isi, mkdir, transfer, ...).
    Sftp(PaneId, crate::sftp_ui::SftpEvent),
    /// Perubahan status eksekusi snippet di satu host.
    Snippet(PaneId, crate::snip_ui::SnipEvent),
    /// Hasil memulai port forward (id rule).
    Forward(String, Box<crate::fwd_ui::FwdResult>),
    /// Hasil derivasi kunci vault (dijalankan di thread terpisah).
    VaultKey(
        crate::vault_ui::KdfPurpose,
        Result<shelm_core::vault::VaultKey, String>,
    ),
}

enum SessionCmd {
    Input(Vec<u8>),
    Resize(u16, u16),
}

/// Pegangan UI ke sebuah session.
pub struct SessionHandle {
    pub backend: Arc<dyn TerminalBackend>,
    cmd_tx: mpsc::UnboundedSender<SessionCmd>,
    dirty: Arc<AtomicBool>,
}

impl SessionHandle {
    pub fn send_input(&self, bytes: Vec<u8>) {
        let _ = self.cmd_tx.send(SessionCmd::Input(bytes));
    }

    /// Ubah ukuran terminal; tidak mengirim apa pun bila ukurannya sama.
    pub fn resize(&self, cols: u16, rows: u16) {
        if self.backend.size() == (cols, rows) {
            return;
        }
        self.backend.resize(cols, rows);
        let _ = self.cmd_tx.send(SessionCmd::Resize(cols, rows));
    }

    /// Dipanggil tepat sebelum menggambar: output setelahnya memicu Dirty baru.
    pub fn clear_dirty(&self) {
        self.dirty.store(false, Ordering::Release);
    }
}

pub fn spawn_session(
    id: PaneId,
    backend: Arc<dyn TerminalBackend>,
    shell: ShellChannel,
    mut replies: UnboundedReceiver<Vec<u8>>,
    mut term_events: UnboundedReceiver<TermEvent>,
    app_tx: mpsc::Sender<AppEvent>,
) -> SessionHandle {
    let (cmd_tx, mut cmd_rx) = mpsc::unbounded_channel();
    let dirty = Arc::new(AtomicBool::new(false));
    let handle = SessionHandle {
        backend: backend.clone(),
        cmd_tx,
        dirty: dirty.clone(),
    };

    tokio::spawn(async move {
        let ShellChannel { mut reader, writer } = shell;
        let mark_dirty = || {
            // Coalesce: hanya kirim Dirty bila belum ada yang tertunda.
            if !dirty.swap(true, Ordering::AcqRel) {
                let _ = app_tx.try_send(AppEvent::Dirty(id));
            }
        };
        let mut exit_status = None;

        loop {
            let deadline = backend.sync_deadline();
            tokio::select! {
                biased;
                cmd = cmd_rx.recv() => match cmd {
                    Some(SessionCmd::Input(b)) => {
                        if let Err(e) = writer.data_bytes(b).await {
                            warn!(error = %e, "gagal menulis ke channel");
                            break;
                        }
                    }
                    Some(SessionCmd::Resize(c, r)) => {
                        let _ = writer.window_change(c as u32, r as u32, 0, 0).await;
                    }
                    None => {
                        let _ = writer.close().await;
                        break;
                    }
                },
                Some(b) = replies.recv() => {
                    let _ = writer.data_bytes(b).await;
                }
                Some(ev) = term_events.recv() => {
                    let _ = app_tx.send(AppEvent::Term(id, ev)).await;
                }
                msg = reader.wait() => match msg {
                    Some(ChannelMsg::Data { data }) | Some(ChannelMsg::ExtendedData { data, .. }) => {
                        backend.process(&data);
                        mark_dirty();
                    }
                    Some(ChannelMsg::ExitStatus { exit_status: s }) => exit_status = Some(s),
                    Some(ChannelMsg::Close) | None => break,
                    Some(other) => debug!(?other, "channel msg diabaikan"),
                },
                _ = sleep_until(deadline.map(Instant::from_std).unwrap_or_else(Instant::now)), if deadline.is_some() => {
                    backend.flush_sync();
                    mark_dirty();
                }
            }
        }
        let _ = app_tx.send(AppEvent::Closed(id, exit_status)).await;
    });

    handle
}
