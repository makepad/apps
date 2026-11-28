use crate::strip::{apply, qualify, Scan, Source};
use crate::modules::{collect, drop_module, inspect_graph, module_paths, Graph};
use crate::table::{at_least, CrateSpec, Outcome, Table, Tree};
use crate::SyncError;
use std::collections::{BTreeMap, BTreeSet, HashSet};

use crate::manifest::edition;
use std::ops::Range;

#[derive(Clone, Debug)]
pub struct Skip {
    pub krate: String,
    pub item: String,
    pub kind: String,
    pub line: usize,
}

pub fn parse_skips(input: &str) -> Result<Vec<Skip>, String> {
    let mut skips = Vec::new();
    let mut seen = BTreeSet::new();
    for (i, text) in input.lines().enumerate() {
        let text = text.trim();
        if text.is_empty() || text.starts_with('#') { continue; }
        let mut words = text.split_whitespace();
        let (Some(krate), Some(item), Some(kind), Some(_reason)) =
            (words.next(), words.next(), words.next(), words.next()) else {
            return Err(format!("skip.txt:{}: expected crate, item, kind and reason", i + 1));
        };
        if !matches!(kind, "slow" | "rustc" | "platform" | "relax-bug")
            || !seen.insert((krate, item)) { return Err(format!("skip.txt:{}: unknown kind or duplicate item", i + 1)); }
        skips.push(Skip { krate: krate.into(), item: item.into(), kind: kind.into(), line: i + 1 });
    }
    Ok(skips)
}

#[derive(Default)]
pub struct Summary {
    pub kinds: BTreeMap<String, usize>,
    pub kept_tests: usize,
    pub removed_tests: usize,
    pub collateral: BTreeMap<String, usize>,
    pub ignored: Vec<String>,
    pub skips: Vec<String>,
    pub statements: usize,
    pub sites: Vec<String>,
    pub inventory: crate::inventory::Inventory,
    pub production_denied: Vec<String>,
}

pub struct Prepared {
    pub outcomes: Vec<Outcome>,
    pub graphs: BTreeMap<String, Graph>,
    pub summaries: BTreeMap<String, Summary>,
    replacements: Tree,
}

impl Prepared {
    pub fn apply_to(&mut self, tree: &mut Tree, blobs: &BTreeSet<String>) -> Result<(), SyncError> {
        for graph in self.graphs.values() { graph.check_external(blobs)?; }
        tree.append(&mut self.replacements);
        for graph in self.graphs.values() {
            for path in &graph.deleted { tree.remove(path); }
        }
        Ok(())
    }
}

pub(crate) struct File<'a> {
    pub source: Source<'a>,
    pub scan: Scan,
    pub modules: Vec<String>,
    pub cuts: Vec<Range<usize>>,
}

fn contains(cuts: &[Range<usize>], pos: usize) -> bool {
    cuts.get(cuts.partition_point(|r| r.end <= pos)).is_some_and(|r| r.contains(&pos))
}

fn ancestors(path: &str) -> impl Iterator<Item = &str> {
    std::iter::successors(Some(path), |s| s.rsplit_once("::").map(|(parent, _)| parent))
}

fn outer_ranges(cuts: &mut Vec<Range<usize>>) -> Result<(), String> {
    cuts.sort_by_key(|r| (r.start, std::cmp::Reverse(r.end)));
    let mut end = 0;
    let mut overlap = false;
    cuts.retain(|r| {
        if r.start < end { overlap |= r.end > end; return false; }
        end = r.end;
        true
    });
    if overlap { Err("S1: intersecting item boundaries".into()) } else { Ok(()) }
}

pub fn prepare(tree: &Tree, table: &Table, skips: &[Skip]) -> Result<Prepared, SyncError> {
    let mut result = Prepared { outcomes: Vec::new(), graphs: BTreeMap::new(), replacements: Tree::new(), summaries: BTreeMap::new() };
    for skip in skips {
        if !table.crates.iter().any(|c| c.upstream.rsplit('/').next() == Some(&skip.krate)) {
            return Err(format!("skip.txt:{}: unknown crate {}", skip.line, skip.krate));
        }
    }
    for rule in &table.removals {
        if !table.crates.iter().any(|c| c.upstream == rule.upstream) { return Err(format!("unknown crate for named removal {}", rule.item)); }
    }
    for spec in &table.crates {
        prepare_crate(tree, table, spec, skips, &mut result)?;
    }
    Ok(result)
}

