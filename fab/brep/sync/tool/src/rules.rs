use crate::strip::{apply, qualify, Item, Scan, Source};
use crate::modules::{collect, drop_module, inspect_graph, module_paths, Graph};
use crate::table::{at_least, CrateSpec, Outcome, Table, Tree};
use crate::SyncError;
use crate::stops::{messages, Fix, Stop};
use crate::table::{Rules, Watch};
use crate::summary::{Pin, Status, WatchStatus};
use std::path::Path;
use std::collections::{BTreeMap, BTreeSet, HashSet};

use crate::manifest::edition;
use std::ops::Range;

#[derive(Clone, Debug)]
pub struct Skip {
    pub krate: String,
    pub item: String,
    pub kind: String,
    pub reason: String,
    pub platform: Option<(String, Option<String>)>,
    pub line: usize,
}

pub fn parse_skips(input: &str) -> Result<Vec<Skip>, String> {
    let mut skips = Vec::new();
    let mut seen = BTreeSet::new();
    for (i, text) in input.lines().enumerate() {
        let text = text.trim();
        if text.is_empty() || text.starts_with('#') { continue; }
        let mut words = text.split_whitespace();
        let (Some(krate), Some(item), Some(kind), Some(first)) =
            (words.next(), words.next(), words.next(), words.next()) else {
            return Err(format!("skip.txt:{}: expected crate, item, kind and reason", i + 1));
        };
        if !matches!(kind, "slow" | "rustc" | "platform" | "relax-bug" | "module" | "feature" | "subset" | "fixture" | "trimmed")
            || !seen.insert((krate, item)) { return Err(format!("skip.txt:{}: unknown kind or duplicate item", i + 1)); }
        if kind == "fixture" && (!first.ends_with(':') || first.len() == 1 || words.clone().next().is_none()) {
            return Err(format!("skip.txt:{}: expected fixture <denied token>[+<denied token>..]: <reason>", i + 1));
        }
        let reason = std::iter::once(first).chain(words).collect::<Vec<_>>().join(" ");
        let platform = if kind == "platform" {
            let invalid = || format!("skip.txt:{}: expected platform <linux|macos|windows> [x64|arm64]:", i + 1);
            let (target, _) = reason.split_once(':').ok_or_else(invalid)?;
            let mut words = target.split_whitespace();
            let os = words.next().filter(|os| matches!(*os, "linux" | "macos" | "windows")).ok_or_else(invalid)?;
            let arch = match (words.next(), words.next()) {
                (None, None) => None,
                (Some("x64"), None) => Some("x86_64".into()),
                (Some("arm64"), None) => Some("aarch64".into()),
                _ => return Err(invalid()),
            };
            Some((os.into(), arch))
        } else { None };
        skips.push(Skip { krate: krate.into(), item: item.into(), kind: kind.into(), reason, platform, line: i + 1 });
    }
    Ok(skips)
}

fn platform_gate(s: &Source<'_>, item: &Item, os: &str, arch: Option<&str>) -> Result<(usize, String), String> {
    let mut i = s.toks.partition_point(|t| (t.lo as usize) < item.span.start);
    while i < item.keyword {
        if s.kind(i) == relax_lex::lexer::T::Pound && s.kind(i + 1) == relax_lex::lexer::T::OpenBracket {
            let next = s.after(i + 1);
            if next == i + 4 && s.text(i + 2).trim_start_matches("r#") == "test" {
                let at = s.toks[i].lo as usize;
                let line_start = s.lines()[s.line(i) - 1] as usize;
                let prefix = &s.src[line_start..at];
                let indent = &prefix[..prefix.len() - prefix.trim_start_matches([' ', '\t']).len()];
                let newline = if s.src[at..].split_once('\n').is_some_and(|(line, _)| line.ends_with('\r')) { "\r\n" } else { "\n" };
                let predicate = match arch {
                    Some(arch) => format!("all(target_os = {os:?}, target_arch = {arch:?})"),
                    None => format!("target_os = {os:?}"),
                };
                let mut gate = format!("#[cfg(not({predicate}))]{newline}{indent}");
                if prefix != indent { gate = format!("{newline}{indent}{gate}"); }
                return Ok((at, gate));
            }
            i = next;
        } else {
            i += 1;
        }
    }
    Err(s.error(item.keyword, "S4: missing outer #[test] attribute"))
}

#[derive(Default)]
pub struct Summary {
    pub kinds: BTreeMap<String, usize>,
    pub denied_tests: usize,
    pub kept_tests: usize,
    pub removed_tests: usize,
    pub losses: BTreeMap<String, usize>,
    pub whole_modules: BTreeMap<String, String>,
    pub named_removals: Vec<String>,
    pub ignored: Vec<String>,
    pub skips: Vec<String>,
    pub statements: usize,
    pub sites: Vec<String>,
    pub inventory: crate::inventory::Inventory,
    pub production_denied: Vec<String>,
}

#[derive(Default)]
pub struct Prepared {
    pub evidence: Vec<String>,
    pub tests_before: usize,
    pub tests_after: usize,
    pub tests_lost: usize,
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

impl File<'_> {
    pub(crate) fn owner(&self, pos: usize) -> Option<&Item> {
        let end = self.scan.items.partition_point(|i| i.span.start <= pos);
        self.scan.items[..end].iter().rev().find(|i| i.span.contains(&pos))
    }
}

pub(crate) fn contains(cuts: &[Range<usize>], pos: usize) -> bool {
    cuts.get(cuts.partition_point(|r| r.end <= pos)).is_some_and(|r| r.contains(&pos))
}

pub(crate) fn ancestors(path: &str) -> impl Iterator<Item = &str> {
    std::iter::successors(Some(path), |s| s.rsplit_once("::").map(|(parent, _)| parent))
}

pub(crate) fn parent_path(path: &str) -> &str {
    path.rsplit_once("::").map_or("", |(p, _)| p)
}

// Keep the qualified removal that justifies each missing local name. A
// grouped use can bind several names and nested test modules often import
// their parent's bindings with "use super::*".
fn removed_bindings(files: &BTreeMap<&str, File<'_>>, removed: &BTreeSet<String>,
    graph: &Graph) -> BTreeMap<String, BTreeSet<String>>
{
    let mut pending: Vec<_> = removed.iter().map(|r| (r.clone(), r.clone())).collect();
    let mut globs = BTreeMap::<String, BTreeSet<String>>::new();
    for (&path, file) in files {
        for item in &file.scan.items {
            for m in &file.modules {
                let key = qualify(m, &item.path);
                let whole = ancestors(&key).skip(1).find(|p| removed.contains(*p));
                if let Some(parent) = whole {
                    pending.push((key.clone(), parent.to_owned()));
                }
                if file.source.kind(item.keyword) != relax_lex::lexer::T::KwUse { continue; }
                let (names, sources) = file.source.use_names(item, m);
                let scope = parent_path(&key);
                let cause = whole.or_else(|| removed.contains(&key).then_some(key.as_str()));
                if let Some(cause) = cause {
                    for name in names { pending.push((qualify(scope, &name), cause.to_owned())); }
                }
                if !graph.deleted.contains(path) {
                    for source in sources { globs.entry(source).or_default().insert(scope.to_owned()); }
                }
            }
        }
    }
    let mut missing = BTreeMap::<String, BTreeSet<String>>::new();
    while let Some((path, cause)) = pending.pop() {
        if !missing.entry(path.clone()).or_default().insert(cause.clone()) { continue; }
        if let Some(users) = globs.get(parent_path(&path)) {
            let name = path.rsplit("::").next().unwrap();
            for scope in users { pending.push((qualify(scope, name), cause.clone())); }
        }
    }
    missing
}

pub(crate) fn outer_ranges(cuts: &mut Vec<Range<usize>>) -> Result<(), String> {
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
    prepare_with_manifests(tree, table, skips, Tree::new()).map_err(|stops| messages(&stops))
}

fn check_crates(table: &Table, skips: &[Skip]) -> Result<(), Vec<Stop>> {
    let mut stops = Vec::new();
    for skip in skips {
        if !table.crates.iter().any(|c| c.upstream.rsplit('/').next() == Some(&skip.krate)) {
            stops.push(format!("skip.txt:{}: unknown crate {}", skip.line, skip.krate).into());
        }
    }
    for rule in &table.literals {
        if !table.crates.iter().any(|c| c.upstream == rule.upstream) {
            stops.push(format!("{}: unknown crate {}", rule.id, rule.upstream).into());
        }
    }
    for rule in &table.removals {
        if !table.crates.iter().any(|c| c.upstream == rule.upstream) {
            stops.push(format!("unknown crate for named removal {}", rule.item).into());
        }
    }
    if stops.is_empty() { Ok(()) } else { Err(stops) }
}

