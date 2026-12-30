//! Dialog impor dari `~/.ssh/config`.

use super::theme;
use super::wizard::expand_key;
use super::{accent, centered, dim, hints, tilde};

use crossterm::event::{KeyCode, KeyEvent};
use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Clear, List, ListItem, Padding, Paragraph};

use crate::app::App;
use crate::hits::{Hit, HitLine, draw_list, line_at};

impl App {
    pub(super) fn draw_import(
        &self,
        f: &mut Frame,
        d: &crate::import_ui::ImportDialog,
        area: Rect,
    ) {
        let h = (d.hosts.len() as u16 + 8 + d.warnings.len().min(1) as u16)
            .clamp(12, area.height.saturating_sub(2));
        let r = centered(area, 110, h);
        f.render_widget(Clear, r);
        let block = Block::bordered()
            .border_type(BorderType::Rounded)
            .border_style(Style::new().fg(accent()))
            .title(Span::styled(
                " Import from ~/.ssh/config ",
                Style::new().bold(),
            ))
            .padding(Padding::horizontal(1));
        let inner = block.inner(r);
        f.render_widget(block, r);
        let warn_h = d.warnings.len().min(1) as u16;
        let [head, list_area, foot] = Layout::vertical([
            Constraint::Length(2 + warn_h),
            Constraint::Min(1),
            Constraint::Length(2),
        ])
        .areas(inner);
        let mut info = vec![Span::raw(format!(
            "{}, {} selected",
            crate::plural(d.hosts.len(), "host", ""),
            d.checked.len()
        ))];
        if d.hidden_git > 0 {
            info.push(Span::styled(
                format!(
                    " · {} hidden",
                    crate::plural(d.hidden_git, "Git remote", "")
                ),
                dim(),
            ));
        }
        let mut head_lines = vec![
            Line::from(info),
            Line::from(Span::styled(
                "Hosts are copied to hosts.toml; ~/.ssh/config is no longer used.",
                dim(),
            )),
        ];
        if let Some(first) = d.warnings.first() {
            let more = d.warnings.len() - 1;
            let text = if more == 0 {
                format!("⚠ {first}")
            } else {
                format!("⚠ {first} (+{more} more in shelm.log)")
            };
            head_lines.push(Line::from(Span::styled(
                text,
                Style::new().fg(theme::warn()),
            )));
        }
        f.render_widget(Paragraph::new(head_lines), head);
        let items: Vec<ListItem> = d
            .hosts
            .iter()
            .enumerate()
            .map(|(i, h)| {
                let on = d.checked.contains(&i);
                let user = h.host.user.as_deref().unwrap_or("—");
                let port = h.host.port.map(|p| format!(":{p}")).unwrap_or_default();
                let mut spans = vec![
                    Span::styled(
                        if on { "[x] " } else { "[ ] " },
                        Style::new().fg(if on { theme::ok() } else { theme::muted() }),
                    ),
                    Span::raw(format!("{:<22.22} ", h.alias)),
                    Span::styled(format!("{user}@{}{port}  ", h.host.address), dim()),
                ];
                if !h.ignored.is_empty() {
                    spans.push(Span::styled(
                        format!("⚠ ignored: {}  ", h.ignored.join(", ")),
                        Style::new().fg(theme::warn()),
                    ));
                }
                if let Some(k) = &h.host.key {
                    spans.push(Span::styled(
                        format!("key {}  ", tilde(&expand_key(k))),
                        dim(),
                    ));
                }
                if let Some(c) = &h.host.proxy_command {
                    let mut short: String = c.chars().take(30).collect();
                    if c.chars().count() > 30 {
                        short.push('…');
                    }
                    spans.push(Span::styled(
                        format!("proxy {short}  "),
                        Style::new().fg(theme::tag()),
                    ));
                }
                if let Some(j) = &h.proxy_jump {
                    spans.push(Span::styled(
                        format!("via {j}  "),
                        Style::new().fg(theme::tag()),
                    ));
                }
                if d.exists[i] {
                    spans.push(Span::styled(
                        "already exists",
                        Style::new().fg(theme::warn()),
                    ));
                }
                ListItem::new(Line::from(spans))
            })
            .collect();
        let list = List::new(items).highlight_style(Style::new().bg(theme::selection()));
        draw_list(
            f,
            &self.hits,
            "import",
            list,
            list_area,
            d.hosts.len(),
            d.selected,
        );
        let keys_state = if d.import_keys {
            Span::styled(
                "[x] import key files to keychain",
                Style::new().fg(theme::ok()),
            )
        } else if self.vault.is_unlocked() {
            Span::styled("[ ] import key files to keychain", dim())
        } else {
            Span::styled("[ ] import keys (unlock the vault first)", dim())
        };
        // Status keychain di baris sendiri (M52): disatukan dengan petunjuk,
        // teksnya terpotong di lebar dialog.
        let l2 = hints(&[
            ("Space", "toggle"),
            ("a", "all/none"),
            ("K", "import keys"),
            ("Enter", "import"),
            ("Esc", "cancel"),
        ]);
        let mut keys_line = HitLine::default();
        let import_keys = Hit::Key(KeyEvent::from(KeyCode::Char('K')));
        keys_line.push_hit([keys_state], Some(import_keys));
        keys_line.draw(f, line_at(foot, 0), &self.hits);
        l2.draw(f, line_at(foot, 1), &self.hits);
    }
}
