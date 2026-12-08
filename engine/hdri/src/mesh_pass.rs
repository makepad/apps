//! A mesh scene (mesh_scene.rs) drawn over a baked map: only the texels its instances cover (each instance's world box
//! as seen from the camera, kept as the tiles of texels it reaches) are traced; everything else keeps the bake's own
//! texel. A texel's looks are cast among the instances whose rectangles hold it, not through the whole scene.
//!
//! Per texel, a grid of looks finds what the instances cover of it (as fine as the thinnest part of the instances there
//! asks, so a thin bar keeps its share of the texel instead of flickering), each look stopped at the ground and at what
//! the floor's own casters (the guardrail, the street lamps) hold in front. A few of the covered looks, spread over the
//! texel, are shaded: the surface at each hit is worked out per hit (`MeshScene::surface`), then lit by two estimates
//! kept apart:
//! - the key (the sun, or the moon by night): rays to points spread over its disc (KEY_DISC, the radius the ground's
//!   shadows take), each through the scene and the floor's casters; its light is the generator's own (the floor's
//!   lighting at normal incidence, the map's exposure in). Never filtered, so its shadows keep their edges.
//! - the rest: cosine-spread rays that meet the scene again (lit there by the key and the sky, one bounce), the ground
//!   (the map's own texel of that ground point, its shadows and its texture in) or the sky (a small table of the map
//!   with the key's disc left out). It is taken without the albedo and filtered over the window by an edge-keeping
//!   a-trous filter (normal, depth, and the spread of its own rays' light: the variance comes from the bounce rays, so
//!   it holds with a single shaded look a texel), then multiplied by the albedo again.
//! Light passing foliage is taken through each crown's leaf grid (`MeshScene::transmit`), a leaf lit by the sky its
//! crown leaves open, and a crown far off is drawn by its leaf grid (`MeshScene::stand_in`) instead of its leaves.
//!
//! The texel is then the bake's texel over what the instances leave uncovered, and their light over what they cover,
//! seen through the air over their distance as the map's ground at that distance is (`MeshLight::air`). A look stops at
//! the ground: the plane under the deepest the floor's relief lies (`MeshLight::eye`), and where the floor's own relief
//! and plants stand nearer (the caller's `hides`: the planes' distance, a field's tufts), they hide what stands behind
//! them, a foot in the grass.
//! The pass only reads the map: what it lays over it comes back as a layer (`MeshLayer`), laid by the caller over the
//! bake and over the bake split for the viewer, where it hides the sun's disc by the share it covers.
//!
//! The scene's thin lines (wires, a far tower's members: `ThinLine`) are drawn after: each texel near one takes the
//! share of it the line's true width covers (the area-keeping rule of the skyline's kit.rs, worked out from the look's
//! nearest approach to the line in angle, against the texel's own extent across the line), so a 3 cm wire at 400 m is a
//! faint, even thread and never a dashed one. A line is lit as a round bar: the key over its lit side's mean (one
//! shadow ray through the meshes and the floor's casters), the sky from the table's moments over its seen half. A mesh
//! nearer than the line hides it by the share of the texel it covers in front.
//! Every pass runs over rows spread by the caller's `run` (a Heavy job's `pool.fan_out`), each row checking `cancelled`;
//! a cancelled pass returns no layer.
use makepad_draw::*;
use makepad_render_material::ibl::{self, EnvMap};
use std::sync::OnceLock;

use super::mesh_scene::MeshScene;

/// How many looks a texel takes: a coverage grid of 4 x 4 looks, finer where the instances have thinner parts, up to
/// `grid` a side; `shade` covered looks shaded (each with `key` rays to the key's disc and `sky` bounce rays); whether
/// the bounce light is filtered; and of those shaded looks one in `every` taken. Where the parts a texel's looks meet
/// are thinner than the texel (foliage always), four times `shade` looks are shaded (as many as it has, if fewer), the
/// rays shared out so the texel takes about the same number: each look `key * shade` and `sky * shade` over the
/// number of looks shaded, rounded, at least one.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MeshQuality {
    pub grid: usize,
    pub shade: usize,
    pub key: usize,
    pub sky: usize,
    pub filter: bool,
    /// One in this many of the shaded looks the counts above give a texel is shaded (at least one), at an even
    /// stride from a start drawn per texel: each look of the full set is as likely to be taken, with the same rays,
    /// so the texel's light is the full set's on average, only noisier. 1 takes them all.
    pub every: usize,
}

impl MeshQuality {
    /// A released bake's and an export's: a grid up to 16 a side, four shaded looks, four key rays and six bounce rays
    /// each, filtered (where its parts are thinner than the texel, sixteen looks with a key ray and two bounce rays
    /// each).
    pub const CLEAN: MeshQuality = MeshQuality { grid: 16, shade: 4, key: 4, sky: 6, filter: true, every: 1 };
    /// The released preview's first picture, which the clean pass replaces: CLEAN's looks, one in four of its shaded
    /// ones.
    pub const QUICK: MeshQuality = MeshQuality { every: 4, ..MeshQuality::CLEAN };
    /// A held bake's (a drag): a grid up to 8 a side, one shaded look with four key rays and four bounce rays, filtered
    /// (where its parts are thinner than the texel, foliage always, four looks with a key ray and a bounce ray each).
    /// Its picks fall in the strata at each texel's own offset as the clean pass's do, so it has the clean map's mean.
    pub const HELD: MeshQuality = MeshQuality { grid: 8, shade: 1, key: 4, sky: 4, filter: true, every: 1 };
}

/// The light a mesh scene is drawn under: the generator's own key and sky, and the floor's casters and lamps.
pub struct MeshLight<'a> {
    /// The key's direction (the map's frame, unit) and its irradiance at normal incidence (the map's exposure in).
    pub key: Option<(Vec3f, Vec3f)>,
    /// The key's disc radius, radians (the spread of its rays: the penumbra the ground's shadows take too).
    pub disc: f32,
    /// How far from the key's middle the map draws its disc and its glow, radians: the sky table leaves that out (the
    /// key's estimate carries its light).
    pub key_reach: f32,
    /// How far under the camera the plane looks stop at lies (the flat ground at -eye, and under it the deepest the
    /// floor's relief lies: a dune's hollow; `hides` stops them at the relief itself), and whether that plane stops
    /// looks.
    pub eye: f32,
    pub ground: bool,
    /// The map's turn (degrees, as `HdriParams::rotation_deg`): a direction of the map's frame is drawn at its turn.
    pub rotation_deg: f32,
    /// Whether the floor's own casters (a guardrail, street lamps) stand between a point and a light along a direction.
    pub blocked: &'a (dyn Fn(Vec3f, Vec3f) -> bool + Sync),
    /// Whether one of them stands nearer than `t` along a look from the camera.
    pub nearer: &'a (dyn Fn(Vec3f, f32) -> bool + Sync),
    /// The share of a look the ground's own relief and plants hide at `t` along it (a dune's crest, the grass in front
    /// of a foot): 1 where they stand wholly nearer.
    pub hides: &'a (dyn Fn(Vec3f, f32) -> f32 + Sync),
    /// How far along a look from the camera the map's own far surfaces stand (the skyline's strip; infinite where
    /// none): asked once a texel, at its middle, so nothing of the scene beyond them is drawn over them.
    pub behind: &'a (dyn Fn(Vec3f) -> f32 + Sync),
    /// The street lamps' light on a face at a point facing a normal (none by day).
    pub lamps: &'a (dyn Fn(Vec3f, Vec3f) -> Vec3f + Sync),
    /// What a face sends out of itself (a lamp's lens, an LED strip), its radiance (the map's exposure in).
    pub emit: &'a (dyn Fn(&super::mesh_scene::SurfacePoint) -> Vec3f + Sync),
    /// Whether the scene's own faces stand in a glossy face's mirrored look (a deck under a roof: the roof, not the sky
    /// behind it; a glass door: the deck before it), each met face lit as a bounce meets it; else the mirrored look
    /// reads the sky's table alone.
    pub mirror_faces: bool,
    /// What the air between the camera and a thing some metres off along a look makes of its light: the share kept,
    /// per channel, and the light the air adds (the map's exposure in). The map's own ground at that distance is seen
    /// through the same air, so a thing fades into the haze as the ground round its foot does.
    pub air: &'a (dyn Fn(Vec3f, f32) -> (Vec3f, Vec3f) + Sync),
    /// The scene seen from the key (the floor's `MeshScene::sun_maps`, made for this key), if made: a key ray reads
    /// what the other things before it leave from their maps (`MeshScene::transmit`).
    pub sun: Option<&'a super::mesh_light::SunMaps>,
    /// What a look from the camera reads besides the scene, the map's size and turn and the quality, as one key: the
    /// floor's casters, relief, plants and ground (`nearer`, `hides`, `eye`, `ground`) and the map's far surfaces
    /// (`behind`). A pass over the same scene with the same key (a change of the light that keeps the things, their
    /// ground and the sun: the haze, the clouds, the exposure) takes the looks the last keeping pass cast (`MeshCover`,
    /// kept by the scene) instead of casting them again. None: no looks are kept or taken.
    pub looks_key: Option<u64>,
}

/// What a pass did: the texels it traced and its rays, for the log and the measurements.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct MeshPassStats {
    pub texels: usize,
    pub covered: usize,
    pub looks: u64,
    pub key_rays: u64,
    pub sky_rays: u64,
    /// The thin lines' texels looked at, those a line covers, and the pieces tested there.
    pub line_texels: usize,
    pub line_covered: usize,
    pub line_tests: u64,
}

const A1: f32 = 0.754_877_7;
const A2: f32 = 0.569_840_3;
/// The sky table's size: the map averaged into this many cells (the bounce light's sky; finer is not seen through a
/// cosine lobe).
const SKY_W: usize = 128;
const SKY_H: usize = 64;
/// The a-trous filter: its levels and its stops (luminance in deviations, normal power, depth slope).
const FILTER_LEVELS: usize = 5;
const SIG_L: f32 = 4.0;
const SIG_N: f32 = 64.0;
const SIG_Z: f32 = 1.5;
/// How wide a bounce ray's lobe is taken through foliage (radians): its share of the hemisphere's spread.
const BOUNCE_SPREAD: f32 = 0.5;

/// The side of the square tiles of texels the pass traces and filters by: only the tiles an instance's rectangle
/// reaches are kept, so instances spread over the view cost their own texels, not the box round all of them.
const TILE: usize = 16;
/// How far round a triangle's corners, in texels, its looks are tested (`Laid`): the map bends a straight edge between
/// its corners by about its span squared times the texel's angle over eight, more toward a pole (by the tangent of the
/// elevation): that, twice, and a little more. A triangle steeper than LAY_STEEPEST (within a degree of a pole, where
/// that bending runs away) is not laid: its instance is cast as before.
const LAY_MARGIN: f32 = 0.05;
const LAY_STEEPEST: f32 = 57.0;
/// Two hits within this share of their distance of each other are taken as met at one distance (`Tracer::tile`): a
/// look whose framed hit had such a rival is cast down the instances as before, since a cast's boxes may pass by the
/// nearer of two faces laid one over the other by a rounding hair, and which of two equal ones it takes is its walk's.
const FRAMED_TIE: f32 = 1.0e-5;

/// A look's nearest laid hit: t, instance, slot, u, v.
type Near = (f32, u32, u32, f32, f32);

thread_local! {
    /// A worker's buffers for its tiles' looks (`Tracer::tile`): their directions, their nearest hits among the
    /// triangles laid whole and among those laid in their instance's frame, and whether that one was met at the same
    /// distance by another of them.
    static TILE_BUFFERS: std::cell::RefCell<(Vec<Vec3f>, Vec<Near>, Vec<Near>, Vec<bool>)> = const { std::cell::RefCell::new((Vec::new(), Vec::new(), Vec::new(), Vec::new())) };
}

/// A look whose hit on an instance laid in its own frame lies this near an edge of its triangle (barycentric) is cast
/// down the instance as before (`Tracer::tile`): at an edge two triangles may meet it at one distance, and a cast's
/// boxes may pass by a grazing edge's hit; which of them the cast takes is its walk's, so the cast decides.
const FRAMED_EDGE: f32 = 1.0e-3;

/// One instance's rectangle of the map: columns `x0..x0 + w` (wrapping round the map's seam) and rows `y0..y0 + h`, the
/// side of the coverage grid its texels take (a texel takes the finest grid of the rectangles it lies in), the
/// instance, and whether it is drawn by its leaf grid (`MeshScene::stand_in`).
#[derive(Clone, Copy, Debug)]
struct Part {
    x0: usize,
    w: usize,
    y0: usize,
    h: usize,
    grid: usize,
    instance: u32,
    stand_in: bool,
}

impl Part {
    /// Whether the map's texel (x, y) of a map `width` wide lies in it.
    fn holds(&self, x: usize, y: usize, width: usize) -> bool {
        y >= self.y0 && y < self.y0 + self.h && (x + width - self.x0) % width < self.w
    }
}

/// The tiles the instances' rectangles reach: each tile's slot among the traced ones (u32::MAX where none reaches),
/// and per traced tile its column and row (in tiles) and the rectangles that reach into it.
struct Tiles {
    across: usize,
    slot: Vec<u32>,
    traced: Vec<(usize, usize, Vec<Part>)>,
}

impl Tiles {
    /// The tiles of a map `w` x `h` the rectangles `parts` reach.
    fn new(parts: &[Part], w: usize, h: usize) -> Tiles {
        let (across, down) = (w.div_ceil(TILE), h.div_ceil(TILE));
        let mut slot = vec![u32::MAX; across * down];
        let mut traced: Vec<(usize, usize, Vec<Part>)> = Vec::new();
        for p in parts {
            if p.w == 0 || p.h == 0 {
                continue;
            }
            let first = p.x0 / TILE;
            let cols = ((p.x0 % TILE) + p.w).div_ceil(TILE).min(across);
            for ty in p.y0 / TILE..=((p.y0 + p.h - 1) / TILE).min(down - 1) {
                for j in 0..cols {
                    let tx = (first + j) % across;
                    let at = ty * across + tx;
                    if slot[at] == u32::MAX {
                        slot[at] = traced.len() as u32;
                        traced.push((tx, ty, Vec::new()));
                    }
                    traced[slot[at] as usize].2.push(*p);
                }
            }
        }
        Tiles { across, slot, traced }
    }

    /// The traced texel at the map's (x, y) (the column wrapping round the seam): its tile's slot and its place in it;
    /// None outside the map's rows or in a tile nothing reaches.
    fn at(&self, x: i64, y: i64, w: usize, h: usize) -> Option<usize> {
        if y < 0 || y >= h as i64 {
            return None;
        }
        let x = x.rem_euclid(w as i64) as usize;
        let y = y as usize;
        let s = self.slot[(y / TILE) * self.across + x / TILE];
        if s == u32::MAX {
            return None;
        }
        Some(s as usize * TILE * TILE + (y % TILE) * TILE + x % TILE)
    }
}

/// How far round a triangle's corners its looks are tested (texels, `LAY_MARGIN`): its span in the map and the rows
/// it lies between, in a map `w` x `h`.
fn lay_margin(span: f32, y0: f32, y1: f32, w: usize, h: usize) -> f32 {
    LAY_MARGIN + span * span * (std::f32::consts::TAU / w as f32) * (1.0 + lay_steepness(y0, y1, h)) * 0.25
}

