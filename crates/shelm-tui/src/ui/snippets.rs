//! Panel snippet, pemilih host, dan hasil eksekusi.

use super::dialogs::draw_form;
use super::{ACCENT, DIM, centered, hints, key};

use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Style};
use ratatui::text::{Line, Span, Text};
use ratatui::widgets::{Block, BorderType, Clear, List, ListItem, ListState, Padding, Paragraph};

use crate::app::App;
use crate::snip_ui::{RunState, SnipPanel, SnippetRun, strip_ansi};

impl App {
    pub(super) fn draw_snippets(&self, f: &mut Frame, p: &SnipPanel, area: Rect) {
        let ids = self.snippet_ids(p.filter.text());
        let h = (ids.len() as u16 + 12).clamp(14, area.height.saturating_sub(2));
        let r = centered(area, 100, h);
        f.render_widget(Clear, r);
        let block = Block::bordered()
            .border_type(BorderType::Rounded)
            .border_style(Style::new().fg(ACCENT))
            .title(Span::styled(" Snippet ", Style::new().bold()))
            .padding(Padding::horizontal(1));
        let inner = block.inner(r);
        f.render_widget(block, r);

        if let Some(pk) = &p.picker {
            self.draw_host_picker(f, pk, inner, p);
        } else {
            let [search, list_area, preview, foot] = Layout::vertical([
                Constraint::Length(1),
                Constraint::Min(1),
                Constraint::Length(5),
                Constraint::Length(1),
            ])
            .areas(inner);
            let (text, cur) = p.filter.view(search.width.saturating_sub(4) as usize);
            let style = if p.filtering {
                Style::new().fg(Color::Yellow)
            } else {
                DIM
            };
            f.render_widget(
                Paragraph::new(Line::from(vec![Span::styled("/ ", style), Span::raw(text)])),
                search,
            );
            if p.filtering && p.form.is_none() {
                f.set_cursor_position((search.x + 2 + cur as u16, search.y));
            }

            if ids.is_empty() {
                let msg = if self.snippets.snippets.is_empty() {
                    Text::from(vec![
                        Line::raw(""),
                        Line::raw("Belum ada snippet."),
                        Line::from(vec![
                            Span::raw("Tekan "),
                            key("n"),
                            Span::raw(" untuk menambah."),
                        ]),
                    ])
                } else {
                    Text::from(vec![Line::raw(""), Line::raw("Tidak ada yang cocok.")])
                };
                f.render_widget(Paragraph::new(msg).centered(), list_area);
            } else {
                let items: Vec<ListItem> = ids
                    .iter()
                    .map(|id| {
                        let s = &self.snippets.snippets[id];
                        let name: String = s.name.chars().take(24).collect();
                        let mut spans =
                            vec![Span::styled(format!("{name:<24} "), Style::new().bold())];
                        if !s.tags.is_empty() {
                            spans.push(Span::styled(
                                format!("[{}] ", s.tags.join(", ")),
                                Style::new().fg(Color::Magenta),
                            ));
                        }
                        spans.push(Span::styled(s.preview(), DIM));
                        ListItem::new(Line::from(spans))
                    })
                    .collect();
                let list = List::new(items).highlight_style(Style::new().bg(Color::DarkGray));
                let mut state =
                    ListState::default().with_selected(Some(p.selected.min(ids.len() - 1)));
                f.render_stateful_widget(list, list_area, &mut state);
            }

            if let Some(s) = ids.get(p.selected).map(|id| &self.snippets.snippets[id]) {
                let mut lines: Vec<Line> = s
                    .script
                    .lines()
                    .take(4)
                    .map(|l| {
                        Line::from(Span::styled(
                            format!("│ {l}"),
                            Style::new().fg(Color::Green),
                        ))
                    })
                    .collect();
                if !s.hosts.is_empty() {
                    lines.push(Line::from(Span::styled(
                        format!("  host default: {}", self.host_names_display(&s.hosts)),
                        DIM,
                    )));
                }
                f.render_widget(Paragraph::new(lines), preview);
            }

            let foot_line = if let Some(id) = &p.confirm_delete {
                let name = self
                    .snippets
                    .snippets
                    .get(id)
                    .map(|s| s.name.clone())
                    .unwrap_or_default();
                Line::from(vec![
                    Span::styled(
                        format!("Hapus snippet \"{name}\"? "),
                        Style::new().fg(Color::Yellow),
                    ),
                    key("y"),
                    Span::raw(" ya  "),
                    key("n"),
                    Span::raw(" batal"),
                ])
            } else if p.in_tab {
                Line::from(hints(&[
                    ("Enter", "jalankan"),
                    ("p", "tempel"),
                    ("a", "semua pane"),
                    ("m", "banyak host"),
                    ("/", "cari"),
                    ("n e d", "baru/edit/hapus"),
                    ("Esc", "tutup"),
                ]))
            } else {
                Line::from(hints(&[
                    ("Enter/m", "jalankan di host…"),
                    ("/", "cari"),
                    ("n e d", "baru/edit/hapus"),
                    ("Esc", "tutup"),
                ]))
            };
            f.render_widget(Paragraph::new(foot_line), foot);
        }

        if let Some(form) = &p.form {
            draw_form(f, form, area, self.prompts.is_empty());
        }
    }

