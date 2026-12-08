//! Clay brick materialization on Metal (`clay_gpu`): `ClayMaterialize` + `ClayPack` against
//! their f32 CPU twin, bit for bit, and against the f64 `ClayIsland::materialize_region` within
//! one quantized unit; the same bytes whatever the job split; and the runner that owns these
//! items in the job runtime. Then the bulk replay: every brush's dabs and each gesture's
//! redistance against their twin, bit for bit, and against `ClayIsland::from_strokes` in f64
//! within two units.
#[path = "support/gpu_rig.rs"]
mod gpu_rig;
use fab_sdf_engine::clay_gpu::{self, decode_materialized, decode_replay, materialize_raw_twin, materialize_steps, materialize_twin, replay_steps, replay_twin_words, ClayGpuKernels, ClayGpuReplayResult, ClayGpuRunner, ClayMaterializeDone,
    ClayMaterializeRequest, ClayPreparedBase, ClayReplayKernels, ClayReplayPlan, ClayReplayRequest};
use fab_sdf_engine::gpu_jobs::{self, BufRef, Finished, ItemStats, JobClass, JobError, Jobs, Output, Pool};
use fab_sdf_engine::makepad_csg_sdf::clay::{region_brick_coords, AbsentBrick, ClayBrickEntry, ClayIsland, DEFAULT_PITCH_MM, IDENTITY_RIGID};
use fab_sdf_engine::makepad_csg_sdf::mesh_field::{MeshData, MeshField};
use fab_sdf_engine::makepad_csg_sdf::strokes::{StrokeOp, Strokes, Swatch};
use fab_sdf_engine::makepad_csg_sdf::{distance, SdfNode, SdfOp};
use fab_sdf_engine::makepad_draw::*;
use fab_sdf_engine::{mesh, plane::slot_costs};
use std::{sync::Arc, time::Instant};

type Frame = [[f64; 4]; 3];
const PITCH: f32 = DEFAULT_PITCH_MM;
/// 4 x 4 x 8 bricks: 128 bricks, 65,536 voxels, through each shape's inside, surface and outside.
const REGION: ([f64; 3], [f64; 3]) = ([-1., -1., -4.], [1., 1., 4.]);

fn register(cx: &mut Cx) {
    let errors = cx.with_vm(|vm| {
        vm.capture_errors();
        clay_gpu::script_mod(vm);
        let errors = vm.take_errors();
        vm.stop_capturing_errors();
        errors
    });
    assert!(errors.is_empty(), "script errors registering the clay kernels: {errors:#?}");
}

/// A box with a bite out of it, a gyroid lattice on top: a bounded program.
fn analytic() -> SdfNode {
    let body = SdfNode::Combine { op: SdfOp::Difference, blend: 0.0, of: vec![
        SdfNode::Box { size: [8., 8., 5.], radius: 0.3 },
        SdfNode::Transform { at: [4., 4., 0.], rotate: [20., 0., 35.], scale: 1.0, of: Box::new(SdfNode::Sphere { radius: 1.5 }) },
    ] };
    let lattice = SdfNode::Combine { op: SdfOp::Intersection, blend: 0.0, of: vec![
        SdfNode::Gyroid { period: 3.0, wall: 0.6 },
        SdfNode::Transform { at: [0., 0., 3.2], rotate: [0.; 3], scale: 1.0, of: Box::new(SdfNode::Box { size: [3., 3., 1.5], radius: 0.0 }) },
    ] };
    SdfNode::Combine { op: SdfOp::Union, blend: 0.3, of: vec![body, lattice] }
}

/// A turn about Z and a move: the island's canonical frame is not the base's.
fn turned() -> Frame {
    let (s, c) = 0.5f64.sin_cos();
    [[c, -s, 0., 0.4], [s, c, 0., -0.3], [0., 0., 1., 0.2]]
}

/// A centred mesh box: `op::MESH`, which resumes.
fn mesh_box(half: [f32; 3]) -> SdfNode {
    let positions = (0..8).map(|i| std::array::from_fn(|axis| if i & (1 << axis) == 0 { -half[axis] } else { half[axis] })).collect();
    let triangles = [[0, 2, 3, 1], [4, 5, 7, 6], [0, 1, 5, 4], [2, 6, 7, 3], [0, 4, 6, 2], [1, 3, 7, 5]].iter().flat_map(|q| [[q[0], q[1], q[2]], [q[0], q[2], q[3]]]).collect();
    SdfNode::Mesh(Arc::new(MeshField::new(MeshData { positions, triangles })))
}

fn f32_rows(frame: Frame) -> [[f32; 4]; 3] {
    frame.map(|r| r.map(|v| v as f32))
}

