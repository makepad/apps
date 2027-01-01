//! Surfaces as 2 cm voxels in chunks of 16 x 16 x 16, found by hashing. A cell keeps the mean of the points
//! that fell into it, so that a wall is as thin as it was measured, and also when the camera looked *through*
//! the floor there: that is how a table's edge is known although nothing was ever seen at it.
use super::hub_client::DepthFrame;
use super::{add, cross, dot, length, scale, sub, Beam, Class, Point, Pose, TOF_RANGE};
use std::collections::HashMap;
use std::hash::{BuildHasherDefault, Hasher};

pub const VOXEL_M: f32 = 0.02;
pub const SIDE: usize = 16;
pub const CELLS: usize = SIDE * SIDE * SIDE;
pub const CHUNK_M: f32 = VOXEL_M * SIDE as f32;
/// This far from 0 a height is the floor's, m.
pub const FLOOR_M: f32 = 0.025;
/// What is lower than this is not the floor any more, m.
pub const DROP_M: f32 = -0.035;
/// More hits than this make a cell no surer, so that what was taken away disappears in a few looks.
pub const MOST_HITS: u8 = 40;
/// More chunks than this are not kept, some 100 MB. Then the farthest go, a few more than needed, so that
/// it does not happen with every look.
pub const MOST_CHUNKS: usize = 2048;
const ROOM_CHUNKS: usize = 256;
/// The cells of chunks that went are kept for the next ones, up to so many.
const SPARE: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ChunkKey(pub i16, pub i16, pub i16);

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct VoxelCell {
    pub rgb: [u8; 3],
    pub class: Class,
    /// Unit length is 127; all zero while unknown.
    pub normal: [i8; 3],
    /// How often a surface was measured here; 0 for none.
    pub hits: u8,
    /// Where in the cell the surface is, from its middle: 127 is half a cell.
    offset: [i8; 3],
    /// How often something was seen through the floor of this cell.
    pub voids: u8,
}
const _: () = assert!(size_of::<VoxelCell>() == 12 && !std::mem::needs_drop::<VoxelCell>());

pub struct Chunk {
    pub key: ChunkKey,
    pub cells: Box<[VoxelCell]>,
    /// [`SparseVoxelMap::clock`] when it last changed. Whoever derives something from it compares.
    pub version: u32,
    /// The keyframe it was first seen from: it moves along when that one is corrected.
    anchor: u32,
    /// Cells with a surface, and cells that were looked through.
    pub filled: u16,
    voids: u16,
}

impl Chunk {
    /// Where the surface in one of its cells is.
    pub fn point(&self, cell: usize) -> Point {
        let corner = [self.key.0, self.key.1, self.key.2].map(|k| i32::from(k) * SIDE as i32);
        let at = [cell % SIDE, cell / SIDE % SIDE, cell / (SIDE * SIDE)];
        std::array::from_fn(|i| ((corner[i] + at[i] as i32) as f32 + 0.5 + f32::from(self.cells[cell].offset[i]) / 254.) * VOXEL_M)
    }

    fn middle(&self) -> Point {
        [self.key.0, self.key.1, self.key.2].map(|k| (f32::from(k) + 0.5) * CHUNK_M)
    }

    /// Something says that this surface is not there: a few times, and it is gone.
    fn weaken(&mut self, cell: usize) {
        let cell = &mut self.cells[cell];
        cell.hits = cell.hits.saturating_sub(2 + cell.hits / 4);
        if cell.hits == 0 {
            *cell = VoxelCell { voids: cell.voids, ..VoxelCell::default() };
            self.filled -= 1;
        }
    }
}

/// Mixes the three parts of a [`ChunkKey`]; std's own hasher is several times slower.
#[derive(Default)]
struct KeyHasher(u64);

impl Hasher for KeyHasher {
    fn finish(&self) -> u64 {
        self.0 ^ self.0 >> 29
    }

    fn write(&mut self, bytes: &[u8]) {
        bytes.iter().for_each(|byte| self.write_i16(i16::from(*byte)));
    }

