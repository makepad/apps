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
use crate::gpu_jobs::{label, Allocation, BufRef, Elements, Finished, ItemId, ItemStats, JobClass, JobError, Jobs, Output, Pass, Pool, Step, WorkItem};
use crate::kernel::{self, ComputeBake, KernelSlot};
use crate::mesh::{self, MeshGpu};
use crate::plane::{bounded, program_cost, sample_ceiling, slot_costs, RESUME_SLOTS, ROUND_BUDGET};
use crate::program::{lower_unscaled, LowerError, Program};
use makepad_csg_sdf::clay::{AbsentBrick, ClayBrick, ClayBrickEntry, BAND_HALF_CELLS, QUANT_MAX, UNITS};
use makepad_csg_sdf::SdfNode;
use makepad_draw::*;
use std::{collections::HashMap, rc::Rc, sync::{atomic::{AtomicU64, Ordering}, Arc}};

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
}

impl Default for ClayGpuRunner {
    fn default() -> Self { Self::new() }
}

impl ClayGpuRunner {
    pub fn new() -> Self {
        Self { owner: CLAY_OWNER.fetch_add(1, Ordering::Relaxed), generation: 0, seq: 0, kernels: HashMap::new(), prepared: HashMap::new(), running: HashMap::new(), by_object: HashMap::new() }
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
        self.running.insert(id, InFlightMaterialize { object: req.object, base_key: req.base_key, epoch: req.epoch, pitch: req.pitch, coords: req.coords });
        Ok(())
    }

    /// Ends `object`'s materialize, unanswered.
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

    pub fn has_work(&self) -> bool { !self.running.is_empty() }

    fn answer(&mut self, id: ItemId, result: impl FnOnce(&[[i32; 3]]) -> Result<ClayGpuBatchResult, JobError>, done: &mut Vec<ClayMaterializeDone>) {
        let Some(r) = self.running.remove(&id) else { return };
        if self.by_object.get(&r.object) == Some(&id) { self.by_object.remove(&r.object); }
        let result = result(&r.coords);
        done.push(ClayMaterializeDone { object: r.object, base_key: r.base_key, epoch: r.epoch, pitch: r.pitch, result });
    }

    /// Pumps `Jobs::pump(cx)` and drains all completions for `self.owner`.
    pub fn pump(&mut self, cx: &mut Cx) -> Vec<ClayMaterializeDone> {
        Jobs::pump(cx);
        let mut done = Vec::new();
        for finished in Jobs::finished(cx, self.owner) {
            match finished {
                Finished::Done { id, output, stats, .. } => self.answer(id, |coords| {
                    let bytes = output.ok_or_else(|| JobError::Failed("clay materialize finished without its output".into()))?;
                    let sdf_entries = decode_materialized(coords, &bytes).map_err(JobError::Failed)?;
                    Ok(ClayGpuBatchResult { coords: coords.to_vec(), sdf_entries, stats })
                }, &mut done),
                Finished::Failed { id, error } => self.answer(id, |_| Err(error), &mut done),
            }
        }
        // An item the device has no memory for now is answered: its caller samples on the CPU.
        for (id, refusal) in Jobs::waiting(cx, self.owner) {
            Jobs::abort(cx, id);
            let error = JobError::Misfit { wanted_mib: refusal.wanted >> 20, available_mib: refusal.available >> 20, reason: refusal.reason };
            self.answer(id, |_| Err(error), &mut done);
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
    let packed = pool.readback("clay packed", readback_bytes);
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
    let mut points = Vec::with_capacity(BRICK_VOXELS);
    let mut raw = [0f32; BRICK_VOXELS];
    for b in coords {
        let orig = b.map(|c| (c * 8) as f32);
        points.clear();
        points.extend((0..BRICK_VOXELS as u32).map(|li| {
            let gx = (orig[0] + (li & 7) as f32) * pitch;
            let gy = (orig[1] + ((li >> 3) & 7) as f32) * pitch;
            let gz = (orig[2] + (li >> 6) as f32) * pitch;
            from_canonical.map(|r| ((r[0] * gx + r[1] * gy) + r[2] * gz) + r[3])
        }));
        for (d, v) in raw.iter_mut().zip(crate::twin::eval_many(&program.texels, &points, kernels)) { *d = v.0; }
        pack_brick(&raw, pitch, band, &mut words);
    }
    let sdf_entries = decode_materialized(coords, &words_bytes(words)).expect("the twin packs what it decodes");
    ClayGpuBatchResult { coords: coords.to_vec(), sdf_entries, stats: ItemStats::default() }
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
}