fn upload_base(pool: &mut Pool, base: &ClayPreparedBase) -> (BufRef, Vec<(LiveId, BufRef)>) {
    let upload = |pool: &mut Pool, name: &'static str, words: Vec<u32>| -> BufRef {
        let b = pool.buffer(name, words.len() as u64 * 4);
        pool.upload(b, 0, gpu_rig::bytes(&words));
        b
    };
    let program = upload(pool, "program", base.program.texels.iter().flatten().map(|f| f.to_bits()).collect());
    let meshes: Vec<(LiveId, BufRef)> = base.slots.iter().enumerate().filter_map(|(i, s)| s.mesh_asset().map(|a| (i, a)))
        .map(|(i, a)| (mesh::binding(i), upload(pool, "mesh", a.words.iter().flatten().copied().collect()))).collect();
    (program, meshes)
}

struct Case {
    node: SdfNode,
    base: ClayPreparedBase,
    kernels: ClayGpuKernels,
    frame: Frame,
    coords: Vec<[i32; 3]>,
}

impl Case {
    fn new(cx: &mut Cx, node: SdfNode, frame: Frame) -> Case {
        let base = ClayPreparedBase::compile(&node).expect("the base lowers");
        let kernels = ClayGpuKernels::new(cx, &base).unwrap_or_else(|e| panic!("clay kernels: {e}"));
        let coords = region_brick_coords(PITCH, REGION.0, REGION.1);
        assert_eq!(coords.len(), 128, "the region's bricks");
        Case { node, base, kernels, frame, coords }
    }

    /// `coords` materialized on the GPU: the packed readback and the item's numbers.
    fn run(&self, cx: &mut Cx, coords: &[[i32; 3]]) -> (Vec<u8>, ItemStats, f64) {
        let mut pool = Pool::new(0);
        let (program, meshes) = upload_base(&mut pool, &self.base);
        let (mut steps, out) = materialize_steps(&self.kernels, &mut pool, program, &slot_costs(&self.base.slots), &meshes, coords, PITCH, f32_rows(self.frame))
            .unwrap_or_else(|e| panic!("clay steps: {e}"));
        assert_eq!((out.brick_count as usize, out.readback_bytes as usize), (coords.len(), coords.len() * clay_gpu::PACKED_BRICK_WORDS * 4));
        steps.push(Output::fixed(out.packed, out.readback_bytes));
        let started = Instant::now();
        match gpu_rig::run_steps(cx, pool, steps, JobClass::Visible) {
            Finished::Done { output, stats, .. } => (output.expect("the packed output").to_vec(), stats, started.elapsed().as_secs_f64() * 1000.0),
            Finished::Failed { error, .. } => panic!("clay materialize failed: {error}"),
        }
    }

    fn twin(&self, coords: &[[i32; 3]]) -> Vec<ClayBrickEntry> {
        materialize_twin(&self.base.program, &self.base.slots, coords, PITCH, f32_rows(self.frame)).sdf_entries
    }
}

/// Every brick the same variant and every voxel the same i16.
fn assert_bit_exact(what: &str, coords: &[[i32; 3]], got: &[ClayBrickEntry], expected: &[ClayBrickEntry]) {
    assert_eq!(got.len(), expected.len(), "{what}: bricks");
    for ((b, g), e) in coords.iter().zip(got).zip(expected) {
        if g == e { continue; }
        match (g, e) {
            (ClayBrickEntry::Data(g), ClayBrickEntry::Data(e)) => {
                let i = (0..512).find(|&i| g.sdf[i] != e.sdf[i]).expect("a voxel differs");
                panic!("{what}: brick {b:?} voxel {i}: {} on the GPU, {} in the twin", g.sdf[i], e.sdf[i]);
            }
            _ => panic!("{what}: brick {b:?} is {} on the GPU, {} in the twin", kind(g), kind(e)),
        }
    }
}

fn kind(entry: &ClayBrickEntry) -> &'static str {
    match entry {
        ClayBrickEntry::Data(_) => "data",
        ClayBrickEntry::Absent(AbsentBrick::SolidInterior) => "solid",
        ClayBrickEntry::Absent(AbsentBrick::EmptyExterior) => "empty",
        ClayBrickEntry::Absent(_) => "absent",
    }
}

