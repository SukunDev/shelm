//! Tampilan: tab bar, daftar host + detail, terminal, modal, status bar.

use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span, Text};
use ratatui::widgets::{
    Block, BorderType, Clear, List, ListItem, ListState, Padding, Paragraph, Wrap,
};
use shelm_ssh::Prompt;

use crate::app::{ActivePrompt, App, Modal, View};
use crate::form::{Form, FormMode};
use crate::hostlist::{Row, SSH_CONFIG_GROUP, Source};
use crate::manage::{ManageKind, Manager};
use crate::tabs::{Pane, PaneState, TabStatus};
use crate::textinput::LineInput;
use crate::vault_ui::{PromptStage, VaultModal};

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
            spans.push(Span::styled(format!(" {}:{} ", i + 1, t.name()), base));
            spans.push(Span::styled(sym, base.fg(color)));
            spans.push(Span::styled(
                if t.activity { "* " } else { " " },
                base.fg(Color::Yellow),
            ));
        }
        if self.vault.exists() {
            let (text, color) = if self.vault.is_unlocked() {
                (" vault: terbuka ", Color::Green)
            } else {
                (" vault: terkunci ", Color::DarkGray)
            };
            let used: usize = spans.iter().map(|s| s.width()).sum();
            let pad = (area.width as usize).saturating_sub(used + text.len());
            spans.push(Span::raw(" ".repeat(pad)));
            spans.push(Span::styled(text, Style::new().fg(color)));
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
                ("n/p", "tab berikut/sebelum"),
                ("x", "tutup tab"),
                ("[ ]", "scroll"),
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
                                    format!("[scroll +{off}] "),
                                    Style::new().fg(Color::Yellow),
                                ));
                            }
                        }
                    }
                    if t.panes.len() > 1 {
                        s.push(Span::styled(format!("[{} pane] ", t.panes.len()), DIM));
                    }
                    s.extend(hints(&[
                        ("^a w", "hosts"),
                        ("^a | -", "split"),
                        ("^a x", "tutup"),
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
                format!(" Hosts ({}) ", self.list.visible_len()),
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
                        Span::raw(" untuk menambah host baru."),
                    ]),
                ])
            } else {
                Text::from(vec![
                    Line::raw(""),
                    Line::raw(format!(
                        "Tidak ada yang cocok dengan \"{}\"",
                        self.list.query()
                    )),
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
                        let mut spans = vec![
                            Span::styled(
                                format!("▾ {label} "),
                                Style::new().fg(Color::Yellow).bold(),
                            ),
                            Span::styled(count.to_string(), DIM),
                        ];
                        if label == SSH_CONFIG_GROUP && self.list.hidden_git > 0 {
                            spans.push(Span::styled(
                                format!("  ({} remote git disembunyikan)", self.list.hidden_git),
                                DIM.add_modifier(Modifier::ITALIC),
                            ));
                        }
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
                PaneState::Live { .. } => return ("●", Color::Green),
                PaneState::Connecting => best = ("◐", Color::Yellow),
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
                Span::raw(
                    t.identity_file
                        .as_ref()
                        .map(|p| tilde(&p.display().to_string()))
                        .unwrap_or_else(|| "— (ssh-agent / password)".into()),
                ),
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
            let mut via: Vec<Span> = vec![label("Lewat")];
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
        let src = match &e.source {
            Source::Shelm(id) => format!("hosts.toml  [{id}]"),
            Source::SshConfig(alias) => format!("~/.ssh/config  [{alias}]  hanya-baca · e = impor"),
        };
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
            .filter(|p| p.source == e.source && matches!(p.state, PaneState::Live { .. }))
            .count();
        if open > 0 {
            lines.push(Line::from(vec![
                label("Sesi"),
                Span::styled(format!("{open} terhubung"), Style::new().fg(Color::Green)),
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
                if in_copy {
                    self.draw_copy_overlay(f, session.backend.display_offset() as i32, r);
                } else if let Some(pos) = cursor.pos
                    && show_cursor
                {
                    f.set_cursor_position(pos);
                }
            }
            PaneState::Connecting => {
                let t = &pane.target;
                let text = Text::from(vec![
                    Line::from(Span::styled(
                        format!("◐ Menghubungkan ke {}@{}:{} …", t.user, t.host, t.port),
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

    /// Sorot seleksi dan kursor copy mode di atas pane.
    fn draw_copy_overlay(&self, f: &mut Frame, offset: i32, r: Rect) {
        let Some(copy) = &self.copy else { return };
        let buf = f.buffer_mut();
        let to_screen = |(line, col): (i32, u16)| -> Option<(u16, u16)> {
            let row = line + offset;
            (row >= 0 && (row as u16) < r.height && col < r.width)
                .then(|| (r.x + col, r.y + row as u16))
        };
        if let Some((a, b)) = self.copy_selection() {
            for line in a.0..=b.0 {
                let c0 = if line == a.0 { a.1 } else { 0 };
                let c1 = if line == b.0 {
                    b.1
                } else {
                    r.width.saturating_sub(1)
                };
                for col in c0..=c1 {
                    if let Some(pos) = to_screen((line, col))
                        && let Some(cell) = buf.cell_mut(pos)
                    {
                        cell.set_style(Style::new().fg(Color::Black).bg(Color::Cyan));
                    }
                }
            }
        }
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
            Modal::Help => {
                let rows: &[(&str, &str)] = &[
                    ("Daftar host", ""),
                    ("Enter / v", "connect di tab baru / di split tab terakhir"),
                    ("/", "cari (nama, alamat, user, grup, tag)"),
                    ("n / e / d", "host baru / edit / hapus"),
                    ("e (ssh config)", "impor ke hosts.toml"),
                    ("i / m", "kelola identitas / grup"),
                    ("L", "kunci / buka vault"),
                    ("j k ↑ ↓ g G", "navigasi"),
                    ("1-9 / Tab", "buka tab sesi"),
                    ("", ""),
                    ("Di dalam sesi (prefix Ctrl+a)", ""),
                    ("^a w / ^a 0", "kembali ke daftar host"),
                    ("^a 1-9, ^a n/p", "pindah tab"),
                    ("^a | / ^a -", "split kiri-kanan / atas-bawah"),
                    ("^a h j k l", "pindah pane (atau panah)"),
                    ("^a z", "zoom pane"),
                    ("^a b", "broadcast ketikan ke semua pane"),
                    ("^a [", "copy mode (v pilih, y salin)"),
                    ("^a x / ^a &", "tutup pane / tutup tab"),
                    ("^a PgUp / PgDn", "scroll history"),
                    ("^a ^a", "kirim Ctrl+a ke remote"),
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
                    Span::raw(" sekali ini   "),
                    key("n"),
                    Span::raw(" tolak"),
                ]),
            ],
        ),
        prompt if p.stage == PromptStage::Unlock => {
            let what = match prompt {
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
                l.push(Line::from(Span::styled(
                    "Password ditolak server, coba lagi.",
                    red,
                )));
            }
            (" Password ", l)
        }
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
        lines.push(Line::raw("Login berhasil. Simpan password ke vault?"));
        lines.push(Line::raw(""));
    }
    let title = if m.create {
        lines.push(Line::raw("Buat master password untuk vault shelm."));
        lines.push(Line::from(Span::styled(
            "Tidak bisa dipulihkan bila lupa. Simpan baik-baik.",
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
    if let FormMode::Import(alias) = &form.mode {
        lines.push(Line::from(Span::styled(
            format!(" Salinan \"{alias}\" akan disimpan ke hosts.toml"),
            DIM,
        )));
    } else {
        lines.push(Line::raw(""));
    }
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
            };
            let text = Text::from(vec![
                Line::raw(""),
                Line::raw(format!("Belum ada {what}.")),
                Line::from(vec![
                    Span::raw("Tekan "),
                    key("n"),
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

        let foot_line = if let Some(id) = &m.confirm {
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
        } else {
            Line::from(hints(&[
                ("n", "baru"),
                ("e/Enter", "edit"),
                ("d", "hapus"),
                ("Tab", "grup/identitas"),
                ("Esc", "tutup"),
            ]))
        };
        f.render_widget(Paragraph::new(vec![Line::raw(""), foot_line]), foot);

        if let Some(form) = &m.form {
            draw_form(f, form, area, self.prompts.is_empty());
        }
    }
}
