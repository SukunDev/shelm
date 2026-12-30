//! Panel samping (M59–M60): workspace di atas, host di bawah. Di sini bentuk,
//! isi, dan aksinya; gambarnya di `ui/side.rs`.

use ratatui::layout::Rect;

use crate::app::{App, View};
use crate::hostlist::{Entry, Filter, Source};
use crate::layout::PaneId;
use crate::spaces::SpaceId;
use crate::tabs::PaneState;

/// Lebar termasuk garis pemisah di kanan.
pub const FULL_W: u16 = 26;
pub const RAIL_W: u16 = 3;
/// Lebar minimum untuk isi di sebelah panel.
const MIN_MAIN: u16 = 38;
/// Ambang bentuk otomatis (lebar terminal).
const AUTO_FULL: u16 = 110;
const AUTO_RAIL: u16 = 64;

/// Setelan `sidebar`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SideMode {
    #[default]
    Auto,
    Full,
    Compact,
    Hidden,
}

/// Bentuk yang benar-benar tampil.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SideForm {
    Full,
    Rail,
    Hidden,
}

/// Target klik di panel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SideHit {
    Space(SpaceId),
    Saved(String),
    Host(Source),
    /// `«` / `»`.
    Fold,
}

impl SideMode {
    pub fn parse(s: &str) -> Option<Self> {
        Some(match s.trim() {
            "auto" => Self::Auto,
            "full" => Self::Full,
            "compact" => Self::Compact,
            "hidden" => Self::Hidden,
            _ => return None,
        })
    }

    /// Dari `settings.toml`; nilai salah menghasilkan peringatan.
    pub fn from_settings(v: Option<&str>) -> (Self, Option<String>) {
        let Some(v) = v else {
            return (Self::Auto, None);
        };
        match Self::parse(v) {
            Some(m) => (m, None),
            None => (
                Self::Auto,
                Some(format!(
                    "settings.toml: unknown sidebar \"{}\" (use auto, full, compact or hidden); using auto",
                    v.trim()
                )),
            ),
        }
    }

    /// Bentuk di terminal selebar `cols`; dipersempit bila tidak muat.
    pub fn form(self, cols: u16) -> SideForm {
        let want = match self {
            Self::Auto if cols >= AUTO_FULL => SideForm::Full,
            Self::Auto if cols >= AUTO_RAIL => SideForm::Rail,
            Self::Auto | Self::Hidden => SideForm::Hidden,
            Self::Full => SideForm::Full,
            Self::Compact => SideForm::Rail,
        };
        let fits = |f: SideForm| cols >= f.width() + MIN_MAIN;
        match want {
            SideForm::Full if fits(SideForm::Full) => SideForm::Full,
            SideForm::Full | SideForm::Rail if fits(SideForm::Rail) => SideForm::Rail,
            _ => SideForm::Hidden,
        }
    }
}

impl SideForm {
    pub fn width(self) -> u16 {
        match self {
            Self::Full => FULL_W,
            Self::Rail => RAIL_W,
            Self::Hidden => 0,
        }
    }
}

impl App {
    pub(crate) fn side_form(&self) -> SideForm {
        self.side_mode.form(self.screen.0)
    }

    /// Area di sebelah kanan panel, tanpa status bar: baris pertamanya tab
    /// bar, sisanya isi.
    pub(crate) fn main_area(&self) -> Rect {
        let (cols, rows) = self.screen;
        let left = self.side_form().width();
        Rect::new(left, 0, cols - left, rows.saturating_sub(1).max(2))
    }

    pub(crate) fn set_side_mode(&mut self, mode: SideMode) {
        self.side_mode = mode;
        self.relayout();
    }

    /// `^a B`: penuh, rel, tersembunyi, lalu penuh lagi. Bentuk yang tidak
    /// muat dilewati.
    pub(crate) fn cycle_sidebar(&mut self) {
        let next = match self.side_form() {
            SideForm::Full => SideMode::Compact,
            SideForm::Rail => SideMode::Hidden,
            SideForm::Hidden => SideMode::Full,
        };
        if next == SideMode::Full {
            match next.form(self.screen.0) {
                SideForm::Full => {}
                SideForm::Rail => self.flash("Terminal too narrow for the full sidebar", true),
                SideForm::Hidden => {
                    return self.flash("Terminal too narrow for the sidebar", true);
                }
            }
        }
        self.set_side_mode(next);
    }

