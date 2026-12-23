//! `snippets.toml`: perintah / script tersimpan.

use std::collections::BTreeMap;
use std::path::Path;

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

use crate::hosts::{slug, unique_id};

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Snippet {
    pub name: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
    /// Script shell; boleh beberapa baris.
    pub script: String,
    /// Target default untuk "jalankan di banyak host" (id host shelm).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub hosts: Vec<String>,
    /// Folder di panel snippet (M37), mis. `docker` atau `db/backup`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub folder: Option<String>,
}

impl Snippet {
    /// Folder yang sudah dirapikan: tanpa `/` di ujung, kosong = `None`.
    pub fn folder(&self) -> Option<&str> {
        self.folder
            .as_deref()
            .map(|f| f.trim().trim_matches('/'))
            .filter(|f| !f.is_empty())
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SnippetsFile {
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub snippets: BTreeMap<String, Snippet>,
}

const HEADER: &str = "# shelm snippets. script may span multiple lines (\"\"\"...\"\"\").\n\n";

/// Pola perintah berisiko bawaan (M48): snippet yang memuatnya minta
/// konfirmasi sebelum dijalankan. Bisa diganti lewat `risky_commands` di
/// `settings.toml`.
pub const DEFAULT_RISKY: &[&str] = &[
    "rm -rf",
    "rm -fr",
    "rm -r",
    "dd",
    "mkfs",
    "wipefs",
    "fdisk",
    "parted",
    "shred",
    "reboot",
    "shutdown",
    "poweroff",
    "halt",
    "init 0",
    "init 6",
    "kill -9 -1",
    "chmod -R 777",
    "chown -R",
    "iptables -F",
    "drop database",
    "drop table",
    "truncate table",
    ":(){",
];

/// Pola berisiko yang muncul di `script`, urut seperti `patterns`, tanpa
/// duplikat. Pencocokan tanpa beda huruf besar, spasi beruntun dianggap satu,
/// dan pola harus berdiri sebagai kata (`dd` tidak cocok dengan `add`,
/// `reboot` tidak cocok dengan `rebooted`).
pub fn risky_hits<S: AsRef<str>>(script: &str, patterns: &[S]) -> Vec<String> {
    let norm = |s: &str| {
        s.split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .to_lowercase()
    };
    let text = norm(script);
    let word = |c: Option<char>| c.is_some_and(|c| c.is_alphanumeric() || c == '_');
    let mut out: Vec<String> = Vec::new();
    for p in patterns {
        let pat = norm(p.as_ref());
        if pat.is_empty() || out.contains(&pat) {
            continue;
        }
        let first_word = pat
            .chars()
            .next()
            .is_some_and(|c| c.is_alphanumeric() || c == '_');
        let last_word = pat
            .chars()
            .last()
            .is_some_and(|c| c.is_alphanumeric() || c == '_');
        let hit = text.match_indices(&pat).any(|(i, _)| {
            let before = text[..i].chars().last();
            let after = text[i + pat.len()..].chars().next();
            !(first_word && word(before)) && !(last_word && word(after))
        });
        if hit {
            out.push(pat);
        }
    }
    out
}

/// Script → teks untuk diketik ke terminal: baris dipisah CR, tanpa CR akhir.
pub fn typed(script: &str) -> String {
    script
        .trim_end_matches(['\n', '\r'])
        .replace("\r\n", "\n")
        .replace('\n', "\r")
}

/// Nilai variabel terakhir per snippet, untuk isian awal form variabel.
/// Disimpan di `~/.local/state/shelm/snippet-vars.json` (state, bukan config).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SnippetVarsFile {
    /// Id snippet → (nama variabel → nilai).
    #[serde(default)]
    pub snippets: BTreeMap<String, BTreeMap<String, String>>,
    /// Folder yang dilipat di panel snippet (M37).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub collapsed: Vec<String>,
}

impl SnippetVarsFile {
    /// File yang tidak ada atau rusak menghasilkan data kosong.
    pub fn load(path: &Path) -> Self {
        std::fs::read(path)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        let body = serde_json::to_vec_pretty(self)?;
        crate::persist::write_private_atomic(path, &[&body])
            .context("failed to save snippet-vars.json")
    }
}

impl SnippetsFile {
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
        unique_id(&slug(name), |c| self.snippets.contains_key(c))
    }
}