#[test]
fn clay_gpu_materialize_analytic_and_mesh_matches_cpu_twin_bit_for_bit() {
    gpu_rig::with_gpu(|cx| {
        register(cx);
        for (name, node, frame, bounded) in [("analytic CSG + gyroid", analytic(), turned(), true), ("mesh box", mesh_box([4.; 3]), IDENTITY_RIGID, false)] {
            let case = Case::new(cx, node, frame);
            assert_eq!(case.kernels.bounded, bounded, "{name}: plain passes or a resume");
            let (bytes, stats, wall_ms) = case.run(cx, &case.coords);
            let gpu = decode_materialized(&case.coords, &bytes).unwrap_or_else(|e| panic!("{name}: {e}"));
            let kinds = ["data", "solid", "empty"].map(|k| gpu.iter().filter(|e| kind(e) == k).count());
            assert!(kinds.iter().all(|&n| n > 0), "{name}: data, solid and empty bricks, {kinds:?}");
            // 0 LSB against the twin
            assert_bit_exact(name, &case.coords, &gpu, &case.twin(&case.coords));
            // at most one unit against f64
            let mut island = ClayIsland::new(PITCH);
            let (node, frame) = (&case.node, case.frame);
            island.materialize_region(REGION.0, REGION.1, &|p| {
                let [x, y, z] = frame.map(|r| r[0] * p[0] + r[1] * p[1] + r[2] * p[2] + r[3]);
                distance(node, makepad_csg_math::Vec3d::new(x, y, z))
            });
            let mut off = 0usize;
            for (b, entry) in case.coords.iter().zip(&gpu) {
                let exact = island.base_at_bake.get(*b).expect("materialize_region sampled the brick");
                for i in 0..512 {
                    let (q, e) = (entry.voxel(i).unwrap() as i32, exact.voxel(i).unwrap() as i32);
                    assert!((q - e).abs() <= 1, "{name}: brick {b:?} voxel {i}: {q} on the GPU, {e} in f64");
                    off += (q != e) as usize;
                }
            }
            assert!(stats.max_job_ms <= gpu_jobs::DISPATCH_LIMIT_MS, "{name}: a job of {} ms ({})", stats.max_job_ms, stats.max_job);
            println!("CLAY GPU {name}: {} bricks ({} data, {} solid, {} empty), 0 LSB vs the twin, {off} of {} voxels one unit from f64; gpu {:.3} ms in {} jobs / {} submissions, max job {:.3} ms ({}), wall {wall_ms:.1} ms",
                gpu.len(), kinds[0], kinds[1], kinds[2], gpu.len() * 512, stats.gpu_ms, stats.jobs, stats.submissions, stats.max_job_ms, stats.max_job);
        }
    });
}

#[test]
fn clay_gpu_materialize_invariant_to_job_splits_and_within_budget() {
    gpu_rig::with_gpu(|cx| {
        register(cx);
        let analytic = Case::new(cx, analytic(), turned());
        let meshed = Case::new(cx, mesh_box([4.; 3]), IDENTITY_RIGID);
        // a mesh's rounds of 256 slots are many: a quarter of its bricks, through all three kinds
        let some: Vec<[i32; 3]> = meshed.coords.iter().copied().step_by(4).collect();
        for (name, case, coords, sizes) in [("analytic CSG + gyroid", &analytic, &analytic.coords, [256, 48]), ("mesh box", &meshed, &some, [256, 192])] {
            gpu_rig::force_elements(cx, None);
            let (adaptive, stats, _) = case.run(cx, coords);
            assert!(stats.max_job_ms <= gpu_jobs::DISPATCH_LIMIT_MS, "{name}, measured jobs: a job of {} ms ({})", stats.max_job_ms, stats.max_job);
            println!("CLAY GPU split {name}, measured jobs: {} jobs / {} submissions, gpu {:.3} ms, max job {:.3} ms", stats.jobs, stats.submissions, stats.gpu_ms, stats.max_job_ms);
            for size in sizes {
                gpu_rig::force_elements(cx, Some(size));
                let (forced, forced_stats, _) = case.run(cx, coords);
                gpu_rig::force_elements(cx, None);
                assert!(forced_stats.jobs > stats.jobs, "{name}: jobs of {size} split the item further ({} jobs, measured {})", forced_stats.jobs, stats.jobs);
                if let Some(at) = (0..adaptive.len()).find(|&i| adaptive[i] != forced[i]) {
                    panic!("{name}: jobs of {size} change byte {at} (brick {}, word {})", at / (clay_gpu::PACKED_BRICK_WORDS * 4), at / 4 % clay_gpu::PACKED_BRICK_WORDS);
                }
                assert_eq!(adaptive.len(), forced.len(), "{name}: the readback's length");
                assert!(forced_stats.max_job_ms <= gpu_jobs::DISPATCH_LIMIT_MS, "{name}, jobs of {size}: a job of {} ms ({})", forced_stats.max_job_ms, forced_stats.max_job);
                println!("CLAY GPU split {name}, jobs of {size}: {} jobs / {} submissions, gpu {:.3} ms, max job {:.3} ms, the same {} bytes", forced_stats.jobs, forced_stats.submissions, forced_stats.gpu_ms, forced_stats.max_job_ms, forced.len());
            }
        }
    });
}

