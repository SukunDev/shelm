//! Urutan metode login (M41): field `auth` di host, grup, dan `[defaults]`.
//!
//! Nama mengikuti OpenSSH (`PreferredAuthentications`): `publickey`,
//! `password`, `keyboard-interactive`. Disimpan sebagai string di TOML agar
//! salah ketik tidak membuat seluruh `hosts.toml` gagal dibaca; validasinya
//! di [`parse_order`], dan host yang memakainya menampilkan error.

/// Satu metode login.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AuthMethod {
    PublicKey,
    Password,
    KeyboardInteractive,
}

/// Urutan bawaan bila `auth` tidak diisi di mana pun (perilaku sebelum M41).
pub const DEFAULT_ORDER: [AuthMethod; 3] = [
    AuthMethod::PublicKey,
    AuthMethod::Password,
    AuthMethod::KeyboardInteractive,
];

impl AuthMethod {
    /// Nama kanonik (OpenSSH).
    pub fn name(self) -> &'static str {
        match self {
            Self::PublicKey => "publickey",
            Self::Password => "password",
            Self::KeyboardInteractive => "keyboard-interactive",
        }
    }

    /// Nama kanonik atau singkatan (`key`, `kbd`), tanpa beda huruf besar.
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "publickey" | "key" => Some(Self::PublicKey),
            "password" => Some(Self::Password),
            "keyboard-interactive" | "kbd" => Some(Self::KeyboardInteractive),
            _ => None,
        }
    }
}

/// Validasi daftar `auth`: tidak kosong, semua nama dikenal. Duplikat dibuang
/// (kemunculan pertama menang).
pub fn parse_order(names: &[String]) -> Result<Vec<AuthMethod>, String> {
    let mut out = Vec::new();
    for n in names {
        let m = AuthMethod::parse(n).ok_or_else(|| {
            format!(
                "unknown method \"{}\" (use publickey, password, keyboard-interactive)",
                n.trim()
            )
        })?;
        if !out.contains(&m) {
            out.push(m);
        }
    }
    if out.is_empty() {
        return Err("no methods listed".into());
    }
    Ok(out)
}

/// Daftar nama kanonik dipisah koma, mis. `publickey, password`.
pub fn display(order: &[AuthMethod]) -> String {
    order
        .iter()
        .map(|m| m.name())
        .collect::<Vec<_>>()
        .join(", ")
}

/// Isian teks dipisah koma (form) menjadi daftar untuk `hosts.toml`.
/// Kosong = `None` (ikut grup); nama tidak dikenal = error.
pub fn parse_field(text: &str) -> Result<Option<Vec<String>>, String> {
    let parts: Vec<String> = text
        .split([',', ' '])
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect();
    if parts.is_empty() {
        return Ok(None);
    }
    let order = parse_order(&parts)?;
    Ok(Some(order.iter().map(|m| m.name().to_string()).collect()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use AuthMethod::*;

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| x.to_string()).collect()
    }

    #[test]
    fn parse_names_aliases_and_dups() {
        assert_eq!(
            parse_order(&s(&["kbd", "Password", "publickey", "key"])).unwrap(),
            [KeyboardInteractive, Password, PublicKey]
        );
        assert!(
            parse_order(&s(&["pasword"]))
                .unwrap_err()
                .contains("\"pasword\"")
        );
        assert_eq!(parse_order(&[]).unwrap_err(), "no methods listed");
    }

    #[test]
    fn form_field() {
        assert_eq!(parse_field("  ").unwrap(), None);
        assert_eq!(
            parse_field("password, kbd").unwrap(),
            Some(s(&["password", "keyboard-interactive"]))
        );
        assert_eq!(
            parse_field("key password").unwrap(),
            Some(s(&["publickey", "password"]))
        );
        assert!(parse_field("password, gssapi").is_err());
        assert_eq!(
            display(&DEFAULT_ORDER),
            "publickey, password, keyboard-interactive"
        );
    }
}
