//! Pembaca `~/.ssh/config` sederhana, hanya dipakai saat impor (`I`); shelm
//! tidak membacanya otomatis. Didukung: Host, Match (all / host /
//! originalhost / user), Include, HostName, User, Port, IdentityFile,
//! ProxyJump, ProxyCommand. Directive sebelum `Host` pertama berlaku untuk semua host.
//! Hal yang tidak bisa diterapkan dilaporkan sebagai peringatan.

use std::path::{Path, PathBuf};

use crate::Host;

/// Hasil membaca ssh config.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SshConfig {
    pub hosts: Vec<SshConfigHost>,
    /// Peringatan yang tidak terikat ke satu host (Match / Include).
    pub warnings: Vec<String>,
}

/// Entri host konkret dari ssh config.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SshConfigHost {
    pub alias: String,
    pub host: Host,
    /// `ProxyJump` (koma = beberapa hop); dipetakan ke jump host saat impor.
    pub proxy_jump: Option<String>,
    /// Nama directive yang berlaku untuk host ini tetapi tidak didukung
    /// shelm (mis. `ProxyCommand` bersama ProxyJump); teks peringatannya
    /// dirangkai di UI.
    pub ignored: Vec<String>,
}

/// Directive yang memengaruhi koneksi tetapi belum didukung: diberi
/// peringatan per host. Directive lain (mis. `ServerAliveInterval`)
/// diabaikan tanpa peringatan karena tidak mengubah ke mana shelm connect.
/// `CertificateFile` dan `HostKeyAlias` didukung sejak M42; daftar ini
/// dipertahankan untuk directive serupa berikutnya.
const UNSUPPORTED: &[(&str, &str)] = &[];

/// Batas kedalaman Include (sama dengan OpenSSH).
const MAX_INCLUDE_DEPTH: usize = 16;

#[derive(Debug, Clone)]
enum Crit {
    All,
    Host(String),
    OriginalHost(String),
    User(String),
}

#[derive(Debug, Clone)]
enum Cond {
    /// `Host` dengan pola-polanya (spasi = beberapa pola).
    Host(Vec<String>),
    /// `Match`: semua kriteria harus cocok; `bool` = dinegasikan (`!host`).
    Match(Vec<(bool, Crit)>),
    /// `Match` dengan kriteria yang tidak didukung: tidak pernah berlaku.
    Never,
}

#[derive(Debug, Clone)]
struct Block {
    cond: Cond,
    hostname: Option<String>,
    user: Option<String>,
    port: Option<u16>,
    identity: Option<String>,
    proxy_jump: Option<String>,
    proxy_command: Option<String>,
    /// `PreferredAuthentications` mentah (dipisah koma).
    auth: Option<String>,
    certificate: Option<String>,
    host_key_alias: Option<String>,
    unsupported: Vec<&'static str>,
}

impl Block {
    fn new(cond: Cond) -> Self {
        Self {
            cond,
            hostname: None,
            user: None,
            port: None,
            identity: None,
            proxy_jump: None,
            proxy_command: None,
            auth: None,
            certificate: None,
            host_key_alias: None,
            unsupported: Vec::new(),
        }
    }
}

/// Layanan Git hosting yang dikenal. Entri ke sini bukan server untuk shell.
const GIT_FORGES: &[&str] = &[
    "github.com",
    "gitlab.com",
    "bitbucket.org",
    "ssh.dev.azure.com",
    "vs-ssh.visualstudio.com",
    "codeberg.org",
    "gitea.com",
    "sr.ht",
    "git.sr.ht",
    "source.developers.google.com",
];

impl SshConfigHost {
    /// `true` untuk remote Git (GitHub, GitLab, Bitbucket, dll. atau user `git`),
    /// yang tidak menyediakan shell sehingga tidak relevan untuk manajemen server.
    pub fn is_git_remote(&self) -> bool {
        let addr = self.host.address.to_ascii_lowercase();
        let forge = GIT_FORGES
            .iter()
            .any(|f| addr == *f || addr.ends_with(&format!(".{f}")));
        forge || self.host.user.as_deref() == Some("git")
    }
}

/// Baca config di `path`, termasuk file yang di-`Include`. Path Include
/// relatif dihitung dari folder `path` (biasanya `~/.ssh`). File yang tidak
/// ada menghasilkan config kosong.
pub fn load(path: &Path) -> SshConfig {
    let base = path.parent().map(Path::to_path_buf).unwrap_or_default();
    let mut warnings = Vec::new();
    let mut lines = Vec::new();
    read_into(path, &base, 0, &mut lines, &mut warnings);
    build(&lines, warnings)
}

