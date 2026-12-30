//! Tabel aksi tunggal dan peta tombol (M27).
//!
//! Semua tombol prefix dan tombol daftar host didefinisikan sekali di
//! [`ACTIONS`]. Tabel ini dipakai untuk dispatch, untuk bantuan `?`, untuk
//! hint status bar, dan untuk `[keys]` di `settings.toml` (tombol yang diubah
//! user menggantikan tombol bawaan aksi itu).
//!
//! Tombol yang sengaja tidak bisa diubah: navigasi kartu (`hjkl`, panah,
//! PgUp/PgDn, `g`/`G`, Home/End), `1-9` dan `Tab` (pindah tab), `Esc`,
//! resize pane (`H J K L` / Shift+panah setelah prefix), dan prefix dua kali.

use std::collections::HashMap;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use shelm_core::KeysConfig;

use crate::layout::{Dir, SplitDir};
use crate::prefix::KeyOutcome;

/// Tempat sebuah tombol berlaku.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Scope {
    /// Setelah prefix (di sesi dan di daftar host). `[keys.session]`.
    Session,
    /// Langsung di daftar host. `[keys.hosts]`.
    Hosts,
}

impl Scope {
    pub fn section(self) -> &'static str {
        match self {
            Scope::Session => "session",
            Scope::Hosts => "hosts",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Action {
    // Setelah prefix.
    Quit,
    Hosts,
    NextTab,
    PrevTab,
    ClosePane,
    CloseTab,
    SplitVertical,
    SplitHorizontal,
    FocusLeft,
    FocusRight,
    FocusUp,
    FocusDown,
    Equalize,
    Zoom,
    Broadcast,
    ToggleLog,
    CopyMode,
    SftpBeside,
    Forwards,
    Workspaces,
    NextWorkspace,
    PrevWorkspace,
    NewWorkspace,
    Sidebar,
    Update,
    Snippets,
    Help,
    /// Command palette (M28), di kedua scope.
    Palette,
    ScrollUp,
    ScrollDown,
    // Daftar host.
    Connect,
    ConnectSplit,
    SftpTab,
    Search,
    NewHost,
    EditHost,
    DeleteHost,
    Identities,
    Groups,
    Import,
    ToggleVault,
    KeyringRemember,
    KeyringForget,
    History,
    ThemeDefault,
    ThemeLight,
    ThemeHighContrast,
    ChangePassword,
    FilterNext,
    FilterPrev,
    ToggleSort,
}

impl Action {
    /// Perintah prefix untuk aksi scope `Session`.
    pub fn outcome(self) -> Option<KeyOutcome> {
        use Action as A;
        Some(match self {
            A::Quit => KeyOutcome::Quit,
            A::Hosts => KeyOutcome::Hosts,
            A::NextTab => KeyOutcome::NextTab,
            A::PrevTab => KeyOutcome::PrevTab,
            A::ClosePane => KeyOutcome::ClosePane,
            A::CloseTab => KeyOutcome::CloseTab,
            A::SplitVertical => KeyOutcome::Split(SplitDir::Vertical),
            A::SplitHorizontal => KeyOutcome::Split(SplitDir::Horizontal),
            A::FocusLeft => KeyOutcome::FocusPane(Dir::Left),
            A::FocusRight => KeyOutcome::FocusPane(Dir::Right),
            A::FocusUp => KeyOutcome::FocusPane(Dir::Up),
            A::FocusDown => KeyOutcome::FocusPane(Dir::Down),
            A::Equalize => KeyOutcome::Equalize,
            A::Zoom => KeyOutcome::Zoom,
            A::Broadcast => KeyOutcome::Broadcast,
            A::ToggleLog => KeyOutcome::ToggleLog,
            A::CopyMode => KeyOutcome::CopyMode,
            A::SftpBeside => KeyOutcome::Sftp,
            A::Forwards => KeyOutcome::Forwards,
            A::Workspaces => KeyOutcome::Workspaces,
            A::NextWorkspace => KeyOutcome::NextWorkspace,
            A::PrevWorkspace => KeyOutcome::PrevWorkspace,
            A::NewWorkspace => KeyOutcome::NewWorkspace,
            A::Sidebar => KeyOutcome::Sidebar,
            A::Update => KeyOutcome::Update,
            A::Snippets => KeyOutcome::Snippets,
            A::Help => KeyOutcome::Help,
            A::Palette => KeyOutcome::Palette,
            A::ScrollUp => KeyOutcome::ScrollPageUp,
            A::ScrollDown => KeyOutcome::ScrollPageDown,
            _ => return None,
        })
    }
}

pub struct ActionDef {
    pub scope: Scope,
    pub action: Action,
    /// Nama di `[keys.session]` / `[keys.hosts]`.
    pub id: &'static str,
    pub keys: &'static [&'static str],
    /// Nama aksi untuk ditampilkan (`shelm keys`, palette).
    pub label: &'static str,
}

const fn def(
    scope: Scope,
    action: Action,
    id: &'static str,
    keys: &'static [&'static str],
    label: &'static str,
) -> ActionDef {
    ActionDef {
        scope,
        action,
        id,
        keys,
        label,
    }
}

