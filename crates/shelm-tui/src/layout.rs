//! Tata letak pane dalam satu tab: pohon split biner.

use ratatui::layout::Rect;

pub type PaneId = u64;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SplitDir {
    /// Kiri | kanan.
    Vertical,
    /// Atas / bawah.
    Horizontal,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dir {
    Left,
    Right,
    Up,
    Down,
}

/// Rasio split dalam permil (bagian untuk anak `a`).
pub const RATIO_HALF: u16 = 500;
const RATIO_MIN: u16 = 50;
const RATIO_MAX: u16 = 950;
/// Langkah resize lewat keyboard (5%).
pub const RATIO_STEP: i32 = 50;
/// Ukuran minimal tiap sisi split, bila ruangnya cukup.
const MIN_COLS: u16 = 8;
const MIN_ROWS: u16 = 3;

impl SplitDir {
    /// Orientasi split yang pemisahnya digeser oleh arah `dir`.
    fn of(dir: Dir) -> Self {
        match dir {
            Dir::Left | Dir::Right => SplitDir::Vertical,
            Dir::Up | Dir::Down => SplitDir::Horizontal,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Node {
    Leaf(PaneId),
    Split {
        dir: SplitDir,
        /// Bagian anak `a` dalam permil (50–950).
        ratio: u16,
        a: Box<Node>,
        b: Box<Node>,
    },
}

/// Garis pemisah yang kena klik: jalur ke split-nya (`false` = anak `a`),
/// arah, dan area split tersebut.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SepHit {
    pub path: Vec<bool>,
    pub dir: SplitDir,
    pub area: Rect,
}

impl Node {
    pub fn panes(&self) -> Vec<PaneId> {
        match self {
            Node::Leaf(id) => vec![*id],
            Node::Split { a, b, .. } => {
                let mut v = a.panes();
                v.extend(b.panes());
                v
            }
        }
    }

    /// Ganti daun `target` dengan split berisi `target` dan `new`.
    pub fn split(&mut self, target: PaneId, dir: SplitDir, new: PaneId) -> bool {
        match self {
            Node::Leaf(id) if *id == target => {
                *self = Node::Split {
                    dir,
                    ratio: RATIO_HALF,
                    a: Box::new(Node::Leaf(target)),
                    b: Box::new(Node::Leaf(new)),
                };
                true
            }
            Node::Leaf(_) => false,
            Node::Split { a, b, .. } => a.split(target, dir, new) || b.split(target, dir, new),
        }
    }

    /// Hapus daun `target`; saudaranya mengambil tempat induk. `None` bila
    /// pohon menjadi kosong.
    pub fn remove(self, target: PaneId) -> Option<Node> {
        match self {
            Node::Leaf(id) if id == target => None,
            leaf @ Node::Leaf(_) => Some(leaf),
            Node::Split { dir, ratio, a, b } => match (a.remove(target), b.remove(target)) {
                (Some(a), Some(b)) => Some(Node::Split {
                    dir,
                    ratio,
                    a: Box::new(a),
                    b: Box::new(b),
                }),
                (Some(x), None) | (None, Some(x)) => Some(x),
                (None, None) => None,
            },
        }
    }

    /// Area tiap pane. Di antara dua anak split disisakan 1 sel sebagai garis pemisah.
    pub fn rects(&self, area: Rect) -> Vec<(PaneId, Rect)> {
        let mut out = Vec::new();
        self.collect(area, &mut out);
        out
    }

    fn collect(&self, area: Rect, out: &mut Vec<(PaneId, Rect)>) {
        match self {
            Node::Leaf(id) => out.push((*id, area)),
            Node::Split { dir, ratio, a, b } => {
                let (ra, rb) = split_rect(area, *dir, *ratio);
                a.collect(ra, out);
                b.collect(rb, out);
            }
        }
    }

    fn contains(&self, target: PaneId) -> bool {
        match self {
            Node::Leaf(id) => *id == target,
            Node::Split { a, b, .. } => a.contains(target) || b.contains(target),
        }
    }

    /// Geser pemisah terdekat dari pane `target` ke arah `dir` sebanyak
    /// `delta` permil. Yang diubah: split leluhur terdalam dengan orientasi
    /// yang cocok. `false` bila tidak ada split seperti itu.
    pub fn resize(&mut self, target: PaneId, dir: Dir, delta: i32) -> bool {
        let Node::Split {
            dir: sd,
            ratio,
            a,
            b,
        } = self
        else {
            return false;
        };
        let child = if a.contains(target) {
            a
        } else if b.contains(target) {
            b
        } else {
            return false;
        };
        if child.resize(target, dir, delta) {
            return true;
        }
        if *sd != SplitDir::of(dir) {
            return false;
        }
        let signed = match dir {
            Dir::Left | Dir::Up => -delta,
            Dir::Right | Dir::Down => delta,
        };
        *ratio = clamp_ratio(*ratio as i32 + signed);
        true
    }

    /// Samakan ukuran semua split.
    pub fn equalize(&mut self) {
        if let Node::Split { ratio, a, b, .. } = self {
            *ratio = RATIO_HALF;
            a.equalize();
            b.equalize();
        }
    }

    /// Garis pemisah di sel (`x`, `y`), bila ada.
    pub fn separator_at(&self, area: Rect, x: u16, y: u16) -> Option<SepHit> {
        let Node::Split { dir, ratio, a, b } = self else {
            return None;
        };
        let inside = |r: Rect| x >= r.x && x < r.right() && y >= r.y && y < r.bottom();
        if !inside(area) {
            return None;
        }
        let (ra, rb) = split_rect(area, *dir, *ratio);
        let (child, rect, side) = if inside(ra) {
            (a, ra, false)
        } else if inside(rb) {
            (b, rb, true)
        } else {
            return Some(SepHit {
                path: Vec::new(),
                dir: *dir,
                area,
            });
        };
        let mut hit = child.separator_at(rect, x, y)?;
        hit.path.insert(0, side);
        Some(hit)
    }

    /// Pindahkan pemisah split di `hit` ke sel (`x`, `y`). `true` bila
    /// rasionya berubah.
    pub fn drag_separator(&mut self, hit: &SepHit, x: u16, y: u16) -> bool {
        let mut node = self;
        for &side in &hit.path {
            node = match node {
                Node::Split { a, b, .. } => {
                    if side {
                        b
                    } else {
                        a
                    }
                }
                Node::Leaf(_) => return false,
            };
        }
        let Node::Split { dir, ratio, .. } = node else {
            return false;
        };
        if *dir != hit.dir {
            return false;
        }
        let (start, len, pos) = match dir {
            SplitDir::Vertical => (hit.area.x, hit.area.width, x),
            SplitDir::Horizontal => (hit.area.y, hit.area.height, y),
        };
        let usable = len.saturating_sub(1) as i32;
        if usable < 2 {
            return false;
        }
        let offset = (pos as i32 - start as i32).clamp(0, usable);
        let new = clamp_ratio((offset * 1000 + usable / 2) / usable);
        std::mem::replace(ratio, new) != new
    }
}

fn clamp_ratio(r: i32) -> u16 {
    r.clamp(RATIO_MIN as i32, RATIO_MAX as i32) as u16
}

/// Panjang sisi `a` dari `usable` sel menurut `ratio`, dengan batas minimal
/// `min` per sisi bila ruangnya cukup.
fn side_len(usable: u16, ratio: u16, min: u16) -> u16 {
    let want = ((usable as u32 * ratio as u32 + 500) / 1000) as u16;
    let lo = min.min(usable / 2);
    want.clamp(lo, usable - lo)
}

fn split_rect(area: Rect, dir: SplitDir, ratio: u16) -> (Rect, Rect) {
    match dir {
        SplitDir::Vertical => {
            let usable = area.width.saturating_sub(1);
            let wa = side_len(usable, ratio, MIN_COLS);
            let a = Rect::new(area.x, area.y, wa, area.height);
            let bx = area.x + wa + 1;
            let b = Rect::new(bx.min(area.right()), area.y, usable - wa, area.height);
            (a, b)
        }
        SplitDir::Horizontal => {
            let usable = area.height.saturating_sub(1);
            let ha = side_len(usable, ratio, MIN_ROWS);
            let a = Rect::new(area.x, area.y, area.width, ha);
            let by = area.y + ha + 1;
            let b = Rect::new(area.x, by.min(area.bottom()), area.width, usable - ha);
            (a, b)
        }
    }
}

/// Pane tetangga dari `from` ke arah `dir`: yang bersebelahan dan paling
/// tumpang-tindih (lalu paling dekat) pada sumbu tegak lurus.
pub fn neighbor(rects: &[(PaneId, Rect)], from: PaneId, dir: Dir) -> Option<PaneId> {
    let (_, cur) = rects.iter().find(|(id, _)| *id == from)?;
    let overlap = |a0: u16, a1: u16, b0: u16, b1: u16| a1.min(b1) as i32 - a0.max(b0) as i32;
    rects
        .iter()
        .filter(|(id, _)| *id != from)
        .filter_map(|(id, r)| {
            let (cx, cy, cr, cb) = (
                cur.x as i32,
                cur.y as i32,
                cur.right() as i32,
                cur.bottom() as i32,
            );
            let (rx, ry, rr, rb) = (r.x as i32, r.y as i32, r.right() as i32, r.bottom() as i32);
            // Pane bertetangga dipisah tepat 0–1 sel (garis pemisah).
            let (dist, ov) = match dir {
                Dir::Left => (cx - rr, overlap(cur.y, cur.bottom(), r.y, r.bottom())),
                Dir::Right => (rx - cr, overlap(cur.y, cur.bottom(), r.y, r.bottom())),
                Dir::Up => (cy - rb, overlap(cur.x, cur.right(), r.x, r.right())),
                Dir::Down => (ry - cb, overlap(cur.x, cur.right(), r.x, r.right())),
            };
            let adjacent = (0..=1).contains(&dist);
            // Bila seri, pilih yang paling atas / paling kiri.
            let perp = match dir {
                Dir::Left | Dir::Right => r.y,
                Dir::Up | Dir::Down => r.x,
            };
            (adjacent && ov > 0).then_some((*id, (ov, -dist, -(perp as i32))))
        })
        .max_by_key(|(_, key)| *key)
        .map(|(id, _)| id)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn area() -> Rect {
        Rect::new(0, 1, 81, 21)
    }

    #[test]
    fn split_and_rects() {
        let mut n = Node::Leaf(1);
        assert!(n.split(1, SplitDir::Vertical, 2));
        assert!(n.split(2, SplitDir::Horizontal, 3));
        let r = n.rects(area());
        assert_eq!(r[0], (1, Rect::new(0, 1, 40, 21)));
        assert_eq!(r[1], (2, Rect::new(41, 1, 40, 10)));
        assert_eq!(r[2], (3, Rect::new(41, 12, 40, 10)));
        assert_eq!(n.panes(), [1, 2, 3]);
    }

    #[test]
    fn remove_collapses() {
        let mut n = Node::Leaf(1);
        n.split(1, SplitDir::Vertical, 2);
        n.split(2, SplitDir::Horizontal, 3);
        let n = n.remove(2).unwrap();
        assert_eq!(n.panes(), [1, 3]);
        let n = n.remove(1).unwrap();
        assert_eq!(n, Node::Leaf(3));
        assert!(n.remove(3).is_none());
    }

    #[test]
    fn navigation() {
        let mut n = Node::Leaf(1);
        n.split(1, SplitDir::Vertical, 2);
        n.split(2, SplitDir::Horizontal, 3);
        let r = n.rects(area());
        assert_eq!(neighbor(&r, 1, Dir::Right), Some(2));
        assert_eq!(neighbor(&r, 3, Dir::Left), Some(1));
        assert_eq!(neighbor(&r, 2, Dir::Down), Some(3));
        assert_eq!(neighbor(&r, 3, Dir::Up), Some(2));
        assert_eq!(neighbor(&r, 1, Dir::Left), None);
        assert_eq!(neighbor(&r, 2, Dir::Up), None);
    }

    fn split_ratio(n: &Node) -> u16 {
        match n {
            Node::Split { ratio, .. } => *ratio,
            Node::Leaf(_) => panic!("bukan split"),
        }
    }

    #[test]
    fn resize_moves_nearest_matching_split() {
        // 1 | (2 / 3)
        let mut n = Node::Leaf(1);
        n.split(1, SplitDir::Vertical, 2);
        n.split(2, SplitDir::Horizontal, 3);
        // Kiri/kanan dari pane 3 menggeser split vertikal di akar.
        assert!(n.resize(3, Dir::Right, RATIO_STEP));
        assert_eq!(split_ratio(&n), 550);
        let r = n.rects(area());
        assert_eq!(r[0].1.width, 44);
        assert_eq!(r[1].1.x, 45);
        // Atas/bawah dari pane 2 menggeser split horizontal di dalam.
        assert!(n.resize(2, Dir::Up, RATIO_STEP));
        let Node::Split { b, .. } = &n else { panic!() };
        assert_eq!(split_ratio(b), 450);
        // Pane 1 tidak punya split horizontal sebagai leluhur.
        assert!(!n.resize(1, Dir::Down, RATIO_STEP));
        assert!(!Node::Leaf(1).resize(1, Dir::Left, RATIO_STEP));
    }

    #[test]
    fn resize_clamps_and_equalize_resets() {
        let mut n = Node::Leaf(1);
        n.split(1, SplitDir::Vertical, 2);
        for _ in 0..30 {
            n.resize(1, Dir::Left, RATIO_STEP);
        }
        assert_eq!(split_ratio(&n), RATIO_MIN);
        // Sisi kiri tetap minimal MIN_COLS kolom.
        assert_eq!(n.rects(area())[0].1.width, MIN_COLS);
        n.equalize();
        assert_eq!(split_ratio(&n), RATIO_HALF);
        assert_eq!(n.rects(area())[0].1.width, 40);
    }

    #[test]
    fn separator_hit_and_drag() {
        let mut n = Node::Leaf(1);
        n.split(1, SplitDir::Vertical, 2);
        n.split(2, SplitDir::Horizontal, 3);
        // Pemisah vertikal di kolom 40, pemisah horizontal di baris 11 (kanan).
        let hit = n.separator_at(area(), 40, 5).unwrap();
        assert_eq!(hit.path, Vec::<bool>::new());
        assert_eq!(hit.dir, SplitDir::Vertical);
        let inner = n.separator_at(area(), 60, 11).unwrap();
        assert_eq!(inner.path, vec![true]);
        assert_eq!(inner.dir, SplitDir::Horizontal);
        assert!(n.separator_at(area(), 10, 5).is_none());
        assert!(n.separator_at(area(), 60, 5).is_none());

        assert!(n.drag_separator(&hit, 20, 5));
        assert_eq!(n.rects(area())[0].1.width, 20);
        assert!(!n.drag_separator(&hit, 20, 5));
        assert!(n.drag_separator(&inner, 60, 6));
        let r = n.rects(area());
        assert_eq!(r[1].1.height, 5);
    }

    #[test]
    fn tiny_area_does_not_panic() {
        let mut n = Node::Leaf(1);
        n.split(1, SplitDir::Vertical, 2);
        n.split(2, SplitDir::Vertical, 3);
        for (_, r) in n.rects(Rect::new(0, 0, 2, 1)) {
            assert!(r.right() <= 2);
        }
    }
}