/// Turns the session until the runner answers something; a runner with nothing left answers nothing.
fn drive(cx: &mut Cx, runner: &mut ClayGpuRunner) -> Vec<ClayMaterializeDone> {
    let mut idle = 0;
    loop {
        let done = runner.pump(cx);
        // A finished replay is the caller's to take: nothing more to drive for it.
        if !done.is_empty() || !runner.has_work() || runner.has_replays() { return done; }
        let (_, _, in_flight) = Jobs::occupancy(cx);
        if in_flight == 0 {
            idle += 1;
            assert!(idle < 3, "the clay runner is stuck with nothing on the GPU");
            continue;
        }
        idle = 0;
        let present = cx.frame_completion_serial() >= cx.frame_submission_serial();
        assert!(cx.hal_session_turn(1_000_000, present), "the HAL session closed");
    }
}

#[test]
fn clay_gpu_runner_completes_supersedes_and_recovers_on_reset() {
    gpu_rig::with_gpu(|cx| {
        register(cx);
        let node = analytic();
        let base = ClayPreparedBase::compile(&node).unwrap();
        let rows = f32_rows(turned());
        let all = region_brick_coords(PITCH, REGION.0, REGION.1);
        let (first, second) = all.split_at(48);
        let request = |object: &str, epoch: u64, coords: &[[i32; 3]]| ClayMaterializeRequest {
            object: object.into(), base_key: [7; 32], epoch, pitch: PITCH, from_canonical: rows, coords: coords.to_vec(), class: JobClass::Interactive,
        };
        let expect = |what: &str, done: &ClayMaterializeDone, epoch: u64, coords: &[[i32; 3]]| {
            assert_eq!((done.object.as_str(), done.base_key, done.epoch, done.pitch), ("part", [7; 32], epoch, PITCH), "{what}: the request it answers");
            let batch = done.result.as_ref().unwrap_or_else(|e| panic!("{what}: {e}"));
            assert_eq!(batch.coords, coords, "{what}: its bricks");
            assert_bit_exact(what, coords, &batch.sdf_entries, &materialize_twin(&base.program, &base.slots, coords, PITCH, rows).sdf_entries);
        };
        assert!(ClayGpuRunner::is_supported(cx, &node), "Metal runs the analytic base");
        let mut runner = ClayGpuRunner::new();
        assert!(!runner.has_work() && runner.pump(cx).is_empty(), "a new runner has nothing to answer");
        assert!(runner.enqueue_materialize(cx, &node, request("part", 1, &[])).is_err(), "no bricks, no item");

        // completes
        runner.enqueue_materialize(cx, &node, request("part", 1, first)).unwrap();
        assert!(runner.has_work());
        let done = drive(cx, &mut runner);
        assert_eq!(done.len(), 1, "one request, one answer");
        expect("a request", &done[0], 1, first);
        let stats = &done[0].result.as_ref().unwrap().stats;
        println!("CLAY GPU runner: {} bricks, gpu {:.3} ms in {} jobs / {} submissions, max job {:.3} ms", first.len(), stats.gpu_ms, stats.jobs, stats.submissions, stats.max_job_ms);
        assert!(!runner.has_work());

        // a newer request for the object supersedes the one in flight, which is never answered
        runner.enqueue_materialize(cx, &node, request("part", 2, first)).unwrap();
        runner.enqueue_materialize(cx, &node, request("part", 3, second)).unwrap();
        let mut answers = Vec::new();
        while runner.has_work() { answers.extend(drive(cx, &mut runner)); }
        assert_eq!(answers.len(), 1, "the superseded request is dropped");
        expect("the newer request", &answers[0], 3, second);
        // a cancelled object answers nothing
        runner.enqueue_materialize(cx, &node, request("part", 4, first)).unwrap();
        runner.cancel_object(cx, "part");
        assert!(!runner.has_work() && drive(cx, &mut runner).is_empty(), "a cancelled request is never answered");

        // A replay refused before submission still supersedes this object's running item.
        runner.enqueue_materialize(cx, &node, request("part", 5, first)).unwrap();
        let empty = ClayReplayPlan::from_strokes(PITCH, &Strokes::new(), &f64_base(&node));
        let replay = ClayReplayRequest { object: "part".into(), base_key: [7; 32], epoch: 6, from_canonical: rows, plan: empty, class: JobClass::Interactive };
        assert!(runner.enqueue_replay(cx, &node, replay).is_err());
        assert!(!runner.has_work() && drive(cx, &mut runner).is_empty(), "a refused replay left the older item running");

        // the device goes with a request in flight: it answers DeviceLost, and after the reset
        // the next request uploads the base again and completes
        runner.enqueue_materialize(cx, &node, request("part", 5, first)).unwrap();
        Jobs::device_lost(cx);
        runner.device_lost(cx);
        let lost = drive(cx, &mut runner);
        assert_eq!(lost.len(), 1, "the lost request is answered once");
        assert!(matches!(lost[0].result, Err(JobError::DeviceLost)) && lost[0].epoch == 5, "the lost request answers DeviceLost: {:?}", lost[0].result.as_ref().err());
        runner.device_reset(cx);
        runner.enqueue_materialize(cx, &node, request("part", 6, second)).unwrap();
        let done = drive(cx, &mut runner);
        assert_eq!(done.len(), 1, "the request after the reset is answered");
        expect("the request after the reset", &done[0], 6, second);
        assert!(!runner.has_work());
    });
}

