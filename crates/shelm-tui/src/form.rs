//! Form generik + builder untuk host, grup, dan identity.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use shelm_core::{Group, Host, HostsFile, IdentitiesFile, Identity};

use crate::textinput::LineInput;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FormMode {
    New,
    Edit(String),
    /// Salin host dari ~/.ssh/config ke hosts.toml.
    Import(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FormKind {
    Host,
    Group,
    Identity,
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
    "Nama",
    "Alamat",
    "Port",
    "User",
    "Key file",
    "Identitas",
    "Grup",
    "Tag",
    "Startup",
];
const HOST_HINTS: &[&str] = &[
    "",
    "IP atau hostname",
    "22",
    "dari identitas / grup / user lokal",
    "~/.ssh/id_ed25519 (opsional)",
    "nama identitas (opsional)",
    "mis. Production",
    "pisahkan dengan koma",
    "perintah setelah login",
];
const GROUP_LABELS: &[&str] = &["Nama", "Parent", "User", "Port", "Key file", "Identitas"];
const GROUP_HINTS: &[&str] = &[
    "",
    "grup induk (opsional)",
    "berlaku untuk semua host di grup",
    "22",
    "~/.ssh/... (opsional)",
    "nama identitas (opsional)",
];
const IDENTITY_LABELS: &[&str] = &["Nama", "User", "Key file"];
const IDENTITY_HINTS: &[&str] = &[
    "mis. Deploy",
    "mis. root",
    "~/.ssh/... (opsional); password disimpan di vault saat login",
];

fn opt(o: &Option<String>) -> String {
    o.clone().unwrap_or_default()
}

impl Form {
    fn new(kind: FormKind, mode: FormMode, values: Vec<String>) -> Self {
        let (labels, hints) = match kind {
            FormKind::Host => (HOST_LABELS, HOST_HINTS),
            FormKind::Group => (GROUP_LABELS, GROUP_HINTS),
            FormKind::Identity => (IDENTITY_LABELS, IDENTITY_HINTS),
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
                h.tags.join(", "),
                opt(&h.startup),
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

    pub fn title(&self) -> &'static str {
        match (self.kind, &self.mode) {
            (FormKind::Host, FormMode::New) => " Host baru ",
            (FormKind::Host, FormMode::Edit(_)) => " Edit host ",
            (FormKind::Host, FormMode::Import(_)) => " Impor dari ~/.ssh/config ",
            (FormKind::Group, FormMode::Edit(_)) => " Edit grup ",
            (FormKind::Group, _) => " Grup baru ",
            (FormKind::Identity, FormMode::Edit(_)) => " Edit identitas ",
            (FormKind::Identity, _) => " Identitas baru ",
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
                .ok_or_else(|| "Port harus angka 1–65535".to_string()),
        }
    }

    fn identity_ref(&self, i: usize, ids: &IdentitiesFile) -> Result<Option<String>, String> {
        match self.val(i) {
            None => Ok(None),
            Some(name) => ids.find(&name).map(Some).ok_or_else(|| {
                format!("Identitas \"{name}\" tidak ada (buat dulu dengan tombol i)")
            }),
        }
    }

    /// Validasi form host. Grup baru dibuat di `file` bila perlu.
    pub fn build_host(&self, file: &mut HostsFile, ids: &IdentitiesFile) -> Result<Host, String> {
        let address = self.val(1).ok_or("Alamat wajib diisi")?;
        if address.contains(char::is_whitespace) {
            return Err("Alamat tidak boleh mengandung spasi".into());
        }
        let port = self.port(2)?;
        let identity = self.identity_ref(5, ids)?;
        let tags = self.fields[7]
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
            startup: self.val(8),
        })
    }

    /// Validasi form grup; `editing` = id grup yang diedit (untuk cek siklus parent).
    pub fn build_group(
        &self,
        file: &HostsFile,
        ids: &IdentitiesFile,
        editing: Option<&str>,
    ) -> Result<Group, String> {
        let name = self.val(0).ok_or("Nama grup wajib diisi")?;
        if let Some((id, _)) = file
            .groups
            .iter()
            .find(|(id, g)| g.name.eq_ignore_ascii_case(&name) && Some(id.as_str()) != editing)
        {
            return Err(format!("Nama grup sudah dipakai ({id})"));
        }
        let parent = match self.val(1) {
            None => None,
            Some(p) => {
                let id = file
                    .groups
                    .iter()
                    .find(|(id, g)| g.name.eq_ignore_ascii_case(&p) || id.eq_ignore_ascii_case(&p))
                    .map(|(id, _)| id.clone())
                    .ok_or_else(|| format!("Grup induk \"{p}\" tidak ada"))?;
                if let Some(me) = editing
                    && file.is_ancestor_or_self(me, &id)
                {
                    return Err("Grup induk membuat siklus".into());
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
        })
    }

    pub fn build_identity(
        &self,
        ids: &IdentitiesFile,
        editing: Option<&str>,
    ) -> Result<Identity, String> {
        let name = self.val(0).ok_or("Nama identitas wajib diisi")?;
        if let Some(id) = ids.find(&name)
            && Some(id.as_str()) != editing
        {
            return Err(format!("Nama identitas sudah dipakai ({id})"));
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
        set(&mut f, 7, "a, b ,");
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
                .contains("Identitas")
        );
        set(&mut f, 5, "");
        assert_eq!(f.build_host(&mut file, &ids()).unwrap().name, "host");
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
                .contains("siklus")
        );
        set(&mut f, 1, "");
        set(&mut f, 0, "b");
        assert!(
            f.build_group(&file, &ids(), Some("a"))
                .unwrap_err()
                .contains("sudah dipakai")
        );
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
