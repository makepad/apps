//! Model evaluation benchmark: a cold build of a project (`.fab.splash`) or of one object
//! script (`.cad.splash`), then a list of edits applied one after another on the same
//! evaluator (what the app's model worker does), each timed from the batch to the
//! evaluated plate. Each cold sample gets its own process. A second series reopens the
//! model in the same process with a fresh evaluator and a warm B-rep engine.
//!
//! `cargo run --release -p fab-model --example eval_bench -- <project.fab.splash | object.cad.splash> [edits.tsv] [--runs N]`
//! Internal invocation for one cold sample: `eval_bench <program> [edits.tsv] --sample fast|exact`.
//!
//! The edits file has one batch per line: `label<TAB>site=value; site=value ...`,
//! each a value site of the first script (a param's name or `solid.field[.i]`) set to
//! Splash text (`80mm`).

use fab_model::eval::{Evaluated, Evaluator, PartChange};
use fab_model::program::{Compiled, ScriptEnv};
use fab_model::{project, Change, Edit, FabModel, Modelling};
use fab_plate::machine::Machine;
use std::path::Path;
use std::process::Command;
use std::time::Instant;

fn summary(ev: &Evaluated) -> String {
    let phases: Vec<String> = ev.phases.iter().map(|(n, ms)| format!("{n} {ms:.1}")).collect();
    let changes: Vec<String> = ev
        .changes
        .iter()
        .zip(&ev.plate.parts)
        .map(|(c, p)| match c {
            PartChange::Reshaped(r) => format!(
                "{}: z {:.2}..{:.2} xy {:.1}x{:.1}",
                p.object,
                r.z.0,
                r.z.1,
                r.xy.max[0] - r.xy.min[0],
                r.xy.max[1] - r.xy.min[1]
            ),
            other => format!("{}: {other:?}", p.object),
        })
        .collect();
    let parts = ev.plate
        .parts
        .iter()
        .map(|p| format!("{}: {} tris, {:.3} mm3, open {}", p.object, p.mesh.triangles.len(), p.mesh.volume(), p.mesh.open_edges()))
        .collect::<Vec<_>>()
        .join("; ");
    let modelling = ev.modelling;
    format!("{parts}\n{modelling:?} phases ms: {}\n{modelling:?} changed: {}", phases.join(", "), changes.join("; "))
}

/// `FAB_BENCH_DIFF=1`: how many triangles differ between the two local
/// meshes of each part, with their z spread (checks the changed region).
fn diff_report(old: &Evaluated, new: &Evaluated) {
    use std::collections::HashSet;
    let modelling = new.modelling;
    for (part, frame) in new.plate.parts.iter().zip(&new.frames) {
        let Some(i) = old.plate.parts.iter().position(|p| p.object == part.object) else { continue };
        let key = |m: &fab_plate::PartMesh, t: [u32; 3]| -> Vec<u64> {
            let mut v: Vec<[u64; 3]> = t.iter().map(|&i| m.positions[i as usize].map(f64::to_bits)).collect();
            v.sort();
            v.concat()
        };
        let a: HashSet<Vec<u64>> = old.frames[i].local.triangles.iter().map(|&t| key(&old.frames[i].local, t)).collect();
        let b: HashSet<Vec<u64>> = frame.local.triangles.iter().map(|&t| key(&frame.local, t)).collect();
        let mut zs: Vec<f64> = a.symmetric_difference(&b).map(|k| (0..3).map(|c| f64::from_bits(k[c * 3 + 2])).fold(f64::MIN, f64::max)).collect();
        zs.sort_by(|x, y| x.partial_cmp(y).unwrap());
        let n = zs.len();
        if n > 0 {
            println!("{modelling:?} diff {}: {} of {}/{} tris, top z quantiles {:.2} {:.2} {:.2} {:.2} {:.2}", part.object, n, a.len(), b.len(), zs[0], zs[n / 4], zs[n / 2], zs[3 * n / 4], zs[n - 1]);
        }
    }
}

fn median(mut v: Vec<f64>) -> f64 {
    v.sort_by(|a, b| a.partial_cmp(b).unwrap());
    v[v.len() / 2]
}

const MODES: [(Modelling, &str); 2] = [(Modelling::Fast, "fast"), (Modelling::Exact, "exact")];
const NATIVE_NOTE: &str = "cold samples need the native bench binary";

fn open(program: &str) -> FabModel {
    let path = Path::new(program);
    if project::is_script(path) {
        let text = std::fs::read_to_string(path).expect("script");
        FabModel::with_script("bench", program, &text)
    } else {
        project::load(path, &ScriptEnv::default()).unwrap_or_else(|e| panic!("{e}"))
    }
}

fn read_edits(path: &str) -> Vec<(String, Vec<Edit>)> {
    std::fs::read_to_string(path)
        .expect("edits")
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| {
            let (label, sets) = l.split_once('\t').expect("label<TAB>site=value; ...");
            let batch = sets
                .split(';')
                .filter(|x| !x.trim().is_empty())
                .map(|x| {
                    let (site, value) = x.split_once('=').expect("site=value");
                    Edit::Set { site: site.trim().to_string(), value: value.trim().to_string() }
                })
                .collect();
            (label.to_string(), batch)
        })
        .collect()
}

fn timed_build(model: &FabModel, eval: &mut Evaluator) -> (Compiled, Evaluated, f64) {
    let t = Instant::now();
    let (compiled, ev) = model.evaluate(eval, None).unwrap_or_else(|f| panic!("{f}"));
    (compiled, ev, t.elapsed().as_secs_f64() * 1000.0)
}

