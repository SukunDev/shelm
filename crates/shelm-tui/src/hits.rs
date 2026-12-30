//! Peta klik (M53): area layar yang bisa diklik beserta aksinya.
//!
//! Diisi saat menggambar dan dibaca saat event mouse, sama dengan
//! [`crate::host_grid::HostGridGeom`]. Aksi memakai jalur yang sudah ada:
//! `Run` ke tabel aksi dan `Key` ke penanganan tombol, sehingga klik pada
//! sebuah hint selalu sama dengan menekan tombolnya.

use std::cell::RefCell;
use std::collections::HashMap;
use std::ops::Range;
use std::time::Duration;

use crossterm::event::{KeyCode, KeyEvent, MouseButton, MouseEvent, MouseEventKind};
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::text::{Line, Span};
use ratatui::widgets::{List, ListState, Paragraph, Wrap};
use tokio::time::Instant;

use crate::actions::Action;
use crate::app::{App, Modal};
use crate::form::Form;
use crate::layout::PaneId;
use crate::manage::{ManageKind, Manager};
use crate::side::{SideForm, SideHit};
use crate::ui::fit_hints;
use crate::wizard::Field;

/// Klik berulang di titik yang sama selama jendela ini diabaikan, agar klik
/// ganda pada "close pane" tidak menutup dua pane.
const REPEAT_CLICK: Duration = Duration::from_millis(400);
/// Baris per langkah roda mouse di daftar.
const WHEEL: usize = 3;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Hit {
    /// Tab sesi (indeks global di `App.tabs`).
    Tab(usize),
    /// Aksi dari tabel aksi; tidak bergantung pada tombol yang diatur user.
    Run(Action),
    /// Tombol yang dikirim ke prompt, dialog, wizard, atau view aktif.
    Key(KeyEvent),
    /// Tombol untuk pane tertentu; pane itu difokus lebih dulu.
    PaneKey(PaneId, KeyEvent),
    /// Baris daftar di dialog teratas.
    Row(usize),
    /// Baris daftar di pane hasil snippet.
    PaneRow(PaneId, usize),
    /// Field form, form variabel, atau dialog password teratas.
    Field(usize),
    /// Tab di dialog kelola (grup, identitas, keychain).
    Manage(ManageKind),
    /// Field teks atau judul daftar pilihan di wizard.
    WizField(Field),
    /// Satu pilihan di wizard.
    WizPick(Field, usize),
    /// Baris atau tombol di panel samping.
    Side(SideHit),
    /// Bisa diklik, tetapi kliknya ditangani pemilik areanya (kartu host, chip
    /// filter, baris SFTP). Hanya untuk sorotan hover.
    Hover,
    /// Bukan target: menahan klik agar tidak tembus ke lapisan di bawahnya.
    Block,
}

struct Area {
    rect: Rect,
    hit: Hit,
    /// Bagian dari konfirmasi (lihat [`HitLine::guard`]).
    guarded: bool,
}

/// Dipegang `App` dan diisi dari kode tampilan yang hanya punya `&App`.
pub type Hits = RefCell<HitMap>;

#[derive(Default)]
pub struct HitMap {
    areas: Vec<Area>,
    /// Ada dialog atau wizard di frame ini.
    layered: bool,
    /// Pane yang sedang digambar: `Key` / `Row` menjadi milik pane ini.
    pane: Option<PaneId>,
    /// Konfirmasi yang tampil: teksnya dan kapan pertama kali digambar.
    confirm: Option<(String, Instant)>,
    confirm_seen: bool,
    /// Offset gulir tiap daftar dari frame sebelumnya, agar daftar tidak
    /// melompat saat baris dipilih dengan mouse.
    offsets: HashMap<&'static str, usize>,
    /// Baris yang terakhir dibawa ke tampilan, per daftar.
    kept: HashMap<&'static str, usize>,
}

impl HitMap {
    /// Mulai frame baru. Offset dan waktu konfirmasi tetap diingat.
    pub fn begin(&mut self) {
        self.areas.clear();
        self.layered = false;
        self.pane = None;
        self.confirm_seen = false;
    }

    pub fn end(&mut self) {
        if !self.confirm_seen {
            self.confirm = None;
        }
    }

    /// Offset gulir daftar tanpa pilihan (panel samping). `keep` dibawa ke
    /// tampilan hanya saat berubah, sehingga roda tetap bisa menggulir.
    pub fn list_offset(
        &mut self,
        name: &'static str,
        len: usize,
        height: usize,
        keep: Option<usize>,
    ) -> usize {
        let mut off = self.offsets.get(name).copied().unwrap_or(0);
        if let Some(k) = keep
            && self.kept.insert(name, k) != Some(k)
        {
            off = off.clamp((k + 1).saturating_sub(height), k);
        }
        let off = off.min(len.saturating_sub(height));
        self.offsets.insert(name, off);
        off
    }

    fn scroll_list(&mut self, name: &'static str, down: bool) {
        let off = self.offsets.entry(name).or_default();
        *off = if down {
            *off + WHEEL
        } else {
            off.saturating_sub(WHEEL)
        };
    }

    /// Mulai lapisan baru: yang sudah terdaftar tidak bisa diklik lagi.
    pub fn layer(&mut self, screen: Rect) {
        self.layered = true;
        self.pane = None;
        self.push(screen, Hit::Block);
    }

    pub fn layered(&self) -> bool {
        self.layered
    }

    pub fn set_pane(&mut self, id: Option<PaneId>) {
        self.pane = id;
    }

    pub fn push(&mut self, r: Rect, hit: Hit) {
        self.push_area(r, hit, false);
    }

    fn push_area(&mut self, rect: Rect, hit: Hit, guarded: bool) {
        if rect.is_empty() {
            return;
        }
        let hit = match (self.pane, hit) {
            (Some(id), Hit::Key(k)) => Hit::PaneKey(id, k),
            (Some(id), Hit::Row(i)) => Hit::PaneRow(id, i),
            (_, h) => h,
        };
        self.areas.push(Area { rect, hit, guarded });
    }

    fn area_at(&self, x: u16, y: u16) -> Option<&Area> {
        self.areas
            .iter()
            .rev()
            .find(|a| a.rect.contains((x, y).into()))
    }

    /// Yang digambar terakhir berada paling atas.
    pub fn at(&self, x: u16, y: u16) -> Option<&Hit> {
        self.area_at(x, y).map(|a| &a.hit)
    }

    /// Area yang disorot bila kursor ada di `(x, y)`. Area selayar ("klik di
    /// mana pun untuk menutup") bukan target yang bisa ditunjuk.
    pub fn hover_rect(&self, x: u16, y: u16) -> Option<Rect> {
        let a = self.area_at(x, y)?;
        match a.hit {
            Hit::Block => None,
            Hit::Key(_) if a.rect.height > 1 => None,
            _ => Some(a.rect),
        }
    }

    /// Titik ini tombol konfirmasi yang baru saja muncul.
    fn too_soon(&self, x: u16, y: u16, now: Instant) -> bool {
        self.area_at(x, y).is_some_and(|a| a.guarded)
            && self
                .confirm
                .as_ref()
                .is_some_and(|(_, since)| now.duration_since(*since) < REPEAT_CLICK)
    }

