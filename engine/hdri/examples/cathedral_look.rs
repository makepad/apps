//! The cathedral's look harness (plan hdri-cathedral), writing Radiance .hdr pictures for judging beside real
//! interiors, with the lookups' timings.
//!
//! Sheet mode draws the windows flat on one wall, lit from behind by an even sky (radiance 1) and from the room by
//! an even fill that puts the stone at 1/128 of the sky: tracery and glass as seen from 25 m and, cut from the same
//! wall, from 2 m (a texel of a 4096 map at those distances):
//!
//!   cargo build --release -p makepad-hdri-engine --example cathedral_look
//!   cathedral_look sheet <out_dir> [threads]
//!
//! It writes sheet25.hdr (one sample a texel, filtered in the lookups), sheet25_ref.hdr (8 x 8 samples a texel: what
//! the filtered one should match) and sheet25_raw.hdr (one sample, unfiltered: what aliasing looks like), and the 2 m
//! cuts near_<name>.hdr.
//!
//! Bay mode renders the nave (cathedral/nave.rs) lit by its light (cathedral/light.rs: the sun, the windows, the
//! probes' bounce): views through a pinhole and 2:1 panoramas, each with the time every texel took, the share sampled
//! again at edges and the steps the marches took, after the light's build time:
//!
//!   cathedral_look bay <out_dir> [threads] [bays] [field|painted] [view ...] [glass=clear|<design>] [sun=<az>,<el>]
//!     [haze=<per metre>] [motes=<per metre>] [dust=<r>,<g>,<b>] [hazetime=1] [kinds=1] [cam=<x>,<y>,<z>,<yaw>,<pitch>,<fov>]
//!     [pano=<x>,<y>,<z>]
//!
//! The views are named in `views()`; with none named it renders them all. The glass is the nave's mixed scheme
//! (nave.rs `scheme`: designed windows, grisaille, bordered quarries; glass=tree, rose, shards, quarries or leaves for
//! that design everywhere, glass=clear for clear quarries); the sun a morning one from azimuth 40 degrees, 28 up: behind the clerestory the
//! reference's views look at and ahead of them down the nave, so its beams come down toward the viewer there and
//! the far bays glow with them, and the panoramas show its shafts (sun= another morning sun, noon= a day's); the air
//! the nave's own little dust (haze=0 for clean air, dust= its colour). hazetime=1 times the air alone per texel
//! again after each view, apart for the texels whose ray crosses a beam and those whose ray crosses none. kinds=1
//! writes beside each view what each texel hit (`write_kinds`), for measuring its levels by part.
//!
//! Ray mode casts one ray through the six-bay nave and prints what it hit, its occlusion, its shading and the light
//! it got from the windows, the bounce and the sun:
//!
//!   cathedral_look ray <ox> <oy> <oz> <dx> <dy> <dz> [glass=clear] [sun=<az>,<el>] [pix=<rad a texel>]
//!
//! Window mode draws each design (designs.rs) in the nave's clerestory, an aisle lancet, a two-light window, a rose
//! and the great east window, flat on the sheet's wall at `foot` metres a texel (2 x 2 taps), one picture a design
//! (window_<design>.hdr), with the time each window took to deal and each texel:
//!
//!   cathedral_look window <out_dir> [threads] [seed] [foot] [design]
//!
//! Preset mode bakes the preset "Cathedral" (presets.rs `cathedral`) through the engine's own Env, as the app does, to
//! preset_cathedral.hdr, and times its build (twice: the second takes the kept build) and its bake:
//!
//!   cathedral_look preset <out_dir> [threads] [width]
//!
//! Sky mode prints the engine's own clear sun and sky by the sun's elevation (light.rs `Light::morning` is built
//! from them); glassmean mode prints each design's mean transmittance read at footprints from 3 mm to 5 m, which
//! must agree (the far picture lets through what the near glass does):
//!
//!   cathedral_look sky
//!   cathedral_look glassmean
use makepad_hdri_engine::cathedral::designs::Design;
use makepad_hdri_engine::cathedral::glass::{pane, Glazing, Palette};
use makepad_hdri_engine::cathedral::light::{texel, Light, Lighting};
use makepad_hdri_engine::cathedral::nave::{clerestory_window, great_east_window, Nave, Rolls, Settings};
use makepad_hdri_engine::cathedral::tracery::{Head, Window};
use makepad_hdri_engine::cathedral::windows::Windows;
use makepad_hdri_engine::export;
use makepad_draw::*;
use makepad_render_material::ibl::EnvMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

/// The sky behind the glass, the stone's albedo and the fill that lights it to 1/128 of the sky.
const SKY: f32 = 1.0;
const STONE: [f32; 3] = [0.52, 0.48, 0.42];
const FILL: f32 = (1.0 / 128.0) / 0.48;
/// The share of a chamfer's view the glass beside it fills, and the lead's albedo.
const CHAMFER_SEES_GLASS: f32 = 0.3;
const LEAD_ALBEDO: f32 = 0.06;
/// How far out from a window's edge its splay runs (m).
const SPLAY: f32 = 0.3;

/// A map texel at `d` metres (a 4096 map's 2 pi / 4096 radians).
fn foot_at(d: f32) -> f32 {
    d * std::f32::consts::TAU / 4096.0
}

struct Item {
    name: &'static str,
    win: Window,
    glass: Option<Glazing>,
    ox: f32,
    oy: f32,
    /// The glass's mean luminance against the sky, for the light it throws on the chamfers.
    mean: f32,
}

