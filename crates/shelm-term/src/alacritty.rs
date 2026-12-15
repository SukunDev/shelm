use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Instant;

use alacritty_terminal::event::{Event, EventListener, WindowSize};
use alacritty_terminal::grid::{Dimensions, Scroll};
use alacritty_terminal::sync::FairMutex;
use alacritty_terminal::term::{Config, Term, TermMode};
use alacritty_terminal::vte::ansi::{Processor, Rgb};
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};

use crate::backend::{
    CursorInfo, GridPos, InputMode, MouseEnc, MouseMode, TermEvent, TerminalBackend,
};
use crate::{palette, render};

/// Ukuran grid yang dipakai untuk membuat/resize `Term`.
#[derive(Debug, Clone, Copy)]
struct Size {
    cols: usize,
    rows: usize,
}

impl Dimensions for Size {
    fn total_lines(&self) -> usize {
        self.rows
    }
    fn screen_lines(&self) -> usize {
        self.rows
    }
    fn columns(&self) -> usize {
        self.cols
    }
}

/// Penerima event dari `Term`. Dipanggil saat lock dipegang, jadi tidak boleh
/// mengunci backend lagi — hanya mengirim ke channel.
#[derive(Clone)]
struct Listener {
    reply_tx: UnboundedSender<Vec<u8>>,
    event_tx: UnboundedSender<TermEvent>,
    /// `cols << 16 | rows`, untuk menjawab TextAreaSizeRequest.
    size: Arc<AtomicU32>,
}

impl EventListener for Listener {
    fn send_event(&self, event: Event) {
        match event {
            Event::PtyWrite(s) => {
                let _ = self.reply_tx.send(s.into_bytes());
            }
            Event::ColorRequest(index, fmt) => {
                let (r, g, b) = palette::default_rgb(index);
                let _ = self.reply_tx.send(fmt(Rgb { r, g, b }).into_bytes());
            }
            Event::TextAreaSizeRequest(fmt) => {
                let packed = self.size.load(Ordering::Relaxed);
                let ws = WindowSize {
                    num_cols: (packed >> 16) as u16,
                    num_lines: (packed & 0xffff) as u16,
                    cell_width: 0,
                    cell_height: 0,
                };
                let _ = self.reply_tx.send(fmt(ws).into_bytes());
            }
            Event::Title(t) => {
                let _ = self.event_tx.send(TermEvent::Title(t));
            }
            Event::ResetTitle => {
                let _ = self.event_tx.send(TermEvent::ResetTitle);
            }
            Event::Bell => {
                let _ = self.event_tx.send(TermEvent::Bell);
            }
            Event::ClipboardStore(_, text) => {
                let _ = self.event_tx.send(TermEvent::Clipboard(text));
            }
            // ClipboardLoad (membaca clipboard host) sengaja tidak didukung.
            _ => {}
        }
    }
}

struct Inner {
    term: Term<Listener>,
    parser: Processor,
}

/// Backend emulator berbasis `alacritty_terminal`.
pub struct AlacrittyBackend {
    inner: FairMutex<Inner>,
    size: Arc<AtomicU32>,
}

/// Channel keluaran backend: balasan yang harus dikirim ke remote, dan event untuk UI.
pub type BackendChannels = (UnboundedReceiver<Vec<u8>>, UnboundedReceiver<TermEvent>);

impl AlacrittyBackend {
    pub fn new(cols: u16, rows: u16) -> (Self, BackendChannels) {
        let (reply_tx, reply_rx) = unbounded_channel();
        let (event_tx, event_rx) = unbounded_channel();
        let size = Arc::new(AtomicU32::new(pack(cols, rows)));
        let listener = Listener {
            reply_tx,
            event_tx,
            size: size.clone(),
        };
        let dims = Size {
            cols: cols.max(2) as usize,
            rows: rows.max(1) as usize,
        };
        let term = Term::new(Config::default(), &dims, listener);
        let backend = Self {
            inner: FairMutex::new(Inner {
                term,
                parser: Processor::new(),
            }),
            size,
        };
        (backend, (reply_rx, event_rx))
    }
}

fn pack(cols: u16, rows: u16) -> u32 {
    (cols as u32) << 16 | rows as u32
}

impl TerminalBackend for AlacrittyBackend {
    fn process(&self, bytes: &[u8]) {
        let mut guard = self.inner.lock_unfair();
        let inner = &mut *guard;
        inner.parser.advance(&mut inner.term, bytes);
    }

