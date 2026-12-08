//! The things standing on a floor's ground as meshes (`FloorParams::props`): each item a shape made in code
//! (mesh_build.rs), set down at its foot on the ground (`floor::ground_y_at`: the plane at -eye, a dune's sand) as an instance of a mesh scene
//! (mesh_scene.rs). The shapes are the plain ones the carrier is proved with (a concrete box, a lattice tower of thin
//! steel bars and a red ball), the power pylon with its line (power.rs: the towers near the camera as meshes, the
//! far ones and every wire as thin lines), and a strand's: a group of coconut palms (palm.rs), a coastal bush
//! (bush.rs) and a beach's litter (beach_litter.rs). The scene is built once per change of the items, of what the
//! ground under them is (`floor::ground_key`) or of where a palm group's palms stand (they follow the sun, but for a
//! drag's held steps, which keep the scene they found), and kept for every bake that asks for the same; its built
//! prototypes (their hierarchies and leaf grids, nearly all of a build) are shared with the other scenes alive, so a
//! scene built again for palms that moved builds only what is new.
use makepad_draw::*;
use makepad_draw::makepad_micro_serde::SerJson;
use std::sync::{Arc, Mutex, Weak};

use super::mesh_build::Builder;
use super::mesh_scene::{Instance, MeshScene, Prototype, Surface, SurfacePoint};
use super::noise::value3;
use super::params::{FloorParams, PROP_SHAPE_NAMES};
use super::beach_litter;
use super::bush;
use super::palm;
use super::power;
use super::yacht;

/// The materials the shapes are marked with (their surfaces: `surface`).
const CONCRETE: u8 = 0;
const STEEL: u8 = 1;
const PAINT: u8 = 2;

/// The scenes built last, by what each was built from (the items' JSON, the ground they stand on and where the palms
/// stand), the newest last: a map's bakes ask for the same one again and again, and a preview, an export and a preset's
/// thumbnail may ask in turn.
static LAST: Mutex<Vec<(String, Arc<MeshScene>)>> = Mutex::new(Vec::new());
/// How many scenes are kept (the oldest is let go first).
const KEPT: usize = 4;
/// The built prototypes the scenes still alive hold, by what each was made from (`Prototype::made_key`): a scene built
/// again because its palms moved with the sun (or with an item added beside the same ones) takes those instead of
/// building their hierarchies and leaf grids again, and the kept scenes share them. Held weakly: a prototype goes with
/// the last scene that holds it.
static BUILT: Mutex<Vec<((u64, u64), Weak<Prototype>)>> = Mutex::new(Vec::new());

