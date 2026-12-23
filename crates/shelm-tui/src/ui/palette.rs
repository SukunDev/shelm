//! Tampilan command palette (M28).

use super::theme;
use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ratatui::widgets::{List, ListItem, ListState, Paragraph};

use super::{accent, dialog, dim, fit_hints, hints, input_line};
use crate::app::App;
use crate::palette::PalettePanel;

impl App {
    pub(super) fn draw_palette(&self, f: &mut Frame, p: &PalettePanel, area: Rect) {
        let rows = self.palette_matches(p.input.text());
        let list_h = (rows.len() as u16).clamp(1, 14);
        let (r, block) = dialog(f, area, 72, list_h + 5, " Commands ", accent());
        let inner = block.inner(r);
        f.render_widget(block, r);
        let [input, list_area, foot] = Layout::vertical([
            Constraint::Length(2),
            Constraint::Min(1),
            Constraint::Length(1),
        ])
        .areas(inner);

        let (line, col) = input_line(&p.input, input.width.saturating_sub(3) as usize, true);
        f.render_widget(Paragraph::new(line), input);
        f.set_cursor_position((input.x + col, input.y));

        if rows.is_empty() {
            f.render_widget(Paragraph::new(Span::styled("No matches", dim())), list_area);
        } else {
            let w = list_area.width as usize;
            let items: Vec<ListItem> = rows
                .iter()
                .map(|row| {
                    let key = row.key.clone().unwrap_or_default();
                    let room = w.saturating_sub(key.chars().count() + 2);
                    let label: String = row.label.chars().take(room).collect();
                    let pad = w.saturating_sub(label.chars().count() + key.chars().count() + 1);
                    ListItem::new(Line::from(vec![
                        Span::raw(label),
                        Span::raw(" ".repeat(pad)),
                        Span::styled(key, Style::new().fg(accent())),
                    ]))
                })
                .collect();
            let mut state = ListState::default().with_selected(Some(p.selected));
            f.render_stateful_widget(
                List::new(items).highlight_style(Style::new().bg(theme::selection())),
                list_area,
                &mut state,
            );
        }
        f.render_widget(
            Paragraph::new(fit_hints(
                Line::from(hints(&[("Enter", "run"), ("↑↓", "move"), ("Esc", "close")])),
                foot.width,
            )),
            foot,
        );
    }
}
