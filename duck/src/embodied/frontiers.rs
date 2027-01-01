//! Where the floor that is known ends, and how much there is to learn beyond. The map is only read: the same map and
//! the same place of the duck always give the same answer.
use crate::world::costmap::{Costmap, Ground, ACROSS, CELL_M};
use crate::world::Stance;
use std::cmp::Reverse;
use std::collections::BinaryHeap;

/// As many places are told at most, the most promising ones.
pub const TARGETS: usize = 8;
/// The duck does not see the floor right around its feet: that is no edge of what it knows, m.
const FEET_M: f32 = 0.35;
/// So many cells to each side of a place are counted for what there is to learn.
const AROUND: usize = 12;
/// Fewer unknown cells than that are a gap in the map, not a part of the room.
const LEAST_GAIN: u32 = 40;
/// How far apart two places are at least, m.
const APART_M: f32 = 0.5;
/// How much farther from a drop a place is than any walk must be, m.
const SPARE_M: f32 = CELL_M;

/// A safe place at the edge of the known floor, in the map's frame.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FrontierTarget {
    pub x: f32,
    pub y: f32,
    /// How long the way there is.
    pub dist_m: f32,
    /// How much unknown ground is around it, m².
    pub gain_score: f32,
}

/// What there is left to explore, the most to learn first.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Frontiers {
    pub targets: [Option<FrontierTarget>; TARGETS],
    /// How much of the map's square around the duck is known, m².
    pub explored_m2: f32,
}
const _: () = assert!(size_of::<Frontiers>() <= 256 && !std::mem::needs_drop::<Frontiers>());

impl Frontiers {
    /// The place to go to next: where the most is to be learned, no farther than that.
    pub fn best(&self, most_m: f32) -> Option<FrontierTarget> {
        self.targets.iter().flatten().find(|target| target.dist_m <= most_m).copied()
    }
}

/// Its tables are kept, so that a search allocates nothing.
pub struct FrontierFinder {
    /// The cheapest way to each cell, ten for a cell's side; `u32::MAX` where none was found.
    cost: Vec<u32>,
    open: BinaryHeap<Reverse<(u32, u32)>>,
    /// How many unknown cells there are above and to the left of each corner.
    unknown: Vec<u32>,
    /// What is to be learned, the way there, and the cell.
    edges: Vec<(u32, u32, u32)>,
}

impl Default for FrontierFinder {
    fn default() -> Self {
        let cells = ACROSS * ACROSS;
        Self { cost: vec![u32::MAX; cells], open: BinaryHeap::with_capacity(8 * cells), unknown: vec![0; (ACROSS + 1) * (ACROSS + 1)], edges: Vec::with_capacity(cells) }
    }
}

impl FrontierFinder {
    pub fn find(&mut self, map: &Costmap, stance: &Stance) -> Frontiers {
        let (grounds, mut out) = (map.grounds(), Frontiers::default());
        let known = grounds.iter().filter(|ground| **ground != Ground::Unknown).count();
        out.explored_m2 = known as f32 * CELL_M * CELL_M;
        let Some(start) = map.cell(stance.at) else { return out };
        self.count_unknown(grounds);
        self.spread(map, stance, start);
        self.edges.clear();
        for y in 1..ACROSS - 1 {
            for at in (1..ACROSS - 1).map(|x| y * ACROSS + x).filter(|at| self.cost[*at] != u32::MAX && grounds[*at] == Ground::Floor) {
                let is_edge = [at - 1, at + 1, at - ACROSS, at + ACROSS].iter().any(|next| grounds[*next] == Ground::Unknown);
                if !is_edge || map.cliff_rooms()[at] < SPARE_M || map.rooms()[at] < 0. || is_near(map.place(at), stance.at, FEET_M) {
                    continue;
                }
                let gain = self.gain(at);
                if gain >= LEAST_GAIN {
                    self.edges.push((gain, self.cost[at], at as u32));
                }
            }
        }
        self.edges.sort_unstable_by_key(|(gain, cost, at)| (Reverse(*gain), *cost, *at));
        let mut found = 0;
        for (gain, cost, at) in &self.edges {
            let [x, y] = map.place(*at as usize);
            if found == TARGETS {
                break;
            }
            if out.targets.iter().flatten().all(|other| !is_near([x, y], [other.x, other.y], APART_M)) {
                out.targets[found] = Some(FrontierTarget { x, y, dist_m: *cost as f32 * 0.1 * CELL_M, gain_score: *gain as f32 * CELL_M * CELL_M });
                found += 1;
            }
        }
        out
    }

    fn count_unknown(&mut self, grounds: &[Ground]) {
        const WIDE: usize = ACROSS + 1;
        for y in 0..ACROSS {
            let mut row = 0;
            for x in 0..ACROSS {
                row += u32::from(grounds[y * ACROSS + x] == Ground::Unknown);
                self.unknown[(y + 1) * WIDE + x + 1] = self.unknown[y * WIDE + x + 1] + row;
            }
        }
    }

