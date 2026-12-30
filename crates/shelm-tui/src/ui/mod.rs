//! Tampilan: tab bar, daftar host + detail, terminal, modal, status bar.

mod dialogs;
mod forwards;
mod history;
pub(crate) mod hosts;
mod import;
mod manager;
mod menu;
mod palette;
mod pane;
mod sftp;
mod side;
mod snippets;
pub(crate) mod theme;
mod update;
mod wizard;
mod workspaces;

use crate::session_log::is_logging;
use dialogs::{draw_form, draw_prompt, draw_vault_modal};

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Clear, Padding, Paragraph};

use crate::actions::{Action, Scope};
use crate::app::{App, Modal, View};
use crate::hits::{Hit, HitLine, line_at};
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
        self.hits.borrow_mut().begin();
        let area = f.area();
        let [main, bottom] =
            Layout::vertical([Constraint::Min(2), Constraint::Length(1)]).areas(area);
        let [side, main] = Layout::horizontal([
            Constraint::Length(self.side_form().width()),
            Constraint::Min(1),
        ])
        .areas(main);
        self.draw_side(f, side);
        let [top, body] = Layout::vertical([Constraint::Length(1), Constraint::Min(1)]).areas(main);
        self.draw_tabs(f, top);
        match self.view {
            View::Hosts => self.draw_hosts(f, body),
            View::Tab(i) => self.draw_tab(f, i),
        }
        self.draw_status(f, bottom);
        if self.wizard.is_some() {
            self.hits.borrow_mut().layer(area);
            self.draw_wizard(f, area);
        }
        if let Some(m) = &self.modal {
            self.hits.borrow_mut().layer(area);
            self.draw_modal(f, m, area);
        }
        if let Some(p) = self.prompts.front() {
            self.hits.borrow_mut().layer(area);
            draw_prompt(f, p, area, &self.hits);
        }
        self.hits.borrow_mut().end();
        self.draw_hover(f);
    }

    /// Sorot target klik di bawah kursor. Sel yang sudah berlatar sendiri
    /// (baris terpilih, tab aktif, lencana) dibiarkan agar tetap terbaca.
    fn draw_hover(&self, f: &mut Frame) {
        let hits = self.hits.borrow();
        let Some(r) = self.hover.and_then(|(x, y)| hits.hover_rect(x, y)) else {
            return;
        };
        let r = r.intersection(f.area());
        let bar = theme::bar_bg();
        let buf = f.buffer_mut();
        for pos in r.positions() {
            let cell = &mut buf[pos];
            if cell.bg == Color::Reset || cell.bg == bar {
                cell.set_bg(theme::hover());
                // Teks redup nyaris tidak terbaca di atas latar sorotan.
                if cell.fg == theme::muted() {
                    cell.set_fg(theme::subtle());
                }
            }
        }
    }

    fn draw_tabs(&self, f: &mut Frame, area: Rect) {
        let mut line = HitLine::default();
        line.push(Span::styled(
            " shelm ",
            Style::new().fg(theme::on_accent()).bg(accent()).bold(),
        ));
        let hosts_style = if self.view == View::Hosts {
            Style::new()
                .fg(theme::inverse_fg())
                .bg(theme::inverse_bg())
                .bold()
        } else {
            Style::new()
        };
        line.push(Span::raw(" "));
        line.push_hit(
            [Span::styled(" ≡ Hosts ", hosts_style)],
            Some(Hit::Run(Action::Hosts)),
        );
        // Nama workspace aktif, bila ada lebih dari satu dan panel samping
        // tidak menampilkannya.
        if self.spaces.len() > 1 && self.side_form() != crate::side::SideForm::Full {
            let at = self.space_index();
            let text = format!(
                " {} {}/{} ",
                hosts::ellipsize(&self.spaces[at].name, 20),
                at + 1,
                self.spaces.len()
            );
            line.push(Span::raw(" "));
            line.push_hit(
                [Span::styled(text, Style::new().fg(accent()).bold())],
                Some(Hit::Run(Action::Workspaces)),
            );
        }
        for (n, i) in self.space_tabs().into_iter().enumerate() {
            let t = &self.tabs[i];
            let (sym, color) = match t.status() {
                TabStatus::Connecting => ("◐", theme::warn()),
                TabStatus::Live => ("●", theme::ok()),
                TabStatus::Ended => ("✖", theme::danger()),
            };
            let active = self.view == View::Tab(i);
            let base = if active {
                Style::new()
                    .fg(theme::inverse_fg())
                    .bg(theme::inverse_bg())
                    .bold()
            } else {
                Style::new()
            };
            line.push(Span::raw(" "));
            let mut spans = Vec::new();
            // Warna host (M25): strip di depan nomor tab, lebar tetap sama.
            match t.focused().and_then(|p| self.pane_color(p)) {
                Some(c) => {
                    spans.push(Span::styled("▌", base.fg(theme::host_accent(c))));
                    spans.push(Span::styled(format!("{}:{} ", n + 1, t.name()), base));
                }
                None => spans.push(Span::styled(format!(" {}:{} ", n + 1, t.name()), base)),
            }
            spans.push(Span::styled(sym, base.fg(color)));
            if t.panes.iter().any(|p| is_logging(&p.log)) {
                spans.push(Span::styled("◉", base.fg(theme::danger())));
            }
            spans.push(Span::styled(
                if t.activity { "* " } else { " " },
                base.fg(theme::warn()),
            ));
            line.push_hit(spans, Some(Hit::Tab(i)));
        }
        let mut right = HitLine::default();
        if let Some(r) = self.newer_release() {
            right.push_hit(
                [Span::styled(
                    format!(" ↑ update {} ", r.version),
                    Style::new().fg(accent()).bold(),
                )],
                Some(Hit::Run(Action::Update)),
            );
        }
        let running = self.running_forwards();
        if running > 0 {
            right.push_hit(
                [Span::styled(
                    format!(" ⇄ {} ", crate::plural(running, "forward", "")),
                    Style::new().fg(theme::tag()),
                )],
                Some(Hit::Run(Action::Forwards)),
            );
        }
        if self.vault.exists() {
            let (text, color) = if self.vault.is_unlocked() {
                (" vault: unlocked ", theme::ok())
            } else {
                (" vault: locked ", theme::muted())
            };
            right.push_hit(
                [Span::styled(text, Style::new().fg(color))],
                Some(Hit::Run(Action::ToggleVault)),
            );
        }
        let used = line.width() + right.width();
        line.push(Span::raw(
            " ".repeat((area.width as usize).saturating_sub(used)),
        ));
        line.append(right);
        let line = line.register(area, &mut self.hits.borrow_mut());
        f.render_widget(
            Paragraph::new(line).style(Style::new().bg(theme::bar_bg())),
            area,
        );
    }

    fn draw_status(&self, f: &mut Frame, area: Rect) {
        if let Some(fl) = &self.flash {
            let style = if fl.error {
                Style::new().fg(theme::danger())
            } else {
                Style::new().fg(theme::ok())
            };
            f.render_widget(
                Paragraph::new(Span::styled(format!(" {}", fl.text), style)),
                area,
            );
            return;
        }
        let mut s = HitLine::default();
        if self.prefix.is_armed() {
            s.push(Span::styled(
                " PREFIX ",
                Style::new().fg(theme::on_warn()).bg(theme::warn()).bold(),
            ));
            let p = self.prefix.keymap().prefix_label();
            let send = format!("send {p}");
            push_hints(
                &mut s,
                [
                    self.hint(Scope::Session, &[Action::Hosts], "hosts", false),
                    key_hint("1-9", "tab", None),
                    self.hint(
                        Scope::Session,
                        &[Action::NextTab, Action::PrevTab],
                        "switch tab",
                        false,
                    ),
                    self.hint(Scope::Session, &[Action::ClosePane], "close pane", false),
                    self.hint(Scope::Session, &[Action::CopyMode], "copy mode", false),
                    self.hint(
                        Scope::Session,
                        &[Action::ScrollUp, Action::ScrollDown],
                        "scroll",
                        false,
                    ),
                    self.hint(Scope::Session, &[Action::Quit], "quit", false),
                    Some((p, send, None)),
                ],
            );
        } else {
            match self.view {
                View::Hosts if self.searching => push_hints(
                    &mut s,
                    [
                        key_hint("type", "search", None),
                        key_hint("↑↓", "move", None),
                        key_hint("⏎", "connect", Some(KeyCode::Enter)),
                        key_hint("Esc", "cancel", Some(KeyCode::Esc)),
                    ],
                ),
                // Urutan: yang paling sering dipakai plus ? / q tetap terlihat
                // di 80 kolom; fit_hints membuang dari kanan.
                View::Hosts => {
                    let h = |a: &[Action], d: &'static str| self.hint(Scope::Hosts, a, d, false);
                    push_hints(
                        &mut s,
                        [
                            h(&[Action::Connect], "connect"),
                            h(&[Action::SftpTab], "SFTP"),
                            h(&[Action::Forwards], "forward"),
                            h(&[Action::Search], "search"),
                            h(&[Action::NewHost], "new"),
                            h(&[Action::EditHost], "edit"),
                            h(&[Action::Help], "help"),
                            h(&[Action::Quit], "quit"),
                            h(&[Action::Snippets], "snippets"),
                            h(&[Action::Workspaces], "workspaces"),
                            h(&[Action::Update], "update"),
                            h(&[Action::FilterPrev, Action::FilterNext], "filter"),
                            h(&[Action::ToggleSort], "sort"),
                        ],
                    );
                }
                View::Tab(_) if self.copy.is_some() => {
                    s.push(Span::styled(
                        " COPY ",
                        Style::new().fg(theme::on_tag()).bg(theme::tag()).bold(),
                    ));
                    push_hints(
                        &mut s,
                        [
                            key_hint("hjkl", "move", None),
                            key_hint("v/V", "select", None),
                            key_hint("y", "copy", Some(KeyCode::Char('y'))),
                            key_hint("^u/^d g/G", "scroll", None),
                            key_hint("q", "exit", Some(KeyCode::Char('q'))),
                        ],
                    );
                }
                View::Tab(i) => {
                    let t = &self.tabs[i];
                    if t.broadcast {
                        s.push(Span::styled(
                            " BROADCAST ",
                            Style::new()
                                .fg(theme::on_danger())
                                .bg(theme::danger())
                                .bold(),
                        ));
                    }
                    if t.zoom {
                        s.push(Span::styled(
                            " ZOOM ",
                            Style::new().fg(theme::on_warn()).bg(theme::warn()).bold(),
                        ));
                    }
                    if t.focused().is_some_and(|p| is_logging(&p.log)) {
                        s.push(Span::styled(
                            " REC ",
                            Style::new()
                                .fg(theme::on_danger())
                                .bg(theme::danger())
                                .bold(),
                        ));
                    }
                    if let Some(p) = t.focused() {
                        s.push(Span::styled(
                            format!(" {}@{}:{} ", p.target.user, p.target.host, p.target.port),
                            Style::new().fg(accent()),
                        ));
                        if let Some(title) = &p.title {
                            s.push(Span::raw(format!("{title} ")));
                        }
                        if let Some(session) = p.session() {
                            let off = session.backend.display_offset();
                            if off > 0 {
                                s.push(Span::styled(
                                    format!("[scroll +{off}] "),
                                    Style::new().fg(theme::warn()),
                                ));
                            }
                        }
                    }
                    if t.panes.len() > 1 {
                        s.push(Span::styled(
                            format!("[{}] ", crate::plural(t.panes.len(), "pane", "")),
                            dim(),
                        ));
                    }
                    push_hints(
                        &mut s,
                        [
                            self.hint(Scope::Session, &[Action::Hosts], "hosts", true),
                            self.hint(Scope::Session, &[Action::SplitVertical], "split", true),
                            self.hint(Scope::Session, &[Action::ClosePane], "close pane", true),
                            self.hint(Scope::Session, &[Action::Help], "help", true),
                            self.hint(Scope::Session, &[Action::Palette], "commands", true),
                        ],
                    );
                }
            }
        }
        s.draw(f, area, &self.hits);
    }

    fn draw_modal(&self, f: &mut Frame, m: &Modal, area: Rect) {
        match m {
            Modal::Form(form) => draw_form(f, form, area, self.prompts.is_empty(), &self.hits),
            Modal::Manager(m) => self.draw_manager(f, m, area),
            Modal::Confirm { message, action } => {
                let r = centered(area, (message.chars().count() as u16 + 8).max(36), 5);
                f.render_widget(Clear, r);
                let mut keys = vec![("y", "yes")];
                if matches!(action, crate::app::ConfirmAction::Quit) && self.open_pane_count() > 0 {
                    keys.push(("d", "quit & discard"));
                }
                keys.push(("n", "cancel"));
                let block = Block::bordered()
                    .border_type(BorderType::Rounded)
                    .border_style(Style::new().fg(theme::warn()))
                    .title(" Confirm ");
                let inner = block.inner(r);
                f.render_widget(Paragraph::new(message.as_str()).centered().block(block), r);
                buttons(Vec::new(), "    ", &keys)
                    .guard(message.clone())
                    .draw_centered(f, line_at(inner, 2), &self.hits);
            }
            Modal::Vault(m) => draw_vault_modal(f, m, area, &self.hits),
            Modal::VaultPassword(m) => dialogs::draw_password_modal(f, m, area, &self.hits),
            Modal::Forwards(p) => self.draw_forwards(f, p, area),
            Modal::Workspaces(p) => self.draw_workspaces(f, p, area),
            Modal::Update(p) => self.draw_update(f, p, area),
            Modal::Snippets(p) => self.draw_snippets(f, p, area),
            Modal::Import(d) => self.draw_import(f, d, area),
            Modal::Palette(p) => self.draw_palette(f, p, area),
            Modal::History(p) => self.draw_history(f, p, area),
            Modal::Menu(m) => self.draw_menu(f, m, area),
            Modal::Help => {
                // Klik di mana pun menutup bantuan, sama dengan tombol apa pun.
                let any = Hit::Key(KeyEvent::from(KeyCode::Esc));
                self.hits.borrow_mut().push(area, any);
                let rows = self.help_rows();
                let to_line = |(k, d): &(String, String)| -> Line<'static> {
                    if d.is_empty() {
                        Line::from(Span::styled(k.to_string(), theme::title()))
                    } else {
                        Line::from(vec![
                            Span::raw("  "),
                            Span::styled(format!("{k:<HELP_KEY_W$}"), Style::new().fg(accent())),
                            Span::raw(d.clone()),
                        ])
                    }
                };
                // Dua kolom (daftar host | di dalam sesi) bila layar cukup lebar.
                let split = rows.iter().position(|(k, d)| k.is_empty() && d.is_empty());
                let block = Block::bordered()
                    .border_type(BorderType::Rounded)
                    .border_style(Style::new().fg(accent()))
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

use theme::{accent, dim};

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

/// Lebar kolom tombol di bantuan `?`.
const HELP_KEY_W: usize = 16;

/// Satu baris bantuan `?`: tombol diambil dari keymap aktif (M27).
enum HelpKey {
    /// Judul seksi.
    Head,
    /// Tombol aksi; beberapa aksi digabung dengan " / ".
    Keys(Scope, &'static [Action]),
    /// Teks tetap (navigasi, mouse).
    Fixed(&'static str),
    /// Teks tetap setelah prefix, mis. `^a 1-9`.
    AfterPrefix(&'static str),
    /// Prefix dua kali.
    PrefixTwice,
}

impl App {
    /// Tombol untuk hint status bar; `None` bila aksi tidak punya tombol
    /// (hint dibuang). `with_prefix` = tulis prefix di depan (`^a v`).
    fn hint(
        &self,
        scope: Scope,
        actions: &[Action],
        desc: &'static str,
        with_prefix: bool,
    ) -> Option<Hint> {
        let km = self.prefix.keymap();
        let keys: Option<Vec<String>> = actions
            .iter()
            .map(|a| km.labels(scope, *a).into_iter().next())
            .collect();
        let keys: Vec<String> = keys?
            .into_iter()
            .map(|k| if k == "Enter" { "⏎".to_string() } else { k })
            .collect();
        let sep = if actions.len() == 2 && actions[0] == Action::FilterPrev {
            " "
        } else {
            "/"
        };
        let text = keys.join(sep);
        // Hint gabungan (mis. `n/p`) tidak punya satu aksi yang jelas.
        let hit = match actions {
            [a] => Some(Hit::Run(*a)),
            _ => None,
        };
        let text = if with_prefix {
            format!("{} {text}", km.prefix_label())
        } else {
            text
        };
        Some((text, desc.to_string(), hit))
    }

    /// Isi bantuan `?` sesuai tombol aktif. Baris tanpa tombol dibuang.
    fn help_rows(&self) -> Vec<(String, String)> {
        use Action as A;
        use HelpKey::*;
        use Scope::{Hosts as H, Session as S};
        let km = self.prefix.keymap();
        let p = km.prefix_label();
        let spec: &[(HelpKey, &str)] = &[
            (Head, "Host list"),
            (Keys(H, &[A::Connect]), "connect in new tab"),
            (Keys(H, &[A::ConnectSplit]), "connect in split"),
            (Keys(H, &[A::SftpTab]), "SFTP in new tab"),
            (Keys(H, &[A::Forwards]), "port forwarding"),
            (Keys(H, &[A::Snippets]), "snippets"),
            (Keys(H, &[A::Workspaces]), "workspaces"),
            (Keys(H, &[A::Update]), "update shelm"),
            (Keys(H, &[A::Palette]), "command palette"),
            (Keys(H, &[A::Quit]), "quit shelm"),
            (Keys(H, &[A::Search]), "search name/address/user/group/tag"),
            (
                Keys(H, &[A::NewHost, A::EditHost, A::DeleteHost]),
                "new host / edit / delete",
            ),
            (Keys(H, &[A::Import]), "import ~/.ssh/config"),
            (
                Keys(H, &[A::Identities, A::Groups]),
                "manage identities/groups/keychain",
            ),
            (Keys(H, &[A::ToggleVault]), "lock / unlock vault"),
            (Keys(H, &[A::History]), "connection history"),
            (Keys(H, &[A::ChangePassword]), "change master password"),
            (
                Fixed("hjkl / arrows"),
                "move between cards (g G first/last)",
            ),
            (
                Keys(H, &[A::FilterPrev, A::FilterNext]),
                "previous / next filter (group, tag)",
            ),
            (Keys(H, &[A::ToggleSort]), "sort by name / recently used"),
            (Fixed("dbl-click"), "connect to host"),
            (Fixed("1-9 / Tab"), "open session tab"),
            (Head, ""),
            (Head, "In a session"),
            (Keys(S, &[A::Hosts]), "back to host list"),
            (AfterPrefix("1-9"), "go to tab"),
            (Keys(S, &[A::NextTab, A::PrevTab]), "next / previous tab"),
            (
                Keys(S, &[A::SplitVertical, A::SplitHorizontal]),
                "split left-right / top-bottom",
            ),
            (
                Keys(S, &[A::FocusLeft, A::FocusDown, A::FocusUp, A::FocusRight]),
                "move between panes",
            ),
            (AfterPrefix("H J K L"), "resize pane (or Shift+arrows)"),
            (Keys(S, &[A::Equalize]), "equalize pane sizes"),
            (Keys(S, &[A::Zoom]), "zoom pane"),
            (Keys(S, &[A::Broadcast]), "broadcast to all panes"),
            (Keys(S, &[A::ToggleLog]), "session log (on / off)"),
            (
                Fixed("mouse drag"),
                "select & copy (2× click word, 3× line)",
            ),
            (Fixed("Shift+drag"), "copy while an app grabs the mouse"),
            (Keys(S, &[A::CopyMode]), "copy mode (v select, y copy)"),
            (Keys(S, &[A::SftpBeside]), "SFTP side by side, no re-login"),
            (Keys(S, &[A::Forwards]), "port forwarding"),
            (Keys(S, &[A::Workspaces]), "workspaces"),
            (
                Keys(S, &[A::PrevWorkspace, A::NextWorkspace]),
                "previous / next workspace",
            ),
            (Keys(S, &[A::NewWorkspace]), "new workspace"),
            (Keys(S, &[A::Sidebar]), "sidebar (full / compact / hidden)"),
            (Keys(S, &[A::Update]), "update shelm"),
            (
                Keys(S, &[A::Snippets]),
                "snippets: paste / run ({{var}} prompts)",
            ),
            (
                Keys(S, &[A::ClosePane, A::CloseTab]),
                "close pane / close tab",
            ),
            (
                Keys(S, &[A::ScrollUp, A::ScrollDown]),
                "scroll output up / down",
            ),
            (PrefixTwice, ""),
            (Keys(S, &[A::Palette]), "command palette"),
            (Keys(S, &[A::Quit]), "quit shelm"),
        ];
        let mut rows = Vec::new();
        for (k, d) in spec {
            let row = match k {
                Head if d.is_empty() => (String::new(), String::new()),
                Head if *d == "In a session" => (
                    format!("In a session (prefix {})", km.prefix_long()),
                    String::new(),
                ),
                Head => (d.to_string(), String::new()),
                Fixed(t) => (t.to_string(), d.to_string()),
                AfterPrefix(t) => (format!("{p} {t}"), d.to_string()),
                PrefixTwice => (
                    format!("{p} {p}"),
                    format!("send {} to server", km.prefix_long()),
                ),
                Keys(scope, actions) => {
                    let pre = |k: String| match scope {
                        S => format!("{p} {k}"),
                        H => k,
                    };
                    let fits = |t: &str| t.chars().count() < HELP_KEY_W;
                    let mut desc = d.to_string();
                    let key = if let [a] = actions {
                        // Satu aksi: tombol yang muat di kolom kiri (maks 2),
                        // sisanya di deskripsi sebagai "(or …)".
                        let labels: Vec<String> =
                            km.labels(*scope, *a).into_iter().map(pre).collect();
                        if labels.is_empty() {
                            continue;
                        }
                        let two = labels
                            .iter()
                            .take(2)
                            .cloned()
                            .collect::<Vec<_>>()
                            .join(" / ");
                        let shown = if labels.len() > 1 && fits(&two) { 2 } else { 1 };
                        let extra = &labels[shown..];
                        if !extra.is_empty() {
                            desc = format!("{desc} (or {})", extra.join(", "));
                        }
                        labels[..shown].join(" / ")
                    } else {
                        // Beberapa aksi: tombol pertama masing-masing. Aksi
                        // tanpa tombol dibuang, juga bagiannya di deskripsi
                        // bila deskripsi punya satu bagian per aksi.
                        let firsts: Vec<Option<String>> = actions
                            .iter()
                            .map(|a| km.labels(*scope, *a).into_iter().next())
                            .collect();
                        if firsts.iter().all(Option::is_none) {
                            continue;
                        }
                        let parts: Vec<&str> = d.split(" / ").collect();
                        if parts.len() == actions.len() {
                            desc = parts
                                .iter()
                                .zip(&firsts)
                                .filter(|(_, k)| k.is_some())
                                .map(|(p, _)| *p)
                                .collect::<Vec<_>>()
                                .join(" / ");
                        }
                        let keys: Vec<String> = firsts.into_iter().flatten().collect();
                        if matches!(actions.first(), Some(A::FocusLeft)) {
                            // h j k l: satu prefix untuk keempatnya; panah hanya
                            // disebut bila semua arah masih punya panah.
                            let arrows = [A::FocusLeft, A::FocusDown, A::FocusUp, A::FocusRight]
                                .iter()
                                .all(|a| {
                                    km.labels(*scope, *a)
                                        .iter()
                                        .any(|l| ["←", "↓", "↑", "→"].contains(&l.as_str()))
                                });
                            if arrows && keys.len() == 4 {
                                desc = format!("{desc} (or arrows)");
                            }
                            pre(keys.join(" "))
                        } else {
                            let full = keys
                                .iter()
                                .cloned()
                                .map(pre)
                                .collect::<Vec<_>>()
                                .join(" / ");
                            // Tidak muat: satu prefix untuk semua (`^a PgUp / PgDn`).
                            if fits(&full) {
                                full
                            } else {
                                pre(keys.join(" / "))
                            }
                        }
                    };
                    (key, desc)
                }
            };
            rows.push(row);
        }
        rows
    }
}

/// Teks tombol, keterangan, dan aksinya bila hint diklik.
type Hint = (String, String, Option<Hit>);

/// Hint dengan tombol tetap; `code` = tombol yang dikirim saat diklik.
fn key_hint(k: &str, d: &str, code: Option<KeyCode>) -> Option<Hint> {
    let hit = code.map(|c| Hit::Key(KeyEvent::from(c)));
    Some((k.to_string(), d.to_string(), hit))
}

/// Seperti [`hints`], dengan area klik per item. `None` dibuang.
fn push_hints(line: &mut HitLine, items: impl IntoIterator<Item = Option<Hint>>) {
    line.push(Span::raw(" "));
    for (i, (k, d, hit)) in items.into_iter().flatten().enumerate() {
        if i > 0 {
            line.push(Span::styled(" · ", dim()));
        }
        let key = Style::new().fg(accent()).add_modifier(Modifier::BOLD);
        line.push_hit(
            [Span::styled(k, key), Span::styled(format!(" {d}"), dim())],
            hit,
        );
    }
}

fn key(k: &str) -> Span<'_> {
    Span::styled(k, Style::new().fg(accent()).add_modifier(Modifier::BOLD))
}

/// Tombol untuk label petunjuk (`Enter`, `Ctrl+S`, `n`, …). `None` untuk
/// label yang mewakili beberapa tombol (`↑↓`, `hjkl`, `n e d`).
fn label_key(label: &str) -> Option<KeyEvent> {
    let code = match label {
        "Enter" | "⏎" | "Enter/m" | "e/Enter" => KeyCode::Enter,
        "Esc" => KeyCode::Esc,
        "Tab" => KeyCode::Tab,
        "Space" => KeyCode::Char(' '),
        _ => {
            let (s, mods) = match label.strip_prefix("Ctrl+") {
                Some(s) => (s, KeyModifiers::CONTROL),
                None => (label, KeyModifiers::NONE),
            };
            let mut chars = s.chars();
            let (Some(c), None) = (chars.next(), chars.next()) else {
                return None;
            };
            if !c.is_ascii_graphic() {
                return None;
            }
            let c = if mods.is_empty() {
                c
            } else {
                c.to_ascii_lowercase()
            };
            return Some(KeyEvent::new(KeyCode::Char(c), mods));
        }
    };
    Some(KeyEvent::from(code))
}

fn push_key(line: &mut HitLine, k: &str, text: Span<'static>) {
    let k = k.to_string();
    let hit = label_key(&k).map(Hit::Key);
    let style = Style::new().fg(accent()).add_modifier(Modifier::BOLD);
    line.push_hit([Span::styled(k, style), text], hit);
}

/// "k1 desk1 · k2 desk2"; tiap item bisa diklik.
fn hints(items: &[(&str, &str)]) -> HitLine {
    let mut out = HitLine::from(Span::raw(" "));
    for (i, (k, d)) in items.iter().enumerate() {
        if i > 0 {
            out.push(Span::styled(" · ", dim()));
        }
        push_key(&mut out, k, Span::styled(format!(" {d}"), dim()));
    }
    out
}

/// Tombol dialog: `lead`, lalu "k1 teks1<sep>k2 teks2".
fn buttons(lead: Vec<Span<'static>>, sep: &'static str, items: &[(&str, &str)]) -> HitLine {
    let mut out = HitLine::from(lead);
    for (i, (k, d)) in items.iter().enumerate() {
        if i > 0 {
            out.push(Span::raw(sep));
        }
        push_key(&mut out, k, Span::raw(format!(" {d}")));
    }
    out
}

/// Konfirmasi satu baris; pertanyaannya sekaligus menjadi penanda untuk
/// [`HitLine::guard`].
fn confirm(lead: Vec<Span<'static>>, items: &[(&str, &str)]) -> HitLine {
    let token = lead.iter().map(|s| s.content.as_ref()).collect();
    buttons(lead, "  ", items).guard(token)
}

const YES_NO: [(&str, &str); 2] = [("y", "yes"), ("n", "cancel")];

/// Bar hint satu baris: bila tidak muat, buang item dari kanan di batas
/// pemisah " · " supaya tidak terpotong di tengah kata.
pub(crate) fn fit_hints(line: Line<'_>, width: u16) -> Line<'_> {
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
    let marker = if active {
        Style::new().fg(accent())
    } else {
        dim()
    };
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
                cell.set_style(Style::new().fg(theme::on_accent()).bg(theme::accent()));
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
        let line = Line::from(hints(&[("⏎", "connect"), ("s", "sftp"), ("e", "edit")]).spans);
        assert_eq!(fit_hints(line.clone(), 80).width(), line.width());
        let text: String = fit_hints(line, 22)
            .spans
            .iter()
            .map(|s| s.content.as_ref())
            .collect();
        assert_eq!(text, " ⏎ connect · s sftp");
    }

    #[test]
    fn labels_map_to_one_key() {
        let ch = |c, m| Some(KeyEvent::new(KeyCode::Char(c), m));
        assert_eq!(label_key("Esc"), Some(KeyEvent::from(KeyCode::Esc)));
        assert_eq!(label_key("Space"), ch(' ', KeyModifiers::NONE));
        assert_eq!(label_key("K"), ch('K', KeyModifiers::NONE));
        assert_eq!(label_key("Ctrl+S"), ch('s', KeyModifiers::CONTROL));
        for l in [
            "↑↓",
            "Tab/↑↓",
            "n e d",
            "hjkl",
            "1-4",
            "type",
            "Enter/⌫",
            "…",
        ] {
            assert_eq!(label_key(l), None, "{l}");
        }
    }
}
