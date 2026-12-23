//! Model daftar host untuk layar utama (hosts.toml): pengelompokan, pencarian
//! fuzzy, dan seleksi. `~/.ssh/config` tidak dibaca di sini; host dari sana
//! hanya masuk lewat impor eksplisit.

use shelm_core::{Host, HostTarget, HostsFile, IdentitiesFile};

pub const UNGROUPED: &str = "Ungrouped";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Source {
    /// Host di hosts.toml (id).
    Shelm(String),
}

impl Source {
    pub fn id(&self) -> &str {
        match self {
            Source::Shelm(id) => id,
        }
    }
}

#[derive(Debug, Clone)]
pub struct Entry {
    pub source: Source,
    pub host: Host,
    pub group_label: String,
    /// Id grup di hosts.toml; `None` = tanpa grup. Dipakai untuk mencocokkan,
    /// `group_label` hanya untuk tampilan.
    pub group_key: Option<String>,
    pub target: HostTarget,
    pub warning: Option<String>,
    /// Konfigurasi tidak valid (mis. jump host tidak ada); connect ditolak.
    pub error: Option<String>,
    /// Terakhir connect (detik sejak UNIX epoch).
    pub last_used: Option<u64>,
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

/// Penyaring daftar host (chip di atas grid).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum Filter {
    #[default]
    All,
    /// Id grup; `None` = host tanpa grup.
    Group(Option<String>),
    Tag(String),
}

/// Urutan kartu.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SortMode {
    /// Per grup, lalu nama.
    #[default]
    Name,
    /// Terakhir dipakai lebih dulu, tanpa pengelompokan.
    Recent,
}

pub struct Chip {
    pub label: String,
    pub count: usize,
    pub filter: Filter,
}

pub const RECENT_LABEL: &str = "Recently used";

