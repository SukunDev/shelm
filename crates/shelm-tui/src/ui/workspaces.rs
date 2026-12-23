//! Panel workspace (M21).

use super::dialogs::draw_form;
use super::theme;
use super::{accent, centered, dim, fit_hints, hints, key};

use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::Style;
use ratatui::text::{Line, Span, Text};
use ratatui::widgets::{Block, BorderType, Clear, List, ListItem, ListState, Padding, Paragraph};

use crate::app::App;
use crate::ws_ui::{WsConfirm, WsPanel};

impl App {
    /// Nama tampilan host (id bila host sudah dihapus).
    fn ws_host_name(&self, id: &str) -> String {
        self.list
            .entries
            .iter()
            .find(|e| e.source.id() == id)
            .map(|e| e.host.name.clone())
            .unwrap_or_else(|| format!("{id} (deleted)"))
    }

    pub(super) fn draw_workspaces(&self, f: &mut Frame, p: &WsPanel, area: Rect) {
        let ids = self.workspace_ids();
        let h = (ids.len() as u16 + 9).clamp(11, area.height.saturating_sub(2));
        let r = centered(area, 96, h);
        f.render_widget(Clear, r);
        let block = Block::bordered()
            .border_type(BorderType::Rounded)
            .border_style(Style::new().fg(accent()))
            .title(Span::styled(" Workspaces ", Style::new().bold()))
            .padding(Padding::horizontal(1));
        let inner = block.inner(r);
        f.render_widget(block, r);
        let [list_area, detail, foot] = Layout::vertical([
            Constraint::Min(1),
            Constraint::Length(2),
            Constraint::Length(1),
        ])
        .areas(inner);

        if ids.is_empty() {
            let text = Text::from(vec![
                Line::raw(""),
                Line::raw("No workspaces yet."),
                Line::from(vec![
                    Span::raw("Open the tabs you need, then press "),
                    key("n"),
                    Span::raw(" to save them."),
                ]),
            ]);
            f.render_widget(Paragraph::new(text).centered(), list_area);
        } else {
            let items: Vec<ListItem> = ids
                .iter()
                .map(|id| {
                    let w = &self.workspaces.workspaces[id];
                    let name: String = w.name.chars().take(28).collect();
                    let mut hosts: Vec<String> = Vec::new();
                    for t in &w.tabs {
                        for pn in &t.panes {
                            let n = self.ws_host_name(&pn.host);
                            if !hosts.contains(&n) {
                                hosts.push(n);
                            }
                        }
                    }
                    ListItem::new(Line::from(vec![
                        Span::styled(format!("{name:<28} "), Style::new().bold()),
                        Span::styled(
                            format!(
                                "{} · {}  ",
                                crate::plural(w.tabs.len(), "tab", ""),
                                crate::plural(w.pane_count(), "pane", "")
                            ),
                            dim(),
                        ),
                        Span::styled(hosts.join(", "), Style::new().fg(theme::tag())),
                    ]))
                })
                .collect();
            let list = List::new(items).highlight_style(Style::new().bg(theme::selection()));
            let mut state = ListState::default().with_selected(Some(p.selected.min(ids.len() - 1)));
            f.render_stateful_widget(list, list_area, &mut state);
        }

        // Detail: isi tiap tab.
        if let Some(w) = ids
            .get(p.selected)
            .map(|id| &self.workspaces.workspaces[id])
        {
            let tabs: Vec<String> = w
                .tabs
                .iter()
                .enumerate()
                .map(|(i, t)| {
                    let panes: Vec<String> = t
                        .panes
                        .iter()
                        .map(|pn| {
                            let n = self.ws_host_name(&pn.host);
                            if pn.sftp { format!("{n} (SFTP)") } else { n }
                        })
                        .collect();
                    format!("{}: {}", i + 1, panes.join(" + "))
                })
                .collect();
            f.render_widget(
                Paragraph::new(Line::styled(tabs.join(" · "), dim()))
                    .wrap(ratatui::widgets::Wrap { trim: true }),
                detail,
            );
        }

        let short = |id: &str| super::hosts::ellipsize(&self.workspaces.workspaces[id].name, 28);
        let foot_line = match &p.confirm {
            Some(c) => {
                let (text, color) = match c {
                    // Nama dipotong agar tombol y / n tetap terlihat.
                    WsConfirm::Delete(id) => (
                        format!("Delete workspace \"{}\"? ", short(id)),
                        theme::warn(),
                    ),
                    WsConfirm::Overwrite(id) => (
                        format!("Replace workspace \"{}\" with the open tabs? ", short(id)),
                        theme::warn(),
                    ),
                };
                Line::from(vec![
                    Span::styled(text, Style::new().fg(color)),
                    key("y"),
                    Span::raw(" yes  "),
                    key("n"),
                    Span::raw(" cancel"),
                ])
            }
            None => Line::from(hints(&[
                ("Enter", "open"),
                ("n", "save open tabs"),
                ("s", "save over"),
                ("e", "rename"),
                ("d", "delete"),
                ("Esc", "close"),
            ])),
        };
        f.render_widget(Paragraph::new(fit_hints(foot_line, foot.width)), foot);

        if let Some(form) = &p.form {
            draw_form(f, form, area, self.prompts.is_empty());
        }
    }
}