/// Variabel snippet: `{{nama}}` atau `{{nama:default}}`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Var {
    pub name: String,
    pub default: Option<String>,
}

/// Satu kemunculan `{{...}}` yang valid di script: rentang byte dan isinya.
struct Placeholder<'a> {
    start: usize,
    end: usize,
    name: &'a str,
    default: Option<&'a str>,
}

fn valid_name(n: &str) -> bool {
    !n.is_empty()
        && n.chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

/// Semua placeholder valid, urut posisi. Pola lain seperti `{{.Names}}`
/// (template docker/Go) bukan variabel dan dibiarkan apa adanya.
fn placeholders(script: &str) -> Vec<Placeholder<'_>> {
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(rel) = script[from..].find("{{") {
        let start = from + rel;
        let Some(close) = script[start + 2..].find("}}") else {
            break;
        };
        let body = &script[start + 2..start + 2 + close];
        let end = start + 2 + close + 2;
        let (name, default) = match body.split_once(':') {
            Some((n, d)) => (n.trim(), Some(d)),
            None => (body.trim(), None),
        };
        if valid_name(name) && !body.contains('\n') {
            out.push(Placeholder {
                start,
                end,
                name,
                default,
            });
            from = end;
        } else {
            from = start + 2;
        }
    }
    out
}

impl Snippet {
    /// Teks untuk ditempel ke terminal: baris-baris dipisah CR, tanpa CR akhir.
    pub fn as_typed(&self) -> String {
        typed(&self.script)
    }

    /// Variabel di script, urut kemunculan pertama, tanpa duplikat. Default
    /// diambil dari kemunculan pertama yang menyebutnya.
    pub fn vars(&self) -> Vec<Var> {
        let mut out: Vec<Var> = Vec::new();
        for p in placeholders(&self.script) {
            match out.iter_mut().find(|v| v.name == p.name) {
                Some(v) => {
                    if v.default.is_none() {
                        v.default = p.default.map(str::to_string);
                    }
                }
                None => out.push(Var {
                    name: p.name.to_string(),
                    default: p.default.map(str::to_string),
                }),
            }
        }
        out
    }

    /// Script dengan semua variabel diganti nilainya. Variabel tanpa nilai
    /// memakai default-nya (dari kemunculan mana pun); bila tidak ada juga,
    /// placeholder dibiarkan.
    pub fn render(&self, values: &BTreeMap<String, String>) -> String {
        let vars = self.vars();
        let default = |name: &str| {
            vars.iter()
                .find(|v| v.name == name)
                .and_then(|v| v.default.as_deref())
        };
        let mut out = String::with_capacity(self.script.len());
        let mut last = 0;
        for p in placeholders(&self.script) {
            out.push_str(&self.script[last..p.start]);
            match values
                .get(p.name)
                .map(String::as_str)
                .or_else(|| default(p.name))
            {
                Some(v) => out.push_str(v),
                None => out.push_str(&self.script[p.start..p.end]),
            }
            last = p.end;
        }
        out.push_str(&self.script[last..]);
        out
    }

