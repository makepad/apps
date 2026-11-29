use crate::config::{self, Row, Value};
use crate::rules::parse_skips;
use crate::stops::Fix;
use crate::table::{NamedRemoval, Orphan, Rules};
use std::ops::Range;

type Key<'a> = (&'static str, &'a str, &'a str, Option<&'a str>);

impl Fix {
    pub(crate) fn key(&self) -> Key<'_> {
        match self {
            Self::DropOrphan { upstream, item, name } | Self::AddOrphan { upstream, item, name, .. } =>
                ("orphan", upstream, item, name.as_deref()),
            Self::DropRemove { upstream, item } | Self::AddRemove { upstream, item, .. } |
                Self::RetargetRemove { upstream, item, .. } => ("remove", upstream, item, None),
            Self::DropSkip { krate, item } | Self::AddModuleSkip { krate, item, .. } => ("skip", krate, item, None),
        }
    }
}

pub fn reason(fix: &Fix, pin: &str) -> Option<String> {
    let text = match fix {
        Fix::AddRemove { uses, also, .. } | Fix::RetargetRemove { uses, also, .. } => {
            let others = if also.is_empty() { String::new() } else { format!("; also {}", also.join(", ")) };
            format!("Uses removed {uses}{others}.")
        }
        Fix::AddOrphan { users, .. } => {
            let listed = users.len().min(3);
            let more = if listed < users.len() { format!(" and {} more", users.len() - listed) } else { String::new() };
            format!("Unused after the removal of {}{more}.", users[..listed].join(", "))
        }
        Fix::AddModuleSkip { reason, .. } => reason.clone(),
        _ => return None,
    };
    Some(format!("{text} (auto, {:.12})", pin))
}

pub fn apply(rules: &mut Rules, fixes: &[Fix], pin: &str) -> Result<(), String> {
    if fixes.is_empty() { return Ok(()); }
    let saved = RuleRows::save(rules);
    let result = apply_rows(rules, fixes, pin);
    if result.is_err() { saved.restore(rules); }
    result
}

// A pass edits only these rows. A person stop or an invalid edit leaves the
// caller's working table intact, including the original ordering of its rows.
pub(crate) struct RuleRows {
    removals: Vec<NamedRemoval>,
    orphans: Vec<Orphan>,
    reasons: std::collections::BTreeMap<(String, String, Option<String>), String>,
    skips: String,
}

impl RuleRows {
    pub(crate) fn save(rules: &Rules) -> Self {
        Self { removals: rules.table.removals.clone(), orphans: rules.table.orphans.clone(),
            reasons: rules.table.orphan_reasons.clone(), skips: rules.skips.clone() }
    }

    pub(crate) fn restore(self, rules: &mut Rules) {
        rules.table.removals = self.removals;
        rules.table.orphans = self.orphans;
        rules.table.orphan_reasons = self.reasons;
        rules.skips = self.skips;
    }
}

fn apply_rows(rules: &mut Rules, fixes: &[Fix], pin: &str) -> Result<(), String> {
    for fix in fixes {
        let table = &mut rules.table;
        match fix {
            Fix::DropOrphan { upstream, item, name } | Fix::AddOrphan { upstream, item, name, .. } => {
                let key = (upstream.clone(), item.clone(), name.clone());
                let index = table.orphans.iter().position(|r| r.upstream == *upstream && r.item == *item && r.name == *name);
                if let Some(text) = reason(fix, pin) {
                    if index.is_some() { return Err(format!("duplicate orphan {item}")); }
                    table.orphans.push(Orphan { upstream: upstream.clone(), item: item.clone(), name: name.clone(),
                        production: false, public: false, trait_impl: None, shadowed: None });
                    table.orphan_reasons.insert(key, text);
                } else {
                    table.orphans.remove(index.ok_or_else(|| format!("missing orphan {item}"))?);
                    table.orphan_reasons.remove(&key);
                }
            }
            Fix::DropRemove { upstream, item } | Fix::RetargetRemove { upstream, item, .. } |
            Fix::AddRemove { upstream, item, .. } => {
                let index = table.removals.iter().position(|r| r.upstream == *upstream && r.item == *item);
                match fix {
                    Fix::DropRemove { .. } => { table.removals.remove(index.ok_or_else(|| format!("missing removal {item}"))?); }
                    Fix::RetargetRemove { uses, .. } => {
                        let row = &mut table.removals[index.ok_or_else(|| format!("missing removal {item}"))?];
                        row.uses.clone_from(uses);
                        row.reason = reason(fix, pin).unwrap();
                    }
                    Fix::AddRemove { uses, .. } => {
                        if index.is_some() { return Err(format!("duplicate named removal {item}")); }
                        table.removals.push(NamedRemoval { upstream: upstream.clone(), item: item.clone(), uses: uses.clone(),
                            reason: reason(fix, pin).unwrap(), expected: 1 });
                    }
                    _ => unreachable!(),
                }
            }
            _ => edit_skip(&mut rules.skips, fix, pin)?,
        }
    }
    Ok(())
}

