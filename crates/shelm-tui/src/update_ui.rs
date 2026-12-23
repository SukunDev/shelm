//! Dialog update (M22): cek versi baru (otomatis maks 1×/hari atau manual),
//! unduh + verifikasi, lalu pasang: binary diganti langsung (tar.gz) atau
//! package manager dijalankan di terminal (pacman/apt/dnf/zypper).

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::AtomicU64;
use std::time::Duration;

use crossterm::event::{KeyCode, KeyEvent};
use shelm_core::update::{InstallKind, Release, Version};
use tracing::debug;

use crate::app::{App, Modal};
use crate::session::AppEvent;
use crate::specs_ui::now_secs;
use crate::updater::{self, Prepared};

pub enum UpdState {
    Checking,
    UpToDate,
    Available,
    Downloading {
        progress: Arc<AtomicU64>,
        total: u64,
    },
    Installing,
    /// Terpasang; restart memakai binary di `exe`.
    Done {
        exe: PathBuf,
        version: Version,
    },
    Failed(String),
}

pub struct UpdatePanel {
    pub state: UpdState,
    /// Cara shelm dipasang (dideteksi di background).
    pub kind: Option<InstallKind>,
}

pub enum UpdateEvent {
    Checked {
        manual: bool,
        result: Result<Release, String>,
    },
    Kind(InstallKind),
    Downloaded(Result<Box<Prepared>, String>),
    Replaced(Result<(PathBuf, Version), String>),
}

/// Jeda sebelum cek otomatis, agar tidak memperlambat start.
const AUTO_DELAY: Duration = Duration::from_secs(3);

/// Interval tick cek update selama shelm terbuka. Build debug boleh
/// mempercepatnya lewat `SHELM_UPDATE_TICK_SECS` (pengujian).
pub(crate) fn update_tick_interval() -> Duration {
    #[cfg(debug_assertions)]
    if let Some(s) = std::env::var("SHELM_UPDATE_TICK_SECS")
        .ok()
        .and_then(|v| v.parse::<u64>().ok())
    {
        return Duration::from_secs(s.max(1));
    }
    Duration::from_secs(60 * 60)
}

impl App {
    /// Rilis yang lebih baru dari versi ini, dari cache.
    pub(crate) fn newer_release(&self) -> Option<&Release> {
        self.update_cache.newer_than(Version::current())
    }

    /// Dipanggil saat start dan tiap tick update (1 jam); request tetap
    /// maksimal sekali per 24 jam lewat `UpdateCache::due`.
    pub(crate) fn start_auto_check(&mut self) {
        if !self.settings.update_check || !self.update_cache.due(now_secs()) {
            return;
        }
        self.spawn_check(false);
    }

    fn spawn_check(&mut self, manual: bool) {
        // Satu cek pada satu waktu; hasil cek yang sedang berjalan juga
        // mengisi dialog yang menunggu.
        if self.update_inflight {
            return;
        }
        self.update_inflight = true;
        let tx = self.tx.clone();
        tokio::spawn(async move {
            if !manual {
                tokio::time::sleep(AUTO_DELAY).await;
            }
            let result = tokio::task::spawn_blocking(updater::fetch_latest)
                .await
                .map_err(|e| e.to_string())
                .and_then(|r| r.map_err(|e| format!("{e:#}")));
            let _ = tx
                .send(AppEvent::Update(UpdateEvent::Checked { manual, result }))
                .await;
        });
    }

    fn spawn_detect(&self) {
        let tx = self.tx.clone();
        let exe = self.exe_path.clone();
        tokio::spawn(async move {
            if let Ok(kind) =
                tokio::task::spawn_blocking(move || updater::detect_install(exe)).await
            {
                let _ = tx.send(AppEvent::Update(UpdateEvent::Kind(kind))).await;
            }
        });
    }

    fn panel_mut(&mut self) -> Option<&mut UpdatePanel> {
        match &mut self.modal {
            Some(Modal::Update(p)) => Some(p),
            _ => None,
        }
    }

    /// `U` di daftar host.
    pub(crate) fn open_update(&mut self) {
        let state = if self.newer_release().is_some() {
            UpdState::Available
        } else {
            self.spawn_check(true);
            UpdState::Checking
        };
        self.modal = Some(Modal::Update(UpdatePanel { state, kind: None }));
        self.spawn_detect();
    }

