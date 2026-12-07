use super::{qualify, Source, ROOT};
use crate::modules::Graph;
use crate::rules::{ancestors, contains, outer_ranges, parent_path, File};
use crate::table::Orphan;
use crate::stops::{Fix, Stop};
use relax_lex::lexer::T;
use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;

fn within(module: &str, root: &str) -> bool {
    root.is_empty() || module == root || module.strip_prefix(root).is_some_and(|s| s.starts_with("::"))
}

struct Target<'a> {
    rule: &'a Orphan,
    file: &'a str,
    keyword: usize,
    span: Range<usize>,
    scope: String,
    public: bool,
}

impl Orphan {
    fn label(&self) -> String {
        match &self.name {
            Some(name) => format!("O1 {} (name {name})", self.item),
            None => format!("O1 {}", self.item),
        }
    }
}

// Production items need not be in S1's test-item index. Look only at
// module item boundaries in files that can declare the configured path.
fn locate<'a>(rule: &'a Orphan, files: &BTreeMap<&'a str, File<'_>>, graph: &Graph,
    cfg_modules: &BTreeSet<String>) -> Result<Option<Target<'a>>, String>
{
    let module = parent_path(&rule.item);
    let mut found = None;
    for (&path, file) in files {
        if graph.deleted.contains(path) || !file.modules.iter().any(|m| within(module, m)) { continue; }
        let s = &file.source;
        for start in 0..s.toks.len() {
            if !s.module_scope(start) || !s.item_boundary(start) || s.in_macro(start) { continue; }
            if s.attr(start) == Some(start + 2) { continue; } // Inner attributes belong to the module.
            let head = s.after_attrs(start);
            let keyword = s.item_head(head);
            let kind = s.kind(keyword);
            if !matches!(kind, T::KwUse | T::KwFn | T::KwStatic | T::KwStruct | T::KwConst) { continue; }
            if contains(&file.cuts, s.toks[keyword].lo as usize) { continue; }
            let local = s.item_path(keyword);
            if !file.modules.iter().any(|m| qualify(m, &local) == rule.item) { continue; }
            let end = s.item(head, s.limit(start)).map_err(|e| format!("{}: {e}", rule.label()))?
                .ok_or_else(|| format!("{}: unrecognised item", rule.label()))?;
            if let (T::KwUse, Some(name)) = (kind, rule.name.as_deref()) {
                // A module import and a grouped use from it share their item path.
                // Look for its bound leaf with the same walker that cuts it.
                let mut present = false;
                prune_use(s, keyword + 1..end - 1, &mut |leaf| { present |= leaf == name; false }, &mut Vec::new());
                if !present { continue; }
            }
            if found.is_some() || file.modules.len() != 1 {
                return Err(format!("{}: ambiguous item at {path}:{}", rule.label(), s.line(keyword)));
            }
            if rule.name.is_some() != (kind == T::KwUse) {
                return Err(format!("{}: only use items require a name", rule.label()));
            }
            let public = s.kind(head) == T::KwPub;
            let test = ancestors(module).any(|p| cfg_modules.contains(p)) ||
                file.scan.items.iter().any(|i| i.cfg && i.span.contains(&(s.toks[keyword].lo as usize)));
            if rule.production && public && !rule.public { return Err(format!("{}: production item must be private", rule.label())); }
            if rule.public && (!public || test || !in_private_module(module, files, graph)) {
                return Err(format!("{}: public orphan requires a public production item in a private module", rule.label()));
            }
            if !test && !rule.production { return Err(format!("{}: production item requires scope = \"production\"", rule.label())); }
            let scope = if rule.public { "" } else if !public { module } else {
                match (s.kind(head + 1), s.kind(head + 2), s.kind(head + 3)) {
                    (T::OpenParen, T::KwSuper, T::CloseParen) => parent_path(module),
                    (T::OpenParen, T::KwSelfValue, T::CloseParen) => module,
                    _ => "",
                }
            };
            found = Some(Target { rule, file: path, keyword, public, scope: scope.into(),
                span: s.toks[start].lo as usize..s.end(end) });
        }
    }
    Ok(found)
}

