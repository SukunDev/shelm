//! Form generik + builder untuk host, grup, dan identity.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use shelm_core::keys::VAULT_PREFIX;
use shelm_core::{
    Forward, ForwardKind, Group, Host, HostsFile, IdentitiesFile, Identity, KeysFile, Snippet,
};

use crate::textinput::LineInput;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FormMode {
    New,
    Edit(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FormKind {
    Host,
    Group,
    Identity,
    Forward,
    Snippet,
    /// Buat key baru / ganti nama key keychain.
    KeyName,
    /// Impor private key dari file.
    KeyImport,
    /// Nama workspace (M21).
    Workspace,
    /// Nama workspace hidup yang baru (M57).
    NewSpace,
}

pub enum FormAction {
    None,
    Cancel,
    Submit,
}

pub struct Form {
    pub kind: FormKind,
    pub mode: FormMode,
    pub labels: &'static [&'static str],
    /// Placeholder saat field kosong.
    pub hints: &'static [&'static str],
    pub fields: Vec<LineInput>,
    pub focus: usize,
    pub error: Option<String>,
}

const HOST_LABELS: &[&str] = &[
    "Name",
    "Address",
    "Port",
    "User",
    "Key",
    "Identity",
    "Group",
    "Jump host",
    "Tags",
    "Startup",
    "Log",
    "Color",
    "Proxy command",
    "Login order",
    "Certificate",
    "Host key alias",
];
const HOST_HINTS: &[&str] = &[
    "",
    "IP or domain",
    "22",
    "empty = inherit from identity / group",
    "keychain key name / file path (optional)",
    "identity name (optional)",
    "e.g. Production",
    "jump host name (empty = inherit, - = none)",
    "comma-separated",
    "command to run after login",
    "y / n · save sessions to a log file (empty = inherit)",
    COLOR_HINT,
    PROXY_HINT,
    AUTH_HINT,
    CERT_HINT,
    "name for known_hosts instead of address (optional)",
];
const GROUP_LABELS: &[&str] = &[
    "Name",
    "Parent",
    "User",
    "Port",
    "Key",
    "Identity",
    "Jump host",
    "Log",
    "Color",
    "Proxy command",
    "Login order",
    "Certificate",
];
const GROUP_HINTS: &[&str] = &[
    "",
    "parent group (optional)",
    "applies to all hosts in the group",
    "22",
    "keychain key name / file path (optional)",
    "identity name (optional)",
    "jump host for all hosts in the group",
    "y / n · log all hosts in the group (empty = inherit)",
    COLOR_HINT,
    "proxy command for all hosts in the group",
    AUTH_HINT,
    CERT_HINT,
];
/// Placeholder field sertifikat (host dan grup), M42.
const CERT_HINT: &str = "path to *-cert.pub (empty = inherit, - = none)";
/// Placeholder field urutan login (host dan grup), M41.
pub(crate) const AUTH_HINT: &str = "e.g. keyboard-interactive, password (empty = inherit)";
/// Placeholder field proxy command (host dan grup).
pub(crate) const PROXY_HINT: &str = "e.g. nc %h %p (empty = inherit, - = none)";
/// Placeholder field warna aksen (host dan grup).
const COLOR_HINT: &str = "red = production · blue, #rrggbb… (- = none)";
const FORWARD_LABELS: &[&str] = &[
    "Name",
    "Type",
    "Host",
    "Bind",
    "Target",
    "Auto-start",
    "SOCKS user",
    "SOCKS pass",
];
const FORWARD_HINTS: &[&str] = &[
    "e.g. Postgres prod",
    "L = local→server · R = server→local · D = SOCKS",
    "host name from the list",
    "local port or /path.sock (R: on the server)",
    "e.g. 10.0.0.5:5432 or /path.sock (empty for D)",
    "y / n · start when shelm opens (empty = no)",
    "D only; empty = no authentication",
    "stored in the vault; empty = unchanged",
];
/// Indeks field password SOCKS di form forward.
const FORWARD_SOCKS_PASS: usize = 7;
const SNIPPET_LABELS: &[&str] = &["Name", "Tags", "Script", "Target hosts", "Folder"];
const SNIPPET_HINTS: &[&str] = &[
    "e.g. Check disk",
    "comma-separated",
    "command; \\n = new line, {{name}} = asked on run",
    "host names, comma-separated",
    "e.g. docker or db/backup (optional)",
];
const KEYNAME_LABELS: &[&str] = &["Name"];
const KEYNAME_HINTS: &[&str] = &["e.g. Deploy VPS"];
const KEYIMPORT_LABELS: &[&str] = &["Name", "File"];
const KEYIMPORT_HINTS: &[&str] = &[
    "e.g. Old laptop",
    "private key path, e.g. ~/.ssh/id_ed25519",
];
const WORKSPACE_LABELS: &[&str] = &["Name"];
const WORKSPACE_HINTS: &[&str] = &["e.g. Web stack"];
const IDENTITY_LABELS: &[&str] = &["Name", "User", "Key"];
const IDENTITY_HINTS: &[&str] = &["e.g. Deploy", "e.g. root", "keychain key name / file path"];