use Action as A;
use Scope::{Hosts as H, Session as S};

/// Semua aksi yang bisa diubah tombolnya, dengan tombol bawaannya.
pub const ACTIONS: &[ActionDef] = &[
    def(
        S,
        A::Hosts,
        "host-list",
        &["w", "0", "c"],
        "Back to host list",
    ),
    def(S, A::NextTab, "next-tab", &["n"], "Next tab"),
    def(S, A::PrevTab, "prev-tab", &["p"], "Previous tab"),
    def(
        S,
        A::SplitVertical,
        "split-left-right",
        &["v", "|", "\\", "%"],
        "Split left-right",
    ),
    def(
        S,
        A::SplitHorizontal,
        "split-top-bottom",
        &["-", "\""],
        "Split top-bottom",
    ),
    def(
        S,
        A::FocusLeft,
        "focus-left",
        &["h", "Left"],
        "Focus pane to the left",
    ),
    def(
        S,
        A::FocusDown,
        "focus-down",
        &["j", "Down"],
        "Focus pane below",
    ),
    def(S, A::FocusUp, "focus-up", &["k", "Up"], "Focus pane above"),
    def(
        S,
        A::FocusRight,
        "focus-right",
        &["l", "Right"],
        "Focus pane to the right",
    ),
    def(S, A::Equalize, "equalize", &["="], "Equalize pane sizes"),
    def(S, A::Zoom, "zoom", &["z"], "Zoom pane"),
    def(
        S,
        A::Broadcast,
        "broadcast",
        &["b"],
        "Broadcast to all panes",
    ),
    def(
        S,
        A::ToggleLog,
        "session-log",
        &["g"],
        "Session log (on / off)",
    ),
    def(S, A::CopyMode, "copy-mode", &["["], "Copy mode"),
    def(S, A::SftpBeside, "sftp", &["s"], "SFTP side by side"),
    def(S, A::Forwards, "forwards", &["f"], "Port forwarding"),
    def(S, A::Workspaces, "workspaces", &["W"], "Workspaces"),
    def(
        S,
        A::NextWorkspace,
        "next-workspace",
        &[")"],
        "Next workspace",
    ),
    def(
        S,
        A::PrevWorkspace,
        "prev-workspace",
        &["("],
        "Previous workspace",
    ),
    def(S, A::NewWorkspace, "new-workspace", &["N"], "New workspace"),
    def(
        S,
        A::Sidebar,
        "sidebar",
        &["B"],
        "Sidebar (full / compact / hidden)",
    ),
    def(S, A::Update, "update", &["U"], "Update shelm"),
    def(S, A::Snippets, "snippets", &["X", "e"], "Snippets"),
    def(S, A::ClosePane, "close-pane", &["x"], "Close pane"),
    def(S, A::CloseTab, "close-tab", &["&"], "Close tab"),
    def(S, A::ScrollUp, "scroll-up", &["PageUp"], "Scroll output up"),
    def(
        S,
        A::ScrollDown,
        "scroll-down",
        &["PageDown", "]"],
        "Scroll output down",
    ),
    def(S, A::Palette, "palette", &[":"], "Command palette"),
    def(S, A::Help, "help", &["?"], "Help"),
    def(S, A::Quit, "quit", &["q"], "Quit shelm"),
    def(H, A::Connect, "connect", &["Enter"], "Connect in new tab"),
    def(
        H,
        A::ConnectSplit,
        "connect-split",
        &["v", "S-Enter", "M-Enter"],
        "Connect in split",
    ),
    def(H, A::SftpTab, "sftp", &["s"], "SFTP in new tab"),
    def(H, A::Forwards, "forwards", &["f"], "Port forwarding"),
    def(H, A::Snippets, "snippets", &["x", "X"], "Snippets"),
    def(H, A::Workspaces, "workspaces", &["w", "W"], "Workspaces"),
    def(H, A::Update, "update", &["U"], "Update shelm"),
    def(H, A::Search, "search", &["/"], "Search hosts"),
    def(H, A::NewHost, "new-host", &["n"], "New host"),
    def(H, A::EditHost, "edit-host", &["e"], "Edit host"),
    def(
        H,
        A::DeleteHost,
        "delete-host",
        &["d", "Delete"],
        "Delete host",
    ),
    def(H, A::Import, "import", &["I"], "Import ~/.ssh/config"),
    def(H, A::Identities, "identities", &["i"], "Identities"),
    def(H, A::Groups, "groups", &["m"], "Groups and keychain"),
    def(
        H,
        A::ToggleVault,
        "lock-vault",
        &["L"],
        "Lock / unlock vault",
    ),
    def(
        H,
        A::KeyringRemember,
        "keyring-remember",
        &[],
        "Remember vault key in system keyring",
    ),
    def(
        H,
        A::KeyringForget,
        "keyring-forget",
        &[],
        "Remove vault key from system keyring",
    ),
    def(
        H,
        A::ChangePassword,
        "change-password",
        &["P"],
        "Change master password",
    ),
    def(H, A::History, "history", &["H"], "Connection history"),
    def(H, A::ThemeDefault, "theme-default", &[], "Theme: default"),
    def(H, A::ThemeLight, "theme-light", &[], "Theme: light"),
    def(
        H,
        A::ThemeHighContrast,
        "theme-high-contrast",
        &[],
        "Theme: high contrast",
    ),
    def(H, A::FilterNext, "next-filter", &["]"], "Next filter"),
    def(H, A::FilterPrev, "prev-filter", &["["], "Previous filter"),
    def(
        H,
        A::ToggleSort,
        "sort",
        &["o"],
        "Sort by name / recently used",
    ),
    def(H, A::Palette, "palette", &[":"], "Command palette"),
    def(H, A::Help, "help", &["?"], "Help"),
    def(H, A::Quit, "quit", &["q"], "Quit shelm"),
];