    fn write_i16(&mut self, part: i16) {
        self.0 = (self.0.rotate_left(16) ^ u64::from(part as u16)).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    }
}

/// Everything seen from one keyframe moves with it. Scaling is about where the camera was before.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Move {
    pub anchor: u32,
    pub delta: Pose,
    pub about: Point,
    pub scale: f32,
}

impl Move {
    pub fn apply(&self, p: Point) -> Point {
        self.delta.apply(add(self.about, scale(sub(p, self.about), self.scale)))
    }
}

#[derive(Default)]
pub struct SparseVoxelMap {
    chunks: Vec<Chunk>,
    index: HashMap<ChunkKey, u32, BuildHasherDefault<KeyHasher>>,
    /// The chunk of the last point: the next one is mostly in it too.
    recent: Option<(ChunkKey, u32)>,
    clock: u32,
    moving: Vec<(Point, VoxelCell, u32)>,
    /// Empty cells for the next chunks.
    spare: Vec<Box<[VoxelCell]>>,
    distances: Vec<f32>,
    has_told: bool,
}

/// The chunk and the cell of a point; `None` outside of the 10 km that can be counted.
fn locate(p: Point) -> Option<(ChunkKey, usize, [i8; 3])> {
    let parts = p.map(|v| v / VOXEL_M);
    if !parts.iter().all(|v| v.abs() < 32_000. * SIDE as f32) {
        return None;
    }
    let cell = parts.map(|v| v.floor());
    let offset = [0, 1, 2].map(|i| ((parts[i] - cell[i] - 0.5) * 254.) as i8);
    let cell = cell.map(|v| v as i32);
    let [x, y, z] = cell.map(|v| v.rem_euclid(SIDE as i32) as usize);
    let [a, b, c] = cell.map(|v| v.div_euclid(SIDE as i32) as i16);
    Some((ChunkKey(a, b, c), (z * SIDE + y) * SIDE + x, offset))
}

impl SparseVoxelMap {
    /// Forgets everything. The clock goes on, so that nobody takes a new chunk for an old one.
    pub fn clear(&mut self) {
        *self = Self { clock: self.clock + 1, ..Self::default() };
    }

    /// Gives back the chunks that hold nothing any more, and the farthest ones where there are too many.
    /// Call it when what is derived from the map has seen them empty. Returns whether something that was
    /// known is not any more.
    pub fn tidy(&mut self, at: [f32; 2]) -> bool {
        let far = |chunk: &Chunk| {
            let [x, y, _] = chunk.middle();
            (x - at[0]).hypot(y - at[1])
        };
        let filled = self.chunks.iter().filter(|chunk| chunk.filled > 0 || chunk.voids > 0).count();
        let must_forget = filled > MOST_CHUNKS;
        let mut most = f32::INFINITY;
        if must_forget {
            self.distances.clear();
            self.distances.extend(self.chunks.iter().filter(|chunk| chunk.filled > 0 || chunk.voids > 0).map(far));
            most = *self.distances.select_nth_unstable_by(MOST_CHUNKS - ROOM_CHUNKS, f32::total_cmp).1;
            if !self.has_told {
                self.has_told = true;
                makepad_widgets::log!("The duck's map is full: it forgets what is farther than {most:.1} m");
            }
        }
        let mut i = 0;
        while i < self.chunks.len() {
            let chunk = &self.chunks[i];
            if (chunk.filled > 0 || chunk.voids > 0) && far(chunk) < most {
                i += 1;
                continue;
            }
            let mut gone = self.chunks.swap_remove(i);
            self.index.remove(&gone.key);
            if let Some(moved) = self.chunks.get(i) {
                self.index.insert(moved.key, i as u32);
            }
            self.recent = None;
            if self.spare.len() < SPARE {
                gone.cells.fill(VoxelCell::default());
                self.spare.push(gone.cells);
            }
        }
        must_forget
    }

    pub fn chunks(&self) -> &[Chunk] {
        &self.chunks
    }

    pub fn chunk(&self, key: ChunkKey) -> Option<&Chunk> {
        self.index.get(&key).map(|at| &self.chunks[*at as usize])
    }

