//! What lies in each square cell of a layer, for coral's nearness queries: a grid built once and
//! packed, and a hashed map for what grows as it is asked. Both list a cell's items in the order
//! they were put in, so a scan sees them as it would in a map of lists.

use std::collections::HashMap;
use std::hash::{BuildHasherDefault, Hasher};

/// A cell, by column and row.
pub(super) type Cell = (i64, i64);

/// The cell of side `side` (mm) that `p` lies in.
pub(super) fn cell_of(p: (f64, f64), side: f64) -> Cell {
    ((p.0 / side).floor() as i64, (p.1 / side).floor() as i64)
}

/// The cells of side `side` (mm) that the box of `a` and `b` meets, column by column.
pub(super) fn cells_of(a: (f64, f64), b: (f64, f64), side: f64) -> impl Iterator<Item = Cell> {
    let (a, b) = (cell_of(a, side), cell_of(b, side));
    (a.0.min(b.0)..=a.0.max(b.0)).flat_map(move |i| (a.1.min(b.1)..=a.1.max(b.1)).map(move |j| (i, j)))
}

/// Cells a grid may always hold, and how many more for each item in it: a wider spread of cells
/// is listed by its filled ones instead, so a far outlier costs no memory.
const DENSE: i128 = 1024;
const DENSE_PER_ITEM: i128 = 8;

/// Items by cell, packed: one list of items, cells in column then row order. A stretch of a
/// column is one slice of it.
pub(super) struct Grid<T> {
    cells: Cells,
    /// Cell `c`'s items are `items[at[c]..at[c + 1]]`.
    at: Vec<u32>,
    items: Vec<T>,
}

enum Cells {
    /// Every cell from `(i0, j0)`, `ny` to a column.
    Box { i0: i64, j0: i64, nx: i64, ny: i64 },
    /// The filled cells, in order.
    Filled(Vec<Cell>),
}

impl<T: Copy> Grid<T> {
    pub fn new(mut put: Vec<(Cell, T)>) -> Grid<T> {
        if put.is_empty() {
            return Grid { cells: Cells::Filled(Vec::new()), at: vec![0], items: Vec::new() };
        }
        let (mut lo, mut hi) = ((i64::MAX, i64::MAX), (i64::MIN, i64::MIN));
        for &((i, j), _) in &put {
            lo = (lo.0.min(i), lo.1.min(j));
            hi = (hi.0.max(i), hi.1.max(j));
        }
        let span = |lo: i64, hi: i64| (i128::from(hi) - i128::from(lo) + 1).max(0);
        let (nx, ny) = (span(lo.0, hi.0), span(lo.1, hi.1));
        let most = DENSE + DENSE_PER_ITEM * put.len() as i128;
        if nx > most || ny > most || nx * ny > most {
            // A stable sort: a cell's items keep their order.
            put.sort_by_key(|&(c, _)| c);
            let (mut filled, mut at) = (Vec::new(), Vec::new());
            for (k, &(c, _)) in put.iter().enumerate() {
                if filled.last() != Some(&c) {
                    filled.push(c);
                    at.push(k as u32);
                }
            }
            at.push(put.len() as u32);
            return Grid { cells: Cells::Filled(filled), at, items: put.into_iter().map(|(_, t)| t).collect() };
        }
        let (nx, ny) = (nx as i64, ny as i64);
        let index = |(i, j): Cell| ((i - lo.0) * ny + (j - lo.1)) as usize;
        let mut at = vec![0u32; (nx * ny) as usize + 1];
        for &(c, _) in &put {
            at[index(c) + 1] += 1;
        }
        for c in 1..at.len() {
            at[c] += at[c - 1];
        }
        let mut items: Vec<T> = put.iter().map(|&(_, t)| t).collect();
        let mut fill = at.clone();
        for &(c, t) in &put {
            let next = &mut fill[index(c)];
            items[*next as usize] = t;
            *next += 1;
        }
        Grid { cells: Cells::Box { i0: lo.0, j0: lo.1, nx, ny }, at, items }
    }

    /// The items of cells `(i, j0)` to `(i, j1)`, cell after cell.
    pub fn column(&self, i: i64, j0: i64, j1: i64) -> &[T] {
        if j0 > j1 {
            return &[];
        }
        let (a, b) = match &self.cells {
            &Cells::Box { i0, j0: first, nx, ny } => {
                let (j0, j1) = (j0.max(first), j1.min(first + (ny - 1)));
                if i < i0 || i > i0 + (nx - 1) || j0 > j1 {
                    return &[];
                }
                let base = (i - i0) * ny;
                ((base + (j0 - first)) as usize, (base + (j1 - first)) as usize + 1)
            }
            Cells::Filled(cells) => (cells.partition_point(|&c| c < (i, j0)), cells.partition_point(|&c| c <= (i, j1))),
        };
        &self.items[self.at[a] as usize..self.at[b] as usize]
    }