/// The scene of `floor`'s props, its hierarchies built over `run`'s workers; None when it has none or once `cancelled`
/// (a cancelled build is not kept). Built outside the cache's lock (only the look-up and the store take it). A `held`
/// bake (a drag's step) takes the newest kept scene of the same items on the same ground wherever its palms stand: a
/// drag of the sun keeps the palms where they stood (each step would build the whole scene again as they follow it),
/// and the release lays them out for its sun.
pub fn scene_for(floor: &FloorParams, sun: Vec3f, held: bool, run: &dyn Fn(usize, &(dyn Fn(usize) + Sync)), cancelled: &dyn Fn() -> bool) -> Option<Arc<MeshScene>> {
    let props = floor.props.as_ref().filter(|props| !props.items.is_empty())?;
    // (what `ground_y_at` reads of the floor, made once: a dune field's twin, a beach's shore)
    let ground_at = super::floor::ground_y_fn(floor);
    let ground = |x: f32, z: f32| ground_at(x, z);
    // On a Beach the shore's things (palms, bush, litter) are laid out as if the beach ran straight and rolled onto the
    // island's curved shore (`BeachShore::rolled`), each kind keeping to its line as that wanders: the palms and the
    // bush to the vegetation line, the litter to the fresh wrack line; so the ground they are laid out on is the beach
    // unrolled, and what they stand on there is where they stand.
    let shore = (floor.kind() == super::params::FloorKind::Beach).then(|| super::floor::BeachShore::new(floor));
    let rolled = |shape: &str, x: f32, z: f32| -> Option<(f32, f32, [f32; 2])> {
        let shore = shore.as_ref()?;
        match shape {
            "palms" | "bush" => Some(shore.rolled(x, z, &|a| shore.vegetation_line(a))),
            "beach litter" => Some(shore.rolled(x, z, &|a| shore.wrack_lines(a)[0])),
            _ => None,
        }
    };
    let laid = |shape: &str, x: f32, z: f32| match rolled(shape, x, z) {
        Some((x, z, _)) => ground(x, z),
        None => ground(x, z),
    };
    let foot_of = |item: &super::params::PropItem| vec3f(item.east_m, laid(&item.shape, item.east_m, -item.north_m), -item.north_m);
    // (a group of palms keeps the sun's line from the eye open, so where its palms stand follows the sun: laid out
    // first, it is part of what the scene is built from, and a sun that moves no palm builds nothing again)
    let layouts: Vec<Option<palm::Layout>> = props
        .items
        .iter()
        .map(|item| (item.shape == "palms").then(|| palm::layout(item.seed.unwrap_or(0), item.count.unwrap_or(12) as usize, item.length_m.unwrap_or(40.0), foot_of(item), item.turn_deg.unwrap_or(0.0).to_radians(), Some(sun), &|x, z| laid("palms", x, z))))
        .collect();
    let placed: String = layouts.iter().flatten().map(palm::Layout::key).collect();
    // (the ground the feet stand on: what `ground_y_at` reads of the floor)
    let items = format!("{}|{}|{}", props.serialize_json(), super::floor::ground_key(floor), if floor.yacht_roof_lamps() { "roof lamps|" } else { "" });
    let key = format!("{items}{placed}");
    {
        let mut kept = LAST.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let found = kept.iter().position(|(built, _)| *built == key).or_else(|| if held { kept.iter().rposition(|(built, _)| built.starts_with(&items)) } else { None });
        if let Some(at) = found {
            let found = kept.remove(at);
            let scene = found.1.clone();
            kept.push(found);
            let older = older_covers(&kept);
            drop(kept);
            drop(older);
            return Some(scene);
        }
    }
    let started = std::time::Instant::now();
    let mut prototypes = shapes();
    let mut instances: Vec<Instance> = Vec::new();
    let mut lines = Vec::new();
    let mut next_id = 0u32;
    // (the summit's fields, which its surfaces read: summit/mod.rs)
    let mut summit_field: Option<Arc<super::summit::bedrock::Field>> = None;
    for (item, layout) in props.items.iter().zip(layouts) {
        let shape = PROP_SHAPE_NAMES.iter().position(|name| *name == item.shape).unwrap_or(0);
        let foot = foot_of(item);
        let turn = item.turn_deg.unwrap_or(0.0).to_radians();
        let seed = item.seed.unwrap_or(0);
        match PROP_SHAPE_NAMES[shape] {
            "pylon" | "tension pylon" => {
                let line = power::pylon_line(seed, item.height_m, PROP_SHAPE_NAMES[shape] == "tension pylon", foot, turn, &ground, prototypes.len() as u32, &mut next_id);
                prototypes.extend(line.prototypes);
                instances.extend(line.instances);
                lines.extend(line.lines);
            }
            "palms" => {
                let group = palm::group(layout?, prototypes.len() as u32, run, cancelled)?;
                prototypes.extend(group.prototypes);
                let (placed, tops) = on_shore(shore.as_ref(), group.instances, group.tops, &|x, z| rolled("palms", x, z));
                let feet: Vec<Vec3f> = placed.iter().map(|i| i.foot).collect();
                instances.extend(placed);
                // what falls from them: husks under their crowns, a frond now and then (where they stand)
                let fallen = beach_litter::under_palms(seed, &feet, &tops, &ground, prototypes.len() as u32, run, cancelled)?;
                prototypes.extend(fallen.prototypes);
                instances.extend(on_shore(shore.as_ref(), fallen.instances, Vec::new(), &|_, _| None).0);
            }
            "bush" => {
                let wall = bush::wall(seed, item.length_m.unwrap_or(40.0), foot, turn, &|x, z| laid("bush", x, z), prototypes.len() as u32, run, cancelled)?;
                prototypes.extend(wall.prototypes);
                instances.extend(on_shore(shore.as_ref(), wall.instances, Vec::new(), &|x, z| rolled("bush", x, z)).0);
            }
            "beach litter" => {
                let strand = beach_litter::strand(seed, item.count.unwrap_or(40) as usize, item.length_m.unwrap_or(40.0), foot, turn, &|x, z| laid("beach litter", x, z), prototypes.len() as u32, run, cancelled)?;
                prototypes.extend(strand.prototypes);
                instances.extend(on_shore(shore.as_ref(), strand.instances, Vec::new(), &|x, z| rolled("beach litter", x, z)).0);
            }
            "summit ruin" => {
                let made = super::summit::build(seed, prototypes.len() as u32, run, cancelled)?;
                prototypes.extend(made.prototypes);
                instances.extend(made.instances);
                summit_field = Some(made.field);
            }
            "yacht aft deck" => {
                instances.push(Instance::standing(prototypes.len() as u32, foot, turn, 0.0, 0.0, 1.0, seed));
                prototypes.push(yacht::aft_deck_prototype());
            }
            "yacht foredeck" => {
                instances.push(Instance::standing(prototypes.len() as u32, foot, turn, 0.0, 0.0, 1.0, seed));
                prototypes.push(yacht::fore::fore_deck_prototype());
                // (its roof lamps' fittings, while they are switched on)
                if floor.yacht_roof_lamps() {
                    instances.push(Instance::standing(prototypes.len() as u32, foot, turn, 0.0, 0.0, 1.0, seed));
                    prototypes.push(yacht::fore::roof_lamps_prototype());
                }
            }
            _ => instances.push(Instance::standing(shape as u32, foot, turn, 0.0, 0.0, item.scale.unwrap_or(1.0), seed)),
        }
    }
    // (the ground it stands on, which its shadows and the sky it hides are found on: what `ground_y_at` reads of the
    // floor, all of it in the scene's key)
    let (prototypes, fresh) = built(prototypes, run, cancelled)?;
    let surfaces: Arc<super::mesh_scene::SurfaceFn> = match summit_field {
        Some(field) => Arc::new(move |at: &SurfacePoint| if (super::summit::BEDROCK..=super::summit::LAST).contains(&at.material) { super::summit::surface(Some(&field), at) } else { surface(at) }),
        None => Arc::new(surface),
    };
    let scene = Arc::new(MeshScene::of_built(prototypes, instances, surfaces, run, cancelled)?.with_lines(lines).with_ground(super::floor::ground_y_fn(floor)));
    // (the scene let go is dropped after the lock: a palm grove's is a few hundred megabytes)
    let gone = {
        let mut kept = LAST.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        kept.retain(|(built, _)| *built != key);
        let gone = if kept.len() >= KEPT { Some(kept.remove(0)) } else { None };
        kept.push((key, scene.clone()));
        (gone, older_covers(&kept))
    };
    drop(gone);
    log!("hdri props: a scene of {} prototypes ({} built, the others already built), {} instances, {} triangles, in {} ms", scene.prototypes().len(), fresh, scene.instances().len(), scene.triangles(), started.elapsed().as_millis());
    Some(scene)
}