/// Parse teks config tanpa mengikuti Include (untuk test dan input langsung).
pub fn parse(src: &str) -> SshConfig {
    let lines: Vec<String> = src.lines().map(str::to_string).collect();
    build(&lines, Vec::new())
}

/// Tambahkan baris `path` ke `out`, dengan baris `Include` diganti isi file
/// yang dirujuknya (di tempat, seperti OpenSSH).
fn read_into(
    path: &Path,
    base: &Path,
    depth: usize,
    out: &mut Vec<String>,
    warnings: &mut Vec<String>,
) {
    let Ok(src) = std::fs::read_to_string(path) else {
        return;
    };
    for line in src.lines() {
        match split_kv(line) {
            Some((key, value)) if key == "include" => {
                if depth + 1 > MAX_INCLUDE_DEPTH {
                    push_unique(
                        warnings,
                        format!("Include too deep or looping, skipped: {value}"),
                    );
                    continue;
                }
                for arg in value.split_whitespace() {
                    for file in include_targets(arg.trim_matches('"'), base) {
                        read_into(&file, base, depth + 1, out, warnings);
                    }
                }
            }
            _ => out.push(line.to_string()),
        }
    }
}

/// File yang dirujuk satu argumen Include: `~` diekspansi, path relatif dari
/// `base`, dan wildcard di nama file (bukan di nama folder) dicocokkan dengan
/// isi folder, urut nama.
fn include_targets(arg: &str, base: &Path) -> Vec<PathBuf> {
    let p = crate::expand_tilde(arg);
    let p = if p.is_absolute() { p } else { base.join(p) };
    let name = p
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    if !name.contains(['*', '?']) {
        return vec![p];
    }
    let Some(dir) = p.parent() else {
        return Vec::new();
    };
    let mut files: Vec<PathBuf> = std::fs::read_dir(dir)
        .map(|rd| {
            rd.flatten()
                .filter(|e| {
                    e.file_type().map(|t| !t.is_dir()).unwrap_or(false)
                        && glob_match(&name, &e.file_name().to_string_lossy())
                })
                .map(|e| e.path())
                .collect()
        })
        .unwrap_or_default();
    files.sort();
    files
}

/// `Key value` atau `Key=value` → (key huruf kecil, value tanpa kutip luar).
fn split_kv(line: &str) -> Option<(String, &str)> {
    let line = line.trim();
    if line.is_empty() || line.starts_with('#') {
        return None;
    }
    let (k, v) = line.split_once(|c: char| c.is_whitespace() || c == '=')?;
    let v = v.trim_start_matches(['=', ' ', '\t']).trim();
    Some((k.to_ascii_lowercase(), v.trim_matches('"')))
}

fn push_unique(v: &mut Vec<String>, s: String) {
    if !v.contains(&s) {
        v.push(s);
    }
}

fn glob_match(pattern: &str, text: &str) -> bool {
    fn rec(p: &[u8], t: &[u8]) -> bool {
        match (p.first(), t.first()) {
            (None, None) => true,
            (Some(b'*'), _) => rec(&p[1..], t) || (!t.is_empty() && rec(p, &t[1..])),
            (Some(b'?'), Some(_)) => rec(&p[1..], &t[1..]),
            (Some(a), Some(b)) if a == b => rec(&p[1..], &t[1..]),
            _ => false,
        }
    }
    rec(pattern.as_bytes(), text.as_bytes())
}

/// Daftar pola OpenSSH: cocok bila ada pola positif yang cocok dan tidak ada
/// pola `!negasi` yang cocok. Pola dipisah spasi atau koma.
fn pattern_list(list: &str, text: &str) -> bool {
    let text = text.to_ascii_lowercase();
    let mut hit = false;
    for p in list.split([',', ' ', '\t']).filter(|p| !p.is_empty()) {
        let p = p.to_ascii_lowercase();
        match p.strip_prefix('!') {
            Some(neg) if glob_match(neg, &text) => return false,
            Some(_) => {}
            None if glob_match(&p, &text) => hit = true,
            None => {}
        }
    }
    hit
}

