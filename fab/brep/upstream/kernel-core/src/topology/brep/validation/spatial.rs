//! Call-local spatial candidates. Iterative balanced construction and traversal;
//! no recursion. Native predicates still decide acceptance, in original order.
use crate::geom::extent3d::Extent3d;
use crate::math::Point3;

#[derive(Clone)]
struct Entry {
    ordinal: usize,
    bbox: Extent3d,
}
struct Node {
    bbox: Extent3d,
    children: Option<(usize, usize)>,
    entries: Vec<usize>,
}

pub(crate) struct SpatialIndex {
    entries: Vec<Entry>,
    nodes: Vec<Node>,
    unbounded: Vec<usize>,
    len: usize,
}

fn finite(b: &Extent3d) -> bool {
    (0..3).all(|axis| {
        b.min_at(axis).is_finite() && b.max_at(axis).is_finite() && b.min_at(axis) <= b.max_at(axis)
    })
}
impl SpatialIndex {
    pub(crate) fn new(boxes: impl IntoIterator<Item = Option<Extent3d>>) -> Self {
        let mut entries = Vec::new();
        let mut unbounded = Vec::new();
        let mut len = 0;
        for (ordinal, bbox) in boxes.into_iter().enumerate() {
            len += 1;
            if let Some(bbox) = bbox.filter(finite) {
                entries.push(Entry { ordinal, bbox });
            } else {
                unbounded.push(ordinal);
            }
        }
        let mut out = Self {
            entries,
            nodes: Vec::new(),
            unbounded,
            len,
        };
        if out.entries.is_empty() {
            return out;
        }
        let bounds = out.entries.iter().skip(1).fold(
            out.entries.first().map_or_else(Extent3d::new, |e| e.bbox),
            |b, e| b.union(&e.bbox),
        );
        out.nodes.push(Node {
            bbox: bounds,
            children: None,
            entries: Vec::new(),
        });
        let mut pending = vec![(0, 0, out.entries.len(), 0)];
        while let Some((node, begin, end, axis)) = pending.pop() {
            if end - begin <= 8 {
                if let Some(n) = out.nodes.get_mut(node) {
                    n.entries.extend(begin..end);
                }
                continue;
            }
            if let Some(slice) = out.entries.get_mut(begin..end) {
                slice.sort_by(|a, b| {
                    a.bbox
                        .min_at(axis)
                        .total_cmp(&b.bbox.min_at(axis))
                        .then(a.ordinal.cmp(&b.ordinal))
                });
            }
            let mid = begin + (end - begin) / 2;
            let left = out.nodes.len();
            for (start, stop) in [(begin, mid), (mid, end)] {
                let bbox = out
                    .entries
                    .get(start)
                    .map_or_else(Extent3d::new, |e| e.bbox);
                let bbox = out
                    .entries
                    .get(start + 1..stop)
                    .unwrap_or_default()
                    .iter()
                    .fold(bbox, |b, e| b.union(&e.bbox));
                out.nodes.push(Node {
                    bbox,
                    children: None,
                    entries: Vec::new(),
                });
            }
            if let Some(n) = out.nodes.get_mut(node) {
                n.children = Some((left, left + 1));
            }
            pending.push((left + 1, mid, end, (axis + 1) % 3));
            pending.push((left, begin, mid, (axis + 1) % 3));
        }
        out
    }
    /// The ordinals, ascending, of the boxes `keep` accepts, and of those without a finite
    /// box. `keep` must accept every box that holds one it accepts.
    pub(crate) fn select(&self, keep: impl Fn(&Extent3d) -> bool) -> Vec<usize> {
        let mut result = self.unbounded.clone();
        let mut pending = Vec::new();
        if !self.nodes.is_empty() {
            pending.push(0);
        }
        while let Some(i) = pending.pop() {
            let Some(n) = self.nodes.get(i) else {
                continue;
            };
            if !keep(&n.bbox) {
                continue;
            }
            if let Some((left, right)) = n.children {
                pending.push(right);
                pending.push(left);
            } else {
                for &i in &n.entries {
                    if let Some(e) = self.entries.get(i) {
                        if keep(&e.bbox) {
                            result.push(e.ordinal);
                        }
                    }
                }
            }
        }
        result.sort_unstable();
        result
    }
    pub(crate) fn boxes_in_box(&self, bbox: &Extent3d, tol: f64) -> Vec<usize> {
        if !finite(bbox) || !tol.is_finite() || tol < 0.0 {
            return (0..self.len).collect();
        }
        self.select(|node| !bbox.are_disjoint(node, tol))
    }
    pub(crate) fn near_point(&self, p: Point3, tol: f64) -> Vec<usize> {
        if ![p.x, p.y, p.z, tol].iter().all(|x| x.is_finite()) || tol < 0.0 {
            return (0..self.len).collect();
        }
        self.select(|b| {
            (0..3).all(|axis| {
                let q = match axis {
                    0 => p.x,
                    1 => p.y,
                    _ => p.z,
                };
                !((q > b.max_at(axis) && q - b.max_at(axis) > tol)
                    || (q < b.min_at(axis) && b.min_at(axis) - q > tol))
            })
        })
    }
}

#[cfg(test)]
#[path = "spatial_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "spatial__numeric_tests.rs"]
mod numeric_tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