    fn resize(&self, cols: u16, rows: u16) {
        let cols = cols.max(2);
        let rows = rows.max(1);
        self.size.store(pack(cols, rows), Ordering::Relaxed);
        self.inner.lock().term.resize(Size {
            cols: cols as usize,
            rows: rows as usize,
        });
    }

    fn render(&self, area: Rect, buf: &mut Buffer) -> CursorInfo {
        let guard = self.inner.lock();
        render::render(&guard.term, area, buf)
    }

    fn input_mode(&self) -> InputMode {
        let mode = *self.inner.lock().term.mode();
        input_mode_from(mode)
    }

    fn scroll(&self, delta: i32) {
        let mut guard = self.inner.lock();
        if delta == 0 {
            if guard.term.grid().display_offset() != 0 {
                guard.term.scroll_display(Scroll::Bottom);
            }
        } else {
            guard.term.scroll_display(Scroll::Delta(delta));
        }
    }

    fn display_offset(&self) -> usize {
        self.inner.lock().term.grid().display_offset()
    }

    fn sync_deadline(&self) -> Option<Instant> {
        self.inner.lock().parser.sync_timeout().sync_timeout()
    }

    fn size(&self) -> (u16, u16) {
        let g = self.inner.lock();
        (g.term.columns() as u16, g.term.screen_lines() as u16)
    }

    fn history_len(&self) -> usize {
        self.inner.lock().term.grid().history_size()
    }

    fn cursor(&self) -> GridPos {
        let g = self.inner.lock();
        let p = g.term.grid().cursor.point;
        (p.line.0, p.column.0 as u16)
    }

    fn text(&self, a: GridPos, b: GridPos) -> String {
        use alacritty_terminal::index::{Column, Line};
        use alacritty_terminal::term::cell::Flags;
        let (start, end) = if a <= b { (a, b) } else { (b, a) };
        let g = self.inner.lock();
        let grid = g.term.grid();
        let top = -(grid.history_size() as i32);
        let bottom = grid.screen_lines() as i32 - 1;
        let last_col = grid.columns().saturating_sub(1);
        let mut out = String::new();
        for line in start.0.max(top)..=end.0.min(bottom) {
            let row = &grid[Line(line)];
            let c0 = if line == start.0 { start.1 as usize } else { 0 };
            let c1 = if line == end.0 {
                (end.1 as usize).min(last_col)
            } else {
                last_col
            };
            let mut s = String::new();
            for c in c0..=c1 {
                let cell = &row[Column(c)];
                if cell
                    .flags
                    .intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER)
                {
                    continue;
                }
                s.push(if cell.c == '\0' { ' ' } else { cell.c });
                if let Some(extra) = cell.zerowidth() {
                    s.extend(extra.iter());
                }
            }
            let wrapped = row[Column(last_col)].flags.contains(Flags::WRAPLINE);
            if wrapped && line != end.0 {
                out.push_str(&s);
            } else {
                out.push_str(s.trim_end());
                if line != end.0 {
                    out.push('\n');
                }
            }
        }
        out
    }

    fn flush_sync(&self) {
        let mut guard = self.inner.lock();
        let inner = &mut *guard;
        inner.parser.stop_sync(&mut inner.term);
    }
}