/// Parse argumen `Match`. Kriteria yang tidak didukung (exec, localuser,
/// canonical, final, …) membuat blok dilewati dengan peringatan.
fn parse_match(value: &str, warnings: &mut Vec<String>) -> Cond {
    let mut words = value.split_whitespace();
    let mut crits = Vec::new();
    while let Some(w) = words.next() {
        let (neg, name) = match w.strip_prefix('!') {
            Some(n) => (true, n),
            None => (false, w),
        };
        let name = name.to_ascii_lowercase();
        if name == "all" {
            crits.push((neg, Crit::All));
            continue;
        }
        let arg = words.next().unwrap_or("").trim_matches('"').to_string();
        let c = match name.as_str() {
            "host" => Crit::Host(arg),
            "originalhost" => Crit::OriginalHost(arg),
            "user" => Crit::User(arg),
            _ => {
                push_unique(
                    warnings,
                    format!("Match {name} not supported; settings ignored"),
                );
                return Cond::Never;
            }
        };
        crits.push((neg, c));
    }
    Cond::Match(crits)
}

fn build(lines: &[String], mut warnings: Vec<String>) -> SshConfig {
    // Directive sebelum Host/Match pertama berlaku untuk semua host.
    let mut blocks = vec![Block::new(Cond::Host(vec!["*".into()]))];
    for line in lines {
        let Some((key, value)) = split_kv(line) else {
            continue;
        };
        match key.as_str() {
            "host" => blocks.push(Block::new(Cond::Host(
                value
                    .split_whitespace()
                    .map(|p| p.trim_matches('"').to_string())
                    .collect(),
            ))),
            "match" => blocks.push(Block::new(parse_match(value, &mut warnings))),
            // Include hanya diikuti oleh `load`.
            "include" => push_unique(&mut warnings, format!("Include not followed: {value}")),
            _ => {
                let b = blocks.last_mut().expect("blok global selalu ada");
                match key.as_str() {
                    "hostname" => {
                        b.hostname.get_or_insert_with(|| value.to_string());
                    }
                    "user" => {
                        b.user.get_or_insert_with(|| value.to_string());
                    }
                    "identityfile" => {
                        b.identity.get_or_insert_with(|| value.to_string());
                    }
                    "proxyjump" => {
                        b.proxy_jump.get_or_insert_with(|| value.to_string());
                    }
                    "proxycommand" => {
                        b.proxy_command.get_or_insert_with(|| value.to_string());
                    }
                    "preferredauthentications" => {
                        b.auth.get_or_insert_with(|| value.to_string());
                    }
                    "certificatefile" => {
                        b.certificate.get_or_insert_with(|| value.to_string());
                    }
                    "hostkeyalias" => {
                        b.host_key_alias.get_or_insert_with(|| value.to_string());
                    }
                    "port" => {
                        if b.port.is_none() {
                            b.port = value.parse().ok();
                        }
                    }
                    k => {
                        if let Some((_, name)) = UNSUPPORTED.iter().find(|(id, _)| *id == k)
                            && !b.unsupported.contains(name)
                            && !value.eq_ignore_ascii_case("none")
                        {
                            b.unsupported.push(name);
                        }
                    }
                }
            }
        }
    }

    let mut out: Vec<SshConfigHost> = Vec::new();
    for b in &blocks {
        let Cond::Host(patterns) = &b.cond else {
            continue;
        };
        for alias in patterns {
            if alias.contains(['*', '?', '!']) || out.iter().any(|h| &h.alias == alias) {
                continue;
            }
            out.push(resolve(&blocks, alias));
        }
    }
    SshConfig {
        hosts: out,
        warnings,
    }
}

/// Token OpenSSH di path (`CertificateFile`): `%h` HostName, `%n` alias,
/// `%r` user remote, `%d` home lokal, `%%` persen. Token lain dibiarkan.
fn expand_path_tokens(p: &str, hostname: &str, alias: &str, user: Option<&str>) -> String {
    let mut out = String::new();
    let mut it = p.chars();
    while let Some(c) = it.next() {
        if c != '%' {
            out.push(c);
            continue;
        }
        match it.next() {
            Some('h') => out.push_str(hostname),
            Some('n') => out.push_str(alias),
            Some('r') if user.is_some() => out.push_str(user.unwrap_or_default()),
            Some('d') => out.push('~'),
            Some('%') => out.push('%'),
            Some(o) => {
                out.push('%');
                out.push(o);
            }
            None => out.push('%'),
        }
    }
    out
}

