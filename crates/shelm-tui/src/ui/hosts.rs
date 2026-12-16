//! Daftar host (pohon grup) dan panel detail host.

use super::{ACCENT, DIM, key, tilde};

use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span, Text};
use ratatui::widgets::{Block, BorderType, List, ListItem, ListState, Padding, Paragraph, Wrap};

use crate::app::App;
use crate::hostlist::{Row, Source};
use crate::tabs::PaneState;
use shelm_core::KeyRef;

impl App {
    pub(super) fn draw_hosts(&self, f: &mut Frame, area: Rect) {
        let list_w = (area.width * 45 / 100).max(32).min(area.width);
        let [left, right] =
            Layout::horizontal([Constraint::Length(list_w), Constraint::Min(0)]).areas(area);

        let show_search = self.searching || !self.list.query().is_empty();
        let (search_area, list_area) = if show_search {
            let [s, l] = Layout::vertical([Constraint::Length(1), Constraint::Min(1)]).areas(left);
            (Some(s), l)
        } else {
            (None, left)
        };
        if let Some(sa) = search_area {
            let (text, cur) = self.search.view(sa.width.saturating_sub(4) as usize);
            let style = if self.searching {
                Style::new().fg(Color::Yellow)
            } else {
                DIM
            };
            f.render_widget(
                Paragraph::new(Line::from(vec![
                    Span::styled(" / ", style),
                    Span::raw(text),
                ])),
                sa,
            );
            if self.searching && self.prompts.is_empty() && self.modal.is_none() {
                f.set_cursor_position((sa.x + 3 + cur as u16, sa.y));
            }
        }

        let block = Block::bordered()
            .border_type(BorderType::Rounded)
            .border_style(DIM)
            .title(Span::styled(
                format!(" Host ({}) ", self.list.visible_len()),
                Style::new().bold(),
            ));

        if self.list.visible_len() == 0 {
            let msg = if self.list.query().is_empty() {
                Text::from(vec![
                    Line::raw(""),
                    Line::raw("Belum ada host."),
                    Line::from(vec![
                        Span::raw("Tekan "),
                        key("n"),
                        Span::raw(" untuk host baru, atau "),
                        key("I"),
                        Span::raw(" untuk impor ~/.ssh/config."),
                    ]),
                ])
            } else {
                Text::from(vec![
                    Line::raw(""),
                    Line::raw(format!("Tidak ada yang cocok: \"{}\"", self.list.query())),
                ])
            };
            f.render_widget(Paragraph::new(msg).centered().block(block), list_area);
        } else {
            let rows = self.list.rows();
            let inner_w = list_area.width.saturating_sub(4) as usize;
            // Lebar kolom nama = nama terpanjang, maksimal separuh lebar list.
            let longest = (0..self.list.visible_len())
                .map(|i| self.list.entry_at(i).host.name.chars().count())
                .max()
                .unwrap_or(8);
            let name_w = longest.clamp(8, (inner_w / 2).max(8));
            let mut selected_row = 0;
            let items: Vec<ListItem> = rows
                .iter()
                .enumerate()
                .map(|(ri, r)| match r {
                    Row::Header { label, count } => {
                        let spans = vec![
                            Span::styled(
                                format!("▾ {label} "),
                                Style::new().fg(Color::Yellow).bold(),
                            ),
                            Span::styled(count.to_string(), DIM),
                        ];
                        ListItem::new(Line::from(spans))
                    }
                    Row::Host(vi) => {
                        if *vi == self.list.selected_index() {
                            selected_row = ri;
                        }
                        let e = self.list.entry_at(*vi);
                        let (sym, color) = self.host_status(&e.source);
                        let addr = format!("{}@{}", e.target.user, e.target.host);
                        let name: String = e.host.name.chars().take(name_w).collect();
                        ListItem::new(Line::from(vec![
                            Span::raw("  "),
                            Span::styled(sym, Style::new().fg(color)),
                            Span::raw(format!(" {name:<name_w$} ")),
                            Span::styled(addr, DIM),
                        ]))
                    }
                })
                .collect();
            let list = List::new(items)
                .block(block)
                .highlight_style(
                    Style::new()
                        .bg(Color::DarkGray)
                        .add_modifier(Modifier::BOLD),
                )
                .highlight_symbol("▌");
            let mut state = ListState::default().with_selected(Some(selected_row));
            f.render_stateful_widget(list, list_area, &mut state);
        }

        self.draw_details(f, right);
    }