    /// The unknown cells around that one.
    fn gain(&self, at: usize) -> u32 {
        let corner = |x: usize, y: usize| self.unknown[y * (ACROSS + 1) + x];
        let [(x0, x1), (y0, y1)] = [at % ACROSS, at / ACROSS].map(|v| (v.saturating_sub(AROUND), (v + AROUND + 1).min(ACROSS)));
        corner(x1, y1) + corner(x0, y0) - corner(x0, y1) - corner(x1, y0)
    }

    /// Finds the way to every cell that a walk over known, safe floor leads to.
    fn spread(&mut self, map: &Costmap, stance: &Stance, start: usize) {
        self.cost.fill(u32::MAX);
        self.open.clear();
        self.cost[start] = 0;
        self.open.push(Reverse((0, start as u32)));
        while let Some(Reverse((cost, at))) = self.open.pop() {
            let at = at as usize;
            let (x, y) = (at % ACROSS, at / ACROSS);
            if cost > self.cost[at] || x == 0 || y == 0 || x == ACROSS - 1 || y == ACROSS - 1 {
                continue;
            }
            for (step, next) in [(10, at - 1), (10, at + 1), (10, at - ACROSS), (10, at + ACROSS), (14, at - ACROSS - 1), (14, at - ACROSS + 1), (14, at + ACROSS - 1), (14, at + ACROSS + 1)] {
                let may_go = match map.grounds()[next] {
                    Ground::Obstacle | Ground::Cliff => false,
                    Ground::Floor if map.rooms()[next] >= 0. => true,
                    // It stands there already, whatever it knows of it.
                    Ground::Floor | Ground::Unknown => is_near(map.place(next), stance.at, FEET_M),
                };
                if may_go && cost + step < self.cost[next] {
                    self.cost[next] = cost + step;
                    self.open.push(Reverse((cost + step, next as u32)));
                }
            }
        }
    }
}

fn is_near(a: [f32; 2], b: [f32; 2], within: f32) -> bool {
    (a[0] - b[0]).hypot(a[1] - b[1]) < within
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_alloc::measured;

    /// Known floor 1.5 m around the duck. To the right of y = -0.6 it drops, and a wall stands at x = 1.
    fn table([x, y]: [f32; 2]) -> Ground {
        match () {
            _ if x.hypot(y) > 1.5 => Ground::Unknown,
            _ if y < -0.6 => Ground::Cliff,
            _ if (1. ..1.1).contains(&x) => Ground::Obstacle,
            _ => Ground::Floor,
        }
    }

    #[test]
    fn it_goes_where_most_is_unknown_and_never_near_a_drop_or_through_a_wall() {
        let map = Costmap::drawn(table);
        let mut finder = FrontierFinder::default();
        let found = finder.find(&map, &Stance::default());
        let targets: Vec<_> = found.targets.iter().flatten().copied().collect();
        assert!(targets.len() > 2 && targets.windows(2).all(|pair| pair[0].gain_score >= pair[1].gain_score), "{targets:?}");
        for target in &targets {
            let at = [target.x, target.y];
            assert!(map.ground(at) == Ground::Floor && map.cliff_room(at) >= SPARE_M && map.room(at) >= 0., "{target:?}");
            assert!(target.y > -0.6 + 0.12 && target.x < 1., "{target:?}");
            assert!(target.dist_m >= target.x.hypot(target.y) - CELL_M && target.gain_score > 0., "{target:?}");
        }
        for (i, a) in targets.iter().enumerate() {
            assert!(targets[..i].iter().all(|b| !is_near([a.x, a.y], [b.x, b.y], APART_M)));
        }
        assert!((found.explored_m2 - std::f32::consts::PI * 1.5 * 1.5).abs() < 0.2, "{}", found.explored_m2);
        // The same again, and for nothing.
        let mut again = Frontiers::default();
        assert_eq!(measured(|| again = finder.find(&map, &Stance::default())), 0);
        assert_eq!((again, FrontierFinder::default().find(&map, &Stance::default())), (found, found));
        // No farther than it may go, and the best of those.
        assert_eq!(found.best(0.5), None);
        assert_eq!(found.best(f32::INFINITY), found.targets[0]);
    }

    #[test]
    fn a_room_that_is_known_or_closed_leaves_nothing_to_explore() {
        let mut finder = FrontierFinder::default();
        for ground in [Ground::Floor, Ground::Unknown] {
            let found = finder.find(&Costmap::drawn(|_| ground), &Stance::default());
            assert_eq!(found.targets, [None; TARGETS], "{ground:?}");
        }
        // All around is a drop.
        let island = |[x, y]: [f32; 2]| if x.hypot(y) < 0.8 { Ground::Floor } else if x.hypot(y) < 1.2 { Ground::Cliff } else { Ground::Unknown };
        assert_eq!(finder.find(&Costmap::drawn(island), &Stance::default()).targets, [None; TARGETS]);
        // Nobody knows where it is.
        assert_eq!(finder.find(&Costmap::drawn(table), &Stance { at: [f32::NAN, 0.], ..Stance::default() }), Frontiers { explored_m2: finder.find(&Costmap::drawn(table), &Stance::default()).explored_m2, ..Frontiers::default() });
    }
}