/// The wall of windows, their sills on y = 0, from x = 0.
fn wall() -> Vec<Item> {
    let rows: Vec<(&'static str, Window, Option<Palette>)> = vec![
        ("trefoil_lancet", Window::lancet(1.1, 1.5, 4.0, Head::Trefoil), Some(Palette::RedBlueGold)),
        ("two_light", Window::two_light(2.2, 1.0, 3.6, Head::Trefoil, 4), Some(Palette::BlueRed)),
        ("three_light", Window::three_light(3.0, 1.0, 4.0, Head::Trefoil, 6), Some(Palette::Grisaille)),
        ("gallery_pair", Window::gallery_pair(2.4, 1.3, Head::Trefoil), None),
        ("medallion_blue_red", Window::lancet(1.3, 1.5, 5.5, Head::Plain), Some(Palette::BlueRed)),
        ("medallion_red_gold", Window::lancet(1.3, 1.5, 5.5, Head::Plain), Some(Palette::RedBlueGold)),
        ("grisaille_lancet", Window::lancet(1.3, 1.5, 5.5, Head::Trefoil), Some(Palette::Grisaille)),
        ("clear_lancet", Window::lancet(1.3, 1.5, 5.5, Head::Plain), Some(Palette::Clear)),
        ("designed_lancet", Window::lancet(1.3, 1.5, 5.5, Head::Trefoil), Some(Palette::Designed(Design::Leaves))),
        ("rose", Window::rose(3.2, 12), Some(Palette::BlueRed)),
    ];
    let mut x = 0.7;
    rows.into_iter()
        .map(|(name, win, glass)| {
            let (l, b, r, _) = win.extent();
            let ox = x - l;
            x += r - l + 0.7;
            let oy = if win.rose.is_some() { 4.5 } else { -b };
            let mean = match glass {
                Some(Palette::BlueRed) => 0.12,
                Some(Palette::RedBlueGold) => 0.14,
                Some(Palette::Grisaille) | Some(Palette::Mixed) => 0.28,
                Some(Palette::Plain) => 0.6,
                Some(Palette::Clear) => 0.75,
                Some(Palette::Designed(_)) => 0.12,
                None => 0.9,
            };
            Item { name, win, glass: glass.map(|p| Glazing::new(p, 17)), ox, oy, mean }
        })
        .collect()
}

/// The wall's radiance at (`x`, `y`) seen at footprint `foot`.
fn shade(items: &[Item], x: f32, y: f32, foot: f32) -> [f32; 3] {
    let wall = [STONE[0] * FILL, STONE[1] * FILL, STONE[2] * FILL];
    for it in items {
        let (l, b, r, t) = it.win.extent();
        let (lx, ly) = (x - it.ox, y - it.oy);
        if lx < l - 0.3 || lx > r + 0.3 || ly < b - 0.3 || ly > t + 0.3 {
            continue;
        }
        let ch = it.win.sections.iter().map(|s| s.chamfer).fold(0.0f32, f32::max);
        let p = it.win.probe(lx, ly, ch + foot);
        let f = foot.max(1.0e-5);
        // the footprint's shares of glass, chamfer and flat stone (a box filter across the edge)
        let c = it.win.sections[p.part.order].chamfer;
        let lo = p.sd - 0.5 * f;
        let hi = p.sd + 0.5 * f;
        let w_glass = ((0.0 - lo) / f).clamp(0.0, 1.0);
        let w_face = ((hi - c) / f).clamp(0.0, 1.0);
        let w_ch = (1.0 - w_glass - w_face).max(0.0);
        let glow = CHAMFER_SEES_GLASS * it.mean * SKY;
        // the flat front of the stone: a tracery bar inside the window sees the glass beside it on both sides; the
        // wall round the window turns in as a splay toward the glass, lit by it more the nearer it comes
        let front = if p.outer < 0.0 { 0.35 } else { 0.9 * (1.0 - p.outer / SPLAY).max(0.0) };
        let mut out = [0.0; 3];
        for k in 0..3 {
            out[k] = wall[k] * (w_face + w_ch) + STONE[k] * glow * (w_ch + front * w_face);
        }
        if w_glass > 0.0 {
            let (t, opaque) = match &it.glass {
                Some(glass) => {
                    let g = pane(&it.win, &p.part, -p.sd, glass, foot);
                    ([g.t.x, g.t.y, g.t.z], g.opaque)
                }
                None => ([0.9, 0.9, 0.9], 0.0),
            };
            for k in 0..3 {
                out[k] += w_glass * (t[k] * SKY + opaque * LEAD_ALBEDO * FILL);
            }
        }
        return out;
    }
    wall
}

/// Renders the wall over x0..x1, y0..y1 at `foot` metres a texel with `n` x `n` samples each, on `threads`
/// threads. The map, and the time each texel took (one thread's time, µs).
fn render(items: &[Item], rect: (f32, f32, f32, f32), foot: f32, n: usize, threads: usize) -> (EnvMap, Vec<f32>) {
    let (x0, y0, x1, y1) = rect;
    let (w, h) = (((x1 - x0) / foot / 4.0).round() as usize * 4, ((y1 - y0) / foot).round() as usize);
    let mut data = vec![[0.0f32; 4]; w * h];
    let mut times = vec![0.0f32; w * h];
    let sub = foot / n as f32;
    let rows_per = h.div_ceil(threads.max(1));
    std::thread::scope(|s| {
        for (ci, (dc, tc)) in data.chunks_mut(rows_per * w).zip(times.chunks_mut(rows_per * w)).enumerate() {
            s.spawn(move || {
                for (i, (px, tt)) in dc.iter_mut().zip(tc.iter_mut()).enumerate() {
                    let (col, row) = (i % w, ci * rows_per + i / w);
                    let t0 = Instant::now();
                    let mut acc = [0.0f32; 3];
                    for j in 0..n {
                        for k in 0..n {
                            let x = x0 + (col as f32 + (k as f32 + 0.5) / n as f32) * foot;
                            let y = y1 - (row as f32 + (j as f32 + 0.5) / n as f32) * foot;
                            let c = shade(items, x, y, sub);
                            for q in 0..3 {
                                acc[q] += c[q];
                            }
                        }
                    }
                    *tt = t0.elapsed().as_secs_f32() * 1.0e6;
                    let s = 1.0 / (n * n) as f32;
                    *px = [acc[0] * s, acc[1] * s, acc[2] * s, 1.0];
                }
            });
        }
    });
    (EnvMap { width: w, height: h, data }, times)
}

/// Writes a picture as it is: the encoder turns a map a quarter (the engine's equirect frame to the file's), so it
/// is turned back first (exact for widths divisible by four, which `render` keeps).
fn write(dir: &std::path::Path, name: &str, map: &EnvMap) {
    let flat = makepad_hdri_engine::image::roll_quarter(map, false);
    export::write_atomic(&dir.join(name), &export::encode_hdr(&flat)).unwrap_or_else(|e| {
        eprintln!("{e}");
        std::process::exit(1)
    });
}

fn stats(label: &str, times: &[f32]) {
    let mut v: Vec<f32> = times.to_vec();
    v.sort_by(f32::total_cmp);
    let mean = v.iter().sum::<f32>() / v.len().max(1) as f32;
    let p99 = v.get(v.len() * 99 / 100).copied().unwrap_or(0.0);
    println!("  {label}: {} texels, mean {mean:.3} us, p99 {p99:.3} us", v.len());
}

