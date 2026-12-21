//! Tampilan: tab bar, daftar host + detail, terminal, modal, status bar.

mod dialogs;
mod forwards;
pub(crate) mod hosts;
mod import;
mod manager;
mod pane;
mod sftp;
mod snippets;
pub(crate) mod theme;
mod update;
mod wizard;
mod workspaces;

use crate::session_log::is_logging;
use dialogs::{draw_form, draw_prompt, draw_vault_modal};

use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span, Text};
use ratatui::widgets::{Block, BorderType, Clear, Padding, Paragraph};

use crate::app::{App, Modal, View};
use crate::tabs::TabStatus;
use crate::textinput::LineInput;

impl App {
    /// Warna aksen host sebuah pane (M25). Dibaca dari daftar host terkini
    /// agar edit warna langsung terlihat di tab yang sudah terbuka; host yang
    /// sudah dihapus memakai warna saat pane dibuka.
    pub(crate) fn pane_color(&self, p: &crate::tabs::Pane) -> Option<shelm_core::HostColor> {
        self.list
            .entries
            .iter()
            .find(|e| e.source == p.source)
            .map_or(p.target.color, |e| e.target.color)
    }

    pub(crate) fn draw(&self, f: &mut Frame) {
        let area = f.area();
        let [top, body, bottom] = Layout::vertical([
            Constraint::Length(1),
            Constraint::Min(1),
            Constraint::Length(1),
        ])
        .areas(area);
        self.draw_tabs(f, top);
        match self.view {
            View::Hosts => self.draw_hosts(f, body),
            View::Tab(i) => self.draw_tab(f, i),
        }
        self.draw_status(f, bottom);
        if self.wizard.is_some() {
            self.draw_wizard(f, area);
        }
        if let Some(m) = &self.modal {
            self.draw_modal(f, m, area);
        }
        if let Some(p) = self.prompts.front() {
            draw_prompt(f, p, area);
        }
    }

    fn draw_tabs(&self, f: &mut Frame, area: Rect) {
        let mut spans = vec![Span::styled(
            " shelm ",
            Style::new().fg(Color::Black).bg(ACCENT).bold(),
        )];
        let hosts_style = if self.view == View::Hosts {
            Style::new().fg(Color::Black).bg(Color::White).bold()
        } else {
            Style::new()
        };
        spans.push(Span::raw(" "));
        spans.push(Span::styled(" ≡ Hosts ", hosts_style));
        for (i, t) in self.tabs.iter().enumerate() {
            let (sym, color) = match t.status() {
                TabStatus::Connecting => ("◐", Color::Yellow),
                TabStatus::Live => ("●", Color::Green),
                TabStatus::Ended => ("✖", Color::Red),
            };
            let active = self.view == View::Tab(i);
            let base = if active {
                Style::new().fg(Color::Black).bg(Color::White).bold()
            } else {
                Style::new()
            };
            spans.push(Span::raw(" "));
            // Warna host (M25): strip di depan nomor tab, lebar tetap sama.
            match t.focused().and_then(|p| self.pane_color(p)) {
                Some(c) => {
                    spans.push(Span::styled("▌", base.fg(theme::host_accent(c))));
                    spans.push(Span::styled(format!("{}:{} ", i + 1, t.name()), base));
                }
                None => spans.push(Span::styled(format!(" {}:{} ", i + 1, t.name()), base)),
            }
            spans.push(Span::styled(sym, base.fg(color)));
            if t.panes.iter().any(|p| is_logging(&p.log)) {
                spans.push(Span::styled("◉", base.fg(Color::Red)));
            }
            spans.push(Span::styled(
                if t.activity { "* " } else { " " },
                base.fg(Color::Yellow),
            ));
        }
        let mut right: Vec<Span> = Vec::new();
        if let Some(r) = self.newer_release() {
            right.push(Span::styled(
                format!(" ↑ update {} ", r.version),
                Style::new().fg(ACCENT).bold(),
            ));
        }
        let running = self.running_forwards();
        if running > 0 {
            right.push(Span::styled(
                format!(" ⇄ {} ", crate::plural(running, "forward", "")),
                Style::new().fg(Color::Magenta),
            ));
        }
        if self.vault.exists() {
            let (text, color) = if self.vault.is_unlocked() {
                (" vault: unlocked ", Color::Green)
            } else {
                (" vault: locked ", Color::DarkGray)
            };
            right.push(Span::styled(text, Style::new().fg(color)));
        }
        if !right.is_empty() {
            let used: usize = spans.iter().map(|s| s.width()).sum();
            let rw: usize = right.iter().map(|s| s.width()).sum();
            spans.push(Span::raw(
                " ".repeat((area.width as usize).saturating_sub(used + rw)),
            ));
            spans.extend(right);
        }
        f.render_widget(
            Paragraph::new(Line::from(spans)).style(Style::new().bg(Color::Black)),
            area,
        );
    }

