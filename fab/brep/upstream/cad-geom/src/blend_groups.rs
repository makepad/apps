//! Whether several blends made in one call kept apart, judged from the boxes of the faces of the
//! body before and after them (#6478): a pattern's copies of a round, blended together, give the
//! body one blend of each copy after the other gives only where no two copies' blends meet.

use std::collections::{BTreeMap, BTreeSet};

use crate::Aabb3;
use cad_values::Vec3;

/// Whether the faces a set of blends added or changed fall in groups that each lie near the picks
/// of exactly one copy.
///
/// `old` and `new` are the boxes of every face of the body before and after the blends, and
/// `copies` holds each copy's pick points, which lie on the edges it blends. A face of `new` whose
/// box matches an unused box of `old` within `tol` (a box worked out again from a rebuilt body may
/// differ in its last bits) is one the blends left alone. The others, each widened by `tol`, are
/// grouped with every one whose widened box meets theirs. A blend changes only the faces about its
/// edges, so two copies whose blends met would share a face, an edge or a vertex in `new`, and
/// their faces would fall in one group: the boxes hold their faces, so groups apart hold blends
/// apart.
///
/// `false` when a group lies within `tol` of two copies' picks, or of none (a change no copy
/// explains); `true` otherwise, also when nothing changed. Both the matching and the grouping sort
/// the boxes along x and sweep them, so the cost is about `n log n` for `n` faces when the boxes
/// do not pile up along x.
#[must_use]
pub fn blends_kept_apart(old: &[Aabb3], new: &[Aabb3], copies: &[Vec<Vec3>], tol: f64) -> bool {
    let changed = changed_boxes(old, new, tol);
    let groups = groups_of_meeting(&changed);
    // The copy each group lies near: one at most, and at least one.
    let mut owner: BTreeMap<usize, Option<usize>> = BTreeMap::new();
    for (b, group) in changed.iter().zip(groups.iter()) {
        let near: BTreeSet<usize> = copies
            .iter()
            .enumerate()
            .filter(|(_, picks)| picks.iter().any(|p| b.distance_to(*p) <= tol))
            .map(|(c, _)| c)
            .collect();
        let slot = owner.entry(*group).or_insert(None);
        for c in near {
            match *slot {
                None => *slot = Some(c),
                Some(o) if o == c => {}
                Some(_) => return false,
            }
        }
    }
    owner.values().all(Option::is_some)
}

/// The boxes of `new` with no match in `old` within `tol`, each widened by `tol`. Each box of
/// `old` matches one box of `new` at most.
fn changed_boxes(old: &[Aabb3], new: &[Aabb3], tol: f64) -> Vec<Aabb3> {
    let mut old: Vec<Aabb3> = old.to_vec();
    old.sort_by(|a, b| a.min.x.total_cmp(&b.min.x));
    let mut used = vec![false; old.len()];
    let same = |a: &Aabb3, b: &Aabb3| {
        let (ga, gb) = (a.inflated(tol), b.inflated(tol));
        ga.contains(b.min) && ga.contains(b.max) && gb.contains(a.min) && gb.contains(a.max)
    };
    let mut changed = Vec::new();
    for b in new {
        // The old boxes that can match start within `grown` along x, and stop past it.
        let grown = b.inflated(tol);
        let from = old.partition_point(|o| o.min.x < grown.min.x);
        let found = old
            .iter()
            .zip(used.iter())
            .enumerate()
            .skip(from)
            .take_while(|(_, (o, _))| o.min.x <= grown.max.x)
            .find(|(_, (o, u))| !**u && same(o, b))
            .map(|(i, _)| i);
        match found.and_then(|i| used.get_mut(i)) {
            Some(u) => *u = true,
            None => changed.push(grown),
        }
    }
    changed
}

/// For each box of `boxes`, the group it falls in: boxes whose boxes meet, directly or through
/// others, share one group (a union-find over a sweep along x). A group is named by one of its
/// boxes' places.
fn groups_of_meeting(boxes: &[Aabb3]) -> Vec<usize> {
    let mut order: Vec<usize> = (0..boxes.len()).collect();
    order.sort_by(|&a, &b| {
        let x = |i: usize| boxes.get(i).map_or(f64::INFINITY, |b| b.min.x);
        x(a).total_cmp(&x(b))
    });
    let mut parent: Vec<usize> = (0..boxes.len()).collect();
    for (k, &i) in order.iter().enumerate() {
        let Some(a) = boxes.get(i) else { continue };
        for &j in order.iter().skip(k + 1) {
            let Some(b) = boxes.get(j) else { continue };
            if b.min.x > a.max.x {
                break;
            }
            if a.meets(b) {
                let (ri, rj) = (root(&mut parent, i), root(&mut parent, j));
                if let Some(slot) = parent.get_mut(ri) {
                    *slot = rj;
                }
            }
        }
    }
    (0..boxes.len()).map(|i| root(&mut parent, i)).collect()
}

/// The root of `i` in the union-find `parent`, halving the path on the way.
fn root(parent: &mut [usize], mut i: usize) -> usize {
    while let Some(&p) = parent.get(i) {
        if p == i {
            break;
        }
        let up = parent.get(p).copied().unwrap_or(p);
        if let Some(slot) = parent.get_mut(i) {
            *slot = up;
        }
        i = p;
    }
    i
}

#[cfg(test)]
#[path = "blend_groups_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
