//! Clay brick materialization on Metal (`clay_gpu`): `ClayMaterialize` + `ClayPack` against
//! their f32 CPU twin, bit for bit, and against the f64 `ClayIsland::materialize_region` within
//! one quantized unit; the same bytes whatever the job split; and the runner that owns these
//! items in the job runtime.
#[path = "support/gpu_rig.rs"]
mod gpu_rig;
use fab_sdf_engine::clay_gpu::{self, decode_materialized, materialize_steps, materialize_twin, ClayGpuKernels, ClayGpuRunner, ClayMaterializeDone, ClayMaterializeRequest, ClayPreparedBase};
use fab_sdf_engine::gpu_jobs::{self, BufRef, Finished, ItemStats, JobClass, JobError, Jobs, Output, Pool};
use fab_sdf_engine::makepad_csg_sdf::clay::{region_brick_coords, AbsentBrick, ClayBrickEntry, ClayIsland, DEFAULT_PITCH_MM, IDENTITY_RIGID};
use fab_sdf_engine::makepad_csg_sdf::mesh_field::{MeshData, MeshField};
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

/// A B-Rep box as a mesh, 8 mm a side: `op::MESH`, which resumes.
fn mesh_box() -> SdfNode {
    let positions = (0..8).map(|i| [if i & 1 == 0 { -4.0 } else { 4.0 }, if i & 2 == 0 { -4.0 } else { 4.0 }, if i & 4 == 0 { -4.0 } else { 4.0 }]).collect();
    let triangles = [[0, 2, 3, 1], [4, 5, 7, 6], [0, 1, 5, 4], [2, 6, 7, 3], [0, 4, 6, 2], [1, 3, 7, 5]].iter().flat_map(|q| [[q[0], q[1], q[2]], [q[0], q[2], q[3]]]).collect();
    SdfNode::Mesh(Arc::new(MeshField::new(MeshData { positions, triangles })))
}

fn f32_rows(frame: Frame) -> [[f32; 4]; 3] {
    frame.map(|r| r.map(|v| v as f32))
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
        let upload = |pool: &mut Pool, name: &'static str, words: Vec<u32>| -> BufRef {
            let b = pool.buffer(name, words.len() as u64 * 4);
            pool.upload(b, 0, gpu_rig::bytes(&words));
            b
        };
        let program = upload(&mut pool, "program", self.base.program.texels.iter().flatten().map(|f| f.to_bits()).collect());
        let meshes: Vec<(LiveId, BufRef)> = self.base.slots.iter().enumerate().filter_map(|(i, s)| s.mesh_asset().map(|a| (i, a)))
            .map(|(i, a)| (mesh::binding(i), upload(&mut pool, "mesh", a.words.iter().flatten().copied().collect()))).collect();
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
        for (name, node, frame, bounded) in [("analytic CSG + gyroid", analytic(), turned(), true), ("mesh box", mesh_box(), IDENTITY_RIGID, false)] {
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
        let meshed = Case::new(cx, mesh_box(), IDENTITY_RIGID);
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
        if !done.is_empty() || !runner.has_work() { return done; }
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
