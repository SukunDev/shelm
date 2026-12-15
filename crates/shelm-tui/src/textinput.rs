//! Editor satu baris sederhana untuk form dan prompt.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

#[derive(Debug, Clone, Default)]
pub struct LineInput {
    text: String,
    /// Posisi kursor dalam jumlah karakter.
    cursor: usize,
    pub masked: bool,
}

impl LineInput {
    pub fn new(text: impl Into<String>) -> Self {
        let text = text.into();
        let cursor = text.chars().count();
        Self {
            text,
            cursor,
            masked: false,
        }
    }

    pub fn masked() -> Self {
        Self {
            masked: true,
            ..Default::default()
        }
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn take(&mut self) -> String {
        self.cursor = 0;
        std::mem::take(&mut self.text)
    }

    pub fn clear(&mut self) {
        self.take();
    }

    fn byte_at(&self, char_idx: usize) -> usize {
        self.text
            .char_indices()
            .nth(char_idx)
            .map(|(i, _)| i)
            .unwrap_or(self.text.len())
    }

    /// Awal kata sebelum kursor (spasi di belakang kursor ikut dilewati).
    fn word_start(&self) -> usize {
        let chars: Vec<char> = self.text.chars().collect();
        let mut i = self.cursor;
        while i > 0 && chars[i - 1] == ' ' {
            i -= 1;
        }
        while i > 0 && chars[i - 1] != ' ' {
            i -= 1;
        }
        i
    }

    /// Akhir kata setelah kursor.
    fn word_end(&self) -> usize {
        let chars: Vec<char> = self.text.chars().collect();
        let mut i = self.cursor;
        while i < chars.len() && chars[i] == ' ' {
            i += 1;
        }
        while i < chars.len() && chars[i] != ' ' {
            i += 1;
        }
        i
    }

    fn delete_word_back(&mut self) {
        let start = self.word_start();
        let (a, b) = (self.byte_at(start), self.byte_at(self.cursor));
        self.text.replace_range(a..b, "");
        self.cursor = start;
    }

    /// Proses tombol edit. `true` bila tombol dipakai.
    pub fn handle_key(&mut self, k: &KeyEvent) -> bool {
        let len = self.text.chars().count();
        let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
        let alt = k.modifiers.contains(KeyModifiers::ALT);
        match k.code {
            KeyCode::Char('u') if ctrl => {
                let b = self.byte_at(self.cursor);
                self.text.replace_range(..b, "");
                self.cursor = 0;
            }
            // Hapus per kata. Ctrl+H ikut, karena banyak terminal mengirim
            // Ctrl+Backspace sebagai ^H.
            KeyCode::Char('w' | 'h') if ctrl => self.delete_word_back(),
            KeyCode::Backspace if ctrl || alt => self.delete_word_back(),
            KeyCode::Delete if ctrl => {
                let end = self.word_end();
                let (a, b) = (self.byte_at(self.cursor), self.byte_at(end));
                self.text.replace_range(a..b, "");
            }
            KeyCode::Left if ctrl || alt => self.cursor = self.word_start(),
            KeyCode::Right if ctrl || alt => self.cursor = self.word_end(),
            KeyCode::Char('a') if ctrl => self.cursor = 0,
            KeyCode::Char('e') if ctrl => self.cursor = len,
            KeyCode::Char(c) if !ctrl => {
                let b = self.byte_at(self.cursor);
                self.text.insert(b, c);
                self.cursor += 1;
            }
            KeyCode::Backspace if self.cursor > 0 => {
                self.cursor -= 1;
                let b = self.byte_at(self.cursor);
                self.text.remove(b);
            }
            KeyCode::Delete if self.cursor < len => {
                let b = self.byte_at(self.cursor);
                self.text.remove(b);
            }
            KeyCode::Left => self.cursor = self.cursor.saturating_sub(1),
            KeyCode::Right => self.cursor = (self.cursor + 1).min(len),
            KeyCode::Home => self.cursor = 0,
            KeyCode::End => self.cursor = len,
            KeyCode::Backspace | KeyCode::Delete => {}
            _ => return false,
        }
        true
    }

    /// Teks yang ditampilkan dan kolom kursor (dalam sel, dengan potongan bila
    /// melebihi `width`).
    pub fn view(&self, width: usize) -> (String, usize) {
        let shown: Vec<char> = if self.masked {
            std::iter::repeat_n('•', self.text.chars().count()).collect()
        } else {
            self.text.chars().collect()
        };
        let width = width.max(1);
        let start = (self.cursor + 1).saturating_sub(width);
        let visible: String = shown.iter().skip(start).take(width).collect();
        (visible, self.cursor - start)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crossterm::event::KeyModifiers as M;

    fn k(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, M::NONE)
    }

    #[test]
    fn edit_ops() {
        let mut i = LineInput::default();
        for c in "héllo".chars() {
            i.handle_key(&k(KeyCode::Char(c)));
        }
        i.handle_key(&k(KeyCode::Left));
        i.handle_key(&k(KeyCode::Backspace));
        assert_eq!(i.text(), "hélo");
        i.handle_key(&k(KeyCode::Home));
        i.handle_key(&k(KeyCode::Delete));
        assert_eq!(i.text(), "élo");
        i.handle_key(&KeyEvent::new(KeyCode::Char('e'), M::CONTROL));
        i.handle_key(&k(KeyCode::Char(' ')));
        i.handle_key(&k(KeyCode::Char('x')));
        i.handle_key(&KeyEvent::new(KeyCode::Char('w'), M::CONTROL));
        assert_eq!(i.text(), "élo ");
    }

    #[test]
    fn masked_view_scrolls() {
        let mut i = LineInput::masked();
        for c in "secret".chars() {
            i.handle_key(&k(KeyCode::Char(c)));
        }
        assert_eq!(i.view(4), ("•••".to_string(), 3));
        assert_eq!(i.text(), "secret");
    }
}

#[test]
fn ctrl_backspace_deletes_words() {
    let ctrl = |c| KeyEvent::new(c, KeyModifiers::CONTROL);
    let mut i = LineInput::new("ssh deploy@vps  ");
    i.handle_key(&ctrl(KeyCode::Backspace));
    assert_eq!(i.text(), "ssh ");
    i.handle_key(&ctrl(KeyCode::Char('h')));
    assert_eq!(i.text(), "");
    let mut i = LineInput::new("satu dua tiga");
    i.handle_key(&ctrl(KeyCode::Left));
    i.handle_key(&ctrl(KeyCode::Left));
    i.handle_key(&ctrl(KeyCode::Delete));
    assert_eq!(i.text(), "satu  tiga");
    i.handle_key(&ctrl(KeyCode::Right));
    i.handle_key(&KeyEvent::new(KeyCode::Backspace, KeyModifiers::ALT));
    assert_eq!(i.text(), "satu  ");
}
