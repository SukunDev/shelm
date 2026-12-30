//! Panel snippet, pemilih host, dan hasil eksekusi.

use super::dialogs::draw_form;
use super::theme;
use super::{YES_NO, accent, centered, confirm, dim, hints, key};

use crossterm::event::{KeyCode, KeyEvent};
use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span, Text};
use ratatui::widgets::{Block, BorderType, Clear, List, ListItem, Padding, Paragraph};

use crate::app::App;
use crate::hits::{Hit, draw_list, line_at};
use crate::snip_ui::{RunAction, RunState, SnipPanel, SnipRow, SnippetRun, VarPrompt, strip_ansi};

impl App {
    pub(super) fn draw_snippets(&self, f: &mut Frame, p: &SnipPanel, area: Rect) {
        let rows = self.snippet_rows(p.filter.text());
        let h = (rows.len() as u16 + 12).clamp(14, area.height.saturating_sub(2));
        let r = centered(area, 100, h);
        f.render_widget(Clear, r);
        let block = Block::bordered()
            .border_type(BorderType::Rounded)
            .border_style(Style::new().fg(accent()))
            .title(Span::styled(" Snippets ", Style::new().bold()))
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
                Style::new().fg(theme::warn())
            } else {
                dim()
            };
            f.render_widget(
                Paragraph::new(Line::from(vec![Span::styled("/ ", style), Span::raw(text)])),
                search,
            );
            if !p.filtering {
                let slash = Hit::Key(KeyEvent::from(KeyCode::Char('/')));
                self.hits.borrow_mut().push(search, slash);
            }
            if p.filtering && p.form.is_none() {
                f.set_cursor_position((search.x + 2 + cur as u16, search.y));
            }

            if rows.is_empty() {
                let msg = if self.snippets.snippets.is_empty() {
                    Text::from(vec![
                        Line::raw(""),
                        Line::raw("No snippets yet."),
                        Line::from(vec![
                            Span::raw("Press "),
                            key("n"),
                            Span::raw(" to add one."),
                        ]),
                    ])
                } else {
                    Text::from(vec![Line::raw(""), Line::raw("No matches")])
                };
                f.render_widget(Paragraph::new(msg).centered(), list_area);
            } else {
                let in_folders = rows.iter().any(|r| matches!(r, SnipRow::Folder { .. }));
                let items: Vec<ListItem> = rows
                    .iter()
                    .map(|row| {
                        let id = match row {
                            SnipRow::Folder { name, count, open } => {
                                return ListItem::new(Line::from(vec![
                                    Span::styled(
                                        format!("{} {name}", if *open { "▾" } else { "▸" }),
                                        Style::new().fg(accent()).bold(),
                                    ),
                                    Span::styled(format!("  {count}"), dim()),
                                ]));
                            }
                            SnipRow::Item(id) => id,
                        };
                        let s = &self.snippets.snippets[id];
                        // Isi folder diberi indentasi; tanpa folder rata kiri.
                        let indent = if in_folders && s.folder().is_some() {
                            "  "
                        } else {
                            ""
                        };
                        let w = 24 - indent.len();
                        let name: String = s.name.chars().take(w).collect();
                        let mut spans = vec![Span::styled(
                            format!("{indent}{name:<w$} "),
                            Style::new().bold(),
                        )];
                        if !s.tags.is_empty() {
                            spans.push(Span::styled(
                                format!("[{}] ", s.tags.join(", ")),
                                Style::new().fg(theme::tag()),
                            ));
                        }
                        let vars = s.vars();
                        if !vars.is_empty() {
                            let names: Vec<&str> = vars.iter().map(|v| v.name.as_str()).collect();
                            spans.push(Span::styled(
                                format!("{{{}}} ", names.join(", ")),
                                Style::new().fg(theme::info()),
                            ));
                        }
                        spans.push(Span::styled(s.preview(), dim()));
                        ListItem::new(Line::from(spans))
                    })
                    .collect();
                let list = List::new(items).highlight_style(Style::new().bg(theme::selection()));
                draw_list(
                    f,
                    &self.hits,
                    "snippets",
                    list,
                    list_area,
                    rows.len(),
                    p.selected,
                );
            }

