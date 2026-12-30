//! Tampilan menu klik kanan (M55).

use crossterm::event::{KeyCode, KeyEvent};
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Clear, List, ListItem, Padding};

use super::theme;
use super::{accent, dim};
use crate::app::App;
use crate::hits::{Hit, draw_list};
use crate::menu::Menu;

impl App {
    pub(super) fn draw_menu(&self, f: &mut Frame, m: &Menu, area: Rect) {
        let r = m.rect(area);
        {
            // Klik di luar menutup menu; bingkainya sendiri tidak.
            let mut hits = self.hits.borrow_mut();
            hits.push(area, Hit::Key(KeyEvent::from(KeyCode::Esc)));
            hits.push(r, Hit::Block);
        }
        f.render_widget(Clear, r);
        let block = Block::bordered()
            .border_type(BorderType::Rounded)
            .border_style(Style::new().fg(accent()))
            .title(Span::styled(format!(" {} ", m.title), Style::new().bold()))
            .padding(Padding::horizontal(1));
        let inner = block.inner(r);
        f.render_widget(block, r);
        let w = inner.width as usize;
        let items: Vec<ListItem> = m
            .items
            .iter()
            .map(|i| {
                let used = i.label.chars().count() + i.key.chars().count();
                ListItem::new(Line::from(vec![
                    Span::raw(i.label.clone()),
                    Span::raw(" ".repeat(w.saturating_sub(used))),
                    Span::styled(i.key.clone(), dim()),
                ]))
            })
            .collect();
        let list = List::new(items).highlight_style(Style::new().bg(theme::selection()));
        draw_list(
            f,
            &self.hits,
            "menu",
            list,
            inner,
            m.items.len(),
            m.selected,
        );
    }
}
