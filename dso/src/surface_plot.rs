//! A batched panel waveform surface keeps fixed ring slots for strip vertices and face normals,
//! and a compact `slots × 1` `RGBAF32` strip-metadata texture so each channel renders in one draw.
use super::*;

#[inline]
fn ring_slot(next: usize, slots: usize, age_order: usize) -> usize {
    (next + slots - 1 - age_order) % slots
}

#[inline]
fn slot_meta_u(slot: usize, slots: usize) -> f32 {
    (slot as f32 + 0.5) / slots as f32
}

struct StripCache {
    slots: usize,
    dirty: Vec<bool>,
    max_strip_verts: usize,
    max_strip_floats: usize,
    slot_vert_counts: Vec<usize>,
    scratch: Vec<f32>,
    near: Vec<f32>,
    far: Vec<f32>,
    meta_data: Vec<f32>,
    assembled: Option<(usize, usize)>,
}

impl StripCache {
    fn new(slots: usize, bins: usize) -> Self {
        let max_strip_verts = (bins * 2).saturating_sub(1) * 6;
        let max_strip_floats = max_strip_verts * 8;
        Self {
            slots,
            dirty: vec![true; slots],
            max_strip_verts,
            max_strip_floats,
            slot_vert_counts: vec![0; slots],
            scratch: Vec::with_capacity(max_strip_floats),
            near: vec![0.0; bins * 4],
            far: vec![0.0; bins * 4],
            meta_data: vec![0.0; slots * 4],
            assembled: None,
        }
    }

    fn invalidate(&mut self, slot: usize) {
        self.dirty[slot] = true;
        let next = (slot + 1) % self.slots;
        self.dirty[next] = true;
    }

    /// Writes each changed strip to its fixed slot. Indices give the active back-to-front order.
    /// Returns `(geom_changed, meta_changed, retessellated_strips)`.
    fn sync(
        &mut self,
        rows: &[f32],
        stamps: &[f32],
        next: usize,
        len: usize,
        indices: &mut Vec<u32>,
        mut write_slot: impl FnMut(usize, &[f32]),
    ) -> (bool, bool, usize) {
        let stride = rows.len() / self.slots;
        let mut retessellated = 0usize;
        let mut meta_changed = false;

        for rank in (1..len).rev() {
            let far = ring_slot(next, self.slots, rank);
            let near = ring_slot(next, self.slots, rank - 1);
            if self.dirty[near] {
                pack_history_row(&rows[near * stride..(near + 1) * stride], &mut self.near);
                pack_history_row(&rows[far * stride..(far + 1) * stride], &mut self.far);
                self.scratch.clear();
                surface_strip_vertices(&self.near, &self.far, slot_meta_u(near, self.slots), &mut self.scratch);
                self.slot_vert_counts[near] = self.scratch.len() / 8;
                write_slot(near, &self.scratch);
                self.dirty[near] = false;
                retessellated += 1;
            }
            let base = near * 4;
            let texel = [stamps[near], stamps[far], if near % 4 == 0 { 1.0 } else { 0.0 }, 0.0];
            if self.meta_data[base..base + 4] != texel {
                self.meta_data[base..base + 4].copy_from_slice(&texel);
                meta_changed = true;
            }
        }

        let order_changed = self.assembled != Some((next, len));
        let geom_changed = retessellated > 0 || order_changed;
        if geom_changed {
            indices.clear();
            for rank in (1..len).rev() {
                let near = ring_slot(next, self.slots, rank - 1);
                let base = (near * self.max_strip_verts) as u32;
                indices.extend(base..base + self.slot_vert_counts[near] as u32);
            }
            self.assembled = Some((next, len));
        }

        (geom_changed, meta_changed, retessellated)
    }
}

pub(super) struct PanelSurface {
    geometry: Geometry,
    meta: Texture,
    cache: StripCache,
    indices: Vec<u32>,
}

impl PanelSurface {
    pub(super) fn new(cx: &mut Cx, slots: usize, bins: usize) -> Self {
        let cache = StripCache::new(slots, bins);
        let max_verts = slots.saturating_sub(1) * cache.max_strip_verts;
        let geometry = Geometry::new(cx);
        geometry.resize_vertices_f32(cx, slots * cache.max_strip_floats);
        let meta = Texture::new_with_format(cx, TextureFormat::VecRGBAf32 {
            width: slots,
            height: 1,
            data: Some(vec![0.0; slots * 4]),
            updated: TextureUpdated::Full,
        });
        Self {
            geometry,
            meta,
            cache,
            indices: Vec::with_capacity(max_verts),
        }
    }

