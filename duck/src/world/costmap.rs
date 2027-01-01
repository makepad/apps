//! Where the duck can walk, and how it gets there. The grid is read off the voxels' columns; nothing is kept
//! here that is not in the map. Whoever walks by it never steps where no floor was seen: it looks first.
use super::entities::{EntityKind, Label, WorldEntity};
use super::voxel_map::{ChunkKey, SparseVoxelMap, CELLS, CHUNK_M, DROP_M, FLOOR_M, SIDE};
use super::{wrap, DuckWorldMap, Stance};
use crate::link::SkillRequest;
use crate::types::DuckSource;
use std::cmp::Reverse;
use std::collections::BinaryHeap;

pub const CELL_M: f32 = 0.04;
/// Cells along a chunk's side, and chunks and cells along the grid's.
const PER_CHUNK: usize = 8;
const CHUNKS: usize = 26;
pub const ACROSS: usize = CHUNKS * PER_CHUNK;
/// What is higher than this does not touch the duck, m.
const OVERHEAD_M: f32 = 0.3;
/// How far down a drop is looked for, in chunks.
const DEEPEST: i16 = -4;
/// How far the duck's middle keeps from things, and from drops, m.
const OBSTACLE_KEEP: f32 = 0.09;
const CLIFF_KEEP: f32 = 0.12;
/// So many cells around a drop are told how much room they have to it. The others have plenty.
const CLIFF_REACH: usize = 5;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum Ground {
    #[default]
    Unknown,
    Floor,
    Obstacle,
    /// Also where something stands at it, or in it: nothing excuses a drop.
    Cliff,
}

/// 8 m of the room around the duck.
pub struct Costmap {
    ground: Vec<Ground>,
    /// How far the duck's middle may still go towards the nearest hazard, m; below zero it is too near.
    room: Vec<f32>,
    /// The same towards the nearest drop alone, which nothing excuses. It is never too much, wherever in the
    /// two cells the duck and the drop are.
    cliff_room: Vec<f32>,
    /// The first cell's chunk.
    origin: Option<[i16; 2]>,
    /// The voxels' clock at the last refresh.
    seen: u32,
    /// Counts the changes.
    pub revision: u32,
    columns: Vec<[i16; 2]>,
}

impl Default for Costmap {
    fn default() -> Self {
        Self { ground: vec![Ground::Unknown; ACROSS * ACROSS], room: vec![1.; ACROSS * ACROSS], cliff_room: vec![1.; ACROSS * ACROSS], origin: None, seen: 0, revision: 0, columns: Vec::new() }
    }
}

impl Costmap {
    pub fn cell(&self, at: [f32; 2]) -> Option<usize> {
        let origin = self.origin?;
        let [x, y] = [0, 1].map(|i| ((at[i] - f32::from(origin[i]) * CHUNK_M) / CELL_M).floor());
        let inside = |v: f32| (0. ..ACROSS as f32).contains(&v);
        (inside(x) && inside(y)).then(|| y as usize * ACROSS + x as usize)
    }

    /// The middle of a cell.
    pub fn place(&self, cell: usize) -> [f32; 2] {
        let origin = self.origin.unwrap_or_default();
        let at = [cell % ACROSS, cell / ACROSS];
        [0, 1].map(|i| f32::from(origin[i]) * CHUNK_M + (at[i] as f32 + 0.5) * CELL_M)
    }

    pub fn ground(&self, at: [f32; 2]) -> Ground {
        self.cell(at).map_or(Ground::Unknown, |cell| self.ground[cell])
    }

    pub fn grounds(&self) -> &[Ground] {
        &self.ground
    }

    /// [`Self::room`] and [`Self::cliff_room`] of every cell.
    pub fn rooms(&self) -> &[f32] {
        &self.room
    }

    pub fn cliff_rooms(&self) -> &[f32] {
        &self.cliff_room
    }

    /// One that is drawn by hand, with the duck in its middle.
    #[cfg(test)]
    pub(crate) fn drawn(ground: impl Fn([f32; 2]) -> Ground) -> Self {
        let mut map = Self { origin: Some([-(CHUNKS as i16) / 2; 2]), ..Self::default() };
        (0..ACROSS * ACROSS).for_each(|cell| map.ground[cell] = ground(map.place(cell)));
        map.measure_room();
        map
    }

    /// How much room there is to the nearest hazard, m; below zero the duck should not be there.
    pub fn room(&self, at: [f32; 2]) -> f32 {
        self.cell(at).map_or(0., |cell| self.room[cell])
    }

    /// The same for drops alone.
    pub fn cliff_room(&self, at: [f32; 2]) -> f32 {
        self.cell(at).map_or(0., |cell| self.cliff_room[cell])
    }

    /// The same for the obstacles nearby alone, without those that are the spared thing itself.
    fn obstacle_room(&self, at: [f32; 2], spared: Spared) -> f32 {
        const REACH: isize = (OBSTACLE_KEEP / CELL_M) as isize + 1;
        let Some(middle) = self.cell(at) else { return 0. };
        let (cx, cy) = ((middle % ACROSS) as isize, (middle / ACROSS) as isize);
        let mut room = 1f32;
        for y in (cy - REACH).max(0)..=(cy + REACH).min(ACROSS as isize - 1) {
            for x in (cx - REACH).max(0)..=(cx + REACH).min(ACROSS as isize - 1) {
                let cell = y as usize * ACROSS + x as usize;
                let [x, y] = self.place(cell);
                if self.ground[cell] == Ground::Obstacle && !spared.covers([x, y]) {
                    room = room.min((x - at[0]).hypot(y - at[1]) - CELL_M * 0.5 - OBSTACLE_KEEP);
                }
            }
        }
        room
    }

    /// Exact shortest distance from point `p` to the AABB of a grid cell centered at `place`.
    fn cell_dist(p: [f32; 2], place: [f32; 2]) -> f32 {
        let [dx, dy] = [0, 1].map(|i| ((place[i] - p[i]).abs() - CELL_M * 0.5).max(0.));
        dx.hypot(dy)
    }

    /// Exact minimum Euclidean distance between the continuous step segment `from -> to`
    /// (`P(t) = from + t * ahead`, `t in [0, len]`) and a grid cell AABB centered at `place`.
    fn segment_cell_dist(from: [f32; 2], ahead: [f32; 2], len: f32, place: [f32; 2]) -> f32 {
        let h = CELL_M * 0.5;
        let (min_x, max_x) = (place[0] - h, place[0] + h);
        let (min_y, max_y) = (place[1] - h, place[1] + h);
        // 1. Exact slab test: if the segment intersects the cell AABB, minimum distance is 0.
        let mut t_lo = 0.0f32;
        let mut t_hi = len;
        let mut hits = true;
        for (p0, d, lo, hi) in [(from[0], ahead[0], min_x, max_x), (from[1], ahead[1], min_y, max_y)] {
            if d.abs() < 1e-12 {
                if p0 < lo || p0 > hi {
                    hits = false;
                    break;
                }
            } else {
                let mut a = (lo - p0) / d;
                let mut b = (hi - p0) / d;
                if a > b {
                    std::mem::swap(&mut a, &mut b);
                }
                t_lo = t_lo.max(a);
                t_hi = t_hi.min(b);
                if t_lo > t_hi {
                    hits = false;
                    break;
                }
            }
        }
        if hits {
            return 0.;
        }
        // 2. Non-intersecting segment vs AABB: closest pair uses either a segment endpoint
        //    (from or to) or an interior point on the segment closest to one of the 4 AABB corners.
        let to = [from[0] + ahead[0] * len, from[1] + ahead[1] * len];
        let mut best = Self::cell_dist(from, place).min(Self::cell_dist(to, place));
        for corner in [[min_x, min_y], [min_x, max_y], [max_x, min_y], [max_x, max_y]] {
            let t = (corner[0] - from[0]) * ahead[0] + (corner[1] - from[1]) * ahead[1];
            if t > 0. && t < len {
                let pt = [from[0] + ahead[0] * t, from[1] + ahead[1] * t];
                best = best.min((corner[0] - pt[0]).hypot(corner[1] - pt[1]));
            }
        }
        best
    }

    /// True if the continuous step segment `from + [0, len] * ahead` comes within `CLIFF_KEEP`
    /// of any individual known drop cell AND strictly closer to that cell than `from` is.
    fn nears_any_cliff_along_step(&self, from: [f32; 2], ahead: [f32; 2], len: f32) -> bool {
        let to = [from[0] + ahead[0] * len, from[1] + ahead[1] * len];
        let (Some(c0), Some(c1)) = (self.cell(from), self.cell(to)) else { return true };
        const REACH: isize = (CLIFF_KEEP / CELL_M) as isize + 2;
        let (x0, y0) = ((c0 % ACROSS) as isize, (c0 / ACROSS) as isize);
        let (x1, y1) = ((c1 % ACROSS) as isize, (c1 / ACROSS) as isize);
        let min_x = (x0.min(x1) - REACH).max(0);
        let max_x = (x0.max(x1) + REACH).min(ACROSS as isize - 1);
        let min_y = (y0.min(y1) - REACH).max(0);
        let max_y = (y0.max(y1) + REACH).min(ACROSS as isize - 1);
        for y in min_y..=max_y {
            for x in min_x..=max_x {
                let cell = y as usize * ACROSS + x as usize;
                if self.ground[cell] == Ground::Cliff {
                    let place = self.place(cell);
                    let from_gap = Self::cell_dist(from, place);
                    let min_gap = Self::segment_cell_dist(from, ahead, len, place);
                    if min_gap < CLIFF_KEEP && min_gap < from_gap {
                        return true;
                    }
                }
            }
        }
        false
    }

    /// Reads everything anew at the next refresh: the map has dropped some of what this was read from.
    pub fn forget(&mut self) {
        self.origin = None;
    }