fn quote(value: &str) -> String {
    format!("\"{}\"", value.replace('\\', "\\\\").replace('"', "\\\"")
        .replace('\t', "\\t").replace('\n', "\\n").replace('\r', "\\r"))
}

pub fn proposal(fix: &Fix, pin: &str) -> String {
    let (kind, krate, item, name) = fix.key();
    let Some(reason) = reason(fix, pin) else {
        return format!("delete {kind} {krate} {item}{}", name.map(|n| format!(" (name {n})")).unwrap_or_default());
    };
    if kind == "skip" { return format!("{krate} {item} module {reason}"); }
    if let Fix::RetargetRemove { uses, .. } = fix {
        return format!("# Retarget [[remove]] {krate} {item}\nuses = {}\nreason = {}", quote(uses), quote(&reason));
    }
    let mut fields = format!("[[{kind}]]\nupstream = {}\nitem = {}\n", quote(krate), quote(item));
    if let Some(name) = name { fields.push_str(&format!("name = {}\n", quote(name))); }
    if let Fix::AddRemove { uses, .. } = fix {
        fields.push_str(&format!("uses = {}\n", quote(uses)));
    }
    fields.push_str(&format!("reason = {}\nexpected = 1", quote(&reason)));
    fields
}

fn location(at: &str) -> Result<usize, String> {
    at.rsplit(':').next().and_then(|s| s.parse::<usize>().ok()).and_then(|n| n.checked_sub(1))
        .ok_or_else(|| format!("invalid row location {at}"))
}

fn value<'a>(row: &'a Row, field: &str) -> Option<&'a str> {
    match row.fields.get(field) { Some((_, Value::Text(s))) => Some(s), _ => None }
}

struct Lines<'a> {
    lines: Vec<&'a str>,
    offsets: Vec<usize>,
    newline: &'static str,
}

impl<'a> Lines<'a> {
    fn new(source: &'a str) -> Self {
        let lines: Vec<_> = source.split_inclusive('\n').collect();
        let mut offsets = vec![0];
        for line in &lines { offsets.push(offsets.last().unwrap() + line.len()); }
        let newline = if lines.iter().find(|s| s.ends_with('\n')).is_some_and(|s| s.ends_with("\r\n")) { "\r\n" } else { "\n" };
        Self { lines, offsets, newline }
    }

    fn after_blank(&self, end: usize) -> usize {
        end + usize::from(self.lines.get(end).is_some_and(|s| s.trim().is_empty()))
    }

    fn insertion(&self, at: usize, body: &str, blank: bool) -> (Range<usize>, String) {
        let mut text = String::new();
        if let Some(prev) = at.checked_sub(1).and_then(|i| self.lines.get(i)) {
            if !prev.ends_with('\n') { text.push_str(self.newline); }
            if blank && !prev.trim().is_empty() { text.push_str(self.newline); }
        }
        text.push_str(&body.replace('\n', self.newline));
        text.push_str(self.newline);
        if blank && self.lines.get(at).is_some_and(|s| !s.trim().is_empty()) { text.push_str(self.newline); }
        (self.offsets[at]..self.offsets[at], text)
    }

    fn string_value(&self, row: &Row, key: &str) -> Result<Range<usize>, String> {
        let at = location(&row.fields.get(key).ok_or_else(|| format!("{}: missing {key}", row.location))?.0)?;
        let line = self.lines[at];
        let (_, rhs) = line.split_once('=').ok_or_else(|| format!("{}: missing {key} assignment", row.location))?;
        let rhs = rhs.trim_start_matches([' ', '\t']);
        let start = line.len() - rhs.len();
        let mut escaped = false;
        if rhs.starts_with('"') {
            for (i, byte) in rhs.bytes().enumerate().skip(1) {
                if !escaped && byte == b'"' {
                    return Ok(self.offsets[at] + start..self.offsets[at] + start + i + 1);
                }
                escaped = !escaped && byte == b'\\';
            }
        }
        Err(format!("{}: cannot retarget {key} in place", row.location))
    }
}