fn sheet(dir: &std::path::Path, threads: usize) {
    let items = wall();
    let right = items.last().map(|it| it.ox + it.win.extent().2 + 0.7).unwrap_or(10.0);
    let rect = (0.0, -0.4, right, 8.2);
    for it in &items {
        println!("{}: x {:.2}, extent {:?}", it.name, it.ox, it.win.extent());
    }
    let far = foot_at(25.0);
    let t0 = Instant::now();
    let (map, times) = render(&items, rect, far, 1, 1);
    println!("sheet25 {}x{} at {:.4} m a texel, one thread {:.1} ms", map.width, map.height, far, t0.elapsed().as_secs_f32() * 1e3);
    stats("one thread, every texel", &times);
    // the texels inside a window's box
    let inside: Vec<f32> = times
        .iter()
        .enumerate()
        .filter(|(i, _)| {
            let (col, row) = (i % map.width, i / map.width);
            let (x, y) = (rect.0 + (col as f32 + 0.5) * far, rect.3 - (row as f32 + 0.5) * far);
            items.iter().any(|it| {
                let (l, b, r, t) = it.win.extent();
                let (lx, ly) = (x - it.ox, y - it.oy);
                lx >= l && lx <= r && ly >= b && ly <= t
            })
        })
        .map(|(_, t)| *t)
        .collect();
    stats("one thread, window texels", &inside);
    write(dir, "sheet25.hdr", &map);
    let t0 = Instant::now();
    let (_, times_all) = render(&items, rect, far, 1, threads);
    let wall_ms = t0.elapsed().as_secs_f32() * 1e3;
    println!(
        "sheet25 on {threads} threads: {wall_ms:.1} ms, {:.3} us of wall time a texel",
        wall_ms * 1e3 / times_all.len() as f32
    );
    stats(&format!("{threads} threads, every texel (each thread's own time)"), &times_all);
    let (map_ref, _) = render(&items, rect, far, 8, threads);
    write(dir, "sheet25_ref.hdr", &map_ref);
    // unfiltered: the lookups told the footprint is a hair, one sample a texel
    let (x0, y0, x1, y1) = rect;
    let raw_items = &items;
    let (w, h) = (((x1 - x0) / far / 4.0).round() as usize * 4, ((y1 - y0) / far).round() as usize);
    let mut data = vec![[0.0f32; 4]; w * h];
    for (i, px) in data.iter_mut().enumerate() {
        let (col, row) = (i % w, i / w);
        let c = shade(raw_items, x0 + (col as f32 + 0.5) * far, y1 - (row as f32 + 0.5) * far, 1.0e-5);
        *px = [c[0], c[1], c[2], 1.0];
    }
    write(dir, "sheet25_raw.hdr", &EnvMap { width: w, height: h, data });

    // the 2 m cuts: a texel at 2 m, about 1.6 m square round each window's head or a part of it
    let near = foot_at(2.0);
    let at = |name: &str| items.iter().find(|it| it.name == name).map(|it| (it.ox, it.oy)).unwrap();
    let cuts: Vec<(&str, (f32, f32, f32, f32))> = vec![
        ("trefoil_head", { let (x, y) = at("trefoil_lancet"); (x - 0.75, y + 0.2, x + 0.75, y + 1.9) }),
        ("two_light_head", { let (x, y) = at("two_light"); (x - 1.25, y + 0.3, x + 1.25, y + 2.3) }),
        ("three_light_head", { let (x, y) = at("three_light"); (x - 1.6, y + 0.4, x + 1.6, y + 2.8) }),
        ("gallery", { let (x, y) = at("gallery_pair"); (x - 1.35, y - 1.45, x + 1.35, y + 2.2) }),
        ("medallion", { let (x, y) = at("medallion_blue_red"); (x - 0.75, y - 3.9, x + 0.75, y - 2.1) }),
        ("medallion_gold", { let (x, y) = at("medallion_red_gold"); (x - 0.75, y - 1.2, x + 0.75, y + 0.6) }),
        ("grisaille", { let (x, y) = at("grisaille_lancet"); (x - 0.75, y - 3.6, x + 0.75, y - 1.8) }),
        ("clear", { let (x, y) = at("clear_lancet"); (x - 0.75, y - 0.6, x + 0.75, y + 1.2) }),
        ("rose_centre", { let (x, y) = at("rose"); (x - 1.3, y - 0.6, x + 1.3, y + 2.4) }),
    ];
    for (name, (x0, y0, x1, y1)) in cuts {
        let t0 = Instant::now();
        let (map, times) = render(&items, (x0, y0, x1, y1), near, 1, threads);
        println!("near_{name} {}x{} at {:.4} m a texel, {:.1} ms", map.width, map.height, near, t0.elapsed().as_secs_f32() * 1e3);
        stats("  each texel", &times);
        write(dir, &format!("near_{name}.hdr"), &map);
    }
}

/// A camera: where it stands and what it renders, a pinhole view (yaw and pitch in degrees, yaw 0 along +z and 90
/// along +x, pitch up; its horizontal field of view) or a 2:1 panorama (centre column along +z).
#[derive(Clone, Copy)]
enum Camera {
    Pinhole { o: Vec3f, yaw: f32, pitch: f32, fov: f32, w: usize, h: usize },
    Panorama { o: Vec3f, w: usize },
}

impl Camera {
    fn size(&self) -> (usize, usize) {
        match *self {
            Camera::Pinhole { w, h, .. } => (w, h),
            Camera::Panorama { w, .. } => (w, w / 2),
        }
    }

    fn origin(&self) -> Vec3f {
        match *self {
            Camera::Pinhole { o, .. } | Camera::Panorama { o, .. } => o,
        }
    }

    /// The angle a texel spans.
    fn pix(&self) -> f32 {
        match *self {
            Camera::Pinhole { fov, w, .. } => 2.0 * (0.5 * fov.to_radians()).tan() / w as f32,
            Camera::Panorama { w, .. } => std::f32::consts::TAU / w as f32,
        }
    }