    fn draw_status(&self, f: &mut Frame, area: Rect) {
        if let Some(fl) = &self.flash {
            let style = if fl.error {
                Style::new().fg(Color::Red)
            } else {
                Style::new().fg(Color::Green)
            };
            f.render_widget(
                Paragraph::new(Span::styled(format!(" {}", fl.text), style)),
                area,
            );
            return;
        }
        let line = if self.prefix.is_armed() {
            let mut s = vec![Span::styled(
                " PREFIX ",
                Style::new().fg(Color::Black).bg(Color::Yellow).bold(),
            )];
            s.extend(hints(&[
                ("w", "hosts"),
                ("1-9", "tab"),
                ("n/p", "switch tab"),
                ("x", "close pane"),
                ("[", "copy mode"),
                ("PgUp/PgDn", "scroll"),
                ("q", "quit"),
                ("^a", "send ^a"),
            ]));
            Line::from(s)
        } else {
            match self.view {
                View::Hosts if self.searching => Line::from(hints(&[
                    ("type", "search"),
                    ("↑↓", "move"),
                    ("⏎", "connect"),
                    ("Esc", "cancel"),
                ])),
                // Urutan: yang paling sering dipakai plus ? / q tetap terlihat
                // di 80 kolom; fit_hints membuang dari kanan.
                View::Hosts => Line::from(hints(&[
                    ("⏎", "connect"),
                    ("s", "SFTP"),
                    ("f", "forward"),
                    ("/", "search"),
                    ("n", "new"),
                    ("e", "edit"),
                    ("?", "help"),
                    ("q", "quit"),
                    ("x", "snippets"),
                    ("w", "workspaces"),
                    ("U", "update"),
                    ("[ ]", "filter"),
                    ("o", "sort"),
                ])),
                View::Tab(_) if self.copy.is_some() => {
                    let mut s = vec![Span::styled(
                        " COPY ",
                        Style::new().fg(Color::Black).bg(Color::Magenta).bold(),
                    )];
                    s.extend(hints(&[
                        ("hjkl", "move"),
                        ("v/V", "select"),
                        ("y", "copy"),
                        ("^u/^d g/G", "scroll"),
                        ("q", "exit"),
                    ]));
                    Line::from(s)
                }
                View::Tab(i) => {
                    let t = &self.tabs[i];
                    let mut s = Vec::new();
                    if t.broadcast {
                        s.push(Span::styled(
                            " BROADCAST ",
                            Style::new().fg(Color::White).bg(Color::Red).bold(),
                        ));
                    }
                    if t.zoom {
                        s.push(Span::styled(
                            " ZOOM ",
                            Style::new().fg(Color::Black).bg(Color::Yellow).bold(),
                        ));
                    }
                    if t.focused().is_some_and(|p| is_logging(&p.log)) {
                        s.push(Span::styled(
                            " REC ",
                            Style::new().fg(Color::White).bg(Color::Red).bold(),
                        ));
                    }
                    if let Some(p) = t.focused() {
                        s.push(Span::styled(
                            format!(" {}@{}:{} ", p.target.user, p.target.host, p.target.port),
                            Style::new().fg(ACCENT),
                        ));
                        if let Some(title) = &p.title {
                            s.push(Span::raw(format!("{title} ")));
                        }
                        if let Some(session) = p.session() {
                            let off = session.backend.display_offset();
                            if off > 0 {
                                s.push(Span::styled(
                                    format!("[scroll +{off}] "),
                                    Style::new().fg(Color::Yellow),
                                ));
                            }
                        }
                    }
                    if t.panes.len() > 1 {
                        s.push(Span::styled(
                            format!("[{}] ", crate::plural(t.panes.len(), "pane", "")),
                            DIM,
                        ));
                    }
                    s.extend(hints(&[
                        ("^a w", "hosts"),
                        ("^a v", "split"),
                        ("^a x", "close pane"),
                        ("^a ?", "help"),
                    ]));
                    Line::from(s)
                }
            }
        };
        f.render_widget(Paragraph::new(fit_hints(line, area.width)), area);
    }

