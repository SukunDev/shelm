//! Tampilan: tab bar, daftar host + detail, terminal, modal, status bar.

use std::sync::atomic::Ordering;

use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span, Text};
use ratatui::widgets::{
    Block, BorderType, Clear, List, ListItem, ListState, Padding, Paragraph, Wrap,
};
use shelm_ssh::Prompt;

use crate::app::{ActivePrompt, App, Modal, View};
use crate::form::Form;
use crate::fwd_ui::{FwdPanel, FwdRuntime};
use crate::hostlist::{Row, Source};
use crate::manage::{ManageKind, Manager};
use crate::reconnect::{Lost, MAX_ATTEMPTS, Resume};
use crate::sftp_ui::{
    LOCAL, REMOTE, Row as FileRow, SftpInput, SftpView, Transfer, TransferState, format_time,
    human_size,
};
use crate::snip_ui::{RunState, SnipPanel, SnippetRun, strip_ansi};
use crate::tabs::{Pane, PaneState, TabStatus};
use crate::textinput::LineInput;
use crate::vault_ui::{PromptStage, VaultModal};
use shelm_core::KeyRef;

const ACCENT: Color = Color::Cyan;
const DIM: Style = Style::new().fg(Color::DarkGray);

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

/// Singkat path di bawah home menjadi `~/...`.
fn tilde(path: &str) -> String {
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

impl App {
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
        spans.push(Span::styled(" ≡ Host ", hosts_style));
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
            spans.push(Span::styled(format!(" {}:{} ", i + 1, t.name()), base));
            spans.push(Span::styled(sym, base.fg(color)));
            spans.push(Span::styled(
                if t.activity { "* " } else { " " },
                base.fg(Color::Yellow),
            ));
        }
        let mut right: Vec<Span> = Vec::new();
        let running = self.running_forwards();
        if running > 0 {
            right.push(Span::styled(
                format!(" ⇄ {running} forward "),
                Style::new().fg(Color::Magenta),
            ));
        }
        if self.vault.exists() {
            let (text, color) = if self.vault.is_unlocked() {
                (" vault: terbuka ", Color::Green)
            } else {
                (" vault: terkunci ", Color::DarkGray)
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
                ("w", "daftar host"),
                ("1-9", "tab"),
                ("n/p", "pindah tab"),
                ("x", "tutup tab"),
                ("[ ]", "gulir"),
                ("q", "keluar"),
                ("^a", "kirim ^a"),
            ]));
            Line::from(s)
        } else {
            match self.view {
                View::Hosts if self.searching => Line::from(hints(&[
                    ("ketik", "cari"),
                    ("↑↓", "pilih"),
                    ("Enter", "connect"),
                    ("Esc", "batal"),
                ])),
                View::Hosts => Line::from(hints(&[
                    ("Enter", "connect"),
                    ("s", "sftp"),
                    ("f", "forward"),
                    ("x", "snippet"),
                    ("/", "cari"),
                    ("n", "baru"),
                    ("e", "edit"),
                    ("d", "hapus"),
                    ("1-9", "tab"),
                    ("?", "bantuan"),
                    ("q", "keluar"),
                ])),
                View::Tab(_) if self.copy.is_some() => {
                    let mut s = vec![Span::styled(
                        " COPY ",
                        Style::new().fg(Color::Black).bg(Color::Magenta).bold(),
                    )];
                    s.extend(hints(&[
                        ("hjkl", "gerak"),
                        ("v/V", "pilih"),
                        ("y", "salin"),
                        ("^u/^d g/G", "gulir"),
                        ("q", "keluar"),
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
                                    format!("[gulir +{off}] "),
                                    Style::new().fg(Color::Yellow),
                                ));
                            }
                        }
                    }
                    if t.panes.len() > 1 {
                        s.push(Span::styled(format!("[{} pane] ", t.panes.len()), DIM));
                    }
                    s.extend(hints(&[
                        ("^a w", "daftar host"),
                        ("^a v", "split"),
                        ("^a x", "tutup pane"),
                        ("^a ?", "bantuan"),
                    ]));
                    Line::from(s)
                }
            }
        };
        f.render_widget(Paragraph::new(line), area);
    }

    fn draw_hosts(&self, f: &mut Frame, area: Rect) {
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
    fn host_status(&self, src: &Source) -> (&'static str, Color) {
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
                PaneState::Ended(_) => {}
            }
        }
        best
    }

    fn draw_details(&self, f: &mut Frame, area: Rect) {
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

    fn draw_tab(&self, f: &mut Frame, i: usize) {
        let area = self.pane();
        let Some(tab) = self.tabs.get(i) else { return };
        let rects = tab.rects(area);
        let overlay = !self.prompts.is_empty() || self.modal.is_some();
        let multi = rects.len() > 1;

        // Garis pemisah: isi seluruh area dengan latar, pane menimpanya.
        if multi {
            let sep = Style::new().fg(Color::DarkGray);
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
            let hl = Style::new().fg(if tab.broadcast { Color::Red } else { ACCENT });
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

    fn draw_pane(&self, f: &mut Frame, pane: &Pane, r: Rect, show_cursor: bool) {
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
                        format!("◐ Sedang connect ke {}@{}:{} …", t.user, t.host, t.port),
                        Style::new().fg(Color::Yellow),
                    )),
                    Line::raw(""),
                    Line::from(vec![
                        key("Esc"),
                        Span::styled(" batal  ·  ", DIM),
                        key("^a w"),
                        Span::styled(" daftar host", DIM),
                    ]),
                ]);
                f.render_widget(
                    Paragraph::new(text).centered().wrap(Wrap { trim: true }),
                    centered(r, r.width, 4),
                );
            }
            PaneState::Lost(lost) => self.draw_lost(f, lost, r),
            PaneState::Ended(msg) => {
                let text = Text::from(vec![
                    Line::from(Span::styled(
                        format!("✖ {msg}"),
                        Style::new().fg(Color::Red),
                    )),
                    Line::raw(""),
                    Line::from(vec![
                        key("r"),
                        Span::styled(" sambung ulang  ·  ", DIM),
                        key("x"),
                        Span::styled(" tutup  ·  ", DIM),
                        key("Esc"),
                        Span::styled(" daftar host", DIM),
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
    fn draw_lost(&self, f: &mut Frame, lost: &Lost, r: Rect) {
        if let Resume::Terminal(Some(old)) = &lost.resume {
            old.backend.render(r, f.buffer_mut());
            f.buffer_mut()
                .set_style(r, Style::new().add_modifier(Modifier::DIM));
        }
        let now = tokio::time::Instant::now();
        let status = match lost.seconds_left(now) {
            Some(s) => format!(
                "Sambung ulang dalam {s} dtk (percobaan {}/{MAX_ATTEMPTS})",
                lost.attempt + 1
            ),
            None => format!(
                "Menyambung ulang… (percobaan {}/{MAX_ATTEMPTS})",
                lost.attempt.max(1)
            ),
        };
        let mut lines = vec![
            Line::from(Span::styled(
                format!("⚠ {}", lost.reason),
                Style::new().fg(Color::Yellow).bold(),
            )),
            Line::raw(status),
        ];
        if let Some(err) = &lost.last_error {
            lines.push(Line::from(Span::styled(format!("Gagal: {err}"), DIM)));
        }
        lines.push(Line::raw(""));
        lines.push(Line::from(vec![
            key("Enter"),
            Span::styled(" sekarang  ·  ", DIM),
            key("Esc"),
            Span::styled(" batal  ·  ", DIM),
            key("x"),
            Span::styled(" tutup", DIM),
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
                        .border_style(Style::new().fg(Color::Yellow)),
                ),
            area,
        );
    }

    /// Sorot seleksi dan kursor copy mode di atas pane.
    fn draw_copy_overlay(&self, f: &mut Frame, offset: i32, r: Rect) {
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
            cell.set_style(Style::new().fg(Color::Black).bg(Color::Yellow));
        }
    }

    fn draw_modal(&self, f: &mut Frame, m: &Modal, area: Rect) {
        match m {
            Modal::Form(form) => draw_form(f, form, area, self.prompts.is_empty()),
            Modal::Manager(m) => self.draw_manager(f, m, area),
            Modal::Confirm { message, .. } => {
                let r = centered(area, (message.chars().count() as u16 + 8).max(36), 5);
                f.render_widget(Clear, r);
                let text = Text::from(vec![
                    Line::raw(message.clone()),
                    Line::raw(""),
                    Line::from(vec![
                        key("y"),
                        Span::raw(" ya    "),
                        key("n"),
                        Span::raw(" batal"),
                    ]),
                ]);
                let block = Block::bordered()
                    .border_type(BorderType::Rounded)
                    .border_style(Style::new().fg(Color::Yellow))
                    .title(" Konfirmasi ");
                f.render_widget(Paragraph::new(text).centered().block(block), r);
            }
            Modal::Vault(m) => draw_vault_modal(f, m, area),
            Modal::Forwards(p) => self.draw_forwards(f, p, area),
            Modal::Snippets(p) => self.draw_snippets(f, p, area),
            Modal::Import(d) => self.draw_import(f, d, area),
            Modal::Help => {
                let rows: &[(&str, &str)] = &[
                    ("Daftar host", ""),
                    ("Enter / v", "connect di tab baru / split"),
                    ("s", "SFTP di tab baru"),
                    ("f", "port forwarding"),
                    ("x", "snippet"),
                    ("/", "cari nama, alamat, user, grup, tag"),
                    ("n / e / d", "host baru / edit / hapus"),
                    ("I", "impor ~/.ssh/config"),
                    ("i / m", "kelola identitas / grup / keychain"),
                    ("L", "kunci / buka vault"),
                    ("j k ↑ ↓ g G", "navigasi"),
                    ("1-9 / Tab", "buka tab sesi"),
                    ("", ""),
                    ("Di dalam sesi (prefix Ctrl+a)", ""),
                    ("^a w / ^a 0", "ke daftar host"),
                    ("^a 1-9, ^a n/p", "pindah tab"),
                    ("^a v / ^a -", "split kiri-kanan / atas-bawah"),
                    ("^a h j k l", "pindah pane (atau panah)"),
                    ("^a H J K L", "ubah ukuran pane (atau Shift+panah)"),
                    ("^a =", "samakan ukuran pane"),
                    ("^a z", "zoom pane"),
                    ("^a b", "broadcast ke semua pane"),
                    ("drag mouse", "pilih & salin (klik 2× kata, 3× baris)"),
                    ("Shift+drag", "salin saat aplikasi memakai mouse"),
                    ("^a [", "copy mode (v pilih, y salin)"),
                    ("^a s", "SFTP di samping, tanpa login ulang"),
                    ("^a f", "port forwarding"),
                    ("^a e", "snippet: tempel / jalankan"),
                    ("^a x / ^a &", "tutup pane / tutup tab"),
                    ("^a PgUp / PgDn", "gulir riwayat"),
                    ("^a ^a", "kirim Ctrl+a ke server"),
                    ("^a q", "keluar shelm"),
                ];
                let lines: Vec<Line> = rows
                    .iter()
                    .map(|(k, d)| {
                        if d.is_empty() {
                            Line::from(Span::styled(*k, Style::new().fg(Color::Yellow).bold()))
                        } else {
                            Line::from(vec![
                                Span::raw("  "),
                                Span::styled(format!("{k:<16}"), Style::new().fg(ACCENT)),
                                Span::raw(*d),
                            ])
                        }
                    })
                    .collect();
                let r = centered(area, 60, rows.len() as u16 + 4);
                f.render_widget(Clear, r);
                let block = Block::bordered()
                    .border_type(BorderType::Rounded)
                    .border_style(Style::new().fg(ACCENT))
                    .title(" Bantuan ")
                    .title_bottom(Line::from(" tekan tombol apa saja ").centered());
                f.render_widget(Paragraph::new(lines).block(block), r);
            }
        }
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

fn draw_prompt(f: &mut Frame, p: &ActivePrompt, area: Rect) {
    let w = 72.min(area.width);
    let field_w = w.saturating_sub(8) as usize;
    let red = Style::new().fg(Color::Red);
    let mut cursor_row = None;
    let (title, mut lines): (&str, Vec<Line>) = match &p.req.prompt {
        Prompt::UnknownHostKey {
            host,
            port,
            algorithm,
            fingerprint,
        } => (
            " Host belum dikenal ",
            vec![
                Line::raw(format!("Keaslian {host}:{port} belum bisa dipastikan.")),
                Line::raw(""),
                Line::from(vec![
                    Span::styled("Tipe key     ", DIM),
                    Span::raw(algorithm.clone()),
                ]),
                Line::from(vec![
                    Span::styled("Fingerprint  ", DIM),
                    Span::styled(fingerprint.clone(), Style::new().fg(Color::Yellow)),
                ]),
                Line::raw(""),
                Line::from(vec![
                    key("y"),
                    Span::raw(" percaya & simpan   "),
                    key("o"),
                    Span::raw(" izinkan sekali   "),
                    key("n"),
                    Span::raw(" tolak"),
                ]),
            ],
        ),
        prompt if p.stage == PromptStage::Unlock => {
            let what = match prompt {
                Prompt::VaultKey { name, .. } => format!("Key \"{name}\""),
                Prompt::VaultSecret { label, .. } => label.clone(),
                Prompt::Passphrase { path, .. } => format!("Passphrase {}", tilde(path)),
                Prompt::Password { user, host, .. } => format!("Password {user}@{host}"),
                Prompt::UnknownHostKey { .. } => String::new(),
            };
            (
                " Buka vault ",
                vec![
                    Line::raw(format!("{what} tersimpan di vault.")),
                    Line::raw("Masukkan master password:"),
                ],
            )
        }
        Prompt::Password {
            user, host, retry, ..
        } => {
            let mut l = vec![Line::raw(format!("Password untuk {user}@{host}"))];
            if *retry {
                l.push(Line::from(Span::styled("Password salah, coba lagi.", red)));
            }
            (" Password ", l)
        }
        Prompt::VaultKey { name, .. } => (
            " Keychain ",
            vec![Line::raw(format!(
                "Mengambil key \"{name}\" dari keychain…"
            ))],
        ),
        Prompt::VaultSecret { label, .. } => (
            " Vault ",
            vec![Line::raw(format!("Mengambil {label} dari vault…"))],
        ),
        Prompt::Passphrase { path, retry, .. } => {
            let mut l = vec![Line::raw(format!("Passphrase untuk {}", tilde(path)))];
            if *retry {
                l.push(Line::from(Span::styled(
                    "Passphrase salah, coba lagi.",
                    red,
                )));
            }
            (" Passphrase key ", l)
        }
    };
    if !matches!(p.req.prompt, Prompt::UnknownHostKey { .. }) {
        lines.push(Line::raw(""));
        let (line, col) = input_line(&p.input, field_w, true);
        cursor_row = Some((lines.len(), col));
        lines.push(line);
        if let Some(e) = &p.error {
            lines.push(Line::from(Span::styled(format!("✖ {e}"), red)));
        }
        lines.push(Line::raw(""));
        let hint = if p.busy {
            Line::from(Span::styled(
                "Membuka vault…",
                Style::new().fg(Color::Yellow),
            ))
        } else if p.stage == PromptStage::Unlock {
            Line::from(vec![
                key("Enter"),
                Span::raw(" buka   "),
                key("Esc"),
                Span::raw(" ketik manual"),
            ])
        } else {
            let mut h = vec![
                key("Enter"),
                Span::raw(" kirim   "),
                key("Esc"),
                Span::raw(" batal"),
            ];
            if p.req.prompt.vault_key().is_some() {
                let mark = if p.save { "[x]" } else { "[ ]" };
                h.extend([
                    Span::raw("   "),
                    key("Tab"),
                    Span::raw(format!(" {mark} simpan ke vault")),
                ]);
            }
            Line::from(h)
        };
        lines.push(hint);
    }
    let color = if p.stage == PromptStage::Unlock {
        ACCENT
    } else {
        Color::Yellow
    };
    let (r, block) = dialog(f, area, w, lines.len() as u16 + 2, title, color);
    let inner = block.inner(r);
    f.render_widget(
        Paragraph::new(lines)
            .wrap(Wrap { trim: false })
            .block(block),
        r,
    );
    if let (Some((row, col)), false) = (cursor_row, p.busy) {
        f.set_cursor_position((inner.x + col, inner.y + row as u16));
    }
}

fn draw_vault_modal(f: &mut Frame, m: &VaultModal, area: Rect) {
    let w = 64.min(area.width);
    let field_w = w.saturating_sub(10) as usize;
    let mut lines = Vec::new();
    let mut cursor = None;
    if !m.pending.is_empty() {
        lines.push(Line::raw(m.note));
        lines.push(Line::raw(""));
    }
    let title = if m.create {
        lines.push(Line::raw("Buat master password untuk vault."));
        lines.push(Line::from(Span::styled(
            "Tidak bisa dipulihkan bila lupa.",
            Style::new().fg(Color::Yellow),
        )));
        lines.push(Line::raw(""));
        for (i, (label, input)) in [("Master password", &m.master), ("Ulangi", &m.confirm)]
            .into_iter()
            .enumerate()
        {
            let style = if m.focus == i {
                Style::new().fg(ACCENT).bold()
            } else {
                DIM
            };
            lines.push(Line::from(Span::styled(label, style)));
            let (line, col) = input_line(input, field_w, m.focus == i);
            if m.focus == i {
                cursor = Some((lines.len(), col));
            }
            lines.push(line);
        }
        " Buat vault "
    } else {
        lines.push(Line::raw("Master password:"));
        let (line, col) = input_line(&m.master, field_w, true);
        cursor = Some((lines.len(), col));
        lines.push(line);
        " Buka vault "
    };
    if let Some(e) = &m.error {
        lines.push(Line::from(Span::styled(
            format!("✖ {e}"),
            Style::new().fg(Color::Red),
        )));
    }
    lines.push(Line::raw(""));
    lines.push(if m.busy {
        Line::from(Span::styled("Memproses…", Style::new().fg(Color::Yellow)))
    } else {
        let skip = if m.pending.is_empty() {
            " batal"
        } else {
            " jangan simpan"
        };
        let mut h = vec![
            key("Enter"),
            Span::raw(" lanjut   "),
            key("Esc"),
            Span::raw(skip),
        ];
        if m.create {
            h.extend([Span::raw("   "), key("Tab"), Span::raw(" pindah")]);
        }
        Line::from(h)
    });
    let (r, block) = dialog(f, area, w, lines.len() as u16 + 2, title, ACCENT);
    let inner = block.inner(r);
    f.render_widget(
        Paragraph::new(lines)
            .wrap(Wrap { trim: false })
            .block(block),
        r,
    );
    if let (Some((row, col)), false) = (cursor, m.busy) {
        f.set_cursor_position((inner.x + col, inner.y + row as u16));
    }
}

/// Form generik: label │ nilai, dengan placeholder dan kursor.
fn draw_form(f: &mut Frame, form: &Form, area: Rect, show_cursor: bool) {
    let h = form.labels.len() as u16 + 6;
    let r = centered(area, 72, h);
    f.render_widget(Clear, r);
    let block = Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(Style::new().fg(ACCENT))
        .title(Span::styled(form.title(), Style::new().bold()));
    let inner = block.inner(r);
    f.render_widget(block, r);
    let value_w = inner.width.saturating_sub(14) as usize;
    let mut lines = Vec::new();
    lines.push(Line::raw(""));
    let mut cursor = None;
    for (i, (lbl, input)) in form.labels.iter().zip(&form.fields).enumerate() {
        let focused = i == form.focus;
        let (text, cur) = input.view(value_w);
        let lstyle = if focused {
            Style::new().fg(ACCENT).bold()
        } else {
            DIM
        };
        let hint = form.hints.get(i).copied().unwrap_or("");
        let value = if text.is_empty() && !focused && !hint.is_empty() {
            Span::styled(hint, DIM.add_modifier(Modifier::ITALIC))
        } else {
            Span::raw(text)
        };
        lines.push(Line::from(vec![
            Span::styled(format!(" {lbl:>10} │ "), lstyle),
            value,
        ]));
        if focused {
            cursor = Some((inner.x + 14 + cur as u16, inner.y + lines.len() as u16 - 1));
        }
    }
    lines.push(Line::raw(""));
    if let Some(err) = &form.error {
        lines.push(Line::from(Span::styled(
            format!(" ✖ {err}"),
            Style::new().fg(Color::Red),
        )));
    } else {
        lines.push(Line::from(hints(&[
            ("Tab/↑↓", "pindah"),
            ("Enter", "lanjut"),
            ("Ctrl+S", "simpan"),
            ("Esc", "batal"),
        ])));
    }
    f.render_widget(Paragraph::new(lines), inner);
    if let (Some(pos), true) = (cursor, show_cursor) {
        f.set_cursor_position(pos);
    }
}

impl App {
    fn draw_manager(&self, f: &mut Frame, m: &Manager, area: Rect) {
        let items = self.manager_items(m.kind);
        let h = (items.len() as u16 + 7).clamp(10, area.height.saturating_sub(2));
        let r = centered(area, 80, h);
        f.render_widget(Clear, r);
        let tab = |k: ManageKind, label: &'static str| {
            if m.kind == k {
                Span::styled(
                    format!(" {label} "),
                    Style::new().fg(Color::Black).bg(ACCENT).bold(),
                )
            } else {
                Span::styled(format!(" {label} "), DIM)
            }
        };
        let block = Block::bordered()
            .border_type(BorderType::Rounded)
            .border_style(Style::new().fg(ACCENT))
            .title(Line::from(vec![
                Span::raw(" "),
                tab(ManageKind::Groups, "Grup"),
                Span::raw(" "),
                tab(ManageKind::Identities, "Identitas"),
                Span::raw(" "),
                tab(ManageKind::Keys, "Keychain"),
                Span::raw(" "),
            ]))
            .padding(Padding::horizontal(1));
        let inner = block.inner(r);
        f.render_widget(block, r);
        let [list_area, foot] =
            Layout::vertical([Constraint::Min(1), Constraint::Length(2)]).areas(inner);

        if items.is_empty() {
            let what = match m.kind {
                ManageKind::Groups => "grup",
                ManageKind::Identities => "identitas",
                ManageKind::Keys => "key di keychain",
            };
            let add = if m.kind == ManageKind::Keys { "g" } else { "n" };
            let text = Text::from(vec![
                Line::raw(""),
                Line::raw(format!("Belum ada {what}.")),
                Line::from(vec![
                    Span::raw("Tekan "),
                    key(add),
                    Span::raw(" untuk menambah."),
                ]),
            ]);
            f.render_widget(Paragraph::new(text).centered(), list_area);
        } else {
            let title_w = items
                .iter()
                .map(|i| i.title.chars().count())
                .max()
                .unwrap_or(8)
                .min(24);
            let list_items: Vec<ListItem> = items
                .iter()
                .map(|i| {
                    let title: String = i.title.chars().take(title_w).collect();
                    ListItem::new(Line::from(vec![
                        Span::styled(format!("{title:<title_w$}  "), Style::new().bold()),
                        Span::styled(i.detail.clone(), DIM),
                    ]))
                })
                .collect();
            let list = List::new(list_items)
                .highlight_style(Style::new().bg(Color::DarkGray))
                .highlight_symbol("▌ ");
            let mut state =
                ListState::default().with_selected(Some(m.selected.min(items.len() - 1)));
            f.render_stateful_widget(list, list_area, &mut state);
        }

        let mut cursor = None;
        let foot_line = if let Some(p) = &m.passphrase {
            let label = format!("Passphrase \"{}\": ", p.name);
            let (text, cur) = p
                .input
                .view(foot.width.saturating_sub(label.len() as u16 + 2) as usize);
            cursor = Some((
                foot.x + label.chars().count() as u16 + cur as u16,
                foot.y + 1,
            ));
            let mut spans = vec![
                Span::styled(label, Style::new().fg(Color::Yellow).bold()),
                Span::raw(text),
            ];
            if let Some(e) = &p.error {
                spans.push(Span::styled(
                    format!("  ✖ {e}"),
                    Style::new().fg(Color::Red),
                ));
            }
            Line::from(spans)
        } else if let Some(id) = &m.confirm {
            let name = items
                .iter()
                .find(|i| &i.id == id)
                .map(|i| i.title.as_str())
                .unwrap_or(id);
            Line::from(vec![
                Span::styled(
                    format!("Hapus \"{name}\"? "),
                    Style::new().fg(Color::Yellow),
                ),
                key("y"),
                Span::raw(" ya  "),
                key("n"),
                Span::raw(" batal"),
            ])
        } else if let Some(e) = &m.error {
            Line::from(Span::styled(format!("✖ {e}"), Style::new().fg(Color::Red)))
        } else if m.kind == ManageKind::Keys {
            Line::from(hints(&[
                ("g", "buat key"),
                ("i", "impor file"),
                ("c", "salin public key"),
                ("e", "ganti nama"),
                ("d", "hapus"),
                ("Tab", "pindah tab"),
                ("Esc", "tutup"),
            ]))
        } else {
            Line::from(hints(&[
                ("n", "baru"),
                ("e/Enter", "edit"),
                ("d", "hapus"),
                ("Tab", "pindah tab"),
                ("Esc", "tutup"),
            ]))
        };
        // Tab Keychain: tampilkan public key key terpilih (aman dibagikan).
        let top_line = match (m.kind, items.get(m.selected)) {
            (ManageKind::Keys, Some(it)) => {
                let public = self
                    .keys
                    .keys
                    .get(&it.id)
                    .map(|k| k.public.clone())
                    .unwrap_or_default();
                let w = foot.width as usize;
                let shown: String = if public.chars().count() > w {
                    public
                        .chars()
                        .take(w.saturating_sub(1))
                        .chain(['…'])
                        .collect()
                } else {
                    public
                };
                Line::from(Span::styled(shown, Style::new().fg(Color::Green)))
            }
            _ => Line::raw(""),
        };
        f.render_widget(Paragraph::new(vec![top_line, foot_line]), foot);
        if let (Some(pos), None) = (cursor, &m.form) {
            f.set_cursor_position(pos);
        }

        if let Some(form) = &m.form {
            draw_form(f, form, area, self.prompts.is_empty());
        }
    }
}

impl App {
    fn draw_sftp(&self, f: &mut Frame, v: &SftpView, r: Rect, focused: bool) {
        let running: Vec<&Transfer> = v.transfers.iter().collect();
        let tr_h = running.len().min(4) as u16;
        let [panels, transfers, bottom] = Layout::vertical([
            Constraint::Min(3),
            Constraint::Length(tr_h),
            Constraint::Length(1),
        ])
        .areas(r);
        let [left, right] =
            Layout::horizontal([Constraint::Percentage(50), Constraint::Percentage(50)])
                .areas(panels);
        for (side, area) in [(LOCAL, left), (REMOTE, right)] {
            self.draw_sftp_panel(f, v, side, area, focused && v.active == side);
        }

        // Transfer: progress, kecepatan, file saat ini.
        for (i, t) in running.iter().rev().take(4).enumerate() {
            let row = Rect::new(transfers.x, transfers.y + i as u16, transfers.width, 1);
            let total = t.progress.total_bytes.load(Ordering::Relaxed);
            let done = t.progress.done_bytes.load(Ordering::Relaxed);
            let pct = (done * 100).checked_div(total).unwrap_or(0);
            let arrow = if t.upload { "↑" } else { "↓" };
            let mut spans = vec![Span::styled(
                format!(" {arrow} "),
                Style::new().fg(ACCENT).bold(),
            )];
            match &t.state {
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
                    spans.push(Span::styled(
                        "█".repeat(fill),
                        Style::new().fg(Color::Green),
                    ));
                    spans.push(Span::styled("░".repeat(w - fill), DIM));
                    spans.push(Span::raw(format!(" {pct:>3}%  {speed}/s  ")));
                    if !cur.is_empty() {
                        spans.push(Span::styled(format!("{cur} · "), DIM));
                    }
                }
                TransferState::Done => {
                    let files = t.progress.done_files.load(Ordering::Relaxed);
                    spans.push(Span::styled(
                        format!("✔ selesai · {files} file · {}  ", human_size(done)),
                        Style::new().fg(Color::Green),
                    ));
                }
                TransferState::Failed(e) => spans.push(Span::styled(
                    format!("✖ {e}  "),
                    Style::new().fg(Color::Red),
                )),
            }
            spans.push(Span::styled(t.label.clone(), DIM));
            f.render_widget(Paragraph::new(Line::from(spans)), row);
        }

        // Baris bawah: input aktif atau petunjuk.
        let mut cursor = None;
        let line = match &v.input {
            Some(SftpInput::Mkdir(i))
            | Some(SftpInput::Filter(i))
            | Some(SftpInput::Rename { input: i, .. })
            | Some(SftpInput::Chmod { input: i, .. }) => {
                let label = match &v.input {
                    Some(SftpInput::Mkdir(_)) => " Direktori baru: ",
                    Some(SftpInput::Filter(_)) => " Filter: ",
                    Some(SftpInput::Chmod { .. }) => " chmod (oktal): ",
                    _ => " Nama baru: ",
                };
                let (text, cur) =
                    i.view(bottom.width.saturating_sub(label.len() as u16 + 2) as usize);
                cursor = Some((
                    bottom.x + label.chars().count() as u16 + cur as u16,
                    bottom.y,
                ));
                Line::from(vec![
                    Span::styled(label, Style::new().fg(Color::Yellow).bold()),
                    Span::raw(text),
                ])
            }
            Some(SftpInput::ConfirmDelete(items)) => Line::from(vec![
                Span::styled(
                    format!(" Hapus {} item beserta isinya? ", items.len()),
                    Style::new().fg(Color::Red).bold(),
                ),
                key("y"),
                Span::raw(" ya  "),
                key("n"),
                Span::raw(" batal"),
            ]),
            Some(SftpInput::ConfirmOverwrite { clash, .. }) => Line::from(vec![
                Span::styled(
                    format!(" {clash} item sudah ada di tujuan. "),
                    Style::new().fg(Color::Yellow).bold(),
                ),
                key("t"),
                Span::raw(" timpa  "),
                key("l"),
                Span::raw(" lanjutkan (resume)  "),
                key("Esc"),
                Span::raw(" batal"),
            ]),
            Some(SftpInput::EditConflict(job)) => Line::from(vec![
                Span::styled(
                    format!(" {} di server berubah sejak dibuka. ", job.name()),
                    Style::new().fg(Color::Yellow).bold(),
                ),
                key("t"),
                Span::raw(" timpa  "),
                key("Esc"),
                Span::raw(" batal (simpan salinan lokal)"),
            ]),
            None => Line::from(hints(&[
                ("Tab", "pindah panel"),
                ("Enter/⌫", "buka/naik"),
                ("Space", "tandai"),
                ("c", "salin ⇄"),
                ("r", "ganti nama"),
                ("e", "edit"),
                ("m", "direktori baru"),
                ("D", "hapus"),
                ("p", "chmod"),
                ("/", "filter"),
                (".", "tersembunyi"),
                ("C", "batal transfer"),
            ])),
        };
        f.render_widget(Paragraph::new(line), bottom);
        if let (Some(pos), true) = (cursor, focused) {
            f.set_cursor_position(pos);
        }
    }

    fn draw_sftp_panel(&self, f: &mut Frame, v: &SftpView, side: usize, area: Rect, active: bool) {
        let p = &v.panels[side];
        let who = if side == LOCAL {
            "Lokal".to_string()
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
                format!("[{} ditandai] ", p.marked.len()),
                Style::new().fg(Color::Yellow),
            ));
        }
        if !p.filter.is_empty() {
            title.push(Span::styled(
                format!("[/{}] ", p.filter),
                Style::new().fg(Color::Magenta),
            ));
        }
        let block = Block::bordered()
            .border_type(BorderType::Rounded)
            .border_style(if active { Style::new().fg(ACCENT) } else { DIM })
            .title(Line::from(title));
        let inner = block.inner(area);
        f.render_widget(block, area);

        if p.loading && p.entries.is_empty() {
            f.render_widget(Paragraph::new(Span::styled(" memuat…", DIM)), inner);
            return;
        }
        let mut list_area = inner;
        if let Some(e) = &p.error {
            let [err, rest] =
                Layout::vertical([Constraint::Length(2), Constraint::Min(0)]).areas(inner);
            f.render_widget(
                Paragraph::new(Span::styled(format!(" ✖ {e}"), Style::new().fg(Color::Red)))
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
                    Span::styled("..", Style::new().fg(Color::Blue).bold()),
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
                        Style::new().fg(Color::Blue).bold()
                    } else if e.is_link {
                        Style::new().fg(Color::Cyan)
                    } else {
                        Style::new()
                    };
                    let nstyle = if marked {
                        nstyle.fg(Color::Yellow)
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
                            Style::new().fg(Color::Yellow).bold(),
                        ),
                        Span::styled(shown, nstyle),
                        Span::raw(" ".repeat(pad + 1)),
                        Span::styled(format!("{size:>9}"), DIM),
                    ];
                    if show_date {
                        spans.push(Span::styled(
                            format!(
                                "  {}",
                                e.mtime.map(format_time).unwrap_or_else(|| " ".repeat(16))
                            ),
                            DIM,
                        ));
                    }
                    ListItem::new(Line::from(spans))
                }
            })
            .collect();
        let hl = if active {
            Style::new().bg(Color::DarkGray).bold()
        } else {
            Style::new().bg(Color::Rgb(40, 40, 40))
        };
        let list = List::new(items).highlight_style(hl);
        let mut state = ListState::default()
            .with_selected((!rows.is_empty()).then_some(p.selected.min(rows.len() - 1)));
        f.render_stateful_widget(list, list_area, &mut state);
    }
}