// Locate a private module declaration on the actual route (including #[path]
// and inline modules). A private leaf name elsewhere is insufficient.
fn in_private_module(module: &str, files: &BTreeMap<&str, File<'_>>, graph: &Graph) -> bool {
    files.iter().any(|(&path, file)| {
        if graph.deleted.contains(path) { return false; }
        let s = &file.source;
        (0..s.toks.len()).any(|i| {
            if s.kind(i) != T::KwMod || !s.module_scope(i) || s.in_macro(i) || s.in_attribute(i)
                || contains(&file.cuts, s.toks[i].lo as usize) { return false; }
            // A plain mod declaration is private. Restricted pub visibility
            // also keeps the module inside the crate.
            if i > 0 && s.kind(i - 1) == T::KwPub { return false; }
            let local = s.item_path(i);
            file.modules.iter().any(|m| within(module, &qualify(m, &local)))
        })
    })
}

// Return whether every leaf of this use tree goes. Only emit cuts at
// boundaries with surviving siblings, so nested groups and adjacent
// entries cannot leave an empty path or claim the same comma twice.
fn prune_use(s: &Source<'_>, tokens: Range<usize>, remove: &mut impl FnMut(&str) -> bool,
    cuts: &mut Vec<Range<usize>>) -> bool
{
    let mut i = tokens.start;
    while i < tokens.end && s.kind(i) != T::OpenBrace { i += 1; }
    if i == tokens.end {
        let mut leaf = s.word(i - 1);
        if leaf == "self" {
            let mut open = s.parent[i - 1];
            while open != ROOT {
                if open >= 2 && s.kind(open - 1) == T::PathSep { leaf = s.word(open - 2); break; }
                open = s.parent[open];
            }
        }
        return remove(leaf);
    }
    let close = s.mate[i];
    let mut child = i + 1;
    let mut runs: Vec<Range<usize>> = Vec::new();
    let mut all = true;
    while child < close {
        let mut end = child;
        while end < close && s.kind(end) != T::Comma { end = s.after(end); }
        if prune_use(s, child..end, remove, cuts) {
            if let Some(last) = runs.last_mut().filter(|r| r.end + 1 == child) {
                last.end = end;
            } else { runs.push(child..end); }
        } else { all = false; }
        child = end + 1;
    }
    if all { return true; }
    for run in runs {
        let (first, end) = if s.kind(run.end) == T::Comma {
            (run.start, run.end + 1)
        } else { (run.start - 1, run.end) };
        let mut hi = s.end(end);
        if s.kind(end - 1) == T::Comma && end < close {
            let next = s.toks[end].lo as usize;
            if s.src[hi..next].bytes().all(|b| matches!(b, b' ' | b'\t')) { hi = next; }
        }
        cuts.push(s.toks[first].lo as usize..hi);
    }
    false
}

fn can_name_module_item(s: &Source<'_>, i: usize, module_names: &BTreeSet<String>) -> bool {
    if i == 0 || s.kind(i - 1) != T::PathSep { return true; }
    if i < 2 { return false; }
    match s.kind(i - 2) {
        T::KwSelfValue | T::KwSuper | T::KwCrate => true,
        T::Ident | T::RawIdent => module_names.contains(s.word(i - 2)),
        _ => false,
    }
}

// Find the innermost item containing the token. A nested item cannot capture a local,
// and an item header (including the name it declares) is outside its function body.
fn owning_fn(s: &Source<'_>, i: usize) -> Option<usize> {
    if s.in_macro(i) || s.in_attribute(i) { return None; }
    for start in (0..=i).rev().filter(|&j| s.item_boundary(j) && s.limit(j) > i) {
        let head = s.item_head(s.after_attrs(start));
        let Some(end) = s.item(head, s.limit(start)).ok()? else { continue; };
        if end <= i { continue; }
        return (s.kind(head) == T::KwFn && super::name(s.kind(head + 1))
            && s.kind(end - 1) == T::CloseBrace && s.mate[end - 1] < i).then_some(head);
    }
    None
}

fn stale(rule: &Orphan, public: bool, message: String) -> Stop {
    let fix = (!public && !rule.production && rule.trait_impl.is_none() && rule.shadowed.is_none()).then(|| {
        Fix::DropOrphan { upstream: rule.upstream.clone(), item: rule.item.clone(), name: rule.name.clone() }
    });
    Stop::rule("O1", message, fix)
}