/// Tampilan field jump: nama host, "-" untuk "tanpa jump", kosong = warisi.
fn jump_display(j: &Option<String>, file: &HostsFile) -> String {
    match j.as_deref() {
        None => String::new(),
        Some("") => "-".into(),
        Some(id) => file
            .hosts
            .get(id)
            .map(|h| h.name.clone())
            .unwrap_or_else(|| id.to_string()),
    }
}

fn editing_host_id(mode: &FormMode) -> Option<&str> {
    match mode {
        FormMode::Edit(id) => Some(id),
        _ => None,
    }
}

fn opt(o: &Option<String>) -> String {
    o.clone().unwrap_or_default()
}

/// Isian ya/tidak/warisi: kosong = `Some(None)`, tidak dikenali = `None`.
pub(crate) fn parse_tri(v: &str) -> Option<Option<bool>> {
    match v.trim().to_ascii_lowercase().as_str() {
        "" => Some(None),
        "y" | "ya" | "yes" | "1" | "true" | "on" => Some(Some(true)),
        "n" | "no" | "tidak" | "0" | "false" | "off" => Some(Some(false)),
        _ => None,
    }
}

/// Proxy command dan jump host tidak bisa dipakai bersamaan.
fn both_proxy_and_jump(
    proxy: Option<String>,
    jump: &Option<String>,
) -> Result<Option<String>, String> {
    let set = |v: &Option<String>| v.as_deref().is_some_and(|s| !s.is_empty());
    if set(&proxy) && set(jump) {
        return Err(PROXY_AND_JUMP.into());
    }
    Ok(proxy)
}

/// Pesan bila proxy command dan jump host dipakai bersamaan.
pub(crate) const PROXY_AND_JUMP: &str = "Proxy command can't be used with a jump host";

/// Tampilan field urutan login: nama dipisah koma, kosong = warisi.
fn auth_display(a: &Option<Vec<String>>) -> String {
    a.as_ref().map(|v| v.join(", ")).unwrap_or_default()
}

/// Tampilan field warna: kosong = warisi, `-` = tanpa warna.
fn color_display(c: &Option<String>) -> String {
    match c.as_deref() {
        Some("") => "-".into(),
        Some(c) => c.to_string(),
        None => String::new(),
    }
}

/// Tampilan field ya/tidak/warisi: `y`, `n`, atau kosong.
fn tri_display(v: Option<bool>) -> String {
    match v {
        Some(true) => "y".into(),
        Some(false) => "n".into(),
        None => String::new(),
    }
}

impl Form {
    fn new(kind: FormKind, mode: FormMode, values: Vec<String>) -> Self {
        let (labels, hints) = match kind {
            FormKind::Host => (HOST_LABELS, HOST_HINTS),
            FormKind::Group => (GROUP_LABELS, GROUP_HINTS),
            FormKind::Identity => (IDENTITY_LABELS, IDENTITY_HINTS),
            FormKind::Forward => (FORWARD_LABELS, FORWARD_HINTS),
            FormKind::Snippet => (SNIPPET_LABELS, SNIPPET_HINTS),
            FormKind::KeyName => (KEYNAME_LABELS, KEYNAME_HINTS),
            FormKind::KeyImport => (KEYIMPORT_LABELS, KEYIMPORT_HINTS),
            FormKind::Workspace | FormKind::NewSpace => (WORKSPACE_LABELS, WORKSPACE_HINTS),
        };
        debug_assert_eq!(values.len(), labels.len());
        Self {
            kind,
            mode,
            labels,
            hints,
            fields: values.into_iter().map(LineInput::new).collect(),
            focus: 0,
            error: None,
        }
    }

    pub fn host(h: &Host, file: &HostsFile, ids: &IdentitiesFile, mode: FormMode) -> Self {
        let group = h
            .group
            .as_deref()
            .map(|g| file.group_name(g).to_string())
            .unwrap_or_default();
        let identity = h
            .identity
            .as_deref()
            .map(|i| ids.display(i).to_string())
            .unwrap_or_default();
        let mut f = Self::new(
            FormKind::Host,
            mode,
            vec![
                h.name.clone(),
                h.address.clone(),
                h.port.map(|p| p.to_string()).unwrap_or_default(),
                opt(&h.user),
                opt(&h.key),
                identity,
                group,
                jump_display(&h.jump, file),
                h.tags.join(", "),
                opt(&h.startup),
                tri_display(h.log),
                color_display(&h.color),
                color_display(&h.proxy_command),
                auth_display(&h.auth),
                color_display(&h.certificate),
                opt(&h.host_key_alias),
            ],
        );
        if !h.address.is_empty() {
            f.focus = 1;
        }
        f
    }