impl App {
    fn draw_forwards(&self, f: &mut Frame, p: &FwdPanel, area: Rect) {
        let ids = self.forward_ids();
        let h = (ids.len() as u16 + 9).clamp(11, area.height.saturating_sub(2));
        let r = centered(area, 110, h);
        f.render_widget(Clear, r);
        let block = Block::bordered()
            .border_type(BorderType::Rounded)
            .border_style(Style::new().fg(ACCENT))
            .title(Span::styled(" Port Forwarding ", Style::new().bold()))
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
                format!("  {}STATUS", cols("NAMA", "J", "HOST", "BIND", "TARGET")),
                DIM,
            )),
            head,
        );

        if ids.is_empty() {
            let text = Text::from(vec![
                Line::raw(""),
                Line::raw("Belum ada port forwarding."),
                Line::from(vec![
                    Span::raw("Tekan "),
                    key("n"),
                    Span::raw(" untuk menambah."),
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
                        (None, None) => "SOCKS5".into(),
                    };
                    let (sym, color, status) = match self.fwd_rt.get(id) {
                        Some(FwdRuntime::Running(run, _)) => {
                            let s = &run.stats;
                            let active = s.active.load(Ordering::Relaxed);
                            let bytes = s.bytes_in.load(Ordering::Relaxed)
                                + s.bytes_out.load(Ordering::Relaxed);
                            (
                                "●",
                                Color::Green,
                                format!("{active} conn · {}", human_size(bytes)),
                            )
                        }
                        Some(FwdRuntime::Starting { retry: None }) => {
                            ("◐", Color::Yellow, "connect…".into())
                        }
                        Some(FwdRuntime::Starting { retry: Some(n) }) => {
                            ("↻", Color::Yellow, format!("sambung ulang… #{n}"))
                        }
                        Some(FwdRuntime::Reconnecting { retry_at, .. }) => {
                            let secs = retry_at
                                .saturating_duration_since(tokio::time::Instant::now())
                                .as_millis()
                                .div_ceil(1000);
                            ("↻", Color::Yellow, format!("ulang {secs}s"))
                        }
                        Some(FwdRuntime::Failed(_)) => ("✖", Color::Red, "gagal".into()),
                        None => ("○", Color::DarkGray, "berhenti".into()),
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
                        Span::styled(auto, DIM),
                    ]))
                })
                .collect();
            let list = List::new(items).highlight_style(Style::new().bg(Color::DarkGray));
            let mut state = ListState::default().with_selected(Some(p.selected.min(ids.len() - 1)));
            f.render_stateful_widget(list, list_area, &mut state);
        }

        // Detail rule terpilih: error terakhir / penjelasan arah.
        let detail_line = ids.get(p.selected).map(|id| {
            let fw = &self.forwards.forwards[id];
            match self.fwd_rt.get(id) {
                Some(FwdRuntime::Failed(e)) => {
                    Line::from(Span::styled(format!("✖ {e}"), Style::new().fg(Color::Red)))
                }
                Some(FwdRuntime::Reconnecting { attempt, error, .. }) => {
                    let next = attempt + 1;
                    Line::from(Span::styled(
                        format!("↻ sambung ulang otomatis (percobaan #{next} berikutnya) · {error} · Enter hentikan"),
                        Style::new().fg(Color::Yellow),
                    ))
                }
                Some(FwdRuntime::Running(run, _)) => {
                    let err = run.stats.last_error.lock().ok().and_then(|e| e.clone());
                    match err {
                        Some(e) => Line::from(Span::styled(
                            format!("⚠ koneksi terakhir: {e}"),
                            Style::new().fg(Color::Yellow),
                        )),
                        None => Line::from(Span::styled(describe_forward(fw, run.bound_port), DIM)),
                    }
                }
                _ => Line::from(Span::styled(describe_forward(fw, 0), DIM)),
            }
        });
        if let Some(l) = detail_line {
            f.render_widget(Paragraph::new(l).wrap(Wrap { trim: true }), detail);
        }

        let foot_line = if let Some(id) = &p.confirm {
            let name = self
                .forwards
                .forwards
                .get(id)
                .map(|f| f.name.clone())
                .unwrap_or_default();
            Line::from(vec![
                Span::styled(
                    format!("Hapus forward \"{name}\"? "),
                    Style::new().fg(Color::Yellow),
                ),
                key("y"),
                Span::raw(" ya  "),
                key("n"),
                Span::raw(" batal"),
            ])
        } else {
            Line::from(hints(&[
                ("Enter", "start/stop"),
                ("n", "baru"),
                ("e", "edit"),
                ("d", "hapus"),
                ("a", "auto-start"),
                ("Esc", "tutup"),
            ]))
        };
        f.render_widget(Paragraph::new(foot_line), foot);

        if let Some(form) = &p.form {
            draw_form(f, form, area, self.prompts.is_empty());
        }
    }
}