    /// Ringkasan satu baris untuk daftar.
    pub fn preview(&self) -> String {
        let first = self
            .script
            .lines()
            .find(|l| !l.trim().is_empty())
            .unwrap_or("")
            .trim();
        let more = self.script.trim().lines().count() > 1;
        if more {
            format!("{first} …")
        } else {
            first.to_string()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_typed_and_preview() {
        let f: SnippetsFile = toml::from_str(
            r#"
[snippets.update]
name = "Update sistem"
tags = ["maintenance"]
script = """
sudo apt update
sudo apt -y upgrade
"""
hosts = ["web-prod"]

[snippets.disk]
name = "Cek disk"
script = "df -h /"
"#,
        )
        .unwrap();
        let u = &f.snippets["update"];
        assert_eq!(u.as_typed(), "sudo apt update\rsudo apt -y upgrade");
        assert_eq!(u.preview(), "sudo apt update …");
        assert_eq!(f.snippets["disk"].preview(), "df -h /");
        assert_eq!(f.new_id("Cek disk"), "cek-disk");
    }

    fn sn(script: &str) -> Snippet {
        Snippet {
            script: script.into(),
            ..Default::default()
        }
    }

    fn var(name: &str, default: Option<&str>) -> Var {
        Var {
            name: name.into(),
            default: default.map(str::to_string),
        }
    }

    #[test]
    fn vars_parsed_in_order_without_duplicates() {
        let s = sn("du -sh {{dir:/var/log}} | head -n {{ n }}\nls {{dir}} {{svc-name}}");
        assert_eq!(
            s.vars(),
            [
                var("dir", Some("/var/log")),
                var("n", None),
                var("svc-name", None)
            ]
        );
        // Default boleh berisi spasi dan titik dua.
        assert_eq!(sn("echo {{msg:a: b}}").vars(), [var("msg", Some("a: b"))]);
        // Default diambil dari kemunculan pertama yang menyebutnya.
        assert_eq!(sn("{{x}} {{x:1}}").vars(), [var("x", Some("1"))]);
    }

    #[test]
    fn docker_templates_are_not_vars() {
        let s = sn("docker ps --format '{{.Names}} {{json .}}' && echo {{ }} {{a b}} {{");
        assert!(s.vars().is_empty());
        assert_eq!(s.render(&BTreeMap::new()), s.script);
    }

    #[test]
    fn render_replaces_all_occurrences() {
        let s = sn("cd {{dir:/srv}} && ls {{dir}} && echo {{who}} {{.Names}}");
        let mut v = BTreeMap::new();
        v.insert("who".to_string(), "me".to_string());
        assert_eq!(s.render(&v), "cd /srv && ls /srv && echo me {{.Names}}");
        v.insert("dir".to_string(), "/tmp".to_string());
        assert_eq!(s.render(&v), "cd /tmp && ls /tmp && echo me {{.Names}}");
        // Tanpa nilai dan tanpa default: placeholder dibiarkan.
        assert_eq!(sn("echo {{x}}").render(&BTreeMap::new()), "echo {{x}}");
    }

    #[test]
    fn vars_file_roundtrip_and_corrupt() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("snippet-vars.json");
        assert!(SnippetVarsFile::load(&p).snippets.is_empty());
        let mut f = SnippetVarsFile::default();
        f.snippets
            .entry("disk".into())
            .or_default()
            .insert("dir".into(), "/srv".into());
        f.save(&p).unwrap();
        assert_eq!(SnippetVarsFile::load(&p), f);
        std::fs::write(&p, "{").unwrap();
        assert!(SnippetVarsFile::load(&p).snippets.is_empty());
    }

    #[test]
    fn risky_patterns_match_whole_words() {
        let hits = |s: &str| risky_hits(s, DEFAULT_RISKY);
        assert_eq!(
            hits("sudo rm   -rf /var/cache/x && sudo reboot"),
            ["rm -rf", "reboot"]
        );
        assert_eq!(hits("dd if=/dev/zero of=/dev/sdb bs=1M"), ["dd"]);
        assert_eq!(hits("SHUTDOWN -h now"), ["shutdown"]);
        assert_eq!(hits("mysql -e 'DROP   TABLE users'"), ["drop table"]);
        // Bukan kata utuh: tidak cocok.
        assert!(hits("git add . && echo rebooted && ls -lddd").is_empty());
        assert!(hits("uptime; df -h; docker ps").is_empty());
        // `rm -r` cocok dengan `rm -rf`? Tidak: `-rf` bukan `-r` + batas kata.
        assert_eq!(hits("rm -r ./build"), ["rm -r"]);
        // Daftar sendiri; kosong = mati.
        assert_eq!(risky_hits("deploy --force", &["--force"]), ["--force"]);
        assert!(risky_hits::<&str>("rm -rf /", &[]).is_empty());
    }
}