    /// The direction through (`col`, `row`) in texels from the top left. Right-handed as the engine's maps are
    /// (ibl.rs `equirect_uv_to_dir`: a view's right is its forward crossed with up), so a view here shows the nave as
    /// the preset's map does (stage 12's review: with the right along +x looking along +z every view was the map's
    /// mirror image, its sunlit side on the left where the map and her render have it on the right).
    fn dir(&self, col: f32, row: f32) -> Vec3f {
        match *self {
            Camera::Pinhole { yaw, pitch, fov, w, h, .. } => {
                let f = 0.5 * w as f32 / (0.5 * fov.to_radians()).tan();
                let (x, y) = ((col - 0.5 * w as f32) / f, (0.5 * h as f32 - row) / f);
                let d = vec3f(-x, y, 1.0).normalize();
                let (p, q) = (pitch.to_radians(), yaw.to_radians());
                let dy = d.y * p.cos() + d.z * p.sin();
                let dz = -d.y * p.sin() + d.z * p.cos();
                vec3f(d.x * q.cos() + dz * q.sin(), dy, -d.x * q.sin() + dz * q.cos())
            }
            Camera::Panorama { w, .. } => {
                let lon = (col / w as f32 - 0.5) * std::f32::consts::TAU;
                let lat = (0.5 - row / (w / 2) as f32) * std::f32::consts::PI;
                vec3f(-lat.cos() * lon.sin(), lat.sin(), lat.cos() * lon.cos())
            }
        }
    }
}

/// The views of the proof: (a) grazing along the arcade, (b) a pier's foot, an arch close up, the vault from below;
/// the light's: a sun pool on a pier and the floor, a clerestory window and its splay, down the nave toward the sunlit
/// side; and the panoramas at eye level, from high up the nave and from over the vault's springing.
fn views(bays: u32) -> Vec<(&'static str, Camera)> {
    let length = bays as f32 * 6.0;
    let mid = 6.0 * (0.5 * bays as f32).floor().max(1.0);
    vec![
        ("along_arcade", Camera::Pinhole { o: vec3f(2.3, 1.7, 0.8), yaw: 14.0, pitch: 14.0, fov: 90.0, w: 1200, h: 800 }),
        ("arch_along", Camera::Pinhole { o: vec3f(5.6, 2.2, mid - 5.2), yaw: 2.0, pitch: 38.0, fov: 60.0, w: 1200, h: 800 }),
        ("arch_tunnel", Camera::Pinhole { o: vec3f(6.0, 9.0, 3.0), yaw: 0.0, pitch: 6.0, fov: 60.0, w: 1200, h: 800 }),
        ("gallery", Camera::Pinhole { o: vec3f(0.0, 13.8, mid + 3.0), yaw: 90.0, pitch: 0.0, fov: 50.0, w: 1200, h: 800 }),
        ("pier_foot", Camera::Pinhole { o: vec3f(3.0, 1.6, mid - 1.6), yaw: 62.0, pitch: -24.0, fov: 60.0, w: 1200, h: 800 }),
        ("arch_close", Camera::Pinhole { o: vec3f(-0.5, 5.0, mid - 3.0), yaw: 62.0, pitch: 22.0, fov: 60.0, w: 1200, h: 800 }),
        ("vault_up", Camera::Pinhole { o: vec3f(0.0, 1.7, mid + 3.0), yaw: 0.0, pitch: 65.0, fov: 90.0, w: 1200, h: 800 }),
        ("pool", Camera::Pinhole { o: vec3f(1.5, 1.7, mid - 4.0), yaw: 45.0, pitch: -14.0, fov: 70.0, w: 1200, h: 800 }),
        ("window_splay", Camera::Pinhole { o: vec3f(-2.0, 17.5, mid + 3.0), yaw: 90.0, pitch: 12.0, fov: 50.0, w: 1200, h: 800 }),
        ("nave_sunlit", Camera::Pinhole { o: vec3f(-3.5, 1.7, 1.5), yaw: 22.0, pitch: 12.0, fov: 80.0, w: 1200, h: 800 }),
        // the shafts, best with a low sun ahead along the nave (sun=130,22): from 18 m on the shaded side toward the
        // sunlit clerestory, from the floor toward the sunlit aisle, and one clerestory window's shaft from 7 m
        ("shafts_high", Camera::Pinhole { o: vec3f(-4.0, 18.0, mid - 12.0), yaw: 50.0, pitch: 5.0, fov: 90.0, w: 1200, h: 800 }),
        ("shafts_floor", Camera::Pinhole { o: vec3f(-2.0, 1.7, 1.0), yaw: 25.0, pitch: 18.0, fov: 90.0, w: 1200, h: 800 }),
        ("shaft_close", Camera::Pinhole { o: vec3f(0.0, 18.5, mid - 8.0), yaw: 50.0, pitch: 8.0, fov: 60.0, w: 1200, h: 800 }),
        // framed as the reference's render (her nave seen from high across at a bay's upper wall, the sun behind that
        // wall and ahead down the nave): the bay's whole upper wall, its clerestory window close, and the arcade's arch
        // with the aisle window seen through it. Her wall recedes to the right, her beams falling toward the right: in a
        // right-handed view of the sunlit (+x) wall that is the view mirrored along the nave about the bay's middle
        // under the default sun mirrored the same way (sun=140,28; the frames before stage 12's review were the
        // default's from (-5, 15.5, mid + 4.8) at 100 and 99 degrees, which in the right-handed view recede to the left)
        ("bar_upper", Camera::Pinhole { o: vec3f(-5.0, 15.5, mid + 1.2), yaw: 80.0, pitch: 7.0, fov: 76.0, w: 1200, h: 972 }),
        ("bar_window", Camera::Pinhole { o: vec3f(-5.0, 15.5, mid + 1.2), yaw: 81.0, pitch: 18.8, fov: 24.8, w: 840, h: 1040 }),
        ("bar_lower", Camera::Pinhole { o: vec3f(-5.0, 15.5, mid + 1.2), yaw: 80.0, pitch: -18.7, fov: 76.0, w: 1200, h: 468 }),
        ("pano_low", Camera::Panorama { o: vec3f(0.0, 1.6, mid + 3.0), w: 2048 }),
        ("pano_high", Camera::Panorama { o: vec3f(0.0, 18.0, length - 3.0), w: 2048 }),
        ("pano_top", Camera::Panorama { o: vec3f(0.0, 21.0, mid + 3.0), w: 1024 }),
    ]
}