    pub fn group(g: &Group, file: &HostsFile, ids: &IdentitiesFile, mode: FormMode) -> Self {
        let parent = g
            .parent
            .as_deref()
            .map(|p| file.group_name(p).to_string())
            .unwrap_or_default();
        let identity = g
            .identity
            .as_deref()
            .map(|i| ids.display(i).to_string())
            .unwrap_or_default();
        Self::new(
            FormKind::Group,
            mode,
            vec![
                g.name.clone(),
                parent,
                opt(&g.user),
                g.port.map(|p| p.to_string()).unwrap_or_default(),
                opt(&g.key),
                identity,
                jump_display(&g.jump, file),
                tri_display(g.log),
                color_display(&g.color),
                color_display(&g.proxy_command),
                auth_display(&g.auth),
                color_display(&g.certificate),
            ],
        )
    }

    pub fn identity(i: &Identity, mode: FormMode) -> Self {
        Self::new(
            FormKind::Identity,
            mode,
            vec![i.name.clone(), opt(&i.user), opt(&i.key)],
        )
    }

    /// `host_display` = nama host untuk ditampilkan di field Host.
    pub fn forward(f: &Forward, host_display: &str, mode: FormMode) -> Self {
        let mut form = Self::new(
            FormKind::Forward,
            mode,
            vec![
                f.name.clone(),
                f.kind.letter().to_string(),
                host_display.to_string(),
                f.bind.clone(),
                opt(&f.target),
                if f.auto_start { "y".into() } else { "n".into() },
                opt(&f.socks_user),
                String::new(),
            ],
        );
        form.fields[FORWARD_SOCKS_PASS].masked = true;
        form
    }

    /// Password SOCKS yang diketik di form forward, bila ada (tidak di-trim).
    pub fn socks_password(&self) -> Option<zeroize::Zeroizing<String>> {
        let v = self.fields.get(FORWARD_SOCKS_PASS)?.text();
        (!v.is_empty()).then(|| zeroize::Zeroizing::new(v.to_string()))
    }

    /// Validasi form forward. `find_host` memetakan nama/id/alias ke kunci host.
    pub fn build_forward(
        &self,
        find_host: impl Fn(&str) -> Option<String>,
    ) -> Result<Forward, String> {
        let kind = ForwardKind::parse(self.fields[1].text()).ok_or("Type must be L, R or D")?;
        let host_name = self.val(2).ok_or("Host is required")?;
        let host =
            find_host(&host_name).ok_or_else(|| format!("Host \"{host_name}\" not found"))?;
        let auto = matches!(
            self.fields[5].text().trim().to_ascii_lowercase().as_str(),
            "y" | "ya" | "yes" | "1" | "true"
        );
        let f = Forward {
            name: self.val(0).unwrap_or_default(),
            kind,
            host,
            bind: self.val(3).unwrap_or_default(),
            target: if kind == ForwardKind::Dynamic {
                None
            } else {
                self.val(4)
            },
            auto_start: auto,
            socks_user: if kind == ForwardKind::Dynamic {
                self.val(6)
            } else {
                None
            },
        };
        f.validate()?;
        Ok(f)
    }

    /// `host_names` = nama tampilan host default.
    pub fn snippet(sn: &Snippet, host_names: &[String], mode: FormMode) -> Self {
        let script = sn
            .script
            .trim_end_matches('\n')
            .replace('\\', "\\\\")
            .replace('\n', "\\n");
        Self::new(
            FormKind::Snippet,
            mode,
            vec![
                sn.name.clone(),
                sn.tags.join(", "),
                script,
                host_names.join(", "),
                sn.folder().unwrap_or_default().to_string(),
            ],
        )
    }

    /// Validasi form snippet. `find_host` memetakan nama ke kunci host.
    pub fn build_snippet(
        &self,
        find_host: impl Fn(&str) -> Option<String>,
    ) -> Result<Snippet, String> {
        let name = self.val(0).ok_or("Name is required")?;
        let raw = self.val(2).ok_or("Script is required")?;
        // Kebalikan dari escape di `snippet()`: \n → baris baru, \\ → \.
        let mut script = String::new();
        let mut chars = raw.chars().peekable();
        while let Some(c) = chars.next() {
            if c == '\\' {
                match chars.peek() {
                    Some('n') => {
                        chars.next();
                        script.push('\n');
                        continue;
                    }
                    Some('\\') => {
                        chars.next();
                        script.push('\\');
                        continue;
                    }
                    _ => {}
                }
            }
            script.push(c);
        }
        let split = |i: usize| -> Vec<String> {
            self.fields[i]
                .text()
                .split(',')
                .map(|t| t.trim().to_string())
                .filter(|t| !t.is_empty())
                .collect()
        };
        let mut hosts = Vec::new();
        for h in split(3) {
            hosts.push(find_host(&h).ok_or_else(|| format!("Host \"{h}\" not found"))?);
        }
        script.push('\n');
        let folder = self
            .val(4)
            .map(|f| f.trim_matches('/').trim().to_string())
            .filter(|f| !f.is_empty());
        Ok(Snippet {
            name,
            tags: split(1),
            script,
            hosts,
            folder,
        })
    }

