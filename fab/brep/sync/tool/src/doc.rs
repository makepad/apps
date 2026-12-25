use crate::summary::{Pin, WatchStatus};
use crate::table::{dest_root, Table, Tree, Watch};
use std::collections::BTreeMap;
use std::fmt::Write;
use std::fs;

fn rule_table(t: &Table) -> String {
    let mut out = String::from("| Rule | Operation | Expectation |\n|---|---|---|\n");
    let mut row = |id: &str, operation: &str, expected: String| {
        writeln!(out, "| {id} | {operation} | {} |", expected.replace('|', "\\|")).unwrap();
    };
    row("C1", "Archive the configured root files and crate copy sets. Reject symlinks and compare archive paths to the pinned tree.",
        format!("At least {} file per copy path across {} configured crate(s)", t.expect.c1_each_path_min, t.crates.len()));
    row("C2", "Reject the configured directory names, paths and media extensions.",
        format!("{} denied paths", t.expect.c2_denied));
    row("C3", "Resolve the crate license and require the legal files in the stage.", t.inventory.licenses.join(" or "));
    row("B1", "Check the build script, its inputs and its generated include.",
        format!("One consumer of `{}` and the reviewed script hash `{}`", t.build.output, t.build.hash));
    row("D1", "Remove the configured module declaration in a copied crate.", t.drops.iter()
        .map(|d| format!("{} × `{}` when `{}` is copied", d.expected, d.line, d.upstream)).collect::<Vec<_>>().join(", "));
    row("S1", "Strip test items that use excluded capabilities, ignored tests and named callers. Check the surviving references.",
        format!("Default minimum of {} cut(s) per crate, overridable with `[[crate]].s1_min`. {} configured caller(s) each matched once, zero surviving denied tokens", t.expect.s1_min, t.removals.len()));
    row("O1", "Remove reviewed items and import names left unused by earlier removals.",
        format!("{} configured orphan(s), each matched once with zero surviving uses in scope. A configured `shadowed` count must match the kept local let bindings exactly. A named `trait_impl` must match one implementation for the test struct.", t.orphans.len()));
    row("S2", "Remove files whose module or include edges were all removed.",
        format!("At least {} deleted files per crate", t.expect.s2_min));
    row("S3", "Preserve files matching the explicit keep patterns.",
        format!("At least {} file per pattern", t.expect.s3_each_pattern_min));
    row("S4", "Remove tests named in the skip list for a reviewed runtime, test failure or default-off feature, and gate a `platform` entry's test off its platform.", "Each entry matches once".into());
    for r in &t.literals {
        let phase = if r.before_strip { "in a test-only file before the source cuts" } else { "after the source cuts" };
        row(&r.id, &format!("Replace literal text in `{}/{}` {phase}.", r.upstream, r.file), format!("Exactly {} match(es) of ``{}`` → ``{}``", r.expected, r.find, r.replace));
    }
    row("M1", "Generate the local manifest from the crate and workspace manifests. Check sections, local lint settings, rust-version presence and dependency mappings.",
        format!("One manifest per crate, {} dependency mappings", t.dependencies.len()));
    row("F1", "Check the crate-level prohibition on unsafe code in the patched sources.", "Exactly one per library".into());
    row("I1", "Count serde helpers and thiserror forms across kept production and test code.",
        format!("Only the {} reviewed kinds", t.inventory.i1.len()));
    row("I2", "Count production capability sites before and after the queue. Check the patches' increase against the installed pin.",
        format!("Only the {} reviewed kinds", t.inventory.i2.len()));
    row("A1", "Append the attribution section. Refuse a heading already present upstream.",
        format!("{} section per crate from `{}`", t.expect.a1_per_crate, t.attribution_section));
    row("T1", "After patches and I2, replace top-level inline `#[cfg(test)]` modules with `#[path]` declarations. Keep local roots, existing path attributes, nonstandard brace spacing and bodies with outlined children, path attributes, location macros or includes inline.",
        "One collision-checked `<stem>_tests.rs` or `<stem>__<name>.rs` sibling per hoist. Patch refresh restores the exact inline bytes before checking its result hash.".into());
    row("N1", "Append a language-appropriate last-line notice naming the rules and patches that changed the bytes.",
        "One per changed, surviving file".into());
    for spec in &t.crates {
        if let Some(local) = &spec.local {
            row("C1/M1/N1", "Stage the local manifest and library root. Validate the package and mapped path dependencies and keep both files byte-identical.",
                format!("{} from `{local}`", spec.package));
            row("S1/S2", "A subset skip removes the declared test module and its unreachable files.",
                format!("Each subset skip in `{}` matches one cfg(test) module", spec.package));
        }
        if !spec.legal.is_empty() {
            row("C3/A1", "Copy the listed upstream root legal files. Create the attribution file when absent.",
                format!("{}: {}", spec.package, spec.legal.join(", ")));
        }
    }
    for orphan in t.orphans.iter().filter(|row| row.public) {
        row("O1", "Remove the public item of a private module after checking for uses throughout the crate.",
            format!("`{}::{}` has zero surviving uses", orphan.upstream, orphan.item));
    }
    out
}