    /// Catches up with the voxels. It costs nothing where nothing changed.
    pub fn refresh(&mut self, voxels: &SparseVoxelMap, at: [f32; 2]) {
        let middle = at.map(|v| (v / CHUNK_M).floor().clamp(-30_000., 30_000.) as i16 - CHUNKS as i16 / 2);
        let is_near = |origin: [i16; 2]| (0..2).all(|i| origin[i].abs_diff(middle[i]) <= 4);
        let has_moved = !self.origin.is_some_and(is_near);
        if has_moved {
            self.origin = Some(middle);
            self.ground.fill(Ground::Unknown);
        } else if self.seen == voxels.clock() {
            return;
        }
        let origin = self.origin.unwrap_or(middle);
        let mut columns = std::mem::take(&mut self.columns);
        columns.clear();
        for chunk in voxels.chunks().iter().filter(|chunk| has_moved || chunk.version > self.seen) {
            let ChunkKey(x, y, z) = chunk.key;
            let is_inside = [(x, origin[0]), (y, origin[1])].iter().all(|(key, first)| (0..CHUNKS as i32).contains(&(i32::from(*key) - i32::from(*first))));
            if is_inside && (DEEPEST..=0).contains(&z) {
                columns.push([x, y]);
            }
        }
        columns.sort_unstable();
        columns.dedup();
        for column in &columns {
            self.read_column(voxels, *column, origin);
        }
        self.columns = columns;
        self.seen = voxels.clock();
        self.measure_room();
        self.revision = self.revision.wrapping_add(1);
    }

    fn read_column(&mut self, voxels: &SparseVoxelMap, [x, y]: [i16; 2], origin: [i16; 2]) {
        #[derive(Clone, Copy, Default)]
        struct Tally {
            floor: u16,
            obstacle: u16,
            below: u16,
            voids: u16,
            /// A part of the cell where more looks went through the floor than met it.
            is_open: bool,
        }
        let mut tallies = [Tally::default(); PER_CHUNK * PER_CHUNK];
        // Floor and voids of each voxel's own column: the floor beside a drop does not fill it.
        let mut parts = [(0u16, 0u16); SIDE * SIDE];
        for z in DEEPEST..=0 {
            let Some(chunk) = voxels.chunk(ChunkKey(x, y, z)) else { continue };
            for cell in 0..CELLS {
                let voxel = &chunk.cells[cell];
                if voxel.hits == 0 && voxel.voids == 0 {
                    continue;
                }
                let tally = &mut tallies[cell / SIDE % SIDE / 2 * PER_CHUNK + cell % SIDE / 2];
                let part = &mut parts[cell % (SIDE * SIDE)];
                tally.voids += u16::from(voxel.voids);
                part.1 += u16::from(voxel.voids);
                let hits = u16::from(voxel.hits);
                match chunk.point(cell)[2] {
                    height if height.abs() < FLOOR_M => (tally.floor, part.0) = (tally.floor + hits, part.0 + hits),
                    height if (FLOOR_M..OVERHEAD_M).contains(&height) => tally.obstacle += hits,
                    height if height < DROP_M => tally.below += hits,
                    _ => {}
                }
            }
        }
        for (i, (floor, voids)) in parts.iter().enumerate() {
            tallies[i / SIDE / 2 * PER_CHUNK + i % SIDE / 2].is_open |= *voids >= 2 && voids > floor;
        }
        let corner = [x - origin[0], y - origin[1]].map(|v| v as usize * PER_CHUNK);
        for (i, tally) in tallies.iter().enumerate() {
            let ground = if tally.is_open || tally.voids >= 2 && tally.voids > tally.floor || tally.floor == 0 && tally.below >= 2 {
                Ground::Cliff
            } else if tally.obstacle >= 2 {
                Ground::Obstacle
            } else if tally.floor > 0 {
                Ground::Floor
            } else {
                Ground::Unknown
            };
            self.ground[(corner[1] + i / PER_CHUNK) * ACROSS + corner[0] + i % PER_CHUNK] = ground;
        }
    }

    /// The distance to the nearest hazard for every cell: to obstacles in two passes, which is a little too
    /// much across the rows, and to drops as exactly as the cells allow.
    fn measure_room(&mut self) {
        for (room, ground) in self.room.iter_mut().zip(&self.ground) {
            // From its edge, which is half a cell nearer than its middle.
            *room = if *ground == Ground::Obstacle { -OBSTACLE_KEEP - CELL_M * 0.5 } else { 1. };
        }
        (0..ACROSS * ACROSS).for_each(|at| Self::settle(&mut self.room, at, true));
        (0..ACROSS * ACROSS).rev().for_each(|at| Self::settle(&mut self.room, at, false));
        self.cliff_room.fill(1.);
        // From the nearest corner of the one cell to the nearest of the other.
        let gap = |cells: usize| cells.saturating_sub(1) as f32;
        let rooms: [[f32; CLIFF_REACH + 1]; CLIFF_REACH + 1] = std::array::from_fn(|y| std::array::from_fn(|x| (gap(x).hypot(gap(y)) - CLIFF_KEEP / CELL_M) * CELL_M));
        for at in (0..ACROSS * ACROSS).filter(|at| self.ground[*at] == Ground::Cliff) {
            let (cx, cy) = (at % ACROSS, at / ACROSS);
            let is_inner = cx > 0 && cy > 0 && cx < ACROSS - 1 && cy < ACROSS - 1 && [at - 1, at + 1, at - ACROSS, at + ACROSS].iter().all(|next| self.ground[*next] == Ground::Cliff);
            if is_inner {
                // The drops around it are nearer to everything that is no drop.
                self.cliff_room[at] = rooms[0][0];
                continue;
            }
            for y in cy.saturating_sub(CLIFF_REACH)..=(cy + CLIFF_REACH).min(ACROSS - 1) {
                for x in cx.saturating_sub(CLIFF_REACH)..=(cx + CLIFF_REACH).min(ACROSS - 1) {
                    let room = &mut self.cliff_room[y * ACROSS + x];
                    *room = room.min(rooms[y.abs_diff(cy)][x.abs_diff(cx)]);
                }
            }
        }
        for (room, cliff_room) in self.room.iter_mut().zip(&self.cliff_room) {
            *room = room.min(*cliff_room);
        }
    }

    fn settle(room: &mut [f32], at: usize, is_forward: bool) {
        const DIAGONAL: f32 = CELL_M * std::f32::consts::SQRT_2;
        let (x, y) = (at % ACROSS, at / ACROSS);
        if x == 0 || y == 0 || x == ACROSS - 1 || y == ACROSS - 1 {
            return;
        }
        let near = if is_forward { [at - 1, at - ACROSS, at - ACROSS - 1, at - ACROSS + 1] } else { [at + 1, at + ACROSS, at + ACROSS + 1, at + ACROSS - 1] };
        let straight = room[near[0]].min(room[near[1]]) + CELL_M;
        let across = room[near[2]].min(room[near[3]]) + DIAGONAL;
        room[at] = room[at].min(straight).min(across);
    }

    /// The nearest cell of that ground within 1.5 m: how far, and which way from ahead.
    pub fn nearest(&self, ground: Ground, stance: &Stance) -> Option<(f32, f32)> {
        const REACH: isize = (1.5 / CELL_M) as isize;
        let middle = self.cell(stance.at)?;
        let (cx, cy) = ((middle % ACROSS) as isize, (middle / ACROSS) as isize);
        let mut best: Option<(isize, usize)> = None;
        for y in (cy - REACH).max(0)..=(cy + REACH).min(ACROSS as isize - 1) {
            for x in (cx - REACH).max(0)..=(cx + REACH).min(ACROSS as isize - 1) {
                let at = y as usize * ACROSS + x as usize;
                let far = (x - cx).pow(2) + (y - cy).pow(2);
                if self.ground[at] == ground && far <= REACH * REACH && best.is_none_or(|(near, _)| far < near) {
                    best = Some((far, at));
                }
            }
        }
        best.map(|(_, at)| stance.to(self.place(at)))
    }

    /// Whether the ground is known in every cell that the feet's way ahead touches, up to `reach`. What is
    /// under a `spared` thing does not count.
    fn is_seen(&self, stance: &Stance, reach: f32, spared: Option<Spared>) -> bool {
        self.is_all(stance, [UNDERFOOT_M, reach], |ground, place| ground != Ground::Unknown || spared.is_some_and(|spared| spared.hides(place)))
    }

    /// Whether the feet meet a known drop within the next step, or stand on one.
    fn meets_cliff(&self, stance: &Stance) -> bool {
        !self.is_all(stance, [0., STEP_M], |ground, _| ground != Ground::Cliff)
    }

    /// Whether `is_fine` holds for the ground and the middle of every cell that the way ahead touches, be it with
    /// a corner: between two distances from the duck's middle, and as wide as its feet stand.
    fn is_all(&self, stance: &Stance, [from, to]: [f32; 2], is_fine: impl Fn(Ground, [f32; 2]) -> bool) -> bool {
        /// More than the rounding.
        const TOUCH: f32 = 1e-5;
        let Some(origin) = self.origin else { return false };
        let corner = origin.map(|v| f32::from(v) * CHUNK_M);
        let ahead = stance.ahead();
        let [cos, sin] = ahead.map(f32::abs);
        // Half of what a cell covers of the way's own directions, and half of what the way covers of the grid's.
        let wide = CELL_M * 0.5 * (cos + sin) + TOUCH;
        let (middle, long) = ((from + to) * 0.5, (to - from) * 0.5);
        let half = [cos * long + sin * FOOT_M + TOUCH, sin * long + cos * FOOT_M + TOUCH];
        let cells = [0, 1].map(|i| {
            let middle = stance.at[i] + ahead[i] * middle - corner[i];
            [middle - half[i], middle + half[i]].map(|v| (v / CELL_M).floor() as isize)
        });
        let across = 0..ACROSS as isize;
        (cells[1][0]..=cells[1][1]).all(|y| {
            (cells[0][0]..=cells[0][1]).all(|x| {
                let place = [corner[0] + (x as f32 + 0.5) * CELL_M, corner[1] + (y as f32 + 0.5) * CELL_M];
                let [dx, dy] = [place[0] - stance.at[0], place[1] - stance.at[1]];
                let (far, left) = (dx * ahead[0] + dy * ahead[1], dy * ahead[0] - dx * ahead[1]);
                let is_inside = across.contains(&x) && across.contains(&y);
                let ground = if is_inside { self.ground[y as usize * ACROSS + x as usize] } else { Ground::Unknown };
                (far - middle).abs() - wide > long || left.abs() - wide > FOOT_M || is_fine(ground, place)
            })
        })
    }