/// Renders a camera's view on `threads` threads: the map, each texel's time on its thread (µs), the share of texels
/// sampled again at edges and the march steps a texel took on average.
fn render_view(nave: &Nave, lit: &Lighting, cam: &Camera, threads: usize) -> (EnvMap, Vec<f32>, f32, f32) {
    let (w, h) = cam.size();
    let mut data = vec![[0.0f32; 4]; w * h];
    let mut times = vec![0.0f32; w * h];
    let mut flags = vec![(0u32, false); w * h];
    let rows_per = h.div_ceil(threads.max(1));
    let (o, pix) = (cam.origin(), cam.pix());
    std::thread::scope(|s| {
        for (ci, ((dc, tc), fc)) in data.chunks_mut(rows_per * w).zip(times.chunks_mut(rows_per * w)).zip(flags.chunks_mut(rows_per * w)).enumerate() {
            s.spawn(move || {
                for (i, ((px, tt), ff)) in dc.iter_mut().zip(tc.iter_mut()).zip(fc.iter_mut()).enumerate() {
                    let (col, row) = ((i % w) as f32 + 0.5, (ci * rows_per + i / w) as f32 + 0.5);
                    let t0 = Instant::now();
                    let s = texel(nave, lit, o, |dx, dy| cam.dir(col + dx, row + dy), pix);
                    *tt = t0.elapsed().as_secs_f32() * 1.0e6;
                    *px = [s.rgb.x, s.rgb.y, s.rgb.z, 1.0];
                    *ff = (s.steps, s.edge);
                }
            });
        }
    });
    let n = (w * h) as f32;
    let edge = flags.iter().filter(|f| f.1).count() as f32 / n;
    let steps = flags.iter().map(|f| f.0 as f32).sum::<f32>() / n;
    (EnvMap { width: w, height: h, data }, times, edge, steps)
}

/// The air's own time per texel on one thread (its centre ray's veil and beams, the ray cast untimed first), apart
/// for the texels whose ray crosses a sunlit beam and those whose ray crosses none.
fn haze_times(nave: &Nave, lit: &Lighting, cam: &Camera) {
    let Some(air) = &lit.air else { return };
    let (w, h) = cam.size();
    let (o, pix) = (cam.origin(), cam.pix());
    let (mut crossed, mut clear) = (Vec::new(), Vec::new());
    let mut sink = 0.0f32;
    for row in 0..h {
        for col in 0..w {
            let d = cam.dir(col as f32 + 0.5, row as f32 + 0.5);
            let hit = nave.cast(o, d, pix);
            let t0 = Instant::now();
            let b = air.beams(nave, &lit.light, o, d, hit.t);
            let v = air.veil(vec3f(1.0, 1.0, 1.0), d, hit.t);
            let us = t0.elapsed().as_secs_f32() * 1.0e6;
            sink += v.x + b.x;
            if b.x + b.y + b.z > 0.0 { crossed.push(us) } else { clear.push(us) }
        }
    }
    let n = (w * h) as f32;
    println!("  air alone: {:.1} % of texels cross a beam; (checksum {sink:.3})", 100.0 * crossed.len() as f32 / n);
    stats("  air, texels crossing a beam", &crossed);
    stats("  air, texels crossing none", &clear);
}

/// Calls f(i) for every i in 0..n on `threads` threads, each taking the next i.
fn run_on(threads: usize, n: usize, f: &(dyn Fn(usize) + Sync)) {
    let next = AtomicUsize::new(0);
    std::thread::scope(|s| {
        for _ in 0..threads.max(1) {
            s.spawn(|| loop {
                let i = next.fetch_add(1, Ordering::Relaxed);
                if i >= n {
                    break;
                }
                f(i);
            });
        }
    });
}

/// The nave's settings and its light from the options among the views (`glass=clear|<design>`, `sun=<azimuth>,<elevation>`,
/// `noon=`, `sunk=<k>`, `haze=`, `dust=`).
fn setup(bays: u32, rolls: Rolls, opts: &[String]) -> (Settings, Light) {
    let mut s = Settings::english(bays, rolls);
    s.clerestory = Palette::Mixed;
    s.aisles = Palette::Mixed;
    let mut light = Light::morning(40.0, 28.0);
    for o in opts {
        if o == "glass=clear" {
            s.clerestory = Palette::Clear;
            s.aisles = Palette::Clear;
        } else if let Some(d) = Design::ALL.iter().find(|d| o.strip_prefix("glass=") == Some(d.name())) {
            s.clerestory = Palette::Designed(*d);
            s.aisles = Palette::Designed(*d);
        } else if let Some(v) = o.strip_prefix("sun=") {
            let a: Vec<f32> = v.split(',').filter_map(|x| x.parse().ok()).collect();
            if a.len() == 2 {
                light = Light::morning(a[0], a[1]);
            }
        } else if let Some(v) = o.strip_prefix("noon=") {
            let a: Vec<f32> = v.split(',').filter_map(|x| x.parse().ok()).collect();
            if a.len() == 2 {
                light = Light::afternoon(a[0], a[1]);
            }
        } else if let Some(v) = o.strip_prefix("sunk=") {
            // the sun's irradiance times k (its direction and the sky as they are), built from the start
            if let Ok(k) = v.parse::<f32>() {
                light.sun_e = light.sun_e * k;
            }
        } else if let Some(v) = o.strip_prefix("haze=") {
            if let Ok(h) = v.parse() {
                s.haze = h;
            }
        } else if let Some(v) = o.strip_prefix("motes=") {
            if let Ok(m) = v.parse() {
                s.motes = m;
            }
        } else if let Some(v) = o.strip_prefix("glass_haze=") {
            let a: Vec<f32> = v.split(',').filter_map(|x| x.parse().ok()).collect();
            if a.len() == 3 {
                s.glass_haze = vec3f(a[0], a[1], a[2]);
            }
        } else if let Some(v) = o.strip_prefix("dust=") {
            let a: Vec<f32> = v.split(',').filter_map(|x| x.parse().ok()).collect();
            if a.len() == 3 {
                s.dust = vec3f(a[0], a[1], a[2]);
            }
        }
    }
    (s, light)
}

