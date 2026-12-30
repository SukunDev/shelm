//! Peta klik (M53): area layar yang bisa diklik beserta aksinya.
//!
//! Diisi saat menggambar dan dibaca saat event mouse, sama dengan
//! [`crate::host_grid::HostGridGeom`]. Aksi memakai jalur yang sudah ada:
//! `Run` ke tabel aksi dan `Key` ke penanganan tombol, sehingga klik pada
//! sebuah hint selalu sama dengan menekan tombolnya.

use std::ops::Range;
use std::time::Duration;

use crossterm::event::{KeyEvent, MouseButton, MouseEvent, MouseEventKind};
use ratatui::layout::Rect;
use ratatui::text::{Line, Span};
use tokio::time::Instant;

use crate::actions::Action;
use crate::app::{App, View};

/// Klik berulang di titik yang sama selama jendela ini diabaikan, agar klik
/// ganda pada "close pane" tidak menutup dua pane.
const REPEAT_CLICK: Duration = Duration::from_millis(400);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Hit {
    /// Tab sesi (indeks 0-based).
    Tab(usize),
    /// Aksi dari tabel aksi; tidak bergantung pada tombol yang diatur user.
    Run(Action),
    /// Tombol yang dikirim ke view aktif.
    Key(KeyEvent),
}

#[derive(Debug, Default)]
pub struct HitMap(Vec<(Rect, Hit)>);

impl HitMap {
    pub fn clear(&mut self) {
        self.0.clear();
    }

    pub fn push(&mut self, r: Rect, hit: Hit) {
        if !r.is_empty() {
            self.0.push((r, hit));
        }
    }

    /// Yang digambar terakhir berada paling atas.
    pub fn at(&self, x: u16, y: u16) -> Option<&Hit> {
        self.0
            .iter()
            .rev()
            .find(|(r, _)| r.contains((x, y).into()))
            .map(|(_, h)| h)
    }
}

/// Satu baris teks yang sebagian span-nya bisa diklik.
#[derive(Debug, Default)]
pub struct HitLine {
    pub spans: Vec<Span<'static>>,
    hits: Vec<(Range<usize>, Hit)>,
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

    /// Daftarkan area klik untuk baris yang digambar rata kiri di `area`, lalu
    /// kembalikan barisnya. `spans` boleh sudah dipotong dari kanan; item yang
    /// terbuang atau di luar `area` tidak didaftarkan.
    pub fn register(self, area: Rect, map: &mut HitMap) -> Line<'static> {
        let mut x = vec![0usize];
        for s in &self.spans {
            x.push(x[x.len() - 1] + s.width());
        }
        for (r, hit) in self.hits {
            if r.end > self.spans.len() {
                continue;
            }
            let from = x[r.start].min(area.width as usize) as u16;
            let to = x[r.end].min(area.width as usize) as u16;
            map.push(Rect::new(area.x + from, area.y, to - from, 1), hit);
        }
        Line::from(self.spans)
    }
}

impl App {
    /// Klik dan roda pada tab bar dan status bar. `true` bila event dipakai.
    pub(crate) fn hit_mouse(&mut self, m: &MouseEvent) -> bool {
        // Drag yang sedang berjalan tetap milik pemisah / seleksi.
        let delta = match m.kind {
            MouseEventKind::Down(_) => 0,
            MouseEventKind::ScrollUp => -1,
            MouseEventKind::ScrollDown => 1,
            _ => return false,
        };
        if delta != 0 {
            if m.row != 0 || self.tabs.is_empty() {
                return false;
            }
            self.copy = None;
            self.cycle(delta);
            return true;
        }
        let Some(hit) = self.hits.borrow().at(m.column, m.row).cloned() else {
            return false;
        };
        let now = Instant::now();
        let at = (m.column, m.row);
        let repeat = self
            .hit_click
            .is_some_and(|(t, p)| p == at && now.duration_since(t) < REPEAT_CLICK);
        self.hit_click = Some((now, at));
        if repeat {
            return true;
        }
        match (m.kind, hit) {
            (MouseEventKind::Down(MouseButton::Left), hit) => {
                self.prefix.disarm();
                match hit {
                    Hit::Tab(i) => {
                        self.copy = None;
                        self.goto_tab(i + 1);
                    }
                    Hit::Run(a) => {
                        self.copy = None;
                        self.run_action(a);
                    }
                    Hit::Key(k) => self.on_key(k),
                }
            }
            (MouseEventKind::Down(MouseButton::Middle), Hit::Tab(i)) => self.close_clicked_tab(i),
            _ => {}
        }
        true
    }

    /// Tutup tab ke-`i` tanpa meninggalkan tab yang sedang dilihat.
    fn close_clicked_tab(&mut self, i: usize) {
        if i >= self.tabs.len() {
            return;
        }
        let before = self.view;
        self.copy = None;
        self.close_tab(i);
        match before {
            View::Hosts => self.view = View::Hosts,
            View::Tab(j) if j != i => {
                let j = if j > i { j - 1 } else { j };
                self.view = View::Tab(j);
                self.last_tab = j;
            }
            View::Tab(_) => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::Modal;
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

    impl Ui {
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
                app.tabs
                    .push(Tab::new(Pane::new(i as u64 + 1, &e, PaneKind::Terminal)));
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
        ui.mouse(down, r.x + 1, r.y + 1);
        assert_eq!(ui.app.list.selected_index(), i);
    }
}
