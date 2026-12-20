//! True translucent X-Ray rendering over the composite pass.
//!
//! Register after `glass::script_mod` (reusing `mod.fab_glass_geom`), before the viewport widget DSL.
//! When `state.view.xray` is enabled, plate parts leave opaque `aux`/`lit` and draw here far-to-near
//! (back faces first, then front faces) with Fresnel silhouette/cavity rims and soft directional
//! shading, exposing internal cavities, hidden faces, and overlapping rear solids cleanly.

use super::glass::{glass_order, GlassFaces};
use super::part_glow::scene_pose_under;
use super::set_texture_named;
use crate::api::{AppState, ElementId, PaneId, PanePoses};
use crate::model::aabb_transform;
use makepad_widgets_core::*;

script_mod! {
    use mod.prelude.fab.*
    use mod.math.*
    use mod.shader.*
    use mod.draw

    mod.draw.DrawFabXray = mod.std.set_type_default() do #(DrawFabXray::script_shader(vm)){
        alpha_blend: true
        blend_op: @Over
        depth_write: false
        cull_mode: @None
        vertex_pos: vertex_position(vec4f)
        fb0: fragment_output(0, vec4f)
        draw_call: uniform_buffer(draw.DrawCallUniforms)
        draw_pass: uniform_buffer(draw.DrawPassUniforms)
        draw_list: uniform_buffer(draw.DrawListUniforms)
        geom: vertex_buffer(mod.fab_glass_geom.FabVertex, mod.fab_glass_geom.FabGeom)
        opaque: texture_2d(float)
        world_from_obj: uniform(mat4x4f(1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0))
        normal_from_obj: uniform(mat4x4f(1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0))
        // x = element id in batch, y = -1 back / +1 front, z = select state (0/1/2), w = hover (0/1).
        group_ctl: uniform(vec4(0.0, 1.0, 0.0, 0.0))
        body_color: uniform(vec4(0.55, 0.65, 0.78, 1.0))
        select_color: uniform(vec4(1.0, 0.55, 0.12, 1.0))
        hover_color: uniform(vec4(0.85, 0.92, 1.0, 1.0))
        // x = section count; y = half-pixel world width; z = perspective.
        clip_ctl: uniform(vec4(0.0, 0.0, 0.0, 0.0))
        clip0: uniform(vec4(0.0, 0.0, 0.0, 0.0))
        clip1: uniform(vec4(0.0, 0.0, 0.0, 0.0))
        clip2: uniform(vec4(0.0, 0.0, 0.0, 0.0))
        clip3: uniform(vec4(0.0, 0.0, 0.0, 0.0))
        clip4: uniform(vec4(0.0, 0.0, 0.0, 0.0))
        clip5: uniform(vec4(0.0, 0.0, 0.0, 0.0))
        clip_cut: uniform(vec4(0.0, 0.0, 0.0, 0.0))
        v_obj: varying(vec3f)
        v_world: varying(vec3f)
        v_view: varying(vec3f)
        v_clip: varying(vec4f)
        v_eye: varying(vec3f)
        v_normal: varying(vec3f)

        vertex: fn() {
            let w = self.world_from_obj * vec4(self.geom.pos, self.vertex_w)
            let v = self.draw_pass.camera_view * w
            self.v_obj = self.geom.pos
            self.v_world = w.xyz
            self.v_view = v.xyz
            self.v_normal = (self.normal_from_obj * vec4(self.geom.normal, 0.0)).xyz
            self.v_clip = self.draw_pass.camera_projection * v
            self.vertex_pos = self.v_clip
            if abs(self.geom.element - self.group_ctl.x) > 0.5 {
                self.vertex_pos = vec4(0.0, 0.0, 2.0, 1.0)
            }
            if self.clip_ctl.z > 0.5 {
                self.v_eye = (self.draw_pass.camera_inv * vec4(0.0, 0.0, 0.0, 1.0)).xyz
            } else {
                self.v_eye = (self.draw_pass.camera_inv * vec4(0.0, 0.0, 1.0, 0.0)).xyz
            }
        }

        eye_dir: fn() -> vec3f {
            if self.clip_ctl.z > 0.5 { return normalize(self.v_eye - self.v_world) }
            return normalize(self.v_eye)
        }

        cut_margin: fn() -> float {
            if self.clip_ctl.z > 0.5 { return self.clip_ctl.y * length(self.v_view) }
            return self.clip_ctl.y
        }

        clipped: fn() -> bool {
            let m = 0.0 - self.cut_margin()
            if dot(self.clip_cut.xyz, self.v_world) + self.clip_cut.w < m { return true }
            let p = self.v_obj
            let c = self.clip_ctl.x
            if c > 0.5 && dot(self.clip0.xyz, p) + self.clip0.w < m { return true }
            if c > 1.5 && dot(self.clip1.xyz, p) + self.clip1.w < m { return true }
            if c > 2.5 && dot(self.clip2.xyz, p) + self.clip2.w < m { return true }
            if c > 3.5 && dot(self.clip3.xyz, p) + self.clip3.w < m { return true }
            if c > 4.5 && dot(self.clip4.xyz, p) + self.clip4.w < m { return true }
            if c > 5.5 && dot(self.clip5.xyz, p) + self.clip5.w < m { return true }
            return false
        }

        fragment: fn() {
            var ng = cross(dFdx(self.v_world), dFdy(self.v_world))
            if dot(ng, self.v_normal) < 0.0 { ng = 0.0 - ng }
            if self.clipped() { discard() }
            if dot(self.v_normal, self.v_normal) <= 0.0 { discard() }
            let v_world = self.eye_dir()
            if dot(ng, v_world) * self.group_ctl.y <= 0.0 { discard() }

            // Still-opaque elements in aux (such as the solid printer bed or boards) occlude
            // X-rayed parts behind them, while X-rayed parts never write to aux and therefore
            // show all internal cavities, back walls, and rear solids through one another.
            let ndc = self.v_clip.xy / max(self.v_clip.w, 0.000001)
            let uv = vec2(ndc.x * 0.5 + 0.5, 0.5 - ndc.y * 0.5)
            let g = self.opaque.sample_nearest(uv)
            let distance = length(self.v_view)
            if g.x > 0.0 && g.w != 0.0 && distance > g.x + g.x * 0.0001 { discard() }

            var n_world = normalize(self.v_normal) * self.group_ctl.y
            if dot(n_world, v_world) < 0.0 { n_world = 0.0 - n_world }
            let ndv = clamp(abs(dot(n_world, v_world)), 0.0, 1.0)
            let fresnel = pow(1.0 - ndv, 2.2)
            // Soft directional fill in Fab's Z-up world so internal bores, walls, and angled
            // planar faces retain crisp 3D depth cues.
            let key_dir = normalize(vec3(0.45, -0.55, 0.72))
            let shade = 0.62 + 0.38 * abs(dot(n_world, key_dir))

            // Convert linear part color to sRGB, lifting dark filaments slightly so every cavity
            // remains legible on both dark and light viewport backdrops.
            let base_srgb = pow(max(self.body_color.xyz, vec3(0.0, 0.0, 0.0)), vec3(0.4545, 0.4545, 0.4545))
            var body = mix(base_srgb, vec3(0.70, 0.80, 0.92), 0.38) * 0.88 + vec3(0.08, 0.10, 0.13)
            var rim = mix(body + vec3(0.24, 0.30, 0.38), vec3(0.86, 0.93, 1.0), 0.48)

            var body_a = 0.11
            var rim_a = 0.34
            if self.group_ctl.y > 0.0 {
                body_a = 0.19
                rim_a = 0.50
            }

            if self.group_ctl.z > 1.5 {
                body = mix(body, self.select_color.xyz, 0.28)
                rim = mix(rim, self.select_color.xyz, 0.88)
                body_a = body_a + 0.04
                rim_a = rim_a + 0.26
            } else if self.group_ctl.z > 0.5 {
                body = mix(body, self.select_color.xyz, 0.18)
                rim = mix(rim, self.select_color.xyz, 0.68)
                body_a = body_a + 0.02
                rim_a = rim_a + 0.18
            }

            if self.group_ctl.w > 0.5 {
                body = mix(body, self.hover_color.xyz, 0.22)
                rim = mix(rim, self.hover_color.xyz, 0.35)
                body_a = body_a + 0.04
            }

            let col = clamp(body * shade + rim * fresnel * 1.12, vec3(0.0, 0.0, 0.0), vec3(1.0, 1.0, 1.0))
            let alpha = clamp(body_a + rim_a * fresnel, 0.0, 0.88)
            self.fb0 = vec4(col * alpha, alpha)
        }
    }
}