fn bay(dir: &std::path::Path, threads: usize, bays: u32, rolls: Rolls, args: &[String]) {
    let (opts, only): (Vec<String>, Vec<String>) = args.iter().cloned().partition(|a| a.contains('='));
    let (settings, light) = setup(bays, rolls, &opts);
    let nave = Nave::new(&settings);
    let t0 = Instant::now();
    let mut lit = Lighting::new(&nave, light, &|n, f| run_on(threads, n, f));
    println!(
        "nave: {bays} bays, rolls {rolls:?}, glass {:?} / {:?}; haze {} dust {:?}; sun toward {:?}; light built in {:.1} ms on {threads} threads ({} probes, {} windows)",
        settings.clerestory,
        settings.aisles,
        settings.haze,
        settings.dust,
        light.sun,
        t0.elapsed().as_secs_f32() * 1e3,
        lit.probes.count(),
        lit.windows.list.len()
    );
    // relight=<k>: the sun's irradiance times k after the light is built, put together from the light's parts
    // (Lighting::sun_to), timed against the build
    if let Some(k) = opts.iter().find_map(|o| o.strip_prefix("relight=")).and_then(|v| v.parse::<f32>().ok()) {
        let t1 = Instant::now();
        let light = Light { sun_e: lit.light.sun_e * k, ..lit.light };
        lit.sun_to(&nave, light, &|n, f| run_on(threads, n, f));
        println!("  sun times {k} put together in {:.1} ms on {threads} threads", t1.elapsed().as_secs_f32() * 1e3);
    }
    if let Some(air) = &lit.air {
        println!("  air: the stone's even light {:?}", air.ambient);
    }
    let hazetime = opts.iter().any(|o| o == "hazetime=1");
    let kinds = opts.iter().any(|o| o == "kinds=1");
    for w in &lit.windows.list {
        println!("  window wall {} no {}: {:?}, area {:.2} m2, mean transmittance {:.3} {:.3} {:.3}", w.wall, w.k, w.palette, w.area, w.t.x, w.t.y, w.t.z);
    }
    // cam=<x>,<y>,<z>,<yaw>,<pitch>,<fov> adds a pinhole view named "cam", pano=<x>,<y>,<z> a 2048 panorama "pano"
    let mut all = views(bays);
    for o in &opts {
        let a: Vec<f32> = o.strip_prefix("cam=").map(|v| v.split(',').filter_map(|x| x.parse().ok()).collect()).unwrap_or_default();
        if a.len() == 6 {
            all.push(("cam", Camera::Pinhole { o: vec3f(a[0], a[1], a[2]), yaw: a[3], pitch: a[4], fov: a[5], w: 1200, h: 800 }));
        }
        let a: Vec<f32> = o.strip_prefix("pano=").map(|v| v.split(',').filter_map(|x| x.parse().ok()).collect()).unwrap_or_default();
        if a.len() == 3 {
            all.push(("pano", Camera::Panorama { o: vec3f(a[0], a[1], a[2]), w: 2048 }));
        }
    }
    for (name, cam) in all {
        if !only.is_empty() && !only.iter().any(|v| v == name) {
            continue;
        }
        let t0 = Instant::now();
        let (map, times, edge, steps) = render_view(&nave, &lit, &cam, threads);
        let wall = t0.elapsed().as_secs_f32();
        let (w, h) = cam.size();
        println!("{name} {w}x{h} on {threads} threads: {:.2} s wall, {:.3} us of wall time a texel", wall, wall * 1.0e6 / (w * h) as f32);
        stats("  each texel on its thread", &times);
        println!("  sampled again at edges {:.1} %, march steps a texel {:.1}", 100.0 * edge, steps);
        if hazetime {
            haze_times(&nave, &lit, &cam);
        }
        let flat = makepad_hdri_engine::image::roll_quarter(&map, false);
        export::write_atomic(&dir.join(format!("{name}.hdr")), &export::encode_hdr(&flat)).unwrap_or_else(|e| {
            eprintln!("{e}");
            std::process::exit(1)
        });
        if kinds {
            write_kinds(dir, name, &nave, &cam);
        }
    }
}

/// Writes what each texel's centre ray hit, for measuring a view's levels by part: a grey .pgm whose value is the
/// kind's number (nave.rs `Kind`, in its order) times 16 plus how open the stone is there (light.rs `occlusion` and
/// the hit's painted hollow, 0 shut to 15 open).
fn write_kinds(dir: &std::path::Path, name: &str, nave: &Nave, cam: &Camera) {
    let (w, h) = cam.size();
    let (o, pix) = (cam.origin(), cam.pix());
    let mut out = format!("P5\n{w} {h}\n255\n").into_bytes();
    for row in 0..h {
        for col in 0..w {
            let hit = nave.cast(o, cam.dir(col as f32 + 0.5, row as f32 + 0.5), pix);
            let open = makepad_hdri_engine::cathedral::light::occlusion(nave, hit.p, hit.n) * (1.0 - 0.6 * hit.cavity);
            let kind = if hit.t > 1.0e5 { 15 } else { hit.kind as u8 };
            out.push(kind * 16 + (open.clamp(0.0, 1.0) * 15.0).round() as u8);
        }
    }
    std::fs::write(dir.join(format!("{name}_kind.pgm")), out).ok();
}

/// The window mode: each design in the nave's clerestory, an aisle lancet, a two-light window, a rose and the great
/// east window, flat on the sheet's wall at `foot` metres a texel.
fn window(dir: &std::path::Path, threads: usize, seed: u32, foot: f32, only: Option<&str>) {
    for design in Design::ALL.into_iter().filter(|d| only.is_none_or(|o| o == d.name())) {
        let mut items = Vec::new();
        let mut x = 0.7;
        let windows = [
            ("clerestory", clerestory_window()),
            ("aisle", Window::lancet(1.6, 1.3, 3.2, Head::Trefoil)),
            ("two_light", Window::two_light(2.2, 1.0, 3.6, Head::Trefoil, 4)),
            ("rose", Window::rose(2.4, 12)),
            ("east", great_east_window()),
        ];
        for (name, win) in windows {
            let (l, b, r, _) = win.extent();
            let ox = x - l;
            x += r - l + 0.7;
            items.push(Item { name, win, glass: Some(Glazing::new(Palette::Designed(design), seed)), ox, oy: -b, mean: 0.12 });
        }
        let top = items.iter().map(|it| it.oy + it.win.extent().3).fold(0.0f32, f32::max) + 0.3;
        let mut dealt = Vec::new();
        for it in &items {
            let t0 = Instant::now();
            if let Some(g) = &it.glass {
                g.designed(&it.win);
            }
            dealt.push(format!("{} {:.0} ms", it.name, t0.elapsed().as_secs_f32() * 1e3));
        }
        println!("{}: dealt on one thread: {}", design.name(), dealt.join(", "));
        let (map, times) = render(&items, (0.0, -0.3, x, top), foot, 2, threads);
        stats(&format!("  {}, each texel (2x2 taps)", design.name()), &times);
        write(dir, &format!("window_{}.hdr", design.name()), &map);
    }
}