/// Gabungkan semua blok yang berlaku untuk `alias`, urut file, nilai
/// pertama menang (semantik OpenSSH).
fn resolve(blocks: &[Block], alias: &str) -> SshConfigHost {
    let mut m = Block::new(Cond::Never);
    for b in blocks {
        let applies = match &b.cond {
            Cond::Host(pats) => pattern_list(&pats.join(" "), alias),
            Cond::Never => false,
            Cond::Match(crits) => crits.iter().all(|(neg, c)| {
                let hit = match c {
                    Crit::All => true,
                    Crit::OriginalHost(p) => pattern_list(p, alias),
                    // `host` dicocokkan dengan HostName yang sudah diketahui.
                    Crit::Host(p) => {
                        let h = m.hostname.as_deref().map(|h| h.replace("%h", alias));
                        pattern_list(p, h.as_deref().unwrap_or(alias))
                    }
                    Crit::User(p) => {
                        let u = m.user.clone().unwrap_or_else(crate::local_user);
                        pattern_list(p, &u)
                    }
                };
                hit != *neg
            }),
        };
        if !applies {
            continue;
        }
        m.hostname = m.hostname.or_else(|| b.hostname.clone());
        m.user = m.user.or_else(|| b.user.clone());
        m.port = m.port.or(b.port);
        m.identity = m.identity.or_else(|| b.identity.clone());
        m.proxy_jump = m.proxy_jump.or_else(|| b.proxy_jump.clone());
        m.proxy_command = m.proxy_command.or_else(|| b.proxy_command.clone());
        m.auth = m.auth.or_else(|| b.auth.clone());
        m.certificate = m.certificate.or_else(|| b.certificate.clone());
        m.host_key_alias = m.host_key_alias.or_else(|| b.host_key_alias.clone());
        for u in &b.unsupported {
            if !m.unsupported.contains(u) {
                m.unsupported.push(u);
            }
        }
    }
    let proxy_jump = m.proxy_jump.filter(|p| p != "none");
    let mut proxy_command = m.proxy_command.filter(|p| p != "none");
    // shelm tidak menggabungkan keduanya; ProxyJump didahulukan.
    if proxy_jump.is_some() && proxy_command.take().is_some() {
        m.unsupported.push("ProxyCommand");
    }
    // PreferredAuthentications: metode yang dikenal shelm dibawa (M41);
    // metode lain (gssapi-with-mic, hostbased) dibuang dengan peringatan.
    let auth = m.auth.as_deref().and_then(|v| {
        let names: Vec<&str> = v
            .split(',')
            .map(str::trim)
            .filter(|n| !n.is_empty())
            .collect();
        // Hanya nama OpenSSH (singkatan shelm seperti `kbd` tidak berlaku).
        let canonical = |n: &&str| {
            crate::auth::AuthMethod::parse(n).filter(|a| a.name().eq_ignore_ascii_case(n))
        };
        let mut known: Vec<String> = Vec::new();
        for a in names.iter().filter_map(&canonical) {
            if !known.iter().any(|k| k == a.name()) {
                known.push(a.name().to_string());
            }
        }
        if names.iter().any(|n| canonical(n).is_none()) {
            m.unsupported.push("PreferredAuthentications");
        }
        (!known.is_empty()).then_some(known)
    });
    let address = m
        .hostname
        .map(|h| h.replace("%h", alias))
        .unwrap_or_else(|| alias.to_string());
    let certificate = m
        .certificate
        .filter(|c| !c.eq_ignore_ascii_case("none"))
        .map(|c| expand_path_tokens(c.trim_matches('"'), &address, alias, m.user.as_deref()));
    SshConfigHost {
        alias: alias.to_string(),
        host: Host {
            name: alias.to_string(),
            address,
            port: m.port,
            user: m.user,
            key: m.identity,
            proxy_command,
            auth,
            certificate,
            host_key_alias: m.host_key_alias.filter(|a| !a.eq_ignore_ascii_case("none")),
            ..Default::default()
        },
        proxy_jump,
        ignored: m.unsupported.iter().map(|d| d.to_string()).collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_hosts_and_wildcard_defaults() {
        let cfg = r#"
# komentar
Host web web-alias
    HostName 10.0.0.5
    User deploy
    Port=2222
    IdentityFile ~/.ssh/web

Host db
  HostName db.internal
  ProxyJump bastion

Match host foo
  User ignored

Host *
  User root
  IdentityFile ~/.ssh/default
"#;
        let hosts = parse(cfg).hosts;
        let names: Vec<_> = hosts.iter().map(|h| h.alias.as_str()).collect();
        assert_eq!(names, ["web", "web-alias", "db"]);
        let web = &hosts[0].host;
        assert_eq!(
            (web.address.as_str(), web.port, web.user.as_deref()),
            ("10.0.0.5", Some(2222), Some("deploy"))
        );
        assert_eq!(web.key.as_deref(), Some("~/.ssh/web"));
        let db = &hosts[2];
        assert_eq!(db.host.user.as_deref(), Some("root"));
        assert_eq!(db.host.key.as_deref(), Some("~/.ssh/default"));
        assert_eq!(db.proxy_jump.as_deref(), Some("bastion"));
    }

    #[test]
    fn global_directives_and_negated_patterns() {
        let cfg = "User early\n\
                   Host web db\n  Port 2200\n\
                   Host * !db\n  IdentityFile ~/.ssh/k\n";
        let h = parse(cfg).hosts;
        assert_eq!(h[0].host.user.as_deref(), Some("early"));
        assert_eq!(h[0].host.key.as_deref(), Some("~/.ssh/k"));
        assert_eq!(h[1].alias, "db");
        assert_eq!(h[1].host.key, None, "!db mengecualikan db");
        assert_eq!(h[1].host.port, Some(2200));
    }

    #[test]
    fn match_criteria() {
        let cfg = "Host web\n  HostName web.prod.example\n\
                   Host db\n  HostName 10.0.0.9\n  User admin\n\
                   Match host *.prod.example\n  Port 2222\n\
                   Match originalhost db user admin\n  IdentityFile ~/.ssh/db\n\
                   Match !host 10.*\n  ProxyJump bastion\n\
                   Match exec \"test -f /x\"\n  User nope\n\
                   Match all\n  User fallback\n";
        let c = parse(cfg);
        let web = &c.hosts[0];
        assert_eq!(web.host.port, Some(2222));
        assert_eq!(web.proxy_jump.as_deref(), Some("bastion"));
        assert_eq!(web.host.user.as_deref(), Some("fallback"));
        let db = &c.hosts[1];
        assert_eq!(db.host.key.as_deref(), Some("~/.ssh/db"));
        assert_eq!(db.host.port, None);
        assert_eq!(db.proxy_jump, None, "!host 10.* tidak berlaku untuk db");
        assert_eq!(db.host.user.as_deref(), Some("admin"));
        assert_eq!(c.warnings, ["Match exec not supported; settings ignored"]);
    }

    #[test]
    fn proxy_command_and_unsupported_directives() {
        let cfg = "Host a\n  ProxyCommand cloudflared access ssh --hostname %h\n\
                   Host b\n  ProxyCommand none\n\
                   Host c\n  ProxyJump bastion\n  ProxyCommand nc %h %p\n\
                   Host *\n  CertificateFile ~/.ssh/c\n";
        let h = parse(cfg).hosts;
        assert_eq!(
            h[0].host.proxy_command.as_deref(),
            Some("cloudflared access ssh --hostname %h")
        );
        assert!(
            h[0].ignored.is_empty(),
            "CertificateFile didukung sejak M42"
        );
        assert_eq!(h[0].host.certificate.as_deref(), Some("~/.ssh/c"));
        assert_eq!(h[1].host.proxy_command, None);
        assert_eq!(h[2].host.proxy_command, None, "ProxyJump didahulukan");
        assert_eq!(h[2].proxy_jump.as_deref(), Some("bastion"));
        assert_eq!(h[2].ignored, ["ProxyCommand"]);
    }

    #[test]
    fn certificate_and_host_key_alias() {
        let cfg = "Host web\n  HostName 10.0.0.5\n  CertificateFile ~/.ssh/%h-cert.pub\n  HostKeyAlias web-prod\n\
                   Host db\n  CertificateFile none\n  HostKeyAlias none\n\
                   Host *\n  CertificateFile ~/.ssh/all-cert.pub\n";
        let h = parse(cfg).hosts;
        // `%h` = HostName, seperti OpenSSH.
        assert_eq!(
            h[0].host.certificate.as_deref(),
            Some("~/.ssh/10.0.0.5-cert.pub")
        );
        assert_eq!(h[0].host.host_key_alias.as_deref(), Some("web-prod"));
        assert!(h[0].ignored.is_empty());
        // `none` = tidak ada; nilai pertama menang, jadi `Host *` tidak berlaku.
        assert_eq!(h[1].host.certificate, None);
        assert_eq!(h[1].host.host_key_alias, None);
    }

    #[test]
    fn include_relative_glob_nested_and_recursive() {
        let d = tempfile::tempdir().unwrap();
        let ssh = d.path();
        std::fs::create_dir(ssh.join("conf.d")).unwrap();
        std::fs::write(
            ssh.join("config"),
            "Include conf.d/*.conf\nHost web\n  Include web.inc\nHost *\n  User root\n",
        )
        .unwrap();
        std::fs::write(ssh.join("conf.d/a.conf"), "Host a\n  HostName 1.1.1.1\n").unwrap();
        std::fs::write(ssh.join("conf.d/b.conf"), "Host b\n  Include loop\n").unwrap();
        std::fs::write(ssh.join("conf.d/skip.txt"), "Host skip\n").unwrap();
        std::fs::write(ssh.join("web.inc"), "  Port 2222\n").unwrap();
        std::fs::write(ssh.join("loop"), "Include loop\n").unwrap();
        let c = load(&ssh.join("config"));
        let names: Vec<_> = c.hosts.iter().map(|h| h.alias.as_str()).collect();
        assert_eq!(names, ["a", "b", "web"]);
        assert_eq!(c.hosts[0].host.address, "1.1.1.1");
        assert_eq!(c.hosts[2].host.port, Some(2222), "Include di dalam Host");
        assert_eq!(c.hosts[2].host.user.as_deref(), Some("root"));
        assert!(
            c.warnings
                .iter()
                .any(|w| w.starts_with("Include too deep or looping")),
            "{:?}",
            c.warnings
        );
    }

    #[test]
    fn missing_file_is_empty() {
        let d = tempfile::tempdir().unwrap();
        assert_eq!(load(&d.path().join("config")), SshConfig::default());
    }

    #[test]
    fn detects_git_remotes() {
        let hosts = parse(
            "Host github-work\n  HostName github.com\n  User git\n\
             Host gl\n  HostName altssh.gitlab.com\n\
             Host selfhosted\n  HostName git.example.com\n  User git\n\
             Host vps\n  HostName 203.0.113.5\n  User root\n",
        )
        .hosts;
        let flags: Vec<_> = hosts
            .iter()
            .map(|h| (h.alias.as_str(), h.is_git_remote()))
            .collect();
        assert_eq!(
            flags,
            [
                ("github-work", true),
                ("gl", true),
                ("selfhosted", true),
                ("vps", false)
            ]
        );
    }

    #[test]
    fn glob() {
        assert!(glob_match("*.example.com", "a.example.com"));
        assert!(glob_match("web?", "web1"));
        assert!(!glob_match("web?", "web12"));
        assert!(pattern_list("a,b", "b"));
        assert!(!pattern_list("*,!b", "b"));
    }

    #[test]
    fn preferred_authentications() {
        let c = parse(
            "Host a\n  PreferredAuthentications keyboard-interactive,password\n\
             Host b\n  PreferredAuthentications gssapi-with-mic,publickey,publickey\n\
             Host e\n  PreferredAuthentications publickey,publickey,kbd\n\
             Host c\n  PreferredAuthentications hostbased\n\
             Host d\n  HostName d.example\n\
             Host f\n  PreferredAuthentications password,password\n",
        );
        let h = &c.hosts;
        assert_eq!(
            h[0].host.auth.as_deref(),
            Some(&["keyboard-interactive".to_string(), "password".to_string()][..])
        );
        assert!(h[0].ignored.is_empty());
        assert_eq!(
            h[1].host.auth.as_deref(),
            Some(&["publickey".to_string()][..])
        );
        assert_eq!(h[1].ignored, ["PreferredAuthentications"]);
        assert_eq!(h[2].alias, "e");
        assert_eq!(
            h[2].host.auth.as_deref(),
            Some(&["publickey".to_string()][..])
        );
        assert_eq!(
            h[2].ignored,
            ["PreferredAuthentications"],
            "kbd bukan nama OpenSSH"
        );
        assert_eq!(h[3].host.auth, None, "tidak ada yang didukung = bawaan");
        assert_eq!(h[3].ignored, ["PreferredAuthentications"]);
        assert_eq!(h[4].host.auth, None);
        // Duplikat saja bukan alasan peringatan.
        assert_eq!(
            h[5].host.auth.as_deref(),
            Some(&["password".to_string()][..])
        );
        assert!(h[5].ignored.is_empty());
    }
}
