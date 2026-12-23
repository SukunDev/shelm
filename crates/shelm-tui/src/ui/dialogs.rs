//! Dialog prompt SSH, vault, dan form isian.

use super::theme;
use super::{accent, centered, dialog, dim, hints, input_line, key, tilde};

use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Clear, Paragraph, Wrap};
use shelm_ssh::Prompt;

use crate::app::ActivePrompt;
use crate::form::Form;
use crate::vault_ui::{PromptStage, VaultModal};

pub(super) fn draw_prompt(f: &mut Frame, p: &ActivePrompt, area: Rect) {
    let w = 72.min(area.width);
    let field_w = w.saturating_sub(8) as usize;
    let red = Style::new().fg(theme::danger());
    let mut cursor_row = None;
    let (title, mut lines): (&str, Vec<Line>) = match &p.req.prompt {
        Prompt::UnknownHostKey {
            host,
            port,
            alias,
            algorithm,
            fingerprint,
        } => (
            " Unknown host ",
            [
                vec![
                    Line::raw(format!(
                        "The authenticity of {host}:{port} can't be verified."
                    )),
                    Line::raw(""),
                    Line::from(vec![
                        Span::styled("Key type     ", dim()),
                        Span::raw(algorithm.clone()),
                    ]),
                    Line::from(vec![
                        Span::styled("Fingerprint  ", dim()),
                        Span::styled(fingerprint.clone(), Style::new().fg(theme::warn())),
                    ]),
                ],
                // HostKeyAlias (M42): key disimpan dengan nama alias.
                alias
                    .iter()
                    .map(|a| {
                        Line::from(vec![
                            Span::styled("Key alias    ", dim()),
                            Span::raw(a.clone()),
                        ])
                    })
                    .collect(),
                vec![
                    Line::raw(""),
                    Line::from(vec![
                        key("y"),
                        Span::raw(" trust & save   "),
                        key("o"),
                        Span::raw(" allow once   "),
                        key("n"),
                        Span::raw(" reject"),
                    ]),
                ],
            ]
            .concat(),
        ),
        prompt if p.stage == PromptStage::Unlock => {
            let what = match prompt {
                Prompt::VaultKey { name, .. } => format!("Key \"{name}\""),
                Prompt::VaultSecret { label, .. } => label.clone(),
                Prompt::Passphrase { path, .. } => format!("Passphrase for {}", tilde(path)),
                Prompt::Password { user, host, .. } | Prompt::KbdInteractive { user, host, .. } => {
                    format!("Password for {user}@{host}")
                }
                Prompt::UnknownHostKey { .. } => String::new(),
            };
            (
                " Unlock vault ",
                vec![
                    Line::raw(format!("{what} is stored in the vault.")),
                    Line::raw("Enter the master password:"),
                ],
            )
        }
        Prompt::Password {
            user, host, retry, ..
        } => {
            let mut l = vec![Line::raw(format!("Password for {user}@{host}"))];
            if *retry {
                l.push(Line::from(Span::styled("Wrong password, try again.", red)));
            }
            (" Password ", l)
        }
        Prompt::KbdInteractive {
            user,
            host,
            name,
            instructions,
            text,
            retry,
            ..
        } => {
            // Teks dari server: buang karakter kontrol, bungkus agar tinggi
            // dialog sesuai isi.
            let mut l = vec![Line::raw(format!("{user}@{host}"))];
            for part in [name, instructions] {
                for raw in clean_server_text(part).lines() {
                    for w in super::wrap_text(raw, field_w + 4, 0) {
                        l.push(Line::from(Span::styled(w, dim())));
                    }
                }
            }
            if *retry {
                l.push(Line::from(Span::styled("Login failed, try again.", red)));
            }
            l.push(Line::raw(""));
            for w in super::wrap_text(clean_server_text(text).trim(), field_w + 4, 0) {
                l.push(Line::raw(w));
            }
            (" Server login ", l)
        }
        Prompt::VaultKey { name, .. } => (
            " Keychain ",
            vec![Line::raw(format!("Fetching key \"{name}\" from keychain…"))],
        ),
        Prompt::VaultSecret { label, .. } => (
            " Vault ",
            vec![Line::raw(format!("Fetching {label} from vault…"))],
        ),
        Prompt::Passphrase { path, retry, .. } => {
            let mut l = vec![Line::raw(format!("Passphrase for {}", tilde(path)))];
            if *retry {
                l.push(Line::from(Span::styled(
                    "Wrong passphrase, try again.",
                    red,
                )));
            }
            (" Key passphrase ", l)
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
                "Unlocking vault…",
                Style::new().fg(theme::warn()),
            ))
        } else if p.stage == PromptStage::Unlock {
            Line::from(vec![
                key("Enter"),
                Span::raw(" unlock   "),
                key("Esc"),
                Span::raw(" type manually"),
            ])
        } else {
            let mut h = vec![
                key("Enter"),
                Span::raw(" submit   "),
                key("Esc"),
                Span::raw(" cancel"),
            ];
            if p.req.prompt.vault_key().is_some() {
                let mark = if p.save { "[x]" } else { "[ ]" };
                h.extend([
                    Span::raw("   "),
                    key("Tab"),
                    Span::raw(format!(" {mark} save to vault")),
                ]);
            }
            Line::from(h)
        };
        lines.push(hint);
    }
    let color = if p.stage == PromptStage::Unlock {
        accent()
    } else {
        theme::warn()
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

/// Teks pertanyaan dari server tanpa karakter kontrol (kecuali baris baru),
/// agar server tidak bisa menyisipkan escape sequence ke layar.
fn clean_server_text(s: &str) -> String {
    s.chars()
        .filter(|c| *c == '\n' || !c.is_control())
        .collect()
}

pub(super) fn draw_vault_modal(f: &mut Frame, m: &VaultModal, area: Rect) {
    let w = 64.min(area.width);
    let field_w = w.saturating_sub(10) as usize;
    let mut lines = Vec::new();
    let mut cursor = None;
    if !m.pending.is_empty() {
        lines.push(Line::raw(m.note));
        lines.push(Line::raw(""));
    }
    let title = if m.create {
        lines.push(Line::raw("Create a master password for the vault."));
        lines.push(Line::from(Span::styled(
            "It can't be recovered if you forget it.",
            Style::new().fg(theme::warn()),
        )));
        lines.push(Line::raw(""));
        for (i, (label, input)) in [("Master password", &m.master), ("Confirm", &m.confirm)]
            .into_iter()
            .enumerate()
        {
            let style = if m.focus == i {
                Style::new().fg(accent()).bold()
            } else {
                dim()
            };
            lines.push(Line::from(Span::styled(label, style)));
            let (line, col) = input_line(input, field_w, m.focus == i);
            if m.focus == i {
                cursor = Some((lines.len(), col));
            }
            lines.push(line);
        }
        " Create vault "
    } else {
        lines.push(Line::raw("Master password:"));
        let (line, col) = input_line(&m.master, field_w, true);
        cursor = Some((lines.len(), col));
        lines.push(line);
        " Unlock vault "
    };
    if let Some(e) = &m.error {
        lines.push(Line::from(Span::styled(
            format!("✖ {e}"),
            Style::new().fg(theme::danger()),
        )));
    }
    lines.push(Line::raw(""));
    lines.push(if m.busy {
        Line::from(Span::styled("Processing…", Style::new().fg(theme::warn())))
    } else {
        let skip = if m.pending.is_empty() {
            " cancel"
        } else {
            " don't save"
        };
        let mut h = vec![
            key("Enter"),
            Span::raw(" next   "),
            key("Esc"),
            Span::raw(skip),
        ];
        if m.create {
            h.extend([Span::raw("   "), key("Tab"), Span::raw(" move")]);
        }
        Line::from(h)
    });
    let (r, block) = dialog(f, area, w, lines.len() as u16 + 2, title, accent());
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

pub(super) fn draw_password_modal(f: &mut Frame, m: &crate::vault_pw::PasswordModal, area: Rect) {
    let w = 64.min(area.width);
    let field_w = w.saturating_sub(10) as usize;
    let mut lines = vec![
        Line::raw("Enter your current password to confirm."),
        Line::raw(""),
    ];
    let mut cursor = None;
    for (i, label) in ["Current password", "New password", "Confirm new password"]
        .into_iter()
        .enumerate()
    {
        let style = if m.focus == i {
            Style::new().fg(accent()).bold()
        } else {
            dim()
        };
        lines.push(Line::from(Span::styled(label, style)));
        let (line, col) = input_line(&m.fields[i], field_w, m.focus == i);
        if m.focus == i {
            cursor = Some((lines.len(), col));
        }
        lines.push(line);
    }
    if let Some(e) = &m.error {
        lines.push(Line::from(Span::styled(
            format!("✖ {e}"),
            Style::new().fg(theme::danger()),
        )));
    }
    lines.push(Line::raw(""));
    lines.push(if m.busy {
        Line::from(Span::styled("Processing…", Style::new().fg(theme::warn())))
    } else {
        Line::from(vec![
            key("Enter"),
            Span::raw(" next   "),
            key("Esc"),
            Span::raw(" cancel   "),
            key("Tab"),
            Span::raw(" move"),
        ])
    });
    let (r, block) = dialog(
        f,
        area,
        w,
        lines.len() as u16 + 2,
        " Change master password ",
        accent(),
    );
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
pub(super) fn draw_form(f: &mut Frame, form: &Form, area: Rect, show_cursor: bool) {
    let h = form.labels.len() as u16 + 6;
    let r = centered(area, 74, h);
    f.render_widget(Clear, r);
    let block = Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(Style::new().fg(accent()))
        .title(Span::styled(form.title(), Style::new().bold()));
    let inner = block.inner(r);
    f.render_widget(block, r);
    // Lebar kolom label mengikuti label terpanjang (minimal 10).
    let label_w = form
        .labels
        .iter()
        .map(|l| l.chars().count())
        .max()
        .unwrap_or(0)
        .max(10);
    let prefix_w = label_w as u16 + 4; // " " + label + " │ "
    let value_w = inner.width.saturating_sub(prefix_w) as usize;
    let mut lines = Vec::new();
    lines.push(Line::raw(""));
    let mut cursor = None;
    for (i, (lbl, input)) in form.labels.iter().zip(&form.fields).enumerate() {
        let focused = i == form.focus;
        let (text, cur) = input.view(value_w);
        let lstyle = if focused {
            Style::new().fg(accent()).bold()
        } else {
            dim()
        };
        let hint = form.hints.get(i).copied().unwrap_or("");
        let value = if text.is_empty() && !focused && !hint.is_empty() {
            Span::styled(hint, dim().add_modifier(Modifier::ITALIC))
        } else {
            Span::raw(text)
        };
        lines.push(Line::from(vec![
            Span::styled(format!(" {lbl:>label_w$} │ "), lstyle),
            value,
        ]));
        if focused {
            cursor = Some((
                inner.x + prefix_w + cur as u16,
                inner.y + lines.len() as u16 - 1,
            ));
        }
    }
    lines.push(Line::raw(""));
    if let Some(err) = &form.error {
        lines.push(Line::from(Span::styled(
            format!(" ✖ {err}"),
            Style::new().fg(theme::danger()),
        )));
    } else {
        lines.push(Line::from(hints(&[
            ("Tab/↑↓", "move"),
            ("Enter", "next"),
            ("Ctrl+S", "save"),
            ("Esc", "cancel"),
        ])));
    }
    f.render_widget(Paragraph::new(lines), inner);
    if let (Some(pos), true) = (cursor, show_cursor) {
        f.set_cursor_position(pos);
    }
}
