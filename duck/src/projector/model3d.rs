//! Models in either of two dialects, as one mesh for the turntable.
use super::{faults, ModelDialect};
use crate::duck_model::Mesh;
use crate::duck_stage::octahedral;
use crate::mesh_upload::smoothed;
use makepad_csg_brep_model::engine::engine_for;
use makepad_csg_brep_model::ops::Modelling;
use makepad_csg_graph::eval::Evaluator;
use makepad_model_script::headless;
use makepad_model_script::lang::{self, Arg, Assets, Options, RootFn, NO_INPUTS};
use makepad_render::{PbrMaterial, PreparedStaticPreview, StaticModel, MODEL_VERTEX_FLOATS};
use makepad_score_live::PrepareControl;
use makepad_widgets::makepad_draw::{pack_pair_f16, pack_unorm8x4};
use makepad_widgets::*;
use std::cell::RefCell;
use std::collections::HashMap;

/// A model that is ready for the GPU.
pub struct Model {
    /// Whoever shows it takes this out, and [`Self::wires`] likewise.
    pub prepared: RefCell<Option<PreparedStaticPreview>>,
    /// Its edges and the box around it, as [`wire_mesh`] writes them; none for a very fine model.
    pub wires: RefCell<Vec<f32>>,
    pub triangles: usize,
    /// Its corners, in m with Y up.
    pub low: Vec3f,
    pub high: Vec3f,
}

/// The most triangles a model may have in all.
const MOST_TRIANGLES: usize = 1_000_000;
/// Finer models show no edges: there would be nothing between them.
const MOST_WIRED: usize = 150_000;
/// The most memory a model may take while it is built, bytes.
const MOST_BYTES: usize = 512 << 20;
/// Solid parts in the order of their `object` calls.
const PART_COLORS: [[f32; 3]; 5] = [[0.92, 0.70, 0.26], [0.36, 0.62, 0.72], [0.86, 0.42, 0.34], [0.55, 0.70, 0.42], [0.80, 0.79, 0.74]];
/// What a program of solid parts can call beside `mod.model`.
const ROOTS: &[RootFn] = &[RootFn { name: "object", args: &[], model: false }];

fn too_fine(triangles: usize) -> String {
    format!("the model has {triangles} triangles, more than {MOST_TRIANGLES}: use fewer segments, coarser cells or fewer copies")
}

pub fn build(source: &str, dialect: ModelDialect, control: &PrepareControl) -> Result<Model, String> {
    let model = match dialect {
        ModelDialect::Sandbox => sandbox(source, control)?,
        ModelDialect::Fab => fab(source, MOST_BYTES, control)?,
    };
    let triangles = model.indices.len() / 3;
    let (low, high) = (model.min, model.max);
    let size = high - low;
    if triangles == 0 || !(size.x + size.y + size.z).is_finite() || size.x.max(size.y).max(size.z) <= 0. {
        return Err("the program ran, but its model is empty".into());
    }
    if triangles > MOST_TRIANGLES {
        return Err(too_fine(triangles));
    }
    let wires = if triangles <= MOST_WIRED { wire_mesh(&model.vertices, &model.indices, low, high) } else { Vec::new() };
    Ok(Model { prepared: RefCell::new(Some(PreparedStaticPreview::prepare(model)?)), wires: RefCell::new(wires), triangles, low, high })
}

fn sandbox(source: &str, control: &PrepareControl) -> Result<StaticModel, String> {
    let made = headless::evaluate("slide", source).map_err(faults)?;
    let program = made.programs.last().ok_or("nothing was built: begin with game.model_new and end with m.build()")?;
    let limits = makepad_model::Limits { mesh: makepad_model::mesh::Limits { max_bytes: MOST_BYTES }, ..Default::default() };
    let built = makepad_model::build_program(&program.program, limits, &mut |_| Err("a projected model has no files".into()), Some(&|| control.is_cancelled())).map_err(|why| why.to_string())?;
    if built.compiled.triangles > MOST_TRIANGLES {
        return Err(too_fine(built.compiled.triangles));
    }
    finite(StaticModel::parse_glb(&built.compiled.glb)?)
}

const NOT_FINITE: &str = "the model has a corner at no place at all: a number in it was divided by 0 or grew without end";

/// A model all of whose corners are somewhere. The smallest and largest of some numbers leave out one that is none.
fn finite(model: StaticModel) -> Result<StaticModel, String> {
    let is_finite = model.vertices.chunks_exact(MODEL_VERTEX_FLOATS).all(|corner| corner[..3].iter().all(|v| v.is_finite()));
    if is_finite { Ok(model) } else { Err(NOT_FINITE.into()) }
}