pub struct XrayGroup {
    pub geometry: GeometryId,
    pub element: u32,
    pub world_from_obj: Mat4f,
    pub faces: GlassFaces,
    pub color: [f32; 3],
    /// 0 = unselected, 1 = selected, 2 = active
    pub select_state: f32,
    pub hovered: bool,
}

struct XrayPart {
    element: ElementId,
    bounds: Aabb,
    color: [f32; 3],
    geometries: Vec<GeometryId>,
}

/// X-Ray candidates retained across panes. Each pane orders its groups far-to-near at its poses.
#[derive(Default)]
pub struct XrayLayer {
    built: Option<super::elements::ViewKey>,
    parts: Vec<XrayPart>,
    included: Vec<(usize, Mat4f)>,
    bounds: Vec<Aabb>,
    ordered: Vec<(usize, GlassFaces)>,
    groups: Vec<XrayGroup>,
}

impl XrayLayer {
    pub fn sync(&mut self, state: &AppState, batches: &[Geometry]) {
        let mut key = super::elements::view_key(state, state.view.lead_plate());
        key.poses = None;
        key.case.0 = false;
        if self.built == Some(key) {
            return;
        }
        self.built = Some(key);
        self.included.clear();
        self.bounds.clear();
        self.ordered.clear();
        self.groups.clear();
        if !state.view.xray {
            self.parts.clear();
            return;
        }
        let mut used = 0;
        let material_colours = state.view.colours == fab_plate::ColourMode::Material;
        for part in &state.plate.parts {
            let Some(id) = part.element.filter(|id| state.xray_candidate(*id)) else { continue };
            let element = &state.scene.elements[id.index()];
            let first = used;
            for &(batch, _, count) in &element.ranges {
                if count == 0 { continue; }
                let Some(geometry) = batches.get(batch as usize).map(Geometry::geometry_id) else { continue };
                if self.parts[first..used].iter().any(|p| p.geometries.contains(&geometry)) { continue; }
                let color = if material_colours {
                    [part.color[0], part.color[1], part.color[2]]
                } else {
                    let m = &state.scene.materials[state.scene.batches[batch as usize].material.index()];
                    [m.base_color[0], m.base_color[1], m.base_color[2]]
                };
                if let Some(p) = self.parts[first..used].iter_mut().find(|p| p.color == color) {
                    p.geometries.push(geometry);
                } else {
                    if let Some(p) = self.parts.get_mut(used) {
                        p.element = id;
                        p.bounds = element.bounds;
                        p.color = color;
                        p.geometries.clear();
                        p.geometries.push(geometry);
                    } else {
                        self.parts.push(XrayPart {
                            element: id,
                            bounds: element.bounds,
                            color,
                            geometries: vec![geometry],
                        });
                    }
                    used += 1;
                }
            }
        }
        self.parts.truncate(used);
        self.included.reserve(used);
        self.bounds.reserve(used);
        self.ordered.reserve(2 * self.parts.len());
        self.groups.reserve(2 * self.parts.iter().map(|p| p.geometries.len()).sum::<usize>());
    }

