//! Tab berisi pane: terminal, overlay sambung ulang, dan copy mode.

use super::theme;
use super::{accent, centered, dim, highlight, key};

use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span, Text};
use ratatui::widgets::{Block, BorderType, Clear, Paragraph, Wrap};

use crate::app::App;
use crate::reconnect::{Lost, MAX_ATTEMPTS, Resume};
use crate::tabs::{Pane, PaneState};

impl App {
    pub(super) fn draw_tab(&self, f: &mut Frame, i: usize) {
        let area = self.pane();
        let Some(tab) = self.tabs.get(i) else { return };
        let rects = tab.rects(area);
        let overlay = !self.prompts.is_empty() || self.modal.is_some();
        let multi = rects.len() > 1;

        // Garis pemisah: isi seluruh area dengan latar, pane menimpanya.
        if multi {
            let sep = Style::new().fg(theme::muted());
            let buf = f.buffer_mut();
            for y in area.y..area.bottom() {
                for x in area.x..area.right() {
                    if !rects
                        .iter()
                        .any(|(_, r)| x >= r.x && x < r.right() && y >= r.y && y < r.bottom())
                    {
                        let vertical = rects.iter().any(|(_, r)| {
                            (x + 1 == r.x || x == r.right()) && y >= r.y && y < r.bottom()
                        });
                        if let Some(c) = buf.cell_mut((x, y)) {
                            c.set_symbol(if vertical { "│" } else { "─" })
                                .set_style(sep);
                        }
                    }
                }
            }
        }

        for (id, r) in &rects {
            let Some(pane) = tab.pane(*id) else { continue };
            let focused = *id == tab.focus;
            self.draw_pane(f, pane, *r, focused && !overlay);
        }

        // Sorot pemisah di sekeliling pane aktif.
        if multi && let Some((_, r)) = rects.iter().find(|(id, _)| *id == tab.focus) {
            let host_color = tab
                .pane(tab.focus)
                .and_then(|p| self.pane_color(p))
                .map(super::theme::host_accent);
            let hl = Style::new().fg(if tab.broadcast {
                super::theme::danger()
            } else {
                host_color.unwrap_or(accent())
            });
            let buf = f.buffer_mut();
            let mut paint = |x: u16, y: u16| {
                if x >= area.x
                    && x < area.right()
                    && y >= area.y
                    && y < area.bottom()
                    && let Some(c) = buf.cell_mut((x, y))
                    && matches!(c.symbol(), "│" | "─")
                {
                    c.set_style(hl);
                }
            };
            for y in r.y..r.bottom() {
                if r.x > area.x {
                    paint(r.x - 1, y);
                }
                paint(r.right(), y);
            }
            for x in r.x..r.right() {
                if r.y > area.y {
                    paint(x, r.y - 1);
                }
                paint(x, r.bottom());
            }
        }
    }

    pub(super) fn draw_pane(&self, f: &mut Frame, pane: &Pane, r: Rect, show_cursor: bool) {
        match &pane.state {
            PaneState::Live { session, .. } => {
                let cursor = session.backend.render(r, f.buffer_mut());
                let in_copy = self.copy.as_ref().is_some_and(|c| c.pane == pane.id);
                let offset = session.backend.display_offset() as i32;
                if let Some(sel) = self.mouse_sel.as_ref().filter(|s| s.pane == pane.id) {
                    let (a, b) = sel.range();
                    highlight(f, offset, r, a, b);
                }
                if in_copy {
                    self.draw_copy_overlay(f, offset, r);
                } else if let Some(pos) = cursor.pos
                    && show_cursor
                {
                    f.set_cursor_position(pos);
                }
            }
            PaneState::Sftp(view) => self.draw_sftp(f, view, r, show_cursor),
            PaneState::Snippet(run) => self.draw_snippet_run(f, run, r),
            PaneState::Connecting => {
                let t = &pane.target;
                let text = Text::from(vec![
                    Line::from(Span::styled(
                        format!("◐ Connecting to {}@{}:{}…", t.user, t.host, t.port),
                        Style::new().fg(theme::warn()),
                    )),
                    Line::raw(""),
                    Line::from(vec![
                        key("Esc"),
                        Span::styled(" cancel  ·  ", dim()),
                        key("^a w"),
                        Span::styled(" hosts", dim()),
                    ]),
                ]);
                f.render_widget(
                    Paragraph::new(text).centered().wrap(Wrap { trim: true }),
                    centered(r, r.width, 4),
                );
            }
            PaneState::Lost(lost) => self.draw_lost(f, lost, r),
            PaneState::Ended { msg, .. } => {
                let text = Text::from(vec![
                    Line::from(Span::styled(
                        format!("✖ {msg}"),
                        Style::new().fg(theme::danger()),
                    )),
                    Line::raw(""),
                    Line::from(vec![
                        key("r"),
                        Span::styled(" reconnect  ·  ", dim()),
                        key("x"),
                        Span::styled(" close  ·  ", dim()),
                        key("Esc"),
                        Span::styled(" hosts", dim()),
                    ]),
                ]);
                let w = r.width.saturating_sub(2);
                f.render_widget(
                    Paragraph::new(text).centered().wrap(Wrap { trim: true }),
                    centered(r, w, 6),
                );
            }
        }
    }