/// Daftar semua aksi dan tombol bawaannya dalam format `[keys]`, untuk
/// `shelm keys` (output CLI berbahasa Inggris, bisa langsung disalin).
pub fn default_keys_toml() -> String {
    let mut out = String::from(
        "# shelm default key bindings. Copy the lines you want to change, with\n\
         # their section header, into settings.toml, then restart shelm.\n\
         # Key syntax: \"q\", \"|\", \"C-x\" (Ctrl), \"M-x\" (Alt), \"S-Enter\" (Shift),\n\
         # Enter Tab Esc Space Backspace Delete Insert Home End PageUp PageDown\n\
         # Up Down Left Right F1-F12. An empty list [] means no key.\n\n",
    );
    out.push_str(&format!("[keys]\nprefix = {DEFAULT_PREFIX:?}\n"));
    for (scope, title) in [
        (
            Scope::Session,
            "Keys after the prefix (in a session and on the host list)",
        ),
        (Scope::Hosts, "Keys on the host list"),
    ] {
        out.push_str(&format!("\n# {title}\n[keys.{}]\n", scope.section()));
        let lines: Vec<(String, &str)> = ACTIONS
            .iter()
            .filter(|d| d.scope == scope)
            .map(|d| {
                let keys: Vec<String> = d.keys.iter().map(|k| format!("{k:?}")).collect();
                let value = match keys.as_slice() {
                    [one] => one.clone(),
                    _ => format!("[{}]", keys.join(", ")),
                };
                (format!("{} = {value}", d.id), d.label)
            })
            .collect();
        // Komentar sejajar: lebar mengikuti baris terpanjang.
        let w = lines
            .iter()
            .map(|(l, _)| l.chars().count())
            .max()
            .unwrap_or(0);
        for (line, label) in lines {
            out.push_str(&format!("{line:<w$} # {label}\n"));
        }
    }
    out
}

