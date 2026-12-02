//! The near buildings' look harness (plan hdri-buildings): the kit alone, from an eye over the street, as Radiance .hdr
//! pictures for judging beside the owner's references and real photographs, with the time a texel takes.
//!
//!   cargo build --release -p makepad-hdri-engine --example buildings_look
//!   buildings_look bake  <cache> <name> [preset=Clear noon] [elev=<deg>] [az=<deg>] [width=1024] [threads]
//!   buildings_look views <out_dir> [threads] [sky=<name>] [cache=<dir>] [eye=x,y,z] [<settings>] cam=yaw,pitch,fov,w,h
//!   buildings_look pano  <out_dir> [threads] [sky=..] [cache=..] [eye=..] [width=2048] [<settings>]
//!   buildings_look cost  <out_dir> [threads] [sky=..] [cache=..] [eye=..] [width=1024] [<settings>]
//!
//! `bake` writes a generator preset's outside without its sun (<cache>/outside_<name>.hdr) and the sun
//! (outside_<name>.sun), the files office_look reads with sky=<name>; elev and az set a manual sun. The other modes
//! read such a pair (sky=<name>, from cache=<dir>; an empty .sun is no sun) and draw the kit round the office's tower
//! (the open floor's 18 x 13 m) from `eye` (the street at y 0, x east, z south; by default 35 m up just inside the
//! tower's north face, so the tower itself is not seen). Settings (BuildingsParams): seed=, density=, height=,
//! district=mixed|old_town|downtown|business (business round the office's tower, mixed round the roof by default),
//! street=<m>, wear=, and env_eye=<m> (the height the outside's ground was drawn
//! from: 8.2 for the app's City at dusk, 1.6 by default), viewer=roof (the rooftop presets' roof in place of the
//! office's tower, the eye on it). A view is a pinhole (yaw 0 north, to the right
//! positive, pitch up); `cost` renders a panorama on one thread and prints the mean and 99th percentile time a texel,
//! all and where a building or the street was met. In `pano` and `cost` the street trees (the mesh carrier's) are drawn
//! over the panorama by the mesh pass, timed on their own (trees=0: none).
use makepad_draw::*;
use makepad_hdri_engine::buildings::{Buildings, KitSun, Viewer};
use makepad_hdri_engine::{envmap, export, mesh_pass, presets, BuildingsParams, Env, EnvSun};
use makepad_render_material::ibl::EnvMap;
use std::f32::consts::PI;
use std::time::Instant;

fn run_on(threads: usize, n: usize, f: &(dyn Fn(usize) + Sync)) {
    let next = std::sync::atomic::AtomicUsize::new(0);
    std::thread::scope(|s| {
        for _ in 0..threads.max(1) {
            s.spawn(|| loop {
                let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                if i >= n {
                    break;
                }
                f(i);
            });
        }
    });
}

/// An equirect read bilinearly along a direction (the engine's convention: north -z in the middle).
struct Sky {
    w: usize,
    h: usize,
    data: Vec<Vec3f>,
}

impl Sky {
    fn at(&self, d: Vec3f) -> Vec3f {
        let u = 0.5 + d.x.atan2(-d.z) / (2.0 * PI);
        let v = d.y.clamp(-1.0, 1.0).acos() / PI;
        let (x, y) = (u.rem_euclid(1.0) * self.w as f32 - 0.5, v * self.h as f32 - 0.5);
        let (x0, y0) = (x.floor(), y.floor());
        let (fx, fy) = (x - x0, y - y0);
        let at = |i: i32, j: i32| self.data[j.clamp(0, self.h as i32 - 1) as usize * self.w + i.rem_euclid(self.w as i32) as usize];
        let (i, j) = (x0 as i32, y0 as i32);
        (at(i, j) * (1.0 - fx) + at(i + 1, j) * fx) * (1.0 - fy) + (at(i, j + 1) * (1.0 - fx) + at(i + 1, j + 1) * fx) * fy
    }
}

fn arg<'a>(args: &'a [String], key: &str) -> Option<&'a str> {
    args.iter().find_map(|a| a.strip_prefix(key).and_then(|r| r.strip_prefix('=')))
}

fn vec_arg(s: &str) -> Vec3f {
    let v: Vec<f32> = s.split(',').map(|x| x.parse().unwrap()).collect();
    vec3f(v[0], v[1], v[2])
}

