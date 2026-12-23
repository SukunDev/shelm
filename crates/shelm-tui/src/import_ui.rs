//! Impor eksplisit dari `~/.ssh/config` (shelm tidak membacanya otomatis).

use std::collections::{BTreeSet, HashMap};

use crossterm::event::{KeyCode, KeyEvent};
use shelm_core::forwards::parse_addr;
use shelm_core::keys::VAULT_PREFIX;
use shelm_core::ssh_config::{self, SshConfigHost};
use shelm_core::{Host, expand_tilde};
use shelm_ssh::keys::{self, ImportError};

use crate::app::{App, Modal};
use crate::hostlist::Source;

pub struct ImportDialog {
    pub hosts: Vec<SshConfigHost>,
    pub hidden_git: usize,
    /// Peringatan dari Match / Include yang tidak bisa diterapkan.
    pub warnings: Vec<String>,
    /// Host yang sudah ada di hosts.toml (alamat + port + user sama).
    pub exists: Vec<bool>,
    pub checked: BTreeSet<usize>,
    pub selected: usize,
    /// Ikut impor key file ke keychain (butuh vault terbuka).
    pub import_keys: bool,
}

#[derive(Default)]
struct Report {
    hosts: usize,
    /// Sertifikat yang disimpan bersama key di keychain (M42).
    certs: usize,
    keys: usize,
    keys_passphrase: usize,
    jumps_created: usize,
}

impl App {
    pub(crate) fn open_import(&mut self) {
        let cfg = ssh_config::load(&expand_tilde("~/.ssh/config"));
        for w in &cfg.warnings {
            tracing::warn!("ssh config: {w}");
        }
        for h in cfg.hosts.iter().filter(|h| !h.ignored.is_empty()) {
            tracing::warn!(
                "ssh config: {}: diabaikan {}",
                h.alias,
                h.ignored.join(", ")
            );
        }
        let (git, hosts): (Vec<_>, Vec<_>) = cfg.hosts.into_iter().partition(|h| h.is_git_remote());
        if hosts.is_empty() {
            self.flash("No server hosts in ~/.ssh/config", true);
            return;
        }
        let exists: Vec<bool> = hosts
            .iter()
            .map(|h| {
                self.file.hosts.values().any(|x| {
                    x.address == h.host.address
                        && x.port.unwrap_or(22) == h.host.port.unwrap_or(22)
                        && (x.user.is_none() || x.user == h.host.user)
                })
            })
            .collect();
        let checked = (0..hosts.len()).filter(|&i| !exists[i]).collect();
        self.modal = Some(Modal::Import(ImportDialog {
            hidden_git: git.len(),
            warnings: cfg.warnings,
            hosts,
            exists,
            checked,
            selected: 0,
            import_keys: self.vault.is_unlocked(),
        }));
    }

    pub(crate) fn import_key(&mut self, k: KeyEvent) {
        let unlocked = self.vault.is_unlocked();
        let Some(Modal::Import(d)) = &mut self.modal else {
            return;
        };
        let n = d.hosts.len();
        match k.code {
            KeyCode::Esc | KeyCode::Char('q') => self.modal = None,
            KeyCode::Char('j') | KeyCode::Down => {
                d.selected = (d.selected + 1).min(n.saturating_sub(1))
            }
            KeyCode::Char('k') | KeyCode::Up => d.selected = d.selected.saturating_sub(1),
            KeyCode::Char(' ') => {
                let i = d.selected;
                if !d.checked.remove(&i) {
                    d.checked.insert(i);
                }
                d.selected = (i + 1).min(n.saturating_sub(1));
            }
            KeyCode::Char('a') => {
                if d.checked.len() == n {
                    d.checked.clear();
                } else {
                    d.checked = (0..n).collect();
                }
            }
            KeyCode::Char('K') => {
                if unlocked {
                    d.import_keys = !d.import_keys;
                } else {
                    self.flash(
                        "Unlock the vault first (L on the host list), then press K again",
                        true,
                    );
                }
            }
            KeyCode::Enter if !d.checked.is_empty() => self.run_import(),
            _ => {}
        }
    }