// ---- bulk replay (slice 5A-2) ---------------------------------------------------------------

/// All ten brushes in 13 gestures of 32 dabs over a rounded box: an add with a colour and a
/// finish, carves, the surface brushes, both flattens (a given plane and a derived one), a
/// grab in its steps, a surface follow that doubles back, and sprays (one on bricks no dab
/// makes).
fn all_brushes() -> (SdfNode, Strokes) {
    let node = SdfNode::Box { size: [8., 8., 5.], radius: 0.3 };
    let mut log = Strokes::new();
    let red = log.slot_for(Swatch { rgb: [0.8, 0.1, 0.1], filament: None });
    let blue = log.slot_for(Swatch { rgb: [0.1, 0.2, 0.9], filament: None });
    let mut stroke = |op: StrokeOp, r: f64, s: f64, plane: Option<([f32; 3], [f32; 3])>, color: Option<u8>, finish: Option<[u8; 2]>, points: &[[f64; 3]]| {
        log.begin_styled(op, r, s, plane, 0, color, finish);
        log.extend(points);
    };
    stroke(StrokeOp::ClayAdd, 0.9, 0.8, None, Some(red), Some([30, 220]), &[[-2., -2., 2.5], [-1., -2., 2.6], [0., -2., 2.5]]);
    stroke(StrokeOp::ClayCarve, 0.7, 0.6, None, None, None, &[[2., -2., 2.5], [2.6, -1.4, 2.5]]);
    stroke(StrokeOp::ClayCarve, 0.5, 0.7, None, None, None, &[[-1.5, -2., 3.0]]);
    stroke(StrokeOp::Raise, 0.8, 0.7, None, Some(blue), None, &[[-2., 0., 2.5], [-1.6, 0.1, 2.5], [-1.2, 0., 2.5], [-0.8, 0.1, 2.5], [-0.4, 0., 2.5], [0., 0., 2.5]]);
    stroke(StrokeOp::Lower, 0.8, 0.5, None, None, None, &[[1., 0., 2.5], [1.5, 0.2, 2.5], [2., 0.3, 2.5], [2.4, 0.2, 2.5]]);
    stroke(StrokeOp::Crease, 0.6, 0.9, None, None, Some([200, 10]), &[[-2., 1.5, 2.5], [-1.4, 1.6, 2.5], [-0.8, 1.5, 2.5], [0., 1.5, 2.5]]);
    stroke(StrokeOp::Smooth, 1.0, 1.0, None, None, None, &[[-2., -2., 2.9], [-1., -2., 3.0], [0., -2., 2.8], [0.5, -1.5, 2.6]]);
    stroke(StrokeOp::Flatten, 0.9, 0.8, Some(([1.5, 1.5, 2.6], [0., 0.1, 1.])), None, None, &[[1.5, 1.5, 2.5], [2., 1.8, 2.5], [2.5, 1.6, 2.5]]);
    stroke(StrokeOp::Flatten, 0.8, 0.9, None, None, None, &[[-1., 0., 2.6], [-0.6, 0.3, 2.6], [-0.2, 0.1, 2.6]]);
    stroke(StrokeOp::Grab, 1.0, 1.0, None, None, None, &[[2., -2., 2.5], [2., -2., 3.3], [2.4, -2., 3.6]]);
    stroke(StrokeOp::SurfaceFollow, 0.8, 0.8, None, Some(blue), Some([60, 180]), &[[-2., 3., 2.5], [-1., 3., 2.5], [0., 3., 2.5], [-1., 3., 2.5], [-2., 3., 2.5]]);
    stroke(StrokeOp::Spraypaint { slot: red }, 0.7, 0.9, Some(([1., -3., 2.5], [0., 0., 1.])), None, Some([90, 40]), &[[1., -3., 2.5], [1.5, -3., 2.5], [2., -3., 2.5], [2.5, -3.2, 2.5]]);
    stroke(StrokeOp::Spraypaint { slot: blue }, 0.6, 1.0, None, None, None, &[[0., 0., -2.5], [0.5, 0., -2.5]]);
    (node, log)
}

