//! The map as the 3D view draws it: small squares for the surfaces, and lines and names over them. A chunk's
//! squares are made anew only when it changed, in the room they had before, so that only those go to the GPU.
use super::costmap::{Ground, ACROSS, CELL_M};
use super::entities::{EntityKind, Label, WorldEntity};
use super::voxel_map::{unit_normal, ChunkKey, CELLS, VOXEL_M};
use super::{add, cross, length, scale, sub, DuckWorldMap, Lens, Point, Pose};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[repr(C)]
pub struct SurfelVertex {
    pub at: Point,
    /// Unit length is 127; the fourth is not used.
    pub normal: [i8; 4],
    pub rgba: [u8; 4],
}
const _: () = assert!(size_of::<SurfelVertex>() == 20 && !std::mem::needs_drop::<SurfelVertex>());

/// One chunk's squares: four corners each, and two triangles.
#[derive(Clone, Debug)]
pub struct ChunkMesh {
    pub key: ChunkKey,
    /// The chunk's own version. The view uploads it when it is another than the last time.
    pub version: u32,
    pub vertices: Vec<SurfelVertex>,
    pub indices: Vec<u32>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Line {
    pub from: Point,
    pub to: Point,
    pub rgba: [u8; 4],
    /// In the view's strokes, each about a pixel.
    pub width: f32,
}
const _: () = assert!(size_of::<Line>() == 32 && !std::mem::needs_drop::<Line>());

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tag {
    pub at: Point,
    pub label: Label,
    pub id: u32,
    pub confidence: f32,
    pub rgba: [u8; 4],
}

const CAMERA: [u8; 4] = [120, 200, 255, 255];
const PAST: [u8; 4] = [70, 110, 150, 160];
const TRAIL: [u8; 4] = [90, 220, 190, 220];
const PATH: [u8; 4] = [250, 200, 76, 255];
const CLIFF: [u8; 4] = [255, 70, 60, 255];
const WALL: [u8; 4] = [255, 160, 70, 255];
const UNKNOWN: [u8; 4] = [90, 130, 160, 110];

/// What only the distance beams have found has no colour of its own; the map holds it as grey.
const COLORLESS: [u8; 3] = [128; 3];
const SENSED: [u8; 3] = [58, 134, 142];
/// A square leaves room around it, so that the thing itself is seen through the map, and lies a little over it.
const HALF_SQUARE_M: f32 = VOXEL_M * 0.28;
const OVER_M: f32 = 0.003;

fn tint(kind: EntityKind) -> [u8; 4] {
    match kind {
        EntityKind::Object => [200, 200, 210, 230],
        EntityKind::Person => [110, 190, 255, 230],
        EntityKind::Ball => [255, 150, 60, 230],
        EntityKind::Hazard => CLIFF,
        EntityKind::Furniture => [180, 150, 230, 230],
    }
}

/// So many of them are kept.
const SPARE: usize = 64;

#[derive(Clone, Debug, Default)]
pub struct WorldOverlayMesh {
    /// In the order of the map's chunks. A place can go over to another chunk: compare its key as well.
    pub chunks: Vec<ChunkMesh>,
    /// Meshes of chunks that went, for the room that they have.
    spare: Vec<ChunkMesh>,
    pub lines: Vec<Line>,
    pub tags: Vec<Tag>,
}

impl WorldOverlayMesh {
    /// Catches up with the map. Where nothing grew, it allocates nothing.
    pub fn rebuild(&mut self, map: &DuckWorldMap, path: &[[f32; 2]]) {
        let chunks = map.voxels.chunks();
        // One that went has moved another to its place: that one's mesh goes along, and is as good as before.
        for (i, chunk) in chunks.iter().enumerate().take(self.chunks.len()) {
            if self.chunks[i].key != chunk.key {
                if let Some(from) = self.chunks[i..].iter().position(|mesh| mesh.key == chunk.key) {
                    self.chunks.swap(i, i + from);
                }
            }
        }
        self.spare.extend(self.chunks.drain(chunks.len().min(self.chunks.len())..));
        self.spare.truncate(SPARE);
        for (i, chunk) in chunks.iter().enumerate() {
            if i == self.chunks.len() {
                let mesh = self.spare.pop().map(|mesh| ChunkMesh { version: 0, ..mesh });
                self.chunks.push(mesh.unwrap_or(ChunkMesh { key: chunk.key, version: 0, vertices: Vec::new(), indices: Vec::new() }));
            }
            let mesh = &mut self.chunks[i];
            // The map's clock never goes back, also not for another room.
            if (mesh.key, mesh.version) == (chunk.key, chunk.version) {
                continue;
            }
            (mesh.key, mesh.version) = (chunk.key, chunk.version);
            mesh.vertices.clear();
            mesh.indices.clear();
            // Room for some more than there are, so that a surface that comes and goes needs no new one.
            let squares = usize::from(chunk.filled).next_multiple_of(128);
            mesh.vertices.reserve(squares * 4);
            mesh.indices.reserve(squares * 6);
            for cell in 0..CELLS {
                let voxel = &chunk.cells[cell];
                // What was seen only once may be noise.
                if voxel.hits < 2 {
                    continue;
                }
                let normal = unit_normal(voxel);
                let at = add(chunk.point(cell), scale(normal, OVER_M));
                let side = cross(if normal[2].abs() > 0.9 { [1., 0., 0.] } else { [0., 0., 1.] }, normal);
                let side = scale(side, HALF_SQUARE_M / length(side));
                let up = cross(normal, side);
                let first = mesh.vertices.len() as u32;
                let [r, g, b] = if voxel.rgb == COLORLESS { SENSED } else { voxel.rgb };
                let packed = normal.map(|v| (v * 127.) as i8);
                for (s, u) in [(-1., -1.), (1., -1.), (1., 1.), (-1., 1.)] {
                    let corner = add(at, add(scale(side, s), scale(up, u)));
                    mesh.vertices.push(SurfelVertex { at: corner, normal: [packed[0], packed[1], packed[2], 0], rgba: [r, g, b, 255] });
                }
                mesh.indices.extend([0, 1, 2, 0, 2, 3].map(|corner| first + corner));
            }
        }
        self.lines.clear();
        self.tags.clear();
        let lens = Lens::of_field(16, 9, map.config.camera_field);
        for keyframe in &map.keyframes {
            self.camera(&lens, &keyframe.world_from_cam, 0.03, PAST, 1.);
        }
        self.camera(&lens, &map.world_from_cam, 0.12, CAMERA, 1.6);
        self.polyline(map.trail.iter().copied(), 0.004, TRAIL, 1.6);
        self.way(std::iter::once(map.stance.at).filter(|_| !path.is_empty()).chain(path.iter().copied()));
        map.entities.iter().for_each(|entity| self.entity(entity));
        self.cliffs(map);
    }

