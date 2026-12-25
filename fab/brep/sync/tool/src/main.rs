use std::fmt::Write;
use makepad_solidsync::drive::{self, Failure, Round};
use makepad_solidsync::stage::Upstream;
use makepad_solidsync::stops::{Stop, Who};
use makepad_solidsync::{fix, stops, install, notices, patch, summary::{self, Counts, Pin, Report, Status}};
use makepad_solidsync::{build_script, inventory, manifest, rules::{parse_skips, prepare_with_manifests, settle_with_manifests}, stage, table::{dest_root, Rules, Table, Tree}, SyncError};
use std::collections::BTreeSet;
use std::path::Path;
use std::time::Instant;

const USAGE: &str = "usage: solidsync sync [--dry-run] [--fix-rules] --pin <full-sha> --pack <dir> [--accept-build-rs <sha256>] [--dest <dir>] | drive --pack <dir> --out <dir> [--carry <dir>] | verify [--dest <dir>] | patch save <NNNN> [<name>] [--files-changed] | patch new <NNNN> <name> --file <dest/path>.. --what <description> --why <reason> --guard <tests> --upstreamable <yes|no: note> | doc";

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
    let command = args.next();
    if command.as_deref() == Some("drive") {
        let (mut pack, mut out, mut carry) = (None, None, None);
        while let Some(arg) = args.next() {
            let slot = match arg.as_str() {
                "--pack" if pack.is_none() => &mut pack,
                "--out" if out.is_none() => &mut out,
                "--carry" if carry.is_none() => &mut carry,
                _ => return Err(format!("unexpected option {arg}: {USAGE}")),
            };
            *slot = Some(args.next().ok_or(USAGE)?);
        }
        return drive::run(Path::new(&pack.ok_or(USAGE)?), Path::new(&out.ok_or(USAGE)?),
            carry.as_deref().map(Path::new), |root, upstream, round|
                sync_pin(root, upstream, &upstream.new, false, true, None, None, round));
    }
    let root = install::checkout()?;
    let _lock = install::lock(&root)?;
    match command.as_deref() {
        Some("sync") => {}
        Some("doc") if args.next().is_none() => return makepad_solidsync::doc::write(),
        Some("patch") => return patch_command(&root, args),
        Some("verify") => {
            let alternate = match args.next().as_deref() {
                None => None,
                Some("--dest") => Some(args.next().ok_or(USAGE)?),
                _ => return Err(USAGE.into()),
            };
            if args.next().is_some() { return Err(USAGE.into()); }
            let dest = install::destination(&root, alternate.as_deref())?;
            if let Some(dir) = install::interrupted(&root.join("target/solidsync"), &dest)? {
                return Err(format!("incomplete install in {}; run sync to resume", dir.display()));
            }
            let count = install::verify(&dest, &Table::load()?.crates)?;
            println!("verify: {count} files match sync/manifest.txt");
            return Ok(());
        }
        Some("report") => return Err("not yet implemented".into()),
        _ => return Err(USAGE.into()),
    }
    let (mut dry_run, mut fix_rules) = (false, false);
    let mut accepted = None;
    let mut alternate = None;
    let (mut pin, mut pack) = (None, None);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--fix-rules" if !fix_rules => fix_rules = true,
            "--dry-run" if !dry_run => dry_run = true,
            "--accept-build-rs" if accepted.is_none() => accepted = Some(args.next().ok_or(USAGE)?),
            "--dest" if alternate.is_none() => alternate = Some(args.next().ok_or(USAGE)?),
            "--pin" if pin.is_none() => pin = Some(args.next().ok_or(USAGE)?),
            "--pack" if pack.is_none() => pack = Some(args.next().ok_or(USAGE)?),
            _ => return Err(format!("unexpected option {arg}: {USAGE}")),
        }
    }
    let requested = pin.ok_or(USAGE)?;
    let upstream = stage::open_pack(Path::new(&pack.ok_or(USAGE)?), &root.join("target/solidsync"))?;
    sync_pin(&root, &upstream, &requested, dry_run, fix_rules, accepted.as_deref(), alternate.as_deref(),
        &mut Round::default()).map_err(|e| e.message)
}

