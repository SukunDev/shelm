//! Wizard "Host baru": membuat host langkah demi langkah dengan penjelasan
//! di setiap langkah. Edit host tetap memakai form lengkap.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use shelm_core::keys::VAULT_PREFIX;
use shelm_core::{Host, HostsFile, IdentitiesFile, KeysFile};

use crate::app::{App, Modal};
use crate::hostlist::Source;
use crate::textinput::LineInput;
use crate::vault_ui::VaultModal;

pub const STEPS: [&str; 5] = ["Server", "Login", "Organize", "Advanced", "Summary"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Auth {
    Password,
    Keychain,
    NewKey,
    KeyFile,
    Identity,
}

pub const AUTHS: [(Auth, &str); 5] = [
    (Auth::Password, "Password / from group"),
    (Auth::Keychain, "Key from keychain"),
    (Auth::NewKey, "Generate new key"),
    (Auth::KeyFile, "Local key file"),
    (Auth::Identity, "Use identity"),
];

impl Auth {
    pub fn explain(self) -> &'static str {
        match self {
            Auth::Password => {
                "Uses the group's key if it has one. Otherwise, you're asked for the password when connecting and can save it to the vault."
            }
            Auth::Keychain => {
                "Uses a private key from the shelm keychain. No password to type, no file in ~/.ssh."
            }
            Auth::NewKey => {
                "shelm generates a new ed25519 key in the keychain. Then add its public key to ~/.ssh/authorized_keys on the server."
            }
            Auth::KeyFile => {
                "Uses a private key from a local file, e.g. ~/.ssh/id_ed25519. The file must still exist when connecting."
            }
            Auth::Identity => {
                "Uses an identity (user + key) from the identity manager (i). Handy when many servers share one account."
            }
        }
    }
}

/// Field yang bisa difokus di setiap langkah.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Field {
    Name,
    Address,
    Port,
    User,
    Method,
    KeyPick,
    NewKeyName,
    KeyPath,
    IdentityPick,
    Group,
    NewGroup,
    Tags,
    Jump,
    Proxy,
    Startup,
    Log,
    Color,
}

/// Pilihan rekam sesi di langkah Lanjutan (urutan = `log_sel`).
pub const LOG_CHOICES: [&str; 3] = ["Inherit from group", "Record to a log file", "Don't record"];

/// Pilihan warna aksen di langkah Lanjutan (urutan = `color_sel`):
/// (label, nilai di `hosts.toml`; `None` = ikut grup / defaults).
pub const COLOR_CHOICES: [(&str, Option<&str>); 7] = [
    ("Inherit from group", None),
    ("Red (production)", Some("red")),
    ("Yellow", Some("yellow")),
    ("Green", Some("green")),
    ("Blue", Some("blue")),
    ("Magenta", Some("magenta")),
    ("Cyan", Some("cyan")),
];

/// Hasil penanganan tombol oleh wizard yang perlu ditindaklanjuti App.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    None,
    Next,
    Cancel,
    Save,
    SaveConnect,
    CopyPublic,
}

pub struct HostWizard {
    pub step: usize,
    /// Field yang difokus (bukan indeks: daftar field berubah sesuai pilihan).
    pub focus: Field,
    pub name: LineInput,
    pub address: LineInput,
    pub port: LineInput,
    pub user: LineInput,
    pub method: usize,
    /// Key keychain terpilih (id, bukan indeks: daftar bisa berubah).
    pub key_id: Option<String>,
    pub new_key_name: LineInput,
    pub key_path: LineInput,
    pub identity_sel: usize,
    /// 0 = tanpa grup, 1..=n = grup, n+1 = grup baru.
    pub group_sel: usize,
    pub new_group: LineInput,
    pub tags: LineInput,
    /// 0 = langsung, 1..=n = host.
    pub jump_sel: usize,
    /// Proxy command: kosong = warisi grup, `-` = tanpa (M40).
    pub proxy: LineInput,
    pub startup: LineInput,
    /// Rekam sesi: 0 = ikut grup / defaults, 1 = ya, 2 = tidak.
    pub log_sel: usize,
    /// Indeks di [`COLOR_CHOICES`].
    pub color_sel: usize,
    pub error: Option<String>,
    /// Key yang dibuat wizard ini (id keychain).
    pub generated: Option<String>,
}

