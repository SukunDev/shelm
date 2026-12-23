//! Session task: satu per terminal. Memompa data antara channel SSH dan emulator.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use shelm_ssh::{ChannelMsg, Connection, ShellChannel};
use shelm_term::{TermEvent, TerminalBackend};
use std::time::Duration;
use tokio::sync::mpsc::{self, UnboundedReceiver};

use tokio::time::{Instant, sleep_until};

use crate::session_log::{LogSlot, flush as flush_log};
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
    /// Channel tertutup. Berisi exit status bila server mengirimnya, dan
    /// `true` bila channel hilang tanpa ditutup server (koneksi putus).
    Closed(PaneId, Option<u32>, bool),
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
    /// Koneksi SSH baru ke host (id hosts.toml) berhasil dibuat.
    ConnUp(String, std::sync::Weak<Connection>),
    /// Hasil probe folder kerja (kunci koneksi, (token, cwd)).
    Cwds(usize, Vec<(String, String)>),
    /// Hasil pengambilan specs VPS.
    Specs(String, Box<shelm_core::HostSpecs>),
    /// Langkah update shelm (M22).
    Update(crate::update_ui::UpdateEvent),
    /// Sampel monitoring live (M20).
    Live(String, Result<shelm_core::specs::LiveSample, String>),
    /// Hasil derivasi dua kunci untuk ganti master password.
    VaultRekey(Result<crate::vault_pw::RekeyKeys, String>),
    /// Hasil operasi keyring OS (M43).
    Keyring(crate::keyring_ui::KeyringEvent),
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

/// Channel keluaran emulator: balasan ke remote dan event (judul, clipboard).
pub type BackendChannels = (UnboundedReceiver<Vec<u8>>, UnboundedReceiver<TermEvent>);

/// Sisa sesi yang sudah berakhir: emulator (berisi scrollback) dan
/// channel-nya, agar bisa dipakai lagi saat sambung ulang.
#[derive(Clone)]
pub struct Leftover {
    pub backend: Arc<dyn TerminalBackend>,
    chans: Arc<Mutex<Option<BackendChannels>>>,
    /// Jangan tulis banner "tersambung ulang" (sudah ada banner pemulihan).
    pub quiet: bool,
}

impl Leftover {
    /// Emulator baru (mis. hasil pemulihan snapshot) beserta channel-nya.
    pub fn new(backend: Arc<dyn TerminalBackend>, chans: BackendChannels) -> Self {
        Self {
            backend,
            chans: Arc::new(Mutex::new(Some(chans))),
            quiet: true,
        }
    }

    /// Ambil channel emulator; `None` bila sudah diambil.
    pub fn take(&self) -> Option<BackendChannels> {
        self.chans.lock().unwrap().take()
    }
}

/// Pegangan UI ke sebuah session.
pub struct SessionHandle {
    pub backend: Arc<dyn TerminalBackend>,
    cmd_tx: mpsc::UnboundedSender<SessionCmd>,
    dirty: Arc<AtomicBool>,
    /// Diisi task sesi saat berakhir.
    chans: Arc<Mutex<Option<BackendChannels>>>,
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

    /// Emulator dan channel-nya untuk dipakai lagi (setelah sesi berakhir).
    pub fn leftover(&self) -> Leftover {
        Leftover {
            backend: self.backend.clone(),
            chans: self.chans.clone(),
            quiet: false,
        }
    }
}

pub fn spawn_session(
    id: PaneId,
    backend: Arc<dyn TerminalBackend>,
    shell: ShellChannel,
    (mut replies, mut term_events): BackendChannels,
    app_tx: mpsc::Sender<AppEvent>,
    log: LogSlot,
) -> SessionHandle {
    let (cmd_tx, mut cmd_rx) = mpsc::unbounded_channel();
    let dirty = Arc::new(AtomicBool::new(false));
    let chans = Arc::new(Mutex::new(None));
    let handle = SessionHandle {
        backend: backend.clone(),
        cmd_tx,
        dirty: dirty.clone(),
        chans: chans.clone(),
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
        let mut lost = false;
        // Flush session log ke disk paling lambat tiap detik.
        let mut log_tick = tokio::time::interval(Duration::from_secs(1));
        log_tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);

        loop {
            let deadline = backend.sync_deadline();
            tokio::select! {
                biased;
                cmd = cmd_rx.recv() => match cmd {
                    Some(SessionCmd::Input(b)) => {
                        if let Err(e) = writer.data_bytes(b).await {
                            warn!(error = %e, "gagal menulis ke channel");
                            lost = true;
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
                        crate::session_log::process_and_record(&*backend, &log, &data);
                        mark_dirty();
                    }
                    Some(ChannelMsg::ExitStatus { exit_status: s }) => exit_status = Some(s),
                    Some(ChannelMsg::Close) => break,
                    None => {
                        lost = true;
                        break;
                    }
                    Some(other) => debug!(?other, "channel msg diabaikan"),
                },
                _ = sleep_until(deadline.map(Instant::from_std).unwrap_or_else(Instant::now)), if deadline.is_some() => {
                    backend.flush_sync();
                    mark_dirty();
                }
                _ = log_tick.tick() => flush_log(&log),
            }
        }
        flush_log(&log);
        *chans.lock().unwrap() = Some((replies, term_events));
        let _ = app_tx.send(AppEvent::Closed(id, exit_status, lost)).await;
    });

    handle
}
