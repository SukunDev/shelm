//! Wizard host baru.

use super::theme;
use super::{accent, centered, dim, hints, wrap_text};

use std::cell::RefCell;

use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Clear, Padding, Paragraph};

use crate::app::App;
use crate::hits::{Hit, HitLine, line_at};
use crate::textinput::LineInput;

/// Lebar kolom label field teks wizard; label harus muat di sini.
const WIZ_LABEL_W: usize = 15;

impl App {
    pub(crate) fn draw_wizard(&self, f: &mut Frame, area: Rect) {
        use crate::wizard::{AUTHS, Auth, COLOR_CHOICES, Choices, Field, LOG_CHOICES, STEPS};
        let Some(w) = &self.wizard else { return };
        let c: Choices = self.wizard_choices();
        let total_w = 90.min(area.width);
        let inner_w = total_w.saturating_sub(4) as usize;

        // Progres langkah.
        let mut spans = Vec::new();
        for (i, name) in STEPS.iter().enumerate() {
            if i > 0 {
                spans.push(Span::styled(" ─ ", dim()));
            }
            let (mark, style) = if i < w.step {
                ("✔", Style::new().fg(theme::ok()))
            } else if i == w.step {
                ("●", Style::new().fg(accent()).bold())
            } else {
                ("○", dim())
            };
            spans.push(Span::styled(format!("{mark} {}. {name}", i + 1), style));
        }
        let progress_line = Line::from(spans);
        let help_lines: Vec<Line> = wrap_text(WIZARD_HELP[w.step], inner_w, 0)
            .into_iter()
            .map(|l| Line::from(Span::styled(l, Style::new().fg(theme::subtle()))))
            .collect();
        let body_w = inner_w;
        let focused = w.focused(&c);
        let mut lines: Vec<Line> = Vec::new();
        // Kursor relatif terhadap body: (baris, kolom).
        let mut cursor: Option<(u16, u16)> = None;
        // "› " + label (WIZ_LABEL_W) + "│ " sebelum isi field.
        let value_w = body_w.saturating_sub(WIZ_LABEL_W + 5);
        // Area klik relatif terhadap body: (baris, target).
        let targets: RefCell<Vec<(usize, Hit)>> = RefCell::default();

        // Field teks: "  Label  │ isi".
        let mut text_field =
            |lines: &mut Vec<Line>, field: Field, label: &str, input: &LineInput, hint: &str| {
                let on = focused == Some(field);
                targets
                    .borrow_mut()
                    .push((lines.len(), Hit::WizField(field)));
                let (text, cur) = input.view(value_w);
                let lstyle = if on {
                    Style::new().fg(accent()).bold()
                } else {
                    Style::new()
                };
                let value = if text.is_empty() {
                    Span::styled(hint.to_string(), dim().add_modifier(Modifier::ITALIC))
                } else {
                    Span::raw(text)
                };
                lines.push(Line::from(vec![
                    Span::styled(if on { "› " } else { "  " }, Style::new().fg(accent())),
                    Span::styled(format!("{label:<WIZ_LABEL_W$}"), lstyle),
                    Span::styled("│ ", dim()),
                    value,
                ]));
                if on {
                    cursor = Some((lines.len() as u16 - 1, WIZ_LABEL_W as u16 + 4 + cur as u16));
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
            targets
                .borrow_mut()
                .push((lines.len(), Hit::WizField(field)));
            let lstyle = if on {
                Style::new().fg(accent()).bold()
            } else {
                Style::new()
            };
            lines.push(Line::from(vec![
                Span::styled(if on { "› " } else { "  " }, Style::new().fg(accent())),
                Span::styled(label.to_string(), lstyle),
                Span::styled(if on { "  (↑↓ to select)" } else { "" }, dim()),
            ]));
            let start = sel
                .saturating_sub(max.saturating_sub(1))
                .min(items.len().saturating_sub(max));
            for (i, it) in items.iter().enumerate().skip(start).take(max) {
                let picked = i == sel;
                targets
                    .borrow_mut()
                    .push((lines.len(), Hit::WizPick(field, i)));
                let style = match (picked, on) {
                    (true, true) => Style::new().fg(theme::on_accent()).bg(accent()),
                    (true, false) => Style::new().fg(accent()),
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
                    format!("    … {} options", items.len()),
                    dim(),
                )));
            }
        };