/// 20 gestures of 25 dabs each, row by row over the top of a wide slab: the sculpting brushes
/// in turn, every fifth gesture coloured. The first is gentle, on the untouched slab: its
/// redistance converges early.
fn five_hundred_dabs() -> (SdfNode, Strokes) {
    let node = SdfNode::Box { size: [20., 20., 5.], radius: 0.2 };
    let mut log = Strokes::new();
    let green = log.slot_for(Swatch { rgb: [0.2, 0.7, 0.3], filament: None });
    let ops = [StrokeOp::Raise, StrokeOp::ClayAdd, StrokeOp::Smooth, StrokeOp::Crease, StrokeOp::ClayCarve, StrokeOp::Lower, StrokeOp::Flatten, StrokeOp::SurfaceFollow];
    for row in 0..20 {
        let y = -1.9 + 0.2 * row as f64;
        let points: Vec<[f64; 3]> = (0..26).map(|i| [-3.125 + 0.25 * i as f64, y + 0.05 * (i % 3) as f64, 2.5]).collect();
        log.begin_styled(ops[row % ops.len()], 0.45, if row == 0 { 0.1 } else { 0.7 }, None, 0, (row % 5 == 0).then_some(green), None);
        log.extend(&points);
    }
    (node, log)
}

fn f64_base(node: &SdfNode) -> impl Fn([f64; 3]) -> f64 + '_ {
    move |p| distance(node, makepad_csg_math::Vec3d::new(p[0], p[1], p[2]))
}

/// The first word a replay's readback and its twin's differ in, by where it is.
fn assert_replay_bit_exact(what: &str, plan: &ClayReplayPlan, gpu: &[u8], twin: &[u32]) {
    assert_eq!(gpu.len(), twin.len() * 4, "{what}: the readback's length");
    let n = plan.coords.len();
    let word = |i: usize| u32::from_le_bytes(gpu[i * 4..i * 4 + 4].try_into().unwrap());
    let Some(at) = (0..twin.len()).find(|&i| word(i) != twin[i]) else { return };
    let packed = n * clay_gpu::PACKED_BRICK_WORDS;
    let (region, brick, inner) = if at < 2 * packed {
        (if at < packed { "base" } else { "field" }, at % packed / clay_gpu::PACKED_BRICK_WORDS, at % clay_gpu::PACKED_BRICK_WORDS)
    } else {
        let t = at - 2 * packed;
        (if t < n * 512 { "colour" } else { "finish" }, t % (n * 512) / 512, t % 512)
    };
    let off = (0..twin.len()).filter(|&i| word(i) != twin[i]).count();
    panic!("{what}: {off} words differ, the first in the {region} of brick {:?} (born by dab {}), word {inner}: {:#x} on the GPU, {:#x} in the twin",
        plan.coords[brick], plan.born_dab[brick] as i32, word(at), twin[at]);
}

/// The replay's bricks against the f64 island: the same bricks made, each voxel within
/// `units`. Returns (bricks made, voxels apart, the furthest apart).
fn against_island(what: &str, result: &ClayGpuReplayResult, cold: &ClayIsland, units: i32) -> (usize, usize, i32) {
    let (mut made, mut off, mut worst) = (0, 0, 0);
    for (b, entry) in result.coords.iter().zip(&result.sdf_entries) {
        let exact = cold.bricks.get(*b);
        assert_eq!(entry.is_some(), exact.is_some(), "{what}: brick {b:?} is made by both or by neither");
        let (Some(entry), Some(exact)) = (entry, exact) else { continue };
        made += 1;
        assert_eq!(kind(entry) == "data", kind(exact) == "data", "{what}: brick {b:?} holds data in both or in neither");
        for i in 0..512 {
            let (q, e) = (entry.voxel(i).unwrap() as i32, exact.voxel(i).unwrap() as i32);
            assert!((q - e).abs() <= units, "{what}: brick {b:?} voxel {i}: {q} on the GPU, {e} in f64");
            off += (q != e) as usize;
            worst = worst.max((q - e).abs());
        }
    }
    assert_eq!(made, cold.bricks.len(), "{what}: every brick of the island");
    (made, off, worst)
}

