//! Tampilan panel samping (M59–M60).

use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};

use super::hosts::ellipsize;
use super::theme;
use super::workspaces::space_symbol;
use super::{accent, dim};
use crate::actions::Action;
use crate::app::App;
use crate::hits::{Hit, line_at};
use crate::side::{SideForm, SideHit};
use crate::ws_ui::WsRow;

type Row = (Line<'static>, Style, SideHit);

/// `teks          kanan` selebar `w`.
fn spread(mut left: Vec<Span<'static>>, right: String, w: usize) -> Line<'static> {
    let used: usize = left.iter().map(Span::width).sum();
    let pad = w.saturating_sub(used + right.chars().count());
    left.push(Span::raw(" ".repeat(pad)));
    left.push(Span::styled(right, dim()));
    Line::from(left)
}

impl App {
    pub(super) fn draw_side(&self, f: &mut Frame, area: Rect) {
        let form = self.side_form();
        if form == SideForm::Hidden {
            return;
        }
        let sep = Style::new().fg(theme::line());
        for y in area.y..area.bottom() {
            f.buffer_mut().set_string(area.right() - 1, y, "│", sep);
        }
        let inner = Rect::new(area.x, area.y, area.width - 1, area.height);
        // Tombol ciut / lebar di baris terakhir.
        let fold = line_at(inner, inner.height - 1);
        let sym = if form == SideForm::Full { "«" } else { "»" };
        let at = Rect::new(fold.right().saturating_sub(2), fold.y, 2, 1);
        f.buffer_mut().set_string(at.x, at.y, sym, dim());
        self.hits.borrow_mut().push(at, Hit::Side(SideHit::Fold));
        let body = Rect::new(inner.x, inner.y, inner.width, inner.height - 1);
        match form {
            SideForm::Rail => self.draw_rail(f, body),
            _ => self.draw_side_full(f, body),
        }
    }

    /// Nomor tiap workspace terbuka, berwarna menurut statusnya.
    fn draw_rail(&self, f: &mut Frame, area: Rect) {
        let rows: Vec<Row> = self
            .spaces
            .iter()
            .enumerate()
            .map(|(i, s)| {
                let (_, color) = space_symbol(self.space_status(s.id));
                let mut st = Style::new().fg(color);
                if s.id == self.space {
                    st = st.add_modifier(Modifier::REVERSED | Modifier::BOLD);
                }
                let text = Span::styled(format!("{:>2}", i + 1), st);
                (Line::from(text), Style::new(), SideHit::Space(s.id))
            })
            .collect();
        self.draw_side_rows(f, "side-rail", rows, area, Some(self.space_index()));
    }

    fn draw_side_full(&self, f: &mut Frame, area: Rect) {
        let w = area.width as usize;
        let head = |t: &'static str| Span::styled(format!(" {t}"), theme::title());
        f.render_widget(Line::from(head("WORKSPACES")), line_at(area, 0));
        let plus = Rect::new(area.right() - 3, area.y, 3, 1);
        f.render_widget(Span::styled(" + ", Style::new().fg(accent())), plus);
        self.hits
            .borrow_mut()
            .push(plus, Hit::Run(Action::NewWorkspace));

        let spaces: Vec<Row> = self
            .workspace_rows()
            .into_iter()
            .map(|r| self.side_workspace(r, w))
            .collect();
        // Workspace memakai paling banyak separuh tinggi; sisanya host.
        let room = area.height.saturating_sub(4);
        let ws_h = (spaces.len() as u16).min((room / 2).max(1));
        let ws_area = Rect::new(area.x, area.y + 1, area.width, ws_h).intersection(area);
        self.draw_side_rows(f, "side-ws", spaces, ws_area, Some(self.space_index()));

        let y = 1 + ws_h;
        let line = "─".repeat(w);
        f.render_widget(
            Span::styled(line, Style::new().fg(theme::line())),
            line_at(area, y),
        );
        f.render_widget(Line::from(head("HOSTS")), line_at(area, y + 1));
        let top = (y + 2).min(area.height);
        let list = Rect::new(area.x, area.y + top, area.width, area.height - top);
        let current = self.current_host();
        let hosts: Vec<Row> = self
            .side_hosts()
            .into_iter()
            .map(|e| {
                let (sym, color) = self.host_status(&e.source);
                // Warna aksen host (M25) dipakai di namanya.
                let name = match e.target.color {
                    Some(c) => Style::new().fg(theme::host_accent(c)),
                    None => Style::new(),
                };
                let line = Line::from(vec![
                    Span::styled(format!(" {sym} "), Style::new().fg(color)),
                    Span::styled(ellipsize(&e.host.name, w.saturating_sub(4)), name),
                ]);
                let bg = if current == Some(&e.source) {
                    Style::new().bg(theme::selection_dim())
                } else {
                    Style::new()
                };
                (line, bg, SideHit::Host(e.source.clone()))
            })
            .collect();
        if hosts.is_empty() {
            f.render_widget(Span::styled(" No hosts yet", dim()), line_at(list, 0));
        }
        self.draw_side_rows(f, "side-hosts", hosts, list, None);
    }

    fn side_workspace(&self, row: WsRow, w: usize) -> Row {
        let name_w = w.saturating_sub(7);
        match row {
            WsRow::Live(id) => {
                let (sym, color) = space_symbol(self.space_status(id));
                let active = id == self.space;
                let (name, bg) = if active {
                    (Style::new().bold(), Style::new().bg(theme::selection()))
                } else {
                    (Style::new(), Style::new())
                };
                let left = vec![
                    Span::styled(format!(" {sym} "), Style::new().fg(color)),
                    Span::styled(ellipsize(self.space_name(id), name_w), name),
                ];
                let n = self.tabs_of(id).len();
                let count = if n > 0 {
                    format!("{n} ")
                } else {
                    String::new()
                };
                (spread(left, count, w), bg, SideHit::Space(id))
            }
            WsRow::Saved(id) => {
                let left = vec![
                    Span::styled(" ○ ", dim()),
                    Span::styled(ellipsize(self.saved_name(&id), name_w), dim()),
                ];
                (
                    spread(left, String::new(), w),
                    Style::new(),
                    SideHit::Saved(id),
                )
            }
        }
    }

    /// Gambar baris mulai dari offset yang tersimpan. `keep` = baris yang
    /// digulirkan ke tampilan saat berubah.
    fn draw_side_rows(
        &self,
        f: &mut Frame,
        name: &'static str,
        rows: Vec<Row>,
        area: Rect,
        keep: Option<usize>,
    ) {
        let mut hits = self.hits.borrow_mut();
        let height = area.height as usize;
        let offset = hits.list_offset(name, rows.len(), height, keep);
        let more = rows.len() > offset + height;
        for (y, (line, bg, hit)) in rows.into_iter().skip(offset).take(height).enumerate() {
            let r = line_at(area, y as u16);
            f.buffer_mut().set_style(r, bg);
            f.render_widget(line, r);
            hits.push(r, Hit::Side(hit));
        }
        // Masih ada baris di atas / bawah.
        let x = area.right().saturating_sub(1);
        if offset > 0 {
            f.buffer_mut().set_string(x, area.y, "▲", dim());
        }
        if more && height > 0 {
            f.buffer_mut().set_string(x, area.bottom() - 1, "▼", dim());
        }
    }
}