/// A Beach's shore's things set where they stand (`shore` None: as they are): each instance laid out on the beach
/// unrolled moved to where `rolled` sets its foot and turned with the shore's way there (its height is the ground's
/// there already: it was laid out on it), with its point in `tops` (a palm's crown, moved with it), and those whose foot
/// stands under the still water left out (the lagoon's: a thing on the beach stands above its waterline).
fn on_shore(shore: Option<&super::floor::BeachShore>, instances: Vec<Instance>, tops: Vec<Vec3f>, rolled: &dyn Fn(f32, f32) -> Option<(f32, f32, [f32; 2])>) -> (Vec<Instance>, Vec<Vec3f>) {
    let Some(shore) = shore else { return (instances, tops) };
    let turn = |v: Vec3f, [c, s]: [f32; 2]| vec3f(c * v.x - s * v.z, v.y, c * v.z + s * v.x);
    let mut kept = (Vec::with_capacity(instances.len()), Vec::with_capacity(tops.len()));
    for (i, mut at) in instances.into_iter().enumerate() {
        let mut top = tops.get(i).copied();
        if let Some((x, z, by)) = rolled(at.foot.x, at.foot.z) {
            let foot = vec3f(x, at.foot.y, z);
            top = top.map(|top| foot + turn(top - at.foot, by));
            at.axes = at.axes.map(|axis| turn(axis, by));
            at.foot = foot;
        }
        if shore.to_shore(at.foot.x, at.foot.z).0 < 0.0 {
            continue;
        }
        kept.0.push(at);
        kept.1.extend(top);
    }
    kept
}