fn sync_pin(root: &Path, upstream: &Upstream, requested: &str, dry_run: bool, fix_rules: bool,
    accepted: Option<&str>, alternate: Option<&str>, round: &mut Round) -> Result<(), Failure> {
    let start = Instant::now();
    let pin = stage::resolve(upstream, requested)?;
    let mut rules = Rules::working()?;
    let table = &rules.table;
    let dest = install::destination(root, alternate)?;
    let stages = root.join("target/solidsync");
    if let Some(dir) = install::interrupted(&stages, &dest)? {
        if dry_run { return Err("pending install journal; run sync to resume".into()); }
        println!("resuming journaled install");
        let summary = install::resume(&dir, &dest, &table.crates)?;
        print!("{summary}");
        if dir.file_name().and_then(|n| n.to_str()) == Some(&pin) {
            round.summary = summary;
            round.resumed = true;
            return Ok(());
        }
    }
    let dir = stages.join(&pin);
    let before = install::snapshot(&dest, &table.crates, true)?;
    let previous = before.get(install::PIN).map(|data| Pin::read(data)).transpose()?;
    let patches = if alternate.is_some() && previous.is_none() && !dest.join("sync/patches").try_exists().map_err(|e| e.to_string())? {
        patch::load(&dest_root())?
    } else { patch::load(&dest)? };
    let committed_patches;
    let head = if alternate.is_some() { &patches } else {
        committed_patches = patch::committed_patches(&dest)?;
        &committed_patches
    };
    let mut before_flags = BTreeSet::new();
    if let Some(old) = &previous {
        let expected = before.get(install::MANIFEST).ok_or("missing installed manifest.txt")?;
        if pin != old.commit {
            let mut committed_rules;
            let old_rules = if alternate.is_some() { &mut rules } else {
                committed_rules = Rules::committed(&dest)?;
                &mut committed_rules
            };
            let mut historical_stops = None;
            install::rederive(&old.commit, &pin, expected, |old_pin| {
                let resolved = stage::resolve(upstream, old_pin)?;
                let (tree, report, _, _) = derive(upstream, &resolved, &dest, old_rules, None,
                    patch::Queue { working: head, head }, alternate.is_some(), RuleMode::Installed, Some(old), &mut Round::default()).map_err(|failure| {
                        historical_stops = Some(failure.stops);
                        failure.message
                    })?;
                if !report.refreshed.is_empty() {
                    let source = if alternate.is_some() { "the working" } else { "HEAD's" };
                    return Err(format!("{source} queue is not the installed pin's: refreshed {:?}", report.refreshed));
                }
                before_flags = summary::fix_flags(&old_rules.table, &tree)?;
                Ok(tree)
            }).map_err(|message| match historical_stops {
                Some(stops) => Failure { message, stops },
                None => Failure::from(message),
            })?;
            install::verify_crates(&dest, &old_rules.table.crates)?;
            println!("re-derived installed pin {}", old.commit);
        } else {
            before_flags = summary::fix_flags(table, &before)?;
        }
    } else {
        if before.contains_key(install::MANIFEST) { return Err("manifest.txt exists without pin.toml".into()); }
        println!("first sync: nothing to re-derive");
    }
    let mode = if fix_rules { RuleMode::Apply } else { RuleMode::Propose };
    let (mut after, report, rule_report, status) = derive(upstream, &pin, &dest, &mut rules, accepted,
        patch::Queue { working: &patches, head }, alternate.is_some(), mode, previous.as_ref(), round)?;
    let table = &rules.table;
    let (date, subject) = stage::metadata(upstream, &pin)?;
    let metadata = Pin { commit: pin, date, subject, tool: env!("CARGO_PKG_VERSION").into(), inventory: report.inventory.clone(),
        status, inventory_patched: Some(report.inventory_patched.clone()) };
    after.insert(install::MANIFEST.into(), install::manifest(&after).into_bytes());
    after.insert(install::PIN.into(), metadata.encode()?);
    let mut summary = summary::summarize(&dir, &dest, table, &before, &after, &before_flags, previous.as_ref(), &metadata, &report)?;
    round.summary = summary.clone();
    let summary_body = summary.len();
    summary.push_str(&rule_report);
    let proposed = !fix_rules && !rule_report.is_empty();
    if dry_run || proposed {
        std::fs::write(dir.join("summary.txt"), &summary).map_err(|e| format!("summary.txt: {e}"))?;
    } else {
        install::install(&dir, &dest, &table.crates, &before, &after, &summary)?;
    }
    print!("{}", &summary[..summary_body]);
    println!("elapsed {:.3} s", start.elapsed().as_secs_f64());
    if proposed { return Err("rule changes proposed; use --fix-rules to apply them".into()); }
    Ok(())
}

#[derive(PartialEq, Eq)]
enum RuleMode { Installed, Propose, Apply }