    fn run_import(&mut self) {
        let Some(Modal::Import(d)) = self.modal.take() else {
            return;
        };
        let selected: Vec<SshConfigHost> = d.checked.iter().map(|&i| d.hosts[i].clone()).collect();
        let all = d.hosts;
        let mut file = self.file.clone();
        let mut report = Report::default();
        // alias / spec → id host shelm.
        let mut ids: HashMap<String, String> = HashMap::new();
        for h in &selected {
            let id = file.new_host_id(&h.alias);
            file.hosts.insert(
                id.clone(),
                Host {
                    name: h.alias.clone(),
                    address: h.host.address.clone(),
                    ..Default::default()
                },
            );
            ids.insert(h.alias.clone(), id);
        }
        let mut key_cache: HashMap<String, String> = HashMap::new();
        let mut created: Vec<String> = Vec::new();
        for h in &selected {
            let id = ids[&h.alias].clone();
            let key = h.host.key.as_ref().map(|path| {
                if !d.import_keys {
                    return path.clone();
                }
                if let Some(raw) = key_cache.get(path) {
                    return raw.clone();
                }
                let raw = self
                    .import_key_file(path, &mut report)
                    .unwrap_or_else(|| path.clone());
                key_cache.insert(path.clone(), raw.clone());
                raw
            });
            let jump = h.proxy_jump.as_deref().map(|spec| {
                let mut prev: Option<String> = None;
                for part in spec.split(',').map(str::trim).filter(|p| !p.is_empty()) {
                    let hop =
                        resolve_hop(part, &all, &mut ids, &mut file, &mut report, &mut created);
                    // Rantai multi-hop: hop berikutnya lewat hop sebelumnya.
                    if let (Some(p), Some(hh)) = (&prev, file.hosts.get_mut(&hop))
                        && hh.jump.is_none()
                    {
                        hh.jump = Some(p.clone());
                    }
                    prev = Some(hop);
                }
                prev.unwrap_or_default()
            });
            let certificate = self.import_cert(h, key.as_deref(), &mut report);
            let host = Host {
                name: h.alias.clone(),
                address: h.host.address.clone(),
                port: h.host.port,
                user: h.host.user.clone(),
                key,
                jump: jump.filter(|j| !j.is_empty()),
                proxy_command: h.host.proxy_command.clone(),
                auth: h.host.auth.clone(),
                certificate,
                host_key_alias: h.host.host_key_alias.clone(),
                ..Default::default()
            };
            file.hosts.insert(id, host);
            report.hosts += 1;
        }
        // Jump host yang ikut dibuat: petakan key-nya ke keychain juga, agar
        // tidak ada host hasil impor yang masih bergantung pada file di ~/.ssh.
        for id in &created {
            let Some(path) = file.hosts.get(id).and_then(|h| h.key.clone()) else {
                continue;
            };
            if !d.import_keys || path.starts_with(VAULT_PREFIX) {
                continue;
            }
            let raw = match key_cache.get(&path) {
                Some(raw) => raw.clone(),
                None => {
                    let raw = self
                        .import_key_file(&path, &mut report)
                        .unwrap_or_else(|| path.clone());
                    key_cache.insert(path.clone(), raw.clone());
                    raw
                }
            };
            if let Some(h) = file.hosts.get_mut(id) {
                h.key = Some(raw);
            }
        }
        if let Err(e) = file.save(&self.paths.hosts_file()) {
            self.flash(format!("Failed to save: {e:#}"), true);
            return;
        }
        self.file = file;
        self.reload_entries(
            selected
                .first()
                .map(|h| Source::Shelm(ids[&h.alias].clone())),
        );
        let mut msg = format!("Imported {}", crate::plural(report.hosts, "host", ""));
        if report.jumps_created > 0 {
            msg.push_str(&format!(
                " (+{})",
                crate::plural(report.jumps_created, "jump host", "")
            ));
        }
        // "2 keys and 1 certificate to keychain" (M42).
        let to_keychain: Vec<String> = [(report.keys, "key"), (report.certs, "certificate")]
            .into_iter()
            .filter(|(n, _)| *n > 0)
            .map(|(n, w)| crate::plural(n, w, ""))
            .collect();
        if !to_keychain.is_empty() {
            msg.push_str(&format!(", {} to keychain", to_keychain.join(" and ")));
        }
        if report.keys_passphrase > 0 {
            msg.push_str(&format!(
                " · not imported: {} (import in the keychain)",
                crate::plural(report.keys_passphrase, "passphrase-protected key", "")
            ));
        }
        self.flash(msg, false);
    }