/// Pilihan daftar yang dipakai wizard (diurutkan seperti di layar).
pub struct Choices {
    pub keys: Vec<(String, String)>,
    pub identities: Vec<(String, String)>,
    pub groups: Vec<(String, String)>,
    pub hosts: Vec<(String, String)>,
}

impl Choices {
    pub fn from(file: &HostsFile, ids: &IdentitiesFile, keys: &KeysFile) -> Self {
        let sorted = |mut v: Vec<(String, String)>| {
            v.sort_by_key(|(_, n)| n.to_lowercase());
            v
        };
        Self {
            keys: sorted(
                keys.keys
                    .iter()
                    .map(|(id, k)| (id.clone(), k.name.clone()))
                    .collect(),
            ),
            identities: sorted(
                ids.identities
                    .keys()
                    .map(|id| (id.clone(), ids.display(id).to_string()))
                    .collect(),
            ),
            groups: sorted(
                file.groups
                    .keys()
                    .map(|id| (id.clone(), file.group_name(id).to_string()))
                    .collect(),
            ),
            hosts: sorted(
                file.hosts
                    .iter()
                    .map(|(id, h)| (id.clone(), h.name.clone()))
                    .collect(),
            ),
        }
    }
}

impl Default for HostWizard {
    fn default() -> Self {
        Self {
            step: 0,
            focus: Field::Name,
            name: LineInput::default(),
            address: LineInput::default(),
            port: LineInput::new("22"),
            user: LineInput::default(),
            method: 0,
            key_id: None,
            new_key_name: LineInput::default(),
            key_path: LineInput::new("~/.ssh/id_ed25519"),
            identity_sel: 0,
            group_sel: 0,
            new_group: LineInput::default(),
            tags: LineInput::default(),
            jump_sel: 0,
            proxy: LineInput::default(),
            startup: LineInput::default(),
            log_sel: 0,
            color_sel: 0,
            error: None,
            generated: None,
        }
    }
}

/// Geser indeks pilihan dalam daftar berisi `n`; `false` bila sudah di ujung.
fn shift(i: &mut usize, n: usize, down: bool) -> bool {
    if n == 0 {
        return false;
    }
    *i = (*i).min(n - 1);
    if down && *i + 1 < n {
        *i += 1;
        true
    } else if !down && *i > 0 {
        *i -= 1;
        true
    } else {
        false
    }
}

fn val(i: &LineInput) -> Option<String> {
    let v = i.text().trim();
    (!v.is_empty()).then(|| v.to_string())
}

impl HostWizard {
    pub fn auth(&self) -> Auth {
        AUTHS[self.method].0
    }

    /// Field yang tampil di langkah aktif, berurutan.
    pub fn fields(&self, c: &Choices) -> Vec<Field> {
        match self.step {
            0 => vec![Field::Name, Field::Address, Field::Port],
            1 => {
                // User selalu tampil agar susunan layar tidak berubah-ubah.
                let mut f = vec![Field::User, Field::Method];
                match self.auth() {
                    Auth::Keychain if !c.keys.is_empty() => f.push(Field::KeyPick),
                    Auth::NewKey if self.generated.is_none() => f.push(Field::NewKeyName),
                    Auth::KeyFile => f.push(Field::KeyPath),
                    Auth::Identity if !c.identities.is_empty() => f.push(Field::IdentityPick),
                    _ => {}
                }
                f
            }
            2 => {
                let mut f = vec![Field::Group];
                if self.group_sel == c.groups.len() + 1 {
                    f.push(Field::NewGroup);
                }
                f.push(Field::Tags);
                f
            }
            3 => vec![
                Field::Jump,
                Field::Proxy,
                Field::Startup,
                Field::Log,
                Field::Color,
            ],
            _ => Vec::new(),
        }
    }

    pub fn focused(&self, c: &Choices) -> Option<Field> {
        self.fields(c).contains(&self.focus).then_some(self.focus)
    }

    /// Pindah ke langkah `step`, fokus ke field pertamanya.
    pub fn enter_step(&mut self, step: usize, c: &Choices) {
        self.step = step;
        self.focus = self.fields(c).first().copied().unwrap_or(Field::Name);
        self.error = None;
    }