fn edit_skip(source: &mut String, fix: &Fix, pin: &str) -> Result<(), String> {
    let (_, krate, item, _) = fix.key();
    let skips = parse_skips(source)?;
    let row = skips.iter().find(|s| s.krate == krate && s.item == item);
    let lines = Lines::new(source);
    let (range, text) = match fix {
        Fix::DropSkip { .. } => {
            let end = row.ok_or_else(|| format!("missing skip {krate} {item}"))?.line;
            (lines.offsets[end-1]..lines.offsets[end], String::new())
        }
        Fix::AddModuleSkip { .. } => {
            if row.is_some() { return Err(format!("duplicate skip {krate} {item}")); }
            let end = skips.iter().rev().find(|s| s.krate == krate).map_or(lines.lines.len(), |s| s.line);
            lines.insertion(end, &proposal(fix, pin), false)
        }
        _ => unreachable!(),
    };
    source.replace_range(range, &text);
    Ok(())
}

fn edit_row(source: &mut String, fix: &Fix, pin: &str) -> Result<(), String> {
    let (kind, krate, item, name) = fix.key();
    let rows = config::parse("rules.toml", source)?;
    let matching = |r: &&Row| r.array && r.name == kind && value(r, "upstream") == Some(krate);
    let mut existing = rows.iter().filter(matching).filter(|r| value(r, "item") == Some(item) && value(r, "name") == name);
    let row = existing.next();
    if existing.next().is_some() { return Err(format!("ambiguous {kind} row {item}")); }
    let lines = Lines::new(source);
    let mut edits = Vec::new();
    match fix {
        Fix::DropRemove { .. } | Fix::DropOrphan { .. } => {
            let row = row.ok_or_else(|| format!("missing {kind} row {item}"))?;
            let mut start = location(&row.location)?;
            while start > 0 && lines.lines[start - 1].trim_start().starts_with('#') { start -= 1; }
            edits.push((lines.offsets[start]..lines.offsets[lines.after_blank(row.end_line)], String::new()));
        }
        Fix::RetargetRemove { uses, .. } => {
            let row = row.ok_or_else(|| format!("missing removal {item}"))?;
            edits.push((lines.string_value(row, "uses")?, quote(uses)));
            edits.push((lines.string_value(row, "reason")?, quote(&reason(fix, pin).unwrap())));
        }
        _ => {
            if row.is_some() { return Err(format!("duplicate {kind} row {item}")); }
            let last = rows.iter().rev().find(matching).or_else(|| rows.iter().rev().find(|r| r.name == kind)).or_else(|| rows.last());
            let end = last.map_or(lines.lines.len(), |r| lines.after_blank(r.end_line));
            edits.push(lines.insertion(end, &proposal(fix, pin), true));
        }
    }
    edits.sort_by_key(|(r, _)| std::cmp::Reverse(r.start));
    for (range, text) in edits { source.replace_range(range, &text); }
    Ok(())
}

pub fn apply_text(rules_toml: &str, skip_txt: &str, fixes: &[Fix], pin: &str) -> Result<(String, String), String> {
    let (mut rules, mut skips) = (rules_toml.to_owned(), skip_txt.to_owned());
    for fix in fixes {
        if fix.key().0 == "skip" { edit_skip(&mut skips, fix, pin)?; } else { edit_row(&mut rules, fix, pin)?; }
    }
    Ok((rules, skips))
}