    /// Sertifikat host hasil impor (M42). Bila key-nya masuk keychain, isi
    /// sertifikat (`CertificateFile`, atau `<key>-cert.pub` bila ada) disimpan
    /// bersama key itu di `keys.toml`, sehingga host tidak bergantung pada file
    /// di `~/.ssh`. Selain itu path dari ssh config dipakai apa adanya.
    fn import_cert(
        &mut self,
        h: &SshConfigHost,
        key: Option<&str>,
        report: &mut Report,
    ) -> Option<String> {
        let explicit = h.host.certificate.clone();
        let Some(id) = key.and_then(|k| k.strip_prefix(VAULT_PREFIX)) else {
            return explicit;
        };
        let path = match (&explicit, &h.host.key) {
            (Some(p), _) => expand_tilde(p),
            (None, Some(k)) => shelm_core::keys::default_cert_path(&expand_tilde(k)),
            (None, None) => return None,
        };
        let Ok(text) = std::fs::read_to_string(&path) else {
            return explicit;
        };
        let mut keys = self.keys.clone();
        let meta = keys.keys.get_mut(id)?;
        match keys::check_certificate(&text, &meta.public) {
            Ok(cert) => {
                if meta.certificate.as_deref() != Some(cert.as_str()) {
                    meta.certificate = Some(cert);
                    if keys.save(&self.paths.keys_file()).is_ok() {
                        self.keys = keys;
                        report.certs += 1;
                    }
                }
                None
            }
            Err(e) => {
                tracing::warn!(error = %e, path = %path.display(), "sertifikat tidak diimpor");
                explicit
            }
        }
    }

    /// Impor satu key file ke keychain; `None` bila gagal / berpassphrase.
    fn import_key_file(&mut self, path: &str, report: &mut Report) -> Option<String> {
        let full = expand_tilde(path);
        let text = zeroize::Zeroizing::new(std::fs::read_to_string(&full).ok()?);
        let name = full
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| path.to_string());
        match keys::import(&text, None, &name) {
            Ok(mat) => {
                let known = self.keys.find_fingerprint(&mat.meta.fingerprint).is_some();
                let id = self.store_key(mat, Some(()))?;
                if !known {
                    report.keys += 1;
                }
                Some(format!("{VAULT_PREFIX}{id}"))
            }
            Err(ImportError::NeedPassphrase) => {
                report.keys_passphrase += 1;
                None
            }
            Err(_) => None,
        }
    }
}

/// Id host shelm untuk satu hop ProxyJump: alias yang diimpor, host yang sudah
/// ada, alias ssh config lain (ikut diimpor), atau `[user@]host[:port]` baru.
fn resolve_hop(
    part: &str,
    all: &[SshConfigHost],
    ids: &mut HashMap<String, String>,
    file: &mut shelm_core::HostsFile,
    report: &mut Report,
    created: &mut Vec<String>,
) -> String {
    if let Some(id) = ids.get(part) {
        return id.clone();
    }
    if let Some((id, _)) = file.find_host(part) {
        return id.clone();
    }
    let host = if let Some(h) = all.iter().find(|h| h.alias == part) {
        Host {
            name: h.alias.clone(),
            address: h.host.address.clone(),
            port: h.host.port,
            user: h.host.user.clone(),
            key: h.host.key.clone(),
            certificate: h.host.certificate.clone(),
            host_key_alias: h.host.host_key_alias.clone(),
            ..Default::default()
        }
    } else {
        let (user, rest) = match part.split_once('@') {
            Some((u, r)) => (Some(u.to_string()), r),
            None => (None, part),
        };
        let (address, port) = match parse_addr(rest) {
            Ok((a, p)) if rest.contains(':') => (a, Some(p)),
            _ => (rest.to_string(), None),
        };
        Host {
            name: part.to_string(),
            address,
            port,
            user,
            ..Default::default()
        }
    };
    let id = file.new_host_id(&host.name);
    file.hosts.insert(id.clone(), host);
    ids.insert(part.to_string(), id.clone());
    report.jumps_created += 1;
    created.push(id.clone());
    id
}
