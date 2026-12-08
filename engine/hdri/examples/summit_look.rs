//! The summit's look harness (lane SUMMIT): bakes a preset (the summit with the ruin by default) as the app's generated
//! map is baked (the meshes' pass laid over it), writes the map as .hdr and the 2:1 panorama and perspective views cut
//! from it, each `yaw,pitch,fov,width,height` (yaw an azimuth, 0 north, 90 east; pitch up; fov horizontal), tonemapped
//! as the preview at `ev` (the summit proof's sheets are this at -0.74: they scaled by 0.6 before the same ACES fit),
//! with the level card's sun and sky shares and the time the bake took.
//!
//!   cargo run --release -p makepad-hdri-engine --example summit_look -- "Summit with ruin" 4096 0 out/prefix 0,-10,95,960,600
//!
//! The speed study's switches (environment variables): SUMMIT_STEPS=1 bakes in `bake_generated_env_map`'s steps, each
//! timed (the mesh pass also in CPU seconds), the same map; SUMMIT_PREVIEW=1 adds the app's released preview passes
//! (the quick keeping pass, then the clean rest from its looks); SUMMIT_THREADS=n runs on n workers. Built with
//! `--features trace-counters`, the steps print the tracer's counters per kind of ray (trace_count.rs), what the rays
//! met per instance by size and distance, and with SUMMIT_TOP=1 the top-level hierarchy's shape and box overlap.
use makepad_draw::*;
use makepad_hdri_engine::{az_el_from_dir, dir_from_az_el, envmap, export, presets};
use makepad_render_material::ibl::{az_el_to_equirect_uv, EnvMap};

fn sample(map: &EnvMap, uv: [f32; 2]) -> [f32; 3] {
    let x = uv[0] * map.width as f32 - 0.5;
    let y = (uv[1] * map.height as f32 - 0.5).clamp(0.0, map.height as f32 - 1.0);
    let (x0, y0) = (x.floor(), y.floor());
    let (fx, fy) = (x - x0, y - y0);
    let at = |xx: f32, yy: f32| {
        let xi = (xx as i64).rem_euclid(map.width as i64) as usize;
        let yi = (yy as usize).min(map.height - 1);
        map.data[yi * map.width + xi]
    };
    let (a, b, c, d) = (at(x0, y0), at(x0 + 1.0, y0), at(x0, y0 + 1.0), at(x0 + 1.0, y0 + 1.0));
    [0, 1, 2].map(|k| (a[k] * (1.0 - fx) + b[k] * fx) * (1.0 - fy) + (c[k] * (1.0 - fx) + d[k] * fx) * fy)
}