    fn see_confirm(&mut self, token: String) {
        self.confirm_seen = true;
        if self.confirm.as_ref().is_none_or(|(t, _)| *t != token) {
            self.confirm = Some((token, Instant::now()));
        }
    }
}

/// Gambar daftar (tiap item satu baris) dan daftarkan barisnya. `name`
/// membedakan offset gulir antar daftar.
pub fn draw_list(
    f: &mut Frame,
    hits: &Hits,
    name: &'static str,
    list: List,
    area: Rect,
    len: usize,
    selected: usize,
) {
    let mut map = hits.borrow_mut();
    let height = area.height as usize;
    // Daftar yang menyusut (mis. karena filter) tetap mengisi areanya.
    let prev = map.offsets.get(name).copied().unwrap_or(0);
    let offset = prev.min(len.saturating_sub(height));
    let mut state = ListState::default()
        .with_offset(offset)
        .with_selected((len > 0).then(|| selected.min(len - 1)));
    f.render_stateful_widget(list, area, &mut state);
    map.offsets.insert(name, state.offset());
    for (y, i) in (state.offset()..len).take(height).enumerate() {
        map.push(line_at(area, y as u16), Hit::Row(i));
    }
}

/// Baris ke-`i` dari `area`; kosong bila di luar area.
pub fn line_at(area: Rect, i: u16) -> Rect {
    if i >= area.height {
        return Rect::new(area.x, area.y, 0, 0);
    }
    Rect::new(area.x, area.y + i, area.width, 1)
}

/// Satu baris teks yang sebagian span-nya bisa diklik.
#[derive(Debug, Default)]
pub struct HitLine {
    pub spans: Vec<Span<'static>>,
    hits: Vec<(Range<usize>, Hit)>,
    guard: Option<String>,
}

impl From<Vec<Span<'static>>> for HitLine {
    fn from(spans: Vec<Span<'static>>) -> Self {
        Self {
            spans,
            ..Default::default()
        }
    }
}

impl From<Span<'static>> for HitLine {
    fn from(s: Span<'static>) -> Self {
        vec![s].into()
    }
}

impl HitLine {
    pub fn push(&mut self, s: Span<'static>) {
        self.spans.push(s);
    }

    /// Tambah span yang bersama-sama menjadi satu area klik.
    pub fn push_hit(&mut self, s: impl IntoIterator<Item = Span<'static>>, hit: Option<Hit>) {
        let start = self.spans.len();
        self.spans.extend(s);
        if let Some(h) = hit {
            self.hits.push((start..self.spans.len(), h));
        }
    }

    pub fn append(&mut self, other: HitLine) {
        let off = self.spans.len();
        self.spans.extend(other.spans);
        self.hits.extend(
            other
                .hits
                .into_iter()
                .map(|(r, h)| (r.start + off..r.end + off, h)),
        );
    }

    pub fn width(&self) -> usize {
        self.spans.iter().map(Span::width).sum()
    }

    /// Tandai sebagai konfirmasi: tombolnya baru bisa diklik sesaat setelah
    /// tampil, agar klik ganda pada pemicunya (atau prompt yang mendadak
    /// muncul di bawah kursor) tidak langsung menyetujui. `token` membedakan
    /// konfirmasi yang muncul berurutan.
    pub fn guard(mut self, token: String) -> Self {
        self.guard = Some(token);
        self
    }

    /// Gambar rata kiri di baris pertama `area`; item yang tidak muat dibuang
    /// utuh dari kanan.
    pub fn draw(mut self, f: &mut Frame, area: Rect, hits: &Hits) {
        let area = line_at(area, 0);
        self.spans = fit_hints(Line::from(self.spans), area.width).spans;
        let line = self.register(area, &mut hits.borrow_mut());
        f.render_widget(Paragraph::new(line), area);
    }

    /// Gambar di tengah. Bila lebih lebar dari `area`, teksnya dibungkus ke
    /// baris berikutnya dan tidak bisa diklik.
    pub fn draw_centered(self, f: &mut Frame, area: Rect, hits: &Hits) {
        let w = self.width() as u16;
        if w > area.width {
            let text = Paragraph::new(Line::from(self.spans));
            f.render_widget(text.centered().wrap(Wrap { trim: true }), area);
            return;
        }
        let mut row = line_at(area, 0);
        row.x += row.width / 2 - w / 2;
        row.width = w.min(row.width);
        self.draw(f, row, hits);
    }

    /// Daftarkan area klik untuk baris yang digambar rata kiri di `area`, lalu
    /// kembalikan barisnya. `spans` boleh sudah dipotong dari kanan; item yang
    /// terbuang atau di luar `area` tidak didaftarkan.
    pub fn register(self, area: Rect, map: &mut HitMap) -> Line<'static> {
        let mut x = vec![0usize];
        for s in &self.spans {
            x.push(x[x.len() - 1] + s.width());
        }
        let guarded = self.guard.is_some();
        if let Some(token) = self.guard {
            map.see_confirm(token);
        }
        for (r, hit) in self.hits {
            if r.end > self.spans.len() {
                continue;
            }
            let from = x[r.start].min(area.width as usize) as u16;
            let to = x[r.end].min(area.width as usize) as u16;
            map.push_area(Rect::new(area.x + from, area.y, to - from, 1), hit, guarded);
        }
        Line::from(self.spans)
    }
}

impl App {
    /// Kursor pindah ke `(x, y)`. `true` bila yang disorot berubah, sehingga
    /// gerakan di dalam satu target (atau di atas terminal) tidak memicu
    /// gambar ulang.
    pub(crate) fn hover_to(&mut self, x: u16, y: u16) -> bool {
        let map = self.hits.borrow();
        let old = self.hover.and_then(|(x, y)| map.hover_rect(x, y));
        self.hover = Some((x, y));
        old != map.hover_rect(x, y)
    }

    /// Klik dan roda pada area di peta klik. `true` bila event dipakai.
    pub(crate) fn hit_mouse(&mut self, m: &MouseEvent) -> bool {
        // Drag yang sedang berjalan tetap milik pemisah / seleksi.
        match m.kind {
            MouseEventKind::Down(b) => self.hit_down(b, m.column, m.row),
            MouseEventKind::ScrollUp => self.hit_wheel(false, m.column, m.row),
            MouseEventKind::ScrollDown => self.hit_wheel(true, m.column, m.row),
            _ => false,
        }
    }

    fn hit_wheel(&mut self, down: bool, x: u16, y: u16) -> bool {
        let code = if down { KeyCode::Down } else { KeyCode::Up };
        let hit = self.hits.borrow().at(x, y).cloned();
        match hit {
            Some(Hit::Row(_)) => {
                for _ in 0..WHEEL {
                    self.on_key(KeyEvent::from(code));
                }
            }
            Some(Hit::PaneRow(id, _)) => self.pane_hit_key(id, KeyEvent::from(code)),
            Some(Hit::Side(h)) => {
                let name = match h {
                    SideHit::Host(_) => "side-hosts",
                    _ if self.side_form() == SideForm::Rail => "side-rail",
                    _ => "side-ws",
                };
                self.hits.borrow_mut().scroll_list(name, down);
            }
            Some(Hit::WizPick(field, _)) => {
                let c = self.wizard_choices();
                if let Some(w) = &mut self.wizard {
                    w.scroll_choice(field, down, &c);
                }
            }
            _ if y == 0
                && x >= self.main_area().x
                && self.last_tab < self.tabs.len()
                && !self.hits.borrow().layered() =>
            {
                self.copy = None;
                self.cycle(if down { 1 } else { -1 });
            }
            _ => return false,
        }
        true
    }

