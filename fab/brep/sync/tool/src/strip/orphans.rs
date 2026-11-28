use super::{qualify, Source, ROOT};
use crate::modules::Graph;
use crate::rules::{ancestors, contains, outer_ranges, parent_path, File};
use crate::table::Orphan;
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
    cfg_modules: &BTreeSet<String>) -> Result<Target<'a>, String>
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
            if found.is_some() || file.modules.len() != 1 {
                return Err(format!("{}: ambiguous item at {path}:{}", rule.label(), s.line(keyword)));
            }
            if rule.name.is_some() != (kind == T::KwUse) {
                return Err(format!("{}: only use items require a name", rule.label()));
            }
            let public = s.kind(head) == T::KwPub;
            let test = ancestors(module).any(|p| cfg_modules.contains(p)) ||
                file.scan.items.iter().any(|i| i.cfg && i.span.contains(&(s.toks[keyword].lo as usize)));
            if rule.production && public { return Err(format!("{}: production item must be private", rule.label())); }
            if !test && !rule.production { return Err(format!("{}: production item requires scope = \"production\"", rule.label())); }
            let scope = if !public { module } else {
                match (s.kind(head + 1), s.kind(head + 2), s.kind(head + 3)) {
                    (T::OpenParen, T::KwSuper, T::CloseParen) => parent_path(module),
                    (T::OpenParen, T::KwSelfValue, T::CloseParen) => module,
                    _ => "",
                }
            };
            let end = s.item(head, s.limit(start)).map_err(|e| format!("{}: {e}", rule.label()))?
                .ok_or_else(|| format!("{}: unrecognised item", rule.label()))?;
            found = Some(Target { rule, file: path, keyword, scope: scope.into(),
                span: s.toks[start].lo as usize..s.end(end) });
        }
    }
    found.ok_or_else(|| format!("{}: expected exactly 1 item, found 0", rule.label()))
}

