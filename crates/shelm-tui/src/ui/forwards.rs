//! Panel port forwarding.

use super::dialogs::draw_form;
use super::theme;
use super::{YES_NO, accent, centered, confirm, dim, hints, key};
use std::sync::atomic::Ordering;

use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::Style;
use ratatui::text::{Line, Span, Text};
use ratatui::widgets::{Block, BorderType, Clear, List, ListItem, Padding, Paragraph};

use crate::app::App;
use crate::fwd_ui::{FwdPanel, FwdRuntime, human_rate, short_rate};
use crate::hits::{Hit, draw_list};
use crate::sftp_ui::human_size;

impl App {
    pub(super) fn draw_forwards(&self, f: &mut Frame, p: &FwdPanel, area: Rect) {
        let ids = self.forward_ids();
        let h = (ids.len() as u16 + 9).clamp(11, area.height.saturating_sub(2));
        let r = centered(area, 110, h);
        f.render_widget(Clear, r);
        let block = Block::bordered()
            .border_type(BorderType::Rounded)
            .border_style(Style::new().fg(accent()))
            .title(Span::styled(" Port forwarding ", Style::new().bold()))
            .padding(Padding::horizontal(1));
        let inner = block.inner(r);
        f.render_widget(block, r);
        let [head, list_area, detail, foot] = Layout::vertical([
            Constraint::Length(1),
            Constraint::Min(1),
            Constraint::Length(2),
            Constraint::Length(1),
        ])
        .areas(inner);

        let cols = |name: &str, kind: &str, host: &str, bind: &str, target: &str| {
            format!("{name:<18.18} {kind:<2} {host:<16.16} {bind:<18.18} {target:<22.22} ")
        };
        f.render_widget(
            Paragraph::new(Span::styled(
                format!("  {}STATUS", cols("NAME", "T", "HOST", "BIND", "TARGET")),
                dim(),
            )),
            head,
        );

        if ids.is_empty() {
            let text = Text::from(vec![
                Line::raw(""),
                Line::raw("No port forwards yet."),
                Line::from(vec![
                    Span::raw("Press "),
                    key("n"),
                    Span::raw(" to add one."),
                ]),
            ]);
            f.render_widget(Paragraph::new(text).centered(), list_area);
        } else {
            let items: Vec<ListItem> = ids
                .iter()
                .map(|id| {
                    let fw = &self.forwards.forwards[id];
                    let host = self.forward_host_name(&fw.host);
                    let target = match (&fw.target, fw.socks_user()) {
                        (Some(t), _) => t.clone(),
                        (None, Some(_)) => "SOCKS5 + auth".into(),
                        (None, None) => "SOCKS4/5".into(),
                    };
                    let (sym, color, status) = match self.fwd_rt.get(id) {
                        Some(FwdRuntime::Running(run, _)) => {
                            let s = &run.stats;
                            let active = s.active.load(Ordering::Relaxed);
                            let bytes = s.bytes_in.load(Ordering::Relaxed)
                                + s.bytes_out.load(Ordering::Relaxed);
                            // Kolom status sempit (±23 kolom): saat ada trafik,
                            // tampilkan kecepatan ringkas; total ada di baris detail.
                            let status = match self.fwd_rate.get(id) {
                                Some(r) if r.active() => {
                                    let mut s = format!("{active} conn ↓{}", short_rate(r.down));
                                    if r.up > 0.0 {
                                        s.push_str(&format!(" ↑{}", short_rate(r.up)));
                                    }
                                    s
                                }
                                _ => format!("{active} conn · {}", human_size(bytes)),
                            };
                            ("●", theme::ok(), status)
                        }
                        Some(FwdRuntime::Starting { retry: None }) => {
                            ("◐", theme::warn(), "connecting…".into())
                        }
                        Some(FwdRuntime::Starting { retry: Some(n) }) => {
                            ("↻", theme::warn(), format!("reconnecting… #{n}"))
                        }
                        Some(FwdRuntime::Reconnecting { retry_at, .. }) => {
                            let secs = retry_at
                                .saturating_duration_since(tokio::time::Instant::now())
                                .as_millis()
                                .div_ceil(1000);
                            ("↻", theme::warn(), format!("retry {secs}s"))
                        }
                        Some(FwdRuntime::Failed(_)) => ("✖", theme::danger(), "failed".into()),
                        None => ("○", theme::muted(), "stopped".into()),
                    };
                    let auto = if fw.auto_start { " [auto]" } else { "" };
                    ListItem::new(Line::from(vec![
                        Span::styled(format!("{sym} "), Style::new().fg(color)),
                        Span::raw(cols(
                            &fw.name,
                            &fw.kind.letter().to_string(),
                            &host,
                            &fw.bind,
                            &target,
                        )),
                        Span::styled(status, Style::new().fg(color)),
                        Span::styled(auto, dim()),
                    ]))
                })
                .collect();
            let list = List::new(items).highlight_style(Style::new().bg(theme::selection()));
            draw_list(
                f,
                &self.hits,
                "forwards",
                list,
                list_area,
                ids.len(),
                p.selected,
            );
        }

        // Detail rule terpilih (2 baris): error terakhir / penjelasan arah,
        // lalu trafik untuk rule yang berjalan.
        let detail_text = ids.get(p.selected).map(|id| {
            let fw = &self.forwards.forwards[id];
            match self.fwd_rt.get(id) {
                Some(FwdRuntime::Failed(e)) => Text::from(Line::from(Span::styled(
                    format!("✖ {e}"),
                    Style::new().fg(theme::danger()),
                ))),
                Some(FwdRuntime::Reconnecting { attempt, error, .. }) => {
                    let next = attempt + 1;
                    Text::from(Line::from(Span::styled(
                        format!(
                            "↻ auto-reconnecting (next attempt #{next}) · {error} · Enter stop"
                        ),
                        Style::new().fg(theme::warn()),
                    )))
                }
                Some(FwdRuntime::Running(run, _)) => {
                    let s = &run.stats;
                    let err = s.last_error.lock().ok().and_then(|e| e.clone());
                    let first = match err {
                        Some(e) => Line::from(Span::styled(
                            format!("⚠ last connection error: {e}"),
                            Style::new().fg(theme::warn()),
                        )),
                        None => {
                            Line::from(Span::styled(describe_forward(fw, run.bound_port), dim()))
                        }
                    };
                    let mut traffic = format!(
                        "Transferred ↓ {} ↑ {}",
                        human_size(s.bytes_in.load(Ordering::Relaxed)),
                        human_size(s.bytes_out.load(Ordering::Relaxed)),
                    );
                    if let Some(r) = self.fwd_rate.get(id).filter(|r| r.active()) {
                        traffic.push_str(&format!(
                            " · now ↓ {} ↑ {}",
                            human_rate(r.down),
                            human_rate(r.up)
                        ));
                    }
                    Text::from(vec![first, Line::from(Span::styled(traffic, dim()))])
                }
                _ => Text::from(Line::from(Span::styled(describe_forward(fw, 0), dim()))),
            }
        });
        if let Some(t) = detail_text {
            f.render_widget(Paragraph::new(t), detail);
        }

        let foot_line = if let Some(id) = &p.confirm {
            self.hits.borrow_mut().push(list_area, Hit::Block);
            let name = self
                .forwards
                .forwards
                .get(id)
                .map(|f| f.name.clone())
                .unwrap_or_default();
            confirm(
                vec![Span::styled(
                    format!("Delete forward \"{name}\"? "),
                    Style::new().fg(theme::warn()),
                )],
                &YES_NO,
            )
        } else {
            hints(&[
                ("Enter", "start/stop"),
                ("n", "new"),
                ("e", "edit"),
                ("d", "delete"),
                ("a", "auto-start"),
                ("Esc", "close"),
            ])
        };
        // Item dibuang utuh dari kanan bila tidak muat.
        foot_line.draw(f, foot, &self.hits);

        if let Some(form) = &p.form {
            draw_form(f, form, area, self.prompts.is_empty(), &self.hits);
        }
    }
}

/// Penjelasan arah forward dalam bahasa manusia.
pub(super) fn describe_forward(fw: &shelm_core::Forward, port: u16) -> String {
    use shelm_core::ForwardKind;
    let bind = if port > 0 {
        match fw.bind.rsplit_once(':') {
            Some((h, _)) => format!("{h}:{port}"),
            None => format!("127.0.0.1:{port}"),
        }
    } else {
        fw.bind.clone()
    };
    let target = fw.target.clone().unwrap_or_default();
    match fw.kind {
        ForwardKind::Local => format!("{bind} on this machine → {target} via the server."),
        ForwardKind::Remote => {
            format!("{bind} on the server → {target} on this machine.")
        }
        ForwardKind::Dynamic => format!("SOCKS proxy on {bind}; traffic exits via the server."),
    }
}