#[test]
fn clay_gpu_replay_all_brushes_including_grab_and_surface_follow_matches_twin_bit_for_bit() {
    gpu_rig::with_gpu(|cx| {
        register(cx);
        let (node, log) = all_brushes();
        let plan = ClayReplayPlan::from_strokes(PITCH, &log, &f64_base(&node));
        assert_eq!(plan.batches.len(), 32, "32 dabs");
        let ops: std::collections::HashSet<_> = plan.batches.iter().map(|b| std::mem::discriminant(&b.op)).collect();
        assert_eq!(ops.len(), 10, "all ten brushes");
        assert!(plan.dabs() > 32 && plan.batches.iter().any(|b| b.needs_surface_follow_snapshot) && plan.styled, "a grab in its steps, a surface follow, texels");
        let base = ClayPreparedBase::compile(&node).expect("the base lowers");
        let kernels = ClayGpuKernels::new(cx, &base).unwrap_or_else(|e| panic!("clay kernels: {e}"));
        let replay = ClayReplayKernels::new(cx).unwrap_or_else(|e| panic!("clay replay kernels: {e}"));
        let rows = f32_rows(IDENTITY_RIGID);

        let mut pool = Pool::new(0);
        let program = pool.buffer("program", base.program.texels.len() as u64 * 16);
        pool.upload(program, 0, gpu_rig::bytes(&base.program.texels.iter().flatten().map(|f| f.to_bits()).collect::<Vec<_>>()));
        let (mut steps, out) = replay_steps(&kernels, &replay, &mut pool, program, &slot_costs(&base.slots), &[], &plan, rows).unwrap_or_else(|e| panic!("clay replay steps: {e}"));
        steps.push(Output::fixed(out.packed, out.readback_bytes));
        let started = Instant::now();
        let (bytes, stats) = match gpu_rig::run_steps(cx, pool, steps, JobClass::Visible) {
            Finished::Done { output, stats, .. } => (output.expect("the replay's output").to_vec(), stats),
            Finished::Failed { error, .. } => panic!("clay replay failed: {error}"),
        };
        let wall_ms = started.elapsed().as_secs_f64() * 1000.0;

        // 0 LSB against the twin: the base, the field, the colour and the finish, and the
        // same redistance passes a gesture
        let raw = materialize_raw_twin(&base.program, &base.slots, &plan.coords, PITCH, rows);
        let (twin, twin_passes) = replay_twin_words(&plan, &raw);
        assert_replay_bit_exact("all brushes", &plan, &bytes, &twin);
        assert_eq!(*out.passes.borrow(), twin_passes, "the redistance passes each gesture took");
        // at most two units against f64
        let result = decode_replay(&plan.coords, plan.styled, &bytes).unwrap();
        let cold = ClayIsland::from_strokes(PITCH, &log, &f64_base(&node));
        let (made, off, worst) = against_island("all brushes", &result, &cold, 2);
        let painted = result.color_entries.iter().filter(|e| e.is_some()).count();
        assert!(painted > 0 && result.sdf_entries.iter().zip(&result.color_entries).any(|(s, c)| s.is_none() && c.is_some()), "painted bricks, some no dab made");
        assert!(stats.max_job_ms <= gpu_jobs::DISPATCH_LIMIT_MS, "a job of {} ms ({})", stats.max_job_ms, stats.max_job);
        println!("CLAY GPU replay, all brushes: {} dabs ({} records) over {} bricks ({made} made, {painted} painted), 0 LSB vs the twin, {off} of {} voxels apart from f64 by at most {worst}; passes {twin_passes:?}; gpu {:.3} ms in {} jobs / {} submissions, max job {:.3} ms ({}), wall {wall_ms:.1} ms",
            plan.batches.len(), plan.dabs(), plan.coords.len(), made * 512, stats.gpu_ms, stats.jobs, stats.submissions, stats.max_job_ms, stats.max_job);
    });
}

#[test]
fn exact_lattice_mesh_box_replay_matches_twin_and_f64_at_every_pitch() {
    gpu_rig::with_gpu(|cx| {
        register(cx);
        let node = mesh_box([20., 15., 10.]);
        let base = ClayPreparedBase::compile(&node).unwrap();
        let kernels = ClayGpuKernels::new(cx, &base).unwrap();
        let replay = ClayReplayKernels::new(cx).unwrap();
        let rows = f32_rows(IDENTITY_RIGID);
        for pitch in [0.4f32, 0.2, 0.1] {
            let h = f64::from(pitch);
            let mut log = Strokes::new();
            log.begin(StrokeOp::Raise, 1.5 * h, 0.75);
            log.extend(&[[20., 0., -10. + 15. * h]]);
            let plan = ClayReplayPlan::from_strokes(pitch, &log, &f64_base(&node));
            if pitch == 0.4 {
                // At the +x/-z edge, voxel (49, 0, -24) reads the face through an unborn halo.
                let born = |brick| plan.coords.iter().position(|&b| b == brick).map(|i| plan.born_dab[i]);
                assert_eq!(born([6, 0, -3]), Some(0));
                assert_eq!(born([6, 0, -4]), Some(u32::MAX));
            }
            let mut pool = Pool::new(0);
            let (program, meshes) = upload_base(&mut pool, &base);
            let (mut steps, out) = replay_steps(&kernels, &replay, &mut pool, program, &slot_costs(&base.slots), &meshes, &plan, rows).unwrap();
            steps.push(Output::fixed(out.packed, out.readback_bytes));
            let bytes = match gpu_rig::run_steps(cx, pool, steps, JobClass::Visible) {
                Finished::Done { output, .. } => output.unwrap(),
                Finished::Failed { error, .. } => panic!("{pitch} mm replay: {error}"),
            };
            let name = format!("40×30×20 mesh at {pitch} mm");
            let raw = materialize_raw_twin(&base.program, &base.slots, &plan.coords, pitch, rows);
            let (twin, _) = replay_twin_words(&plan, &raw);
            assert_replay_bit_exact(&name, &plan, &bytes, &twin);
            let gpu = decode_replay(&plan.coords, plan.styled, &bytes).unwrap();
            let cold = ClayIsland::from_strokes(pitch, &log, &f64_base(&node));
            against_island(&name, &gpu, &cold, 1);
            if pitch == 0.4 {
                let edge = cold.bricks.get([6, 0, -3]).unwrap().voxel(1);
                assert_eq!(edge, Some(-5657), "both face crossings pin the edge one cell inside");
            }
        }
    });
}

