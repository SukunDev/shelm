//! `forwards.toml`: rule port forwarding tersimpan.

use std::collections::BTreeMap;
use std::path::Path;

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

use crate::hosts::{slug, unique_id};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ForwardKind {
    /// `-L`: port lokal → target (dilihat dari server).
    #[default]
    Local,
    /// `-R`: port di server → target (dilihat dari komputer ini).
    Remote,
    /// `-D`: proxy SOCKS lokal (SOCKS5, SOCKS4/4a).
    Dynamic,
}

impl ForwardKind {
    pub fn letter(self) -> char {
        match self {
            ForwardKind::Local => 'L',
            ForwardKind::Remote => 'R',
            ForwardKind::Dynamic => 'D',
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "l" | "local" | "lokal" => Some(Self::Local),
            "r" | "remote" => Some(Self::Remote),
            "d" | "dynamic" | "socks" => Some(Self::Dynamic),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Forward {
    pub name: String,
    pub kind: ForwardKind,
    /// Host SSH yang dipakai (id host shelm).
    pub host: String,
    /// `alamat:port` atau path Unix socket (`/…`) yang dibuka: lokal untuk
    /// L/D, di server untuk R.
    pub bind: String,
    /// `alamat:port` atau path Unix socket tujuan (tidak dipakai untuk D).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target: Option<String>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub auto_start: bool,
    /// User SOCKS5 (hanya untuk D). Password-nya di vault, lihat
    /// [`Forward::socks_vault_key`]. `None` = tanpa autentikasi.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub socks_user: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ForwardsFile {
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub forwards: BTreeMap<String, Forward>,
}

const HEADER: &str = "# shelm port forwarding rules.\n\
# kind: local (-L) | remote (-R) | dynamic (-D, SOCKS4/5)\n\
# bind / target: host:port, a port, or a Unix socket path such as\n\
# /var/run/docker.sock (not for dynamic forwards).\n\n";

/// Ujung forward: alamat TCP atau path Unix socket.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Endpoint {
    Tcp(String, u16),
    Unix(String),
}

impl Endpoint {
    pub fn port(&self) -> Option<u16> {
        match self {
            Endpoint::Tcp(_, p) => Some(*p),
            Endpoint::Unix(_) => None,
        }
    }
}

impl std::fmt::Display for Endpoint {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Endpoint::Tcp(h, p) if h.contains(':') => write!(f, "[{h}]:{p}"),
            Endpoint::Tcp(h, p) => write!(f, "{h}:{p}"),
            Endpoint::Unix(path) => f.write_str(path),
        }
    }
}

/// Seperti [`parse_addr`], tetapi nilai yang diawali `/` adalah path Unix
/// socket.
pub fn parse_endpoint(s: &str) -> Result<Endpoint, String> {
    let s = s.trim();
    if s.starts_with('/') {
        if s.len() > 104 {
            return Err("socket path is too long (max 104 bytes)".into());
        }
        return Ok(Endpoint::Unix(s.to_string()));
    }
    parse_addr(s).map(|(h, p)| Endpoint::Tcp(h, p))
}

/// Parse `alamat:port` atau `port` saja (alamat default `127.0.0.1`).
/// IPv6 ditulis dalam kurung: `[::1]:8080`.
pub fn parse_addr(s: &str) -> Result<(String, u16), String> {
    let s = s.trim();
    if s.is_empty() {
        return Err("empty address".into());
    }
    let (host, port) = if let Some(rest) = s.strip_prefix('[') {
        let (h, p) = rest
            .split_once("]:")
            .ok_or_else(|| format!("invalid IPv6 address: {s}"))?;
        (h.to_string(), p)
    } else {
        match s.rsplit_once(':') {
            Some((h, p)) => (h.to_string(), p),
            None => ("127.0.0.1".to_string(), s),
        }
    };
    let port: u16 = port.parse().map_err(|_| format!("invalid port: {port}"))?;
    let host = if host.is_empty() {
        "127.0.0.1".to_string()
    } else {
        host
    };
    Ok((host, port))
}

impl ForwardsFile {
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
        unique_id(&slug(name), |c| self.forwards.contains_key(c))
    }
}

impl Forward {
    /// Nama entri vault untuk password SOCKS rule `id`.
    pub fn socks_vault_key(id: &str) -> String {
        format!("fwd/{id}/socks")
    }

    /// User SOCKS yang berlaku: hanya untuk D, dan tidak kosong.
    pub fn socks_user(&self) -> Option<&str> {
        (self.kind == ForwardKind::Dynamic)
            .then_some(self.socks_user.as_deref())
            .flatten()
            .filter(|u| !u.trim().is_empty())
    }

    /// Proxy SOCKS tanpa autentikasi yang bisa dijangkau dari luar komputer ini.
    pub fn open_without_auth(&self) -> bool {
        if self.kind != ForwardKind::Dynamic || self.socks_user().is_some() {
            return false;
        }
        let Ok((host, _)) = parse_addr(&self.bind) else {
            return false;
        };
        let loopback = host.eq_ignore_ascii_case("localhost")
            || host
                .parse::<std::net::IpAddr>()
                .is_ok_and(|ip| ip.is_loopback());
        !loopback
    }

