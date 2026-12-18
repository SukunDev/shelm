//! `workspaces.toml`: susunan tab dan split bernama yang bisa dibuka lagi
//! (M21). Layout ditulis sebagai teks ringkas agar mudah diedit tangan:
//!
//! - `0`: pane pertama saja
//! - `v(0, 1)`: kiri | kanan
//! - `h(0, 1)`: atas / bawah
//! - `v(0, h(1, 2))@60`: bagian pertama 60%
//!
//! Angka adalah indeks ke daftar `panes` tab itu.

use std::collections::BTreeMap;
use std::fmt;
use std::path::Path;

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

use crate::hosts::{slug, unique_id};

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct WorkspacesFile {
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub workspaces: BTreeMap<String, Workspace>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Workspace {
    pub name: String,
    pub tabs: Vec<WsTab>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct WsTab {
    /// Layout ringkas, lihat dokumentasi modul.
    pub layout: String,
    pub panes: Vec<WsPane>,
}

impl Default for WsTab {
    fn default() -> Self {
        Self {
            layout: "0".into(),
            panes: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct WsPane {
    /// Id host di hosts.toml.
    pub host: String,
    /// Pane SFTP (bukan terminal).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub sftp: bool,
    /// Folder awal shell.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cwd: Option<String>,
    /// Folder awal panel lokal dan remote (pane SFTP).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub local: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub remote: Option<String>,
}

const HEADER: &str = "# shelm workspaces: saved tabs and splits, opened with w (or ^a W).\n\
# layout: 0 = pane 0 only, v(0, 1) = left | right, h(0, 1) = top / bottom,\n\
# v(0, 1)@60 = first part takes 60%. Numbers point to the tab's panes, from 0.\n\
# host = id from hosts.toml · cwd = start folder of the shell\n\
# sftp = true for an SFTP pane · local / remote = start folder of each panel\n\n";

impl WorkspacesFile {
    pub fn load(path: &Path) -> Result<Self> {
        match std::fs::read_to_string(path) {
            Ok(s) => {
                toml::from_str(&s).with_context(|| format!("failed to parse {}", path.display()))
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(e).with_context(|| format!("failed to read {}", path.display())),
        }
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        crate::persist::save_toml(path, self, HEADER)
    }

    pub fn new_id(&self, name: &str) -> String {
        unique_id(&slug(name), |c| self.workspaces.contains_key(c))
    }
}

impl Workspace {
    pub fn pane_count(&self) -> usize {
        self.tabs.iter().map(|t| t.panes.len()).sum()
    }
}

/// Pohon layout hasil parse.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Layout {
    Pane(usize),
    Split {
        /// `true` = kiri | kanan (`v`).
        vertical: bool,
        /// Bagian pertama dalam persen (5–95).
        pct: u8,
        a: Box<Layout>,
        b: Box<Layout>,
    },
}

impl Layout {
    /// Indeks pane dari kiri/atas ke kanan/bawah.
    pub fn panes(&self) -> Vec<usize> {
        match self {
            Layout::Pane(i) => vec![*i],
            Layout::Split { a, b, .. } => {
                let mut v = a.panes();
                v.extend(b.panes());
                v
            }
        }
    }
}

impl fmt::Display for Layout {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Layout::Pane(i) => write!(f, "{i}"),
            Layout::Split {
                vertical,
                pct,
                a,
                b,
            } => {
                write!(f, "{}({a}, {b})", if *vertical { 'v' } else { 'h' })?;
                if *pct != 50 {
                    write!(f, "@{pct}")?;
                }
                Ok(())
            }
        }
    }
}

/// Parse layout ringkas. `panes` = jumlah pane tab itu (untuk cek indeks).
pub fn parse_layout(s: &str, panes: usize) -> Result<Layout, String> {
    let chars: Vec<char> = s.chars().collect();
    let mut pos = 0;
    let layout = parse_node(&chars, &mut pos)?;
    skip_ws(&chars, &mut pos);
    if pos != chars.len() {
        return Err(format!(
            "unexpected \"{}\"",
            chars[pos..].iter().collect::<String>()
        ));
    }
    let used = layout.panes();
    if let Some(i) = used.iter().find(|&&i| i >= panes) {
        return Err(match panes {
            0 => format!("pane {i} does not exist (tab has no panes)"),
            1 => format!("pane {i} does not exist (tab has pane 0)"),
            n => format!("pane {i} does not exist (tab has panes 0–{})", n - 1),
        });
    }
    let mut seen = used.clone();
    seen.sort_unstable();
    seen.dedup();
    if seen.len() != used.len() {
        return Err("a pane is used more than once".into());
    }
    Ok(layout)
}

/// Spasi boleh di antara token, tetapi tidak di dalam angka.
fn skip_ws(c: &[char], pos: &mut usize) {
    while c.get(*pos).is_some_and(|x| x.is_whitespace()) {
        *pos += 1;
    }
}

fn parse_node(c: &[char], pos: &mut usize) -> Result<Layout, String> {
    skip_ws(c, pos);
    match c.get(*pos) {
        Some(d) if d.is_ascii_digit() => {
            let start = *pos;
            while c.get(*pos).is_some_and(|d| d.is_ascii_digit()) {
                *pos += 1;
            }
            let n: String = c[start..*pos].iter().collect();
            n.parse()
                .map(Layout::Pane)
                .map_err(|_| format!("pane number \"{n}\" is too large"))
        }
        Some(&k @ ('v' | 'h' | 'V' | 'H')) => {
            *pos += 1;
            expect(c, pos, '(')?;
            let a = parse_node(c, pos)?;
            expect(c, pos, ',')?;
            let b = parse_node(c, pos)?;
            expect(c, pos, ')')?;
            let mut pct = 50;
            skip_ws(c, pos);
            if c.get(*pos) == Some(&'@') {
                *pos += 1;
                skip_ws(c, pos);
                let start = *pos;
                while c.get(*pos).is_some_and(|d| d.is_ascii_digit()) {
                    *pos += 1;
                }
                let n: String = c[start..*pos].iter().collect();
                if n.is_empty() {
                    return Err("split size missing after \"@\"".into());
                }
                pct = n
                    .parse::<u8>()
                    .ok()
                    .filter(|p| (5..=95).contains(p))
                    .ok_or_else(|| format!("split size must be 5–95, got \"{n}\""))?;
            }
            Ok(Layout::Split {
                vertical: k.eq_ignore_ascii_case(&'v'),
                pct,
                a: Box::new(a),
                b: Box::new(b),
            })
        }
        Some(x) => Err(format!("unexpected \"{x}\"")),
        None => Err("layout is incomplete".into()),
    }
}

fn expect(c: &[char], pos: &mut usize, want: char) -> Result<(), String> {
    skip_ws(c, pos);
    if c.get(*pos) == Some(&want) {
        *pos += 1;
        Ok(())
    } else {
        Err(match c.get(*pos) {
            Some(x) => format!("expected \"{want}\", found \"{x}\""),
            None => format!("expected \"{want}\""),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layout_roundtrip() {
        for s in ["0", "v(0, 1)", "h(0, v(1, 2))", "v(0, h(1, 2)@30)@60"] {
            let l = parse_layout(s, 3).unwrap();
            assert_eq!(l.to_string(), s, "{s}");
        }
        // Spasi bebas dan huruf besar diterima; rasio 50 tidak ditulis.
        let l = parse_layout(" V( 0 ,H(1,2) @50 ) ", 3).unwrap();
        assert_eq!(l.to_string(), "v(0, h(1, 2))");
        assert_eq!(l.panes(), [0, 1, 2]);
    }

    #[test]
    fn layout_errors_are_readable() {
        let err = |s: &str, n| parse_layout(s, n).unwrap_err();
        assert_eq!(
            err("v(0, 3)", 2),
            "pane 3 does not exist (tab has panes 0–1)"
        );
        assert_eq!(err("v(0, 1)@", 2), "split size missing after \"@\"");
        assert_eq!(
            err("99999999999999999999999", 1),
            "pane number \"99999999999999999999999\" is too large"
        );
        assert_eq!(err("v(0, 0)", 2), "a pane is used more than once");
        assert_eq!(err("v(0 1)", 2), "expected \",\", found \"1\"");
        assert_eq!(err("v(0, 1", 2), "expected \")\"");
        assert_eq!(err("v(0, 1)@99", 2), "split size must be 5–95, got \"99\"");
        assert_eq!(err("x", 1), "unexpected \"x\"");
        assert_eq!(err("0 1", 2), "unexpected \"1\"");
        assert_eq!(err("", 1), "layout is incomplete");
    }

    #[test]
    fn file_roundtrip_is_hand_editable() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("workspaces.toml");
        assert!(WorkspacesFile::load(&p).unwrap().workspaces.is_empty());
        let mut f = WorkspacesFile::default();
        f.workspaces.insert(
            f.new_id("Web stack"),
            Workspace {
                name: "Web stack".into(),
                tabs: vec![
                    WsTab {
                        layout: "v(0, 1)@60".into(),
                        panes: vec![
                            WsPane {
                                host: "web".into(),
                                cwd: Some("/srv/app".into()),
                                ..Default::default()
                            },
                            WsPane {
                                host: "web".into(),
                                sftp: true,
                                local: Some("~/Downloads".into()),
                                remote: Some("/var/www".into()),
                                ..Default::default()
                            },
                        ],
                    },
                    WsTab {
                        panes: vec![WsPane {
                            host: "db".into(),
                            ..Default::default()
                        }],
                        ..Default::default()
                    },
                ],
            },
        );
        f.save(&p).unwrap();
        let text = std::fs::read_to_string(&p).unwrap();
        assert!(text.starts_with("# shelm workspaces"), "{text}");
        assert!(text.lines().all(|l| l.chars().count() <= 80), "{text}");
        assert!(text.contains("[workspaces.web-stack]"), "{text}");
        assert!(text.contains("layout = \"v(0, 1)@60\""), "{text}");
        assert!(!text.contains("sftp = false"), "{text}");
        assert!(text.contains("remote = \"/var/www\""), "{text}");
        // Pane terminal tidak menulis local/remote.
        assert_eq!(text.matches("local = ").count(), 1, "{text}");
        let back = WorkspacesFile::load(&p).unwrap();
        assert_eq!(back, f);
        assert_eq!(back.workspaces["web-stack"].pane_count(), 3);
        // Tab tanpa layout memakai "0"; file lama tanpa local/remote terbaca.
        let t: WorkspacesFile =
            toml::from_str("[[workspaces.x.tabs]]\npanes = [{ host = \"a\", sftp = true }]\n")
                .unwrap();
        assert_eq!(t.workspaces["x"].tabs[0].layout, "0");
        assert_eq!(t.workspaces["x"].tabs[0].panes[0].remote, None);
    }
}