// Return whether every leaf of this use tree goes. Only emit cuts at
// boundaries with surviving siblings, so nested groups and adjacent
// entries cannot leave an empty path or claim the same comma twice.
fn prune_use(s: &Source<'_>, tokens: Range<usize>, names: &mut BTreeMap<&str, usize>,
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
        if let Some(count) = names.get_mut(leaf) { *count += 1; return true; }
        return false;
    }
    let close = s.mate[i];
    let mut child = i + 1;
    let mut runs: Vec<Range<usize>> = Vec::new();
    let mut all = true;
    while child < close {
        let mut end = child;
        while end < close && s.kind(end) != T::Comma { end = s.after(end); }
        if prune_use(s, child..end, names, cuts) {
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

pub(crate) fn remove<'a>(rules: &[&'a Orphan], files: &mut BTreeMap<&'a str, File<'_>>,
    graph: &Graph, cfg_modules: &BTreeSet<String>, module_names: &BTreeSet<String>) -> Result<Vec<String>, String>
{
    let mut items = BTreeMap::new();
    let mut targets = Vec::new();
    for &rule in rules {
        let target = locate(rule, files, graph, cfg_modules)?;
        items.entry((target.file, target.keyword)).or_insert_with(Vec::new).push(targets.len());
        targets.push(target);
    }
    let mut changed = BTreeSet::new();
    for ((path, keyword), entries) in items {
        let file = files.get_mut(path).unwrap();
        let first = &targets[entries[0]];
        if let Some(trait_name) = &first.rule.trait_impl {
            let s = &file.source;
            if first.rule.production || s.kind(keyword) != T::KwStruct {
                return Err(format!("{}: trait_impl requires a test struct", first.rule.label()));
            }
            let type_name = s.word(keyword + 1);
            let mut implementations = Vec::new();
            for start in 0..s.toks.len() {
                if s.parent[start] != s.parent[keyword] || !s.item_boundary(start) || s.in_macro(start) { continue; }
                let head = s.after_attrs(start);
                if s.kind(head) != T::KwImpl || s.word(head + 1) != trait_name || s.kind(head + 2) != T::KwFor
                    || s.word(head + 3) != type_name || s.kind(head + 4) != T::OpenBrace
                    || contains(&file.cuts, s.toks[head].lo as usize) { continue; }
                implementations.push(s.toks[start].lo as usize..s.end(s.mate[head + 4] + 1));
            }
            if implementations.len() != 1 {
                return Err(format!("{}: expected one impl {trait_name} for {type_name}, found {}", first.rule.label(), implementations.len()));
            }
            file.cuts.extend(implementations);
        }
        let mut whole = true;
        if file.source.kind(keyword) == T::KwUse {
            let mut names = BTreeMap::new();
            for i in entries {
                let entry = targets[i].rule;
                if names.insert(entry.name.as_deref().unwrap(), 0).is_some() {
                    return Err(format!("{}: duplicate entry", entry.label()));
                }
            }
            let s = &file.source;
            let semi = s.toks.partition_point(|t| (t.hi as usize) < first.span.end);
            whole = prune_use(s, keyword + 1..semi, &mut names, &mut file.cuts);
            for (name, count) in names {
                if count != 1 { return Err(format!("O1 {} (name {name}): expected exactly 1 name, found {count}", first.rule.item)); }
            }
        } else if entries.len() != 1 { return Err(format!("{}: duplicate entry", first.rule.label())); }
        if whole { file.cuts.push(first.span.clone()); }
        changed.insert(path.to_owned());
    }
    for path in &changed { outer_ranges(&mut files.get_mut(path.as_str()).unwrap().cuts)?; }

    for target in &targets {
        let rule = target.rule;
        let name = rule.name.as_deref().unwrap_or_else(|| rule.item.rsplit("::").next().unwrap());
        if name == "*" {
            if rule.shadowed.unwrap_or(0) > 0 { return Err(format!("{}: a glob has zero shadowing bindings", rule.label())); }
            let file = &files[target.file];
            let s = &file.source;
            let open = s.parent[target.keyword];
            let mut i = if open == ROOT { 0 } else { open + 1 };
            while i < s.limit(target.keyword) {
                if contains(&file.cuts, s.toks[i].lo as usize) || s.kind(i) == T::DocComment && !s.outer_doc(i) {
                    i = s.after(i);
                } else if s.attr(i) == Some(i + 2) && s.word(i + 3) == "allow" &&
                    (i + 4..s.mate[i + 2]).all(|t| matches!(s.kind(t), T::Ident | T::PathSep | T::Comma | T::OpenParen | T::CloseParen)) {
                    i = s.after(i + 2);
                } else {
                    return Err(format!("{}: stale glob, kept content in {}:{}", rule.label(), target.file, s.line(target.keyword)));
                }
            }
            continue;
        }
        let mut count = 0;
        // A bare name matching a declared constant or constructor can be a pattern instead of a binding.
        let value_name = matches!(files[target.file].source.kind(target.keyword), T::KwFn | T::KwUse);
        for (&path, file) in files.iter() {
            if graph.deleted.contains(path) || !file.modules.iter().any(|m| within(m, &target.scope) || within(&target.scope, m)) { continue; }
            let s = &file.source;
            let mut bindings = Vec::new();
            for (i, tok) in s.toks.iter().enumerate() {
                if tok.kind.is_ident_like() && s.word(i) == name && !contains(&file.cuts, tok.lo as usize)
                    && can_name_module_item(s, i, module_names)
                    && file.modules.iter().any(|m| within(&qualify(m, &s.scope(i)), &target.scope))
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
                    return Err(format!("{}: stale, kept identifier {name} at {path}:{}", rule.label(), s.line(i)));
                }
            }
        }
        if let Some(n) = rule.shadowed {
            if count != n { return Err(format!("{}: expected {n} shadowing let bindings, found {count}", rule.label())); }
        }
    }
    Ok(changed.into_iter().collect())
}