    /// Whether the straight way between two places is known floor with room to spare.
    fn is_clear(&self, a: [f32; 2], b: [f32; 2]) -> bool {
        let far = (b[0] - a[0]).hypot(b[1] - a[1]);
        let steps = (far / (CELL_M * 0.5)).ceil().max(1.);
        (0..=steps as usize).all(|i| {
            let at = [0, 1].map(|axis| a[axis] + (b[axis] - a[axis]) * i as f32 / steps);
            self.cell(at).is_some_and(|cell| self.ground[cell] == Ground::Floor && self.room[cell] >= 0.)
        })
    }
}

/// A thing that the duck means to touch: its place, and how far around that it reaches itself.
#[derive(Clone, Copy, Debug)]
struct Spared {
    at: [f32; 2],
    radius: f32,
}

impl Spared {
    /// Whether an obstacle in the cell around `place` is the thing itself: it may be measured a cell off.
    fn covers(&self, place: [f32; 2]) -> bool {
        (place[0] - self.at[0]).hypot(place[1] - self.at[1]) < self.radius + CELL_M
    }

    /// Whether it lies on all of the cell around `place`, up to the farthest corner, and so hides its floor.
    fn hides(&self, place: [f32; 2]) -> bool {
        let [dx, dy] = [0, 1].map(|i| (place[i] - self.at[i]).abs() + CELL_M * 0.5);
        dx.hypot(dy) <= self.radius
    }
}

/// Where to go: any place within `within` of `at`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Goal {
    pub at: [f32; 2],
    pub within: f32,
}

/// A* over the grid's cells. Its tables are kept, so that a search allocates nothing once it was warm.
pub struct Planner {
    cost: Vec<u32>,
    from: Vec<u32>,
    /// The search that wrote a cell's cost: older ones do not count.
    stamp: Vec<u32>,
    search: u32,
    open: BinaryHeap<Reverse<(u32, u32)>>,
}

impl Default for Planner {
    fn default() -> Self {
        let cells = ACROSS * ACROSS;
        Self { cost: vec![0; cells], from: vec![0; cells], stamp: vec![0; cells], search: 0, open: BinaryHeap::with_capacity(cells) }
    }
}

impl Planner {
    /// The cheapest way there, from the start to the goal, or false if there is none.
    pub fn plan(&mut self, map: &Costmap, start: [f32; 2], goal: Goal, path: &mut Vec<[f32; 2]>) -> bool {
        path.clear();
        // What is not finite is nowhere.
        let Some(start) = map.cell(start).filter(|_| goal.at.iter().chain([&goal.within]).all(|v| v.is_finite())) else { return false };
        self.search = self.search.wrapping_add(1);
        if self.search == 0 {
            self.stamp.fill(0);
            self.search = 1;
        }
        self.open.clear();
        let left = |cell: usize| {
            let [x, y] = map.place(cell);
            ((x - goal.at[0]).hypot(y - goal.at[1]) - goal.within).max(0.)
        };
        // Ten for a cell's side. A little less than the distance, as a diagonal counts 14.
        // A goal that no way leads to must not run over either: no way in the grid costs a billion.
        let ahead = |cell: usize| (left(cell) / CELL_M * 9.8).min(1e9) as u32;
        (self.cost[start], self.from[start], self.stamp[start]) = (0, start as u32, self.search);
        self.open.push(Reverse((ahead(start), start as u32)));
        while let Some(Reverse((rank, at))) = self.open.pop() {
            let at = at as usize;
            let cost = self.cost[at];
            if rank > cost + ahead(at) {
                continue;
            }
            if left(at) <= CELL_M * 0.71 {
                let mut cell = at;
                while cell != start {
                    path.push(map.place(cell));
                    cell = self.from[cell] as usize;
                }
                path.reverse();
                return true;
            }
            let (x, y) = (at % ACROSS, at / ACROSS);
            if x == 0 || y == 0 || x == ACROSS - 1 || y == ACROSS - 1 {
                continue;
            }
            for (step, next) in [(10, at - 1), (10, at + 1), (10, at - ACROSS), (10, at + ACROSS), (14, at - ACROSS - 1), (14, at - ACROSS + 1), (14, at + ACROSS - 1), (14, at + ACROSS + 1)] {
                let (ground, room) = (map.ground[next], map.room[next]);
                // A duck that is too near something already may still walk away from it.
                if matches!(ground, Ground::Obstacle | Ground::Cliff) || room < 0. && room <= map.room[at] {
                    continue;
                }
                let weight = if ground == Ground::Unknown { 3 } else if room < 0.06 { 2 } else { 1 };
                let new = cost + step * weight;
                if self.stamp[next] != self.search || new < self.cost[next] {
                    (self.cost[next], self.from[next], self.stamp[next]) = (new, at as u32, self.search);
                    self.open.push(Reverse((new + ahead(next), next as u32)));
                }
            }
        }
        false
    }
}

/// How fast the duck is asked to walk. A policy stands still when it is asked for less than it learned.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Gait {
    /// Forward, m/s, and turning on the spot, rad/s.
    pub walk: f32,
    pub turn: f32,
    /// How far before its middle the ball lies when it kicks, m.
    pub strike: f32,
}

impl Gait {
    pub fn of(source: DuckSource) -> Self {
        match source {
            DuckSource::Sim => Self { walk: 0.3, turn: 1.2, strike: 0.085 },
            // The most that a real one is asked for elsewhere too. It kicks from where it lined up: how far
            // its kick reaches was not measured yet.
            DuckSource::LiveLink => Self { walk: 0.15, turn: 0.8, strike: STAGE_M },
        }
    }
}

/// What the duck was asked to do by itself.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Errand {
    /// "Come over": to a person, face to face.
    ApproachPerson,
    /// "Follow me": as long as nobody says otherwise.
    FollowPerson,
    /// "Kick the ball": the one that the words fit.
    AlignAndKickBall(Label),
    /// Beside a thing.
    GoTo(Label),
    /// Onto a place on the floor, in the map's frame.
    GoToPoint([f32; 2]),
    /// Turns until the thing is seen.
    Find(Label),
    /// Once around, looking at the floor and up.
    Scan,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Phase {
    #[default]
    Idle,
    Walk,
    /// Stands and looks at the floor that it does not know.
    Peek,
    /// Stands and turns towards what it came for.
    Face,
    /// Looks around for what it lost.
    Seek,
    /// Near who it follows.
    Rest,
    LineUp,
    Kick,
}

/// How an errand ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Arrived,
    Found,
    Scanned,
    Kicked(SkillRequest),
    /// It was not found, or not again.
    Lost,
    /// There is no way there.
    Blocked,
    /// The floor before the feet could not be seen.
    NoFloor,
    /// It never stood right for a kick.
    Misaligned,
}

/// What the duck is to do now.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Steering {
    /// Forward, left (m/s), turning left (rad/s).
    pub drive: [f32; 3],
    /// Neck, pitch, yaw, roll, rad, as in [`crate::types::UiCmd::Head`].
    pub head: Option<[f32; 4]>,
    /// Once.
    pub skill: Option<SkillRequest>,
    pub phase: Phase,
    pub outcome: Option<Outcome>,
}

/// How near a place on the floor is near enough, m.
const POINT_M: f32 = 0.07;
/// How near it comes to a person, how near it follows one, and between what distances it then rests, m.
pub const STANDOFF_M: f32 = 0.65;
pub const FOLLOW_M: f32 = 0.75;
const FOLLOW_BAND: [f32; 2] = [0.65, 0.85];
/// Where it lines up for a kick: behind the ball, and beside the line of the kick, m.
pub const STAGE_M: f32 = 0.16;
pub const FOOT_M: f32 = 0.045;
/// How true it must stand to kick: rad and m.
pub const KICK_TRUE: (f32, f32) = (12. * std::f32::consts::PI / 180., 0.025);
/// The run-up before the stage, m.
const RUN_UP_M: f32 = 0.2;
/// The most that the head turns: down or up, and to a side.
const NOD: f32 = 0.5;
const LOOK: f32 = 0.85;
/// The floor so near is taken for granted: the duck's feet are on it. All other floor it must have seen.
/// No pose of its head shows what is nearer than 0.12 m, so it does not set off from where it was put down.
const UNDERFOOT_M: f32 = 0.08;
/// How far ahead of its middle nothing may be in the way for the next step, m.
const STEP_M: f32 = 0.12;
/// After so long without a sight, s, it looks for a person, for a ball. Near a ball it cannot see it.
const PERSON_LOST: f64 = 2.5;
const BALL_LOST: f64 = 12.;
/// How long it looks for what it cannot find, how long at a floor that it cannot see, and how long it
/// waits for a way to open, s.
const SEEK: f64 = 18.;
const PEEK: f64 = 6.;
const WAIT: f64 = 5.;
/// It stands so long before it kicks. Then it waits so long for a look at the ball from there, and no older
/// look counts, s.
const SETTLE: f64 = 0.4;
const LOOK_AGAIN: f64 = 2.;
/// Without news of the duck for so long, s, it stands still.
const STALE: f64 = 0.3;
/// The steps of a look around, and how long each is, s.
const STOPS: u32 = 8;
const DWELL: f64 = 1.2;

/// How the duck will meet the ball.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Strike {
    skill: SkillRequest,
    ball: [f32; 2],
    heading: f32,
    /// Where its middle passes beside the ball: this far to the left of the line.
    beside: f32,
    is_lined_up: bool,
}

impl Strike {
    /// The place on its line that is `behind` the ball.
    fn place(&self, behind: f32) -> [f32; 2] {
        let (sin, cos) = self.heading.sin_cos();
        [self.ball[0] - behind * cos - self.beside * sin, self.ball[1] - behind * sin + self.beside * cos]
    }

