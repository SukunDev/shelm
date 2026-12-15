//! Model daftar host untuk layar utama: gabungan hosts.toml + ~/.ssh/config,
//! pengelompokan, pencarian fuzzy, dan seleksi.

use shelm_core::ssh_config::SshConfigHost;
use shelm_core::{Host, HostTarget, HostsFile, IdentitiesFile};

pub const UNGROUPED: &str = "Tanpa grup";
pub const SSH_CONFIG_GROUP: &str = "~/.ssh/config";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Source {
    /// Host di hosts.toml (id).
    Shelm(String),
    /// Host dari ~/.ssh/config (alias), read-only.
    SshConfig(String),
}

#[derive(Debug, Clone)]
pub struct Entry {
    pub source: Source,
    pub host: Host,
    pub group_label: String,
    pub target: HostTarget,
    pub warning: Option<String>,
    /// Konfigurasi tidak valid (mis. jump host tidak ada); connect ditolak.
    pub error: Option<String>,
}

impl Entry {
    fn haystack(&self) -> String {
        format!(
            "{} {} {} {} {}",
            self.host.name,
            self.target.host,
            self.target.user,
            self.group_label,
            self.host.tags.join(" ")
        )
        .to_lowercase()
    }
}

pub enum Row {
    Header {
        label: String,
        count: usize,
    },
    /// Indeks ke `visible`.
    Host(usize),
}

#[derive(Default)]
pub struct HostList {
    pub entries: Vec<Entry>,
    query: String,
    /// Indeks ke `entries`, urutan tampil.
    visible: Vec<usize>,
    /// Indeks ke `visible`.
    selected: usize,
    /// Jumlah remote Git dari ~/.ssh/config yang disembunyikan.
    pub hidden_git: usize,
}

/// Cocok bila setiap kata di query muncul sebagai subsequence.
pub fn fuzzy_match(query: &str, hay: &str) -> bool {
    query.split_whitespace().all(|term| {
        let mut chars = hay.chars();
        term.chars().all(|q| chars.any(|c| c == q))
    })
}

/// Target host shelm. Password disimpan per identity bila user berasal dari
/// identity (dipakai bersama banyak host), selain itu per host.
fn shelm_target(file: &HostsFile, ids: &IdentitiesFile, id: &str, h: &Host) -> HostTarget {
    let t = file.resolve(h, ids);
    let scope = match (&h.user, &t.identity) {
        (None, Some(identity)) => format!("identity/{identity}"),
        _ => format!("host/{id}"),
    };
    HostTarget {
        vault_scope: Some(scope),
        ..t
    }
}

/// Target host shelm lengkap dengan rantai jump host.
fn shelm_entry_target(
    file: &HostsFile,
    ids: &IdentitiesFile,
    id: &str,
    h: &Host,
) -> (HostTarget, Option<String>) {
    let mut t = shelm_target(file, ids, id, h);
    match file.jump_chain(Some(id), h) {
        Ok(chain) => {
            t.jumps = chain
                .into_iter()
                .map(|(jid, jh)| shelm_target(file, ids, jid, jh))
                .collect();
            (t, None)
        }
        Err(e) => (t, Some(e)),
    }
}

/// Rantai ProxyJump dari ssh config. Elemen berupa alias lain di ssh config
/// (diselesaikan rekursif) atau `[user@]host[:port]`.
fn ssh_jumps(
    spec: &str,
    ssh: &[SshConfigHost],
    file: &HostsFile,
    ids: &IdentitiesFile,
    depth: usize,
) -> Result<Vec<HostTarget>, String> {
    if depth > 8 {
        return Err("ProxyJump terlalu dalam atau membentuk siklus".into());
    }
    let mut out = Vec::new();
    for part in spec.split(',').map(str::trim).filter(|p| !p.is_empty()) {
        if let Some(j) = ssh.iter().find(|h| h.alias == part) {
            if let Some(inner) = &j.proxy_jump {
                out.extend(ssh_jumps(inner, ssh, file, ids, depth + 1)?);
            }
            out.push(HostTarget {
                vault_scope: Some(format!("ssh/{}", j.alias)),
                ..file.resolve(&j.host, ids)
            });
            continue;
        }
        let (user, rest) = match part.split_once('@') {
            Some((u, r)) => (Some(u.to_string()), r),
            None => (None, part),
        };
        let (host, port) = match rest.rsplit_once(':') {
            Some((h, p)) if !h.contains(':') => (
                h,
                p.parse()
                    .map_err(|_| format!("port ProxyJump tidak valid: {part}"))?,
            ),
            _ => (rest, 22u16),
        };
        let literal = Host {
            name: part.to_string(),
            address: host.to_string(),
            port: Some(port),
            user,
            ..Default::default()
        };
        out.push(HostTarget {
            vault_scope: Some(format!("ssh/{part}")),
            ..file.resolve(&literal, ids)
        });
    }
    Ok(out)
}