/// Writes `map` with its columns as they are (as office_look does: `encode_hdr` turns a map a quarter).
fn write(path: &std::path::Path, map: &EnvMap) {
    let (w, q) = (map.width, map.width / 4);
    let data = (0..map.height).flat_map(|y| (0..w).map(move |x| (y, x))).map(|(y, x)| map.data[y * w + (x + w - q) % w]).collect();
    export::write_atomic(path, &export::encode_hdr(&EnvMap { width: w, height: map.height, data })).unwrap();
}

#[derive(Clone, Copy)]
enum Camera {
    Pano { w: usize },
    View { yaw: f32, pitch: f32, fov: f32, w: usize, h: usize },
}

impl Camera {
    fn size(&self) -> (usize, usize) {
        match *self {
            Camera::Pano { w } => (w, w / 2),
            Camera::View { w, h, .. } => (w, h),
        }
    }

    fn pix(&self) -> f32 {
        match *self {
            Camera::Pano { w } => 2.0 * PI / w as f32,
            Camera::View { fov, w, .. } => 2.0 * (0.5 * fov.to_radians()).tan() / w as f32,
        }
    }

    fn dir(&self, col: f32, row: f32) -> Vec3f {
        match *self {
            Camera::Pano { w } => {
                let h = w / 2;
                let (phi, theta) = ((col / w as f32 - 0.5) * 2.0 * PI, (row / h as f32) * PI);
                vec3f(theta.sin() * phi.sin(), theta.cos(), -theta.sin() * phi.cos())
            }
            Camera::View { yaw, pitch, fov, w, h } => {
                let f = 0.5 * w as f32 / (0.5 * fov.to_radians()).tan();
                let d = vec3f((col - 0.5 * w as f32) / f, (0.5 * h as f32 - row) / f, 1.0).normalize();
                let (sp, cp) = pitch.to_radians().sin_cos();
                let (sy, cy) = yaw.to_radians().sin_cos();
                let (dy, dz) = (d.y * cp + d.z * sp, -d.y * sp + d.z * cp);
                let (x, z) = (d.x * cy + dz * sy, -d.x * sy + dz * cy);
                vec3f(x, dy, -z)
            }
        }
    }
}

/// Renders `cam` from `eye`: the map and each texel's time (µs) and whether the kit met it.
fn render(b: &Buildings, sky: &Sky, eye: Vec3f, cam: &Camera, threads: usize) -> (EnvMap, Vec<f32>, Vec<bool>) {
    let (w, h) = cam.size();
    let pix = cam.pix();
    let rows: Vec<std::sync::Mutex<Vec<(Vec3f, f32, bool)>>> = (0..h).map(|_| std::sync::Mutex::new(Vec::new())).collect();
    run_on(threads, h, &|j| {
        let mut row = Vec::with_capacity(w);
        for i in 0..w {
            let d = cam.dir(i as f32 + 0.5, j as f32 + 0.5);
            let t = Instant::now();
            let c = b.view(eye, d, pix, &|d| sky.at(d));
            let us = t.elapsed().as_secs_f32() * 1.0e6;
            let ground_t = if d.y < 0.0 { -eye.y / d.y } else { f32::INFINITY };
            // (the viewer's own building is not the kit's: a roof room draws its own roof)
            let met = match b.city.trace(eye, d, ground_t) {
                Some(h) => !b.city.is_viewer(h.part),
                None => ground_t.is_finite() && {
                    let p = eye + d * ground_t;
                    p.x * p.x + p.z * p.z < makepad_hdri_engine::buildings::REACH_M.powi(2)
                },
            };
            row.push((c, us, met));
        }
        *rows[j].lock().unwrap() = row;
    });
    let mut data = Vec::with_capacity(w * h);
    let (mut times, mut met) = (Vec::with_capacity(w * h), Vec::with_capacity(w * h));
    for r in rows {
        for (c, t, m) in r.into_inner().unwrap() {
            data.push([c.x, c.y, c.z, 1.0]);
            times.push(t);
            met.push(m);
        }
    }
    (EnvMap { width: w, height: h, data }, times, met)
}