/// Prefix bawaan.
pub const DEFAULT_PREFIX: &str = "C-a";

/// Tombol yang tetap per scope (tidak bisa dipakai untuk aksi lain).
const FIXED_SESSION: &[&str] = &[
    "1", "2", "3", "4", "5", "6", "7", "8", "9", "H", "J", "K", "L", "S-Left", "S-Right", "S-Up",
    "S-Down",
];
const FIXED_HOSTS: &[&str] = &[
    "j", "k", "h", "l", "g", "G", "Up", "Down", "Left", "Right", "PageUp", "PageDown", "Home",
    "End", "Tab", "Esc", "1", "2", "3", "4", "5", "6", "7", "8", "9",
];

/// Tombol yang sudah dinormalkan, untuk dicocokkan dengan [`KeyEvent`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Key {
    code: KeyCode,
    mods: KeyModifiers,
}

impl Key {
    /// Normalkan: untuk huruf/simbol, Shift sudah tercermin di karakternya;
    /// Ctrl+huruf dibandingkan tanpa peduli huruf besar.
    fn new(code: KeyCode, mods: KeyModifiers) -> Self {
        let mut mods = mods & (KeyModifiers::CONTROL | KeyModifiers::ALT | KeyModifiers::SHIFT);
        let mut code = code;
        if let KeyCode::Char(c) = code {
            mods.remove(KeyModifiers::SHIFT);
            if mods.contains(KeyModifiers::CONTROL) {
                code = KeyCode::Char(c.to_ascii_lowercase());
            }
        }
        Self { code, mods }
    }

    pub fn from_event(k: &KeyEvent) -> Self {
        Self::new(k.code, k.modifiers)
    }

    /// Parse teks config: `"q"`, `"|"`, `"C-a"`, `"M-Enter"`, `"S-Enter"`,
    /// `"PageUp"`, `"F2"`. Awalan: `C-` Ctrl, `M-`/`A-` Alt, `S-` Shift.
    pub fn parse(s: &str) -> Result<Self, String> {
        let mut rest = s;
        let mut mods = KeyModifiers::NONE;
        while rest.len() > 2 && rest.as_bytes()[1] == b'-' {
            let m = match rest.as_bytes()[0].to_ascii_uppercase() {
                b'C' => KeyModifiers::CONTROL,
                b'M' | b'A' => KeyModifiers::ALT,
                b'S' => KeyModifiers::SHIFT,
                _ => break,
            };
            mods |= m;
            rest = &rest[2..];
        }
        let mut chars = rest.chars();
        let code = match (chars.next(), chars.next()) {
            (Some(c), None) => {
                if mods.contains(KeyModifiers::SHIFT) && c.is_ascii_alphabetic() {
                    KeyCode::Char(c.to_ascii_uppercase())
                } else {
                    KeyCode::Char(c)
                }
            }
            (None, _) => return Err("key is empty".into()),
            _ => match rest.to_ascii_lowercase().as_str() {
                "enter" | "return" => KeyCode::Enter,
                "tab" => KeyCode::Tab,
                "esc" | "escape" => KeyCode::Esc,
                "space" => KeyCode::Char(' '),
                "backspace" => KeyCode::Backspace,
                "delete" | "del" => KeyCode::Delete,
                "insert" => KeyCode::Insert,
                "home" => KeyCode::Home,
                "end" => KeyCode::End,
                "pageup" | "pgup" => KeyCode::PageUp,
                "pagedown" | "pgdn" => KeyCode::PageDown,
                "up" => KeyCode::Up,
                "down" => KeyCode::Down,
                "left" => KeyCode::Left,
                "right" => KeyCode::Right,
                f if f.starts_with('f')
                    && f[1..].parse::<u8>().is_ok_and(|n| (1..=12).contains(&n)) =>
                {
                    KeyCode::F(f[1..].parse().unwrap_or(1))
                }
                _ => return Err(format!("unknown key {s:?}")),
            },
        };
        Ok(Self::new(code, mods))
    }