    fn draw_modal(&self, f: &mut Frame, m: &Modal, area: Rect) {
        match m {
            Modal::Form(form) => draw_form(f, form, area, self.prompts.is_empty()),
            Modal::Manager(m) => self.draw_manager(f, m, area),
            Modal::Confirm { message, action } => {
                let r = centered(area, (message.chars().count() as u16 + 8).max(36), 5);
                f.render_widget(Clear, r);
                let mut keys = vec![key("y"), Span::raw(" yes    ")];
                if matches!(action, crate::app::ConfirmAction::Quit) && self.open_pane_count() > 0 {
                    keys.extend([key("d"), Span::raw(" quit & discard    ")]);
                }
                keys.extend([key("n"), Span::raw(" cancel")]);
                let text = Text::from(vec![
                    Line::raw(message.clone()),
                    Line::raw(""),
                    Line::from(keys),
                ]);
                let block = Block::bordered()
                    .border_type(BorderType::Rounded)
                    .border_style(Style::new().fg(Color::Yellow))
                    .title(" Confirm ");
                f.render_widget(Paragraph::new(text).centered().block(block), r);
            }
            Modal::Vault(m) => draw_vault_modal(f, m, area),
            Modal::VaultPassword(m) => dialogs::draw_password_modal(f, m, area),
            Modal::Forwards(p) => self.draw_forwards(f, p, area),
            Modal::Workspaces(p) => self.draw_workspaces(f, p, area),
            Modal::Update(p) => self.draw_update(f, p, area),
            Modal::Snippets(p) => self.draw_snippets(f, p, area),
            Modal::Import(d) => self.draw_import(f, d, area),
            Modal::Help => {
                let rows: &[(&str, &str)] = &[
                    ("Host list", ""),
                    ("Enter", "connect in new tab"),
                    ("v / Shift+Enter", "connect in split (or Alt+Enter)"),
                    ("s", "SFTP in new tab"),
                    ("f", "port forwarding"),
                    ("x", "snippets"),
                    ("w", "workspaces"),
                    ("U", "update shelm"),
                    ("q", "quit"),
                    ("/", "search name/address/user/group/tag"),
                    ("n / e / d", "new host / edit / delete"),
                    ("I", "import ~/.ssh/config"),
                    ("i / m", "manage identities/groups/keychain"),
                    ("L", "lock / unlock vault"),
                    ("P", "change master password"),
                    ("hjkl / arrows", "move between cards (g G first/last)"),
                    ("[ ]", "filter by group / tag"),
                    ("o", "sort by name / recently used"),
                    ("dbl-click", "connect to host"),
                    ("1-9 / Tab", "open session tab"),
                    ("", ""),
                    ("In a session (prefix Ctrl+a)", ""),
                    ("^a w / ^a 0", "back to host list"),
                    ("^a 1-9, ^a n/p", "switch tab"),
                    ("^a v / ^a -", "split left-right / top-bottom"),
                    ("^a h j k l", "move between panes (or arrows)"),
                    ("^a H J K L", "resize pane (or Shift+arrows)"),
                    ("^a =", "equalize pane sizes"),
                    ("^a z", "zoom pane"),
                    ("^a b", "broadcast to all panes"),
                    ("^a g", "session log (on / off)"),
                    ("mouse drag", "select & copy (2× click word, 3× line)"),
                    ("Shift+drag", "copy while an app grabs the mouse"),
                    ("^a [", "copy mode (v select, y copy)"),
                    ("^a s", "SFTP side by side, no re-login"),
                    ("^a f", "port forwarding"),
                    ("^a W", "workspaces"),
                    ("^a U", "update shelm"),
                    ("^a e", "snippets: paste / run ({{var}} prompts)"),
                    ("^a x / ^a &", "close pane / close tab"),
                    ("^a PgUp / PgDn", "scroll history"),
                    ("^a ^a", "send Ctrl+a to server"),
                    ("^a q", "quit shelm"),
                ];
                let to_line = |(k, d): &(&str, &str)| -> Line<'static> {
                    if d.is_empty() {
                        Line::from(Span::styled(k.to_string(), theme::title()))
                    } else {
                        Line::from(vec![
                            Span::raw("  "),
                            Span::styled(format!("{k:<16}"), Style::new().fg(ACCENT)),
                            Span::raw(d.to_string()),
                        ])
                    }
                };
                // Dua kolom (daftar host | di dalam sesi) bila layar cukup lebar.
                let split = rows.iter().position(|(k, d)| k.is_empty() && d.is_empty());
                let block = Block::bordered()
                    .border_type(BorderType::Rounded)
                    .border_style(Style::new().fg(ACCENT))
                    .title(" Help ")
                    .title_bottom(Line::from(" press any key ").centered());
                match split {
                    Some(i) if area.width >= 124 => {
                        let (a, b) = (&rows[..i], &rows[i + 1..]);
                        let h = a.len().max(b.len()) as u16 + 2;
                        let r = centered(area, 122, h);
                        f.render_widget(Clear, r);
                        let inner = block.inner(r);
                        f.render_widget(block, r);
                        let [left, right] =
                            Layout::horizontal([Constraint::Length(60), Constraint::Min(0)])
                                .areas(inner);
                        f.render_widget(
                            Paragraph::new(a.iter().map(to_line).collect::<Vec<_>>()),
                            left,
                        );
                        f.render_widget(
                            Paragraph::new(b.iter().map(to_line).collect::<Vec<_>>()),
                            right,
                        );
                    }
                    _ => {
                        let lines: Vec<Line> = rows.iter().map(to_line).collect();
                        let r = centered(area, 60, rows.len() as u16 + 2);
                        f.render_widget(Clear, r);
                        f.render_widget(Paragraph::new(lines).block(block), r);
                    }
                }
            }
        }
    }
}