/// The preset "Cathedral" (presets.rs `cathedral`) through the engine's own path, as the app bakes a map: the Env
/// built on `threads` workers (the cathedral's light among its layers) and baked `width` wide, written as
/// preset_cathedral.hdr, with the build's and the bake's times; built a second time to show the kept build.
fn preset(dir: &std::path::Path, threads: usize, width: usize) {
    use makepad_hdri_engine::{presets, Env, ImageSet};
    let params = presets::cathedral();
    let run = |n: usize, f: &(dyn Fn(usize) + Sync)| run_on(threads, n, f);
    for pass in 0..2 {
        let t0 = Instant::now();
        let Some(env) = Env::new_for_bake_par(&params, &ImageSet::default(), width, makepad_hdri_engine::BakeIntent::default(), &|| false, &run) else {
            eprintln!("the Env was not built");
            std::process::exit(1)
        };
        let built = t0.elapsed().as_secs_f32();
        let t1 = Instant::now();
        let map = env.bake_par(width, |n, f| run_on(threads, n, f));
        let baked = t1.elapsed().as_secs_f32();
        println!("preset Cathedral, pass {pass}: Env built in {built:.2} s, baked {width}x{} in {baked:.2} s on {threads} threads", width / 2);
        if pass == 0 {
            export::write_atomic(&dir.join("preset_cathedral.hdr"), &export::encode_hdr(&map)).unwrap_or_else(|e| {
                eprintln!("{e}");
                std::process::exit(1)
            });
        }
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mode = args.first().map(String::as_str).unwrap_or("sheet");
    let dir = std::path::PathBuf::from(args.get(1).cloned().unwrap_or_else(|| ".".to_string()));
    let threads = args.get(2).and_then(|t| t.parse().ok()).unwrap_or(16);
    std::fs::create_dir_all(&dir).ok();
    match mode {
        "sheet" => sheet(&dir, threads),
        "preset" => {
            let width = args.get(3).and_then(|b| b.parse().ok()).unwrap_or(2048);
            preset(&dir, threads, width)
        }
        "window" => {
            let seed = args.get(3).and_then(|b| b.parse().ok()).unwrap_or(1);
            let foot = args.get(4).and_then(|b| b.parse().ok()).unwrap_or(0.01);
            window(&dir, threads, seed, foot, args.get(5).map(String::as_str))
        }
        "bay" => {
            let bays = args.get(3).and_then(|b| b.parse().ok()).unwrap_or(6);
            let rolls = if args.get(4).map(String::as_str) == Some("painted") { Rolls::Painted } else { Rolls::Field };
            bay(&dir, threads, bays, rolls, args.get(5..).unwrap_or(&[]))
        }
        "ray" => {
            let v: Vec<f32> = args[1..].iter().filter_map(|a| a.parse().ok()).collect();
            if v.len() < 6 {
                eprintln!("usage: cathedral_look ray <ox> <oy> <oz> <dx> <dy> <dz>");
                std::process::exit(2)
            }
            let (settings, light) = setup(6, Rolls::Field, &args[7..]);
            // the angle a texel spans (pix=<rad>; a 2048 panorama's is 0.00307)
            let pix = args.iter().find_map(|a| a.strip_prefix("pix=")).and_then(|a| a.parse().ok()).unwrap_or(0.001f32);
            let nave = Nave::new(&settings);
            let h = nave.cast(vec3f(v[0], v[1], v[2]), vec3f(v[3], v[4], v[5]).normalize(), pix);
            println!("{h:?}");
            let lit = Lighting::new(&nave, light, &|n, f| run_on(16, n, f));
            let d = vec3f(v[3], v[4], v[5]).normalize();
            println!(
                "ao {} shade {:?} windows {:?} bounce {:?} sun {:?}",
                makepad_hdri_engine::cathedral::light::occlusion(&nave, h.p, h.n),
                makepad_hdri_engine::cathedral::light::shade(&nave, &lit, &h, d, pix),
                lit.windows.light_at(&nave, &lit.light, h.p, h.n),
                lit.probes.at(&nave, h.p, h.n),
                makepad_hdri_engine::cathedral::light::sunlight(&nave, &lit, h.p, h.n, h.t * pix, 0.0)
            );
            if let Some(air) = &lit.air {
                println!("air: through {} veil over black {:?} beams {:?}", air.through(h.t), air.veil(Vec3f::default(), d, h.t), air.beams(&nave, &lit.light, vec3f(v[0], v[1], v[2]), d, h.t));
            }
        }
        "sky" => {
            // the engine's own clear sky (the "Clear noon" preset's air) with the sun at each elevation: the sun's
            // irradiance on a surface facing it against the sky's on a level surface, and the sky's radiance at the
            // zenith and at the horizon away from the sun and toward it, for the cathedral's simple sky (light.rs)
            let p = makepad_hdri_engine::presets::preset("Clear noon").expect("Clear noon");
            let lum = |v: Vec3f| 0.2126 * v.x + 0.7152 * v.y + 0.0722 * v.z;
            for el in [15.0f32, 25.0, 30.0, 45.0, 60.0] {
                let atmo = makepad_hdri_engine::atmosphere::Atmosphere::new(makepad_hdri_engine::dir_from_az_el(180.0, el), &p.sky.atmosphere, &p.sky.sun_disc);
                let (sun, sky) = (atmo.sun_irradiance(), atmo.sky_irradiance());
                let zen = atmo.sky(vec3f(0.0, 1.0, 0.0));
                let away = atmo.sky(makepad_hdri_engine::dir_from_az_el(0.0, 2.0));
                let toward = atmo.sky(makepad_hdri_engine::dir_from_az_el(180.0, 2.0));
                println!(
                    "sun {el:>4} deg: sun {sun:?} {:.3} sky on a level surface {:.3} (sky / sun {:.3}); sky over the sun's {:.3}; zenith {:?} ({:.3}), horizon away {:?} ({:.3}), toward {:?} ({:.3})",
                    lum(sun), lum(sky), lum(sky) / lum(sun), lum(sky) / lum(sun) / (el.to_radians().sin()), zen, lum(zen), away, lum(away), toward, lum(toward)
                );
            }
        }
        "cost" => {
            // where a view's time goes, on one thread: every `step`-th texel of a view (`cost <dir> 1 <view> <step>`)
            // cast, then each part of its shading timed alone: the air's place, the windows' light and the bounce as
            // the shading reads them (`room_in`), the sun's, the occlusion taps, the air's beams and veil; and the
            // whole texel
            use makepad_hdri_engine::cathedral::light::{occlusion, sunlight};
            let name = args.get(3).cloned().unwrap_or_else(|| "pano_high".to_string());
            let step = args.get(4).and_then(|s| s.parse().ok()).unwrap_or(4usize);
            // only = <kind>: time only the texels whose centre ray hits that kind (nave.rs `Kind`, in its order)
            let only: Option<usize> = args.iter().find_map(|a| a.strip_prefix("only=")).and_then(|a| a.parse().ok());
            let (settings, light) = setup(6, Rolls::Field, &args[5.min(args.len())..]);
            let nave = Nave::new(&settings);
            let lit = Lighting::new(&nave, light, &|n, f| run_on(16, n, f));
            let Some((_, cam)) = views(6).into_iter().find(|v| v.0 == name) else { return };
            let (w, h) = cam.size();
            let (o, pix) = (cam.origin(), cam.pix());
            let mut t = [0.0f64; 7];
            let mut by_kind = [(0.0f64, 0usize); 16];
            let mut n = 0usize;
            let mut sink = 0.0f32;
            let mut i = 0usize;
            while i < w * h {
                let (col, row) = ((i % w) as f32 + 0.5, (i / w) as f32 + 0.5);
                let d = cam.dir(col, row);
                if let Some(k) = only {
                    let h = nave.cast(o, d, pix);
                    if h.t > 1.0e5 || h.kind as usize != k {
                        i += step;
                        continue;
                    }
                }
                let t0 = Instant::now();
                let hit = nave.cast(o, d, pix);
                let t1 = Instant::now();
                let place = Windows::place(&nave, hit.p + hit.n * 0.3);
                let t2 = Instant::now();
                let e = lit.windows.room_in(&nave, &lit.light, &lit.probes, place, hit.p, hit.n);
                let t3 = Instant::now();
                let s = sunlight(&nave, &lit, hit.p, hit.n, hit.t * pix, 0.0);
                let t4 = Instant::now();
                let a = occlusion(&nave, hit.p, hit.n);
                let t5 = Instant::now();
                let v = lit.air.as_ref().map_or(Vec3f::default(), |air| air.beams(&nave, &lit.light, o, d, hit.t) + air.veil(e, d, hit.t));
                let t6 = Instant::now();
                let x = texel(&nave, &lit, o, |dx, dy| cam.dir(col + dx, row + dy), pix);
                let t7 = Instant::now();
                sink += e.x + s.x + a + v.x + x.rgb.x;
                for (k, (p, q)) in [(t0, t1), (t1, t2), (t2, t3), (t3, t4), (t4, t5), (t5, t6), (t6, t7)].iter().enumerate() {
                    t[k] += q.duration_since(*p).as_secs_f64() * 1.0e6;
                }
                let kind = if hit.t > 1.0e5 { 15 } else { hit.kind as usize };
                by_kind[kind].0 += t7.duration_since(t6).as_secs_f64() * 1.0e6;
                by_kind[kind].1 += 1;
                n += 1;
                i += step;
            }
            let m = |k: usize| t[k] / n as f64;
            println!(
                "{name}, {n} texels: cast {:.2} us, place {:.2}, windows and bounce {:.2}, sun {:.2}, occlusion {:.2}, air {:.2}; whole texel {:.2} (checksum {sink:.2})",
                m(0),
                m(1),
                m(2),
                m(3),
                m(4),
                m(5),
                m(6)
            );
            // the whole texel by what its centre ray hit: the share of texels and of the time, and the mean
            for (k, (us, c)) in by_kind.iter().enumerate() {
                if *c > 0 {
                    println!("  kind {k:>2}: {:5.1} % of texels, {:5.1} % of the time, {:6.2} us a texel", 100.0 * *c as f64 / n as f64, 100.0 * us / t[6], us / *c as f64);
                }
            }
        }
        "glassmean" => {
            // each design's mean transmittance over its glass, read at each footprint on a 1 cm grid: the far picture
            // must let through what the near glass does
            let lum = |v: Vec3f| 0.2126 * v.x + 0.7152 * v.y + 0.0722 * v.z;
            for (design, (wname, win)) in Design::ALL.into_iter().flat_map(|d| [("lancet", Window::lancet(1.3, 1.5, 5.5, Head::Trefoil)), ("clerestory", clerestory_window())].map(|w| (d, w))) {
                let name = format!("{}_{wname}", design.name());
                let glass = Glazing::new(Palette::Designed(design), 17);
                let t0 = Instant::now();
                glass.designed(&win);
                println!("{name}: dealt in {:.1} ms on one thread", t0.elapsed().as_secs_f32() * 1e3);
                let (l, b, r, t) = win.extent();
                for foot in [0.003f32, 0.01, 0.02, 0.03, 0.045, 0.06, 0.1, 0.3, 0.6, 1.0, 2.0, 5.0] {
                    let (mut sum, mut n, mut over, mut opq, mut us) = (Vec3f::default(), 0usize, 0usize, 0.0f32, 0.0f64);
                    let (nx, ny) = (((r - l) / 0.01) as usize, ((t - b) / 0.01) as usize);
                    for j in 0..ny {
                        for i in 0..nx {
                            let (x, y) = (l + (i as f32 + 0.5) * 0.01, b + (j as f32 + 0.5) * 0.01);
                            let p = win.probe(x, y, 0.3);
                            if p.sd < 0.0 {
                                let t1 = Instant::now();
                                let g = pane(&win, &p.part, -p.sd, &glass, foot);
                                us += t1.elapsed().as_secs_f64() * 1.0e6;
                                sum += g.t;
                                opq += g.opaque;
                                n += 1;
                                over += (g.t.x > 1.0 || g.t.y > 1.0 || g.t.z > 1.0) as usize;
                            }
                        }
                    }
                    let m = sum / n.max(1) as f32;
                    println!(
                        "{name} foot {foot:>5}: mean {:.4} {:.4} {:.4} luminous {:.4}, lead and iron {:.3} ({n} points, {over} over 1), {:.2} us a lookup",
                        m.x,
                        m.y,
                        m.z,
                        lum(m),
                        opq / n.max(1) as f32,
                        us / n.max(1) as f64
                    );
                }
            }
        }
        other => {
            eprintln!("unknown mode {other}; one of: sheet, bay, ray, sky, glassmean");
            std::process::exit(2)
        }
    }
}
