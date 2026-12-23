//! `hosts.toml`: defaults, groups, hosts.

use std::collections::BTreeMap;
use std::path::Path;

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

use crate::{HostColor, HostTarget, IdentitiesFile, KeyRef, local_user};

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Defaults {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub user: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub port: Option<u16>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
    /// Identity (id di identities.toml).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub identity: Option<String>,
    /// Rekam sesi terminal ke file log (`~/.local/state/shelm/logs`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub log: Option<bool>,
    /// Warna aksen (nama atau `#rrggbb`). String kosong = hapus warisan.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    /// Urutan metode login (M41), mis. `["publickey", "password"]`. Hanya
    /// metode yang disebut yang dicoba. Tidak diisi = ikut grup / defaults.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub auth: Option<Vec<String>>,
    /// Sertifikat OpenSSH (path `*-cert.pub`), M42. Tidak diisi = ikut grup /
    /// defaults, lalu `<key>-cert.pub` bila ada. String kosong = tanpa.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub certificate: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Group {
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub user: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub port: Option<u16>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
    /// Identity (id di identities.toml).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub identity: Option<String>,
    /// Jump host (id atau nama host shelm). String kosong = hapus warisan.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub jump: Option<String>,
    /// Perintah lokal sebagai transport (`ProxyCommand` OpenSSH), mis.
    /// `cloudflared access ssh --hostname %h`. String kosong = hapus warisan.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub proxy_command: Option<String>,
    /// Rekam sesi terminal ke file log (`~/.local/state/shelm/logs`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub log: Option<bool>,
    /// Warna aksen (nama atau `#rrggbb`). String kosong = hapus warisan.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    /// Urutan metode login (M41), mis. `["publickey", "password"]`. Hanya
    /// metode yang disebut yang dicoba. Tidak diisi = ikut grup / defaults.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub auth: Option<Vec<String>>,
    /// Sertifikat OpenSSH (path `*-cert.pub`), M42. Tidak diisi = ikut grup /
    /// defaults, lalu `<key>-cert.pub` bila ada. String kosong = tanpa.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub certificate: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Host {
    pub name: String,
    pub address: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub port: Option<u16>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub user: Option<String>,
    /// Path private key (boleh diawali `~/`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
    /// Identity (id di identities.toml).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub identity: Option<String>,
    /// Jump host (id atau nama host shelm). String kosong = hapus warisan.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub jump: Option<String>,
    /// Perintah lokal sebagai transport (`ProxyCommand` OpenSSH), mis.
    /// `cloudflared access ssh --hostname %h`. String kosong = hapus warisan.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub proxy_command: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
    /// Perintah yang dijalankan sekali setelah shell siap.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub startup: Option<String>,
    /// Rekam sesi terminal ke file log (`~/.local/state/shelm/logs`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub log: Option<bool>,
    /// Warna aksen (nama atau `#rrggbb`). String kosong = hapus warisan.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    /// Urutan metode login (M41), mis. `["publickey", "password"]`. Hanya
    /// metode yang disebut yang dicoba. Tidak diisi = ikut grup / defaults.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub auth: Option<Vec<String>>,
    /// Sertifikat OpenSSH (path `*-cert.pub`), M42. Tidak diisi = ikut grup /
    /// defaults, lalu `<key>-cert.pub` bila ada. String kosong = tanpa.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub certificate: Option<String>,
    /// Nama host di known_hosts (`HostKeyAlias` OpenSSH), M42. Dipakai
    /// bila beberapa alamat menunjuk server yang sama, atau alamatnya berubah.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub host_key_alias: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct HostsFile {
    #[serde(skip_serializing_if = "Defaults::is_empty")]
    pub defaults: Defaults,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub groups: BTreeMap<String, Group>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub hosts: BTreeMap<String, Host>,
}

const HEADER: &str = "# shelm host list. Safe to edit by hand; secrets are NOT stored here.\n\n";

