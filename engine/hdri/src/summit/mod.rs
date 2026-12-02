//! The summit with the ruin: the stones proof ported onto the mesh carrier as one prop shape, "summit ruin": the
//! bedrock top as a ground mesh round the viewer (bedrock.rs), the materials per hit (rock.rs), the chapel's
//! rubble walls (chapel.rs), the fallen and loose stone (stones.rs), the growth (growth.rs, its plants bush.rs forms)
//! and the old snow (snow.rs), all made from seeds when the scene is built; nothing is shipped but this code.
//!
//! Why the bedrock is a mesh and not the Mountain kind's marched floor (the plan's gate, reported): the proof's look
//! rests on its light transport, the key's disc rays unfiltered and a filtered bounce between the rock, the walls, the
//! stones and the plants (the shade "full of light", U1); the floor's march lights its relief by the floor's own model
//! and takes nothing back from the meshes standing on it, so a wall's sunlit face could not light the rock in its
//! shade and the stones' contact shade would come from the floor's sun maps alone. The mesh carrier's pass already does
//! what the proof's renderer did, so the ground goes onto it as the proof had it (a polar mesh round the eye), and the
//! Mountain kind's floor draws only what lies past it (the flank, the valley).
use makepad_draw::*;
use std::sync::Arc;

pub mod noise;
pub mod bedrock;
pub mod rock;
pub mod stones;
pub mod chapel;
pub mod fall;
pub mod growth;
pub mod snow;
pub mod apron;

use super::mesh_scene::{Instance, Prototype, Surface, SurfacePoint, VertexAttr};
use bedrock::Field;
use noise::{fbm, smooth, vnoise};

/// The materials the summit's meshes are marked with (`surface`); after the yacht's (yacht/mod.rs).
pub const BEDROCK: u8 = 52;
pub const LOOSE: u8 = 53;
pub const WALL: u8 = 54;
pub const LIME: u8 = 55;
pub const SOIL: u8 = 56;
pub const SNOW: u8 = 57;
pub const LAST: u8 = 63;

/// The viewer's eye over the rock at its feet (metres).
pub const EYE_OVER_ROCK_M: f32 = 1.7;
/// How far under the floor's flat ground (-eye) the summit's meshes reach (metres): the plateau's edge falls past 42 m,
/// and a look runs on past the flat ground to it (`FloorModel::relief_below_m`).
pub const RELIEF_BELOW_M: f32 = 60.0;

/// A summit: its prototypes (numbered from the first it was given), its instances, and its fields (what its surfaces
/// read: the bedrock's smooth fields).
pub struct Summit {
    pub prototypes: Vec<Prototype>,
    pub instances: Vec<Instance>,
    pub field: Arc<Field>,
}

