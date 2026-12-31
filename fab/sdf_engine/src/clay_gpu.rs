//! Bulk clay brick materialization on the GPU (Fab Sculpt slice 5A-1): the pristine base field
//! of many 8 x 8 x 8 bricks sampled and quantized in two kernels, read back in one output, and
//! decoded into the `ClayBrickEntry`s a [`ClayIsland`](makepad_csg_sdf::clay::ClayIsland)
//! installs.
//!
//! - `mod.sdf.ClayMaterialize`: one base sample per voxel through the plane sampler's
//!   resumable evaluator, into `raw_sdf` (unclamped f32, 512 a brick; a replay binds it later
//!   as its pristine base). A bounded program runs in plain passes, any other resumes under
//!   `mod.sdf.Jobs`.
//! - `mod.sdf.ClayPack`: one workgroup per brick quantizes its 512 distances to the band's
//!   i16 units, two a word, and classifies the brick (data, solid inside, empty outside).
//! - [`materialize_twin`]: the same f32 operations on the CPU, bit for bit; against the f64
//!   `ClayIsland::materialize_region` both stay within one quantized unit.
//! - [`ClayGpuRunner`]: the owner of these items in the job runtime, driven by completions.
//!
//! Cost: 512 samples a brick at the program's cost; nothing runs per frame. The UI thread
//! builds a request (a few words a brick), and decodes its readback (1028 bytes a brick).
use crate::gpu_jobs::{label, Allocation, BufRef, CountWord, Elements, Finished, ItemId, ItemStats, JobClass, JobError, Jobs, Output, OutputBytes, Pass, Pool, Step, WorkItem};
use crate::kernel::{self, ComputeBake, KernelSlot};
use crate::mesh::{self, MeshGpu};
use crate::plane::{bounded, program_cost, sample_ceiling, slot_costs, RESUME_SLOTS, ROUND_BUDGET};
use crate::program::{lower_unscaled, LowerError, Program};
use makepad_csg_sdf::clay::{apply_rigid, clay_color_tables, stroke_op_to_clay, AbsentBrick, AnchorStatus, ClayAnchor, ClayBrick, ClayIsland, ClayBrickEntry, ClayBrushOp, ClayDab, ClayReplayBrick, BAND_HALF_CELLS, MAX_REDISTANCE_PASSES, QUANT_MAX, UNITS};
use makepad_csg_sdf::clay_regen::stroke_in_canonical;
use makepad_csg_sdf::strokes::{Stroke, Strokes};
use makepad_csg_sdf::SdfNode;
use makepad_draw::*;
use std::{cell::{Cell, RefCell}, collections::HashMap, rc::Rc, sync::{atomic::{AtomicU64, Ordering}, Arc}};

/// Minimum missing brick count to prefer GPU bulk materialization over CPU worker.
pub const GPU_MATERIALIZE_THRESHOLD: usize = 32;
/// `ClayPack` per-brick summary values in `packed[bi * PACKED_BRICK_WORDS]`.
pub const SUMMARY_DATA: u32 = 0;
pub const SUMMARY_SOLID: u32 = 1;
pub const SUMMARY_EMPTY: u32 = 2;
/// Words per brick in the packed readback buffer: `[summary, i16x2[256]]` = 257 u32s (1028 B).
pub const PACKED_BRICK_WORDS: usize = 257;
/// Voxels of one brick.
const BRICK_VOXELS: usize = 512;
/// Work units of packing one brick (its 512 voxels), and the most bricks of one pack job.
const PACK_COST: u32 = 512;
const PACK_CEILING: u32 = 4096;
/// Kernel sets and prepared bases a runner keeps before it drops the ones no item uses.
const KERNEL_SETS_KEPT: usize = 16;
const BASES_KEPT: usize = 8;

// The pack kernel's literals: the band's quantized ends and the units of one cell.
const _: () = assert!(QUANT_MAX == 32000 && UNITS == 8000.0 && BAND_HALF_CELLS == 4.0);

/// Owner ID namespace disjoint from `trace.rs` (`1..`) and `gpu_rig.rs` (`1 << 40`).
static CLAY_OWNER: AtomicU64 = AtomicU64::new(1 << 48);