fn run(n: usize, f: &(dyn Fn(usize) + Sync)) {
    // (SUMMIT_THREADS: as many workers as the app's pool lets a Background job have, to compare)
    let threads = std::env::var("SUMMIT_THREADS").ok().and_then(|t| t.parse().ok()).unwrap_or_else(|| std::thread::available_parallelism().map_or(8, |n| n.get()));
    let next = std::sync::atomic::AtomicUsize::new(0);
    std::thread::scope(|s| {
        for _ in 0..threads {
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

/// The process's CPU time so far (user and kernel, all threads), seconds: a measure of the work done that the other
/// processes on a loaded machine move less than the wall time (Windows only; 0 elsewhere).
fn cpu_seconds() -> f64 {
    #[cfg(windows)]
    {
        #[repr(C)]
        #[derive(Default, Clone, Copy)]
        struct FileTime {
            lo: u32,
            hi: u32,
        }
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn GetCurrentProcess() -> isize;
            fn GetProcessTimes(p: isize, c: *mut FileTime, e: *mut FileTime, k: *mut FileTime, u: *mut FileTime) -> i32;
        }
        let (mut c, mut e, mut k, mut u) = (FileTime::default(), FileTime::default(), FileTime::default(), FileTime::default());
        if unsafe { GetProcessTimes(GetCurrentProcess(), &mut c, &mut e, &mut k, &mut u) } != 0 {
            let t = |f: FileTime| ((f.hi as u64) << 32 | f.lo as u64) as f64 * 1.0e-7;
            return t(k) + t(u);
        }
    }
    0.0
}

/// The counters since the last reset, printed per kind, then reset.
fn counters(step: &str) {
    use makepad_hdri_engine::trace_count as tc;
    if !tc::ON {
        return;
    }
    let c = tc::read();
    println!("counters after {step}:");
    print!("  {:<11}", "kind");
    for w in tc::WHAT_NAMES {
        print!(" {:>13}", w);
    }
    println!();
    for (k, row) in c.iter().enumerate() {
        if row.iter().all(|&n| n == 0) {
            continue;
        }
        print!("  {:<11}", tc::KIND_NAMES[k]);
        for n in row {
            print!(" {:>13}", n);
        }
        println!();
    }
    for (name, s) in tc::phases() {
        println!("  phase {name}: {s:.2} s");
    }
    tc::reset();
}

/// `bake_generated_env_map`'s steps one by one, timed (the same calls in the same order: the same map).
fn stepped(params: &makepad_hdri_engine::HdriParams, width: usize) -> EnvMap {
    use makepad_hdri_engine::{mesh_pass::MeshQuality, Env, ImageSet};
    let t = std::time::Instant::now();
    let env = Env::new_for_width_par(params, &ImageSet::default(), width, &|| false, &run).expect("built");
    println!("step env (scene, sun maps, ground sky, clouds) {:.2} s", t.elapsed().as_secs_f32());
    counters("env");
    let scene = env.floor_model().and_then(|floor| floor.meshes()).cloned();
    if let Some(scene) = &scene {
        makepad_hdri_engine::trace_count::track_instances(scene.instances().len());
        #[cfg(feature = "trace-counters")]
        if std::env::var("SUMMIT_TOP").is_ok() {
            // (the summit's rock lies about 1.7 m under the eye: the bands round it, where the stones, plants and heap are)
            for (r, lo_y, hi_y) in [(3.0f32, -2.2f32, -1.2f32), (10.0, -2.6, -1.0), (10.0, -1.0, 0.5), (30.0, -4.0, 0.5)] {
                println!("{}", scene.top_stats(vec3f(-r, lo_y, -r), vec3f(r, hi_y, r), 200_000));
            }
            let mut sizes: Vec<f32> = (0..scene.instances().len()).map(|i| {
                let (a, b) = scene.instance_box(i);
                (b - a).length()
            }).collect();
            sizes.sort_by(|a, b| a.total_cmp(b));
            let q = |f: f32| sizes[((sizes.len() - 1) as f32 * f) as usize];
            println!("instance box diagonals: 10% {:.3} m, 50% {:.3} m, 90% {:.3} m, 99% {:.3} m, largest {:.1} m", q(0.1), q(0.5), q(0.9), q(0.99), q(1.0));
            let mut big: Vec<(usize, u64, f32)> = (0..scene.instances().len()).map(|i| {
                let (a, b) = scene.instance_box(i);
                (i, scene.prototypes()[scene.instances()[i].prototype as usize].triangles() as u64, (b - a).length())
            }).collect();
            big.sort_by(|a, b| b.1.cmp(&a.1));
            for (i, t, d) in big.iter().take(8) {
                let (a, b) = scene.instance_box(*i);
                println!("  instance {i}: {t} triangles, box {a:?}..{b:?} ({d:.1} m)");
            }
            let mut per_proto: std::collections::BTreeMap<u32, (u64, u64)> = Default::default();
            for inst in scene.instances() {
                let e = per_proto.entry(inst.prototype).or_default();
                e.0 += 1;
                e.1 += scene.prototypes()[inst.prototype as usize].triangles() as u64;
            }
            println!("prototypes used: {}; triangles over all instances {}", per_proto.len(), per_proto.values().map(|v| v.1).sum::<u64>());
        }
    }
    let t = std::time::Instant::now();
    let mut map = env.bake_par(width, run);
    println!("step bake_par {:.2} s", t.elapsed().as_secs_f32());
    counters("bake_par");
    if std::env::var("SUMMIT_PREVIEW").is_ok() {
        let t = std::time::Instant::now();
        let kept = env.mesh_layer_keeping(&map, MeshQuality::QUICK, &run, &|| false);
        println!("step preview quick keeping pass {:.2} s", t.elapsed().as_secs_f32());
        counters("quick");
        if let Some((_, looks, _)) = kept {
            let t = std::time::Instant::now();
            let rest = env.mesh_layer_rest(&map, &looks, &run, &|| false);
            println!("step preview clean rest from the looks {:.2} s", t.elapsed().as_secs_f32());
            counters("rest");
            drop(rest);
        }
    }
    if env.has_meshes() {
        let (t, cpu) = (std::time::Instant::now(), cpu_seconds());
        let layer = env.mesh_layer(&map, MeshQuality::CLEAN, &run, &|| false);
        println!("step mesh_layer CLEAN {:.2} s, {:.1} CPU s", t.elapsed().as_secs_f32(), cpu_seconds() - cpu);
        if let Some((layer, stats)) = layer {
            println!("  stats {stats:?}");
            layer.lay(&mut map.data);
        }
        counters("mesh_layer");
    }
    if let Some(scene) = &scene {
        seen(scene, width);
    }
    map
}

/// What the rays met, per instance (the marks: bit 0 the eye's looks, 1 key rays, 2 bounce rays, 3 key rays from a
/// bounce's hit, 4 mirrored looks), against each instance's size and distance: how many and how many triangles were
/// never met by any ray, and how many are smaller than a texel where they stand at 2048 and at 8192.
fn seen(scene: &makepad_hdri_engine::mesh_scene::MeshScene, width: usize) {
    let marks = makepad_hdri_engine::trace_count::marks();
    if marks.is_empty() {
        return;
    }
    let tris = |i: usize| scene.prototypes()[scene.instances()[i].prototype as usize].triangles() as u64;
    let texel = |w: f32| std::f32::consts::TAU / w;
    // (count, triangles) per row
    let mut rows: std::collections::BTreeMap<String, (u64, u64)> = Default::default();
    let mut add = |key: String, i: usize| {
        let e = rows.entry(key).or_default();
        e.0 += 1;
        e.1 += tris(i);
    };
    for (i, &m) in marks.iter().enumerate() {
        let (lo, hi) = scene.instance_box(i);
        let nearest = vec3f(0.0f32.clamp(lo.x, hi.x), 0.0f32.clamp(lo.y, hi.y), 0.0f32.clamp(lo.z, hi.z)).length().max(1.0e-3);
        let size = (hi - lo).length();
        let ang = size / nearest;
        let size_bin = if size < 0.05 { "a <5cm" } else if size < 0.2 { "b 5-20cm" } else if size < 1.0 { "c 20cm-1m" } else { "d >1m" };
        let dist_bin = if nearest < 2.0 { "a <2m" } else if nearest < 5.0 { "b 2-5m" } else if nearest < 10.0 { "c 5-10m" } else if nearest < 20.0 { "d 10-20m" } else { "e >20m" };
        let fate = if m & 1 != 0 { "seen" } else if m != 0 { "light only" } else { "never met" };
        add(format!("all | {fate}"), i);
        add(format!("size {size_bin} | {fate}"), i);
        add(format!("dist {dist_bin} | {fate}"), i);
        for (w, name) in [(2048.0, "2048"), (8192.0, "8192")] {
            if ang < texel(w) {
                add(format!("under a texel at {name} | {fate}"), i);
            }
        }
        for k in 0..5 {
            if m & (1 << k) != 0 {
                add(format!("met by {}", makepad_hdri_engine::trace_count::KIND_NAMES[k]), i);
            }
        }
    }
    println!("instances by what met them (at {width}): count, triangles");
    for (k, (n, t)) in rows {
        println!("  {k:<40} {n:>8} {t:>10}");
    }
}

fn main() {
    let mut args = std::env::args().skip(1);
    let name = args.next().unwrap_or_else(|| "Summit with ruin".to_string());
    let width: usize = args.next().and_then(|w| w.parse().ok()).unwrap_or(4096);
    let ev: f32 = args.next().and_then(|w| w.parse().ok()).unwrap_or(0.0);
    let prefix = args.next().unwrap_or_else(|| "summit".to_string());
    let views: Vec<Vec<f32>> = args.map(|v| v.split(',').map(|x| x.trim().parse::<f32>().expect("a number")).collect()).collect();
    let params = presets::preset(&name).unwrap_or_else(|| panic!("unknown preset {name}"));
    let started = std::time::Instant::now();
    // SUMMIT_STEPS=1: the bake in its steps (as `bake_generated_env_map` takes them, the keyless map left out), each
    // timed, and with `--features trace-counters` the tracer's counters per step; SUMMIT_PREVIEW=1 also: the app's
    // released preview at this width (the quick keeping pass, then the clean rest from its looks).
    let map = if std::env::var("SUMMIT_STEPS").is_ok() { stepped(&params, width) } else { envmap::bake_generated_env_map(&params, width, run).map };
    println!("baked {name} at {width} in {:.2} s", started.elapsed().as_secs_f32());
    let mut fnv = 0xcbf2_9ce4_8422_2325u64;
    for t in &map.data {
        for c in t {
            for b in c.to_bits().to_le_bytes() {
                fnv = (fnv ^ b as u64).wrapping_mul(0x100_0000_01b3);
            }
        }
    }
    println!("map fnv {fnv:016x}");
    // SUMMIT_RAW=1: the map's texels as they are (f32, little-endian, 4 a texel) beside the .hdr, to compare bit for bit
    if std::env::var("SUMMIT_RAW").is_ok() {
        let raw: Vec<u8> = map.data.iter().flat_map(|t| t.iter().flat_map(|c| c.to_le_bytes())).collect();
        std::fs::write(format!("{prefix}_map.f32"), raw).expect("written");
    }
    std::fs::write(format!("{prefix}_map.hdr"), export::encode_hdr(&map)).expect("written");
    // the level card's irradiance (the map's upper half, cosine-weighted), and the sun's share of it (texels over 50x
    // the sky's median)
    let (mut e, mut e_sun) = (0.0f64, 0.0f64);
    let lum = |c: [f32; 4]| 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
    let mut sky: Vec<f32> = map.data[..map.width * map.height / 2].iter().map(|c| lum(*c)).collect();
    sky.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let median = sky[sky.len() / 2];
    for j in 0..map.height / 2 {
        let el = std::f32::consts::FRAC_PI_2 * (1.0 - (j as f32 + 0.5) / (map.height as f32 / 2.0));
        let w = (el.sin() * el.cos()) as f64 * (std::f64::consts::TAU / map.width as f64) * (std::f64::consts::PI / map.height as f64);
        for i in 0..map.width {
            let l = lum(map.data[j * map.width + i]) as f64 * w;
            e += l;
            if lum(map.data[j * map.width + i]) > 50.0 * median {
                e_sun += l;
            }
        }
    }
    let card = (e / std::f64::consts::PI) as f32;
    println!("level white card {card:.3} (sun {:.3}, sky {:.3}, sun:sky {:.2}); views at ev {ev:.2}", e_sun / std::f64::consts::PI, (e - e_sun) / std::f64::consts::PI, e_sun / (e - e_sun).max(1e-9));
    let out = format!("{prefix}_360.png");
    std::fs::write(&out, export::encode_png(&map, ev).expect("a PNG")).expect("written");
    println!("wrote {out}");
    for (k, v) in views.iter().enumerate() {
        let (yaw, pitch, fov) = (v[0], v[1], v[2]);
        let (w, h) = (v.get(3).copied().unwrap_or(1600.0) as usize, v.get(4).copied().unwrap_or(900.0) as usize);
        let f = dir_from_az_el(yaw, pitch);
        let right = Vec3f::cross(f, vec3f(0.0, 1.0, 0.0)).normalize();
        let up = Vec3f::cross(right, f);
        let half = (0.5 * fov).to_radians().tan();
        let mut px = Vec::with_capacity(w * h);
        for j in 0..h {
            for i in 0..w {
                let x = ((i as f32 + 0.5) / w as f32 * 2.0 - 1.0) * half;
                let y = (1.0 - (j as f32 + 0.5) / h as f32 * 2.0) * half * h as f32 / w as f32;
                let d = (f + right * x + up * y).normalize();
                let (az, el) = az_el_from_dir(d);
                px.push(sample(&map, az_el_to_equirect_uv(az, el)));
            }
        }
        let rgba = export::tonemap_rgba(px.into_iter(), ev);
        let out = format!("{prefix}_v{k}.png");
        std::fs::write(&out, Cx::encode_rgba_as_png(w as u32, h as u32, &rgba).expect("a PNG")).expect("written");
        println!("wrote {out}");
    }
}