// The sync lock covers both rule files and the subsequent queue. Stage both
// replacements before publishing either, and restore the first on a failed rename.
pub fn write_working(root: &std::path::Path, table: &crate::table::Table, old_skips: &str, fixes: &[Fix], pin: &str) -> Result<(), String> {
    use crate::files::{self, Scratch};
    let (rules, skips) = apply_text(&table.source, old_skips, fixes, pin)?;
    let changes = [("rules.toml", table.source.as_str(), rules.as_str()), ("skip.txt", old_skips, skips.as_str())];
    let tmp = Scratch::new(root, "fix-rules")?;
    let mut staged = Vec::new();
    for (name, old, new) in changes {
        let target = files::checked(root, name)?;
        if files::read_file(&target)?.as_deref() != Some(old.as_bytes()) { return Err(format!("{name} changed during sync")); }
        if old == new { continue; }
        files::write(&tmp.0, name, new.as_bytes())?;
        let backup = format!("{name}.old");
        files::write(&tmp.0, &backup, old.as_bytes())?;
        staged.push((tmp.0.join(name), target, tmp.0.join(backup)));
    }
    for (i, (new, target, _)) in staged.iter().enumerate() {
        if let Err(error) = std::fs::rename(new, target) {
            for (_, target, backup) in staged[..i].iter().rev() {
                std::fs::rename(backup, target).map_err(|e| files::error(target, e))?;
            }
            return Err(files::error(target, error));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modules::tests::SAMPLE_RULES;
    use crate::table::Table;

    const NEW: &str = "2222222222222222222222222222222222222222";

    #[test]
    fn fixes_edit_only_their_rows() {
        let first = "[[orphan]]\r\nupstream = \"a\"\r\nitem = \"keep\"\r\n";
        let dropped = "# owned\r\n# second\r\n[[orphan]]\r\nupstream = \"a\"\r\nitem = \"gone\"\r\nreason = \"old\" # note\r\nexpected = 1\r\n\r\n";
        let rest = "# other crate\r\n[[orphan]]\r\nupstream = \"b\"\r\nitem = \"gone\"";
        let text = format!("{first}\r\n{dropped}{rest}");
        let fixes = [
            Fix::DropOrphan { upstream: "a".into(), item: "gone".into(), name: None },
            Fix::AddOrphan { upstream: "a".into(), item: "new".into(), name: None, users: vec!["gone".into()] },
            Fix::DropSkip { krate: "a".into(), item: "old".into() },
            Fix::AddModuleSkip { krate: "a".into(), item: "new".into(), reason: "uses a fixture".into() },
        ];
        let (written, skips) = apply_text(&text, "# keep\r\na old module old reason\r\na keep slow measured\r\nb test rustc measured", &fixes, NEW).unwrap();
        let new_row = proposal(&fixes[1], NEW).replace('\n', "\r\n");
        assert_eq!(written, format!("{first}\r\n{new_row}\r\n\r\n{rest}"));
        assert_eq!(skips, "# keep\r\na keep slow measured\r\na new module uses a fixture (auto, 222222222222)\r\nb test rustc measured");
        let dir = crate::files::Scratch::new(&std::env::temp_dir(), "rule-edits").unwrap();
        let mut table = crate::modules::tests::sample_rules();
        table.source = text.clone();
        let old_skips = "# keep\r\na old module old reason\r\na keep slow measured\r\nb test rustc measured";
        crate::files::write(&dir.0, "rules.toml", text.as_bytes()).unwrap();
        crate::files::write(&dir.0, "skip.txt", b"changed since prepare").unwrap();
        assert!(write_working(&dir.0, &table, old_skips, &fixes, NEW).is_err());
        assert_eq!(std::fs::read_to_string(dir.0.join("rules.toml")).unwrap(), text);
        std::fs::write(dir.0.join("skip.txt"), old_skips).unwrap();
        write_working(&dir.0, &table, old_skips, &fixes, NEW).unwrap();
        assert_eq!(std::fs::read_to_string(dir.0.join("rules.toml")).unwrap(), written);
        assert_eq!(std::fs::read_to_string(dir.0.join("skip.txt")).unwrap(), skips);

    }

    #[test]
    fn the_reason_carries_the_target_pin() {
        let fixes = [
            Fix::AddOrphan { upstream: "sample".into(), item: "tests::import".into(), name: Some("leaf".into()), users: vec!["caller".into()] },
            Fix::AddRemove { upstream: "sample".into(), item: "tests::caller".into(), uses: "gone".into(), also: Vec::new() },
        ];
        let mut outputs = Vec::new();
        for pin in [NEW, "3333333333333333333333333333333333333333"] {
            let mut rules = Rules { table: Table::parse("rules.toml", SAMPLE_RULES).unwrap(), skips: String::new(), attribution: String::new() };
            apply(&mut rules, &fixes, pin).unwrap();
            let (text, _) = apply_text(SAMPLE_RULES, "", &fixes, pin).unwrap();
            let parsed = Table::parse("written", &text).unwrap();
            assert_eq!(parsed.orphan_reasons, rules.table.orphan_reasons);
            assert_eq!(parsed.removals[0].reason, rules.table.removals[0].reason);
            assert!(parsed.orphan_reasons.values().all(|reason| reason.ends_with(&format!("(auto, {:.12})", pin))));
            outputs.push(text);
        }
        assert_eq!(outputs[0].replace("222222222222", "333333333333"), outputs[1]);
    }
}
