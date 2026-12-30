//! Pane SFTP dua panel beserta baris transfer.

use super::theme;
use super::{YES_NO, accent, confirm, dim, hints, tilde};
use std::sync::atomic::Ordering;

use crossterm::event::{KeyCode, KeyEvent};
use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, List, ListItem, ListState, Paragraph, Wrap};

use crate::app::App;
use crate::hits::{Hit, HitLine, Hits, line_at};
use crate::sftp_ui::{
    LOCAL, REMOTE, Row as FileRow, SftpInput, SftpView, Transfer, TransferState, format_time,
    human_size,
};

impl App {
    pub(super) fn draw_sftp(&self, f: &mut Frame, v: &SftpView, r: Rect, focused: bool) {
        let running: Vec<&Transfer> = v.transfers.iter().collect();
        let tr_h = running.len().min(4) as u16;
        let [panels, transfers, bottom] = Layout::vertical([
            Constraint::Min(3),
            Constraint::Length(tr_h),
            Constraint::Length(1),
        ])
        .areas(r);
        if let Some(vw) = &v.viewer {
            draw_viewer(f, vw, panels, bottom, focused, &self.hits);
        } else {
            let [left, right] =
                Layout::horizontal([Constraint::Percentage(50), Constraint::Percentage(50)])
                    .areas(panels);
            for (side, area) in [(LOCAL, left), (REMOTE, right)] {
                self.draw_sftp_panel(f, v, side, area, focused && v.active == side);
            }
        }

        // Transfer: progress, kecepatan, file saat ini.
        for (i, t) in running.iter().rev().take(4).enumerate() {
            let row = Rect::new(transfers.x, transfers.y + i as u16, transfers.width, 1);
            let total = t.progress.total_bytes.load(Ordering::Relaxed);
            let done = t.progress.done_bytes.load(Ordering::Relaxed);
            let pct = (done * 100).checked_div(total).unwrap_or(0);
            let arrow = if t.upload { "↑" } else { "↓" };
            let mut spans = HitLine::from(Span::styled(
                format!(" {arrow} "),
                Style::new().fg(accent()).bold(),
            ));
            match &t.state {
                // Verifikasi checksum setelah resume (M44).
                TransferState::Running if t.progress.verifying.load(Ordering::Relaxed) => {
                    let total = t.progress.verify_total.load(Ordering::Relaxed);
                    let vdone = t.progress.verify_done.load(Ordering::Relaxed);
                    let vpct = (vdone * 100).checked_div(total).unwrap_or(0).min(100);
                    let w = 20usize;
                    let fill = (vpct as usize * w / 100).min(w);
                    spans.push(Span::styled(
                        "█".repeat(fill),
                        Style::new().fg(theme::info()),
                    ));
                    spans.push(Span::styled("░".repeat(w - fill), dim()));
                    spans.push(Span::raw(format!(" verifying {vpct:>3}%  ")));
                    if let Some(cur) = t.progress.active_files().first() {
                        spans.push(Span::styled(format!("{cur} · "), dim()));
                    }
                }
                TransferState::Running => {
                    let w = 20usize;
                    let fill = (pct as usize * w / 100).min(w);
                    let secs = t.started.elapsed().as_secs_f64().max(0.1);
                    let moved =
                        done.saturating_sub(t.progress.skipped_bytes.load(Ordering::Relaxed));
                    let speed = human_size((moved as f64 / secs) as u64);
                    let active = t.progress.active_files();
                    let cur = match active.len() {
                        0 => String::new(),
                        1 => active[0].clone(),
                        n => format!("{} +{}", active[0], n - 1),
                    };
                    spans.push(Span::styled("█".repeat(fill), Style::new().fg(theme::ok())));
                    spans.push(Span::styled("░".repeat(w - fill), dim()));
                    spans.push(Span::raw(format!(" {pct:>3}%  {speed}/s  ")));
                    if !cur.is_empty() {
                        spans.push(Span::styled(format!("{cur} · "), dim()));
                    }
                }
                TransferState::Done { verified } => {
                    let files = t.progress.done_files.load(Ordering::Relaxed);
                    let check = if *verified > 0 {
                        format!(
                            " · {} verified",
                            crate::plural(*verified, "resumed file", "")
                        )
                    } else {
                        String::new()
                    };
                    spans.push(Span::styled(
                        format!(
                            "✔ done · {} · {}{check}  ",
                            crate::plural(files as usize, "file", ""),
                            human_size(done)
                        ),
                        Style::new().fg(theme::ok()),
                    ));
                }
                TransferState::Unverified { count, reason, .. } => spans.push(Span::styled(
                    format!(
                        "⚠ {} not verified · {reason}  ",
                        crate::plural(*count, "resumed file", "")
                    ),
                    Style::new().fg(theme::warn()),
                )),
                TransferState::Failed(e) => {
                    spans.push(Span::styled(
                        format!("✖ {e}  "),
                        Style::new().fg(theme::danger()),
                    ));
                    if !t.retry.is_empty() {
                        let again = Hit::Key(KeyEvent::from(KeyCode::Char('T')));
                        let text = Span::styled("T copy again  ", Style::new().fg(accent()));
                        spans.push_hit([text], Some(again));
                    }
                }
            }
            spans.push(Span::styled(t.label.clone(), dim()));
            spans.draw(f, row, &self.hits);
        }

        if v.viewer.is_some() {
            return;
        }
        // Baris bawah: input aktif atau petunjuk.
        let mut cursor = None;
        let line = match &v.input {
            Some(SftpInput::Mkdir(i))
            | Some(SftpInput::Filter(i))
            | Some(SftpInput::Rename { input: i, .. })
            | Some(SftpInput::Chmod { input: i, .. })
            | Some(SftpInput::Chown { input: i, .. }) => {
                let label = match &v.input {
                    Some(SftpInput::Mkdir(_)) => " New directory: ",
                    Some(SftpInput::Filter(_)) => " Filter: ",
                    Some(SftpInput::Chmod { .. }) => " chmod [-R] mode[/file mode]: ",
                    Some(SftpInput::Chown { .. }) => " chown [-R] user[:group]: ",
                    _ => " New name: ",
                };
                let (text, cur) =
                    i.view(bottom.width.saturating_sub(label.len() as u16 + 2) as usize);
                cursor = Some((
                    bottom.x + label.chars().count() as u16 + cur as u16,
                    bottom.y,
                ));
                HitLine::from(vec![
                    Span::styled(label, Style::new().fg(theme::warn()).bold()),
                    Span::raw(text),
                ])
            }
            Some(SftpInput::ConfirmDelete(items)) => confirm(
                vec![Span::styled(
                    if items.len() == 1 {
                        " Delete 1 item and its contents? ".to_string()
                    } else {
                        format!(" Delete {} items and their contents? ", items.len())
                    },
                    Style::new().fg(theme::danger()).bold(),
                )],
                &YES_NO,
            ),
            Some(SftpInput::ConfirmOverwrite { clash, .. }) => confirm(
                vec![Span::styled(
                    format!(
                        " {} already at destination. ",
                        crate::plural(*clash, "item", "")
                    ),
                    Style::new().fg(theme::warn()).bold(),
                )],
                &[("o", "overwrite"), ("r", "resume"), ("Esc", "cancel")],
            ),
            Some(SftpInput::EditConflict(job)) => confirm(
                vec![Span::styled(
                    format!(" {} changed on server since opened. ", job.name()),
                    Style::new().fg(theme::warn()).bold(),
                )],
                &[("o", "overwrite"), ("Esc", "cancel (keep local copy)")],
            ),
            None => hints(&[
                ("Tab", "switch panel"),
                ("Enter/⌫", "open/up"),
                ("Space", "mark"),
                ("c", "copy ⇄"),
                ("v", "view"),
                ("e", "edit"),
                ("r", "rename"),
                ("m", "mkdir"),
                ("D", "delete"),
                ("p", "chmod"),
                ("o", "chown"),
                ("/", "filter"),
                (".", "hidden"),
                ("C", "cancel transfer"),
            ]),
        };
        line.draw(f, bottom, &self.hits);
        if let (Some(pos), true) = (cursor, focused) {
            f.set_cursor_position(pos);
        }
    }