    /// Bila field yang difokus hilang (mis. ganti metode), fokus ke field yang masuk akal.
    fn normalize_focus(&mut self, c: &Choices) {
        let fields = self.fields(c);
        if !fields.contains(&self.focus) {
            self.focus = if fields.contains(&Field::Method) {
                Field::Method
            } else {
                fields.first().copied().unwrap_or(Field::Name)
            };
        }
    }

    /// Indeks key terpilih di daftar keychain (default: pertama).
    pub fn key_index(&self, c: &Choices) -> usize {
        self.key_id
            .as_ref()
            .and_then(|id| c.keys.iter().position(|(k, _)| k == id))
            .unwrap_or(0)
    }

    pub fn selected_key<'a>(&self, c: &'a Choices) -> Option<&'a (String, String)> {
        c.keys.get(self.key_index(c))
    }

    pub fn identity_index(&self, c: &Choices) -> usize {
        self.identity_sel.min(c.identities.len().saturating_sub(1))
    }

    /// Tangani satu tombol. Navigasi & isian diurus di sini; lanjut / simpan
    /// dikembalikan sebagai [`Action`] untuk App.
    pub fn on_key(&mut self, k: &KeyEvent, c: &Choices) -> Action {
        let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
        let last = STEPS.len() - 1;
        if self.step == last {
            match k.code {
                KeyCode::Esc | KeyCode::Left | KeyCode::Backspace => self.enter_step(last - 1, c),
                KeyCode::Enter => return Action::Save,
                KeyCode::Char('c') => return Action::SaveConnect,
                KeyCode::Char('p') => return Action::CopyPublic,
                KeyCode::Char(d @ '1'..='4') => self.enter_step(d as usize - '1' as usize, c),
                _ => {}
            }
            return Action::None;
        }

        self.normalize_focus(c);
        let fields = self.fields(c);
        let pos = fields.iter().position(|f| *f == self.focus).unwrap_or(0);
        let n = fields.len().max(1);
        match k.code {
            KeyCode::Char('s') if ctrl => return Action::Save,
            KeyCode::Esc => {
                if self.step == 0 {
                    return Action::Cancel;
                }
                self.enter_step(self.step - 1, c);
                return Action::None;
            }
            KeyCode::Enter => return Action::Next,
            KeyCode::Tab => self.focus = fields[(pos + 1) % n],
            KeyCode::BackTab => self.focus = fields[(pos + n - 1) % n],
            KeyCode::Up | KeyCode::Down => {
                let down = k.code == KeyCode::Down;
                // Daftar: geser pilihan; di ujung daftar, pindah ke field sebelah.
                let moved = self.shift_choice(self.focus, down, c);
                if moved {
                    self.error = None;
                } else if down && pos + 1 < fields.len() {
                    self.focus = fields[pos + 1];
                } else if !down && pos > 0 {
                    self.focus = fields[pos - 1];
                }
            }
            _ => {
                let f = self.focus;
                if let Some(inp) = self.input_mut(f) {
                    inp.handle_key(k);
                    self.error = None;
                }
            }
        }
        self.normalize_focus(c);
        Action::None
    }

    /// Geser pilihan daftar `f`; `false` di ujung daftar atau bila bukan daftar.
    fn shift_choice(&mut self, f: Field, down: bool, c: &Choices) -> bool {
        match f {
            Field::Method => shift(&mut self.method, AUTHS.len(), down),
            Field::KeyPick => {
                let mut i = self.key_index(c);
                let m = shift(&mut i, c.keys.len(), down);
                self.key_id = c.keys.get(i).map(|(id, _)| id.clone());
                m
            }
            Field::IdentityPick => {
                let mut i = self.identity_index(c);
                let m = shift(&mut i, c.identities.len(), down);
                self.identity_sel = i;
                m
            }
            Field::Group => shift(&mut self.group_sel, c.groups.len() + 2, down),
            Field::Jump => shift(&mut self.jump_sel, c.hosts.len() + 1, down),
            Field::Log => shift(&mut self.log_sel, LOG_CHOICES.len(), down),
            Field::Color => shift(&mut self.color_sel, COLOR_CHOICES.len(), down),
            _ => false,
        }
    }

    /// Roda mouse di atas daftar `f`: geser pilihannya, fokus tetap di sana.
    pub fn scroll_choice(&mut self, f: Field, down: bool, c: &Choices) {
        self.focus = f;
        self.shift_choice(f, down, c);
        self.error = None;
        self.normalize_focus(c);
    }

    /// Klik pilihan ke-`i` di daftar `f`.
    pub fn pick(&mut self, f: Field, i: usize, c: &Choices) {
        let set = |sel: &mut usize, n: usize| *sel = i.min(n.saturating_sub(1));
        match f {
            Field::Method => set(&mut self.method, AUTHS.len()),
            Field::KeyPick => {
                if let Some((id, _)) = c.keys.get(i) {
                    self.key_id = Some(id.clone());
                }
            }
            Field::IdentityPick => set(&mut self.identity_sel, c.identities.len()),
            Field::Group => set(&mut self.group_sel, c.groups.len() + 2),
            Field::Jump => set(&mut self.jump_sel, c.hosts.len() + 1),
            Field::Log => set(&mut self.log_sel, LOG_CHOICES.len()),
            Field::Color => set(&mut self.color_sel, COLOR_CHOICES.len()),
            _ => {}
        }
        self.focus = f;
        self.error = None;
        self.normalize_focus(c);
    }

    fn input_mut(&mut self, f: Field) -> Option<&mut LineInput> {
        Some(match f {
            Field::Name => &mut self.name,
            Field::Address => &mut self.address,
            Field::Port => &mut self.port,
            Field::User => &mut self.user,
            Field::NewKeyName => &mut self.new_key_name,
            Field::KeyPath => &mut self.key_path,
            Field::NewGroup => &mut self.new_group,
            Field::Tags => &mut self.tags,
            Field::Startup => &mut self.startup,
            Field::Proxy => &mut self.proxy,
            _ => return None,
        })
    }

    /// Validasi satu langkah.
    pub fn validate_step(&self, step: usize, c: &Choices) -> Result<(), String> {
        match step {
            0 => {
                let addr = val(&self.address).ok_or("Address is required (IP or domain)")?;
                if addr.contains(char::is_whitespace) {
                    return Err("Address must not contain spaces".into());
                }
                match self.port.text().trim().parse::<u16>() {
                    Ok(p) if p > 0 => Ok(()),
                    _ => Err("Port must be 1–65535 (usually 22)".into()),
                }
            }
            1 => match self.auth() {
                Auth::Keychain if c.keys.is_empty() => {
                    Err("Keychain is empty. Choose \"Generate new key\" or another method".into())
                }
                Auth::NewKey if self.generated.is_none() && val(&self.new_key_name).is_none() => {
                    Err("Enter a name for the new key".into())
                }
                Auth::KeyFile => match val(&self.key_path) {
                    None => Err("Enter the key file path".into()),
                    Some(p) if !shelm_core::expand_tilde(&p).is_file() => {
                        Err(format!("Key file not found: {p}"))
                    }
                    Some(_) => Ok(()),
                },
                Auth::Identity if c.identities.is_empty() => {
                    Err("No identities yet. Create one with i or choose another method".into())
                }
                _ => Ok(()),
            },
            2 if self.group_sel == c.groups.len() + 1 && val(&self.new_group).is_none() => {
                Err("Enter a name for the new group, or choose another group".into())
            }
            3 if self.jump_sel > 0 && self.proxy_command().is_some_and(|p| !p.is_empty()) => {
                Err(crate::form::PROXY_AND_JUMP.into())
            }
            _ => Ok(()),
        }
    }

    /// Nilai `proxy_command` untuk `hosts.toml`: kosong = warisi (`None`),
    /// `-` = tanpa proxy walau grup punya (`Some("")`), seperti form edit.
    pub fn proxy_command(&self) -> Option<String> {
        match val(&self.proxy)?.as_str() {
            "-" => Some(String::new()),
            v => Some(v.to_string()),
        }
    }

    /// Bangun Host. Grup baru dibuat di `file`. `NewKey` harus sudah dibuat.
    pub fn build(&self, file: &mut HostsFile, c: &Choices) -> Result<Host, String> {
        for s in 0..4 {
            self.validate_step(s, c)?;
        }
        let address = val(&self.address).unwrap_or_default();
        let port: u16 = self.port.text().trim().parse().unwrap_or(22);
        let (key, identity) = match self.auth() {
            Auth::Password => (None, None),
            Auth::Keychain => match self.selected_key(c) {
                Some((id, _)) => (Some(format!("{VAULT_PREFIX}{id}")), None),
                None => return Err("Select a key from the keychain".into()),
            },
            Auth::NewKey => match &self.generated {
                Some(id) => (Some(format!("{VAULT_PREFIX}{id}")), None),
                None => return Err("New key not generated yet".into()),
            },
            Auth::KeyFile => (val(&self.key_path), None),
            Auth::Identity => (
                None,
                c.identities
                    .get(self.identity_index(c))
                    .map(|(id, _)| id.clone()),
            ),
        };
        let group = match self.group_sel {
            0 => None,
            n if n <= c.groups.len() => Some(c.groups[n - 1].0.clone()),
            _ => val(&self.new_group).and_then(|g| file.ensure_group(&g)),
        };
        let jump = (self.jump_sel > 0)
            .then(|| c.hosts.get(self.jump_sel - 1).map(|(id, _)| id.clone()))
            .flatten();
        Ok(Host {
            proxy_command: self.proxy_command(),
            auth: None,
            certificate: None,
            host_key_alias: None,
            name: val(&self.name).unwrap_or_else(|| address.clone()),
            address,
            port: (port != 22).then_some(port),
            user: val(&self.user),
            key,
            identity,
            group,
            tags: self
                .tags
                .text()
                .split(',')
                .map(|t| t.trim().to_string())
                .filter(|t| !t.is_empty())
                .collect(),
            jump,
            startup: val(&self.startup),
            log: match self.log_sel {
                1 => Some(true),
                2 => Some(false),
                _ => None,
            },
            color: COLOR_CHOICES
                .get(self.color_sel)
                .and_then(|(_, v)| v.map(str::to_string)),
        })
    }
}