    /// How far behind the ball a place is, and how far to the left of the line.
    fn measure(&self, at: [f32; 2]) -> (f32, f32) {
        let (sin, cos) = self.heading.sin_cos();
        let [dx, dy] = [at[0] - self.ball[0], at[1] - self.ball[1]];
        (-(dx * cos + dy * sin), dy * cos - dx * sin - self.beside)
    }
}

/// Whether something was seen no longer than `most` ago. What is newer than now tells of another clock, and
/// counts as little as what is no number.
fn is_fresh(now: f64, seen: f64, most: f64) -> bool {
    (0. ..=most).contains(&(now - seen))
}

/// Since when something goes on; it is forgotten when it stops.
#[derive(Default)]
struct Since(Option<f64>);

impl Since {
    fn lasts(&mut self, now: f64) -> f64 {
        now - *self.0.get_or_insert(now)
    }
}

/// Carries out one errand at a time: where to, along which way, and what the legs and the head do now.
pub struct Navigator {
    pub limits: Gait,
    /// The last step's answer. It keeps the outcome when the errand is over.
    pub last: Steering,
    errand: Option<Errand>,
    began: f64,
    planner: Planner,
    path: Vec<[f32; 2]>,
    /// When the path was made, from which grid, and for which goal.
    planned: Option<(f64, u32, Goal)>,
    is_turning: bool,
    is_resting: bool,
    peeking: Since,
    seeking: Since,
    waiting: Since,
    settling: Since,
    strike: Option<Strike>,
    tries: u32,
    /// Which stop of a look around it is, and where it looked at the first.
    stop: u32,
    first_yaw: Option<f32>,
}

impl Default for Navigator {
    fn default() -> Self {
        Self {
            limits: Gait::of(DuckSource::LiveLink),
            last: Steering::default(),
            errand: None,
            began: 0.,
            planner: Planner::default(),
            path: Vec::with_capacity(ACROSS * 2),
            planned: None,
            is_turning: false,
            is_resting: false,
            peeking: Since::default(),
            seeking: Since::default(),
            waiting: Since::default(),
            settling: Since::default(),
            strike: None,
            tries: 0,
            stop: 0,
            first_yaw: None,
        }
    }
}

/// Head pitch and yaw towards a point, as far as the neck goes.
fn gaze(stance: &Stance, at: [f32; 2], height: f32) -> [f32; 4] {
    let (far, bearing) = stance.to(at);
    // Positive looks down.
    let pitch = (stance.eye_height - height).atan2(far.max(0.05));
    // What lies before the feet takes the neck too.
    [(pitch - NOD).clamp(0., NOD), pitch.clamp(-NOD, NOD), bearing.clamp(-LOOK, LOOK), 0.]
}

impl Navigator {
    pub fn begin(&mut self, errand: Errand, now: f64) {
        self.halt();
        (self.errand, self.began, self.last) = (Some(errand), now, Steering { phase: Phase::Seek, ..Steering::default() });
    }

    pub fn halt(&mut self) {
        self.path.clear();
        (self.errand, self.planned, self.strike, self.first_yaw, self.last) = (None, None, None, None, Steering::default());
        (self.is_turning, self.is_resting, self.tries, self.stop) = (false, false, 0, 0);
        (self.peeking, self.seeking, self.waiting, self.settling) = Default::default();
    }

    pub fn path(&self) -> &[[f32; 2]] {
        &self.path
    }

    pub fn is_busy(&self) -> bool {
        self.errand.is_some()
    }

    /// What the errand needs to see.
    pub fn query(&self) -> Option<Label> {
        match self.errand? {
            Errand::ApproachPerson | Errand::FollowPerson => Some(Label::of("person")),
            Errand::AlignAndKickBall(label) | Errand::GoTo(label) | Errand::Find(label) => Some(label),
            Errand::Scan | Errand::GoToPoint(_) => None,
        }
    }

    /// One step. It allocates nothing once a way was found before.
    pub fn step(&mut self, map: &DuckWorldMap, now: f64) -> Steering {
        let Some(errand) = self.errand else { return self.last };
        if !is_fresh(now, map.at, STALE) {
            // Nobody walks blind: it goes on when the duck is heard again.
            self.last = Steering { drive: [0.; 3], ..self.last };
            return self.last;
        }
        let steering = match errand {
            Errand::ApproachPerson => self.approach_person(map, now),
            Errand::FollowPerson => self.follow_person(map, now),
            Errand::AlignAndKickBall(label) => self.align_and_kick(map, label, now),
            Errand::GoTo(label) => self.go_to(map, label, now),
            Errand::GoToPoint(at) if map.stance.to(at).0 <= POINT_M => self.ended(Outcome::Arrived),
            Errand::GoToPoint(at) => self.walk(map, Goal { at, within: POINT_M * 0.7 }, now),
            Errand::Find(label) => match map.entities.best(None, label.as_str()) {
                Some(found) if is_fresh(now, found.last_seen_s, now - self.began) => self.ended(Outcome::Found),
                known => self.seek(known.map(|known| map.stance.to(known.floor()).1), now),
            },
            Errand::Scan => self.scan(&map.stance, now),
        };
        self.last = steering;
        if steering.outcome.is_some() {
            self.halt();
            self.last = steering;
        }
        steering
    }

    fn ended(&self, outcome: Outcome) -> Steering {
        Steering { outcome: Some(outcome), ..Steering::default() }
    }

    fn approach_person(&mut self, map: &DuckWorldMap, now: f64) -> Steering {
        let Some(person) = map.entities.best(Some(EntityKind::Person), "") else { return self.seek(None, now) };
        let (far, bearing) = map.stance.to(person.floor());
        if far > STANDOFF_M + 0.02 {
            self.seeking.0 = None;
            return self.walk(map, Goal { at: person.floor(), within: STANDOFF_M }, now);
        }
        // They may have left while it walked to where they were.
        if !is_fresh(now, person.last_seen_s, PERSON_LOST) {
            return self.seek(Some(bearing), now);
        }
        self.meet(&map.stance, person).unwrap_or_else(|| Steering { head: Some(face(&map.stance, person)), ..self.ended(Outcome::Arrived) })
    }

    fn follow_person(&mut self, map: &DuckWorldMap, now: f64) -> Steering {
        let person = map.entities.best(Some(EntityKind::Person), "");
        let Some(person) = person.filter(|person| is_fresh(now, person.last_seen_s, PERSON_LOST)) else {
            self.is_resting = false;
            return self.seek(person.map(|person| map.stance.to(person.floor()).1), now);
        };
        self.seeking.0 = None;
        let (far, _) = map.stance.to(person.floor());
        if far <= if self.is_resting { FOLLOW_BAND[1] } else { FOLLOW_M } {
            self.is_resting = true;
            (self.waiting.0, self.planned) = (None, None);
            return self.meet(&map.stance, person).unwrap_or_else(|| Steering { head: Some(face(&map.stance, person)), phase: Phase::Rest, ..Steering::default() });
        }
        self.is_resting = false;
        let steering = self.walk(map, Goal { at: person.floor(), within: FOLLOW_M }, now);
        // A person who stands where it cannot go comes out again.
        if steering.outcome == Some(Outcome::Blocked) { Steering { outcome: None, ..steering } } else { steering }
    }

    /// Turns towards a person, or `None` when it faces them.
    fn meet(&mut self, stance: &Stance, person: &WorldEntity) -> Option<Steering> {
        let (_, bearing) = stance.to(person.floor());
        self.turn_to(bearing, 0.2, 0.1).map(|drive| Steering { drive, head: Some(face(stance, person)), phase: Phase::Face, ..Steering::default() })
    }

    fn go_to(&mut self, map: &DuckWorldMap, label: Label, now: f64) -> Steering {
        let Some(thing) = map.entities.best(None, label.as_str()) else { return self.seek(None, now) };
        self.seeking.0 = None;
        let within = if thing.kind == EntityKind::Person { STANDOFF_M } else { 0.2 + thing.reach().min(1.) };
        let (far, bearing) = map.stance.to(thing.floor());
        if far > within + 0.02 {
            return self.walk(map, Goal { at: thing.floor(), within }, now);
        }
        let head = Some(gaze(&map.stance, thing.floor(), thing.center[2]));
        match self.turn_to(bearing, 0.2, 0.1) {
            Some(drive) => Steering { drive, head, phase: Phase::Face, ..Steering::default() },
            None => Steering { head, ..self.ended(Outcome::Arrived) },
        }
    }