use theme::{ACCENT, DIM};

fn centered(area: Rect, w: u16, h: u16) -> Rect {
    let w = w.min(area.width);
    let h = h.min(area.height);
    Rect::new(
        area.x + (area.width - w) / 2,
        area.y + (area.height - h) / 2,
        w,
        h,
    )
}

/// Path untuk flash: `~/...`, lalu bila masih lebih dari `max` karakter,
/// folder di tengah diganti `…` agar nama file (bagian terpenting) tetap
/// terlihat. Contoh: `~/.local/…/snippet-runs/2026-…-check-disk.txt`.
pub(crate) fn short_path(path: &str, max: usize) -> String {
    let p = tilde(path);
    if p.chars().count() <= max {
        return p;
    }
    let parts: Vec<&str> = p.split('/').collect();
    if parts.len() < 3 {
        return p;
    }
    let (first, rest) = (parts[0], &parts[1..]);
    // Ambil sebanyak mungkin komponen dari belakang.
    let mut tail: Vec<&str> = Vec::new();
    for part in rest.iter().rev() {
        let len: usize = tail.iter().map(|t| t.chars().count() + 1).sum();
        if !tail.is_empty() && first.chars().count() + 2 + len + part.chars().count() + 1 > max {
            break;
        }
        tail.push(part);
    }
    tail.reverse();
    if tail.len() == rest.len() {
        return p;
    }
    format!("{first}/…/{}", tail.join("/"))
}

/// Singkat path di bawah home menjadi `~/...`.
pub(crate) fn tilde(path: &str) -> String {
    match std::env::var("HOME") {
        Ok(home) if !home.is_empty() && path.starts_with(&home) => {
            format!("~{}", &path[home.len()..])
        }
        _ => path.to_string(),
    }
}

fn key(k: &str) -> Span<'_> {
    Span::styled(k, Style::new().fg(ACCENT).add_modifier(Modifier::BOLD))
}

/// "k1 desk1 · k2 desk2" untuk status bar.
fn hints<'a>(items: &[(&'a str, &'a str)]) -> Vec<Span<'a>> {
    let mut out = vec![Span::raw(" ")];
    for (i, (k, d)) in items.iter().enumerate() {
        if i > 0 {
            out.push(Span::styled(" · ", DIM));
        }
        out.push(key(k));
        out.push(Span::styled(format!(" {d}"), DIM));
    }
    out
}

