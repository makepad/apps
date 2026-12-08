//! T1 runs on the patched destination tree. The queue's hashes still describe inline modules.
use crate::notices::{self, Changes};
use crate::strip::Source;
use crate::table::{Table, Tree, LOCAL_FILES};
use relax_lex::lexer::T;
use std::ops::Range;

struct Module {
    item: usize, // first visibility token, or `mod`
    name: usize,
    has_path: bool,
}

fn path_attr(s: &Source<'_>, open: usize) -> bool {
    match s.text(open + 1).trim_start_matches("r#") {
        "path" => true,
        "cfg_attr" => (open + 2..s.after(open)).any(|i| {
            s.text(i).trim_start_matches("r#") == "path" && s.kind(i + 1) == T::Eq
        }),
        _ => false,
    }
}

fn test_modules(s: &Source<'_>) -> Vec<Module> {
    let mut modules = Vec::new();
    let mut i = 0;
    while i < s.toks.len() {
        let keyword = i;
        i = s.after(i); // skip every balanced group, including nested modules and macro arguments
        if s.kind(keyword) != T::KwMod || !matches!(s.kind(i), T::Ident | T::RawIdent) { continue; }
        let mut item = keyword;
        if item > 0 && s.kind(item - 1) == T::CloseParen {
            let open = s.before(item);
            if open > 0 && s.kind(open - 1) == T::KwPub { item = open - 1; }
        } else if item > 0 && s.kind(item - 1) == T::KwPub {
            item -= 1;
        }
        let mut a = s.attr_start(item);
        let mut test = false;
        let mut has_path = false;
        while a < item {
            if s.kind(a) == T::Pound {
                let open = a + 1;
                a = s.after(open);
                test |= a == open + 6 && s.text(open + 1) == "cfg"
                    && s.kind(open + 2) == T::OpenParen && s.text(open + 3) == "test";
                has_path |= path_attr(s, open);
            } else {
                a += 1; // outer doc comment
            }
        }
        if test { modules.push(Module { item, name: i, has_path }); }
    }
    modules
}

fn movable(s: &Source<'_>, tokens: Range<usize>) -> bool {
    !tokens.into_iter().any(|i| match s.kind(i) {
        T::KwMod => matches!(s.kind(i + 1), T::Ident | T::RawIdent) && s.kind(i + 2) == T::Semi,
        T::Pound => {
            let open = i + 1 + usize::from(s.kind(i + 1) == T::Not);
            s.kind(open) == T::OpenBracket && path_attr(s, open)
        }
        T::Ident | T::RawIdent => s.kind(i + 1) == T::Not && matches!(s.text(i).trim_start_matches("r#"),
            "line" | "column" | "file" | "include" | "include_str" | "include_bytes"),
        _ => false,
    })
}

fn sibling(path: &str, name: &str) -> (String, String) {
    let (dir, file) = path.rsplit_once('/').unwrap();
    let stem = file.strip_suffix(".rs").unwrap();
    let name = name.trim_start_matches("r#");
    let file = if name == "tests" { format!("{stem}_tests.rs") } else { format!("{stem}__{name}.rs") };
    (format!("{dir}/{file}"), format!("#[path = {file:?}]\n"))
}

pub fn apply(files: &mut Tree, table: &Table, changes: &mut Changes) -> Result<usize, String> {
    let mut edits = Tree::new();
    let mut count = 0;
    for spec in &table.crates {
        let prefix = format!("{}/", spec.dest);
        let edition = crate::manifest::edition(files, &spec.dest, &table.workspace_manifest)?;
        for (path, bytes) in files.range(prefix.clone()..).take_while(|(p, _)| p.starts_with(&prefix)) {
            let rel = &path[prefix.len()..];
            if !rel.ends_with(".rs") || !spec.rust_roots.iter().any(|root| rel.starts_with(root))
                || spec.local.is_some() && LOCAL_FILES.contains(&rel) { continue; }
            let s = Source::parse(path, bytes, edition)?;
            let mut out = Vec::new();
            let mut start = 0;
            for m in test_modules(&s) {
                let open = m.name + 1;
                if m.has_path || s.kind(open) != T::OpenBrace { continue; }
                let close = s.after(open) - 1;
                let end_name = s.toks[m.name].hi as usize;
                if &s.src[end_name..s.toks[open].lo as usize] != " " || !movable(&s, open + 1..close) { continue; }
                let (dest, attr) = sibling(path, s.text(m.name));
                // Reserve paths removed by S2 or by a patch as well. Reusing one
                // would give the generated sibling an unrelated N1 history.
                if files.contains_key(&dest) || changes.contains_key(&dest) || edits.contains_key(&dest) {
                    return Err(format!("T1 {path}: sibling path collision: {dest}"));
                }
                let body = &bytes[s.toks[open].hi as usize..s.toks[close].lo as usize];
                edits.insert(dest, body.to_vec());
                let item = s.toks[m.item].lo as usize;
                out.extend_from_slice(&bytes[start..item]);
                out.extend_from_slice(attr.as_bytes());
                out.extend_from_slice(&bytes[item..end_name]);
                out.push(b';');
                start = s.toks[close].hi as usize;
                count += 1;
            }
            if start != 0 {
                out.extend_from_slice(&bytes[start..]);
                edits.insert(path.clone(), out);
            }
        }
    }
    for (path, bytes) in edits {
        notices::record(changes, &path, "T1");
        files.insert(path, bytes);
    }
    Ok(count)
}