    pub(super) fn draw_sftp_panel(
        &self,
        f: &mut Frame,
        v: &SftpView,
        side: usize,
        area: Rect,
        active: bool,
    ) {
        let p = &v.panels[side];
        let who = if side == LOCAL {
            "Local".to_string()
        } else {
            v.host_label.clone()
        };
        let path = if side == LOCAL {
            tilde(&p.cwd)
        } else {
            p.cwd.clone()
        };
        let mut title = vec![
            Span::styled(format!(" {who}: "), Style::new().bold()),
            Span::raw(format!("{path} ")),
        ];
        if !p.marked.is_empty() {
            title.push(Span::styled(
                format!("[{} marked] ", p.marked.len()),
                Style::new().fg(theme::warn()),
            ));
        }
        if !p.filter.is_empty() {
            title.push(Span::styled(
                format!("[/{}] ", p.filter),
                Style::new().fg(theme::tag()),
            ));
        }
        let block = Block::bordered()
            .border_type(BorderType::Rounded)
            .border_style(if active {
                Style::new().fg(accent())
            } else {
                dim()
            })
            .title(Line::from(title));
        let inner = block.inner(area);
        f.render_widget(block, area);

        if p.loading && p.entries.is_empty() {
            f.render_widget(Paragraph::new(Span::styled(" loading…", dim())), inner);
            return;
        }
        let mut list_area = inner;
        if let Some(e) = &p.error {
            let [err, rest] =
                Layout::vertical([Constraint::Length(2), Constraint::Min(0)]).areas(inner);
            f.render_widget(
                Paragraph::new(Span::styled(
                    format!(" ✖ {e}"),
                    Style::new().fg(theme::danger()),
                ))
                .wrap(Wrap { trim: true }),
                err,
            );
            list_area = rest;
        }
        let rows = p.rows(v.show_hidden);
        let w = list_area.width as usize;
        let show_date = w >= 46;
        let meta_w = 9 + if show_date { 18 } else { 0 };
        let name_w = w.saturating_sub(meta_w + 3).max(4);
        let items: Vec<ListItem> = rows
            .iter()
            .map(|row| match row {
                FileRow::Up => ListItem::new(Line::from(vec![
                    Span::raw("  "),
                    Span::styled("..", Style::new().fg(theme::dir()).bold()),
                ])),
                FileRow::Entry(i) => {
                    let e = &p.entries[*i];
                    let marked = p.marked.contains(&e.name);
                    let mut name = e.name.clone();
                    if e.is_dir {
                        name.push('/');
                    } else if e.is_link {
                        name.push('@');
                    }
                    let shown: String = if name.chars().count() > name_w {
                        name.chars()
                            .take(name_w.saturating_sub(1))
                            .chain(std::iter::once('…'))
                            .collect()
                    } else {
                        name
                    };
                    let pad = name_w.saturating_sub(shown.chars().count());
                    let nstyle = if e.is_dir {
                        Style::new().fg(theme::dir()).bold()
                    } else if e.is_link {
                        Style::new().fg(theme::link())
                    } else {
                        Style::new()
                    };
                    let nstyle = if marked {
                        nstyle.fg(theme::warn())
                    } else {
                        nstyle
                    };
                    let size = if e.is_dir {
                        "<DIR>".to_string()
                    } else {
                        human_size(e.size)
                    };
                    let mut spans = vec![
                        Span::styled(
                            if marked { "* " } else { "  " },
                            Style::new().fg(theme::warn()).bold(),
                        ),
                        Span::styled(shown, nstyle),
                        Span::raw(" ".repeat(pad + 1)),
                        Span::styled(format!("{size:>9}"), dim()),
                    ];
                    if show_date {
                        spans.push(Span::styled(
                            format!(
                                "  {}",
                                e.mtime.map(format_time).unwrap_or_else(|| " ".repeat(16))
                            ),
                            dim(),
                        ));
                    }
                    ListItem::new(Line::from(spans))
                }
            })
            .collect();
        let hl = if active {
            Style::new().bg(theme::selection()).bold()
        } else {
            Style::new().bg(theme::selection_dim())
        };
        let list = List::new(items).highlight_style(hl);
        let mut state = ListState::default()
            .with_offset(p.offset.get())
            .with_selected((!rows.is_empty()).then_some(p.selected.min(rows.len() - 1)));
        f.render_stateful_widget(list, list_area, &mut state);
        p.list_rect.set(list_area);
        p.offset.set(state.offset());
        // Mouse di daftar diabaikan selama ada isian atau konfirmasi.
        if v.input.is_none() {
            let shown = rows.len().saturating_sub(state.offset());
            let mut hits = self.hits.borrow_mut();
            for y in 0..list_area.height.min(shown.min(u16::MAX as usize) as u16) {
                hits.push(line_at(list_area, y), Hit::Hover);
            }
        }
    }
}