    /// Teks untuk UI: `^a`, `Alt+Enter`, `Shift+Enter`, `PgUp`, `|`.
    pub fn display(&self) -> String {
        let base = match self.code {
            KeyCode::Char(' ') => "Space".to_string(),
            KeyCode::Char(c) => c.to_string(),
            KeyCode::Enter => "Enter".into(),
            KeyCode::Tab => "Tab".into(),
            KeyCode::Esc => "Esc".into(),
            KeyCode::Backspace => "Backspace".into(),
            KeyCode::Delete => "Delete".into(),
            KeyCode::Insert => "Insert".into(),
            KeyCode::Home => "Home".into(),
            KeyCode::End => "End".into(),
            KeyCode::PageUp => "PgUp".into(),
            KeyCode::PageDown => "PgDn".into(),
            KeyCode::Up => "↑".into(),
            KeyCode::Down => "↓".into(),
            KeyCode::Left => "←".into(),
            KeyCode::Right => "→".into(),
            KeyCode::F(n) => format!("F{n}"),
            other => format!("{other:?}"),
        };
        let mut out = String::new();
        if self.mods == KeyModifiers::CONTROL && matches!(self.code, KeyCode::Char(_)) {
            return format!("^{base}");
        }
        if self.mods.contains(KeyModifiers::CONTROL) {
            out.push_str("Ctrl+");
        }
        if self.mods.contains(KeyModifiers::ALT) {
            out.push_str("Alt+");
        }
        if self.mods.contains(KeyModifiers::SHIFT) {
            out.push_str("Shift+");
        }
        out + &base
    }
}

fn parse_all(keys: &[&str]) -> Vec<Key> {
    keys.iter().filter_map(|k| Key::parse(k).ok()).collect()
}

/// Peta tombol aktif: bawaan, ditimpa `[keys]`.
#[derive(Debug, Clone)]
pub struct Keymap {
    prefix: Key,
    lookup: HashMap<(Scope, Key), Action>,
    /// Tombol tiap aksi, berurutan (yang pertama ditampilkan).
    keys: HashMap<(Scope, Action), Vec<Key>>,
}

impl Default for Keymap {
    fn default() -> Self {
        Self::build(&KeysConfig::default()).0
    }
}

