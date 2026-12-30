//! Panel workspace (M21).

use super::dialogs::draw_form;
use super::theme;
use super::{YES_NO, accent, centered, confirm, dim, hints};

use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Clear, List, ListItem, Padding, Paragraph};

use shelm_core::WsPane;

use crate::app::App;
use crate::hits::{Hit, draw_list};
use crate::spaces::SpaceStatus;
use crate::tabs::{Pane, PaneKind};
use crate::ws_ui::{WsConfirm, WsPanel, WsRow};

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

    /// (nama host, SFTP) tiap pane, per tab.
    fn workspace_tabs(&self, row: &WsRow) -> Vec<Vec<(String, bool)>> {
        match row {
            WsRow::Live(id) => self
                .tabs_of(*id)
                .into_iter()
                .map(|i| {
                    let pane = |p: &Pane| (p.name.clone(), p.kind == PaneKind::Sftp);
                    self.tabs[i].panes.iter().map(pane).collect()
                })
                .collect(),
            WsRow::Saved(id) => {
                let tabs = self.workspaces.workspaces.get(id).map(|w| &w.tabs);
                tabs.into_iter()
                    .flatten()
                    .map(|t| {
                        let pane = |p: &WsPane| (self.ws_host_name(&p.host), p.sftp);
                        t.panes.iter().map(pane).collect()
                    })
                    .collect()
            }
        }
    }

    fn workspace_item(&self, row: &WsRow) -> ListItem<'static> {
        let tabs = self.workspace_tabs(row);
        let (sym, color, name, tag) = match row {
            WsRow::Live(id) => {
                let (sym, color) = space_symbol(self.space_status(*id));
                let tag = if self.saved_copy(*id).is_some() {
                    "saved"
                } else {
                    ""
                };
                (sym, color, self.space_name(*id), tag)
            }
            WsRow::Saved(id) => ("○", theme::muted(), self.saved_name(id), "not open"),
        };
        let mut hosts: Vec<&str> = Vec::new();
        for (h, _) in tabs.iter().flatten() {
            if !hosts.contains(&h.as_str()) {
                hosts.push(h);
            }
        }
        let active = matches!(row, WsRow::Live(id) if *id == self.space);
        let name_style = if active {
            Style::new().fg(accent()).bold()
        } else {
            Style::new().bold()
        };
        let count = if tabs.is_empty() {
            "empty".to_string()
        } else {
            format!(
                "{} · {}",
                crate::plural(tabs.len(), "tab", ""),
                crate::plural(tabs.iter().map(Vec::len).sum(), "pane", "")
            )
        };
        let name = super::hosts::ellipsize(name, 26);
        ListItem::new(Line::from(vec![
            Span::styled(format!("{sym} "), Style::new().fg(color)),
            Span::styled(format!("{name:<26} "), name_style),
            Span::styled(format!("{count:<18} {tag:<9} "), dim()),
            Span::styled(hosts.join(", "), Style::new().fg(theme::tag())),
        ]))
    }

    pub(super) fn draw_workspaces(&self, f: &mut Frame, p: &WsPanel, area: Rect) {
        let rows = self.workspace_rows();
        let selected = p.selected.min(rows.len().saturating_sub(1));
        let h = (rows.len() as u16 + 9).clamp(11, area.height.saturating_sub(2));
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

        let items: Vec<ListItem> = rows.iter().map(|r| self.workspace_item(r)).collect();
        let list = List::new(items).highlight_style(Style::new().bg(theme::selection()));
        draw_list(
            f,
            &self.hits,
            "workspaces",
            list,
            list_area,
            rows.len(),
            selected,
        );

        // Detail: isi tiap tab.
        let row = rows.get(selected);
        let tabs: Vec<String> = row
            .map(|r| self.workspace_tabs(r))
            .unwrap_or_default()
            .iter()
            .enumerate()
            .map(|(i, panes)| {
                let panes: Vec<String> = panes
                    .iter()
                    .map(|(host, sftp)| {
                        if *sftp {
                            format!("{host} (SFTP)")
                        } else {
                            host.clone()
                        }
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

        // Nama dipotong agar tombol y / n tetap terlihat.
        let short = |name: &str| super::hosts::ellipsize(name, 28);
        let foot_line = if let Some(c) = &p.confirm {
            self.hits.borrow_mut().push(list_area, Hit::Block);
            let text = match c {
                WsConfirm::Delete(id) => {
                    let name = short(self.saved_name(id));
                    if self.spaces.iter().any(|s| s.saved.as_ref() == Some(id)) {
                        format!("Delete the saved copy of \"{name}\"? ")
                    } else {
                        format!("Delete workspace \"{name}\"? ")
                    }
                }
                WsConfirm::Overwrite(id) => format!(
                    "Replace the saved copy of \"{}\"? ",
                    short(self.space_name(*id))
                ),
                WsConfirm::Close(id) => format!(
                    "Close \"{}\" and its {}? ",
                    short(self.space_name(*id)),
                    crate::plural(self.space_sessions(*id), "session", "")
                ),
            };
            confirm(
                vec![Span::styled(text, Style::new().fg(theme::warn()))],
                &YES_NO,
            )
        } else {
            match row {
                Some(WsRow::Live(id)) => {
                    let mut keys = vec![
                        ("Enter", "switch"),
                        ("s", "save"),
                        ("e", "rename"),
                        ("x", "close workspace"),
                    ];
                    if self.saved_copy(*id).is_some() {
                        keys.push(("d", "delete saved"));
                    }
                    keys.extend([("n", "new"), ("Esc", "close")]);
                    hints(&keys)
                }
                _ => hints(&[
                    ("Enter", "open"),
                    ("e", "rename"),
                    ("d", "delete"),
                    ("n", "new"),
                    ("Esc", "close"),
                ]),
            }
        };
        foot_line.draw(f, foot, &self.hits);

        if let Some(form) = &p.form {
            draw_form(f, form, area, self.prompts.is_empty(), &self.hits);
        }
    }
}

/// Simbol status workspace terbuka.
pub(super) fn space_symbol(st: SpaceStatus) -> (&'static str, Color) {
    match st {
        SpaceStatus::Empty => ("·", theme::muted()),
        SpaceStatus::Live => ("●", theme::ok()),
        SpaceStatus::Activity => ("*", theme::warn()),
        SpaceStatus::Connecting => ("◐", theme::warn()),
        SpaceStatus::Ended => ("✖", theme::danger()),
    }
}