/// The summit with the ruin round the viewer, its ground's frame lifted so the eye stands EYE_OVER_ROCK_M over the rock
/// at its feet (the camera is the map's origin); its prototypes numbered from `first_prototype`, made over `run`'s
/// workers. None once `cancelled`.
pub fn build(seed: u32, first_prototype: u32, run: &dyn Fn(usize, &(dyn Fn(usize) + Sync)), cancelled: &dyn Fn() -> bool) -> Option<Summit> {
    let started = std::time::Instant::now();
    let mut field = Field::build(run);
    if cancelled() {
        return None;
    }
    field.lift = -(field.ground(0.0, 0.0) + EYE_OVER_ROCK_M);
    let lift = vec3f(0.0, field.lift, 0.0);
    // the loose stones' libraries (debris6 `library6`): boulders, cobbles, pebbles, gravel
    let classes: [(usize, u32); 4] = [(6, 4), (16, 3), (30, 2), (24, 1)];
    let total: usize = classes.iter().map(|c| c.0).sum();
    let slots: Vec<std::sync::Mutex<Option<stones::Stone>>> = (0..total).map(|_| std::sync::Mutex::new(None)).collect();
    run(total, &|i| {
        let (mut c, mut k) = (0, i);
        while k >= classes[c].0 {
            k -= classes[c].0;
            c += 1;
        }
        let mut r = noise::Rng::new(seed as u64 * 977 + i as u64 * 31 + 5);
        let s = if c >= 2 {
            stones::frac_stone(&mut r, None, classes[c].1.min(2), (0.35, 0.6), &stones::Cut { ncrack: Some(0), ..stones::Cut::default() })
        } else {
            let kind = [stones::Kind::Block, stones::Kind::Block, stones::Kind::Slab, stones::Kind::Wedge][r.int(0, 4) as usize];
            stones::frac_stone(&mut r, Some(kind), classes[c].1, (0.45, 0.75), &stones::Cut::default())
        };
        if let Ok(mut slot) = slots[i].lock() {
            *slot = Some(s);
        }
    });
    let mut made: Vec<stones::Stone> = slots.into_iter().map(|s| s.into_inner().ok().flatten().expect("made")).collect();
    let mut libs = Vec::new();
    for c in classes.iter() {
        let rest = made.split_off(c.0);
        libs.push(stones::Library::new(std::mem::replace(&mut made, rest)));
    }
    // the prototypes' order: the ground, the apron, the libraries' stones, the chapel's, the snow, the plants
    let mut firsts = [0u32; 4];
    let mut next = first_prototype + 2;
    for (c, lib) in libs.iter().enumerate() {
        firsts[c] = next;
        next += lib.stones.len() as u32;
    }
    if cancelled() {
        return None;
    }
    // the chapel
    let wall_libs = chapel::libs(seed, run);
    let wall_first = next;
    let (ch, wall_protos, wall_insts) = chapel::build(&field, &wall_libs, seed, wall_first, lift, (&libs[2], firsts[2]), WALL, LIME);
    log!("hdri summit: the chapel in {} ms", started.elapsed().as_millis());
    // the heap along its walls, laid over what things stand on
    let heap = apron::Apron::new(&ch);
    field.lay_apron(&|x, z| heap.height(x, z), apron::PAD);
    // the ground and the heap's mesh
    let ground = ground_prototype(&field, run);
    let heap_mesh = apron::mesh(&field, &heap, SOIL, run);
    if cancelled() {
        return None;
    }
    let mut prototypes: Vec<Prototype> = vec![ground, heap_mesh];
    let mut instances = vec![Instance::standing(first_prototype, lift, 0.0, 0.0, 0.0, 1.0, 1), Instance::standing(first_prototype + 1, lift, 0.0, 0.0, 0.0, 1.0, 3)];
    log!("hdri summit: the ground, its fields and the apron in {} ms", started.elapsed().as_millis());
    for lib in libs.iter() {
        for s in &lib.stones {
            prototypes.push(stones::prototype(s, LOOSE, 0.004));
        }
    }
    prototypes.extend(wall_protos);
    instances.extend(wall_insts);
    // the fallen stone round and in the chapel, then the summit's own loose stone
    let mut occupied = Vec::new();
    fall::fall(&field, &ch, &libs, &firsts, lift, seed, &mut instances, &mut occupied);
    let avoid = |x: f32, z: f32, r: f32| (x * x + z * z) < 0.36 || ch.in_walls(x, z, r + 0.3) || ch.inside(x, z) || fall::in_snow(x, z, r);
    let lib_refs = [(&libs[0], firsts[0]), (&libs[1], firsts[1]), (&libs[2], firsts[2]), (&libs[3], firsts[3])];
    stones::scatter(&field, &lib_refs, lift, &avoid, seed, &mut instances, &mut occupied);
    log!("hdri summit: the fallen and loose stone in {} ms", started.elapsed().as_millis());
    if cancelled() {
        return None;
    }
    // the old snow in its hollows
    instances.push(Instance::standing(first_prototype + prototypes.len() as u32, lift, 0.0, 0.0, 0.0, 1.0, 2));
    prototypes.push(snow::patches(&field, 130.0, SNOW));
    // what grows (bush.rs's alpine forms)
    let plants_first = first_prototype + prototypes.len() as u32;
    prototypes.extend(growth::prototypes(seed, run));
    if cancelled() {
        return None;
    }
    log!("hdri summit: the plants' prototypes in {} ms", started.elapsed().as_millis());
    growth::grow_layers(&field, &ch, plants_first, lift, seed, &avoid, &occupied, &mut instances);
    growth::grow(&field, &ch, plants_first, lift, seed, &avoid, &occupied, &mut instances);
    log!("hdri summit: {} prototypes, {} instances in {} ms", prototypes.len(), instances.len(), started.elapsed().as_millis());
    Some(Summit { prototypes, instances, field: Arc::new(field) })
}

/// The ground mesh as a prototype in the summit's frame: each vertex marked BEDROCK with [joint distance, freshness,
/// pan, lichen potential], its normal the mesh's.
fn ground_prototype(field: &Field, run: &dyn Fn(usize, &(dyn Fn(usize) + Sync))) -> Prototype {
    let (points, rocks, indices) = bedrock::ground_mesh(field, run);
    let normals = vertex_normals(&points, &indices);
    let attrs: Vec<VertexAttr> = points
        .iter()
        .zip(&rocks)
        .zip(&normals)
        .map(|((p, (rock, fill, cav)), n)| {
            let (_, pot) = bedrock::body_colour(*p, *n, rock, field.crest(p.x, p.z), *cav, field.wetness(p.x, p.z), *fill);
            VertexAttr { material: BEDROCK, params: [rock.jd, rock.fresh, rock.basin, pot] }
        })
        .collect();
    Prototype::new(points, normals, attrs, indices, 0.004)
}

