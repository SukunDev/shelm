//! State machine prefix key ala tmux. Default prefix: `Ctrl+a`.

use std::time::{Duration, Instant};

use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};

use crate::layout::{Dir, SplitDir};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KeyOutcome {
    /// Bukan perintah prefix: diproses oleh view aktif.
    Forward(KeyEvent),
    /// Kirim byte mentah ke remote (prefix literal).
    SendBytes(Vec<u8>),
    Quit,
    /// Kembali ke daftar host.
    Hosts,
    /// Pindah ke tab sesi ke-n (1-based).
    GotoTab(usize),
    NextTab,
    PrevTab,
    /// Tutup pane aktif (tab ikut tertutup bila pane terakhir).
    ClosePane,
    CloseTab,
    Split(SplitDir),
    FocusPane(Dir),
    /// Geser pemisah pane ke arah ini.
    Resize(Dir),
    /// Samakan ukuran semua pane di tab.
    Equalize,
    Zoom,
    Broadcast,
    /// Nyalakan / matikan session log pane aktif.
    ToggleLog,
    CopyMode,
    /// Buka SFTP di samping pane aktif.
    Sftp,
    /// Panel port forwarding.
    Forwards,
    /// Panel workspace.
    Workspaces,
    /// Dialog update shelm.
    Update,
    /// Palette snippet.
    Snippets,
    Help,
    ScrollPageUp,
    ScrollPageDown,
    /// Tombol dipakai oleh state machine; tidak ada aksi lanjutan.
    Consumed,
}

/// Selama jendela ini, tombol resize bisa diulang tanpa prefix (ala tmux `-r`).
const REPEAT: Duration = Duration::from_secs(1);

#[derive(Debug, Default)]
pub struct Prefix {
    armed: bool,
    repeat_until: Option<Instant>,
}

/// Tombol resize setelah prefix: `H/J/K/L` atau Shift+panah.
fn resize_dir(k: &KeyEvent) -> Option<Dir> {
    let shift = k.modifiers.contains(KeyModifiers::SHIFT);
    match k.code {
        KeyCode::Char('H') => Some(Dir::Left),
        KeyCode::Char('J') => Some(Dir::Down),
        KeyCode::Char('K') => Some(Dir::Up),
        KeyCode::Char('L') => Some(Dir::Right),
        KeyCode::Left if shift => Some(Dir::Left),
        KeyCode::Down if shift => Some(Dir::Down),
        KeyCode::Up if shift => Some(Dir::Up),
        KeyCode::Right if shift => Some(Dir::Right),
        _ => None,
    }
}

fn is_prefix(k: &KeyEvent) -> bool {
    k.modifiers.contains(KeyModifiers::CONTROL)
        && matches!(k.code, KeyCode::Char(c) if c.eq_ignore_ascii_case(&'a'))
}

impl Prefix {
    pub fn is_armed(&self) -> bool {
        self.armed
    }