// A token which can name a module item can see a private name in its
// module and any ancestor, including the crate root. O1 and discovery use
// this same predicate, with cut membership supplied by their callers.
fn token_scopes<'a>(s: &Source<'_>, i: usize, modules: &'a [String], module_names: &BTreeSet<String>)
    -> impl Iterator<Item = (&'a str, String)> + 'a
{
    let local = can_name_module_item(s, i, module_names).then(|| s.scope(i));
    modules.iter().filter_map(move |m| Some((m.as_str(), qualify(m, local.as_ref()?))))
}

fn visible_scopes(module: &str) -> impl Iterator<Item = &str> {
    ancestors(module).chain((!module.is_empty()).then_some(""))
}

pub(crate) fn remove<'a>(rules: &[&'a Orphan], files: &BTreeMap<&'a str, File<'_>>,
    graph: &Graph, cfg_modules: &BTreeSet<String>, module_names: &BTreeSet<String>,
    stops: &mut Vec<Stop>) -> Result<BTreeMap<&'a str, Vec<Range<usize>>>, String>
{
    let mut cuts = BTreeMap::<&str, Vec<Range<usize>>>::new();
    let mut items = BTreeMap::new();
    let mut targets = Vec::new();
    for &rule in rules {
        let target = match locate(rule, files, graph, cfg_modules) {
            Ok(Some(target)) => target,
            Ok(None) => {
                stops.push(stale(rule, false, format!("{}: expected exactly 1 item, found 0", rule.label())));
                continue;
            }
            Err(message) => { stops.push(Stop::rule("O1", message, None)); continue; }
        };
        items.entry((target.file, target.keyword)).or_insert_with(Vec::new).push(targets.len());
        targets.push(target);
    }
    let mut invalid_names = BTreeSet::new();
    let mut invalid_items = BTreeSet::new();
    for ((path, keyword), entries) in items {
        let file = &files[path];
        let pending = cuts.entry(path).or_insert_with(|| file.cuts.clone());
        let first = &targets[entries[0]];
        if let Some(trait_name) = &first.rule.trait_impl {
            let s = &file.source;
            if first.rule.production || s.kind(keyword) != T::KwStruct {
                stops.push(Stop::rule("O1", format!("{}: trait_impl requires a test struct", first.rule.label()), None));
                invalid_items.insert((path, keyword));
                continue;
            }
            let type_name = s.word(keyword + 1);
            let mut implementations = Vec::new();
            for start in 0..s.toks.len() {
                if s.parent[start] != s.parent[keyword] || !s.item_boundary(start) || s.in_macro(start) { continue; }
                let head = s.after_attrs(start);
                if s.kind(head) != T::KwImpl || s.word(head + 1) != trait_name || s.kind(head + 2) != T::KwFor
                    || s.word(head + 3) != type_name
                    || contains(&file.cuts, s.toks[head].lo as usize) { continue; }
                let mut body = head + 4;
                if s.kind(body) == T::Lt && s.text(body + 1) == "'_" && s.kind(body + 2) == T::Gt {
                    body += 3;
                }
                if s.kind(body) == T::OpenBrace {
                    implementations.push(s.toks[start].lo as usize..s.end(s.mate[body] + 1));
                }
            }
            if implementations.len() != 1 {
                stops.push(Stop::rule("O1", format!("{}: expected one impl {trait_name} for {type_name}, found {}", first.rule.label(), implementations.len()), None));
                invalid_items.insert((path, keyword));
                continue;
            }
            pending.extend(implementations);
        }
        let mut whole = true;
        if file.source.kind(keyword) == T::KwUse {
            let mut names = BTreeMap::new();
            for &i in &entries {
                let entry = targets[i].rule;
                if names.insert(entry.name.as_deref().unwrap(), 0).is_some() {
                    stops.push(Stop::rule("O1", format!("{}: duplicate entry", entry.label()), None));
                    invalid_names.insert((path, keyword, entry.name.as_deref().unwrap()));
                }
            }
            let s = &file.source;
            let semi = s.toks.partition_point(|t| (t.hi as usize) < first.span.end);
            whole = prune_use(s, keyword + 1..semi, &mut |leaf| {
                if let Some(count) = names.get_mut(leaf) { *count += 1; true } else { false }
            }, pending);
            for (name, count) in names {
                if count != 1 {
                    let rule = entries.iter().map(|&i| targets[i].rule).find(|r| r.name.as_deref() == Some(name)).unwrap();
                    let message = format!("{}: expected exactly 1 name, found {count}", rule.label());
                    stops.push(if count == 0 { stale(rule, first.public, message) } else { Stop::rule("O1", message, None) });
                    invalid_names.insert((path, keyword, name));
                }
            }
        } else if entries.len() != 1 {
            stops.push(Stop::rule("O1", format!("{}: duplicate entry", first.rule.label()), None));
            invalid_items.insert((path, keyword));
            continue;
        }
        if whole { pending.push(first.span.clone()); }
    }
    for pending in cuts.values_mut() { outer_ranges(pending)?; }

    for target in &targets {
        let rule = target.rule;
        let name = rule.name.as_deref().unwrap_or_else(|| rule.item.rsplit("::").next().unwrap());
        if invalid_items.contains(&(target.file, target.keyword)) || invalid_names.contains(&(target.file, target.keyword, name)) { continue; }
        if name == "*" {
            if rule.shadowed.unwrap_or(0) > 0 {
                stops.push(Stop::rule("O1", format!("{}: a glob has zero shadowing bindings", rule.label()), None));
                continue;
            }
            let file = &files[target.file];
            let s = &file.source;
            let open = s.parent[target.keyword];
            let mut i = if open == ROOT { 0 } else { open + 1 };
            while i < s.limit(target.keyword) {
                if contains(&cuts[target.file], s.toks[i].lo as usize) || s.kind(i) == T::DocComment && !s.outer_doc(i) {
                    i = s.after(i);
                } else if s.attr(i) == Some(i + 2) && s.word(i + 3) == "allow" &&
                    (i + 4..s.mate[i + 2]).all(|t| matches!(s.kind(t), T::Ident | T::PathSep | T::Comma | T::OpenParen | T::CloseParen)) {
                    i = s.after(i + 2);
                } else {
                    stops.push(stale(rule, target.public, format!("{}: stale glob, kept content in {}:{}", rule.label(), target.file, s.line(target.keyword))));
                    break;
                }
            }
            continue;
        }
        let mut count = 0;
        // A bare name matching a declared constant or constructor can be a pattern instead of a binding.
        let value_name = matches!(files[target.file].source.kind(target.keyword), T::KwFn | T::KwUse);
        let binding = qualify(parent_path(&rule.item), name);
        let mut kept = false;
        'search: for (&path, file) in files.iter() {
            if graph.deleted.contains(path) || !file.modules.iter().any(|m| within(m, &target.scope) || within(&target.scope, m)) { continue; }
            let s = &file.source;
            let mut bindings = Vec::new();
            for (i, tok) in s.toks.iter().enumerate() {
                // In `use super::common::{self, other}` the group prefix names
                // the parent's module. It is not a user of the local self binding.
                let pos = tok.lo as usize;
                if tok.kind.is_ident_like() && s.word(i) == name && !contains(cuts.get(path).unwrap_or(&file.cuts), pos)
                    && !(rule.name.is_some() && path == target.file && target.span.contains(&pos)
                        && s.kind(i + 1) == T::PathSep && !s.reference(i, &file.modules[0]).contains(&binding))
                    && token_scopes(s, i, &file.modules, module_names)
                        .any(|(_, scope)| visible_scopes(&scope).any(|m| m == target.scope))
                {
                    if rule.shadowed.is_some() && value_name && i > 0 {
                        if let Some(owner) = owning_fn(s, i) {
                            let prev = s.kind(i - 1);
                            if prev == T::KwLet && s.item_boundary(i - 1) && s.context(s.parent[i]) == super::Context::Block
                                && matches!(s.kind(i + 1), T::Eq | T::Colon | T::Semi) {
                                if let Ok(end) = s.semi(i, s.limit(i)) {
                                    bindings.push((owner, end..s.limit(i)));
                                    count += 1;
                                    continue;
                                }
                            } else if !matches!(prev, T::PathSep | T::Dot | T::KwLet | T::KwMut | T::KwRef)
                                && !matches!(s.kind(i + 1), T::PathSep | T::Not)
                                && bindings.iter().any(|(f, scope)| *f == owner && scope.contains(&i)) { continue; }
                        }
                    }
                    stops.push(stale(rule, target.public, format!("{}: stale, kept identifier {name} at {path}:{}", rule.label(), s.line(i))));
                    kept = true;
                    break 'search;
                }
            }
        }
        if kept { continue; }
        if let Some(n) = rule.shadowed {
            if count != n { stops.push(Stop::rule("O1", format!("{}: expected {n} shadowing let bindings, found {count}", rule.label()), None)); }
        }
    }
    Ok(cuts)
}