/// The steepest tangent of the elevation between the rows `y0` and `y1` of a map `h` high.
fn lay_steepness(y0: f32, y1: f32, h: usize) -> f32 {
    let steep = |y: f32| ((0.5 - y / h as f32) * std::f32::consts::PI).tan().abs();
    steep(y0).max(steep(y1))
}

/// How near the triangle with corners `c` comes to the eye (the origin): its nearest point's distance (Ericson,
/// Real-Time Collision Detection 5.1.5, the closest point on a triangle).
fn nearest_to_eye(c: [Vec3f; 3]) -> f32 {
    let (a, b, cc) = (c[0], c[1], c[2]);
    let p = Vec3f::default();
    let (ab, ac, ap) = (b - a, cc - a, p - a);
    let (d1, d2) = (ab.dot(ap), ac.dot(ap));
    if d1 <= 0.0 && d2 <= 0.0 {
        return a.length();
    }
    let bp = p - b;
    let (d3, d4) = (ab.dot(bp), ac.dot(bp));
    if d3 >= 0.0 && d4 <= d3 {
        return b.length();
    }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        return (a + ab * (d1 / (d1 - d3))).length();
    }
    let cp = p - cc;
    let (d5, d6) = (ab.dot(cp), ac.dot(cp));
    if d6 >= 0.0 && d5 <= d6 {
        return cc.length();
    }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        return (a + ac * (d2 / (d2 - d6))).length();
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && (d4 - d3) >= 0.0 && (d5 - d6) >= 0.0 {
        return (b + (cc - b) * ((d4 - d3) / ((d4 - d3) + (d5 - d6)))).length();
    }
    let denom = va + vb + vc;
    if !(denom.abs() > 0.0) {
        return a.length().min(b.length()).min(cc.length());
    }
    let (v, w) = (vb / denom, vc / denom);
    (a + ab * v + ac * w).length()
}

/// The triangles of the instances the camera sees whole (their rectangle less than half round the view and clear of the
/// map's top and bottom rows) laid on the traced tiles their corners reach in the map (`by_tile`: instance and slot),
/// so a texel's looks are tested against the few triangles laid on its tile instead of cast down each instance's
/// hierarchy; the rest (`laid` false: round the viewer, over a pole, or with a triangle too wide or too steep to lay)
/// are cast as before. A crown drawn by its leaf grid lays its solid triangles alone. Made for a map's size and turn
/// (`width`, `height`, `turn`) and kept with the scene (`MeshScene::kept_laid`): it holds nothing of the light.
pub(crate) struct Laid {
    by_tile: Vec<Vec<(u32, u32)>>,
    laid: Vec<bool>,
    /// The instances not laid whole that are laid in their own frame (round the viewer, over a pole, or with some
    /// triangles too wide or too steep to lay; not a crown drawn by its leaf grid): per traced tile their layable
    /// triangles (instance, slot), each tested as a cast of the instance tests it (the look turned into its frame, the
    /// prototype's own corner and edges: the same bits), and per such instance (`framed`, an index into `rest`, u32::MAX
    /// for none) the triangles it cannot lay in a small hierarchy of their own, cast as before.
    own_by_tile: Vec<Vec<(u32, u32)>>,
    framed: Vec<u32>,
    rest: Vec<(u32, super::mesh_scene::SlotSubset)>,
    pub(crate) width: usize,
    pub(crate) height: usize,
    pub(crate) turn: f32,
}

/// How an instance is laid (`Laid::new`): whole, its triangles tested in the map's frame; or in its own frame, the
/// triangles it cannot lay kept apart.
enum LaidAs {
    Whole(Vec<(u32, u32)>),
    Framed(Vec<(u32, u32)>, super::mesh_scene::SlotSubset),
}

impl Laid {
    fn new(scene: &MeshScene, rects: &[Part], tiles: &Tiles, w: usize, h: usize, turn: f32, run: &dyn Fn(usize, &(dyn Fn(usize) + Sync)), cancelled: &(dyn Fn() -> bool + Sync)) -> Option<Laid> {
        let count = scene.instances().len();
        let mut part_of: Vec<Option<Part>> = vec![None; count];
        for p in rects {
            part_of[p.instance as usize] = Some(*p);
        }
        let (wf, across) = (w as f32, tiles.across as i64);
        let texel_of = |p: Vec3f| {
            let [u, v] = ibl::dir_to_equirect_uv(arr3(rotate(p, turn).normalize()));
            (u * wf, v * h as f32)
        };
        // an instance's triangles' tiles; `framed`: the triangles it cannot lay are handed back (their slots) instead of
        // leaving the whole instance unlaid, and each triangle's columns are taken from its own first corner's (a
        // rectangle round the viewer has no first column to take them from)
        let lay = |i: usize, p: Part, framed: bool| -> Option<(Vec<(u32, u32)>, Vec<u32>)> {
            let (mut out, mut rest) = (Vec::new(), Vec::new());
            for slot in 0..scene.slots(i) {
                let (c, sheet) = scene.world_triangle(i, slot);
                if p.stand_in && sheet {
                    continue;
                }
                let base = if framed { texel_of(c[0]).0.floor() } else { p.x0 as f32 };
                let (mut lo, mut hi) = ([f32::INFINITY; 2], [f32::NEG_INFINITY; 2]);
                for q in c {
                    let (x, y) = texel_of(q);
                    // (its column from the rectangle's first, round the seam)
                    let x = (x - base + 0.5 * wf).rem_euclid(wf) - 0.5 * wf;
                    lo = [lo[0].min(x), lo[1].min(y)];
                    hi = [hi[0].max(x), hi[1].max(y)];
                }
                let span = (hi[0] - lo[0]).max(hi[1] - lo[1]);
                if !(span < wf / 16.0 && lay_steepness(lo[1], hi[1], h) <= LAY_STEEPEST) {
                    if framed {
                        rest.push(slot as u32);
                        continue;
                    }
                    return None;
                }
                let m = lay_margin(span, lo[1], hi[1], w, h);
                let (ya, yb) = ((lo[1] - m).floor().max(0.0) as usize, ((hi[1] + m).floor() as usize).min(h - 1));
                let (xa, xb) = (base as i64 + (lo[0] - m).floor() as i64, base as i64 + (hi[0] + m).floor() as i64);
                for ty in ya / TILE..=yb / TILE {
                    for tc in xa.div_euclid(TILE as i64)..=xb.div_euclid(TILE as i64) {
                        let at = tiles.slot[ty * tiles.across + tc.rem_euclid(across) as usize];
                        if at != u32::MAX {
                            out.push((at, slot as u32));
                        }
                    }
                }
            }
            Some((out, rest))
        };
        // an instance a worker: laid whole (tested in the map's frame), else laid in its own frame with the rest kept in
        // a hierarchy of their own (not a crown drawn by its leaf grid: that is cast as before)
        let one = |i: usize| -> Option<LaidAs> {
            let p = part_of[i]?;
            if !(p.w * 2 >= w || p.y0 == 0 || p.y0 + p.h >= h) {
                if let Some((out, _)) = lay(i, p, false) {
                    return Some(LaidAs::Whole(out));
                }
            }
            if p.stand_in {
                return None;
            }
            let (out, rest) = lay(i, p, true)?;
            Some(LaidAs::Framed(out, super::mesh_scene::SlotSubset::new(scene, i, rest)))
        };
        let made: Vec<OnceLock<Option<LaidAs>>> = (0..count).map(|_| OnceLock::new()).collect();
        run(count, &|i| {
            if !cancelled() {
                let _ = made[i].set(one(i));
            }
        });
        if cancelled() {
            return None;
        }
        let mut by_tile: Vec<Vec<(u32, u32)>> = vec![Vec::new(); tiles.traced.len()];
        let mut own_by_tile: Vec<Vec<(u32, u32)>> = vec![Vec::new(); tiles.traced.len()];
        let mut laid = vec![false; count];
        let mut framed = vec![u32::MAX; count];
        let mut rest = Vec::new();
        for (i, done) in made.into_iter().enumerate() {
            let Some(how) = done.into_inner().unwrap_or_else(|| one(i)) else { continue };
            let (list, into) = match how {
                LaidAs::Whole(list) => {
                    laid[i] = true;
                    (list, &mut by_tile)
                }
                LaidAs::Framed(list, kept) => {
                    framed[i] = rest.len() as u32;
                    rest.push((i as u32, kept));
                    (list, &mut own_by_tile)
                }
            };
            for (at, slot) in list {
                into[at as usize].push((i as u32, slot));
            }
        }
        Some(Laid { by_tile, laid, own_by_tile, framed, rest, width: w, height: h, turn })
    }

    /// Whether instance `i` is laid in its own frame (`own_by_tile`), and the triangles it could not lay then.
    fn rest_of(&self, i: u32) -> Option<&super::mesh_scene::SlotSubset> {
        self.rest.get(*self.framed.get(i as usize)? as usize).map(|r| &r.1)
    }
}

/// One traced texel: the key's light (with the specular), the bounce light without the albedo, the albedo, the normal,
/// the depth, the variance of the bounce light's mean, the share of the texel covered, and the air in front of it (the
/// share of its light kept and the light added: `MeshLight::air` at its depth).
#[derive(Clone, Copy, Default)]
struct Texel {
    direct: [f32; 3],
    indirect: [f32; 3],
    albedo: [f32; 3],
    normal: [f32; 3],
    depth: f32,
    var: f32,
    cover: f32,
    keep: [f32; 3],
    add: [f32; 3],
}

/// The map averaged into SKY_W x SKY_H cells (the map's frame turned in), the texels on the key's disc left out.
struct SkyTable {
    cells: Vec<Vec3f>,
}

impl SkyTable {
    /// The table of `map` (turned `turn` degrees), leaving out the texels within `reach` radians of the key's middle
    /// (the key's disc as the map draws it, its glow in: the key's estimate carries that light); its rows summed over
    /// `run`'s workers, a row of cells each. A cell the key's disc covers whole takes its row neighbours' light.
    fn new(map: &EnvMap, key: Option<Vec3f>, reach: f32, turn: f32, run: &dyn Fn(usize, &(dyn Fn(usize) + Sync))) -> SkyTable {
        let (w, h) = (map.width, map.height);
        let key = key.map(|k| rotate(k, turn));
        let reach = reach + 2.0 * std::f32::consts::TAU / w as f32;
        let off = reach.cos();
        // (only the rows within its reach of the key's elevation are looked at texel by texel)
        let key_el = key.map_or(0.0, |k| k.y.clamp(-1.0, 1.0).asin());
        let band = |cy: usize| -> Vec<Vec3f> {
            let mut sum = vec![Vec3f::default(); SKY_W];
            let mut count = vec![0u32; SKY_W];
            for y in (cy * h).div_ceil(SKY_H)..((cy + 1) * h).div_ceil(SKY_H).min(h) {
                let el = (0.5 - (y as f32 + 0.5) / h as f32) * std::f32::consts::PI;
                let near_key = key.is_some() && (el - key_el).abs() <= reach + std::f32::consts::PI / h as f32;
                for x in 0..w {
                    let t = map.data[y * w + x];
                    if let Some(k) = key.filter(|_| near_key) {
                        let d = vec(ibl::equirect_uv_to_dir([(x as f32 + 0.5) / w as f32, (y as f32 + 0.5) / h as f32]));
                        if d.dot(k) > off {
                            continue;
                        }
                    }
                    let c = x * SKY_W / w;
                    sum[c] += vec3f(t[0], t[1], t[2]);
                    count[c] += 1;
                }
            }
            // (cells left empty by the disc take the nearest filled cells of their row on either side)
            let filled: Vec<usize> = (0..SKY_W).filter(|&c| count[c] > 0).collect();
            (0..SKY_W)
                .map(|c| {
                    if count[c] > 0 {
                        return sum[c] * (1.0 / count[c] as f32);
                    }
                    let mean = |c: usize| sum[c] * (1.0 / count[c] as f32);
                    let dist = |a: usize| (a + SKY_W - c) % SKY_W;
                    let after = filled.iter().copied().min_by_key(|&a| dist(a));
                    let before = filled.iter().copied().min_by_key(|&a| (c + SKY_W - a) % SKY_W);
                    match (before, after) {
                        (Some(b), Some(a)) => (mean(b) + mean(a)) * 0.5,
                        _ => Vec3f::default(),
                    }
                })
                .collect()
        };
        let rows: Vec<OnceLock<Vec<Vec3f>>> = (0..SKY_H).map(|_| OnceLock::new()).collect();
        run(SKY_H, &|cy| {
            let _ = rows[cy].set(band(cy));
        });
        let mut cells = Vec::with_capacity(SKY_W * SKY_H);
        for (cy, row) in rows.iter().enumerate() {
            match row.get() {
                Some(done) => cells.extend_from_slice(done),
                None => cells.extend(band(cy)),
            }
        }
        SkyTable { cells }
    }

    /// The table along `d` (the map's direction), bilinear.
    fn at(&self, d: Vec3f) -> Vec3f {
        let [u, v] = ibl::dir_to_equirect_uv(arr3(d));
        let (fx, fy) = (u * SKY_W as f32 - 0.5, (v * SKY_H as f32 - 0.5).clamp(0.0, SKY_H as f32 - 1.0));
        let (x0, y0) = (fx.floor(), fy.floor());
        let (ax, ay) = (fx - x0, fy - y0);
        let xi = |x: f32| (x as i64).rem_euclid(SKY_W as i64) as usize;
        let (xa, xb) = (xi(x0), xi(x0 + 1.0));
        let (ya, yb) = (y0 as usize, (y0 as usize + 1).min(SKY_H - 1));
        let c = |x: usize, y: usize| self.cells[y * SKY_W + x];
        (c(xa, ya) * (1.0 - ax) + c(xb, ya) * ax) * (1.0 - ay) + (c(xa, yb) * (1.0 - ax) + c(xb, yb) * ax) * ay
    }

    /// The irradiance on a face of normal `n` (the map's direction) from all round it, as L1 moments of the table (its
    /// integral over 4 and its first moment over 2, as the floor's sky light is worked out: `FloorLighting::tilt`).
    fn moments(&self) -> (Vec3f, [Vec3f; 3]) {
        let (mut m0, mut m) = (Vec3f::default(), [Vec3f::default(); 3]);
        for y in 0..SKY_H {
            let theta = (y as f32 + 0.5) / SKY_H as f32 * std::f32::consts::PI;
            let solid = theta.sin() * (std::f32::consts::PI / SKY_H as f32) * (std::f32::consts::TAU / SKY_W as f32);
            for x in 0..SKY_W {
                let d = vec(ibl::equirect_uv_to_dir([(x as f32 + 0.5) / SKY_W as f32, (y as f32 + 0.5) / SKY_H as f32]));
                let l = self.cells[y * SKY_W + x] * solid;
                m0 += l;
                m[0] += l * d.x;
                m[1] += l * d.y;
                m[2] += l * d.z;
            }
        }
        (m0, m)
    }
}

fn vec(d: [f32; 3]) -> Vec3f {
    vec3f(d[0], d[1], d[2])
}

fn arr3(v: Vec3f) -> [f32; 3] {
    [v.x, v.y, v.z]
}