impl Defaults {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

impl HostsFile {
    /// Baca file; file yang belum ada dianggap kosong.
    pub fn load(path: &Path) -> Result<Self> {
        match std::fs::read_to_string(path) {
            Ok(s) => {
                toml::from_str(&s).with_context(|| format!("failed to parse {}", path.display()))
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(e).with_context(|| format!("failed to read {}", path.display())),
        }
    }

    /// Tulis atomik; komentar & format pada entri yang tidak berubah dipertahankan.
    pub fn save(&self, path: &Path) -> Result<()> {
        crate::persist::save_toml(path, self, HEADER)
    }

    /// Rantai group dari yang terdekat ke terjauh (aman terhadap siklus).
    fn group_chain(&self, start: Option<&str>) -> Vec<&Group> {
        let mut chain = Vec::new();
        let mut seen = Vec::new();
        let mut cur = start;
        while let Some(id) = cur {
            if seen.contains(&id) {
                break;
            }
            seen.push(id);
            match self.groups.get(id) {
                Some(g) => {
                    chain.push(g);
                    cur = g.parent.as_deref();
                }
                None => break,
            }
        }
        chain
    }

    /// Resolusi setting. Urutan tiap field: host → identity host → grup
    /// terdekat → identity grup → … → `[defaults]` → identity defaults → bawaan.
    pub fn resolve(&self, host: &Host, ids: &IdentitiesFile) -> HostTarget {
        let chain = self.group_chain(host.group.as_deref());
        // (user, key, identity) per tingkat, dari yang paling spesifik.
        type Level<'a> = (Option<&'a String>, Option<&'a String>, Option<&'a String>);
        let mut levels: Vec<Level> = vec![(
            host.user.as_ref(),
            host.key.as_ref(),
            host.identity.as_ref(),
        )];
        levels.extend(
            chain
                .iter()
                .map(|g| (g.user.as_ref(), g.key.as_ref(), g.identity.as_ref())),
        );
        levels.push((
            self.defaults.user.as_ref(),
            self.defaults.key.as_ref(),
            self.defaults.identity.as_ref(),
        ));

        let nonempty = |v: Option<&String>| v.filter(|s| !s.is_empty()).cloned();
        let identity_of =
            |id: Option<&String>| id.filter(|s| !s.is_empty()).and_then(|id| ids.get(id));
        // 0 = user, 1 = key.
        let field = |which: usize| -> Option<String> {
            levels.iter().find_map(|l| {
                let id = identity_of(l.2);
                let (own, inherited) = if which == 0 {
                    (l.0, id.and_then(|i| i.user.as_ref()))
                } else {
                    (l.1, id.and_then(|i| i.key.as_ref()))
                };
                nonempty(own).or_else(|| nonempty(inherited))
            })
        };
        let user = field(0).unwrap_or_else(local_user);
        let key = field(1);
        let identity = levels
            .iter()
            .find_map(|l| l.2.filter(|id| ids.get(id).is_some()).cloned());
        let port = host
            .port
            .or_else(|| chain.iter().find_map(|g| g.port))
            .or(self.defaults.port)
            .unwrap_or(22);
        let log = host
            .log
            .or_else(|| chain.iter().find_map(|g| g.log))
            .or(self.defaults.log)
            .unwrap_or(false);
        // Warna: yang paling spesifik menang; "" = tanpa warna, nilai tidak
        // valid (mis. ditulis tangan) diabaikan.
        let color = host
            .color
            .as_ref()
            .or_else(|| chain.iter().find_map(|g| g.color.as_ref()))
            .or(self.defaults.color.as_ref())
            .filter(|c| !c.trim().is_empty())
            .and_then(|c| HostColor::parse(c).ok());
        HostTarget {
            host: host.address.clone(),
            port,
            user,
            key: key.as_deref().and_then(KeyRef::parse),
            startup: host.startup.clone().filter(|s| !s.trim().is_empty()),
            identity,
            vault_scope: None,
            jumps: Vec::new(),
            log,
            color,
            proxy_command: self.proxy_ref(host).map(str::to_string),
            auth: self.auth_order(host).unwrap_or_default(),
            certificate: self.cert_ref(host),
            host_key_alias: host
                .host_key_alias
                .as_deref()
                .map(str::trim)
                .filter(|a| !a.is_empty())
                .map(str::to_string),
        }
    }