    pub(super) fn host_names_display(&self, keys: &[String]) -> String {
        keys.iter()
            .map(|k| {
                self.list
                    .entries
                    .iter()
                    .find(|e| matches!(&e.source, crate::hostlist::Source::Shelm(i) if i == k))
                    .map(|e| e.host.name.clone())
                    .unwrap_or_else(|| k.clone())
            })
            .collect::<Vec<_>>()
            .join(", ")
    }

    pub(super) fn draw_host_picker(
        &self,
        f: &mut Frame,
        pk: &crate::snip_ui::HostPicker,
        area: Rect,
        _p: &SnipPanel,
    ) {
        let hosts = self.pickable_hosts();
        let name = self
            .snippets
            .snippets
            .get(&pk.sid)
            .map(|s| s.name.clone())
            .unwrap_or_default();
        let [head, list_area, foot] = Layout::vertical([
            Constraint::Length(2),
            Constraint::Min(1),
            Constraint::Length(1),
        ])
        .areas(area);
        f.render_widget(
            Paragraph::new(Line::from(vec![
                Span::raw("Jalankan "),
                Span::styled(name, Style::new().fg(ACCENT).bold()),
                Span::raw(format!(
                    " di host terpilih ({} dicentang):",
                    pk.checked.len()
                )),
            ])),
            head,
        );
        let items: Vec<ListItem> = hosts
            .iter()
            .map(|e| {
                let crate::hostlist::Source::Shelm(key) = &e.source;
                let on = pk.checked.contains(key);
                let prod = e
                    .host
                    .tags
                    .iter()
                    .any(|t| t.to_lowercase().contains("prod"))
                    || e.group_label.to_lowercase().contains("prod");
                let mut spans = vec![
                    Span::styled(
                        if on { "[x] " } else { "[ ] " },
                        Style::new().fg(if on { Color::Green } else { Color::DarkGray }),
                    ),
                    Span::raw(format!("{:<24} ", e.host.name)),
                    Span::styled(format!("{}@{}  ", e.target.user, e.target.host), DIM),
                    Span::styled(e.group_label.clone(), DIM),
                ];
                if prod {
                    spans.push(Span::styled("  PROD", Style::new().fg(Color::Red).bold()));
                }
                ListItem::new(Line::from(spans))
            })
            .collect();
        let list = List::new(items).highlight_style(Style::new().bg(Color::DarkGray));
        let mut state = ListState::default().with_selected(
            (!hosts.is_empty()).then_some(pk.selected.min(hosts.len().saturating_sub(1))),
        );
        f.render_stateful_widget(list, list_area, &mut state);
        let line = if let Some(n) = pk.confirm_prod {
            Line::from(vec![
                Span::styled(
                    format!(" {n} host PRODUKSI terpilih. Tetap jalankan? "),
                    Style::new().fg(Color::White).bg(Color::Red).bold(),
                ),
                Span::raw(" "),
                key("y"),
                Span::raw(" ya  "),
                key("n"),
                Span::raw(" batal"),
            ])
        } else {
            Line::from(hints(&[
                ("Space", "centang"),
                ("a", "semua/tidak"),
                ("Enter", "jalankan"),
                ("Esc", "kembali"),
            ]))
        };
        f.render_widget(Paragraph::new(line), foot);
    }