    pub fn key_name(name: &str, mode: FormMode) -> Self {
        Self::new(FormKind::KeyName, mode, vec![name.to_string()])
    }

    pub fn workspace_name(name: &str, mode: FormMode) -> Self {
        Self::new(FormKind::Workspace, mode, vec![name.to_string()])
    }

    pub fn new_space(name: &str) -> Self {
        Self::new(FormKind::NewSpace, FormMode::New, vec![name.to_string()])
    }

    pub fn key_import() -> Self {
        Self::new(
            FormKind::KeyImport,
            FormMode::New,
            vec![String::new(), String::new()],
        )
    }

    /// Nilai field ke-`i` (trim; `None` bila kosong).
    pub fn value(&self, i: usize) -> Option<String> {
        self.val(i)
    }

    /// Indeks field Key untuk jenis form ini.
    fn key_index(&self) -> Option<usize> {
        match self.kind {
            FormKind::Host | FormKind::Group => Some(4),
            FormKind::Identity => Some(2),
            _ => None,
        }
    }

    /// Tampilkan `vault:<id>` sebagai nama key di keychain.
    pub fn with_key_names(mut self, keys: &KeysFile) -> Self {
        if let Some(i) = self.key_index() {
            let shown = keys.display(self.fields[i].text());
            self.fields[i] = LineInput::new(shown);
        }
        self
    }

    /// Ubah isi field Key ke nilai simpan: nama key keychain → `vault:<id>`,
    /// path file dibiarkan. Dipanggil sebelum `build_*`.
    pub fn normalize_key(&mut self, keys: &KeysFile) -> Result<(), String> {
        let Some(i) = self.key_index() else {
            return Ok(());
        };
        let v = self.fields[i].text().trim().to_string();
        if v.is_empty() {
            return Ok(());
        }
        let raw = if let Some(id) = keys.find(&v) {
            format!("{VAULT_PREFIX}{id}")
        } else if let Some(id) = v.strip_prefix(VAULT_PREFIX) {
            if !keys.keys.contains_key(id.trim()) {
                return Err(format!("Key \"{id}\" not found in keychain"));
            }
            v
        } else if v.contains('/') || v.starts_with('~') {
            v
        } else {
            return Err(format!(
                "Key \"{v}\" not found in keychain (or enter a file path)"
            ));
        };
        self.fields[i] = LineInput::new(raw);
        Ok(())
    }

