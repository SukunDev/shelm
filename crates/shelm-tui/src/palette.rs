//! Command palette `^a :` / `:` (M28): cari dan jalankan aksi apa pun, connect
//! ke host, atau buka snippet, dengan pencarian fuzzy.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use crate::actions::{ACTIONS, Action, Scope};
use crate::app::{App, Modal, View};
use crate::hostlist::Source;
use crate::textinput::LineInput;

#[derive(Default)]
pub struct PalettePanel {
    pub input: LineInput,
    pub selected: usize,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Item {
    Action(Action),
    Connect(Source),
    Snippet(String),
}

/// Satu baris palette.
#[derive(Debug, Clone)]
pub struct Row {
    pub item: Item,
    pub label: String,
    /// Teks tambahan yang ikut dicari tapi tidak ditampilkan (alamat, tag).
    pub extra: String,
    /// Tombol aktif, mis. `^a v` (kosong untuk host / snippet).
    pub key: Option<String>,
}

/// Aksi yang hanya masuk akal di dalam tab sesi.
fn needs_tab(a: Action) -> bool {
    use Action as A;
    matches!(
        a,
        A::Hosts
            | A::ClosePane
            | A::CloseTab
            | A::SplitVertical
            | A::SplitHorizontal
            | A::FocusLeft
            | A::FocusRight
            | A::FocusUp
            | A::FocusDown
            | A::Equalize
            | A::Zoom
            | A::Broadcast
            | A::ToggleLog
            | A::CopyMode
            | A::SftpBeside
            | A::ScrollUp
            | A::ScrollDown
    )
}

/// Aksi daftar host yang bekerja pada host terpilih / tampilan daftar host:
/// hanya ditawarkan di daftar host. Connect diganti entri "Connect: <host>".
fn hosts_view_only(a: Action) -> bool {
    use Action as A;
    matches!(
        a,
        A::SftpTab | A::EditHost | A::DeleteHost | A::FilterNext | A::FilterPrev | A::ToggleSort
    )
}

/// Skor kecocokan `query` terhadap `hay` (keduanya huruf kecil); `None` bila
/// ada kata query yang tidak cocok. Awal teks > awal kata > potongan teks >
/// huruf berurutan.
pub fn score(query: &str, hay: &str) -> Option<i32> {
    let mut total = 0;
    for term in query.split_whitespace() {
        total += if hay.starts_with(term) {
            100
        } else if hay
            .split(|c: char| !c.is_alphanumeric())
            .any(|w| w.starts_with(term))
        {
            60
        } else if hay.contains(term) {
            40
        } else if crate::hostlist::fuzzy_match(term, hay) {
            10
        } else {
            return None;
        };
    }
    Some(total)
}

impl App {
    pub(crate) fn open_palette(&mut self) {
        self.modal = Some(Modal::Palette(PalettePanel::default()));
    }

    /// Semua baris yang berlaku di konteks sekarang, urutan bawaan.
    fn palette_rows(&self) -> Vec<Row> {
        let km = self.prefix.keymap();
        let in_tab = matches!(self.view, View::Tab(_));
        let mut rows: Vec<Row> = Vec::new();
        // Di sesi, versi prefix didahulukan; di daftar host, versi langsung.
        let order = if in_tab {
            [Scope::Session, Scope::Hosts]
        } else {
            [Scope::Hosts, Scope::Session]
        };
        for scope in order {
            for d in ACTIONS.iter().filter(|d| d.scope == scope) {
                let a = d.action;
                if matches!(a, Action::Palette | Action::Connect | Action::ConnectSplit)
                    || (needs_tab(a) && !in_tab)
                    || (hosts_view_only(a) && in_tab)
                    || (matches!(a, Action::NextTab | Action::PrevTab) && self.tabs.is_empty())
                    || rows.iter().any(|r| r.item == Item::Action(a))
                {
                    continue;
                }
                rows.push(Row {
                    item: Item::Action(a),
                    label: d.label.to_string(),
                    // Id juga dalam bentuk aslinya, mis. `high-contrast`.
                    extra: format!("{} {}", d.id.replace('-', " "), d.id),
                    key: km.label(scope, a),
                });
            }
        }
        for e in &self.list.entries {
            rows.push(Row {
                item: Item::Connect(e.source.clone()),
                label: format!("Connect: {}", e.host.name),
                extra: format!(
                    "{} {} {}",
                    e.target.host,
                    e.group_label,
                    e.host.tags.join(" ")
                ),
                key: None,
            });
        }
        for (id, s) in &self.snippets.snippets {
            rows.push(Row {
                item: Item::Snippet(id.clone()),
                label: match s.folder() {
                    Some(f) => format!("Snippet: {f}/{}", s.name),
                    None => format!("Snippet: {}", s.name),
                },
                extra: s.tags.join(" "),
                key: None,
            });
        }
        rows
    }

