//! Tampilan riwayat koneksi (M46).

use super::theme;
use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ratatui::widgets::{List, ListItem, ListState, Paragraph};
use shelm_core::history::{Kind, Status};

use super::{accent, dialog, dim, fit_hints, hints, input_line};
use crate::app::App;
use crate::history_ui::{HistoryPanel, human_duration};

impl App {
    pub(super) fn draw_history(&self, f: &mut Frame, p: &HistoryPanel, area: Rect) {
        let rows = p.visible();
        let w = area.width.saturating_sub(4).min(110);
        let list_h = (rows.len() as u16).clamp(1, area.height.saturating_sub(10).max(3));
        let (r, block) = dialog(f, area, w, list_h + 6, " Connection history ", accent());
        let inner = block.inner(r);
        f.render_widget(block, r);
        let [input, list_area, foot] = Layout::vertical([
            Constraint::Length(2),
            Constraint::Min(1),
            Constraint::Length(2),
        ])
        .areas(inner);

        let (line, col) = input_line(&p.filter, input.width.saturating_sub(3) as usize, true);
        f.render_widget(Paragraph::new(line), input);
        if !p.confirm_clear {
            f.set_cursor_position((input.x + col, input.y));
        }

        if rows.is_empty() {
            let msg = if p.records.is_empty() {
                "No connections yet"
            } else {
                "No matches"
            };
            f.render_widget(Paragraph::new(Span::styled(msg, dim())), list_area);
        } else {
            let lw = list_area.width as usize;
            // Lebar tetap: tanggal 16 (11 di bawah 100 kolom), nama 14,
            // alamat 22, jenis 5, durasi 7; sisanya status (minimal 12).
            let short_date = lw < 100;
            let items: Vec<ListItem> = rows
                .iter()
                .map(|r| {
                    let (st_color, st) = match &r.status {
                        Status::Open if p.live.contains(&r.id) => {
                            (theme::info(), "open".to_string())
                        }
                        Status::Open => (theme::muted(), "unknown".to_string()),
                        Status::Closed => (theme::ok(), "closed".to_string()),
                        Status::Disconnected => (theme::warn(), "disconnected".to_string()),
                        Status::Failed(why) => (theme::danger(), format!("failed: {why}")),
                    };
                    let dur = match (&r.status, r.duration()) {
                        (Status::Failed(_), _) => String::new(),
                        (_, Some(d)) => human_duration(d),
                        (_, None) => "—".into(),
                    };
                    let kind = match r.kind {
                        Kind::Terminal => "shell",
                        Kind::Sftp => "sftp ",
                    };
                    let mut when = crate::sftp_ui::format_time(r.started);
                    if short_date {
                        when = when.chars().skip(5).collect();
                    }
                    let head = format!(
                        "{when}  {:<14}  {:<22}  {kind}  {dur:>7}  ",
                        clip(&r.name, 14),
                        clip(&r.addr, 22),
                    );
                    let room = lw.saturating_sub(head.chars().count()).max(12);
                    ListItem::new(Line::from(vec![
                        Span::raw(head),
                        Span::styled(clip(&st, room), Style::new().fg(st_color)),
                    ]))
                })
                .collect();
            let sel = p.selected.min(rows.len().saturating_sub(1));
            let mut state = ListState::default().with_selected(Some(sel));
            f.render_stateful_widget(
                List::new(items).highlight_style(Style::new().bg(theme::selection())),
                list_area,
                &mut state,
            );
        }
        let foot_line = if p.confirm_clear {
            let what = match p.records.len() {
                1 => "Clear 1 history entry? ".to_string(),
                n => format!("Clear all {n} history entries? "),
            };
            Line::from(vec![
                Span::styled(what, Style::new().fg(theme::warn())),
                Span::styled("y", Style::new().fg(accent())),
                Span::raw(" yes  "),
                Span::styled("n", Style::new().fg(accent())),
                Span::raw(" cancel"),
            ])
        } else {
            fit_hints(
                Line::from(hints(&[
                    ("Enter", "connect"),
                    ("↑↓", "move"),
                    ("type", "filter"),
                    ("Ctrl+D", "clear all"),
                    ("Esc", "close"),
                ])),
                foot.width,
            )
        };
        f.render_widget(Paragraph::new(vec![Line::raw(""), foot_line]), foot);
    }
}

/// Potong ke `n` karakter, dengan `…` bila terpotong.
fn clip(s: &str, n: usize) -> String {
    if s.chars().count() <= n {
        return s.to_string();
    }
    let mut out: String = s.chars().take(n.saturating_sub(1)).collect();
    out.push('…');
    out
}