impl App {
    pub(crate) fn open_wizard(&mut self) {
        self.wizard = Some(HostWizard::default());
    }

    pub(crate) fn wizard_choices(&self) -> Choices {
        Choices::from(&self.file, &self.ids, &self.keys)
    }

    pub(crate) fn wizard_paste(&mut self, text: &str) {
        let c = self.wizard_choices();
        let Some(w) = &mut self.wizard else { return };
        if let Some(f) = w.focused(&c)
            && let Some(inp) = w.input_mut(f)
        {
            for ch in text.lines().next().unwrap_or("").chars() {
                inp.handle_key(&KeyEvent::from(KeyCode::Char(ch)));
            }
        }
    }

    pub(crate) fn wizard_key(&mut self, k: KeyEvent) {
        let c = self.wizard_choices();
        let Some(w) = &mut self.wizard else { return };
        match w.on_key(&k, &c) {
            Action::None => {}
            Action::Next => self.wizard_next(),
            Action::Cancel => self.wizard = None,
            Action::Save => self.wizard_save(false),
            Action::SaveConnect => self.wizard_save(true),
            Action::CopyPublic => self.wizard_copy_public(),
        }
    }

    fn wizard_next(&mut self) {
        let c = self.wizard_choices();
        let Some(w) = &mut self.wizard else { return };
        if let Err(e) = w.validate_step(w.step, &c) {
            w.error = Some(e);
            return;
        }
        // Langkah Login + "Buat key baru": buat key sekarang (butuh vault).
        if w.step == 1 && w.auth() == Auth::NewKey && w.generated.is_none() {
            let name = val(&w.new_key_name).unwrap_or_default();
            if !self.vault.is_unlocked() {
                let create = !self.vault.exists();
                self.modal = Some(Modal::Vault(VaultModal::new(create, Vec::new())));
                self.flash("Unlock the vault first, then press Enter again", false);
                return;
            }
            match shelm_ssh::keys::generate_ed25519(&name) {
                Ok(mat) => match self.store_key(mat, Some(())) {
                    Some(id) => {
                        self.flash(
                            "Key generated · copy its public key with p in Summary",
                            false,
                        );
                        if let Some(w) = &mut self.wizard {
                            w.key_id = Some(id.clone());
                            w.generated = Some(id);
                        }
                    }
                    None => return,
                },
                Err(e) => {
                    if let Some(w) = &mut self.wizard {
                        w.error = Some(format!("{e:#}"));
                    }
                    return;
                }
            }
        }
        let c = self.wizard_choices();
        if let Some(w) = &mut self.wizard {
            w.enter_step(w.step + 1, &c);
        }
    }