    fn align_and_kick(&mut self, map: &DuckWorldMap, label: Label, now: f64) -> Steering {
        let stance = &map.stance;
        let ball = map.entities.best(Some(EntityKind::Ball), label.as_str());
        let Some(ball) = ball.filter(|ball| is_fresh(now, ball.last_seen_s, BALL_LOST)) else {
            self.strike = None;
            return self.seek(ball.map(|ball| stance.to(ball.floor()).1), now);
        };
        self.seeking.0 = None;
        let at = ball.floor();
        let head = Some(gaze(stance, at, ball.center[2]));
        let is_stale = |strike: Strike| (strike.ball[0] - at[0]).hypot(strike.ball[1] - at[1]) > 0.03;
        let Some(mut strike) = self.strike.filter(|strike| !is_stale(*strike)) else {
            self.settling.0 = None;
            self.strike = self.choose_strike(map, at);
            return match self.strike {
                Some(_) => Steering { head, phase: Phase::LineUp, ..Steering::default() },
                None if self.waiting.lasts(now) > WAIT => self.ended(Outcome::Blocked),
                None => Steering { head, phase: Phase::LineUp, ..Steering::default() },
            };
        };
        if !strike.is_lined_up {
            let run_up = strike.place(STAGE_M + RUN_UP_M);
            let (far, _) = stance.to(run_up);
            if far > 0.05 {
                return self.walk(map, Goal { at: run_up, within: 0. }, now);
            }
            if let Some(drive) = self.turn_to(wrap(strike.heading - stance.yaw), 0.15, 0.08) {
                return Steering { drive, head, phase: Phase::LineUp, ..Steering::default() };
            }
            strike.is_lined_up = true;
            (self.strike, self.waiting.0) = (Some(strike), None);
            self.path.clear();
        }
        // Where the ball lies now, not where it lay when the line was chosen.
        let (behind, aside) = Strike { ball: at, ..strike }.measure(stance.at);
        let off = wrap(strike.heading - stance.yaw);
        // And from the body as it stands: the foot kicks where that points, not where the line does.
        let from_body = |at| {
            let (far, bearing) = stance.to(at);
            (far * bearing.cos(), far * bearing.sin())
        };
        let is_near = from_body(at).0 <= self.limits.strike;
        // The last look by itself too: older ones may still pull the place that is kept towards where it was.
        let is_beside = if is_near { [at, ball.floor_at_last()].map(from_body).iter().all(|(ahead, left)| (left + strike.beside).abs() <= KICK_TRUE.1 && *ahead >= 0.) } else { aside.abs() <= KICK_TRUE.1 && behind >= 0. };
        let is_true = off.abs() <= KICK_TRUE.0 && is_beside;
        if is_near {
            // It stands still first: a kick begins from standing. Meanwhile the ball may roll on, so then
            // it must be seen once more. A ball that is not seen from there is not kicked at.
            let stood = self.settling.lasts(now);
            let is_seen = ball.last_seen_s >= now - stood + SETTLE && is_fresh(now, ball.last_seen_s, LOOK_AGAIN);
            if stood >= SETTLE + LOOK_AGAIN && !is_seen {
                return self.ended(Outcome::Lost);
            }
            if stood < SETTLE || !is_seen {
                return Steering { head, phase: Phase::LineUp, ..Steering::default() };
            }
        } else {
            // It walks on, and has to stand still anew.
            self.settling.0 = None;
        }
        // Too far off to the side to be true at the ball, or past it: once more from behind.
        if (is_near || behind <= STAGE_M) && !is_true {
            self.tries += 1;
            (self.strike, self.settling.0) = (None, None);
            return if self.tries > 4 { self.ended(Outcome::Misaligned) } else { Steering { head, phase: Phase::LineUp, ..Steering::default() } };
        }
        // A kick needs the same safe floor as a step does.
        if let Some(refused) = self.guard(map, now, Some(Spared { at, radius: ball.reach() })) {
            return refused;
        }
        if is_near {
            if map.costmap.cliff_room(stance.at) < 0. {
                return self.ended(Outcome::Blocked);
            }
            return Steering { head, skill: Some(strike.skill), phase: Phase::Kick, outcome: Some(Outcome::Kicked(strike.skill)), ..Steering::default() };
        }
        // Back onto the line without swinging over it, however fast it walks.
        let turn = (2.5 * off - 1.5 / self.limits.walk * aside).clamp(-self.limits.turn, self.limits.turn);
        Steering { drive: [self.limits.walk, 0., turn], head, phase: Phase::LineUp, ..Steering::default() }
    }

    /// The easiest of the ways to meet the ball: from any side, with either foot.
    fn choose_strike(&mut self, map: &DuckWorldMap, ball: [f32; 2]) -> Option<Strike> {
        const WAYS: usize = 16;
        let stance = &map.stance;
        let ahead = (ball[1] - stance.at[1]).atan2(ball[0] - stance.at[0]);
        let mut ways = [(f32::INFINITY, None); WAYS * 2];
        for (i, way) in ways.iter_mut().enumerate() {
            let heading = wrap(ahead + (i / 2) as f32 * std::f32::consts::TAU / WAYS as f32);
            // The ball lies to the left of a duck that kicks with its left foot.
            let (skill, beside) = if i % 2 == 0 { (SkillRequest::KickLeft, -FOOT_M) } else { (SkillRequest::KickRight, FOOT_M) };
            let strike = Strike { skill, ball, heading, beside, is_lined_up: false };
            let [run_up, stage] = [STAGE_M + RUN_UP_M, STAGE_M].map(|behind| strike.place(behind));
            let is_free = |at| map.costmap.room(at) >= 0. && !matches!(map.costmap.ground(at), Ground::Cliff | Ground::Obstacle);
            // All the way to the kick, and the step that it looks ahead from there.
            let reach = STAGE_M + RUN_UP_M + STEP_M - self.limits.strike;
            let is_firm = (0..=(reach / CELL_M).ceil() as usize).all(|i| map.costmap.cliff_room(strike.place(STAGE_M + RUN_UP_M - (i as f32 * CELL_M).min(reach))) >= 0.);
            if is_free(run_up) && is_free(stage) && is_firm {
                let (far, bearing) = stance.to(run_up);
                let turns = if far > 0.05 { bearing.abs() + wrap(heading - stance.yaw - bearing).abs() } else { wrap(heading - stance.yaw).abs() };
                *way = (far + 0.15 * turns, Some(strike));
            }
        }
        ways.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
        for strike in ways.iter().filter_map(|(_, strike)| *strike).take(6) {
            if self.planner.plan(&map.costmap, stance.at, Goal { at: strike.place(STAGE_M + RUN_UP_M), within: 0. }, &mut self.path) {
                self.planned = None;
                return Some(strike);
            }
        }
        None
    }

    /// Walks towards the goal along the cheapest way, as long as the floor before the feet is known.
    fn walk(&mut self, map: &DuckWorldMap, goal: Goal, now: f64) -> Steering {
        let is_old = self.planned.is_none_or(|(at, revision, old)| {
            let has_moved = (old.at[0] - goal.at[0]).hypot(old.at[1] - goal.at[1]) > 0.05 || old.within != goal.within;
            now - at > 0.2 && (has_moved || revision != map.costmap.revision) || now - at > 1.
        });
        if is_old {
            let found = self.planner.plan(&map.costmap, map.stance.at, goal, &mut self.path);
            self.planned = found.then_some((now, map.costmap.revision, goal));
        }
        if self.planned.is_none() {
            return if self.waiting.lasts(now) > WAIT { self.ended(Outcome::Blocked) } else { Steering { phase: Phase::Walk, ..Steering::default() } };
        }
        // The farthest place on the way that it can walk to straight, not too far ahead.
        let at = map.stance.at;
        let reach = |to: &[f32; 2]| (to[0] - at[0]).hypot(to[1] - at[1]);
        let nearest = (0..self.path.len()).min_by(|a, b| reach(&self.path[*a]).total_cmp(&reach(&self.path[*b]))).unwrap_or(0);
        let mut aim = goal.at;
        for (i, place) in self.path.iter().enumerate().skip(nearest) {
            if i > nearest + 1 && (reach(place) > 0.5 || !map.costmap.is_clear(at, *place)) {
                break;
            }
            aim = *place;
        }
        let (_, bearing) = map.stance.to(aim);
        let head = Some([0., 0.15, map.stance.to(goal.at).1.clamp(-0.5, 0.5), 0.]);
        if let Some(drive) = self.turn_to(bearing, 0.55, 0.15) {
            return Steering { drive, head, phase: Phase::Walk, ..Steering::default() };
        }
        if let Some(refused) = self.guard(map, now, None) {
            return refused;
        }
        self.waiting.0 = None;
        Steering { drive: [self.limits.walk, 0., (2.5 * bearing).clamp(-self.limits.turn, self.limits.turn)], head, phase: Phase::Walk, ..Steering::default() }
    }

    /// Looks at the next steps: nothing to stop for, or what to do instead of walking. What is `spared` is
    /// no obstacle, and hides the floor that it lies on. It excuses no drop and nothing beside it.
    fn guard(&mut self, map: &DuckWorldMap, now: f64, spared: Option<Spared>) -> Option<Steering> {
        let (at, ahead) = (map.stance.at, map.stance.ahead());
        let room_at = |place| match spared {
            None => map.costmap.room(place),
            Some(spared) => map.costmap.obstacle_room(place, spared),
        };
        let (here, cliff_here) = (room_at(at), map.costmap.cliff_room(at));
        let meets_cliff = map.costmap.meets_cliff(&map.stance) || map.costmap.nears_any_cliff_along_step(at, ahead, STEP_M);
        // Once it peeks, it wants to know a little more than the next step.
        let reach = if self.peeking.0.is_some() { 0.36 } else { 0.24 };
        for i in 1..=(STEP_M / CELL_M * 2.).round() as usize {
            let far = i as f32 * CELL_M * 0.5;
            let next = [0, 1].map(|axis| at[axis] + ahead[axis] * far);
            let nears = |room: f32, here: f32| room < 0. && room < here - 0.005;
            let cliff_next = map.costmap.cliff_room(next);
            // However near a drop it is already, the next step goes neither onto it nor nearer to any drop.
            if meets_cliff || nears(room_at(next), here) || (cliff_next < 0. && cliff_next < cliff_here) {
                self.planned = None;
                let is_over = self.waiting.lasts(now) > WAIT;
                return Some(if is_over { self.ended(Outcome::Blocked) } else { Steering { phase: Phase::Walk, ..Steering::default() } });
            }
        }
        if map.costmap.is_seen(&map.stance, reach, spared) {
            self.peeking.0 = None;
            return None;
        }
        let passed = self.peeking.lasts(now);
        if passed > PEEK {
            return Some(self.ended(Outcome::NoFloor));
        }
        // The next step first, then with the neck too: right before the feet.
        let neck = if passed % 2.4 > 1.2 { NOD } else { 0. };
        Some(Steering { head: Some([neck, NOD, 0., 0.]), phase: Phase::Peek, ..Steering::default() })
    }

    /// Turns on the spot when it is `from` off or more, until it is less than `to`; `None` when there is no need.
    fn turn_to(&mut self, bearing: f32, from: f32, to: f32) -> Option<[f32; 3]> {
        self.is_turning = bearing.abs() > if self.is_turning { to } else { from };
        self.is_turning.then(|| [0., 0., self.limits.turn.copysign(bearing)])
    }