    fn hit_down(&mut self, button: MouseButton, x: u16, y: u16) -> bool {
        let now = Instant::now();
        let hit = {
            let map = self.hits.borrow();
            let Some(hit) = map.at(x, y).cloned() else {
                return false;
            };
            if hit == Hit::Hover {
                return false;
            }
            if map.too_soon(x, y, now) {
                return true;
            }
            hit
        };
        if button == MouseButton::Right
            && let Hit::Tab(i) = hit
        {
            self.open_tab_menu(i, (x, y));
            return true;
        }
        if button == MouseButton::Right
            && let Hit::Side(h) = hit
        {
            self.prefix.disarm();
            self.side_menu(h, (x, y));
            return true;
        }
        // Tombol mouse apa pun di luar menu klik kanan menutupnya.
        if let (Some(Modal::Menu(_)), Hit::Key(k)) = (&self.modal, &hit) {
            let k = *k;
            self.on_key(k);
            return true;
        }
        match (button, &hit) {
            (MouseButton::Left, _) | (MouseButton::Middle, Hit::Tab(_)) => {}
            _ => return true,
        }
        let recent = |t: Instant| now.duration_since(t) < REPEAT_CLICK;
        // Baris daftar: klik kedua berarti klik ganda, bukan pengulangan.
        if let Hit::Row(i) = hit {
            let double = self
                .row_click
                .take()
                .is_some_and(|(t, j)| j == i && recent(t));
            self.hit_click = Some((now, (x, y)));
            self.click_row(i, double, now);
            return true;
        }
        let repeat = self
            .hit_click
            .is_some_and(|(t, p)| p == (x, y) && recent(t));
        self.hit_click = Some((now, (x, y)));
        if repeat {
            return true;
        }
        self.prefix.disarm();
        match hit {
            Hit::Tab(i) if button == MouseButton::Middle => {
                self.copy = None;
                self.close_tab(i);
            }
            Hit::Tab(i) => {
                self.copy = None;
                self.show_tab(i);
            }
            Hit::Run(a) => {
                self.copy = None;
                self.run_action(a);
            }
            Hit::Key(k) => self.on_key(k),
            Hit::PaneKey(id, k) => self.pane_hit_key(id, k),
            Hit::PaneRow(id, i) => {
                self.focus_pane(id);
                self.select_snippet_host(id, i);
            }
            Hit::Field(i) => self.focus_field(i),
            Hit::Manage(kind) => self.open_manager(kind),
            Hit::WizField(field) => {
                if let Some(w) = &mut self.wizard {
                    w.focus = field;
                }
            }
            Hit::WizPick(field, i) => {
                let c = self.wizard_choices();
                if let Some(w) = &mut self.wizard {
                    w.pick(field, i, &c);
                }
            }
            Hit::Side(h) => self.side_click(h),
            Hit::Row(_) | Hit::Hover | Hit::Block => {}
        }
        true
    }

    /// Kirim tombol ke pane `id`, seolah pane itu sedang difokus.
    fn pane_hit_key(&mut self, id: PaneId, k: KeyEvent) {
        self.copy = None;
        self.focus_pane(id);
        self.on_key(k);
    }

    /// Klik baris daftar di dialog teratas: pilih; klik ganda = `Enter`.
    /// Palette dan menu langsung menjalankan, daftar bercentang mengubah centangnya.
    fn click_row(&mut self, i: usize, double: bool, now: Instant) {
        let enter = KeyEvent::from(KeyCode::Enter);
        let space = KeyEvent::from(KeyCode::Char(' '));
        match &mut self.modal {
            Some(Modal::Palette(p)) => {
                p.selected = i;
                return self.on_key(enter);
            }
            Some(Modal::Menu(m)) => {
                m.selected = i;
                return self.on_key(enter);
            }
            Some(Modal::Import(d)) => {
                d.selected = i;
                if !double {
                    self.on_key(space);
                }
                // `Space` maju satu baris; dengan mouse pilihan tetap di sini.
                if let Some(Modal::Import(d)) = &mut self.modal {
                    d.selected = i;
                }
                self.row_click = Some((now, i));
                return;
            }
            Some(Modal::Snippets(p)) if p.picker.is_some() => {
                if let Some(pk) = &mut p.picker {
                    pk.selected = i;
                }
                if !double {
                    self.on_key(space);
                }
                if let Some(Modal::Snippets(p)) = &mut self.modal
                    && let Some(pk) = &mut p.picker
                {
                    pk.selected = i;
                }
                self.row_click = Some((now, i));
                return;
            }
            Some(Modal::Snippets(p)) => {
                p.filtering = false;
                p.selected = i;
            }
            Some(Modal::History(p)) => p.selected = i,
            Some(Modal::Forwards(p)) => p.selected = i,
            Some(Modal::Workspaces(p)) => p.selected = i,
            Some(Modal::Manager(m)) => m.selected = i,
            _ => return,
        }
        if double {
            self.on_key(enter);
        } else {
            self.row_click = Some((now, i));
        }
    }