fn stats(label: &str, times: &[f32]) {
    if times.is_empty() {
        return;
    }
    let mut t = times.to_vec();
    t.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let mean = t.iter().sum::<f32>() / t.len() as f32;
    let p = |q: f32| t[((t.len() - 1) as f32 * q) as usize];
    println!("{label}: {} texels, mean {mean:.2} us, p50 {:.2}, p99 {:.2}, max {:.1}", t.len(), p(0.5), p(0.99), p(1.0));
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mode = args.first().map(String::as_str).unwrap_or("views");
    if mode == "bake" {
        let cache = std::path::PathBuf::from(&args[1]);
        let name = &args[2];
        let rest = &args[3..];
        let threads: usize = rest.iter().find_map(|a| a.parse().ok()).unwrap_or(8);
        std::fs::create_dir_all(&cache).unwrap();
        let mut params = presets::preset(arg(rest, "preset").unwrap_or("Clear noon")).expect("a preset's name");
        if let (Some(e), Some(a)) = (arg(rest, "elev"), arg(rest, "az")) {
            params.sky.sun.mode = "manual".to_string();
            params.sky.sun.elevation_deg = e.parse().unwrap();
            params.sky.sun.azimuth_deg = a.parse().unwrap();
        }
        let width: usize = arg(rest, "width").and_then(|w| w.parse().ok()).unwrap_or(1024);
        let env = Env::new(&params);
        let map = env.bake_par(width, |n, f| run_on(threads, n, f));
        let sun = env.sun();
        let keyless = if sun.is_some() { env.bake_keyless_par(&map, |n, f| run_on(threads, n, f)).unwrap_or_else(|| map.clone()) } else { map };
        export::write_atomic(&cache.join(format!("outside_{name}.hdr")), &export::encode_hdr(&keyless)).unwrap();
        let text = sun.map_or(String::new(), |s| format!("{} {} {} {} {} {} {} {} {}", s.dir.x, s.dir.y, s.dir.z, s.radiance.x, s.radiance.y, s.radiance.z, s.cos_radius, s.facing, s.cos_cover));
        std::fs::write(cache.join(format!("outside_{name}.sun")), &text).unwrap();
        println!("baked {name}: sun {text}");
        return;
    }
    let dir = std::path::PathBuf::from(args.get(1).cloned().unwrap_or_else(|| ".".to_string()));
    std::fs::create_dir_all(&dir).unwrap();
    let threads: usize = args.get(2).and_then(|t| t.parse().ok()).unwrap_or(8);
    let rest = &args[3.min(args.len())..];
    let cache = arg(rest, "cache").map(std::path::PathBuf::from).unwrap_or_else(|| std::env::temp_dir().join("hdri-buildings-run/cache"));
    let sky_name = arg(rest, "sky").unwrap_or("day");
    let (map, _) = envmap::load_env_map(&cache.join(format!("outside_{sky_name}.hdr")), false).expect("the outside's map (bake it first)");
    let text = std::fs::read_to_string(cache.join(format!("outside_{sky_name}.sun"))).unwrap_or_default();
    let v: Vec<f32> = text.split_whitespace().filter_map(|x| x.parse().ok()).collect();
    let sun: Option<EnvSun> = (v.len() == 9).then(|| EnvSun { dir: vec3f(v[0], v[1], v[2]), radiance: vec3f(v[3], v[4], v[5]), cos_radius: v[6], facing: v[7], cos_cover: v[8] });
    let sky = Sky { w: map.width, h: map.height, data: map.data.iter().map(|c| vec3f(c[0], c[1], c[2])).collect() };
    let num = |key: &str| arg(rest, key).and_then(|v| v.parse::<f32>().ok());
    let on_roof = arg(rest, "viewer") == Some("roof");
    let mut p = BuildingsParams::default();
    if !on_roof {
        p.district = "business".to_string();
    }
    p.seed = num("seed").map_or(p.seed, |s| s as u32);
    p.density = num("density").unwrap_or(p.density);
    p.height = num("height").unwrap_or(p.height);
    p.street_width_m = num("street").unwrap_or(p.street_width_m);
    p.wear = num("wear").unwrap_or(p.wear);
    if let Some(d) = arg(rest, "district") {
        p.district = d.to_string();
    }
    // the settings as a preset file holds them: written, read back and clamped
    let mut hp = makepad_hdri_engine::HdriParams::default();
    hp.buildings = Some(p.clone());
    let back = makepad_hdri_engine::HdriParams::from_json(&hp.to_json()).expect("the settings read back");
    let p = back.buildings.clone().expect("the block read back");
    println!("settings (round-tripped): {p:?}");
    // the office's tower: the open floor's 18 x 13 m with its walls, 11 storeys and a few more; its glass looks north:
    // the foreground reaches furthest that way. viewer=roof: the rooftop presets' roof, 40 x 40 m inside a parapet
    // 1.1 m high, 40 m over the street, the eye on it (by default 1.6 m up, 4 m east and 8 m south of its middle, as
    // the presets' camera), looking every way
    let viewer = if on_roof {
        Viewer { lo: (-20.0, 0.0), hi: (20.0, 40.0), top: 41.1, facing: (0.0, 0.0), parapet: 1.1, eye: 41.6, eye_on_roof: true }
    } else {
        Viewer { lo: (-9.5, 0.0), hi: (9.5, 17.0), top: 4.2 + 14.0 * 3.3 + 1.5, facing: (0.0, -1.0), parapet: 1.5, eye: 38.8, eye_on_roof: false }
    };
    let kit_sun = sun.map(|s| KitSun { dir: s.dir.normalize(), radiance: s.radiance, cos_radius: s.cos_radius });
    let eye = arg(rest, "eye").map(vec_arg).unwrap_or(if on_roof { vec3f(4.0, 41.6, 28.0) } else { vec3f(0.0, 35.0, 1.0) });
    let t = Instant::now();
    let b = Buildings::new(&p, Some(viewer), kit_sun, num("env_eye").unwrap_or(1.6), &|d| sky.at(d));
    let with_trees = matches!(mode, "pano" | "cost") && arg(rest, "trees") != Some("0");
    let b = if with_trees {
        let t = Instant::now();
        let b = b.with_trees(eye, &|n, f| run_on(threads, n, f), &|| false);
        println!("trees: {} in pits, their scene, sun maps and ground sky in {:.1} ms", b.city.trees.len(), t.elapsed().as_secs_f32() * 1.0e3);
        b
    } else {
        b
    };
    println!("kit built in {:.1} ms: {} parts, {} buildings ({} in the foreground, drawn in full), mean height {:.1} m, tallest {:.1} m, evening {:.2}", t.elapsed().as_secs_f32() * 1.0e3, b.city.parts.len(), b.city.styles.len(), b.city.detailed(), b.city.mean_h, b.city.top, b.lamps.night);
    for (i, t) in b.interiors.templates.iter().enumerate() {
        println!("  office template {i}: {}", t.summary());
    }
    match mode {
        "views" => {
            // cam=yaw,pitch,fov,w,h: a pinhole (named "cam")
            if let Some(c) = arg(rest, "cam") {
                let v: Vec<f32> = c.split(',').map(|x| x.parse().unwrap()).collect();
                let (name, cam) = ("cam", Camera::View { yaw: v[0], pitch: v[1], fov: v[2], w: v[3] as usize, h: v[4] as usize });
                let t = Instant::now();
                let (map, times, _) = render(&b, &sky, eye, &cam, threads);
                println!("view {name}: {:.2} s", t.elapsed().as_secs_f32());
                stats("  each texel", &times);
                write(&dir.join(format!("view_{name}.hdr")), &map);
            }
        }
        "pano" | "cost" => {
            let w: usize = arg(rest, "width").and_then(|w| w.parse().ok()).unwrap_or(if mode == "pano" { 2048 } else { 1024 });
            let cam = Camera::Pano { w };
            let t = Instant::now();
            let n = if mode == "cost" { 1 } else { threads };
            let (mut map, times, met) = render(&b, &sky, eye, &cam, n);
            println!("{mode} {w}: {:.2} s on {} threads", t.elapsed().as_secs_f32(), n);
            stats("  every texel", &times);
            let on: Vec<f32> = times.iter().zip(&met).filter(|(_, &m)| m).map(|(t, _)| *t).collect();
            println!("  the kit covers {:.1} % of the texels", 100.0 * on.len() as f32 / times.len() as f32);
            stats("  texels the kit covers", &on);
            if with_trees {
                let t = Instant::now();
                if let Some((layer, st)) = b.trees_layer(&map, 0.0, mesh_pass::MeshQuality::CLEAN, &|_| false, &|k, f| run_on(n, k, f), &|| false) {
                    layer.lay(&mut map.data);
                    let s = t.elapsed().as_secs_f32();
                    println!("  trees (the mesh pass): {s:.2} s on {n} threads, {} texels traced ({} covered), {} looks, {} key and {} sky rays; {:.2} us a texel of the map, {:.1} us a texel traced", st.texels, st.covered, st.looks, st.key_rays, st.sky_rays, s * 1.0e6 / times.len() as f32, s * 1.0e6 / st.texels.max(1) as f32);
                }
            }
            write(&dir.join(format!("{mode}.hdr")), &map);
        }
        _ => {
            eprintln!("modes: bake, views, pano, cost");
            std::process::exit(2);
        }
    }
}