/// `v` turned `deg` degrees about the vertical (the map's turn: `rotate_y`'s sign).
fn rotate(v: Vec3f, deg: f32) -> Vec3f {
    super::rotate_y(v, deg)
}

fn lum(c: Vec3f) -> f32 {
    0.2126 * c.x + 0.7152 * c.y + 0.0722 * c.z
}

fn frac(x: f32) -> f32 {
    x - x.floor()
}

/// The square [0,1)^2 to the unit disc, keeping strata apart (Shirley's concentric map).
fn concentric(u: f32, v: f32) -> (f32, f32) {
    let (a, b) = (2.0 * u - 1.0, 2.0 * v - 1.0);
    if a == 0.0 && b == 0.0 {
        return (0.0, 0.0);
    }
    let q = std::f32::consts::FRAC_PI_4;
    let (r, phi) = if a.abs() > b.abs() { (a, q * (b / a)) } else { (b, 2.0 * q - q * (a / b)) };
    (r * phi.cos(), r * phi.sin())
}

/// How much of the light round it a glossy face mirrors toward a view `nv` (the cosine between its normal and the view)
/// off its normal, for a face of `specular` at normal incidence and GGX `rough`ness (the lobe's alpha, as the key's
/// lobe takes it): the lobe's Fresnel and its shadowing and masking integrated over the hemisphere, by Karis' fit
/// ("Physically Based Shading on Mobile", 2014). At grazing it stays far under the bare Fresnel's 1, as a rough face's
/// microfacets hide one another: a leaf seen edge on does not mirror the sky.
fn mirrored(specular: f32, rough: f32, nv: f32) -> f32 {
    // (the fit takes the perceptual roughness, whose square is the lobe's alpha)
    let r = rough.max(0.0).sqrt();
    let (x, y, z, w) = (1.0 - r, 0.0425 - 0.0275 * r, 1.04 - 0.572 * r, -0.04 + 0.022 * r);
    let a = (x * x).min((-9.28 * nv.max(0.0)).exp2()) * x + y;
    (specular * (-1.04 * a + z) + (1.04 * a + w)).clamp(0.0, 1.0)
}

/// Two unit directions square to unit `n` and to each other.
fn basis(n: Vec3f) -> (Vec3f, Vec3f) {
    let a = if n.x.abs() > 0.9 { vec3f(0.0, 1.0, 0.0) } else { vec3f(1.0, 0.0, 0.0) };
    let t = Vec3f::cross(a, n).normalize();
    (t, Vec3f::cross(n, t))
}

/// A texel's own pair of numbers in [0, 1) for a stream `k` (its strata's offsets).
fn texel_offsets(x: usize, y: usize, k: u32) -> (f32, f32) {
    let h = super::noise::hash_u32((x as u32).wrapping_mul(0x9e37_79b9) ^ (y as u32).wrapping_mul(0x85eb_ca6b) ^ k.wrapping_mul(0xc2b2_ae35));
    ((h & 0xffff) as f32 / 65536.0, (h >> 16) as f32 / 65536.0)
}

/// The cells of an n x n grid (n a power of two) in an order whose every run of equal stride lands spread over the
/// grid (Morton's order): the shaded looks are picked from the covered ones at an even stride.
fn morton(n: usize) -> Vec<(usize, usize)> {
    let mut cells: Vec<(usize, usize, u32)> = Vec::with_capacity(n * n);
    for j in 0..n {
        for i in 0..n {
            let mut code = 0u32;
            for b in 0..8 {
                code |= (((i >> b) & 1) as u32) << (2 * b) | (((j >> b) & 1) as u32) << (2 * b + 1);
            }
            cells.push((i, j, code));
        }
    }
    cells.sort_by_key(|c| c.2);
    cells.into_iter().map(|(i, j, _)| (i, j)).collect()
}

/// The rectangles the scene's instances cover in a map `w` x `h` of turn `turn` degrees: each instance's world box as
/// the camera sees it (its elevations from its top and bottom faces' nearest and farthest reach, its azimuths from its
/// corners), two texels more all round. A camera inside a box takes every texel; one under or over it every column of
/// its rows. An instance whose leaves are far under a texel is drawn by its leaf grid (`MeshScene::stand_in`), its
/// looks 4 x 4 (the grid is smooth); the others' looks are as fine as their thinnest part asks, up to `most` a side.
fn parts(scene: &MeshScene, w: usize, h: usize, turn: f32, most: usize) -> Vec<Part> {
    let texel = std::f32::consts::TAU / w as f32;
    let half = std::f32::consts::FRAC_PI_2;
    let mut rects: Vec<Part> = Vec::with_capacity(scene.instances().len());
    for (i, _) in scene.instances().iter().enumerate() {
        let (lo, hi) = scene.instance_box(i);
        // the box's nearest point to the camera, and its ground plan's nearest and farthest reach
        let nearest = vec3f(0.0f32.clamp(lo.x, hi.x), 0.0f32.clamp(lo.y, hi.y), 0.0f32.clamp(lo.z, hi.z));
        let plan_near = (nearest.x * nearest.x + nearest.z * nearest.z).sqrt();
        let plan_far = [lo.x * lo.x, hi.x * hi.x].iter().fold(0.0f32, |m, &x| m.max(x)) + [lo.z * lo.z, hi.z * hi.z].iter().fold(0.0f32, |m, &z| m.max(z));
        let plan_far = plan_far.sqrt();
        // how fine its looks must be: two a side across its thinnest part, at least 4 x 4, at most `most` a side (a part
        // finer than that keeps its share of the texel on average, its texels less even)
        let stand_in = scene.stand_in(i, texel);
        let finest = scene.finest(i);
        let near = nearest.length().max(0.01);
        // (leaves keep their share of a texel within a few hundredths from half the side a lattice takes: many, at
        // random, they make a fine texture of their own, never a bar missed along a row)
        let most = if scene.has_sheets(i) { most / 2 } else { most }.next_power_of_two().max(4);
        let grid = if !stand_in && finest > 0.0 { ((texel * near / finest).ceil() as usize * 2).next_power_of_two().clamp(4, most) } else { 4 };
        let part = |x0: usize, ww: usize, y0: usize, hh: usize| Part { x0, w: ww, y0, h: hh, grid, instance: i as u32, stand_in };
        if nearest.length() < 0.01 {
            rects.push(part(0, w, 0, h));
            continue;
        }
        let elevation = |y: f32| if y >= 0.0 { y.atan2(plan_near) } else { y.atan2(plan_far) };
        let lowest = |y: f32| if y <= 0.0 { y.atan2(plan_near) } else { y.atan2(plan_far) };
        let (top, bottom) = (elevation(hi.y) + 2.0 * texel, lowest(lo.y) - 2.0 * texel);
        let y0 = (((half - top.min(half)) / std::f32::consts::PI) * h as f32).floor().max(0.0) as usize;
        let y1 = ((((half - bottom.max(-half)) / std::f32::consts::PI) * h as f32).ceil() as usize).min(h);
        if plan_near < 0.01 || top >= half - 1.0e-3 || bottom <= -half + 1.0e-3 {
            rects.push(part(0, w, y0, y1 - y0));
            continue;
        }
        // (the camera stands outside the ground plan, so its corners' azimuths hold all of it, within half a turn of
        // its middle's)
        let az = |x: f32, z: f32| {
            let d = rotate(vec3f(x, 0.0, z), turn);
            ibl::dir_to_equirect_uv([d.x, 0.0, d.z])[0] * std::f32::consts::TAU
        };
        let middle = az(0.5 * (lo.x + hi.x), 0.5 * (lo.z + hi.z));
        let (mut left, mut right) = (0.0f32, 0.0f32);
        for (x, z) in [(lo.x, lo.z), (hi.x, lo.z), (lo.x, hi.z), (hi.x, hi.z)] {
            let off = (az(x, z) - middle + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU) - std::f32::consts::PI;
            left = left.min(off);
            right = right.max(off);
        }
        let x0 = ((middle + left) / texel - 2.0).floor() as i64;
        let x1 = ((middle + right) / texel + 2.0).ceil() as i64;
        let ww = ((x1 - x0) as usize).min(w);
        rects.push(part(x0.rem_euclid(w as i64) as usize, ww, y0, y1 - y0));
    }
    rects.retain(|r| r.w > 0 && r.h > 0);
    rects
}

/// What a pass draws over a map: per texel it touches (its index in the map, ascending) the light it lays there and the
/// share of the map's own texel it keeps, so the texel becomes `texel * keep + light`. Laid over the bake it was drawn
/// from, and over that bake split for the viewer (`MeshLayer::lay_shown`).
#[derive(Clone, Debug, Default)]
pub struct MeshLayer {
    width: usize,
    texels: Vec<(u32, [f32; 3], f32)>,
}

impl MeshLayer {
    /// The width of the map it was drawn over.
    pub fn width(&self) -> usize {
        self.width
    }

    pub fn is_empty(&self) -> bool {
        self.texels.is_empty()
    }

    /// Hands each texel the layer covers to `over` (its index in the map, its light, the share of the map under it it
    /// keeps) to change: what stands in front of the meshes and was drawn into the map under them (a candle light on
    /// a mesh table) drawn over them again.
    pub fn redraw(&mut self, over: &dyn Fn(u32, &mut [f32; 3], &mut f32)) {
        for (i, light, keep) in &mut self.texels {
            over(*i, light, keep);
        }
    }

    /// Laid over `texels`, a map as wide as the one it was drawn over: their colour, their alpha as it was.
    pub fn lay(&self, texels: &mut [[f32; 4]]) {
        for &(i, light, keep) in &self.texels {
            if let Some(t) = texels.get_mut(i as usize) {
                for k in 0..3 {
                    t[k] = t[k] * keep + light[k];
                }
            }
        }
    }

    /// [`Self::lay`] over a map split for the viewer (its alpha the share of the sun's and the moon's discs it shows:
    /// `Env::split_sky_discs`): what the meshes and the lines cover hides the discs by as much.
    pub fn lay_shown(&self, texels: &mut [[f32; 4]]) {
        for &(i, light, keep) in &self.texels {
            if let Some(t) = texels.get_mut(i as usize) {
                for k in 0..3 {
                    t[k] = t[k] * keep + light[k];
                }
                t[3] *= keep;
            }
        }
    }
}

/// The GGX alpha under which a glossy face mirrors the scene's faces it meets sharply (`MeshLight::mirror_faces`: glass,
/// lacquer), and the albedo a rougher one sees them at, blurred.
const SHARP_MIRROR: f32 = 0.05;
const MIRRORED_ALBEDO: f32 = 0.5;

/// Draws `scene` over `map` (a bake of the map, its turn `light.rotation_deg`) at `quality`, its rows spread by `run`;
/// `cancelled` is asked once a row. The map is only read (its ground's light and its sky): what the scene lays over it
/// is the layer returned, None when the pass was cancelled.
pub fn draw(scene: &MeshScene, light: &MeshLight, map: &EnvMap, quality: MeshQuality, run: &dyn Fn(usize, &(dyn Fn(usize) + Sync)), cancelled: &(dyn Fn() -> bool + Sync)) -> (MeshPassStats, Option<MeshLayer>) {
    let (stats, layer, _) = draw_kept(scene, light, map, quality, Kept::None, run, cancelled);
    (stats, layer)
}

/// [`draw`] at a quality that takes one in `every` of its shaded looks, keeping what it looked at and shaded
/// (`MeshLooks`), so [`draw_rest`] over the same map gives that quality's full set without looking again.
pub fn draw_keeping(scene: &MeshScene, light: &MeshLight, map: &EnvMap, quality: MeshQuality, run: &dyn Fn(usize, &(dyn Fn(usize) + Sync)), cancelled: &(dyn Fn() -> bool + Sync)) -> (MeshPassStats, Option<(MeshLayer, MeshLooks)>) {
    let (stats, layer, looks) = draw_kept(scene, light, map, quality, Kept::Keep, run, cancelled);
    (stats, layer.zip(looks))
}

/// [`draw`] with every shaded look of the quality `looks` was made at (one in one taken), over the same `map` (the
/// same bake, size and turn) that [`draw_keeping`] made `looks` over: its looks shaded taken as they were, the rest
/// shaded now, so the layer is the one that quality's full set draws at once, without the coverage and the laying again.
/// Looks made for another map's size or turn are drawn afresh.
pub fn draw_rest(scene: &MeshScene, light: &MeshLight, map: &EnvMap, looks: &MeshLooks, run: &dyn Fn(usize, &(dyn Fn(usize) + Sync)), cancelled: &(dyn Fn() -> bool + Sync)) -> (MeshPassStats, Option<MeshLayer>) {
    let quality = MeshQuality { every: 1, ..looks.quality };
    let (stats, layer, _) = draw_kept(scene, light, map, quality, Kept::From(looks), run, cancelled);
    (stats, layer)
}

/// What a pass keeps of its looks or starts from (`draw_keeping`, `draw_rest`).
#[derive(Clone, Copy)]
enum Kept<'a> {
    None,
    Keep,
    From(&'a MeshLooks),
}