    /// Counts the changes.
    pub fn clock(&self) -> u32 {
        self.clock
    }

    pub fn occupied(&self) -> u32 {
        self.chunks.iter().map(|chunk| u32::from(chunk.filled)).sum()
    }

    pub fn cell(&self, p: Point) -> Option<&VoxelCell> {
        let (key, cell, _) = locate(p)?;
        self.chunk(key).map(|chunk| &chunk.cells[cell])
    }

    fn chunk_mut(&mut self, key: ChunkKey, anchor: u32) -> &mut Chunk {
        let at = match self.recent {
            Some((recent, at)) if recent == key => at,
            _ => *self.index.entry(key).or_insert_with(|| {
                let cells = self.spare.pop().unwrap_or_else(|| vec![VoxelCell::default(); CELLS].into());
                self.chunks.push(Chunk { key, cells, version: 0, anchor, filled: 0, voids: 0 });
                self.chunks.len() as u32 - 1
            }),
        };
        self.recent = Some((key, at));
        let chunk = &mut self.chunks[at as usize];
        if chunk.filled == 0 {
            chunk.anchor = anchor;
        }
        chunk.version = self.clock;
        chunk
    }

    /// Lays a measured surface into its cell, as `cell` says and with the weight of its hits.
    fn put(&mut self, p: Point, new: &VoxelCell, anchor: u32) {
        let Some((key, at, offset)) = locate(p) else { return };
        let chunk = self.chunk_mut(key, anchor);
        let cell = &mut chunk.cells[at];
        chunk.voids += u16::from(cell.voids == 0 && new.voids > 0);
        cell.voids = cell.voids.saturating_add(new.voids).min(MOST_HITS);
        if new.hits == 0 {
            return;
        }
        if cell.hits == 0 {
            chunk.filled += 1;
            *cell = VoxelCell { offset, voids: cell.voids, ..*new };
            return;
        }
        let share = f32::from(new.hits) / (f32::from(cell.hits) + f32::from(new.hits));
        let blend = |a: f32, b: f32| a + (b - a) * share.max(0.08);
        for i in 0..3 {
            cell.rgb[i] = blend(cell.rgb[i].into(), new.rgb[i].into()).round() as u8;
            cell.offset[i] = blend(cell.offset[i].into(), offset[i].into()).round() as i8;
            cell.normal[i] = blend(cell.normal[i].into(), new.normal[i].into()).round() as i8;
        }
        cell.hits = cell.hits.saturating_add(new.hits).min(MOST_HITS);
        if new.class != 0 {
            cell.class = new.class;
        }
    }

    /// The floor was measured at a place, or it was looked through. Each takes from the other, so that
    /// however sure the map was of a floor, a few looks into the depth undo it.
    fn weigh_floor(&mut self, x: f32, y: f32, is_there: bool, anchor: u32) {
        let Some((key, at, _)) = locate([x, y, VOXEL_M * 0.5]) else { return };
        if !is_there {
            let chunk = self.chunk_mut(key, anchor);
            let cell = &mut chunk.cells[at];
            chunk.voids += u16::from(cell.voids == 0);
            cell.voids = (cell.voids + 1).min(MOST_HITS);
            // Every layer that can hold the floor's surface.
            for layer in -2..2 {
                let Some((key, at, _)) = locate([x, y, (layer as f32 + 0.5) * VOXEL_M]) else { continue };
                let Some(chunk) = self.index.get(&key).copied() else { continue };
                let chunk = &mut self.chunks[chunk as usize];
                if chunk.cells[at].hits > 0 && chunk.point(at)[2].abs() < FLOOR_M {
                    chunk.weaken(at);
                    chunk.version = self.clock;
                }
            }
        } else if let Some(chunk) = self.index.get(&key).map(|at| *at as usize) {
            // Most floor was never looked through, and then nothing changes.
            let chunk = &mut self.chunks[chunk];
            if chunk.cells[at].voids > 0 {
                chunk.cells[at].voids -= 1;
                chunk.voids -= u16::from(chunk.cells[at].voids == 0);
                chunk.version = self.clock;
            }
        }
    }