/// The looks cast over the kept scenes but the newest (`MeshScene::forget_cover`), taken out of them for the caller
/// to let go outside the lock: only the scene the bakes ask for can be shaded again from its looks (a scene asked for
/// again casts them again), so at most one scene's (tens of megabytes for a palm grove at 1024) stays kept, besides a
/// keeping pass still running over an older one, whose looks go at the next look-up.
fn older_covers(kept: &[(String, Arc<MeshScene>)]) -> Vec<Arc<super::mesh_pass::MeshCover>> {
    kept.iter().rev().skip(1).filter_map(|(_, scene)| scene.forget_cover()).collect()
}

/// `made` built, in their order: each one a scene still alive holds (`BUILT`), or one made the same earlier in the list,
/// is taken as it is; the others are built over `run`'s workers and kept in `BUILT`. With how many were built; None
/// once `cancelled`.
fn built(made: Vec<Prototype>, run: &dyn Fn(usize, &(dyn Fn(usize) + Sync)), cancelled: &dyn Fn() -> bool) -> Option<(Vec<Arc<Prototype>>, usize)> {
    let keys: Vec<(u64, u64)> = {
        let slots: Vec<std::sync::OnceLock<(u64, u64)>> = made.iter().map(|_| std::sync::OnceLock::new()).collect();
        run(made.len(), &|i| {
            let _ = slots[i].set(made[i].made_key());
        });
        slots.into_iter().enumerate().map(|(i, k)| k.into_inner().unwrap_or_else(|| made[i].made_key())).collect()
    };
    let mut have: Vec<Option<Arc<Prototype>>> = {
        let mut alive = BUILT.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        alive.retain(|(_, p)| p.strong_count() > 0);
        keys.iter().map(|k| alive.iter().find(|(key, _)| key == k).and_then(|(_, p)| p.upgrade())).collect()
    };
    // (the ones to build: the first of each key not held)
    let mut first: Vec<Option<usize>> = vec![None; made.len()];
    let mut fresh = Vec::new();
    for (i, (p, k)) in made.into_iter().zip(&keys).enumerate() {
        if have[i].is_some() {
            continue;
        }
        match keys[..i].iter().position(|e| e == k) {
            Some(j) => first[i] = first[j],
            None => {
                first[i] = Some(fresh.len());
                fresh.push((i, p));
            }
        }
    }
    let at: Vec<usize> = fresh.iter().map(|(i, _)| *i).collect();
    let new = MeshScene::build_prototypes(fresh.into_iter().map(|(_, p)| p).collect(), &surface, run, cancelled)?;
    {
        let mut alive = BUILT.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        for (&i, p) in at.iter().zip(&new) {
            alive.push((keys[i], Arc::downgrade(p)));
        }
    }
    for (i, slot) in have.iter_mut().enumerate() {
        if slot.is_none() {
            *slot = first[i].map(|f| new[f].clone());
        }
    }
    Some((have.into_iter().map(|p| p.expect("every prototype built or held")).collect(), new.len()))
}

