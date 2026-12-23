//! Dialog update shelm (M22).

use super::theme;
use std::sync::atomic::Ordering;

use super::hosts::ellipsize;
use super::{accent, centered, dim, fit_hints, hints};

use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Clear, Padding, Paragraph, Wrap};
use shelm_core::update::{InstallKind, Version};

use crate::app::App;
use crate::sftp_ui::human_size;
use crate::update_ui::{UpdState, UpdatePanel};

/// Baris catatan rilis yang ditampilkan.
const NOTES: usize = 8;

/// Cara pemasangan, satu kalimat.
fn how(kind: Option<&InstallKind>) -> (String, bool) {
    let sudo = |cmd: &str| format!("Runs {cmd} in the terminal; sudo may ask for your password.");
    match kind {
        None => ("Checking how shelm was installed…".into(), true),
        Some(InstallKind::Tarball) => (
            "Replaces the shelm binary in place. No sudo needed.".into(),
            true,
        ),
        Some(InstallKind::Pacman) => (sudo("sudo pacman -U"), true),
        Some(InstallKind::Apt) => (sudo("sudo apt install"), true),
        Some(InstallKind::Rpm { dnf: true }) => (sudo("sudo dnf install"), true),
        Some(InstallKind::Rpm { dnf: false }) => (sudo("sudo zypper install"), true),
        Some(InstallKind::Manual(why)) => (format!("Can't update automatically: {why}"), false),
    }
}

/// Satu baris catatan rilis (Markdown GitHub) untuk ditampilkan.
fn note_line(l: &str) -> Option<String> {
    let l = l.trim().trim_start_matches('#').trim();
    if l.is_empty() {
        return None;
    }
    let l = match l.strip_prefix("* ").or_else(|| l.strip_prefix("- ")) {
        Some(rest) => format!("• {rest}"),
        None => l.to_string(),
    };
    Some(l.replace("**", ""))
}

impl App {
    pub(super) fn draw_update(&self, f: &mut Frame, p: &UpdatePanel, area: Rect) {
        let r = centered(area, 80, 20.min(area.height.saturating_sub(2)));
        f.render_widget(Clear, r);
        let block = Block::bordered()
            .border_type(BorderType::Rounded)
            .border_style(Style::new().fg(accent()))
            .title(Span::styled(" Update shelm ", Style::new().bold()))
            .padding(Padding::horizontal(1));
        let inner = block.inner(r);
        f.render_widget(block, r);
        let [body, foot] =
            Layout::vertical([Constraint::Min(1), Constraint::Length(1)]).areas(inner);

        let current = Version::current();
        let latest = self.newer_release();
        let mut lines = vec![Line::from(vec![
            Span::styled("Installed  ", dim()),
            Span::raw(current.to_string()),
        ])];
        if let Some(r) = latest {
            lines.push(Line::from(vec![
                Span::styled("Latest     ", dim()),
                Span::styled(r.version.to_string(), Style::new().fg(accent()).bold()),
            ]));
        }
        lines.push(Line::raw(""));
        let warn = Style::new().fg(theme::warn());
        match &p.state {
            UpdState::Checking => lines.push(Line::raw("Checking for updates…")),
            UpdState::UpToDate => lines.push(Line::styled(
                "You have the latest version",
                Style::new().fg(theme::ok()),
            )),
            UpdState::Available => {
                if let Some(r) = latest {
                    // Dipotong per baris agar tidak terbungkus dan mendorong
                    // baris lain keluar dari kotak.
                    let w = (inner.width as usize).saturating_sub(2);
                    let notes: Vec<String> = r.notes.lines().filter_map(note_line).collect();
                    for l in notes.iter().take(NOTES) {
                        lines.push(Line::styled(format!("  {}", ellipsize(l, w)), dim()));
                    }
                    if notes.len() > NOTES {
                        lines.push(Line::styled(
                            ellipsize(&format!("  Full notes: {}", r.page), w + 2),
                            dim(),
                        ));
                    }
                    lines.push(Line::raw(""));
                }
                let (text, ok) = how(p.kind.as_ref());
                lines.push(Line::styled(text, if ok { Style::new() } else { warn }));
                if let (Some(InstallKind::Manual(why)), Some(r)) = (&p.kind, latest) {
                    // Arsitektur lain: tidak ada file untuk diunduh.
                    let text = if why.contains("x86_64") {
                        format!("See {}", r.page)
                    } else {
                        format!("Download it from {}", r.page)
                    };
                    lines.push(Line::styled(text, dim()));
                }
            }
            UpdState::Downloading { progress, total } => {
                let done = progress.load(Ordering::Relaxed);
                if *total == 0 {
                    // Ukuran tidak tercantum di rilis: tampilkan yang sudah masuk.
                    lines.push(Line::raw(format!("Downloading  {}", human_size(done))));
                } else {
                    let (fill, empty, pct) = crate::specs_ui::bar(done, *total, 24);
                    lines.push(Line::from(vec![
                        Span::raw("Downloading  "),
                        Span::styled(fill, Style::new().fg(accent())),
                        Span::styled(empty, dim()),
                        Span::raw(format!(
                            " {pct}%  {} of {}",
                            human_size(done),
                            human_size(*total)
                        )),
                    ]));
                }
            }
            UpdState::Installing => lines.push(Line::raw("Installing…")),
            UpdState::Done { version, .. } => {
                lines.push(Line::styled(
                    format!("Updated to {version}"),
                    Style::new().fg(theme::ok()).bold(),
                ));
                lines.push(Line::raw(
                    "Restart shelm to use it. Your tabs and splits reopen after the restart.",
                ));
            }
            UpdState::Failed(e) => {
                lines.push(Line::styled(e.clone(), Style::new().fg(theme::danger())))
            }
        }
        lines.push(Line::raw(""));
        lines.push(Line::styled(
            if self.settings.update_check {
                "Auto-check: on (at most once a day)"
            } else {
                "Auto-check: off"
            },
            dim(),
        ));
        f.render_widget(Paragraph::new(lines).wrap(Wrap { trim: false }), body);

        let auto = if self.settings.update_check {
            "turn off auto-check"
        } else {
            "turn on auto-check"
        };
        let can_update = crate::update_ui::can_update(p, latest.is_some());
        let foot_line = match &p.state {
            UpdState::Downloading { .. } | UpdState::Installing => {
                Line::styled(" Can't close while updating", dim())
            }
            UpdState::Done { .. } => {
                Line::from(hints(&[("Enter", "restart now"), ("Esc", "later")]))
            }
            _ if can_update => Line::from(hints(&[
                ("Enter", "update now"),
                ("c", "check again"),
                ("a", auto),
                ("Esc", "close"),
            ])),
            _ => Line::from(hints(&[
                ("c", "check again"),
                ("a", auto),
                ("Esc", "close"),
            ])),
        };
        f.render_widget(Paragraph::new(fit_hints(foot_line, foot.width)), foot);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn release_notes_are_cleaned() {
        assert_eq!(
            note_line("## What's Changed").as_deref(),
            Some("What's Changed")
        );
        assert_eq!(
            note_line("* **Full Changelog**: https://x").as_deref(),
            Some("• Full Changelog: https://x")
        );
        assert_eq!(note_line("- fix").as_deref(), Some("• fix"));
        assert_eq!(note_line("   "), None);
    }
}