    /// Whether the way from the eye to `to` went through the floor on its way down to something lower.
    fn look_through(&mut self, eye: Point, to: Point, range: f32, anchor: u32) {
        // A camera that leans a degree more than it knows sees a far floor a little too low.
        let far = length(sub(to, eye));
        if eye[2] <= 0. || to[2] >= DROP_M.min(-0.02 * far.min(range)) {
            return;
        }
        let crossing = add(eye, scale(sub(to, eye), eye[2] / (eye[2] - to[2])));
        if length(sub(crossing, eye)) < range {
            self.weigh_floor(crossing[0], crossing[1], false, anchor);
        }
    }

    /// Takes in a depth picture: what it sees through is no longer there, and what it sees is.
    pub fn fuse(&mut self, world_from_cam: &Pose, frame: &DepthFrame, range: f32, anchor: u32) {
        self.clock += 1;
        self.recent = None;
        self.carve(world_from_cam, frame, range);
        let (width, height) = (frame.lens.width, frame.lens.height);
        let point = |x: usize, y: usize| (frame.z[y * width + x] > 0.).then(|| scale(frame.lens.ray(x as f32, y as f32), frame.z[y * width + x]));
        for y in 1..height.saturating_sub(1) {
            for x in 1..width.saturating_sub(1) {
                let Some(p) = point(x, y) else { continue };
                // Between a near thing and what is behind it, the model draws points that are nowhere.
                let sides = [point(x - 1, y), point(x + 1, y), point(x, y - 1), point(x, y + 1)];
                let [Some(left), Some(right), Some(up), Some(down)] = sides else { continue };
                let jumps = |a: Point, b: Point| (a[2] - p[2]).abs().min((b[2] - p[2]).abs()) > 0.05 * p[2] + 0.02;
                if jumps(left, right) || jumps(up, down) {
                    continue;
                }
                let at = world_from_cam.apply(p);
                self.look_through(world_from_cam.pos, at, range, anchor);
                if length(p) > range {
                    continue;
                }
                let across = cross(sub(down, up), sub(right, left));
                let normal = if length(across) > 1e-9 { world_from_cam.turn(scale(across, 127. / length(across))).map(|v| v as i8) } else { [0; 3] };
                self.put(at, &VoxelCell { rgb: frame.rgb[y * width + x], normal, hits: 1, ..VoxelCell::default() }, anchor);
                if at[2].abs() < FLOOR_M {
                    self.weigh_floor(at[0], at[1], true, anchor);
                }
            }
        }
    }

    /// Takes in the range finder's zones. They are few, but sure and at once there.
    pub fn fuse_beams(&mut self, world_from_cam: &Pose, beams: &[Beam], anchor: u32) {
        self.clock += 1;
        self.recent = None;
        for beam in beams.iter().filter(|beam| beam.far > 0.) {
            let [from, along] = [world_from_cam.apply(beam.from), world_from_cam.turn(beam.along)];
            // Nothing in sight, where the floor would be well within reach, is a drop too.
            let far = beam.far.min(4.);
            let at = add(from, scale(along, far));
            self.look_through(from, at, if beam.far.is_finite() { TOF_RANGE[1] } else { 1. }, anchor);
            if beam.far > TOF_RANGE[1] {
                continue;
            }
            // The eye gives a surface its colour, later.
            self.put(at, &VoxelCell { rgb: [128; 3], hits: 1, ..VoxelCell::default() }, anchor);
            if at[2].abs() < FLOOR_M {
                self.weigh_floor(at[0], at[1], true, anchor);
            }
        }
    }

