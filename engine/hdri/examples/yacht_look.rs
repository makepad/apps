//! The yacht scenes' look harness (plan hdri-yacht): bakes one of the yacht's presets (or any preset) as the app's
//! generated map is baked (the meshes' pass laid over it), writes the 2:1 panorama and perspective views cut from it,
//! each `yaw,pitch,fov,width,height` (yaw an azimuth, 0 north, 90 east; pitch up; fov horizontal), tonemapped as the
//! preview at the view's exposure `ev`, with the time the bake took.
//!
//!   cargo run --release -p makepad-hdri-engine --example yacht_look -- "aft" 4096 2 out/prefix 0,-8,70,1600,900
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
    let threads = std::thread::available_parallelism().map_or(8, |n| n.get());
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

fn main() {
    let mut args = std::env::args().skip(1);
    let name = args.next().unwrap_or_else(|| "aft".to_string());
    let width: usize = args.next().and_then(|w| w.parse().ok()).unwrap_or(4096);
    let ev: f32 = args.next().and_then(|w| w.parse().ok()).unwrap_or(0.0);
    let prefix = args.next().unwrap_or_else(|| "yacht".to_string());
    let views: Vec<Vec<f32>> = args.map(|v| v.split(',').map(|x| x.trim().parse::<f32>().expect("a number")).collect()).collect();
    // ("... dark": the same preset with its yacht's own lights off; "... noroof": the foredeck's roof lamps off)
    let (base, off) = match name.strip_suffix(" dark") {
        Some(b) => (b.to_string(), Some(false)),
        None => (name.clone(), None),
    };
    let (base, noroof) = match base.strip_suffix(" noroof") {
        Some(b) => (b.to_string(), true),
        None => (base, false),
    };
    let mut params = match base.as_str() {
        "aft" => presets::yacht_aft_deck(),
        "aft blue" => presets::yacht_aft_deck_blue_hour(),
        "aft night" => presets::yacht_aft_deck_at_night(),
        "fore" => presets::yacht_foredeck(),
        "fore blue" => presets::yacht_foredeck_blue_hour(),
        "fore night" => presets::yacht_foredeck_at_night(),
        other => presets::preset(other).unwrap_or_else(|| panic!("unknown preset {other}")),
    };
    if let Some(floor) = params.floor.as_mut().filter(|_| off.is_some() || noroof) {
        let yacht = floor.yacht.get_or_insert_with(Default::default);
        if off.is_some() {
            yacht.lights = off;
        }
        if noroof {
            yacht.roof_lamps = Some(false);
        }
    }
    let started = std::time::Instant::now();
    let baked = envmap::bake_generated_env_map(&params, width, run);
    let map = baked.map;
    println!("baked {name} at {width} in {:.2} s", started.elapsed().as_secs_f32());
    // (YACHT_LOOK_HDR set: the linear map too, as {prefix}.hdr)
    if std::env::var_os("YACHT_LOOK_HDR").is_some() {
        std::fs::write(format!("{prefix}.hdr"), export::encode_hdr(&map)).expect("written");
    }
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