/// Penjelasan arah forward dalam bahasa manusia.
fn describe_forward(fw: &shelm_core::Forward, port: u16) -> String {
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
        ForwardKind::Local => format!("{bind} di komputer ini → {target} lewat server."),
        ForwardKind::Remote => {
            format!("{bind} di server → {target} di komputer ini.")
        }
        ForwardKind::Dynamic => format!("Proxy SOCKS5 di {bind}; trafik keluar lewat server."),
    }
}

impl App {
    fn draw_snippets(&self, f: &mut Frame, p: &SnipPanel, area: Rect) {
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

    fn host_names_display(&self, keys: &[String]) -> String {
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

    fn draw_host_picker(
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

    fn draw_snippet_run(&self, f: &mut Frame, run: &SnippetRun, r: Rect) {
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

impl App {
    fn draw_import(&self, f: &mut Frame, d: &crate::import_ui::ImportDialog, area: Rect) {
        let h = (d.hosts.len() as u16 + 8).clamp(12, area.height.saturating_sub(2));
        let r = centered(area, 110, h);
        f.render_widget(Clear, r);
        let block = Block::bordered()
            .border_type(BorderType::Rounded)
            .border_style(Style::new().fg(ACCENT))
            .title(Span::styled(
                " Impor dari ~/.ssh/config ",
                Style::new().bold(),
            ))
            .padding(Padding::horizontal(1));
        let inner = block.inner(r);
        f.render_widget(block, r);
        let [head, list_area, foot] = Layout::vertical([
            Constraint::Length(2),
            Constraint::Min(1),
            Constraint::Length(2),
        ])
        .areas(inner);
        let mut info = vec![Span::raw(format!(
            "{} host server, {} dicentang",
            d.hosts.len(),
            d.checked.len()
        ))];
        if d.hidden_git > 0 {
            info.push(Span::styled(
                format!(" · {} remote Git disembunyikan", d.hidden_git),
                DIM,
            ));
        }
        f.render_widget(
            Paragraph::new(vec![
                Line::from(info),
                Line::from(Span::styled(
                    "Host disalin ke hosts.toml; ~/.ssh/config tidak dipakai lagi.",
                    DIM,
                )),
            ]),
            head,
        );
        let items: Vec<ListItem> = d
            .hosts
            .iter()
            .enumerate()
            .map(|(i, h)| {
                let on = d.checked.contains(&i);
                let user = h.host.user.as_deref().unwrap_or("—");
                let port = h.host.port.map(|p| format!(":{p}")).unwrap_or_default();
                let mut spans = vec![
                    Span::styled(
                        if on { "[x] " } else { "[ ] " },
                        Style::new().fg(if on { Color::Green } else { Color::DarkGray }),
                    ),
                    Span::raw(format!("{:<22.22} ", h.alias)),
                    Span::styled(format!("{user}@{}{port}  ", h.host.address), DIM),
                ];
                if let Some(k) = &h.host.key {
                    spans.push(Span::styled(
                        format!("key {}  ", tilde(&expand_key(k))),
                        DIM,
                    ));
                }
                if let Some(j) = &h.proxy_jump {
                    spans.push(Span::styled(
                        format!("via {j}  "),
                        Style::new().fg(Color::Magenta),
                    ));
                }
                if d.exists[i] {
                    spans.push(Span::styled("sudah ada", Style::new().fg(Color::Yellow)));
                }
                ListItem::new(Line::from(spans))
            })
            .collect();
        let list = List::new(items).highlight_style(Style::new().bg(Color::DarkGray));
        let mut state = ListState::default()
            .with_selected(Some(d.selected.min(d.hosts.len().saturating_sub(1))));
        f.render_stateful_widget(list, list_area, &mut state);
        let keys_state = if d.import_keys {
            Span::styled(
                "[x] impor key file ke keychain",
                Style::new().fg(Color::Green),
            )
        } else if self.vault.is_unlocked() {
            Span::styled("[ ] impor key file ke keychain", DIM)
        } else {
            Span::styled("[ ] impor key (vault terkunci: tekan L)", DIM)
        };
        let mut l2 = hints(&[
            ("Space", "centang"),
            ("a", "semua"),
            ("K", "impor key"),
            ("Enter", "impor"),
            ("Esc", "batal"),
        ]);
        l2.push(Span::raw("   "));
        l2.push(keys_state);
        f.render_widget(Paragraph::new(vec![Line::raw(""), Line::from(l2)]), foot);
    }
}

fn expand_key(k: &str) -> String {
    shelm_core::expand_tilde(k).display().to_string()
}

// ---------------------------------------------------------------------------
// Wizard host baru

/// Penjelasan tiap langkah wizard.
const WIZARD_HELP: [&str; 5] = [
    "Isi IP atau domain server. Port biasanya 22, Nama boleh kosong.",
    "User adalah akun di server; kosongkan untuk ikut grup. Pilih cara login di bawah.",
    "Grup merapikan daftar; setting grup berlaku untuk host di dalamnya. Tag membantu pencarian, pisahkan dengan koma.",
    "Jump host untuk server yang hanya bisa dijangkau lewat server lain. Perintah startup jalan otomatis setelah login.",
    "Periksa sebelum disimpan. Tekan 1–4 untuk kembali ke langkah tertentu.",
];

impl App {
    pub(crate) fn draw_wizard(&self, f: &mut Frame, area: Rect) {
        use crate::wizard::{AUTHS, Auth, Choices, Field, STEPS};
        let Some(w) = &self.wizard else { return };
        let c: Choices = self.wizard_choices();
        let total_w = 90.min(area.width);
        let inner_w = total_w.saturating_sub(4) as usize;

        // Progres langkah.
        let mut spans = Vec::new();
        for (i, name) in STEPS.iter().enumerate() {
            if i > 0 {
                spans.push(Span::styled(" ─ ", DIM));
            }
            let (mark, style) = if i < w.step {
                ("✔", Style::new().fg(Color::Green))
            } else if i == w.step {
                ("●", Style::new().fg(ACCENT).bold())
            } else {
                ("○", DIM)
            };
            spans.push(Span::styled(format!("{mark} {}. {name}", i + 1), style));
        }
        let progress_line = Line::from(spans);
        let help_lines: Vec<Line> = wrap_text(WIZARD_HELP[w.step], inner_w, 0)
            .into_iter()
            .map(|l| Line::from(Span::styled(l, Style::new().fg(Color::Gray))))
            .collect();
        let body_w = inner_w;
        let focused = w.focused(&c);
        let mut lines: Vec<Line> = Vec::new();
        // Kursor relatif terhadap body: (baris, kolom).
        let mut cursor: Option<(u16, u16)> = None;
        let value_w = body_w.saturating_sub(15);

        // Field teks: "  Label  │ isi".
        let mut text_field =
            |lines: &mut Vec<Line>, field: Field, label: &str, input: &LineInput, hint: &str| {
                let on = focused == Some(field);
                let (text, cur) = input.view(value_w);
                let lstyle = if on {
                    Style::new().fg(ACCENT).bold()
                } else {
                    Style::new()
                };
                let value = if text.is_empty() {
                    Span::styled(hint.to_string(), DIM.add_modifier(Modifier::ITALIC))
                } else {
                    Span::raw(text)
                };
                lines.push(Line::from(vec![
                    Span::styled(if on { "› " } else { "  " }, Style::new().fg(ACCENT)),
                    Span::styled(format!("{label:<10}"), lstyle),
                    Span::styled("│ ", DIM),
                    value,
                ]));
                if on {
                    cursor = Some((lines.len() as u16 - 1, 14 + cur as u16));
                }
            };
        // Daftar pilihan (radio), tampil sebagian di sekitar pilihan.
        let radio = |lines: &mut Vec<Line>,
                     field: Field,
                     label: &str,
                     items: &[String],
                     sel: usize,
                     max: usize| {
            let on = focused == Some(field);
            let lstyle = if on {
                Style::new().fg(ACCENT).bold()
            } else {
                Style::new()
            };
            lines.push(Line::from(vec![
                Span::styled(if on { "› " } else { "  " }, Style::new().fg(ACCENT)),
                Span::styled(label.to_string(), lstyle),
                Span::styled(if on { "  (↑↓ pilih)" } else { "" }, DIM),
            ]));
            let start = sel
                .saturating_sub(max.saturating_sub(1))
                .min(items.len().saturating_sub(max));
            for (i, it) in items.iter().enumerate().skip(start).take(max) {
                let picked = i == sel;
                let style = match (picked, on) {
                    (true, true) => Style::new().fg(Color::Black).bg(ACCENT),
                    (true, false) => Style::new().fg(ACCENT),
                    _ => Style::new(),
                };
                lines.push(Line::from(vec![
                    Span::raw("    "),
                    Span::styled(if picked { "(•) " } else { "( ) " }, style),
                    Span::styled(it.clone(), style),
                ]));
            }
            if items.len() > max {
                lines.push(Line::from(Span::styled(
                    format!("    … {} pilihan", items.len()),
                    DIM,
                )));
            }
        };

        match w.step {
            0 => {
                text_field(
                    &mut lines,
                    Field::Name,
                    "Nama",
                    &w.name,
                    "kosong = pakai alamat",
                );
                text_field(
                    &mut lines,
                    Field::Address,
                    "Alamat",
                    &w.address,
                    "IP atau domain, mis. 203.0.113.10",
                );
                text_field(&mut lines, Field::Port, "Port", &w.port, "22");
            }
            1 => {
                let user_hint = if w.auth() == Auth::Identity {
                    "kosong = ikut identitas"
                } else {
                    "mis. root (kosong = ikut grup)"
                };
                text_field(&mut lines, Field::User, "User", &w.user, user_hint);
                lines.push(Line::raw(""));
                let methods: Vec<String> = AUTHS.iter().map(|(_, n)| n.to_string()).collect();
                radio(
                    &mut lines,
                    Field::Method,
                    "Cara login",
                    &methods,
                    w.method,
                    AUTHS.len(),
                );
                for (i, l) in wrap_text(w.auth().explain(), body_w.saturating_sub(6), 0)
                    .into_iter()
                    .enumerate()
                {
                    let lead = if i == 0 { "    ℹ " } else { "      " };
                    lines.push(Line::from(Span::styled(
                        format!("{lead}{l}"),
                        Style::new().fg(Color::Yellow),
                    )));
                }
                lines.push(Line::raw(""));
                match w.auth() {
                    Auth::Keychain if c.keys.is_empty() => lines.push(Line::from(Span::styled(
                        "    Keychain kosong. Pilih \"Buat key baru\" atau impor lewat m.",
                        Style::new().fg(Color::Red),
                    ))),
                    Auth::Keychain => {
                        let items: Vec<String> = c.keys.iter().map(|(_, n)| n.clone()).collect();
                        radio(
                            &mut lines,
                            Field::KeyPick,
                            "Key",
                            &items,
                            w.key_index(&c),
                            4,
                        );
                    }
                    Auth::NewKey => match &w.generated {
                        Some(id) => {
                            let k = self.keys.keys.get(id);
                            lines.push(Line::from(Span::styled(
                                format!(
                                    "    ✔ Key \"{}\" disimpan di keychain.",
                                    k.map(|k| k.name.as_str()).unwrap_or(id)
                                ),
                                Style::new().fg(Color::Green),
                            )));
                            if let Some(k) = k {
                                let p: String = k.public.chars().take(value_w + 8).collect();
                                lines.push(Line::from(Span::styled(format!("    {p}"), DIM)));
                            }
                        }
                        None => text_field(
                            &mut lines,
                            Field::NewKeyName,
                            "Nama key",
                            &w.new_key_name,
                            "mis. VPS Pribadi (Enter = buat key)",
                        ),
                    },
                    Auth::KeyFile => text_field(
                        &mut lines,
                        Field::KeyPath,
                        "File key",
                        &w.key_path,
                        "~/.ssh/id_ed25519",
                    ),
                    Auth::Identity if c.identities.is_empty() => {
                        lines.push(Line::from(Span::styled(
                            "    Belum ada identitas. Buat lewat menu i atau pilih cara lain.",
                            Style::new().fg(Color::Red),
                        )))
                    }
                    Auth::Identity => {
                        let items: Vec<String> = c
                            .identities
                            .iter()
                            .map(|(id, n)| {
                                let u = self
                                    .ids
                                    .get(id)
                                    .and_then(|i| i.user.clone())
                                    .unwrap_or_else(|| "—".into());
                                format!("{n}  (user {u})")
                            })
                            .collect();
                        radio(
                            &mut lines,
                            Field::IdentityPick,
                            "Identitas",
                            &items,
                            w.identity_index(&c),
                            4,
                        );
                    }
                    Auth::Password => {}
                }
            }
            2 => {
                let mut items = vec!["Tanpa grup".to_string()];
                items.extend(c.groups.iter().map(|(_, n)| n.clone()));
                items.push("+ Grup baru…".to_string());
                radio(&mut lines, Field::Group, "Grup", &items, w.group_sel, 6);
                if w.group_sel == c.groups.len() + 1 {
                    text_field(
                        &mut lines,
                        Field::NewGroup,
                        "Nama grup",
                        &w.new_group,
                        "mis. Production",
                    );
                }
                lines.push(Line::raw(""));
                text_field(
                    &mut lines,
                    Field::Tags,
                    "Tag",
                    &w.tags,
                    "mis. web, laravel (opsional)",
                );
            }
            3 => {
                let mut items = vec!["Langsung (tanpa jump host)".to_string()];
                items.extend(c.hosts.iter().map(|(_, n)| n.clone()));
                radio(&mut lines, Field::Jump, "Jump host", &items, w.jump_sel, 6);
                lines.push(Line::raw(""));
                text_field(
                    &mut lines,
                    Field::Startup,
                    "Startup",
                    &w.startup,
                    "perintah setelah login (opsional)",
                );
            }
            _ => {
                let row = |k: &str, v: String| {
                    Line::from(vec![Span::styled(format!("  {k:<11}"), DIM), Span::raw(v)])
                };
                let addr = w.address.text().trim().to_string();
                let name = Some(w.name.text().trim())
                    .filter(|s| !s.is_empty())
                    .unwrap_or(&addr)
                    .to_string();
                let login = match w.auth() {
                    Auth::Password => "password / ikut grup".to_string(),
                    Auth::Keychain => format!(
                        "key keychain \"{}\"",
                        w.selected_key(&c).map(|k| k.1.as_str()).unwrap_or("?")
                    ),
                    Auth::NewKey => format!(
                        "key baru \"{}\"",
                        w.generated
                            .as_ref()
                            .and_then(|id| self.keys.keys.get(id))
                            .map(|k| k.name.as_str())
                            .unwrap_or("?")
                    ),
                    Auth::KeyFile => format!("file {}", w.key_path.text().trim()),
                    Auth::Identity => format!(
                        "identitas \"{}\"",
                        c.identities
                            .get(w.identity_index(&c))
                            .map(|k| k.1.as_str())
                            .unwrap_or("?")
                    ),
                };
                let user = match (w.user.text().trim(), w.auth()) {
                    ("", Auth::Identity) => "dari identitas".to_string(),
                    ("", _) => "ikut grup / default".to_string(),
                    (u, _) => u.to_string(),
                };
                let group = match w.group_sel {
                    0 => "—".to_string(),
                    n if n <= c.groups.len() => c.groups[n - 1].1.clone(),
                    _ => format!("{} (baru)", w.new_group.text().trim()),
                };
                let jump = if w.jump_sel == 0 {
                    "langsung".to_string()
                } else {
                    c.hosts[w.jump_sel - 1].1.clone()
                };
                let opt = |s: &str| {
                    if s.trim().is_empty() {
                        "—".to_string()
                    } else {
                        s.trim().to_string()
                    }
                };
                lines.push(row("Nama", name));
                lines.push(row("Alamat", format!("{addr}:{}", w.port.text().trim())));
                lines.push(row("User", user));
                lines.push(row("Login", login));
                lines.push(row("Grup", group));
                lines.push(row("Tag", opt(w.tags.text())));
                lines.push(row("Jump host", jump));
                lines.push(row("Startup", opt(w.startup.text())));
                if w.auth() == Auth::NewKey {
                    lines.push(Line::raw(""));
                    let note = "Pasang public key di server: tekan p untuk salin, lalu tempel ke ~/.ssh/authorized_keys.";
                    for (i, l) in wrap_text(note, body_w.saturating_sub(4), 0)
                        .into_iter()
                        .enumerate()
                    {
                        let lead = if i == 0 { "  ⚠ " } else { "    " };
                        lines.push(Line::from(Span::styled(
                            format!("{lead}{l}"),
                            Style::new().fg(Color::Yellow),
                        )));
                    }
                }
            }
        }
        // Tinggi dialog mengikuti isi.
        let body_h = lines.len().max(4) as u16;
        let want_h = 2 + 2 + help_lines.len() as u16 + 1 + body_h + 2;
        let r = centered(area, total_w, want_h.min(area.height.saturating_sub(2)));
        f.render_widget(Clear, r);
        let block = Block::bordered()
            .border_type(BorderType::Rounded)
            .border_style(Style::new().fg(ACCENT))
            .title(Span::styled(" Host baru ", Style::new().bold()))
            .padding(Padding::horizontal(1));
        let inner = block.inner(r);
        f.render_widget(block, r);
        let [progress, help, body, foot] = Layout::vertical([
            Constraint::Length(2),
            Constraint::Length(help_lines.len() as u16 + 1),
            Constraint::Min(1),
            Constraint::Length(2),
        ])
        .areas(inner);
        f.render_widget(Paragraph::new(progress_line), progress);
        f.render_widget(Paragraph::new(help_lines), help);
        f.render_widget(Paragraph::new(lines), body);

        let foot_line = if let Some(e) = &w.error {
            Line::from(Span::styled(format!("✖ {e}"), Style::new().fg(Color::Red)))
        } else if w.step == STEPS.len() - 1 {
            let mut h = vec![("Enter", "simpan"), ("c", "simpan & connect")];
            if w.auth() == Auth::NewKey {
                h.push(("p", "salin public key"));
            }
            h.extend([("1-4", "ubah langkah"), ("Esc", "kembali")]);
            Line::from(hints(&h))
        } else {
            let back = if w.step == 0 { "batal" } else { "kembali" };
            Line::from(hints(&[
                ("Enter", "lanjut"),
                ("Esc", back),
                ("Tab", "pindah"),
                ("↑↓", "pilih"),
                ("Ctrl+S", "simpan"),
            ]))
        };
        f.render_widget(Paragraph::new(vec![Line::raw(""), foot_line]), foot);
        if let (Some((row, col)), true) = (cursor, self.modal.is_none() && self.prompts.is_empty())
            && row < body.height
        {
            f.set_cursor_position((body.x + col, body.y + row));
        }
    }
}

/// Bungkus teks per kata ke lebar `width`.
fn wrap_text(text: &str, width: usize, _indent: usize) -> Vec<String> {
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