fn input_mode_from(mode: TermMode) -> InputMode {
    let mouse = if mode.contains(TermMode::MOUSE_MOTION) {
        MouseMode::Motion
    } else if mode.contains(TermMode::MOUSE_DRAG) {
        MouseMode::Drag
    } else if mode.contains(TermMode::MOUSE_REPORT_CLICK) {
        MouseMode::Click
    } else {
        MouseMode::Off
    };
    let mouse_enc = if mode.contains(TermMode::SGR_MOUSE) {
        MouseEnc::Sgr
    } else if mode.contains(TermMode::UTF8_MOUSE) {
        MouseEnc::Utf8
    } else {
        MouseEnc::X10
    };
    InputMode {
        app_cursor: mode.contains(TermMode::APP_CURSOR),
        app_keypad: mode.contains(TermMode::APP_KEYPAD),
        bracketed_paste: mode.contains(TermMode::BRACKETED_PASTE),
        focus_events: mode.contains(TermMode::FOCUS_IN_OUT),
        alt_screen: mode.contains(TermMode::ALT_SCREEN),
        alternate_scroll: mode.contains(TermMode::ALTERNATE_SCROLL),
        lnm: mode.contains(TermMode::LINE_FEED_NEW_LINE),
        mouse,
        mouse_enc,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn backend(cols: u16, rows: u16) -> (AlacrittyBackend, BackendChannels) {
        AlacrittyBackend::new(cols, rows)
    }

    fn row_text(b: &AlacrittyBackend, row: usize) -> String {
        let g = b.inner.lock();
        let grid = g.term.grid();
        let line = alacritty_terminal::index::Line(row as i32);
        (0..grid.columns())
            .map(|c| grid[line][alacritty_terminal::index::Column(c)].c)
            .collect::<String>()
            .trim_end()
            .to_string()
    }

    #[test]
    fn plain_text_and_newline() {
        let (b, _ch) = backend(20, 4);
        b.process(b"hello\r\nworld");
        assert_eq!(row_text(&b, 0), "hello");
        assert_eq!(row_text(&b, 1), "world");
    }

    #[test]
    fn cursor_position_report_is_answered() {
        let (b, (mut replies, _)) = backend(20, 4);
        b.process(b"ab\x1b[6n");
        assert_eq!(replies.try_recv().unwrap(), b"\x1b[1;3R");
    }

    #[test]
    fn device_attributes_answered() {
        let (b, (mut replies, _)) = backend(20, 4);
        b.process(b"\x1b[c");
        let r = replies.try_recv().unwrap();
        assert!(r.starts_with(b"\x1b[?"), "{r:?}");
    }

    #[test]
    fn background_color_query_answered() {
        let (b, (mut replies, _)) = backend(20, 4);
        b.process(b"\x1b]11;?\x07");
        let r = String::from_utf8(replies.try_recv().unwrap()).unwrap();
        assert!(r.starts_with("\x1b]11;rgb:"), "{r:?}");
    }

    #[test]
    fn modes_are_tracked() {
        let (b, _ch) = backend(20, 4);
        assert_eq!(b.input_mode().mouse, MouseMode::Off);
        b.process(b"\x1b[?1h\x1b[?2004h\x1b[?1002h\x1b[?1006h\x1b[?1049h");
        let m = b.input_mode();
        assert!(m.app_cursor && m.bracketed_paste && m.alt_screen);
        assert_eq!(m.mouse, MouseMode::Drag);
        assert_eq!(m.mouse_enc, MouseEnc::Sgr);
    }

    #[test]
    fn title_event() {
        let (b, (_, mut events)) = backend(20, 4);
        b.process(b"\x1b]2;judul\x07");
        assert_eq!(events.try_recv().unwrap(), TermEvent::Title("judul".into()));
    }

    #[test]
    fn scrollback_and_reset() {
        let (b, _ch) = backend(10, 3);
        for i in 0..10 {
            b.process(format!("{i}\r\n").as_bytes());
        }
        b.scroll(2);
        assert_eq!(b.display_offset(), 2);
        b.scroll(0);
        assert_eq!(b.display_offset(), 0);
    }

    #[test]
    fn text_extraction_with_wrap_and_history() {
        let (b, _ch) = backend(5, 3);
        // "abcdefg" ter-wrap di kolom 5; lalu baris baru "x".
        b.process(b"abcdefg\r\nx  \r\n1\r\n2\r\n3");
        assert!(b.history_len() > 0);
        let all = b.text((-(b.history_len() as i32), 0), (2, 4));
        assert!(all.starts_with("abcdefg\nx\n1"), "{all:?}");
        let (row, col) = b.cursor();
        assert_eq!((row, col), (2, 1));
        assert_eq!(b.text((2, 0), (2, 0)), "3");
    }

    #[test]
    fn clipboard_event_from_osc52() {
        let (b, (_, mut events)) = backend(20, 4);
        b.process(b"\x1b]52;c;aGFsbw==\x07");
        assert_eq!(
            events.try_recv().unwrap(),
            TermEvent::Clipboard("halo".into())
        );
    }

    #[test]
    fn resize_updates_grid() {
        let (b, (mut replies, _)) = backend(10, 3);
        b.resize(40, 12);
        b.process(b"\x1b[18t");
        assert_eq!(replies.try_recv().unwrap(), b"\x1b[8;12;40t");
    }
}