    pub(super) fn draw_snippet_run(&self, f: &mut Frame, run: &SnippetRun, r: Rect) {
        let list_w = (r.width / 3).clamp(28, 48).min(r.width);
        let [left, right] =
            Layout::horizontal([Constraint::Length(list_w), Constraint::Min(1)]).areas(r);
        let (ok, failed, total) = run.summary();
        let title = format!(
            " {} — {ok}/{total} sukses{} ",
            run.name,
            if failed > 0 {
                format!(", {failed} gagal")
            } else {
                String::new()
            }
        );
        let block = Block::bordered()
            .border_type(BorderType::Rounded)
            .border_style(DIM)
            .title(Span::styled(title, Style::new().bold()));
        let items: Vec<ListItem> = run
            .hosts
            .iter()
            .map(|h| {
                let (sym, color, status) = match &h.state {
                    RunState::Waiting => ("·", Color::DarkGray, "antre".to_string()),
                    RunState::Connecting => ("◐", Color::Yellow, "connect…".to_string()),
                    RunState::Running => ("◐", Color::Yellow, "jalan…".to_string()),
                    RunState::Done(Some(0)) => ("✔", Color::Green, "exit 0".to_string()),
                    RunState::Done(Some(c)) => ("✖", Color::Red, format!("exit {c}")),
                    RunState::Done(None) => ("?", Color::Yellow, "tanpa status".to_string()),
                    RunState::Failed(_) => ("✖", Color::Red, "gagal".to_string()),
                };
                let t = h
                    .elapsed
                    .map(|d| format!(" {:.1}s", d.as_secs_f32()))
                    .unwrap_or_default();
                let name: String = h
                    .label
                    .chars()
                    .take(list_w.saturating_sub(18) as usize)
                    .collect();
                ListItem::new(Line::from(vec![
                    Span::styled(format!("{sym} "), Style::new().fg(color)),
                    Span::raw(format!("{name} ")),
                    Span::styled(format!("{status}{t}"), Style::new().fg(color)),
                ]))
            })
            .collect();
        let list = List::new(items)
            .block(block)
            .highlight_style(Style::new().bg(Color::DarkGray));
        let mut state = ListState::default().with_selected(Some(run.selected));
        f.render_stateful_widget(list, left, &mut state);

        let Some(h) = run.hosts.get(run.selected) else {
            return;
        };
        let mut text = strip_ansi(&h.output.lock().map(|o| o.clone()).unwrap_or_default());
        if let RunState::Failed(e) = &h.state {
            text.push_str(&format!("\n✖ {e}"));
        }
        let block = Block::bordered()
            .border_type(BorderType::Rounded)
            .border_style(DIM)
            .title(Span::styled(
                format!(" {} ", h.label),
                Style::new().fg(ACCENT),
            ))
            .title_bottom(Line::from(hints(&[
                ("j/k", "host"),
                ("PgUp/PgDn", "gulir"),
                ("R", "ulangi gagal"),
            ])));
        let inner_h = block.inner(right).height as usize;
        let lines: Vec<&str> = text.lines().collect();
        let max_scroll = lines.len().saturating_sub(inner_h);
        let scroll = (run.scroll as usize).min(max_scroll);
        let start = lines.len().saturating_sub(inner_h + scroll);
        let shown: Vec<Line> = lines[start..lines.len().saturating_sub(scroll)]
            .iter()
            .map(|l| Line::raw(l.to_string()))
            .collect();
        f.render_widget(Paragraph::new(shown).block(block), right);
    }
}
