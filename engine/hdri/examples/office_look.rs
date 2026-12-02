//! The office's look harness (plan hdri-office): writes Radiance .hdr pictures of an office for judging beside the
//! owner's scenes, with the lookups' timings.
//!
//!   cargo build --release -p makepad-hdri-engine --example office_look
//!   office_look views <out_dir> [threads] [seed=N] [sky=overcast|sun|<name>] [lux=8000] [street=off] [only=<terms>]
//!                     [view ...]
//!   office_look pano  <out_dir> [threads] [seed=N] [sky=..] [width=2048] [eye=<x>,<y>,<z>] [only=..]
//!   office_look cost  <out_dir> [threads] [seed=N] [sky=..] [width=1024] [only=..]
//!   office_look truth <out_dir> [threads] [seed=N] [sky=..] [width=512] [spp=256] [eye=..] [only=..]
//!
//! The seed picks the kind (seed % 3: open floor, cubicles, bench desks). Views are pinholes 960 x 540 (yaw 0 looks
//! north, at the windows; positive yaw to the right; pitch up), named in `views()` after the owner's renders they
//! are judged beside. A panorama is a 2:1 map from the kind's standing eye (1.6 m). Both print the wall time and
//! each texel's time on its thread. Cost renders a panorama on one thread and prints the mean and 99th percentile
//! time a texel, all and by what the centre ray met (shell, furniture, window, panel), then on all threads. Truth
//! renders a panorama by brute-force paths (`Light::truth`) beside the fast one at the same width, for diagnosing
//! the levels.
//!
//! The outside is the generator's own: "Overcast", or (sky=sun) a clear sky with the sun 24 degrees up in the
//! north-north-west, shining in through the windows; or any map the app exported (sky=<name> reads
//! <cache>/outside_<name>.hdr and its .sun, which may be empty: the app's City at dusk with its GPU skyline strip in it,
//! a view the harness cannot draw itself), with lux= the horizontal illuminance it stands for. street=off leaves out
//! the street in front of the windows (its trees and facade stand at ground level; an office high up looks over
//! them). `only=` keeps some terms of the light (panels, windows, sun, bounce, ao, shadow, edges, mirror; "-name"
//! leaves one out).
//!
//! Every mode takes size=<x>,<y>,<z>, the room's size (m; one layout places everything from it and the seed), and
//! the room's lights (mod.rs `Lights`, each kind's own by default): fitting=panels|troffers|battens, spacing=<m>,
//! nits=<a panel's face, cd/m2>, off=<share dark>, kelvin=<K>, lamp_rgb=<r>,<g>,<b> (their colour beside it),
//! dim=<all the lamps' factor>, strip=<the LED strip's face, cd/m2> and strip_rgb=<r>,<g>,<b>; the finishes (mod.rs
//! `Finish`, the open floor's after Ofis): floor=carpet|tile|planks|concrete|checker|raised, floor_rgb=<r>,<g>,<b>,
//! floor_rgb2= (a checker's second), cell=<m>, frame_rgb= and frame_w=<m> (the glazed partitions' frames), shell_rgb=
//! (the moulded chairs), wall_rgb= and ceiling_rgb= (the paint), desk_rgb= (the desks' laminate); blinds=<share of every window's glass down> or blinds=seed (each its own;
//! the server room's are shut by default), blackout=1|0 (blackout blinds, passing no light: the server room's by
//! default).
//!
//! buildings=<seed> stands the near buildings (buildings/mod.rs) round the office's tower in place of the street, the
//! room on storey=<n> (11 by default), env_eye=<m> the height the outside's ground was drawn from (8.2 for the app's
//! City at dusk).
//!
//! kind=server builds the server room instead of the seed's office kind, with its racks' status lights (mod.rs
//! `Racks`): leds=<a server's lights>, dark=<share of servers dark>, lit=<share of a lit one's>, blink=<share of the
//! lit>, time=<s>, led<i>_rgb=<r>,<g>,<b> (colour i of six, as given: its luminance is its lights' brightness against the others'),
//! mix=<six shares; one left out is 0>, led_nits=<cd/m2>, and their coats: coat=<r>,<g>,<b> and coat2= (albedo),
//! rows2=<share of rows in the second>, odd=<share of racks in a row of the other>. Its views are placed from the rows
//! the seed laid out.
use makepad_draw::*;
use makepad_hdri_engine::office::outside::lum;
use makepad_hdri_engine::office::{Fitting, Floor, Kind, Office, Only, Outside, Racks, Settings};
use makepad_hdri_engine::buildings::{Buildings, KitSun, Viewer};
use makepad_hdri_engine::{envmap, export, presets, BuildingsParams, Env, EnvSun};
use makepad_render_material::ibl::EnvMap;
use std::f32::consts::PI;
use std::time::Instant;