fn suppresses_dead_code(s: &Source<'_>, attr: Range<usize>) -> bool {
    let paren = attr.start + 1;
    if s.kind(paren) != T::OpenParen || s.after(paren) != attr.end { return false; }
    let conditional = match s.word(attr.start) {
        "allow" | "expect" => false,
        "cfg_attr" => true,
        _ => return false,
    };
    let mut arg = paren + 1;
    let close = s.mate[paren];
    while arg < close {
        let mut end = arg;
        while end < close && s.kind(end) != T::Comma { end = s.after(end); }
        if conditional {
            // cfg_attr's first argument is its predicate; the rest are attributes.
            if arg != paren + 1 && suppresses_dead_code(s, arg..end) { return true; }
        } else if end == arg + 1 && matches!(s.word(arg), "dead_code" | "unused") { return true; }
        arg = end + 1;
    }
    false
}

// Index candidates once, then visit tokens once. Only equal names need O1's
// scope test. A cut through one leaf of a grouped import leaves its siblings.
pub(crate) fn unused(krate: &str, files: &BTreeMap<&str, File<'_>>, graph: &Graph,
    cfg_modules: &BTreeSet<String>, module_names: &BTreeSet<String>, rules: &[&Orphan]) -> Vec<Stop> {
    struct Candidate<'a> {
        file: &'a str,
        item: String,
        span: Range<usize>,
        import: bool,
        kept: bool,
        users: BTreeSet<String>,
    }
    let mut names = BTreeMap::<String, BTreeMap<String, Vec<Candidate<'_>>>>::new();
    for (&path, file) in files {
        if graph.deleted.contains(path) || file.modules.len() != 1 { continue; }
        let route = &file.modules[0];
        let s = &file.source;
        for item in &file.scan.items {
            let kind = s.kind(item.keyword);
            if item.test || !matches!(kind, T::KwUse | T::KwFn | T::KwConst | T::KwStatic)
                || !s.module_scope(item.keyword) || contains(&file.cuts, s.toks[item.keyword].lo as usize) { continue; }
            let key = qualify(route, &item.path);
            if !item.cfg && !ancestors(parent_path(&key)).any(|p| cfg_modules.contains(p)) { continue; }
            let first = s.toks.partition_point(|t| (t.lo as usize) < item.span.start);
            let head = s.after_attrs(first);
            if s.kind(head) == T::KwPub || (first..head).filter_map(|i| s.attr(i)).any(|open|
                s.parent[open] == s.parent[head] && suppresses_dead_code(s, open + 1..s.mate[open])) { continue; }
            let import = kind == T::KwUse;
            let leaves = if import { s.use_names(item, route).0 } else { vec![key.rsplit("::").next().unwrap().into()] };
            for name in leaves {
                if name == "_" || rules.iter().any(|r| r.item == key && r.name.as_deref() == Some(&name)) { continue; }
                names.entry(name).or_default().entry(parent_path(&key).into()).or_default().push(Candidate {
                    file: path, item: key.clone(), span: item.span.clone(), import, kept: false, users: BTreeSet::new(),
                });
            }
        }
    }
    let mut stops = Vec::new();
    for (&path, file) in files {
        let s = &file.source;
        for (i, tok) in s.toks.iter().enumerate() {
            if !tok.kind.is_ident_like() { continue; }
            let Some(scopes) = names.get_mut(s.word(i)) else { continue; };
            let pos = tok.lo as usize;
            let cut = graph.deleted.contains(path) || contains(&file.cuts, pos);
            for (module, route) in token_scopes(s, i, &file.modules, module_names) {
                for scope in visible_scopes(&route) {
                    let Some(candidates) = scopes.get_mut(scope) else { continue; };
                    for candidate in candidates {
                        if candidate.kept || candidate.file == path && candidate.span.contains(&pos) { continue; }
                        if cut {
                            let user = file.owner(pos).map_or_else(|| route.clone(), |item| {
                                qualify(module, &item.path)
                            });
                            candidate.users.insert(user);
                        } else { candidate.kept = true; }
                    }
                }
            }
        }
    }
    for (name, scopes) in names {
        for candidate in scopes.into_values().flatten() {
            if candidate.kept || candidate.users.is_empty() { continue; }
            let users = candidate.users.into_iter().collect::<Vec<_>>();
            let message = format!("O1 {}: {name} used only by removed {}", candidate.item, users.join(", "));
            let fix = Fix::AddOrphan { upstream: krate.into(), item: candidate.item,
                name: candidate.import.then(|| name.clone()), users };
            stops.push(Stop::rule("O1", message, Some(fix)));
        }
    }
    stops
}