script_mod! {
    use mod.pod.*
    use mod.math.*
    use mod.shader

    // One base sample per voxel: element e is voxel e & 511 (x + 8 y + 64 z) of brick e >> 9,
    // at lattice point brick_origins[brick] + (x, y, z), times the pitch, through the frame
    // rows (canonical to the base's frame). raw_sdf[e] = the program's value, unclamped.
    // params_u = (voxels, bricks, 0, 0); frame = the three rows, then (pitch, band, units, 0).
    // A bounded program runs in plain passes (dispatch_range.w = 1, no continuation); any
    // other resumes under mod.sdf.Jobs. The evaluator is mod.sdf.PlaneSample's, op for op.
    mod.sdf.ClayMaterialize = {
        ..mod.sdf.Jobs
        precise_math: true
        workgroup_size: 64
        params_u: shader.uniform(vec4u)
        brick_origins: shader.buffer(vec4f)
        frame: shader.buffer(vec4f)
        slot_costs: shader.buffer(u32)
        raw_sdf: shader.buffer_rw(f32)
        op_cost: fn(code: f32, h: vec4) -> u32 {
            if code < 0.5 { return u32(#(crate::plane::cost::PRIM)) }
            if code < 1.5 { return u32(#(crate::plane::cost::XFORM_PUSH)) }
            if code < 2.5 { return u32(#(crate::plane::cost::POP)) }
            if code < 3.5 { return u32(#(crate::plane::cost::DEFORM_PUSH)) }
            if code < 4.5 { return u32(#(crate::plane::cost::POP)) }
            if code < 5.5 { return u32(#(crate::plane::cost::FOLD)) }
            if code < 10.5 { return u32(#(crate::plane::cost::SMALL)) }
            if code < 11.5 { return max(self.slot_costs[u32(h.y)], 1u) }
            if code < 12.5 { return u32(#(crate::plane::cost::SMALL)) }
            if code < 15.5 { return u32(#(crate::plane::cost::START)) }
            if code < 16.5 { return u32(#(crate::plane::cost::TEX)) }
            return u32(#(crate::plane::cost::SMALL))
        }
        // One BVH node per step (validated leaves hold at most eight triangles):
        // (finished, value, cost, 0).
        mesh_step: fn(task: u32, slot: u32, p: vec3) -> vec4 {
            let h = self.mesh_read(slot, 0u)
            let state = task + 144u
            var phase = self.continuations[state]
            var count = self.continuations[state + 1u]
            var best = asfloat(self.continuations[state + 2u])
            var winding = asfloat(self.continuations[state + 3u])
            if count == 0u {
                if phase == 1u {
                    if winding > 0.5 { best = asfloat(asuint(best) ^ 2147483648u) }
                    return vec4(1.0, best, f32(#(crate::plane::cost::START)), 0.0)
                }
                phase = 1u; count = 1u; self.continuations[task + 160u] = 0u
            }
            if h.x == 0u { return vec4(1.0, best, f32(#(crate::plane::cost::START)), 0.0) }
            count -= 1u
            let node = self.continuations[task + 160u + count]
            let at = 1u + node * 4u
            var visit = true
            var spent = u32(#(crate::plane::cost::MESH_PRUNED))
            if phase == 0u {
                if self.mesh_box(slot, node, p) >= best * best { visit = false }
            } else {
                let d = self.mesh_xyz(slot, at + 3u) - p
                let dl = self.len3(d.x, d.y, d.z)
                let radius = asfloat(self.mesh_read(slot, at + 3u).w)
                if dl > 2.0 * radius && dl > 0.0 {
                    winding += self.mesh_dot(self.mesh_xyz(slot, at + 2u), d) / (12.566370964050293 * dl * dl * dl)
                    visit = false
                }
            }
            if visit {
                let left = self.mesh_read(slot, at).w
                let right = self.mesh_read(slot, at + 1u).w
                if self.mesh_read(slot, at + 2u).w != 0u {
                    for triangle in 0..8u {
                        let i = left + triangle
                        if i >= right { break }
                        let t = self.mesh_read(slot, h.z + self.mesh_read(slot, h.w + i).x)
                        let a = self.mesh_xyz(slot, h.y + t.x)
                        let b = self.mesh_xyz(slot, h.y + t.y)
                        let c = self.mesh_xyz(slot, h.y + t.z)
                        if phase == 0u {
                            let d = p - self.mesh_closest(p, a, b, c)
                            let dl = self.len3(d.x, d.y, d.z)
                            if dl < best { best = dl }
                        } else { winding += self.mesh_angle(p, a, b, c) }
                        spent += u32(#(crate::plane::cost::MESH_TRIANGLE))
                    }
                } else {
                    var a = left; var b = right
                    if phase == 0u {
                        if self.mesh_box(slot, left, p) < self.mesh_box(slot, right, p) { a = right; b = left }
                    }
                    self.continuations[task + 160u + count] = a
                    self.continuations[task + 161u + count] = b
                    count += 2u
                    spent = u32(#(crate::plane::cost::MESH_INNER))
                }
            }
            self.continuations[state] = phase; self.continuations[state + 1u] = count
            self.continuations[state + 2u] = asuint(best); self.continuations[state + 3u] = asuint(winding)
            return vec4(0.0, 0.0, f32(spent), 0.0)
        }
        links_step: fn(task: u32, base: u32, q: vec3) -> vec4 {
            let h = self.program[base]
            let r = h.x; let reach = h.y
            let origin = self.program[base + 4u].xyz
            let dim_words = self.program[base + 5u]
            let dims = vec3u(asuint(dim_words.x), asuint(dim_words.y), asuint(dim_words.z))
            let offset_words = self.program[base + 6u]
            let offsets = vec3u(asuint(offset_words.x), asuint(offset_words.y), asuint(offset_words.z))
            let lo = max(floor((q - reach - r - origin) / reach), vec3(0.0))
            let hi = min(floor((q + reach + r - origin) / reach), vec3(f32(dims.x - 1u), f32(dims.y - 1u), f32(dims.z - 1u)))
            let state = task + 192u
            var cell = self.continuations[state]; var member = self.continuations[state + 1u]
            var best = asfloat(self.continuations[state + 2u]); var slot = asfloat(self.continuations[state + 3u])
            if cell == 64u {
                let out = max(max(self.program[base + 2u].xyz - q, q - self.program[base + 3u].xyz), vec3(0.0))
                let d_box = self.len3(out.x, out.y, out.z)
                var d = min(best, reach)
                if d_box > 0.0 { d = max(d_box, d) }
                if h.z != 0.0 {
                    let n = self.program[base + 1u]
                    d = max(d, n.w - ((n.x * q.x + n.y * q.y) + n.z * q.z))
                }
                return vec4(1.0, d, slot, 0.0)
            }
            let x = lo.x + f32(cell % 4u)
            let y = lo.y + f32((cell / 4u) % 4u)
            let z = lo.z + f32(cell / 16u)
            if x > hi.x || y > hi.y || z > hi.z { cell += 1u; member = 0u }
            else {
                let c = (u32(z) * dims.y + u32(y)) * dims.x + u32(x)
                let start = self.links_bits(base, offsets.x + c)
                let end = self.links_bits(base, offsets.x + c + 1u)
                if member >= asuint(h.w) || start + member >= end { cell += 1u; member = 0u }
                else {
                    let at = offsets.z + self.links_bits(base, offsets.y + start + member) * 7u
                    let a = vec3(self.links_word(base, at), self.links_word(base, at + 1u), self.links_word(base, at + 2u))
                    let b = vec3(self.links_word(base, at + 3u), self.links_word(base, at + 4u), self.links_word(base, at + 5u))
                    let ab = b - a; let ap = q - a
                    let l2 = (ab.x * ab.x + ab.y * ab.y) + ab.z * ab.z
                    var t = 0.0
                    if l2 > 0.0 { t = self.clamp01(((ap.x * ab.x + ap.y * ab.y) + ap.z * ab.z) / l2) }
                    let d = self.len3(ap.x - ab.x * t, ap.y - ab.y * t, ap.z - ab.z * t) - r
                    if d < best { best = d; slot = f32(self.links_bits(base, at + 6u)) }
                    member += 1u
                }
            }
            self.continuations[state] = cell; self.continuations[state + 1u] = member
            self.continuations[state + 2u] = asuint(best); self.continuations[state + 3u] = asuint(slot)
            return vec4(0.0)
        }
        // The program at (x, y, z) under this invocation's budget: (finished, value). An
        // unfinished sample keeps its interpreter state in the continuation at `task` and
        // resumes there; a plain pass (task NONE) runs a bounded program to its end.
        field: fn(task: u32, x: f32, y: f32, zz: f32) -> vec2 {
            let base = 0.0; let masks = 0u; let cell = 0.0
            var known = 0u
            var ones = 0u
            var px = x
            var py = y
            var pz = zz
            var vs = array(0f, 0f, 0f, 0f, 0f, 0f, 0f, 0f, 0f, 0f, 0f, 0f, 0f, 0f, 0f, 0f)
            var ss = array(0f, 0f, 0f, 0f, 0f, 0f, 0f, 0f, 0f, 0f, 0f, 0f, 0f, 0f, 0f, 0f)
            var sx8 = array(0f, 0f, 0f, 0f, 0f, 0f, 0f, 0f)
            var sy8 = array(0f, 0f, 0f, 0f, 0f, 0f, 0f, 0f)
            var sz8 = array(0f, 0f, 0f, 0f, 0f, 0f, 0f, 0f)
            var ms = array(0f, 0f, 0f, 0f, 0f, 0f, 0f, 0f)
            var vn = 0i
            var pn = 0i
            var mn = 0i
            let len = self.fetch(0.0).x
            var pc = 1.0
            var phase = 1u
            var budget = 4294967295u
            if task != 4294967295u {
                phase = self.continuations[task + 64u]
                budget = self.continuations[task + 63u]
            }
            if phase == 0u { phase = 1u }
            else if task != 4294967295u {
                pc = asfloat(self.continuations[task + 65u])
                px = asfloat(self.continuations[task + 66u]); py = asfloat(self.continuations[task + 67u]); pz = asfloat(self.continuations[task + 68u])
                vn = i32(self.continuations[task + 69u]); pn = i32(self.continuations[task + 70u]); mn = i32(self.continuations[task + 71u])
                for i in 0..16u { vs[i] = asfloat(self.continuations[task + 80u + i]); ss[i] = asfloat(self.continuations[task + 96u + i]) }
                for i in 0..8u {
                    sx8[i] = asfloat(self.continuations[task + 112u + i]); sy8[i] = asfloat(self.continuations[task + 120u + i])
                    sz8[i] = asfloat(self.continuations[task + 128u + i]); ms[i] = asfloat(self.continuations[task + 136u + i])
                }
            }
            for instruction in 0..u32(#(crate::plane::CALL_OPS)) {
                if pc >= len || budget == 0u { break }
                let h = self.fetch(base + pc)
                let code = h.x
                var spent = 0u
                if phase == 2u {
                    let value = self.mesh_step(task, u32(h.y), vec3(px, py, pz))
                    spent = u32(value.z)
                    if value.x != 0.0 {
                        vs[vn] = value.y
                        if mn > 0i { ss[vn] = ms[mn - 1i] } else { ss[vn] = 0.0 }
                        vn += 1i; pc += 1.0; phase = 1u
                    }
                } else if phase == 3u {
                    let value = self.links_step(task, u32(base) + asuint(h.y), vec3(px, py, pz))
                    spent = u32(#(crate::plane::cost::LINKS_STEP))
                    if value.x != 0.0 {
                        vs[vn] = value.y
                        if value.z != 0.0 { ss[vn] = value.z }
                        else if mn > 0i { ss[vn] = ms[mn - 1i] } else { ss[vn] = 0.0 }
                        vn += 1i; pc += 1.0; phase = 1u
                    }
                } else {
                    spent = self.op_cost(code, h)
                    if code < 0.5 {
                        vs[vn] = self.prim(base + pc, px, py, pz)
                        if mn > 0i { ss[vn] = ms[mn - 1i] } else { ss[vn] = 0.0 }
                        vn = vn + 1i
                        pc = pc + 3.0
                    } else if code < 1.5 {
                        sx8[pn] = px
                        sy8[pn] = py
                        sz8[pn] = pz
                        pn = pn + 1i
                        let r0 = self.fetch(base + pc + 1.0)
                        let r1 = self.fetch(base + pc + 2.0)
                        let r2 = self.fetch(base + pc + 3.0)
                        let nx = ((r0.x * px + r0.y * py) + r0.z * pz) + r0.w
                        let ny = ((r1.x * px + r1.y * py) + r1.z * pz) + r1.w
                        let nz = ((r2.x * px + r2.y * py) + r2.z * pz) + r2.w
                        px = nx
                        py = ny
                        pz = nz
                        pc = pc + 4.0
                    } else if code < 2.5 {
                        pn = pn - 1i
                        px = sx8[pn]
                        py = sy8[pn]
                        pz = sz8[pn]
                        vs[vn - 1i] = vs[vn - 1i] * h.y
                        pc = pc + 1.0
                    } else if code < 3.5 {
                        sx8[pn] = px
                        sy8[pn] = py
                        sz8[pn] = pz
                        pn = pn + 1i
                        let x0 = px
                        let y0 = py
                        let z0 = pz
                        if h.y < 0.5 {
                            let e = self.psc(h.z * y0)
                            px = e.y * x0 + e.x * z0
                            pz = e.y * z0 - e.x * x0
                        } else if h.y < 1.5 {
                            let e = self.psc(h.z * x0)
                            px = e.y * x0 + e.x * y0
                            py = e.y * y0 - e.x * x0
                        } else if h.y < 2.5 {
                            let k = 1.0 / max(1.0 + h.z * y0, 0.001)
                            px = x0 * k
                            pz = z0 * k
                        } else if h.w < 0.5 {
                            px = abs(x0)
                        } else if h.w < 1.5 {
                            py = abs(y0)
                        } else {
                            pz = abs(z0)
                        }
                        pc = pc + 1.0
                    } else if code < 4.5 {
                        pn = pn - 1i
                        px = sx8[pn]
                        py = sy8[pn]
                        pz = sz8[pn]
                        vs[vn - 1i] = vs[vn - 1i] / h.y
                        pc = pc + 1.0
                    } else if code < 5.5 {
                        let e = vs[vn - 1i]
                        let se = ss[vn - 1i]
                        let d = vs[vn - 2i]
                        let sd = ss[vn - 2i]
                        vn = vn - 1i
                        var v = 0.0
                        var s = sd
                        if h.y < 0.5 {
                            v = self.smin(d, e, h.z)
                            if e < d { s = se }
                        } else if h.y < 1.5 {
                            v = 0.0 - self.smin(0.0 - d, e, h.z)
                        } else {
                            v = 0.0 - self.smin(0.0 - d, 0.0 - e, h.z)
                            if e > d { s = se }
                        }
                        vs[vn - 1i] = v
                        ss[vn - 1i] = s
                        pc = pc + 1.0
                    } else if code < 6.5 {
                        vs[vn - 1i] = abs(vs[vn - 1i]) - h.y
                        pc = pc + 1.0
                    } else if code < 7.5 {
                        vs[vn - 1i] = vs[vn - 1i] - h.y
                        pc = pc + 1.0
                    } else if code < 8.5 {
                        ms[mn] = h.y
                        mn = mn + 1i
                        pc = pc + 1.0
                    } else if code < 9.5 {
                        mn = mn - 1i
                        pc = pc + 1.0
                    } else if code < 10.5 {
                        // MAT_WITHIN: the region's distance is on top
                        vn = vn - 1i
                        if vs[vn] > 0.0 {
                            if mn > 0i { ms[mn] = ms[mn - 1i] } else { ms[mn] = 0.0 }
                        } else {
                            ms[mn] = h.y
                        }
                        mn = mn + 1i
                        pc = pc + 1.0
                    } else if code < 11.5 {
                        // KERNEL: slot h.y, h.z parameter texels
                        vs[vn] = self.kernel_at(base + pc, h.y, px, py, pz)
                        if mn > 0i { ss[vn] = ms[mn - 1i] } else { ss[vn] = 0.0 }
                        vn = vn + 1i
                        pc = pc + 1.0 + h.z
                    } else if code < 12.5 {
                        vs[vn - 1i] = vs[vn - 1i] * h.y
                        pc = pc + 1.0
                    } else if code < 14.5 {
                        phase = 2u
                        self.continuations[task + 144u] = 0u; self.continuations[task + 145u] = 1u
                        self.continuations[task + 146u] = 2139095040u; self.continuations[task + 147u] = 0u
                        self.continuations[task + 160u] = 0u
                    } else if code < 15.5 {
                        phase = 3u
                        self.continuations[task + 192u] = 0u; self.continuations[task + 193u] = 0u
                        self.continuations[task + 194u] = 2139095040u; self.continuations[task + 195u] = 0u
                    } else if code < 16.5 {
                        // TEX: the pattern's values on top (3 for triplanar, else 1), the source's
                        // value below them and, with the gradient, its four corners below that.
                        let a = self.fetch(base + pc + 1.0)
                        let m = self.fetch(base + pc + 2.0)
                        var np = 1i
                        if h.y > 0.5 { np = 3i }
                        var si = vn - np - 1i
                        var at = si
                        let o = u32(a.z)
                        var mm = 0.0
                        var t = 0.0
                        if o < 16u && ((masks >> o) & 1u) != 0u {
                            mm = f32((masks >> (o + 16u)) & 1u)
                            if mm > 0.5 { t = vs[vn - 1i] } else { si = vn - 1i }
                            at = si
                        } else {
                            var gx = 0.0
                            var gy = 0.0
                            var gz = 0.0
                            if h.z > 0.5 {
                                let g0 = vs[si - 4i]
                                let g1 = vs[si - 3i]
                                let g2 = vs[si - 2i]
                                let g3 = vs[si - 1i]
                                gx = (((g0 - g1) - g2) + g3) * a.y
                                gy = (((0.0 - g0) - g1) + g2 + g3) * a.y
                                gz = (((0.0 - g0) + g1) - g2 + g3) * a.y
                                at = si - 4i
                            }
                            let mt0 = self.clamp01((m.y - gy) / (m.y - m.x))
                            let mb0 = self.clamp01((m.w + gy) / (m.w - m.z))
                            let mt = (mt0 * mt0) * (3.0 - 2.0 * mt0)
                            let mb = (mb0 * mb0) * (3.0 - 2.0 * mb0)
                            mm = mt * mb
                            if cell > 0.0 && o < 16u && np == 1i && h.z > 0.5 {
                                let reach = (4.33 * cell) * a.y + 0.0001
                                let one = gy >= reach - m.z && gy <= m.x - reach
                                if one || gy >= m.y + reach || gy <= (0.0 - m.w) - reach {
                                    known = known | (1u << o)
                                    if one { ones = ones | (1u << o) }
                                }
                            }
                            t = vs[vn - 1i]
                            if np == 3i {
                                let n = max((gx * gx + gy * gy) + gz * gz, 1.0)
                                t = (((gx * gx) / n) * vs[vn - 3i] + ((gy * gy) / n) * vs[vn - 2i]) + ((gz * gz) / n) * vs[vn - 1i]
                            }
                        }
                        let sd = ss[si]
                        vs[at] = (vs[si] + h.w * (mm * t)) * a.x
                        ss[at] = sd
                        vn = at + 1i
                        pc = pc + 3.0
                    } else {
                        // GRAD or PAT: h.y texels follow that known masks skip
                        let o = u32(h.z)
                        var skip = false
                        if o < 16u && ((masks >> o) & 1u) != 0u {
                            skip = code < 17.5 || ((masks >> (o + 16u)) & 1u) == 0u
                        }
                        pc = pc + 1.0
                        if skip { pc = pc + h.y }
                    }
                }
                budget -= min(spent, budget)
            }
            if task == 4294967295u {
                if pc >= len { return vec2(1.0, vs[0u]) }
                return vec2(0.0)
            }
            self.continuations[task + 63u] = budget
            if pc >= len { self.continuations[task + 64u] = 0u; return vec2(1.0, vs[0u]) }
            self.continuations[task + 64u] = phase
            self.continuations[task + 65u] = asuint(pc)
            self.continuations[task + 66u] = asuint(px); self.continuations[task + 67u] = asuint(py); self.continuations[task + 68u] = asuint(pz)
            self.continuations[task + 69u] = u32(vn); self.continuations[task + 70u] = u32(pn); self.continuations[task + 71u] = u32(mn)
            for i in 0..16u { self.continuations[task + 80u + i] = asuint(vs[i]); self.continuations[task + 96u + i] = asuint(ss[i]) }
            for i in 0..8u {
                self.continuations[task + 112u + i] = asuint(sx8[i]); self.continuations[task + 120u + i] = asuint(sy8[i])
                self.continuations[task + 128u + i] = asuint(sz8[i]); self.continuations[task + 136u + i] = asuint(ms[i])
            }
            return vec2(0.0)
        }
        // Voxel e at continuation `task` (NONE in a plain pass): whether its value is written.
        sample: fn(e: u32, task: u32) -> bool {
            let bi = e >> 9u
            let li = e & 511u
            let orig = self.brick_origins[bi]
            let h = self.frame[3u].x
            let gx = (orig.x + f32(li & 7u)) * h
            let gy = (orig.y + f32((li >> 3u) & 7u)) * h
            let gz = (orig.z + f32(li >> 6u)) * h
            let r0 = self.frame[0u]; let r1 = self.frame[1u]; let r2 = self.frame[2u]
            let x = ((r0.x * gx + r0.y * gy) + r0.z * gz) + r0.w
            let y = ((r1.x * gx + r1.y * gy) + r1.z * gz) + r1.w
            let z = ((r2.x * gx + r2.y * gy) + r2.z * gz) + r2.w
            let v = self.field(task, x, y, z)
            if v.x == 0.0 { return false }
            self.raw_sdf[e] = v.y
            return true
        }
        main: fn() {
            if self.dispatch_range.w == 1u {
                if global_id().x >= self.dispatch_range.y { return }
                let e = self.dispatch_range.x + global_id().x
                if e >= self.params_u.x { return }
                if self.sample(e, 4294967295u) { return }
                return
            }
            if self.control() { return }
            let e = self.index()
            if e == 4294967295u { return }
            if !self.begin() { return }
            if e >= self.params_u.x { self.done(); return }
            if self.sample(e, self.task()) { self.done() }
        }
    }

    // One workgroup per brick ([`Pass::lanes`]): thread li quantizes voxels 8 li .. 8 li + 8 of
    // raw_sdf into packed[brick * 257 + 1 + 4 li ..], two i16 a word, and the group's flags
    // (1: every voxel inside the band's far side, 2: every voxel outside it) reduce to
    // packed[brick * 257] (SUMMARY_*). params_u = (bricks, 0, 0, 0); frame as ClayMaterialize's.
    mod.sdf.ClayPack = {
        precise_math: true
        workgroup_size: 64
        dispatch_range: shader.uniform(vec4u)
        params_u: shader.uniform(vec4u)
        frame: shader.buffer(vec4f)
        raw_sdf: shader.buffer(f32)
        packed: shader.buffer_rw(u32)
        part: shader.workgroup(u32, 64)
        // d in units of h / 8000, rounded half away from zero, as the low 16 bits of an i16.
        // a - floor(a) is exact (Sterbenz), so the tie test never rounds: floor(a + 0.5) does.
        quantize_u16: fn(d: f32, h: f32, band: f32) -> u32 {
            if d < 0.0 - band { return 33536u }
            if d > band { return 32000u }
            if d >= 0.0 - band && d <= band {
                let s = (d / h) * 8000.0
                let a = abs(s)
                let lo = floor(a)
                var mag = u32(lo)
                if a - lo >= 0.5 { mag = mag + 1u }
                mag = min(mag, 32000u)
                if mag == 0u { return 0u }
                if s < 0.0 { return 65536u - mag }
                return mag
            }
            return 0u
        }
        main: fn() {
            if group_id().x >= self.dispatch_range.y { return }
            let bi = self.dispatch_range.x + group_id().x
            if bi >= self.params_u.x { return }
            let li = local_index()
            let h = self.frame[3u].x
            let band = self.frame[3u].y
            var flags = 3u
            for k in 0..4u {
                let j = li * 4u + k
                let d0 = self.raw_sdf[bi * 512u + j * 2u]
                let d1 = self.raw_sdf[bi * 512u + j * 2u + 1u]
                // a NaN is neither inside nor outside
                let in0 = d0 < 0.0 - band
                let in1 = d1 < 0.0 - band
                let out0 = d0 > band
                let out1 = d1 > band
                if !in0 { flags = flags & 2u }
                if !in1 { flags = flags & 2u }
                if !out0 { flags = flags & 1u }
                if !out1 { flags = flags & 1u }
                self.packed[bi * 257u + 1u + j] = self.quantize_u16(d0, h, band) | (self.quantize_u16(d1, h, band) << 16u)
            }
            self.part[li] = flags
            barrier()
            var step = 32u
            for r in 0..6u {
                if li < step { self.part[li] = self.part[li] & self.part[li + step] }
                barrier()
                step = step / 2u
            }
            if li == 0u {
                var summary = 0u
                if (self.part[0u] & 1u) != 0u { summary = 1u }
                else if (self.part[0u] & 2u) != 0u { summary = 2u }
                self.packed[bi * 257u] = summary
            }
        }
    }

    // ---- bulk replay (slice 5A-2) -------------------------------------------------------
    // The replay kernels share these uniforms: params_u = (record or batch, gesture, mode,
    // counts word), lists = (the pass's list offset in `list`, its length, the brick table's
    // mask, bricks), params_f = (pitch, segment epsilon, follow epsilon, 0). A field word is
    // its quantized value + 32768; brick coordinates are stored + 2^20, a voxel's + 2^23.
    // brick_meta = (kind: 0 unborn, 1 solid, 2 empty, 3 data; born dab; dirty gesture; the
    // low word of the largest squared gradient), its high word in brick_grad_hi.

    // The field as the dab and redistance kernels read it: a made brick's words, the base in
    // the band where no dab made the brick yet.
    mod.sdf.ClayField = {
        precise_math: true
        workgroup_size: 64
        dispatch_range: shader.uniform(vec4u)
        params_u: shader.uniform(vec4u)
        lists: shader.uniform(vec4u)
        params_f: shader.uniform(vec4f)
        list: shader.buffer(u32)
        brick_coords: shader.buffer(vec4u)
        brick_lut: shader.buffer(vec4u)
        brick_meta: shader.buffer(vec4u)
        base_raw_sdf: shader.buffer(f32)
        sdf_state: shader.buffer(u32)
        clamp01: fn(x: f32) -> f32 {
            return min(max(x, 0.0), 1.0)
        }
        len3: fn(x: f32, y: f32, z: f32) -> f32 {
            return sqrt((x * x + y * y) + z * z)
        }
        smin: fn(a: f32, b: f32, k: f32) -> f32 {
            if k <= 0.0 { return min(a, b) }
            let h = self.clamp01(0.5 + (0.5 * (b - a)) / k)
            return (b + (a - b) * h) - (k * h) * (1.0 - h)
        }
        find: fn(bx: u32, by: u32, bz: u32) -> u32 {
            let mask = self.lists.z
            var i = ((bx * 73856093u) ^ (by * 19349663u)) ^ (bz * 83492791u)
            i = (i ^ (i >> 15u)) & mask
            var found = 4294967295u
            for probe in 0..64u {
                let e = self.brick_lut[i]
                if e.w == 4294967295u { break }
                if e.x == bx && e.y == by && e.z == bz { found = e.w; break }
                i = (i + 1u) & mask
            }
            return found
        }
        brick_ref: fn(gx: u32, gy: u32, gz: u32, own: u32) -> u32 {
            let c = self.brick_coords[own]
            if (gx >> 3u) == c.x && (gy >> 3u) == c.y && (gz >> 3u) == c.z { return own }
            return self.find(gx >> 3u, gy >> 3u, gz >> 3u)
        }
        // Signed lattice units, including a halo brick that has yet to be materialized.
        lattice_q: fn(bi: u32, li: u32) -> f32 {
            if bi == 4294967295u { return 32000.0 }
            let k = bi * 512u + li
            if self.brick_meta[bi].x == 0u { return f32(self.quant(self.base_raw_sdf[k], self.params_f.x)) - 32768.0 }
            return f32(self.sdf_state[k]) - 32768.0
        }
        lattice: fn(bi: u32, li: u32) -> f32 {
            return self.lattice_q(bi, li) * (self.params_f.x / 8000.0)
        }
        lattice_g_q: fn(gx: u32, gy: u32, gz: u32, own: u32) -> f32 {
            return self.lattice_q(self.brick_ref(gx, gy, gz, own), (gx & 7u) + ((gy & 7u) << 3u) + ((gz & 7u) << 6u))
        }
        lattice_g: fn(gx: u32, gy: u32, gz: u32, own: u32) -> f32 {
            return self.lattice_g_q(gx, gy, gz, own) * (self.params_f.x / 8000.0)
        }
        // The field at p, trilinear over the lattice.
        sample: fn(p: vec3, own: u32) -> f32 {
            let h = self.params_f.x
            let cx = p.x / h
            let cy = p.y / h
            let cz = p.z / h
            let fx = floor(cx)
            let fy = floor(cy)
            let fz = floor(cz)
            let tx = cx - fx
            let ty = cy - fy
            let tz = cz - fz
            let vx = u32(fx + 8388608.0)
            let vy = u32(fy + 8388608.0)
            let vz = u32(fz + 8388608.0)
            var sum = 0.0
            for i in 0..8u {
                let ox = i & 1u
                let oy = (i >> 1u) & 1u
                let oz = (i >> 2u) & 1u
                var wx = 1.0 - tx
                var wy = 1.0 - ty
                var wz = 1.0 - tz
                if ox == 1u { wx = tx }
                if oy == 1u { wy = ty }
                if oz == 1u { wz = tz }
                let w = (wx * wy) * wz
                if w != 0.0 { sum = sum + w * self.lattice_g(vx + ox, vy + oy, vz + oz, own) }
            }
            return sum
        }
        // d in units of h / 8000, rounded half away from zero into the band, + 32768.
        quant: fn(d: f32, h: f32) -> u32 {
            let s = (d / h) * 8000.0
            let a = abs(s)
            if !(a > 0.0) { return 32768u }
            var mag = 32000u
            if a < 32000.0 {
                let lo = floor(a)
                mag = u32(lo)
                if a - lo >= 0.5 { mag = mag + 1u }
            }
            if s < 0.0 { return 32768u - mag }
            return 32768u + mag
        }
        // The face neighbours of voxel i of brick bi on an axis, in cells.
        axis_pair: fn(bi: u32, i: u32, gx: u32, gy: u32, gz: u32, axis: u32) -> vec2 {
            let step = 1u << (3u * axis)
            let local = (i >> (3u * axis)) & 7u
            var dx = 0u
            var dy = 0u
            var dz = 0u
            if axis == 0u { dx = 1u } else if axis == 1u { dy = 1u } else { dz = 1u }
            var a = 0.0
            var z = 0.0
            if local > 0u { a = (f32(self.sdf_state[bi * 512u + i - step]) - 32768.0) / 8000.0 }
            else { a = self.lattice_g_q(gx - dx, gy - dy, gz - dz, bi) / 8000.0 }
            if local < 7u { z = (f32(self.sdf_state[bi * 512u + i + step]) - 32768.0) / 8000.0 }
            else { z = self.lattice_g_q(gx + dx, gy + dy, gz + dz, bi) / 8000.0 }
            return vec2(a, z)
        }
    }

    // One dab record over the voxels of its listed bricks: element e is voxel e & 511 of the
    // brick list[lists.x + (e >> 9)]. It reads the state and writes the scratch at e (field
    // word, colour, finish): ClayCommitBricks copies it back, so no buffer is read and written
    // in one dispatch. dabs holds four vec4f a record, dab_bits its (flags, rgba, 0, 0).
    mod.sdf.ClayDab = {
        ..mod.sdf.ClayField
        dabs: shader.buffer(vec4f)
        dab_bits: shader.buffer(vec4u)
        color_state: shader.buffer(u32)
        finish_state: shader.buffer(u32)
        start_sdf: shader.buffer(u32)
        start_meta: shader.buffer(vec4u)
        srgb_tables: shader.buffer(u32)
        derived_plane: shader.buffer(vec4f)
        sdf_scratch: shader.buffer_rw(u32)
        color_scratch: shader.buffer_rw(u32)
        finish_scratch: shader.buffer_rw(u32)
        lin: fn(byte: u32) -> f32 {
            return asfloat(self.srgb_tables[byte])
        }
        srgb: fn(i: u32) -> u32 {
            return (self.srgb_tables[256u + (i >> 2u)] >> ((i & 3u) * 8u)) & 255u
        }
        // x rounded half away from zero into 0..=cap.
        rnd: fn(x: f32, cap: u32) -> u32 {
            if !(x > 0.0) { return 0u }
            if x >= f32(cap) { return cap }
            let lo = floor(x)
            var m = u32(lo)
            if x - lo >= 0.5 { m = m + 1u }
            return min(m, cap)
        }
        blend_over: fn(dst: u32, src: u32, w: f32) -> u32 {
            let rgb = src & 16777215u
            if w >= 0.999 { return rgb | 4278190080u }
            let da = f32(dst >> 24u) / 255.0
            let keep = da * (1.0 - w)
            let alpha = w + keep
            let coverage = self.rnd(alpha * 255.0, 255u)
            if (dst >> 24u) == 0u || (dst & 16777215u) == rgb { return rgb | (coverage << 24u) }
            var out = coverage << 24u
            for k in 0..3u {
                let s = (src >> (k * 8u)) & 255u
                let d = (dst >> (k * 8u)) & 255u
                let c = (self.lin(s) * w + self.lin(d) * keep) / alpha
                out = out | (self.srgb(self.rnd(c * 4095.0, 4095u)) << (k * 8u))
            }
            return out
        }
        blend_finish: fn(dst: u32, src: u32, w: f32) -> u32 {
            if w >= 0.999 { return (src & 65535u) | 4278190080u }
            let keep = (f32(dst >> 24u) / 255.0) * (1.0 - w)
            let alpha = w + keep
            var out = self.rnd(alpha * 255.0, 255u) << 24u
            for k in 0..2u {
                let s = f32((src >> (k * 8u)) & 255u)
                let d = f32((dst >> (k * 8u)) & 255u)
                out = out | (self.rnd((s * w + d * keep) / alpha, 255u) << (k * 8u))
            }
            return out
        }
        texel: fn(which: u32, k: u32) -> u32 {
            if which == 0u { return self.color_state[k] }
            return self.finish_state[k]
        }
        // A texel map at p, trilinear by coverage.
        sample_tex: fn(which: u32, p: vec3, own: u32) -> u32 {
            let h = self.params_f.x
            let cx = p.x / h
            let cy = p.y / h
            let cz = p.z / h
            let fx = floor(cx)
            let fy = floor(cy)
            let fz = floor(cz)
            let tx = cx - fx
            let ty = cy - fy
            let tz = cz - fz
            let vx = u32(fx + 8388608.0)
            let vy = u32(fy + 8388608.0)
            let vz = u32(fz + 8388608.0)
            var s0 = 0.0
            var s1 = 0.0
            var s2 = 0.0
            var s3 = 0.0
            for i in 0..8u {
                let ox = i & 1u
                let oy = (i >> 1u) & 1u
                let oz = (i >> 2u) & 1u
                var wx = 1.0 - tx
                var wy = 1.0 - ty
                var wz = 1.0 - tz
                if ox == 1u { wx = tx }
                if oy == 1u { wy = ty }
                if oz == 1u { wz = tz }
                let gx = vx + ox
                let gy = vy + oy
                let gz = vz + oz
                let bi = self.brick_ref(gx, gy, gz, own)
                if bi != 4294967295u {
                    let c = self.texel(which, bi * 512u + ((gx & 7u) + ((gy & 7u) << 3u) + ((gz & 7u) << 6u)))
                    let a = c >> 24u
                    if a != 0u {
                        let weight = (((wx * wy) * wz) * f32(a)) / 255.0
                        s0 = s0 + weight * f32(c & 255u)
                        s1 = s1 + weight * f32((c >> 8u) & 255u)
                        s2 = s2 + weight * f32((c >> 16u) & 255u)
                        s3 = s3 + weight
                    }
                }
            }
            let alpha = self.rnd(s3 * 255.0, 255u)
            if alpha == 0u { return 0u }
            return self.rnd(s0 / s3, 255u) | (self.rnd(s1 / s3, 255u) << 8u) | (self.rnd(s2 / s3, 255u) << 16u) | (alpha << 24u)
        }
        capsule: fn(p: vec3, a: vec3, b: vec3) -> f32 {
            let abx = b.x - a.x
            let aby = b.y - a.y
            let abz = b.z - a.z
            let apx = p.x - a.x
            let apy = p.y - a.y
            let apz = p.z - a.z
            let l = (abx * abx + aby * aby) + abz * abz
            var t = 0.0
            if l > self.params_f.y { t = self.clamp01(((apx * abx + apy * aby) + apz * abz) / l) }
            return self.len3(apx - abx * t, apy - aby * t, apz - abz * t)
        }
        main: fn() {
            if global_id().x >= self.dispatch_range.y { return }
            let e = self.dispatch_range.x + global_id().x
            let slot = e >> 9u
            if slot >= self.lists.y { return }
            let li = e & 511u
            let bi = self.list[self.lists.x + slot]
            let k = bi * 512u + li
            let q = self.sdf_state[k]
            var out_q = q
            var col = self.color_state[k]
            var fin = self.finish_state[k]
            let r4 = self.params_u.x * 4u
            let ra = self.dabs[r4]
            let rb = self.dabs[r4 + 1u]
            let x0 = self.dabs[r4 + 2u]
            let x1 = self.dabs[r4 + 3u]
            let bits = self.dab_bits[self.params_u.x]
            let flags = bits.x
            let rgba = bits.y
            let op = flags & 255u
            let h = self.params_f.x
            let band = 4.0 * h
            let c = self.brick_coords[bi]
            let gx = c.x * 8u + (li & 7u)
            let gy = c.y * 8u + ((li >> 3u) & 7u)
            let gz = c.z * 8u + (li >> 6u)
            let p = vec3((f32(gx) - 8388608.0) * h, (f32(gy) - 8388608.0) * h, (f32(gz) - 8388608.0) * h)
            let kind = self.brick_meta[bi].x
            let a = ra.xyz
            let b = rb.xyz
            let rad = ra.w
            let strength = rb.w
            if op == 7u {
                // a spray: colour alone, on the band of a data brick or of the base
                if kind == 0u || kind == 3u {
                    let abx = b.x - a.x
                    let aby = b.y - a.y
                    let abz = b.z - a.z
                    let l = (abx * abx + aby * aby) + abz * abz
                    var t = 0.0
                    if l > self.params_f.y { t = self.clamp01((((p.x - a.x) * abx + (p.y - a.y) * aby) + (p.z - a.z) * abz) / l) }
                    let nx = a.x + abx * t
                    let ny = a.y + aby * t
                    let nz = a.z + abz * t
                    let dist = self.len3(p.x - nx, p.y - ny, p.z - nz)
                    if dist < rad {
                        let d = self.lattice(bi, li)
                        if abs(d) <= 2.0 * h {
                            var lit = true
                            if (flags & 256u) != 0u {
                                let g0 = self.lattice_g(gx + 1u, gy, gz, bi) - self.lattice_g(gx - 1u, gy, gz, bi)
                                let g1 = self.lattice_g(gx, gy + 1u, gz, bi) - self.lattice_g(gx, gy - 1u, gz, bi)
                                let g2 = self.lattice_g(gx, gy, gz + 1u, bi) - self.lattice_g(gx, gy, gz - 1u, bi)
                                let gl = self.len3(g0, g1, g2)
                                var u0 = 0.0
                                var u1 = 0.0
                                var u2 = 1.0
                                if gl > 0.0 { u0 = g0 / gl; u1 = g1 / gl; u2 = g2 / gl }
                                if ((u0 * x1.x + u1 * x1.y) + u2 * x1.z) <= 0.15 { lit = false }
                                else {
                                    let f0 = nx + (x1.x * 2.0) * h
                                    let f1 = ny + (x1.y * 2.0) * h
                                    let f2 = nz + (x1.z * 2.0) * h
                                    for j in 0..3u {
                                        let tt = 0.25 * f32(j + 1u)
                                        let qp = vec3(f0 + (p.x - f0) * tt, f1 + (p.y - f1) * tt, f2 + (p.z - f2) * tt)
                                        if self.sample(qp, bi) < min(d, 0.0) * tt - 0.6 * h { lit = false }
                                    }
                                }
                            }
                            if lit {
                                let t2 = dist / rad
                                let a8 = f32(rgba >> 24u)
                                let gain = (self.clamp01(strength) * a8) / 255.0
                                let falloff = ((1.0 - t2 * t2) * (1.0 - t2 * t2)) * gain
                                if falloff > 0.001953125 {
                                    col = self.blend_over(col, rgba, falloff)
                                    if (flags & 1024u) != 0u { fin = self.blend_finish(fin, flags >> 16u, (falloff * 255.0) / a8) }
                                }
                            }
                        }
                    }
                }
            } else if op == 8u {
                // a grab step: each voxel reads the field, colour and finish the drag brings to it
                if kind != 0u {
                    let dist = self.len3(p.x - a.x, p.y - a.y, p.z - a.z)
                    if dist < rad {
                        let t = dist / rad
                        let w = (strength * ((1.0 - t) * (1.0 - t))) * (1.0 + 2.0 * t)
                        let from = vec3(p.x - w * x0.x, p.y - w * x0.y, p.z - w * x0.z)
                        out_q = self.quant(self.sample(from, bi), h)
                        col = self.sample_tex(0u, from, bi)
                        fin = self.sample_tex(1u, from, bi)
                    }
                }
            } else if kind != 0u {
                let dist = self.capsule(p, a, b)
                let cap_r = rad * (0.35 + 0.65 * min(max(strength, 0.05), 1.0))
                let blend = rad * 0.45
                var reach = rad
                if op < 2u { reach = (cap_r + blend) + band }
                if dist < reach {
                    let d = (f32(q) - 32768.0) * (h / 8000.0)
                    let t = min(dist / rad, 1.0)
                    let w = ((1.0 - t) * (1.0 - t)) * (1.0 + 2.0 * t)
                    let s01 = self.clamp01(strength)
                    var next = d
                    var follows = false
                    if op == 0u { next = self.smin(d, dist - cap_r, blend) }
                    else if op == 1u { next = 0.0 - self.smin(0.0 - d, dist - cap_r, blend) }
                    else if op == 2u { next = d - ((strength * rad) * 0.35) * w }
                    else if op == 3u { next = d + ((strength * rad) * 0.35) * w }
                    else if op == 4u { next = d + (((strength * rad) * 0.45) * w) * w }
                    else if op == 5u {
                        let sx = self.lattice_g(gx - 1u, gy, gz, bi) + self.lattice_g(gx + 1u, gy, gz, bi)
                        let sy = self.lattice_g(gx, gy - 1u, gz, bi) + self.lattice_g(gx, gy + 1u, gz, bi)
                        let sz = self.lattice_g(gx, gy, gz - 1u, bi) + self.lattice_g(gx, gy, gz + 1u, bi)
                        let avg = ((sx + sy) + sz) / 6.0
                        next = d + (((avg - d) * s01) * 0.5) * w
                    } else if op == 6u {
                        var o = x0.xyz
                        var n = x1.xyz
                        if (flags & 256u) == 0u { o = self.derived_plane[0u].xyz; n = self.derived_plane[1u].xyz }
                        let ftarget = ((p.x - o.x) * n.x + (p.y - o.y) * n.y) + (p.z - o.z) * n.z
                        next = d + (((ftarget - d) * s01) * 0.5) * w
                    } else if op == 9u {
                        let lift = ((s01 * rad) * 0.35) * w
                        var q = self.start_sdf[k]
                        if self.start_meta[bi].x == 0u { q = self.quant(self.base_raw_sdf[k], h) }
                        var d0 = (f32(q) - 32768.0) * (h / 8000.0)
                        // a voxel at the band's end only knows it is far: the base's own distance
                        if lift >= band - h && d0 >= band - self.params_f.z { d0 = max(d0, self.base_raw_sdf[k]) }
                        let starget = d0 - lift
                        follows = starget < d - self.params_f.z
                        next = min(d, starget)
                    }
                    let has_color = (flags & 512u) != 0u
                    let has_finish = (flags & 1024u) != 0u
                    let clears = op < 2u
                    let colours = has_color || (clears && (col >> 24u) != 0u)
                    let glosses = has_finish || (clears && (fin >> 24u) != 0u)
                    if colours || glosses {
                        var weight = 0.0
                        let near = abs(next) <= 2.5 * h
                        if op == 0u {
                            if q == 64768u && dist - cap_r < band { weight = 1.0 }
                            else { weight = self.clamp01(0.5 + (0.5 * (d - (dist - cap_r))) / blend) }
                        } else if op == 1u {
                            if near { weight = self.clamp01(0.5 + (0.5 * ((0.0 - d) - (dist - cap_r))) / blend) }
                        } else if op == 2u || op == 3u || op == 4u {
                            if near { weight = w }
                        } else if op == 9u && follows && near { weight = w }
                        if colours {
                            if has_color {
                                let cw = weight * (f32(rgba >> 24u) / 255.0)
                                if cw > 0.001953125 { col = self.blend_over(col, rgba, cw) }
                            } else if (col >> 24u) != 0u {
                                col = (col & 16777215u) | (self.rnd(f32(col >> 24u) * (1.0 - weight), 255u) << 24u)
                            }
                        }
                        if glosses {
                            if has_finish {
                                if weight > 0.001953125 { fin = self.blend_finish(fin, flags >> 16u, weight) }
                            } else if (fin >> 24u) != 0u {
                                fin = (fin & 65535u) | (self.rnd(f32(fin >> 24u) * (1.0 - weight), 255u) << 24u)
                            }
                        }
                    }
                    out_q = self.quant(next, h)
                }
            }
            self.sdf_scratch[e] = out_q
            self.color_scratch[e] = col
            self.finish_scratch[e] = fin
        }
    }

    // One thread: the plane through the field at a flatten dab's first point (its origin and
    // unit normal), for the dab that carries none.
    mod.sdf.ClayFlattenPlane = {
        ..mod.sdf.ClayField
        dabs: shader.buffer(vec4f)
        derived_plane: shader.buffer_rw(vec4f)
        main: fn() {
            if global_id().x != 0u || self.dispatch_range.y == 0u { return }
            let a = self.dabs[self.params_u.x * 4u].xyz
            let h = self.params_f.x
            let n0 = self.sample(vec3(a.x + h, a.y, a.z), 0u) - self.sample(vec3(a.x - h, a.y, a.z), 0u)
            let n1 = self.sample(vec3(a.x, a.y + h, a.z), 0u) - self.sample(vec3(a.x, a.y - h, a.z), 0u)
            let n2 = self.sample(vec3(a.x, a.y, a.z + h), 0u) - self.sample(vec3(a.x, a.y, a.z - h), 0u)
            let l = self.len3(n0, n1, n2)
            var u0 = 0.0
            var u1 = 0.0
            var u2 = 1.0
            if l > 0.0 { u0 = n0 / l; u1 = n1 / l; u2 = n2 / l }
            let d = self.sample(a, 0u)
            self.derived_plane[0u] = vec4(a.x - d * u0, a.y - d * u1, a.z - d * u2, 0.0)
            self.derived_plane[1u] = vec4(u0, u1, u2, 0.0)
        }
    }

    // One workgroup per listed brick ([`Pass::lanes`]): a data brick beside one the gesture
    // dirtied is active (brick_active = the gesture), and each of its voxels keeps its frozen
    // field word with its Russo-Smereka interface target above it (targets; 0: none).
    mod.sdf.ClayRedistanceInit = {
        ..mod.sdf.ClayField
        targets: shader.buffer_rw(u32)
        brick_active: shader.buffer_rw(u32)
        part: shader.workgroup(u32, 64)
        main: fn() {
            if group_id().x >= self.dispatch_range.y { return }
            let slot = self.dispatch_range.x + group_id().x
            if slot >= self.lists.y { return }
            let bi = self.list[self.lists.x + slot]
            let li = local_index()
            let stroke = self.params_u.y
            let c = self.brick_coords[bi]
            if li == 0u {
                var on = 0u
                if self.brick_meta[bi].x == 3u {
                    for i in 0..27u {
                        let nb = self.find((c.x + i % 3u) - 1u, (c.y + (i / 3u) % 3u) - 1u, (c.z + i / 9u) - 1u)
                        if nb != 4294967295u {
                            if self.brick_meta[nb].z == stroke { on = stroke }
                        }
                    }
                }
                self.part[0u] = on
                self.brick_active[bi] = on
            }
            barrier()
            if self.part[0u] != stroke { return }
            for j in 0..8u {
                let i = li * 8u + j
                let k = bi * 512u + i
                let q = self.sdf_state[k]
                let d0 = (f32(q) - 32768.0) / 8000.0
                var t16 = 0u
                if d0 != 0.0 {
                    let gx = c.x * 8u + (i & 7u)
                    let gy = c.y * 8u + ((i >> 3u) & 7u)
                    let gz = c.z * 8u + (i >> 6u)
                    var inv = 0.0
                    for axis in 0..3u {
                        let az = self.axis_pair(bi, i, gx, gy, gz, axis)
                        var s = 0.0
                        var has = false
                        if d0 * az.x <= 0.0 { s = abs(d0) / (abs(d0) + abs(az.x)); has = true }
                        if d0 * az.y <= 0.0 {
                            let s2 = abs(d0) / (abs(d0) + abs(az.y))
                            if !has || s2 < s { s = s2 }
                            has = true
                        }
                        if has {
                            s = max(s, self.params_f.z)
                            inv = inv + 1.0 / (s * s)
                        }
                    }
                    if inv > 0.0 {
                        var dist = min(max(1.0 / sqrt(inv), 1.0 / 8000.0), 1.0)
                        if d0 < 0.0 { dist = 0.0 - dist }
                        t16 = self.quant(dist, 1.0)
                    }
                }
                self.targets[k] = q | (t16 << 16u)
            }
        }
    }

    // One Godunov pass: element e is voxel e & 511 of the brick list[lists.x + (e >> 9)], its
    // next field word written to sdf_scratch[e] (an inactive brick's as it is).
    mod.sdf.ClayRedistanceStep = {
        ..mod.sdf.ClayField
        targets: shader.buffer(u32)
        brick_active: shader.buffer(u32)
        sdf_scratch: shader.buffer_rw(u32)
        main: fn() {
            if global_id().x >= self.dispatch_range.y { return }
            let e = self.dispatch_range.x + global_id().x
            let slot = e >> 9u
            if slot >= self.lists.y { return }
            let li = e & 511u
            let bi = self.list[self.lists.x + slot]
            let k = bi * 512u + li
            var out = self.sdf_state[k]
            if self.brick_active[bi] == self.params_u.y {
                let tw = self.targets[k]
                let d0 = (f32(tw & 65535u) - 32768.0) / 8000.0
                if d0 != 0.0 {
                    if (tw >> 16u) != 0u { out = tw >> 16u }
                    else {
                        let d = (f32(out) - 32768.0) / 8000.0
                        let sign = d0 / sqrt(d0 * d0 + 1.0)
                        var sg = 1.0
                        if d0 < 0.0 { sg = 0.0 - 1.0 }
                        let c = self.brick_coords[bi]
                        let gx = c.x * 8u + (li & 7u)
                        let gy = c.y * 8u + ((li >> 3u) & 7u)
                        let gz = c.z * 8u + (li >> 6u)
                        var norm = 0.0
                        for axis in 0..3u {
                            let az = self.axis_pair(bi, li, gx, gy, gz, axis)
                            let up = max(max((d - az.x) * sg, (d - az.y) * sg), 0.0)
                            norm = norm + up * up
                        }
                        out = self.quant(d - (0.35 * sign) * (sqrt(norm) - 1.0), 1.0)
                    }
                }
            }
            self.sdf_scratch[e] = out
        }
    }

    // One workgroup per brick, by params_u.z:
    // 0: a dab's scratch into the state of its listed bricks; a brick whose field changed is
    //    data, and dirty for the gesture.
    // 1: a listed brick is born: the base quantized into its field, its kind from the base.
    // 2: a redistance pass's scratch into the field of its listed bricks.
    // 3: brick `slot` of the bound sdf_scratch into sdf_state, and meta_src into brick_meta
    //    (the surface follow's snapshot: the state bound to read, the start buffers to write).
    // 4: brick `slot` unborn, its colour and finish none.
    mod.sdf.ClayCommitBricks = {
        precise_math: true
        workgroup_size: 64
        dispatch_range: shader.uniform(vec4u)
        params_u: shader.uniform(vec4u)
        lists: shader.uniform(vec4u)
        params_f: shader.uniform(vec4f)
        list: shader.buffer(u32)
        sdf_scratch: shader.buffer(u32)
        color_scratch: shader.buffer(u32)
        finish_scratch: shader.buffer(u32)
        base_raw_sdf: shader.buffer(f32)
        meta_src: shader.buffer(vec4u)
        sdf_state: shader.buffer_rw(u32)
        color_state: shader.buffer_rw(u32)
        finish_state: shader.buffer_rw(u32)
        brick_meta: shader.buffer_rw(vec4u)
        brick_grad_hi: shader.buffer_rw(u32)
        part: shader.workgroup(u32, 64)
        quant: fn(d: f32, h: f32) -> u32 {
            let s = (d / h) * 8000.0
            let a = abs(s)
            if !(a > 0.0) { return 32768u }
            var mag = 32000u
            if a < 32000.0 {
                let lo = floor(a)
                mag = u32(lo)
                if a - lo >= 0.5 { mag = mag + 1u }
            }
            if s < 0.0 { return 32768u - mag }
            return 32768u + mag
        }
        main: fn() {
            if group_id().x >= self.dispatch_range.y { return }
            let slot = self.dispatch_range.x + group_id().x
            if slot >= self.lists.y { return }
            let mode = self.params_u.z
            var bi = slot
            if mode < 3u { bi = self.list[self.lists.x + slot] }
            let li = local_index()
            let h = self.params_f.x
            let band = 4.0 * h
            var flag = 0u
            if mode == 1u { flag = 3u }
            for j in 0..8u {
                let i = li * 8u + j
                let k = bi * 512u + i
                if mode == 0u {
                    let v = self.sdf_scratch[slot * 512u + i]
                    if v != self.sdf_state[k] {
                        flag = 1u
                        self.sdf_state[k] = v
                    }
                    self.color_state[k] = self.color_scratch[slot * 512u + i]
                    self.finish_state[k] = self.finish_scratch[slot * 512u + i]
                } else if mode == 1u {
                    let d = self.base_raw_sdf[k]
                    // a NaN is neither inside nor outside
                    let inside = d < 0.0 - band
                    let outside = d > band
                    if !inside { flag = flag & 2u }
                    if !outside { flag = flag & 1u }
                    var w = 768u
                    if !inside {
                        if outside { w = 64768u } else { w = self.quant(d, h) }
                    }
                    self.sdf_state[k] = w
                } else if mode == 2u {
                    self.sdf_state[k] = self.sdf_scratch[slot * 512u + i]
                } else if mode == 3u {
                    self.sdf_state[k] = self.sdf_scratch[k]
                } else {
                    self.color_state[k] = 0u
                    self.finish_state[k] = 0u
                }
            }
            self.part[li] = flag
            barrier()
            var step = 32u
            for r in 0..6u {
                if li < step {
                    if mode == 1u { self.part[li] = self.part[li] & self.part[li + step] }
                    else { self.part[li] = self.part[li] | self.part[li + step] }
                }
                barrier()
                step = step / 2u
            }
            if li == 0u {
                let f = self.part[0u]
                if mode == 0u {
                    if f != 0u {
                        let m = self.brick_meta[bi]
                        self.brick_meta[bi] = vec4u(3u, m.y, self.params_u.y, m.w)
                    }
                } else if mode == 1u {
                    var kind = 3u
                    if (f & 1u) != 0u { kind = 1u } else if (f & 2u) != 0u { kind = 2u }
                    self.brick_meta[bi] = vec4u(kind, self.params_u.x, self.params_u.y, 0u)
                    self.brick_grad_hi[bi] = 0u
                } else if mode == 3u {
                    self.brick_meta[bi] = self.meta_src[bi]
                } else if mode == 4u {
                    self.brick_meta[bi] = vec4u(0u, 4294967295u, 0u, 0u)
                    self.brick_grad_hi[bi] = 0u
                }
            }
        }
    }

    // One workgroup per listed data brick: its largest squared gradient over its 512 voxels
    // and their face neighbours, exact in quantized units (a difference is at most 64000, its
    // square fits a word, three sum into two words). After a dab (params_u.z = 0) a brick
    // whose gradient bound changed is dirty for the gesture; in a redistance (1) an active
    // brick above the bound that ends it counts into counts[params_u.w].
    mod.sdf.ClayRefreshGrad = {
        precise_math: true
        workgroup_size: 64
        dispatch_range: shader.uniform(vec4u)
        params_u: shader.uniform(vec4u)
        lists: shader.uniform(vec4u)
        list: shader.buffer(u32)
        brick_coords: shader.buffer(vec4u)
        brick_lut: shader.buffer(vec4u)
        sdf_state: shader.buffer(u32)
        brick_active: shader.buffer(u32)
        brick_meta: shader.buffer_rw(vec4u)
        brick_grad_hi: shader.buffer_rw(u32)
        counts: shader.buffer_rw(u32)
        part_hi: shader.workgroup(u32, 64)
        part_lo: shader.workgroup(u32, 64)
        find: fn(bx: u32, by: u32, bz: u32) -> u32 {
            let mask = self.lists.z
            var i = ((bx * 73856093u) ^ (by * 19349663u)) ^ (bz * 83492791u)
            i = (i ^ (i >> 15u)) & mask
            var found = 4294967295u
            for probe in 0..64u {
                let e = self.brick_lut[i]
                if e.w == 4294967295u { break }
                if e.x == bx && e.y == by && e.z == bz { found = e.w; break }
                i = (i + 1u) & mask
            }
            return found
        }
        kind_of: fn(nb: u32) -> u32 {
            if nb == 4294967295u { return 0u }
            return self.brick_meta[nb].x
        }
        // A face neighbour's word: a saturated brick's value, a data brick's voxel, else v.
        beside: fn(nb: u32, kind: u32, idx: u32, v: u32) -> u32 {
            if kind == 1u { return 768u }
            if kind == 2u { return 64768u }
            if kind == 3u { return self.sdf_state[nb * 512u + idx] }
            return v
        }
        // The gradient bound the island keeps for a largest squared difference (hi, lo): the
        // least f32 at or above sqrt(l) / 8000 (1 at most), as its bits less 1.0's. With
        // f = k 2^(e - 23) that is the least k with (125 k)^2 >= l 2^(34 - 2 e), in 62 bits.
        key: fn(hi: u32, lo: u32) -> u32 {
            if hi == 0u && lo <= 64000000u { return 0u }
            var e = 3u
            if hi == 0u {
                if lo <= 256000000u { e = 0u } else if lo <= 1024000000u { e = 1u } else if lo <= 4096000000u { e = 2u }
            }
            var xh = 0u
            var xl = 0u
            if e == 0u { xh = lo << 2u }
            else if e == 1u { xh = lo }
            else if e == 2u { xh = lo >> 2u; xl = lo << 30u }
            else { xh = (hi << 28u) | (lo >> 4u); xl = lo << 28u }
            var kk = 8388608u
            var bit = 4194304u
            for r in 0..23u {
                let cand = kk | bit
                let a = cand * 125u
                let ah = a >> 16u
                let al = a & 65535u
                let mid = ah * al
                let l0 = al * al
                let l1 = l0 + (mid << 17u)
                var sh = ah * ah + (mid >> 15u)
                if l1 < l0 { sh = sh + 1u }
                if sh < xh || (sh == xh && l1 < xl) { kk = cand }
                bit = bit >> 1u
            }
            return (e << 23u) + ((kk + 1u) - 8388608u)
        }
        main: fn() {
            if group_id().x >= self.dispatch_range.y { return }
            let slot = self.dispatch_range.x + group_id().x
            if slot >= self.lists.y { return }
            let bi = self.list[self.lists.x + slot]
            if self.brick_meta[bi].x != 3u { return }
            let li = local_index()
            let c = self.brick_coords[bi]
            let n0 = self.find(c.x - 1u, c.y, c.z)
            let n1 = self.find(c.x + 1u, c.y, c.z)
            let n2 = self.find(c.x, c.y - 1u, c.z)
            let n3 = self.find(c.x, c.y + 1u, c.z)
            let n4 = self.find(c.x, c.y, c.z - 1u)
            let n5 = self.find(c.x, c.y, c.z + 1u)
            let k0 = self.kind_of(n0)
            let k1 = self.kind_of(n1)
            let k2 = self.kind_of(n2)
            let k3 = self.kind_of(n3)
            let k4 = self.kind_of(n4)
            let k5 = self.kind_of(n5)
            var mh = 0u
            var ml = 0u
            for j in 0..8u {
                let i = li * 8u + j
                let v = self.sdf_state[bi * 512u + i]
                var hi = 0u
                var lo = 0u
                for axis in 0..3u {
                    let step = 1u << (3u * axis)
                    let local = (i >> (3u * axis)) & 7u
                    var na = n0
                    var ka = k0
                    var nz = n1
                    var kz = k1
                    if axis == 1u { na = n2; ka = k2; nz = n3; kz = k3 }
                    else if axis == 2u { na = n4; ka = k4; nz = n5; kz = k5 }
                    var a = v
                    var z = v
                    if local > 0u { a = self.sdf_state[bi * 512u + i - step] } else { a = self.beside(na, ka, i + 7u * step, v) }
                    if local < 7u { z = self.sdf_state[bi * 512u + i + step] } else { z = self.beside(nz, kz, i - 7u * step, v) }
                    var da = v - a
                    if a > v { da = a - v }
                    var dz = v - z
                    if z > v { dz = z - v }
                    let d = max(da, dz)
                    let sum = lo + d * d
                    if sum < lo { hi = hi + 1u }
                    lo = sum
                }
                if hi > mh || (hi == mh && lo > ml) { mh = hi; ml = lo }
            }
            self.part_hi[li] = mh
            self.part_lo[li] = ml
            barrier()
            var step = 32u
            for r in 0..6u {
                if li < step {
                    let oh = self.part_hi[li + step]
                    let ol = self.part_lo[li + step]
                    if oh > self.part_hi[li] || (oh == self.part_hi[li] && ol > self.part_lo[li]) {
                        self.part_hi[li] = oh
                        self.part_lo[li] = ol
                    }
                }
                barrier()
                step = step / 2u
            }
            if li == 0u {
                let nh = self.part_hi[0u]
                let nl = self.part_lo[0u]
                let m = self.brick_meta[bi]
                var dirty = m.z
                if self.params_u.z == 0u {
                    if self.key(nh, nl) != self.key(self.brick_grad_hi[bi], m.w) { dirty = self.params_u.y }
                } else if self.brick_active[bi] == self.params_u.y {
                    if nh > 0u || nl > 84639996u { atomic_add(self.counts[self.params_u.w], 1u) }
                }
                self.brick_meta[bi] = vec4u(m.x, m.y, dirty, nl)
                self.brick_grad_hi[bi] = nh
            }
        }
    }

    // One workgroup per brick: its field packed as ClayPack packs the base, after the base's
    // region (packed[(bricks + brick) * 257 ..]: the summary, 3 for a brick no dab made, then
    // two i16 a word), and with params_u.z its colour and finish words after both.
    mod.sdf.ClayPackReplay = {
        workgroup_size: 64
        dispatch_range: shader.uniform(vec4u)
        params_u: shader.uniform(vec4u)
        lists: shader.uniform(vec4u)
        brick_meta: shader.buffer(vec4u)
        sdf_state: shader.buffer(u32)
        color_state: shader.buffer(u32)
        finish_state: shader.buffer(u32)
        packed: shader.buffer_rw(u32)
        main: fn() {
            if group_id().x >= self.dispatch_range.y { return }
            let bi = self.dispatch_range.x + group_id().x
            let n = self.lists.w
            if bi >= n { return }
            let li = local_index()
            let kind = self.brick_meta[bi].x
            let at = (n + bi) * 257u
            for kk in 0..4u {
                let j = li * 4u + kk
                var w0 = 0u
                var w1 = 0u
                if kind != 0u {
                    w0 = (self.sdf_state[bi * 512u + j * 2u] ^ 32768u) & 65535u
                    w1 = (self.sdf_state[bi * 512u + j * 2u + 1u] ^ 32768u) & 65535u
                }
                self.packed[at + 1u + j] = w0 | (w1 << 16u)
            }
            if li == 0u {
                var summary = 3u
                if kind == 1u { summary = 1u } else if kind == 2u { summary = 2u } else if kind == 3u { summary = 0u }
                self.packed[at] = summary
            }
            if self.params_u.z != 0u {
                let cb = n * 514u + bi * 512u
                let fb = n * 1026u + bi * 512u
                for j in 0..8u {
                    let i = li * 8u + j
                    self.packed[cb + i] = self.color_state[bi * 512u + i]
                    self.packed[fb + i] = self.finish_state[bi * 512u + i]
                }
            }
        }
    }
}

pub struct ClayGpuEngine;

impl ClayGpuEngine {
    /// Fast recursive AST check for whether `node` (the unwrapped base under `SdfNode::Clay`)
    /// can be lowered for GPU materialization. Returns `false` on `Tubes`, `Sketch`, non-empty
    /// `Clay`/`Sculpt`, or `Kernel`/`Texture` lacking a Splash field. Final AIR/stack-depth
    /// limits are enforced by [`ClayPreparedBase::compile`].
    pub fn supports_node(node: &SdfNode) -> bool {
        match node {
            SdfNode::Tubes(_) | SdfNode::Sketch(_) => false,
            SdfNode::Clay { island, of } => island.bricks.is_empty() && Self::supports_node(of),
            SdfNode::Sculpt { strokes, of } => strokes.is_empty() && Self::supports_node(of),
            SdfNode::Kernel(k) => k.splash.is_some(),
            SdfNode::Texture { tex, of } => tex.kernel.splash.is_some() && Self::supports_node(of),
            SdfNode::Combine { of, .. } => !of.is_empty() && of.iter().all(Self::supports_node),
            SdfNode::Instance { places, of } => !places.is_empty() && Self::supports_node(of),
            SdfNode::Material { within, of, .. } => within.as_deref().is_none_or(Self::supports_node) && Self::supports_node(of),
            SdfNode::Shell { of, .. } | SdfNode::Round { of, .. } | SdfNode::Transform { of, .. } | SdfNode::Bone { of, .. } | SdfNode::Deform { of, .. } | SdfNode::Id { of, .. } => Self::supports_node(of),
            SdfNode::Sphere { .. } | SdfNode::Box { .. } | SdfNode::Cylinder { .. } | SdfNode::Torus { .. } | SdfNode::Capsule { .. } | SdfNode::Ellipsoid { .. } | SdfNode::Gyroid { .. }
            | SdfNode::Mesh(_) | SdfNode::Links(_) => true,
        }
    }
}

/// CPU-lowered base program ready for GPU upload or [`materialize_twin`].
#[derive(Clone)]
pub struct ClayPreparedBase {
    pub program: Program,
    pub slots: Vec<KernelSlot>,
    pub sample_cost: u32,
    pub bounded: bool,
}

impl ClayPreparedBase {
    pub fn compile(node: &SdfNode) -> Result<Self, LowerError> {
        let mut slots = Vec::new();
        kernel::collect(node, &mut slots)?;
        let program = lower_unscaled(node, &slots)?;
        let sample_cost = program_cost(&program, &slots).max(1);
        Ok(Self { bounded: bounded(&program, sample_cost), program, slots, sample_cost })
    }
}

/// Compiled compute kernels for bulk clay materialization (one set per `(Cx, slot keys)`).
#[derive(Clone)]
pub struct ClayGpuKernels {
    /// `mod.sdf.ClayMaterialize` spliced with the base's kernels and meshes ([`ComputeBake`]).
    pub materialize: ComputeKernel,
    /// `mod.sdf.ClayPack`.
    pub pack: ComputeKernel,
    pub bounded: bool,
    pub sample_cost: u32,
}

impl ClayGpuKernels {
    pub fn new(cx: &mut Cx, prepared: &ClayPreparedBase) -> Result<Self, String> {
        cx.with_vm(|vm| {
            let module = vm.heap().module(id!(sdf));
            let base = vm.value(module, id!(ClayMaterialize)).as_object().ok_or("clay materialize kernel missing")?;
            let pack = vm.value(module, id!(ClayPack)).as_object().ok_or("clay pack kernel missing")?;
            let mut splice = ComputeBake::new(vm, &prepared.slots).ok_or("clay materialize splice")?;
            let materialize = splice.draw_variant(vm, base).ok_or_else(|| "clay materialize variant".to_string())
                .and_then(|object| ComputeKernel::new(vm, object, "clay materialize"));
            splice.release(vm);
            Ok(Self { materialize: materialize?, pack: ComputeKernel::new(vm, pack, "clay pack")?, bounded: prepared.bounded, sample_cost: prepared.sample_cost })
        })
    }
}

/// Pool buffer handles emitted by [`materialize_steps`].
/// `raw_sdf` holds unclamped `f32` base distances (`brick_count * 512` f32s) so Slice 5A-2
/// replay can bind it directly as the pristine base buffer without re-materializing.
#[derive(Clone, Copy, Debug)]
pub struct ClayMaterializeOut {
    pub raw_sdf: BufRef,
    pub packed: BufRef,
    pub brick_count: u32,
    /// Exact byte length for `Output::fixed(out.packed, out.readback_bytes)`.
    pub readback_bytes: u64,
}

/// Decoded result of a GPU or CPU-twin bulk clay materialization batch.
#[derive(Clone, Debug)]
pub struct ClayGpuBatchResult {
    pub coords: Vec<[i32; 3]>,
    pub sdf_entries: Vec<ClayBrickEntry>,
    pub stats: ItemStats,
}

/// Request submitted to [`ClayGpuRunner::enqueue_materialize`].
#[derive(Clone, Debug)]
pub struct ClayMaterializeRequest {
    pub object: String,
    pub base_key: [u8; 32],
    pub epoch: u64,
    pub pitch: f32,
    pub from_canonical: [[f32; 4]; 3],
    pub coords: Vec<[i32; 3]>,
    pub class: JobClass,
}

/// Completion delivered by [`ClayGpuRunner::pump`].
#[derive(Debug)]
pub struct ClayMaterializeDone {
    pub object: String,
    pub base_key: [u8; 32],
    pub epoch: u64,
    pub pitch: f32,
    pub result: Result<ClayGpuBatchResult, JobError>,
}

/// A base on the GPU: its program and meshes, uploaded on `generation`.
struct PreparedGpuBase {
    base: ClayPreparedBase,
    kernels: ClayGpuKernels,
    generation: u64,
    program: Allocation,
    meshes: Vec<(LiveId, Rc<MeshGpu>)>,
}

struct InFlightMaterialize {
    object: String,
    base_key: [u8; 32],
    epoch: u64,
    pitch: f32,
    coords: Vec<[i32; 3]>,
    /// A replay: whether it reads texels back, its dabs, and its redistance passes.
    replay: Option<(bool, usize, Rc<RefCell<Vec<u32>>>)>,
}

/// Request submitted to [`ClayGpuRunner::enqueue_replay`].
#[derive(Clone, Debug)]
pub struct ClayReplayRequest {
    pub object: String,
    pub base_key: [u8; 32],
    pub epoch: u64,
    pub from_canonical: [[f32; 4]; 3],
    pub plan: ClayReplayPlan,
    pub class: JobClass,
}

/// A finished replay, from [`ClayGpuRunner::take_replays`].
#[derive(Debug)]
pub struct ClayReplayDone {
    pub object: String,
    pub base_key: [u8; 32],
    pub epoch: u64,
    pub pitch: f32,
    /// The dabs it ran (a grab's steps counted apart).
    pub dabs: usize,
    /// The redistance passes each gesture took.
    pub passes: Vec<u32>,
    pub result: Result<ClayGpuReplayResult, JobError>,
}

/// Completion-driven `gpu_jobs::Jobs` owner for bulk clay compute. Created lazily on `SceneGpu`
/// ONLY when `cx.compute_supported()` is true.
pub struct ClayGpuRunner {
    owner: u64,
    generation: u64,
    /// Requests started: a later one goes first within its class.
    seq: u64,
    /// The two compiled kernels by the base's slot keys (a mesh slot's key apart from a
    /// kernel's); at most [`KERNEL_SETS_KEPT`] before the unused go.
    kernels: HashMap<Vec<u64>, (ComputeKernel, ComputeKernel)>,
    /// Cached by `base_key` on `self.generation`; at most [`BASES_KEPT`] before the unused go.
    prepared: HashMap<[u8; 32], PreparedGpuBase>,
    /// In-flight items indexed by `ItemId` (at most one per `object`; newer supersedes older).
    running: HashMap<ItemId, InFlightMaterialize>,
    by_object: HashMap<String, ItemId>,
    /// The replay kernels, compiled with the first replay.
    replay_kernels: Option<ClayReplayKernels>,
    /// Replays [`ClayGpuRunner::pump`] saw end, until [`ClayGpuRunner::take_replays`].
    replays: Vec<ClayReplayDone>,
}

impl Default for ClayGpuRunner {
    fn default() -> Self { Self::new() }
}

impl ClayGpuRunner {
    pub fn new() -> Self {
        Self { owner: CLAY_OWNER.fetch_add(1, Ordering::Relaxed), generation: 0, seq: 0, kernels: HashMap::new(), prepared: HashMap::new(), running: HashMap::new(), by_object: HashMap::new(), replay_kernels: None, replays: Vec::new() }
    }

    pub fn is_supported(cx: &Cx, base: &SdfNode) -> bool {
        cx.compute_supported() && !cx.gpu_device_lost() && ClayGpuEngine::supports_node(base)
    }

    /// The base under `key` on this device: lowered, its kernels compiled (once per slot set)
    /// and its program and meshes uploaded, the first time it is asked for.
    fn prepare(&mut self, cx: &mut Cx, base: &SdfNode, key: [u8; 32]) -> Result<(), String> {
        let generation = cx.gpu_device_generation();
        if self.generation != generation {
            self.prepared.clear();
            self.generation = generation;
        }
        if self.prepared.contains_key(&key) { return Ok(()); }
        let running = &self.running;
        if self.prepared.len() >= BASES_KEPT { self.prepared.retain(|k, _| running.values().any(|r| r.base_key == *k)); }
        let compiled = ClayPreparedBase::compile(base).map_err(|e| format!("clay base does not lower for the GPU: {e:?}"))?;
        // A mesh and a kernel never share a kernel set, whatever their keys.
        let slot_keys: Vec<u64> = compiled.slots.iter().flat_map(|s| [s.key, s.is_mesh() as u64]).collect();
        let (materialize, pack) = match self.kernels.get(&slot_keys) {
            Some(k) => k.clone(),
            None => {
                let k = ClayGpuKernels::new(cx, &compiled)?;
                if self.kernels.len() >= KERNEL_SETS_KEPT { self.kernels.clear(); }
                self.kernels.insert(slot_keys, (k.materialize.clone(), k.pack.clone()));
                (k.materialize, k.pack)
            }
        };
        let kernels = ClayGpuKernels { materialize, pack, bounded: compiled.bounded, sample_cost: compiled.sample_cost };
        let document = Jobs::document(cx);
        let bytes: Vec<u8> = compiled.program.texels.iter().flatten().flat_map(|v| v.to_le_bytes()).collect();
        let program = Allocation::new(cx, &document, bytes.len() as u64, GpuBufferFlags::default())?;
        program.buffer.update_owned(cx, 0, bytes)?;
        let mut meshes = Vec::new();
        for (slot, asset) in compiled.slots.iter().enumerate().filter_map(|(i, s)| s.mesh_asset().map(|a| (i, a))) {
            meshes.push((mesh::binding(slot), mesh::upload(cx, &document, asset)?));
        }
        self.prepared.insert(key, PreparedGpuBase { base: compiled, kernels, generation, program, meshes });
        Ok(())
    }

    /// Compiles/uploads `base` (cached by `req.base_key`), aborts any previous in-flight
    /// materialize for `req.object`, and starts a `gpu_jobs::WorkItem`. Returns `Err` on
    /// unsupported program / GPU memory refusal so the caller falls back cleanly to CPU.
    pub fn enqueue_materialize(&mut self, cx: &mut Cx, base: &SdfNode, req: ClayMaterializeRequest) -> Result<(), String> {
        if !Self::is_supported(cx, base) { return Err("clay base has no GPU route on this device".into()); }
        if req.coords.is_empty() { return Err("no bricks to materialize".into()); }
        self.prepare(cx, base, req.base_key)?;
        let p = &self.prepared[&req.base_key];
        debug_assert_eq!(p.generation, self.generation);
        let mut pool = Pool::new(0);
        let program = pool.external("clay program", p.program.buffer.clone());
        let meshes: Vec<(LiveId, BufRef)> = p.meshes.iter().map(|(name, gpu)| (*name, pool.external("clay mesh", gpu.buffer.clone()))).collect();
        let (mut steps, out) = materialize_steps(&p.kernels, &mut pool, program, &slot_costs(&p.base.slots), &meshes, &req.coords, req.pitch, req.from_canonical)
            .map_err(|e| e.to_string())?;
        steps.push(Output::fixed(out.packed, out.readback_bytes));
        self.seq += 1;
        // The newest request is the cursor's: it goes before an older one of its class.
        let item = WorkItem { owner: self.owner, label: format!("clay materialize {}", req.object), class: req.class, order: u64::MAX - self.seq, pool, steps };
        let id = Jobs::start(cx, item).map_err(|r| format!("clay materialize refused: {} ({} bytes wanted, {} available)", r.reason, r.wanted, r.available))?;
        self.cancel_object(cx, &req.object);
        self.by_object.insert(req.object.clone(), id);
        self.running.insert(id, InFlightMaterialize { object: req.object, base_key: req.base_key, epoch: req.epoch, pitch: req.pitch, coords: req.coords, replay: None });
        Ok(())
    }

    /// [`ClayGpuRunner::enqueue_materialize`] for a whole replay: `req.plan`'s bricks
    /// materialized and its dabs run over them in one item (`object`'s earlier item ends
    /// unanswered). Its answer comes from [`ClayGpuRunner::take_replays`] after a pump.
    pub fn enqueue_replay(&mut self, cx: &mut Cx, base: &SdfNode, req: ClayReplayRequest) -> Result<(), String> {
        self.cancel_object(cx, &req.object);
        if !Self::is_supported(cx, base) { return Err("clay base has no GPU route on this device".into()); }
        self.prepare(cx, base, req.base_key)?;
        if self.replay_kernels.is_none() { self.replay_kernels = Some(ClayReplayKernels::new(cx)?); }
        let (p, replay) = (&self.prepared[&req.base_key], self.replay_kernels.as_ref().unwrap());
        let mut pool = Pool::new(0);
        let program = pool.external("clay program", p.program.buffer.clone());
        let meshes: Vec<(LiveId, BufRef)> = p.meshes.iter().map(|(name, gpu)| (*name, pool.external("clay mesh", gpu.buffer.clone()))).collect();
        let (mut steps, out) = replay_steps(&p.kernels, replay, &mut pool, program, &slot_costs(&p.base.slots), &meshes, &req.plan, req.from_canonical)
            .map_err(|e| e.to_string())?;
        steps.push(Output::fixed(out.packed, out.readback_bytes));
        self.seq += 1;
        let item = WorkItem { owner: self.owner, label: format!("clay replay {}", req.object), class: req.class, order: u64::MAX - self.seq, pool, steps };
        let id = Jobs::start(cx, item).map_err(|r| format!("clay replay refused: {} ({} bytes wanted, {} available)", r.reason, r.wanted, r.available))?;
        self.by_object.insert(req.object.clone(), id);
        let replay = Some((req.plan.styled, req.plan.dabs(), out.passes));
        self.running.insert(id, InFlightMaterialize { object: req.object, base_key: req.base_key, epoch: req.epoch, pitch: req.plan.pitch, coords: req.plan.coords, replay });
        Ok(())
    }

    /// The replays that ended since the last call.
    pub fn take_replays(&mut self) -> Vec<ClayReplayDone> { std::mem::take(&mut self.replays) }

    /// Ends `object`'s materialize or replay, unanswered.
    pub fn cancel_object(&mut self, cx: &mut Cx, object: &str) {
        if let Some(id) = self.by_object.remove(object) {
            Jobs::abort(cx, id);
            self.running.remove(&id);
        }
    }

    /// The runtime answers every running item DeviceLost on the next pump; nothing uploaded on
    /// the old device is used again.
    pub fn device_lost(&mut self, _cx: &mut Cx) {
        self.prepared.clear();
        SignalToUI::set_ui_signal();
    }

    pub fn device_reset(&mut self, cx: &mut Cx) {
        self.prepared.clear();
        self.generation = cx.gpu_device_generation();
        SignalToUI::set_ui_signal();
    }

    /// Whether a finished replay's answer waits for [`ClayGpuRunner::take_replays`].
    pub fn has_replays(&self) -> bool { !self.replays.is_empty() }

    /// Whether an item runs, or a replay's answer waits for [`ClayGpuRunner::take_replays`].
    pub fn has_work(&self) -> bool { !self.running.is_empty() || !self.replays.is_empty() }

    fn answer(&mut self, id: ItemId, read: Result<(Option<OutputBytes>, ItemStats), JobError>, done: &mut Vec<ClayMaterializeDone>) {
        let Some(r) = self.running.remove(&id) else { return };
        if self.by_object.get(&r.object) == Some(&id) { self.by_object.remove(&r.object); }
        let read = read.and_then(|(output, stats)| Ok((output.ok_or_else(|| JobError::Failed("clay item finished without its output".into()))?, stats)));
        match r.replay {
            None => {
                let result = read.and_then(|(bytes, stats)| {
                    let sdf_entries = decode_materialized(&r.coords, &bytes).map_err(JobError::Failed)?;
                    Ok(ClayGpuBatchResult { coords: r.coords, sdf_entries, stats })
                });
                done.push(ClayMaterializeDone { object: r.object, base_key: r.base_key, epoch: r.epoch, pitch: r.pitch, result });
            }
            Some((styled, dabs, passes)) => {
                let result = read.and_then(|(bytes, stats)| Ok(ClayGpuReplayResult { stats, ..decode_replay(&r.coords, styled, &bytes).map_err(JobError::Failed)? }));
                let passes = passes.borrow().clone();
                self.replays.push(ClayReplayDone { object: r.object, base_key: r.base_key, epoch: r.epoch, pitch: r.pitch, dabs, passes, result });
            }
        }
    }

    /// Pumps `Jobs::pump(cx)` and drains all completions for `self.owner`: the materializes
    /// are returned, the replays kept for [`ClayGpuRunner::take_replays`].
    pub fn pump(&mut self, cx: &mut Cx) -> Vec<ClayMaterializeDone> {
        Jobs::pump(cx);
        let mut done = Vec::new();
        for finished in Jobs::finished(cx, self.owner) {
            match finished {
                Finished::Done { id, output, stats, .. } => self.answer(id, Ok((output, stats)), &mut done),
                Finished::Failed { id, error } => self.answer(id, Err(error), &mut done),
            }
        }
        // An item the device has no memory for now is answered: its caller samples on the CPU.
        for (id, refusal) in Jobs::waiting(cx, self.owner) {
            Jobs::abort(cx, id);
            let error = JobError::Misfit { wanted_mib: refusal.wanted >> 20, available_mib: refusal.available >> 20, reason: refusal.reason };
            self.answer(id, Err(error), &mut done);
        }
        done
    }
}

fn words_bytes(words: impl IntoIterator<Item = u32>) -> Vec<u8> {
    words.into_iter().flat_map(u32::to_le_bytes).collect()
}

/// Build `gpu_jobs` steps (`ClayMaterialize` + `ClayPack`) without appending `Step::Output`
/// (callers append `Output::fixed(out.packed, out.readback_bytes)` for standalone readback,
/// or chain into Slice 5A-2 replay steps).
#[allow(clippy::too_many_arguments)]
pub fn materialize_steps(
    kernels: &ClayGpuKernels,
    pool: &mut Pool,
    program_buf: BufRef,
    slot_costs: &[u32],
    meshes: &[(LiveId, BufRef)],
    coords: &[[i32; 3]],
    pitch: f32,
    from_canonical: [[f32; 4]; 3],
) -> Result<(Vec<Step>, ClayMaterializeOut), JobError> {
    materialize_into(kernels, pool, program_buf, slot_costs, meshes, coords, pitch, from_canonical, None)
}

/// [`materialize_steps`], packing into the head of `packed` (a replay's readback) when given.
#[allow(clippy::too_many_arguments)]
fn materialize_into(
    kernels: &ClayGpuKernels,
    pool: &mut Pool,
    program_buf: BufRef,
    slot_costs: &[u32],
    meshes: &[(LiveId, BufRef)],
    coords: &[[i32; 3]],
    pitch: f32,
    from_canonical: [[f32; 4]; 3],
    packed: Option<BufRef>,
) -> Result<(Vec<Step>, ClayMaterializeOut), JobError> {
    let fail = |e: String| JobError::Failed(e);
    let bricks = u32::try_from(coords.len()).ok().filter(|&n| n > 0 && n <= u32::MAX / BRICK_VOXELS as u32)
        .ok_or_else(|| fail(format!("clay materialize of {} bricks", coords.len())))?;
    let voxels = bricks * BRICK_VOXELS as u32;
    let brick_origins = pool.buffer("clay brick origins", bricks as u64 * 16);
    pool.upload(brick_origins, 0, words_bytes(coords.iter().flat_map(|b| [(b[0] * 8) as f32, (b[1] * 8) as f32, (b[2] * 8) as f32, 0.0]).map(f32::to_bits)));
    let frame = pool.buffer("clay frame", 64);
    let last = [pitch, BAND_HALF_CELLS * pitch, UNITS as f32, 0.0];
    pool.upload(frame, 0, words_bytes(from_canonical.iter().chain([&last]).flatten().map(|v| v.to_bits())));
    let costs = pool.buffer("clay slot costs", (slot_costs.len() as u64 + 1) * 4);
    pool.upload(costs, 0, words_bytes(slot_costs.iter().copied().chain([0])));
    let raw_sdf = pool.buffer("clay raw sdf", voxels as u64 * 4);
    let readback_bytes = bricks as u64 * PACKED_BRICK_WORDS as u64 * 4;
    let packed = match packed { Some(p) => p, None => pool.readback("clay packed", readback_bytes) };
    // a plain pass reads no continuation; a resume binds the runtime's
    let state = if kernels.bounded { pool.buffer("clay continuations", 16) } else { BufRef::RUNTIME };
    let bind = |name: LiveId| {
        if name == id!(program) { program_buf }
        else if name == id!(brick_origins) { brick_origins }
        else if name == id!(frame) { frame }
        else if name == id!(slot_costs) { costs }
        else if name == id!(raw_sdf) { raw_sdf }
        else if name == id!(packed) { packed }
        else if name == id!(continuations) { state }
        else { meshes.iter().find(|m| m.0 == name).map_or(BufRef::RUNTIME, |m| m.1) }
    };
    let elements = Elements::Fixed(voxels);
    let sample = if kernels.bounded {
        let p = Pass::new(&kernels.materialize, label("clay materialize"), elements, kernels.sample_cost.max(1), sample_ceiling(kernels.sample_cost), bind).zw(0, 1);
        Step::Pass(p.param_u32x4(id!(params_u), [voxels, bricks, 0, 0]).map_err(fail)?)
    } else {
        let p = Pass::new(&kernels.materialize, label("clay materialize resume"), elements, ROUND_BUDGET, RESUME_SLOTS, bind);
        Step::Resume { pass: p.param_u32x4(id!(params_u), [voxels, bricks, 0, 0]).map_err(fail)?, slots_ceiling: RESUME_SLOTS }
    };
    let pack = Pass::new(&kernels.pack, label("clay pack"), Elements::Fixed(bricks), PACK_COST, PACK_CEILING, bind).lanes()
        .param_u32x4(id!(params_u), [bricks, 0, 0, 0]).map_err(fail)?;
    Ok((vec![sample, Step::Pass(pack)], ClayMaterializeOut { raw_sdf, packed, brick_count: bricks, readback_bytes }))
}

/// `ClayPack`'s quantization of one distance: the low 16 bits of its i16.
fn quantize_u16(d: f32, h: f32, band: f32) -> u32 {
    if d < 0.0 - band { return 65536 - QUANT_MAX as u32; }
    if d > band { return QUANT_MAX as u32; }
    if d >= 0.0 - band && d <= band {
        let s = (d / h) * UNITS as f32;
        let a = s.abs();
        let lo = a.floor();
        let mut mag = lo as u32;
        if a - lo >= 0.5 { mag += 1; }
        mag = mag.min(QUANT_MAX as u32);
        if mag == 0 { return 0; }
        if s < 0.0 { return 65536 - mag; }
        return mag;
    }
    0
}

/// `ClayPack` of one brick's raw distances: its [`PACKED_BRICK_WORDS`] words.
fn pack_brick(raw: &[f32; BRICK_VOXELS], h: f32, band: f32, out: &mut Vec<u32>) {
    let (mut inside, mut outside) = (true, true);
    for &d in raw {
        if !(d < 0.0 - band) { inside = false; }
        if !(d > band) { outside = false; }
    }
    out.push(if inside { SUMMARY_SOLID } else if outside { SUMMARY_EMPTY } else { SUMMARY_DATA });
    out.extend(raw.chunks_exact(2).map(|d| quantize_u16(d[0], h, band) | (quantize_u16(d[1], h, band) << 16)));
}

/// Decode `ClayPack` readback bytes (`coords.len() * PACKED_BRICK_WORDS * 4` bytes) into
/// `ClayBrickEntry`s (`SolidInterior`, `EmptyExterior`, or `Data`).
pub fn decode_materialized(coords: &[[i32; 3]], bytes: &[u8]) -> Result<Vec<ClayBrickEntry>, String> {
    let brick_bytes = PACKED_BRICK_WORDS * 4;
    if bytes.len() != coords.len() * brick_bytes {
        return Err(format!("clay readback of {} bytes for {} bricks, expected {}", bytes.len(), coords.len(), coords.len() * brick_bytes));
    }
    let word = |b: &[u8]| u32::from_le_bytes([b[0], b[1], b[2], b[3]]);
    bytes.chunks_exact(brick_bytes).zip(coords).map(|(brick, coord)| match word(brick) {
        SUMMARY_SOLID => Ok(ClayBrickEntry::Absent(AbsentBrick::SolidInterior)),
        SUMMARY_EMPTY => Ok(ClayBrickEntry::Absent(AbsentBrick::EmptyExterior)),
        SUMMARY_DATA => {
            let mut sdf = [0i16; BRICK_VOXELS];
            for (pair, w) in sdf.chunks_exact_mut(2).zip(brick[4..].chunks_exact(4).map(word)) {
                pair[0] = w as u16 as i16;
                pair[1] = (w >> 16) as u16 as i16;
            }
            Ok(ClayBrickEntry::Data(Arc::new(ClayBrick { sdf, max_grad: 1.0, rev: 0 })))
        }
        other => Err(format!("clay brick {coord:?} read back summary {other}")),
    }).collect()
}

/// Bit-exact f32 CPU twin of `materialize_steps` + `decode_materialized` (**0 LSB** vs GPU).
pub fn materialize_twin(program: &Program, kernels: &[KernelSlot], coords: &[[i32; 3]], pitch: f32, from_canonical: [[f32; 4]; 3]) -> ClayGpuBatchResult {
    let band = BAND_HALF_CELLS * pitch;
    let mut words = Vec::with_capacity(coords.len() * PACKED_BRICK_WORDS);
    let mut raw = [0f32; BRICK_VOXELS];
    for brick in materialize_raw_twin(program, kernels, coords, pitch, from_canonical).chunks_exact(BRICK_VOXELS) {
        raw.copy_from_slice(brick);
        pack_brick(&raw, pitch, band, &mut words);
    }
    let sdf_entries = decode_materialized(coords, &words_bytes(words)).expect("the twin packs what it decodes");
    ClayGpuBatchResult { coords: coords.to_vec(), sdf_entries, stats: ItemStats::default() }
}

// ---------------------------------------------------------------------------------------------
// Bulk replay (slice 5A-2): a gesture log's dabs over the materialized base, one snapshot
// dispatch a dab, then each gesture's redistance, packed and read back in one output.
// ---------------------------------------------------------------------------------------------

/// Minimum dab count (on at least [`GPU_MATERIALIZE_THRESHOLD`] bricks) to prefer a GPU replay.
pub const GPU_REPLAY_DAB_THRESHOLD: usize = 16;
/// The replay pack's summary of a brick no dab made: never a brick of the island.
pub const SUMMARY_UNBORN: u32 = 3;
/// `brick_meta[bi].x`.
const KIND_UNBORN: u32 = 0;
const KIND_SOLID: u32 = 1;
const KIND_EMPTY: u32 = 2;
const KIND_DATA: u32 = 3;
const NONE: u32 = u32::MAX;
/// Brick coordinates are stored plus this (21 signed bits, as `pack_coord`), a voxel's plus
/// eight times it.
const COORD_BIAS: i32 = 1 << 20;
const VOXEL_BIAS: f32 = 8_388_608.0;
/// A field word is its quantized value plus this.
const Q_BIAS: u32 = 32768;
const Q_FAR: u32 = Q_BIAS + QUANT_MAX as u32;
const Q_DEEP: u32 = Q_BIAS - QUANT_MAX as u32;
/// The longest probe run of a [`brick_lut`] (the kernels' loop bound).
const LUT_PROBES: usize = 64;
/// A brick's largest squared gradient (in quantized units) at `max_grad == 1.15f32`: an active
/// brick above it keeps a redistance going.
const GRAD_CONVERGED: u64 = 84_639_996;
const FLAG_PLANE: u32 = 1 << 8;
const FLAG_COLOR: u32 = 1 << 9;
const FLAG_FINISH: u32 = 1 << 10;
const OP_SPRAY: u32 = 7;
const OP_GRAB: u32 = 8;
const OP_FOLLOW: u32 = 9;
/// The segment length squared below which a dab is its one point, and the surface follow's
/// tolerance (uniforms: no literal the backends could print differently).
const EPS_SEGMENT: f32 = 1e-18;
const EPS_FOLLOW: f32 = 1e-6;
const _: () = assert!(MAX_REDISTANCE_PASSES == 12);

type P3 = [f64; 3];
type Texels = Box<[[u8; 4]; 512]>;

fn op_code(op: ClayBrushOp) -> u32 {
    match op {
        ClayBrushOp::ClayAdd => 0,
        ClayBrushOp::ClayCarve => 1,
        ClayBrushOp::Raise => 2,
        ClayBrushOp::Lower => 3,
        ClayBrushOp::Crease => 4,
        ClayBrushOp::Smooth => 5,
        ClayBrushOp::Flatten => 6,
        ClayBrushOp::Spraypaint => OP_SPRAY,
        ClayBrushOp::Grab => OP_GRAB,
        ClayBrushOp::SurfaceFollow => OP_FOLLOW,
    }
}

/// Packed 64-byte (4 x vec4f) GPU dab record, the same for the GPU and the CPU twin.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GpuClayDab {
    /// a.xyz (a grab step: the brush's centre after it), radius.
    pub a_rad: [f32; 4],
    /// b.xyz, strength (a grab step: its pull in 0..=1).
    pub b_str: [f32; 4],
    /// Flatten's plane origin (a grab step: its displacement); w holds bits: the op in 0..8,
    /// has_plane bit 8, has_color bit 9, has_finish bit 10, roughness 16..24, metallic 24..32.
    pub aux0: [f32; 4],
    /// The unit normal of Flatten's plane or of a spray's facing; w holds the colour's bits (rgba8).
    pub aux1: [f32; 4],
}
const _: () = assert!(std::mem::size_of::<GpuClayDab>() == 64);

impl GpuClayDab {
    fn flags(&self) -> u32 { self.aux0[3].to_bits() }
    fn rgba(&self) -> u32 { self.aux1[3].to_bits() }
}

/// One dab of a gesture as the kernels run it: its records (one, or a grab's steps), and the
/// bricks (indices into [`ClayReplayPlan::coords`]) it makes, writes and may regrade.
#[derive(Clone, Debug)]
pub struct GpuClayDabBatch {
    /// The gesture, from 1.
    pub stroke_id: u32,
    pub op: ClayBrushOp,
    pub dabs: Vec<GpuClayDab>,
    /// Bricks this dab materializes (their first).
    pub born_bricks: Vec<u32>,
    /// Bricks its records write.
    pub active_bricks: Vec<u32>,
    /// Bricks whose gradient it may change: those two sets and their face neighbours.
    pub refresh_bricks: Vec<u32>,
    /// The gesture's last dab: its redistance follows.
    pub is_stroke_end: bool,
    /// The first dab of a surface follow: the field is snapshot before it.
    pub needs_surface_follow_snapshot: bool,
    /// With `is_stroke_end`: every brick the gesture's redistance can reach or regrade.
    pub redistance_bricks: Vec<u32>,
}

/// One gesture: its dabs in order, redistanced together when it ends.
#[derive(Clone, Debug)]
pub struct ClayReplayStroke {
    pub dabs: Vec<ClayDab>,
}

impl ClayReplayStroke {
    /// The dabs `ClayIsland::apply_stroke_in` applies for `stroke` over `points`.
    pub fn of(stroke: &Stroke, points: &[P3], plane: Option<(P3, P3)>) -> Option<Self> {
        let op = stroke_op_to_clay(stroke.op)?;
        let first = *points.first()?;
        let dab = |a, b| ClayDab { op, a, b, radius: stroke.radius, strength: stroke.strength, plane, color: stroke.rgba, finish: stroke.finish };
        Some(Self { dabs: if points.len() == 1 { vec![dab(first, first)] } else { points.windows(2).map(|s| dab(s[0], s[1])).collect() } })
    }
}

/// A replay as the kernels (and their twin) run it: the bricks, and the dabs in order.
#[derive(Clone, Debug)]
pub struct ClayReplayPlan {
    pub pitch: f32,
    /// Every brick a dab makes, their face neighbours, and what a spray paints or reads.
    pub coords: Vec<[i32; 3]>,
    /// Per brick, the batch that materializes it (`u32::MAX`: none does).
    pub born_dab: Vec<u32>,
    pub batches: Vec<GpuClayDabBatch>,
    /// Whether a dab carries a colour or a finish: without one no texel is kept or read back.
    pub styled: bool,
}

fn brick_of(v: [i32; 3]) -> [i32; 3] { v.map(|c| c.div_euclid(8)) }
fn bricks(lo: [i32; 3], hi: [i32; 3]) -> impl Iterator<Item = [i32; 3]> {
    (lo[2]..=hi[2]).flat_map(move |z| (lo[1]..=hi[1]).flat_map(move |y| (lo[0]..=hi[0]).map(move |x| [x, y, z])))
}
fn faces(b: [i32; 3]) -> [[i32; 3]; 6] {
    [[b[0] - 1, b[1], b[2]], [b[0] + 1, b[1], b[2]], [b[0], b[1] - 1, b[2]], [b[0], b[1] + 1, b[2]], [b[0], b[1], b[2] - 1], [b[0], b[1], b[2] + 1]]
}
fn unit64(v: P3) -> P3 {
    let n = v.iter().map(|x| x * x).sum::<f64>().sqrt();
    if n > 0.0 { v.map(|x| x / n) } else { [0., 0., 1.] }
}

/// Scratch sets by hash: what leaves a plan is sorted.
type BrickSet = std::collections::HashSet<[i32; 3]>;

/// One dab of a plan being laid out, its bricks by coordinates.
struct DabDraft {
    stroke: u32,
    op: ClayBrushOp,
    recs: Vec<GpuClayDab>,
    /// The bricks it makes, each once.
    born: Vec<[i32; 3]>,
    write: BrickSet,
    end: bool,
    snapshot: bool,
}

/// The dabs of [`ClayReplayPlan::build`] so far.
struct PlanDraft {
    /// The voxel pitch and half the band, mm.
    h: f64,
    band: f64,
    /// The first dab that makes each brick.
    born: HashMap<[i32; 3], u32>,
    /// What the sprays paint and read.
    extra: BrickSet,
    dabs: Vec<DabDraft>,
    styled: bool,
}

/// `b` and its face neighbours. Out of line: a set's growth is much code to repeat at each use.
#[inline(never)]
fn add_with_faces(set: &mut BrickSet, b: [i32; 3]) {
    set.insert(b);
    set.extend(faces(b));
}

/// The voxels within `reach` of the box `lo..hi`.
fn voxels(h: f64, lo: P3, hi: P3, reach: f64) -> ([i32; 3], [i32; 3]) {
    (std::array::from_fn(|j| ((lo[j] - reach) / h).ceil() as i32), std::array::from_fn(|j| ((hi[j] + reach) / h).floor() as i32))
}

fn dab_record(a: P3, b: P3, r: f64, s: f64, aux0: P3, aux1: P3, flags: u32, rgba: u32) -> GpuClayDab {
    let f = |p: P3| p.map(|x| x as f32);
    let (a, b, x0, x1) = (f(a), f(b), f(aux0), f(aux1));
    GpuClayDab { a_rad: [a[0], a[1], a[2], r as f32], b_str: [b[0], b[1], b[2], s as f32], aux0: [x0[0], x0[1], x0[2], f32::from_bits(flags)], aux1: [x1[0], x1[1], x1[2], f32::from_bits(rgba)] }
}

impl PlanDraft {
    /// The bricks `ClayIsland::materialize` makes round a box, the next dab their first.
    fn materialize(&mut self, draft: &mut DabDraft, lo: P3, hi: P3) {
        let (h, k) = (self.h, self.dabs.len() as u32);
        let lower = lo.map(|x| (x / (8. * h)).floor() as i32 - 1);
        let upper = hi.map(|x| (x / (8. * h)).floor() as i32 + 1);
        for b in bricks(lower, upper) {
            if let std::collections::hash_map::Entry::Vacant(e) = self.born.entry(b) { e.insert(k); draft.born.push(b); }
        }
    }

    /// Append a dab of the gesture `stroke` (from 1); one that does nothing is left out.
    fn push_dab(&mut self, stroke: u32, dab: &ClayDab, base: &dyn Fn(P3) -> f64) {
        let (h, band, r) = (self.h, self.band, dab.radius);
        if !(r > 0. && r.is_finite()) { return; }
        let mut draft = DabDraft { stroke, op: dab.op, recs: Vec::new(), born: Vec::new(), write: BrickSet::new(), end: false, snapshot: false };
        let lo: P3 = std::array::from_fn(|j| dab.a[j].min(dab.b[j]));
        let hi: P3 = std::array::from_fn(|j| dab.a[j].max(dab.b[j]));
        let op = op_code(dab.op);
        match dab.op {
            ClayBrushOp::Spraypaint => {
                let Some(color) = dab.color.filter(|c| c[3] > 0) else { return };
                let (lower, upper) = voxels(h, lo, hi, r);
                for b in bricks(brick_of(lower), brick_of(upper)) {
                    if !self.born.contains_key(&b) {
                        // a brick of the base alone, far from its surface, is not painted
                        let centre = b.map(|c| (f64::from(c * 8) + 3.5) * h);
                        if base(centre).abs() > 2. * (3.5 * 3f64.sqrt() + 2.) * h { continue; }
                    }
                    draft.write.insert(b);
                    add_with_faces(&mut self.extra, b);
                }
                let mut flags = op | FLAG_COLOR;
                let mut normal = [0.; 3];
                if let Some((_, n)) = dab.plane {
                    flags |= FLAG_PLANE;
                    normal = unit64(n);
                    // the occlusion samples lie between the brush's contact and the voxels
                    let reach = r.max(2. * h) + h;
                    let (lower, upper) = (lo.map(|x| ((x - reach) / h).floor() as i32), hi.map(|x| ((x + reach) / h).floor() as i32 + 1));
                    self.extra.extend(bricks(brick_of(lower), brick_of(upper)));
                }
                if let Some(finish) = dab.finish { flags |= FLAG_FINISH | u32::from(finish[0]) << 16 | u32::from(finish[1]) << 24; }
                draft.recs.push(dab_record(dab.a, dab.b, r, dab.strength, [0.; 3], normal, flags, u32::from_le_bytes(color)));
                self.styled = true;
            }
            ClayBrushOp::Grab => {
                let delta: P3 = std::array::from_fn(|j| dab.b[j] - dab.a[j]);
                let length = delta.iter().map(|x| x * x).sum::<f64>().sqrt();
                if length < 1e-9 { return; }
                let steps = ((length / (0.25 * r)).ceil() as usize).clamp(1, 32);
                let pull = dab.strength.clamp(0., 1.);
                let step = delta.map(|x| x / steps as f64);
                let centre = |i: usize| -> P3 { std::array::from_fn(|j| dab.a[j] + delta[j] * (i as f64 / steps as f64)) };
                for i in 0..steps {
                    let (c0, c) = (centre(i), centre(i + 1));
                    self.materialize(&mut draft, std::array::from_fn(|j| c0[j].min(c[j]) - (r + band)), std::array::from_fn(|j| c0[j].max(c[j]) + (r + band)));
                    let (lower, upper) = voxels(h, c, c, r);
                    draft.write.extend(bricks(brick_of(lower), brick_of(upper)));
                    draft.recs.push(dab_record(c, c0, r, pull, step, [0.; 3], op, 0));
                }
            }
            _ => {
                let cap_r = r * (0.35 + 0.65 * dab.strength.clamp(0.05, 1.));
                let blend = r * 0.45;
                let reach = if matches!(dab.op, ClayBrushOp::ClayAdd | ClayBrushOp::ClayCarve) { cap_r + blend + band } else { r };
                let extent = reach.max(r + band);
                self.materialize(&mut draft, lo.map(|x| x - extent), hi.map(|x| x + extent));
                let (lower, upper) = voxels(h, lo, hi, reach);
                draft.write.extend(bricks(brick_of(lower), brick_of(upper)));
                let styles = !matches!(dab.op, ClayBrushOp::Smooth | ClayBrushOp::Flatten);
                let mut flags = op;
                let mut rgba = 0;
                if let Some(c) = dab.color.filter(|c| c[3] > 0 && styles) { flags |= FLAG_COLOR; rgba = u32::from_le_bytes(c); self.styled = true; }
                if let Some(finish) = dab.finish.filter(|_| styles) { flags |= FLAG_FINISH | u32::from(finish[0]) << 16 | u32::from(finish[1]) << 24; self.styled = true; }
                let (mut origin, mut normal) = ([0.; 3], [0.; 3]);
                if let (ClayBrushOp::Flatten, Some((o, n))) = (dab.op, dab.plane) { flags |= FLAG_PLANE; origin = o; normal = unit64(n); }
                draft.recs.push(dab_record(dab.a, dab.b, r, dab.strength, origin, normal, flags, rgba));
            }
        }
        self.dabs.push(draft);
    }
}

impl ClayReplayPlan {
    /// The plan of `ClayIsland::from_strokes(pitch, strokes, base)`.
    pub fn from_strokes(pitch: f32, strokes: &Strokes, base: &dyn Fn(P3) -> f64) -> Self {
        let list: Vec<ClayReplayStroke> = strokes.applied().filter_map(|(i, stroke)| {
            ClayReplayStroke::of(stroke, strokes.stroke_points(i), stroke.gesture_plane.map(|(p, n)| (p.map(f64::from), n.map(f64::from))))
        }).collect();
        Self::build(pitch, &list, base)
    }

    /// The plan of `clay_regen::bake_island(pitch, strokes, anchor, base)`: the log's strokes in
    /// the canonical frame of an island anchored as `anchor` is, over part-local `base` (asked
    /// where the island's map from its canonical frame puts the point). A part-local anchor
    /// gives [`Self::from_strokes`]'s plan. With it, the island's map from its canonical frame:
    /// what the kernels sample the base through ([`ClayReplayRequest::from_canonical`]).
    ///
    /// Cost: [`Self::build`]'s, O(bricks a dab) and a base sample per brick a spray reaches
    /// unmade. Off the UI thread for a long log or a mesh base.
    pub fn from_anchored(pitch: f32, strokes: &Strokes, anchor: &ClayAnchor, status: &AnchorStatus, base: &dyn Fn(P3) -> f64) -> (Self, [[f64; 4]; 3]) {
        let mut frame = ClayIsland::new(pitch);
        frame.set_anchor(anchor.clone(), status.clone());
        let (from, moved) = (frame.from_canonical, !frame.is_identity_transport);
        let list: Vec<ClayReplayStroke> = strokes.applied().filter_map(|(i, stroke)| {
            let (points, plane) = stroke_in_canonical(&frame, strokes, i);
            ClayReplayStroke::of(stroke, &points, plane)
        }).collect();
        (Self::build(pitch, &list, &|p| base(if moved { apply_rigid(&from, p) } else { p })), from)
    }

    /// The number of dabs (grab steps counted apart).
    pub fn dabs(&self) -> usize { self.batches.iter().map(|b| b.dabs.len()).sum() }

    /// Lays `strokes` out for the kernels. Which bricks a dab makes and writes depends on its
    /// geometry alone, so all of it is known here: O(bricks a dab) host work, no field read.
    /// `base` (canonical mm) is asked once per brick a spray would paint before any dab made
    /// it, as `ClayIsland::apply_spraypaint_dab` asks.
    pub fn build(pitch: f32, strokes: &[ClayReplayStroke], base: &dyn Fn(P3) -> f64) -> Self {
        let h = pitch as f64;
        let mut plan = PlanDraft { h, band: BAND_HALF_CELLS as f64 * h, born: HashMap::new(), extra: BrickSet::new(), dabs: Vec::new(), styled: false };
        for (s, stroke) in strokes.iter().enumerate() {
            let first = plan.dabs.len();
            for dab in &stroke.dabs { plan.push_dab(s as u32 + 1, dab, base); }
            if let Some(last) = plan.dabs[first..].last_mut() {
                last.end = true;
                // the gesture's first dab that runs (one before it may have been skipped)
                plan.dabs[first].snapshot = plan.dabs[first].op == ClayBrushOp::SurfaceFollow;
            }
        }
        let PlanDraft { born, extra: mut all, dabs, styled, .. } = plan;
        // every brick a dab makes, their face neighbours (a smooth or a redistance reads them),
        // and what the sprays paint and read
        for b in born.keys() { add_with_faces(&mut all, *b); }
        let mut coords: Vec<[i32; 3]> = all.into_iter().filter(|b| b.iter().all(|c| (-COORD_BIAS..COORD_BIAS).contains(c))).collect();
        coords.sort_unstable();
        let index: HashMap<[i32; 3], u32> = coords.iter().enumerate().map(|(i, b)| (*b, i as u32)).collect();
        // `coords` is sorted, so a list sorted by index is the set in brick order.
        let listed = |set: &mut dyn Iterator<Item = &[i32; 3]>| -> Vec<u32> {
            let mut list: Vec<u32> = set.filter_map(|b| index.get(b).copied()).collect();
            list.sort_unstable();
            list
        };
        let mut batches = Vec::with_capacity(dabs.len());
        let mut gesture = BrickSet::new();
        for d in dabs {
            let mut refresh = BrickSet::new();
            if d.op != ClayBrushOp::Spraypaint {
                for b in d.born.iter().chain(&d.write) { add_with_faces(&mut refresh, *b); }
            }
            gesture.extend(refresh.iter().copied());
            let mut redistance = BrickSet::new();
            if d.end {
                // a redistance writes the bricks beside a dirty one and regrades their neighbours
                for b in &gesture { redistance.extend(bricks(b.map(|c| c - 1), b.map(|c| c + 1))); }
                for b in redistance.clone() { redistance.extend(faces(b)); }
                gesture.clear();
            }
            batches.push(GpuClayDabBatch {
                stroke_id: d.stroke, op: d.op, dabs: d.recs, born_bricks: listed(&mut d.born.iter()), active_bricks: listed(&mut d.write.iter()),
                refresh_bricks: listed(&mut refresh.iter()), is_stroke_end: d.end, needs_surface_follow_snapshot: d.snapshot, redistance_bricks: listed(&mut redistance.iter()),
            });
        }
        let born_dab = coords.iter().map(|b| born.get(b).copied().unwrap_or(u32::MAX)).collect();
        Self { pitch, coords, born_dab, batches, styled }
    }
}

fn lut_hash(b: [u32; 3]) -> u32 {
    let i = b[0].wrapping_mul(73_856_093) ^ b[1].wrapping_mul(19_349_663) ^ b[2].wrapping_mul(83_492_791);
    i ^ (i >> 15)
}
fn biased(b: [i32; 3]) -> [u32; 3] { b.map(|c| (c + COORD_BIAS) as u32) }

/// The open-addressed brick table the kernels look bricks up in: `[bx, by, bz, index]` with
/// the coordinates biased by 2^20, an empty slot's index `0xFFFF_FFFF`, linear probing from
/// the coordinates' hash. At least `(2 n).next_power_of_two().max(64)` slots, doubled until
/// no probe run reaches the kernels' bound.
pub fn brick_lut(coords: &[[i32; 3]]) -> Vec<[u32; 4]> {
    let mut cap = (coords.len() * 2).next_power_of_two().max(64);
    'grow: loop {
        let mask = cap as u32 - 1;
        let mut lut = vec![[0, 0, 0, NONE]; cap];
        for (bi, b) in coords.iter().enumerate() {
            let b = biased(*b);
            let mut i = lut_hash(b) & mask;
            let mut probes = 0;
            while lut[i as usize][3] != NONE {
                i = (i + 1) & mask;
                probes += 1;
                if probes + 1 >= LUT_PROBES { cap *= 2; continue 'grow; }
            }
            lut[i as usize] = [b[0], b[1], b[2], bi as u32];
        }
        return lut;
    }
}

/// The colour tables as the kernels read them: 256 linear values (f32 bits) by sRGB byte, then
/// the 4096 sRGB bytes by linear step, four a word.
pub fn srgb_tables() -> Vec<u32> {
    let (linear, srgb) = clay_color_tables();
    linear.iter().map(|v| v.to_bits()).chain(srgb.chunks_exact(4).map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]]))).collect()
}

/// A brick's gradient bound as `ClayIsland` keeps it, from its largest squared difference
/// `(hi, lo)` in quantized units: the least f32 at or above `sqrt(l) / 8000` (1 at most), as
/// that f32's bits less 1.0's. Integers alone: `f = k 2^(e - 23)` is at or above the root
/// exactly when `(125 k)^2 >= l 2^(34 - 2 e)`, both under 2^62.
fn grad_key(hi: u32, lo: u32) -> u32 {
    if hi == 0 && lo <= 64_000_000 { return 0; }
    let e = if hi != 0 { 3 } else if lo <= 256_000_000 { 0 } else if lo <= 1_024_000_000 { 1 } else if lo <= 4_096_000_000 { 2 } else { 3 };
    let (xh, xl) = match e { 0 => (lo << 2, 0), 1 => (lo, 0), 2 => (lo >> 2, lo << 30), _ => ((hi << 28) | (lo >> 4), lo << 28) };
    let mut k = 1u32 << 23;
    let mut bit = 1u32 << 22;
    for _ in 0..23 {
        let cand = k | bit;
        let a = cand * 125;
        let (ah, al) = (a >> 16, a & 65535);
        let mid = ah * al;
        let l0 = al * al;
        let l1 = l0.wrapping_add(mid << 17);
        let mut sh = ah * ah + (mid >> 15);
        if l1 < l0 { sh += 1; }
        if sh < xh || (sh == xh && l1 < xl) { k = cand; }
        bit >>= 1;
    }
    (e << 23) + (k + 1 - (1 << 23))
}

fn clamp01(x: f32) -> f32 { x.max(0.0).min(1.0) }
fn len3(x: f32, y: f32, z: f32) -> f32 { ((x * x + y * y) + z * z).sqrt() }
fn smin32(a: f32, b: f32, k: f32) -> f32 {
    if k <= 0.0 { return a.min(b); }
    let h = clamp01(0.5 + (0.5 * (b - a)) / k);
    (b + (a - b) * h) - (k * h) * (1.0 - h)
}
/// `x` rounded half away from zero into 0..=cap (a NaN is 0), as `x.round() as u8` rounds.
fn rnd(x: f32, cap: u32) -> u32 {
    if !(x > 0.0) { return 0; }
    if x >= cap as f32 { return cap; }
    let lo = x.floor();
    let mut m = lo as u32;
    if x - lo >= 0.5 { m += 1; }
    m.min(cap)
}
/// `d` in units of `h / 8000`, rounded half away from zero into the band, as a field word.
fn quant(d: f32, h: f32) -> u32 {
    let s = (d / h) * 8000.0;
    let a = s.abs();
    if !(a > 0.0) { return Q_BIAS; }
    let mut mag = QUANT_MAX as u32;
    if a < 32000.0 {
        let lo = a.floor();
        mag = lo as u32;
        if a - lo >= 0.5 { mag += 1; }
    }
    if s < 0.0 { Q_BIAS - mag } else { Q_BIAS + mag }
}
fn fq(word: u32) -> f32 { word as f32 - 32768.0 }
fn capsule32(p: [f32; 3], a: [f32; 3], b: [f32; 3]) -> f32 {
    let ab = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
    let ap = [p[0] - a[0], p[1] - a[1], p[2] - a[2]];
    let l = (ab[0] * ab[0] + ab[1] * ab[1]) + ab[2] * ab[2];
    let mut t = 0.0;
    if l > EPS_SEGMENT { t = clamp01(((ap[0] * ab[0] + ap[1] * ab[1]) + ap[2] * ab[2]) / l); }
    len3(ap[0] - ab[0] * t, ap[1] - ab[1] * t, ap[2] - ab[2] * t)
}

/// The kernels' buffers on the host: every method is one kernel, thread for thread and f32
/// operation for f32 operation.
struct Sim<'a> {
    h: f32,
    n: usize,
    bcoords: Vec<[u32; 3]>,
    lut: Vec<[u32; 4]>,
    mask: u32,
    tables: Vec<u32>,
    base: &'a [f32],
    sdf: Vec<u32>,
    color: Vec<u32>,
    finish: Vec<u32>,
    /// `[kind, born_dab, dirty_stroke, grad_lo]`.
    meta: Vec<[u32; 4]>,
    grad_hi: Vec<u32>,
    active: Vec<u32>,
    start_sdf: Vec<u32>,
    start_meta: Vec<[u32; 4]>,
    /// The redistance's frozen field word, and the interface target above it (0: none).
    targets: Vec<u32>,
    plane: [[f32; 3]; 2],
}

impl<'a> Sim<'a> {
    fn new(plan: &ClayReplayPlan, base: &'a [f32]) -> Self {
        let n = plan.coords.len();
        assert_eq!(base.len(), n * BRICK_VOXELS, "one base distance a voxel");
        let lut = brick_lut(&plan.coords);
        Self {
            h: plan.pitch, n, bcoords: plan.coords.iter().map(|b| biased(*b)).collect(), mask: lut.len() as u32 - 1, lut, tables: srgb_tables(), base,
            sdf: vec![0; n * BRICK_VOXELS], color: vec![0; n * BRICK_VOXELS], finish: vec![0; n * BRICK_VOXELS], meta: vec![[KIND_UNBORN, NONE, 0, 0]; n], grad_hi: vec![0; n],
            active: vec![0; n], start_sdf: Vec::new(), start_meta: Vec::new(), targets: vec![0; n * BRICK_VOXELS], plane: [[0.; 3]; 2],
        }
    }
    fn band(&self) -> f32 { 4.0 * self.h }
    fn find(&self, b: [u32; 3]) -> u32 {
        let mut i = lut_hash(b) & self.mask;
        for _ in 0..LUT_PROBES {
            let e = self.lut[i as usize];
            if e[3] == NONE { break; }
            if e[0] == b[0] && e[1] == b[1] && e[2] == b[2] { return e[3]; }
            i = (i + 1) & self.mask;
        }
        NONE
    }
    fn brick_ref(&self, g: [u32; 3], own: u32) -> u32 {
        let b = [g[0] >> 3, g[1] >> 3, g[2] >> 3];
        if b == self.bcoords[own as usize] { own } else { self.find(b) }
    }
    fn lattice_q(&self, bi: u32, li: u32) -> f32 {
        if bi == NONE { return f32::from(QUANT_MAX); }
        let k = bi as usize * BRICK_VOXELS + li as usize;
        if self.meta[bi as usize][0] == KIND_UNBORN { return fq(quant(self.base[k], self.h)); }
        fq(self.sdf[k])
    }
    fn lattice(&self, bi: u32, li: u32) -> f32 {
        self.lattice_q(bi, li) * (self.h / 8000.0)
    }
    fn lattice_g_q(&self, g: [u32; 3], own: u32) -> f32 {
        self.lattice_q(self.brick_ref(g, own), (g[0] & 7) + ((g[1] & 7) << 3) + ((g[2] & 7) << 6))
    }
    fn lattice_g(&self, g: [u32; 3], own: u32) -> f32 {
        self.lattice_g_q(g, own) * (self.h / 8000.0)
    }
    fn cell(&self, p: [f32; 3]) -> ([u32; 3], [f32; 3]) {
        let g = [p[0] / self.h, p[1] / self.h, p[2] / self.h];
        let f = g.map(f32::floor);
        ([(f[0] + VOXEL_BIAS) as u32, (f[1] + VOXEL_BIAS) as u32, (f[2] + VOXEL_BIAS) as u32], [g[0] - f[0], g[1] - f[1], g[2] - f[2]])
    }
    fn corner(v: [u32; 3], t: [f32; 3], i: u32) -> ([u32; 3], f32) {
        let o = [i & 1, (i >> 1) & 1, (i >> 2) & 1];
        let w: [f32; 3] = std::array::from_fn(|k| if o[k] == 1 { t[k] } else { 1.0 - t[k] });
        ([v[0] + o[0], v[1] + o[1], v[2] + o[2]], (w[0] * w[1]) * w[2])
    }
    /// The field at `p`, trilinear over the lattice.
    fn sample(&self, p: [f32; 3], own: u32) -> f32 {
        let (v, t) = self.cell(p);
        let mut sum = 0.0;
        for i in 0..8 {
            let (g, w) = Self::corner(v, t, i);
            if w != 0.0 { sum += w * self.lattice_g(g, own); }
        }
        sum
    }
    /// A texel map at `p`, trilinear by coverage.
    fn sample_tex(&self, tex: &[u32], p: [f32; 3], own: u32) -> u32 {
        let (v, t) = self.cell(p);
        let mut s = [0f32; 4];
        for i in 0..8 {
            let (g, w) = Self::corner(v, t, i);
            let bi = self.brick_ref(g, own);
            if bi != NONE {
                let c = tex[bi as usize * BRICK_VOXELS + ((g[0] & 7) + ((g[1] & 7) << 3) + ((g[2] & 7) << 6)) as usize];
                let a = c >> 24;
                if a != 0 {
                    let weight = (w * a as f32) / 255.0;
                    s[0] += weight * (c & 255) as f32;
                    s[1] += weight * ((c >> 8) & 255) as f32;
                    s[2] += weight * ((c >> 16) & 255) as f32;
                    s[3] += weight;
                }
            }
        }
        let alpha = rnd(s[3] * 255.0, 255);
        if alpha == 0 { return 0; }
        rnd(s[0] / s[3], 255) | (rnd(s[1] / s[3], 255) << 8) | (rnd(s[2] / s[3], 255) << 16) | (alpha << 24)
    }
    fn lin(&self, byte: u32) -> f32 { f32::from_bits(self.tables[byte as usize]) }
    fn srgb(&self, i: u32) -> u32 { (self.tables[256 + (i >> 2) as usize] >> ((i & 3) * 8)) & 255 }
    fn blend_over(&self, dst: u32, src: u32, w: f32) -> u32 {
        let rgb = src & 0xff_ffff;
        if w >= 0.999 { return rgb | 0xff00_0000; }
        let da = (dst >> 24) as f32 / 255.0;
        let keep = da * (1.0 - w);
        let alpha = w + keep;
        let coverage = rnd(alpha * 255.0, 255);
        if (dst >> 24) == 0 || (dst & 0xff_ffff) == rgb { return rgb | (coverage << 24); }
        let mut out = coverage << 24;
        for k in 0..3 {
            let s = (src >> (k * 8)) & 255;
            let d = (dst >> (k * 8)) & 255;
            let c = (self.lin(s) * w + self.lin(d) * keep) / alpha;
            out |= self.srgb(rnd(c * 4095.0, 4095)) << (k * 8);
        }
        out
    }
    fn blend_finish(dst: u32, src: u32, w: f32) -> u32 {
        if w >= 0.999 { return (src & 65535) | 0xff00_0000; }
        let keep = ((dst >> 24) as f32 / 255.0) * (1.0 - w);
        let alpha = w + keep;
        let mut out = rnd(alpha * 255.0, 255) << 24;
        for k in 0..2 {
            let s = ((src >> (k * 8)) & 255) as f32;
            let d = ((dst >> (k * 8)) & 255) as f32;
            out |= rnd((s * w + d * keep) / alpha, 255) << (k * 8);
        }
        out
    }
    fn voxel(&self, bi: u32, li: u32) -> ([u32; 3], [f32; 3]) {
        let c = self.bcoords[bi as usize];
        let g = [c[0] * 8 + (li & 7), c[1] * 8 + ((li >> 3) & 7), c[2] * 8 + (li >> 6)];
        (g, [(g[0] as f32 - VOXEL_BIAS) * self.h, (g[1] as f32 - VOXEL_BIAS) * self.h, (g[2] as f32 - VOXEL_BIAS) * self.h])
    }

    /// `ClayCommitBricks`, mode 4: every brick unborn, no texel.
    fn clear(&mut self) {
        self.color.fill(0);
        self.finish.fill(0);
        self.meta.fill([KIND_UNBORN, NONE, 0, 0]);
        self.grad_hi.fill(0);
    }
    /// `ClayCommitBricks`, mode 3.
    fn snapshot(&mut self) {
        self.start_sdf = self.sdf.clone();
        self.start_meta = self.meta.clone();
    }
    /// `ClayCommitBricks`, mode 1: the bricks of `list` take the base, quantized, and its kind.
    fn birth(&mut self, list: &[u32], batch: u32, stroke: u32) {
        let (h, band) = (self.h, self.band());
        for &bi in list {
            let at = bi as usize * BRICK_VOXELS;
            let mut flags = 3;
            for i in 0..BRICK_VOXELS {
                let d = self.base[at + i];
                if !(d < 0.0 - band) { flags &= 2; }
                if !(d > band) { flags &= 1; }
                self.sdf[at + i] = if d < 0.0 - band { Q_DEEP } else if d > band { Q_FAR } else { quant(d, h) };
            }
            let kind = if flags & 1 != 0 { KIND_SOLID } else if flags & 2 != 0 { KIND_EMPTY } else { KIND_DATA };
            self.meta[bi as usize] = [kind, batch, stroke, 0];
            self.grad_hi[bi as usize] = 0;
        }
    }
    /// `ClayFlattenPlane`: the plane through the field at the dab's first point.
    fn flatten_plane(&mut self, r: &GpuClayDab) {
        let (a, h) = ([r.a_rad[0], r.a_rad[1], r.a_rad[2]], self.h);
        let n: [f32; 3] = std::array::from_fn(|k| {
            let (mut lo, mut hi) = (a, a);
            lo[k] -= h;
            hi[k] += h;
            self.sample(hi, 0) - self.sample(lo, 0)
        });
        let l = len3(n[0], n[1], n[2]);
        let n = if l > 0.0 { [n[0] / l, n[1] / l, n[2] / l] } else { [0.0, 0.0, 1.0] };
        let d = self.sample(a, 0);
        self.plane = [[a[0] - d * n[0], a[1] - d * n[1], a[2] - d * n[2]], n];
    }
    /// `ClayDab`: one record over the bricks of `list`, reading the state, into the scratch
    /// (field word, colour, finish per voxel of each listed brick).
    fn dab(&self, r: &GpuClayDab, list: &[u32]) -> Vec<[u32; 3]> {
        let mut scratch = Vec::with_capacity(list.len() * BRICK_VOXELS);
        for &bi in list {
            for li in 0..BRICK_VOXELS as u32 { scratch.push(self.dab_voxel(r, bi, li)); }
        }
        scratch
    }
    fn dab_voxel(&self, r: &GpuClayDab, bi: u32, li: u32) -> [u32; 3] {
        let k = bi as usize * BRICK_VOXELS + li as usize;
        let q = self.sdf[k];
        let (mut out_q, mut col, mut fin) = (q, self.color[k], self.finish[k]);
        let (flags, rgba) = (r.flags(), r.rgba());
        let op = flags & 255;
        let (h, band) = (self.h, self.band());
        let (g, p) = self.voxel(bi, li);
        let kind = self.meta[bi as usize][0];
        let (a, b) = ([r.a_rad[0], r.a_rad[1], r.a_rad[2]], [r.b_str[0], r.b_str[1], r.b_str[2]]);
        let (rad, strength) = (r.a_rad[3], r.b_str[3]);
        let at = |dx: i32, dy: i32, dz: i32| self.lattice_g([(g[0] as i32 + dx) as u32, (g[1] as i32 + dy) as u32, (g[2] as i32 + dz) as u32], bi);
        if op == OP_SPRAY {
            if kind == KIND_UNBORN || kind == KIND_DATA {
                let ab = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
                let l = (ab[0] * ab[0] + ab[1] * ab[1]) + ab[2] * ab[2];
                let mut t = 0.0;
                if l > EPS_SEGMENT { t = clamp01((((p[0] - a[0]) * ab[0] + (p[1] - a[1]) * ab[1]) + (p[2] - a[2]) * ab[2]) / l); }
                let near = [a[0] + ab[0] * t, a[1] + ab[1] * t, a[2] + ab[2] * t];
                let dist = len3(p[0] - near[0], p[1] - near[1], p[2] - near[2]);
                if dist < rad {
                    let d = self.lattice(bi, li);
                    if d.abs() <= 2.0 * h {
                        let mut ok = true;
                        if flags & FLAG_PLANE != 0 {
                            let n = [r.aux1[0], r.aux1[1], r.aux1[2]];
                            let g0 = at(1, 0, 0) - at(-1, 0, 0);
                            let g1 = at(0, 1, 0) - at(0, -1, 0);
                            let g2 = at(0, 0, 1) - at(0, 0, -1);
                            let gl = len3(g0, g1, g2);
                            let (mut u0, mut u1, mut u2) = (0.0, 0.0, 1.0);
                            if gl > 0.0 { u0 = g0 / gl; u1 = g1 / gl; u2 = g2 / gl; }
                            if ((u0 * n[0] + u1 * n[1]) + u2 * n[2]) <= 0.15 { ok = false; }
                            else {
                                let f = [near[0] + (n[0] * 2.0) * h, near[1] + (n[1] * 2.0) * h, near[2] + (n[2] * 2.0) * h];
                                for j in 0..3u32 {
                                    let tt = 0.25 * (j + 1) as f32;
                                    let qp = [f[0] + (p[0] - f[0]) * tt, f[1] + (p[1] - f[1]) * tt, f[2] + (p[2] - f[2]) * tt];
                                    if self.sample(qp, bi) < d.min(0.0) * tt - 0.6 * h { ok = false; }
                                }
                            }
                        }
                        if ok {
                            let t2 = dist / rad;
                            let a8 = (rgba >> 24) as f32;
                            let gain = (clamp01(strength) * a8) / 255.0;
                            let falloff = ((1.0 - t2 * t2) * (1.0 - t2 * t2)) * gain;
                            if falloff > 0.001953125 {
                                col = self.blend_over(col, rgba, falloff);
                                if flags & FLAG_FINISH != 0 { fin = Self::blend_finish(fin, flags >> 16, (falloff * 255.0) / a8); }
                            }
                        }
                    }
                }
            }
        } else if op == OP_GRAB {
            if kind != KIND_UNBORN {
                let dist = len3(p[0] - a[0], p[1] - a[1], p[2] - a[2]);
                if dist < rad {
                    let t = dist / rad;
                    let w = (strength * ((1.0 - t) * (1.0 - t))) * (1.0 + 2.0 * t);
                    let from = [p[0] - w * r.aux0[0], p[1] - w * r.aux0[1], p[2] - w * r.aux0[2]];
                    out_q = quant(self.sample(from, bi), h);
                    col = self.sample_tex(&self.color, from, bi);
                    fin = self.sample_tex(&self.finish, from, bi);
                }
            }
        } else if kind != KIND_UNBORN {
            let dist = capsule32(p, a, b);
            let cap_r = rad * (0.35 + 0.65 * strength.max(0.05).min(1.0));
            let blend = rad * 0.45;
            let mut reach = rad;
            if op < 2 { reach = (cap_r + blend) + band; }
            if dist < reach {
                let d = fq(q) * (h / 8000.0);
                let t = (dist / rad).min(1.0);
                let w = ((1.0 - t) * (1.0 - t)) * (1.0 + 2.0 * t);
                let s01 = clamp01(strength);
                let mut next = d;
                let mut follows = false;
                if op == 0 { next = smin32(d, dist - cap_r, blend); }
                else if op == 1 { next = 0.0 - smin32(0.0 - d, dist - cap_r, blend); }
                else if op == 2 { next = d - ((strength * rad) * 0.35) * w; }
                else if op == 3 { next = d + ((strength * rad) * 0.35) * w; }
                else if op == 4 { next = d + (((strength * rad) * 0.45) * w) * w; }
                else if op == 5 {
                    let avg = (((at(-1, 0, 0) + at(1, 0, 0)) + (at(0, -1, 0) + at(0, 1, 0))) + (at(0, 0, -1) + at(0, 0, 1))) / 6.0;
                    next = d + (((avg - d) * s01) * 0.5) * w;
                } else if op == 6 {
                    let (mut o, mut n) = ([r.aux0[0], r.aux0[1], r.aux0[2]], [r.aux1[0], r.aux1[1], r.aux1[2]]);
                    if flags & FLAG_PLANE == 0 { o = self.plane[0]; n = self.plane[1]; }
                    let ftarget = ((p[0] - o[0]) * n[0] + (p[1] - o[1]) * n[1]) + (p[2] - o[2]) * n[2];
                    next = d + (((ftarget - d) * s01) * 0.5) * w;
                } else if op == OP_FOLLOW {
                    let lift = ((s01 * rad) * 0.35) * w;
                    let q = if self.start_meta[bi as usize][0] == KIND_UNBORN { quant(self.base[k], h) } else { self.start_sdf[k] };
                    let mut d0 = fq(q) * (h / 8000.0);
                    // a voxel at the band's end only knows it is far: the base's own distance
                    if lift >= band - h && d0 >= band - EPS_FOLLOW { d0 = d0.max(self.base[k]); }
                    let starget = d0 - lift;
                    follows = starget < d - EPS_FOLLOW;
                    next = d.min(starget);
                }
                let has_color = flags & FLAG_COLOR != 0;
                let has_finish = flags & FLAG_FINISH != 0;
                let clears = op < 2;
                let colours = has_color || (clears && (col >> 24) != 0);
                let glosses = has_finish || (clears && (fin >> 24) != 0);
                if colours || glosses {
                    let mut weight = 0.0;
                    let near = next.abs() <= 2.5 * h;
                    if op == 0 {
                        if q == Q_FAR && dist - cap_r < band { weight = 1.0; } else { weight = clamp01(0.5 + (0.5 * (d - (dist - cap_r))) / blend); }
                    } else if op == 1 {
                        if near { weight = clamp01(0.5 + (0.5 * ((0.0 - d) - (dist - cap_r))) / blend); }
                    } else if op == 2 || op == 3 || op == 4 {
                        if near { weight = w; }
                    } else if op == OP_FOLLOW && follows && near { weight = w; }
                    if colours {
                        if has_color {
                            let cw = weight * ((rgba >> 24) as f32 / 255.0);
                            if cw > 0.001953125 { col = self.blend_over(col, rgba, cw); }
                        } else if (col >> 24) != 0 {
                            col = (col & 0xff_ffff) | (rnd((col >> 24) as f32 * (1.0 - weight), 255) << 24);
                        }
                    }
                    if glosses {
                        if has_finish {
                            if weight > 0.001953125 { fin = Self::blend_finish(fin, flags >> 16, weight); }
                        } else if (fin >> 24) != 0 {
                            fin = (fin & 65535) | (rnd((fin >> 24) as f32 * (1.0 - weight), 255) << 24);
                        }
                    }
                }
                out_q = quant(next, h);
            }
        }
        [out_q, col, fin]
    }
    /// `ClayCommitBricks`, mode 0: a dab's scratch into the state; a brick whose field changed
    /// is data, and dirty for its gesture.
    fn commit(&mut self, list: &[u32], scratch: &[[u32; 3]], stroke: u32) {
        for (slot, &bi) in list.iter().enumerate() {
            let at = bi as usize * BRICK_VOXELS;
            let mut changed = false;
            for i in 0..BRICK_VOXELS {
                let [q, col, fin] = scratch[slot * BRICK_VOXELS + i];
                if q != self.sdf[at + i] { changed = true; self.sdf[at + i] = q; }
                self.color[at + i] = col;
                self.finish[at + i] = fin;
            }
            if changed {
                let m = self.meta[bi as usize];
                self.meta[bi as usize] = [KIND_DATA, m[1], stroke, m[3]];
            }
        }
    }
    /// `ClayRefreshGrad`: the data bricks of `list` regraded. After a dab (`redistance` false)
    /// one whose gradient bound changed is dirty for the gesture; in a redistance, returns the
    /// active bricks still above the bound that ends it.
    fn refresh(&mut self, list: &[u32], stroke: u32, redistance: bool) -> u32 {
        let mut not_converged = 0;
        for &bi in list {
            let m = self.meta[bi as usize];
            if m[0] != KIND_DATA { continue; }
            let c = self.bcoords[bi as usize];
            let nb: [u32; 6] = [[c[0] - 1, c[1], c[2]], [c[0] + 1, c[1], c[2]], [c[0], c[1] - 1, c[2]], [c[0], c[1] + 1, c[2]], [c[0], c[1], c[2] - 1], [c[0], c[1], c[2] + 1]].map(|b| self.find(b));
            let kinds = nb.map(|n| if n == NONE { KIND_UNBORN } else { self.meta[n as usize][0] });
            let at = bi as usize * BRICK_VOXELS;
            let value = |side: usize, idx: usize, v: u32| match kinds[side] {
                KIND_SOLID => Q_DEEP,
                KIND_EMPTY => Q_FAR,
                KIND_DATA => self.sdf[nb[side] as usize * BRICK_VOXELS + idx],
                _ => v,
            };
            let mut largest = 0u64;
            for i in 0..BRICK_VOXELS {
                let v = self.sdf[at + i];
                let mut norm = 0u64;
                for axis in 0..3 {
                    let step = 1usize << (3 * axis);
                    let local = (i >> (3 * axis)) & 7;
                    let a = if local > 0 { self.sdf[at + i - step] } else { value(axis * 2, i + 7 * step, v) };
                    let z = if local < 7 { self.sdf[at + i + step] } else { value(axis * 2 + 1, i - 7 * step, v) };
                    let d = u64::from(v.abs_diff(a).max(v.abs_diff(z)));
                    norm += d * d;
                }
                largest = largest.max(norm);
            }
            let (hi, lo) = ((largest >> 32) as u32, largest as u32);
            let mut dirty = m[2];
            if !redistance {
                if grad_key(hi, lo) != grad_key(self.grad_hi[bi as usize], m[3]) { dirty = stroke; }
            } else if self.active[bi as usize] == stroke && largest > GRAD_CONVERGED {
                not_converged += 1;
            }
            self.meta[bi as usize] = [m[0], m[1], dirty, lo];
            self.grad_hi[bi as usize] = hi;
        }
        not_converged
    }
    /// The face neighbours of voxel `i` of brick `bi` on `axis`, in cells.
    fn axis_pair(&self, bi: u32, i: u32, g: [u32; 3], axis: u32) -> [f32; 2] {
        let step = 1u32 << (3 * axis);
        let local = (i >> (3 * axis)) & 7;
        let d: [u32; 3] = std::array::from_fn(|k| (k as u32 == axis) as u32);
        let at = bi as usize * BRICK_VOXELS;
        [
            if local > 0 { fq(self.sdf[at + (i - step) as usize]) / 8000.0 } else { self.lattice_g_q([g[0] - d[0], g[1] - d[1], g[2] - d[2]], bi) / 8000.0 },
            if local < 7 { fq(self.sdf[at + (i + step) as usize]) / 8000.0 } else { self.lattice_g_q([g[0] + d[0], g[1] + d[1], g[2] + d[2]], bi) / 8000.0 },
        ]
    }
    /// `ClayRedistanceInit`: the data bricks of `list` beside a brick the gesture dirtied are
    /// active, their field frozen with each voxel's interface target beside it.
    fn redistance_init(&mut self, list: &[u32], stroke: u32) {
        for &bi in list {
            let c = self.bcoords[bi as usize];
            let mut on = 0;
            if self.meta[bi as usize][0] == KIND_DATA {
                for i in 0..27u32 {
                    let nb = self.find([c[0] + i % 3 - 1, c[1] + (i / 3) % 3 - 1, c[2] + i / 9 - 1]);
                    if nb != NONE && self.meta[nb as usize][2] == stroke { on = stroke; }
                }
            }
            self.active[bi as usize] = on;
            if on != stroke { continue; }
            for i in 0..BRICK_VOXELS as u32 {
                let k = bi as usize * BRICK_VOXELS + i as usize;
                let q = self.sdf[k];
                let d0 = fq(q) / 8000.0;
                let mut t16 = 0;
                if d0 != 0.0 {
                    let (g, _) = self.voxel(bi, i);
                    let mut inv = 0.0;
                    for axis in 0..3 {
                        let az = self.axis_pair(bi, i, g, axis);
                        let mut s = 0.0;
                        let mut has = false;
                        if d0 * az[0] <= 0.0 { s = d0.abs() / (d0.abs() + az[0].abs()); has = true; }
                        if d0 * az[1] <= 0.0 {
                            let s2 = d0.abs() / (d0.abs() + az[1].abs());
                            if !has || s2 < s { s = s2; }
                            has = true;
                        }
                        if has { s = s.max(EPS_FOLLOW); inv += 1.0 / (s * s); }
                    }
                    if inv > 0.0 {
                        let mut dist = (1.0 / inv.sqrt()).max(1.0 / 8000.0).min(1.0);
                        if d0 < 0.0 { dist = 0.0 - dist; }
                        t16 = quant(dist, 1.0);
                    }
                }
                self.targets[k] = q | (t16 << 16);
            }
        }
    }
    /// `ClayRedistanceStep`: one Godunov pass of the active bricks of `list` into the scratch.
    fn redistance_step(&self, list: &[u32], stroke: u32) -> Vec<u32> {
        let mut scratch = Vec::with_capacity(list.len() * BRICK_VOXELS);
        for &bi in list {
            for li in 0..BRICK_VOXELS as u32 {
                let k = bi as usize * BRICK_VOXELS + li as usize;
                let mut out = self.sdf[k];
                if self.active[bi as usize] == stroke {
                    let tw = self.targets[k];
                    let d0 = fq(tw & 65535) / 8000.0;
                    if d0 != 0.0 {
                        if (tw >> 16) != 0 { out = tw >> 16; }
                        else {
                            let d = fq(out) / 8000.0;
                            let sign = d0 / (d0 * d0 + 1.0).sqrt();
                            let mut sg = 1.0;
                            if d0 < 0.0 { sg = 0.0 - 1.0; }
                            let (g, _) = self.voxel(bi, li);
                            let mut norm = 0.0;
                            for axis in 0..3 {
                                let az = self.axis_pair(bi, li, g, axis);
                                let up = ((d - az[0]) * sg).max((d - az[1]) * sg).max(0.0);
                                norm += up * up;
                            }
                            out = quant(d - (0.35 * sign) * (norm.sqrt() - 1.0), 1.0);
                        }
                    }
                }
                scratch.push(out);
            }
        }
        scratch
    }
    /// `ClayCommitBricks`, mode 2.
    fn commit_redistance(&mut self, list: &[u32], scratch: &[u32]) {
        for (slot, &bi) in list.iter().enumerate() {
            self.sdf[bi as usize * BRICK_VOXELS..][..BRICK_VOXELS].copy_from_slice(&scratch[slot * BRICK_VOXELS..][..BRICK_VOXELS]);
        }
    }
    /// The whole plan, in the order the steps run it; the redistance passes each gesture took.
    fn run(&mut self, plan: &ClayReplayPlan) -> Vec<u32> {
        let mut passes = Vec::new();
        self.clear();
        for (k, batch) in plan.batches.iter().enumerate() {
            if batch.needs_surface_follow_snapshot { self.snapshot(); }
            self.birth(&batch.born_bricks, k as u32, batch.stroke_id);
            for r in &batch.dabs {
                if r.flags() & (255 | FLAG_PLANE) == 6 { self.flatten_plane(r); }
                let scratch = self.dab(r, &batch.active_bricks);
                self.commit(&batch.active_bricks, &scratch, batch.stroke_id);
            }
            self.refresh(&batch.refresh_bricks, batch.stroke_id, false);
            if batch.is_stroke_end && !batch.redistance_bricks.is_empty() {
                self.redistance_init(&batch.redistance_bricks, batch.stroke_id);
                let mut taken = 0;
                for pass in 1..=MAX_REDISTANCE_PASSES {
                    let scratch = self.redistance_step(&batch.redistance_bricks, batch.stroke_id);
                    self.commit_redistance(&batch.redistance_bricks, &scratch);
                    taken = pass as u32;
                    if self.refresh(&batch.redistance_bricks, batch.stroke_id, true) == 0 && pass >= 3 { break; }
                }
                passes.push(taken);
            }
        }
        passes
    }
    /// `ClayPackReplay`, after the base's `ClayPack`: the readback's words.
    fn pack(&self, styled: bool) -> Vec<u32> {
        let (h, band) = (self.h, self.band());
        let mut words = Vec::with_capacity(replay_words(self.n, styled));
        let mut raw = [0f32; BRICK_VOXELS];
        for bi in 0..self.n {
            raw.copy_from_slice(&self.base[bi * BRICK_VOXELS..][..BRICK_VOXELS]);
            pack_brick(&raw, h, band, &mut words);
        }
        for bi in 0..self.n {
            let kind = self.meta[bi][0];
            words.push(match kind { KIND_SOLID => SUMMARY_SOLID, KIND_EMPTY => SUMMARY_EMPTY, KIND_DATA => SUMMARY_DATA, _ => SUMMARY_UNBORN });
            let word = |w: u32| if kind == KIND_UNBORN { 0 } else { (w ^ 32768) & 65535 };
            words.extend(self.sdf[bi * BRICK_VOXELS..][..BRICK_VOXELS].chunks_exact(2).map(|w| word(w[0]) | (word(w[1]) << 16)));
        }
        if styled {
            words.extend_from_slice(&self.color);
            words.extend_from_slice(&self.finish);
        }
        words
    }
}

/// Words of a replay's readback: per brick the base and the field (each a summary and 256
/// words of two i16), then with `styled` the colour and the finish (512 words each).
fn replay_words(bricks: usize, styled: bool) -> usize {
    bricks * (2 * PACKED_BRICK_WORDS + if styled { 2 * BRICK_VOXELS } else { 0 })
}

/// Decoded result of a GPU or CPU-twin bulk replay.
#[derive(Clone, Debug)]
pub struct ClayGpuReplayResult {
    pub coords: Vec<[i32; 3]>,
    /// Each brick's pristine base.
    pub base_entries: Vec<ClayBrickEntry>,
    /// Each brick's field after the replay (`None`: no dab made the brick).
    pub sdf_entries: Vec<Option<ClayBrickEntry>>,
    /// Each brick's colour and finish texels (`None`: none).
    pub color_entries: Vec<Option<Texels>>,
    pub finish_entries: Vec<Option<Texels>>,
    pub stats: ItemStats,
}

impl ClayGpuReplayResult {
    /// What `ClayIsland::install_replay_bricks` and `install_replay_colors` take: the bricks
    /// the replay made, and the texels of those its sprays painted without making them.
    #[allow(clippy::type_complexity)]
    pub fn into_install(self) -> (Vec<ClayReplayBrick>, Vec<([i32; 3], Option<Texels>, Option<Texels>)>) {
        let (mut made, mut sprayed) = (Vec::new(), Vec::new());
        for ((((coord, base), sdf), color), finish) in self.coords.into_iter().zip(self.base_entries).zip(self.sdf_entries).zip(self.color_entries).zip(self.finish_entries) {
            match sdf {
                Some(sdf) => made.push(ClayReplayBrick { coord, base, sdf, color, finish }),
                None if color.is_some() || finish.is_some() => sprayed.push((coord, color, finish)),
                None => {}
            }
        }
        (made, sprayed)
    }

    /// The island of a replay planned by [`ClayReplayPlan::from_anchored`] at `pitch` for
    /// `anchor`: what `clay_regen::bake_island` bakes of the log, within the GPU's f32 unit.
    /// Cost: [`ClayIsland::install_replay_bricks`]'s, a map write a brick and one gradient pass.
    pub fn into_island(self, pitch: f32, anchor: ClayAnchor, status: AnchorStatus) -> ClayIsland {
        let mut island = ClayIsland::new(pitch);
        island.set_anchor(anchor, status);
        let (bricks, sprayed) = self.into_install();
        island.install_replay_bricks(bricks);
        island.install_replay_colors(sprayed);
        island
    }
}

/// Decode a replay's readback ([`replay_words`] words as bytes).
pub fn decode_replay(coords: &[[i32; 3]], styled: bool, bytes: &[u8]) -> Result<ClayGpuReplayResult, String> {
    let n = coords.len();
    if bytes.len() != replay_words(n, styled) * 4 {
        return Err(format!("clay replay readback of {} bytes for {n} bricks, expected {}", bytes.len(), replay_words(n, styled) * 4));
    }
    let packed = n * PACKED_BRICK_WORDS * 4;
    let base_entries = decode_materialized(coords, &bytes[..packed])?;
    let word = |b: &[u8]| u32::from_le_bytes([b[0], b[1], b[2], b[3]]);
    // the field's region decodes as the base's, but for its unborn bricks
    let mut field = bytes[packed..2 * packed].to_vec();
    let unborn: Vec<bool> = field.chunks_exact_mut(PACKED_BRICK_WORDS * 4).map(|brick| {
        let unborn = word(brick) == SUMMARY_UNBORN;
        if unborn { brick[..4].copy_from_slice(&SUMMARY_EMPTY.to_le_bytes()); }
        unborn
    }).collect();
    let sdf_entries = decode_materialized(coords, &field)?.into_iter().zip(unborn).map(|(e, unborn)| (!unborn).then_some(e)).collect();
    let texels = |region: usize| -> Vec<Option<Texels>> {
        if !styled { return vec![None; n]; }
        bytes[2 * packed + region * n * BRICK_VOXELS * 4..][..n * BRICK_VOXELS * 4].chunks_exact(BRICK_VOXELS * 4).map(|brick| {
            // a brick whose every texel is clear (alpha 0) holds nothing a reader takes
            brick.chunks_exact(4).any(|c| c[3] != 0).then(|| {
                let mut t = Box::new([[0u8; 4]; 512]);
                for (texel, b) in t.iter_mut().zip(brick.chunks_exact(4)) { *texel = [b[0], b[1], b[2], b[3]]; }
                t
            })
        }).collect()
    };
    Ok(ClayGpuReplayResult { coords: coords.to_vec(), base_entries, sdf_entries, color_entries: texels(0), finish_entries: texels(1), stats: ItemStats::default() })
}

/// The base's raw f32 distances over `coords` (512 a brick), as `ClayMaterialize` samples them.
pub fn materialize_raw_twin(program: &Program, kernels: &[KernelSlot], coords: &[[i32; 3]], pitch: f32, from_canonical: [[f32; 4]; 3]) -> Vec<f32> {
    let mut raw = Vec::with_capacity(coords.len() * BRICK_VOXELS);
    let mut points = Vec::with_capacity(BRICK_VOXELS);
    for b in coords {
        let orig = b.map(|c| (c * 8) as f32);
        points.clear();
        points.extend((0..BRICK_VOXELS as u32).map(|li| {
            let gx = (orig[0] + (li & 7) as f32) * pitch;
            let gy = (orig[1] + ((li >> 3) & 7) as f32) * pitch;
            let gz = (orig[2] + (li >> 6) as f32) * pitch;
            from_canonical.map(|r| ((r[0] * gx + r[1] * gy) + r[2] * gz) + r[3])
        }));
        raw.extend(crate::twin::eval_many(&program.texels, &points, kernels).into_iter().map(|v| v.0));
    }
    raw
}

/// The seven replay kernels, the same for every base.
#[derive(Clone)]
pub struct ClayReplayKernels {
    pub dab: ComputeKernel,
    pub flatten_plane: ComputeKernel,
    pub commit: ComputeKernel,
    pub refresh: ComputeKernel,
    pub redistance_init: ComputeKernel,
    pub redistance_step: ComputeKernel,
    pub pack: ComputeKernel,
}

impl ClayReplayKernels {
    pub fn new(cx: &mut Cx) -> Result<Self, String> {
        cx.with_vm(|vm| {
            let module = vm.heap().module(id!(sdf));
            let mut lower = |name: LiveId, label: &str| {
                let object = vm.value(module, name).as_object().ok_or_else(|| format!("{label} kernel missing"))?;
                ComputeKernel::new(vm, object, label)
            };
            Ok(Self {
                dab: lower(id!(ClayDab), "clay dab")?,
                flatten_plane: lower(id!(ClayFlattenPlane), "clay flatten plane")?,
                commit: lower(id!(ClayCommitBricks), "clay commit bricks")?,
                refresh: lower(id!(ClayRefreshGrad), "clay refresh gradients")?,
                redistance_init: lower(id!(ClayRedistanceInit), "clay redistance init")?,
                redistance_step: lower(id!(ClayRedistanceStep), "clay redistance step")?,
                pack: lower(id!(ClayPackReplay), "clay pack replay")?,
            })
        })
    }
}

/// What [`replay_steps`] leaves: the readback (`Output::fixed(out.packed, out.readback_bytes)`,
/// decoded by [`decode_replay`]) and, once the item is done, the redistance passes each
/// gesture took.
#[derive(Clone, Debug)]
pub struct ClayReplayOut {
    pub raw_sdf: BufRef,
    pub packed: BufRef,
    pub brick_count: u32,
    pub readback_bytes: u64,
    pub passes: Rc<RefCell<Vec<u32>>>,
}

/// A replay pass's calibration label, work units an element, most elements a job (each far
/// inside [`DISPATCH_LIMIT_MS`](crate::gpu_jobs::DISPATCH_LIMIT_MS)), whether an element is a
/// workgroup, and whether its kernel takes `params_f`.
#[derive(Clone, Copy)]
struct Shape { name: &'static str, cost: u32, ceiling: u32, lanes: bool, f: bool }
const VOXEL_JOB: u32 = 1 << 18;
const BRICK_JOB: u32 = 1 << 12;
const SHAPE_CLEAR: Shape = Shape { name: "clay replay clear", cost: 256, ceiling: BRICK_JOB, lanes: true, f: true };
const SHAPE_SNAPSHOT: Shape = Shape { name: "clay replay snapshot", cost: 256, ceiling: BRICK_JOB, lanes: true, f: true };
const SHAPE_BIRTH: Shape = Shape { name: "clay replay birth", cost: 512, ceiling: BRICK_JOB, lanes: true, f: true };
const SHAPE_PLANE: Shape = Shape { name: "clay replay flatten plane", cost: 512, ceiling: 64, lanes: false, f: true };
const SHAPE_DAB: Shape = Shape { name: "clay replay dab", cost: 64, ceiling: VOXEL_JOB, lanes: false, f: true };
const SHAPE_COMMIT: Shape = Shape { name: "clay replay commit", cost: 512, ceiling: BRICK_JOB, lanes: true, f: true };
const SHAPE_REFRESH: Shape = Shape { name: "clay replay refresh", cost: 2048, ceiling: BRICK_JOB, lanes: true, f: false };
const SHAPE_INIT: Shape = Shape { name: "clay replay redistance init", cost: 4096, ceiling: BRICK_JOB, lanes: true, f: true };
const SHAPE_STEP: Shape = Shape { name: "clay replay redistance step", cost: 32, ceiling: VOXEL_JOB, lanes: false, f: true };
const SHAPE_PACK: Shape = Shape { name: "clay replay pack", cost: 512, ceiling: BRICK_JOB, lanes: true, f: false };
const REDISTANCE_PASSES: u32 = MAX_REDISTANCE_PASSES as u32;

/// A replay's kernels and buffers: what a pass binds, also from a host step.
struct ReplayCtx {
    k: ClayReplayKernels,
    h: f32,
    mask: u32,
    n: u32,
    list: BufRef,
    brick_coords: BufRef,
    brick_lut: BufRef,
    brick_meta: BufRef,
    brick_grad_hi: BufRef,
    brick_active: BufRef,
    base_raw_sdf: BufRef,
    state: [BufRef; 3],
    scratch: [BufRef; 3],
    start_sdf: BufRef,
    start_meta: BufRef,
    targets: BufRef,
    dabs: BufRef,
    dab_bits: BufRef,
    srgb_tables: BufRef,
    derived_plane: BufRef,
    packed: BufRef,
    /// The counts word passes 3..12 of a redistance add their unconverged bricks to, and the
    /// word the others add to (unread).
    live: CountWord,
    spare: CountWord,
    /// `live` as the last host step read it: a pass that leaves it there converged.
    seen: Cell<u32>,
    passes: Rc<RefCell<Vec<u32>>>,
}

impl ReplayCtx {
    /// One kernel over `elements`, on the list `list` = (offset, length). `snapshot` binds
    /// the commit kernel's field and brick words from the state into the start buffers.
    fn pass(&self, kernel: &ComputeKernel, shape: Shape, elements: u32, params_u: [u32; 4], list: (u32, u32), snapshot: bool) -> Result<Step, JobError> {
        let bind = |name: LiveId| {
            if name == id!(list) { self.list }
            else if name == id!(brick_coords) { self.brick_coords }
            else if name == id!(brick_lut) { self.brick_lut }
            else if name == id!(brick_meta) { if snapshot { self.start_meta } else { self.brick_meta } }
            else if name == id!(meta_src) { if snapshot { self.brick_meta } else { self.start_meta } }
            else if name == id!(brick_grad_hi) { self.brick_grad_hi }
            else if name == id!(brick_active) { self.brick_active }
            else if name == id!(base_raw_sdf) { self.base_raw_sdf }
            else if name == id!(sdf_state) { if snapshot { self.start_sdf } else { self.state[0] } }
            else if name == id!(color_state) { self.state[1] }
            else if name == id!(finish_state) { self.state[2] }
            else if name == id!(sdf_scratch) { if snapshot { self.state[0] } else { self.scratch[0] } }
            else if name == id!(color_scratch) { self.scratch[1] }
            else if name == id!(finish_scratch) { self.scratch[2] }
            else if name == id!(start_sdf) { self.start_sdf }
            else if name == id!(start_meta) { self.start_meta }
            else if name == id!(targets) { self.targets }
            else if name == id!(dabs) { self.dabs }
            else if name == id!(dab_bits) { self.dab_bits }
            else if name == id!(srgb_tables) { self.srgb_tables }
            else if name == id!(derived_plane) { self.derived_plane }
            else if name == id!(packed) { self.packed }
            else { BufRef::RUNTIME }
        };
        let fail = |e: String| JobError::Failed(format!("{}: {e}", shape.name));
        let mut p = Pass::new(kernel, label(shape.name), Elements::Fixed(elements), shape.cost, shape.ceiling, bind);
        if shape.lanes { p = p.lanes(); }
        p = p.param_u32x4(id!(params_u), params_u).map_err(fail)?.param_u32x4(id!(lists), [list.0, list.1, self.mask, self.n]).map_err(fail)?;
        if shape.f { p = p.param(id!(params_f), &words_bytes([self.h, EPS_SEGMENT, EPS_FOLLOW, 0.0].map(f32::to_bits))).map_err(fail)?; }
        Ok(Step::Pass(p))
    }

    /// Redistance pass `pass` (from 1) of a gesture over its bricks: the Godunov step, its
    /// commit, and the gradients that tell whether another is needed.
    fn redistance_pass(&self, list: (u32, u32), stroke: u32, pass: u32) -> Result<Vec<Step>, JobError> {
        let word = if (3..REDISTANCE_PASSES).contains(&pass) { self.live } else { self.spare };
        Ok(vec![
            self.pass(&self.k.redistance_step, SHAPE_STEP, list.1 * BRICK_VOXELS as u32, [0, stroke, 0, 0], list, false)?,
            self.pass(&self.k.commit, SHAPE_COMMIT, list.1, [0, stroke, 2, 0], list, false)?,
            self.pass(&self.k.refresh, SHAPE_REFRESH, list.1, [0, stroke, 1, word.0], list, false)?,
        ])
    }

    /// After pass `pass` (3 or later): the next one, unless no brick was left unconverged.
    fn converge(self: &Rc<Self>, list: (u32, u32), stroke: u32, pass: u32, gesture: usize) -> Step {
        let ctx = self.clone();
        Step::Host(Box::new(move |counts, _| {
            let now = counts.word(ctx.live);
            ctx.passes.borrow_mut()[gesture] = pass;
            if ctx.seen.replace(now) == now { return Ok(Vec::new()); }
            let mut steps = ctx.redistance_pass(list, stroke, pass + 1)?;
            if pass + 1 < REDISTANCE_PASSES { steps.push(ctx.converge(list, stroke, pass + 1, gesture)); } else { ctx.passes.borrow_mut()[gesture] = pass + 1; }
            Ok(steps)
        }))
    }
}

/// Build the `gpu_jobs` steps of a bulk replay, without its `Step::Output`: the base of every
/// brick of `plan` ([`materialize_steps`]), then each dab in order (its bricks born from the
/// base, one snapshot dispatch a record and its commit, the gradients), each gesture's
/// redistance (three passes, then one a host step for as long as a brick stays unconverged,
/// twelve at most), and the pack. Bit for bit [`replay_twin_words`].
///
/// Cost: per dab four dispatches over the bricks it writes (512 threads a brick), per
/// redistance pass three over the gesture's bricks; nothing runs on the host but the
/// convergence reads, one a pass after the third.
#[allow(clippy::too_many_arguments)]
pub fn replay_steps(
    kernels: &ClayGpuKernels,
    replay: &ClayReplayKernels,
    pool: &mut Pool,
    program_buf: BufRef,
    slot_costs: &[u32],
    meshes: &[(LiveId, BufRef)],
    plan: &ClayReplayPlan,
    from_canonical: [[f32; 4]; 3],
) -> Result<(Vec<Step>, ClayReplayOut), JobError> {
    let fail = |e: String| JobError::Failed(e);
    let bricks = plan.coords.len();
    let records = plan.dabs();
    if bricks == 0 || bricks > 1 << 20 || records == 0 { return Err(fail(format!("clay replay of {records} dabs over {bricks} bricks"))); }
    let n = bricks as u32;
    let voxel_bytes = bricks as u64 * BRICK_VOXELS as u64 * 4;
    let readback_bytes = replay_words(bricks, plan.styled) as u64 * 4;
    let packed = pool.readback("clay replay packed", readback_bytes);
    let (mut steps, base) = materialize_into(kernels, pool, program_buf, slot_costs, meshes, &plan.coords, plan.pitch, from_canonical, Some(packed))?;

    // every list a pass runs over, one after the other
    let mut lists: Vec<u32> = Vec::new();
    let mut spans = Vec::with_capacity(plan.batches.len());
    let mut widest = 1;
    for b in &plan.batches {
        let mut span = |l: &[u32]| {
            let at = lists.len() as u32;
            lists.extend_from_slice(l);
            (at, l.len() as u32)
        };
        spans.push([span(&b.born_bricks), span(&b.active_bricks), span(&b.refresh_bricks), span(&b.redistance_bricks)]);
        widest = widest.max(b.active_bricks.len()).max(b.redistance_bricks.len());
    }
    if lists.is_empty() { lists.push(0); }
    let follows = plan.batches.iter().any(|b| b.needs_surface_follow_snapshot);
    let lut = brick_lut(&plan.coords);
    let tables = srgb_tables();
    let mut buffer = |name: &'static str, bytes: u64| pool.buffer(name, bytes.max(16));
    let list = buffer("clay replay lists", lists.len() as u64 * 4);
    let brick_coords = buffer("clay replay brick coords", bricks as u64 * 16);
    let brick_lut_buf = buffer("clay replay brick table", lut.len() as u64 * 16);
    let dabs = buffer("clay replay dabs", records as u64 * 64);
    let dab_bits = buffer("clay replay dab bits", records as u64 * 16);
    let srgb = buffer("clay replay srgb tables", tables.len() as u64 * 4);
    let scratch_bytes = widest as u64 * BRICK_VOXELS as u64 * 4;
    let ctx = ReplayCtx {
        k: replay.clone(), h: plan.pitch, mask: lut.len() as u32 - 1, n,
        list, brick_coords, brick_lut: brick_lut_buf,
        brick_meta: buffer("clay replay brick meta", bricks as u64 * 16),
        brick_grad_hi: buffer("clay replay brick gradient", bricks as u64 * 4),
        brick_active: buffer("clay replay brick active", bricks as u64 * 4),
        base_raw_sdf: base.raw_sdf,
        state: [buffer("clay replay field", voxel_bytes), buffer("clay replay colour", voxel_bytes), buffer("clay replay finish", voxel_bytes)],
        scratch: [buffer("clay replay field scratch", scratch_bytes), buffer("clay replay colour scratch", scratch_bytes), buffer("clay replay finish scratch", scratch_bytes)],
        // only a surface follow reads where its gesture started
        start_sdf: buffer("clay replay start field", if follows { voxel_bytes } else { 16 }),
        start_meta: buffer("clay replay start meta", bricks as u64 * 16),
        targets: buffer("clay replay targets", voxel_bytes),
        dabs, dab_bits, srgb_tables: srgb,
        derived_plane: buffer("clay replay plane", 32),
        packed,
        live: CountWord(0), spare: CountWord(0), seen: Cell::new(0), passes: Rc::new(RefCell::new(Vec::new())),
    };
    let ctx = Rc::new(ReplayCtx { live: pool.claim("clay unconverged", 1)?, spare: pool.claim("clay unread", 1)?, ..ctx });
    pool.upload(ctx.list, 0, words_bytes(lists));
    pool.upload(ctx.brick_coords, 0, words_bytes(plan.coords.iter().flat_map(|b| { let b = biased(*b); [b[0], b[1], b[2], 0] })));
    pool.upload(ctx.brick_lut, 0, words_bytes(lut.into_iter().flatten()));
    let all = || plan.batches.iter().flat_map(|b| &b.dabs);
    pool.upload(ctx.dabs, 0, words_bytes(all().flat_map(|r| [r.a_rad, r.b_str, [r.aux0[0], r.aux0[1], r.aux0[2], 0.0], [r.aux1[0], r.aux1[1], r.aux1[2], 0.0]]).flatten().map(f32::to_bits)));
    pool.upload(ctx.dab_bits, 0, words_bytes(all().flat_map(|r| [r.flags(), r.rgba(), 0, 0])));
    pool.upload(ctx.srgb_tables, 0, words_bytes(tables));

    let voxels = |list: (u32, u32)| list.1 * BRICK_VOXELS as u32;
    steps.push(ctx.pass(&ctx.k.commit, SHAPE_CLEAR, n, [0, 0, 4, 0], (0, n), false)?);
    let mut record = 0u32;
    for (k, (batch, [born, active, refresh, redistance])) in plan.batches.iter().zip(spans).enumerate() {
        let stroke = batch.stroke_id;
        if batch.needs_surface_follow_snapshot { steps.push(ctx.pass(&ctx.k.commit, SHAPE_SNAPSHOT, n, [0, 0, 3, 0], (0, n), true)?); }
        if born.1 > 0 { steps.push(ctx.pass(&ctx.k.commit, SHAPE_BIRTH, born.1, [k as u32, stroke, 1, 0], born, false)?); }
        for r in &batch.dabs {
            if r.flags() & (255 | FLAG_PLANE) == 6 { steps.push(ctx.pass(&ctx.k.flatten_plane, SHAPE_PLANE, 1, [record, stroke, 0, 0], (0, 0), false)?); }
            if active.1 > 0 {
                steps.push(ctx.pass(&ctx.k.dab, SHAPE_DAB, voxels(active), [record, stroke, 0, 0], active, false)?);
                steps.push(ctx.pass(&ctx.k.commit, SHAPE_COMMIT, active.1, [0, stroke, 0, 0], active, false)?);
            }
            record += 1;
        }
        if refresh.1 > 0 { steps.push(ctx.pass(&ctx.k.refresh, SHAPE_REFRESH, refresh.1, [0, stroke, 0, 0], refresh, false)?); }
        if batch.is_stroke_end && redistance.1 > 0 {
            let gesture = ctx.passes.borrow().len();
            ctx.passes.borrow_mut().push(3);
            steps.push(ctx.pass(&ctx.k.redistance_init, SHAPE_INIT, redistance.1, [0, stroke, 0, 0], redistance, false)?);
            for pass in 1..=3 { steps.extend(ctx.redistance_pass(redistance, stroke, pass)?); }
            steps.push(ctx.converge(redistance, stroke, 3, gesture));
        }
    }
    steps.push(ctx.pass(&ctx.k.pack, SHAPE_PACK, n, [0, 0, plan.styled as u32, 0], (0, n), false)?);
    Ok((steps, ClayReplayOut { raw_sdf: base.raw_sdf, packed, brick_count: n, readback_bytes, passes: ctx.passes.clone() }))
}

/// The readback words of [`replay_twin`] (what the GPU's output holds, bit for bit), and the
/// redistance passes each gesture took.
pub fn replay_twin_words(plan: &ClayReplayPlan, base_raw: &[f32]) -> (Vec<u32>, Vec<u32>) {
    let mut sim = Sim::new(plan, base_raw);
    let passes = sim.run(plan);
    (sim.pack(plan.styled), passes)
}

/// Bit-exact f32 CPU twin of [`replay_steps`] over `base_raw` (the base's raw distances on
/// `plan.coords`: [`materialize_raw_twin`]): **0 LSB** vs the GPU, and what a device without
/// compute runs.
pub fn replay_twin(plan: &ClayReplayPlan, base_raw: &[f32]) -> ClayGpuReplayResult {
    decode_replay(&plan.coords, plan.styled, &words_bytes(replay_twin_words(plan, base_raw).0)).expect("the twin packs what it decodes")
}

#[cfg(test)]
mod tests {
    use super::*;
    use makepad_csg_sdf::clay::{region_brick_coords, ClayIsland, DEFAULT_PITCH_MM};
    use makepad_csg_sdf::mesh_field::{MeshData, MeshField};
    use makepad_csg_sdf::{distance, SdfOp};

    fn i16_of(d: f32, h: f32) -> i16 {
        quantize_u16(d, h, BAND_HALF_CELLS * h) as u16 as i16
    }

    #[test]
    fn clay_gpu_quantize_edges_and_half_ties() {
        // A distance of exactly `units` units at some pitch h: (d / h) * 8000 == units in f32.
        let exact = |units: f32| -> (f32, f32) {
            for h in [1.0f32, 0.1, 0.2, 0.3, 0.7, 1.3, 2.9] {
                let mut d = (units / 8000.0) * h;
                for _ in 0..16 { d = f32::from_bits(d.to_bits() - 1); }
                for _ in 0..32 {
                    if (d / h) * 8000.0 == units { return (d, h); }
                    d = f32::from_bits(d.to_bits() + 1);
                }
            }
            panic!("no f32 distance is exactly {units} units");
        };
        let (h, band) = (1.0f32, 4.0f32);
        for (d, expected, what) in [
            (-band, -32000, "-band"),
            (band, 32000, "+band"),
            (-(band + 1e-6), -32000, "-(band + 1e-6)"),
            (band + 1e-6, 32000, "band + 1e-6"),
            (0.0, 0, "0.0"),
            (-0.0, 0, "-0.0"),
            (f32::INFINITY, 32000, "+inf"),
            (f32::NEG_INFINITY, -32000, "-inf"),
            (f32::NAN, 0, "NaN"),
        ] {
            assert_eq!(i16_of(d, h), expected, "{what}");
        }
        for (units, expected) in [(0.5f32, 1i16), (1.5, 2), (2.5, 3), (31999.5, 32000)] {
            let (d, h) = exact(units);
            assert_eq!((i16_of(d, h), i16_of(-d, h)), (expected, -expected), "a half tie of {units} units rounds away from zero");
        }
        // Sterbenz: the f32 below a half stays below it (floor(a + 0.5) rounds it up to 1).
        let below = 0.49999997f32;
        assert_eq!((below + 0.5).floor(), 1.0, "the sum this quantization avoids");
        let (d, h) = exact(below);
        assert_eq!((i16_of(d, h), i16_of(-d, h)), (0, 0), "the f32 below a half tie rounds to zero");
        let (h, band) = (1.0f32, 4.0f32);
        // every pitch agrees with f32::round away from the band's ends
        for pitch in makepad_csg_sdf::clay::CLAY_PITCHES_MM {
            for k in -14000..=14000 {
                let d = k as f32 * 0.37e-3 * pitch;
                let expected = ((d / pitch) * 8000.0).round().clamp(-32000.0, 32000.0) as i16;
                assert_eq!(i16_of(d, pitch), expected, "pitch {pitch} distance {d}");
            }
        }
        // decode_materialized round trip: one brick of each summary, every voxel through a word
        let mut raw = [0f32; BRICK_VOXELS];
        for (i, d) in raw.iter_mut().enumerate() { *d = (i as f32 - 255.5) * (band / 128.0); }
        let mut words = Vec::new();
        pack_brick(&raw, h, band, &mut words);
        pack_brick(&[-5.0; BRICK_VOXELS], h, band, &mut words);
        pack_brick(&[f32::INFINITY; BRICK_VOXELS], h, band, &mut words);
        let mut nan = [-5.0; BRICK_VOXELS];
        nan[17] = f32::NAN;
        pack_brick(&nan, h, band, &mut words);
        assert_eq!(words.len(), 4 * PACKED_BRICK_WORDS);
        let coords = [[0, 0, 0], [1, 0, 0], [2, 0, 0], [3, 0, 0]];
        let entries = decode_materialized(&coords, &words_bytes(words.iter().copied())).unwrap();
        let ClayBrickEntry::Data(brick) = &entries[0] else { panic!("a brick across the band is data") };
        for (i, d) in raw.iter().enumerate() { assert_eq!(brick.sdf[i], i16_of(*d, h), "voxel {i} through its word"); }
        assert_eq!((brick.sdf[0], brick.sdf[511]), (-32000, 32000), "the band's ends");
        assert_eq!(entries[1], ClayBrickEntry::Absent(AbsentBrick::SolidInterior), "every voxel past -band");
        assert_eq!(entries[2], ClayBrickEntry::Absent(AbsentBrick::EmptyExterior), "every voxel past +band");
        assert_eq!((entries[3].voxel(16), entries[3].voxel(17)), (Some(-32000), Some(0)), "a NaN makes its brick data");
        assert!(decode_materialized(&coords, &[0; 8]).is_err(), "a short readback is refused");
        words[PACKED_BRICK_WORDS] = 7;
        assert!(decode_materialized(&coords, &words_bytes(words)).is_err(), "an unknown summary is refused");
    }

    fn cube() -> SdfNode {
        let positions = (0..8).map(|i| [if i & 1 == 0 { -4.0 } else { 4.0 }, if i & 2 == 0 { -4.0 } else { 4.0 }, if i & 4 == 0 { -4.0 } else { 4.0 }]).collect();
        let triangles = [[0, 2, 3, 1], [4, 5, 7, 6], [0, 1, 5, 4], [2, 6, 7, 3], [0, 4, 6, 2], [1, 3, 7, 5]].iter().flat_map(|q| [[q[0], q[1], q[2]], [q[0], q[2], q[3]]]).collect();
        SdfNode::Mesh(Arc::new(MeshField::new(MeshData { positions, triangles })))
    }

    /// The twin's bricks against `ClayIsland::materialize_region` over `distance`, voxel by
    /// voxel: (bricks, voxels a unit apart). The region holds solid, data and empty bricks.
    fn against_f64(node: &SdfNode, lo: [f64; 3], hi: [f64; 3], from: [[f64; 4]; 3]) -> (usize, usize) {
        let pitch = DEFAULT_PITCH_MM;
        let base = ClayPreparedBase::compile(node).expect("the base lowers");
        let coords = region_brick_coords(pitch, lo, hi);
        let twin = materialize_twin(&base.program, &base.slots, &coords, pitch, from.map(|r| r.map(|v| v as f32)));
        let mut island = ClayIsland::new(pitch);
        let at = |p: [f64; 3]| from.map(|r| r[0] * p[0] + r[1] * p[1] + r[2] * p[2] + r[3]);
        island.materialize_region(lo, hi, &|p| {
            let [x, y, z] = at(p);
            distance(node, makepad_csg_math::Vec3d::new(x, y, z))
        });
        let (mut kinds, mut off) = ([0usize; 3], 0);
        for (b, entry) in coords.iter().zip(&twin.sdf_entries) {
            let exact = island.base_at_bake.get(*b).expect("materialize_region sampled the brick");
            kinds[match entry { ClayBrickEntry::Data(_) => 0, ClayBrickEntry::Absent(AbsentBrick::SolidInterior) => 1, _ => 2 }] += 1;
            for i in 0..BRICK_VOXELS {
                let (q, e) = (entry.voxel(i).unwrap() as i32, exact.voxel(i).unwrap() as i32);
                assert!((q - e).abs() <= 1, "brick {b:?} voxel {i}: twin {q}, f64 {e}");
                off += (q != e) as usize;
            }
        }
        assert!(kinds.iter().all(|&n| n > 0), "the region holds data, solid and empty bricks: {kinds:?}");
        (coords.len(), off)
    }

    #[test]
    fn clay_gpu_supports_node_and_materialize_twin_matches_f64() {
        let boxed = SdfNode::Box { size: [4., 3., 2.], radius: 0.2 };
        let gyroid = SdfNode::Gyroid { period: 3.0, wall: 0.6 };
        let mesh = cube();
        let island = |bricks: bool| {
            let mut island = ClayIsland::new(DEFAULT_PITCH_MM);
            if bricks { island.materialize_region([0.; 3], [0.1; 3], &|p| p[2]); }
            Arc::new(island)
        };
        for (node, supported, what) in [
            (boxed.clone(), true, "Box"),
            (gyroid.clone(), true, "Gyroid"),
            (mesh.clone(), true, "Mesh"),
            (SdfNode::Clay { island: island(false), of: Box::new(boxed.clone()) }, true, "an empty Clay"),
            (SdfNode::Clay { island: island(true), of: Box::new(boxed.clone()) }, false, "a Clay with bricks"),
            (SdfNode::Tubes(Arc::new(makepad_csg_sdf::Tubes::new(Vec::new(), 0.0))), false, "Tubes"),
            (SdfNode::Combine { op: SdfOp::Union, blend: 0.0, of: vec![boxed.clone(), SdfNode::Tubes(Arc::new(makepad_csg_sdf::Tubes::new(Vec::new(), 0.0)))] }, false, "Tubes under a Combine"),
            (SdfNode::Combine { op: SdfOp::Union, blend: 0.0, of: Vec::new() }, false, "an empty Combine"),
        ] {
            assert_eq!(ClayGpuEngine::supports_node(&node), supported, "supports_node of {what}");
        }
        // a gyroid's distance stays csg_sdf's: no 1 / sqrt(3)
        let lowered = ClayPreparedBase::compile(&gyroid).unwrap();
        assert!(lowered.bounded && lowered.program.texels.iter().all(|t| t[0] != crate::program::op::SCALE), "a gyroid lowers unscaled and bounded");
        assert!(!ClayPreparedBase::compile(&mesh).unwrap().bounded, "a mesh resumes");

        // CSG + Gyroid under a turned and moved frame: interior, band and exterior bricks
        let body = SdfNode::Combine { op: SdfOp::Difference, blend: 0.0, of: vec![
            SdfNode::Box { size: [8., 8., 5.], radius: 0.3 },
            SdfNode::Transform { at: [4., 4., 0.], rotate: [20., 0., 35.], scale: 1.0, of: Box::new(SdfNode::Sphere { radius: 1.5 }) },
        ] };
        let lattice = SdfNode::Combine { op: SdfOp::Intersection, blend: 0.0, of: vec![
            gyroid,
            SdfNode::Transform { at: [0., 0., 3.2], rotate: [0.; 3], scale: 1.0, of: Box::new(SdfNode::Box { size: [3., 3., 1.5], radius: 0.0 }) },
        ] };
        let csg = SdfNode::Combine { op: SdfOp::Union, blend: 0.3, of: vec![body, lattice] };
        let (s, c) = 0.5f64.sin_cos();
        let from = [[c, -s, 0., 0.4], [s, c, 0., -0.3], [0., 0., 1., 0.2]];
        let (bricks, off) = against_f64(&csg, [-3.1, -3.1, -2.9], [3.1, 3.1, 4.0], from);
        println!("clay twin vs f64, CSG + gyroid: {bricks} bricks, {off} voxels one unit apart");
        let (bricks, off) = against_f64(&mesh, [-3.1, -3.1, -3.1], [3.1, 3.1, 4.4], makepad_csg_sdf::clay::IDENTITY_RIGID);
        println!("clay twin vs f64, mesh cube: {bricks} bricks, {off} voxels one unit apart");
    }

    /// The f32 the island keeps for a brick whose largest squared difference is `l`.
    fn island_gradient(l: u64) -> f32 {
        let bound = (l as f64).sqrt() / UNITS;
        let f = bound.max(1.) as f32;
        if (f as f64) < bound { f32::from_bits(f.to_bits() + 1) } else { f }
    }

    #[test]
    fn clay_replay_grad_key_lut_and_tables_match_the_island() {
        // the integer gradient key is the island's f32, bit for bit
        let mut seed = 0x9e37_79b9_7f4a_7c15u64;
        let mut ls: Vec<u64> = vec![0, 1, 63_999_999, 64_000_000, 64_000_001, 64_000_016, 255_999_999, 256_000_000, 256_000_001, 1_024_000_000, 1_024_000_001,
            4_096_000_000, 4_096_000_001, u64::from(u32::MAX), u64::from(u32::MAX) + 1, 3 * 4_096_000_000, GRAD_CONVERGED, GRAD_CONVERGED + 1];
        for _ in 0..20_000 {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            ls.push((seed >> 20) % (3 * 4_096_000_000 + 1));
            ls.push(64_000_000 + (seed >> 40) % 40_000_000);
        }
        // every perfect square of a small difference, where the bound is an exact f32 most often
        ls.extend((7990..8200u64).map(|d| d * d));
        for l in ls {
            let key = grad_key((l >> 32) as u32, l as u32);
            assert_eq!(f32::from_bits(1.0f32.to_bits() + key), island_gradient(l), "the gradient of {l}");
        }
        assert!(island_gradient(GRAD_CONVERGED) <= 1.15 && island_gradient(GRAD_CONVERGED + 1) > 1.15, "the bound a redistance ends at");
        // the table finds every brick and no other, within the kernels' probe bound
        let coords: Vec<[i32; 3]> = (0..700).map(|i| [i % 9 - 4, (i / 9) % 9 - 1_048_576, i / 81 + 1_048_567]).collect();
        let lut = brick_lut(&coords);
        assert!(lut.len().is_power_of_two() && lut.len() >= 2 * coords.len() && brick_lut(&[]).len() == 64);
        let plan = ClayReplayPlan { pitch: 0.2, coords: coords.clone(), born_dab: Vec::new(), batches: Vec::new(), styled: false };
        let raw = vec![0.0; coords.len() * BRICK_VOXELS];
        let sim = Sim::new(&plan, &raw);
        for (i, b) in coords.iter().enumerate() { assert_eq!(sim.find(biased(*b)), i as u32, "brick {b:?}"); }
        assert_eq!(sim.find(biased([5, -1_048_576, 1_048_567])), NONE, "a brick the replay does not hold");
        let (linear, srgb) = clay_color_tables();
        let tables = srgb_tables();
        assert_eq!(tables.len(), 256 + 1024);
        assert!((0..256).all(|i| sim.lin(i) == linear[i as usize]) && (0..4096).all(|i| sim.srgb(i) == u32::from(srgb[i as usize])), "the colour tables as the island blends through them");
        assert_eq!((rnd(0.5, 255), rnd(0.49999997, 255), rnd(254.5, 255), rnd(300.0, 255), rnd(-3.0, 255), rnd(f32::NAN, 255)), (1, 0, 255, 255, 0, 0));
        assert_eq!((quant(0.0, 0.2), quant(1.0, 0.2), quant(-1.0, 0.2), quant(f32::NAN, 0.2), quant(0.2 / 8000.0 * 7.0, 0.2)), (Q_BIAS, Q_FAR, Q_DEEP, Q_BIAS, Q_BIAS + 7));
    }

    /// 32 dabs of all ten brushes on the top of a rounded box, a spray on its far side.
    pub(crate) fn all_brushes() -> (SdfNode, Strokes) {
        use makepad_csg_sdf::strokes::{StrokeOp, Swatch};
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

    /// The twin's replay of `log` over `node` against `ClayIsland::from_strokes` in f64:
    /// (the plan, the twin's result, the f64 island, the passes each gesture's redistance took).
    fn replayed(node: &SdfNode, log: &Strokes, pitch: f32) -> (ClayReplayPlan, ClayGpuReplayResult, ClayIsland, Vec<u32>) {
        let base = |p: [f64; 3]| distance(node, makepad_csg_math::Vec3d::new(p[0], p[1], p[2]));
        let plan = ClayReplayPlan::from_strokes(pitch, log, &base);
        let prepared = ClayPreparedBase::compile(node).expect("the base lowers");
        let raw = materialize_raw_twin(&prepared.program, &prepared.slots, &plan.coords, pitch, makepad_csg_sdf::clay::IDENTITY_RIGID.map(|r| r.map(|v| v as f32)));
        let (words, passes) = replay_twin_words(&plan, &raw);
        let result = decode_replay(&plan.coords, plan.styled, &words_bytes(words)).unwrap();
        (plan, result, ClayIsland::from_strokes(pitch, log, &base), passes)
    }

    /// The same bricks as the f64 island, every voxel within `units`: (voxels compared, voxels
    /// apart, the furthest apart).
    fn against_island(what: &str, result: &ClayGpuReplayResult, cold: &ClayIsland, units: i32) -> (usize, usize, i32) {
        let (mut voxels, mut off, mut worst) = (0, 0, 0);
        let mut made = 0;
        for ((b, entry), base) in result.coords.iter().zip(&result.sdf_entries).zip(&result.base_entries) {
            let exact = cold.bricks.get(*b);
            assert_eq!(entry.is_some(), exact.is_some(), "{what}: brick {b:?} is made by both or by neither");
            let (Some(entry), Some(exact)) = (entry, exact) else { continue };
            made += 1;
            assert_eq!(matches!(entry, ClayBrickEntry::Data(_)), matches!(exact, ClayBrickEntry::Data(_)), "{what}: brick {b:?} holds data in both or in neither");
            let pristine = cold.base_at_bake.get(*b).expect("the island keeps its base");
            for i in 0..BRICK_VOXELS {
                let (q, e) = (entry.voxel(i).unwrap() as i32, exact.voxel(i).unwrap() as i32);
                assert!((q - e).abs() <= units, "{what}: brick {b:?} voxel {i}: twin {q}, f64 {e}");
                assert!((base.voxel(i).unwrap() as i32 - pristine.voxel(i).unwrap() as i32).abs() <= 1, "{what}: brick {b:?} voxel {i} of the base");
                voxels += 1;
                off += (q != e) as usize;
                worst = worst.max((q - e).abs());
            }
        }
        assert_eq!(made, cold.bricks.len(), "{what}: every brick of the island");
        (voxels, off, worst)
    }

    #[test]
    fn clay_replay_twin_all_ten_brushes_match_f64_within_two_units() {
        let (node, log) = all_brushes();
        let pitch = DEFAULT_PITCH_MM;
        let (plan, result, cold, passes) = replayed(&node, &log, pitch);
        // all ten brushes, 32 dabs, a grab in its steps
        let ops: std::collections::BTreeSet<u32> = plan.batches.iter().map(|b| op_code(b.op)).collect();
        assert_eq!((ops.len(), plan.batches.len()), (10, 32), "ten brushes in 32 dabs");
        assert!(plan.dabs() > 32 && plan.batches.iter().all(|b| (b.dabs.len() > 1) == (b.op == ClayBrushOp::Grab)), "a grab runs in its steps: {} records", plan.dabs());
        assert_eq!(plan.batches.iter().filter(|b| b.needs_surface_follow_snapshot).count(), 1, "one surface follow, one snapshot");
        assert_eq!(plan.batches.iter().filter(|b| b.is_stroke_end).count(), 13, "13 gestures");
        // adaptive redistance: beside the box's edges every sculpting gesture runs its twelve
        // passes; a gentle one in the middle of a wide slab is settled long before
        assert_eq!(passes, [12; 11], "the sprays redistance nothing");
        {
            use makepad_csg_sdf::strokes::StrokeOp;
            let slab = SdfNode::Box { size: [20., 20., 5.], radius: 0.2 };
            let mut gentle = Strokes::new();
            gentle.begin_styled(StrokeOp::Raise, 0.8, 0.1, None, 0, None, None);
            gentle.extend(&[[0., 0., 2.5], [0.3, 0., 2.5]]);
            let (_, result, cold, passes) = replayed(&slab, &gentle, pitch);
            assert!(passes.len() == 1 && (3..12).contains(&passes[0]), "a gentle raise converges early: {passes:?}");
            against_island("a gentle raise", &result, &cold, 2);
        }
        // lazy birth: bricks are made by the dab that first reaches them, the halo by none
        let born = |k: u32| plan.born_dab.iter().filter(|b| **b == k).count();
        let unborn = born(u32::MAX);
        assert!(born(0) > 20 && plan.born_dab.iter().any(|b| *b > 20 && *b != u32::MAX) && unborn > 20, "born by dab 0: {}, never: {unborn}", born(0));
        for (bi, entry) in result.sdf_entries.iter().enumerate() {
            assert_eq!(entry.is_some(), plan.born_dab[bi] != u32::MAX, "brick {:?} is made exactly when a dab makes it", plan.coords[bi]);
        }
        let (voxels, off, worst) = against_island("all brushes", &result, &cold, 2);
        // colour and finish: the same bricks painted, the spray-only ones without a field
        let painted = |entries: &[Option<Texels>]| entries.iter().filter(|e| e.is_some()).count();
        let spray_only = result.sdf_entries.iter().zip(&result.color_entries).filter(|(s, c)| s.is_none() && c.is_some()).count();
        assert!(spray_only > 0, "the far spray paints bricks no dab made");
        let (mut texels, mut texels_off) = (0usize, 0usize);
        for (which, entries, map) in [("colour", &result.color_entries, &cold.colors), ("finish", &result.finish_entries, &cold.finishes)] {
            for (b, entry) in result.coords.iter().zip(entries.iter()) {
                let exact = map.get(*b);
                let Some(entry) = entry else {
                    assert!(exact.is_none(), "{which}: brick {b:?} is painted in f64 only");
                    continue;
                };
                for (i, texel) in entry.iter().enumerate() {
                    let e = match exact { Some(makepad_csg_sdf::clay::ClayColorEntry::Solid(c)) => *c, Some(makepad_csg_sdf::clay::ClayColorEntry::Soft(s)) => s.rgba[i], None => [0; 4] };
                    texels += 1;
                    if *texel != e {
                        texels_off += 1;
                        assert!((0..4).all(|k| (i32::from(texel[k]) - i32::from(e[k])).abs() <= 3) || texel[3] == 0 || e[3] == 0, "{which}: brick {b:?} texel {i}: twin {texel:?}, f64 {e:?}");
                    }
                }
            }
        }
        println!("clay replay twin vs f64, all brushes: {} bricks ({unborn} unborn, {spray_only} spray-only), {voxels} voxels, {off} apart, at most {worst} units; passes {passes:?}; {} colour and {} finish bricks, {texels_off} of {texels} texels apart",
            plan.coords.len(), painted(&result.color_entries), painted(&result.finish_entries));
        // installed, it is the island
        let (made, sprayed) = result.into_install();
        let mut island = ClayIsland::new(pitch);
        let dirty = island.install_replay_bricks(made);
        island.install_replay_colors(sprayed);
        assert_eq!((dirty.sdf.len(), island.bricks.len(), island.base_at_bake.len(), island.local_bounds), (cold.bricks.len(), cold.bricks.len(), cold.base_at_bake.len(), cold.local_bounds));
        assert_eq!((island.colors.len(), island.finishes.len()), (cold.colors.len(), cold.finishes.len()), "the painted bricks");
    }
}
