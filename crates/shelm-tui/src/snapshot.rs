//! Snapshot sesi (*restore session*): tab, split, isi layar, dan folder
//! kerja disimpan ke `~/.local/state/shelm/session.json`, lalu dipulihkan
//! saat shelm dibuka. Sesi yang berakhir karena `exit` tidak disimpan.
//!
//! Folder kerja dilacak selama sesi hidup, dari sumber terkuat: OSC 7,
//! probe `/proc/<pid>/cwd` lewat penanda `LC_SHELM_PANE`, lalu judul jendela.

use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use shelm_term::{AlacrittyBackend, TerminalBackend};
use tokio::time::Instant;
use tracing::debug;

use crate::app::{App, View};
use crate::layout::{Node, PaneId, SplitDir};
use crate::reconnect::{Lost, Resume};
use crate::session::{AppEvent, Leftover};
use crate::spaces::{Space, SpaceId};
use crate::specs_ui::{ago, now_secs};
use crate::tabs::{CwdSource, Pane, PaneKind, PaneState, Tab};

/// Baris layar + history maksimum per pane.
const MAX_LINES: usize = 2000;
const VERSION: u32 = 1;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Snapshot {
    pub version: u32,
    pub saved_at: u64,
    pub active_tab: Option<usize>,
    pub tabs: Vec<TabSnap>,
    /// Workspace yang terbuka (M57). Kosong di file dari shelm < 0.9: semua
    /// tab masuk ke satu workspace.
    #[serde(default)]
    pub spaces: Vec<SpaceSnap>,
    /// Indeks workspace aktif di `spaces`.
    #[serde(default)]
    pub active_space: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SpaceSnap {
    pub name: String,
    /// Id di `workspaces.toml`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub saved: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct TabSnap {
    pub layout: NodeSnap,
    /// Indeks pane yang difokus.
    pub focus: usize,
    pub panes: Vec<PaneSnap>,
    /// Indeks workspace di `Snapshot::spaces`.
    #[serde(default)]
    pub space: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "t", rename_all = "lowercase")]
