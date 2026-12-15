//! Wizard host baru.

use super::{ACCENT, DIM, centered, hints, wrap_text};

use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Clear, Padding, Paragraph};

use crate::app::App;
use crate::textinput::LineInput;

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

pub(super) fn expand_key(k: &str) -> String {
    shelm_core::expand_tilde(k).display().to_string()
}

/// Penjelasan tiap langkah wizard.
pub(super) const WIZARD_HELP: [&str; 5] = [
    "Isi IP atau domain server. Port biasanya 22, Nama boleh kosong.",
    "User adalah akun di server; kosongkan untuk ikut grup. Pilih cara login di bawah.",
    "Grup merapikan daftar; setting grup berlaku untuk host di dalamnya. Tag membantu pencarian, pisahkan dengan koma.",
    "Jump host untuk server yang hanya bisa dijangkau lewat server lain. Perintah startup jalan otomatis setelah login.",
    "Periksa sebelum disimpan. Tekan 1–4 untuk kembali ke langkah tertentu.",
];