fn derive(upstream: &Upstream, pin: &str, dest: &Path, rules: &mut Rules, accepted: Option<&str>, patches: patch::Queue<'_>,
    alternate: bool, mode: RuleMode, previous: Option<&Pin>, round: &mut Round) -> Result<(Tree, Report, String, Status), Failure> {
    let persist = mode != RuleMode::Installed;
    let table = &rules.table;
    let mut tree = stage::stage_at(upstream, pin, table, persist)?;
    let working_root = dest_root();
    table.stage_local(&mut tree, |path| {
        if mode == RuleMode::Installed && !alternate { patch::committed_file(dest, path) }
        else { install::read_local(&working_root, path) }
    })?;
    let dir = Path::new("target/solidsync").join(pin);
    // A first trial install can use the tracked pin's reviewed status.
    let seed = if previous.is_none() && alternate {
        match std::fs::read(dest_root().join(install::PIN)) {
            Ok(data) => Some(Pin::read(&data)?),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => return Err(format!("read tracked pin.toml: {e}").into()),
        }
    } else { None };
    let status = makepad_solidsync::rules::doc_status(table, pin, previous, seed.as_ref(), &dir,
        |at, file| stage::file_at(upstream, at, file))
        .map_err(|stops| Failure { message: stops::messages(&stops), stops })?;
    let mut counts = Counts::new();
    for id in ["C1", "C2", "C3", "B1", "D1", "S1", "S2", "S3", "S4", "M1", "F1", "I1", "I2", "A1", "T1", "N1"] {
        counts.insert(id.into(), 0);
    }
    counts.insert("C1".into(), tree.len());
    let mut inventory = Counts::new();
    let raw = notices::project(&tree, &table)?;
    let bytes: usize = tree.values().map(Vec::len).sum();
    println!("C1 staged {} files, {bytes} bytes in target/solidsync/{pin}/raw/", tree.len());
    println!("C2 denied paths: 0");
    let mut manifests = Tree::new();
    for spec in &table.crates {
        let generated = manifest::generate(&tree, spec, table, pin)?;
        manifests.insert(format!("{}/Cargo.toml", spec.upstream), generated.into_bytes());
    }
    let old_skips = rules.skips.clone();
    let (mut prepared, fixes) = if mode == RuleMode::Installed {
        (prepare_with_manifests(&tree, table, &parse_skips(&rules.skips)?, manifests)
            .map_err(|stops| Failure { message: stops::messages(&stops), stops })?, Vec::new())
    } else {
        settle_with_manifests(&tree, rules, pin, manifests).map_err(|mut stops| {
            let mut messages = Vec::new();
            for s in &mut stops {
                if let Some(f) = &s.fix { write!(s.message, "\n{}", fix::proposal(f, pin)).unwrap(); }
                messages.push(if s.fix.is_some() || s.class == "internal" { s.message.clone() }
                    else { format!("{:?} review: {}", s.who, s.message) });
            }
            Failure { message: messages.join("\n"), stops }
        })?
    };
    let table = &rules.table;
    let mut rule_report = String::new();
    if !fixes.is_empty() {
        for message in &prepared.evidence { writeln!(rule_report, "{message}").unwrap(); }
        for fix in &fixes { writeln!(rule_report, "{}", fix::proposal(fix, pin)).unwrap(); }
        writeln!(rule_report, "tests kept {} -> {}, removed by new rows: {}", prepared.tests_before, prepared.tests_after, prepared.tests_lost).unwrap();
        print!("{rule_report}");
    }
    let fixtures = prepared.graphs.values().flat_map(|g| g.external.keys().cloned()).collect::<Vec<_>>();
    let blobs = stage::fixture_blobs(upstream, &pin, &fixtures)?;
    prepared.apply_to(&mut tree, &blobs)?;
    for outcome in &prepared.outcomes {
        *counts.entry(outcome.rule.clone()).or_default() += outcome.count;
        if matches!(outcome.rule.as_str(), "S2" | "O1") { continue; }
        println!("{} {}: {} matches in {} files, 0 refusals", outcome.rule, outcome.crate_, outcome.count, outcome.files.len());
    }
    println!("O1: {} orphans removed", counts["O1"]);
    for (krate, graph) in prepared.graphs {
        *counts.entry("S3".into()).or_default() += graph.kept_by_pattern.len();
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
    let build = build_script::check(&tree, table, dest, accepted,
        prepared.summaries.values().map(|s| &s.inventory))?;
    counts.insert("B1".into(), 1);
    println!("B1 {} SHA-256 {}\ninputs {} -> $OUT_DIR/{}\n{}", table.build.producer, build.hash, table.build.inputs, table.build.output, build.details.trim_end());
    for (kind, sites) in &build.sites { println!("  {kind} ({}): {}", sites.len(), sites.join(", ")); }
    let mut full_sites = String::new();
    let mut issues = Vec::new();
    for spec in &table.crates {
        *counts.entry("C3".into()).or_default() += 1;
        *counts.entry("M1".into()).or_default() += 1;
        println!("C3 {}: license and staged notices verified", spec.upstream);
        let prefix = format!("{}/", spec.upstream);
        let (mut files, mut lines, mut bytes) = (0usize, 0usize, 0usize);
        for (_, data) in tree.range(prefix.clone()..).take_while(|(p, _)| p.starts_with(&prefix)) {
            files += 1;
            lines += line_count(data);
            bytes += data.len();
        }
        println!("{} kept: {files} files, {lines} lines, {bytes} bytes", spec.upstream);
        let inv = &prepared.summaries[&spec.upstream].inventory;
        for (kind, n) in &inv.i1 {
            *inventory.entry(format!("I1 {kind}")).or_default() += n;
            *counts.entry("I1".into()).or_default() += n;
        }
        for (kind, sites) in &inv.i2 {
            *inventory.entry(format!("I2 {kind}")).or_default() += sites.len();
            *counts.entry("I2".into()).or_default() += sites.len();
        }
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
    if persist {
        let tmp = dir.join(format!("i2.{}.tmp", std::process::id()));
        let mut output = std::fs::File::create_new(&tmp).map_err(|e| format!("I2 {}: {e}", tmp.display()))?;
        std::io::Write::write_all(&mut output, full_sites.as_bytes()).map_err(|e| format!("I2: {e}"))?;
        drop(output);
        std::fs::rename(&tmp, dir.join("i2.txt")).map_err(|e| format!("I2: {e}"))?;
    }
    for (kind, count) in &inventory { writeln!(round.inventory, "{kind}: {count}").unwrap(); }
    check_issues(issues)?;
    let mut changes = notices::rule_changes(&table, &prepared.outcomes);
    let mut files = notices::project(&tree, &table)?;
    let a1 = notices::attribution(&mut files, table, &rules.attribution, &mut changes)?;
    println!("A1: {a1} attribution sections appended");
    if persist { patch::stage_ruled(&dir, &files)?; }
    if mode == RuleMode::Apply && !fixes.is_empty() {
        fix::write_working(&dest_root().join("sync"), table, &old_skips, &fixes, pin)?;
        round.rules = rule_report.clone();
    }
    let installed = |path: &str| patch::installed_file(dest, alternate, path);
    let applied = if persist {
        patch::run(&dir, pin, &table.crates, &mut files, patches, &mut changes, &dir.join("work"), installed)?
    } else {
        patch::replay(&dir, pin, &table.crates, &mut files, patches, &mut changes, installed)?
    };
    let mut patch_stops = Vec::new();
    for row in &applied.rows {
        if let Some(same) = row.same_change { println!("{} same_change={same}", row.file); }
        if matches!(row.state, patch::State::Conflict(_) | patch::State::Stale | patch::State::Blocked(_)) {
            let state = drive::patch_state(&row.state);
            patch_stops.push(Stop { class: "patch", who: Who::Agent, message: format!("{} {state}", row.file), fix: None });
        }
    }
    round.record_queue(&dir, &applied)?;
    applied.ensure_clean().map_err(|message| Failure { message, stops: patch_stops })?;
    let mut issues = Vec::new();
    for spec in &table.crates {
        let path = format!("{}/src/lib.rs", spec.dest);
        let count = inventory::forbids(&path, files.get(&path).ok_or_else(|| format!("F1: missing {path}"))?)?;
        *counts.entry("F1".into()).or_default() += count;
        if count != 1 { issues.push(format!("F1 {path}: expected exactly 1 after the queue, found {count}")); }
        println!("F1 {path}: {count} forbid(unsafe_code)");
    }
    check_issues(issues)?;
    let inventory_patched = inventory::after_queue(&files, table, &inventory, previous, &raw, &prepared.summaries)
        .map_err(|s| Failure { message: format!("{}: {}", s.class, s.message), stops: vec![s] })?;
    let hoisted = makepad_solidsync::hoist::apply(&mut files, table, &mut changes)?;
    counts.insert("T1".into(), hoisted);
    println!("T1: {hoisted} inline test modules moved to sibling files");
    if persist {
        patch::write_guards(&dir, &dest_root(), &table.crates, &files, &applied.patches)?;
        round.guards = std::fs::read(dir.join("guards.txt")).map_err(|e| format!("guards.txt: {e}"))?;
    }
    notices::check_local(&raw, &files, table)?;
    let n1 = notices::apply(&raw, &mut files, &changes)?;
    println!("N1: {n1} files given a modification notice");
    for spec in &table.crates {
        let path = format!("{}/Cargo.toml", spec.dest);
        let data = files.get(&path).ok_or_else(|| format!("patch queue removed required {path}"))?;
        println!("M1 {path}\n{}", std::str::from_utf8(data).map_err(|e| e.to_string())?);
    }
    let bytes: usize = files.values().map(Vec::len).sum();
    let lines: usize = files.values().map(|data| line_count(data)).sum();
    println!("total kept: {} crate files, {lines} lines, {bytes} bytes", files.len());
    counts.insert("A1".into(), a1);
    counts.insert("N1".into(), n1);
    for (name, bytes) in applied.patches { files.insert(format!("sync/patches/{name}"), bytes); }
    Ok((files, Report::from_rows(counts, inventory, inventory_patched, applied.rows), rule_report, status))
}

fn check_issues(issues: Vec<String>) -> Result<(), Failure> {
    if issues.is_empty() { return Ok(()); }
    let stops: Vec<_> = issues.into_iter().map(|message| Stop { class: "rules", who: Who::Architect, message, fix: None }).collect();
    Err(Failure { message: stops::messages(&stops), stops })
}

fn patch_command(root: &Path, mut args: impl Iterator<Item=String>) -> Result<(), String> {
    let new = match args.next().as_deref() {
        Some("new") => true,
        Some("save") => false,
        _ => return Err(USAGE.into()),
    };
    let number = args.next().ok_or("expected patch number")?;
    let mut args = args.peekable();
    let name = args.next_if(|s| !s.starts_with("--"));
    if new && name.is_none() { return Err("expected patch name".into()); }
    let mut info = patch::New { number: &number, name: name.as_deref().unwrap_or(""), files: Vec::new(),
        what: None, why: None, guard: None, upstreamable: None };
    let (mut pin, mut alternate, mut files_changed) = (None, None, false);
    while let Some(key) = args.next() {
        let mut value = || args.next_if(|v| !v.starts_with("--")).ok_or_else(|| format!("missing value for {key}"));
        match key.as_str() {
            "--pin" if pin.is_none() => pin = Some(value()?),
            "--dest" if alternate.is_none() => alternate = Some(value()?),
            "--files-changed" if !new && !files_changed => files_changed = true,
            "--file" if new => info.files.push(value()?),
            "--what" if new && info.what.is_none() => info.what = Some(value()?),
            "--why" if new && info.why.is_none() => info.why = Some(value()?),
            "--guard" if new && info.guard.is_none() => info.guard = Some(value()?),
            "--upstreamable" if new && info.upstreamable.is_none() => info.upstreamable = Some(value()?),
            _ => return Err(format!("unexpected option {key}")),
        }
    }
    let dest = install::destination(root, alternate.as_deref())?;
    let pin = match pin {
        Some(p) => p,
        None => Pin::read(&std::fs::read(dest.join(install::PIN)).map_err(|e| format!("pin.toml: {e}; provide --pin for a first sync"))?)?.commit,
    };
    let dir = root.join("target/solidsync").join(&pin);
    let table = Table::load()?;
    let working = if alternate.is_some() && !dest.join(install::PIN).exists() && !dest.join("sync/patches").exists() {
        patch::load(&dest_root())?
    } else { patch::load(&dest)? };
    let committed;
    let head = if alternate.is_some() { &working } else { committed = patch::committed_patches(&dest)?; &committed };
    let queue = patch::Queue { working: &working, head };
    let installed = |path: &str| patch::installed_file(&dest, alternate.is_some(), path);
    let message = if new {
        patch::new(&dir, &pin, &table.crates, queue, info, installed)?
    } else {
        patch::save(&dir, &dest, &pin, &table.crates, queue, &number, name.as_deref(), files_changed, installed)?
    };
    println!("{message}");
    Ok(())
}

fn main() {
    if let Err(error) = sync() {
        eprintln!("solidsync: {error}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_inventory_kind_stops_for_rules_review() {
        let mut inv = inventory::Inventory::default();
        inv.i1.insert("unreviewed helper".into(), 1);
        inv.i2.insert("unreviewed capability".into(), vec!["src/lib.rs:1".into()]);
        let issue = inv.check(&Table::load().unwrap().inventory).unwrap_err();
        let failure = check_issues(vec![issue]).unwrap_err();
        assert_eq!(failure.stops.len(), 1);
        let stop = &failure.stops[0];
        assert_eq!((stop.class, stop.who), ("rules", Who::Architect));
        assert!(stop.message.contains("unreviewed helper") && stop.message.contains("unreviewed capability"));
    }
}