/// Area-weighted vertex normals.
pub fn vertex_normals(points: &[Vec3f], indices: &[u32]) -> Vec<Vec3f> {
    let mut n = vec![Vec3f::default(); points.len()];
    for t in indices.chunks(3) {
        let (a, b, c) = (points[t[0] as usize], points[t[1] as usize], points[t[2] as usize]);
        let f = Vec3f::cross(b - a, c - a);
        for &k in t {
            n[k as usize] += f;
        }
    }
    n.into_iter().map(|v| if v.length() > 0.0 { v.normalize() } else { vec3f(0.0, 1.0, 0.0) }).collect()
}

/// The summit's surfaces at a hit; `field` the bedrock's fields (None: the plain means, for a prototype's build).
pub fn surface(field: Option<&Field>, at: &SurfacePoint) -> Surface {
    let p = at.local;
    let n = at.n;
    let foot = at.footprint.max(1.0e-4);
    let seed = 0;
    let shade = match at.material {
        BEDROCK => {
            let q = at.params;
            let (cav, wet, crest, fill) = match field {
                Some(f) => (f.cavity(p.x, p.z), f.wetness(p.x, p.z), f.crest(p.x, p.z), f.soil(p.x, p.z)),
                None => (0.0, 0.0, 0.0, 0.0),
            };
            // the soil pockets: chosen per hit from the soil's depth, wandered by a noise (core14's per-hit choice)
            let share = smooth(0.008, 0.04, fill);
            let sv = share + 0.32 * fbm(p.x, p.y, p.z, 9.0, 3, 515) + 0.12 * vnoise(p.x * 45.0, p.y * 45.0, p.z * 45.0, 516);
            if sv > 0.5 {
                rock::soil_clods(p, n, cav, 0.0, 0.0, foot, seed, true)
            } else {
                let r = bedrock::Rock {
                    h: 0.0,
                    jd: q[0],
                    tone: 0.5 * fbm(p.x, 0.0, p.z, 0.25, 2, 309),
                    fresh: q[1],
                    basin: q[2],
                    pillow: smooth(0.12, 0.38, fbm(p.x + 40.0, 0.0, p.z, 0.06, 2, 520)),
                    shoulder: 0.0,
                    dex: 9.0,
                };
                let (body, _) = bedrock::body_colour(p, n, &r, crest, cav, (wet + 0.7 * q[2]).clamp(0.0, 1.0), fill);
                rock::bedrock(p, n, body, cav, q[0], q[3], foot, seed)
            }
        }
        LOOSE | WALL => {
            // (the stones are instances: their point in the summit's frame from the map's, their footprint in metres
            // from the size their seed carries)
            let lift = field.map_or(0.0, |f| f.lift);
            let q = at.p - vec3f(0.0, lift, 0.0);
            let foot = (at.footprint * stones::seed_size(at.seed).max(0.01)).max(1.0e-4);
            let sseed = (at.seed & 0xF_FFFF) as i32;
            let cav = (-at.params[0] * 8.0).clamp(0.0, 1.0);
            if at.material == LOOSE {
                // (the pieces under 5 cm across carry no crusts)
                let size = stones::seed_size(at.seed);
                rock::loose_stone(q, n, cav, sseed, foot, seed, smooth(0.02, 0.04, size))
            } else {
                let jd = field.map_or(1.0, |f| (q.y - f.ground(q.x, q.z)).max(0.0));
                rock::wall_stone(q, n, sseed, 1.0, cav, 0.25, jd, foot, seed)
            }
        }
        SOIL => {
            // the heap along the walls (apron.rs): [crack share, turf share, heap height]
            let lift = field.map_or(0.0, |f| f.lift);
            let q = at.p - vec3f(0.0, lift, 0.0);
            let cav = field.map_or(0.0, |f| f.cavity(q.x, q.z));
            rock::soil_clods(q, n, cav, at.params[0], at.params[1], foot, seed, false)
        }
        SNOW => {
            let lift = field.map_or(0.0, |f| f.lift);
            let q = at.p - vec3f(0.0, lift, 0.0);
            rock::snow(q, n, at.params[1], at.params[2], foot, seed)
        }
        LIME => {
            let lift = field.map_or(0.0, |f| f.lift);
            let q = at.p - vec3f(0.0, lift, 0.0);
            rock::lime(q, n, vec3f(0.285, 0.262, 0.220), at.params[0], at.params[1], at.params[2], foot, seed)
        }
        _ => rock::Shade { albedo: Vec3f::all(0.2), normal: n, rel: 1.0 },
    };
    // (the relief's darkening of the shade, the proof's factor on the indirect light, taken half into the albedo)
    let albedo = shade.albedo * (0.5 + 0.5 * shade.rel.clamp(0.0, 1.25));
    let (rough, specular) = if at.material == SNOW { (0.6, 0.02) } else { (0.85, 0.03) };
    Surface { albedo, normal: shade.normal, rough, specular, translucent: Vec3f::default() }
}