    pub fn shown_under(&self, state: &AppState, poses: PanePoses) -> usize {
        if !state.view.xray {
            return 0;
        }
        let mut previous = None;
        let mut count = 0;
        for part in &self.parts {
            if previous != Some(part.element) {
                previous = Some(part.element);
                count += usize::from(state.is_xray_under(poses, part.element));
            }
        }
        count
    }

    pub fn order(
        &mut self,
        eye: Vec3f,
        forward: Vec3f,
        state: &AppState,
        poses: PanePoses,
        pane: PaneId,
        hovered: Option<ElementId>,
    ) {
        self.bounds.clear();
        self.included.clear();
        for (index, part) in self.parts.iter().enumerate() {
            if state.is_xray_under(poses, part.element) && !state.case_hidden_in(pane, part.element) {
                let world_from_obj = scene_pose_under(state, poses, part.element);
                self.bounds.push(aabb_transform(&part.bounds, &world_from_obj));
                self.included.push((index, world_from_obj));
            }
        }
        glass_order(&self.bounds, eye, forward, &mut self.ordered);
        self.groups.clear();
        let sel = &state.scene_state.selection;
        for &(index, faces) in &self.ordered {
            let (part, world_from_obj) = self.included[index];
            let p = &self.parts[part];
            let select_state = if sel.active == Some(p.element) {
                2.0
            } else if sel.contains(p.element) {
                1.0
            } else {
                0.0
            };
            let is_hovered = hovered == Some(p.element);
            self.groups.extend(p.geometries.iter().map(|&geometry| XrayGroup {
                geometry,
                element: p.element.0,
                world_from_obj,
                faces,
                color: p.color,
                select_state,
                hovered: is_hovered,
            }));
        }
    }

    pub fn draw(&self, cx: &mut Cx3d, draw: &mut DrawFabXray, opaque: &Texture, planes: &[[f32; 4]]) -> u32 {
        draw_xray(cx, draw, &self.groups, opaque, planes)
    }
}

#[derive(Script, ScriptHook, Debug)]
#[repr(C)]
pub struct DrawFabXray {
    #[deref]
    pub draw_vars: DrawVars,
    #[live(1.0)]
    pub vertex_w: f32,
}