    fn focus_field(&mut self, i: usize) {
        let focus = |f: &mut Form| f.focus = i.min(f.fields.len().saturating_sub(1));
        match &mut self.modal {
            Some(Modal::Form(f)) => focus(f),
            Some(Modal::Manager(Manager { form: Some(f), .. })) => focus(f),
            Some(Modal::Forwards(p)) => p.form.iter_mut().for_each(focus),
            Some(Modal::Workspaces(p)) => p.form.iter_mut().for_each(focus),
            Some(Modal::Snippets(p)) => match (&mut p.form, &mut p.vars) {
                (Some(f), _) => focus(f),
                (None, Some(v)) => v.focus = i.min(v.inputs.len().saturating_sub(1)),
                _ => {}
            },
            Some(Modal::VaultPassword(m)) => m.focus = i.min(2),
            Some(Modal::Vault(m)) if m.create => m.focus = i.min(1),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::View;
    use crate::tabs::{Pane, PaneKind, Tab};
    use crossterm::event::{Event, KeyCode, KeyModifiers};
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;

    const W: u16 = 120;
    const H: u16 = 30;

    struct Ui {
        app: App,
        term: Terminal<TestBackend>,
        _dir: tempfile::TempDir,
    }

    const LEFT: MouseEventKind = MouseEventKind::Down(MouseButton::Left);

    impl Ui {
        /// Baris pertama yang memuat `text`.
        fn row_of(&self, text: &str) -> u16 {
            let buf = self.term.backend().buffer();
            (0..H)
                .find(|y| {
                    let line: String = (0..W).map(|x| buf[(x, *y)].symbol()).collect();
                    line.contains(text)
                })
                .unwrap_or_else(|| panic!("{text:?} tidak tampil"))
        }

        fn shows(&self, text: &str) -> bool {
            let buf = self.term.backend().buffer();
            (0..H).any(|y| {
                let line: String = (0..W).map(|x| buf[(x, y)].symbol()).collect();
                line.contains(text)
            })
        }

        fn press(&mut self, text: &str) {
            self.click(text, self.row_of(text));
        }

        fn key(&mut self, code: KeyCode) {
            self.app.on_key(KeyEvent::from(code));
            self.draw();
        }

        fn new(settings: &str, tabs: usize) -> Self {
            let dir = tempfile::tempdir().unwrap();
            let p = |s: &str| dir.path().join(s);
            let paths = shelm_core::Paths {
                config_dir: p("config"),
                data_dir: p("data"),
                state_dir: p("state"),
            };
            for d in [&paths.config_dir, &paths.data_dir, &paths.state_dir] {
                std::fs::create_dir_all(d).unwrap();
            }
            std::fs::write(
                paths.hosts_file(),
                "[hosts.web]\nname = \"web\"\naddress = \"192.0.2.1\"\nuser = \"u\"\n\
                 [hosts.db]\nname = \"db\"\naddress = \"192.0.2.2\"\nuser = \"u\"\n",
            )
            .unwrap();
            std::fs::write(paths.settings_file(), settings).unwrap();
            let mut app = App::new(paths, (W, H)).unwrap();
            app.flash = None;
            for i in 0..tabs {
                let e = app.list.entries[i % 2].clone();
                app.last_tab = 0;
                app.next_id = tabs as u64 + 1;
                app.add_tab(Tab::new(Pane::new(i as u64 + 1, &e, PaneKind::Terminal)));
            }
            let term = Terminal::new(TestBackend::new(W, H)).unwrap();
            let mut ui = Self {
                app,
                term,
                _dir: dir,
            };
            ui.draw();
            ui
        }

        fn draw(&mut self) {
            self.term.draw(|f| self.app.draw(f)).unwrap();
        }

        /// Kolom awal `text` di baris `y`.
        fn find(&self, text: &str, y: u16) -> u16 {
            let buf = self.term.backend().buffer();
            let want: Vec<String> = text.chars().map(String::from).collect();
            (0..W)
                .find(|x| {
                    want.iter().enumerate().all(|(i, c)| {
                        buf.cell((x + i as u16, y))
                            .is_some_and(|cell| cell.symbol() == c)
                    })
                })
                .unwrap_or_else(|| panic!("{text:?} tidak ada di baris {y}"))
        }

        fn mouse(&mut self, kind: MouseEventKind, x: u16, y: u16) {
            self.app.on_event(Event::Mouse(MouseEvent {
                kind,
                column: x,
                row: y,
                modifiers: KeyModifiers::NONE,
            }));
            self.draw();
        }

        fn click(&mut self, text: &str, y: u16) {
            let x = self.find(text, y);
            self.mouse(MouseEventKind::Down(MouseButton::Left), x, y);
        }
    }

    #[test]
    fn last_drawn_wins() {
        let mut m = HitMap::default();
        m.push(Rect::new(0, 0, 10, 2), Hit::Tab(0));
        m.push(Rect::new(2, 0, 3, 1), Hit::Tab(1));
        m.push(Rect::new(4, 0, 0, 1), Hit::Tab(2));
        assert_eq!(m.at(4, 0), Some(&Hit::Tab(1)));
        assert_eq!(m.at(5, 0), Some(&Hit::Tab(0)));
        assert_eq!(m.at(10, 0), None);
    }

    #[test]
    fn line_areas_follow_width_and_clipping() {
        let line = || {
            let mut l = HitLine::default();
            l.push(Span::raw("日本 ")); // lebar 5
            l.push_hit([Span::raw("ab"), Span::raw("cd")], Some(Hit::Tab(0)));
            let mut tail = HitLine::default();
            tail.push_hit([Span::raw("efgh")], Some(Hit::Tab(1)));
            l.append(tail);
            l
        };
        let mut m = HitMap::default();
        line().register(Rect::new(10, 3, 11, 1), &mut m);
        assert_eq!(m.at(14, 3), None);
        assert_eq!(m.at(15, 3), Some(&Hit::Tab(0)));
        assert_eq!(m.at(18, 3), Some(&Hit::Tab(0)));
        assert_eq!(m.at(20, 3), Some(&Hit::Tab(1)));
        assert_eq!(m.at(21, 3), None);
        // Item yang spannya sudah dibuang tidak bisa diklik.
        let mut l = line();
        l.spans.truncate(3);
        let mut m = HitMap::default();
        l.register(Rect::new(0, 0, 80, 1), &mut m);
        assert_eq!(m.at(6, 0), Some(&Hit::Tab(0)));
        assert_eq!(m.at(10, 0), None);
    }

    #[tokio::test]
    async fn tabs_switch_close_and_scroll() {
        let mut ui = Ui::new("", 3);
        ui.click("2:", 0);
        assert_eq!(ui.app.view, View::Tab(1));
        // Klik tengah menutup tab lain tanpa pindah dari tab yang dilihat.
        let x = ui.find("1:", 0);
        ui.mouse(MouseEventKind::Down(MouseButton::Middle), x, 0);
        assert_eq!(ui.app.tabs.len(), 2);
        assert_eq!(ui.app.view, View::Tab(0));
        assert_eq!(ui.app.tabs[0].focus, 2);
        // Klik tengah kedua yang beruntun tidak menutup tab berikutnya.
        ui.mouse(MouseEventKind::Down(MouseButton::Middle), x, 0);
        assert_eq!(ui.app.tabs.len(), 2);
        ui.mouse(MouseEventKind::ScrollDown, 60, 0);
        assert_eq!(ui.app.view, View::Tab(1));
        ui.click("Hosts", 0);
        assert_eq!(ui.app.view, View::Hosts);
    }

    #[tokio::test]
    async fn status_hints_run_their_action() {
        let mut ui = Ui::new("", 1);
        ui.click("search", H - 1);
        assert!(ui.app.searching);
        ui.click("cancel", H - 1);
        assert!(!ui.app.searching);
        ui.app.hit_click = None;
        ui.click("help", H - 1);
        assert!(matches!(ui.app.modal, Some(Modal::Help)));
    }

    #[tokio::test]
    async fn hints_follow_custom_keys_and_disarm_prefix() {
        let mut ui = Ui::new("[keys.hosts]\nsearch = \"F5\"\n", 1);
        ui.click("F5", H - 1);
        assert!(ui.app.searching);
        ui.app.on_key(KeyEvent::from(KeyCode::Esc));
        ui.app
            .on_key(KeyEvent::new(KeyCode::Char('a'), KeyModifiers::CONTROL));
        ui.app.hit_click = None;
        ui.draw();
        assert!(ui.app.prefix.is_armed());
        ui.click("1:", 0);
        assert!(!ui.app.prefix.is_armed());
        assert_eq!(ui.app.view, View::Tab(0));
    }

    #[tokio::test]
    async fn double_click_on_close_pane_closes_one() {
        let mut ui = Ui::new("", 2);
        ui.click("1:", 0);
        let x = ui.find("close pane", H - 1);
        let down = MouseEventKind::Down(MouseButton::Left);
        ui.mouse(down, x, H - 1);
        ui.mouse(down, x, H - 1);
        assert_eq!(ui.app.tabs.len(), 1);
    }

    #[tokio::test]
    async fn overlays_block_clicks_below() {
        let mut ui = Ui::new("", 1);
        let (i, r) = ui.app.host_grid.borrow().cards[1];
        let down = MouseEventKind::Down(MouseButton::Left);
        let before = ui.app.list.selected_index();
        assert_ne!(before, i);
        ui.app.open_wizard();
        ui.draw();
        ui.mouse(down, r.x + 1, r.y + 1);
        ui.mouse(down, r.x + 1, r.y + 1);
        ui.mouse(down, 20, 0);
        assert_eq!(ui.app.list.selected_index(), before);
        assert_eq!((ui.app.tabs.len(), ui.app.view), (1, View::Hosts));
        // Tanpa wizard, klik yang sama memilih kartu.
        ui.app.wizard = None;
        ui.draw();
        ui.mouse(down, r.x + 1, r.y + 1);
        assert_eq!(ui.app.list.selected_index(), i);
    }
    /// Tunggu sampai klik berikutnya tidak dianggap pengulangan.
    async fn settle() {
        tokio::time::sleep(REPEAT_CLICK + Duration::from_millis(20)).await;
    }

    fn with_snippets(ui: &mut Ui, n: usize) {
        for i in 0..n {
            let sn = shelm_core::Snippet {
                name: format!("snip-{i:02}"),
                script: if i == 0 { "rm -rf /tmp/x" } else { "uptime" }.into(),
                ..Default::default()
            };
            ui.app.snippets.snippets.insert(format!("s{i:02}"), sn);
        }
    }

    fn snip(ui: &Ui) -> &crate::snip_ui::SnipPanel {
        match &ui.app.modal {
            Some(Modal::Snippets(p)) => p,
            _ => panic!("panel snippet tidak terbuka"),
        }
    }

    #[tokio::test]
    async fn new_confirmation_ignores_early_clicks() {
        let mut ui = Ui::new("", 0);
        ui.key(KeyCode::Char('d'));
        let n = ui.app.file.hosts.len();
        ui.press("yes");
        assert!(ui.app.modal.is_some(), "klik terlalu cepat harus diabaikan");
        settle().await;
        ui.press("yes");
        assert!(ui.app.modal.is_none());
        assert_eq!(ui.app.file.hosts.len(), n - 1);
    }

    #[tokio::test]
    async fn form_fields_and_buttons() {
        let mut ui = Ui::new("", 0);
        ui.key(KeyCode::Char('e'));
        let focus = |ui: &Ui| match &ui.app.modal {
            Some(Modal::Form(f)) => f.labels[f.focus].to_string(),
            _ => panic!("form tidak terbuka"),
        };
        ui.press("Tags");
        assert_eq!(focus(&ui), "Tags");
        // Di luar dialog: tidak menutup dan tidak menyentuh kartu.
        ui.mouse(LEFT, 0, 5);
        assert_eq!(focus(&ui), "Tags");
        ui.press("cancel");
        assert!(ui.app.modal.is_none());
    }

    #[tokio::test]
    async fn list_click_matches_scrolled_rows() {
        let mut ui = Ui::new("", 0);
        with_snippets(&mut ui, 40);
        ui.key(KeyCode::Char('X'));
        let y = ui.row_of("snip-03");
        for _ in 0..8 {
            ui.mouse(MouseEventKind::ScrollDown, 40, y);
        }
        assert_eq!(snip(&ui).selected, 24);
        assert!(!ui.shows("snip-03"));
        // Klik baris di tengah: tepat baris itu, tanpa daftar melompat.
        let y = ui.row_of("snip-20");
        ui.press("snip-20");
        assert_eq!(snip(&ui).selected, 20);
        assert_eq!(ui.row_of("snip-20"), y);
        // Klik kedua = Enter: pemilih host terbuka.
        ui.press("snip-20");
        assert!(snip(&ui).picker.is_some());
        let checked = |ui: &Ui| snip(ui).picker.as_ref().unwrap().checked.len();
        // Host terpilih di daftar (db) sudah tercentang.
        assert_eq!(checked(&ui), 1);
        ui.press("] web");
        assert_eq!(checked(&ui), 2);
        settle().await;
        ui.press("] web");
        assert_eq!(checked(&ui), 1);
    }

    #[tokio::test]
    async fn risky_snippet_needs_a_deliberate_click() {
        let mut ui = Ui::new("", 1);
        with_snippets(&mut ui, 3);
        ui.app.view = View::Tab(0);
        ui.app.run_action(Action::Snippets);
        // Seolah tab ini punya sesi hidup.
        if let Some(Modal::Snippets(p)) = &mut ui.app.modal {
            p.in_tab = true;
        }
        ui.draw();
        ui.press("snip-00");
        ui.press("snip-00");
        assert!(snip(&ui).confirm_run.is_some());
        // Klik ketiga di baris yang sama, dan klik dini di "yes".
        ui.press("snip-00");
        ui.press("yes");
        assert!(snip(&ui).confirm_run.is_some());
        settle().await;
        ui.mouse(MouseEventKind::ScrollDown, 40, ui.row_of("snip-01"));
        assert!(snip(&ui).confirm_run.is_some());
        ui.press("cancel");
        assert!(snip(&ui).confirm_run.is_none());
    }

    #[tokio::test]
    async fn palette_runs_on_one_click() {
        let mut ui = Ui::new("", 0);
        ui.key(KeyCode::Char(':'));
        for c in "connection history".chars() {
            ui.key(KeyCode::Char(c));
        }
        let y = ui.row_of("Connection history");
        ui.click("Connection history", y);
        assert!(matches!(ui.app.modal, Some(Modal::History(_))));
    }

    #[tokio::test]
    async fn wizard_choices_and_steps() {
        let mut ui = Ui::new("", 0);
        ui.key(KeyCode::Char('n'));
        ui.press("Address ");
        for c in "192.0.2.7".chars() {
            ui.key(KeyCode::Char(c));
        }
        assert_eq!(ui.app.wizard.as_ref().unwrap().address.text(), "192.0.2.7");
        ui.press("next");
        ui.press("Local key file");
        let w = ui.app.wizard.as_ref().unwrap();
        assert_eq!((w.step, w.method, w.focus), (1, 3, Field::Method));
        ui.press("Key file ");
        assert_eq!(ui.app.wizard.as_ref().unwrap().focus, Field::KeyPath);
        ui.mouse(MouseEventKind::ScrollUp, 40, ui.row_of("Generate new key"));
        let w = ui.app.wizard.as_ref().unwrap();
        assert_eq!((w.method, w.focus), (2, Field::Method));
        ui.press("back");
        assert_eq!(ui.app.wizard.as_ref().unwrap().step, 0);
    }

    #[tokio::test]
    async fn manager_tabs_and_help() {
        let mut ui = Ui::new("", 0);
        ui.app.open_manager(ManageKind::Groups);
        ui.draw();
        ui.press("Keychain");
        assert!(matches!(&ui.app.modal, Some(Modal::Manager(m)) if m.kind == ManageKind::Keys));
        ui.app.modal = Some(Modal::Help);
        ui.draw();
        ui.mouse(LEFT, 1, 1);
        assert!(ui.app.modal.is_none());
    }

    #[tokio::test]
    async fn pane_buttons_focus_their_pane() {
        let mut ui = Ui::new("", 1);
        let e = ui.app.list.entries[1].clone();
        let tab = &mut ui.app.tabs[0];
        tab.panes.push(Pane::new(9, &e, PaneKind::Terminal));
        tab.layout.split(1, crate::layout::SplitDir::Vertical, 9);
        tab.panes[1].state = crate::tabs::PaneState::Ended {
            msg: "gone".into(),
            restorable: false,
        };
        ui.app.view = View::Tab(0);
        ui.draw();
        assert_eq!(ui.app.tabs[0].focus, 1);
        ui.press("close  ");
        assert_eq!(ui.app.tabs[0].panes.len(), 1);
        assert_eq!(ui.app.tabs[0].panes[0].id, 1);
    }

    #[tokio::test]
    async fn stale_frame_is_ignored() {
        let mut ui = Ui::new("", 1);
        let x = ui.find("1:", 0);
        // Dialog terbuka, tetapi belum digambar.
        ui.app.modal = Some(Modal::Help);
        ui.mouse(LEFT, x, 0);
        assert_eq!(ui.app.view, View::Hosts);
        assert!(ui.app.modal.is_some());
    }

    #[tokio::test]
    async fn closing_a_tab_ends_its_history() {
        let mut ui = Ui::new("", 1);
        ui.app.history_start(1);
        ui.app.close_tab(0);
        let text = std::fs::read_to_string(ui.app.paths.history_file()).unwrap();
        assert_eq!(text.lines().count(), 2, "{text}");
        assert!(ui.app.history_open.is_empty());
    }

    const RIGHT: MouseEventKind = MouseEventKind::Down(MouseButton::Right);

    fn menu(ui: &Ui) -> Option<&crate::menu::Menu> {
        match &ui.app.modal {
            Some(Modal::Menu(m)) => Some(m),
            _ => None,
        }
    }

    #[tokio::test]
    async fn host_menu_acts_on_the_clicked_card() {
        let mut ui = Ui::new("[keys.hosts]\nedit-host = \"F4\"\n", 0);
        let (i, r) = ui.app.host_grid.borrow().cards[1];
        ui.mouse(RIGHT, r.x + 3, r.y + 1);
        assert_eq!(ui.app.list.selected_index(), i);
        let name = ui.app.list.selected_entry().unwrap().host.name.clone();
        let m = menu(&ui).unwrap();
        assert_eq!(m.title, name);
        // Tombol yang tampil mengikuti `[keys]`; tanpa tab tidak ada split.
        assert!(m.items.iter().any(|i| i.key == "F4"));
        assert_eq!(m.items.len(), 4);
        ui.key(KeyCode::Down);
        ui.key(KeyCode::Down);
        ui.key(KeyCode::Enter);
        assert!(matches!(ui.app.modal, Some(Modal::Form(_))));
        ui.key(KeyCode::Esc);
        // Klik di luar (tombol mana pun) menutup tanpa menjalankan apa pun.
        for kind in [LEFT, RIGHT] {
            ui.mouse(RIGHT, r.x + 3, r.y + 1);
            assert!(menu(&ui).is_some());
            ui.mouse(kind, W - 1, H - 2);
            assert!(ui.app.modal.is_none());
        }
        assert!(ui.app.tabs.is_empty());
    }

    #[tokio::test]
    async fn host_menu_survives_a_vanished_host() {
        let mut ui = Ui::new("", 0);
        let (_, r) = ui.app.host_grid.borrow().cards[1];
        ui.mouse(RIGHT, r.x + 3, r.y + 1);
        let src = ui.app.list.selected_entry().unwrap().source.clone();
        ui.app.file.hosts.remove(src.id());
        ui.app.reload_entries(None);
        ui.press("Edit");
        assert!(ui.app.modal.is_none());
        assert!(ui.app.flash.as_ref().is_some_and(|f| f.error));
    }

    #[tokio::test]
    async fn tab_menu_follows_its_tab() {
        let mut ui = Ui::new("", 3);
        let x = ui.find("2:", 0);
        ui.mouse(RIGHT, x, 0);
        assert_eq!(ui.app.view, View::Tab(1));
        // Tab 1 tertutup selagi menu terbuka: yang ditutup tetap tab tadi.
        ui.app.close_tab(0);
        ui.draw();
        ui.press("Close tab");
        let ids: Vec<_> = ui.app.tabs.iter().map(|t| t.focus).collect();
        assert_eq!(ids, [3]);
    }

    fn hovered(ui: &Ui) -> Vec<(u16, u16)> {
        let bg = crate::ui::theme::hover();
        let buf = ui.term.backend().buffer();
        buf.area
            .positions()
            .filter(|p| buf[*p].bg == bg)
            .map(|p| (p.x, p.y))
            .collect()
    }

    #[tokio::test]
    async fn hover_marks_targets_and_redraws_only_on_change() {
        let mut ui = Ui::new("", 1);
        let (_, card) = ui.app.host_grid.borrow().cards[1];
        assert!(ui.app.hover_to(card.x + 2, card.y + 1));
        ui.draw();
        assert_eq!(hovered(&ui).len(), card.area() as usize);
        // Bergerak di dalam kartu yang sama: tidak perlu gambar ulang.
        assert!(!ui.app.hover_to(card.x + 3, card.y + 2));
        // Klik tetap sampai ke kartunya.
        ui.mouse(LEFT, card.x + 3, card.y + 2);
        assert_eq!(ui.app.list.selected_index(), 1);
        // Hint: hanya tombol dan keterangannya.
        let y = H - 1;
        let x = ui.find("search", y);
        assert!(ui.app.hover_to(x, y));
        ui.draw();
        assert_eq!(hovered(&ui).len(), "/ search".len());
        // Tab aktif punya latar sendiri: tidak diubah.
        let x = ui.find("Hosts", 0);
        assert!(ui.app.hover_to(x, 0));
        ui.draw();
        assert_eq!(hovered(&ui), []);
        // Mengetik menghapus sorotan.
        ui.app.hover_to(card.x + 2, card.y + 1);
        ui.app
            .on_event(Event::Key(KeyEvent::from(KeyCode::Char('?'))));
        ui.draw();
        assert_eq!(ui.app.hover, None);
        // Bantuan menutup dengan klik di mana pun, tetapi bukan target hover.
        assert!(!ui.app.hover_to(5, 5));
    }

    fn tab_ids(ui: &Ui) -> Vec<u64> {
        let app = &ui.app;
        app.space_tabs()
            .iter()
            .map(|i| app.tabs[*i].focus)
            .collect()
    }

    fn new_tab(ui: &mut Ui, id: u64) {
        let e = ui.app.list.entries[0].clone();
        let i = ui
            .app
            .add_tab(Tab::new(Pane::new(id, &e, PaneKind::Terminal)));
        ui.app.show_tab(i);
        ui.draw();
    }

    #[tokio::test]
    async fn workspaces_group_tabs() {
        let mut ui = Ui::new("sidebar = \"hidden\"\n", 2);
        ui.app.show_tab(1);
        assert!(!ui.shows("Main 1/1"));
        // Buat workspace kedua lewat form; langsung aktif dan kosong.
        ui.app.run_action(Action::NewWorkspace);
        ui.draw();
        assert!(ui.shows("New workspace"));
        ui.key(KeyCode::Enter);
        assert_eq!(ui.app.spaces.len(), 2);
        assert_eq!((ui.app.view, tab_ids(&ui)), (View::Hosts, vec![]));
        new_tab(&mut ui, 11);
        new_tab(&mut ui, 12);
        assert!(ui.shows("Workspace 2 2/2"));
        // Nomor, `next`, dan roda hanya di workspace aktif.
        ui.app.goto_tab(1);
        assert_eq!(ui.app.tabs[ui.app.last_tab].focus, 11);
        ui.app.goto_tab(3);
        assert_eq!(ui.app.tabs[ui.app.last_tab].focus, 11);
        ui.app.cycle(-1);
        assert_eq!(ui.app.view, View::Hosts);
        ui.app.cycle(-1);
        assert_eq!(ui.app.tabs[ui.app.last_tab].focus, 12);
        // Pindah bolak-balik kembali ke tab yang terakhir dilihat.
        ui.app.cycle_space(1);
        assert_eq!(ui.app.view, View::Tab(1));
        ui.app.cycle_space(1);
        assert_eq!(ui.app.tabs[ui.app.last_tab].focus, 12);
        // Menutup tab tidak pernah pindah ke workspace lain.
        ui.app.run_action(Action::CloseTab);
        assert_eq!(ui.app.tabs[ui.app.last_tab].focus, 11);
        ui.app.run_action(Action::CloseTab);
        assert_eq!(ui.app.view, View::Hosts);
        assert_eq!(ui.app.last_tab, crate::spaces::NO_TAB);
        // Ditinggalkan dalam keadaan kosong: hilang.
        ui.app.cycle_space(-1);
        assert_eq!((ui.app.spaces.len(), tab_ids(&ui)), (1, vec![1, 2]));
        ui.app.cycle_space(1);
        assert!(ui.app.flash.as_ref().is_some_and(|f| f.error));
    }

    #[tokio::test]
    async fn closing_a_tab_keeps_indices_of_other_workspaces() {
        let mut ui = Ui::new("", 2);
        let other = ui.app.add_space("Other", None);
        new_tab(&mut ui, 11);
        // Tab milik workspace lain tertutup: yang dilihat tetap sama.
        ui.app.close_tab(0);
        assert_eq!(ui.app.view, View::Tab(1));
        assert_eq!(ui.app.tabs[ui.app.last_tab].focus, 11);
        ui.app.close_tab(0);
        assert_eq!(ui.app.view, View::Tab(0));
        assert_eq!(ui.app.space, other);
        assert_eq!(ui.app.spaces.len(), 1);
    }

    #[tokio::test]
    async fn snapshot_restores_workspaces_and_reads_old_files() {
        let mut ui = Ui::new("", 1);
        ui.app.add_space("Prod", Some("prod".into()));
        new_tab(&mut ui, 11);
        new_tab(&mut ui, 12);
        ui.app.goto_tab(1);
        ui.app.save_snapshot();
        let path = ui.app.paths.session_file();
        let reload = |ui: &mut Ui| {
            ui.app.tabs.clear();
            ui.app.spaces = vec![crate::spaces::Space::main()];
            ui.app.space = 0;
            ui.app.last_tab = crate::spaces::NO_TAB;
            ui.app.restore_session();
        };
        let json = std::fs::read_to_string(&path).unwrap();
        reload(&mut ui);
        let names: Vec<_> = ui.app.spaces.iter().map(|s| s.name.clone()).collect();
        assert_eq!(names, ["Main", "Prod"]);
        assert_eq!(ui.app.spaces[1].saved.as_deref(), Some("prod"));
        assert_eq!(
            (ui.app.space_tabs(), ui.app.view),
            (vec![1, 2], View::Tab(1))
        );
        // File dari 0.8: tanpa field workspace, semua tab di satu workspace.
        let mut old: serde_json::Value = serde_json::from_str(&json).unwrap();
        let o = old.as_object_mut().unwrap();
        o.remove("spaces");
        o.remove("active_space");
        for t in o["tabs"].as_array_mut().unwrap() {
            t.as_object_mut().unwrap().remove("space");
        }
        std::fs::write(&path, old.to_string()).unwrap();
        reload(&mut ui);
        assert_eq!(ui.app.spaces, [crate::spaces::Space::main()]);
        assert_eq!(
            (ui.app.space_tabs(), ui.app.view),
            (vec![0, 1, 2], View::Tab(1))
        );
    }

    #[tokio::test]
    async fn saved_workspace_opens_once() {
        let mut ui = Ui::new("", 1);
        ui.app.workspaces.workspaces.insert(
            "w".into(),
            shelm_core::workspaces::Workspace {
                name: "Web".into(),
                tabs: vec![shelm_core::workspaces::WsTab {
                    layout: "0".into(),
                    panes: vec![shelm_core::workspaces::WsPane {
                        host: "web".into(),
                        ..Default::default()
                    }],
                }],
            },
        );
        ui.app.open_workspace("w");
        assert_eq!((ui.app.spaces.len(), ui.app.tabs.len()), (2, 2));
        ui.app.cycle_space(1);
        ui.app.open_workspace("w");
        assert_eq!((ui.app.spaces.len(), ui.app.tabs.len()), (2, 2));
        assert_eq!(ui.app.spaces[ui.app.space_index()].name, "Web");
        assert_eq!(ui.app.view, View::Tab(1));
    }

    fn ws_panel(ui: &Ui) -> &crate::ws_ui::WsPanel {
        match &ui.app.modal {
            Some(Modal::Workspaces(p)) => p,
            _ => panic!("dialog workspace tidak terbuka"),
        }
    }

    #[tokio::test]
    async fn workspace_dialog_lists_live_and_saved() {
        use crate::ws_ui::WsRow;
        let mut ui = Ui::new("sidebar = \"hidden\"\n", 2);
        let other = ui.app.add_space("Other", None);
        new_tab(&mut ui, 11);
        ui.app.run_action(Action::Workspaces);
        ui.draw();
        assert_eq!(ws_panel(&ui).selected, 1);
        // Belum tersimpan: `s` langsung menyimpan, lalu bertanda `saved`.
        ui.key(KeyCode::Char('s'));
        assert!(ui.shows("saved"));
        assert_eq!(ui.app.workspaces.workspaces["other"].tabs.len(), 1);
        // Menyimpan workspace lain mengambil tab miliknya, bukan yang aktif.
        ui.key(KeyCode::Up);
        ui.key(KeyCode::Char('s'));
        assert_eq!(ui.app.workspaces.workspaces["main"].tabs.len(), 2);
        // Sekarang ada salinannya: menimpa harus dikonfirmasi.
        ui.key(KeyCode::Char('s'));
        assert!(ui.shows("Replace the saved copy of \"Main\"?"));
        ui.key(KeyCode::Char('n'));
        // Ganti nama berlaku untuk keduanya.
        ui.key(KeyCode::Char('e'));
        ui.key(KeyCode::Char('2'));
        ui.key(KeyCode::Enter);
        assert_eq!(ui.app.spaces[0].name, "Main2");
        assert_eq!(ui.app.workspaces.workspaces["main"].name, "Main2");
        // Menutup yang punya sesi minta konfirmasi, lalu kembali jadi tersimpan.
        ui.key(KeyCode::Down);
        ui.key(KeyCode::Char('x'));
        assert!(ui.shows("Close \"Other\" and its 1 session?"));
        ui.key(KeyCode::Char('y'));
        assert_eq!(ui.app.space, 0);
        assert_eq!(tab_ids(&ui), [1, 2]);
        assert!(ui.app.spaces.iter().all(|s| s.id != other));
        assert_eq!(
            ui.app.workspace_rows(),
            [WsRow::Live(0), WsRow::Saved("other".into())]
        );
        assert!(ui.shows("not open"));
        // Klik 2x membukanya.
        ui.press("Other");
        ui.press("Other");
        assert_eq!(ui.app.spaces[ui.app.space_index()].name, "Other");
    }

    #[tokio::test]
    async fn deleting_a_saved_copy_keeps_tabs() {
        let mut ui = Ui::new("", 1);
        ui.app.run_action(Action::Workspaces);
        ui.draw();
        ui.key(KeyCode::Char('d'));
        assert!(ui.app.flash.as_ref().is_some_and(|f| f.error));
        ui.key(KeyCode::Char('s'));
        ui.key(KeyCode::Char('d'));
        ui.key(KeyCode::Char('y'));
        assert!(ui.app.workspaces.workspaces.is_empty());
        assert_eq!((ui.app.tabs.len(), &ui.app.spaces[0].saved), (1, &None));
    }

    #[tokio::test]
    async fn closing_the_only_workspace_starts_over() {
        let mut ui = Ui::new("", 2);
        ui.app.spaces[0].name = "Prod".into();
        ui.app.close_space(0);
        assert!(ui.app.tabs.is_empty());
        assert_eq!(ui.app.view, View::Hosts);
        assert_eq!(ui.app.spaces.len(), 1);
        assert_eq!(ui.app.spaces[0].name, crate::spaces::MAIN);
        assert_eq!(ui.app.space, ui.app.spaces[0].id);
    }

    #[tokio::test]
    async fn workspace_status_shows_what_needs_attention() {
        use crate::spaces::SpaceStatus as S;
        use crate::tabs::PaneState;
        let mut ui = Ui::new("", 2);
        assert_eq!(ui.app.space_status(0), S::Connecting);
        ui.app.tabs[1].panes[0].state = PaneState::Ended {
            msg: "x".into(),
            restorable: false,
        };
        assert_eq!(ui.app.space_status(0), S::Ended);
        assert_eq!(ui.app.space_sessions(0), 1);
        assert_eq!(ui.app.space_status(99), S::Empty);
        assert!(S::Activity > S::Live && S::Connecting > S::Activity);
    }

    #[tokio::test]
    async fn sidebar_switches_workspaces_and_hosts() {
        let mut ui = Ui::new("sidebar = \"full\"\n", 1);
        // Isi bergeser ke kanan panel, sampai ke ukuran PTY.
        assert_eq!(ui.app.pane(), Rect::new(26, 1, W - 26, H - 2));
        assert!(ui.shows("WORKSPACES") && ui.shows("HOSTS"));
        ui.click("+", 0);
        assert!(ui.shows("New workspace"));
        ui.key(KeyCode::Enter);
        new_tab(&mut ui, 11);
        assert_eq!(ui.app.space_index(), 1);
        let y = ui.row_of(" Main");
        ui.mouse(LEFT, 5, y);
        assert_eq!((ui.app.space_index(), ui.app.view), (0, View::Tab(0)));
        // Host yang punya pane: pindah ke sana, klik lagi ke pane berikutnya
        // di workspace lain. Tidak ada koneksi baru.
        let name = ui.app.list.entries[0].host.name.clone();
        let hosts = ui.row_of("HOSTS");
        let y = (hosts..H)
            .find(|y| {
                (0..20)
                    .map(|x| ui.term.backend().buffer()[(x, *y)].symbol())
                    .collect::<String>()
                    .contains(&name)
            })
            .unwrap();
        ui.mouse(LEFT, 5, y);
        assert_eq!((ui.app.tabs.len(), ui.app.space_index()), (2, 1));
        // Klik kanan memakai konfirmasi dialog workspace.
        let y = ui.row_of(" Main");
        ui.mouse(RIGHT, 5, y);
        ui.press("Close workspace");
        assert!(ui.shows("Close \"Main\" and its 1 session?"));
        ui.key(KeyCode::Esc);
        ui.key(KeyCode::Esc);
        // Ciutkan ke rel, lalu lebarkan lagi.
        ui.click("«", H - 2);
        assert_eq!(ui.app.pane().x, 3);
        assert!(!ui.shows("HOSTS"));
        ui.click("1", 0);
        assert_eq!(ui.app.space_index(), 0);
        ui.click("»", H - 2);
        assert_eq!(ui.app.pane().x, 26);
    }

    #[tokio::test]
    async fn sidebar_menu_reveals_a_filtered_host() {
        let mut ui = Ui::new("sidebar = \"full\"\n", 0);
        ui.app.list.set_query("db");
        ui.draw();
        let y = (ui.row_of("HOSTS")..H)
            .find(|y| {
                (0..20)
                    .map(|x| ui.term.backend().buffer()[(x, *y)].symbol())
                    .collect::<String>()
                    .contains("web")
            })
            .unwrap();
        ui.mouse(RIGHT, 5, y);
        assert_eq!(menu(&ui).unwrap().title, "web");
        assert_eq!(ui.app.list.selected_entry().unwrap().host.name, "web");
    }

    #[tokio::test]
    async fn sidebar_key_cycles_and_respects_width() {
        let mut ui = Ui::new("", 0);
        let widths = |ui: &mut Ui| {
            (0..3)
                .map(|_| {
                    ui.app.run_action(Action::Sidebar);
                    ui.app.side_form().width()
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(ui.app.side_form().width(), 26);
        assert_eq!(widths(&mut ui), [3, 0, 26]);
        ui.app.on_event(Event::Resize(60, 24));
        assert_eq!(widths(&mut ui)[..2], [0, 3]);
        ui.app.on_event(Event::Resize(38, 24));
        ui.app.flash = None;
        ui.app.run_action(Action::Sidebar);
        assert_eq!(ui.app.side_form().width(), 0);
        assert!(ui.app.flash.is_some());
    }

    #[test]
    fn side_list_scrolls_and_follows_the_active_row() {
        let mut m = HitMap::default();
        assert_eq!(m.list_offset("x", 20, 5, Some(7)), 3);
        m.scroll_list("x", true);
        assert_eq!(m.list_offset("x", 20, 5, Some(7)), 6);
        m.scroll_list("x", true);
        m.scroll_list("x", true);
        m.scroll_list("x", true);
        m.scroll_list("x", true);
        assert_eq!(m.list_offset("x", 20, 5, Some(7)), 15);
        // Baris aktif berubah: dibawa ke tampilan lagi.
        assert_eq!(m.list_offset("x", 20, 5, Some(2)), 2);
        assert_eq!(m.list_offset("x", 3, 5, Some(2)), 0);
    }
}