    /// Validasi isi rule (tanpa memeriksa host).
    pub fn validate(&self) -> Result<(), String> {
        if self.name.trim().is_empty() {
            return Err("Name is required".into());
        }
        if self.host.trim().is_empty() {
            return Err("Host is required".into());
        }
        let bind = parse_endpoint(&self.bind).map_err(|e| format!("Bind: {e}"))?;
        if self.kind == ForwardKind::Dynamic && bind.port().is_none() {
            return Err("Bind: a SOCKS proxy needs a port, not a socket path".into());
        }
        if bind.port() == Some(0) && self.kind != ForwardKind::Remote {
            return Err("Bind: port 0 is only for R forwards".into());
        }
        if let Some(u) = self.socks_user()
            && u.len() > 255
        {
            return Err("SOCKS user: max 255 bytes".into());
        }
        match (self.kind, &self.target) {
            (ForwardKind::Dynamic, _) => Ok(()),
            (_, Some(t)) => {
                let t = parse_endpoint(t).map_err(|e| format!("Target: {e}"))?;
                if t.port() == Some(0) {
                    Err("Target: port must not be 0".into())
                } else {
                    Ok(())
                }
            }
            (_, None) => Err("Target is required for L/R forwards".into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addr_parsing() {
        assert_eq!(parse_addr("15432").unwrap(), ("127.0.0.1".into(), 15432));
        assert_eq!(parse_addr("0.0.0.0:80").unwrap(), ("0.0.0.0".into(), 80));
        assert_eq!(parse_addr(":8080").unwrap(), ("127.0.0.1".into(), 8080));
        assert_eq!(parse_addr("[::1]:22").unwrap(), ("::1".into(), 22));
        assert_eq!(
            parse_addr("db.internal:5432").unwrap(),
            ("db.internal".into(), 5432)
        );
        assert!(parse_addr("x:abc").is_err());
        assert!(parse_addr("").is_err());
    }

    #[test]
    fn roundtrip_and_validate() {
        let src = r#"
[forwards.db]
name = "Postgres"
kind = "local"
host = "web-prod"
bind = "127.0.0.1:15432"
target = "10.0.0.5:5432"
auto_start = true

[forwards.socks]
name = "SOCKS"
kind = "dynamic"
host = "bastion"
bind = "1080"
"#;
        let f: ForwardsFile = toml::from_str(src).unwrap();
        assert_eq!(f.forwards["db"].kind, ForwardKind::Local);
        assert!(f.forwards["db"].auto_start);
        assert!(f.forwards["socks"].validate().is_ok());
        assert!(f.forwards["db"].validate().is_ok());
        let mut bad = f.forwards["db"].clone();
        bad.target = None;
        assert!(bad.validate().unwrap_err().contains("Target"));
        bad.kind = ForwardKind::Remote;
        bad.target = Some("3000".into());
        bad.bind = "0".into();
        assert!(bad.validate().is_ok());
        assert_eq!(ForwardKind::parse("D"), Some(ForwardKind::Dynamic));
        assert_eq!(f.new_id("Postgres prod"), "postgres-prod");
    }

    #[test]
    fn unix_socket_endpoints() {
        assert_eq!(
            parse_endpoint("/var/run/docker.sock").unwrap(),
            Endpoint::Unix("/var/run/docker.sock".into())
        );
        assert_eq!(
            parse_endpoint("8080").unwrap(),
            Endpoint::Tcp("127.0.0.1".into(), 8080)
        );
        assert!(parse_endpoint(&format!("/{}", "a".repeat(110))).is_err());
        assert_eq!(Endpoint::Tcp("::1".into(), 22).to_string(), "[::1]:22");
        let mut f = Forward {
            name: "Docker".into(),
            kind: ForwardKind::Local,
            host: "web".into(),
            bind: "/tmp/docker.sock".into(),
            target: Some("/var/run/docker.sock".into()),
            ..Default::default()
        };
        assert!(f.validate().is_ok());
        f.kind = ForwardKind::Remote;
        assert!(f.validate().is_ok());
        f.kind = ForwardKind::Dynamic;
        assert!(
            f.validate()
                .unwrap_err()
                .contains("SOCKS proxy needs a port")
        );
        assert!(!f.open_without_auth());
    }

    #[test]
    fn socks_user_and_exposure() {
        let src = r#"
[forwards.proxy]
name = "Proxy"
kind = "dynamic"
host = "bastion"
bind = "0.0.0.0:1080"
socks_user = "budi"
"#;
        let f: ForwardsFile = toml::from_str(src).unwrap();
        let p = &f.forwards["proxy"];
        assert_eq!(p.socks_user(), Some("budi"));
        assert!(!p.open_without_auth());
        assert_eq!(Forward::socks_vault_key("proxy"), "fwd/proxy/socks");
        // Round-trip: user ikut tersimpan, tanpa field password.
        let out = toml::to_string(&f).unwrap();
        assert!(out.contains("socks_user = \"budi\""));
        assert!(!out.contains("pass"));

        let mut open = p.clone();
        open.socks_user = None;
        assert!(open.open_without_auth());
        for bind in ["1080", "127.0.0.1:1080", "localhost:1080", "[::1]:1080"] {
            open.bind = bind.into();
            assert!(!open.open_without_auth(), "{bind}");
        }
        // User diabaikan untuk L/R; user kosong dianggap tanpa autentikasi.
        let mut local = p.clone();
        local.kind = ForwardKind::Local;
        assert_eq!(local.socks_user(), None);
        let mut empty = p.clone();
        empty.socks_user = Some("  ".into());
        assert_eq!(empty.socks_user(), None);
        assert!(empty.open_without_auth());
    }
}