    pub fn title(&self) -> &'static str {
        match (self.kind, &self.mode) {
            (FormKind::Host, FormMode::New) => " New host ",
            (FormKind::Host, FormMode::Edit(_)) => " Edit host ",
            (FormKind::Group, FormMode::Edit(_)) => " Edit group ",
            (FormKind::Group, _) => " New group ",
            (FormKind::Identity, FormMode::Edit(_)) => " Edit identity ",
            (FormKind::Identity, _) => " New identity ",
            (FormKind::Forward, FormMode::Edit(_)) => " Edit forward ",
            (FormKind::Forward, _) => " New forward ",
            (FormKind::Snippet, FormMode::Edit(_)) => " Edit snippet ",
            (FormKind::Snippet, _) => " New snippet ",
            (FormKind::KeyName, FormMode::Edit(_)) => " Rename key ",
            (FormKind::KeyName, _) => " New ed25519 key ",
            (FormKind::KeyImport, _) => " Import private key ",
            (FormKind::Workspace, FormMode::Edit(_)) => " Rename workspace ",
            (FormKind::Workspace, _) => " Save as workspace ",
            (FormKind::NewSpace, _) => " New workspace ",
        }
    }

    pub fn handle_key(&mut self, k: &KeyEvent) -> FormAction {
        let n = self.labels.len();
        let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
        match k.code {
            KeyCode::Esc => return FormAction::Cancel,
            KeyCode::Char('s') if ctrl => return FormAction::Submit,
            KeyCode::Enter if self.focus == n - 1 => return FormAction::Submit,
            KeyCode::Enter | KeyCode::Tab | KeyCode::Down => self.focus = (self.focus + 1) % n,
            KeyCode::BackTab | KeyCode::Up => self.focus = (self.focus + n - 1) % n,
            _ => {
                self.fields[self.focus].handle_key(k);
            }
        }
        FormAction::None
    }

    fn val(&self, i: usize) -> Option<String> {
        let v = self.fields[i].text().trim();
        (!v.is_empty()).then(|| v.to_string())
    }

    fn port(&self, i: usize) -> Result<Option<u16>, String> {
        match self.val(i) {
            None => Ok(None),
            Some(p) => p
                .parse::<u16>()
                .ok()
                .filter(|&p| p > 0)
                .map(Some)
                .ok_or_else(|| "Port must be 1–65535".to_string()),
        }
    }

    /// Field jump host: kosong = warisi, "-" = tanpa jump (hapus warisan),
    /// selain itu harus nama/id host shelm yang ada dan bukan host itu sendiri.
    fn jump_ref(
        &self,
        i: usize,
        file: &HostsFile,
        me: Option<&str>,
    ) -> Result<Option<String>, String> {
        match self.val(i) {
            None => Ok(None),
            Some(v) if v == "-" => Ok(Some(String::new())),
            Some(v) => {
                let (id, _) = file
                    .find_host(&v)
                    .ok_or_else(|| format!("Jump host \"{v}\" not found"))?;
                if Some(id.as_str()) == me {
                    return Err("A host can't be its own jump host".into());
                }
                Ok(Some(id.clone()))
            }
        }
    }

    fn identity_ref(&self, i: usize, ids: &IdentitiesFile) -> Result<Option<String>, String> {
        match self.val(i) {
            None => Ok(None),
            Some(name) => ids
                .find(&name)
                .map(Some)
                .ok_or_else(|| format!("Identity \"{name}\" not found (add one with i)")),
        }
    }

    /// Field ya/tidak/warisi: kosong = `None` (ikut grup / defaults).
    fn tri(&self, i: usize, label: &str) -> Result<Option<bool>, String> {
        parse_tri(self.fields[i].text()).ok_or_else(|| format!("{label} must be y, n or empty"))
    }

    /// Field warna: kosong = warisi, `-` = tanpa warna (hapus warisan),
    /// selain itu nama atau `#rrggbb`, disimpan dalam bentuk baku.
    fn color(&self, i: usize) -> Result<Option<String>, String> {
        match self.val(i) {
            None => Ok(None),
            Some(v) if v == "-" => Ok(Some(String::new())),
            Some(v) => shelm_core::HostColor::parse(&v).map(|c| Some(c.to_string())),
        }
    }

    /// Field proxy command: kosong = warisi, `-` = tanpa (hapus warisan).
    fn proxy(&self, i: usize) -> Option<String> {
        match self.val(i) {
            Some(v) if v == "-" => Some(String::new()),
            v => v,
        }
    }

    /// Field urutan login: kosong = warisi; nama dipisah koma / spasi.
    fn auth(&self, i: usize) -> Result<Option<Vec<String>>, String> {
        shelm_core::auth::parse_field(self.fields[i].text())
            .map_err(|e| format!("Login order: {e}"))
    }

    /// Field sertifikat: kosong = warisi / `<key>-cert.pub`, `-` = tanpa,
    /// selain itu path file yang harus ada.
    fn certificate(&self, i: usize) -> Result<Option<String>, String> {
        match self.proxy(i) {
            Some(p) if !p.is_empty() && !shelm_core::expand_tilde(&p).is_file() => {
                Err(format!("Certificate file not found: {p}"))
            }
            v => Ok(v),
        }
    }

    /// Field HostKeyAlias: satu nama tanpa spasi atau koma.
    fn host_key_alias(&self, i: usize) -> Result<Option<String>, String> {
        match self.val(i) {
            Some(a) if a.contains(|c: char| c.is_whitespace() || c == ',') => {
                Err("Host key alias must not contain spaces or commas".into())
            }
            v => Ok(v),
        }
    }

    /// Validasi form host. Grup baru dibuat di `file` bila perlu.
    pub fn build_host(&self, file: &mut HostsFile, ids: &IdentitiesFile) -> Result<Host, String> {
        let address = self.val(1).ok_or("Address is required")?;
        if address.contains(char::is_whitespace) {
            return Err("Address must not contain spaces".into());
        }
        let port = self.port(2)?;
        let identity = self.identity_ref(5, ids)?;
        let jump = self.jump_ref(7, file, editing_host_id(&self.mode))?;
        let proxy_command = both_proxy_and_jump(self.proxy(12), &jump)?;
        let tags = self.fields[8]
            .text()
            .split(',')
            .map(|t| t.trim().to_string())
            .filter(|t| !t.is_empty())
            .collect();
        Ok(Host {
            name: self.val(0).unwrap_or_else(|| address.clone()),
            address,
            port,
            user: self.val(3),
            key: self.val(4),
            identity,
            group: self.val(6).and_then(|g| file.ensure_group(&g)),
            tags,
            jump,
            startup: self.val(9),
            log: self.tri(10, "Log")?,
            color: self.color(11)?,
            proxy_command,
            auth: self.auth(13)?,
            certificate: self.certificate(14)?,
            host_key_alias: self.host_key_alias(15)?,
        })
    }

    /// Validasi form grup; `editing` = id grup yang diedit (untuk cek siklus parent).
    pub fn build_group(
        &self,
        file: &HostsFile,
        ids: &IdentitiesFile,
        editing: Option<&str>,
    ) -> Result<Group, String> {
        let name = self.val(0).ok_or("Group name is required")?;
        if let Some((id, _)) = file
            .groups
            .iter()
            .find(|(id, g)| g.name.eq_ignore_ascii_case(&name) && Some(id.as_str()) != editing)
        {
            return Err(format!("Group name already in use ({id})"));
        }
        let parent = match self.val(1) {
            None => None,
            Some(p) => {
                let id = file
                    .groups
                    .iter()
                    .find(|(id, g)| g.name.eq_ignore_ascii_case(&p) || id.eq_ignore_ascii_case(&p))
                    .map(|(id, _)| id.clone())
                    .ok_or_else(|| format!("Parent group \"{p}\" not found"))?;
                if let Some(me) = editing
                    && file.is_ancestor_or_self(me, &id)
                {
                    return Err("Parent group creates a cycle".into());
                }
                Some(id)
            }
        };
        Ok(Group {
            name,
            parent,
            user: self.val(2),
            port: self.port(3)?,
            key: self.val(4),
            identity: self.identity_ref(5, ids)?,
            proxy_command: both_proxy_and_jump(self.proxy(9), &self.jump_ref(6, file, None)?)?,
            jump: self.jump_ref(6, file, None)?,
            log: self.tri(7, "Log")?,
            color: self.color(8)?,
            auth: self.auth(10)?,
            certificate: self.certificate(11)?,
        })
    }

    pub fn build_identity(
        &self,
        ids: &IdentitiesFile,
        editing: Option<&str>,
    ) -> Result<Identity, String> {
        let name = self.val(0).ok_or("Identity name is required")?;
        if let Some(id) = ids.find(&name)
            && Some(id.as_str()) != editing
        {
            return Err(format!("Identity name already in use ({id})"));
        }
        Ok(Identity {
            name,
            user: self.val(1),
            key: self.val(2),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set(f: &mut Form, i: usize, v: &str) {
        f.fields[i] = LineInput::new(v);
    }

    #[test]
    fn log_field_yes_no_inherit() {
        assert_eq!(parse_tri(""), Some(None));
        assert_eq!(parse_tri(" Y "), Some(Some(true)));
        assert_eq!(parse_tri("no"), Some(Some(false)));
        assert_eq!(parse_tri("maybe"), None);

        let file = HostsFile::default();
        let mut f = Form::host(&Host::default(), &file, &ids(), FormMode::New);
        set(&mut f, 1, "10.0.0.1");
        set(&mut f, 10, "y");
        assert_eq!(
            f.build_host(&mut file.clone(), &ids()).unwrap().log,
            Some(true)
        );
        set(&mut f, 10, "");
        assert_eq!(f.build_host(&mut file.clone(), &ids()).unwrap().log, None);
        set(&mut f, 10, "maybe");
        assert_eq!(
            f.build_host(&mut file.clone(), &ids()).unwrap_err(),
            "Log must be y, n or empty"
        );
        // Form edit menampilkan nilai tersimpan.
        let h = Host {
            log: Some(false),
            ..Default::default()
        };
        assert_eq!(
            Form::host(&h, &file, &ids(), FormMode::New).fields[10].text(),
            "n"
        );
    }

    #[test]
    fn color_field_inherit_none_and_validation() {
        let file = HostsFile::default();
        let mut f = Form::host(&Host::default(), &file, &ids(), FormMode::New);
        set(&mut f, 1, "10.0.0.1");
        let build = |f: &Form| f.build_host(&mut file.clone(), &ids());
        assert_eq!(build(&f).unwrap().color, None);
        set(&mut f, 11, "Light_Red");
        assert_eq!(build(&f).unwrap().color.as_deref(), Some("light-red"));
        set(&mut f, 11, "#FF8800");
        assert_eq!(build(&f).unwrap().color.as_deref(), Some("#ff8800"));
        set(&mut f, 11, "-");
        assert_eq!(build(&f).unwrap().color.as_deref(), Some(""));
        set(&mut f, 11, "orange");
        assert!(build(&f).unwrap_err().starts_with("Color must be"));
        // Form edit: "" tampil sebagai "-".
        let h = Host {
            color: Some(String::new()),
            ..Default::default()
        };
        assert_eq!(
            Form::host(&h, &file, &ids(), FormMode::New).fields[11].text(),
            "-"
        );
        // Grup memakai validator yang sama.
        let mut g = Form::group(&Group::default(), &file, &ids(), FormMode::New);
        set(&mut g, 0, "Prod");
        set(&mut g, 8, "red");
        assert_eq!(
            g.build_group(&file, &ids(), None).unwrap().color.as_deref(),
            Some("red")
        );
    }

    fn ids() -> IdentitiesFile {
        toml::from_str("[identities.deploy]\nname = \"Deploy\"\nuser = \"deploy\"\n").unwrap()
    }

    #[test]
    fn build_new_host() {
        let mut file = HostsFile::default();
        let mut f = Form::host(&Host::default(), &file, &ids(), FormMode::New);
        for c in "My VPS".chars() {
            f.handle_key(&KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE));
        }
        f.handle_key(&KeyEvent::new(KeyCode::Tab, KeyModifiers::NONE));
        for c in "1.2.3.4".chars() {
            f.handle_key(&KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE));
        }
        set(&mut f, 2, "2222");
        set(&mut f, 5, "deploy");
        set(&mut f, 6, "Personal");
        set(&mut f, 8, "a, b ,");
        let h = f.build_host(&mut file, &ids()).unwrap();
        assert_eq!(
            (h.name.as_str(), h.address.as_str(), h.port),
            ("My VPS", "1.2.3.4", Some(2222))
        );
        assert_eq!(h.identity.as_deref(), Some("deploy"));
        assert_eq!(h.group.as_deref(), Some("personal"));
        assert_eq!(h.tags, ["a", "b"]);
    }

    #[test]
    fn host_validation() {
        let mut file = HostsFile::default();
        let mut f = Form::host(&Host::default(), &file, &ids(), FormMode::New);
        assert!(f.build_host(&mut file, &ids()).is_err());
        set(&mut f, 1, "host");
        set(&mut f, 2, "99999");
        assert!(
            f.build_host(&mut file, &ids())
                .unwrap_err()
                .contains("Port")
        );
        set(&mut f, 2, "");
        set(&mut f, 5, "tidak-ada");
        assert!(
            f.build_host(&mut file, &ids())
                .unwrap_err()
                .contains("Identity")
        );
        set(&mut f, 5, "");
        assert_eq!(f.build_host(&mut file, &ids()).unwrap().name, "host");
    }

    #[test]
    fn login_order_field() {
        let mut file = HostsFile::default();
        let mut f = Form::host(&Host::default(), &file, &ids(), FormMode::New);
        set(&mut f, 1, "10.0.0.1");
        assert_eq!(f.build_host(&mut file, &ids()).unwrap().auth, None);
        set(&mut f, 13, "kbd, Password");
        let h = f.build_host(&mut file, &ids()).unwrap();
        assert_eq!(
            h.auth.as_deref(),
            Some(&["keyboard-interactive".to_string(), "password".to_string()][..])
        );
        // Ditampilkan kembali dengan nama baku.
        assert_eq!(
            Form::host(&h, &file, &ids(), FormMode::New).fields[13].text(),
            "keyboard-interactive, password"
        );
        set(&mut f, 13, "pasword");
        assert!(
            f.build_host(&mut file, &ids())
                .unwrap_err()
                .contains("\"pasword\"")
        );
        // Grup: field terakhir.
        let mut g = Form::group(&Group::default(), &file, &ids(), FormMode::New);
        set(&mut g, 0, "MFA");
        set(&mut g, 10, "keyboard-interactive");
        assert_eq!(
            g.build_group(&file, &ids(), None).unwrap().auth.as_deref(),
            Some(&["keyboard-interactive".to_string()][..])
        );
    }

    #[test]
    fn proxy_command_field() {
        let mut file: HostsFile =
            toml::from_str("[hosts.bastion]\nname = \"Bastion\"\naddress = \"b\"\n").unwrap();
        let mut f = Form::host(&Host::default(), &file, &ids(), FormMode::New);
        set(&mut f, 1, "10.0.0.1");
        set(&mut f, 12, "cloudflared access ssh --hostname %h");
        assert_eq!(
            f.build_host(&mut file, &ids())
                .unwrap()
                .proxy_command
                .as_deref(),
            Some("cloudflared access ssh --hostname %h")
        );
        set(&mut f, 7, "Bastion");
        assert_eq!(f.build_host(&mut file, &ids()).unwrap_err(), PROXY_AND_JUMP);
        set(&mut f, 7, "");
        set(&mut f, 12, "-");
        assert_eq!(
            f.build_host(&mut file, &ids())
                .unwrap()
                .proxy_command
                .as_deref(),
            Some("")
        );
        let h = f.build_host(&mut file, &ids()).unwrap();
        assert_eq!(
            Form::host(&h, &file, &ids(), FormMode::New).fields[12].text(),
            "-"
        );
    }

    #[test]
    fn host_jump_field() {
        let mut file: HostsFile =
            toml::from_str("[hosts.bastion]\nname = \"Bastion\"\naddress = \"b\"\n").unwrap();
        let mut f = Form::host(
            &file.hosts["bastion"].clone(),
            &file,
            &ids(),
            FormMode::Edit("bastion".into()),
        );
        set(&mut f, 7, "bastion");
        assert!(
            f.build_host(&mut file, &ids())
                .unwrap_err()
                .contains("own jump host")
        );
        let mut g = Form::host(&Host::default(), &file, &ids(), FormMode::New);
        set(&mut g, 1, "10.0.0.1");
        set(&mut g, 7, "Bastion");
        assert_eq!(
            g.build_host(&mut file, &ids()).unwrap().jump.as_deref(),
            Some("bastion")
        );
        set(&mut g, 7, "-");
        assert_eq!(
            g.build_host(&mut file, &ids()).unwrap().jump.as_deref(),
            Some("")
        );
        set(&mut g, 7, "nope");
        assert!(g.build_host(&mut file, &ids()).is_err());
    }

    #[test]
    fn group_parent_cycle_rejected() {
        let file: HostsFile =
            toml::from_str("[groups.a]\nname = \"A\"\n[groups.b]\nname = \"B\"\nparent = \"a\"\n")
                .unwrap();
        let mut f = Form::group(&file.groups["a"], &file, &ids(), FormMode::Edit("a".into()));
        set(&mut f, 1, "B");
        assert!(
            f.build_group(&file, &ids(), Some("a"))
                .unwrap_err()
                .contains("cycle")
        );
        set(&mut f, 1, "");
        set(&mut f, 0, "b");
        assert!(
            f.build_group(&file, &ids(), Some("a"))
                .unwrap_err()
                .contains("already in use")
        );
    }

    #[test]
    fn forward_form() {
        let f = Forward {
            name: "DB".into(),
            kind: ForwardKind::Local,
            bind: "15432".into(),
            target: Some("10.0.0.5:5432".into()),
            ..Default::default()
        };
        let mut form = Form::forward(&f, "Web Prod", FormMode::New);
        let find = |n: &str| (n.eq_ignore_ascii_case("web prod")).then(|| "web-prod".to_string());
        let built = form.build_forward(find).unwrap();
        assert_eq!(
            (built.host.as_str(), built.kind),
            ("web-prod", ForwardKind::Local)
        );
        set(&mut form, 1, "d");
        assert_eq!(form.build_forward(find).unwrap().target, None);
        set(&mut form, 1, "x");
        assert!(form.build_forward(find).is_err());
        set(&mut form, 1, "R");
        set(&mut form, 2, "nope");
        assert!(form.build_forward(find).unwrap_err().contains("not found"));
    }

    #[test]
    fn forward_form_socks_fields() {
        let f = Forward {
            name: "Proxy".into(),
            kind: ForwardKind::Dynamic,
            bind: "1080".into(),
            socks_user: Some("budi".into()),
            ..Default::default()
        };
        let mut form = Form::forward(&f, "Web Prod", FormMode::New);
        let find = |_: &str| Some("web-prod".to_string());
        assert_eq!(form.fields[6].text(), "budi");
        assert!(form.fields[7].masked);
        assert!(form.socks_password().is_none());
        set(&mut form, 7, " rahasia ");
        assert_eq!(form.socks_password().unwrap().as_str(), " rahasia ");
        let built = form.build_forward(find).unwrap();
        assert_eq!(built.socks_user.as_deref(), Some("budi"));
        // User SOCKS diabaikan untuk L/R.
        set(&mut form, 1, "L");
        set(&mut form, 4, "10.0.0.5:22");
        assert_eq!(form.build_forward(find).unwrap().socks_user, None);
    }

    #[test]
    fn snippet_form_roundtrip() {
        let sn = Snippet {
            name: "Up".into(),
            script: "apt update\napt -y upgrade\necho a\\b\n".into(),
            ..Default::default()
        };
        let form = Form::snippet(&sn, &[], FormMode::New);
        assert_eq!(
            form.fields[2].text(),
            "apt update\\napt -y upgrade\\necho a\\\\b"
        );
        let back = form.build_snippet(|_| None).unwrap();
        assert_eq!(back.script, sn.script);
        let mut f2 = Form::snippet(&Snippet::default(), &[], FormMode::New);
        set(&mut f2, 0, "x");
        set(&mut f2, 2, "ls");
        set(&mut f2, 3, "web, db");
        assert!(
            f2.build_snippet(|n| (n == "web").then(|| "web".into()))
                .unwrap_err()
                .contains("db")
        );
        set(&mut f2, 3, "");
        set(&mut f2, 4, " /docker/ ");
        assert_eq!(
            f2.build_snippet(|_| None).unwrap().folder.as_deref(),
            Some("docker")
        );
        set(&mut f2, 4, "");
        assert_eq!(f2.build_snippet(|_| None).unwrap().folder, None);
    }

    #[test]
    fn key_field_names_and_paths() {
        let mut keys = KeysFile::default();
        keys.keys.insert(
            "deploy".into(),
            shelm_core::KeyMeta {
                name: "Deploy Key".into(),
                ..Default::default()
            },
        );
        let h = Host {
            address: "x".into(),
            key: Some("vault:deploy".into()),
            ..Default::default()
        };
        let file = HostsFile::default();
        let mut f = Form::host(&h, &file, &ids(), FormMode::New).with_key_names(&keys);
        assert_eq!(f.fields[4].text(), "Deploy Key");
        f.normalize_key(&keys).unwrap();
        assert_eq!(f.fields[4].text(), "vault:deploy");
        set(&mut f, 4, "~/.ssh/id_x");
        f.normalize_key(&keys).unwrap();
        assert_eq!(f.fields[4].text(), "~/.ssh/id_x");
        set(&mut f, 4, "tidak-ada");
        assert!(f.normalize_key(&keys).unwrap_err().contains("keychain"));
    }

    #[test]
    fn identity_unique_name() {
        let f = Form::identity(
            &Identity {
                name: "Deploy".into(),
                ..Default::default()
            },
            FormMode::New,
        );
        assert!(f.build_identity(&ids(), None).is_err());
        assert!(f.build_identity(&ids(), Some("deploy")).is_ok());
    }
}