/// [`draw`], [`draw_keeping`] and [`draw_rest`].
fn draw_kept(scene: &MeshScene, light: &MeshLight, map: &EnvMap, quality: MeshQuality, kept: Kept, run: &dyn Fn(usize, &(dyn Fn(usize) + Sync)), cancelled: &(dyn Fn() -> bool + Sync)) -> (MeshPassStats, Option<MeshLayer>, Option<MeshLooks>) {
    let (w, h) = (map.width, map.height);
    let mut stats = MeshPassStats::default();
    let mut layer = MeshLayer { width: w, texels: Vec::new() };
    let keep = matches!(kept, Kept::Keep);
    let cover_of = |tiles: Vec<CoverTile>| MeshCover { width: w, height: h, turn: light.rotation_deg.to_bits(), quality: MeshQuality { every: 1, filter: false, ..quality }, key: light.looks_key.unwrap_or(0), tiles };
    let empty = || MeshLooks { quality, width: w, height: h, turn: light.rotation_deg, cover: std::sync::Arc::new(cover_of(Vec::new())), shaded: Vec::new() };
    if scene.is_empty() || w < 2 || h < 1 {
        return (stats, Some(layer), keep.then(empty));
    }
    if cancelled() {
        return (stats, None, None);
    }
    let timer = super::trace_count::timer("mesh: parts and tiles");
    let rects = parts(scene, w, h, light.rotation_deg, quality.grid);
    let tiles = Tiles::new(&rects, w, h);
    drop(timer);
    if super::trace_count::ON {
        let per: Vec<usize> = tiles.traced.iter().map(|t| t.2.len()).collect();
        let sum: usize = per.iter().sum();
        let most = per.iter().copied().max().unwrap_or(0);
        eprintln!("trace: {} rectangles, {} traced tiles, {} rectangles over tiles (mean {:.1}, most {})", rects.len(), tiles.traced.len(), sum, sum as f64 / per.len().max(1) as f64, most);
    }
    let timer = super::trace_count::timer("mesh: sky table");
    let sky = SkyTable::new(map, light.key.map(|k| k.0), light.key_reach, light.rotation_deg, run);
    drop(timer);
    let (m0, m) = sky.moments();
    let tracer = Tracer { scene, light, map, sky: &sky, m0, m, quality, texel: std::f32::consts::TAU / w as f32 };
    // (looks kept over this map's size and turn, at this quality's looks, for these tiles)
    let from = match kept {
        Kept::From(looks) if looks.width == w && looks.height == h && looks.turn == light.rotation_deg && MeshQuality { every: 1, ..looks.quality } == quality && looks.cover.tiles.len() == tiles.traced.len() && looks.shaded.len() == tiles.traced.len() => Some(looks),
        _ => None,
    };
    let mut kept_tiles: Vec<KeptTile> = Vec::new();
    // (the coverage the scene kept from the last keeping pass, when it was cast for this map's size and turn, this
    // quality's looks and rays and a light of this key: shaded again from it, not cast again)
    let relit = match (kept, light.looks_key) {
        (Kept::From(_), _) | (_, None) => None,
        (_, Some(key)) => scene.kept_cover().filter(|cover| cover.holds_for(w, h, light.rotation_deg, quality, key, tiles.traced.len())),
    };
    let mut relit_shaded: Vec<Vec<(u32, Shaded)>> = Vec::new();
    let mut tex = if let Some(from) = from {
        let traced: Vec<OnceLock<(Vec<Texel>, [u64; 3])>> = tiles.traced.iter().map(|_| OnceLock::new()).collect();
        run(tiles.traced.len(), &|i| {
            if cancelled() {
                return;
            }
            let _ = traced[i].set(tracer.rest(&tiles.traced[i], &from.cover.tiles[i], &from.shaded[i]));
        });
        if cancelled() {
            return (stats, None, None);
        }
        let mut tex: Vec<Texel> = Vec::with_capacity(tiles.traced.len() * TILE * TILE);
        for (i, one) in traced.iter().enumerate() {
            // (a tile a worker skipped though nothing was cancelled: traced here)
            let late;
            let (texels, rays) = match one.get() {
                Some(done) => (&done.0, done.1),
                None => {
                    late = tracer.rest(&tiles.traced[i], &from.cover.tiles[i], &from.shaded[i]);
                    (&late.0, late.1)
                }
            };
            tex.extend_from_slice(texels);
            // (the looks the keeping pass cast for this tile's coverage, counted as a fresh pass counts them)
            stats.looks += from.cover.tiles[i].cast;
            stats.key_rays += rays[1];
            stats.sky_rays += rays[2];
        }
        tex
    } else if let Some(cover) = &relit {
        let traced: Vec<OnceLock<(Vec<Texel>, [u64; 3], Vec<(u32, Shaded)>)>> = tiles.traced.iter().map(|_| OnceLock::new()).collect();
        run(tiles.traced.len(), &|i| {
            if cancelled() {
                return;
            }
            let _ = traced[i].set(tracer.relit(&tiles.traced[i], &cover.tiles[i], keep));
        });
        if cancelled() {
            return (stats, None, None);
        }
        let mut tex: Vec<Texel> = Vec::with_capacity(tiles.traced.len() * TILE * TILE);
        for (i, one) in traced.into_iter().enumerate() {
            // (a tile a worker skipped though nothing was cancelled: shaded here)
            let (texels, rays, shaded) = match one.into_inner() {
                Some(done) => done,
                None => tracer.relit(&tiles.traced[i], &cover.tiles[i], keep),
            };
            tex.extend_from_slice(&texels);
            // (the looks the coverage was cast with, counted as a fresh pass counts them)
            stats.looks += cover.tiles[i].cast;
            stats.key_rays += rays[1];
            stats.sky_rays += rays[2];
            if keep {
                relit_shaded.push(shaded);
            }
        }
        tex
    } else {
        // (laid once for a map's size and turn: the passes over a scene's bakes of one size lay the same triangles)
        let laid = match scene.kept_laid(w, h, light.rotation_deg) {
            Some(laid) => laid,
            None => {
                let _timer = super::trace_count::timer("mesh: laid");
                let Some(laid) = Laid::new(scene, &rects, &tiles, w, h, light.rotation_deg, run, cancelled) else { return (stats, None, None) };
                if super::trace_count::ON {
                    let n = laid.laid.iter().filter(|&&l| l).count();
                    let listed: usize = laid.by_tile.iter().map(|l| l.len()).sum();
                    let own: usize = laid.own_by_tile.iter().map(|l| l.len()).sum();
                    let rest: usize = laid.rest.iter().map(|r| r.1.len()).sum();
                    let bytes = 8 * (laid.by_tile.iter().map(|l| l.capacity()).sum::<usize>() + laid.own_by_tile.iter().map(|l| l.capacity()).sum::<usize>());
                    eprintln!(
                        "trace: laid {} of {} instances, {} (instance, triangle) entries on tiles; {} laid in their own frame {:?}, {} entries, {} of their triangles cast; {} MB of entries",
                        n,
                        laid.laid.len(),
                        listed,
                        laid.rest.len(),
                        laid.rest.iter().map(|r| r.0).collect::<Vec<_>>(),
                        own,
                        rest,
                        bytes >> 20
                    );
                }
                let laid = std::sync::Arc::new(laid);
                scene.keep_laid(laid.clone());
                laid
            }
        };
        // (the coverage grids' orders, by their side: 1, 2, 4, 8, ... up to the finest a rectangle asks for)
        let finest = rects.iter().map(|p| p.grid).max().unwrap_or(4);
        let orders: Vec<Vec<(usize, usize)>> = (0..=finest.trailing_zeros()).map(|k| morton(1 << k)).collect();
        let traced: Vec<OnceLock<(Vec<Texel>, [u64; 3], KeptTile)>> = tiles.traced.iter().map(|_| OnceLock::new()).collect();
        let timer = super::trace_count::timer("mesh: tiles traced");
        run(tiles.traced.len(), &|i| {
            if cancelled() {
                return;
            }
            let _ = traced[i].set(tracer.tile(i, &tiles.traced[i], &orders, &laid, keep));
        });
        drop(timer);
        if cancelled() {
            return (stats, None, None);
        }
        let mut tex: Vec<Texel> = Vec::with_capacity(tiles.traced.len() * TILE * TILE);
        for (i, one) in traced.into_iter().enumerate() {
            // (a tile a worker skipped though nothing was cancelled: traced here)
            let (texels, rays, kept) = match one.into_inner() {
                Some(done) => done,
                None => tracer.tile(i, &tiles.traced[i], &orders, &laid, keep),
            };
            tex.extend_from_slice(&texels);
            stats.looks += rays[0];
            stats.key_rays += rays[1];
            stats.sky_rays += rays[2];
            if keep {
                kept_tiles.push(kept);
            }
        }
        tex
    };
    // the bounce light filtered over the traced tiles, then the covered texels into the layer
    let _filter_timer = super::trace_count::timer("mesh: filter and layer");
    if quality.filter {
        for level in 0..FILTER_LEVELS {
            match filter_level(&tex, &tiles, w, h, 1 << level, run, cancelled) {
                Some(next) => tex = next,
                None => return (stats, None, None),
            }
        }
    }
    for (k, &(tx, ty, _)) in tiles.traced.iter().enumerate() {
        for j in 0..TILE {
            for i in 0..TILE {
                let (x, y) = (tx * TILE + i, ty * TILE + j);
                if x >= w || y >= h {
                    continue;
                }
                let t = &tex[k * TILE * TILE + j * TILE + i];
                stats.texels += 1;
                if !(t.cover > 0.0) {
                    continue;
                }
                stats.covered += 1;
                let lit = [0, 1, 2].map(|c| ((t.direct[c] + t.albedo[c] * t.indirect[c]) * t.keep[c] + t.add[c]) * t.cover);
                layer.texels.push(((y * w + x) as u32, lit, 1.0 - t.cover));
            }
        }
    }
    // (tiles never overlap, so each texel is in the layer once)
    layer.texels.sort_unstable_by_key(|t| t.0);
    if !scene.lines().is_empty() {
        let Some(drawn) = tracer.lines(run, cancelled, &mut stats) else { return (stats, None, None) };
        // the lines over the meshes: both lists ascend, merged
        let meshes = std::mem::take(&mut layer.texels);
        let mut meshes = meshes.into_iter().peekable();
        let mut merged = Vec::with_capacity(meshes.len());
        for (y, row) in drawn {
            for (x, lit, cover) in row {
                let i = (y * w + x) as u32;
                while let Some(&m) = meshes.peek().filter(|m| m.0 < i) {
                    merged.push(m);
                    meshes.next();
                }
                let (under, keep) = match meshes.peek().filter(|m| m.0 == i) {
                    Some(&(_, light, keep)) => {
                        meshes.next();
                        (light, keep)
                    }
                    None => ([0.0; 3], 1.0),
                };
                let lit = arr3(lit);
                merged.push((i, [0, 1, 2].map(|k| under[k] * (1.0 - cover) + lit[k] * cover), keep * (1.0 - cover)));
            }
        }
        merged.extend(meshes);
        layer.texels = merged;
    }
    let looks = keep.then(|| match relit {
        Some(cover) => MeshLooks { cover, shaded: relit_shaded, ..empty() },
        None => {
            let (covers, shaded): (Vec<CoverTile>, Vec<Vec<(u32, Shaded)>>) = kept_tiles.into_iter().map(|t| (t.cover, t.shaded)).unzip();
            let cover = std::sync::Arc::new(cover_of(covers));
            // (kept by the scene for the next pass over it under another light)
            if light.looks_key.is_some() {
                scene.keep_cover(cover.clone());
            }
            MeshLooks { cover, shaded, ..empty() }
        }
    });
    (stats, Some(layer), looks)
}

/// The light of one shaded look (`Tracer::shade`): the key's light, the bounce light without the albedo, the albedo,
/// the face's normal, the bounce rays' luminance sum and sum of squares, and how many there were.
type Shaded = (Vec3f, Vec3f, Vec3f, Vec3f, f32, f32, usize);

/// A covered texel as a pass that keeps its looks found it: its slot in the tile, its cover, its middle look, how many
/// shaded looks the full set takes and with how many key and bounce rays each, their footprint, and where its shaded
/// looks start in `KeptTile::looks`.
#[derive(Clone, Copy)]
struct KeptTexel {
    at: u16,
    cover: f32,
    middle: Vec3f,
    shade: u16,
    keys: u16,
    bounces: u16,
    foot: f32,
    first: u32,
}

/// What a pass's coverage found of a traced tile, none of it the light's: its covered texels, every shaded look of the
/// full set in order (what each met), and how many looks it cast (`MeshPassStats::looks`).
#[derive(Default)]
struct CoverTile {
    texels: Vec<KeptTexel>,
    looks: Vec<(Vec3f, Met)>,
    cast: u64,
}

/// What a pass that keeps its looks (`draw_keeping`) kept of a traced tile: its coverage, and the light of the looks it
/// shaded, by their place in `CoverTile::looks`, ascending.
#[derive(Default)]
struct KeptTile {
    cover: CoverTile,
    shaded: Vec<(u32, Shaded)>,
}

/// A pass's coverage over its traced tiles (`CoverTile`) and what it was cast for: the map's size and turn, the
/// quality's looks and rays (its `every` and filter apart: a quality that shades one in four of the looks looks at the
/// same ones) and the light's `looks_key`. A scene keeps the last one a keeping pass made (`MeshScene::kept_cover`),
/// and the next pass over it for the same shades the same looks from it (`Tracer::relit`): its layer is the one
/// casting them again gives, byte for byte. About 40 bytes a shaded look of the full set (the island at 1024: tens of
/// MB), let go with the scene or when the next one is kept.
pub struct MeshCover {
    width: usize,
    height: usize,
    turn: u32,
    quality: MeshQuality,
    key: u64,
    tiles: Vec<CoverTile>,
}

impl MeshCover {
    /// Whether it was cast for a map `width` x `height` at `turn` degrees, at `quality`'s looks and rays, under a light
    /// of `key`, over `tiles` traced tiles.
    fn holds_for(&self, width: usize, height: usize, turn: f32, quality: MeshQuality, key: u64, tiles: usize) -> bool {
        self.width == width && self.height == height && self.turn == turn.to_bits() && self.quality == MeshQuality { every: 1, filter: false, ..quality } && self.key == key && self.tiles.len() == tiles
    }
}

/// What [`draw_keeping`] kept of a pass: the quality, the map's size and turn it was drawn at, and per traced tile its
/// looks (`KeptTile`), for [`draw_rest`] over the same map. About 40 bytes a shaded look of the full set and 70 a
/// shaded one (the island's palms, bush and litter at 1024: tens of MB), let go with it.
pub struct MeshLooks {
    quality: MeshQuality,
    width: usize,
    height: usize,
    turn: f32,
    /// Its coverage (shared with the scene that keeps it) and per traced tile the light of the looks it shaded.
    cover: std::sync::Arc<MeshCover>,
    shaded: Vec<Vec<(u32, Shaded)>>,
}

/// `lit`, a thing's light `dist` metres away along `d` (the map's frame), as the camera sees it through the air
/// (`MeshLight::air`).
fn through_air(lit: Vec3f, d: Vec3f, dist: f32, light: &MeshLight) -> Vec3f {
    let (keep, add) = (light.air)(d, dist);
    vec3f(lit.x * keep.x, lit.y * keep.y, lit.z * keep.z) + add
}

/// A thin line's piece as the line pass sees it: its ends, its line (the scene's index) and the texels it may touch
/// (rows `y0..=y1`, columns from `x0` on for `span` more, round the seam).
#[derive(Clone, Copy, Debug)]
struct Piece {
    a: Vec3f,
    b: Vec3f,
    line: u32,
    y0: usize,
    y1: usize,
    x0: usize,
    span: usize,
}

/// The most angle a piece may span seen from the camera (radians): a longer line is cut into pieces this short, so its
/// texel box holds it (a straight piece seen from close by bows off the line between its ends' texels).
const PIECE_MOST: f32 = 0.035;

/// What tracing a texel reads: the scene, its light, the bake (for the ground's light), the sky table and its moments.
struct Tracer<'a> {
    scene: &'a MeshScene,
    light: &'a MeshLight<'a>,
    map: &'a EnvMap,
    sky: &'a SkyTable,
    m0: Vec3f,
    m: [Vec3f; 3],
    quality: MeshQuality,
    texel: f32,
}