impl Keymap {
    /// Bangun dari config. Entri yang salah diabaikan dan dilaporkan
    /// (teks berbahasa Inggris, tampil sebagai flash saat start).
    pub fn build(cfg: &KeysConfig) -> (Self, Vec<String>) {
        let mut warn = Vec::new();
        let default_prefix = Key::parse(DEFAULT_PREFIX).expect("prefix bawaan valid");
        let prefix = match cfg.prefix.as_deref().map(Key::parse) {
            None => default_prefix,
            Some(Ok(k)) if matches!(k.code, KeyCode::Char(_)) && !k.mods.is_empty() => k,
            Some(Ok(_)) => {
                warn.push("keys.prefix must be Ctrl or Alt plus a key, e.g. \"C-b\"".into());
                default_prefix
            }
            Some(Err(e)) => {
                warn.push(format!("keys.prefix: {e}"));
                default_prefix
            }
        };

        let mut keys: HashMap<(Scope, Action), Vec<Key>> = HashMap::new();
        // Tombol dari user, per scope, untuk mendeteksi bentrok antar-entri user.
        let mut user_keys: HashMap<(Scope, Key), &str> = HashMap::new();
        for scope in [Scope::Session, Scope::Hosts] {
            let section = match scope {
                Scope::Session => &cfg.session,
                Scope::Hosts => &cfg.hosts,
            };
            let fixed = parse_all(match scope {
                Scope::Session => FIXED_SESSION,
                Scope::Hosts => FIXED_HOSTS,
            });
            for (id, spec) in section {
                let Some(d) = ACTIONS.iter().find(|d| d.scope == scope && d.id == id) else {
                    // Kesalahan paling mungkin: aksi ditaruh di bagian lain.
                    let other = match scope {
                        Scope::Session => Scope::Hosts,
                        Scope::Hosts => Scope::Session,
                    };
                    if ACTIONS.iter().any(|d| d.scope == other && d.id == id) {
                        warn.push(format!(
                            "keys.{}: {id:?} belongs in [keys.{}]",
                            scope.section(),
                            other.section()
                        ));
                    } else {
                        warn.push(format!("keys.{}: unknown action {id:?}", scope.section()));
                    }
                    continue;
                };
                let mut list = Vec::new();
                for text in spec.keys() {
                    let k = match Key::parse(text) {
                        Ok(k) => k,
                        Err(e) => {
                            warn.push(format!("keys.{}.{id}: {e}", scope.section()));
                            continue;
                        }
                    };
                    if k == prefix {
                        warn.push(format!(
                            "keys.{}.{id}: {text:?} is the prefix",
                            scope.section()
                        ));
                        continue;
                    }
                    if fixed.contains(&k) {
                        warn.push(format!(
                            "keys.{}.{id}: {text:?} is reserved",
                            scope.section()
                        ));
                        continue;
                    }
                    match user_keys.get(&(scope, k)) {
                        // Tombol yang sama ditulis dua kali untuk aksi ini: abaikan.
                        Some(other) if *other == id.as_str() => continue,
                        Some(other) => {
                            warn.push(format!(
                                "keys.{}.{id}: {text:?} is already used by {other}",
                                scope.section()
                            ));
                            continue;
                        }
                        None => {}
                    }
                    user_keys.insert((scope, k), id.as_str());
                    list.push(k);
                }
                // Semua tombolnya salah: tetap pakai bawaan. Daftar kosong
                // yang ditulis user (`[]`) berarti sengaja tanpa tombol.
                if list.is_empty() && !spec.keys().is_empty() {
                    continue;
                }
                keys.insert((scope, d.action), list);
            }
        }
        // Bawaan untuk aksi yang tidak diubah; tombol yang sudah dipakai user
        // untuk aksi lain dilepas dari aksi bawaannya.
        for d in ACTIONS {
            keys.entry((d.scope, d.action)).or_insert_with(|| {
                parse_all(d.keys)
                    .into_iter()
                    .filter(|k| !user_keys.contains_key(&(d.scope, *k)) && *k != prefix)
                    .collect()
            });
        }
        let mut lookup = HashMap::new();
        for ((scope, action), list) in &keys {
            for k in list {
                lookup.insert((*scope, *k), *action);
            }
        }
        (
            Self {
                prefix,
                lookup,
                keys,
            },
            warn,
        )
    }

    pub fn is_prefix(&self, k: &KeyEvent) -> bool {
        Key::from_event(k) == self.prefix
    }

    pub fn get(&self, scope: Scope, k: &KeyEvent) -> Option<Action> {
        self.lookup.get(&(scope, Key::from_event(k))).copied()
    }

    /// Prefix untuk ditampilkan, mis. `^a`.
    pub fn prefix_label(&self) -> String {
        self.prefix.display()
    }

    /// Prefix dalam bentuk panjang untuk kalimat, mis. `Ctrl+a`.
    pub fn prefix_long(&self) -> String {
        let mut out = String::new();
        if self.prefix.mods.contains(KeyModifiers::CONTROL) {
            out.push_str("Ctrl+");
        }
        if self.prefix.mods.contains(KeyModifiers::ALT) {
            out.push_str("Alt+");
        }
        match self.prefix.code {
            KeyCode::Char(c) => out.push(c),
            other => out.push_str(&format!("{other:?}")),
        }
        out
    }

    /// Byte yang dikirim ke remote saat prefix ditekan dua kali.
    pub fn prefix_bytes(&self) -> Vec<u8> {
        crate::prefix::key_bytes(self.prefix.code, self.prefix.mods)
    }

    /// Semua tombol sebuah aksi untuk ditampilkan (kosong = tidak ada tombol).
    pub fn labels(&self, scope: Scope, action: Action) -> Vec<String> {
        self.keys
            .get(&(scope, action))
            .map(|v| v.iter().map(Key::display).collect())
            .unwrap_or_default()
    }