    /// Cari id group berdasarkan nama tampilan (case-insensitive); buat bila belum ada.
    pub fn ensure_group(&mut self, name: &str) -> Option<String> {
        let name = name.trim();
        if name.is_empty() {
            return None;
        }
        if let Some((id, _)) = self
            .groups
            .iter()
            .find(|(id, g)| g.name.eq_ignore_ascii_case(name) || id.eq_ignore_ascii_case(name))
        {
            return Some(id.clone());
        }
        let id = unique_id(&slug(name), |c| self.groups.contains_key(c));
        self.groups.insert(
            id.clone(),
            Group {
                name: name.to_string(),
                ..Default::default()
            },
        );
        Some(id)
    }

    /// `true` bila `candidate` sama dengan `group` atau salah satu turunannya
    /// (menjadikannya parent dari `group` akan membuat siklus).
    pub fn is_ancestor_or_self(&self, group: &str, candidate: &str) -> bool {
        let mut cur = Some(candidate);
        let mut steps = 0;
        while let Some(id) = cur {
            if id == group {
                return true;
            }
            steps += 1;
            if steps > self.groups.len() {
                return true;
            }
            cur = self.groups.get(id).and_then(|g| g.parent.as_deref());
        }
        false
    }

    /// Cari host berdasarkan id atau nama (case-insensitive).
    pub fn find_host(&self, name: &str) -> Option<(&String, &Host)> {
        let name = name.trim();
        self.hosts.get_key_value(name).or_else(|| {
            self.hosts
                .iter()
                .find(|(id, h)| id.eq_ignore_ascii_case(name) || h.name.eq_ignore_ascii_case(name))
        })
    }

    /// Referensi jump host yang berlaku: host → grup terdekat → … ; string
    /// kosong menghentikan pewarisan.
    fn jump_ref<'a>(&'a self, host: &'a Host) -> Option<&'a str> {
        let own = host.jump.as_deref();
        let inherited = || {
            self.group_chain(host.group.as_deref())
                .into_iter()
                .find_map(|g| g.jump.as_deref())
        };
        own.or_else(inherited)
            .map(str::trim)
            .filter(|j| !j.is_empty())
    }

    /// Proxy command yang berlaku: host → grup terdekat → … ; string kosong
    /// menghentikan pewarisan.
    pub fn proxy_ref<'a>(&'a self, host: &'a Host) -> Option<&'a str> {
        host.proxy_command
            .as_deref()
            .or_else(|| {
                self.group_chain(host.group.as_deref())
                    .into_iter()
                    .find_map(|g| g.proxy_command.as_deref())
            })
            .map(str::trim)
            .filter(|c| !c.is_empty())
    }

    /// Daftar `auth` yang berlaku untuk host: host, lalu grup (terdekat
    /// dulu), lalu `[defaults]`.
    pub fn auth_ref<'a>(&'a self, host: &'a Host) -> Option<&'a Vec<String>> {
        host.auth
            .as_ref()
            .or_else(|| {
                self.group_chain(host.group.as_deref())
                    .into_iter()
                    .find_map(|g| g.auth.as_ref())
            })
            .or(self.defaults.auth.as_ref())
    }

    /// Sertifikat yang berlaku: host, lalu grup (terdekat dulu), lalu
    /// `[defaults]`. String kosong = dimatikan.
    pub fn cert_ref(&self, host: &Host) -> crate::keys::CertRef {
        use crate::keys::CertRef;
        let v = host
            .certificate
            .as_ref()
            .or_else(|| {
                self.group_chain(host.group.as_deref())
                    .into_iter()
                    .find_map(|g| g.certificate.as_ref())
            })
            .or(self.defaults.certificate.as_ref());
        match v.map(|c| c.trim()) {
            None => CertRef::Auto,
            Some("") => CertRef::Off,
            Some(p) => CertRef::File(crate::expand_tilde(p)),
        }
    }

    /// Urutan login host yang sudah divalidasi; bawaan bila tidak diisi.
    pub fn auth_order(&self, host: &Host) -> Result<Vec<crate::auth::AuthMethod>, String> {
        match self.auth_ref(host) {
            None => Ok(crate::auth::DEFAULT_ORDER.to_vec()),
            Some(names) => crate::auth::parse_order(names),
        }
    }