    /// Weakens the surfaces that the picture sees through.
    fn carve(&mut self, world_from_cam: &Pose, frame: &DepthFrame, range: f32) {
        const REACH: f32 = CHUNK_M * 0.87;
        let cam_from_world = world_from_cam.inverse();
        let (width, height) = (frame.lens.width, frame.lens.height);
        for chunk in self.chunks.iter_mut().filter(|chunk| chunk.filled > 0) {
            let middle = cam_from_world.apply(chunk.middle());
            if middle[2] < -REACH || length(middle) > range + REACH {
                continue;
            }
            let mut changed = false;
            for cell in 0..CELLS {
                if chunk.cells[cell].hits == 0 {
                    continue;
                }
                let p = cam_from_world.apply(chunk.point(cell));
                let Some([x, y]) = frame.lens.project(p).filter(|_| p[2] < range) else { continue };
                let (x, y) = ((x + 0.5) as usize, (y + 0.5) as usize);
                // The nearest of what is around: at an edge the picture may be a pixel off.
                let mut near = f32::INFINITY;
                for row in y.saturating_sub(1)..(y + 2).min(height) {
                    for z in &frame.z[row * width + x.saturating_sub(1)..row * width + (x + 2).min(width)] {
                        near = near.min(if *z > 0. { *z } else { 0. });
                    }
                }
                if near <= p[2] + (0.04 * p[2]).max(0.04) {
                    continue;
                }
                chunk.weaken(cell);
                changed = true;
            }
            if changed {
                chunk.version = self.clock;
            }
        }
    }

    /// Says what the surfaces at these points belong to.
    pub fn paint(&mut self, points: impl Iterator<Item = Point>, class: Class) {
        self.clock += 1;
        for (key, cell, _) in points.filter_map(locate) {
            let Some(at) = self.index.get(&key) else { continue };
            let chunk = &mut self.chunks[*at as usize];
            if chunk.cells[cell].hits > 0 && chunk.cells[cell].class != class {
                chunk.cells[cell].class = class;
                chunk.version = self.clock;
            }
        }
    }

    /// Moves what was seen from corrected keyframes to where it belongs.
    pub fn reanchor(&mut self, moves: &[Move]) {
        self.clock += 1;
        self.recent = None;
        let mut moving = std::mem::take(&mut self.moving);
        for chunk in &mut self.chunks {
            let Some(step) = moves.iter().find(|step| step.anchor == chunk.anchor) else { continue };
            let middle = chunk.middle();
            if length(sub(step.apply(middle), middle)) < VOXEL_M * 0.2 {
                continue;
            }
            chunk.version = self.clock;
            for cell in 0..CELLS {
                if chunk.cells[cell].hits > 0 || chunk.cells[cell].voids > 0 {
                    let is_surface = chunk.cells[cell].hits > 0;
                    let turned = step.delta.turn(chunk.cells[cell].normal.map(f32::from)).map(|v| v as i8);
                    let at = step.apply(chunk.point(cell));
                    // The floor stays where the feet are.
                    let at = if is_surface { at } else { [at[0], at[1], VOXEL_M * 0.5] };
                    moving.push((at, VoxelCell { normal: turned, ..chunk.cells[cell] }, chunk.anchor));
                }
            }
            chunk.cells.fill(VoxelCell::default());
            (chunk.filled, chunk.voids) = (0, 0);
        }
        for (at, cell, anchor) in moving.drain(..) {
            self.put(at, &cell, anchor);
        }
        // Its room is used again.
        self.moving = moving;
    }
}