    /// Host di panel: yang tersambung dulu, lalu yang terakhir dipakai, lalu
    /// menurut nama.
    pub(crate) fn side_hosts(&self) -> Vec<&Entry> {
        let mut v: Vec<&Entry> = self.list.entries.iter().collect();
        v.sort_by_cached_key(|e| {
            (
                !self.host_open(&e.source),
                std::cmp::Reverse(e.last_used),
                e.host.name.to_lowercase(),
            )
        });
        v
    }

    fn host_open(&self, src: &Source) -> bool {
        self.host_panes(src).next().is_some()
    }

    /// Pane ke host ini yang belum berakhir, di semua workspace.
    fn host_panes<'a>(&'a self, src: &'a Source) -> impl Iterator<Item = (SpaceId, PaneId)> + 'a {
        self.tabs.iter().flat_map(move |t| {
            t.panes
                .iter()
                .filter(move |p| &p.source == src && !matches!(p.state, PaneState::Ended { .. }))
                .map(move |p| (t.space, p.id))
        })
    }

    /// Klik di panel.
    pub(crate) fn side_click(&mut self, hit: SideHit) {
        self.copy = None;
        match hit {
            SideHit::Space(id) => self.enter_space(id),
            SideHit::Saved(id) => self.open_workspace(&id),
            SideHit::Host(src) => self.goto_host(src),
            SideHit::Fold => self.set_side_mode(match self.side_form() {
                SideForm::Full => SideMode::Compact,
                _ => SideMode::Full,
            }),
        }
    }

    /// Ke pane host ini (diutamakan yang di workspace aktif; klik lagi untuk
    /// pane berikutnya), atau connect bila belum ada.
    fn goto_host(&mut self, src: Source) {
        let mut panes: Vec<(SpaceId, PaneId)> = self.host_panes(&src).collect();
        panes.sort_by_key(|(s, _)| *s != self.space);
        let focused = self.active_tab().map(|t| t.focus);
        let at = panes.iter().position(|(_, p)| Some(*p) == focused);
        let next = match at {
            Some(i) => panes.get((i + 1) % panes.len()),
            None => panes.first(),
        };
        let Some((_, pane)) = next.copied() else {
            return self.connect_source(src);
        };
        if let Some((ti, _)) = self.locate(pane) {
            self.show_tab(ti);
            self.focus_pane(pane);
            self.relayout();
        }
    }

    /// Klik kanan di panel.
    pub(crate) fn side_menu(&mut self, hit: SideHit, at: (u16, u16)) {
        match hit {
            SideHit::Space(id) => self.open_space_menu(crate::ws_ui::WsRow::Live(id), at),
            SideHit::Saved(id) => self.open_space_menu(crate::ws_ui::WsRow::Saved(id), at),
            SideHit::Host(src) => {
                self.reveal_host(&src);
                self.open_host_menu(at);
            }
            SideHit::Fold => {}
        }
    }

    /// Pilih host di daftar host; pencarian atau filter yang
    /// menyembunyikannya dihapus.
    fn reveal_host(&mut self, src: &Source) {
        self.list.select_source(src);
        if self.list.selected_entry().is_none_or(|e| &e.source != src) {
            self.search.clear();
            self.searching = false;
            self.list.set_query("");
            self.list.set_filter(Filter::All);
            self.list.select_source(src);
        }
    }

    /// Host pane yang sedang dilihat.
    pub(crate) fn current_host(&self) -> Option<&Source> {
        match self.view {
            View::Tab(_) => self.active_tab()?.focused().map(|p| &p.source),
            View::Hosts => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn form_follows_width_and_setting() {
        use SideForm as F;
        use SideMode as M;
        let auto: Vec<F> = [60, 63, 64, 109, 110, 200].map(|w| M::Auto.form(w)).into();
        assert_eq!(
            auto,
            [F::Hidden, F::Hidden, F::Rail, F::Rail, F::Full, F::Full]
        );
        // Dipaksa penuh: turun ke rel, lalu hilang, bila tidak muat.
        assert_eq!(M::Full.form(80), F::Full);
        assert_eq!(M::Full.form(63), F::Rail);
        assert_eq!(M::Full.form(40), F::Hidden);
        assert_eq!(M::Hidden.form(200), F::Hidden);
    }

    #[test]
    fn setting_values() {
        assert_eq!(SideMode::from_settings(None), (SideMode::Auto, None));
        assert_eq!(
            SideMode::from_settings(Some(" compact ")),
            (SideMode::Compact, None)
        );
        let (m, warn) = SideMode::from_settings(Some("wide"));
        assert_eq!(m, SideMode::Auto);
        assert!(warn.unwrap().contains("\"wide\""));
    }
}