pub fn build_entries(file: &HostsFile, ids: &IdentitiesFile, ssh: &[SshConfigHost]) -> Vec<Entry> {
    let mut shelm: Vec<Entry> = file
        .hosts
        .iter()
        .map(|(id, h)| {
            let (target, error) = shelm_entry_target(file, ids, id, h);
            Entry {
                source: Source::Shelm(id.clone()),
                host: h.clone(),
                group_label: h
                    .group
                    .as_deref()
                    .map(|g| file.group_name(g).to_string())
                    .unwrap_or_else(|| UNGROUPED.to_string()),
                target,
                warning: None,
                error,
            }
        })
        .collect();
    // Grup bernama dulu (alfabetis), lalu "Tanpa grup"; di dalamnya urut nama.
    shelm.sort_by(|a, b| {
        let ka = (
            a.group_label == UNGROUPED,
            a.group_label.to_lowercase(),
            a.host.name.to_lowercase(),
        );
        let kb = (
            b.group_label == UNGROUPED,
            b.group_label.to_lowercase(),
            b.host.name.to_lowercase(),
        );
        ka.cmp(&kb)
    });
    let mut cfg: Vec<Entry> = ssh
        .iter()
        .map(|s| {
            let mut target = HostTarget {
                vault_scope: Some(format!("ssh/{}", s.alias)),
                ..file.resolve(&s.host, ids)
            };
            let mut error = None;
            if let Some(spec) = &s.proxy_jump {
                match ssh_jumps(spec, ssh, file, ids, 0) {
                    Ok(j) => target.jumps = j,
                    Err(e) => error = Some(e),
                }
            }
            Entry {
                source: Source::SshConfig(s.alias.clone()),
                host: s.host.clone(),
                group_label: SSH_CONFIG_GROUP.to_string(),
                target,
                warning: None,
                error,
            }
        })
        .collect();
    cfg.sort_by_key(|e| e.host.name.to_lowercase());
    shelm.extend(cfg);
    shelm
}

impl HostList {
    pub fn set_entries(&mut self, entries: Vec<Entry>, keep: Option<Source>) {
        let keep = keep.or_else(|| self.selected_entry().map(|e| e.source.clone()));
        self.entries = entries;
        self.refilter();
        if let Some(src) = keep
            && let Some(pos) = self
                .visible
                .iter()
                .position(|&i| self.entries[i].source == src)
        {
            self.selected = pos;
        }
    }

    pub fn query(&self) -> &str {
        &self.query
    }

    pub fn set_query(&mut self, q: &str) {
        if self.query != q {
            self.query = q.to_string();
            self.refilter();
            self.selected = 0;
        }
    }

    fn refilter(&mut self) {
        let q = self.query.to_lowercase();
        self.visible = (0..self.entries.len())
            .filter(|&i| q.trim().is_empty() || fuzzy_match(&q, &self.entries[i].haystack()))
            .collect();
        self.selected = self.selected.min(self.visible.len().saturating_sub(1));
    }

    pub fn visible_len(&self) -> usize {
        self.visible.len()
    }

    pub fn selected_index(&self) -> usize {
        self.selected
    }

    pub fn selected_entry(&self) -> Option<&Entry> {
        self.visible.get(self.selected).map(|&i| &self.entries[i])
    }