/// Bar hint satu baris: bila tidak muat, buang item dari kanan di batas
/// pemisah " · " supaya tidak terpotong di tengah kata.
pub(super) fn fit_hints(line: Line<'_>, width: u16) -> Line<'_> {
    let width = width as usize;
    if line.width() <= width {
        return line;
    }
    let spans = line.spans;
    let mut used = 0;
    let mut cut = None;
    for (i, s) in spans.iter().enumerate() {
        if s.content == " · " && used <= width {
            cut = Some(i);
        }
        used += s.width();
    }
    match cut {
        Some(i) => Line::from(spans[..i].to_vec()),
        None => Line::from(spans),
    }
}

/// Kotak dialog dengan border dan judul.
fn dialog(
    f: &mut Frame,
    area: Rect,
    w: u16,
    h: u16,
    title: &str,
    color: Color,
) -> (Rect, Block<'static>) {
    let r = centered(area, w, h);
    f.render_widget(Clear, r);
    let block = Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(Style::new().fg(color))
        .title(Span::styled(title.to_string(), Style::new().bold()))
        .padding(Padding::horizontal(1));
    (r, block)
}

/// Baris input "› ••••" dan kolom kursornya (relatif terhadap area dalam).
fn input_line<'a>(input: &LineInput, width: usize, active: bool) -> (Line<'a>, u16) {
    let (text, cur) = input.view(width);
    let marker = if active { Style::new().fg(ACCENT) } else { DIM };
    (
        Line::from(vec![Span::styled("› ", marker), Span::raw(text)]),
        2 + cur as u16,
    )
}

/// Bungkus teks per kata ke lebar `width`.
pub(super) fn wrap_text(text: &str, width: usize, _indent: usize) -> Vec<String> {
    let width = width.max(10);
    let mut out = Vec::new();
    let mut line = String::new();
    for word in text.split_whitespace() {
        if !line.is_empty() && line.chars().count() + 1 + word.chars().count() > width {
            out.push(std::mem::take(&mut line));
        }
        if !line.is_empty() {
            line.push(' ');
        }
        line.push_str(word);
    }
    if !line.is_empty() {
        out.push(line);
    }
    out
}

/// Sorot rentang grid `a..=b` (koordinat line/col backend) di dalam pane `r`.
fn highlight(f: &mut Frame, offset: i32, r: Rect, a: (i32, u16), b: (i32, u16)) {
    let buf = f.buffer_mut();
    for line in a.0..=b.0 {
        let row = line + offset;
        if row < 0 || row >= r.height as i32 {
            continue;
        }
        let c0 = if line == a.0 { a.1 } else { 0 };
        let c1 = if line == b.0 {
            b.1
        } else {
            r.width.saturating_sub(1)
        };
        for col in c0..=c1.min(r.width.saturating_sub(1)) {
            if let Some(cell) = buf.cell_mut((r.x + col, r.y + row as u16)) {
                cell.set_style(Style::new().fg(Color::Black).bg(Color::Cyan));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_path_keeps_file_name() {
        assert_eq!(short_path("/srv/a.txt", 60), "/srv/a.txt");
        let long = "/home/u/.local/state/shelm/snippet-runs/2026-12-18_03-41-04Z-check-disk.txt";
        let s = short_path(long, 60);
        assert!(s.chars().count() <= 60, "{s}");
        assert!(
            s.ends_with("/snippet-runs/2026-12-18_03-41-04Z-check-disk.txt"),
            "{s}"
        );
        assert!(s.starts_with("/…/") || s.starts_with("~/…/"), "{s}");
        // Nama file yang sendirian sudah kepanjangan tetap utuh.
        let huge = format!("/a/b/{}", "x".repeat(80));
        assert!(short_path(&huge, 60).ends_with(&"x".repeat(80)));
    }

    #[test]
    fn fit_hints_drops_whole_items() {
        let line = Line::from(hints(&[("⏎", "connect"), ("s", "sftp"), ("e", "edit")]));
        assert_eq!(fit_hints(line.clone(), 80).width(), line.width());
        let text: String = fit_hints(line, 22)
            .spans
            .iter()
            .map(|s| s.content.as_ref())
            .collect();
        assert_eq!(text, " ⏎ connect · s sftp");
    }
}