#[derive(Default)]
pub struct HostList {
    pub entries: Vec<Entry>,
    query: String,
    filter: Filter,
    sort: SortMode,
    /// Indeks ke `entries`, urutan tampil.
    visible: Vec<usize>,
    /// Indeks ke `visible`.
    selected: usize,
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

/// Sertifikat key keychain (M42): bila sertifikat tidak diatur dan key-nya
/// dari keychain, pakai sertifikat yang tersimpan bersama key itu.
pub fn attach_key_cert(t: &mut HostTarget, keys: &shelm_core::KeysFile) {
    if t.certificate != shelm_core::CertRef::Auto {
        return;
    }
    if let Some(shelm_core::KeyRef::Vault(id)) = &t.key
        && let Some(cert) = keys.keys.get(id).and_then(|k| k.certificate.clone())
    {
        t.certificate = shelm_core::CertRef::Inline(cert);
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
    // Urutan login yang tidak valid (M41): jangan connect dengan urutan lain.
    if let Err(e) = file.auth_order(h) {
        return (t, Some(format!("Login order: {e}")));
    }
    match file.jump_chain(Some(id), h) {
        Ok(chain) if t.proxy_command.is_some() && !chain.is_empty() => {
            (t, Some(crate::form::PROXY_AND_JUMP.to_string()))
        }
        Ok(chain) => {
            if let Some((jh, e)) = chain
                .iter()
                .find_map(|(_, jh)| file.auth_order(jh).err().map(|e| (jh, e)))
            {
                return (
                    t,
                    Some(format!("Jump host \"{}\": login order: {e}", jh.name)),
                );
            }
            t.jumps = chain
                .into_iter()
                .map(|(jid, jh)| shelm_target(file, ids, jid, jh))
                .collect();
            (t, None)
        }
        Err(e) => (t, Some(e)),
    }
}

pub fn build_entries(file: &HostsFile, ids: &IdentitiesFile) -> Vec<Entry> {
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
                group_key: h.group.clone(),
                target,
                warning: None,
                error,
                last_used: None,
            }
        })
        .collect();
    // Grup bernama dulu (alfabetis), lalu "Tanpa grup"; di dalamnya urut nama.
    shelm.sort_by(|a, b| {
        let ka = (
            a.group_key.is_none(),
            a.group_label.to_lowercase(),
            a.group_key.clone(),
            a.host.name.to_lowercase(),
        );
        let kb = (
            b.group_key.is_none(),
            b.group_label.to_lowercase(),
            b.group_key.clone(),
            b.host.name.to_lowercase(),
        );
        ka.cmp(&kb)
    });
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
        let filter = self.filter.clone();
        let entries = &self.entries;
        self.visible = (0..entries.len())
            .filter(|&i| q.trim().is_empty() || fuzzy_match(&q, &entries[i].haystack()))
            .filter(|&i| match &filter {
                Filter::All => true,
                Filter::Group(g) => &entries[i].group_key == g,
                Filter::Tag(t) => entries[i].host.tags.iter().any(|x| x == t),
            })
            .collect();
        if self.sort == SortMode::Recent {
            // Stabil: yang belum pernah dipakai tetap urut grup/nama di akhir.
            self.visible
                .sort_by_key(|&i| std::cmp::Reverse(entries[i].last_used.unwrap_or(0)));
        }
        self.selected = self.selected.min(self.visible.len().saturating_sub(1));
    }

    /// Terapkan ulang query/filter/urutan dengan tetap memilih host yang sama.
    fn refilter_keep(&mut self) {
        let keep = self.selected_entry().map(|e| e.source.clone());
        self.refilter();
        if let Some(src) = keep {
            self.select_source(&src);
        }
    }

    pub fn filter(&self) -> &Filter {
        &self.filter
    }

    pub fn sort(&self) -> SortMode {
        self.sort
    }

    pub fn set_filter(&mut self, f: Filter) {
        if self.filter != f {
            self.filter = f;
            self.refilter_keep();
        }
    }

    /// Chip filter: Semua, tiap grup (urutan tampil), lalu tiap tag.
    pub fn chips(&self) -> Vec<Chip> {
        let mut chips = vec![Chip {
            label: "All".into(),
            count: self.entries.len(),
            filter: Filter::All,
        }];
        for e in &self.entries {
            if !chips
                .iter()
                .any(|c| c.filter == Filter::Group(e.group_key.clone()))
            {
                let count = self
                    .entries
                    .iter()
                    .filter(|x| x.group_key == e.group_key)
                    .count();
                chips.push(Chip {
                    label: e.group_label.clone(),
                    count,
                    filter: Filter::Group(e.group_key.clone()),
                });
            }
        }
        let mut tags: Vec<&String> = self.entries.iter().flat_map(|e| &e.host.tags).collect();
        tags.sort();
        tags.dedup();
        for t in tags {
            let count = self
                .entries
                .iter()
                .filter(|e| e.host.tags.contains(t))
                .count();
            chips.push(Chip {
                label: format!("#{t}"),
                count,
                filter: Filter::Tag(t.clone()),
            });
        }
        chips
    }

    /// Pindah ke chip berikut/sebelumnya (berputar).
    pub fn cycle_filter(&mut self, delta: i32) {
        let chips = self.chips();
        let cur = chips
            .iter()
            .position(|c| c.filter == self.filter)
            .unwrap_or(0) as i32;
        let n = chips.len() as i32;
        let next = (cur + delta).rem_euclid(n) as usize;
        self.set_filter(chips[next].filter.clone());
    }

    pub fn toggle_sort(&mut self) {
        self.sort = match self.sort {
            SortMode::Name => SortMode::Recent,
            SortMode::Recent => SortMode::Name,
        };
        self.refilter_keep();
    }

    /// Catat waktu connect terakhir sebuah host.
    pub fn set_last_used(&mut self, id: &str, at: u64) {
        let mut changed = false;
        for e in &mut self.entries {
            if e.source.id() == id {
                e.last_used = Some(at);
                changed = true;
            }
        }
        if changed && self.sort == SortMode::Recent {
            self.refilter_keep();
        }
    }

    /// Seksi grid: (judul, indeks `visible`). Mode nama = per grup.
    pub fn sections(&self) -> Vec<(String, Vec<usize>)> {
        if self.sort == SortMode::Recent {
            return if self.visible.is_empty() {
                Vec::new()
            } else {
                vec![(RECENT_LABEL.to_string(), (0..self.visible.len()).collect())]
            };
        }
        let mut out: Vec<(Option<String>, String, Vec<usize>)> = Vec::new();
        for i in 0..self.visible.len() {
            let e = self.entry_at(i);
            match out.last_mut() {
                Some((k, _, v)) if *k == e.group_key => v.push(i),
                _ => out.push((e.group_key.clone(), e.group_label.clone(), vec![i])),
            }
        }
        out.into_iter().map(|(_, l, v)| (l, v)).collect()
    }

    pub fn select_index(&mut self, i: usize) {
        if i < self.visible.len() {
            self.selected = i;
        }
    }

    #[cfg(test)]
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

    /// Pilih entri dengan sumber tertentu bila terlihat.
    pub fn select_source(&mut self, src: &Source) {
        if let Some(pos) = self
            .visible
            .iter()
            .position(|&i| &self.entries[i].source == src)
        {
            self.selected = pos;
        }
    }

    pub fn select_first(&mut self) {
        self.selected = 0;
    }

    pub fn select_last(&mut self) {
        self.selected = self.visible.len().saturating_sub(1);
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

    fn names(l: &HostList) -> Vec<String> {
        l.sections()
            .iter()
            .flat_map(|(label, idx)| {
                std::iter::once(format!("[{label} {}]", idx.len()))
                    .chain(idx.iter().map(|&i| l.entry_at(i).host.name.clone()))
            })
            .collect()
    }

    #[test]
    fn grouping_and_order() {
        let mut l = HostList::default();
        l.set_entries(build_entries(&file(), &IdentitiesFile::default()), None);
        assert_eq!(
            names(&l),
            ["[Production 2]", "DB", "Web", "[Ungrouped 1]", "Lab"]
        );
    }

    #[test]
    fn chips_filter_and_cycle() {
        let mut l = HostList::default();
        l.set_entries(build_entries(&file(), &IdentitiesFile::default()), None);
        let chips: Vec<String> = l
            .chips()
            .iter()
            .map(|c| format!("{} {}", c.label, c.count))
            .collect();
        assert_eq!(chips, ["All 3", "Production 2", "Ungrouped 1", "#nginx 1"]);
        l.move_by(1); // Web
        l.cycle_filter(1);
        assert_eq!(l.filter(), &Filter::Group(Some("prod".into())));
        assert_eq!(names(&l), ["[Production 2]", "DB", "Web"]);
        assert_eq!(l.selected_entry().unwrap().host.name, "Web");
        l.cycle_filter(2);
        assert_eq!(names(&l), ["[Production 1]", "Web"]);
        l.cycle_filter(1);
        assert_eq!(l.filter(), &Filter::All);
        l.cycle_filter(-1);
        assert_eq!(l.filter(), &Filter::Tag("nginx".into()));
    }

    #[test]
    fn group_named_like_ungrouped_stays_separate() {
        let mut f = file();
        f.groups.get_mut("prod").unwrap().name = UNGROUPED.into();
        let mut l = HostList::default();
        l.set_entries(build_entries(&f, &IdentitiesFile::default()), None);
        assert_eq!(
            names(&l),
            ["[Ungrouped 2]", "DB", "Web", "[Ungrouped 1]", "Lab"]
        );
        l.cycle_filter(1);
        assert_eq!(l.filter(), &Filter::Group(Some("prod".into())));
        assert_eq!(l.visible_len(), 2);
        l.cycle_filter(1);
        assert_eq!(l.filter(), &Filter::Group(None));
        assert_eq!(l.visible_len(), 1);
    }

    #[test]
    fn recent_sort() {
        let mut l = HostList::default();
        l.set_entries(build_entries(&file(), &IdentitiesFile::default()), None);
        l.set_last_used("lab", 100);
        l.set_last_used("web", 200);
        l.toggle_sort();
        assert_eq!(l.sort(), SortMode::Recent);
        assert_eq!(names(&l), ["[Recently used 3]", "Web", "Lab", "DB"]);
        l.set_last_used("db", 300);
        assert_eq!(names(&l)[1], "DB");
        l.toggle_sort();
        assert_eq!(names(&l)[0], "[Production 2]");
    }

    #[test]
    fn search_and_keep_selection() {
        let mut l = HostList::default();
        l.set_entries(build_entries(&file(), &IdentitiesFile::default()), None);
        l.set_query("ngx");
        assert_eq!(l.visible_len(), 1);
        assert_eq!(l.selected_entry().unwrap().host.name, "Web");
        l.set_query("prod 10.0.0.2");
        assert_eq!(l.selected_entry().unwrap().host.name, "DB");
        l.set_query("");
        l.move_by(2);
        assert_eq!(l.selected_entry().unwrap().host.name, "Lab");
        l.set_entries(build_entries(&file(), &IdentitiesFile::default()), None);
        assert_eq!(l.selected_entry().unwrap().host.name, "Lab");
    }
}
