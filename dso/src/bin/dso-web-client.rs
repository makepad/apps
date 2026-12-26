//! Builds this app's web client as an instrument's release ships it:
//! `dso-web-client --out DIR` writes `DIR/dso/*`, and `DIR/dso-threads/*` with worker threads, for `dho900-img pack --web-client DIR`.
#[cfg(not(target_arch = "wasm32"))]
fn main() -> Result<(), String> {
    let mut args = std::env::args().skip(1);
    let (mut out, mut compiler) = (None, None);
    while let Some(arg) = args.next() {
        let slot = match arg.as_str() {
            "--out" => &mut out,
            "--compiler" => &mut compiler,
            _ => return Err("usage: dso-web-client --out DIR [--compiler relax|rustc]".into()),
        };
        *slot = Some(args.next().ok_or_else(|| format!("{arg} requires a value"))?);
    }
    let dir = std::path::PathBuf::from(out.ok_or("--out DIR is required")?);
    let started = std::time::Instant::now();
    let mut last = String::new();
    makepad_dso::web_remote::precompile(&dir, compiler.as_deref(), |phase, percent| if last != phase {
        eprintln!("{phase} ({percent}%)");
        last = phase.into();
    }, |dir, bytes| println!("{}: {bytes} bytes with Brotli, after {:.1} s", dir.display(), started.elapsed().as_secs_f64()))
}

#[cfg(target_arch = "wasm32")]
fn main() {}