fn prepare_crate(tree: &Tree, table: &Table, spec: &CrateSpec, skips: &[Skip], result: &mut Prepared) -> Result<(), String> {
    let krate = &spec.upstream;
    let edition = edition(tree, krate, &table.workspace_manifest)?;
    let prefix = format!("{krate}/");
    let mut files = BTreeMap::new();
    let mut decls = Vec::new();
    let mut errors = Vec::new();
    for (path, bytes) in tree {
        let Some(rel) = path.strip_prefix(&prefix) else { continue; };
        if !rel.ends_with(".rs") || !spec.rust_roots.iter().any(|root| rel.starts_with(root)) { continue; }
        let source = Source::parse(path, bytes, edition)?;
        match source.scan() {
            Ok(scan) => {
                decls.extend(collect(&source, krate, &[])?);
                files.insert(path.as_str(), File { source, scan, modules: Vec::new(), cuts: Vec::new() });
            }
            Err(error) => errors.push(error),
        }
    }
    if !errors.is_empty() { return Err(format!("{} S1 refusals\n{}", errors.len(), errors.join("\n"))); }
    let mut paths = module_paths(tree, krate, &decls)?;
    let mut subtree = BTreeMap::<String, BTreeSet<&str>>::new();
    for (&path, file) in &mut files {
        file.modules = paths.remove(path).unwrap_or_else(|| vec![format!("<{path}>")]);
        if !file.scan.denied.is_empty() {
            for module in &file.modules {
                for ancestor in ancestors(module) {
                    subtree.entry(ancestor.into()).or_default().extend(file.scan.denied.iter().map(|(_, k)| *k));
                }
            }
        }
    }
    let outcome = |rule| Outcome { rule, crate_: krate.clone(), count: 0, files: Vec::new() };
    for drop in table.drops.iter().filter(|d| d.upstream == *krate) {
        let path = format!("{prefix}{}", drop.file);
        let file = files.get_mut(path.as_str()).ok_or_else(|| format!("D1 missing {path}"))?;
        let ranges = drop_module(&file.source, &drop.line)?;
        let count = ranges.len();
        if count != drop.expected { return Err(format!("D1: expected exactly {}, found {count}", drop.expected)); }
        file.cuts.extend(ranges);
        result.outcomes.push(Outcome { count, files: vec![path], ..outcome("D1") });
    }
    let mut named = BTreeMap::new();
    for skip in skips.iter().filter(|s| krate.rsplit('/').next() == Some(&s.krate)) {
        named.insert(&skip.item, (format!("skip.txt:{} ({})", skip.line, skip.kind), true, 0));
    }
    for rule in table.removals.iter().filter(|r| r.upstream == *krate) {
        if named.insert(&rule.item, (format!("named removal ({})", rule.reason), false, 0)).is_some() {
            return Err(format!("duplicate named removal {}", rule.item));
        }
    }

    let mut summary = Summary::default();
    let mut removed = BTreeSet::new();
    let cfg_modules: BTreeSet<String> = files.values().flat_map(|file| {
        file.modules.iter().flat_map(|m| file.scan.items.iter().filter(|i| i.cfg && i.module)
            .map(move |i| qualify(m, &i.path)))
    }).collect();
    let mut reasons = BTreeMap::new();
    let mut denied_modules = BTreeSet::new();
    for (&path, file) in &mut files {
        let test_file = file.modules.iter().all(|m| ancestors(m).any(|a| cfg_modules.contains(a)));
        file.source.test_helpers(&mut file.scan, test_file)?;
        for item in &file.scan.items {
            let mut kinds = BTreeSet::new();
            if item.cfg { kinds.extend(file.scan.hits(&item.span).iter().map(|(_, k)| *k)); }
            let mut explicit = false;
            for module in &file.modules {
                let key = qualify(module, &item.path);
                if item.cfg && item.module {
                    if let Some(hits) = subtree.get(&key) { kinds.extend(hits); }
                }
                if let Some((label, skip, count)) = named.get_mut(&key) {
                    if !*skip || item.test {
                        if file.modules.len() != 1 {
                            return Err(format!("{label}: cannot remove {key} independently in shared file {path} ({:?})", file.modules));
                        }
                        *count += 1;
                        explicit = true;
                        summary.skips.push(format!("{label} {key}"));
                    }
                }
                if item.ignored { summary.ignored.push(format!("{path}:{} {key}", item.line)); }
            }
            if kinds.is_empty() && !explicit && !item.ignored { continue; }
            file.cuts.push(item.span.clone());
            for module in &file.modules { removed.insert(qualify(module, &item.path)); }
            if !kinds.is_empty() {
                if item.module { denied_modules.extend(file.modules.iter().map(|m| qualify(m, &item.path))); }
                reasons.insert((path, item.span.start), kinds);
            }
        }
        outer_ranges(&mut file.cuts)?;
    }
    for (item, (label, _, n)) in named {
        if n != 1 { return Err(format!("{label}: {item}: expected exactly 1, found {n}")); }
    }
    for d in &mut decls { d.mark(&files[d.from.as_str()].cuts); }
    let graph = inspect_graph(tree, krate, &decls, &spec.keep, table.expect.s3_each_pattern_min)?;
    let removed_names: HashSet<_> = removed.iter().map(|s| s.rsplit("::").next().unwrap()).collect();
    let mut candidates = BTreeSet::new();
    let mut strip = outcome("S1");
    for (&path, file) in &files {
        let deleted = graph.deleted.contains(path);
        let module = &file.modules[0];
        let in_removed_file = deleted && file.modules.iter().any(|m| ancestors(m).any(|a| denied_modules.contains(a)));
        let mut denied_spans = file.scan.items.iter().filter(|i| i.module && reasons.contains_key(&(path, i.span.start)))
            .map(|i| i.span.clone()).collect();
        outer_ranges(&mut denied_spans)?;
        let s = &file.source;
        for item in &file.scan.items {
            if !item.test { continue; }
            if deleted || contains(&file.cuts, item.span.start) {
                summary.removed_tests += 1;
                if (in_removed_file || contains(&denied_spans, item.span.start)) && file.scan.hits(&item.span).is_empty() && !item.ignored {
                    let group = qualify(module, item.path.rsplit_once("::").map_or("", |(p, _)| p));
                    *summary.collateral.entry(group).or_default() += 1;
                }
            } else { summary.kept_tests += 1; }
        }
        if deleted { continue; }
        for cut in &file.cuts {
            if let Some(kinds) = reasons.get(&(path, cut.start)) {
                for kind in kinds { *summary.kinds.entry(kind.to_string()).or_default() += 1; }
            }
        }
        summary.statements += file.scan.contexts.iter().filter(|(r, _, statement)| *statement && !contains(&file.cuts, r.start)).count();
        let test_file = file.modules.iter().all(|m| ancestors(m).any(|a| cfg_modules.contains(a)));
        let mut test_ranges: Vec<_> = file.scan.items.iter().filter(|i| i.test || i.cfg).map(|i| i.span.clone())
            .chain(file.scan.contexts.iter().map(|(span, _, _)| span.clone())).collect();
        outer_ranges(&mut test_ranges)?;
        crate::inventory::inventory(s, &file.cuts, &test_ranges, test_file, table, path == format!("{prefix}src/lib.rs"), &mut summary.inventory)?;
        for &(pos, kind) in &file.scan.denied {
            if contains(&file.cuts, pos) { continue; }
            let test = test_file || contains(&test_ranges, pos);
            let line = s.lines().partition_point(|&n| n as usize <= pos);
            let site = format!("{kind} {path}:{line}");
            if !test { summary.production_denied.push(site.clone()); }
            if test || kind != "std::fs" { errors.push(site); }
        }
        for i in 0..s.toks.len() {
            if !s.kind(i).is_ident_like() || !removed_names.contains(s.text(i).trim_start_matches("r#")) { continue; }
            let pos = s.toks[i].lo as usize;
            if contains(&file.cuts, pos) { continue; }
            for m in &file.modules {
                for target in s.reference(i, m) {
                    if !removed.contains(&target) { continue; }
                    let owner = file.scan.items.iter().rev().find(|item| item.span.contains(&pos))
                        .map(|item| qualify(m, &item.path))
                        .or_else(|| ancestors(m).find(|a| cfg_modules.contains(*a)).map(String::from))
                        .unwrap_or_else(|| format!("unclassified in {m}"));
                    candidates.insert(format!("{path}:{} {owner} -> {target}", s.line(i)));
                }
            }
        }
        if !file.cuts.is_empty() {
            result.replacements.insert(path.into(), apply(s.src.as_bytes(), &file.cuts));
            strip.count += file.cuts.len();
            strip.files.push(path.into());
        }
    }
    if !errors.is_empty() {
        return Err(format!("S1 denied tokens in kept source:\n{}\nnon-test sites:\n{}", errors.join("\n"), summary.production_denied.join("\n")));
    }
    if !candidates.is_empty() {
        return Err(format!("S1 {} cross-module helper candidates:\n{}", candidates.len(), candidates.into_iter().collect::<Vec<_>>().join("\n")));
    }
    for probe in &spec.report_sites {
        let (rel, line) = probe.rsplit_once(':').ok_or_else(|| format!("bad report site {probe}"))?;
        let line = line.parse::<usize>().map_err(|_| format!("bad report site {probe}"))?;
        let path = format!("{prefix}{rel}");
        let file = files.get(path.as_str()).ok_or_else(|| format!("missing report site {probe}"))?;
        let offset = *file.source.lines().get(line.checked_sub(1).ok_or("invalid line 0")?).ok_or_else(|| format!("missing line {probe}"))? as usize;
        let removed = graph.deleted.contains(&path) || contains(&file.cuts, offset);
        summary.sites.push(format!("{probe} {}", if removed { "removed" } else { "kept" }));
    }
    at_least("S1", table.expect.s1_min, strip.count)?;
    at_least("S2", table.expect.s2_min, graph.deleted.len())?;
    result.outcomes.push(strip);
    result.outcomes.push(Outcome { count: graph.deleted.len(), files: graph.deleted.iter().cloned().collect(), ..outcome("S2") });
    result.graphs.insert(krate.clone(), graph);
    result.summaries.insert(krate.clone(), summary);
    Ok(())
}

pub fn run_rules(tree: &mut Tree, table: &Table) -> Result<Vec<Outcome>, SyncError> {
    let mut prepared = prepare(tree, table, &[])?;
    prepared.apply_to(tree, &BTreeSet::new())?;
    Ok(prepared.outcomes)
}