pub fn prepare_with_manifests(tree: &Tree, table: &Table, skips: &[Skip], manifests: Tree) -> Result<Prepared, Vec<Stop>> {
    check_crates(table, skips)?;
    let mut result = Prepared { replacements: manifests, ..Prepared::default() };
    let mut stops = Vec::new();
    for spec in &table.crates {
        if let Err(errors) = prepare_crate(tree, table, spec, skips, &mut result, None) { stops.extend(errors); }
    }
    if !stops.is_empty() { return Err(stops); }
    apply_literals(tree, table, &mut result).map_err(|e| vec![Stop::from(e)])?;
    Ok(result)
}

fn replace_literal(data: &[u8], rule: &crate::table::Literal, path: &str) -> Result<(Vec<u8>, Outcome), String> {
    let source = std::str::from_utf8(data).map_err(|e| format!("{} {path}: {e}", rule.id))?;
    let count = source.matches(&rule.find).count();
    if count != rule.expected { return Err(format!("{} {path}: expected exactly {}, found {count}", rule.id, rule.expected)); }
    Ok((source.replace(&rule.find, &rule.replace).into_bytes(),
        Outcome { rule: rule.id.clone(), crate_: rule.upstream.clone(), count, files: vec![path.into()] }))
}

fn apply_literals(tree: &Tree, table: &Table, result: &mut Prepared) -> Result<(), String> {
    for rule in table.literals.iter().filter(|r| !r.before_strip) {
        let path = format!("{}/{}", rule.upstream, rule.file);
        let graph = result.graphs.get(&rule.upstream).ok_or_else(|| format!("{}: unknown crate {}", rule.id, rule.upstream))?;
        let bytes = result.replacements.get(&path).or_else(|| tree.get(&path)).filter(|_| !graph.deleted.contains(&path))
            .ok_or_else(|| format!("{}: missing kept file {path}", rule.id))?;
        let (bytes, outcome) = replace_literal(bytes, rule, &path)?;
        result.replacements.insert(path, bytes);
        result.outcomes.push(outcome);
    }
    Ok(())
}

#[derive(Default)]
struct Discovery {
    kept_tests: BTreeSet<(String, usize)>,
    unused: Vec<Stop>,
}

fn prepare_crate(tree: &Tree, table: &Table, spec: &CrateSpec, skips: &[Skip], result: &mut Prepared,
    discovery: Option<&mut Discovery>) -> Result<(), Vec<Stop>> {
    let mut stops = Vec::new();
    if let Err(error) = analyze_crate(tree, table, spec, skips, result, discovery, &mut stops) {
        stops.push(error.into());
    }
    if stops.is_empty() { Ok(()) } else { Err(stops) }
}

fn crate_sources<'a>(tree: &'a Tree, edited: &'a Tree, spec: &CrateSpec, edition: u16,
    skipped: &BTreeSet<&str>) -> Result<(BTreeMap<&'a str, File<'a>>, Vec<crate::modules::ModDecl>, BTreeSet<String>), String> {
    let krate = &spec.upstream;
    let prefix = format!("{krate}/");
    let mut files = BTreeMap::new();
    let mut decls = Vec::new();
    let mut module_names = BTreeSet::new();
    let mut errors = Vec::new();
    for (path, bytes) in tree {
        let Some(rel) = path.strip_prefix(&prefix) else { continue; };
        if !rel.ends_with(".rs") || !spec.rust_roots.iter().any(|root| rel.starts_with(root)) { continue; }
        let source = Source::parse(path, edited.get(path).unwrap_or(bytes), edition)?;
        match source.scan() {
            Ok(scan) => {
                decls.extend(collect(&source, krate, &[], &mut module_names)?);
                files.insert(path.as_str(), File { source, scan, modules: Vec::new(), cuts: Vec::new() });
            }
            Err(error) => errors.push(error),
        }
    }
    if !errors.is_empty() { return Err(format!("{} S1 refusals\n{}", errors.len(), errors.join("\n"))); }
    let mut paths = module_paths(tree, krate, &mut decls, skipped)?;
    for (&path, file) in &mut files {
        file.modules = paths.remove(path).unwrap_or_else(|| vec![format!("<{path}>")]);
    }
    Ok((files, decls, module_names))
}

fn test_modules(files: &BTreeMap<&str, File<'_>>) -> BTreeSet<String> {
    files.values().flat_map(|file| {
        file.modules.iter().flat_map(|m| file.scan.items.iter().filter(|i| i.cfg && i.module)
            .map(move |i| qualify(m, &i.path)))
    }).collect()
}