fn patch_table(patches: &Tree) -> Result<String, String> {
    let mut out = String::from("| Patch | What | Why | Upstreamable | Guard |\n|---|---|---|---|---|\n");
    for (name, bytes) in patches {
        let source = std::str::from_utf8(bytes).map_err(|e| format!("{name}: {e}"))?;
        let (header, _) = source.split_once("\n---\n").ok_or_else(|| format!("{name}: missing patch header"))?;
        let field = |key: &str| -> Result<&str, String> {
            let mut values = header.lines().filter_map(|l| l.strip_prefix(key));
            match (values.next(), values.next()) {
                (Some(v), None) if !v.trim().is_empty() => Ok(v),
                _ => Err(format!("{name}: expected one {key}header")),
            }
        };
        let (number, slug) = field("Solidsync-Patch: ")?.split_once(' ').ok_or("missing patch name")?;
        if format!("{number}-{slug}.patch") != *name { return Err(format!("{name}: header filename mismatch")); }
        write!(out, "| {number} `{slug}` |").unwrap();
        for key in ["What: ", "Why: ", "Upstreamable: ", "Guard: "] {
            write!(out, " {} |", field(key)?.replace('|', "\\|")).unwrap();
        }
        out.push('\n');
    }
    Ok(out)
}

fn joined(parts: &[String]) -> String {
    match parts.split_last() {
        None => String::new(),
        Some((last, [])) => last.to_owned(),
        Some((last, others)) => format!("{} and {last}", others.join(", ")),
    }
}

fn watch_text(table: &Table, pin: &Pin) -> Result<String, String> {
    let mut ports: BTreeMap<&str, Vec<&Watch>> = BTreeMap::new();
    for rule in &table.watches { ports.entry(&rule.ported).or_default().push(rule); }
    let mut paragraphs = Vec::new();
    for (ported, watches) in ports {
        let mut references = Vec::new();
        let mut changes: BTreeMap<&str, Vec<String>> = BTreeMap::new();
        for watch in watches {
            let key = watch.key();
            references.push(format!("`{key}`"));
            let status = pin.status.watch(&key)?;
            let change = match status {
                WatchStatus::Unchanged(_) => "is unchanged",
                WatchStatus::Formatting(_) => "changed only in formatting",
            };
            changes.entry(status.fields().1).or_default().push(format!("`{}` {change}", watch.item));
        }
        let mut text = format!("When updating solidcore from `{}`, compare `{ported}` with {}.", pin.commit, joined(&references));
        for (from, facts) in changes {
            write!(text, " From `{}` to `{}` {}.", &from[..10], &pin.commit[..10], joined(&facts)).unwrap();
        }
        paragraphs.push(text);
    }
    Ok(paragraphs.join("\n\n"))
}