    pub(crate) fn on_update_event(&mut self, ev: UpdateEvent) {
        match ev {
            UpdateEvent::Checked { manual, result } => {
                self.update_inflight = false;
                let known = self.newer_release().map(|r| r.version);
                match result {
                    Ok(r) => {
                        self.update_cache.checked_at = now_secs();
                        self.update_cache.latest = Some(r);
                        if let Err(e) = self.update_cache.save(&self.paths.update_file()) {
                            debug!("gagal menyimpan update.json: {e:#}");
                        }
                    }
                    Err(e) => {
                        debug!(manual, error = %e, "cek update gagal");
                        // Dialog yang menunggu (cek manual, atau cek otomatis
                        // yang kebetulan sedang berjalan) menampilkan gagalnya.
                        if let Some(p) = self.panel_mut()
                            && (manual || matches!(p.state, UpdState::Checking))
                        {
                            p.state = UpdState::Failed(format!("Failed to check for updates: {e}"));
                        }
                        return;
                    }
                }
                let found = self.newer_release().map(|r| r.version);
                let newer = found.is_some();
                // Cek otomatis menemukan versi baru: beri tahu cara memasangnya.
                if !manual
                    && let Some(v) = found.filter(|v| Some(*v) != known)
                    && self.modal.is_none()
                {
                    // Sebut tombol yang berlaku di layar saat ini.
                    let key = match self.view {
                        crate::app::View::Hosts => "U",
                        crate::app::View::Tab(_) => "^a U",
                    };
                    self.flash(
                        format!("shelm {v} is available · press {key} to update"),
                        false,
                    );
                }
                if let Some(p) = self.panel_mut()
                    && matches!(p.state, UpdState::Checking)
                {
                    p.state = if newer {
                        UpdState::Available
                    } else {
                        UpdState::UpToDate
                    };
                }
            }
            UpdateEvent::Kind(k) => {
                if let Some(p) = self.panel_mut() {
                    p.kind = Some(k);
                }
            }
            UpdateEvent::Downloaded(Err(e)) => {
                if let Some(p) = self.panel_mut() {
                    p.state = UpdState::Failed(format!("Failed to update: {e}"));
                }
            }
            UpdateEvent::Downloaded(Ok(prep)) => {
                if let Some(p) = self.panel_mut() {
                    p.state = UpdState::Installing;
                }
                if prep.kind == InstallKind::Tarball {
                    let tx = self.tx.clone();
                    let exe = self.exe_path.clone();
                    tokio::spawn(async move {
                        let res = tokio::task::spawn_blocking(move || {
                            let exe =
                                exe.ok_or_else(|| anyhow::anyhow!("shelm binary not found"))?;
                            let bin = updater::extract_binary(&prep.file)?;
                            updater::replace_binary(&exe, &bin)?;
                            Ok::<_, anyhow::Error>((exe, prep.release.version))
                        })
                        .await
                        .map_err(|e| e.to_string())
                        .and_then(|r| r.map_err(|e| format!("{e:#}")));
                        let _ = tx.send(AppEvent::Update(UpdateEvent::Replaced(res))).await;
                    });
                } else {
                    // Package manager dijalankan oleh loop utama di terminal
                    // (seperti $EDITOR), lalu `finish_install` dipanggil.
                    self.pending_install = Some(prep);
                }
            }
            UpdateEvent::Replaced(res) => {
                if let Some(p) = self.panel_mut() {
                    p.state = match res {
                        Ok((exe, version)) => UpdState::Done { exe, version },
                        Err(e) => UpdState::Failed(format!("Failed to update: {e}")),
                    };
                }
            }
        }
    }

    /// Package manager selesai.
    pub(crate) fn finish_install(
        &mut self,
        prep: &Prepared,
        status: std::io::Result<std::process::ExitStatus>,
    ) {
        let version = prep.release.version;
        let tool = prep.kind.tool().unwrap_or("the package manager");
        // Path dicatat saat start: setelah paket terpasang, binary yang lama
        // sudah dihapus sehingga current_exe() tidak bisa dipakai lagi.
        let state = match status {
            Ok(s) if s.success() => match self.exe_path.clone() {
                Some(exe) => UpdState::Done { exe, version },
                None => UpdState::Failed("Failed to update: shelm binary not found".into()),
            },
            Ok(s) => UpdState::Failed(match s.code() {
                Some(c) => format!("{tool} exited with code {c}"),
                None => format!("{tool} was interrupted"),
            }),
            Err(e) => UpdState::Failed(format!("Failed to run {tool}: {e}")),
        };
        match self.panel_mut() {
            Some(p) => p.state = state,
            None => {
                self.modal = Some(Modal::Update(UpdatePanel { state, kind: None }));
            }
        }
    }

