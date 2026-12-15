//! Palet xterm 256 warna, dipakai untuk menjawab query warna (OSC 4/10/11).

/// Warna default foreground / background yang dilaporkan ke aplikasi remote.
/// Host terminal tetap memakai warnanya sendiri saat menggambar (Color::Reset).
pub const DEFAULT_FG: (u8, u8, u8) = (0xd0, 0xd0, 0xd0);
pub const DEFAULT_BG: (u8, u8, u8) = (0x1c, 0x1c, 0x1c);

const ANSI16: [(u8, u8, u8); 16] = [
    (0x00, 0x00, 0x00),
    (0xcd, 0x00, 0x00),
    (0x00, 0xcd, 0x00),
    (0xcd, 0xcd, 0x00),
    (0x00, 0x00, 0xee),
    (0xcd, 0x00, 0xcd),
    (0x00, 0xcd, 0xcd),
    (0xe5, 0xe5, 0xe5),
    (0x7f, 0x7f, 0x7f),
    (0xff, 0x00, 0x00),
    (0x00, 0xff, 0x00),
    (0xff, 0xff, 0x00),
    (0x5c, 0x5c, 0xff),
    (0xff, 0x00, 0xff),
    (0x00, 0xff, 0xff),
    (0xff, 0xff, 0xff),
];

/// RGB untuk indeks warna xterm 0..=255.
pub fn xterm_rgb(index: u8) -> (u8, u8, u8) {
    match index {
        0..=15 => ANSI16[index as usize],
        16..=231 => {
            let i = index - 16;
            let level = |v: u8| if v == 0 { 0 } else { 55 + v * 40 };
            (level(i / 36), level((i / 6) % 6), level(i % 6))
        }
        232..=255 => {
            let v = 8 + (index - 232) * 10;
            (v, v, v)
        }
    }
}

/// RGB untuk indeks warna terminal yang lebih luas (0..=255 palet, 256 = fg,
/// 257 = bg, 258 = cursor, sisanya fallback ke fg).
pub fn default_rgb(index: usize) -> (u8, u8, u8) {
    match index {
        0..=255 => xterm_rgb(index as u8),
        257 => DEFAULT_BG,
        _ => DEFAULT_FG,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cube_and_gray() {
        assert_eq!(xterm_rgb(16), (0, 0, 0));
        assert_eq!(xterm_rgb(196), (255, 0, 0));
        assert_eq!(xterm_rgb(231), (255, 255, 255));
        assert_eq!(xterm_rgb(232), (8, 8, 8));
        assert_eq!(xterm_rgb(255), (238, 238, 238));
    }
}