fn render(source: &str, table: &Table, pin: &Pin, patches: &Tree) -> Result<String, String> {
    let first = table.first_pin.as_deref().ok_or("missing workspace.first_pin in rules.toml")?;
    let date = pin.date.split('T').next().unwrap();
    let mut blocks = BTreeMap::from([
        ("doc".to_owned(), rule_table(table)),
        ("pin".into(), format!("The kernel pin is `{}` ({date}). The first was `{first}`.", pin.commit)),
        ("patches".into(), patch_table(patches)?),
        ("watch".into(), watch_text(table, pin)?),
    ]);
    for rule in &table.known_failures {
        let key = rule.key();
        pin.status.require_known(&key)?;
        blocks.insert(format!("known {key}"), format!("  - **At `{}`** upstream still ignores `{}` for {}.",
            &pin.commit[..10], rule.test, rule.ignore));
    }
    let mut output = String::new();
    let mut lines = source.split_inclusive('\n');
    while let Some(line) = lines.next() {
        output.push_str(line);
        let Some(marker) = line.trim().strip_prefix("<!-- solidsync ") else { continue; };
        let name = marker.strip_suffix(": begin -->").ok_or_else(|| format!("unexpected SYNC.md marker {marker}"))?;
        let block = blocks.remove(name).ok_or_else(|| format!("unknown or duplicate SYNC.md block {name}"))?;
        let end = format!("<!-- solidsync {name}: end -->");
        loop {
            let line = lines.next().ok_or_else(|| format!("missing end of SYNC.md block {name}"))?;
            if line.trim() == end {
                writeln!(output, "\n{}\n", block.trim_end()).unwrap();
                output.push_str(line);
                break;
            }
            if line.trim_start().starts_with("<!-- solidsync ") { return Err(format!("nested or mismatched SYNC.md block {name}")); }
        }
    }
    if let Some(name) = blocks.keys().next() { return Err(format!("missing SYNC.md block {name}")); }
    Ok(output)
}

fn tracked(source: &str) -> Result<String, String> {
    let root = dest_root();
    let path = root.join(crate::install::PIN);
    let pin = Pin::read(&fs::read(&path).map_err(|e| crate::files::error(&path, e))?)?;
    render(source, &Table::load()?, &pin, &crate::patch::load(&root)?)
}

pub fn write() -> Result<(), String> {
    let path = dest_root().join("SYNC.md");
    let source = fs::read_to_string(&path).map_err(|e| crate::files::error(&path, e))?;
    let new = tracked(&source)?;
    if new != source { fs::write(&path, new).map_err(|e| crate::files::error(&path, e))?; }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sync_md_generated_blocks_are_current() {
        let source = fs::read_to_string(dest_root().join("SYNC.md")).unwrap();
        assert_eq!(source, tracked(&source).unwrap(), "regenerate SYNC.md with solidsync doc");
    }

    #[test]
    fn doc_renders_the_pin_and_patch_blocks() {
        let mut table = crate::modules::tests::sample_rules();
        table.first_pin = Some("1".repeat(40));
        let pin = Pin::read(format!("commit = {:?}\ndate = \"2026-11-29T12:00:00Z\"\nsubject = \"pin\"\ntool = \"1\"\n[inventory]\n", "2".repeat(40)).as_bytes()).unwrap();
        let patches = Tree::from([("0001-hook.patch".into(), b"Solidsync-Patch: 0001 hook\nWhat: one | two\nWhy: observe\nGuard: sample/lib::poll\nUpstreamable: yes: general\n---\nWhat: diff body".to_vec())]);
        let mut fixture = String::from("Introduction.\n");
        for name in ["pin", "patches", "watch", "doc"] {
            writeln!(fixture, "<!-- solidsync {name}: begin -->\nstale\n<!-- solidsync {name}: end -->").unwrap();
        }
        fixture.push_str("History.\n");
        let new = render(&fixture, &table, &pin, &patches).unwrap();
        assert!(new.contains(&format!("The kernel pin is `{}` (2026-11-29). The first was `{}`.", pin.commit, "1".repeat(40))));
        assert!(new.contains("| 0001 `hook` | one \\| two | observe | yes: general | sample/lib::poll |"));
        assert!(!new.contains("\nstale\n"));
        assert!(new.starts_with("Introduction.\n") && new.ends_with("History.\n"));
        assert_eq!(render(&new, &table, &pin, &patches).unwrap(), new);
    }
}