    pub(super) fn invalidate(&mut self, slot: usize) {
        self.cache.invalidate(slot);
    }

    pub(super) fn batch(
        &mut self,
        cx: &mut Cx,
        rows: &[f32],
        stamps: &[f32],
        next: usize,
        len: usize,
    ) -> (GeometryId, &Texture) {
        let slot_floats = self.cache.max_strip_floats;
        let (geom_changed, meta_changed, _) = self.cache.sync(rows, stamps, next, len, &mut self.indices, |slot, data| {
            self.geometry.update_vertex_slice_f32(cx, slot * slot_floats, data);
        });
        if geom_changed {
            self.geometry.update_indices_with_recycled_buffer(cx, &mut self.indices);
        }
        if meta_changed {
            let mut data = self.meta.take_vec_f32(cx);
            data.copy_from_slice(&self.cache.meta_data);
            self.meta.put_back_vec_f32(cx, data, None);
        }
        (self.geometry.geometry_id(), &self.meta)
    }
}

fn surface_strip_vertices(near: &[f32], far: &[f32], meta_u: f32, vertices: &mut Vec<f32>) {
    let knot = |row: &[f32], index: usize, edge: f32| {
        let x = row[2 * index];
        [x.clamp(0.0, 1.0), row[2 * index + 1].clamp(0.0, 1.0), edge, (x >= 0.0) as u8 as f32]
    };
    for i in 0..near.len() / 2 - 1 {
        let (a, b) = (knot(near, i, 0.0), knot(near, i + 1, 0.0));
        let (c, d) = (knot(far, i, 1.0), knot(far, i + 1, 1.0));
        // The same diagonals and winding as history_geometry. In model space Y points
        // up. Every vertex of a face shares its normal; advancing the display clock
        // scales its X/Y components by the current separation of the two sweeps.
        // `normal.w` carries the strip's normalized texel coordinate in `records`.
        for [p, q, r] in [[a, c, b], [b, c, d]] {
            if p[3] + q[3] + r[3] == 0.0 { continue; }
            let (ux, uy, uz) = (q[0]-p[0], p[1]-q[1], q[2]-p[2]);
            let (vx, vy, vz) = (r[0]-p[0], p[1]-r[1], r[2]-p[2]);
            let normal = [uy*vz - uz*vy, uz*vx - ux*vz, ux*vy - uy*vx, meta_u];
            for point in [p, q, r] {
                vertices.extend_from_slice(&point);
                vertices.extend_from_slice(&normal);
            }
        }
    }
}

