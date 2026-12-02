//! The rooftop's look harness (lane f-rooftop): bakes a preset (Rooftop at dusk by default) as the app's generated map
//! is baked, with a roof's helipad laid on its deck (`--helipad east,north,facing,side,count`: a plant item of kind
//! "helipad", facing 0 north 1 south 2 east 3 west) and its sun moved (`--sun elevation`), writes the map as .hdr and
//! the 2:1 panorama and perspective views cut from it, each `yaw,pitch,fov,width,height` (yaw an azimuth, 0 north, 90
//! east; pitch up; fov horizontal), tonemapped as the preview at `ev`, with the time the bake took.
//!
//!   cargo run --release -p makepad-hdri-engine --example rooftop_look -- "Rooftop at dusk" 2048 0 out/prefix --sun -12 --helipad 0,10,north,16,4 0,-20,70,960,600
use makepad_draw::*;
use makepad_hdri_engine::{az_el_from_dir, dir_from_az_el, envmap, export, night, presets};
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
    let name = args.next().unwrap_or_else(|| "Rooftop at dusk".to_string());
    let width: usize = args.next().and_then(|w| w.parse().ok()).unwrap_or(2048);
    let ev: f32 = args.next().and_then(|w| w.parse().ok()).unwrap_or(0.0);
    let prefix = args.next().unwrap_or_else(|| "rooftop".to_string());
    let mut params = presets::preset(&name).unwrap_or_else(|| panic!("unknown preset {name}"));
    let mut views: Vec<Vec<f32>> = Vec::new();
    while let Some(a) = args.next() {
        match a.as_str() {
            "--sun" => {
                // (the preset's lamps are set under the night's adaptation at its own sun, as the presets set them:
                // moved with the sun by the change in that adaptation)
                let el: f32 = args.next().and_then(|v| v.parse().ok()).expect("--sun elevation");
                let shift = night::adaptation_ev_at(params.sky.sun.elevation_deg) - night::adaptation_ev_at(el);
                for light in &mut params.lights {
                    light.intensity_ev += shift;
                }
                params.sky.sun.elevation_deg = el;
            }
            "--fog" => {
                let v: f32 = args.next().and_then(|v| v.parse().ok()).expect("--fog amount");
                params.sky.weather.as_mut().expect("weather").fog = v;
            }
            "--fog-top" => {
                let v: f32 = args.next().and_then(|v| v.parse().ok()).expect("--fog-top m");
                params.sky.weather.as_mut().expect("weather").fog_top_m = Some(v);
            }
            "--helipad" => {
                let v: Vec<String> = args.next().expect("--helipad east,north,facing,side,count").split(',').map(|x| x.trim().to_string()).collect();
                let item = makepad_hdri_engine::params::RoomPlant {
                    kind: "helipad".to_string(),
                    east_m: v[0].parse().expect("east"),
                    north_m: v[1].parse().expect("north"),
                    facing: v[2].clone(),
                    length_m: v[3].parse().expect("side"),
                    count: v[4].parse().expect("count"),
                    seed: 1,
                };
                let room = params.studio.room.as_mut().expect("a room");
                room.plant.get_or_insert_with(Vec::new).push(item);
            }
            _ => views.push(a.split(',').map(|x| x.trim().parse::<f32>().expect("a number")).collect()),
        }
    }
    let started = std::time::Instant::now();
    let baked = envmap::bake_generated_env_map(&params, width, run);
    let map = baked.map;
    println!("baked {name} at {width} in {:.2} s", started.elapsed().as_secs_f32());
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
