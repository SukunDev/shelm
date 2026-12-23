//! Manager identitas, key, dan grup.

use super::dialogs::draw_form;
use super::theme;
use super::{accent, centered, dim, hints, key};

use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::Style;
use ratatui::text::{Line, Span, Text};
use ratatui::widgets::{Block, BorderType, Clear, List, ListItem, ListState, Padding, Paragraph};

use crate::app::App;
use crate::manage::{ManageKind, Manager};

impl App {
    pub(super) fn draw_manager(&self, f: &mut Frame, m: &Manager, area: Rect) {
        let items = self.manager_items(m.kind);
        let h = (items.len() as u16 + 7).clamp(10, area.height.saturating_sub(2));
        let r = centered(area, 80, h);
        f.render_widget(Clear, r);
        let tab = |k: ManageKind, label: &'static str| {
            if m.kind == k {
                Span::styled(
                    format!(" {label} "),
                    Style::new().fg(theme::on_accent()).bg(accent()).bold(),
                )
            } else {
                Span::styled(format!(" {label} "), dim())
            }
        };
        let block = Block::bordered()
            .border_type(BorderType::Rounded)
            .border_style(Style::new().fg(accent()))
            .title(Line::from(vec![
                Span::raw(" "),
                tab(ManageKind::Groups, "Groups"),
                Span::raw(" "),
                tab(ManageKind::Identities, "Identities"),
                Span::raw(" "),
                tab(ManageKind::Keys, "Keychain"),
                Span::raw(" "),
            ]))
            .padding(Padding::horizontal(1));
        let inner = block.inner(r);
        f.render_widget(block, r);
        let [list_area, foot] =
            Layout::vertical([Constraint::Min(1), Constraint::Length(2)]).areas(inner);

        if items.is_empty() {
            let what = match m.kind {
                ManageKind::Groups => "groups",
                ManageKind::Identities => "identities",
                ManageKind::Keys => "keys in the keychain",
            };
            let add = if m.kind == ManageKind::Keys { "g" } else { "n" };
            let text = Text::from(vec![
                Line::raw(""),
                Line::raw(format!("No {what} yet.")),
                Line::from(vec![
                    Span::raw("Press "),
                    key(add),
                    Span::raw(" to add one."),
                ]),
            ]);
            f.render_widget(Paragraph::new(text).centered(), list_area);
        } else {
            let title_w = items
                .iter()
                .map(|i| i.title.chars().count())
                .max()
                .unwrap_or(8)
                .min(24);
            let list_items: Vec<ListItem> = items
                .iter()
                .map(|i| {
                    let title: String = i.title.chars().take(title_w).collect();
                    ListItem::new(Line::from(vec![
                        Span::styled(format!("{title:<title_w$}  "), Style::new().bold()),
                        Span::styled(i.detail.clone(), dim()),
                    ]))
                })
                .collect();
            let list = List::new(list_items)
                .highlight_style(Style::new().bg(theme::selection()))
                .highlight_symbol("▌ ");
            let mut state =
                ListState::default().with_selected(Some(m.selected.min(items.len() - 1)));
            f.render_stateful_widget(list, list_area, &mut state);
        }

        let mut cursor = None;
        let foot_line = if let Some(p) = &m.passphrase {
            let label = format!("Passphrase \"{}\": ", p.name);
            let (text, cur) = p
                .input
                .view(foot.width.saturating_sub(label.len() as u16 + 2) as usize);
            cursor = Some((
                foot.x + label.chars().count() as u16 + cur as u16,
                foot.y + 1,
            ));
            let mut spans = vec![
                Span::styled(label, Style::new().fg(theme::warn()).bold()),
                Span::raw(text),
            ];
            if let Some(e) = &p.error {
                spans.push(Span::styled(
                    format!("  ✖ {e}"),
                    Style::new().fg(theme::danger()),
                ));
            }
            Line::from(spans)
        } else if let Some(id) = &m.confirm {
            let name = items
                .iter()
                .find(|i| &i.id == id)
                .map(|i| i.title.as_str())
                .unwrap_or(id);
            Line::from(vec![
                Span::styled(
                    format!("Delete \"{name}\"? "),
                    Style::new().fg(theme::warn()),
                ),
                key("y"),
                Span::raw(" yes  "),
                key("n"),
                Span::raw(" cancel"),
            ])
        } else if let Some(e) = &m.error {
            Line::from(Span::styled(
                format!("✖ {e}"),
                Style::new().fg(theme::danger()),
            ))
        } else if m.kind == ManageKind::Keys {
            // Urutan: yang paling sering dulu; `Tab` paling akhir karena nama
            // tab sudah ada di judul (dibuang lebih dulu bila sempit).
            super::fit_hints(
                Line::from(hints(&[
                    ("c", "copy public key"),
                    ("g", "generate"),
                    ("i", "import"),
                    ("e", "rename"),
                    ("d", "delete"),
                    ("Esc", "close"),
                    ("Tab", "switch tab"),
                ])),
                foot.width,
            )
        } else {
            Line::from(hints(&[
                ("n", "new"),
                ("e/Enter", "edit"),
                ("d", "delete"),
                ("Tab", "switch tab"),
                ("Esc", "close"),
            ]))
        };
        // Tab Keychain: tampilkan public key key terpilih (aman dibagikan).
        let top_line = match (m.kind, items.get(m.selected)) {
            (ManageKind::Keys, Some(it)) => {
                let public = self
                    .keys
                    .keys
                    .get(&it.id)
                    .map(|k| k.public.clone())
                    .unwrap_or_default();
                let w = foot.width as usize;
                let shown: String = if public.chars().count() > w {
                    public
                        .chars()
                        .take(w.saturating_sub(1))
                        .chain(['…'])
                        .collect()
                } else {
                    public
                };
                Line::from(Span::styled(shown, Style::new().fg(theme::ok())))
            }
            _ => Line::raw(""),
        };
        f.render_widget(Paragraph::new(vec![top_line, foot_line]), foot);
        if let (Some(pos), None) = (cursor, &m.form) {
            f.set_cursor_position(pos);
        }

        if let Some(form) = &m.form {
            draw_form(f, form, area, self.prompts.is_empty());
        }
    }
}