impl Tracer<'_> {
    /// The map's texel along `d` (the map's frame), bilinear: what the camera sees there (a ground point's light).
    fn map_at(&self, d: Vec3f) -> Vec3f {
        let (w, h) = (self.map.width, self.map.height);
        let [u, v] = ibl::dir_to_equirect_uv(arr3(rotate(d, self.light.rotation_deg)));
        let (fx, fy) = (u * w as f32 - 0.5, (v * h as f32 - 0.5).clamp(0.0, h as f32 - 1.0));
        let (x0, y0) = (fx.floor(), fy.floor());
        let (ax, ay) = (fx - x0, fy - y0);
        let xi = |x: f32| (x as i64).rem_euclid(w as i64) as usize;
        let (xa, xb) = (xi(x0), xi(x0 + 1.0));
        let (ya, yb) = (y0 as usize, (y0 as usize + 1).min(h - 1));
        let c = |x: usize, y: usize| {
            let t = self.map.data[y * w + x];
            vec3f(t[0], t[1], t[2])
        };
        (c(xa, ya) * (1.0 - ax) + c(xb, ya) * ax) * (1.0 - ay) + (c(xa, yb) * (1.0 - ax) + c(xb, yb) * ax) * ay
    }

    /// The light on a face of normal `n` from all round it (the sky table's L1 moments).
    fn around(&self, n: Vec3f) -> Vec3f {
        let n = rotate(n, self.light.rotation_deg);
        let e = self.m0 * 0.25 + (self.m[0] * n.x + self.m[1] * n.y + self.m[2] * n.z) * 0.5;
        vec3f(e.x.max(0.0), e.y.max(0.0), e.z.max(0.0))
    }

    /// How far a ray from `o` along `d` runs before it meets the ground (infinite when it never does).
    fn to_ground(&self, o: Vec3f, d: Vec3f) -> f32 {
        if self.light.ground && d.y < -1.0e-6 { (o.y + self.light.eye) / -d.y } else { f32::INFINITY }
    }

    /// The share of a look that reaches `t` along `d`: none where one of the floor's casters stands nearer, and what
    /// the ground's own relief and plants leave in sight.
    fn open(&self, d: Vec3f, t: f32) -> f32 {
        if (self.light.nearer)(d, t) { 0.0 } else { 1.0 - (self.light.hides)(d, t) }
    }

    /// One traced tile (its slot `k` among them, its column and row in tiles, and the rectangles reaching into it): its
    /// texels (the ones no rectangle holds left empty) and its rays (looks, key rays, bounce rays).
    fn tile(&self, k: usize, tile: &(usize, usize, Vec<Part>), orders: &[Vec<(usize, usize)>], laid: &Laid, keep: bool) -> (Vec<Texel>, [u64; 3], KeptTile) {
        let (w, h) = (self.map.width, self.map.height);
        let (tx, ty, parts) = (tile.0, tile.1, &tile.2);
        let was_kind = super::trace_count::set_kind(super::trace_count::EYE);
        let _restore = Restore(was_kind);
        super::trace_count::add(super::trace_count::PART_TESTS, (2 * TILE * TILE * parts.len()) as u64);
        let mut rays = [0u64; 3];
        let mut out = vec![Texel::default(); TILE * TILE];
        let mut kept = KeptTile::default();
        let mut looks: Vec<(Vec3f, Met, f32)> = Vec::new();
        let (mut picked, mut ones): (Vec<(Vec3f, Met)>, Vec<(usize, Shaded)>) = (Vec::new(), Vec::new());
        let (mut faces, mut crowns, mut cast_faces, mut cast_crowns): (Vec<u32>, Vec<u32>, Vec<u32>, Vec<u32>) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
        let mut cast_framed: Vec<u32> = Vec::new();
        let mut volumes = Vec::new();
        // each texel's grid side (the finest of the rectangles holding it)
        let mut sides = [0usize; TILE * TILE];
        for j in 0..TILE {
            for i in 0..TILE {
                let (x, y) = (tx * TILE + i, ty * TILE + j);
                if x < w && y < h {
                    sides[j * TILE + i] = parts.iter().filter(|p| p.holds(x, y, w)).map(|p| p.grid).max().unwrap_or(0);
                }
            }
        }
        let most = sides.iter().copied().max().unwrap_or(0);
        if most == 0 {
            return (out, rays, kept);
        }
        // each look's direction, and the nearest of the triangles laid on the tile it meets (t, instance, slot, u, v)
        let look_at = |i: usize, j: usize, n: usize, a: usize, b: usize| (j * TILE + i) * most * most + b * n + a;
        let laid_here = &laid.by_tile[k];
        let own_here = &laid.own_by_tile[k];
        // (the looks' directions and nearest laid hits: the worker's own buffers, kept from tile to tile, so a tile takes
        // no fresh pages of memory: up to 3.4 MB a tile at a grid of 16)
        let (mut dirs, mut near, mut near_own, mut tied) = TILE_BUFFERS.with(|b| std::mem::take(&mut *b.borrow_mut()));
        dirs.clear();
        near.clear();
        near_own.clear();
        tied.clear();
        // per texel its looks that met nothing yet, and the farthest of what the others met (never less: a look's
        // nearer hit leaves it as it was, so it may stand a little far, which only tests more)
        let mut open = [0u32; TILE * TILE];
        let mut far = [0.0f32; TILE * TILE];
        for (o, &n) in open.iter_mut().zip(&sides) {
            *o = (n * n) as u32;
        }
        if !laid_here.is_empty() || !own_here.is_empty() {
            dirs.resize(TILE * TILE * most * most, Vec3f::default());
            for j in 0..TILE {
                for i in 0..TILE {
                    let n = sides[j * TILE + i];
                    if n == 0 {
                        continue;
                    }
                    if laid_here.is_empty() {
                        // (a tile with only triangles laid in their instance's frame: its looks as a tile with none laid
                        // takes them, so they are the same looks)
                        let (x, y) = (tx * TILE + i, ty * TILE + j);
                        for b in 0..n {
                            for a in 0..n {
                                let uv = [(x as f32 + (a as f32 + 0.5) / n as f32) / w as f32, (y as f32 + (b as f32 + 0.5) / n as f32) / h as f32];
                                dirs[look_at(i, j, n, a, b)] = rotate(vec(ibl::equirect_uv_to_dir(uv)), -self.light.rotation_deg);
                            }
                        }
                        continue;
                    }
                    // (a look's direction is its column's level direction tipped up by its row's elevation: n of each a
                    // texel)
                    let column: Vec<Vec3f> = (0..n)
                        .map(|a| {
                            let d = ibl::equirect_uv_to_dir([((tx * TILE + i) as f32 + (a as f32 + 0.5) / n as f32) / w as f32, 0.5]);
                            vec3f(d[0], 0.0, d[2]).normalize()
                        })
                        .collect();
                    for b in 0..n {
                        let up = ibl::equirect_uv_to_dir([0.5, ((ty * TILE + j) as f32 + (b as f32 + 0.5) / n as f32) / h as f32])[1];
                        let across = (1.0 - up * up).max(0.0).sqrt();
                        for (a, c) in column.iter().enumerate() {
                            dirs[look_at(i, j, n, a, b)] = rotate(vec3f(c.x * across, up, c.z * across), -self.light.rotation_deg);
                        }
                    }
                }
            }
        }
        if !laid_here.is_empty() {
            near.resize(TILE * TILE * most * most, (f32::INFINITY, 0, 0, 0.0, 0.0));
            // the triangles on the tile in its box, nearest first: a look stops testing them once what it met is
            // nearer than the next one can be, and a texel whose looks all met something once that is nearer than all
            // of them (the same nearest hits, far fewer tests where leaves lie over leaves)
            let (wf, ox, oy) = (w as f32, (tx * TILE) as f32, (ty * TILE) as f32);
            let mut ahead: Vec<(f32, u32, u32, [Vec3f; 3], [f32; 2], [f32; 2])> = Vec::with_capacity(laid_here.len());
            for &(inst, slot) in laid_here {
                let (c, _) = self.scene.world_triangle(inst as usize, slot as usize);
                let (mut lo, mut hi) = ([f32::INFINITY; 2], [f32::NEG_INFINITY; 2]);
                for q in c {
                    let [u, v] = ibl::dir_to_equirect_uv(arr3(rotate(q, self.light.rotation_deg).normalize()));
                    let x = (u * wf - ox + 0.5 * wf).rem_euclid(wf) - 0.5 * wf;
                    let y = v * h as f32 - oy;
                    lo = [lo[0].min(x), lo[1].min(y)];
                    hi = [hi[0].max(x), hi[1].max(y)];
                }
                let m = lay_margin((hi[0] - lo[0]).max(hi[1] - lo[1]), lo[1] + oy, hi[1] + oy, w, h);
                let (lo, hi) = ([lo[0] - m, lo[1] - m], [hi[0] + m, hi[1] + m]);
                if hi[0] < 0.0 || hi[1] < 0.0 || lo[0] >= TILE as f32 || lo[1] >= TILE as f32 {
                    continue;
                }
                // (no look meets it nearer than its nearest point, taken a hair short for the rounding of the hit)
                ahead.push((nearest_to_eye(c) * (1.0 - 1.0e-4), inst, slot, c, lo, hi));
            }
            ahead.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
            for (bound, inst, slot, c, lo, hi) in ahead {
                let (e1, e2) = (c[1] - c[0], c[2] - c[0]);
                for j in (lo[1].floor().max(0.0) as usize)..=(hi[1].floor() as usize).min(TILE - 1) {
                    for i in (lo[0].floor().max(0.0) as usize)..=(hi[0].floor() as usize).min(TILE - 1) {
                        let n = sides[j * TILE + i];
                        if n == 0 || (open[j * TILE + i] == 0 && far[j * TILE + i] <= bound) {
                            continue;
                        }
                        // (the looks of the texel inside the box: the n x n at (k + 0.5) / n across it)
                        let range = |lo: f32, hi: f32, at: usize| {
                            let (a, b) = (((lo - at as f32) * n as f32 - 0.5).ceil().max(0.0), ((hi - at as f32) * n as f32 - 0.5).floor().min(n as f32 - 1.0));
                            (a as usize, b as i64)
                        };
                        let ((b0, b1), (a0, a1)) = (range(lo[1], hi[1], j), range(lo[0], hi[0], i));
                        for b in b0..(b1 + 1).max(b0 as i64) as usize {
                            for a in a0..(a1 + 1).max(a0 as i64) as usize {
                                let at = look_at(i, j, n, a, b);
                                if near[at].0 <= bound {
                                    continue;
                                }
                                super::trace_count::add(super::trace_count::LAID_TRIS, 1);
                                if let Some((t, u, v)) = super::mesh_scene::triangle_hit(Vec3f::default(), dirs[at], c[0], e1, e2) {
                                    if t < near[at].0 {
                                        if near[at].0 == f32::INFINITY {
                                            open[j * TILE + i] -= 1;
                                        }
                                        far[j * TILE + i] = far[j * TILE + i].max(t);
                                        near[at] = (t, inst, slot, u, v);
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
        if !own_here.is_empty() {
            // the triangles laid in their instance's frame (round the viewer): each look's nearest of them, tested as a cast
            // of the instance tests it (the look turned into the frame, the prototype's corner and edges); where two
            // instances meet a look at the same distance the first in the list's (the instances') order holds it, as a
            // cast down each in turn keeps it. A look already nearer than the next one's bound (whole-laid or own) is not
            // tested: a hit here counts only when nearer than the whole-laid one, as a cast takes it.
            near_own.resize(TILE * TILE * most * most, (f32::INFINITY, 0, 0, 0.0, 0.0));
            tied.resize(TILE * TILE * most * most, false);
            let (wf, ox, oy) = (w as f32, (tx * TILE) as f32, (ty * TILE) as f32);
            let mut ahead: Vec<(f32, u32, u32, [f32; 2], [f32; 2])> = Vec::with_capacity(own_here.len());
            for &(inst, slot) in own_here {
                let (c, _) = self.scene.world_triangle(inst as usize, slot as usize);
                let (mut lo, mut hi) = ([f32::INFINITY; 2], [f32::NEG_INFINITY; 2]);
                for q in c {
                    let [u, v] = ibl::dir_to_equirect_uv(arr3(rotate(q, self.light.rotation_deg).normalize()));
                    let x = (u * wf - ox + 0.5 * wf).rem_euclid(wf) - 0.5 * wf;
                    let y = v * h as f32 - oy;
                    lo = [lo[0].min(x), lo[1].min(y)];
                    hi = [hi[0].max(x), hi[1].max(y)];
                }
                let m = lay_margin((hi[0] - lo[0]).max(hi[1] - lo[1]), lo[1] + oy, hi[1] + oy, w, h);
                let (lo, hi) = ([lo[0] - m, lo[1] - m], [hi[0] + m, hi[1] + m]);
                if hi[0] < 0.0 || hi[1] < 0.0 || lo[0] >= TILE as f32 || lo[1] >= TILE as f32 {
                    continue;
                }
                ahead.push((nearest_to_eye(c) * (1.0 - 1.0e-4), inst, slot, lo, hi));
            }
            ahead.sort_unstable_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)).then(a.2.cmp(&b.2)));
            // texel by texel (its looks' buffers stay in the cache, where a triangle at a time swept them through the
            // whole tile's), each texel's triangles in the order above: per look the same triangles in the same order,
            // so the same nearest; a texel whose looks all met something nearer than the next one's bound is done
            let mut first = [0u32; TILE * TILE + 1];
            for &(_, _, _, lo, hi) in &ahead {
                for j in (lo[1].floor().max(0.0) as usize)..=(hi[1].floor() as usize).min(TILE - 1) {
                    for i in (lo[0].floor().max(0.0) as usize)..=(hi[0].floor() as usize).min(TILE - 1) {
                        first[j * TILE + i + 1] += 1;
                    }
                }
            }
            for k in 0..TILE * TILE {
                first[k + 1] += first[k];
            }
            let mut fill = first;
            let mut on_texel = vec![0u32; first[TILE * TILE] as usize];
            for (e, &(_, _, _, lo, hi)) in ahead.iter().enumerate() {
                for j in (lo[1].floor().max(0.0) as usize)..=(hi[1].floor() as usize).min(TILE - 1) {
                    for i in (lo[0].floor().max(0.0) as usize)..=(hi[0].floor() as usize).min(TILE - 1) {
                        on_texel[fill[j * TILE + i] as usize] = e as u32;
                        fill[j * TILE + i] += 1;
                    }
                }
            }
            let origins: Vec<Vec3f> = ahead.iter().map(|e| self.scene.ray_to_local(e.1 as usize, Vec3f::default(), Vec3f::default()).0).collect();
            for j in 0..TILE {
                for i in 0..TILE {
                    let n = sides[j * TILE + i];
                    if n == 0 {
                        continue;
                    }
                    // (the same per texel as above, over both: what met its looks nearest so far)
                    let (mut open2, mut far2) = (open[j * TILE + i], far[j * TILE + i]);
                    for &e in &on_texel[first[j * TILE + i] as usize..first[j * TILE + i + 1] as usize] {
                        let (bound, inst, slot, lo, hi) = ahead[e as usize];
                        // (a rival a hair farther than a look's nearest is still weighed: it makes a tie)
                        if open2 == 0 && far2 + FRAMED_TIE * far2 < bound {
                            break;
                        }
                        let [p0, e1, e2] = self.scene.frame_triangle(inst as usize, slot as usize);
                        let range = |lo: f32, hi: f32, at: usize| {
                            let (a, b) = (((lo - at as f32) * n as f32 - 0.5).ceil().max(0.0), ((hi - at as f32) * n as f32 - 0.5).floor().min(n as f32 - 1.0));
                            (a as usize, b as i64)
                        };
                        let ((b0, b1), (a0, a1)) = (range(lo[1], hi[1], j), range(lo[0], hi[0], i));
                        for b in b0..(b1 + 1).max(b0 as i64) as usize {
                            for a in a0..(a1 + 1).max(a0 as i64) as usize {
                                let at = look_at(i, j, n, a, b);
                                let whole = near.get(at).map_or(f32::INFINITY, |f| f.0);
                                super::trace_count::add(super::trace_count::OWN_LOOKS, 1);
                                let nearest = whole.min(near_own[at].0);
                                if nearest + FRAMED_TIE * nearest < bound {
                                    continue;
                                }
                                super::trace_count::add(super::trace_count::LAID_TRIS, 1);
                                let ld = self.scene.ray_to_local(inst as usize, Vec3f::default(), dirs[at]).1;
                                if let Some((t, u, v)) = super::mesh_scene::triangle_hit(origins[e as usize], ld, p0, e1, e2) {
                                    let was = near_own[at];
                                    if t < was.0 {
                                        if was.0 == f32::INFINITY && whole == f32::INFINITY {
                                            open2 -= 1;
                                        }
                                        far2 = far2.max(t.min(whole));
                                        near_own[at] = (t, inst, slot, u, v);
                                        tied[at] = was.0.is_finite() && was.0 - t <= FRAMED_TIE * was.0;
                                    } else if t - was.0 <= FRAMED_TIE * t {
                                        // (two triangles met at about one distance: which one a cast takes is its walk's)
                                        tied[at] = true;
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
        for j in 0..TILE {
            for i in 0..TILE {
                let (x, y) = (tx * TILE + i, ty * TILE + j);
                if x >= w || y >= h {
                    continue;
                }
                // the instances whose rectangles hold the texel: every look that meets the scene meets one of them (those
                // not laid on the tile cast down their hierarchies)
                faces.clear();
                crowns.clear();
                cast_faces.clear();
                cast_crowns.clear();
                cast_framed.clear();
                let n = sides[j * TILE + i];
                for p in parts.iter().filter(|p| p.holds(x, y, w)) {
                    // (an instance's rectangles never overlap, so it is in a texel's list once)
                    let (list, cast) = if p.stand_in { (&mut crowns, &mut cast_crowns) } else { (&mut faces, &mut cast_faces) };
                    list.push(p.instance);
                    if laid.rest_of(p.instance).is_some() {
                        // (laid in its own frame: met through `near_own`, its unlaid rest cast below)
                        cast_framed.push(p.instance);
                    } else if !laid.laid[p.instance as usize] {
                        cast.push(p.instance);
                    }
                }
                if n == 0 {
                    continue;
                }
                let order = &orders[n.trailing_zeros() as usize];
                // (a texel whose cone round its middle meets no triangle and no crown's box casts none of its looks:
                // the cone holds the texel's corners, its height a texel and its width less)
                let middle = rotate(vec(ibl::equirect_uv_to_dir([(x as f32 + 0.5) / w as f32, (y as f32 + 0.5) / h as f32])), -self.light.rotation_deg);
                let half = 0.75 * self.texel;
                if !(self.scene.within_cone_among(middle, half, &faces, &|_| false) || self.scene.within_cone_among(middle, half, &crowns, &|_| true)) {
                    continue;
                }
                let behind = (self.light.behind)(middle);
                // the coverage grid, in the order the shaded looks are picked in; each look counts by the share of it
                // the ground's relief and plants leave in sight, a crown seen as its leaf grid by the share its
                // foliage takes (what lies behind it by what it leaves)
                looks.clear();
                let mut seen = 0.0f32;
                for &(a, b) in order {
                    let d = if dirs.is_empty() {
                        let uv = [(x as f32 + (a as f32 + 0.5) / n as f32) / w as f32, (y as f32 + (b as f32 + 0.5) / n as f32) / h as f32];
                        rotate(vec(ibl::equirect_uv_to_dir(uv)), -self.light.rotation_deg)
                    } else {
                        dirs[look_at(i, j, n, a, b)]
                    };
                    rays[0] += 1;
                    super::trace_count::add(super::trace_count::RAYS, 1);
                    let tmax = self.to_ground(Vec3f::default(), d).min(behind);
                    let whole = near.get(look_at(i, j, n, a, b)).filter(|f| f.0 < tmax).map(|f| self.scene.hit_on(f.1 as usize, f.2 as usize, f.0, f.3, f.4));
                    let mut face = whole;
                    if !cast_framed.is_empty() {
                        // (the instances laid in their own frame, as a cast down each in the list's order takes them: their
                        // nearest laid triangle when nearer than the whole-laid one, then each one's unlaid rest)
                        // (`tie`: the hit taken met another triangle of the framed instances, the whole-laid one or the
                        // look's own reach (the ground plane, what stands behind) at about the same distance, where a
                        // cast's boxes may pass it by, or it is a rest's and another of that rest's triangles met it at
                        // about the same distance, which the rest's own hierarchy may take in another order than the
                        // instance's walk takes them: either way the cast decides)
                        let mut tie = false;
                        if let Some(f) = near_own.get(look_at(i, j, n, a, b)).filter(|f| f.0 < face.map_or(tmax, |f| f.t)) {
                            let before = whole.map_or(tmax, |w| w.t);
                            tie = tied[look_at(i, j, n, a, b)] || (before.is_finite() && before - f.0 <= FRAMED_TIE * before);
                            face = Some(self.scene.hit_on(f.1 as usize, f.2 as usize, f.0, f.3, f.4));
                        }
                        let inv = vec3f(1.0 / d.x, 1.0 / d.y, 1.0 / d.z);
                        for &c in &cast_framed {
                            let Some(rest) = laid.rest_of(c) else { continue };
                            let best = face.map_or(tmax, |f| f.t);
                            // (a hair past the best, so a rest triangle met at about the same distance is seen as a tie)
                            let reach = if best > 0.0 && best.is_finite() { best + FRAMED_TIE * best } else { best };
                            // (the instance's box as a cast tests it first, then the rest's own: a look that misses either
                            // meets none of the rest nearer)
                            let (lo, hi) = self.scene.instance_box(c as usize);
                            if rest.len() == 0 || !(super::tri_bvh::box_entry(lo, hi, Vec3f::default(), inv) < reach) || !(super::tri_bvh::box_entry(rest.world.0, rest.world.1, Vec3f::default(), inv) < reach) {
                                continue;
                            }
                            super::trace_count::add(super::trace_count::REST_CASTS, 1);
                            if let (Some(f), rival) = rest.cast(self.scene, c as usize, Vec3f::default(), d, reach, FRAMED_TIE) {
                                // (a best of no hit, at an endless reach, has no rival)
                                tie = tie || (best.is_finite() && (f.t - best).abs() <= FRAMED_TIE * best);
                                if f.t < best {
                                    tie = tie || rival;
                                    face = Some(f);
                                }
                            }
                        }
                        // (a hit on a triangle's edge, or met at the same distance as another, is cast down the instances as
                        // before; on an edge two triangles may meet the look at one distance, which the cast's walk
                        // decides, and a cast's boxes may pass by a grazing edge's hit: the same hit as before either way)
                        if tie || face.is_some_and(|f| laid.rest_of(f.instance).is_some() && f.u.min(f.v).min(1.0 - f.u - f.v) < FRAMED_EDGE) {
                            super::trace_count::add(super::trace_count::FALLBACKS, 1);
                            face = self.scene.hit_among(Vec3f::default(), d, whole.map_or(tmax, |f| f.t), &cast_framed).or(whole);
                        }
                        #[cfg(feature = "trace-counters")]
                        if std::env::var("SUMMIT_CHECK_FRAMED").is_ok() {
                            // (the cast down each framed instance, as before they were laid: the same hit or not)
                            let cast = self.scene.hit_among(Vec3f::default(), d, whole.map_or(tmax, |f| f.t), &cast_framed).or(whole);
                            super::trace_count::framed_check(cast, face);
                        }
                    }
                    if let Some(f) = self.scene.hit_among(Vec3f::default(), d, face.map_or(tmax, |f| f.t), &cast_faces) {
                        face = Some(f);
                    }
                    // (a crown drawn by its grid keeps its trunk and its other solid parts as triangles)
                    if let Some(f) = self.scene.hit_solid_among(Vec3f::default(), d, face.map_or(tmax, |f| f.t), &cast_crowns) {
                        face = Some(f);
                    }
                    let reach = face.map_or(tmax, |f| f.t);
                    // (the crowns in front of it, nearest first: each covers its share of what the nearer ones leave)
                    volumes.clear();
                    volumes.extend(crowns.iter().filter_map(|&c| self.scene.volume(c as usize, Vec3f::default(), d, reach, 0.5 * self.texel)));
                    volumes.sort_by(|a, b| a.t.total_cmp(&b.t));
                    let mut clear = 1.0f32;
                    for v in volumes.drain(..) {
                        let weight = clear * v.alpha * self.open(d, v.t);
                        if weight > 0.0 {
                            super::trace_count::mark(v.instance as usize);
                            looks.push((d, Met::Foliage(v), weight));
                            seen += weight;
                        }
                        clear *= 1.0 - v.alpha;
                    }
                    if let Some(f) = face {
                        let weight = clear * self.open(d, f.t);
                        if weight > 0.0 {
                            super::trace_count::mark(f.instance as usize);
                            looks.push((d, Met::Face(f), weight));
                            seen += weight;
                        }
                    }
                }
                if !(seen > 0.0) {
                    continue;
                }
                let cover = (seen / (n * n) as f32).min(1.0);
                // (where the parts its looks meet are finer than the texel, its covered looks fall on many parts lit
                // and shaded apart: more of them are shaded, each with fewer rays, the rays a texel about the same, so
                // the texel's light is their mean, not a few parts' picked by chance)
                let base = self.quality.shade.max(1);
                let thin = looks.iter().any(|(_, met, _)| match met {
                    Met::Face(hit) => {
                        let finest = self.scene.finest(hit.instance as usize);
                        finest > 0.0 && finest < self.texel * hit.t
                    }
                    Met::Foliage(_) => true,
                });
                let shade = if thin { (4 * base).min(looks.len()) } else { base.min(looks.len()) };
                let share = |rays: usize| ((base * rays.max(1)) as f32 / shade as f32).round().max(1.0) as usize;
                let (keys, bounces) = (share(self.quality.key), share(self.quality.sky));
                let rk = texel_offsets(x, y, 1);
                let rb = texel_offsets(x, y, 2);
                let foot = self.texel / (shade as f32).sqrt();
                // the shaded looks picked evenly by their weights (each then counts the same), at an offset into the
                // strata drawn for the texel: a look through crowns is several entries nearest first, its weights
                // summing to one whole look, so a fixed offset would take the same depth of a look in every texel
                picked.clear();
                let (mut acc, mut k) = (0.0f32, 0usize);
                let into = texel_offsets(x, y, 4).0;
                for s in 0..shade {
                    let target = (s as f32 + into) / shade as f32 * seen;
                    while k + 1 < looks.len() && acc + looks[k].2 < target {
                        acc += looks[k].2;
                        k += 1;
                    }
                    picked.push((looks[k].0, looks[k].1));
                }
                // a quality that takes one in `every` of them takes `taken` at a stride of shade / taken from a start
                // drawn for the texel, so each is taken as often (with its own rays: the full set's counts), and the
                // texel's light is the full set's on average
                let taken = if self.quality.every > 1 { ((shade as f32 / self.quality.every as f32).round() as usize).max(1) } else { shade };
                let stride = shade as f32 / taken as f32;
                let start = if taken < shade { texel_offsets(x, y, 3).0 * stride } else { 0.0 };
                ones.clear();
                for t in 0..taken {
                    let s = if taken < shade { ((start + t as f32 * stride) as usize).min(shade - 1) } else { t };
                    let (d, met) = picked[s];
                    ones.push((s, self.shade(d, &met, foot, s, keys, bounces, rk, rb, &mut rays)));
                }
                out[j * TILE + i] = self.mean_of(middle, cover, &picked, &ones);
                if keep {
                    let first = kept.cover.looks.len() as u32;
                    kept.shaded.extend(ones.iter().map(|&(s, one)| (first + s as u32, one)));
                    kept.cover.looks.extend_from_slice(&picked);
                    kept.cover.texels.push(KeptTexel { at: (j * TILE + i) as u16, cover, middle, shade: shade as u16, keys: keys as u16, bounces: bounces as u16, foot, first });
                }
            }
        }
        kept.cover.cast = if keep { rays[0] } else { 0 };
        TILE_BUFFERS.with(|b| *b.borrow_mut() = (dirs, near, near_own, tied));
        (out, rays, kept)
    }

    /// The texel whose shaded looks `picked` (the full set) met what they met, from the light of those of them shaded
    /// (`ones`: each with its place among them, in order), seen over `middle` with `cover` of it covered: their mean.
    fn mean_of(&self, middle: Vec3f, cover: f32, picked: &[(Vec3f, Met)], ones: &[(usize, Shaded)]) -> Texel {
        let (mut direct, mut indirect, mut albedo, mut normal) = (Vec3f::default(), Vec3f::default(), Vec3f::default(), Vec3f::default());
        let (mut depth, mut l1, mut l2, mut count) = (0.0f32, 0.0f32, 0.0f32, 0usize);
        for &(s, one) in ones {
            direct += one.0;
            indirect += one.1;
            albedo += one.2;
            normal += one.3;
            depth += picked[s].1.t();
            l1 += one.4;
            l2 += one.5;
            count += one.6;
        }
        let k = 1.0 / ones.len().max(1) as f32;
        let nr = count.max(1) as f32;
        let mean = l1 / nr;
        let var = ((l2 / nr - mean * mean).max(0.0)) / nr;
        let nl = normal.length();
        let (keep, add) = (self.light.air)(middle, depth * k);
        Texel {
            direct: arr3(direct * k),
            indirect: arr3(indirect * k),
            albedo: arr3(albedo * k),
            normal: arr3(if nl > 0.0 { normal * (1.0 / nl) } else { vec3f(0.0, 1.0, 0.0) }),
            depth: depth * k,
            var,
            cover,
            keep: arr3(keep),
            add: arr3(add),
        }
    }

    /// One traced tile again from what a pass that took one in `every` of its shaded looks kept of it (`KeptTile`, made
    /// over the same map at the same size and turn): every shaded look of the full set, the ones that pass shaded taken
    /// as it shaded them, the others shaded now, so the tile is the one the full set gives at once (the same looks, rays
    /// and sums), without looking at the scene again. Its rays as `tile`'s.
    fn rest(&self, tile: &(usize, usize, Vec<Part>), cover: &CoverTile, shaded: &[(u32, Shaded)]) -> (Vec<Texel>, [u64; 3]) {
        let (tx, ty) = (tile.0, tile.1);
        let mut rays = [0u64; 3];
        let mut out = vec![Texel::default(); TILE * TILE];
        let mut ones: Vec<(usize, Shaded)> = Vec::new();
        let mut done = shaded.iter().peekable();
        for t in &cover.texels {
            let at = t.at as usize;
            let (x, y) = (tx * TILE + at % TILE, ty * TILE + at / TILE);
            let (rk, rb) = (texel_offsets(x, y, 1), texel_offsets(x, y, 2));
            let picked = &cover.looks[t.first as usize..t.first as usize + t.shade as usize];
            ones.clear();
            for (s, &(d, met)) in picked.iter().enumerate() {
                let look = t.first + s as u32;
                let one = match done.peek() {
                    Some(&&(q, one)) if q == look => {
                        done.next();
                        one
                    }
                    _ => self.shade(d, &met, t.foot, s, t.keys as usize, t.bounces as usize, rk, rb, &mut rays),
                };
                ones.push((s, one));
            }
            out[at] = self.mean_of(t.middle, t.cover, picked, &ones);
        }
        (out, rays)
    }

    /// One traced tile shaded from a coverage cast for it under another light (`MeshCover`: the same scene, map size and
    /// turn, looks and rays): each covered texel's shaded looks as `tile` takes them at this pass's quality (one in
    /// `every`, at the texel's own stride), shaded under this light, so the tile is the one `tile` gives, byte for byte,
    /// without casting its looks. With the light of the looks shaded when `keep` (for `rest`). Its rays as `tile`'s but
    /// the looks, which the coverage counted.
    fn relit(&self, tile: &(usize, usize, Vec<Part>), cover: &CoverTile, keep: bool) -> (Vec<Texel>, [u64; 3], Vec<(u32, Shaded)>) {
        let (tx, ty) = (tile.0, tile.1);
        let mut rays = [0u64; 3];
        let mut out = vec![Texel::default(); TILE * TILE];
        let mut shaded: Vec<(u32, Shaded)> = Vec::new();
        let mut ones: Vec<(usize, Shaded)> = Vec::new();
        for t in &cover.texels {
            let at = t.at as usize;
            let (x, y) = (tx * TILE + at % TILE, ty * TILE + at / TILE);
            let (rk, rb) = (texel_offsets(x, y, 1), texel_offsets(x, y, 2));
            let shade = t.shade as usize;
            let picked = &cover.looks[t.first as usize..t.first as usize + shade];
            // (`tile`'s stride: as many taken, from the same start)
            let taken = if self.quality.every > 1 { ((shade as f32 / self.quality.every as f32).round() as usize).max(1) } else { shade };
            let stride = shade as f32 / taken as f32;
            let start = if taken < shade { texel_offsets(x, y, 3).0 * stride } else { 0.0 };
            ones.clear();
            for k in 0..taken {
                let s = if taken < shade { ((start + k as f32 * stride) as usize).min(shade - 1) } else { k };
                let (d, met) = picked[s];
                ones.push((s, self.shade(d, &met, t.foot, s, t.keys as usize, t.bounces as usize, rk, rb, &mut rays)));
            }
            out[at] = self.mean_of(t.middle, t.cover, picked, &ones);
            if keep {
                shaded.extend(ones.iter().map(|&(s, one)| (t.first + s as u32, one)));
            }
        }
        (out, rays, shaded)
    }

    /// One shaded look along `d` that met `met`: (the key's light, the bounce light without the albedo, the albedo, the
    /// face's normal, the bounce rays' luminance sum and sum of squares, and how many there were).
    ///
    /// The light passing foliage on its way (to the key, or a bounce ray's) is taken through the leaf grids
    /// (`MeshScene::transmit`), never leaf by leaf: a leaf's own crown dims the key layer by layer inside it and leaves
    /// its top lit, and the leaves are counted once. A leaf (a sheet, or a crown seen as its grid) takes its sky and
    /// ground from the table's light round its two faces through the share of the sky its crown leaves open there
    /// (`MeshScene::sky_open`), with no bounce rays: what such a ray would meet is mostly the crown's own leaves, which
    /// the grid already holds, and the table already holds the ground. Light through a leaf from behind (the key's
    /// and the sky's) is its translucency's, tinted by it.
    #[allow(clippy::too_many_arguments)]
    fn shade(&self, d: Vec3f, met: &Met, foot: f32, s: usize, keys: usize, bounces: usize, rk: (f32, f32), rb: (f32, f32), rays: &mut [u64; 3]) -> Shaded {
        let was_kind = super::trace_count::set_kind(super::trace_count::EYE);
        let _restore = Restore(was_kind);
        super::trace_count::add(super::trace_count::SHADED, 1);
        if super::trace_count::eye_only() {
            return (Vec3f::default(), Vec3f::default(), Vec3f::all(0.5), Vec3f::default(), 0.0, 0.0, 0);
        }
        let scene = self.scene;
        let (at, sheet, own, t) = match met {
            Met::Face(hit) => (scene.point_at(Vec3f::default(), d, hit, foot), scene.on_sheet(hit), hit.instance as usize, hit.t),
            Met::Foliage(v) => (scene.volume_point(Vec3f::default(), d, v, foot), true, v.instance as usize, v.t),
        };
        let surf = scene.surface(&at);
        let g = at.face;
        let mut n = surf.normal;
        if n.dot(d) > 0.0 {
            n = at.n;
        }
        let lift = 2.0e-4 + 1.0e-5 * t;
        let o = at.p + g * lift;
        // (a glossy face's diffuse share is what it does not mirror toward the view)
        let mirror_share = if surf.specular > 0.0 { mirrored(surf.specular, surf.rough, n.dot(-d)) } else { 0.0 };
        let albedo = if surf.specular > 0.0 { surf.albedo * (1.0 - mirror_share) } else { surf.albedo };
        let translucent = surf.translucent.x.max(surf.translucent.y).max(surf.translucent.z) > 0.0;
        // (a leaf's own cell of its grid is not its shade: its grid is taken from a little past it; a crown seen as its
        // grid stands for a leaf there, so it skips the same)
        let own_skip = if sheet { scene.leaf_cell(own).map(|c| (own, 0.75 * c)) } else { None };
        let mut direct = Vec3f::default();
        // the key over its disc
        if let Some((k, e)) = self.light.key {
            let (tx, bx) = basis(k);
            let v = -d;
            let mut lit = Vec3f::default();
            for i in 0..keys {
                let q = (s * keys + i) as f32;
                let (a, b) = concentric(frac(rk.0 + (q + 0.5) * A1), frac(rk.1 + (q + 0.5) * A2));
                let sd = (k + (tx * a + bx * b) * self.light.disc).normalize();
                let (mut cs, mut cg) = (n.dot(sd), g.dot(sd));
                let mut through = false;
                if translucent && cs < 0.0 {
                    cs = -cs;
                    cg = 1.0;
                    through = true;
                }
                if !(cs > 0.0 && cg > -0.05) {
                    continue;
                }
                rays[1] += 1;
                super::trace_count::set_kind(super::trace_count::KEY);
                super::trace_count::add(super::trace_count::RAYS, 1);
                let from = if through { at.p - g * lift } else { o };
                if (self.light.blocked)(from, sd) {
                    continue;
                }
                let pass = scene.transmit(from, sd, f32::INFINITY, own_skip, self.light.disc, self.light.sun);
                if !(pass.x.max(pass.y).max(pass.z) > 0.0) {
                    continue;
                }
                let mut f = if through { surf.translucent * (cs / std::f32::consts::PI) } else { albedo * (cs / std::f32::consts::PI) };
                if !through && surf.specular > 0.0 {
                    // a GGX lobe (Schlick's Fresnel, Smith's shadowing as one term)
                    let hv = (sd + v).normalize();
                    let (nh, nv, vh) = (n.dot(hv).max(0.0), n.dot(v).max(1.0e-3), v.dot(hv).max(0.0));
                    let a2 = (surf.rough * surf.rough).max(1.0e-4);
                    let dd = a2 / (std::f32::consts::PI * (nh * nh * (a2 - 1.0) + 1.0).powi(2));
                    let fr = surf.specular + (1.0 - surf.specular) * (1.0 - vh).powi(5);
                    let k2 = surf.rough * 0.5;
                    let vis = 1.0 / ((nv * (1.0 - k2) + k2) * (cs * (1.0 - k2) + k2) * 4.0);
                    f += Vec3f::all(fr * dd * vis * cs);
                }
                lit += vec3f(f.x * pass.x, f.y * pass.y, f.z * pass.z);
            }
            direct = vec3f(lit.x * e.x, lit.y * e.y, lit.z * e.z) * (1.0 / keys as f32);
        }
        direct += albedo * (1.0 / std::f32::consts::PI) * (self.light.lamps)(at.p, n);
        direct += (self.light.emit)(&at);
        // the sky (and the ground) a glossy face mirrors, from the table (as blurred as a lobe sees it), by the share
        // its lobe mirrors toward the view (`mirrored`)
        let open = if sheet { scene.sky_open(own, at.p) } else { 1.0 };
        if surf.specular > 0.0 {
            let mirror = d - n * (2.0 * d.dot(n));
            super::trace_count::set_kind(super::trace_count::MIRROR);
            super::trace_count::add(super::trace_count::RAYS, 1);
            let met = if self.light.mirror_faces && !sheet && mirror.dot(g) > 0.0 { scene.hit_solid(o, mirror, f32::INFINITY) } else { None };
            let seen = match met {
                // (a rough mirror blurs the face it meets past telling: it sees a face of middling albedo turned back
                // toward it, lit by what is round it)
                Some(_) if surf.rough >= SHARP_MIRROR => self.around(-mirror) * (MIRRORED_ALBEDO / std::f32::consts::PI),
                // (a face in a sharp mirror's look: lit by what is round it, the key where it reaches it, and the lamps)
                Some(hm) => {
                    let at2 = scene.point_at(o, mirror, &hm, foot * 4.0);
                    let s2 = scene.surface(&at2);
                    let n2 = at2.n;
                    let mut e2 = self.around(n2) * 0.8 + (self.light.lamps)(at2.p, n2);
                    if let Some((k, e)) = self.light.key {
                        let cs2 = n2.dot(k);
                        if cs2 > 0.0 {
                            let p2 = scene.transmit(at2.p + at2.face * 1.0e-3, k, f32::INFINITY, None, self.light.disc, self.light.sun);
                            e2 += vec3f(e.x * p2.x, e.y * p2.y, e.z * p2.z) * cs2;
                        }
                    }
                    vec3f(s2.albedo.x * e2.x, s2.albedo.y * e2.y, s2.albedo.z * e2.z) * (1.0 / std::f32::consts::PI) + (self.light.emit)(&at2)
                }
                None => self.sky.at(rotate(mirror, self.light.rotation_deg)),
            };
            direct += seen * (mirror_share * open);
        }
        if sheet {
            let front = self.around(n) * (open / std::f32::consts::PI);
            let back = self.around(-n) * (open / std::f32::consts::PI);
            direct += vec3f(surf.translucent.x * back.x, surf.translucent.y * back.y, surf.translucent.z * back.z);
            return (direct, front, albedo, g, 0.0, 0.0, 0);
        }
        // the rest: cosine-spread over the hemisphere, one bounce
        let (tx, bx) = basis(n);
        let (mut ind, mut l1, mut l2) = (Vec3f::default(), 0.0f32, 0.0f32);
        for i in 0..bounces {
            let q = (s * bounces + i) as f32;
            let (a, b) = concentric(frac(rb.0 + (q + 0.5) * A1), frac(rb.1 + (q + 0.5) * A2));
            let c = (1.0 - a * a - b * b).max(0.0).sqrt();
            let mut bd = tx * a + bx * b + n * c;
            let below = bd.dot(g);
            if below < 0.0 {
                bd -= g * (2.0 * below);
            }
            rays[2] += 1;
            super::trace_count::set_kind(super::trace_count::BOUNCE);
            super::trace_count::add(super::trace_count::RAYS, 1);
            let tg = self.to_ground(o, bd);
            // (the nearest solid, and the foliage short of it: no solid stands nearer)
            let (met, pass) = scene.hit_solid_and_leaves(o, bd, tg, BOUNCE_SPREAD);
            if let Some(hb) = &met {
                super::trace_count::mark(hb.instance as usize);
            }
            let behind = match met {
                Some(hb) => {
                    let at2 = scene.point_at(o, bd, &hb, foot * 4.0);
                    let s2 = scene.surface(&at2);
                    let n2 = at2.n;
                    let mut e2 = self.around(n2) * 0.8;
                    if let Some((k, e)) = self.light.key {
                        let cs2 = n2.dot(k);
                        if cs2 > 0.0 {
                            super::trace_count::set_kind(super::trace_count::BOUNCE_KEY);
                            super::trace_count::add(super::trace_count::RAYS, 1);
                            let p2 = scene.transmit(at2.p + at2.face * 1.0e-3, k, f32::INFINITY, None, self.light.disc, self.light.sun);
                            e2 += vec3f(e.x * p2.x, e.y * p2.y, e.z * p2.z) * cs2;
                        }
                    }
                    vec3f(s2.albedo.x * e2.x, s2.albedo.y * e2.y, s2.albedo.z * e2.z) * (1.0 / std::f32::consts::PI)
                }
                None if tg.is_finite() => self.map_at((o + bd * tg).normalize()),
                None => self.sky.at(rotate(bd, self.light.rotation_deg)),
            };
            let one = vec3f(behind.x * pass.x, behind.y * pass.y, behind.z * pass.z);
            ind += one;
            let l = lum(one);
            l1 += l;
            l2 += l * l;
        }
        (direct, ind * (1.0 / bounces as f32), albedo, g, l1, l2, bounces)
    }
}

/// Puts the thread's counted kind back when dropped (`trace_count`; nothing without its feature).
struct Restore(usize);

impl Drop for Restore {
    #[inline(always)]
    fn drop(&mut self) {
        super::trace_count::set_kind(self.0);
    }
}

/// What a look met: a triangle, or a crown seen as its leaf grid (`MeshScene::stand_in`).
#[derive(Clone, Copy)]
enum Met {
    Face(super::mesh_scene::MeshHit),
    Foliage(super::mesh_scene::VolumeHit),
}

impl Met {
    /// How far along the look.
    fn t(&self) -> f32 {
        match self {
            Met::Face(hit) => hit.t,
            Met::Foliage(v) => v.t,
        }
    }
}

/// One line seen in a texel: its id, the share of the texel its best piece covers, how far that piece's nearest point
/// is, the point, the piece's run (unit) and the line's index in the scene.
#[derive(Clone, Copy)]
struct Seen {
    id: u32,
    cover: f32,
    r: f32,
    q: Vec3f,
    run: Vec3f,
    line: u32,
}

impl Tracer<'_> {
    /// The texel (column, row; fractions of texels, the column not wrapped) of the map's frame point `p` seen from the
    /// camera.
    fn texel_of(&self, p: Vec3f) -> (f32, f32) {
        let [u, v] = ibl::dir_to_equirect_uv(arr3(rotate(p.normalize(), self.light.rotation_deg)));
        (u * self.map.width as f32, v * self.map.height as f32)
    }

    /// The scene's thin lines over the map: per row they touch, the texels they cover (column, light, share), their rows
    /// spread by `run`. None when cancelled.
    #[allow(clippy::type_complexity)]
    fn lines(&self, run: &dyn Fn(usize, &(dyn Fn(usize) + Sync)), cancelled: &(dyn Fn() -> bool + Sync), stats: &mut MeshPassStats) -> Option<Vec<(usize, Vec<(usize, Vec3f, f32)>)>> {
        let (w, h) = (self.map.width, self.map.height);
        // the pieces and the rows they touch
        let mut pieces: Vec<Piece> = Vec::new();
        for (i, line) in self.scene.lines().iter().enumerate() {
            if !(line.a.length() > 1.0e-3 && line.b.length() > 1.0e-3) {
                continue;
            }
            let spans = (line.a.normalize().dot(line.b.normalize()).clamp(-1.0, 1.0).acos() / PIECE_MOST).ceil().max(1.0) as usize;
            for k in 0..spans {
                let a = line.a + (line.b - line.a) * (k as f32 / spans as f32);
                let b = line.a + (line.b - line.a) * ((k + 1) as f32 / spans as f32);
                let (xa, ya) = self.texel_of(a);
                let (mut xb, yb) = self.texel_of(b);
                // (the end past the seam taken round the near way)
                if xb - xa > 0.5 * w as f32 {
                    xb -= w as f32;
                } else if xa - xb > 0.5 * w as f32 {
                    xb += w as f32;
                }
                // a margin for the line's own width, the texel's filter and the bow between the ends
                let near = a.length().min(b.length());
                let margin = 2.0 + 0.5 * line.wide / near / self.texel;
                let (x0, x1) = ((xa.min(xb) - margin).floor() as i64, (xa.max(xb) + margin).ceil() as i64);
                // (a piece near a pole bows over it between its ends: its rows run on to the pole)
                let pole = PIECE_MOST + 2.0 * self.texel;
                let (top, bottom) = (a.normalize().y.max(b.normalize().y), a.normalize().y.min(b.normalize().y));
                let y0 = if top.asin() > std::f32::consts::FRAC_PI_2 - pole { 0 } else { (ya.min(yb) - margin).floor().max(0.0) as usize };
                let y1 = if bottom.asin() < -std::f32::consts::FRAC_PI_2 + pole { h - 1 } else { ((ya.max(yb) + margin).ceil().max(0.0) as usize).min(h - 1) };
                let span = ((x1 - x0).max(0) as usize).min(w - 1);
                pieces.push(Piece { a, b, line: i as u32, y0: y0.min(y1), y1, x0: x0.rem_euclid(w as i64) as usize, span });
            }
        }
        let mut by_row: Vec<Vec<u32>> = vec![Vec::new(); h];
        for (k, p) in pieces.iter().enumerate() {
            for row in &mut by_row[p.y0..=p.y1] {
                row.push(k as u32);
            }
        }
        let rows: Vec<usize> = (0..h).filter(|&y| !by_row[y].is_empty()).collect();
        let done: Vec<OnceLock<(Vec<(usize, Vec3f, f32)>, [u64; 3])>> = rows.iter().map(|_| OnceLock::new()).collect();
        let one = |i: usize| self.lines_row(rows[i], &by_row[rows[i]], &pieces);
        run(rows.len(), &|i| {
            if !cancelled() {
                let _ = done[i].set(one(i));
            }
        });
        if cancelled() {
            return None;
        }
        let mut out = Vec::with_capacity(rows.len());
        for (i, &y) in rows.iter().enumerate() {
            // (a row a worker skipped though nothing was cancelled: drawn here)
            let (row, counts) = match done[i].get() {
                Some(r) => r.clone(),
                None => one(i),
            };
            stats.line_texels += counts[0] as usize;
            stats.line_covered += counts[1] as usize;
            stats.line_tests += counts[2];
            out.push((y, row));
        }
        Some(out)
    }

    /// Row `y`'s texels the pieces `cand` may touch: (column, light, share covered) where a line covers some of it, and
    /// (texels looked at, texels covered, pieces tested).
    fn lines_row(&self, y: usize, cand: &[u32], pieces: &[Piece]) -> (Vec<(usize, Vec3f, f32)>, [u64; 3]) {
        let (w, h) = (self.map.width, self.map.height);
        let lines = self.scene.lines();
        let mut counts = [0u64; 3];
        // the columns the row's pieces span, merged (each texel looked at once)
        let mut spans: Vec<(usize, usize)> = Vec::with_capacity(cand.len() + 1);
        for &k in cand {
            let p = &pieces[k as usize];
            let end = p.x0 + p.span;
            if end >= w {
                spans.push((p.x0, w - 1));
                spans.push((0, end - w));
            } else {
                spans.push((p.x0, end));
            }
        }
        spans.sort_unstable();
        let mut merged: Vec<(usize, usize)> = Vec::new();
        for (a, b) in spans {
            match merged.last_mut() {
                Some(last) if a <= last.1 + 1 => last.1 = last.1.max(b),
                _ => merged.push((a, b)),
            }
        }
        let mut out = Vec::new();
        let mut seen: Vec<Seen> = Vec::new();
        for (x0, x1) in merged {
            for x in x0..=x1 {
                counts[0] += 1;
                let d = rotate(vec(ibl::equirect_uv_to_dir([(x as f32 + 0.5) / w as f32, (y as f32 + 0.5) / h as f32])), -self.light.rotation_deg);
                let cos_el = (1.0 - d.y * d.y).max(0.0).sqrt();
                // the texel's own directions on the sky: east (its width, cos_el texels) and north (a texel)
                let east = if cos_el > 1.0e-5 { vec3f(-d.z, 0.0, d.x) * (1.0 / cos_el) } else { vec3f(1.0, 0.0, 0.0) };
                let north = Vec3f::cross(d, east);
                seen.clear();
                for &k in cand {
                    let p = &pieces[k as usize];
                    if (x + w - p.x0) % w > p.span {
                        continue;
                    }
                    counts[2] += 1;
                    let line = &lines[p.line as usize];
                    let u = p.b - p.a;
                    // the piece's point nearest the look, and how far off the look it lies in angle
                    let (bu, cu) = (d.dot(u), u.dot(u));
                    let denom = cu - bu * bu;
                    let s = if denom > 1.0e-9 * cu { ((bu * d.dot(p.a) - u.dot(p.a)) / denom).clamp(0.0, 1.0) } else { 0.0 };
                    let q = p.a + u * s;
                    let r = q.length();
                    let along = q.dot(d);
                    if !(along > 0.0 && r > 1.0e-3) {
                        continue;
                    }
                    let off = (q - d * along).length() / r;
                    // the texel's extent across the line: its width east times the line's run north on the sky, its
                    // height times the run east
                    let run = u * (1.0 / cu.sqrt());
                    let (te, tn) = (run.dot(east).abs(), run.dot(north).abs());
                    let tt = (te * te + tn * tn).sqrt();
                    let px = if tt > 1.0e-6 { self.texel * (cos_el * tn + te) / tt } else { self.texel };
                    // the area-keeping coverage (kit.rs): a line thinner than the texel spreads over it, its share
                    // its width over the texel's
                    let half = 0.5 * line.wide / r;
                    let half2 = half.max(0.5 * px);
                    let cover = ((half2 - off) / px + 0.5).clamp(0.0, 1.0) * (half / half2).min(1.0);
                    if !(cover > 0.0) {
                        continue;
                    }
                    let one = Seen { id: line.id, cover, r, q, run, line: p.line };
                    match seen.iter_mut().find(|s| s.id == line.id) {
                        Some(s) => {
                            if cover > s.cover {
                                *s = one;
                            }
                        }
                        None => seen.push(one),
                    }
                }
                if seen.is_empty() {
                    continue;
                }
                // what stands nearer: the ground, the floor's casters, and the meshes by the share of the texel they
                // cover in front of the nearest line
                let nearest = seen.iter().map(|s| s.r).fold(f32::INFINITY, f32::min);
                if self.to_ground(Vec3f::default(), d) < nearest * 0.999 || (self.light.behind)(d) < nearest || (self.light.nearer)(d, nearest) {
                    continue;
                }
                let front = self.mesh_front(x, y, nearest);
                if front >= 1.0 {
                    continue;
                }
                let (mut sum, mut weight, mut clear) = (Vec3f::default(), 0.0f32, 1.0f32);
                for s in &seen {
                    sum += self.line_light(&lines[s.line as usize], d, s.q, s.run, s.r) * s.cover;
                    weight += s.cover;
                    clear *= 1.0 - s.cover;
                }
                let cover = (1.0 - clear) * (1.0 - front) * (1.0 - (self.light.hides)(d, nearest));
                if cover > 0.0 && weight > 0.0 {
                    counts[1] += 1;
                    out.push((x, sum * (1.0 / weight), cover));
                }
            }
        }
        (out, counts)
    }

    /// The share of texel (x, y) the meshes cover nearer than `t` metres: a 4 x 4 grid of looks.
    fn mesh_front(&self, x: usize, y: usize, t: f32) -> f32 {
        if self.scene.instances().is_empty() {
            return 0.0;
        }
        let (w, h) = (self.map.width, self.map.height);
        let mut hits = 0;
        for j in 0..4 {
            for i in 0..4 {
                let uv = [(x as f32 + (i as f32 + 0.5) / 4.0) / w as f32, (y as f32 + (j as f32 + 0.5) / 4.0) / h as f32];
                let d = rotate(vec(ibl::equirect_uv_to_dir(uv)), -self.light.rotation_deg);
                if self.scene.hit(Vec3f::default(), d, t).is_some() {
                    hits += 1;
                }
            }
        }
        hits as f32 / 16.0
    }

    /// A thin line's light at `q` (`r` metres along the look `d`), `run` its direction (unit): a round bar's seen side,
    /// lit by the key over its lit part's mean (shadowed by the meshes and the floor's casters) and by the sky's moments
    /// over the half the camera sees, seen through the air.
    fn line_light(&self, line: &super::mesh_scene::ThinLine, d: Vec3f, q: Vec3f, run: Vec3f, r: f32) -> Vec3f {
        let v = -d;
        // the seen side's mean normal: the view square to the bar
        let vp = v - run * v.dot(run);
        let seen = if vp.length() > 1.0e-5 { vp.normalize() } else { v };
        let at = super::mesh_scene::SurfacePoint { p: q, local: q, n: seen, face: seen, material: line.material, params: [line.params[0], line.params[1], 0.0, 0.0], seed: line.seed, footprint: self.texel * r, axes: super::mesh_scene::UNTURNED };
        let surf = self.scene.surface(&at);
        let quarter = std::f32::consts::FRAC_PI_4;
        let mut e = Vec3f::default();
        if let Some((k, ek)) = self.light.key {
            let kp = k - run * k.dot(run);
            let kl = kp.length();
            if kl > 1.0e-5 {
                // the mean over the seen width of a round bar's cosine to the key: |k across| ((pi - psi) cos psi + sin psi) / 4,
                // psi the angle between the key and the view across the bar
                let psi = (kp.dot(seen) / kl).clamp(-1.0, 1.0).acos();
                let mean = kl * ((std::f32::consts::PI - psi) * psi.cos() + psi.sin()) * 0.25;
                let from = q + k * (line.wide * 1.5 + 1.0e-3);
                if mean > 0.0 && !self.scene.blocks(from, k, f32::INFINITY) && !(self.light.blocked)(from, k) {
                    e += ek * mean;
                }
            }
        }
        // the light from all round over the seen half (the half's mean normal is pi/4 of `seen`)
        let n = rotate(seen, self.light.rotation_deg);
        let sky = self.m0 * 0.25 + (self.m[0] * n.x + self.m[1] * n.y + self.m[2] * n.z) * (0.5 * quarter);
        e += vec3f(sky.x.max(0.0), sky.y.max(0.0), sky.z.max(0.0)) + (self.light.lamps)(q, seen) * quarter;
        let lit = vec3f(surf.albedo.x * e.x, surf.albedo.y * e.y, surf.albedo.z * e.z) * (1.0 / std::f32::consts::PI);
        through_air(lit, d, r, self.light)
    }
}

/// One level of the a-trous filter over the traced tiles' bounce light (`step` texels between its taps), a tile a job
/// of `run`: each texel the weighted mean of its 5 x 5 taps, weighted by the B3 spline, its normal's agreement, its
/// depth against the depth's slope there and its light against the spread its variance allows. A tap outside the
/// traced tiles or uncovered is left out. None when cancelled.
#[allow(clippy::too_many_arguments)]
fn filter_level(tex: &[Texel], tiles: &Tiles, w: usize, h: usize, step: usize, run: &dyn Fn(usize, &(dyn Fn(usize) + Sync)), cancelled: &(dyn Fn() -> bool + Sync)) -> Option<Vec<Texel>> {
    let kern = [1.0 / 16.0, 1.0 / 4.0, 3.0 / 8.0, 1.0 / 4.0, 1.0 / 16.0];
    let lumi = |c: [f32; 3]| 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
    let covered = |x: i64, y: i64| tiles.at(x, y, w, h).filter(|&q| tex[q].cover > 0.0);
    let one_tile = |k: usize| -> Vec<Texel> {
        let (tx, ty, _) = tiles.traced[k];
        let mut out = tex[k * TILE * TILE..(k + 1) * TILE * TILE].to_vec();
        for j in 0..TILE {
            for i in 0..TILE {
                let (x, y) = ((tx * TILE + i) as i64, (ty * TILE + j) as i64);
                let c = k * TILE * TILE + j * TILE + i;
                if !(tex[c].cover > 0.0) {
                    continue;
                }
                let zc = tex[c].depth;
                let dep = |x: i64, y: i64| covered(x, y).map_or(zc, |q| tex[q].depth);
                let gzx = (0.5 * (dep(x + 1, y) - dep(x - 1, y)).abs()).min((dep(x + 1, y) - zc).abs()).min((zc - dep(x - 1, y)).abs());
                let gzy = (0.5 * (dep(x, y + 1) - dep(x, y - 1)).abs()).min((dep(x, y + 1) - zc).abs()).min((zc - dep(x, y - 1)).abs());
                let lc = lumi(tex[c].indirect);
                let (mut vs, mut ws) = (0.0f32, 0.0f32);
                for dy in -1..=1i64 {
                    for dx in -1..=1i64 {
                        let q = covered(x + dx, y + dy).unwrap_or(c);
                        let kk = (if dx == 0 { 2.0 } else { 1.0 }) * (if dy == 0 { 2.0 } else { 1.0 });
                        vs += tex[q].var * kk;
                        ws += kk;
                    }
                }
                let sl = SIG_L * (vs / ws).max(0.0).sqrt() + 1.0e-4 + 0.01 * lc;
                let nc = tex[c].normal;
                let (mut acc, mut wsum, mut vsum) = ([0.0f32; 3], 0.0f32, 0.0f32);
                for jj in -2..=2i64 {
                    for ii in -2..=2i64 {
                        let Some(q) = covered(x + ii * step as i64, y + jj * step as i64) else { continue };
                        let kk = kern[(ii + 2) as usize] * kern[(jj + 2) as usize];
                        let nq = tex[q].normal;
                        let wn = (nc[0] * nq[0] + nc[1] * nq[1] + nc[2] * nq[2]).max(0.0).powf(SIG_N);
                        let dz = (tex[q].depth - zc).abs();
                        let wz = (-dz / (SIG_Z * (gzx * (ii * step as i64).abs() as f32 + gzy * (jj * step as i64).abs() as f32) + 2.0e-3 * zc + 1.0e-4)).exp();
                        let wl = (-(lumi(tex[q].indirect) - lc).abs() / sl).exp();
                        let wt = kk * wn * wz * wl;
                        for ch in 0..3 {
                            acc[ch] += wt * tex[q].indirect[ch];
                        }
                        wsum += wt;
                        vsum += wt * wt * tex[q].var;
                    }
                }
                if wsum > 0.0 {
                    out[j * TILE + i].indirect = [acc[0] / wsum, acc[1] / wsum, acc[2] / wsum];
                    out[j * TILE + i].var = vsum / (wsum * wsum);
                }
            }
        }
        out
    };
    let done: Vec<OnceLock<Vec<Texel>>> = tiles.traced.iter().map(|_| OnceLock::new()).collect();
    run(tiles.traced.len(), &|k| {
        if !cancelled() {
            let _ = done[k].set(one_tile(k));
        }
    });
    if cancelled() {
        return None;
    }
    let mut out = Vec::with_capacity(tex.len());
    for (k, one) in done.iter().enumerate() {
        match one.get() {
            Some(t) => out.extend_from_slice(t),
            None => out.extend(one_tile(k)),
        }
    }
    Some(out)
}