pub enum NodeSnap {
    Leaf {
        pane: usize,
    },
    Split {
        /// `true` = kiri | kanan.
        vertical: bool,
        ratio: u16,
        a: Box<NodeSnap>,
        b: Box<NodeSnap>,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct PaneSnap {
    /// Id host di hosts.toml.
    pub host: String,
    pub sftp: bool,
    pub cwd: Option<String>,
    /// Direktori panel lokal & remote (pane SFTP).
    pub sftp_paths: Option<[String; 2]>,
    pub cols: u16,
    pub rows: u16,
    /// Isi layar ber-SGR (pane terminal).
    pub screen: Option<String>,
    /// Status session log saat disimpan (M45). Status runtime ini terpisah
    /// dari setelan `log` di hosts.toml: `logging` = sedang merekam (juga yang
    /// dinyalakan manual dengan `^a g`), `log_off` = user mematikannya di pane
    /// ini walau host `log = true`.
    #[serde(default)]
    pub logging: bool,
    #[serde(default)]
    pub log_off: bool,
    /// File log yang sedang dipakai; log lanjutan menyebutnya di header.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub log_path: Option<String>,
}

fn node_snap(n: &Node, index: &HashMap<PaneId, usize>) -> Option<NodeSnap> {
    Some(match n {
        Node::Leaf(id) => NodeSnap::Leaf {
            pane: *index.get(id)?,
        },
        Node::Split { dir, ratio, a, b } => NodeSnap::Split {
            vertical: *dir == SplitDir::Vertical,
            ratio: *ratio,
            a: Box::new(node_snap(a, index)?),
            b: Box::new(node_snap(b, index)?),
        },
    })
}

/// Bangun ulang layout; pane yang tidak dipulihkan (`None`) dibuang.
fn node_from(s: &NodeSnap, ids: &[Option<PaneId>]) -> Option<Node> {
    match s {
        NodeSnap::Leaf { pane } => ids.get(*pane).copied().flatten().map(Node::Leaf),
        NodeSnap::Split {
            vertical,
            ratio,
            a,
            b,
        } => match (node_from(a, ids), node_from(b, ids)) {
            (Some(a), Some(b)) => Some(Node::Split {
                dir: if *vertical {
                    SplitDir::Vertical
                } else {
                    SplitDir::Horizontal
                },
                ratio: (*ratio).clamp(50, 950),
                a: Box::new(a),
                b: Box::new(b),
            }),
            (a, b) => a.or(b),
        },
    }
}

/// Pane ini ikut snapshot? Terminal/SFTP yang tidak berakhir karena `exit`.
fn restorable(p: &Pane) -> bool {
    matches!(p.kind, PaneKind::Terminal | PaneKind::Sftp)
        && match &p.state {
            PaneState::Connecting
            | PaneState::Live { .. }
            | PaneState::Sftp(_)
            | PaneState::Lost(_) => true,
            PaneState::Ended { restorable, .. } => *restorable,
            PaneState::Snippet(_) => false,
        }
}

fn backend_of(p: &Pane) -> Option<Arc<dyn TerminalBackend>> {
    match &p.state {
        PaneState::Live { session, .. } => Some(session.backend.clone()),
        PaneState::Lost(l) => match &l.resume {
            Resume::Terminal(Some(left)) => Some(left.backend.clone()),
            _ => None,
        },
        _ => None,
    }
}

/// `user@host: ~/dir` atau `user@host:/srv` → path.
pub(crate) fn title_cwd(title: &str) -> Option<String> {
    let at = title.find('@')?;
    let colon = at + title[at..].find(':')?;
    let path = title[colon + 1..].trim();
    (path.starts_with('/') || path.starts_with('~')).then(|| path.to_string())
}

/// Skrip probe folder kerja: `pid token cwd` untuk tiap proses milik user
/// yang membawa `LC_SHELM_PANE`. Tanpa kutip tunggal (dibungkus `sh -c '…'`).
const CWD_PROBE: &str = r#"for f in $(grep -l LC_SHELM_PANE= /proc/[0-9]*/environ 2>/dev/null); do d=${f%/environ}; t=$(tr "\0" "\n" < $f 2>/dev/null | grep "^LC_SHELM_PANE=" | cut -d= -f2); c=$(readlink $d/cwd 2>/dev/null); [ -n "$t" ] && [ -n "$c" ] && echo "${d#/proc/} $t $c"; done"#;

/// Parse keluaran probe: per token, ambil cwd dari pid terkecil (shell-nya,
/// bukan proses anak).
pub(crate) fn parse_cwd_probe(out: &str) -> Vec<(String, String)> {
    let mut best: HashMap<&str, (u64, &str)> = HashMap::new();
    for line in out.lines() {
        let mut it = line.splitn(3, ' ');
        let (Some(pid), Some(tok), Some(cwd)) = (it.next(), it.next(), it.next()) else {
            continue;
        };
        let Ok(pid) = pid.parse::<u64>() else {
            continue;
        };
        let e = best.entry(tok).or_insert((pid, cwd));
        if pid < e.0 {
            *e = (pid, cwd);
        }
    }
    best.into_iter()
        .map(|(t, (_, c))| (t.to_string(), c.to_string()))
        .collect()
}

fn restore_banner(age: u64) -> Vec<u8> {
    let when = ago(age);
    format!(
        "\x1b[0m\r\n\x1b[2m\u{2500}\u{2500} session restored \u{b7} saved {when} \u{2500}\u{2500}\x1b[0m\r\n"
    )
    .into_bytes()
}

impl App {
    /// Susun snapshot dari tab yang terbuka sekarang.
    pub(crate) fn build_snapshot(&mut self) -> Snapshot {
        let mut tabs = Vec::new();
        let mut active = None;
        let area = self.pane();
        for (ti, tab) in self.tabs.iter().enumerate() {
            let keep: Vec<&Pane> = tab.panes.iter().filter(|p| restorable(p)).collect();
            if keep.is_empty() {
                continue;
            }
            let mut layout = Some(tab.layout.clone());
            for p in &tab.panes {
                if !restorable(p) {
                    layout = layout.and_then(|l| l.remove(p.id));
                }
            }
            let index: HashMap<PaneId, usize> =
                keep.iter().enumerate().map(|(i, p)| (p.id, i)).collect();
            let Some(layout) = layout.and_then(|l| node_snap(&l, &index)) else {
                continue;
            };
            let rects = tab.rects(area);
            let mut panes = Vec::new();
            for p in &keep {
                let backend = backend_of(p);
                let (cols, rows) = backend.as_ref().map(|b| b.size()).unwrap_or_else(|| {
                    rects
                        .iter()
                        .find(|(id, _)| *id == p.id)
                        .map(|(_, r)| (r.width.max(2), r.height.max(1)))
                        .unwrap_or((area.width, area.height))
                });
                let screen = match p.kind {
                    PaneKind::Terminal => {
                        // Saat aplikasi layar penuh aktif, pakai dump terakhir.
                        if let Some(d) = backend.and_then(|b| b.dump_ansi(MAX_LINES)) {
                            self.screen_cache
                                .insert(p.id, String::from_utf8_lossy(&d).into_owned());
                        }
                        self.screen_cache.get(&p.id).cloned()
                    }
                    _ => None,
                };
                let sftp_paths = match &p.state {
                    PaneState::Sftp(v) => Some([v.panels[0].cwd.clone(), v.panels[1].cwd.clone()]),
                    PaneState::Lost(l) => match &l.resume {
                        Resume::Sftp(paths) => Some(paths.clone()),
                        _ => None,
                    },
                    _ => None,
                };
                let log_path = p
                    .log
                    .lock()
                    .ok()
                    .and_then(|g| g.as_ref().map(|l| l.path().display().to_string()));
                panes.push(PaneSnap {
                    host: p.source.id().to_string(),
                    sftp: p.kind == PaneKind::Sftp,
                    cwd: p.cwd.clone(),
                    sftp_paths,
                    cols,
                    rows,
                    screen,
                    // Pane yang masih menunggu sambung ulang tetap dianggap
                    // merekam bila log lamanya belum dimulai lagi.
                    logging: log_path.is_some() || p.log_resume.is_some(),
                    log_off: p.log_off,
                    log_path: log_path.or_else(|| p.log_resume.clone().filter(|s| !s.is_empty())),
                });
            }
            if self.view == View::Tab(ti) {
                active = Some(tabs.len());
            }
            let focus = index.get(&tab.focus).copied().unwrap_or(0);
            tabs.push(TabSnap {
                layout,
                focus,
                panes,
                space: self
                    .spaces
                    .iter()
                    .position(|s| s.id == tab.space)
                    .unwrap_or(0),
            });
        }
        // Cache layar pane yang sudah tidak ada dibuang.
        let alive: Vec<PaneId> = self
            .tabs
            .iter()
            .flat_map(|t| &t.panes)
            .map(|p| p.id)
            .collect();
        self.screen_cache.retain(|id, _| alive.contains(id));
        Snapshot {
            version: VERSION,
            saved_at: now_secs(),
            active_tab: active,
            tabs,
            spaces: self
                .spaces
                .iter()
                .map(|s| SpaceSnap {
                    name: s.name.clone(),
                    saved: s.saved.clone(),
                })
                .collect(),
            active_space: self.space_index(),
        }
    }

    /// Tulis snapshot bila berubah sejak tulisan terakhir. Snapshot kosong
    /// menghapus file.
    pub(crate) fn save_snapshot(&mut self) {
        let mut snap = self.build_snapshot();
        let path = self.paths.session_file();
        if snap.tabs.is_empty() {
            if self.snapshot_hash != Some(0) {
                let _ = std::fs::remove_file(&path);
                self.snapshot_hash = Some(0);
            }
            return;
        }
        let saved_at = std::mem::take(&mut snap.saved_at);
        let Ok(body) = serde_json::to_vec(&snap) else {
            return;
        };
        let mut h = DefaultHasher::new();
        body.hash(&mut h);
        let hash = h.finish() | 1;
        if self.snapshot_hash == Some(hash) {
            return;
        }
        snap.saved_at = saved_at;
        let Ok(body) = serde_json::to_vec(&snap) else {
            return;
        };
        match shelm_core::persist::write_private_atomic(&path, &[&body]) {
            Ok(()) => self.snapshot_hash = Some(hash),
            Err(e) => debug!("gagal menyimpan snapshot: {e:#}"),
        }
    }

    /// Keluar sambil membuang snapshot (`b` di dialog keluar).
    pub(crate) fn discard_snapshot(&mut self) {
        let _ = std::fs::remove_file(self.paths.session_file());
        self.snapshot_hash = Some(0);
    }

    /// Pulihkan snapshot saat shelm dibuka. Pane disambung lewat mesin
    /// sambung ulang (satu login per host).
    pub(crate) fn restore_session(&mut self) {
        let Ok(bytes) = std::fs::read(self.paths.session_file()) else {
            return;
        };
        let snap: Snapshot = match serde_json::from_slice(&bytes) {
            Ok(s) => s,
            Err(e) => {
                debug!("snapshot tidak bisa dibaca: {e}");
                return;
            }
        };
        let now = Instant::now();
        let age = now_secs().saturating_sub(snap.saved_at);
        let mut skipped = 0;
        let mut active = None;
        if !snap.spaces.is_empty() {
            self.spaces = snap
                .spaces
                .iter()
                .zip(0..)
                .map(|(s, id)| Space::new(id, &s.name, s.saved.clone()))
                .collect();
        }
        let active_space = snap.active_space.min(self.spaces.len() - 1) as SpaceId;
        for (si, ts) in snap.tabs.iter().enumerate() {
            let mut ids: Vec<Option<PaneId>> = Vec::new();
            let mut panes = Vec::new();
            for ps in &ts.panes {
                let Some(entry) = self
                    .list
                    .entries
                    .iter()
                    .find(|e| e.source.id() == ps.host)
                    .cloned()
                else {
                    skipped += 1;
                    ids.push(None);
                    continue;
                };
                let id = self.new_pane_id();
                let kind = if ps.sftp {
                    PaneKind::Sftp
                } else {
                    PaneKind::Terminal
                };
                let mut pane = Pane::new(id, &entry, kind);
                // Session log (M45): lanjutkan rekaman ke file baru.
                pane.log_off = ps.log_off;
                if ps.logging && kind == PaneKind::Terminal {
                    pane.log_resume = Some(ps.log_path.clone().unwrap_or_default());
                }
                if let Some(cwd) = &ps.cwd {
                    pane.set_cwd(cwd.clone(), CwdSource::Restored);
                }
                let resume = match kind {
                    PaneKind::Terminal => {
                        let (b, chans) = AlacrittyBackend::new(ps.cols.max(2), ps.rows.max(1));
                        if let Some(screen) = &ps.screen {
                            b.process(screen.as_bytes());
                        }
                        b.process(&restore_banner(age));
                        Resume::Terminal(Some(Leftover::new(Arc::new(b), chans)))
                    }
                    _ => match &ps.sftp_paths {
                        Some(p) => Resume::Sftp(p.clone()),
                        None => Resume::Terminal(None),
                    },
                };
                let mut h = DefaultHasher::new();
                ps.host.hash(&mut h);
                pane.state = PaneState::Lost(Box::new(Lost::restored(
                    h.finish() as usize,
                    resume,
                    now,
                    "Restoring last session",
                )));
                ids.push(Some(id));
                panes.push(pane);
            }
            let Some(layout) = node_from(&ts.layout, &ids) else {
                continue;
            };
            let focus = ids
                .get(ts.focus)
                .copied()
                .flatten()
                .unwrap_or_else(|| layout.panes()[0]);
            if snap.active_tab == Some(si) {
                active = Some(self.tabs.len());
            }
            let mut tab = Tab::new(panes.remove(0));
            tab.panes.extend(panes);
            tab.layout = layout;
            tab.focus = focus;
            tab.space = ts.space.min(self.spaces.len() - 1) as SpaceId;
            self.tabs.push(tab);
        }
        if self.tabs.is_empty() {
            self.spaces = vec![Space::main()];
            return;
        }
        // Tab yang dilihat terakhir, atau tab pertama workspace aktif (saat
        // shelm ditutup dari daftar host).
        let ti = active
            .or_else(|| self.tabs.iter().position(|t| t.space == active_space))
            .unwrap_or(0);
        self.show_tab(ti);
        self.relayout();
        if skipped > 0 {
            self.flash(
                format!(
                    "{} skipped: host was deleted",
                    crate::plural(skipped, "pane", "")
                ),
                true,
            );
        }
    }

    /// Probe folder kerja shell lewat `/proc` untuk tiap koneksi yang punya
    /// pane terminal hidup tanpa OSC 7.
    pub(crate) fn cwd_probe_tick(&mut self) {
        let mut conns: HashMap<usize, Arc<shelm_ssh::Connection>> = HashMap::new();
        for p in self.tabs.iter().flat_map(|t| &t.panes) {
            if p.kind != PaneKind::Terminal || p.cwd_src == CwdSource::Osc7 {
                continue;
            }
            if let PaneState::Live { conn, .. } = &p.state {
                conns.insert(Arc::as_ptr(conn) as usize, conn.clone());
            }
        }
        for (key, conn) in conns {
            if !self.cwd_inflight.insert(key) {
                continue;
            }
            let tx = self.tx.clone();
            tokio::spawn(async move {
                let out = Arc::new(Mutex::new(Vec::new()));
                let cmd = format!("sh -c '{CWD_PROBE}'");
                let _ = tokio::time::timeout(
                    Duration::from_secs(5),
                    shelm_ssh::exec::exec(&conn, &cmd, out.clone()),
                )
                .await;
                drop(conn);
                let text = out
                    .lock()
                    .map(|o| String::from_utf8_lossy(&o).into_owned())
                    .unwrap_or_default();
                let _ = tx.send(AppEvent::Cwds(key, parse_cwd_probe(&text))).await;
            });
        }
    }

    pub(crate) fn on_cwds(&mut self, key: usize, found: Vec<(String, String)>) {
        self.cwd_inflight.remove(&key);
        for (token, cwd) in found {
            if let Some(p) = self
                .tabs
                .iter_mut()
                .flat_map(|t| &mut t.panes)
                .find(|p| p.token == token)
            {
                p.set_cwd(cwd, CwdSource::Probe);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn log_state_is_optional_in_old_snapshots() {
        // Snapshot dari versi sebelum M45 tidak punya field log.
        let old = r#"{"host":"web","sftp":false,"cwd":null,"sftp_paths":null,"cols":80,"rows":24,"screen":null}"#;
        let p: PaneSnap = serde_json::from_str(old).unwrap();
        assert!(!p.logging && !p.log_off && p.log_path.is_none());
        let p = PaneSnap {
            logging: true,
            log_path: Some("/l/a.log".into()),
            ..p
        };
        let back: PaneSnap = serde_json::from_str(&serde_json::to_string(&p).unwrap()).unwrap();
        assert_eq!(back, p);
    }

    #[test]
    fn title_paths() {
        assert_eq!(title_cwd("deploy@web1: ~/app").as_deref(), Some("~/app"));
        assert_eq!(title_cwd("root@db:/var/lib").as_deref(), Some("/var/lib"));
        assert_eq!(title_cwd("vim README.md"), None);
        assert_eq!(title_cwd("a@b: htop"), None);
    }

    #[test]
    fn probe_picks_lowest_pid_per_token() {
        let out = "812 aaaa /home/u/src\n900 aaaa /tmp\n77 bbbb /srv/my dir\nrusak\nx y z\n";
        let mut got = parse_cwd_probe(out);
        got.sort();
        assert_eq!(
            got,
            vec![
                ("aaaa".into(), "/home/u/src".into()),
                ("bbbb".into(), "/srv/my dir".into())
            ]
        );
        assert!(!CWD_PROBE.contains('\''));
    }

    #[test]
    fn layout_roundtrip_and_prune() {
        let mut n = Node::Leaf(10);
        n.split(10, SplitDir::Vertical, 20);
        n.split(20, SplitDir::Horizontal, 30);
        let index: HashMap<PaneId, usize> = [(10, 0), (20, 1), (30, 2)].into();
        let s = node_snap(&n, &index).unwrap();
        let back = node_from(&s, &[Some(1), Some(2), Some(3)]).unwrap();
        assert_eq!(back.panes(), vec![1, 2, 3]);
        // Pane tengah hilang (host dihapus): split runtuh.
        let pruned = node_from(&s, &[Some(1), None, Some(3)]).unwrap();
        assert_eq!(pruned.panes(), vec![1, 3]);
        assert!(node_from(&s, &[None, None, None]).is_none());
    }
}