/// Viewer read-only di area panel; baris bawah berisi pencarian atau status.
fn draw_viewer(
    f: &mut Frame,
    vw: &crate::viewer::Viewer,
    area: Rect,
    bottom: Rect,
    focused: bool,
    hits: &Hits,
) {
    let block = Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(Style::new().fg(accent()))
        .title(Span::styled(format!(" {} ", vw.name), Style::new().bold()))
        .title(
            Line::from(Span::styled(
                format!(
                    " {}{} · read-only ",
                    human_size(vw.size),
                    if vw.is_hex() { " · hex" } else { "" }
                ),
                dim(),
            ))
            .right_aligned(),
        );
    let inner = block.inner(area);
    f.render_widget(block, area);

    let total = vw.line_count();
    // Nomor baris hanya untuk teks; hex dump sudah punya offset.
    let gutter = if vw.is_hex() {
        0
    } else {
        total.to_string().len() + 1
    };
    let height = inner.height as usize;
    let shown = vw.visible(height, (inner.width as usize).saturating_sub(gutter));
    let lines: Vec<Line> = shown
        .iter()
        .map(|row| {
            let hit = vw.hit == Some(row.line);
            let body = if row.loading {
                Span::styled("loading…", dim())
            } else if hit {
                Span::styled(
                    row.text.clone(),
                    Style::new().fg(theme::on_warn()).bg(theme::warn()),
                )
            } else {
                Span::raw(row.text.clone())
            };
            if gutter == 0 {
                Line::from(body)
            } else {
                let num = if row.first && !row.loading {
                    format!("{:>w$} ", row.line + 1, w = gutter - 1)
                } else {
                    " ".repeat(gutter)
                };
                Line::from(vec![Span::styled(num, dim()), body])
            }
        })
        .collect();
    f.render_widget(Paragraph::new(lines), inner);

    let mut cursor = None;
    let line = if let Some(input) = &vw.search {
        let label = " Search: ";
        let (text, cur) = input.view(bottom.width.saturating_sub(label.len() as u16 + 2) as usize);
        cursor = Some((bottom.x + label.len() as u16 + cur as u16, bottom.y));
        HitLine::from(vec![
            Span::styled(label, Style::new().fg(theme::warn()).bold()),
            Span::raw(text),
        ])
    } else {
        let first = (vw.top + 1).min(total);
        let last = shown
            .iter()
            .filter(|r| !r.loading)
            .map(|r| r.line + 1)
            .max()
            .unwrap_or(first)
            .max(first);
        let more = if vw.indexing().is_some() { "+" } else { "" };
        let mut spans = HitLine::from(Span::styled(
            format!(" {first}–{last} of {total}{more} "),
            Style::new().fg(accent()),
        ));
        if let Some(pct) = vw.indexing() {
            spans.push(Span::styled(format!("indexing {pct}% "), dim()));
        }
        if vw.searching {
            spans.push(Span::styled("searching… ", Style::new().fg(theme::warn())));
        }
        if let Some(e) = vw.read_error() {
            spans.push(Span::styled(
                format!("{e} "),
                Style::new().fg(theme::danger()),
            ));
        }
        if let Some(note) = &vw.note {
            spans.push(Span::styled(
                format!("{note} "),
                Style::new().fg(theme::warn()),
            ));
        }
        let wrap_hint = if vw.wrap { "no wrap" } else { "wrap" };
        let mut keys = vec![(if vw.wrap { "jk" } else { "hjkl" }, "scroll")];
        if !vw.is_hex() {
            keys.push(("w", wrap_hint));
        }
        keys.extend([("/", "search"), ("n/N", "next/prev"), ("q", "close")]);
        spans.append(hints(&keys));
        spans
    };
    line.draw(f, bottom, hits);
    if let (Some(pos), true) = (cursor, focused) {
        f.set_cursor_position(pos);
    }
}