pub fn draw_xray(
    cx: &mut Cx3d,
    draw: &mut DrawFabXray,
    groups: &[XrayGroup],
    opaque: &Texture,
    planes: &[[f32; 4]],
) -> u32 {
    if groups.is_empty() {
        return 0;
    }
    let Some(scene) = cx.scene_state_3d() else {
        return 0;
    };
    draw.vertex_w = 1.0;
    let vars = &mut draw.draw_vars;
    vars.refresh_after_reload(cx.cx);
    if !vars.can_instance() {
        return 0;
    }
    vars.options.alpha_blend = true;
    vars.options.depth_write = false;
    vars.options.depth_test_greater = false;
    set_texture_named(vars, cx.cx, id!(opaque), opaque);
    let half_pixel = 1.0 / (scene.projection.v[5].abs() * (cx.current_pass_size().y as f32).max(1.0));
    vars.set_uniform(cx.cx, id!(clip_ctl), &[
        planes.len().min(6) as f32,
        half_pixel,
        if scene.projection.v[11] == 0.0 { 0.0 } else { 1.0 },
        0.0,
    ]);

    let mut calls = 0;
    for group in groups {
        let m = &group.world_from_obj.v;
        vars.set_uniform(cx.cx, id!(world_from_obj), m);
        vars.set_uniform(cx.cx, id!(normal_from_obj), &group.world_from_obj.invert().transpose().v);
        for (k, name) in [id!(clip0), id!(clip1), id!(clip2), id!(clip3), id!(clip4), id!(clip5)].into_iter().enumerate() {
            let plane = planes.get(k).copied().unwrap_or([0.0; 4]);
            let mut object_plane = [0.0; 4];
            for j in 0..4 {
                object_plane[j] = plane[0] * m[j * 4]
                    + plane[1] * m[j * 4 + 1]
                    + plane[2] * m[j * 4 + 2]
                    + plane[3] * m[j * 4 + 3];
            }
            vars.set_uniform(cx.cx, name, &object_plane);
        }
        let front = group.faces == GlassFaces::Front;
        vars.set_uniform(cx.cx, id!(group_ctl), &[
            group.element as f32,
            if front { 1.0 } else { -1.0 },
            group.select_state,
            if group.hovered { 1.0 } else { 0.0 },
        ]);
        vars.set_uniform(cx.cx, id!(body_color), &[group.color[0], group.color[1], group.color[2], 1.0]);
        let determinant = m[0] * (m[5] * m[10] - m[9] * m[6])
            - m[4] * (m[1] * m[10] - m[9] * m[2])
            + m[8] * (m[1] * m[6] - m[5] * m[2]);
        vars.options.cull_mode = if front && determinant > 0.0 { CullMode::Back } else { CullMode::None };
        vars.geometry_id = Some(group.geometry);
        if cx.new_draw_call(vars).is_none() {
            break;
        }
        let area = cx.add_instance(vars);
        vars.area = cx.update_area_refs(vars.area, area);
        calls += 1;
    }
    calls
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn xray_layer_collects_visible_parts_only_when_xray_enabled() {
        use crate::api::{PlatePart, Scene};
        let mut state = AppState::default();
        state.scene = Scene::from_model(crate::model::fixture::parts(), &mut |_| {}).into();
        let name = state.scene.elements[0].name.clone();
        state.plate.parts.push(PlatePart { object: name, printed: true, ..Default::default() });
        state.sync_plate_elements();
        let elem = state.plate.parts[0].element.expect("fixture element mapped");

        let mut cx = Cx::new(Box::new(|_, _| {}));
        let batches: Vec<_> = state.scene.batches.iter().map(|_| Geometry::new(&mut cx)).collect();
        let mut layer = XrayLayer::default();

        // Off by default: parts stay opaque, xray layer empty.
        layer.sync(&state, &batches);
        assert_eq!(layer.shown_under(&state, PanePoses::Stage), 0);
        assert!(state.is_drawn_in(elem, PaneId::PRIMARY));

        // Turn X-Ray on: part leaves opaque lane and enters X-Ray layer with Back+Front groups.
        state.view.xray = true;
        layer.sync(&state, &batches);
        assert_eq!(layer.shown_under(&state, PanePoses::Stage), 1);
        assert!(!state.is_drawn_in(elem, PaneId::PRIMARY));
        let cam = state.view.camera(PaneId::PRIMARY);
        layer.order(cam.eye, cam.forward(), &state, PanePoses::Stage, PaneId::PRIMARY, None);
        assert!(layer.groups.iter().any(|g| g.element == elem.0 && g.faces == GlassFaces::Back));
        assert!(layer.groups.iter().any(|g| g.element == elem.0 && g.faces == GlassFaces::Front));
    }
}