    /// Baris yang cocok dengan query, urut skor (stabil).
    pub(crate) fn palette_matches(&self, query: &str) -> Vec<Row> {
        let q = query.trim().to_lowercase();
        let rows = self.palette_rows();
        if q.is_empty() {
            return rows;
        }
        let mut scored: Vec<(i32, Row)> = rows
            .into_iter()
            .filter_map(|r| {
                let label = r.label.to_lowercase();
                // Label lebih penting daripada teks tambahan.
                let s = score(&q, &label)
                    .map(|s| s + 5)
                    .or_else(|| score(&q, &format!("{label} {}", r.extra.to_lowercase())))?;
                Some((s, r))
            })
            .collect();
        scored.sort_by_key(|(s, _)| std::cmp::Reverse(*s));
        scored.into_iter().map(|(_, r)| r).collect()
    }

    pub(crate) fn palette_key(&mut self, k: KeyEvent) {
        let Some(Modal::Palette(p)) = &mut self.modal else {
            return;
        };
        let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
        match k.code {
            KeyCode::Esc => self.modal = None,
            KeyCode::Up => p.selected = p.selected.saturating_sub(1),
            KeyCode::Char('p') if ctrl => p.selected = p.selected.saturating_sub(1),
            KeyCode::Down | KeyCode::Tab => p.selected += 1,
            KeyCode::Char('n') if ctrl => p.selected += 1,
            KeyCode::PageUp => p.selected = p.selected.saturating_sub(10),
            KeyCode::PageDown => p.selected += 10,
            KeyCode::Enter => {
                let query = p.input.text().to_string();
                let sel = p.selected;
                let rows = self.palette_matches(&query);
                let Some(row) = rows.get(sel.min(rows.len().saturating_sub(1))) else {
                    return;
                };
                let item = row.item.clone();
                self.modal = None;
                self.run_palette_item(item);
            }
            _ => {
                if p.input.handle_key(&k) {
                    p.selected = 0;
                }
            }
        }
        // Jaga pilihan tetap di dalam daftar.
        let query = match &self.modal {
            Some(Modal::Palette(p)) => p.input.text().to_string(),
            _ => return,
        };
        let n = self.palette_matches(&query).len();
        if let Some(Modal::Palette(p)) = &mut self.modal {
            p.selected = p.selected.min(n.saturating_sub(1));
        }
    }

    /// Ganti preset theme sekarang juga dan simpan ke `settings.toml` (M50).
    /// Aksen global (`accent`) tetap berlaku di atas preset baru.
    pub(crate) fn switch_theme(&mut self, name: &str) {
        let (theme, _) =
            crate::ui::theme::from_settings(Some(name), self.settings.accent.as_deref());
        crate::ui::theme::set(theme);
        if self.settings_broken {
            self.flash(
                format!(
                    "Theme applied, but not saved: {}",
                    crate::app::SETTINGS_BROKEN
                ),
                true,
            );
            return;
        }
        let mut s = self.settings.clone();
        s.theme = (name != "default").then(|| name.to_string());
        match s.save(&self.paths.settings_file()) {
            Ok(()) => {
                self.settings = s;
                self.flash(format!("Theme: {} · saved", name.replace('-', " ")), false);
            }
            Err(e) => self.flash(format!("Theme applied, but not saved: {e:#}"), true),
        }
    }

    /// Connect host `src` di tab baru (palette, riwayat koneksi).
    pub(crate) fn connect_source(&mut self, src: Source) {
        let Some(entry) = self.list.entries.iter().find(|e| e.source == src).cloned() else {
            return;
        };
        if let Some(e) = &entry.error {
            self.flash(format!("Failed to connect: {e}"), true);
            return;
        }
        if let Some(w) = &entry.warning {
            self.flash(w.clone(), false);
        }
        self.connect_in_new_tab(&entry);
    }

    fn run_palette_item(&mut self, item: Item) {
        match item {
            Item::Action(a) => self.run_action(a),
            Item::Connect(src) => self.connect_source(src),
            Item::Snippet(id) => {
                let name = self
                    .snippets
                    .snippets
                    .get(&id)
                    .map(|s| s.name.clone())
                    .unwrap_or_default();
                self.open_snippets();
                if let Some(Modal::Snippets(p)) = &mut self.modal {
                    p.filter = LineInput::new(name);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn score_prefers_prefix_then_word_then_substring() {
        let s = |q, h| score(q, h);
        assert!(s("split", "split left-right") > s("split", "connect in split"));
        assert!(s("split", "connect in split") > s("plit", "split left-right"));
        assert!(s("plit", "split left-right") > s("slr", "split left-right"));
        assert_eq!(s("zz", "split left-right"), None);
        // Semua kata harus cocok.
        assert!(s("close tab", "close tab").is_some());
        assert_eq!(s("close zoom", "close tab"), None);
    }
}
