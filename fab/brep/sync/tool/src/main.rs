use std::fmt::Write;
use makepad_solidsync::{build_script, manifest, rules::{parse_skips, prepare}, stage, table::{dest_root, Table}, SyncError};
use std::collections::BTreeSet;
use std::path::Path;
use std::time::Instant;

const USAGE: &str = "usage: solidsync sync --dry-run --no-fetch --pin <sha> --clone <dir> [--accept-build-rs <sha256>]";

fn report_paths(label: &str, paths: &BTreeSet<String>, krate: &str) {
    println!("{label}: {}", paths.len());
    let prefix = format!("{krate}/");
    for path in paths { println!("  {}", path.strip_prefix(&prefix).unwrap_or(path)); }
}

fn line_count(bytes: &[u8]) -> usize {
    bytes.iter().filter(|&&b| b == b'\n').count() + usize::from(!bytes.is_empty() && !bytes.ends_with(b"\n"))
}

fn sync() -> Result<(), SyncError> {
    let mut args = std::env::args().skip(1);
    match args.next().as_deref() {
        Some("sync") => {}
        Some("verify" | "report" | "patch") => return Err("not yet implemented".into()),
        _ => return Err(USAGE.into()),
    }
    let (mut dry_run, mut no_fetch) = (false, false);
    let mut accepted = None;
    let (mut pin, mut clone) = (None, None);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--dry-run" if !dry_run => dry_run = true,
            "--no-fetch" if !no_fetch => no_fetch = true,
            "--accept-build-rs" if accepted.is_none() => accepted = Some(args.next().ok_or(USAGE)?),
            "--pin" if pin.is_none() => pin = Some(args.next().ok_or(USAGE)?),
            "--clone" if clone.is_none() => clone = Some(args.next().ok_or(USAGE)?),
            _ => return Err(format!("unexpected option {arg}: {USAGE}")),
        }
    }
    if !dry_run || !no_fetch {
        return Err(format!("fetch and install are not yet implemented: {USAGE}"));
    }
    let start = Instant::now();
    let clone = clone.ok_or(USAGE)?;
    let clone = Path::new(&clone);
    let table = Table::load()?;
    let (pin, mut tree) = stage::stage(clone, &pin.ok_or(USAGE)?, &table)?;
    let bytes: usize = tree.values().map(Vec::len).sum();
    println!("C1 staged {} files, {bytes} bytes in target/solidsync/{pin}/raw/", tree.len());
    println!("C2 denied paths: 0");
    let skips = std::fs::read_to_string(dest_root().join("sync/skip.txt")).map_err(|e| format!("skip.txt: {e}"))?;
    let mut prepared = prepare(&tree, &table, &parse_skips(&skips)?)?;
    let fixtures = prepared.graphs.values().flat_map(|g| g.external.keys().cloned()).collect::<Vec<_>>();
    let blobs = stage::fixture_blobs(clone, &pin, &fixtures)?;
    prepared.apply_to(&mut tree, &blobs)?;
    for outcome in &prepared.outcomes {
        if outcome.rule == "S2" { continue; }
        println!("{} {}: {} removals in {} files, 0 refusals", outcome.rule, outcome.crate_, outcome.count, outcome.files.len());
    }
    for (krate, graph) in prepared.graphs {
        println!("S2 {krate}");
        report_paths("files deleted", &graph.deleted, &krate);
        report_paths("kept and listed", &graph.listed, &krate);
        report_paths("include targets kept", &graph.includes_kept, &krate);
        report_paths("include targets deleted", &graph.includes_deleted, &krate);
        report_paths("test-only include targets outside C1, verified at pin", &graph.external.into_keys().collect(), &krate);
        println!("S3 keep list: {} files", graph.kept_by_pattern.len());
    }
    for (krate, summary) in &prepared.summaries {
        println!("S1 {krate}: {} test fns kept, {} removed", summary.kept_tests, summary.removed_tests);
        println!("{} modules removed whole", summary.whole_modules.len());
        for (module, reason) in &summary.whole_modules { println!("  {module}: {reason}"); }
        println!("{} test fns removed individually by denied-token kind (a fn can use several):", summary.denied_tests);
        for (kind, count) in &summary.kinds { println!("  {kind}: {count}"); }
        println!("{} named removals", summary.named_removals.len());
        for site in &summary.named_removals { println!("  {site}"); }
        let mut cost: Vec<_> = summary.losses.iter().collect();
        cost.sort_by_key(|(module, count)| (std::cmp::Reverse(**count), *module));
        println!("Largest losses by module (top 10):");
        for (module, count) in cost.into_iter().take(10) { println!("  {count} {module}"); }
        println!("{} ignored tests removed", summary.ignored.len());
        for site in &summary.ignored { println!("  {site}"); }
        for site in &summary.skips { println!("  {site}"); }
        println!("{} statement-level test cfgs left verbatim", summary.statements);
        println!("0 helper candidates; 0 stale entries; 0 denied tokens in kept src/");
        println!("{} non-test denied-token sites", summary.production_denied.len());
        for site in summary.production_denied.iter().chain(&summary.sites) { println!("  {site}"); }
    }
    let build = build_script::check(&tree, &table, &dest_root(), accepted.as_deref(),
        prepared.summaries.values().map(|s| &s.inventory))?;
    println!("B1 {} SHA-256 {}\ninputs {} -> $OUT_DIR/{}\n{}", table.build.producer, build.hash, table.build.inputs, table.build.output, build.details.trim_end());
    for (kind, sites) in &build.sites { println!("  {kind} ({}): {}", sites.len(), sites.join(", ")); }
    let mut full_sites = String::new();
    let mut issues = Vec::new();
    for spec in &table.crates {
        let generated = manifest::generate(&tree, spec, &table, &pin)?;
        println!("C3 {}: license and staged notices verified", spec.upstream);
        println!("M1 {}/Cargo.toml\n{generated}", spec.dest);
        tree.insert(format!("{}/Cargo.toml", spec.upstream), generated.into_bytes());
        let prefix = format!("{}/", spec.upstream);
        let (mut files, mut lines, mut bytes) = (0usize, 0usize, 0usize);
        for (_, data) in tree.range(prefix.clone()..).take_while(|(p, _)| p.starts_with(&prefix)) {
            files += 1;
            lines += line_count(data);
            bytes += data.len();
        }
        println!("{} kept: {files} files, {lines} lines, {bytes} bytes", spec.upstream);
        let inv = &prepared.summaries[&spec.upstream].inventory;
        if inv.forbid != 1 { issues.push(format!("F1 {}/src/lib.rs: expected exactly 1, found {}", spec.upstream, inv.forbid)); }
        println!("F1 {}/src/lib.rs: {} forbid(unsafe_code)", spec.upstream, inv.forbid);
        println!("I1 {} (production and tests)", spec.upstream);
        for (kind, n) in &inv.i1 { println!("  {kind}: {n}"); }
        for helper in &inv.shim_helpers { println!("  kept test helper outside serde shim: {helper}"); }
        println!("I2 {} (production)", spec.upstream);
        for (kind, sites) in &inv.i2 {
            println!("  {kind}: {}", sites.len());
            for (i, site) in sites.iter().enumerate() {
                if i < 10 { println!("    {site}"); }
                writeln!(full_sites, "{kind}\t{site}").unwrap();
            }
        }
        if let Err(error) = inv.check(&table.inventory) { issues.push(error); }
    }
    let dir = Path::new("target/solidsync").join(&pin);
    let tmp = dir.join(format!("i2.{}.tmp", std::process::id()));
    let mut output = std::fs::File::create_new(&tmp).map_err(|e| format!("I2 {}: {e}", tmp.display()))?;
    std::io::Write::write_all(&mut output, full_sites.as_bytes()).map_err(|e| format!("I2: {e}"))?;
    drop(output);
    std::fs::rename(&tmp, dir.join("i2.txt")).map_err(|e| format!("I2: {e}"))?;
    if !issues.is_empty() { return Err(issues.join("\n")); }
    let bytes: usize = tree.values().map(Vec::len).sum();
    let lines: usize = tree.values().map(|data| line_count(data)).sum();
    println!("total kept: {} files, {lines} lines, {bytes} bytes", tree.len());
    println!("elapsed {:.3} s", start.elapsed().as_secs_f64());
    Ok(())
}

fn main() {
    if let Err(error) = sync() {
        eprintln!("solidsync: {error}");
        std::process::exit(1);
    }
}