    /// Rantai jump host (id, host) dari hop pertama. Error bila host tidak
    /// ditemukan atau membentuk siklus.
    pub fn jump_chain<'a>(
        &'a self,
        start_id: Option<&str>,
        host: &'a Host,
    ) -> Result<Vec<(&'a String, &'a Host)>, String> {
        let mut chain: Vec<(&String, &Host)> = Vec::new();
        let mut seen: Vec<&str> = start_id.into_iter().collect();
        let mut cur = self.jump_ref(host);
        while let Some(r) = cur {
            let (id, h) = self
                .find_host(r)
                .ok_or_else(|| format!("jump host \"{r}\" not found"))?;
            if seen.contains(&id.as_str()) || chain.len() >= 8 {
                return Err(format!("jump host creates a cycle at \"{}\"", h.name));
            }
            seen.push(id);
            chain.insert(0, (id, h));
            cur = self.jump_ref(h);
        }
        Ok(chain)
    }

    /// (jumlah host, jumlah sub-grup) yang memakai grup ini.
    pub fn group_usage(&self, id: &str) -> (usize, usize) {
        let hosts = self
            .hosts
            .values()
            .filter(|h| h.group.as_deref() == Some(id))
            .count();
        let subs = self
            .groups
            .values()
            .filter(|g| g.parent.as_deref() == Some(id))
            .count();
        (hosts, subs)
    }

    /// Jumlah host + grup + defaults yang memakai identity ini.
    pub fn identity_usage(&self, id: &str) -> usize {
        let is = |v: &Option<String>| v.as_deref() == Some(id);
        self.hosts.values().filter(|h| is(&h.identity)).count()
            + self.groups.values().filter(|g| is(&g.identity)).count()
            + usize::from(is(&self.defaults.identity))
    }

    /// Nama tampilan group (fallback ke id).
    pub fn group_name<'a>(&'a self, id: &'a str) -> &'a str {
        self.groups
            .get(id)
            .map(|g| g.name.as_str())
            .filter(|n| !n.is_empty())
            .unwrap_or(id)
    }

    /// Id baru yang belum dipakai untuk grup bernama `name`.
    pub fn new_group_id(&self, name: &str) -> String {
        unique_id(&slug(name), |c| self.groups.contains_key(c))
    }

    /// Id baru yang belum dipakai untuk host bernama `name`.
    pub fn new_host_id(&self, name: &str) -> String {
        unique_id(&slug(name), |c| self.hosts.contains_key(c))
    }
}

/// Slug ASCII huruf kecil: "Web Prod #1" → "web-prod-1".
pub fn slug(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
        } else if !out.ends_with('-') && !out.is_empty() {
            out.push('-');
        }
    }
    let out = out.trim_end_matches('-').to_string();
    if out.is_empty() { "host".into() } else { out }
}