#[test]
fn clay_gpu_bulk_pitch_switch_500_dabs_performance_gate() {
    gpu_rig::with_gpu(|cx| {
        register(cx);
        // a pitch switch: the whole log again at 0.20 mm, materialized and replayed in one item
        let pitch = 0.20;
        let (node, log) = five_hundred_dabs();
        let plan = ClayReplayPlan::from_strokes(pitch, &log, &f64_base(&node));
        assert_eq!(plan.dabs(), 500, "500 dabs");
        let made = plan.born_dab.iter().filter(|b| **b != u32::MAX).count();
        assert!((200..=320).contains(&made), "about 256 bricks made: {made} of {}", plan.coords.len());
        let rows = f32_rows(IDENTITY_RIGID);
        let mut runner = ClayGpuRunner::new();
        let started = Instant::now();
        runner.enqueue_replay(cx, &node, ClayReplayRequest { object: "part".into(), base_key: [9; 32], epoch: 4, from_canonical: rows, plan: plan.clone(), class: JobClass::Interactive }).unwrap();
        while runner.has_work() && !runner.has_replays() { assert!(drive(cx, &mut runner).is_empty(), "a replay is no materialize answer"); }
        let wall_ms = started.elapsed().as_secs_f64() * 1000.0;
        let mut done = runner.take_replays();
        assert_eq!(done.len(), 1, "one replay, one answer");
        let done = done.pop().unwrap();
        assert_eq!((done.object.as_str(), done.base_key, done.epoch, done.pitch, done.dabs), ("part", [9; 32], 4, pitch, 500), "the request it answers");
        let result = done.result.unwrap_or_else(|e| panic!("clay replay: {e}"));
        let stats = result.stats.clone();
        // every dispatch inside the limit
        assert!(stats.max_job_ms <= gpu_jobs::DISPATCH_LIMIT_MS, "a job of {} ms ({})", stats.max_job_ms, stats.max_job);

        // the same as the twin, and as the f64 cold replay within two units
        let base = ClayPreparedBase::compile(&node).unwrap();
        let twin_started = Instant::now();
        let raw = materialize_raw_twin(&base.program, &base.slots, &plan.coords, pitch, rows);
        let (twin_words, twin_passes) = replay_twin_words(&plan, &raw);
        let twin_ms = twin_started.elapsed().as_secs_f64() * 1000.0;
        let twin = decode_replay(&plan.coords, plan.styled, &gpu_rig::bytes(&twin_words)).unwrap();
        assert!(result.sdf_entries == twin.sdf_entries && result.base_entries == twin.base_entries && result.color_entries == twin.color_entries && result.finish_entries == twin.finish_entries, "0 LSB against the twin");
        assert_eq!(done.passes, twin_passes, "the redistance passes each gesture took");
        assert!(twin_passes.len() == 20 && twin_passes.iter().all(|p| (3..=12).contains(p)), "20 gestures of 3 to 12 passes: {twin_passes:?}");
        assert!(twin_passes[0] < 12 && twin_passes.contains(&12), "a host step ends the gentle gesture's redistance early, and runs others to the end: {twin_passes:?}");
        let cold_started = Instant::now();
        let cold = ClayIsland::from_strokes(pitch, &log, &f64_base(&node));
        let cold_ms = cold_started.elapsed().as_secs_f64() * 1000.0;
        let (made, off, worst) = against_island("500 dabs", &result, &cold, 2);
        println!("CLAY GPU pitch switch: 500 dabs at {pitch} mm over {} bricks ({made} made): gpu {:.1} ms in {} jobs / {} submissions (max job {:.3} ms, {}), wall {wall_ms:.1} ms; CPU cold replay (f64 from_strokes) {cold_ms:.1} ms, f32 twin {twin_ms:.1} ms; 0 LSB vs the twin, {off} of {} voxels apart from f64 by at most {worst}; passes {twin_passes:?}",
            plan.coords.len(), stats.gpu_ms, stats.jobs, stats.submissions, stats.max_job_ms, stats.max_job, made * 512);
    });
}
