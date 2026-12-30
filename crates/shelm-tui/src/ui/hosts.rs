//! Layar host: baris cari + chip filter, grid kartu per grup, dan panel
//! detail host terpilih di bawah.

use super::theme::{self, accent, dim, muted, surface_sel, tag};
use super::{key, push_key};

use ratatui::Frame;
use ratatui::buffer::Buffer;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Borders, Padding, Paragraph, Widget};

use crate::app::App;
use crate::hits::{Hit, HitLine, line_at};
use crate::host_grid::{
    CARD_H, GAP, HostGridGeom, card_line, content_height, grid_cols, scroll_for, section_height,
};
use crate::hostlist::{Entry, Filter, SortMode, Source};
use crate::specs_ui::{LiveState, ago, bar, fmt_ago, fmt_duration, fmt_kb, now_secs, sparkline};
use crate::tabs::PaneState;
use shelm_core::{HostSpecs, KeyRef};

/// Tinggi panel detail lengkap (termasuk garis pemisah).
const DETAIL_H: u16 = 8;
/// Tinggi panel detail di layar tinggi: ruang untuk core, mount, proses.
const DETAIL_H_TALL: u16 = 12;

/// Potong `s` ke `w` kolom dengan `…`.
pub(crate) fn ellipsize(s: &str, w: usize) -> String {
    if s.chars().count() <= w {
        return s.to_string();
    }
    if w == 0 {
        return String::new();
    }
    let mut out: String = s.chars().take(w - 1).collect();
    out.push('…');
    out
}