/// A thread's own clock: the CPU cycles it has run (Windows counts them per thread, so a texel's time leaves out the
/// time other programs held the core; the machine is shared). Elsewhere the wall clock.
#[cfg(windows)]
mod clock {
    extern "system" {
        fn GetCurrentThread() -> isize;
        fn QueryThreadCycleTime(thread: isize, cycles: *mut u64) -> i32;
    }

    pub fn now() -> u64 {
        let mut c = 0u64;
        unsafe { QueryThreadCycleTime(GetCurrentThread(), &mut c) };
        c
    }

    /// Cycles a microsecond: the time-stamp counter (which the thread cycles count in) against the wall clock.
    pub fn per_us() -> f64 {
        let (t, c) = (std::time::Instant::now(), unsafe { core::arch::x86_64::_rdtsc() });
        while t.elapsed().as_millis() < 100 {}
        (unsafe { core::arch::x86_64::_rdtsc() } - c) as f64 / (t.elapsed().as_secs_f64() * 1.0e6)
    }
}

#[cfg(not(windows))]
mod clock {
    use std::sync::OnceLock;
    static START: OnceLock<std::time::Instant> = OnceLock::new();

    pub fn now() -> u64 {
        START.get_or_init(std::time::Instant::now).elapsed().as_nanos() as u64
    }

    pub fn per_us() -> f64 {
        1.0e3
    }
}

/// The thread cycles `run_on`'s workers have run, all of them together.
static WORKED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Calls f(i) for every i in 0..n on `threads` threads, each taking the next i.
fn run_on(threads: usize, n: usize, f: &(dyn Fn(usize) + Sync)) {
    let next = std::sync::atomic::AtomicUsize::new(0);
    std::thread::scope(|s| {
        for _ in 0..threads.max(1) {
            s.spawn(|| {
                let t = clock::now();
                loop {
                    let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    if i >= n {
                        break;
                    }
                    f(i);
                }
                WORKED.fetch_add(clock::now() - t, std::sync::atomic::Ordering::Relaxed);
            });
        }
    });
}

