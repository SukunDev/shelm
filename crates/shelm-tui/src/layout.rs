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

#[derive(Debug, Clone, PartialEq)]
pub enum Node {
    Leaf(PaneId),
    Split {
        dir: SplitDir,
        a: Box<Node>,
        b: Box<Node>,
    },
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
            Node::Split { dir, a, b } => match (a.remove(target), b.remove(target)) {
                (Some(a), Some(b)) => Some(Node::Split {
                    dir,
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
            Node::Split { dir, a, b } => {
                let (ra, rb) = split_rect(area, *dir);
                a.collect(ra, out);
                b.collect(rb, out);
            }
        }
    }
}

fn split_rect(area: Rect, dir: SplitDir) -> (Rect, Rect) {
    match dir {
        SplitDir::Vertical => {
            let usable = area.width.saturating_sub(1);
            let wa = usable.div_ceil(2);
            let a = Rect::new(area.x, area.y, wa, area.height);
            let bx = area.x + wa + 1;
            let b = Rect::new(bx.min(area.right()), area.y, usable - wa, area.height);
            (a, b)
        }
        SplitDir::Horizontal => {
            let usable = area.height.saturating_sub(1);
            let ha = usable.div_ceil(2);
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