    /// Looks to both sides, and turns a little every few seconds: first to where it was last.
    fn seek(&mut self, bearing: Option<f32>, now: f64) -> Steering {
        let passed = self.seeking.lasts(now);
        if passed > SEEK {
            return Steering { head: Some([0.; 4]), ..self.ended(Outcome::Lost) };
        }
        // A face is up there, and things are on the floor.
        let is_person = self.query().is_some_and(|label| EntityKind::of(label.as_str()) == EntityKind::Person);
        let nod = if is_person { -0.1 } else { 0.2 };
        let sweep = LOOK * (1.6 * passed as f32).sin();
        // Two seconds of looking, one of turning. Where it was last is looked at a little longer.
        let turns = passed % 3. > 2. && (passed > 5. || bearing.is_none_or(|bearing| bearing.abs() > 0.3));
        let way = bearing.filter(|bearing| bearing.abs() > 0.3).unwrap_or(1.);
        Steering { drive: [0., 0., if turns { self.limits.turn.copysign(way) } else { 0. }], head: Some([0., nod, sweep, 0.]), phase: Phase::Seek, ..Steering::default() }
    }

    fn scan(&mut self, stance: &Stance, now: f64) -> Steering {
        let first = *self.first_yaw.get_or_insert(stance.yaw);
        let wanted = first + self.stop as f32 * std::f32::consts::TAU / STOPS as f32;
        if let Some(drive) = self.turn_to(wrap(wanted - stance.yaw), 0.15, 0.08) {
            self.settling.0 = None;
            return Steering { drive, head: Some([0., 0.3, 0., 0.]), phase: Phase::Seek, ..Steering::default() };
        }
        let passed = self.settling.lasts(now);
        if passed > DWELL {
            (self.stop, self.settling.0) = (self.stop + 1, None);
            if self.stop == STOPS {
                return Steering { head: Some([0.; 4]), ..self.ended(Outcome::Scanned) };
            }
        }
        // The floor first, then what stands on it.
        Steering { head: Some([0., if passed < DWELL * 0.5 { 0.45 } else { -0.05 }, 0., 0.]), phase: Phase::Seek, ..Steering::default() }
    }
}

/// Up to a person's face, whose height is guessed where only their middle is known.
fn face(stance: &Stance, person: &WorldEntity) -> [f32; 4] {
    let [x, y, z] = person.head.unwrap_or([person.center[0], person.center[1], person.high[2]]);
    gaze(stance, [x, y], z)
}

#[cfg(test)]
mod tests {
    use super::super::voxel_map::{MOST_HITS, VOXEL_M};
    use super::super::entities::Sighting;
    use super::super::hub_client::DepthFrame;
    use super::super::{Beam, Lens, Order, Pose, Sensed, WorldEngine, WorldUpdate};
    use super::*;
    use crate::types::DuckSnapshot;
    use std::sync::Arc;

    /// Voxels at these heights, measured from right above each of them.
    fn room(height: impl Fn(f32, f32) -> Option<f32>) -> Costmap {
        let mut voxels = SparseVoxelMap::default();
        for _ in 0..3 {
            for (x, y) in (-60..60).flat_map(|x| (-60..60).map(move |y| ((x as f32 + 0.5) * VOXEL_M, (y as f32 + 0.5) * VOXEL_M))) {
                let Some(z) = height(x, y) else { continue };
                let beam = Beam { from: [x, y, 0.5], along: [0., 0., -1.], far: 0.5 - z };
                voxels.fuse_beams(&Pose::IDENTITY, &[beam], 0);
            }
        }
        let mut map = Costmap::default();
        map.refresh(&voxels, [0.; 2]);
        map
    }

    #[test]
    fn columns_are_floor_obstacle_or_cliff() {
        let map = room(|x, y| match (x, y) {
            _ if x > 0.8 => Some(-0.6),
            _ if x < -0.8 => None,
            _ if y > 0.4 && y < 0.6 && x.abs() < 0.2 => Some(0.12),
            _ if y < -0.8 => Some(0.02),
            _ => Some(0.004),
        });
        for (at, ground) in [([0., 0.], Ground::Floor), ([0., 0.5], Ground::Obstacle), ([1., 0.], Ground::Cliff), ([-1., 0.], Ground::Unknown), ([0., -1.], Ground::Floor), ([90., 0.], Ground::Unknown)] {
            assert_eq!(map.ground(at), ground, "{at:?}");
        }
        assert!(map.room([0.7, 0.]) < 0. && map.room([0.6, 0.]) > 0., "the drop is kept away from");
        assert!(map.room([0., 0.35]) < 0. && map.room([0., 0.28]) > 0.);
        // An exact distance along the rows, and nearly so across them.
        assert!((map.room([0.02, 0.02]) - (0.38 - OBSTACLE_KEEP)).abs() < 0.05, "{}", map.room([0.02, 0.02]));
        let stance = Stance { at: [0., 0.], yaw: 0., eye_height: 0.2 };
        let (far, bearing) = map.nearest(Ground::Cliff, &stance).unwrap();
        assert!((far - 0.82).abs() < 0.05 && bearing.abs() < 0.1, "{far} {bearing}");
        assert!(map.nearest(Ground::Obstacle, &stance).unwrap().1 > 1.);
    }

    /// One range from right above.
    fn look_down(voxels: &mut SparseVoxelMap, x: f32, y: f32, z: f32) {
        voxels.fuse_beams(&Pose::IDENTITY, &[Beam { from: [x, y, 0.5], along: [0., 0., -1.], far: 0.5 - z }], 0);
    }

    #[test]
    fn however_sure_a_floor_was_a_few_looks_into_the_depth_make_it_a_cliff() {
        let mut voxels = SparseVoxelMap::default();
        let cell = [[0.01, 0.01], [0.03, 0.01], [0.01, 0.03], [0.03, 0.03]];
        for _ in 0..3 * MOST_HITS {
            cell.iter().for_each(|[x, y]| look_down(&mut voxels, *x, *y, 0.004));
        }
        let mut map = Costmap::default();
        map.refresh(&voxels, [0.; 2]);
        assert_eq!((map.ground([0.02; 2]), voxels.cell([0.01, 0.01, 0.004]).unwrap().hits), (Ground::Floor, MOST_HITS));
        // Only one part of the cell is looked at again.
        let looks = (1..).find(|_| {
            look_down(&mut voxels, 0.01, 0.01, -0.6);
            map.refresh(&voxels, [0.; 2]);
            map.ground([0.02; 2]) == Ground::Cliff
        });
        assert!(looks.is_some_and(|looks| looks <= 8), "{looks:?}");
        assert!(map.cliff_room([0.02; 2]) < 0. && map.cliff_room([0.3, 0.]) > 0.);
        // And back, when somebody puts a board there.
        (0..3 * MOST_HITS).for_each(|_| look_down(&mut voxels, 0.01, 0.01, 0.004));
        map.refresh(&voxels, [0.; 2]);
        assert_eq!(map.ground([0.02; 2]), Ground::Floor);
    }

    #[test]
    fn a_strip_that_nobody_saw_is_not_walked_over_wherever_it_is() {
        // Known floor everywhere, but for 4 cm across the way.
        for near in [0.1f32, 0.14, 0.18] {
            let mut world = DuckWorldMap::new(Default::default());
            for (x, y) in (-20..60).flat_map(|x| (-20..20).map(move |y| ((x as f32 + 0.5) * VOXEL_M, (y as f32 + 0.5) * VOXEL_M))) {
                let strip = (near / CELL_M).round() * CELL_M;
                if !(strip..strip + CELL_M).contains(&x) {
                    look_down(&mut world.voxels, x, y, 0.004);
                }
            }
            world.costmap.refresh(&world.voxels, [0.; 2]);
            let mut navigator = Navigator::default();
            let mut last = Steering::default();
            for i in 0..400 {
                world.at = f64::from(i) * 0.02;
                last = navigator.walk(&world, Goal { at: [0.9, 0.], within: 0. }, world.at);
                assert_eq!(last.drive, [0.; 3], "{near}");
                if last.outcome.is_some() {
                    break;
                }
                assert_eq!(last.phase, Phase::Peek, "{near}");
            }
            assert_eq!(last.outcome, Some(Outcome::NoFloor));
        }
    }

    #[test]
    fn a_ball_excuses_neither_a_drop_nor_a_wall_nor_the_dark_beside_it() {
        let ball = Spared { at: [0.16, 0.], radius: 0.035 };
        // What the ground is like past the ball, and what the guard says to a duck that stands before it.
        let guarded = |beyond: Option<f32>, from: f32| {
            let mut world = DuckWorldMap::new(Default::default());
            for (x, y) in (-30..30).flat_map(|x| (-30..30).map(move |y| ((x as f32 + 0.5) * VOXEL_M, (y as f32 + 0.5) * VOXEL_M))) {
                let height = if x > from { beyond } else if (x - 0.16).hypot(y) < 0.035 { Some(0.05) } else { Some(0.) };
                if let Some(z) = height {
                    (0..3).for_each(|_| look_down(&mut world.voxels, x, y, z));
                }
            }
            world.costmap.refresh(&world.voxels, [0.; 2]);
            let mut navigator = Navigator::default();
            navigator.guard(&world, 0., Some(ball)).map(|steering| steering.phase)
        };
        assert_eq!(guarded(Some(0.), 0.2), None, "the ball itself is in nobody's way");
        assert_eq!(guarded(Some(-0.6), 0.2), Some(Phase::Walk), "a drop");
        assert_eq!(guarded(Some(0.2), 0.2), None, "a wall behind it is beyond the next step");
        assert_eq!(guarded(Some(0.2), 0.12), Some(Phase::Walk), "a wall");
        assert_eq!(guarded(None, 0.2), Some(Phase::Peek), "nobody saw the floor there");
    }

    /// Floor all around, but where `hole` says that nobody looked.
    fn floor_but(hole: impl Fn(f32, f32) -> bool) -> DuckWorldMap {
        let mut world = DuckWorldMap::new(Default::default());
        for (x, y) in (-30..30).flat_map(|x| (-30..30).map(move |y| ((x as f32 + 0.5) * VOXEL_M, (y as f32 + 0.5) * VOXEL_M))) {
            if !hole(x, y) {
                (0..3).for_each(|_| look_down(&mut world.voxels, x, y, 0.));
            }
        }
        world.costmap.refresh(&world.voxels, [0.; 2]);
        world
    }