#[cfg(test)]
fn surface_strip(near: &[f32], far: &[f32], meta_u: f32, indices: &mut Vec<u32>, vertices: &mut Vec<f32>) {
    let start_vert = (vertices.len() / 8) as u32;
    surface_strip_vertices(near, far, meta_u, vertices);
    let end_vert = (vertices.len() / 8) as u32;
    indices.extend(start_vert..end_vert);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn panel_surface_shader_reads_the_cached_face_normal() {
        use makepad_widgets::makepad_script::script_eval;

        let mut cx = Cx::new(Box::new(|_, _| {}));
        let mut plot = cx.with_vm(|vm| {
            makepad_widgets::script_mod(vm);
            super::super::script_mod(vm);
            let value = script_eval!(vm, {
                mod.shader.test_compile_draw_source(mod.widgets.DsoPlot.draw_panel_surface, "glsl", false)
            });
            let source = vm.heap().string_with(value, |_heap, text| text.to_owned())
                .expect("the shader compiler returns generated GLES source");
            assert!(!source.starts_with("ERRORS:"), "{source}");
            assert!(source.contains("normal") && source.contains("facet"), "{source}");
            assert!(source.contains("mvp"), "draw_panel_surface must use pre-multiplied mvp: {source}");
            DsoPlot::script_new_with_default(vm)
        });
        plot.draw_panel_surface.draw_vars.ensure_compiled(&mut cx);
        let shader = plot.draw_panel_surface.draw_vars.draw_shader_id
            .expect("the live Surface draw object has a compiled shader");
        let mapping = &cx.draw_shaders[shader.index].mapping;
        assert_eq!(mapping.geometries.total_slots, 8,
            "the renderer must fetch a vec4 position and vec4 normal for each vertex");
        let mvp = mapping.dyn_uniforms.find(id!(mvp))
            .expect("draw_panel_surface must expose mat4x4f dyn uniform `mvp`");
        assert_eq!(mvp.slots, 16, "mvp uniform must occupy 16 float slots");
    }

    #[test]
    fn panel_facets_match_the_measured_knots_and_projected_normals() {
        let near = [0.02, 0.47, 0.23, 0.73, 0.51, 0.01, 0.8, 0.21];
        let far = [0.01, 0.50, 0.40, 0.55, 0.64, 0.46, 0.9, 0.52];
        let (mut i, mut v) = (Vec::new(), Vec::new());
        surface_strip(&near, &far, 0.25, &mut i, &mut v);
        assert_eq!(i.len(), 18);
        assert_eq!(&v[0..4], &[near[0], near[1], 0.0, 1.0]);
        assert_eq!(&v[8..12], &[far[0], far[1], 1.0, 1.0]);
        assert_eq!(&v[16..20], &[near[2], near[3], 0.0, 1.0]);
        for face in v.chunks_exact(24) {
            assert_eq!(face[7], 0.25);
            for dz in [0.0001, 0.7] {
                let position = |v: &[f32]| vec3f(v[0], 1.0-v[1], v[2]*dz);
                let a = position(face);
                let b = position(&face[8..]);
                let c = position(&face[16..]);
                let n = Vec3f::cross(b-a, c-a);
                let stored = vec3f(face[4]*dz, face[5]*dz, face[6]);
                assert!((n-stored).length() < 1e-6);
            }
        }
    }

    #[test]
    fn panel_surface_premultiplied_mvp_matches_three_matrix_path() {
        let mut seed = 0x9e37_79b9_7f4a_7c15u64;
        let mut next_f32 = |lo: f32, hi: f32| {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            let t = ((seed >> 40) as f32) / ((1u32 << 24) as f32);
            lo + (hi - lo) * t
        };
        for strip in 0..100 {
            let left = next_f32(-64.0, 128.0);
            let width = next_f32(256.0, 1920.0);
            let top = next_f32(-64.0, 128.0);
            let height = next_f32(200.0, 1080.0);
            let proj = Mat4f::ortho(left, left + width, top, top + height, 100.0, -100.0, 1.0, 1.0);
            let view = if strip % 3 == 0 {
                Mat4f::identity()
            } else {
                Mat4f::txyz_s_ry_rx_txyz(
                    vec3f(next_f32(-200.0, 200.0), next_f32(-120.0, 120.0), next_f32(-10.0, 10.0)),
                    next_f32(0.75, 1.25),
                    next_f32(-0.5, 0.5),
                    next_f32(-0.5, 0.5),
                    vec3f(next_f32(-100.0, 100.0), next_f32(-100.0, 100.0), 0.0),
                )
            };
            let model = if strip % 2 == 0 {
                Mat4f::identity()
            } else {
                Mat4f::txyz_s_ry_rx_txyz(
                    vec3f(next_f32(-50.0, 50.0), next_f32(-50.0, 50.0), next_f32(-2.0, 2.0)),
                    next_f32(0.8, 1.2),
                    next_f32(-0.25, 0.25),
                    next_f32(-0.25, 0.25),
                    vec3f(next_f32(-20.0, 20.0), next_f32(-20.0, 20.0), 0.0),
                )
            };
            let mvp = compose_mvp(&proj, &view, &model);
            for _ in 0..16 {
                let local = vec4f(
                    next_f32(left, left + width),
                    next_f32(top, top + height),
                    next_f32(-5.0, 5.0),
                    1.0,
                );
                let world = model.transform_vec4(local);
                let three_step = proj.transform_vec4(view.transform_vec4(world));
                let one_step = mvp.transform_vec4(local);
                let d = one_step - three_step;
                let err = d.x.abs().max(d.y.abs()).max(d.z.abs()).max(d.w.abs());
                assert!(err < 1e-5, "strip {strip}: mvp delta {err} ({one_step:?} vs {three_step:?})");
            }
        }
    }

    #[test]
    fn batched_panel_surface_partial_update_matches_per_strip() {
        let slots = DEVICE_HISTORY_ROWS;
        let stored_bins = 256usize;
        let detail_bins = HistoryDetail::Bins128 as usize;
        let stride = stored_bins * 4;
        let mut stored_rows = vec![-1.0f32; slots * stride];
        let mut stamps = vec![0.0f32; slots];
        let mut next = 0usize;
        let mut len = 0usize;
        let mut cache = StripCache::new(slots, detail_bins);
        let slot_floats = cache.max_strip_floats;
        let mut fixed_vb = vec![0.0; slots * slot_floats];
        let mut batch_i = Vec::new();
        let (mut ref_near, mut ref_far) = (vec![0.0f32; detail_bins * 4], vec![0.0f32; detail_bins * 4]);

        for sweep in 0..50usize {
            let slot = next;
            cache.invalidate(slot);
            next = (next + 1) % slots;
            len = (len + 1).min(slots);
            stamps[slot] = 10.0 + sweep as f32 * 0.017;

            let row = &mut stored_rows[slot * stride..(slot + 1) * stride];
            for bin in 0..stored_bins {
                // Leave occasional gaps to verify skipped invalid triangles match too.
                if (bin + sweep) % 37 == 0 {
                    row[bin * 4..bin * 4 + 4].fill(-1.0);
                } else {
                    let x0 = (bin as f32 + 0.15) / stored_bins as f32;
                    let x1 = (bin as f32 + 0.85) / stored_bins as f32;
                    let phase = (bin as f32 * 0.09) + (sweep as f32 * 0.31);
                    let y0 = (0.5 + 0.35 * phase.sin()).clamp(0.0, 1.0);
                    let y1 = (0.5 + 0.35 * (phase + 0.4).cos()).clamp(0.0, 1.0);
                    row[bin * 4..bin * 4 + 4].copy_from_slice(&[x0, y0, x1, y1]);
                }
            }

            if len <= 1 {
                continue;
            }
            let (geom_changed, meta_changed, retessellated) =
                cache.sync(&stored_rows, &stamps, next, len, &mut batch_i, |slot, data| {
                    let start = slot * slot_floats;
                    fixed_vb[start..start + data.len()].copy_from_slice(data);
                });
            assert!(geom_changed && meta_changed);
            if sweep >= 2 {
                assert_eq!(retessellated, 1, "sweep {sweep}: only the newly-arrived strip should re-tessellate");
            }

            // Steady-state frame with no new acquisition must perform zero work.
            let (g2, m2, r2) = cache.sync(&stored_rows, &stamps, next, len, &mut batch_i, |_, _| panic!("unchanged strip write"));
            assert!(!g2 && !m2 && r2 == 0, "sweep {sweep}: unchanged frame must not rebuild");

            // Reference: build every strip independently in exact back-to-front rank order.
            let (mut ref_v, mut ref_i) = (Vec::new(), Vec::new());
            for rank in (1..len).rev() {
                let far = ring_slot(next, slots, rank);
                let near = ring_slot(next, slots, rank - 1);
                pack_history_row(&stored_rows[near * stride..(near + 1) * stride], &mut ref_near);
                pack_history_row(&stored_rows[far * stride..(far + 1) * stride], &mut ref_far);
                surface_strip(&ref_near, &ref_far, slot_meta_u(near, slots), &mut ref_i, &mut ref_v);

                let meta = &cache.meta_data[near * 4..near * 4 + 4];
                assert_eq!(meta, &[stamps[near], stamps[far], if near % 4 == 0 { 1.0 } else { 0.0 }, 0.0]);
            }

            assert_indexed_surface(&fixed_vb, &batch_i, &ref_v);
        }
    }

    fn assert_indexed_surface(vertices: &[f32], indices: &[u32], reference: &[f32]) {
        assert_eq!(indices.len() * 8, reference.len());
        let actual = indices.iter().flat_map(|&i| {
            let start = i as usize * 8;
            vertices[start..start + 8].iter().map(|x| x.to_bits())
        });
        assert!(actual.eq(reference.iter().map(|x| x.to_bits())), "indexed triangle list differs from reference");
    }

    #[test]
    fn panel_surface_ring_uploads_single_strip_only() {
        let mut cx = Cx::new(Box::new(|_, _| {}));
        let slots = 32;
        let bins = HistoryDetail::Bins128 as usize;
        let stride = bins * 4;
        let mut panel = PanelSurface::new(&mut cx, slots, bins);
        let mut rows = vec![0.0; slots * stride];
        let mut stamps = vec![0.0; slots];
        let fill = |row: &mut [f32], sweep: usize| {
            for (bin, pair) in row.chunks_exact_mut(4).enumerate() {
                if (bin + sweep) % 17 < 3 {
                    pair.fill(-1.0);
                } else {
                    let x = bin as f32 / bins as f32;
                    let y = ((5 * bin + sweep) % 31) as f32 / 32.0;
                    pair.copy_from_slice(&[x, y, x + 0.5 / bins as f32, y + 0.02]);
                }
            }
        };
        // Measure a full, scrolling history. The companion test covers growth from empty.
        for (i, row) in rows.chunks_exact_mut(stride).enumerate() {
            fill(row, i);
            stamps[i] = i as f32;
        }
        let (mut near, mut far) = (vec![0.0; stride], vec![0.0; stride]);
        let (mut ref_v, mut ref_i) = (Vec::new(), Vec::new());
        for sweep in 0..50 {
            let slot = sweep % slots;
            let next = (slot + 1) % slots;
            fill(&mut rows[slot * stride..(slot + 1) * stride], sweep + slots);
            stamps[slot] = (sweep + slots) as f32;
            panel.invalidate(slot);
            let gid = panel.batch(&mut cx, &rows, &stamps, next, slots).0;
            let g = &mut cx.geometries[gid];
            let full = g.dirty_vertices;
            let mut uploaded: usize = g.dirty_vertex_ranges.drain(..).map(|r| r.len()).sum();
            if full { uploaded = g.vertices.byte_len(); }
            g.dirty_vertices = false;
            g.dirty_indices = false;
            g.dirty = false;
            let indices = g.indices.as_u32().unwrap();
            let vertices = g.vertices.as_f32().unwrap();
            if sweep >= 2 {
                let full_active_vb_bytes = indices.len() * 8 * 4;
                assert!(uploaded > 0 && uploaded <= full_active_vb_bytes / 20, "sweep {sweep}: uploaded {uploaded}");
            }
            ref_v.clear();
            ref_i.clear();
            for rank in (1..slots).rev() {
                let n = ring_slot(next, slots, rank - 1);
                let f = ring_slot(next, slots, rank);
                pack_history_row(&rows[n * stride..(n + 1) * stride], &mut near);
                pack_history_row(&rows[f * stride..(f + 1) * stride], &mut far);
                surface_strip(&near, &far, slot_meta_u(n, slots), &mut ref_i, &mut ref_v);
            }
            assert_indexed_surface(vertices, indices, &ref_v);
            panel.batch(&mut cx, &rows, &stamps, next, slots);
            let g = &cx.geometries[gid];
            assert!(!g.dirty_vertices && g.dirty_vertex_ranges.is_empty() && !g.dirty_indices);
        }
    }

    #[test]
    fn history_detail_prefers_high_resolution_on_rigol_panel() {
        assert_eq!(HistoryDetail::select(1024, 0, false, 1), HistoryDetail::Bins256);
        assert_eq!(HistoryDetail::select(1024, 0, false, 2), HistoryDetail::Bins256);
        assert_eq!(HistoryDetail::select(1024, 0, false, 3), HistoryDetail::Bins128);
        assert_eq!(HistoryDetail::select(1024, 0, false, 4), HistoryDetail::Bins128);
        assert_eq!(HistoryDetail::select(512, 0, false, 2), HistoryDetail::Bins128);
        assert_eq!(HistoryDetail::select(512, 0, false, 4), HistoryDetail::Bins128);
        assert_eq!(HistoryDetail::select(239, 0, false, 1), HistoryDetail::Bins64);
        assert_eq!(HistoryDetail::select(1024, 64, false, 1), HistoryDetail::Bins64);
        assert_eq!(HistoryDetail::select(1920, 0, true, 1), HistoryDetail::Bins1024);
    }
}