    fn start_download(&mut self) {
        let (Some(release), Some(p)) = (self.newer_release().cloned(), self.panel_mut()) else {
            return;
        };
        let Some(kind) = p.kind.clone() else { return };
        let total = kind
            .asset_name(release.version)
            .and_then(|n| release.asset(&n).map(|a| a.size))
            .unwrap_or(0);
        let progress = Arc::new(AtomicU64::new(0));
        p.state = UpdState::Downloading {
            progress: progress.clone(),
            total,
        };
        let tx = self.tx.clone();
        tokio::spawn(async move {
            let res =
                tokio::task::spawn_blocking(move || updater::download(release, kind, progress))
                    .await
                    .map_err(|e| e.to_string())
                    .and_then(|r| r.map(Box::new).map_err(|e| format!("{e:#}")));
            let _ = tx
                .send(AppEvent::Update(UpdateEvent::Downloaded(res)))
                .await;
        });
    }

    fn toggle_auto_check(&mut self) {
        if self.settings_broken {
            self.flash(
                format!("Auto-check not changed: {}", crate::app::SETTINGS_BROKEN),
                true,
            );
            return;
        }
        let mut s = self.settings.clone();
        s.update_check = !s.update_check;
        match s.save(&self.paths.settings_file()) {
            Ok(()) => self.settings = s,
            Err(e) => self.flash(format!("Failed to save: {e:#}"), true),
        }
    }

    pub(crate) fn update_key(&mut self, k: KeyEvent) {
        let newer = self.newer_release().is_some();
        let Some(p) = self.panel_mut() else { return };
        let busy = matches!(p.state, UpdState::Downloading { .. } | UpdState::Installing);
        let can_update = can_update(p, newer);
        match (&p.state, k.code) {
            // Selama mengunduh / memasang, dialog tetap terbuka.
            _ if busy => {}
            (UpdState::Done { exe, .. }, KeyCode::Enter) => {
                self.restart_to = Some(exe.clone());
                self.quit = true;
            }
            (_, KeyCode::Esc | KeyCode::Char('q')) => self.modal = None,
            (_, KeyCode::Enter) if can_update => self.start_download(),
            (UpdState::Done { .. }, _) => {}
            (_, KeyCode::Char('c')) => {
                p.state = UpdState::Checking;
                self.spawn_check(true);
            }
            (_, KeyCode::Char('a')) => self.toggle_auto_check(),
            _ => {}
        }
    }
}

/// Perintah package manager untuk dijalankan di terminal.
pub(crate) fn install_command(prep: &Prepared) -> Option<Vec<String>> {
    prep.kind.install_command(&prep.file)
}

/// Bisa memulai (atau mengulang) update: ada versi baru dan cara pasangnya
/// otomatis.
pub(crate) fn can_update(p: &UpdatePanel, newer: bool) -> bool {
    newer
        && matches!(p.state, UpdState::Available | UpdState::Failed(_))
        && matches!(&p.kind, Some(k) if !matches!(k, InstallKind::Manual(_)))
}

/// Jalankan package manager di terminal (TUI sedang dijeda). Bila gagal,
/// tunggu Enter agar pesan error-nya sempat dibaca sebelum TUI kembali.
pub(crate) fn spawn_install(argv: Vec<String>, tool: &'static str) -> crate::edit::EditorRun {
    let mut cmd = tokio::process::Command::new(&argv[0]);
    cmd.args(&argv[1..]);
    Box::pin(async move {
        let status = cmd.status().await?;
        if !status.success() {
            use tokio::io::AsyncBufReadExt;
            let msg = match status.code() {
                Some(c) => {
                    format!("\nshelm: {tool} exited with code {c}. Press Enter to return to shelm")
                }
                None => format!("\nshelm: {tool} was interrupted. Press Enter to return to shelm"),
            };
            println!("{msg}");
            let mut line = String::new();
            let _ = tokio::io::BufReader::new(tokio::io::stdin())
                .read_line(&mut line)
                .await;
        }
        Ok(status)
    })
}

/// Penjelasan di terminal sebelum package manager meminta password sudo.
pub(crate) fn print_install_banner(prep: &Prepared) {
    use std::io::Write;
    let cmd = install_command(prep).unwrap_or_default().join(" ");
    let tool = prep.kind.tool().unwrap_or("your package manager");
    let mut out = std::io::stdout();
    let _ = writeln!(
        out,
        "\nshelm: installing {} with {tool}. You return to shelm when it finishes.\n$ {cmd}\n",
        prep.release.version
    );
    let _ = out.flush();
}

impl App {
    /// Sedang mengunduh update (untuk redraw progress).
    pub(crate) fn update_downloading(&self) -> bool {
        matches!(
            &self.modal,
            Some(Modal::Update(UpdatePanel {
                state: UpdState::Downloading { .. } | UpdState::Installing,
                ..
            }))
        )
    }
}