/// The outside for `sky`: the generator's map without its key at 1024, the key, and the unit; the street in front of
/// the windows or none. The bake is kept in `cache` (outside_<sky>.hdr and .sun) and read back on later runs; a map of
/// another name is read from there only.
fn outside(sky: &str, lux: f32, threads: usize, cache: &std::path::Path, size: Vec3f, street: bool) -> Outside {
    let (map_path, sun_path) = (cache.join(format!("outside_{sky}.hdr")), cache.join(format!("outside_{sky}.sun")));
    let t = Instant::now();
    let (keyless, sun) = match (envmap::load_env_map(&map_path, false), std::fs::read_to_string(&sun_path)) {
        (Ok((map, _)), Ok(text)) => {
            let v: Vec<f32> = text.split_whitespace().filter_map(|x| x.parse().ok()).collect();
            let sun = (v.len() == 9).then(|| EnvSun { dir: vec3f(v[0], v[1], v[2]), radiance: vec3f(v[3], v[4], v[5]), cos_radius: v[6], facing: v[7], cos_cover: v[8] });
            (map, sun)
        }
        _ if sky != "sun" && sky != "overcast" => {
            panic!("no {} and {} to read: only overcast and sun are baked here", map_path.display(), sun_path.display())
        }
        _ => {
            let mut params = presets::preset(if sky == "sun" { "Clear noon" } else { "Overcast" }).unwrap();
            if sky == "sun" {
                params.sky.sun.mode = "manual".to_string();
                params.sky.sun.elevation_deg = 24.0;
                params.sky.sun.azimuth_deg = 340.0;
            }
            let env = Env::new(&params);
            let map = env.bake_par(1024, |n, f| run_on(threads, n, f));
            let sun = if sky == "sun" { env.sun() } else { None };
            let keyless = if sun.is_some() { env.bake_keyless_par(&map, |n, f| run_on(threads, n, f)).unwrap_or_else(|| map.clone()) } else { map };
            export::write_atomic(&map_path, &export::encode_hdr(&keyless)).unwrap();
            let text = sun.map_or(String::new(), |s| {
                format!("{} {} {} {} {} {} {} {} {}", s.dir.x, s.dir.y, s.dir.z, s.radiance.x, s.radiance.y, s.radiance.z, s.cos_radius, s.facing, s.cos_cover)
            });
            std::fs::write(&sun_path, text).unwrap();
            (keyless, sun)
        }
    };
    let out = Outside::new(&keyless, sun, lux, street.then_some(7), size.x, vec3f(0.5 * size.x, 1.6, 0.0));
    println!("outside {sky}: {:.2} s; per cd/m2 {:.4e}; sun {:?}", t.elapsed().as_secs_f32(), out.per_nit, out.sun.map(|s| (s.dir, s.radiance)));
    out
}

/// A camera: an eye and a way to turn a texel into a direction.
#[derive(Clone, Copy)]
enum Camera {
    /// A 2:1 equirect, `w` wide.
    Pano { eye: Vec3f, w: usize },
    /// A pinhole the reference rig's way: yaw, pitch, horizontal field of view (degrees), size.
    View { eye: Vec3f, yaw: f32, pitch: f32, fov: f32, w: usize, h: usize },
}

impl Camera {
    fn size(&self) -> (usize, usize) {
        match *self {
            Camera::Pano { w, .. } => (w, w / 2),
            Camera::View { w, h, .. } => (w, h),
        }
    }

    fn eye(&self) -> Vec3f {
        match *self {
            Camera::Pano { eye, .. } | Camera::View { eye, .. } => eye,
        }
    }

    /// Radians a texel spans.
    fn pix(&self) -> f32 {
        match *self {
            Camera::Pano { w, .. } => 2.0 * PI / w as f32,
            Camera::View { fov, w, .. } => 2.0 * (0.5 * fov.to_radians()).tan() / w as f32,
        }
    }