fn analyze_crate(tree: &Tree, table: &Table, spec: &CrateSpec, skips: &[Skip], result: &mut Prepared,
    mut discovery: Option<&mut Discovery>, stops: &mut Vec<Stop>) -> Result<(), String> {
    let krate = &spec.upstream;
    let edition = edition(tree, krate, &table.workspace_manifest)?;
    let prefix = format!("{krate}/");
    let crate_name = krate.rsplit('/').next().unwrap();
    let subset: BTreeSet<_> = skips.iter().filter(|s| s.krate == crate_name && s.kind == "subset")
        .map(|s| s.item.as_str()).collect();
    if spec.local.is_none() && !subset.is_empty() {
        return Err(format!("S1 {crate_name}: subset skips require a local crate"));
    }
    let skipped = skips.iter().filter(|s| s.krate == crate_name && matches!(s.kind.as_str(), "module" | "subset")).map(|s| s.item.as_str()).collect();
    let mut edited = Tree::new();
    let empty = Tree::new();
    let original = crate_sources(tree, &empty, spec, edition, &skipped)?;
    let (mut files, mut decls, module_names) = if table.literals.iter().any(|r| r.upstream == *krate && r.before_strip) {
        let cfg_modules = test_modules(&original.0);
        for rule in table.literals.iter().filter(|r| r.upstream == *krate && r.before_strip) {
            let path = format!("{prefix}{}", rule.file);
            let file = original.0.get(path.as_str()).ok_or_else(|| format!("{}: missing Rust file {path}", rule.id))?;
            if !file.modules.iter().all(|route| ancestors(route).any(|p| cfg_modules.contains(p))) {
                return Err(format!("{}: {path} must be reachable only through test modules", rule.id));
            }
            let (bytes, outcome) = replace_literal(edited.get(&path).unwrap_or(&tree[&path]), rule, &path)?;
            edited.insert(path.clone(), bytes);
            result.outcomes.push(outcome);
        }
        drop(original);
        result.replacements.extend(edited.clone());
        crate_sources(tree, &edited, spec, edition, &skipped)?
    } else { original };
    for rule in table.known_failures.iter().filter(|r| r.upstream == *krate) {
        let mut matches = files.values().flat_map(|f| f.scan.items.iter().filter(|i| i.test)
            .filter(move |i| f.modules.iter().any(|m| qualify(m, &i.path) == rule.test)));
        let message = match (matches.next(), matches.next()) {
            (None, _) => format!("{} is gone", rule.test),
            (Some(_), Some(_)) => format!("ambiguous upstream test {}", rule.test),
            (Some(item), None) if item.ignore.as_ref().is_some_and(|text| text.contains(&rule.ignore)) => continue,
            _ => format!("upstream un-ignored {}", rule.test),
        };
        stops.push(Stop::rule("docs", message, None));
    }
    if !stops.is_empty() { return Ok(()); }
    let outcome = |rule: &str| Outcome { rule: rule.into(), crate_: krate.clone(), count: 0, files: Vec::new() };
    for drop in table.drops.iter().filter(|d| d.upstream == *krate) {
        let path = format!("{prefix}{}", drop.file);
        let file = files.get_mut(path.as_str()).ok_or_else(|| format!("D1 missing {path}"))?;
        let ranges = drop_module(&file.source, &drop.line)?;
        let count = ranges.len();
        if count != drop.expected { return Err(format!("D1: expected exactly {}, found {count}", drop.expected)); }
        file.cuts.extend(ranges);
        result.outcomes.push(Outcome { count, files: vec![path], ..outcome("D1") });
    }
    let mut summary = Summary::default();
    let cfg_modules = test_modules(&files);
    let in_test_module = |path: &str| ancestors(path).any(|a| cfg_modules.contains(a));
    let fixtures: BTreeMap<_, _> = skips.iter().filter(|s| s.krate == crate_name && s.kind == "fixture")
        .map(|s| (s.item.as_str(), s.reason.split_once(": ").map_or("", |(token, _)| token))).collect();
    let fixture_names: BTreeSet<_> = fixtures.keys().map(|name| name.rsplit("::").next().unwrap()).collect();
    let mut matched_fixtures = BTreeSet::new();
    let mut whole_hits = BTreeMap::<String, Vec<String>>::new();
    for file in files.values_mut() {
        file.source.index_test_items(&mut file.scan, file.modules.iter().any(|m| in_test_module(m)))?;
        for item in &file.scan.items {
            let hits = &file.scan.denied[item.hits.clone()];
            let fixture_name = !fixture_names.is_empty() && fixture_names.contains(item.path.rsplit("::").next().unwrap());
            if !fixture_name && (item.test || item.module || hits.is_empty()) { continue; }
            for m in &file.modules {
                let parent = qualify(m, parent_path(&item.path));
                if fixture_name {
                    let key = qualify(m, &item.path);
                    if let Some(&tokens) = fixtures.get(key.as_str()) {
                        if file.modules.len() != 1 || !matched_fixtures.insert(key.clone()) || item.test
                            || !in_test_module(&parent) || file.source.kind(item.keyword) != relax_lex::lexer::T::KwFn
                            || tokens.split('+').any(|token| !hits.iter().any(|&(_, kind)| kind == token))
                            || hits.iter().any(|&(_, kind)| !tokens.split('+').any(|token| kind == token)) {
                            return Err(format!("S1 fixture {key}: expected one test-only helper using only the denied tokens {tokens}"));
                        }
                        continue;
                    }
                }
                if !item.test && !item.module && !hits.is_empty() && in_test_module(&parent) {
                    whole_hits.entry(parent).or_default().push(file.source.helper_reason(item, hits));
                }
            }
        }
    }
    // A whole parent takes its descendants with it. Their declarations
    // are never visited by the recursive rule and need no skip entries.
    for &module in &subset {
        if cfg_modules.contains(module) { whole_hits.entry(module.into()).or_default(); }
    }
    let whole: BTreeSet<_> = whole_hits.keys().filter(|m|
        !ancestors(m).skip(1).any(|p| whole_hits.contains_key(p))).cloned().collect();
    for &key in fixtures.keys() {
        if !matched_fixtures.contains(key) { return Err(format!("S1 fixture {key}: missing test-only helper")); }
        if let Some(parent) = ancestors(key).skip(1).find(|m| whole.contains(*m)) {
            return Err(format!("S1 fixture {key}: another helper would remove its whole module {parent}: {}", whole_hits[parent].join("; ")));
        }
    }
    let mut named = BTreeMap::new();
    let mut features = BTreeMap::new();
    let mut gated_modules = BTreeMap::new();
    for skip in skips.iter().filter(|s| s.krate == crate_name) {
        if skip.kind == "feature" {
            let feature = skip.reason.split_whitespace().next().unwrap_or("").trim_end_matches(':');
            features.insert(skip.item.as_str(), feature);
            gated_modules.entry(feature).or_insert_with(|| {
                let mut modules = BTreeSet::new();
                for file in files.values() {
                    for local in file.source.feature_modules(feature) {
                        for m in &file.modules { modules.insert(qualify(m, &local)); }
                    }
                }
                modules
            });
        }
        if matches!(skip.kind.as_str(), "module" | "subset") {
            if skip.kind == "subset" && !cfg_modules.contains(&skip.item) {
                stops.push(Stop::rule("S1", format!("skip.txt:{}: stale subset module {}: expected a cfg(test) module", skip.line, skip.item), None));
            } else if whole.contains(&skip.item) {
                summary.whole_modules.insert(skip.item.clone(), skip.reason.clone());
            } else {
                stops.push(Stop::rule("S1", format!("skip.txt:{}: stale module {}: expected exactly 1, found 0", skip.line, skip.item),
                    Some(Fix::DropSkip { krate: crate_name.into(), item: skip.item.clone() })));
            }
        }
        named.insert(skip.item.as_str(), (format!("skip.txt:{} ({})", skip.line, skip.kind), skip.kind.as_str(), skip.platform.as_ref(), 0));
    }
    for key in &whole {
        if !summary.whole_modules.contains_key(key) {
            let reason = whole_hits[key].join("; ");
            stops.push(Stop::rule("S1", format!("S1 {key} needs whole removal; proposed skip.txt entry:\n{crate_name} {key} module {reason}"),
                Some(Fix::AddModuleSkip { krate: crate_name.into(), item: key.clone(), reason })));
        }
    }
    let rules: Vec<_> = table.removals.iter().filter(|r| r.upstream == *krate).collect();
    for rule in &rules {
        if named.insert(&rule.item, (rule.reason.clone(), "remove", None, 0)).is_some() {
            return Err(format!("duplicate named removal {}", rule.item));
        }
    }

    let mut removed = BTreeSet::new();
    let defaults = if features.is_empty() { BTreeSet::new() } else {
        crate::manifest::default_features(tree, spec, table)?
    };
    let mut individual = BTreeMap::new();
    let mut s1_files = BTreeSet::new();
    let mut skips_applied = outcome("S4");
    let mut gates = BTreeMap::<&str, Vec<(usize, String)>>::new();
    for (&path, file) in &mut files {
        for item in &file.scan.items {
            let hits = &file.scan.denied[item.hits.clone()];
            let mut routes = 0;
            let mut live_routes = 0;
            for m in &file.modules {
                let key = qualify(m, &item.path);
                if let Some(&feature) = features.get(key.as_str()) {
                    if defaults.contains(feature) {
                        return Err(format!("stale feature skip {key}: {feature} is enabled by default"));
                    }
                    if !file.source.item_requires_feature(item, feature) &&
                        !ancestors(parent_path(&key)).any(|p| gated_modules[feature].contains(p)) {
                        return Err(format!("stale feature skip {key}: missing required cfg(feature = {feature:?})"));
                    }
                }
                if item.ignore.is_some() { summary.ignored.push(format!("{path}:{} {key}", item.line)); }
                if ancestors(&key).skip(1).any(|a| whole.contains(a)) {
                    // Per-function skip entries count their upstream match
                    // even when the enclosing module already supplies the cut.
                    if let Some((label, kind, platform, count)) = named.get_mut(key.as_str()) {
                        if platform.is_some() { return Err(format!("{label}: cannot gate {key} in a removed module")); }
                        if item.test && !matches!(*kind, "module" | "subset" | "remove") {
                            *count += 1;
                            summary.skips.push(format!("{label} {key}"));
                        }
                    }
                    continue;
                }
                live_routes += 1;
                let whole_module = item.module && whole.contains(&key);
                let fixture = fixtures.contains_key(key.as_str());
                let by_token = !hits.is_empty() && (item.cfg || item.test || fixture);
                let automatic = whole_module || by_token || item.ignore.is_some();
                let mut cut = automatic;
                let mut named_caller = false;
                if let Some((label, kind, platform, count)) = named.get_mut(key.as_str()) {
                    let matches = match *kind {
                        "module" | "subset" => whole_module,
                        "fixture" => fixture,
                        "remove" if item.module => {
                            return Err(format!("named removal {key}: whole modules require a matching module entry in skip.txt"));
                        }
                        "remove" => !automatic,
                        _ => item.test,
                    };
                    if matches {
                        if file.modules.len() != 1 {
                            return Err(format!("{label}: cannot remove {key} independently in shared file {path} ({:?})", file.modules));
                        }
                        *count += 1;
                        if let Some((os, arch)) = platform {
                            if automatic { return Err(format!("{label}: S1 already removes {key}")); }
                            gates.entry(path).or_default().push(platform_gate(&file.source, item, os, arch.as_deref())?);
                        } else {
                            cut = true;
                        }
                        if *kind == "remove" || fixture {
                            named_caller = *kind == "remove";
                            summary.named_removals.push(format!("{key}: {label}"));
                        } else if !matches!(*kind, "module" | "subset") {
                            summary.skips.push(format!("{label} {key}"));
                            if !automatic {
                                skips_applied.count += 1;
                                if skips_applied.files.last().map(String::as_str) != Some(path) {
                                    skips_applied.files.push(path.into());
                                }
                            }
                        }
                    }
                }
                if cut {
                    routes += 1;
                    if !named_caller { removed.insert(key); }
                    if automatic || named_caller {
                        s1_files.insert(path);
                    }
                }
                if by_token && item.test {
                    let kinds = hits.iter().map(|(_, k)| *k).collect::<BTreeSet<_>>();
                    individual.insert((path, item.span.start), kinds);
                }
            }
            if routes != 0 {
                if routes != live_routes { return Err(format!("S1 ambiguous test removal in shared file {path}: {}", item.path)); }
                file.cuts.push(item.span.clone());
            }
        }
        outer_ranges(&mut file.cuts)?;
    }
    let mut missed = BTreeSet::new();
    let mut missing_skips = Vec::new();
    for (item, (label, kind, _, count)) in &named {
        if *count == 1 || (matches!(*kind, "module" | "subset") && !whole.contains(*item)) { continue; }
        let message = format!("{label}: {item}: expected exactly 1, found {count}");
        if *count != 0 || matches!(*kind, "module" | "subset") {
            if *kind == "remove" { missed.insert(*item); }
            stops.push(Stop::rule("S1", message, None));
        } else if *kind == "remove" {
            missed.insert(*item);
            stops.push(Stop::rule("S1", message, Some(Fix::DropRemove { upstream: krate.clone(), item: item.to_string() })));
        } else {
            missing_skips.push((*item, *kind, message));
        }
    }
    // A named chain must end at a real removal. Two stale entries cannot
    // justify each other, regardless of their order in the table.
    let mut callers = BTreeMap::<&str, Vec<&str>>::new();
    for r in &rules { callers.entry(&r.uses).or_default().push(&r.item); }
    let mut pending: Vec<_> = removed.iter().cloned().collect();
    while let Some(target) = pending.pop() {
        if let Some(items) = callers.remove(target.as_str()) {
            for item in items {
                if removed.insert(item.to_owned()) { pending.push(item.to_owned()); }
            }
        }
    }
    for rule in rules {
        if !removed.contains(&rule.uses) && !missed.contains(rule.item.as_str()) {
            stops.push(Stop::rule("S1", format!("stale named removal {}: uses {} which is not removed", rule.item, rule.uses),
                Some(Fix::DropRemove { upstream: krate.clone(), item: rule.item.clone() })));
        }
    }
    for d in &mut decls { d.mark(&files[d.from.as_str()].cuts); }
    let graph = inspect_graph(tree, krate, &decls, &spec.keep, table.expect.s3_each_pattern_min)?;
    let mut strip = outcome("S1");
    for (&path, file) in &files {
        if !graph.deleted.contains(path) {
            strip.count += file.cuts.len();
            if s1_files.contains(path) { strip.files.push(path.into()); }
        }
    }
    let orphan_rules: Vec<_> = table.orphans.iter().filter(|r| r.upstream == *krate).collect();
    let mut orphans = outcome("O1");
    let mut projected = BTreeMap::new();
    let mut graph = graph;
    if !orphan_rules.is_empty() {
        let before = stops.len();
        projected = crate::strip::orphans::remove(&orphan_rules, &files, &graph, &cfg_modules, &module_names, stops)?;
        if stops.len() == before {
            orphans.count = orphan_rules.len();
            for (path, cuts) in std::mem::take(&mut projected) {
                orphans.files.push(path.into());
                files.get_mut(path).unwrap().cuts = cuts;
            }
            for d in &mut decls { d.mark(&files[d.from.as_str()].cuts); }
            graph = inspect_graph(tree, krate, &decls, &spec.keep, table.expect.s3_each_pattern_min)?;
        }
    }
    let bindings = removed_bindings(&files, &removed, &graph);
    let removed_names: HashSet<_> = bindings.keys().map(|s| s.rsplit("::").next().unwrap()).collect();
    let mut candidates = BTreeMap::<String, BTreeMap<String, BTreeSet<String>>>::new();

    let mut kept_names = BTreeMap::<String, BTreeSet<String>>::new();
    let mut errors = Vec::new();
    for (&path, file) in &files {
        let deleted = graph.deleted.contains(path);
        let inserts = gates.get(path).map_or(&[][..], Vec::as_slice);
        for (at, _) in inserts {
            if deleted || contains(&file.cuts, *at) {
                return Err(format!("S4: cannot gate a removed test in {path} at byte {at}"));
            }
        }
        let module = &file.modules[0];
        let s = &file.source;
        // On an O1 refusal do not apply its cuts. Its projection still identifies
        // references covered by existing rules while S1 inspects independent callers.
        let reference_cuts = projected.get(path).unwrap_or(&file.cuts);
        for item in file.scan.items.iter().filter(|i| i.test) {
            if deleted || contains(&file.cuts, item.span.start) {
                summary.removed_tests += 1;
                let group = qualify(module, parent_path(&item.path));
                *summary.losses.entry(group).or_default() += 1;
                if !deleted {
                    if let Some(kinds) = individual.get(&(path, item.span.start)) {
                        summary.denied_tests += 1;
                        for kind in kinds { *summary.kinds.entry(kind.to_string()).or_default() += 1; }
                    }
                }
            } else {
                summary.kept_tests += 1;
                if !missing_skips.is_empty() {
                    for route in &file.modules {
                        kept_names.entry(item.path.rsplit("::").next().unwrap().into()).or_default().insert(qualify(route, &item.path));
                    }
                }
            }
            if let Some(scan) = discovery.as_deref_mut() {
                let key = qualify(module, &item.path);
                // The tentative S1 graph already reflects a proposed whole-module cut.
                // Count tests it alone would cost against the rows present at entry.
                let proposed_module = ancestors(&key).skip(1).any(|m| whole.contains(m) && !summary.whole_modules.contains_key(m));
                let covered = item.ignore.is_some() || !item.hits.is_empty() || named.get(key.as_str()).is_some_and(|(_, _, gate, _)| gate.is_none());
                if !deleted && !contains(&file.cuts, item.span.start) || proposed_module && !covered {
                    scan.kept_tests.insert((path.into(), item.span.start));
                }
            }
        }
        if deleted { continue; }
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
            errors.push(site);
        }
        for i in 0..s.toks.len() {
            if !s.kind(i).is_ident_like() || !removed_names.contains(s.text(i).trim_start_matches("r#")) { continue; }
            let pos = s.toks[i].lo as usize;
            if contains(reference_cuts, pos) { continue; }
            for m in &file.modules {
                for target in s.reference(i, m) {
                    let Some(causes) = bindings.get(&target) else { continue; };
                    let owner = file.owner(pos)
                        .map(|item| qualify(m, &item.path))
                        .or_else(|| ancestors(m).find(|a| cfg_modules.contains(*a)).map(String::from))
                        .unwrap_or_else(|| format!("unclassified in {m}"));
                    for cause in causes {
                        candidates.entry(owner.clone()).or_default().entry(cause.clone()).or_default()
                            .insert(format!("{path}:{} {owner} -> {cause}", s.line(i)));
                    }
                }
            }
        }
        if !file.cuts.is_empty() || !inserts.is_empty() {
            result.replacements.insert(path.into(), apply(s.src.as_bytes(), &file.cuts, inserts));
        }
    }
    for (item, kind, mut message) in missing_skips {
        let leaf = item.rsplit("::").next().unwrap();
        let moves = kept_names.get(leaf).filter(|_| kind != "feature" && kind != "module");
        let fix = if let Some(moves) = moves {
            let skip = skips.iter().find(|s| s.krate == crate_name && s.item == item).unwrap();
            for name in moves { message.push_str(&format!("\n{crate_name} {name} {kind} {}", skip.reason)); }
            None
        } else { Some(Fix::DropSkip { krate: crate_name.into(), item: item.into() }) };
        stops.push(Stop::rule("S4", message, fix));
    }
    if !errors.is_empty() {
        stops.push(format!("S1 denied tokens in kept source:\n{}\nnon-test sites:\n{}", errors.join("\n"), summary.production_denied.join("\n")).into());
    }
    let mut owners = BTreeMap::new();
    if !candidates.is_empty() {
        for file in files.values() {
            for item in &file.scan.items {
                for route in &file.modules {
                    let key = qualify(route, &item.path);
                    if candidates.contains_key(&key) {
                        let unique_fn = file.modules.len() == 1 && file.source.kind(item.keyword) == relax_lex::lexer::T::KwFn
                            && (item.test || item.cfg || in_test_module(&key));
                        owners.entry(key).and_modify(|unique| *unique = false).or_insert(unique_fn);
                    }
                }
            }
        }
    }
    for (owner, causes) in candidates {
        let sites: Vec<_> = causes.values().flatten().cloned().collect();
        let message = format!("S1 {} cross-module helper candidates:\n{}", sites.len(), sites.join("\n"));
        let fix = (owners.get(&owner) == Some(&true)).then(|| {
            let mut names = causes.into_keys();
            Fix::AddRemove { upstream: krate.clone(), item: owner, uses: names.next().unwrap(), also: names.collect() }
        });
        stops.push(Stop::rule("S1", message, fix));
    }
    if !stops.is_empty() { return Ok(()); }
    for probe in &spec.report_sites {
        let (rel, line) = probe.rsplit_once(':').ok_or_else(|| format!("bad report site {probe}"))?;
        let line = line.parse::<usize>().map_err(|_| format!("bad report site {probe}"))?;
        let path = format!("{prefix}{rel}");
        let file = files.get(path.as_str()).ok_or_else(|| format!("missing report site {probe}"))?;
        let offset = *file.source.lines().get(line.checked_sub(1).ok_or("invalid line 0")?).ok_or_else(|| format!("missing line {probe}"))? as usize;
        let removed = graph.deleted.contains(&path) || contains(&file.cuts, offset);
        summary.sites.push(format!("{probe} {}", if removed { "removed" } else { "kept" }));
    }
    at_least(&format!("S1 {krate}"), spec.s1_min.unwrap_or(table.expect.s1_min), strip.count)?;
    at_least("S2", table.expect.s2_min, graph.deleted.len())?;
    if let Some(scan) = discovery {
        scan.unused = crate::strip::orphans::unused(krate, &files, &graph, &cfg_modules, &module_names, &orphan_rules);
    }
    result.outcomes.push(strip);
    result.outcomes.push(skips_applied);
    result.outcomes.push(orphans);
    result.outcomes.push(Outcome { count: graph.deleted.len(), files: graph.deleted.iter().cloned().collect(), ..outcome("S2") });
    result.graphs.insert(krate.clone(), graph);
    result.summaries.insert(krate.clone(), summary);
    Ok(())
}