fn sample(program: &str, modelling: Modelling, name: &str, edits: Vec<(String, Vec<Edit>)>) {
    let mut model = open(program);
    let file = model.state().scripts.keys().next().cloned().expect("a script");
    let mut eval = Evaluator::new(Machine::dual_nozzle_350(), modelling);
    let (compiled, mut last, ms) = timed_build(&model, &mut eval);
    println!("SAMPLE {name} cold {ms}");
    println!("{modelling:?} cold build: {ms:.1} ms, {} solids; {}", compiled.instances.iter().map(|i| i.script.program.solids.len()).sum::<usize>(), summary(&last));
    for (k, (label, batch)) in edits.into_iter().enumerate() {
        let changes: Vec<_> = batch.into_iter().map(|edit| Change::Script { file: file.clone(), edit }).collect();
        let head = model.head();
        let t = Instant::now();
        let (_, ev) = model.apply(&mut eval, &format!("bench-0-{k}"), head, &changes, None).unwrap_or_else(|e| panic!("{label}: {e}"));
        let ms = t.elapsed().as_secs_f64() * 1000.0;
        let (_, ev) = ev.unwrap();
        println!("SAMPLE {name} edit {k} {ms}");
        println!("{modelling:?} edit '{label}': {ms:.1} ms; {}", summary(&ev));
        if std::env::var_os("FAB_BENCH_DIFF").is_some() {
            diff_report(&last, &ev);
        }
        last = ev;
    }
}

struct Series {
    cold: Vec<f64>,
    edits: Vec<Vec<f64>>,
    warm: Vec<f64>,
}

fn cold_sample(exe: &Path, paths: &[String], name: &str, series: &mut Series, show: bool) {
    let output = Command::new(exe).args(paths).args(["--sample", name]).output()
        .unwrap_or_else(|e| panic!("could not start {name} sample: {e}; {NATIVE_NOTE}"));
    assert!(output.status.success(), "{name} sample exited with {}: {}; {NATIVE_NOTE}",
        output.status, String::from_utf8_lossy(&output.stderr));

    let stdout = std::str::from_utf8(&output.stdout).expect("sample output is UTF-8");
    let mut records = stdout.lines().filter_map(|line| line.strip_prefix("SAMPLE "));
    let mut take_ms = |key: String| -> f64 {
        let record = records.next().unwrap_or_else(|| panic!("missing SAMPLE {key}; {NATIVE_NOTE}"));
        let (label, ms) = record.rsplit_once(' ').expect("sample record ends in milliseconds");
        assert_eq!(label, key, "unexpected sample record");
        ms.parse().expect("sample duration in milliseconds")
    };
    series.cold.push(take_ms(format!("{name} cold")));
    for (k, times) in series.edits.iter_mut().enumerate() {
        times.push(take_ms(format!("{name} edit {k}")));
    }
    assert!(records.next().is_none(), "extra sample record for {name}");
    if show {
        for line in stdout.lines().filter(|line| !line.starts_with("SAMPLE ")) {
            println!("{line}");
        }
    }
}

fn main() {
    let mut args = std::env::args().skip(1);
    let mut runs = 1usize;
    let mut paths = Vec::new();
    let mut sample_mode = None;
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--runs" => runs = args.next().expect("--runs N").parse().expect("--runs N"),
            "--sample" => {
                let value = args.next().expect("--sample fast|exact");
                sample_mode = Some(MODES.into_iter().find(|(_, name)| *name == value).expect("--sample fast|exact"));
            }
            _ => paths.push(arg),
        }
    }
    let program = paths.first().expect("usage: eval_bench <project.fab.splash | object.cad.splash> [edits.tsv] [--runs N] [--sample fast|exact (internal)]");
    let edits = paths.get(1).map_or_else(Vec::new, |p| read_edits(p));
    if let Some((modelling, name)) = sample_mode {
        sample(program, modelling, name, edits);
        return;
    }
    if runs == 0 {
        return;
    }

    let exe = std::env::current_exe().unwrap_or_else(|e| panic!("could not locate eval_bench: {e}; {NATIVE_NOTE}"));
    let mut series = MODES.map(|(modelling, name)| (modelling, name, Series {
        cold: Vec::new(), edits: vec![Vec::new(); edits.len()], warm: Vec::new(),
    }));
    for run in 0..runs {
        for (_, name, times) in &mut series {
            cold_sample(&exe, &paths, name, times, run == 0);
        }
    }

    let reopen = |modelling| {
        let model = open(program);
        let mut eval = Evaluator::new(Machine::dual_nozzle_350(), modelling);
        timed_build(&model, &mut eval).2
    };
    for (modelling, _) in MODES {
        reopen(modelling);
    }
    for _ in 0..runs {
        for (modelling, _, times) in &mut series {
            let ms = reopen(*modelling);
            times.warm.push(ms);
            println!("{modelling:?} fresh evaluator, warm engine: {ms:.1} ms");
        }
    }
    if runs > 1 {
        for (modelling, _, times) in series {
            println!("{modelling:?} median of {runs}: cold {:.1} ms", median(times.cold));
            for ((label, _), samples) in edits.iter().zip(times.edits) {
                println!("{modelling:?} median of {runs}: edit '{label}' {:.1} ms", median(samples));
            }
            println!("{modelling:?} median of {runs}: fresh evaluator, warm engine {:.1} ms", median(times.warm));
        }
    }
}