    /// The direction through (col, row), texel units from the top left corner.
    fn dir(&self, col: f32, row: f32) -> Vec3f {
        match *self {
            Camera::Pano { w, .. } => {
                let h = w / 2;
                let (phi, theta) = ((col / w as f32 - 0.5) * 2.0 * PI, (row / h as f32) * PI);
                vec3f(theta.sin() * phi.sin(), theta.cos(), -theta.sin() * phi.cos())
            }
            Camera::View { yaw, pitch, fov, w, h, .. } => {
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

    /// The texel's centre and four directions on a rotated grid inside it.
    fn rays(&self, i: usize, j: usize) -> (Vec3f, [Vec3f; 4]) {
        let (x, y) = (i as f32 + 0.5, j as f32 + 0.5);
        let sub = [(0.125, 0.375), (-0.375, 0.125), (-0.125, -0.375), (0.375, -0.125)].map(|(a, b)| self.dir(x + a, y + b));
        (self.dir(x, y), sub)
    }
}

/// A kind's views, each named after the owner's render of the same kind it is judged beside (the same height, field
/// of view and pitch, framing the same kind of thing), and its panorama's eye.
fn views(kind: Kind) -> (Vec<(&'static str, Camera)>, Vec3f) {
    let v = |eye: Vec3f, yaw: f32, pitch: f32, fov: f32| Camera::View { eye, yaw, pitch, fov, w: 960, h: 540 };
    match kind {
        Kind::Open => (
            vec![
                // in the café by the glass, along it, as his v1 stands in his
                ("ofis_v1_author_Camera", v(vec3f(17.2, 1.6, 4.8), -97.0, -4.0, 60.0)),
                ("ofis_v2_author_Camera001", v(vec3f(5.2, 1.45, 6.4), 165.0, -3.0, 65.5)),
                ("ofis_v3_author_Camera002", v(vec3f(17.2, 1.6, 8.5), -92.0, -2.0, 60.0)),
                // from the café's corner by the glass over its tables to the meeting rooms' doors, as his v4
                ("ofis_v4_author_Camera003", v(vec3f(16.5, 1.6, 1.6), 235.0, -4.0, 65.5)),
                // (no render of his: the curtain wall from the room, for the view out)
                ("open_glass", v(vec3f(9.0, 1.6, 7.0), 0.0, 0.0, 80.0)),
            ],
            vec3f(13.4, 1.6, 3.9),
        ),
        Kind::Cubicles => (
            vec![
                ("oficina_v2_stand_cluster", v(vec3f(1.0, 1.6, 6.0), 60.0, -8.0, 75.0)),
                ("oficina_v3_seated_desks", v(vec3f(1.2, 1.2, 5.2), 70.0, 2.0, 80.0)),
                // from the aisle by a cluster's end: the cubicles at the left, the double door about 4.6 m off at the right
                ("oficina_v4_stand_door", v(vec3f(3.6, 1.6, 4.8), 94.0, 0.0, 80.0)),
            ],
            vec3f(1.6, 1.6, 5.6),
        ),
        Kind::Server => (Vec::new(), vec3f(9.0, 1.6, 6.5)),
        Kind::Bench => (
            vec![
                ("office_v1_author_Camera001", v(vec3f(11.0, 1.51, 5.0), -80.0, -6.0, 60.0)),
                ("office_v2_stand_desks_from_east", v(vec3f(10.0, 1.6, 2.0), -110.0, -8.0, 75.0)),
                ("office_v4_stand_shelves", v(vec3f(5.0, 1.6, 5.6), -90.0, -5.0, 70.0)),
            ],
            vec3f(6.5, 1.6, 6.3),
        ),
    }
}

/// The server room's views, from its rows as the seed laid them out (read off the lamps its racks' faces give): down
/// the first cold aisle from its west end, across the room from the south-west corner, close to a row's doors, and
/// from an aisle's east end toward the glass; its panorama's eye in the first cold aisle.
fn server_views(office: &Office) -> (Vec<(&'static str, Camera)>, Vec3f) {
    let faces: Vec<_> = office.scene.panels.iter().filter(|p| p.normal.y.abs() < 0.5 && p.half.y > 0.5).collect();
    let fronts = |sz: f32| faces.iter().filter(|p| p.normal.z * sz > 0.5).map(|p| p.center.z).fold(f32::INFINITY, f32::min);
    let (a, b) = (fronts(1.0), faces.iter().filter(|p| p.normal.z < -0.5 && p.center.z > fronts(1.0)).map(|p| p.center.z).fold(f32::INFINITY, f32::min));
    let mid = 0.5 * (a + b);
    let (x0, x1) = faces.iter().fold((f32::INFINITY, f32::NEG_INFINITY), |(lo, hi), p| (lo.min(p.center.x - p.half.x), hi.max(p.center.x + p.half.x)));
    let s = office.scene.size;
    let v = |eye: Vec3f, yaw: f32, pitch: f32, fov: f32| Camera::View { eye, yaw, pitch, fov, w: 960, h: 540 };
    (
        vec![
            ("server_cold_aisle", v(vec3f(x0 - 0.3, 1.6, mid), 90.0, -3.0, 65.0)),
            ("server_room_corner", v(vec3f(0.6, 1.6, s.z - 0.6), 40.0, -6.0, 80.0)),
            ("server_doors_close", v(vec3f(x0 + 1.2, 1.4, mid - 0.3), 140.0, -5.0, 60.0)),
            ("server_to_glass", v(vec3f(x1 + 0.3, 1.6, mid), -60.0, 0.0, 80.0)),
            // as the dark server room's photograph (the run's references: 22 mm on APS-C, 54 degrees across, at about
            // 1.5 m): standing by one row's doors, the other row's receding at the left, the aisle's floor at the right
            ("server_dark_photo", v(vec3f(x0 + 0.9, 1.5, b - 0.3), 62.0, -8.0, 53.7)),
        ],
        vec3f(x0 + 2.5, 1.6, mid),
    )
}

/// Renders `cam` on `threads` threads: the map, each texel's time on its thread (µs), what each centre ray met, the
/// share of texels on edges.
fn render(office: &Office, cam: &Camera, threads: usize) -> (EnvMap, Vec<f32>, Vec<u8>, f32) {
    let (w, h) = cam.size();
    let rows: Vec<std::sync::Mutex<Vec<(Vec3f, f32, u8, bool)>>> = (0..h).map(|_| std::sync::Mutex::new(Vec::new())).collect();
    let (eye, pix) = (cam.eye(), cam.pix());
    let per_us = clock::per_us() as f32;
    run_on(threads, h, &|j| {
        let mut row = Vec::with_capacity(w);
        for i in 0..w {
            let (d, sub) = cam.rays(i, j);
            let t = clock::now();
            let tx = office.texel(eye, d, &sub, pix);
            row.push((tx.rgb, (clock::now() - t) as f32 / per_us, tx.kind, tx.edge));
        }
        *rows[j].lock().unwrap() = row;
    });
    let mut data = Vec::with_capacity(w * h);
    let (mut times, mut kinds, mut edges) = (Vec::with_capacity(w * h), Vec::with_capacity(w * h), 0usize);
    for r in rows {
        for (c, t, k, e) in r.into_inner().unwrap() {
            data.push([c.x, c.y, c.z, 1.0]);
            times.push(t);
            kinds.push(k);
            edges += e as usize;
        }
    }
    (EnvMap { width: w, height: h, data }, times, kinds, edges as f32 / (w * h) as f32)
}

/// Writes `map` as a .hdr whose columns are the map's own. `encode_hdr` turns an engine map a quarter into the
/// file's convention (file column x is engine column x + w/4), so the map is handed to it turned the other way:
/// a pinhole view comes out whole, and a panorama's middle column looks north as the references' do.
fn write(dir: &std::path::Path, name: &str, map: &EnvMap) {
    let path = dir.join(format!("{name}.hdr"));
    let (w, q) = (map.width, map.width / 4);
    let data = (0..map.height).flat_map(|y| (0..w).map(move |x| (y, x))).map(|(y, x)| map.data[y * w + (x + w - q) % w]).collect();
    let turned = EnvMap { width: w, height: map.height, data };
    export::write_atomic(&path, &export::encode_hdr(&turned)).unwrap_or_else(|e| {
        eprintln!("{e}");
        std::process::exit(1)
    });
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

fn arg<'a>(args: &'a [String], key: &str) -> Option<&'a str> {
    args.iter().find_map(|a| a.strip_prefix(key).and_then(|r| r.strip_prefix('=')))
}

fn vec_arg(s: &str) -> Vec3f {
    let v: Vec<f32> = s.split(',').map(|x| x.parse().unwrap()).collect();
    vec3f(v[0], v[1], v[2])
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mode = args.first().map(String::as_str).unwrap_or("views");
    let dir = std::path::PathBuf::from(args.get(1).cloned().unwrap_or_else(|| ".".to_string()));
    std::fs::create_dir_all(&dir).unwrap();
    let threads: usize = args.get(2).and_then(|t| t.parse().ok()).unwrap_or(8);
    let rest = &args[3.min(args.len())..];
    let sky = arg(rest, "sky").unwrap_or("overcast");
    let cache = arg(rest, "cache").map(std::path::PathBuf::from).unwrap_or_else(|| std::env::temp_dir().join("hdri-office-run/stage0"));
    let seed: u32 = arg(rest, "seed").and_then(|s| s.parse().ok()).unwrap_or(0);
    let kind = if arg(rest, "kind") == Some("server") { Kind::Server } else { Kind::of(seed) };
    // a dull overcast's 8 000 lux by default: the view out then stands about a stop over the walls, as in the real
    // offices measured for the plan (+0.4..+1.2 st), where 15 000 lux put it 2-3 stops over
    let lux: f32 = arg(rest, "lux").and_then(|s| s.parse().ok()).unwrap_or(8000.0);
    // size=<x>,<y>,<z>: the room's size (m), the kind's own by default; the views stay where the kind's own size has them
    let size = arg(rest, "size").map(vec_arg).unwrap_or(kind.size());
    // (with buildings= the kit stands in the street's place: no street is built, so the window's blur is worked out
    // once, over the kit)
    let near = arg(rest, "buildings").is_some();
    let out = outside(sky, lux, threads, &cache, size, !near && arg(rest, "street") != Some("off"));
    // buildings=<seed>: the near buildings round the office's tower (buildings/mod.rs), the room on storey= (11 by
    // default: its floor 4.2 m and 3.3 a storey over the street); env_eye= the height the outside's ground was drawn from
    let out = match arg(rest, "buildings").and_then(|s| s.parse::<u32>().ok()) {
        Some(seed) => {
            let storey: f32 = arg(rest, "storey").and_then(|s| s.parse().ok()).unwrap_or(11.0);
            let floor = 4.2 + (storey - 1.0).max(0.0) * 3.3;
            // (round the office a business district unless district= says otherwise: the owner's rule)
            let mut p = BuildingsParams { seed, district: "business".to_string(), ..BuildingsParams::default() };
            if let Some(d) = arg(rest, "district") {
                p.district = d.to_string();
            }
            let viewer = Viewer { lo: (-0.5 * size.x - 0.5, 0.0), hi: (0.5 * size.x + 0.5, size.z + 4.0), top: floor + 4.0 * 3.3 + 1.5, facing: (0.0, -1.0), parapet: 1.5, eye: floor + 1.6, eye_on_roof: false };
            let sun = out.sun.map(|s| KitSun { dir: s.dir, radiance: s.radiance, cos_radius: s.cos_radius });
            let env_eye = arg(rest, "env_eye").and_then(|s| s.parse().ok()).unwrap_or(1.6);
            let t = Instant::now();
            let kit = Buildings::new(&p, Some(viewer), sun, env_eye, &|d| out.sky(d));
            let built = t.elapsed().as_secs_f64();
            let out = out.with_buildings(kit, vec3f(-0.5 * size.x, floor, 0.0), vec3f(0.5 * size.x, 1.6, 0.0));
            println!("buildings: kit built in {:.1} ms, the window's blur over it in {:.2} s (one thread)", built * 1.0e3, t.elapsed().as_secs_f64() - built);
            out
        }
        None => out,
    };
    let mut s = Settings::new(kind, seed, out.per_nit);
    s.size = size;
    if let Some(o) = arg(rest, "only") {
        s.only = Only::parse(o);
    }
    // the lights' settings: fitting=panels|troffers|battens spacing= nits= off= kelvin= dim= strip= strip_rgb=r,g,b
    let num = |key: &str| arg(rest, key).and_then(|v| v.parse::<f32>().ok());
    let l = &mut s.lights;
    match arg(rest, "fitting") {
        Some("panels") => l.fitting = Fitting::Panels,
        Some("troffers") => l.fitting = Fitting::Troffers,
        Some("battens") => l.fitting = Fitting::Battens,
        _ => {}
    }
    l.spacing = num("spacing").unwrap_or(l.spacing);
    l.nits = num("nits").unwrap_or(l.nits);
    l.off = num("off").unwrap_or(l.off);
    l.kelvin = num("kelvin").unwrap_or(l.kelvin);
    l.color = arg(rest, "lamp_rgb").map_or(l.color, vec_arg);
    l.dim = num("dim").unwrap_or(l.dim);
    l.strip = num("strip").unwrap_or(l.strip);
    if let Some(c) = arg(rest, "strip_rgb") {
        let c = vec_arg(c);
        l.strip_color = c / lum(c).max(1.0e-6);
    }
    // blinds=<share of each window's glass down, 0 up, 1 shut> or blinds=seed (each window its own)
    match arg(rest, "blinds") {
        Some("seed") => s.blinds = None,
        Some(v) => s.blinds = v.parse().ok(),
        None => {}
    }
    // blackout=1|0 (or true|false): blackout blinds (the server room's) or roller blinds
    match arg(rest, "blackout") {
        Some("1" | "true") => s.blackout = true,
        Some("0" | "false") => s.blackout = false,
        Some(v) => eprintln!("blackout={v}: not 1, 0, true or false; the kind's default kept"),
        None => {}
    }
    // the finishes: floor=carpet|tile|planks|concrete|checker floor_rgb= floor_rgb2= cell= frame_rgb= frame_w=
    // shell_rgb=
    let fin = &mut s.finish;
    match arg(rest, "floor") {
        Some("carpet") => fin.floor = Floor::Carpet,
        Some("tile") => fin.floor = Floor::Tile,
        Some("planks") => fin.floor = Floor::Planks,
        Some("concrete") => fin.floor = Floor::Concrete,
        Some("checker") => fin.floor = Floor::Checker,
        Some("raised") => fin.floor = Floor::Raised,
        _ => {}
    }
    for (key, c) in [("floor_rgb", &mut fin.floor_rgb), ("floor_rgb2", &mut fin.floor_rgb2), ("frame_rgb", &mut fin.frame_rgb), ("shell_rgb", &mut fin.shell_rgb), ("wall_rgb", &mut fin.wall_rgb), ("ceiling_rgb", &mut fin.ceiling_rgb), ("desk_rgb", &mut fin.desk_rgb)] {
        *c = arg(rest, key).map_or(*c, vec_arg);
    }
    fin.cell = num("cell").unwrap_or(fin.cell);
    fin.frame_w = num("frame_w").unwrap_or(fin.frame_w);
    let rk: &mut Racks = &mut s.racks;
    rk.per_unit = num("leds").map_or(rk.per_unit, |v| v as u32);
    rk.lit = num("lit").unwrap_or(rk.lit);
    rk.blink = num("blink").unwrap_or(rk.blink);
    rk.time = num("time").unwrap_or(rk.time);
    rk.dark = num("dark").unwrap_or(rk.dark);
    rk.nits = num("led_nits").unwrap_or(rk.nits);
    for (i, c) in rk.colors.iter_mut().enumerate() {
        if let Some(v) = arg(rest, &format!("led{i}_rgb")) {
            *c = vec_arg(v);
        }
    }
    if let Some(v) = arg(rest, "mix") {
        let mut t = v.split(',');
        for m in rk.mix.iter_mut() {
            *m = t.next().and_then(|t| t.parse().ok()).unwrap_or(0.0);
        }
    }
    rk.coat = arg(rest, "coat").map_or(rk.coat, vec_arg);
    rk.coat2 = arg(rest, "coat2").map_or(rk.coat2, vec_arg);
    rk.rows2 = num("rows2").unwrap_or(rk.rows2);
    rk.odd = num("odd").unwrap_or(rk.odd);
    let t = Instant::now();
    WORKED.store(0, std::sync::atomic::Ordering::Relaxed);
    let office = Office::build(&s, out, &|n, f| run_on(threads, n, f));
    println!(
        "office {kind:?} (seed {seed}): {} things, {} prims, {} lamps, built and lit in {:.1} ms on {threads} threads ({:.2} s of the workers' own time); only {:?}",
        office.scene.things.len(),
        office.scene.prims.len(),
        office.scene.panels.len(),
        t.elapsed().as_secs_f32() * 1.0e3,
        WORKED.load(std::sync::atomic::Ordering::Relaxed) as f64 / clock::per_us() / 1.0e6,
        s.only
    );
    println!("camera: daylight {:.1} % of the room's light, white at {:.0} K; unit now per cd/m2 {:.4e}", office.daylight * 100.0, office.balance, office.light.outside.per_nit);
    let (mut named_views, mut stand) = views(kind);
    if kind == Kind::Server {
        (named_views, stand) = server_views(&office);
    }
    let eye = arg(rest, "eye").map(vec_arg).unwrap_or(stand);
    match mode {
        "views" => {
            let named: Vec<&String> = rest.iter().filter(|a| !a.contains('=')).collect();
            for (name, cam) in named_views {
                if !named.is_empty() && !named.iter().any(|n| n.as_str() == name) {
                    continue;
                }
                let t = Instant::now();
                let (map, times, _, edge) = render(&office, &cam, threads);
                println!("view {name}: {:.2} s wall, edges {:.1} %", t.elapsed().as_secs_f32(), edge * 100.0);
                stats("  each texel on its thread", &times);
                write(&dir, &format!("view_{name}"), &map);
            }
        }
        "pano" => {
            let w: usize = arg(rest, "width").and_then(|w| w.parse().ok()).unwrap_or(2048);
            let cam = Camera::Pano { eye, w };
            let t = Instant::now();
            let (map, times, _, edge) = render(&office, &cam, threads);
            println!("pano {w}: {:.2} s wall on {threads} threads, edges {:.1} %", t.elapsed().as_secs_f32(), edge * 100.0);
            stats("  each texel on its thread", &times);
            write(&dir, "pano", &map);
        }
        "cost" => {
            let w: usize = arg(rest, "width").and_then(|w| w.parse().ok()).unwrap_or(1024);
            let cam = Camera::Pano { eye, w };
            let t = Instant::now();
            let (map, times, kinds, edge) = render(&office, &cam, 1);
            println!("cost pano {w} on one thread: {:.2} s, edges {:.1} %", t.elapsed().as_secs_f32(), edge * 100.0);
            stats("  one thread, every texel", &times);
            for (k, name) in ["shell", "furniture", "window", "panel"].iter().enumerate() {
                let sel: Vec<f32> = times.iter().zip(&kinds).filter(|(_, &kk)| kk as usize == k).map(|(t, _)| *t).collect();
                stats(&format!("  one thread, {name}"), &sel);
            }
            let t = Instant::now();
            let (_, times_all, _, _) = render(&office, &cam, threads);
            let wall = t.elapsed().as_secs_f32();
            println!("cost pano {w} on {threads} threads: {wall:.2} s, {:.3} us of wall time a texel", wall * 1.0e6 / (w * w / 2) as f32);
            stats(&format!("  {threads} threads, each texel on its thread"), &times_all);
            write(&dir, "cost_pano", &map);
        }
        "truth" => {
            let w: usize = arg(rest, "width").and_then(|w| w.parse().ok()).unwrap_or(512);
            let spp: u32 = arg(rest, "spp").and_then(|w| w.parse().ok()).unwrap_or(256);
            let cam = Camera::Pano { eye, w };
            let (fast, _, _, _) = render(&office, &cam, threads);
            write(&dir, "truth_fast", &fast);
            let h = w / 2;
            let rows: Vec<std::sync::Mutex<Vec<[f32; 4]>>> = (0..h).map(|_| std::sync::Mutex::new(Vec::new())).collect();
            let t = Instant::now();
            run_on(threads, h, &|j| {
                let row: Vec<[f32; 4]> = (0..w)
                    .map(|i| {
                        let (d, sub) = cam.rays(i, j);
                        let c = office.light.truth(&office.scene, eye, d, &sub, spp, (j * w + i) as u32 + 1);
                        [c.x, c.y, c.z, 1.0]
                    })
                    .collect();
                *rows[j].lock().unwrap() = row;
            });
            println!("truth {w} at {spp} paths a texel: {:.1} s on {threads} threads", t.elapsed().as_secs_f32());
            let data = rows.into_iter().flat_map(|r| r.into_inner().unwrap()).collect();
            write(&dir, "truth", &EnvMap { width: w, height: h, data });
        }
        _ => {
            eprintln!("modes: views, pano, cost, truth");
            std::process::exit(2);
        }
    }
}