        match w.step {
            0 => {
                text_field(
                    &mut lines,
                    Field::Name,
                    "Name",
                    &w.name,
                    "empty = use the address",
                );
                text_field(
                    &mut lines,
                    Field::Address,
                    "Address",
                    &w.address,
                    "IP or domain, e.g. 203.0.113.10",
                );
                text_field(&mut lines, Field::Port, "Port", &w.port, "22");
            }
            1 => {
                let user_hint = if w.auth() == Auth::Identity {
                    "empty = inherit from identity"
                } else {
                    "e.g. root (empty = inherit from group)"
                };
                text_field(&mut lines, Field::User, "User", &w.user, user_hint);
                lines.push(Line::raw(""));
                let methods: Vec<String> = AUTHS.iter().map(|(_, n)| n.to_string()).collect();
                radio(
                    &mut lines,
                    Field::Method,
                    "Login method",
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
                        Style::new().fg(theme::warn()),
                    )));
                }
                lines.push(Line::raw(""));
                match w.auth() {
                    Auth::Keychain if c.keys.is_empty() => lines.push(Line::from(Span::styled(
                        "    Keychain is empty. Choose \"Generate new key\" or import one with m.",
                        Style::new().fg(theme::danger()),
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
                                    "    ✔ Key \"{}\" stored in keychain.",
                                    k.map(|k| k.name.as_str()).unwrap_or(id)
                                ),
                                Style::new().fg(theme::ok()),
                            )));
                            if let Some(k) = k {
                                let p: String = k.public.chars().take(value_w + 8).collect();
                                lines.push(Line::from(Span::styled(format!("    {p}"), dim())));
                            }
                        }
                        None => text_field(
                            &mut lines,
                            Field::NewKeyName,
                            "Key name",
                            &w.new_key_name,
                            "e.g. Personal VPS (Enter = generate key)",
                        ),
                    },
                    Auth::KeyFile => text_field(
                        &mut lines,
                        Field::KeyPath,
                        "Key file",
                        &w.key_path,
                        "~/.ssh/id_ed25519",
                    ),
                    Auth::Identity if c.identities.is_empty() => {
                        lines.push(Line::from(Span::styled(
                            "    No identities yet. Create one with i or choose another method.",
                            Style::new().fg(theme::danger()),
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
                            "Identity",
                            &items,
                            w.identity_index(&c),
                            4,
                        );
                    }
                    Auth::Password => {}
                }
            }
            2 => {
                let mut items = vec!["Ungrouped".to_string()];
                items.extend(c.groups.iter().map(|(_, n)| n.clone()));
                items.push("+ New group…".to_string());
                radio(&mut lines, Field::Group, "Group", &items, w.group_sel, 6);
                if w.group_sel == c.groups.len() + 1 {
                    text_field(
                        &mut lines,
                        Field::NewGroup,
                        "Group name",
                        &w.new_group,
                        "e.g. Production",
                    );
                }
                lines.push(Line::raw(""));
                text_field(
                    &mut lines,
                    Field::Tags,
                    "Tags",
                    &w.tags,
                    "e.g. web, laravel (optional)",
                );
            }
            3 => {
                let mut items = vec!["Inherit from group".to_string()];
                items.extend(c.hosts.iter().map(|(_, n)| n.clone()));
                radio(&mut lines, Field::Jump, "Jump host", &items, w.jump_sel, 6);
                lines.push(Line::raw(""));
                text_field(
                    &mut lines,
                    Field::Proxy,
                    "Proxy command",
                    &w.proxy,
                    crate::form::PROXY_HINT,
                );
                text_field(
                    &mut lines,
                    Field::Startup,
                    "Startup",
                    &w.startup,
                    "command to run after login (optional)",
                );
                lines.push(Line::raw(""));
                let items: Vec<String> = LOG_CHOICES.iter().map(|s| s.to_string()).collect();
                radio(&mut lines, Field::Log, "Session log", &items, w.log_sel, 3);
                lines.push(Line::raw(""));
                let items: Vec<String> = COLOR_CHOICES.iter().map(|(l, _)| l.to_string()).collect();
                radio(&mut lines, Field::Color, "Color", &items, w.color_sel, 3);
            }
            _ => {
                let row = |k: &str, v: String| {
                    Line::from(vec![
                        Span::styled(format!("  {k:<11}"), dim()),
                        Span::raw(v),
                    ])
                };
                let addr = w.address.text().trim().to_string();
                let name = Some(w.name.text().trim())
                    .filter(|s| !s.is_empty())
                    .unwrap_or(&addr)
                    .to_string();
                let login = match w.auth() {
                    Auth::Password => "password / from group".to_string(),
                    Auth::Keychain => format!(
                        "keychain key \"{}\"",
                        w.selected_key(&c).map(|k| k.1.as_str()).unwrap_or("?")
                    ),
                    Auth::NewKey => format!(
                        "new key \"{}\"",
                        w.generated
                            .as_ref()
                            .and_then(|id| self.keys.keys.get(id))
                            .map(|k| k.name.as_str())
                            .unwrap_or("?")
                    ),
                    Auth::KeyFile => format!("file {}", w.key_path.text().trim()),
                    Auth::Identity => format!(
                        "identity \"{}\"",
                        c.identities
                            .get(w.identity_index(&c))
                            .map(|k| k.1.as_str())
                            .unwrap_or("?")
                    ),
                };
                let user = match (w.user.text().trim(), w.auth()) {
                    ("", Auth::Identity) => "from identity".to_string(),
                    ("", _) => "from group / default".to_string(),
                    (u, _) => u.to_string(),
                };
                let group = match w.group_sel {
                    0 => "Ungrouped".to_string(),
                    n if n <= c.groups.len() => c.groups[n - 1].1.clone(),
                    _ => format!("{} (new)", w.new_group.text().trim()),
                };
                let jump = if w.jump_sel == 0 {
                    "from group".to_string()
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
                lines.push(row("Name", name));
                lines.push(row("Address", format!("{addr}:{}", w.port.text().trim())));
                lines.push(row("User", user));
                lines.push(row("Login", login));
                lines.push(row("Group", group));
                lines.push(row("Tags", opt(w.tags.text())));
                lines.push(row("Jump host", jump));
                let proxy = match w.proxy_command().as_deref() {
                    None => "from group".to_string(),
                    Some("") => "none".to_string(),
                    Some(p) => p.to_string(),
                };
                lines.push(row("Proxy", proxy));
                lines.push(row("Startup", opt(w.startup.text())));
                let log = match w.log_sel {
                    1 => "on",
                    2 => "off",
                    _ => "from group",
                };
                lines.push(row("Log", log.to_string()));
                let color = match COLOR_CHOICES.get(w.color_sel) {
                    Some((_, Some("red"))) => "red (production)".to_string(),
                    Some((_, Some(v))) => v.to_string(),
                    _ => "from group".to_string(),
                };
                lines.push(row("Color", color));
                if w.auth() == Auth::NewKey {
                    lines.push(Line::raw(""));
                    let note = "Add the public key to the server: press p to copy it, then paste it into ~/.ssh/authorized_keys.";
                    for (i, l) in wrap_text(note, body_w.saturating_sub(4), 0)
                        .into_iter()
                        .enumerate()
                    {
                        let lead = if i == 0 { "  ⚠ " } else { "    " };
                        lines.push(Line::from(Span::styled(
                            format!("{lead}{l}"),
                            Style::new().fg(theme::warn()),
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
            .border_style(Style::new().fg(accent()))
            .title(Span::styled(" New host ", Style::new().bold()))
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
        for (row, hit) in targets.into_inner() {
            let row = line_at(body, row as u16);
            self.hits.borrow_mut().push(row, hit);
        }

        let foot_line = if let Some(e) = &w.error {
            HitLine::from(Span::styled(
                format!("✖ {e}"),
                Style::new().fg(theme::danger()),
            ))
        } else if w.step == STEPS.len() - 1 {
            let mut h = vec![("Enter", "save"), ("c", "save & connect")];
            if w.auth() == Auth::NewKey {
                h.push(("p", "copy public key"));
            }
            h.extend([("1-4", "go to step"), ("Esc", "back")]);
            hints(&h)
        } else {
            let back = if w.step == 0 { "cancel" } else { "back" };
            hints(&[
                ("Enter", "next"),
                ("Esc", back),
                ("Tab", "move"),
                ("↑↓", "select"),
                ("Ctrl+S", "save"),
            ])
        };
        foot_line.draw(f, line_at(foot, 1), &self.hits);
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
    "Enter the server's IP or domain. Port is usually 22; Name is optional.",
    "User is the account on the server; leave it empty to inherit from the group. Choose a login method below.",
    "Groups keep the list tidy; group settings apply to the hosts inside. Tags help with search (comma-separated).",
    "A jump host reaches servers that are only accessible through another server; a proxy command connects through a local command instead (not both). The startup command runs after login. Session log records terminal output to a file (toggle with ^a g). Color marks the host in the list and tab bar; red flags it as a production host.",
    "Review before saving. Press 1–4 to go back to a step.",
];