    /// The items of the cells within `r` cells of `c`, column by column.
    pub fn around(&self, c: Cell, r: i64) -> impl Iterator<Item = T> + '_ {
        let cols = if r < 0 { 1..=0 } else { c.0.saturating_sub(r)..=c.0.saturating_add(r) };
        let (j0, j1) = if r < 0 { (1, 0) } else { (c.1.saturating_sub(r), c.1.saturating_add(r)) };
        cols.flat_map(move |i| self.column(i, j0, j1).iter().copied())
    }

    /// Each cell's items.
    pub fn lists(&self) -> impl Iterator<Item = &[T]> + '_ {
        self.at.windows(2).map(|w| &self.items[w[0] as usize..w[1] as usize])
    }
}

/// Hashes small integer keys by one folded multiply a word. The keys are coral's own, none from
/// outside.
#[derive(Default, Clone, Copy)]
pub(super) struct KeyHasher(u64);

impl Hasher for KeyHasher {
    fn finish(&self) -> u64 {
        self.0
    }
    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.write_u64(u64::from(b));
        }
    }
    fn write_i64(&mut self, v: i64) {
        self.write_u64(v as u64);
    }
    fn write_usize(&mut self, v: usize) {
        self.write_u64(v as u64);
    }
    fn write_u64(&mut self, v: u64) {
        let m = u128::from(self.0 ^ v.wrapping_add(0xa076_1d64_78bd_642f)) * 0x9e37_79b9_7f4a_7c15;
        self.0 = (m as u64 ^ (m >> 64) as u64).rotate_left(23);
    }
}

/// A map by small integer keys, looked up and never walked: its order means nothing.
pub(super) type KeyMap<K, V> = HashMap<K, V, BuildHasherDefault<KeyHasher>>;

/// `0..n` in groups of one root each, `root(i) <= i` being the group's first member: the groups
/// by their first member, each in order.
pub(super) fn groups(n: usize, mut root: impl FnMut(usize) -> usize) -> Vec<Vec<usize>> {
    let mut group = vec![usize::MAX; n];
    let mut out: Vec<Vec<usize>> = Vec::new();
    for i in 0..n {
        let r = root(i);
        if group[r] == usize::MAX {
            group[r] = out.len();
            out.push(Vec::new());
        }
        out[group[r]].push(i);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A packed grid answers as a map of lists does, whether its cells lie close or one is far
    /// off, and a far cell costs no table.
    #[test]
    fn a_grid_lists_what_a_map_of_lists_does() {
        let mut seed = 7u64;
        let mut next = |n: i64| {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            (seed >> 33) as i64 % n
        };
        let close: Vec<(Cell, usize)> = (0..400).map(|k| ((next(17) - 8, next(23) - 11), k)).collect();
        let far = [&close[..], &[((i64::MAX - 4, i64::MIN + 4), 400), ((1 << 40, 3), 401)]].concat();
        let max_cell = vec![((i64::MAX, i64::MAX), 1usize)];
        let min_cell = vec![((i64::MIN, i64::MIN), 2usize)];
        for (put, dense) in [(Vec::new(), false), (close, true), (far, false), (max_cell, true), (min_cell, true)] {
            let mut map: KeyMap<Cell, Vec<usize>> = KeyMap::default();
            for &(c, t) in &put {
                map.entry(c).or_default().push(t);
            }
            let grid = Grid::new(put.clone());
            assert_eq!(matches!(grid.cells, Cells::Box { .. }), dense);
            assert!(grid.at.len() as i128 <= DENSE + DENSE_PER_ITEM * put.len() as i128 + 1);
            assert_eq!(grid.lists().map(<[usize]>::len).sum::<usize>(), put.len());
            assert!(grid.column(0, 5, 2).is_empty());
            for &(c, _) in &put {
                assert!(grid.column(c.0, c.1.saturating_add(1), c.1.saturating_sub(1)).is_empty());
            }
            for c in (-10..=10).flat_map(|i| (-13..=13).map(move |j| (i, j))).chain(put.iter().map(|p| p.0)) {
                for r in 0..3 {
                    let want: Vec<usize> = (c.0.saturating_sub(r)..=c.0.saturating_add(r))
                        .flat_map(|i| (c.1.saturating_sub(r)..=c.1.saturating_add(r)).map(move |j| (i, j)))
                        .filter_map(|c| map.get(&c))
                        .flatten()
                        .copied()
                        .collect();
                    assert_eq!(grid.around(c, r).collect::<Vec<_>>(), want, "round {c:?} by {r}");
                }
            }
        }
        // Check KeyHasher does not algebraically collide (-1, y) with (0, -y - 1).
        for y in -16..=16i64 {
            let hash = |c: Cell| {
                let mut h = KeyHasher::default();
                h.write_i64(c.0);
                h.write_i64(c.1);
                h.finish()
            };
            assert_ne!(hash((-1, y)), hash((0, -y - 1)), "collision at y={y}");
        }
    }
}