fn compare_watch(rule: &Watch, from: &str, pin: &str, dir: &Path,
    read: &impl Fn(&str, &str) -> Result<Option<String>, String>) -> Result<WatchStatus, String> {
    let old_file = read(from, &rule.file)?.unwrap_or_default();
    let new_file = read(pin, &rule.file)?.unwrap_or_default();
    let old = Source::parse(&rule.file, old_file.as_bytes(), 2021)?.watched_item(&rule.item)?;
    let new = Source::parse(&rule.file, new_file.as_bytes(), 2021)?.watched_item(&rule.item)?;
    if let (Some(a), Some(b)) = (old, new) {
        if a == b { return Ok(WatchStatus::Unchanged(from.into())); }
        let tokens = |text: &str| {
            let mut tokens = Vec::new();
            relax_lex::lexer::lex(text.as_bytes(), 2021, &mut tokens).map_err(|e| e.msg.to_string())?;
            Ok::<_, String>(tokens)
        };
        let (left, right) = (tokens(a)?, tokens(b)?);
        if left.iter().map(|t| (t.kind, t.text(a))).eq(right.iter().map(|t| (t.kind, t.text(b)))) {
            return Ok(WatchStatus::Formatting(from.into()));
        }
    }
    let location = format!("watch/{}/{}", rule.file, rule.item.replace("::", "/"));
    let evidence = crate::files::checked(dir, &format!("{location}/old.rs"))?;
    let parent = evidence.parent().unwrap();
    for (name, source) in [("old.rs", old), ("new.rs", new)] {
        crate::install::atomic_file(parent, name, source.unwrap_or_default().as_bytes())?;
    }
    let change = if new.is_none() { "is gone at the new pin" } else if old.is_none() { "is absent at the old pin" } else { "changed" };
    Err(format!("{change} from {from} to {pin}; see {location}/old.rs and new.rs"))
}