    /// Simbol status host berdasarkan tab yang terbuka.
    pub(super) fn host_status(&self, src: &Source) -> (&'static str, Color) {
        let mut best = ("○", Color::DarkGray);
        for p in self
            .tabs
            .iter()
            .flat_map(|t| &t.panes)
            .filter(|p| &p.source == src)
        {
            match p.state {
                PaneState::Live { .. } | PaneState::Sftp(_) => return ("●", Color::Green),
                PaneState::Snippet(_) => {}
                PaneState::Connecting | PaneState::Lost(_) => best = ("◐", Color::Yellow),
                PaneState::Ended { .. } => {}
            }
        }
        best
    }

    pub(super) fn draw_details(&self, f: &mut Frame, area: Rect) {
        let block = Block::bordered()
            .border_type(BorderType::Rounded)
            .border_style(DIM)
            .title(Span::styled(" Detail ", Style::new().bold()))
            .padding(Padding::horizontal(1));
        let Some(e) = self.list.selected_entry() else {
            f.render_widget(block, area);
            return;
        };
        let label = |l: &str| Span::styled(format!("{l:>9}  "), DIM);
        let t = &e.target;
        let mut lines = vec![
            Line::from(Span::styled(
                e.host.name.clone(),
                Style::new().fg(ACCENT).bold(),
            )),
            Line::raw(""),
            Line::from(vec![label("Alamat"), Span::raw(t.host.clone())]),
            Line::from(vec![label("Port"), Span::raw(t.port.to_string())]),
            Line::from(vec![label("User"), Span::raw(t.user.clone())]),
            Line::from(vec![
                label("Key"),
                match &t.key {
                    Some(KeyRef::Vault(id)) => Span::styled(
                        format!(
                            "{} (keychain)",
                            self.keys
                                .keys
                                .get(id)
                                .map(|k| k.name.as_str())
                                .unwrap_or(id)
                        ),
                        Style::new().fg(Color::Green),
                    ),
                    Some(KeyRef::File(p)) => Span::raw(tilde(&p.display().to_string())),
                    None => Span::styled("— (password)", DIM),
                },
            ]),
            Line::from(vec![label("Grup"), Span::raw(e.group_label.clone())]),
            Line::from(vec![
                label("Identitas"),
                Span::raw(
                    t.identity
                        .as_deref()
                        .map(|i| self.ids.display(i).to_string())
                        .unwrap_or_else(|| "—".into()),
                ),
            ]),
        ];
        if !t.jumps.is_empty() {
            let mut via: Vec<Span> = vec![label("Jump host")];
            for (n, hop) in t.jumps.iter().enumerate() {
                if n > 0 {
                    via.push(Span::styled(" → ", DIM));
                }
                via.push(Span::styled(
                    format!("{}@{}", hop.user, hop.host),
                    Style::new().fg(Color::Magenta),
                ));
            }
            lines.push(Line::from(via));
        }
        if !e.host.tags.is_empty() {
            lines.push(Line::from(vec![
                label("Tag"),
                Span::styled(e.host.tags.join(", "), Style::new().fg(Color::Magenta)),
            ]));
        }
        if let Some(s) = &t.startup {
            lines.push(Line::from(vec![label("Startup"), Span::raw(s.clone())]));
        }
        lines.push(Line::raw(""));
        let src = format!("hosts.toml  [{}]", e.source.id());
        if let Some(k) = t.password_key()
            && self.vault.contains(&k)
        {
            lines.push(Line::from(vec![
                label("Password"),
                Span::styled("tersimpan di vault", Style::new().fg(Color::Green)),
            ]));
        }
        lines.push(Line::from(vec![label("Sumber"), Span::styled(src, DIM)]));
        let open = self
            .tabs
            .iter()
            .flat_map(|t| &t.panes)
            .filter(|p| p.source == e.source && p.state.is_live())
            .count();
        if open > 0 {
            lines.push(Line::from(vec![
                label("Sesi"),
                Span::styled(format!("{open} aktif"), Style::new().fg(Color::Green)),
            ]));
        }
        if let Some(s) = self.specs.hosts.get(e.source.id()) {
            lines.push(Line::raw(""));
            lines.extend(crate::specs_ui::spec_lines(
                s,
                crate::specs_ui::now_secs(),
                &|l: &str| Span::styled(format!("{l:>9}  "), DIM),
            ));
        }
        if let Some(err) = &e.error {
            lines.push(Line::raw(""));
            lines.push(Line::from(Span::styled(
                format!("✖ {err}"),
                Style::new().fg(Color::Red),
            )));
        }
        if let Some(w) = &e.warning {
            lines.push(Line::raw(""));
            lines.push(Line::from(Span::styled(
                format!("⚠ {w}"),
                Style::new().fg(Color::Yellow),
            )));
        }
        f.render_widget(
            Paragraph::new(lines)
                .wrap(Wrap { trim: false })
                .block(block),
            area,
        );
    }
}