    /// Pane yang koneksinya putus: layar lama (bila terminal) diredupkan,
    /// lalu kotak hitungan mundur sambung ulang di tengah.
    pub(super) fn draw_lost(&self, f: &mut Frame, lost: &Lost, r: Rect) {
        if let Resume::Terminal(Some(old)) = &lost.resume {
            old.backend.render(r, f.buffer_mut());
            f.buffer_mut()
                .set_style(r, Style::new().add_modifier(Modifier::DIM));
        }
        let now = tokio::time::Instant::now();
        // Pemulihan sesi yang belum pernah gagal: bukan peringatan.
        let fresh_restore = lost.is_restore() && lost.last_error.is_none();
        let status = match lost.seconds_left(now) {
            _ if fresh_restore => "Connecting to server…".to_string(),
            Some(s) => format!(
                "Reconnecting in {s}s (attempt {}/{MAX_ATTEMPTS})",
                lost.attempt + 1
            ),
            None => format!(
                "Reconnecting… (attempt {}/{MAX_ATTEMPTS})",
                lost.attempt.max(1)
            ),
        };
        let mut lines = vec![
            if fresh_restore {
                Line::from(Span::styled(
                    format!("↻ {}", lost.reason),
                    Style::new().fg(accent()).bold(),
                ))
            } else {
                Line::from(Span::styled(
                    format!("⚠ {}", lost.reason),
                    Style::new().fg(theme::warn()).bold(),
                ))
            },
            Line::raw(status),
        ];
        if let Some(err) = &lost.last_error {
            lines.push(Line::from(Span::styled(format!("Failed: {err}"), dim())));
        }
        lines.push(Line::raw(""));
        lines.push(Line::from(vec![
            key("Enter"),
            Span::styled(" now  ·  ", dim()),
            key("Esc"),
            Span::styled(" cancel  ·  ", dim()),
            key("x"),
            Span::styled(" close", dim()),
        ]));
        let w = r.width.saturating_sub(2).min(64);
        // Tinggi mengikuti teks yang di-wrap, agar baris tombol tidak
        // terpotong. Wrap per kata bisa butuh satu baris lebih dari hitungan
        // per karakter, jadi baris yang ter-wrap diberi cadangan satu baris.
        let inner = w.saturating_sub(2).max(1) as usize;
        let h = lines
            .iter()
            .map(|l| {
                let n = l.width().div_ceil(inner).max(1);
                (if n > 1 { n + 1 } else { n }) as u16
            })
            .sum::<u16>()
            + 2;
        let text = Text::from(lines);
        let area = centered(r, w, h.min(r.height));
        f.render_widget(Clear, area);
        f.render_widget(
            Paragraph::new(text)
                .centered()
                .wrap(Wrap { trim: true })
                .block(
                    Block::bordered()
                        .border_type(BorderType::Rounded)
                        .border_style(Style::new().fg(theme::warn())),
                ),
            area,
        );
    }

    /// Sorot seleksi dan kursor copy mode di atas pane.
    pub(super) fn draw_copy_overlay(&self, f: &mut Frame, offset: i32, r: Rect) {
        let Some(copy) = &self.copy else { return };
        let to_screen = |(line, col): (i32, u16)| -> Option<(u16, u16)> {
            let row = line + offset;
            (row >= 0 && (row as u16) < r.height && col < r.width)
                .then(|| (r.x + col, r.y + row as u16))
        };
        if let Some((a, b)) = self.copy_selection() {
            highlight(f, offset, r, a, b);
        }
        let buf = f.buffer_mut();
        if let Some(pos) = to_screen(copy.cursor)
            && let Some(cell) = buf.cell_mut(pos)
        {
            cell.set_style(Style::new().fg(theme::on_warn()).bg(theme::warn()));
        }
    }
}