    fn wizard_copy_public(&mut self) {
        let id = self.wizard.as_ref().and_then(|w| w.generated.clone());
        let Some(public) = id.and_then(|id| self.keys.keys.get(&id).map(|k| k.public.clone()))
        else {
            return;
        };
        self.copy_to_clipboard(&public);
        self.flash(
            "Public key copied: paste it into ~/.ssh/authorized_keys on the server",
            false,
        );
    }

    fn wizard_save(&mut self, connect: bool) {
        let c = self.wizard_choices();
        let Some(w) = &mut self.wizard else { return };
        if w.auth() == Auth::NewKey && w.generated.is_none() {
            w.enter_step(1, &c);
            w.error = Some("Generate the key first: press Enter on the Login step".into());
            return;
        }
        let mut file = self.file.clone();
        let host = match w.build(&mut file, &c) {
            Ok(h) => h,
            Err(e) => {
                // Kembali ke langkah pertama yang bermasalah.
                let bad = (0..4)
                    .find(|&s| w.validate_step(s, &c).is_err())
                    .unwrap_or(w.step);
                w.enter_step(bad, &c);
                w.error = Some(e);
                return;
            }
        };
        let id = file.new_host_id(&host.name);
        let name = host.name.clone();
        file.hosts.insert(id.clone(), host);
        if let Err(e) = file.save(&self.paths.hosts_file()) {
            w.error = Some(format!("Failed to save: {e:#}"));
            return;
        }
        self.wizard = None;
        self.file = file;
        self.search.clear();
        self.list.set_query("");
        self.reload_entries(Some(Source::Shelm(id)));
        self.flash(format!("Host \"{name}\" saved"), false);
        if connect {
            self.connect_selected_pub();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn choices() -> Choices {
        let file: HostsFile = toml::from_str(
            "[groups.prod]\nname = \"Production\"\n[hosts.bastion]\nname = \"Bastion\"\naddress = \"b\"\n",
        )
        .unwrap();
        let ids: IdentitiesFile =
            toml::from_str("[identities.deploy]\nname = \"Deploy\"\nuser = \"deploy\"\n").unwrap();
        let mut keys = KeysFile::default();
        keys.keys.insert(
            "laptop".into(),
            shelm_core::KeyMeta {
                name: "Laptop".into(),
                ..Default::default()
            },
        );
        Choices::from(&file, &ids, &keys)
    }

    #[test]
    fn step_validation() {
        let c = choices();
        let mut w = HostWizard::default();
        assert!(w.validate_step(0, &c).unwrap_err().contains("Address"));
        w.address = LineInput::new("203.0.113.10");
        w.port = LineInput::new("abc");
        assert!(w.validate_step(0, &c).unwrap_err().contains("Port"));
        w.port = LineInput::new("22");
        assert!(w.validate_step(0, &c).is_ok());
        assert!(w.validate_step(1, &c).is_ok()); // user kosong = ikut grup/default
        w.method = 4;
        assert!(w.validate_step(1, &c).is_ok());
        w.method = 2; // key baru tanpa nama
        w.user = LineInput::new("root");
        assert!(w.validate_step(1, &c).unwrap_err().contains("name"));
        w.group_sel = c.groups.len() + 1; // grup baru tanpa nama
        assert!(w.validate_step(2, &c).is_err());
    }

    #[test]
    fn fields_follow_choices() {
        let c = choices();
        let mut w = HostWizard {
            step: 1,
            ..Default::default()
        };
        assert_eq!(w.fields(&c), [Field::User, Field::Method]);
        w.method = 1;
        assert_eq!(w.fields(&c), [Field::User, Field::Method, Field::KeyPick]);
        w.method = 4;
        assert_eq!(
            w.fields(&c),
            [Field::User, Field::Method, Field::IdentityPick]
        );
        w.step = 2;
        w.group_sel = c.groups.len() + 1;
        assert_eq!(w.fields(&c), [Field::Group, Field::NewGroup, Field::Tags]);
    }

    fn press(w: &mut HostWizard, c: &Choices, code: KeyCode) -> Action {
        w.on_key(&KeyEvent::from(code), c)
    }

    fn at_login(c: &Choices) -> HostWizard {
        let mut w = HostWizard {
            address: LineInput::new("10.0.0.1"),
            ..Default::default()
        };
        w.enter_step(1, c);
        w
    }

    /// Regresi: fokus tidak boleh "lompat" ke daftar lain saat cara login diganti.
    #[test]
    fn focus_stays_on_method_while_switching() {
        let c = choices();
        let mut w = at_login(&c);
        assert_eq!(w.focus, Field::User);
        press(&mut w, &c, KeyCode::Down);
        assert_eq!(w.focus, Field::Method);
        for _ in 0..4 {
            press(&mut w, &c, KeyCode::Down);
            assert_eq!(
                w.focus,
                Field::Method,
                "fokus pindah saat metode = {:?}",
                w.auth()
            );
        }
        assert_eq!(w.auth(), Auth::Identity);
        press(&mut w, &c, KeyCode::Up);
        assert_eq!((w.auth(), w.focus), (Auth::KeyFile, Field::Method));
        press(&mut w, &c, KeyCode::Up);
        assert_eq!((w.auth(), w.focus), (Auth::NewKey, Field::Method));
    }

    /// Regresi: panah di ujung daftar pindah ke field sebelah (bukan terjebak).
    #[test]
    fn arrows_leave_list_at_edges() {
        let c = choices();
        let mut w = at_login(&c);
        w.focus = Field::Method;
        press(&mut w, &c, KeyCode::Up); // metode pertama → ke User
        assert_eq!(w.focus, Field::User);
        w.focus = Field::Method;
        w.method = 4; // identitas, pilihan terakhir
        press(&mut w, &c, KeyCode::Down);
        assert_eq!(w.focus, Field::IdentityPick);
        press(&mut w, &c, KeyCode::Up); // identitas pertama → kembali ke metode
        assert_eq!((w.focus, w.auth()), (Field::Method, Auth::Identity));
    }

    /// Regresi: pilihan key disimpan per id, tidak bergeser saat daftar berubah.
    #[test]
    fn key_choice_survives_list_change() {
        let mut keys = KeysFile::default();
        for (id, name) in [("a", "Alpha"), ("z", "Zeta")] {
            keys.keys.insert(
                id.into(),
                shelm_core::KeyMeta {
                    name: name.into(),
                    ..Default::default()
                },
            );
        }
        let file = HostsFile::default();
        let ids = IdentitiesFile::default();
        let c1 = Choices::from(&file, &ids, &keys);
        let mut w = at_login(&c1);
        w.method = 1;
        w.focus = Field::KeyPick;
        press(&mut w, &c1, KeyCode::Down);
        assert_eq!(w.selected_key(&c1).unwrap().0, "z");
        keys.keys.insert(
            "b".into(),
            shelm_core::KeyMeta {
                name: "Beta".into(),
                ..Default::default()
            },
        );
        let c2 = Choices::from(&file, &ids, &keys);
        assert_eq!(w.selected_key(&c2).unwrap().0, "z");
        let mut hf = HostsFile::default();
        assert_eq!(
            w.build(&mut hf, &c2).unwrap().key.as_deref(),
            Some("vault:z")
        );
    }

    #[test]
    fn typing_goes_to_focused_field_and_keyfile_checked() {
        let c = choices();
        let mut w = at_login(&c);
        for ch in "root".chars() {
            press(&mut w, &c, KeyCode::Char(ch));
        }
        assert_eq!(w.user.text(), "root");
        w.focus = Field::Method;
        w.method = 3; // key file
        press(&mut w, &c, KeyCode::Tab);
        assert_eq!(w.focus, Field::KeyPath);
        w.key_path = LineInput::new("/tidak/ada/key");
        assert!(w.validate_step(1, &c).unwrap_err().contains("not found"));
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("k");
        std::fs::write(&path, "x").unwrap();
        w.key_path = LineInput::new(path.to_str().unwrap());
        assert!(w.validate_step(1, &c).is_ok());
    }

    #[test]
    fn step_keys() {
        let c = choices();
        let mut w = HostWizard::default();
        assert_eq!(press(&mut w, &c, KeyCode::Esc), Action::Cancel);
        assert_eq!(press(&mut w, &c, KeyCode::Enter), Action::Next);
        let mut w = at_login(&c);
        w.focus = Field::Method;
        assert_eq!(press(&mut w, &c, KeyCode::Esc), Action::None);
        assert_eq!((w.step, w.focus), (0, Field::Name));
        // Tab berputar mengikuti daftar field yang sedang tampil.
        let mut w = at_login(&c);
        w.method = 1;
        let order: Vec<Field> = (0..4)
            .map(|_| {
                press(&mut w, &c, KeyCode::Tab);
                w.focus
            })
            .collect();
        assert_eq!(
            order,
            [Field::Method, Field::KeyPick, Field::User, Field::Method]
        );
    }

    #[test]
    fn build_host() {
        let c = choices();
        let mut file = HostsFile::default();
        let mut w = HostWizard {
            address: LineInput::new("10.0.0.5"),
            port: LineInput::new("2222"),
            user: LineInput::new("root"),
            method: 1,
            group_sel: c.groups.len() + 1,
            new_group: LineInput::new("Staging"),
            tags: LineInput::new("web, api"),
            jump_sel: 1,
            startup: LineInput::new("cd /srv"),
            ..Default::default()
        };
        let h = w.build(&mut file, &c).unwrap();
        assert_eq!(
            (h.name.as_str(), h.port, h.user.as_deref()),
            ("10.0.0.5", Some(2222), Some("root"))
        );
        assert_eq!(h.key.as_deref(), Some("vault:laptop"));
        assert_eq!(h.group.as_deref(), Some("staging"));
        assert_eq!(h.jump.as_deref(), Some("bastion"));
        assert_eq!(h.tags, ["web", "api"]);
        assert_eq!(h.color, None, "bawaan: ikut grup");
        w.color_sel = 1;
        assert_eq!(
            w.build(&mut file, &c).unwrap().color.as_deref(),
            Some("red")
        );
        w.color_sel = 0;
        w.method = 0;
        w.port = LineInput::new("22");
        w.group_sel = 1;
        let h = w.build(&mut file, &c).unwrap();
        assert_eq!(
            (h.key, h.port, h.group.as_deref()),
            (None, None, Some("prod"))
        );
        w.method = 2; // key baru belum dibuat
        w.new_key_name = LineInput::new("x");
        assert!(w.build(&mut file, &c).is_err());
    }

    #[test]
    fn proxy_command_field() {
        let c = choices();
        let mut file = HostsFile::default();
        let mut w = HostWizard {
            address: LineInput::new("10.0.0.5"),
            ..Default::default()
        };
        w.enter_step(3, &c);
        assert_eq!(
            w.fields(&c),
            [
                Field::Jump,
                Field::Proxy,
                Field::Startup,
                Field::Log,
                Field::Color
            ]
        );
        // Kosong = warisi grup.
        assert_eq!(w.build(&mut file, &c).unwrap().proxy_command, None);
        // Diketik di field yang difokus (Tab dari Jump host).
        press(&mut w, &c, KeyCode::Tab);
        assert_eq!(w.focus, Field::Proxy);
        for ch in "nc %h %p".chars() {
            press(&mut w, &c, KeyCode::Char(ch));
        }
        assert_eq!(
            w.build(&mut file, &c).unwrap().proxy_command.as_deref(),
            Some("nc %h %p")
        );
        // Bentrok dengan jump host: ditolak di langkah Lanjutan.
        w.jump_sel = 1;
        assert_eq!(
            w.validate_step(3, &c).unwrap_err(),
            crate::form::PROXY_AND_JUMP
        );
        assert!(w.build(&mut file, &c).is_err());
        // `-` = tanpa proxy (memutus warisan grup), boleh bersama jump host.
        w.proxy = LineInput::new("-");
        assert!(w.validate_step(3, &c).is_ok());
        assert_eq!(
            w.build(&mut file, &c).unwrap().proxy_command.as_deref(),
            Some("")
        );
    }
}