    fn line(&mut self, from: Point, to: Point, rgba: [u8; 4], width: f32) {
        self.lines.push(Line { from, to, rgba, width });
    }

    fn polyline(&mut self, places: impl Iterator<Item = [f32; 2]>, height: f32, rgba: [u8; 4], width: f32) {
        let mut before = None;
        for [x, y] in places {
            let at = [x, y, height];
            if let Some(from) = before.replace(at) {
                self.line(from, at, rgba, width);
            }
        }
    }

    /// The way that the duck will take, dashed: what is walked already is a whole line.
    fn way(&mut self, places: impl Iterator<Item = [f32; 2]>) {
        const DASH_M: f32 = 0.025;
        let (mut before, mut gone) = (None, 0.);
        for [x, y] in places {
            let to = [x, y, 0.008];
            let Some(from) = before.replace(to) else { continue };
            let (along, mut at) = (sub(to, from), 0.);
            let long = length(along);
            while at < long {
                // The dashes go on around a corner.
                let left = DASH_M - gone % DASH_M;
                let end = (at + left.max(1e-4)).min(long);
                if (gone / DASH_M) as u32 % 2 == 0 {
                    self.line(add(from, scale(along, at / long)), add(from, scale(along, end / long)), PATH, 2.4);
                }
                (gone, at) = (gone + end - at, end);
            }
        }
    }

    /// The pyramid that a camera sees, `deep` long.
    fn camera(&mut self, lens: &Lens, world_from_cam: &Pose, deep: f32, rgba: [u8; 4], width: f32) {
        let (right, bottom) = (lens.width as f32 - 0.5, lens.height as f32 - 0.5);
        let corners = [[-0.5, -0.5], [right, -0.5], [right, bottom], [-0.5, bottom]].map(|[x, y]| world_from_cam.apply(scale(lens.ray(x, y), deep)));
        for i in 0..4 {
            self.line(world_from_cam.pos, corners[i], rgba, width);
            self.line(corners[i], corners[(i + 1) % 4], rgba, width);
        }
    }

    fn entity(&mut self, entity: &WorldEntity) {
        let mut rgba = tint(entity.kind);
        rgba[3] = (f32::from(rgba[3]) * entity.confidence.clamp(0.25, 1.)) as u8;
        let corner = |i: usize| [0, 1, 2].map(|axis| if i >> axis & 1 == 0 { entity.low[axis] } else { entity.high[axis] });
        for (a, axis) in (0..8).flat_map(|a| [1, 2, 4].map(|axis| (a, axis))).filter(|(a, axis)| a & axis == 0) {
            self.line(corner(a), corner(a | axis), rgba, 1.4);
        }
        if let Some(head) = entity.head {
            self.line(sub(head, [0.05, 0., 0.]), add(head, [0.05, 0., 0.]), rgba, 2.);
            self.line(sub(head, [0., 0.05, 0.]), add(head, [0., 0.05, 0.]), rgba, 2.);
        }
        let above = [entity.center[0], entity.center[1], entity.high[2] + 0.03];
        self.tags.push(Tag { at: above, label: entity.label, id: entity.id, confidence: entity.confidence, rgba });
    }

    /// Where the known floor ends: at a drop, before something that stands there, and where nobody has looked yet.
    fn cliffs(&mut self, map: &DuckWorldMap) {
        const HALF: f32 = CELL_M * 0.5;
        let grounds = map.costmap.grounds();
        for (cell, _) in grounds.iter().enumerate().filter(|(_, ground)| **ground == Ground::Floor) {
            let [x, y] = map.costmap.place(cell);
            let (column, row) = (cell % ACROSS, cell / ACROSS);
            let sides = [
                (column > 0, cell.wrapping_sub(1), [-HALF, -HALF], [-HALF, HALF]),
                (column + 1 < ACROSS, cell + 1, [HALF, -HALF], [HALF, HALF]),
                (row > 0, cell.wrapping_sub(ACROSS), [-HALF, -HALF], [HALF, -HALF]),
                (row + 1 < ACROSS, cell + ACROSS, [-HALF, HALF], [HALF, HALF]),
            ];
            for (_, next, a, b) in sides.into_iter().filter(|(is_inside, ..)| *is_inside) {
                let (rgba, width) = match grounds[next] {
                    Ground::Floor => continue,
                    Ground::Cliff => (CLIFF, 3.),
                    Ground::Obstacle => (WALL, 2.),
                    _ => (UNKNOWN, 1.),
                };
                self.line([x + a[0], y + a[1], 0.006], [x + b[0], y + b[1], 0.006], rgba, width);
            }
        }
    }
}