            if let Some(s) = rows
                .get(p.selected)
                .and_then(SnipRow::id)
                .map(|id| &self.snippets.snippets[id])
            {
                let mut lines: Vec<Line> = s
                    .script
                    .lines()
                    .take(4)
                    .map(|l| {
                        Line::from(Span::styled(format!("│ {l}"), Style::new().fg(theme::ok())))
                    })
                    .collect();
                if !s.hosts.is_empty() {
                    lines.push(Line::from(Span::styled(
                        format!("  target hosts: {}", self.host_names_display(&s.hosts)),
                        dim(),
                    )));
                }
                f.render_widget(Paragraph::new(lines), preview);
            }

            if p.confirm_run.is_some() || p.confirm_delete.is_some() {
                self.hits.borrow_mut().push(list_area, Hit::Block);
                self.hits.borrow_mut().push(search, Hit::Block);
            }
            let foot_line = if let Some(c) = &p.confirm_run {
                // M48: perintah berisiko, sama mencoloknya dengan host produksi.
                confirm(
                    vec![
                        Span::styled(
                            format!(
                                " {}. {} ",
                                crate::snip_ui::risky_text(&c.hits),
                                if c.action == crate::snip_ui::RunAction::RunAll {
                                    "Run in all panes?"
                                } else {
                                    "Run anyway?"
                                }
                            ),
                            Style::new()
                                .fg(theme::on_danger())
                                .bg(theme::danger())
                                .bold(),
                        ),
                        Span::raw(" "),
                    ],
                    &YES_NO,
                )
            } else if let Some(id) = &p.confirm_delete {
                let name = self
                    .snippets
                    .snippets
                    .get(id)
                    .map(|s| s.name.clone())
                    .unwrap_or_default();
                confirm(
                    vec![Span::styled(
                        format!("Delete snippet \"{name}\"? "),
                        Style::new().fg(theme::warn()),
                    )],
                    &YES_NO,
                )
            } else if let Some(SnipRow::Folder { open, .. }) = rows.get(p.selected) {
                hints(&[
                    ("Enter", if *open { "close folder" } else { "open folder" }),
                    ("/", "search"),
                    ("n", "new in folder"),
                    ("Esc", "close"),
                ])
            } else if p.in_tab {
                hints(&[
                    ("Enter", "run"),
                    ("p", "paste"),
                    ("a", "run in all panes"),
                    ("m", "run on hosts…"),
                    ("/", "search"),
                    ("n e d", "new/edit/delete"),
                    ("Esc", "close"),
                ])
            } else {
                hints(&[
                    ("Enter/m", "run on hosts…"),
                    ("/", "search"),
                    ("n e d", "new/edit/delete"),
                    ("Esc", "close"),
                ])
            };
            // Item dibuang utuh dari kanan bila tidak muat.
            foot_line.draw(f, foot, &self.hits);
        }

        if let Some(form) = &p.form {
            draw_form(f, form, area, self.prompts.is_empty(), &self.hits);
        }
        if let Some(vp) = &p.vars {
            self.draw_var_prompt(f, vp, area);
        }
    }

    /// Form isian variabel snippet dengan pratinjau perintah hasilnya.
    fn draw_var_prompt(&self, f: &mut Frame, vp: &VarPrompt, area: Rect) {
        let Some(sn) = self.snippets.snippets.get(&vp.sid) else {
            return;
        };
        // Field kosong tetap tampil sebagai `{{nama}}` agar terlihat belum diisi.
        let mut values = vp.values();
        for (name, v) in values.iter_mut() {
            if v.trim().is_empty() {
                *v = format!("{{{{{name}}}}}");
            }
        }
        let rendered = sn.render(&values);
        const PREVIEW: usize = 3;
        let preview: Vec<&str> = rendered.lines().take(PREVIEW).collect();
        let more = rendered.lines().count() > PREVIEW;
        let h = vp.names.len() as u16 + preview.len() as u16 + more as u16 + 7;
        self.hits.borrow_mut().layer(area);
        let r = centered(area, 80, h);
        f.render_widget(Clear, r);
        let verb = match vp.action {
            RunAction::Paste => "Paste",
            RunAction::Run => "Run",
            RunAction::RunAll => "Run in all panes",
            RunAction::MultiHost => "Run on hosts",
        };
        let block = Block::bordered()
            .border_type(BorderType::Rounded)
            .border_style(Style::new().fg(accent()))
            .title(Span::styled(
                format!(" {verb}: {} ", sn.name),
                Style::new().bold(),
            ));
        let inner = block.inner(r);
        f.render_widget(block, r);

        let label_w = vp
            .names
            .iter()
            .map(|n| n.chars().count())
            .max()
            .unwrap_or(0)
            .max(8);
        let prefix_w = label_w as u16 + 4; // " " + label + " │ "
        let value_w = inner.width.saturating_sub(prefix_w) as usize;
        let mut lines = vec![Line::raw("")];
        let mut cursor = None;
        for (i, (name, input)) in vp.names.iter().zip(&vp.inputs).enumerate() {
            let focused = i == vp.focus;
            let (text, cur) = input.view(value_w);
            let lstyle = if focused {
                Style::new().fg(accent()).bold()
            } else {
                dim()
            };
            lines.push(Line::from(vec![
                Span::styled(format!(" {name:>label_w$} │ "), lstyle),
                Span::raw(text),
            ]));
            let row = line_at(inner, lines.len() as u16 - 1);
            self.hits.borrow_mut().push(row, Hit::Field(i));
            if focused {
                cursor = Some((
                    inner.x + prefix_w + cur as u16,
                    inner.y + lines.len() as u16 - 1,
                ));
            }
        }
        lines.push(Line::raw(""));
        for l in &preview {
            lines.push(Line::from(Span::styled(
                format!(" │ {l}"),
                Style::new().fg(theme::ok()),
            )));
        }
        if more {
            lines.push(Line::from(Span::styled(
                " │ …",
                dim().add_modifier(Modifier::ITALIC),
            )));
        }
        lines.push(Line::raw(""));
        let mut keys = None;
        if let Some(err) = &vp.error {
            lines.push(Line::from(Span::styled(
                format!(" ✖ {err}"),
                Style::new().fg(theme::danger()),
            )));
        } else {
            let enter = if vp.action == RunAction::Paste {
                "paste"
            } else {
                "run"
            };
            keys = Some(hints(&[
                ("Tab/↑↓", "move"),
                ("Enter", enter),
                ("Esc", "cancel"),
            ]));
        }
        let keys_row = line_at(inner, lines.len() as u16);
        f.render_widget(Paragraph::new(lines), inner);
        if let Some(k) = keys {
            k.draw(f, keys_row, &self.hits);
        }
        if let Some(pos) = cursor
            && self.prompts.is_empty()
        {
            f.set_cursor_position(pos);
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
                Span::raw("Run "),
                Span::styled(name, Style::new().fg(accent()).bold()),
                Span::raw(format!(" on hosts ({} selected):", pk.checked.len())),
            ])),
            head,
        );
        let items: Vec<ListItem> = hosts
            .iter()
            .map(|e| {
                let crate::hostlist::Source::Shelm(key) = &e.source;
                let on = pk.checked.contains(key);
                let prod = crate::snip_ui::is_prod(e);
                let mut spans = vec![
                    Span::styled(
                        if on { "[x] " } else { "[ ] " },
                        Style::new().fg(if on { theme::ok() } else { theme::muted() }),
                    ),
                    Span::raw(format!("{:<24} ", e.host.name)),
                    Span::styled(format!("{}@{}  ", e.target.user, e.target.host), dim()),
                    Span::styled(e.group_label.clone(), dim()),
                ];
                if prod {
                    spans.push(Span::styled(
                        "  PROD",
                        Style::new().fg(theme::danger()).bold(),
                    ));
                }
                ListItem::new(Line::from(spans))
            })
            .collect();
        let list = List::new(items).highlight_style(Style::new().bg(theme::selection()));
        draw_list(
            f,
            &self.hits,
            "picker",
            list,
            list_area,
            hosts.len(),
            pk.selected,
        );
        let line = if let Some(n) = pk.confirm_prod {
            self.hits.borrow_mut().push(list_area, Hit::Block);
            let prod = crate::plural(n, "PRODUCTION host", "");
            let risky = crate::snip_ui::risky_text(&pk.risky);
            let text = match (n > 0, pk.risky.is_empty()) {
                (true, true) => format!(" {prod} selected. Run anyway? "),
                (true, false) => format!(" {risky} · {prod}. Run anyway? "),
                (false, _) => format!(
                    " {risky}. Run on {}? ",
                    crate::plural(pk.checked.len(), "host", "")
                ),
            };
            confirm(
                vec![
                    Span::styled(
                        text,
                        Style::new()
                            .fg(theme::on_danger())
                            .bg(theme::danger())
                            .bold(),
                    ),
                    Span::raw(" "),
                ],
                &YES_NO,
            )
        } else {
            hints(&[
                ("Space", "toggle"),
                ("a", "all/none"),
                ("Enter", "run"),
                ("Esc", "back"),
            ])
        };
        line.draw(f, foot, &self.hits);
    }

    pub(super) fn draw_snippet_run(&self, f: &mut Frame, run: &SnippetRun, r: Rect) {
        let list_w = (r.width / 3).clamp(28, 48).min(r.width);
        let [left, right] =
            Layout::horizontal([Constraint::Length(list_w), Constraint::Min(1)]).areas(r);
        let (ok, failed, total) = run.summary();
        let title = format!(
            " {} — {ok}/{total} ok{} ",
            run.name,
            if failed > 0 {
                format!(", {failed} failed")
            } else {
                String::new()
            }
        );
        let block = Block::bordered()
            .border_type(BorderType::Rounded)
            .border_style(dim())
            .title(Span::styled(title, Style::new().bold()));
        let items: Vec<ListItem> = run
            .hosts
            .iter()
            .map(|h| {
                let (sym, color) = match &h.state {
                    RunState::Waiting => ("·", theme::muted()),
                    RunState::Connecting | RunState::Running => ("◐", theme::warn()),
                    RunState::Done(Some(0)) => ("✔", theme::ok()),
                    RunState::Done(Some(_)) | RunState::Failed(_) => ("✖", theme::danger()),
                    RunState::Done(None) => ("?", theme::warn()),
                };
                let status = h.status();
                let t = h.took().map(|t| format!(" {t}")).unwrap_or_default();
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
        let list = List::new(items).highlight_style(Style::new().bg(theme::selection()));
        let list_area = block.inner(left);
        f.render_widget(block, left);
        draw_list(
            f,
            &self.hits,
            "snippet-run",
            list,
            list_area,
            run.hosts.len(),
            run.selected,
        );

        let Some(h) = run.hosts.get(run.selected) else {
            return;
        };
        let mut text = strip_ansi(&h.output.lock().map(|o| o.clone()).unwrap_or_default());
        if let RunState::Failed(e) = &h.state {
            text.push_str(&format!("\n✖ {e}"));
        }
        let block = Block::bordered()
            .border_type(BorderType::Rounded)
            .border_style(dim())
            .title(Span::styled(
                format!(" {} ", h.label),
                Style::new().fg(accent()),
            ));
        let keys = hints(&[
            ("j/k", "switch host"),
            ("s", "save all"),
            ("R", "retry failed"),
            ("PgUp/PgDn", "scroll"),
        ]);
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
        let mut edge = line_at(right, right.height.saturating_sub(1));
        edge.x += 1;
        edge.width = edge.width.saturating_sub(2);
        keys.draw(f, edge, &self.hits);
    }
}
