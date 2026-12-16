//! Tampilan: tab bar, daftar host + detail, terminal, modal, status bar.

mod dialogs;
mod forwards;
mod hosts;
mod import;
mod manager;
mod pane;
mod sftp;
mod snippets;
pub(crate) mod theme;
mod wizard;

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
                    ("⏎", "connect"),
                    ("s", "sftp"),
                    ("f", "forward"),
                    ("/", "cari"),
                    ("[ ]", "filter"),
                    ("o", "urut"),
                    ("n", "baru"),
                    ("e", "edit"),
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

    fn draw_modal(&self, f: &mut Frame, m: &Modal, area: Rect) {
        match m {
            Modal::Form(form) => draw_form(f, form, area, self.prompts.is_empty()),
            Modal::Manager(m) => self.draw_manager(f, m, area),
            Modal::Confirm { message, action } => {
                let r = centered(area, (message.chars().count() as u16 + 8).max(36), 5);
                f.render_widget(Clear, r);
                let mut keys = vec![key("y"), Span::raw(" ya    ")];
                if matches!(action, crate::app::ConfirmAction::Quit) && self.open_pane_count() > 0 {
                    keys.extend([key("b"), Span::raw(" keluar & buang sesi    ")]);
                }
                keys.extend([key("n"), Span::raw(" batal")]);
                let text = Text::from(vec![
                    Line::raw(message.clone()),
                    Line::raw(""),
                    Line::from(keys),
                ]);
                let block = Block::bordered()
                    .border_type(BorderType::Rounded)
                    .border_style(Style::new().fg(Color::Yellow))
                    .title(" Konfirmasi ");
                f.render_widget(Paragraph::new(text).centered().block(block), r);
            }
            Modal::Vault(m) => draw_vault_modal(f, m, area),
            Modal::VaultPassword(m) => dialogs::draw_password_modal(f, m, area),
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
                    ("P", "ganti master password"),
                    ("h j k l / panah", "pindah kartu (g G awal/akhir)"),
                    ("[ ]", "filter grup / tag"),
                    ("o", "urut nama / terakhir dipakai"),
                    ("klik 2×", "connect host"),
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
                    .title(" Bantuan ")
                    .title_bottom(Line::from(" tekan tombol apa saja ").centered());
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