fn fab(source: &str, most_bytes: usize, control: &PrepareControl) -> Result<StaticModel, String> {
    let options = Options {
        generated: &Default::default(), assets: &Assets::new(), images: &Default::default(), extension: "fab", libraries: &[], inputs: &NO_INPUTS, unit: 1000.,
        roots: ROOTS, overrides: HashMap::new(), weave: None, solved: HashMap::new(),
    };
    let program = lang::evaluate(source, &options).map_err(|all| faults(all.iter().map(ToString::to_string)))?;
    let mut parts: Vec<usize> = program.roots.iter().filter_map(|root| match root.get("solid") { Some(Arg::Solid(solid)) => Some(*solid), _ => None }).collect();
    if parts.is_empty() {
        // Whatever no other solid was made from.
        parts.extend((0..program.solids.len()).filter(|&i| program.solids[i].parent.is_none()));
    }
    if parts.is_empty() {
        return Err("there is no solid in it: make one with m.box or the like, and end with object(it)".into());
    }
    let mut meshes = Evaluator::with_brep(engine_for(Modelling::Fast));
    // All that it makes on the way to the parts counts, not the parts alone.
    meshes.most_bytes = most_bytes;
    let (mut vertices, mut triangles) = (Vec::new(), 0);
    for (i, part) in parts.into_iter().enumerate() {
        let mesh = meshes.mesh(&program.graph, program.solids[part].node, Some(&|| control.is_cancelled())).map_err(|why| why.to_string())?;
        triangles += mesh.triangles.len();
        if triangles > MOST_TRIANGLES {
            return Err(too_fine(triangles));
        }
        if !mesh.vertices.iter().all(|p| (p.x + p.y + p.z).is_finite()) {
            return Err(NOT_FINITE.into());
        }
        let points: Vec<_> = mesh.vertices.iter().map(|p| [p.x as f32, p.y as f32, p.z as f32]).collect();
        pack(&smoothed(&points, &mesh.triangles), PART_COLORS[i % PART_COLORS.len()], &mut vertices);
    }
    static_model(vertices, 0.42)
}

/// One mesh whose corners stand in the order of the triangles.
fn static_model(vertices: Vec<f32>, roughness: f32) -> Result<StaticModel, String> {
    let (mut min, mut max) = (vec3(f32::MAX, f32::MAX, f32::MAX), vec3(f32::MIN, f32::MIN, f32::MIN));
    for p in vertices.chunks_exact(MODEL_VERTEX_FLOATS) {
        (min, max) = (vec3(min.x.min(p[0]), min.y.min(p[1]), min.z.min(p[2])), vec3(max.x.max(p[0]), max.y.max(p[1]), max.z.max(p[2])));
    }
    let indices = (0..(vertices.len() / MODEL_VERTEX_FLOATS) as u32).collect();
    finite(StaticModel {
        material_name: Default::default(), vertices, indices, texture_uri: None, texture_png: None, min, max,
        parts: Vec::new(), ground_ao: None, draw_layers: Vec::new(), detail_png: None, detail_scale: [0.; 2], prelit: false,
        anim_parts: Vec::new(), driven_parts: Vec::new(), sky: None, liquids: Vec::new(), liquid_ranges: Vec::new(),
        pbr: PbrMaterial { surface: None, metallic: 0., roughness, orm_png: None, ..Default::default() },
    })
}

/// A mesh of one colour, ready for the GPU.
pub fn prepared(mesh: &Mesh, color: [f32; 3], roughness: f32) -> Result<PreparedStaticPreview, String> {
    let mut vertices = Vec::new();
    pack(mesh, color, &mut vertices);
    PreparedStaticPreview::prepare(static_model(vertices, roughness)?)
}

fn pack(mesh: &Mesh, [r, g, b]: [f32; 3], out: &mut Vec<f32>) {
    for (p, &n) in mesh.positions.iter().zip(&mesh.normals) {
        let (x, y) = octahedral(n);
        out.extend_from_slice(&[p[0], p[1], p[2], pack_pair_f16(x, y), pack_pair_f16(0., 0.), pack_unorm8x4(r, g, b, 1.), 0.]);
    }
}

/// Numbers of one corner in [`wire_mesh`].
pub const WIRE_FLOATS: usize = 8;

