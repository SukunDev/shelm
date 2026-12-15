//! Konversi grid `alacritty_terminal` ke `ratatui::Buffer`.

use alacritty_terminal::event::EventListener;
use alacritty_terminal::term::Term;
use alacritty_terminal::term::cell::Flags;
use alacritty_terminal::term::color::Colors;
use alacritty_terminal::vte::ansi::{Color as AColor, CursorShape, NamedColor};
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};

use crate::backend::CursorInfo;

pub(crate) fn render<T: EventListener>(term: &Term<T>, area: Rect, buf: &mut Buffer) -> CursorInfo {
    let content = term.renderable_content();
    let offset = content.display_offset as i32;
    let colors = content.colors;

    for indexed in content.display_iter {
        let row = indexed.point.line.0 + offset;
        let col = indexed.point.column.0;
        if row < 0 || row as u16 >= area.height || col as u16 >= area.width {
            continue;
        }
        let pos = (area.x + col as u16, area.y + row as u16);
        let Some(out) = buf.cell_mut(pos) else {
            continue;
        };
        let cell = indexed.cell;

        if cell
            .flags
            .intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER)
        {
            // Ditutupi oleh glyph lebar di kolom sebelumnya; ratatui melewatinya saat diff.
            out.reset();
            continue;
        }

        let (style, hidden) = cell_style(cell.fg, cell.bg, cell.flags, colors);
        if hidden || cell.c == '\0' {
            out.set_symbol(" ");
        } else if let Some(extra) = cell.zerowidth() {
            let mut s = String::with_capacity(4 + extra.len() * 4);
            s.push(cell.c);
            s.extend(extra.iter());
            out.set_symbol(&s);
        } else {
            out.set_char(cell.c);
        }
        out.set_style(style);
    }

    let cursor = content.cursor;
    let pos = if cursor.shape == CursorShape::Hidden {
        None
    } else {
        let row = cursor.point.line.0 + offset;
        let col = cursor.point.column.0 as u16;
        (row >= 0 && (row as u16) < area.height && col < area.width)
            .then(|| (area.x + col, area.y + row as u16))
    };
    CursorInfo { pos }
}

fn cell_style(fg: AColor, bg: AColor, flags: Flags, colors: &Colors) -> (Style, bool) {
    let mut modifier = Modifier::empty();
    let mut fg_color = to_color(fg, colors);
    if let AColor::Named(n) = fg
        && is_dim(n)
    {
        modifier |= Modifier::DIM;
    }
    if flags.contains(Flags::BOLD) {
        modifier |= Modifier::BOLD;
    }
    if flags.contains(Flags::DIM) {
        modifier |= Modifier::DIM;
    }
    if flags.contains(Flags::ITALIC) {
        modifier |= Modifier::ITALIC;
    }
    if flags.intersects(Flags::ALL_UNDERLINES) {
        modifier |= Modifier::UNDERLINED;
    }
    if flags.contains(Flags::STRIKEOUT) {
        modifier |= Modifier::CROSSED_OUT;
    }
    if flags.contains(Flags::INVERSE) {
        modifier |= Modifier::REVERSED;
    }
    let hidden = flags.contains(Flags::HIDDEN);
    if hidden {
        fg_color = to_color(bg, colors);
    }
    let style = Style::default()
        .fg(fg_color)
        .bg(to_color(bg, colors))
        .add_modifier(modifier);
    (style, hidden)
}

fn is_dim(n: NamedColor) -> bool {
    (n as usize) >= NamedColor::DimBlack as usize && n != NamedColor::BrightForeground
}

/// Peta warna alacritty → ratatui. Warna 0–15 dan fg/bg default dibiarkan
/// mengikuti tema host terminal, kecuali aplikasi menimpanya lewat OSC 4/10/11.
pub(crate) fn to_color(c: AColor, colors: &Colors) -> Color {
    let rgb = |r: alacritty_terminal::vte::ansi::Rgb| Color::Rgb(r.r, r.g, r.b);
    match c {
        AColor::Spec(v) => rgb(v),
        AColor::Indexed(i) => colors[i as usize].map(rgb).unwrap_or(Color::Indexed(i)),
        AColor::Named(n) => {
            if let Some(v) = colors[n] {
                return rgb(v);
            }
            let idx = n as usize;
            match n {
                _ if idx < 16 => Color::Indexed(idx as u8),
                NamedColor::Foreground
                | NamedColor::Background
                | NamedColor::BrightForeground
                | NamedColor::DimForeground
                | NamedColor::Cursor => Color::Reset,
                // Dim* : warna dasar 0–7; atribut DIM ditambahkan di cell_style.
                _ => Color::Indexed((idx - NamedColor::DimBlack as usize) as u8),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use ratatui::buffer::Buffer;
    use ratatui::layout::Rect;
    use ratatui::style::{Color, Modifier};

    use crate::{AlacrittyBackend, TerminalBackend};

    fn draw(bytes: &[u8], cols: u16, rows: u16) -> (Buffer, crate::CursorInfo) {
        let (b, _ch) = AlacrittyBackend::new(cols, rows);
        b.process(bytes);
        let area = Rect::new(0, 0, cols, rows);
        let mut buf = Buffer::empty(area);
        let c = b.render(area, &mut buf);
        (buf, c)
    }

    #[test]
    fn truecolor_and_indexed() {
        let (buf, _) = draw(
            b"\x1b[38;2;10;20;30mA\x1b[0m\x1b[48;5;196mB\x1b[31mC",
            10,
            2,
        );
        assert_eq!(buf[(0, 0)].symbol(), "A");
        assert_eq!(buf[(0, 0)].fg, Color::Rgb(10, 20, 30));
        assert_eq!(buf[(1, 0)].bg, Color::Indexed(196));
        assert_eq!(buf[(2, 0)].fg, Color::Indexed(1));
        assert_eq!(buf[(3, 0)].fg, Color::Reset);
    }

    #[test]
    fn attributes() {
        let (buf, _) = draw(b"\x1b[1;3;4;7mX", 10, 2);
        let m = buf[(0, 0)].modifier;
        assert!(m.contains(
            Modifier::BOLD | Modifier::ITALIC | Modifier::UNDERLINED | Modifier::REVERSED
        ));
    }

    #[test]
    fn wide_char_occupies_two_cells() {
        let (buf, cursor) = draw("你|".as_bytes(), 10, 2);
        assert_eq!(buf[(0, 0)].symbol(), "你");
        assert_eq!(buf[(2, 0)].symbol(), "|");
        assert_eq!(cursor.pos, Some((3, 0)));
    }

    #[test]
    fn combining_mark_kept() {
        let (buf, _) = draw("e\u{301}x".as_bytes(), 10, 2);
        assert_eq!(buf[(0, 0)].symbol(), "e\u{301}");
        assert_eq!(buf[(1, 0)].symbol(), "x");
    }

    #[test]
    fn hidden_cursor() {
        let (_, cursor) = draw(b"ab\x1b[?25l", 10, 2);
        assert_eq!(cursor.pos, None);
    }

    #[test]
    fn render_offset_area() {
        let (b, _ch) = AlacrittyBackend::new(4, 1);
        b.process(b"hi");
        let mut buf = Buffer::empty(Rect::new(0, 0, 10, 5));
        let c = b.render(Rect::new(3, 2, 4, 1), &mut buf);
        assert_eq!(buf[(3, 2)].symbol(), "h");
        assert_eq!(c.pos, Some((5, 2)));
    }
}