// The caller checks known failures against the staged sources on every derive.
// Only a move can produce a fresh comparison of the two upstream item texts.
pub fn doc_status(table: &Table, pin: &str, previous: Option<&Pin>, seed: Option<&Pin>, dir: &Path,
    read: impl Fn(&str, &str) -> Result<Option<String>, String>) -> Result<Status, Vec<Stop>> {
    let moving_from = previous.filter(|old| old.commit != pin);
    let empty = Status::default();
    let carried = previous.or(seed).filter(|p| p.commit == pin).map_or(&empty, |p| &p.status);
    let mut result = Status::default();
    let mut stops = Vec::new();
    for rule in &table.known_failures {
        let key = rule.key();
        if moving_from.is_none() {
            if let Err(e) = carried.require_known(&key) { stops.push(Stop::rule("docs", e, None)); continue; }
        }
        result.known.insert(key);
    }
    for rule in &table.watches {
        let key = rule.key();
        let status = match moving_from {
            Some(old) => compare_watch(rule, &old.commit, pin, dir, &read).map_err(|e| format!("watch {key}: {e}")),
            None => carried.watch(&key).cloned(),
        };
        match status {
            Ok(value) => { result.watches.insert(key, value); }
            Err(e) => stops.push(Stop::rule("docs", e, None)),
        }
    }
    if stops.is_empty() { Ok(result) } else { Err(stops) }
}

pub fn run_rules(tree: &mut Tree, table: &Table) -> Result<Vec<Outcome>, SyncError> {
    let mut prepared = prepare(tree, table, &[])?;
    prepared.apply_to(tree, &BTreeSet::new())?;
    Ok(prepared.outcomes)
}

type RowKey = (String, String, String, Option<String>);

#[derive(Default)]
struct Changes {
    fixes: Vec<Fix>,
    // Remember the deleted row's uses field for a possible retarget.
    changed: BTreeMap<RowKey, (usize, Option<String>)>,
}

impl Changes {
    fn record(&mut self, fix: &Fix, table: &Table) -> Result<(), Stop> {
        let (kind, krate, item, name) = fix.key();
        let key = (kind.into(), krate.into(), item.into(), name.map(String::from));
        if let Some((i, old)) = self.changed.get_mut(&key) {
            if let Fix::AddRemove { upstream, item, uses, also } = fix {
                if old.take().is_some_and(|prior| prior != *uses) {
                    self.fixes[*i] = Fix::RetargetRemove { upstream: upstream.clone(), item: item.clone(),
                        uses: uses.clone(), also: also.clone() };
                    return Ok(());
                }
            }
            return Err(Stop::rule("settle", format!("rules do not settle: {kind} {krate} {item}{}", name.map(|n| format!(" (name {n})")).unwrap_or_default()), None));
        }
        let old = if matches!(fix, Fix::DropRemove { .. }) {
            table.removals.iter().find(|r| r.upstream == krate && r.item == item).map(|r| r.uses.clone())
        } else { None };
        self.changed.insert(key, (self.fixes.len(), old));
        self.fixes.push(fix.clone());
        Ok(())
    }
}

pub fn settle(tree: &Tree, rules: &mut Rules, pin: &str) -> Result<(Prepared, Vec<Fix>), Vec<Stop>> {
    settle_with_manifests(tree, rules, pin, Tree::new())
}

pub fn settle_with_manifests(tree: &Tree, rules: &mut Rules, pin: &str, manifests: Tree) -> Result<(Prepared, Vec<Fix>), Vec<Stop>> {
    let original = crate::fix::RuleRows::save(rules);
    let settled = settle_passes(tree, rules, pin, manifests);
    if let Ok((_, fixes)) = &settled {
        if fixes.iter().any(|f| matches!(f, Fix::RetargetRemove { .. })) {
            // Replaying the folded edits keeps the retarget in its original slot,
            // just as it will be when the two fields are replaced on disk.
            original.restore(rules);
            crate::fix::apply(rules, fixes, pin).map_err(|e| vec![e.into()])?;
        }
    } else {
        original.restore(rules);
    }
    settled
}