    #[test]
    fn no_cell_on_the_way_is_too_small_a_gap_to_be_seen() {
        const DIAGONAL: f32 = std::f32::consts::FRAC_PI_4;
        // On the way to a ball the same counts.
        let nowhere = Some(Spared { at: [9.; 2], radius: 0. });
        let guarded = |world: &mut DuckWorldMap, at: [f32; 2], yaw: f32, spared: Option<Spared>| {
            world.stance = Stance { at, yaw, eye_height: 0.2 };
            Navigator::default().guard(world, 0., spared).map(|steering| steering.phase)
        };
        for (at, yaw, corner) in [
            // From 5 to 9 cm before it, between the feet and the first place that was looked at.
            ([0.03, 0.02], 0., [0.08, 0.]), ([0.03, 0.02], DIAGONAL, [0.08, 0.04]), ([0.03, 0.03], DIAGONAL, [0.08, 0.08]),
            // The way cuts off a corner of 1 cm, and one touches only the corner.
            ([0.03, 0.022], DIAGONAL, [0.12, 0.08]), ([0.03, 0.03], DIAGONAL, [0.12, 0.08]),
        ] {
            let mut world = floor_but(|x, y| (corner[0]..corner[0] + CELL_M).contains(&x) && (corner[1]..corner[1] + CELL_M).contains(&y));
            assert_eq!(world.costmap.ground(corner.map(|v| v + 0.02)), Ground::Unknown);
            for spared in [None, nowhere] {
                assert_eq!(guarded(&mut world, at, yaw, spared), Some(Phase::Peek), "{at:?} {yaw} {corner:?}");
                assert_eq!(guarded(&mut world, at, yaw + std::f32::consts::PI, spared), None, "nothing is unknown behind it");
            }
        }
        // Beside the line, where either foot goes, also when a ball lies on the line right there.
        let ball = Some(Spared { at: [0.14, 0.02], radius: 0.035 });
        for left in [0.04, -0.04] {
            let mut world = floor_but(|x, y| (0.12..0.16).contains(&x) && (left..left + CELL_M).contains(&y));
            for spared in [None, nowhere, ball] {
                assert_eq!(guarded(&mut world, [0.03, 0.02], 0., spared), Some(Phase::Peek), "{left} {spared:?}");
            }
        }
        // The floor that the ball lies on is hidden. A cell that it covers in part is not excused, though its middle is under it.
        let mut world = floor_but(|x, y| (0.12..0.16).contains(&x) && (0. ..0.04).contains(&y));
        for (x, phase) in [(0.14, None), (0.145, None), (0.15, Some(Phase::Peek)), (0.17, Some(Phase::Peek))] {
            assert_eq!(guarded(&mut world, [0.03, 0.02], 0., Some(Spared { at: [x, 0.02], radius: 0.035 })), phase, "{x}");
        }
        // What it stands on counts for seen.
        let mut world = floor_but(|x, y| (0. ..0.04).contains(&x) && (0. ..0.04).contains(&y));
        assert_eq!(guarded(&mut world, [0.02, 0.02], 0., None), None);
    }

    #[test]
    fn a_drop_under_the_ball_is_still_a_drop() {
        let mut world = floor_but(|_, _| false);
        // One part of the ball's own cell shows the ball, and the other the depth.
        (0..3).for_each(|_| look_down(&mut world.voxels, 0.17, 0.01, 0.05));
        world.costmap.refresh(&world.voxels, [0.; 2]);
        world.stance = Stance { at: [0.02, 0.02], yaw: 0., eye_height: 0.2 };
        let ball = Some(Spared { at: [0.17, 0.02], radius: 0.035 });
        assert_eq!(world.costmap.ground([0.18, 0.02]), Ground::Obstacle);
        assert!(world.costmap.cliff_room([0.14, 0.02]) > 0.);
        assert_eq!(Navigator::default().guard(&world, 0., ball), None);
        (0..12).for_each(|_| look_down(&mut world.voxels, 0.19, 0.01, -0.6));
        world.costmap.refresh(&world.voxels, [0.; 2]);
        assert!(world.voxels.cell([0.17, 0.01, 0.05]).is_some_and(|cell| cell.hits >= 2), "the ball is still there");
        assert!(world.costmap.cliff_room([0.14, 0.02]) < 0.);
        assert_eq!(Navigator::default().guard(&world, 0., ball).map(|steering| steering.phase), Some(Phase::Walk));
    }

    #[test]
    fn approaching_any_individual_drop_is_blocked_without_slack() {
        // Counterexample 1: [0.02, 0.02] heading 0, drop at [0.05, 0.09] shrinks clearance from 63.25 mm to 60 mm.
        let mut world = floor_but(|_, _| false);
        (0..12).for_each(|_| look_down(&mut world.voxels, 0.05, 0.09, -0.6));
        world.costmap.refresh(&world.voxels, [0.; 2]);
        assert_eq!(world.costmap.ground([0.05, 0.09]), Ground::Cliff);
        world.stance = Stance { at: [0.02, 0.02], yaw: 0., eye_height: 0.2 };
        assert_eq!(Navigator::default().guard(&world, 0., None).map(|s| s.phase), Some(Phase::Walk));

        // Counterexample 2: [0.01, 0.01] heading 0, rear cliff at [-0.01, 0.01] must NOT mask forward cliff at [0.17, 0.01].
        let mut world = floor_but(|_, _| false);
        for drop in [[-0.01, 0.01], [0.17, 0.01]] {
            (0..12).for_each(|_| look_down(&mut world.voxels, drop[0], drop[1], -0.6));
        }
        world.costmap.refresh(&world.voxels, [0.; 2]);
        assert_eq!(world.costmap.ground([-0.01, 0.01]), Ground::Cliff);
        assert_eq!(world.costmap.ground([0.17, 0.01]), Ground::Cliff);
        world.stance = Stance { at: [0.01, 0.01], yaw: 0., eye_height: 0.2 };
        assert_eq!(Navigator::default().guard(&world, 0., None).map(|s| s.phase), Some(Phase::Walk));

        // Counterexample 3 (between discrete samples): [0.016, 0.036] yaw -0.31, cliff [0.05, 0.09]
        // dips from 50.12 mm to 49.22 mm at ~9.4 mm before rising to 50.35 mm at the first 20 mm sample.
        let mut world = floor_but(|_, _| false);
        (0..12).for_each(|_| look_down(&mut world.voxels, 0.05, 0.09, -0.6));
        world.costmap.refresh(&world.voxels, [0.; 2]);
        assert_eq!(world.costmap.ground([0.05, 0.09]), Ground::Cliff);
        world.stance = Stance { at: [0.016, 0.036], yaw: -0.31, eye_height: 0.2 };
        assert_eq!(Navigator::default().guard(&world, 0., None).map(|s| s.phase), Some(Phase::Walk));

        // Walking away from a single rear cliff with clear floor ahead remains allowed.
        let mut world = floor_but(|_, _| false);
        (0..12).for_each(|_| look_down(&mut world.voxels, -0.01, 0.01, -0.6));
        world.costmap.refresh(&world.voxels, [0.; 2]);
        world.stance = Stance { at: [0.01, 0.01], yaw: 0., eye_height: 0.2 };
        assert_eq!(Navigator::default().guard(&world, 0., None), None);
    }

    #[test]
    fn there_is_never_more_room_to_a_drop_than_there_is() {
        let to_drop = |drop: [f32; 2]| {
            let mut world = floor_but(|_, _| false);
            (0..12).for_each(|_| look_down(&mut world.voxels, drop[0], drop[1], -0.6));
            world.costmap.refresh(&world.voxels, [0.; 2]);
            assert_eq!(world.costmap.ground(drop), Ground::Cliff);
            world.costmap
        };
        // 9.2 cm away, across the corners of both cells.
        let drop = [-0.081, 0.081];
        let map = to_drop(drop);
        assert!(map.cliff_room([0.001, 0.039]) < 0., "{}", map.cliff_room([0.001, 0.039]));
        for at in (-60..60).flat_map(|x| (-60..60).map(move |y| [x as f32 * 0.005 + 0.001, y as f32 * 0.005 + 0.001])) {
            let far = (at[0] - drop[0]).hypot(at[1] - drop[1]);
            let room = map.cliff_room(at);
            assert!(room >= 1. && far > 0.18 || room <= far - CLIFF_KEEP + 1e-5, "{room} at {at:?}, {far} away");
            assert!(room >= 0. || far < CLIFF_KEEP + 2. * CELL_M * std::f32::consts::SQRT_2, "nor much less: {room} at {at:?}, {far} away");
            assert!(map.room(at) <= room);
        }
    }

    /// A duck in its last step before a kick with its left foot along the x axis, and a ball that it saw at 0 s.
    fn before(ball: [f32; 2], yaw: f32) -> (DuckWorldMap, Navigator) {
        let mut world = floor_but(|_, _| false);
        world.stance = Stance { at: [0.; 2], yaw, eye_height: 0.2 };
        see_ball(&mut world, ball, 0.);
        let mut navigator = Navigator::default();
        navigator.begin(Errand::AlignAndKickBall(Label::of("ball")), 0.);
        navigator.strike = Some(Strike { skill: SkillRequest::KickLeft, ball, heading: 0., beside: -FOOT_M, is_lined_up: true });
        (world, navigator)
    }

    fn see_ball(world: &mut DuckWorldMap, [x, y]: [f32; 2], at: f64) {
        let sensed = Sensed::of(&DuckSnapshot::new(DuckSource::Sim), 0, at);
        let view = Arc::new(DepthFrame { sensed, lens: Lens::of_field(16, 9, 52.), z: vec![0.; 144], rgb: vec![[0; 3]; 144], scale: 1., is_anchored: true, scale_epoch: 0 });
        let sighting = Sighting { label: Label::of("ball"), kind: EntityKind::Ball, score: 1., center: [x, y, 0.035], radius: 0.035, ..Sighting::default() };
        world.apply(&WorldUpdate::Seen { query: Label::of("ball"), sightings: vec![sighting], view });
    }