/// The plain shapes, in PROP_SHAPE_NAMES' order, each standing on its own origin (y up).
fn shapes() -> Vec<Prototype> {
    // a box 2 x 1 x 1 m of concrete
    let mut block = Builder::default();
    block.mark(CONCRETE, [0.0; 4]);
    block.block(Vec3f::default(), vec3f(1.0, 0.0, 0.0), vec3f(0.0, 0.0, 1.0), [-1.0, 1.0], 0.5, [0.0, 1.0], (0.0, 0.0), 0.0);
    // a lattice tower: 1.6 m square, 7 m tall, bays of 1.4 m, its bars 4 cm across
    let mut tower = Builder::default();
    tower.mark(STEEL, [0.0; 4]);
    lattice(&mut tower, 1.6, 7.0, 1.4, 0.04);
    // a ball 0.7 m in radius resting on the ground
    let mut ball = Builder::default();
    ball.mark(PAINT, [0.0; 4]);
    ball.ball(vec3f(0.0, 0.7, 0.0), 0.7, 24);
    vec![block.into_prototype(), tower.into_prototype(), ball.into_prototype()]
}

/// A square lattice tower of thin bars: four legs (a little thicker), a ring at the top of every `bay` metres and an X
/// across each side of each bay.
fn lattice(b: &mut Builder, wide: f32, tall: f32, bay: f32, bar: f32) {
    let h = 0.5 * wide;
    let corners = [vec3f(-h, 0.0, -h), vec3f(h, 0.0, -h), vec3f(h, 0.0, h), vec3f(-h, 0.0, h)];
    let up = vec3f(0.0, 1.0, 0.0);
    let bays = (tall / bay).round().max(1.0) as usize;
    for i in 0..4 {
        let (a, c) = (corners[i], corners[(i + 1) % 4]);
        let out = (a + c).normalize();
        b.bar(a, a + up * tall, bar * 1.6, out);
        for k in 0..bays {
            let (y0, y1) = (k as f32 * bay, (k + 1) as f32 * bay);
            b.bar(a + up * y1, c + up * y1, bar, up);
            b.bar(a + up * y0, c + up * y1, bar, out);
            b.bar(c + up * y0, a + up * y1, bar, out);
        }
    }
}

/// The shapes' surfaces: concrete (grey, mottled at two scales that fade out where the footprint is coarser than them,
/// matt), galvanised steel (grey, a little glossy) and red paint (glossy); a pylon's and its wires' are power.rs's, a
/// palm's palm.rs's, a bush's bush.rs's and a beach's litter's beach_litter.rs's (each by its own materials' range).
pub fn surface(at: &SurfacePoint) -> Surface {
    if (super::summit::BEDROCK..=super::summit::LAST).contains(&at.material) {
        return super::summit::surface(None, at);
    }
    if (yacht::TEAK..=yacht::LAST).contains(&at.material) {
        return yacht::surface(at);
    }
    if (beach_litter::DRIFT..=beach_litter::LAST).contains(&at.material) {
        return beach_litter::surface(at);
    }
    if (bush::SHRUB..=bush::LAST).contains(&at.material) {
        return bush::surface(at);
    }
    if (palm::BARK..=palm::LAST).contains(&at.material) {
        return palm::surface(at);
    }
    if at.material >= power::STEEL {
        return power::surface(at);
    }
    let fade = |scale: f32| 1.0 - ((at.footprint / scale) - 0.5).clamp(0.0, 1.0);
    match at.material {
        CONCRETE => {
            let p = at.local;
            let seed = at.seed.wrapping_mul(7) + 7;
            let m = (value3(p.x * 4.0, p.y * 4.0, p.z * 4.0, seed) - 0.5) * fade(0.25) + (value3(p.x * 19.0, p.y * 19.0, p.z * 19.0, seed + 2) - 0.5) * fade(0.05) * 0.5;
            let a = 0.36 + 0.08 * m;
            Surface { albedo: vec3f(a, a * 0.98, a * 0.94), normal: at.n, rough: 0.9, specular: 0.03, translucent: Vec3f::default() }
        }
        STEEL => Surface { albedo: Vec3f::all(0.3), normal: at.n, rough: 0.45, specular: 0.25, translucent: Vec3f::default() },
        _ => Surface { albedo: vec3f(0.55, 0.06, 0.04), normal: at.n, rough: 0.3, specular: 0.05, translucent: Vec3f::default() },
    }
}