pub(crate) fn unique_id(base: &str, taken: impl Fn(&str) -> bool) -> String {
    if !taken(base) {
        return base.to_string();
    }
    (2..)
        .map(|n| format!("{base}-{n}"))
        .find(|c| !taken(c))
        .unwrap()
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"
[defaults]
user = "root"
port = 22

[groups.production]
name = "Production"
key = "/keys/prod"
port = 2200

[groups.production-web]
name = "Web"
parent = "production"
user = "deploy"

[hosts.web-prod]
name = "Web Prod"
address = "203.0.113.10"
group = "production-web"
tags = ["nginx"]

[hosts.solo]
name = "Solo"
address = "198.51.100.7"
port = 2222
"#;

    #[test]
    fn log_inherits_from_group_chain_and_defaults() {
        let mut f: HostsFile = toml::from_str(SAMPLE).unwrap();
        let ids = IdentitiesFile::default();
        let log = |f: &HostsFile, h: &str| f.resolve(&f.hosts[h], &ids).log;
        assert!(!log(&f, "web-prod"), "bawaan: tidak merekam");
        // Grup parent menyalakan, host di grup anak ikut.
        f.groups.get_mut("production").unwrap().log = Some(true);
        assert!(log(&f, "web-prod"));
        assert!(!log(&f, "solo"));
        // Grup terdekat bisa mematikan lagi; host bisa menimpa keduanya.
        f.groups.get_mut("production-web").unwrap().log = Some(false);
        assert!(!log(&f, "web-prod"));
        f.hosts.get_mut("web-prod").unwrap().log = Some(true);
        assert!(log(&f, "web-prod"));
        // `[defaults]` berlaku untuk host tanpa grup.
        f.defaults.log = Some(true);
        assert!(log(&f, "solo"));
        // Tersimpan sebagai `log = true` hanya bila diisi.
        let text = toml::to_string(&f).unwrap();
        assert_eq!(text.matches("log = ").count(), 4, "{text}");
    }

    #[test]
    fn color_inherits_and_can_be_cleared() {
        use crate::{HostColor, NamedColor};
        let mut f: HostsFile = toml::from_str(SAMPLE).unwrap();
        let ids = IdentitiesFile::default();
        let color = |f: &HostsFile, h: &str| f.resolve(&f.hosts[h], &ids).color;
        assert_eq!(color(&f, "web-prod"), None);
        // Grup parent memberi warna, host di grup anak ikut.
        f.groups.get_mut("production").unwrap().color = Some("red".into());
        assert_eq!(
            color(&f, "web-prod"),
            Some(HostColor::Named(NamedColor::Red))
        );
        assert_eq!(color(&f, "solo"), None);
        // Host menimpa dengan hex; "" menghapus warisan.
        f.hosts.get_mut("web-prod").unwrap().color = Some("#00ff00".into());
        assert_eq!(color(&f, "web-prod"), Some(HostColor::Rgb(0, 255, 0)));
        f.hosts.get_mut("web-prod").unwrap().color = Some(String::new());
        assert_eq!(color(&f, "web-prod"), None);
        // `[defaults]` berlaku untuk host tanpa grup; nilai tidak valid diabaikan.
        f.defaults.color = Some("blue".into());
        assert_eq!(color(&f, "solo"), Some(HostColor::Named(NamedColor::Blue)));
        f.defaults.color = Some("orange".into());
        assert_eq!(color(&f, "solo"), None);
        // Hanya ditulis bila diisi; komentar entri lain tetap ada.
        let text = toml::to_string(&f).unwrap();
        assert_eq!(text.matches("color = ").count(), 3, "{text}");
    }

    #[test]
    fn parse_and_inherit() {
        let f: HostsFile = toml::from_str(SAMPLE).unwrap();
        let t = f.resolve(&f.hosts["web-prod"], &IdentitiesFile::default());
        assert_eq!(t.user, "deploy"); // dari group terdekat
        assert_eq!(t.port, 2200); // dari parent group
        assert_eq!(t.key, Some(KeyRef::File("/keys/prod".into())));
        let s = f.resolve(&f.hosts["solo"], &IdentitiesFile::default());
        assert_eq!(
            (s.user.as_str(), s.port, s.key.is_none()),
            ("root", 2222, true)
        );
    }

    #[test]
    fn identity_inheritance() {
        let f: HostsFile = toml::from_str(
            r#"
[defaults]
identity = "personal"
[groups.work]
name = "Work"
identity = "deploy"
[hosts.a]
name = "A"
address = "a"
group = "work"
[hosts.b]
name = "B"
address = "b"
[hosts.c]
name = "C"
address = "c"
group = "work"
user = "admin"
"#,
        )
        .unwrap();
        let ids: IdentitiesFile = toml::from_str(
            r#"
[identities.personal]
name = "Personal"
user = "alan"
key = "/k/personal"
[identities.deploy]
name = "Deploy"
user = "deploy"
"#,
        )
        .unwrap();
        let a = f.resolve(&f.hosts["a"], &ids);
        // user dari identity grup; key jatuh ke identity defaults.
        assert_eq!(
            (a.user.as_str(), a.identity.as_deref()),
            ("deploy", Some("deploy"))
        );
        assert_eq!(a.key, Some(KeyRef::File("/k/personal".into())));
        let b = f.resolve(&f.hosts["b"], &ids);
        assert_eq!(
            (b.user.as_str(), b.identity.as_deref()),
            ("alan", Some("personal"))
        );
        let c = f.resolve(&f.hosts["c"], &ids);
        assert_eq!(c.user, "admin");
    }

    #[test]
    fn jump_chain_inherit_and_cycle() {
        let mut f: HostsFile = toml::from_str(
            r#"
[groups.prod]
name = "Prod"
jump = "Bastion"
[hosts.edge]
name = "Edge"
address = "edge"
[hosts.bastion]
name = "Bastion"
address = "b"
group = "prod"
jump = "edge"
[hosts.web]
name = "Web"
address = "w"
group = "prod"
[hosts.solo]
name = "Solo"
address = "s"
group = "prod"
jump = ""
"#,
        )
        .unwrap();
        let ids: Vec<_> = f
            .jump_chain(Some("web"), &f.hosts["web"])
            .unwrap()
            .into_iter()
            .map(|(i, _)| i.as_str())
            .collect();
        assert_eq!(ids, ["edge", "bastion"]);
        assert!(
            f.jump_chain(Some("solo"), &f.hosts["solo"])
                .unwrap()
                .is_empty()
        );
        f.hosts.get_mut("edge").unwrap().jump = Some("web".into());
        assert!(
            f.jump_chain(Some("web"), &f.hosts["web"])
                .unwrap_err()
                .contains("cycle")
        );
        f.hosts.get_mut("edge").unwrap().jump = Some("nope".into());
        assert!(
            f.jump_chain(Some("web"), &f.hosts["web"])
                .unwrap_err()
                .contains("not found")
        );
    }

    #[test]
    fn proxy_command_inherits_and_empty_stops() {
        let f: HostsFile = toml::from_str(
            "[groups.cf]\nname = \"CF\"\nproxy_command = \"cloudflared access ssh --hostname %h\"\n\
             [hosts.a]\nname = \"A\"\naddress = \"a\"\ngroup = \"cf\"\n\
             [hosts.b]\nname = \"B\"\naddress = \"b\"\ngroup = \"cf\"\nproxy_command = \"\"\n\
             [hosts.c]\nname = \"C\"\naddress = \"c\"\n",
        )
        .unwrap();
        let ids = IdentitiesFile::default();
        let t = |id: &str| f.resolve(&f.hosts[id], &ids).proxy_command;
        assert_eq!(
            t("a").as_deref(),
            Some("cloudflared access ssh --hostname %h")
        );
        assert_eq!(t("b"), None);
        assert_eq!(t("c"), None);
    }

    #[test]
    fn auth_order_inherits_and_validates() {
        use crate::auth::{AuthMethod::*, DEFAULT_ORDER};
        let f: HostsFile = toml::from_str(
            "[defaults]\nauth = [\"password\"]\n\
             [groups.mfa]\nname = \"MFA\"\nauth = [\"kbd\", \"password\"]\n\
             [groups.sub]\nname = \"Sub\"\nparent = \"mfa\"\n\
             [hosts.a]\nname = \"A\"\naddress = \"a\"\ngroup = \"sub\"\n\
             [hosts.b]\nname = \"B\"\naddress = \"b\"\ngroup = \"mfa\"\nauth = [\"publickey\"]\n\
             [hosts.c]\nname = \"C\"\naddress = \"c\"\n\
             [hosts.d]\nname = \"D\"\naddress = \"d\"\nauth = [\"pasword\"]\n",
        )
        .unwrap();
        let ids = IdentitiesFile::default();
        let t = |id: &str| f.resolve(&f.hosts[id], &ids);
        // Grup induk diwariskan lewat subgrup.
        assert_eq!(t("a").auth_order(), [KeyboardInteractive, Password]);
        assert_eq!(t("b").auth_order(), [PublicKey]);
        assert_eq!(t("c").auth_order(), [Password], "dari [defaults]");
        // Nama salah: error untuk kartu host; target memakai urutan bawaan.
        assert!(f.auth_order(&f.hosts["d"]).unwrap_err().contains("pasword"));
        assert_eq!(t("d").auth_order(), DEFAULT_ORDER);
        // Tanpa `auth` di mana pun: bawaan, dan TOML tidak berubah.
        let plain: HostsFile =
            toml::from_str("[hosts.x]\nname = \"X\"\naddress = \"x\"\n").unwrap();
        assert_eq!(
            plain.resolve(&plain.hosts["x"], &ids).auth_order(),
            DEFAULT_ORDER
        );
        assert!(!toml::to_string(&plain).unwrap().contains("auth"));
    }

    #[test]
    fn certificate_and_host_key_alias() {
        use crate::keys::CertRef;
        let f: HostsFile = toml::from_str(
            "[defaults]\ncertificate = \"/d-cert.pub\"\n\
             [groups.ca]\nname = \"CA\"\ncertificate = \"/g-cert.pub\"\n\
             [hosts.a]\nname = \"A\"\naddress = \"a\"\ngroup = \"ca\"\nhost_key_alias = \" web-prod \"\n\
             [hosts.b]\nname = \"B\"\naddress = \"b\"\ngroup = \"ca\"\ncertificate = \"\"\n\
             [hosts.c]\nname = \"C\"\naddress = \"c\"\n\
             [hosts.d]\nname = \"D\"\naddress = \"d\"\ncertificate = \"/h-cert.pub\"\nhost_key_alias = \" \"\n",
        )
        .unwrap();
        let ids = IdentitiesFile::default();
        let t = |id: &str| f.resolve(&f.hosts[id], &ids);
        assert_eq!(t("a").certificate, CertRef::File("/g-cert.pub".into()));
        assert_eq!(t("a").host_key_alias.as_deref(), Some("web-prod"));
        assert_eq!(
            t("b").certificate,
            CertRef::Off,
            "kosong = tanpa sertifikat"
        );
        assert_eq!(t("c").certificate, CertRef::File("/d-cert.pub".into()));
        assert_eq!(t("d").certificate, CertRef::File("/h-cert.pub".into()));
        assert_eq!(t("d").host_key_alias, None, "alias kosong diabaikan");
        let plain: HostsFile =
            toml::from_str("[hosts.x]\nname = \"X\"\naddress = \"x\"\n").unwrap();
        assert_eq!(
            plain.resolve(&plain.hosts["x"], &ids).certificate,
            CertRef::Auto
        );
        assert_eq!(
            crate::keys::default_cert_path(std::path::Path::new("/k/id_ed25519")),
            std::path::PathBuf::from("/k/id_ed25519-cert.pub")
        );
    }

    #[test]
    fn group_cycle_does_not_hang() {
        let mut f = HostsFile::default();
        f.groups.insert(
            "a".into(),
            Group {
                name: "A".into(),
                parent: Some("b".into()),
                ..Default::default()
            },
        );
        f.groups.insert(
            "b".into(),
            Group {
                name: "B".into(),
                parent: Some("a".into()),
                ..Default::default()
            },
        );
        let h = Host {
            name: "x".into(),
            address: "x".into(),
            group: Some("a".into()),
            ..Default::default()
        };
        assert_eq!(f.resolve(&h, &IdentitiesFile::default()).port, 22);
    }

    #[test]
    fn save_load_roundtrip() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sub/hosts.toml");
        let f: HostsFile = toml::from_str(SAMPLE).unwrap();
        f.save(&path).unwrap();
        assert_eq!(HostsFile::load(&path).unwrap(), f);
        assert_eq!(
            HostsFile::load(&dir.path().join("nope.toml")).unwrap(),
            HostsFile::default()
        );
    }

    #[test]
    fn slugs_and_ids() {
        assert_eq!(slug("Web Prod #1"), "web-prod-1");
        assert_eq!(slug("!!!"), "host");
        let mut f = HostsFile::default();
        f.hosts.insert("web".into(), Host::default());
        assert_eq!(f.new_host_id("Web"), "web-2");
        let id = f.ensure_group("Staging Servers").unwrap();
        assert_eq!(id, "staging-servers");
        assert_eq!(f.ensure_group("staging servers").unwrap(), id);
        assert_eq!(f.ensure_group("  "), None);
    }
}