/// The normal of a cell as a unit vector, or straight up where it is not known.
pub fn unit_normal(cell: &VoxelCell) -> Point {
    let normal = cell.normal.map(f32::from);
    let long = dot(normal, normal).sqrt();
    if long > 1. { scale(normal, 1. / long) } else { [0., 0., 1.] }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_point_comes_back_from_its_cell_and_the_mean_of_many() {
        let mut map = SparseVoxelMap::default();
        for p in [[0.013, -0.027, 0.001], [-1.234, 5.678, -0.7], [0., 0., 0.]] {
            map.put(p, &VoxelCell { hits: 1, ..VoxelCell::default() }, 0);
            let (key, cell, _) = locate(p).unwrap();
            assert!(length(sub(map.chunk(key).unwrap().point(cell), p)) < 2e-4, "{p:?}");
        }
        (0..60).for_each(|i| map.put([1.003 + 0.0002 * (i % 10) as f32, 1.01, 1.01], &VoxelCell { hits: 1, ..VoxelCell::default() }, 0));
        let (key, cell, _) = locate([1.004, 1.01, 1.01]).unwrap();
        let chunk = map.chunk(key).unwrap();
        assert!((chunk.point(cell)[0] - 1.004).abs() < 6e-4 && chunk.cells[cell].hits == MOST_HITS);
        assert_eq!(map.occupied(), 4);
        for p in [[f32::NAN, 0., 0.], [f32::INFINITY, 0., 0.], [0., -1e9, 0.]] {
            assert!(locate(p).is_none());
        }
    }

    #[test]
    fn what_is_empty_or_too_far_away_is_given_back() {
        let mut map = SparseVoxelMap::default();
        let seen = VoxelCell { hits: 1, ..VoxelCell::default() };
        let place = |i: usize| [(i % 64) as f32 * CHUNK_M + 0.01, (i / 64) as f32 * CHUNK_M + 0.01, 0.01];
        (0..MOST_CHUNKS).for_each(|i| map.put(place(i), &seen, 0));
        assert!(!map.tidy([0.; 2]) && map.chunks().len() == MOST_CHUNKS);
        map.put(place(MOST_CHUNKS), &seen, 0);
        assert!(map.tidy([0.; 2]), "it had to forget something");
        assert!(map.chunks().len() <= MOST_CHUNKS - ROOM_CHUNKS && map.chunks().len() > MOST_CHUNKS / 2);
        let far = |p: Point| p[0].hypot(p[1]);
        let kept = map.chunks().iter().map(|chunk| far(chunk.middle())).fold(0., f32::max);
        assert!((0..=MOST_CHUNKS).filter(|i| map.cell(place(*i)).is_none()).all(|i| far(place(i)) > kept - CHUNK_M));
        // Each is still found where it is.
        assert!(map.chunks().iter().all(|chunk| map.chunk(chunk.key).is_some_and(|found| found.key == chunk.key && found.filled == 1)));
        // What nobody sees any more leaves nothing behind, and one that was looked through stays.
        for i in 0..map.chunks.len() {
            let cell = map.chunks[i].cells.iter().position(|cell| cell.hits > 0).unwrap();
            map.chunks[i].weaken(cell);
        }
        map.weigh_floor(0.01, 0.01, false, 0);
        assert!(!map.tidy([0.; 2]) && map.chunks().len() == 1 && map.spare.len() == SPARE);
        map.weigh_floor(0.01, 0.01, true, 0);
        assert!(!map.tidy([0.; 2]) && map.chunks().is_empty() && map.index.is_empty());
        map.put(place(0), &seen, 0);
        assert_eq!((map.occupied(), map.chunks()[0].cells.iter().filter(|cell| cell.hits > 0).count()), (1, 1));
    }

    #[test]
    fn a_corrected_keyframe_takes_its_surfaces_along_and_no_others() {
        let mut map = SparseVoxelMap::default();
        let wall = |x: f32| (0..20).map(move |i| [x, 0.02 * i as f32 + 0.01, 0.11]);
        wall(0.11).for_each(|p| map.put(p, &VoxelCell { hits: 3, class: 2, ..VoxelCell::default() }, 1));
        wall(2.11).for_each(|p| map.put(p, &VoxelCell { hits: 3, ..VoxelCell::default() }, 2));
        let step = Move { anchor: 2, delta: Pose::flat(0.1, 0., 0.), about: [2., 0., 0.], scale: 1. };
        map.reanchor(&[step]);
        assert!(map.cell([0.11, 0.05, 0.11]).is_some_and(|cell| (cell.hits, cell.class) == (3, 2)));
        assert_eq!(map.cell([2.11, 0.05, 0.11]).unwrap().hits, 0);
        assert_eq!(map.cell([2.21, 0.05, 0.11]).unwrap().hits, 3);
        assert_eq!(map.occupied(), 40);
        // Half as far again from where the camera was.
        map.reanchor(&[Move { delta: Pose::IDENTITY, scale: 1.5, ..step }]);
        assert_eq!(map.cell([2.315, 0.075, 0.165]).unwrap().hits, 3);
    }
}