/// Nama OS ringkas untuk kartu: "Ubuntu 24.04.1 LTS" → "Ubuntu 24.04",
/// "Debian GNU/Linux 12 (bookworm)" → "Debian 12".
pub(crate) fn short_os(os: &str) -> String {
    let no_paren = match os.find('(') {
        Some(i) => &os[..i],
        None => os,
    };
    let words: Vec<&str> = no_paren
        .split_whitespace()
        .filter(|w| !matches!(*w, "GNU/Linux" | "LTS"))
        .collect();
    let has_other = words.len() > 1;
    words
        .into_iter()
        .filter(|w| !(has_other && *w == "Linux"))
        .map(|w| {
            let digits = w.trim_start_matches('v');
            if digits.chars().next().is_some_and(|c| c.is_ascii_digit()) {
                digits.split('.').take(2).collect::<Vec<_>>().join(".")
            } else {
                w.to_string()
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

impl App {
    pub(super) fn draw_hosts(&self, f: &mut Frame, area: Rect) {
        let detail_h = if area.height >= 44 {
            DETAIL_H_TALL
        } else if area.height >= 26 {
            DETAIL_H
        } else {
            2
        };
        let [search, chips, _, grid, detail] = Layout::vertical([
            Constraint::Length(1),
            Constraint::Length(1),
            Constraint::Length(1),
            Constraint::Min(3),
            Constraint::Length(detail_h),
        ])
        .areas(area);
        let mut geom = HostGridGeom::default();
        self.draw_search(f, search);
        self.draw_chips(f, chips, &mut geom);
        self.draw_grid(f, grid, &mut geom);
        let selected = self.list.selected_entry();
        if detail_h >= DETAIL_H {
            self.draw_detail(f, detail, selected);
        } else {
            self.draw_summary(f, detail, selected);
        }
        let mut hits = self.hits.borrow_mut();
        for (_, r) in geom.cards.iter().chain(&geom.chips) {
            hits.push(*r, Hit::Hover);
        }
        *self.host_grid.borrow_mut() = geom;
    }

    fn draw_search(&self, f: &mut Frame, area: Rect) {
        let sort = match self.list.sort() {
            SortMode::Name => "sort by name",
            SortMode::Recent => "sort by recently used",
        };
        let right = Line::from(vec![
            Span::styled(sort, dim()),
            Span::styled(" o ", Style::new().fg(accent())),
        ]);
        let rw = right.width() as u16;
        let [left, r] =
            Layout::horizontal([Constraint::Min(10), Constraint::Length(rw)]).areas(area);
        let icon = Span::styled(
            " ⌕ ",
            Style::new().fg(if self.searching { accent() } else { muted() }),
        );
        let field_w = left.width.saturating_sub(4) as usize;
        let line = if self.list.query().is_empty() && !self.searching {
            Line::from(vec![icon, Span::styled("Search hosts…  /", dim())])
        } else {
            let (text, cur) = self.search.view(field_w);
            if self.searching && self.prompts.is_empty() && self.modal.is_none() {
                f.set_cursor_position((left.x + 3 + cur as u16, left.y));
            }
            Line::from(vec![icon, Span::raw(text)])
        };
        f.render_widget(Paragraph::new(line), left);
        f.render_widget(Paragraph::new(right), r);
    }

    fn draw_chips(&self, f: &mut Frame, area: Rect, geom: &mut HostGridGeom) {
        let chips = self.list.chips();
        let active = chips
            .iter()
            .position(|c| &c.filter == self.list.filter())
            .unwrap_or(0);
        let labels: Vec<String> = chips
            .iter()
            .map(|c| format!(" {} {} ", c.label, c.count))
            .collect();
        let hint = "[ ] filter ";
        let limit = area.right().saturating_sub(hint.len() as u16 + 2);
        // Mulai dari chip yang membuat chip aktif tetap terlihat.
        let width_from = |s: usize| -> u16 {
            labels[s..=active]
                .iter()
                .map(|l| l.chars().count() as u16 + 1)
                .sum::<u16>()
                + if s > 0 { 2 } else { 0 }
        };
        let mut start = 0;
        while start < active && area.x + 1 + width_from(start) > limit {
            start += 1;
        }
        let buf = f.buffer_mut();
        let mut x = area.x + 1;
        if start > 0 {
            buf.set_string(x, area.y, "‹", dim());
            x += 2;
        }
        for (i, label) in labels.iter().enumerate().skip(start) {
            let w = label.chars().count() as u16;
            if x + w > limit {
                buf.set_string(x, area.y, "›", dim());
                break;
            }
            let style = if i == active {
                theme::chip(true)
            } else if matches!(chips[i].filter, Filter::Tag(_)) {
                Style::new().fg(tag())
            } else {
                theme::chip(false)
            };
            buf.set_string(x, area.y, label, style);
            geom.chips.push((i, Rect::new(x, area.y, w, 1)));
            x += w + 1;
        }
        buf.set_string(
            area.right().saturating_sub(hint.len() as u16),
            area.y,
            hint,
            dim(),
        );
    }

    fn draw_grid(&self, f: &mut Frame, area: Rect, geom: &mut HostGridGeom) {
        let inner = Rect::new(
            area.x + 1,
            area.y,
            area.width.saturating_sub(2),
            area.height,
        );
        let sections = self.list.sections();
        let (cols, card_w) = grid_cols(inner.width);
        geom.cols = cols;
        geom.viewport = inner.height;
        if sections.is_empty() {
            self.draw_empty(f, inner);
            return;
        }
        let lens: Vec<usize> = sections.iter().map(|(_, v)| v.len()).collect();
        let total_h = content_height(&lens, cols);
        let sel = self.list.selected_index();
        let prev = self.host_grid.borrow().scroll;
        let max_scroll = total_h.saturating_sub(inner.height);
        let scroll = scroll_for(card_line(&lens, cols, sel), inner.height, prev).min(max_scroll);
        geom.scroll = scroll;

        // Gambar seluruh konten ke buffer sendiri, lalu salin yang terlihat.
        let mut buf = Buffer::empty(Rect::new(0, 0, inner.width, total_h.max(1)));
        let mut y = 0u16;
        for (label, idx) in &sections {
            let head = Line::from(vec![
                Span::styled(label.to_uppercase(), theme::title()),
                Span::styled(format!(" · {}", idx.len()), dim()),
            ]);
            buf.set_line(0, y, &head, inner.width);
            for (n, &vi) in idx.iter().enumerate() {
                let (row, col) = (n / cols, n % cols);
                let r = Rect::new(
                    col as u16 * (card_w + GAP),
                    y + 1 + row as u16 * CARD_H,
                    card_w,
                    CARD_H,
                );
                self.render_card(&mut buf, r, self.list.entry_at(vi), vi == sel);
                let top = r.y as i32 - scroll as i32;
                if top >= 0 && top as u16 + CARD_H <= inner.height {
                    geom.cards.push((
                        vi,
                        Rect::new(inner.x + r.x, inner.y + top as u16, card_w, CARD_H),
                    ));
                }
            }
            y += section_height(idx.len(), cols) + 1;
        }
        let out = f.buffer_mut();
        for dy in 0..inner.height {
            let sy = scroll + dy;
            if sy >= total_h {
                break;
            }
            for dx in 0..inner.width {
                if let (Some(src), Some(dst)) = (
                    buf.cell((dx, sy)),
                    out.cell_mut((inner.x + dx, inner.y + dy)),
                ) {
                    *dst = src.clone();
                }
            }
        }
        // Masih ada kartu di atas/bawah.
        if scroll > 0 {
            out.set_string(area.right().saturating_sub(1), area.y, "▲", dim());
        }
        if scroll < max_scroll {
            out.set_string(
                area.right().saturating_sub(1),
                area.bottom() - 1,
                "▼",
                dim(),
            );
        }
    }

    fn render_card(&self, buf: &mut Buffer, r: Rect, e: &Entry, selected: bool) {
        let block = Block::bordered()
            .border_type(BorderType::Rounded)
            .border_style(theme::card_border(
                selected,
                e.target.color.map(theme::host_accent),
            ))
            .padding(Padding::horizontal(1));
        let inner = block.inner(r);
        block.render(r, buf);
        // Latar hanya di dalam border, agar kartu terlihat "terisi".
        if selected {
            let fill = Rect::new(
                r.x + 1,
                r.y + 1,
                r.width.saturating_sub(2),
                r.height.saturating_sub(2),
            );
            buf.set_style(fill, Style::new().bg(surface_sel()));
        }
        let w = inner.width as usize;
        let (sym, color) = self.host_status(&e.source);
        let when = e
            .last_used
            .map(|t| fmt_duration(now_secs().saturating_sub(t)))
            .unwrap_or_default();
        let when_w = if when.is_empty() {
            0
        } else {
            when.chars().count() + 1
        };
        let name = ellipsize(&e.host.name, w.saturating_sub(2 + when_w));
        let pad = w.saturating_sub(2 + name.chars().count() + when.chars().count());
        let mut name_style = Style::new().add_modifier(Modifier::BOLD);
        if selected {
            name_style = name_style.fg(accent());
        }
        let line1 = Line::from(vec![
            Span::styled(sym, Style::new().fg(color)),
            Span::raw(" "),
            Span::styled(name, name_style),
            Span::raw(" ".repeat(pad)),
            Span::styled(when, dim()),
        ]);
        let port = if e.target.port == 22 {
            String::new()
        } else {
            format!(":{}", e.target.port)
        };
        let addr = format!("{}@{}{port}", e.target.user, e.target.host);
        let line2 = Line::from(Span::styled(
            ellipsize(&addr, w),
            Style::new().fg(theme::subtle()),
        ));
        let line3 = if let Some(err) = &e.error {
            Line::from(Span::styled(
                ellipsize(&format!("✖ {err}"), w),
                Style::new().fg(theme::danger()),
            ))
        } else {
            let specs = self.specs.hosts.get(e.source.id());
            let os = specs.and_then(|s| s.os.as_deref()).map(short_os);
            // Tersambung dan ada sampel live: OS diganti CPU dan RAM saat ini.
            let live = self
                .live_for(e.source.id())
                .and_then(|l| l.cpu_pct)
                .map(|cpu| {
                    let ram = specs.and_then(|s| {
                        Some(bar(s.mem_total?.saturating_sub(s.mem_avail?), s.mem_total?, 1).2)
                    });
                    (cpu.round() as u64, ram)
                });
            let tags = e
                .host
                .tags
                .iter()
                .map(|t| format!("#{t}"))
                .collect::<Vec<_>>()
                .join(" ");
            let mut spans = Vec::new();
            let mut used = 0;
            if let Some((cpu, ram)) = live {
                let cpu_s = format!("CPU {cpu}%");
                used += cpu_s.chars().count();
                spans.push(Span::styled(cpu_s, Style::new().fg(theme::level(cpu))));
                if let Some(ram) = ram {
                    let ram_s = format!("RAM {ram}%");
                    if used + 3 + ram_s.chars().count() <= w {
                        spans.push(Span::styled(" · ", dim()));
                        used += 3 + ram_s.chars().count();
                        spans.push(Span::styled(ram_s, Style::new().fg(theme::level(ram))));
                    }
                }
            } else if let Some(os) = os {
                let os = ellipsize(&os, w);
                used += os.chars().count();
                spans.push(Span::raw(os));
            }
            if !tags.is_empty() && used + 4 < w {
                if used > 0 {
                    spans.push(Span::styled(" · ", dim()));
                    used += 3;
                }
                spans.push(Span::styled(
                    ellipsize(&tags, w - used),
                    Style::new().fg(tag()),
                ));
            }
            Line::from(spans)
        };
        for (i, line) in [line1, line2, line3].iter().enumerate() {
            buf.set_line(inner.x, inner.y + i as u16, line, inner.width);
        }
    }

    fn draw_empty(&self, f: &mut Frame, area: Rect) {
        let act = |k: &'static str, d: &'static str, a| {
            let mut l = HitLine::default();
            l.push_hit([key(k), Span::raw(d)], Some(Hit::Run(a)));
            l
        };
        let lines: Vec<HitLine> = if self.list.entries.is_empty() {
            use crate::actions::Action;
            vec![
                Span::styled("No hosts yet", theme::title()).into(),
                HitLine::default(),
                act("n", " add a new host", Action::NewHost),
                act("I", " import from ~/.ssh/config", Action::Import),
            ]
        } else {
            let what = if self.list.query().is_empty() {
                "this filter".to_string()
            } else {
                format!("\"{}\"", self.list.query())
            };
            // `Esc` hanya menghapus kata pencarian; `[ ]` mengikuti `[keys]`.
            let mut keys_line = HitLine::default();
            if !self.list.query().is_empty() {
                push_key(&mut keys_line, "Esc", Span::raw(" clear search"));
                keys_line.push(Span::raw("   "));
            }
            if let Some((k, d, _)) = self.hint(
                crate::actions::Scope::Hosts,
                &[
                    crate::actions::Action::FilterPrev,
                    crate::actions::Action::FilterNext,
                ],
                "change filter",
                false,
            ) {
                let style = key(&k).style;
                keys_line.push_hit([Span::styled(k, style), Span::raw(format!(" {d}"))], None);
            }
            vec![
                Span::styled(format!("No hosts match {what}"), dim()).into(),
                HitLine::default(),
                keys_line,
            ]
        };
        let h = (lines.len() as u16).min(area.height);
        let r = Rect::new(
            area.x,
            area.y + area.height.saturating_sub(h) / 2,
            area.width,
            h,
        );
        for (i, l) in lines.into_iter().enumerate() {
            l.draw_centered(f, line_at(r, i as u16), &self.hits);
        }
    }

    /// Nilai "Key" untuk detail.
    fn key_label(&self, e: &Entry) -> Span<'static> {
        match &e.target.key {
            Some(KeyRef::Vault(id)) => Span::styled(
                format!(
                    "{} (keychain)",
                    self.keys
                        .keys
                        .get(id)
                        .map(|k| k.name.as_str())
                        .unwrap_or(id)
                ),
                Style::new().fg(theme::ok()),
            ),
            Some(KeyRef::File(p)) => Span::raw(super::tilde(&p.display().to_string())),
            None => Span::styled("password", dim()),
        }
    }

    fn draw_detail(&self, f: &mut Frame, area: Rect, e: Option<&Entry>) {
        let block = Block::new()
            .borders(Borders::TOP)
            .border_style(Style::new().fg(theme::line()));
        let inner = block.inner(area);
        f.render_widget(block, area);
        let Some(e) = e else { return };
        let [left, sep, right] = Layout::horizontal([
            Constraint::Percentage(55),
            Constraint::Length(1),
            Constraint::Min(10),
        ])
        .areas(inner);
        for y in sep.y..sep.bottom() {
            f.buffer_mut()
                .set_string(sep.x, y, "│", Style::new().fg(theme::line()));
        }
        let label = |l: &str| Span::styled(format!(" {l:<9}"), dim());
        let t = &e.target;
        let (sym, color) = self.host_status(&e.source);
        let open = self
            .tabs
            .iter()
            .flat_map(|t| &t.panes)
            .filter(|p| p.source == e.source && p.state.is_live())
            .count();
        let mut head = vec![
            Span::raw(" "),
            Span::styled(e.host.name.clone(), theme::title()),
            Span::raw("  "),
            Span::styled(sym, Style::new().fg(color)),
        ];
        if let Some(c) = t.color {
            head.push(Span::styled(
                format!("  ■ {c}"),
                Style::new().fg(theme::host_accent(c)),
            ));
        }
        if open > 0 {
            head.push(Span::styled(
                format!("  · {}", crate::plural(open, "active session", "")),
                Style::new().fg(theme::ok()),
            ));
        }
        if let Some(at) = e.last_used {
            head.push(Span::styled(
                format!("  · used {}", ago(now_secs().saturating_sub(at))),
                dim(),
            ));
        }
        let mut lines = vec![Line::from(head)];
        let port = if t.port == 22 {
            String::new()
        } else {
            format!(":{}", t.port)
        };
        let mut addr_line = vec![
            label("Address"),
            Span::raw(format!("{}@{}{port}", t.user, t.host)),
        ];
        if let Some(a) = &t.host_key_alias {
            addr_line.push(Span::styled(format!("  · host key alias {a}"), dim()));
        }
        lines.push(Line::from(addr_line));
        let mut key_line = vec![label("Key"), self.key_label(e)];
        // Sertifikat yang akan dipakai (M42).
        let has_cert = match &t.certificate {
            shelm_core::CertRef::File(_) | shelm_core::CertRef::Inline(_) => true,
            shelm_core::CertRef::Auto => matches!(
                &t.key,
                Some(shelm_core::KeyRef::File(k)) if shelm_core::keys::default_cert_path(k).is_file()
            ),
            shelm_core::CertRef::Off => false,
        };
        if has_cert {
            key_line.push(Span::styled("  · certificate", dim()));
        }
        if let Some(k) = t.password_key()
            && self.vault.contains(&k)
        {
            key_line.push(Span::styled("  · password in vault", dim()));
        }
        lines.push(Line::from(key_line));
        let mut grp = vec![label("Group"), Span::raw(e.group_label.clone())];
        if let Some(i) = t.identity.as_deref() {
            grp.push(Span::styled("  · identity ", dim()));
            grp.push(Span::raw(self.ids.display(i).to_string()));
        }
        if !e.host.tags.is_empty() {
            grp.push(Span::styled("  · ", dim()));
            grp.push(Span::styled(
                e.host
                    .tags
                    .iter()
                    .map(|t| format!("#{t}"))
                    .collect::<Vec<_>>()
                    .join(" "),
                Style::new().fg(tag()),
            ));
        }
        lines.push(Line::from(grp));
        if !t.jumps.is_empty() {
            let via = t
                .jumps
                .iter()
                .map(|h| format!("{}@{}", h.user, h.host))
                .collect::<Vec<_>>()
                .join(" → ");
            lines.push(Line::from(vec![
                label("Jump"),
                Span::styled(via, Style::new().fg(tag())),
            ]));
        }
        if let Some(c) = &t.proxy_command {
            lines.push(Line::from(vec![
                label("Proxy"),
                Span::styled(c.clone(), Style::new().fg(tag())),
            ]));
        }
        // Urutan login hanya ditampilkan bila tidak bawaan (M41).
        if t.auth_order() != shelm_core::auth::DEFAULT_ORDER {
            lines.push(Line::from(vec![
                label("Login"),
                Span::raw(shelm_core::auth::display(t.auth_order())),
            ]));
        }
        if let Some(s) = &t.startup {
            lines.push(Line::from(vec![label("Startup"), Span::raw(s.clone())]));
        }
        if let Some(err) = &e.error {
            lines.push(Line::styled(
                format!(" ✖ {err}"),
                Style::new().fg(theme::danger()),
            ));
        } else if let Some(w) = &e.warning {
            lines.push(Line::styled(
                format!(" ⚠ {w}"),
                Style::new().fg(theme::warn()),
            ));
        }
        f.render_widget(Paragraph::new(lines), left);
        f.render_widget(
            Paragraph::new(server_lines(
                self.specs.hosts.get(e.source.id()),
                self.live_for(e.source.id()),
                &self.metrics_points(e.source.id()),
                right.width as usize,
                right.height as usize,
            )),
            right,
        );
    }

    fn draw_summary(&self, f: &mut Frame, area: Rect, e: Option<&Entry>) {
        let block = Block::new()
            .borders(Borders::TOP)
            .border_style(Style::new().fg(theme::line()));
        let inner = block.inner(area);
        f.render_widget(block, area);
        let Some(e) = e else { return };
        let sep = || Span::styled(" · ", dim());
        let mut spans = vec![
            Span::raw(" "),
            Span::styled(e.host.name.clone(), theme::title()),
        ];
        if let Some(s) = self
            .specs
            .hosts
            .get(e.source.id())
            .filter(|s| s.error.is_none())
        {
            let cpu = self.live_for(e.source.id()).and_then(|l| l.cpu_pct);
            match (cpu, &s.os) {
                // Live: CPU saat ini menggantikan nama OS, seperti di kartu.
                (Some(c), _) => {
                    let c = c.round() as u64;
                    spans.extend([
                        sep(),
                        Span::styled(format!("CPU {c}%"), Style::new().fg(theme::level(c))),
                    ]);
                }
                (None, Some(os)) => spans.extend([sep(), Span::raw(short_os(os))]),
                (None, None) => {}
            }
            if let (Some(t), Some(a)) = (s.mem_total, s.mem_avail) {
                let pct = bar(t.saturating_sub(a), t, 1).2;
                spans.extend([sep(), Span::raw(format!("RAM {pct}%"))]);
            }
            if let (Some(t), Some(u)) = (s.disk_total, s.disk_used) {
                spans.extend([sep(), Span::raw(format!("Disk {}%", bar(u, t, 1).2))]);
            }
        }
        spans.extend([sep(), Span::styled("key ", dim()), self.key_label(e)]);
        if let Some(j) = e.target.jumps.last() {
            spans.extend([
                sep(),
                Span::styled(format!("via {}", j.host), Style::new().fg(tag())),
            ]);
        }
        if e.target.proxy_command.is_some() {
            spans.extend([
                sep(),
                Span::styled("via proxy command", Style::new().fg(tag())),
            ]);
        }
        f.render_widget(Paragraph::new(Line::from(spans)), inner);
    }

    /// Simbol status host berdasarkan tab yang terbuka.
    pub(super) fn host_status(&self, src: &Source) -> (&'static str, Color) {
        let mut best = ("○", muted());
        for p in self
            .tabs
            .iter()
            .flat_map(|t| &t.panes)
            .filter(|p| &p.source == src)
        {
            match p.state {
                PaneState::Live { .. } | PaneState::Sftp(_) => return ("●", theme::ok()),
                PaneState::Snippet(_) => {}
                PaneState::Connecting | PaneState::Lost(_) => best = ("◐", theme::warn()),
                PaneState::Ended { .. } => {}
            }
        }
        best
    }
}

/// Baris bagian "Server" di detail host. Bila tinggi tidak cukup, baris
/// yang kurang penting dibuang lebih dulu; urutan tampil tetap.
fn server_lines(
    s: Option<&HostSpecs>,
    live: Option<&LiveState>,
    hist: &[shelm_core::metrics::Point],
    width: usize,
    height: usize,
) -> Vec<Line<'static>> {
    let label = |l: &str| Span::styled(format!(" {l:<6}"), dim());
    // Riwayat dari disk (M47): tampil walau specs belum ada atau gagal.
    let now = crate::specs_ui::now_minute();
    // Prioritas: saat live, sparkline baris CPU/RAM sudah menunjukkan menit
    // terakhir, jadi `24h` didahulukan dan `1h` dibuang lebih dulu; tanpa
    // live keduanya penting (prioritas sama dengan `Net` / `Cores`).
    let (p1h, p24h) = if live.is_some() { (6u8, 4u8) } else { (4, 4) };
    let hist_lines: Vec<(u8, Line<'static>)> =
        [("1h", 60u32, 12usize, p1h), ("24h", 24 * 60, 24, p24h)]
            .into_iter()
            .filter_map(|(name, minutes, cols, prio)| {
                history_line(name, hist, now, minutes, cols, width).map(|l| (prio, l))
            })
            .collect();
    let Some(s) = s else {
        let mut v = vec![
            Line::styled(" SERVER", theme::title()),
            Line::styled(" No data yet. Specs are fetched on connect.", dim()),
        ];
        v.extend(hist_lines.into_iter().map(|(_, l)| l));
        v.truncate(height.max(2));
        return v;
    };
    // Tanpa titik: titik hijau sudah berarti "ada sesi" di header kiri.
    let age = match live {
        Some(_) => Span::styled("live", Style::new().fg(theme::ok())),
        None => Span::styled(fmt_ago(s.fetched_at, now_secs()), dim()),
    };
    // (prioritas, baris): angka kecil = lebih penting.
    let mut out: Vec<(u8, Line<'static>)> = vec![(
        0,
        Line::from(vec![Span::styled(" SERVER  ", theme::title()), age]),
    )];
    if let Some(e) = &s.error {
        out.push((
            0,
            Line::styled(
                format!(" Specs unavailable: {e}"),
                Style::new().fg(theme::warn()),
            ),
        ));
        out.extend(hist_lines);
        return fit_by_priority(out, height);
    }
    let mut os = s.os.clone().unwrap_or_default();
    if let Some(a) = &s.arch {
        os.push_str(&format!(" · {a}"));
    }
    out.push((5, Line::from(vec![label("OS"), Span::raw(os)])));
    let live_cpu = live.and_then(|l| l.cpu_pct.map(|p| (p, l)));
    if let Some((pct, l)) = live_cpu {
        // Live: bar + persen + riwayat; model CPU diganti jumlah core.
        let pct_u = pct.round() as u64;
        let (fill, empty, _) = bar(pct_u, 100, 10);
        // Label 7 + bar 10 + " 100% " 6. Sisa lebar untuk sparkline, lalu
        // jumlah core bila masih muat (sparkline minimal 5 titik).
        let cores = s
            .cores
            .map(|c| format!(" · {}", crate::plural(c as usize, "core", "")));
        let room = width.saturating_sub(23);
        let cores_w = cores.as_ref().map_or(0, |c| c.chars().count());
        let (spark_w, cores) = if room >= cores_w + 5 {
            ((room - cores_w).min(20), cores)
        } else {
            (room.min(20), None)
        };
        let mut spans = vec![
            label("CPU"),
            Span::styled(fill, Style::new().fg(theme::level(pct_u))),
            Span::styled(empty, dim()),
            Span::raw(format!(" {pct_u:>3}% ")),
            Span::styled(
                sparkline(&l.history, spark_w),
                Style::new().fg(theme::level(pct_u)),
            ),
        ];
        if let Some(c) = cores {
            spans.push(Span::styled(c, dim()));
        }
        out.push((1, Line::from(spans)));
        // Satu blok per core, warnanya mengikuti beban core itu.
        if l.core_pct.len() > 1 {
            let room = width.saturating_sub(12);
            let shown = l.core_pct.len().min(room);
            let mut spans = vec![label("Cores")];
            for &p in &l.core_pct[..shown] {
                spans.push(Span::styled(
                    core_block(p).to_string(),
                    Style::new().fg(theme::level(p.round() as u64)),
                ));
            }
            if shown < l.core_pct.len() {
                spans.push(Span::styled(
                    format!(" +{}", l.core_pct.len() - shown),
                    dim(),
                ));
            }
            out.push((5, Line::from(spans)));
        }
    } else if s.cores.is_some() || s.cpu_model.is_some() {
        let mut parts = Vec::new();
        if let Some(c) = s.cores {
            parts.push(crate::plural(c as usize, "core", ""));
        }
        if let Some(m) = &s.cpu_model {
            parts.push(m.clone());
        }
        out.push((
            1,
            Line::from(vec![label("CPU"), Span::raw(parts.join(" · "))]),
        ));
    }
    let usage = |name: &str, used: u64, total: u64| {
        let (fill, empty, pct) = bar(used, total, 10);
        let color = theme::level(pct);
        Line::from(vec![
            label(name),
            Span::styled(fill, Style::new().fg(color)),
            Span::styled(empty, dim()),
            Span::raw(format!(" {}/{} ", fmt_kb(used), fmt_kb(total))),
            Span::styled(format!("{pct}%"), dim()),
        ])
    };
    if let (Some(t), Some(a)) = (s.mem_total, s.mem_avail) {
        let mut line = usage("RAM", t.saturating_sub(a), t);
        // Riwayat RAM di sisa lebar (M39).
        if let Some(l) = live.filter(|l| l.mem_history.len() > 1) {
            let used_w: usize = line.spans.iter().map(|s| s.content.chars().count()).sum();
            let room = width.saturating_sub(used_w + 1).min(20);
            if room >= 5 {
                line.spans.push(Span::styled(
                    format!(" {}", sparkline(&l.mem_history, room)),
                    dim(),
                ));
            }
        }
        out.push((2, line));
    }
    if let (Some(t), Some(u)) = (s.disk_total, s.disk_used) {
        out.push((2, usage("Disk", u, t)));
    }
    // Mount lain selain `/` (M39), maksimal dua baris.
    let extra: Vec<&shelm_core::specs::Mount> = live
        .map(|l| l.mounts.iter().filter(|m| m.path != "/").collect())
        .unwrap_or_default();
    for m in extra.iter().take(2) {
        out.push((6, usage(&mount_label(&m.path), m.used, m.total)));
    }
    // Proses teratas dalam satu baris.
    if let Some(l) = live.filter(|l| !l.procs.is_empty()) {
        let mut text = String::new();
        let room = width.saturating_sub(8);
        for (i, p) in l.procs.iter().enumerate() {
            let pct = format!(" {:.0}%", p.cpu);
            // Nama pertama yang terlalu panjang dipendekkan agar baris tetap ada.
            let name = if i == 0 {
                ellipsize(&p.name, room.saturating_sub(pct.chars().count()))
            } else {
                p.name.clone()
            };
            let item = format!("{name}{pct}");
            let sep = if text.is_empty() { "" } else { " · " };
            if text.chars().count() + sep.chars().count() + item.chars().count() > room {
                break;
            }
            text.push_str(sep);
            text.push_str(&item);
        }
        if !text.is_empty() {
            out.push((3, Line::from(vec![label("Top"), Span::raw(text)])));
        }
    }
    // Jaringan (M47/M51): laju total semua interface selain loopback.
    if let Some((rx, tx)) = live.and_then(|l| l.net_rate) {
        let mut text = format!(
            "↓ {}  ↑ {}",
            crate::fwd_ui::human_rate(rx),
            crate::fwd_ui::human_rate(tx)
        );
        if let Some(l) = live.filter(|l| !l.net_ifaces.is_empty()) {
            let names = l
                .net_ifaces
                .iter()
                .take(3)
                .cloned()
                .collect::<Vec<_>>()
                .join(", ");
            let more = l.net_ifaces.len().saturating_sub(3);
            let names = if more > 0 {
                format!("{names} +{more}")
            } else {
                names
            };
            if text.chars().count() + names.chars().count() + 11 <= width {
                text.push_str(&format!(" · {names}"));
            }
        }
        out.push((4, Line::from(vec![label("Net"), Span::raw(text)])));
    }
    // Riwayat dari disk (M47): 1 jam dan 24 jam, juga saat tidak tersambung.
    out.extend(hist_lines);
    let mut misc = Vec::new();
    if let Some(u) = s.uptime {
        misc.push(format!("up {}", fmt_duration(u)));
    }
    if let Some([a, _, _]) = s.load {
        misc.push(format!("load {a:.2}"));
    }
    if let Some(ip) = &s.ip {
        misc.push(ip.clone());
    }
    if extra.len() > 2 {
        misc.push(crate::plural(extra.len() - 2, "more mount", ""));
    }
    if !misc.is_empty() {
        out.push((7, Line::styled(format!(" {}", misc.join(" · ")), dim())));
    }
    fit_by_priority(out, height)
}

/// Satu baris riwayat: `1h    CPU ▁▂▃… max 40% · RAM ▅▅… max 52%`.
/// Kolom tanpa data berupa spasi. `None` bila jendela itu kosong.
fn history_line(
    name: &str,
    hist: &[shelm_core::metrics::Point],
    now: u32,
    minutes: u32,
    cols: usize,
    width: usize,
) -> Option<Line<'static>> {
    use shelm_core::metrics::summarize;
    // Label 7, lalu per metrik "CPU " + kolom + " max 100%", pemisah " · ".
    let room = width.saturating_sub(7 + 2 * 13 + 3) / 2;
    let both = room >= 6;
    let n = if both {
        cols.min(room)
    } else {
        cols.min(width.saturating_sub(7 + 13))
    };
    if n < 4 {
        return None;
    }
    let s = summarize(hist, now, minutes, n);
    s.cpu_max.or(s.mem_max)?;
    let spark = |v: &[Option<f32>]| -> String {
        const BLOCKS: [char; 8] = ['▁', '▂', '▃', '▄', '▅', '▆', '▇', '█'];
        v.iter()
            .map(|p| match p {
                Some(p) => BLOCKS[((p.clamp(0.0, 100.0) / 100.0 * 7.0).round()) as usize],
                None => ' ',
            })
            .collect()
    };
    let mut spans = vec![Span::styled(format!(" {name:<6}"), dim())];
    let mut metric = |label: &str, vals: &[Option<f32>], max: Option<f32>| {
        let Some(m) = max else { return };
        let m_u = m.round() as u64;
        if spans.len() > 1 {
            spans.push(Span::styled(" · ", dim()));
        }
        spans.push(Span::styled(format!("{label} "), dim()));
        spans.push(Span::styled(
            spark(vals),
            Style::new().fg(theme::level(m_u)),
        ));
        spans.push(Span::styled(format!(" max {m_u}%"), dim()));
    };
    metric("CPU", &s.cpu, s.cpu_max);
    if both {
        metric("RAM", &s.mem, s.mem_max);
    }
    Some(Line::from(spans))
}

/// Label baris mount (maks 5 kolom, agar ada spasi sebelum bar): path
/// pendek apa adanya, path panjang dipotong dari kiri (`…cker`) karena
/// bagian akhirnya yang membedakan.
fn mount_label(path: &str) -> String {
    let n = path.chars().count();
    if n <= 5 {
        return path.to_string();
    }
    let tail: String = path.chars().skip(n - 4).collect();
    format!("…{tail}")
}

/// Blok tinggi-rendah untuk satu core (0–100%).
fn core_block(p: f32) -> char {
    const BLOCKS: [char; 8] = ['▁', '▂', '▃', '▄', '▅', '▆', '▇', '█'];
    BLOCKS[((p.clamp(0.0, 100.0) / 100.0 * 7.0).round()) as usize]
}

/// Ambil baris dengan prioritas terkecil sampai `height`, urutan tetap.
fn fit_by_priority(lines: Vec<(u8, Line<'static>)>, height: usize) -> Vec<Line<'static>> {
    if lines.len() <= height {
        return lines.into_iter().map(|(_, l)| l).collect();
    }
    let mut order: Vec<usize> = (0..lines.len()).collect();
    order.sort_by_key(|&i| (lines[i].0, i));
    let keep: std::collections::HashSet<usize> = order.into_iter().take(height).collect();
    lines
        .into_iter()
        .enumerate()
        .filter(|(i, _)| keep.contains(i))
        .map(|(_, (_, l))| l)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn os_names_are_shortened() {
        assert_eq!(short_os("Ubuntu 24.04.1 LTS"), "Ubuntu 24.04");
        assert_eq!(short_os("Debian GNU/Linux 12 (bookworm)"), "Debian 12");
        assert_eq!(short_os("Alpine Linux v3.24"), "Alpine 3.24");
        assert_eq!(short_os("Linux"), "Linux");
        assert_eq!(short_os("Rocky Linux 9.4 (Blue Onyx)"), "Rocky 9.4");
    }

    fn text(lines: &[Line]) -> Vec<String> {
        lines
            .iter()
            .map(|l| l.spans.iter().map(|s| s.content.as_ref()).collect())
            .collect()
    }

    #[test]
    fn history_and_net_rows() {
        use shelm_core::metrics::Point;
        let specs = HostSpecs {
            os: Some("Debian 12".into()),
            mem_total: Some(4_000_000),
            mem_avail: Some(1_000_000),
            ..Default::default()
        };
        let now = crate::specs_ui::now_minute();
        let hist: Vec<Point> = (0..60u32)
            .map(|i| Point {
                minute: now - 59 + i,
                cpu: Some(if i == 59 { 90.0 } else { 10.0 }),
                mem: Some(50.0),
            })
            .chain([Point {
                minute: now - 600,
                cpu: Some(30.0),
                mem: None,
            }])
            .collect();
        let mut live = LiveState::default();
        live.net_rate = Some((1_572_864.0, 512.0));
        live.net_ifaces = vec!["eth0".into(), "wg0".into()];
        let all = text(&server_lines(Some(&specs), Some(&live), &hist, 80, 20));
        let h1 = all.iter().find(|l| l.starts_with(" 1h")).expect("baris 1h");
        assert!(
            h1.contains("CPU ")
                && h1.contains("max 90%")
                && h1.contains("RAM ")
                && h1.contains("max 50%"),
            "{h1}"
        );
        let h24 = all
            .iter()
            .find(|l| l.starts_with(" 24h"))
            .expect("baris 24h");
        assert!(h24.contains("max 90%"), "{h24}");
        assert!(
            all.iter()
                .any(|l| l == " Net   ↓ 1.5 MB/s  ↑ 512 B/s · eth0, wg0"),
            "{all:#?}"
        );
        // Live dan tinggi terbatas: 24h tetap ada, 1h dibuang lebih dulu.
        let short = text(&server_lines(Some(&specs), Some(&live), &hist, 80, 5));
        assert!(short.iter().any(|l| l.starts_with(" 24h")), "{short:#?}");
        assert!(!short.iter().any(|l| l.starts_with(" 1h")), "{short:#?}");
        // Tanpa riwayat: tidak ada baris 1h / 24h. Sempit: hanya CPU.
        let none = text(&server_lines(Some(&specs), None, &[], 80, 20));
        assert!(
            !none
                .iter()
                .any(|l| l.starts_with(" 1h") || l.starts_with(" 24h"))
        );
        // Tanpa specs: riwayat tetap tampil di bawah pesan "No data yet".
        let nospecs = text(&server_lines(None, None, &hist, 80, 20));
        assert!(nospecs.iter().any(|l| l.starts_with(" 1h")), "{nospecs:#?}");
        let narrow = text(&server_lines(Some(&specs), None, &hist, 30, 20));
        let n1 = narrow
            .iter()
            .find(|l| l.starts_with(" 1h"))
            .expect("baris 1h sempit");
        assert!(n1.contains("CPU") && !n1.contains("RAM"), "{n1}");
    }

    #[test]
    fn server_lines_live_extras_and_priority() {
        use shelm_core::specs::{Mount, Proc};
        let specs = HostSpecs {
            os: Some("Debian 12".into()),
            cores: Some(4),
            mem_total: Some(4_000_000),
            mem_avail: Some(1_000_000),
            disk_total: Some(10_000_000),
            disk_used: Some(5_000_000),
            uptime: Some(3600),
            ..Default::default()
        };
        let mut live = LiveState::default();
        live.cpu_pct = Some(50.0);
        live.core_pct = vec![0.0, 100.0, 50.0, 10.0];
        live.mounts = vec![
            Mount {
                path: "/".into(),
                total: 10,
                used: 5,
            },
            Mount {
                path: "/data".into(),
                total: 100,
                used: 90,
            },
        ];
        live.procs = vec![
            Proc {
                pid: 1,
                cpu: 40.0,
                name: "php-fpm".into(),
            },
            Proc {
                pid: 2,
                cpu: 3.0,
                name: "nginx".into(),
            },
        ];
        live.mem_history.extend([10.0, 20.0, 30.0]);
        let all = text(&server_lines(Some(&specs), Some(&live), &[], 60, 20));
        assert!(all.iter().any(|l| l.starts_with(" Cores ▁█▅▂")), "{all:#?}");
        assert!(all.iter().any(|l| l.starts_with(" /data ")), "{all:#?}");
        assert!(
            all.iter().any(|l| l == " Top   php-fpm 40% · nginx 3%"),
            "{all:#?}"
        );
        assert!(
            all.iter().any(|l| l.starts_with(" RAM") && l.contains('▃')),
            "{all:#?}"
        );
        // Tinggi 5: SERVER, CPU, RAM, Disk, Top (OS, Cores, mount, misc dibuang).
        let few = text(&server_lines(Some(&specs), Some(&live), &[], 60, 5));
        assert_eq!(few.len(), 5);
        assert!(few[0].starts_with(" SERVER"));
        assert!(few[1].starts_with(" CPU"));
        assert!(few[4].starts_with(" Top"));
        // Tanpa live: tampilan lama.
        let cached = text(&server_lines(Some(&specs), None, &[], 60, 20));
        assert!(
            !cached
                .iter()
                .any(|l| l.starts_with(" Cores") || l.starts_with(" Top"))
        );
    }

    #[test]
    fn mount_labels_keep_the_end() {
        assert_eq!(mount_label("/data"), "/data");
        assert_eq!(mount_label("/var/lib/docker"), "…cker");
        assert_eq!(mount_label("/boot/efi"), "…/efi");
    }

    #[test]
    fn ellipsis() {
        assert_eq!(ellipsize("abcdef", 6), "abcdef");
        assert_eq!(ellipsize("abcdefg", 6), "abcde…");
        assert_eq!(ellipsize("abc", 0), "");
    }
}