    /// Tombol utama sebuah aksi. Untuk scope `Session` diawali prefix
    /// (`^a v`).
    pub fn label(&self, scope: Scope, action: Action) -> Option<String> {
        let k = self.labels(scope, action).into_iter().next()?;
        Some(match scope {
            Scope::Session => format!("{} {k}", self.prefix_label()),
            Scope::Hosts => k,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use shelm_core::KeySpec;

    fn ev(code: KeyCode, m: KeyModifiers) -> KeyEvent {
        KeyEvent::new(code, m)
    }

    /// Output `shelm keys` harus TOML valid dan sama dengan bawaan.
    #[test]
    fn default_keys_toml_is_valid_and_matches_defaults() {
        let text = default_keys_toml();
        let parsed: shelm_core::SettingsFile = toml::from_str(&text).unwrap();
        assert_eq!(parsed.keys.prefix.as_deref(), Some(DEFAULT_PREFIX));
        let (map, warn) = Keymap::build(&parsed.keys);
        assert!(warn.is_empty(), "{warn:?}");
        let def = Keymap::default();
        for d in ACTIONS {
            assert_eq!(
                map.labels(d.scope, d.action),
                def.labels(d.scope, d.action),
                "{}",
                d.id
            );
        }
    }

    #[test]
    fn parse_and_display() {
        let k = Key::parse("C-a").unwrap();
        assert_eq!(k.display(), "^a");
        assert_eq!(
            Key::from_event(&ev(KeyCode::Char('A'), KeyModifiers::CONTROL)),
            k
        );
        assert_eq!(Key::parse("M-Enter").unwrap().display(), "Alt+Enter");
        assert_eq!(Key::parse("S-Enter").unwrap().display(), "Shift+Enter");
        assert_eq!(Key::parse("S-n").unwrap(), Key::parse("N").unwrap());
        assert_eq!(Key::parse("pgup").unwrap().display(), "PgUp");
        assert_eq!(Key::parse("F5").unwrap().display(), "F5");
        assert_eq!(Key::parse("-").unwrap().display(), "-");
        assert_eq!(Key::parse("Space").unwrap().display(), "Space");
        assert!(Key::parse("F13").is_err());
        assert!(Key::parse("Banana").is_err());
        assert!(Key::parse("").is_err());
        // Shift pada huruf/simbol diabaikan karena sudah ada di karakternya.
        assert_eq!(
            Key::from_event(&ev(KeyCode::Char('|'), KeyModifiers::SHIFT)),
            Key::parse("|").unwrap()
        );
    }

    #[test]
    fn defaults_have_no_conflicts() {
        let (map, warn) = Keymap::build(&KeysConfig::default());
        assert!(warn.is_empty(), "{warn:?}");
        for scope in [Scope::Session, Scope::Hosts] {
            let mut seen = HashMap::new();
            for d in ACTIONS.iter().filter(|d| d.scope == scope) {
                for k in parse_all(d.keys) {
                    if let Some(prev) = seen.insert(k, d.id) {
                        panic!("{scope:?}: {k:?} dipakai {prev} dan {}", d.id);
                    }
                }
                assert_eq!(parse_all(d.keys).len(), d.keys.len(), "{}", d.id);
            }
        }
        let fixed_s = parse_all(FIXED_SESSION);
        let fixed_h = parse_all(FIXED_HOSTS);
        for d in ACTIONS {
            for k in parse_all(d.keys) {
                let fixed = match d.scope {
                    Scope::Session => &fixed_s,
                    Scope::Hosts => &fixed_h,
                };
                assert!(!fixed.contains(&k), "{} memakai tombol tetap", d.id);
            }
        }
        assert_eq!(
            map.label(Scope::Session, Action::SplitVertical).unwrap(),
            "^a v"
        );
        assert_eq!(
            map.labels(Scope::Hosts, Action::ConnectSplit),
            ["v", "Shift+Enter", "Alt+Enter"]
        );
        // Id unik per scope.
        for d in ACTIONS {
            assert_eq!(
                ACTIONS
                    .iter()
                    .filter(|o| o.scope == d.scope && o.id == d.id)
                    .count(),
                1,
                "{}",
                d.id
            );
        }
    }

    #[test]
    fn user_overrides_replace_defaults_and_steal_keys() {
        let mut cfg = KeysConfig {
            prefix: Some("C-b".into()),
            ..Default::default()
        };
        cfg.hosts
            .insert("new-host".into(), KeySpec::One("N".into()));
        // "e" bawaan edit-host diambil untuk snippets.
        cfg.hosts.insert(
            "snippets".into(),
            KeySpec::Many(vec!["e".into(), "x".into()]),
        );
        cfg.session.insert("zoom".into(), KeySpec::Many(vec![]));
        let (map, warn) = Keymap::build(&cfg);
        assert!(warn.is_empty(), "{warn:?}");
        let n = |c| ev(KeyCode::Char(c), KeyModifiers::NONE);
        assert!(map.is_prefix(&ev(KeyCode::Char('b'), KeyModifiers::CONTROL)));
        assert!(!map.is_prefix(&ev(KeyCode::Char('a'), KeyModifiers::CONTROL)));
        assert_eq!(map.prefix_label(), "^b");
        assert_eq!(map.prefix_bytes(), [0x02]);
        assert_eq!(map.get(Scope::Hosts, &n('N')), Some(Action::NewHost));
        assert_eq!(map.get(Scope::Hosts, &n('n')), None, "bawaan diganti");
        assert_eq!(map.get(Scope::Hosts, &n('e')), Some(Action::Snippets));
        assert!(map.labels(Scope::Hosts, Action::EditHost).is_empty());
        assert_eq!(map.get(Scope::Session, &n('z')), None);
        assert!(map.label(Scope::Session, Action::Zoom).is_none());
        assert_eq!(map.label(Scope::Session, Action::Help).unwrap(), "^b ?");
    }

    #[test]
    fn bad_entries_are_reported_and_ignored() {
        let mut cfg = KeysConfig {
            prefix: Some("x".into()),
            ..Default::default()
        };
        cfg.hosts
            .insert("teleport".into(), KeySpec::One("t".into()));
        cfg.hosts.insert(
            "new-host".into(),
            KeySpec::Many(vec!["j".into(), "Bogus".into(), "N".into()]),
        );
        cfg.hosts.insert("sort".into(), KeySpec::One("N".into()));
        cfg.session
            .insert("zoom".into(), KeySpec::One("C-a".into()));
        let (map, warn) = Keymap::build(&cfg);
        assert_eq!(warn.len(), 6, "{warn:?}");
        assert!(warn[0].starts_with("keys.prefix must be"), "{warn:?}");
        assert!(
            warn.iter()
                .any(|w| w.contains("unknown action \"teleport\""))
        );
        assert!(warn.iter().any(|w| w.contains("\"j\" is reserved")));
        assert!(warn.iter().any(|w| w.contains("unknown key \"Bogus\"")));
        // BTreeMap: new-host diproses sebelum sort, jadi N milik new-host.
        assert!(
            warn.iter()
                .any(|w| w.contains("keys.hosts.sort: \"N\" is already used by new-host"))
        );
        assert!(
            warn.iter()
                .any(|w| w.contains("keys.session.zoom: \"C-a\" is the prefix"))
        );
        // Aksi di bagian yang salah; tombol yang sama dua kali tidak bentrok.
        let mut cfg2 = KeysConfig::default();
        cfg2.session
            .insert("connect".into(), KeySpec::One("C".into()));
        cfg2.hosts.insert(
            "new-host".into(),
            KeySpec::Many(vec!["N".into(), "N".into()]),
        );
        let (_, w2) = Keymap::build(&cfg2);
        assert_eq!(w2, ["keys.session: \"connect\" belongs in [keys.hosts]"]);
        // Prefix kembali ke bawaan; entri yang valid tetap berlaku.
        assert_eq!(map.prefix_label(), "^a");
        assert_eq!(
            map.get(Scope::Hosts, &ev(KeyCode::Char('N'), KeyModifiers::SHIFT)),
            Some(Action::NewHost)
        );
    }
}