    fn step_at(world: &mut DuckWorldMap, navigator: &mut Navigator, at: f64) -> Steering {
        world.at = at;
        navigator.step(world, at)
    }

    #[test]
    fn a_ball_that_is_not_seen_again_is_not_kicked_at() {
        // It is there, or so the map says, and the duck stands right.
        let (mut world, mut navigator) = before([0.12, FOOT_M], 0.);
        let mut last = Steering::default();
        for i in 1..=300 {
            last = step_at(&mut world, &mut navigator, f64::from(i) * 0.02);
            assert_eq!((last.skill, last.drive), (None, [0.; 3]));
            if last.outcome.is_some() {
                break;
            }
        }
        assert_eq!(last.outcome, Some(Outcome::Lost));
        // Seen while it came to a stand is not enough, and seen from where it stands is.
        let (mut world, mut navigator) = before([0.12, FOOT_M], 0.);
        assert_eq!(step_at(&mut world, &mut navigator, 0.1).skill, None);
        see_ball(&mut world, [0.12, FOOT_M], 0.3);
        assert_eq!(step_at(&mut world, &mut navigator, 0.7).skill, None);
        see_ball(&mut world, [0.12, FOOT_M], 0.6);
        assert_eq!(step_at(&mut world, &mut navigator, 0.8).skill, Some(SkillRequest::KickLeft));
    }

    #[test]
    fn a_duck_that_walks_on_has_to_stand_still_anew() {
        let (mut world, mut navigator) = before([0.12, FOOT_M], 0.);
        assert_eq!(step_at(&mut world, &mut navigator, 0.1).drive, [0.; 3]);
        // Pushed back a little: it takes another step.
        world.stance.at[0] = -0.06;
        assert!(step_at(&mut world, &mut navigator, 0.3).drive[0] > 0.);
        world.stance.at[0] = 0.;
        assert_eq!(step_at(&mut world, &mut navigator, 0.5).drive, [0.; 3]);
        // Long enough since the first time that it stood, and not since the second.
        see_ball(&mut world, [0.12, FOOT_M], 0.6);
        let early = step_at(&mut world, &mut navigator, 0.7);
        assert_eq!((early.skill, early.phase), (None, Phase::LineUp));
        assert_eq!(step_at(&mut world, &mut navigator, 0.95).skill, None, "that look was from before it stood");
        see_ball(&mut world, [0.12, FOOT_M], 0.95);
        assert_eq!(step_at(&mut world, &mut navigator, 1.).skill, Some(SkillRequest::KickLeft));
    }

    #[test]
    fn the_foot_must_be_behind_the_ball_as_the_body_stands() {
        // On its line within 2 cm and turned by 11 degrees, each of which would do: 4.8 cm beside the foot.
        for (ball, yaw, kicks) in [([0.155, 0.065], -0.19, false), ([0.155, 0.065], 0., true), ([0.14, FOOT_M], 0.1, true)] {
            let (mut world, mut navigator) = before(ball, yaw);
            assert_eq!(step_at(&mut world, &mut navigator, 0.1).skill, None);
            see_ball(&mut world, ball, 0.55);
            let steering = step_at(&mut world, &mut navigator, 0.6);
            assert_eq!((steering.skill.is_some(), navigator.tries), (kicks, u32::from(!kicks)), "{ball:?} {yaw}: {steering:?}");
        }
    }

    #[test]
    fn however_near_a_drop_it_is_no_step_goes_onto_it_or_nearer() {
        let to_drop = |world: &mut DuckWorldMap, [x, y]: [f32; 2]| {
            (0..12).for_each(|_| look_down(&mut world.voxels, x, y, -0.6));
            world.costmap.refresh(&world.voxels, [0.; 2]);
            assert_eq!(world.costmap.ground([x, y]), Ground::Cliff);
        };
        // On its line to a ball, and a drop is found right before its feet.
        let (mut world, mut navigator) = before([0.3, FOOT_M], 0.);
        world.stance.at = [0.01; 2];
        assert!(step_at(&mut world, &mut navigator, 0.1).drive[0] > 0.);
        to_drop(&mut world, [0.05, 0.01]);
        for i in 1..=400 {
            let steering = step_at(&mut world, &mut navigator, 0.1 + f64::from(i) * 0.02);
            assert_eq!((steering.drive, steering.skill), ([0.; 3], None), "{steering:?}");
            if steering.outcome.is_some() {
                break;
            }
        }
        assert_eq!(navigator.last.outcome, Some(Outcome::Blocked));
        // Ahead, under either foot, and past a foot but nearer with every step. Away from all of them it may go.
        for (drop, yaw, is_free) in [([0.05, 0.01], 0., false), ([0.09, 0.05], 0., false), ([0.09, -0.05], 0., false), ([0.07, 0.09], 0., false), ([0.05, 0.01], std::f32::consts::PI, true), ([-0.05, 0.01], 0., true)] {
            let mut world = floor_but(|_, _| false);
            to_drop(&mut world, drop);
            world.stance = Stance { at: [0.01; 2], yaw, eye_height: 0.2 };
            for spared in [None, Some(Spared { at: [0.16, 0.], radius: 0.035 })] {
                assert_eq!(Navigator::default().guard(&world, 0., spared).is_none(), is_free, "{drop:?} {yaw}");
            }
        }
    }

    #[test]
    fn a_kick_needs_the_last_look_to_be_true_and_not_only_the_mean() {
        for (last, kicks) in [([0.12, 0.081], false), ([0.12, 0.06], true)] {
            let (mut world, mut navigator) = before([0.12, FOOT_M], 0.);
            assert_eq!(step_at(&mut world, &mut navigator, 0.1).skill, None);
            see_ball(&mut world, last, 0.55);
            let kept = world.entities.best(Some(EntityKind::Ball), "").unwrap().floor();
            assert!((kept[1] - FOOT_M).abs() < KICK_TRUE.1, "the mean alone would do: {kept:?}");
            let steering = step_at(&mut world, &mut navigator, 0.6);
            assert_eq!((steering.skill.is_some(), navigator.tries, navigator.strike.is_none()), (kicks, u32::from(!kicks), true), "{steering:?}");
        }
    }

    #[test]
    fn what_another_robot_still_says_turns_no_clock_back() {
        let mut engine = WorldEngine::new(Default::default());
        engine.order(Order::StartOver);
        let told = |robot: u32, at: f64| Sensed::of(&DuckSnapshot::new(DuckSource::LiveLink), robot, at);
        engine.sense(&told(1, 9.));
        let (world, navigator) = before([0.12, FOOT_M], 0.);
        (engine.map, engine.navigator) = (world, navigator);
        see_ball(&mut engine.map, [0.12, FOOT_M], 9.9);
        engine.sense(&told(1, 10.));
        let mut jobs = Vec::new();
        // Late, from the robot that was linked before. It was in order until then, and so was its clock.
        for late in [told(0, 0.5), told(1, 0.5), told(1, f64::NAN)] {
            engine.sense(&late);
            assert!((10. ..11.).contains(&engine.now()) && engine.map.at == 10.);
            engine.tick(engine.now(), &mut jobs);
        }
        engine.sense(&told(1, 10.05));
        let steering = engine.tick(engine.now(), &mut jobs);
        assert_eq!((steering.skill, steering.phase), (None, Phase::LineUp), "it was seen before the duck stood");
        // Nor does a step count that is asked for with an older time than the duck's.
        let (mut world, mut navigator) = before([0.12, FOOT_M], 0.);
        world.at = 10.;
        assert_eq!((navigator.step(&world, 0.5).drive, navigator.settling.0), ([0.; 3], None));
        assert!(is_fresh(1., 1., 0.) && !is_fresh(1., 1.1, 5.) && !is_fresh(9., 1., 5.) && !is_fresh(f64::NAN, 1., 5.));
    }

    #[test]
    fn a_goal_that_is_nowhere_has_no_way() {
        let map = room(|_, _| Some(0.));
        let (mut planner, mut path) = (Planner::default(), Vec::new());
        for at in [[f32::NAN, 0.], [f32::INFINITY, 0.], [1e30, -1e30], [f32::MAX, f32::MAX]] {
            assert!(!planner.plan(&map, [0.; 2], Goal { at, within: 0. }, &mut path), "{at:?}");
        }
        // The grid follows the duck to the end of what can be counted.
        let mut far = Costmap::default();
        [[9e9, -9e9], [-9e9, 9e9], [f32::NAN; 2]].iter().for_each(|at| far.refresh(&SparseVoxelMap::default(), *at));
    }

    #[test]
    fn the_way_leads_around_a_wall_and_there_is_none_out_of_a_ring() {
        let wall = room(|x, y| Some(if x.abs() < 0.05 && y > -0.6 { 0.2 } else { 0. }));
        let (mut planner, mut path) = (Planner::default(), Vec::new());
        let goal = Goal { at: [0.6, 0.4], within: 0. };
        assert!(planner.plan(&wall, [-0.6, 0.4], goal, &mut path));
        assert!(path.iter().all(|at| wall.room(*at) >= 0.), "{path:?}");
        assert!(path.iter().any(|at| at[1] < -0.65));
        let end = path[path.len() - 1];
        assert!((end[0] - 0.6).hypot(end[1] - 0.4) < 0.04);
        // Anywhere near enough will do.
        assert!(planner.plan(&wall, [0.2, -0.4], Goal { at: [0.6, 0.4], within: 0.5 }, &mut path));
        let end = path[path.len() - 1];
        assert!(((end[0] - 0.6).hypot(end[1] - 0.4) - 0.5).abs() < 0.05, "{end:?}");
        let ring = room(|x, y| Some(if (0.4..0.5).contains(&x.hypot(y)) { -0.4 } else { 0. }));
        assert!(!planner.plan(&ring, [0., 0.], goal, &mut path) && path.is_empty());
    }
}