/// Triangles with their own corners, each with its distance from the three sides: a shader draws the
/// sides from that. The last twelve are the box around the model, whose diagonals are not drawn.
fn wire_mesh(vertices: &[f32], indices: &[u32], low: Vec3f, high: Vec3f) -> Vec<f32> {
    let mut out = Vec::with_capacity((indices.len() + 36) * WIRE_FLOATS);
    let mut add = |p: [f32; 3], corner: usize, hides: Option<usize>| {
        let mut sides = [0f32; 3];
        sides[corner] = 1.;
        if let Some(side) = hides {
            sides[side] += 1.;
        }
        out.extend_from_slice(&[p[0], p[1], p[2], 1., sides[0], sides[1], sides[2], 0.]);
    };
    for (i, &index) in indices.iter().enumerate() {
        let at = index as usize * MODEL_VERTEX_FLOATS;
        add([vertices[at], vertices[at + 1], vertices[at + 2]], i % 3, None);
    }
    let (low, high) = ([low.x, low.y, low.z], [high.x, high.y, high.z]);
    for axis in 0..3 {
        for end in [low, high] {
            let at = |u: bool, v: bool| {
                let mut p = end;
                (p[(axis + 1) % 3], p[(axis + 2) % 3]) = (if u { high } else { low }[(axis + 1) % 3], if v { high } else { low }[(axis + 2) % 3]);
                p
            };
            // The diagonal is opposite the second corner of either triangle.
            for triangle in [[(false, false), (true, false), (true, true)], [(true, true), (false, true), (false, false)]] {
                triangle.into_iter().enumerate().for_each(|(corner, (u, v))| add(at(u, v), corner, Some(1)));
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::super::presets::{DUCK_BADGE, HINT_FAB, HINT_SANDBOX, ROCKET};
    use super::*;

    #[test]
    fn both_dialects_make_models_of_the_right_size() {
        for (source, dialect, size, triangles) in [
            (ROCKET, ModelDialect::Sandbox, [1.1, 2.6, 1.1], 2_000), (HINT_SANDBOX, ModelDialect::Sandbox, [1., 1.52, 1.07], 200),
            (DUCK_BADGE, ModelDialect::Fab, [0.078, 0.012, 0.078], 2_000), (HINT_FAB, ModelDialect::Fab, [0.04, 0.006, 0.03], 50),
        ] {
            let model = build(source, dialect, &PrepareControl::default()).unwrap_or_else(|why| panic!("{why}"));
            let found = model.high - model.low;
            let near = [found.x, found.y, found.z].into_iter().zip(size).all(|(found, size): (f32, f32)| (found / size - 1.).abs() < 0.2);
            assert!(near && model.triangles >= triangles, "{found:?} for {size:?}, {} triangles", model.triangles);
            assert!(model.prepared.borrow().is_some());
            assert_eq!(model.wires.borrow().len(), (model.triangles + 12) * 3 * WIRE_FLOATS);
        }
    }

    #[test]
    fn a_model_that_is_called_off_or_reaches_for_a_file_is_none() {
        let control = PrepareControl::default();
        control.cancel();
        for (source, dialect) in [(ROCKET, ModelDialect::Sandbox), (DUCK_BADGE, ModelDialect::Fab)] {
            assert!(build(source, dialect, &control).is_err());
        }
        let imports = "use mod.model.*\nuse mod.fab.*\nlet m = mod.model\nobject(m.import(\"/etc/passwd\"))\n";
        assert!(build(imports, ModelDialect::Fab, &PrepareControl::default()).is_err());
    }

    #[test]
    fn a_corner_that_is_nowhere_is_found_wherever_it_hides() {
        let mesh = |bad: f32, at: usize, axis: usize| {
            let mut positions = vec![[0., 0., 0.], [1., 0., 0.], [0., 1., 0.]];
            positions[at][axis] = bad;
            Mesh { normals: vec![[0., 0., 1.]; 3], positions, ..Mesh::default() }
        };
        assert!(prepared(&mesh(0., 0, 0), [1.; 3], 0.5).is_ok());
        for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            for (at, axis) in (0..3).flat_map(|at| (0..3).map(move |axis| (at, axis))) {
                assert_eq!(prepared(&mesh(bad, at, axis), [1.; 3], 0.5).err().as_deref(), Some(NOT_FINITE), "{bad} at {at}, {axis}");
            }
        }
    }

    #[test]
    fn what_a_part_is_made_from_counts_as_well() {
        // The part is a small box; what is cut away from it is large.
        let control = PrepareControl::default();
        assert!(fab(DUCK_BADGE, MOST_BYTES, &control).is_ok());
        let why = fab(DUCK_BADGE, 64 << 10, &control).err().unwrap();
        assert!(why.contains("memory") || why.contains("MB"), "{why}");
    }
}