pub(crate) fn unhoist(path: &str, bytes: &[u8], edition: u16,
    installed: &mut impl FnMut(&str) -> Result<Option<Vec<u8>>, String>) -> Result<Vec<u8>, String> {
    let s = Source::parse(path, bytes, edition)?;
    let mut out = Vec::new();
    let mut start = 0;
    for m in test_modules(&s) {
        if !m.has_path || s.kind(m.name + 1) != T::Semi { continue; }
        let (dest, attr) = sibling(path, s.text(m.name));
        let item = s.toks[m.item].lo as usize;
        let end_name = s.toks[m.name].hi as usize;
        if !bytes[..item].ends_with(attr.as_bytes()) || end_name != s.toks[m.name + 1].lo as usize { continue; }
        let Some(data) = installed(&dest)? else { continue; };
        let Some((framed, "T1")) = notices::split_notice(&data) else { continue; };
        let Some(body) = framed.strip_suffix(b"\n") else { continue; };
        // An upstream #[path] may have the canonical name and itself have gained
        // T1. Such a source has an outlined module, which no extracted body can have.
        let child = Source::parse(&dest, body, edition)?;
        if !movable(&child, 0..child.toks.len()) { continue; }
        out.extend_from_slice(&bytes[start..item - attr.len()]);
        out.extend_from_slice(&bytes[item..end_name]);
        out.extend_from_slice(b" {");
        out.extend_from_slice(body);
        out.push(b'}');
        start = s.toks[m.name + 1].hi as usize;
    }
    out.extend_from_slice(&bytes[start..]);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modules::tests::sample_rules;

    #[test]
    fn only_independent_top_level_test_modules_move() {
        let mut table = sample_rules();
        table.crates[0].local = Some("local/sample".into());
        let path = "dest/src/part.rs";
        let local = b"#[cfg(test)] mod tests {}";
        let attrs = "/// doc\r\n#[cfg(test)]\r\n#[allow(dead_code)]\n";
        let body = "\r\n    //! detail\n    #![allow(unused)]\n    // file!() and mod child;\n    const S: &str = \"include!{}\";\n";
        let kept = r##"
mod inner { #[cfg(test)] mod tests {} }
#[cfg(any(test, feature = "a"))] mod mixed {}
#[cfg(test)] #[path = "part__up.rs"]
mod up;
#[cfg(test)] #[path = "other"] mod explicit {}
#[cfg(test)] #[cfg_attr(unix, path = "other")] mod conditional {}
#[cfg(test)] mod gap /* comment */ {}
#[cfg(test)] mod line_dependent { fn f() { core::line!(); } }
#[cfg(test)] mod file_dependent { const P: &str = file!(); }
#[cfg(test)] mod column_dependent { fn f() { column!(); } }
#[cfg(test)] mod code { include!("x.rs"); }
#[cfg(test)] mod text { fn f() { include_str!("a"); } }
#[cfg(test)] mod data { fn f() { include_bytes!("b"); } }
#[cfg(test)] mod sub { mod inner { pub(super) mod child; } }
#[cfg(test)] mod redirect { #[path = "sub"] mod child {} }
macro_rules! gen { () => { #[cfg(test)] mod pretend {} } }
"##;
        let src = format!("{attrs}pub(in crate) mod tests {{{body}}}\n#[cfg(test)] pub mod foo {{}}{kept}");
        let mut files = Tree::from([
            ("dest/Cargo.toml".into(), b"[package]\nedition = \"2021\"\n".to_vec()),
            ("dest/src/lib.rs".into(), local.to_vec()),
            ("dest/src/part__up.rs".into(), local.to_vec()),
            (path.into(), src.as_bytes().to_vec()),
        ]);
        let raw = files.clone();
        let mut changes = Changes::new();
        assert_eq!(apply(&mut files, &table, &mut changes).unwrap(), 3);
        assert_eq!(files["dest/src/lib.rs"], local);
        assert_eq!(files[path], format!("{attrs}#[path = \"part_tests.rs\"]\npub(in crate) mod tests;\n#[cfg(test)] #[path = \"part__foo.rs\"]\npub mod foo;{kept}").as_bytes());
        assert_eq!(files["dest/src/part_tests.rs"], body.as_bytes());
        assert!(files["dest/src/part__foo.rs"].is_empty());
        notices::apply(&raw, &mut files, &changes).unwrap();
        let (source, ids) = notices::split_notice(&files[path]).unwrap();
        assert_eq!(ids, "T1");
        assert_eq!(unhoist(path, source, 2021, &mut |p| Ok(files.get(p).cloned())).unwrap(), src.as_bytes());
    }

    #[test]
    fn sibling_collisions_leave_the_tree_intact() {
        let table = sample_rules();
        for (src, removed) in [("#[cfg(test)] mod t {}\n#[cfg(test)] mod t {}", false),
            ("#[cfg(test)] mod tests {}", false), ("#[cfg(test)] mod tests {}", true)] {
            let mut files = Tree::from([
                ("dest/Cargo.toml".into(), b"[package]\nedition = \"2021\"\n".to_vec()),
                ("dest/src/lib.rs".into(), src.as_bytes().to_vec()),
                ("dest/src/lib_tests.rs".into(), b"// existing".to_vec()),
            ]);
            let mut changes = Changes::new();
            if removed {
                files.remove("dest/src/lib_tests.rs");
                notices::record(&mut changes, "dest/src/lib_tests.rs", "S2");
            }
            let before = files.clone();
            let original_changes = changes.clone();
            assert!(apply(&mut files, &table, &mut changes).unwrap_err().contains("sibling path collision"));
            assert_eq!(files, before);
            assert_eq!(changes, original_changes);
        }
    }
}