    pub fn on_key(&mut self, k: KeyEvent) -> KeyOutcome {
        if k.kind == KeyEventKind::Release {
            return KeyOutcome::Consumed;
        }
        if let Some(until) = self.repeat_until.take()
            && !self.armed
            && Instant::now() < until
            && let Some(dir) = resize_dir(&k)
        {
            self.repeat_until = Some(Instant::now() + REPEAT);
            return KeyOutcome::Resize(dir);
        }
        if !self.armed {
            if is_prefix(&k) {
                self.armed = true;
                return KeyOutcome::Consumed;
            }
            return KeyOutcome::Forward(k);
        }
        self.armed = false;
        if is_prefix(&k) {
            return KeyOutcome::SendBytes(vec![0x01]);
        }
        if let Some(dir) = resize_dir(&k) {
            self.repeat_until = Some(Instant::now() + REPEAT);
            return KeyOutcome::Resize(dir);
        }
        match k.code {
            KeyCode::Char('q') => KeyOutcome::Quit,
            KeyCode::Char('0' | 'w' | 'c') => KeyOutcome::Hosts,
            KeyCode::Char(d @ '1'..='9') => KeyOutcome::GotoTab(d as usize - '0' as usize),
            KeyCode::Char('n') => KeyOutcome::NextTab,
            KeyCode::Char('p') => KeyOutcome::PrevTab,
            KeyCode::Char('x') => KeyOutcome::ClosePane,
            KeyCode::Char('&') => KeyOutcome::CloseTab,
            KeyCode::Char('v' | '|' | '\\' | '%') => KeyOutcome::Split(SplitDir::Vertical),
            KeyCode::Char('-' | '"') => KeyOutcome::Split(SplitDir::Horizontal),
            KeyCode::Char('h') | KeyCode::Left => KeyOutcome::FocusPane(Dir::Left),
            KeyCode::Char('l') | KeyCode::Right => KeyOutcome::FocusPane(Dir::Right),
            KeyCode::Char('k') | KeyCode::Up => KeyOutcome::FocusPane(Dir::Up),
            KeyCode::Char('j') | KeyCode::Down => KeyOutcome::FocusPane(Dir::Down),
            KeyCode::Char('=') => KeyOutcome::Equalize,
            KeyCode::Char('z') => KeyOutcome::Zoom,
            KeyCode::Char('b') => KeyOutcome::Broadcast,
            KeyCode::Char('g') => KeyOutcome::ToggleLog,
            KeyCode::Char('[') => KeyOutcome::CopyMode,
            KeyCode::Char('s') => KeyOutcome::Sftp,
            KeyCode::Char('f') => KeyOutcome::Forwards,
            KeyCode::Char('W') => KeyOutcome::Workspaces,
            KeyCode::Char('U') => KeyOutcome::Update,
            KeyCode::Char('e') => KeyOutcome::Snippets,
            KeyCode::Char('?') => KeyOutcome::Help,
            KeyCode::PageUp => KeyOutcome::ScrollPageUp,
            KeyCode::Char(']') | KeyCode::PageDown => KeyOutcome::ScrollPageDown,
            _ => KeyOutcome::Consumed,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crossterm::event::KeyModifiers as M;

    fn k(code: KeyCode, m: M) -> KeyEvent {
        KeyEvent::new(code, m)
    }
    fn arm(p: &mut Prefix) {
        assert_eq!(
            p.on_key(k(KeyCode::Char('a'), M::CONTROL)),
            KeyOutcome::Consumed
        );
    }

    #[test]
    fn plain_keys_forwarded() {
        let mut p = Prefix::default();
        let a = k(KeyCode::Char('a'), M::NONE);
        assert_eq!(p.on_key(a), KeyOutcome::Forward(a));
    }

    #[test]
    fn double_prefix_sends_literal() {
        let mut p = Prefix::default();
        arm(&mut p);
        assert!(p.is_armed());
        assert_eq!(
            p.on_key(k(KeyCode::Char('a'), M::CONTROL)),
            KeyOutcome::SendBytes(vec![1])
        );
        assert!(!p.is_armed());
    }

    #[test]
    fn prefix_commands() {
        let mut p = Prefix::default();
        let cases = [
            (KeyCode::Char('q'), KeyOutcome::Quit),
            (KeyCode::Char('w'), KeyOutcome::Hosts),
            (KeyCode::Char('3'), KeyOutcome::GotoTab(3)),
            (KeyCode::Char('n'), KeyOutcome::NextTab),
            (KeyCode::Char('p'), KeyOutcome::PrevTab),
            (KeyCode::Char('x'), KeyOutcome::ClosePane),
            (KeyCode::Char('&'), KeyOutcome::CloseTab),
            (KeyCode::Char('v'), KeyOutcome::Split(SplitDir::Vertical)),
            (KeyCode::Char('|'), KeyOutcome::Split(SplitDir::Vertical)),
            (KeyCode::Char('-'), KeyOutcome::Split(SplitDir::Horizontal)),
            (KeyCode::Char('l'), KeyOutcome::FocusPane(Dir::Right)),
            (KeyCode::Up, KeyOutcome::FocusPane(Dir::Up)),
            (KeyCode::Char('z'), KeyOutcome::Zoom),
            (KeyCode::Char('b'), KeyOutcome::Broadcast),
            (KeyCode::Char('g'), KeyOutcome::ToggleLog),
            (KeyCode::Char('W'), KeyOutcome::Workspaces),
            (KeyCode::Char('['), KeyOutcome::CopyMode),
            (KeyCode::PageUp, KeyOutcome::ScrollPageUp),
            (KeyCode::Char('Q'), KeyOutcome::Consumed),
        ];
        for (code, want) in cases {
            arm(&mut p);
            assert_eq!(p.on_key(k(code, M::NONE)), want, "{code:?}");
        }
        let b = k(KeyCode::Char('b'), M::NONE);
        assert_eq!(p.on_key(b), KeyOutcome::Forward(b));
    }

    #[test]
    fn resize_keys_and_repeat() {
        let mut p = Prefix::default();
        arm(&mut p);
        assert_eq!(
            p.on_key(k(KeyCode::Char('='), M::NONE)),
            KeyOutcome::Equalize
        );
        arm(&mut p);
        // Panah biasa tetap memindah fokus; Shift+panah me-resize.
        assert_eq!(
            p.on_key(k(KeyCode::Left, M::NONE)),
            KeyOutcome::FocusPane(Dir::Left)
        );
        arm(&mut p);
        assert_eq!(
            p.on_key(k(KeyCode::Left, M::SHIFT)),
            KeyOutcome::Resize(Dir::Left)
        );
        // Dalam jendela ulang: H/J/K/L tanpa prefix.
        assert_eq!(
            p.on_key(k(KeyCode::Char('L'), M::SHIFT)),
            KeyOutcome::Resize(Dir::Right)
        );
        assert_eq!(
            p.on_key(k(KeyCode::Char('J'), M::SHIFT)),
            KeyOutcome::Resize(Dir::Down)
        );
        // Tombol lain mengakhiri jendela ulang dan diteruskan.
        let x = k(KeyCode::Char('x'), M::NONE);
        assert_eq!(p.on_key(x), KeyOutcome::Forward(x));
        let h = k(KeyCode::Char('H'), M::SHIFT);
        assert_eq!(p.on_key(h), KeyOutcome::Forward(h));
    }
}
