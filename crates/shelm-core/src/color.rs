//! Warna aksen per host (M25): `color = "red"` atau `color = "#ff8800"`.

use std::fmt;

/// Nama warna yang diterima, sesuai 16 warna ANSI agar tetap terbaca di
/// terminal tanpa true color.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NamedColor {
    Red,
    Green,
    Yellow,
    Blue,
    Magenta,
    Cyan,
    White,
    Gray,
    LightRed,
    LightGreen,
    LightYellow,
    LightBlue,
    LightMagenta,
    LightCyan,
}

const NAMES: &[(&str, NamedColor)] = &[
    ("red", NamedColor::Red),
    ("green", NamedColor::Green),
    ("yellow", NamedColor::Yellow),
    ("blue", NamedColor::Blue),
    ("magenta", NamedColor::Magenta),
    ("cyan", NamedColor::Cyan),
    ("white", NamedColor::White),
    ("gray", NamedColor::Gray),
    ("light-red", NamedColor::LightRed),
    ("light-green", NamedColor::LightGreen),
    ("light-yellow", NamedColor::LightYellow),
    ("light-blue", NamedColor::LightBlue),
    ("light-magenta", NamedColor::LightMagenta),
    ("light-cyan", NamedColor::LightCyan),
];

/// Warna aksen host: nama ANSI atau RGB (`#rrggbb`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HostColor {
    Named(NamedColor),
    Rgb(u8, u8, u8),
}

impl HostColor {
    /// Nama yang bisa dipakai di `hosts.toml`, untuk pesan error dan bantuan.
    pub fn names() -> impl Iterator<Item = &'static str> {
        NAMES.iter().map(|(n, _)| *n)
    }

    /// Parse nama (tidak peka huruf besar; `light_red`, `lightred`, dan
    /// `grey` juga diterima) atau `#rrggbb`. Error berbahasa Inggris karena
    /// tampil di form.
    pub fn parse(s: &str) -> Result<Self, String> {
        let s = s.trim();
        if let Some(hex) = s.strip_prefix('#') {
            let ok = hex.len() == 6 && hex.chars().all(|c| c.is_ascii_hexdigit());
            if !ok {
                return Err("Color must be #rrggbb, e.g. #ff8800".into());
            }
            let byte = |i: usize| u8::from_str_radix(&hex[i..i + 2], 16).unwrap_or(0);
            return Ok(Self::Rgb(byte(0), byte(2), byte(4)));
        }
        let norm: String = s
            .to_ascii_lowercase()
            .chars()
            .filter(|c| !matches!(c, '-' | '_' | ' '))
            .collect();
        let norm = norm.replace("grey", "gray");
        NAMES
            .iter()
            .find(|(n, _)| n.replace('-', "") == norm)
            .map(|(_, c)| Self::Named(*c))
            .ok_or_else(|| "Color must be a name like red or blue, or #rrggbb".into())
    }

    /// Merah dianggap host production (badge PROD, konfirmasi snippet).
    pub fn is_red(&self) -> bool {
        matches!(
            self,
            Self::Named(NamedColor::Red) | Self::Named(NamedColor::LightRed)
        )
    }
}

impl fmt::Display for HostColor {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Named(c) => {
                let name = NAMES.iter().find(|(_, n)| n == c).map(|(s, _)| *s);
                f.write_str(name.unwrap_or("?"))
            }
            Self::Rgb(r, g, b) => write!(f, "#{r:02x}{g:02x}{b:02x}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_names_and_hex() {
        assert_eq!(
            HostColor::parse("Red").unwrap(),
            HostColor::Named(NamedColor::Red)
        );
        for s in ["light-blue", "light_blue", "LightBlue", " lightblue "] {
            assert_eq!(
                HostColor::parse(s).unwrap(),
                HostColor::Named(NamedColor::LightBlue),
                "{s}"
            );
        }
        assert_eq!(
            HostColor::parse("grey").unwrap(),
            HostColor::Named(NamedColor::Gray)
        );
        assert_eq!(
            HostColor::parse("#FF8800").unwrap(),
            HostColor::Rgb(255, 136, 0)
        );
        assert!(HostColor::parse("#ff88").is_err());
        assert!(HostColor::parse("#gg8800").is_err());
        assert!(HostColor::parse("orange").is_err());
        assert!(HostColor::parse("").is_err());
    }

    #[test]
    fn display_roundtrip_and_red() {
        for n in HostColor::names() {
            let c = HostColor::parse(n).unwrap();
            assert_eq!(c.to_string(), n);
        }
        assert_eq!(HostColor::Rgb(1, 2, 255).to_string(), "#0102ff");
        assert!(HostColor::parse("red").unwrap().is_red());
        assert!(HostColor::parse("light-red").unwrap().is_red());
        assert!(!HostColor::parse("#ff0000").unwrap().is_red());
        assert!(!HostColor::parse("yellow").unwrap().is_red());
    }
}