    pub fn entry_at(&self, visible_idx: usize) -> &Entry {
        &self.entries[self.visible[visible_idx]]
    }

    pub fn move_by(&mut self, delta: i32) {
        if self.visible.is_empty() {
            return;
        }
        let max = self.visible.len() as i32 - 1;
        self.selected = (self.selected as i32 + delta).clamp(0, max) as usize;
    }

    pub fn select_first(&mut self) {
        self.selected = 0;
    }

    pub fn select_last(&mut self) {
        self.selected = self.visible.len().saturating_sub(1);
    }

    /// Baris tampilan: header grup + host.
    pub fn rows(&self) -> Vec<Row> {
        let mut rows = Vec::new();
        let mut i = 0;
        while i < self.visible.len() {
            let label = &self.entry_at(i).group_label;
            let count = (i..self.visible.len())
                .take_while(|&j| &self.entry_at(j).group_label == label)
                .count();
            rows.push(Row::Header {
                label: label.clone(),
                count,
            });
            rows.extend((i..i + count).map(Row::Host));
            i += count;
        }
        rows
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file() -> HostsFile {
        toml::from_str(
            r#"
[groups.prod]
name = "Production"
[hosts.web]
name = "Web"
address = "10.0.0.1"
group = "prod"
tags = ["nginx"]
[hosts.db]
name = "DB"
address = "10.0.0.2"
group = "prod"
[hosts.lab]
name = "Lab"
address = "192.168.1.9"
"#,
        )
        .unwrap()
    }

    #[test]
    fn grouping_and_order() {
        let ssh = shelm_core::ssh_config::parse("Host alpha\n  HostName 1.2.3.4\n");
        let mut l = HostList::default();
        l.set_entries(
            build_entries(&file(), &IdentitiesFile::default(), &ssh),
            None,
        );
        let labels: Vec<String> = l
            .rows()
            .iter()
            .map(|r| match r {
                Row::Header { label, count } => format!("[{label} {count}]"),
                Row::Host(i) => l.entry_at(*i).host.name.clone(),
            })
            .collect();
        assert_eq!(
            labels,
            [
                "[Production 2]",
                "DB",
                "Web",
                "[Tanpa grup 1]",
                "Lab",
                "[~/.ssh/config 1]",
                "alpha"
            ]
        );
    }

    #[test]
    fn ssh_config_proxyjump_chain() {
        let ssh = shelm_core::ssh_config::parse(
            "Host edge\n  HostName 1.1.1.1\n  User e\nHost bastion\n  HostName 2.2.2.2\n  ProxyJump edge\n\
             Host app\n  HostName 10.0.0.9\n  ProxyJump bastion,ops@3.3.3.3:2200\n",
        );
        let entries = build_entries(&HostsFile::default(), &IdentitiesFile::default(), &ssh);
        let app = entries.iter().find(|e| e.host.name == "app").unwrap();
        let hops: Vec<_> = app
            .target
            .jumps
            .iter()
            .map(|j| format!("{}@{}:{}", j.user, j.host, j.port))
            .collect();
        assert_eq!(hops[0], "e@1.1.1.1:22");
        assert!(hops[1].ends_with("@2.2.2.2:22"));
        assert_eq!(hops[2], "ops@3.3.3.3:2200");
        assert!(app.error.is_none());
    }

    #[test]
    fn search_and_keep_selection() {
        let mut l = HostList::default();
        l.set_entries(
            build_entries(&file(), &IdentitiesFile::default(), &[]),
            None,
        );
        l.set_query("ngx");
        assert_eq!(l.visible_len(), 1);
        assert_eq!(l.selected_entry().unwrap().host.name, "Web");
        l.set_query("prod 10.0.0.2");
        assert_eq!(l.selected_entry().unwrap().host.name, "DB");
        l.set_query("");
        l.move_by(2);
        assert_eq!(l.selected_entry().unwrap().host.name, "Lab");
        l.set_entries(
            build_entries(&file(), &IdentitiesFile::default(), &[]),
            None,
        );
        assert_eq!(l.selected_entry().unwrap().host.name, "Lab");
    }
}