fn settle_passes(tree: &Tree, rules: &mut Rules, pin: &str, manifests: Tree) -> Result<(Prepared, Vec<Fix>), Vec<Stop>> {
    let mut result = Prepared { replacements: manifests, ..Prepared::default() };
    let mut changes = Changes::default();
    let mut baseline = BTreeMap::new();
    let mut stable = BTreeMap::new();
    let mut evidence = Vec::<Stop>::new();
    loop {
        let skips = parse_skips(&rules.skips).map_err(|s| vec![s.into()])?;
        check_crates(&rules.table, &skips)?;
        let mut stops = Vec::new();
        for spec in &rules.table.crates {
            if stable.contains_key(&spec.upstream) { continue; }
            let mut scan = Discovery::default();
            let mut prepared = Prepared::default();
            let pass = prepare_crate(tree, &rules.table, spec, &skips, &mut prepared, Some(&mut scan));
            let first = baseline.entry(spec.upstream.clone()).or_insert_with(|| scan.kept_tests.clone());
            match pass {
                Err(errors) => stops.extend(errors),
                Ok(()) if !scan.unused.is_empty() => stops.extend(scan.unused),
                Ok(()) => {
                    result.tests_before += first.len();
                    result.tests_after += scan.kept_tests.len();
                    result.tests_lost += first.difference(&scan.kept_tests).count();
                    stable.insert(spec.upstream.clone(), prepared);
                }
            }
        }
        if stops.is_empty() { break; }
        if stops.iter().any(|s| s.fix.is_none()) {
            evidence.extend(stops);
            return Err(evidence);
        }
        let mut fixes = Vec::new();
        for stop in &stops {
            let fix = stop.fix.as_ref().unwrap();
            if let Err(error) = changes.record(fix, &rules.table) {
                evidence.extend(stops);
                evidence.push(error);
                return Err(evidence);
            }
            fixes.push(fix.clone());
        }
        evidence.extend(stops);
        crate::fix::apply(rules, &fixes, pin).map_err(|s| vec![s.into()])?;
    }
    for spec in &rules.table.crates {
        let mut prepared = stable.remove(&spec.upstream).unwrap();
        result.outcomes.append(&mut prepared.outcomes);
        result.graphs.append(&mut prepared.graphs);
        result.replacements.append(&mut prepared.replacements);
        result.summaries.append(&mut prepared.summaries);
    }
    if let Err(error) = apply_literals(tree, &rules.table, &mut result) {
        evidence.push(error.into());
        return Err(evidence);
    }
    result.evidence = evidence.into_iter().map(|s| s.message).collect();
    Ok((result, changes.fixes))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fix;
    use crate::modules::tests::sample_rules;
    use crate::table::{NamedRemoval, Orphan};

    const NEW: &str = "2222222222222222222222222222222222222222";

    fn fixture(source: &str) -> (Tree, Rules) {
        let mut table = sample_rules();
        table.drops.clear();
        table.crates[0].keep.clear();
        table.expect.s1_min = 0;
        let tree = Tree::from([
            ("sample/Cargo.toml".into(), b"[package]\nedition = \"2021\"".to_vec()),
            ("sample/src/lib.rs".into(), source.as_bytes().to_vec()),
        ]);
        (tree, Rules { table, skips: String::new(), attribution: String::new() })
    }

    #[test]
    fn pre_strip_literals_preserve_portable_tests_and_require_a_test_only_file() {
        let (mut tree, mut rules) = fixture("#[cfg(test)] mod checks;");
        let path = "sample/src/checks.rs";
        let original = "#[test] fn portable() { check_geometry(); optional_log(); }";
        tree.insert(path.into(), original.as_bytes().into());
        rules.table.literals.push(crate::table::Literal {
            id: "L".into(), upstream: "sample".into(), file: "src/checks.rs".into(),
            find: " optional_log();".into(), replace: String::new(), before_strip: true, expected: 1,
        });
        let mut prepared = prepare(&tree, &rules.table, &[]).unwrap();
        let mut output = tree.clone();
        prepared.apply_to(&mut output, &BTreeSet::new()).unwrap();
        assert_eq!(output[path], b"#[test] fn portable() { check_geometry(); }");
        tree.insert("sample/src/lib.rs".into(), b"#[cfg(test)] mod checks; #[path = \"checks.rs\"] mod runtime;".to_vec());
        assert!(prepare(&tree, &rules.table, &[]).err().unwrap().contains("reachable only through test modules"));
    }

    #[test]
    fn a_subset_skip_removes_a_test_module_without_denied_tokens() {
        let (mut tree, mut rules) = fixture("mod reader;");
        tree.insert("sample/src/reader.rs".into(), b"pub fn read() {}\n#[cfg(test)] mod tests;".to_vec());
        tree.insert("sample/src/reader/tests.rs".into(), b"#[test] fn upstream_only() { crate::body(); }".to_vec());
        let skips = parse_skips("sample reader::tests subset needs upstream body").unwrap();
        assert!(prepare(&tree, &rules.table, &skips).err().unwrap().contains("require a local crate"));
        rules.table.crates[0].local = Some("local/sample".into());
        let mut prepared = prepare(&tree, &rules.table, &skips).unwrap();
        prepared.apply_to(&mut tree, &BTreeSet::new()).unwrap();
        assert_eq!(tree["sample/src/reader.rs"], b"pub fn read() {}\n");
        assert!(!tree.contains_key("sample/src/reader/tests.rs"));
        assert!(prepare(&tree, &rules.table, &skips).err().unwrap().contains("stale subset module"));
    }

    #[test]
    fn a_public_orphan_needs_its_flag_and_zero_uses() {
        let (mut tree, mut rules) = fixture("mod reader; mod sibling;");
        tree.insert("sample/src/reader.rs".into(), b"pub fn wrapper() {}".to_vec());
        tree.insert("sample/src/sibling.rs".into(), Vec::new());
        let mut row = orphan("wrapper");
        row.item = "reader::wrapper".into();
        row.production = true;
        rules.table.orphans.push(row);
        assert!(prepare(&tree, &rules.table, &[]).err().unwrap().contains("must be private"));
        rules.table.orphans[0].public = true;
        let mut output = tree.clone();
        prepare(&tree, &rules.table, &[]).unwrap().apply_to(&mut output, &BTreeSet::new()).unwrap();
        assert!(output["sample/src/reader.rs"].is_empty());
        tree.insert("sample/src/sibling.rs".into(), b"fn uses() { crate::reader::wrapper(); }".to_vec());
        assert!(prepare(&tree, &rules.table, &[]).err().unwrap().contains("kept identifier wrapper"));
        tree.insert("sample/src/lib.rs".into(), b"pub mod reader; mod sibling;".to_vec());
        assert!(prepare(&tree, &rules.table, &[]).err().unwrap().contains("in a private module"));
    }

    fn orphan(name: &str) -> Orphan {
        Orphan { upstream: "sample".into(), item: format!("tests::{name}"), name: None,
            production: false, public: false, shadowed: None, trait_impl: None }
    }

    fn stops(tree: &Tree, rules: &Rules) -> Vec<Stop> {
        prepare_with_manifests(tree, &rules.table, &parse_skips(&rules.skips).unwrap(), Tree::new()).err().unwrap()
    }

    fn removal(item: &str, uses: &str) -> NamedRemoval {
        NamedRemoval { upstream: "sample".into(), item: item.into(), uses: uses.into(), reason: "original".into(), expected: 1 }
    }

    #[test]
    fn an_unignored_known_failure_stops() {
        let (mut tree, mut rules) = fixture("mod offset { mod tests; }");
        let path = "sample/src/offset/tests.rs";
        rules.table.known_failures.push(crate::table::KnownFailure {
            upstream: "sample".into(), test: "offset::tests::fails".into(), ignore: "#42".into(),
        });
        tree.insert(path.into(), br##"#[test] #[ignore = r#"pending #42"#] fn fails() {}"##.to_vec());
        prepare_with_manifests(&tree, &rules.table, &[], Tree::new()).unwrap_or_else(|s| panic!("{}", messages(&s)));
        for (source, expected) in [
            ("#[test] fn fails() {}", "upstream un-ignored offset::tests::fails"),
            (r#"#[ignore = "other"] #[test] fn fails() {}"#, "upstream un-ignored offset::tests::fails"),
            ("#[ignore] #[test] fn fails() {}", "upstream un-ignored offset::tests::fails"),
            ("#[test] fn sibling() {}", "offset::tests::fails is gone"),
        ] {
            tree.insert(path.into(), source.as_bytes().to_vec());
            let found = stops(&tree, &rules);
            assert_eq!(found.len(), 1);
            assert_eq!((found[0].class, found[0].who, found[0].message.as_str()), ("docs", crate::stops::Who::Architect, expected));
        }
    }

    fn watch_fixture() -> (Table, Pin) {
        let mut table = sample_rules();
        table.watches.push(Watch { file: "mesher.rs".into(), item: "split".into(), ported: "model.rs".into() });
        let meta = format!("commit = {:?}\ndate = \"2026-11-29\"\nsubject = \"pin\"\ntool = \"1\"\n[inventory]\n", "1".repeat(40));
        (table, Pin::read(meta.as_bytes()).unwrap())
    }

    #[test]
    fn a_watched_item_reports_formatting_only() {
        let (mut table, mut old) = watch_fixture();
        let dir = Path::new(".");
        let key = table.watches[0].key();
        let run = |new_source: &str| doc_status(&table, NEW, Some(&old), None, dir, |at, file| {
            assert_eq!(file, "mesher.rs");
            Ok(Some(if at == NEW { new_source } else { "pub(crate) fn split() { call(1); }" }.into()))
        }).unwrap();
        assert_eq!(run("fn sibling() {} pub(crate) fn split() { call(1); }").watches[&key], WatchStatus::Unchanged(old.commit.clone()));
        let formatted = run("pub(crate) fn split() {\n    call(1);\n}");
        assert_eq!(formatted.watches[&key], WatchStatus::Formatting(old.commit.clone()));
        old.commit = NEW.into();
        old.status = formatted;
        let stored = Pin::read(&old.encode().unwrap()).unwrap();
        for (previous, seed) in [(Some(&stored), None), (None, Some(&stored))] {
            let carried = doc_status(&table, NEW, previous, seed, dir, |_, _| panic!("carry read the pack")).unwrap();
            assert_eq!(carried, stored.status, "keep the original compared-from pin");
        }
        table.known_failures.push(crate::table::KnownFailure { upstream: "sample".into(), test: "old_test".into(), ignore: "#42".into() });
        let missing = doc_status(&table, NEW, None, None, dir, |_, _| panic!("missing seed read the pack")).unwrap_err();
        assert_eq!(missing.len(), 2);
        assert!(missing.iter().all(|s| s.class == "docs" && s.who == crate::stops::Who::Architect));
        assert!(messages(&missing).contains("sample::old_test") && messages(&missing).contains(&key));
    }

    #[test]
    fn a_changed_watched_item_stops_with_both_texts() {
        let (table, mut old) = watch_fixture();
        let tmp = crate::files::Scratch::new(&std::env::temp_dir(), "solidsync-watch").unwrap();
        let before = "pub(crate) fn split() { call(1); }";
        let after = "pub(crate) fn split() { call(2); }";
        let pack = tmp.0.join("pack");
        let file_text = |item: &str| format!("// outside the item\n{item}\nfn sibling() {{}}");
        let (from, to, third) = crate::stage::tests::pack_with_file(&pack, "mesher.rs", ["", &file_text(before), &file_text(after)]);
        old.commit = from;
        let upstream = crate::stage::open_pack(&pack, &tmp.0).unwrap();
        let read = |at: &str, path: &str| crate::stage::file_at(&upstream, at, path);
        assert!(read(&third, "mesher.rs").unwrap_err().contains("outside the pack"));
        assert!(read(&to, "assets/watch.rs").unwrap_err().contains("C2"));
        assert_eq!(read(&to, "missing.rs").unwrap(), None);
        let found = doc_status(&table, &to, Some(&old), None, &tmp.0, read).unwrap_err();
        assert_eq!((found[0].class, found[0].who), ("docs", crate::stops::Who::Architect));
        assert!(found[0].message.contains("mesher.rs::split") && found[0].message.contains("changed"));
        let evidence = tmp.0.join("watch/mesher.rs/split");
        assert_eq!(std::fs::read_to_string(evidence.join("old.rs")).unwrap(), before);
        assert_eq!(std::fs::read_to_string(evidence.join("new.rs")).unwrap(), after);
    }

    #[test]
    fn stale_orphans_are_all_listed_and_dropped() {
        let (mut tree, mut rules) = fixture("#[cfg(test)] mod tests { fn a() {} fn b() {} #[test] fn live() { a(); b(); } }");
        rules.table.orphans = ["a", "b", "gone"].map(orphan).into();
        let batch = stops(&tree, &rules);
        assert_eq!(batch.len(), 3);
        assert!(batch.iter().all(|s| matches!(s.fix, Some(Fix::DropOrphan { .. }))));
        let (mut prepared, fixes) = settle(&tree, &mut rules, NEW).unwrap();
        assert_eq!(fixes.len(), 3);
        assert!(rules.table.orphans.is_empty());
        let original = tree.clone();
        prepared.apply_to(&mut tree, &BTreeSet::new()).unwrap();
        assert_eq!(original, tree);
    }

    #[test]
    fn an_import_orphaned_by_a_cut_gets_a_row() {
        let lib = r#"#[cfg(test)] mod tests {
            use super::det::{self, sin};
            use std::fmt::Write;
            #[ignore] #[test] fn removed() { det::cos(); }
            #[test] fn live() { sin(); write!(String::new(), "test"); }
        }"#;
        let (mut tree, mut rules) = fixture(lib);
        let (mut prepared, fixes) = settle(&tree, &mut rules, NEW).unwrap();
        assert_eq!(fixes, [Fix::AddOrphan { upstream: "sample".into(), item: "tests::det".into(),
            name: Some("det".into()), users: vec!["tests::removed".into()] }]);
        prepared.apply_to(&mut tree, &BTreeSet::new()).unwrap();
        assert!(std::str::from_utf8(&tree["sample/src/lib.rs"]).unwrap().contains("use super::det::{sin};"));
        tree.insert("sample/src/lib.rs".into(), lib.replace("sin();", "sin(); det::cos();").into_bytes());
        assert!(stops(&tree, &rules).iter().any(|stop| stop.message.contains("stale, kept identifier det")));
    }

    #[test]
    fn a_helper_chain_settles_in_two_passes() {
        let (tree, mut rules) = fixture("#[cfg(test)] mod tests { fn a() {} fn b() { a(); } #[test] #[ignore] fn gone() { b(); } }");
        let (_, fixes) = settle(&tree, &mut rules, NEW).unwrap();
        let evidence = fixes.into_iter().map(|f| match f {
            Fix::AddOrphan { item, users, .. } => (item, users),
            other => panic!("unexpected {other:?}"),
        }).collect::<Vec<_>>();
        assert_eq!(evidence, [("tests::b".into(), vec!["tests::gone".into()]), ("tests::a".into(), vec!["tests::b".into()])]);
    }

    #[test]
    fn a_helper_with_an_unrelated_allow_is_orphaned_like_a_plain_one() {
        for quiet_attr in ["allow(dead_code)", "expect(unused)", "cfg_attr(unix, inline, allow(unused_variables, dead_code))"] {
            let (tree, mut rules) = fixture(&format!("#[cfg(test)] mod tests {{
                fn items_of() {{}}
                #[allow(clippy::disallowed_methods)] fn notched_cylinder() {{}}
                #[{quiet_attr}] fn quiet() {{}}
                #[test] #[ignore] fn removed() {{ items_of(); notched_cylinder(); quiet(); }}
            }}"));
            let (_, fixes) = settle(&tree, &mut rules, NEW).unwrap();
            assert_eq!(fixes, ["tests::items_of", "tests::notched_cylinder"].map(|item| Fix::AddOrphan {
                upstream: "sample".into(), item: item.into(), name: None, users: vec!["tests::removed".into()],
            }), "{quiet_attr}");
        }
    }

    #[test]
    fn a_caller_of_a_removed_helper_gets_a_remove_row() {
        let (tree, mut rules) = fixture("#[cfg(test)] mod tests { #[test] #[ignore] fn help() {} #[test] fn caller() { help(); } }");
        let (prepared, fixes) = settle(&tree, &mut rules, NEW).unwrap();
        assert!(matches!(&fixes[..], [Fix::AddRemove { item, uses, also, .. }]
            if item == "tests::caller" && uses == "tests::help" && also.is_empty()));
        assert_eq!((prepared.tests_before, prepared.tests_after, prepared.tests_lost), (1, 0, 1));
        rules.table.removals.clear();
        rules.table.orphans.push(orphan("missing"));
        let mixed = stops(&tree, &rules);
        assert_eq!(mixed.len(), 2);
        assert!(mixed.iter().any(|s| matches!(s.fix, Some(Fix::AddRemove { .. }))));
        assert!(mixed.iter().any(|s| matches!(s.fix, Some(Fix::DropOrphan { .. }))));
        let (tree, rules) = fixture("#[cfg(test)] mod tests { #[test] #[ignore] fn help() {} const PTR: fn() = help; }");
        let batch = stops(&tree, &rules);
        assert_eq!(batch.len(), 1);
        assert!(batch[0].fix.is_none() && batch[0].message.contains("tests::PTR -> tests::help"));
    }

    #[test]
    fn a_reviewed_fixture_helper_does_not_cost_the_rest_of_its_module() {
        let (mut tree, mut rules) = fixture("#[cfg(test)] mod tests;");
        let path = "sample/src/tests.rs";
        let original = "fn read() { std::fs::read(\"data\"); }\n#[test] fn loads() { read(); }\n\
            fn portable() {}\n#[test] fn keeps() { portable(); }";
        tree.insert(path.into(), original.as_bytes().to_vec());
        rules.skips = "sample tests::read fixture std::fs: reads external data".into();
        let (mut prepared, fixes) = settle(&tree, &mut rules, NEW).unwrap();
        assert!(matches!(&fixes[..], [Fix::AddRemove { item, uses, .. }] if item == "tests::loads" && uses == "tests::read"));
        let mut output = tree.clone();
        prepared.apply_to(&mut output, &BTreeSet::new()).unwrap();
        assert_eq!(std::str::from_utf8(&output[path]).unwrap().trim(), "fn portable() {}\n#[test] fn keeps() { portable(); }");
        for changed in [original.replace("std::fs::read", "load"), original.replace("std::fs::read", "serde_json::read"),
            original.replace("fn read()", "#[test] fn read()"), original.replace("fn portable() {}", "fn portable() { flate2::read(); }"),
            format!("{original}\nfn read() {{ std::fs::read(\"other\"); }}")] {
            tree.insert(path.into(), changed.into_bytes());
            assert!(stops(&tree, &rules).iter().any(|stop| stop.fix.is_none() && stop.message.contains("S1 fixture tests::read")));
        }
        // Several tokens: exactly the listed ones.
        tree.insert(path.into(), original.replace("\"data\"", "env!(\"CARGO_MANIFEST_DIR\")").into_bytes());
        for (tokens, clean) in [("std::fs+CARGO_MANIFEST_DIR", true), ("std::fs", false), ("std::fs+CARGO_MANIFEST_DIR+flate2", false)] {
            rules.skips = format!("sample tests::read fixture {tokens}: reads external data");
            let refused = prepare_with_manifests(&tree, &rules.table, &parse_skips(&rules.skips).unwrap(), Tree::new()).err();
            assert_eq!(refused.is_none_or(|stops| !messages(&stops).contains("S1 fixture tests::read")), clean, "{tokens}");
        }
        tree.insert(path.into(), original.as_bytes().to_vec());
        tree.insert("sample/src/lib.rs".into(), b"mod tests;".to_vec());
        assert!(stops(&tree, &rules).iter().any(|stop| stop.fix.is_none() && stop.message.contains("missing test-only helper")));
    }

    #[test]
    fn a_measured_skip_is_dropped_only_when_its_test_is_gone() {
        let (mut tree, mut rules) = fixture("#[cfg(test)] mod next { #[test] fn other() {} }");
        rules.skips = "sample old::cost slow measured 4 s\n".into();
        let batch = stops(&tree, &rules);
        assert!(matches!(&batch[..], [Stop { fix: Some(Fix::DropSkip { item, .. }), .. }] if item == "old::cost"));
        tree.insert("sample/src/lib.rs".into(), b"#[cfg(test)] mod next { #[test] fn cost() {} }".to_vec());
        let batch = stops(&tree, &rules);
        assert_eq!(batch.len(), 1);
        assert!(batch[0].fix.is_none() && batch[0].message.contains("sample next::cost slow measured 4 s"));

        let (tree, mut rules) = fixture("#[cfg(test)] mod clean {} #[cfg(test)] mod fixtures {
            fn helper() { serde_json::read(); } #[test] fn uses_it() { helper(); } }");
        rules.skips = "sample clean module previous fixture\n".into();
        let (prepared, fixes) = settle(&tree, &mut rules, NEW).unwrap();
        assert_eq!(fixes.len(), 2);
        assert!(fixes.iter().any(|f| matches!(f, Fix::DropSkip { item, .. } if item == "clean")));
        assert!(fixes.iter().any(|f| matches!(f, Fix::AddModuleSkip { item, .. } if item == "fixtures")));
        assert_eq!((prepared.tests_before, prepared.tests_after, prepared.tests_lost), (1, 0, 1));
    }

    #[test]
    fn rows_that_flip_twice_stop() {
        let (_, mut rules) = fixture("");
        rules.table.removals.push(removal("caller", "help"));
        let drop = Fix::DropRemove { upstream: "sample".into(), item: "caller".into() };
        let add = Fix::AddRemove { upstream: "sample".into(), item: "caller".into(), uses: "help".into(), also: vec![] };
        for (one, two) in [(&drop, &add), (&add, &drop)] {
            let mut changes = Changes::default();
            changes.record(one, &rules.table).unwrap();
            let stop = changes.record(two, &rules.table).unwrap_err();
            assert!(stop.fix.is_none() && stop.message.contains("rules do not settle: remove sample caller"));
        }
    }

    #[test]
    fn the_1129_stops_settle() {
        let (tree, mut rules) = fixture("mod offset { #[cfg(test)] mod tests {
            #[test] fn basin() { let integral = |x: i32| x; assert_eq!(integral(1), 1); }
        } }");
        rules.table.orphans = ["disc_segment", "integral", "discs_overlap"].map(|name| {
            let mut row = orphan(name);
            row.item = format!("offset::tests::{name}");
            row
        }).into();
        rules.table.orphans[1].shadowed = Some(1);
        let batch = settle(&tree, &mut rules, NEW).err().unwrap();
        assert_eq!(batch.len(), 3);
        assert_eq!(batch.iter().filter(|s| matches!(s.fix, Some(Fix::DropOrphan { .. }))).count(), 2);
        assert!(batch.iter().any(|s| s.fix.is_none() && s.message.contains("integral") && s.message.contains("expected exactly 1 item, found 0")));
        assert_eq!(rules.table.orphans.len(), 3, "a mixed batch needs review");
    }

    #[test]
    fn an_owner_with_two_removed_causes_gets_one_row() {
        let (tree, mut rules) = fixture("#[cfg(test)] mod tests {
            #[test] #[ignore] fn b_help() {} #[test] #[ignore] fn a_help() {}
            #[test] fn caller() { b_help();
                a_help(); b_help(); }
        }");
        let (prepared, fixes) = settle(&tree, &mut rules, NEW).unwrap();
        assert_eq!(fixes, [Fix::AddRemove { upstream: "sample".into(), item: "tests::caller".into(),
            uses: "tests::a_help".into(), also: vec!["tests::b_help".into()] }]);
        assert_eq!(rules.table.removals.len(), 1);
        assert_eq!(rules.table.removals[0].reason, "Uses removed tests::a_help; also tests::b_help. (auto, 222222222222)");
        for site in ["3 tests::caller -> tests::b_help", "4 tests::caller -> tests::a_help", "4 tests::caller -> tests::b_help"] {
            assert!(prepared.evidence[0].contains(site));
        }
        prepare(&tree, &rules.table, &[]).unwrap();
    }

    #[test]
    fn a_remove_row_whose_cause_came_back_is_retargeted() {
        let (tree, mut rules) = fixture("#[cfg(test)] mod tests {
            pub fn a_help() {} #[test] #[ignore] fn b_help() {}
            #[test] fn caller() { a_help(); b_help(); }
        }");
        rules.table.removals.push(removal("tests::caller", "tests::a_help"));
        let (_, fixes) = settle(&tree, &mut rules, NEW).unwrap();
        assert_eq!(fixes, [Fix::RetargetRemove { upstream: "sample".into(), item: "tests::caller".into(), uses: "tests::b_help".into(), also: Vec::new() }]);
        let text = "# owner\r\n[[remove]]\r\nupstream = \"sample\"\r\nitem = \"tests::caller\"\r\n  reason= \"original\" # reviewed\r\nexpected = 1\r\nuses = \"tests::a_help\"";
        let (written, _) = fix::apply_text(text, "", &fixes, NEW).unwrap();
        assert_eq!(written, text.replace("tests::a_help", "tests::b_help").replace("original", &rules.table.removals[0].reason));
        assert_eq!(rules.table.removals[0].uses, "tests::b_help");
    }

    #[test]
    fn a_person_owner_lists_all_its_causes_once() {
        let (tree, rules) = fixture("#[cfg(test)] mod tests {
            #[test] #[ignore] fn b() {} #[test] #[ignore] fn a() {}
            const BOTH: [fn(); 2] = [b, a];
        }");
        let batch = stops(&tree, &rules);
        assert_eq!(batch.len(), 1);
        assert!(batch[0].fix.is_none());
        for cause in ["a", "b"] { assert!(batch[0].message.contains(&format!("tests::BOTH -> tests::{cause}"))); }
    }
}
