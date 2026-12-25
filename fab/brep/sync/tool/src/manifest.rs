use crate::config::{document, Row, Value};
use crate::table::{CrateSpec, DepTarget, Table, Tree};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;
use std::path::Path;

fn rows(tree: &Tree, path: &str) -> Result<Vec<Row>, String> {
    let data = tree.get(path).ok_or_else(|| format!("M1: missing {path}"))?;
    document(path, std::str::from_utf8(data).map_err(|e| format!("{path}: {e}"))?, true)
}

// Follow local feature aliases in the manifest M1 actually emits. A
// dependency's forwarded feature (dep/feature) is not a local alias.
pub(crate) fn default_features(tree: &Tree, spec: &CrateSpec, table: &Table) -> Result<BTreeSet<String>, String> {
    let manifest = generate(tree, spec, table, "")?;
    let mut enabled = BTreeSet::new();
    if let Some(features) = document("generated Cargo.toml", &manifest, true)?.into_iter().find(|r| r.name == "features") {
        let mut pending = vec!["default"];
        while let Some(name) = pending.pop() {
            let Some((_, Value::Strings(children))) = features.fields.get(name) else { continue; };
            if enabled.insert(name.to_owned()) { pending.extend(children.iter().map(String::as_str)); }
        }
    }
    Ok(enabled)
}


pub(crate) fn edition(tree: &Tree, krate: &str, workspace: &str) -> Result<u16, String> {
    let path = format!("{krate}/Cargo.toml");
    let mut package = rows(tree, &path)?.into_iter().find(|r| r.name == "package" && !r.array)
        .ok_or_else(|| format!("M1 {path}: missing [package]"))?;
    let text = if package.fields.contains_key("edition.workspace") {
        if package.fields.contains_key("edition") || !package.boolean("edition.workspace")? {
            return Err(format!("M1 {path}: invalid workspace edition"));
        }
        let mut ws = rows(tree, workspace)?.into_iter().find(|r| r.name == "workspace.package" && !r.array)
            .ok_or_else(|| format!("M1 {workspace}: missing [workspace.package]"))?;
        ws.string("edition")?
    } else { package.string("edition")? };
    match text.as_str() {
        "2015" | "2018" | "2021" | "2024" => Ok(text.parse().unwrap()),
        _ => Err(format!("M1 {path}: unknown Rust edition {text}")),
    }
}

fn relative(from: &str, to: &str) -> String {
    let from: Vec<_> = from.split('/').collect();
    let to: Vec<_> = to.split('/').collect();
    let same = from.iter().zip(&to).take_while(|(a, b)| a == b).count();
    let mut path = vec![".."; from.len() - same];
    path.extend_from_slice(&to[same..]);
    path.join("/")
}

fn fields(row: &Row, workspace: Option<&Row>) -> Result<BTreeMap<String, Value>, String> {
    let mut fields = BTreeMap::new();
    for (key, (at, value)) in &row.fields {
        let (name, value) = if let Some(name) = key.strip_suffix(".workspace") {
            if value != &Value::Bool(true) { return Err(format!("{at}: expected {key} = true")); }
            let inherited = workspace.and_then(|w| w.fields.get(name))
                .ok_or_else(|| format!("{at}: missing workspace {}.{name}", row.name))?;
            (name, &inherited.1)
        } else { (key.as_str(), value) };
        if fields.insert(name.into(), value.clone()).is_some() { return Err(format!("{at}: duplicate {name}")); }
    }
    Ok(fields)
}

fn dep_attributes(value: Value) -> Result<BTreeMap<String, Value>, String> {
    match value {
        Value::Text(v) => Ok(BTreeMap::from([("version".into(), Value::Text(v))])),
        Value::Inline(a) => Ok(a),
        _ => Err("expected a version string or dependency table".into()),
    }
}

fn dep_lines(row: &Row, workspace: Option<&Row>, spec: &CrateSpec, table: &Table, dev: bool) -> Result<String, String> {
    let mut lines = String::new();
    let deps = fields(row, workspace)?;
    let expected = if dev { &spec.dev_dependencies }
        else if row.name == "dependencies" { &spec.dependencies } else { &spec.target_dependencies };
    if deps.keys().collect::<BTreeSet<_>>() != expected.iter().collect() {
        return Err(format!("M1 {} [{}]: expected {:?}, found {:?}", spec.upstream, row.name, expected, deps.keys()));
    }
    for (name, value) in deps {
        let map = &table.dependencies[&name];
        let mut attrs = dep_attributes(value)?;
        if let Some(inherit) = attrs.remove("workspace") {
            if inherit != Value::Bool(true) { return Err(format!("M1 {name}.workspace must be true")); }
            let mut base = dep_attributes(workspace.and_then(|w| w.fields.get(&name))
                .ok_or_else(|| format!("M1 missing workspace dependency {name}"))?.1.clone())?;
            if let Some(value) = attrs.remove("features") {
                let Value::Strings(mut extra) = value else { return Err(format!("M1 {name}: invalid inherited features")); };
                if let Some(value) = base.remove("features") {
                    let Value::Strings(orig) = value else { return Err(format!("M1 {name}: invalid workspace features")); };
                    extra.extend(orig);
                }
                base.insert("features".into(), Value::Strings(extra));
            }
            // Repeating the workspace's own setting changes nothing.
            if attrs.contains_key("default-features") && attrs.get("default-features") == base.get("default-features") {
                attrs.remove("default-features");
            }
            if !attrs.is_empty() { return Err(format!("M1 {name}: unsupported workspace override {:?}", attrs.keys())); }
            attrs = base;
        }
        let version = attrs.remove("version");
        let path = attrs.remove("path");
        let defaults = attrs.remove("default-features").unwrap_or(Value::Bool(true));
        let features = attrs.remove("features").unwrap_or_else(|| Value::Strings(Vec::new()));
        let Value::Strings(mut features) = features else { return Err(format!("M1 {name}: invalid features")); };
        let mut wanted = if dev { map.dev_features.as_ref().unwrap_or(&map.features) } else { &map.features }.clone();
        wanted.sort();
        features.sort();
        // A member may list a feature the workspace already gives it.
        features.dedup();
        let path_only = !dev && spec.path_only_dependencies.contains(&name);
        let expected_version = (!path_only && !map.version.is_empty()).then(|| Value::Text(map.version.clone()));
        if !attrs.is_empty() || version != expected_version || path != map.path.clone().map(Value::Text)
            || defaults != Value::Bool(map.default_features) || features != wanted {
            return Err(format!("M1 {} [{}] {name}: unexpected dependency specification: version {version:?}, path {path:?}, \
                default-features {defaults:?}, features {features:?}, extra keys {:?}", spec.upstream, row.name, attrs.keys()));
        }
        let Some((package, dest)) = dependency_target(table, &name)? else { continue; };
        if !dev && row.name != "dependencies" {
            return Err(format!("M1 {} [{}] {name}: a target dependency must be dropped", spec.upstream, row.name));
        }
        write!(lines, "{name} = {{ package = {package:?}, path = {:?}", relative(&spec.dest, &dest)).unwrap();
        // Sibling manifests expose the same features. The shims implement only
        // the checked upstream configuration and have no corresponding switches.
        if matches!(map.target, DepTarget::Sibling(_)) {
            if !map.default_features { lines.push_str(", default-features = false"); }
            if !features.is_empty() { write!(lines, ", features = {features:?}").unwrap(); }
        }
        lines.push_str(" }\n");
    }
    Ok(lines)
}

fn dependency_target<'a>(table: &'a Table, name: &str) -> Result<Option<(&'a str, String)>, String> {
    Ok(match &table.dependencies[name].target {
        DepTarget::Shim { package, shim } => Some((package, format!("{}/{shim}", table.shim_root))),
        DepTarget::Sibling(up) => {
            let sibling = table.crates.iter().find(|s| s.upstream == *up)
                .ok_or_else(|| format!("M1 {name}: missing sibling {up}"))?;
            Some((&sibling.package, sibling.dest.clone()))
        }
        DepTarget::Drop => None,
    })
}

fn check_legal(tree: &Tree, spec: &CrateSpec, table: &Table, license: &str) -> Result<(), String> {
    if !table.inventory.licenses.iter().any(|l| l == license) {
        return Err(format!("C3 {}: unexpected license {license}", spec.upstream));
    }
    let paths = if spec.legal.is_empty() { &table.inventory.license_files } else { &spec.legal };
    for path in paths {
        if !tree.contains_key(path) { return Err(format!("C3: missing {path}")); }
    }
    Ok(())
}

fn local_manifest(tree: &Tree, source: &str, spec: &CrateSpec, table: &Table) -> Result<String, String> {
    let mut package_seen = false;
    for mut row in rows(tree, source)? {
        match (row.name.as_str(), row.array) {
            ("package", false) => {
                package_seen = true;
                if row.string("name")? != spec.package { return Err(format!("M1 {source}: expected package {}", spec.package)); }
                if row.fields.contains_key("build") && row.boolean("build")? {
                    return Err(format!("M1 {source}: a local crate cannot have a build script"));
                }
                check_legal(tree, spec, table, &row.string("license")?)?;
            }
            ("package.metadata.relax", false) => {
                if row.boolean("app-scope")? {
                    return Err(format!("M1 {source}: expected app-scope = false"));
                }
                row.finish()?;
            }
            ("dependencies", false) => {
                for (name, (at, value)) in row.fields {
                    if !spec.dependencies.contains(&name) {
                        return Err(format!("M1 {at}: undeclared local dependency {name}"));
                    }
                    let (package, dest) = dependency_target(table, &name)?
                        .ok_or_else(|| format!("M1 {at}: local dependency {name} needs a shim or sibling"))?;
                    let Value::Inline(mut attrs) = value else { return Err(format!("M1 {at}: expected a path dependency")); };
                    if attrs.remove("path") != Some(Value::Text(relative(&spec.dest, &dest)))
                        || attrs.remove("package").unwrap_or_else(|| Value::Text(name.clone())) != Value::Text(package.into())
                        || !attrs.keys().all(|k| matches!(k.as_str(), "features" | "default-features" | "optional")) {
                        return Err(format!("M1 {at}: local dependency {name} must map to {package} at {dest}"));
                    }
                }
            }
            ("lib", false) => {
                if row.fields.contains_key("path") && row.string("path")? != "src/lib.rs" {
                    return Err(format!("M1 {source}: local library must use src/lib.rs"));
                }
            }
            ("features" | "lints.rust" | "lints.clippy", false) => {}
            _ => return Err(format!("M1 {source}: unsupported local manifest section {}", row.name)),
        }
    }
    if !package_seen { return Err(format!("M1 {source}: missing [package]")); }
    if tree.contains_key(&format!("{}/build.rs", spec.upstream)) {
        return Err(format!("M1 {source}: a local crate cannot have a build script"));
    }
    String::from_utf8(tree[source].clone()).map_err(|e| format!("M1 {source}: {e}"))
}

pub fn generate(tree: &Tree, spec: &CrateSpec, table: &Table, pin: &str) -> Result<String, String> {
    let source = format!("{}/Cargo.toml", spec.upstream);
    if spec.local.is_some() { return local_manifest(tree, &source, spec, table); }
    let workspace = rows(tree, &table.workspace_manifest)?;
    let section = |name| workspace.iter().find(|r| r.name == name && !r.array);
    let mut package = BTreeMap::new();
    let mut deps = String::new();
    let mut dev_deps = String::new();
    let mut features = String::new();
    let mut seen = BTreeSet::new();
    let mut local_lints = Vec::new();
    for mut row in rows(tree, &source)? {
        seen.insert(row.name.clone());
        match (row.name.as_str(), row.array) {
            ("package", false) => {
                for (key, value) in fields(&row, section("workspace.package"))? {
                    match (key.as_str(), value) {
                        ("name" | "description" | "edition" | "license" | "version" | "rust-version", Value::Text(value)) =>
                            { package.insert(key, value); }
                        ("repository" | "readme", Value::Text(_)) | ("keywords" | "categories", Value::Strings(_))
                            | ("autotests" | "publish", Value::Bool(_)) => {}
                        _ => return Err(format!("M1 {}: unknown package key or value: {key}", row.location)),
                    }
                }
            }
            ("features", false) => {
                for (name, (at, values)) in row.fields {
                    let Value::Strings(mut values) = values else { return Err(format!("{at}: expected feature array")); };
                    for dep in values.iter().filter_map(|v| v.split_once('/').map(|(d, _)| d)) {
                        if !spec.dependencies.iter().any(|k| k == dep) {
                            return Err(format!("{at}: unknown forwarded dependency {dep}"));
                        }
                    }
                    // A dropped dependency takes the features forwarded to it along.
                    values.retain(|v| v.split_once('/')
                        .is_none_or(|(dep, _)| !matches!(table.dependencies[dep].target, DepTarget::Drop)));
                    writeln!(features, "{name} = {values:?}").unwrap();
                }
            }
            ("dependencies" | "dev-dependencies", false) => {
                let dev = row.name == "dev-dependencies";
                let output = dep_lines(&row, section("workspace.dependencies"), spec, table, dev)?;
                if dev { dev_deps = output; } else { deps = output; }
            }
            (name, false) if name.starts_with("target.") && name.ends_with(".dependencies") => {
                dep_lines(&row, section("workspace.dependencies"), spec, table, false)?;
            }
            ("lints", false) => {
                if !row.boolean("workspace")? { return Err(format!("{}: expected workspace lints", row.location)); }
                row.finish()?;
            }
            ("lints.rust" | "lints.clippy", false) => {
                let tool = row.name.trim_start_matches("lints.");
                for (name, (at, value)) in row.fields {
                    let Value::Text(level) = value else { return Err(format!("{at}: expected a lint level")); };
                    local_lints.push(format!("{tool}.{name}={level}"));
                }
            }
            ("test", true) => { row.string("name")?; row.string("path")?; row.finish()?; }
            _ => return Err(format!("M1 {}: unknown section {}", row.location, row.name)),
        }
    }
    if seen != spec.sections.iter().cloned().collect() {
        return Err(format!("M1 {source}: expected sections {:?}, found {seen:?}", spec.sections));
    }
    local_lints.sort();
    let mut expected_lints = spec.local_lints.clone();
    expected_lints.sort();
    if local_lints != expected_lints {
        return Err(format!("M1 {source}: expected local lints {expected_lints:?}, found {local_lints:?}"));
    }
    if package.contains_key("rust-version") != spec.has_rust_version {
        return Err(format!("M1 {source}: expected package.rust-version presence = {}", spec.has_rust_version));
    }
    for key in ["name", "edition", "version", "license"] {
        if !package.contains_key(key) { return Err(format!("M1 {source}: missing package.{key}")); }
    }
    if Path::new(&spec.upstream).file_name().and_then(|v| v.to_str()) != Some(&package["name"]) {
        return Err(format!("M1 {source}: unexpected package name {}", package["name"]));
    }
    check_legal(tree, spec, table, &package["license"])?;
    let mut out = format!("# Generated by makepad-solidsync; do not edit.\n[package]\nname = {:?}\n", spec.package);
    for key in ["version", "edition", "rust-version", "license", "description"] {
        if let Some(value) = package.get(key) { writeln!(out, "{key} = {value:?}").unwrap(); }
    }
    out.push_str("publish = false\n\n[lib]\ntest = true\ndoctest = false\n");
    if seen.contains("dependencies") { write!(out, "\n[dependencies]\n{deps}").unwrap(); }
    if !dev_deps.is_empty() { write!(out, "\n[dev-dependencies]\n{dev_deps}").unwrap(); }
    if seen.contains("features") { write!(out, "\n[features]\n{features}").unwrap(); }
    out.push_str("\n[package.metadata.relax]\napp-scope = false\n");
    writeln!(out, "\n[package.metadata.source]\npin = {pin:?}\npath = {:?}", spec.upstream).unwrap();
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modules::tests::sample_rules;
    use crate::table::DepMap;

    #[test]
    fn a_subset_crate_takes_its_root_from_local_files() {
        use crate::{files, install, notices, rules};
        let source = crate::modules::tests::SAMPLE_RULES.replace("copy = [\"src/\"]",
            "local = \"sync/local/sample\"\nlegal = [\"LICENSE-MIT\", \"NOTICE\"]\ncopy = [\"src/reader.rs\"]");
        let mut table = Table::parse("rules", &source).unwrap();
        assert!(Table::parse("rules", &source.replace("src/reader.rs", "src/lib.rs")).err().unwrap().contains("overlaps"));
        assert!(Table::parse("rules", &source.replace("src/reader.rs", "src/")).is_err());
        table.crates[0].keep.clear();
        table.drops.clear();
        table.expect.s1_min = 0;
        let spec = &table.crates[0];
        let root = files::Scratch::new(&std::env::temp_dir(), "subset").unwrap();
        let manifest = b"[package]\nname = \"example\"\nedition = \"2021\"\nlicense = \"Apache-2.0\"\n";
        let lib = b"#![forbid(unsafe_code)]\nmod reader;\n";
        files::write(&root.0, "sync/local/sample/Cargo.toml", manifest).unwrap();
        files::write(&root.0, "sync/local/sample/src/lib.rs", lib).unwrap();
        let reader = b"pub fn read() {}\n";
        let mut tree = Tree::from([
            ("sample/src/reader.rs".into(), reader.to_vec()),
            ("LICENSE-MIT".into(), b"license".to_vec()), ("NOTICE".into(), b"notice".to_vec()),
        ]);
        assert!(tree.keys().all(|path| table.copy_set().contains(path)));
        table.stage_local(&mut tree, |path| install::read_local(&root.0, path)).unwrap();
        let raw = notices::project(&tree, &table).unwrap();
        let validated = generate(&tree, spec, &table, "pin").unwrap();
        let manifests = Tree::from([("sample/Cargo.toml".into(), validated.into_bytes())]);
        let mut prepared = rules::prepare_with_manifests(&tree, &table, &[], manifests).unwrap();
        assert_eq!(prepared.summaries["sample"].inventory.forbid, 1);
        prepared.apply_to(&mut tree, &BTreeSet::new()).unwrap();
        let mut files = notices::project(&tree, &table).unwrap();
        let mut changes = notices::rule_changes(&table, &prepared.outcomes);
        let section = "## References\n\nImported geometry.\n";
        notices::attribution(&mut files, &table, section, &mut changes).unwrap();
        notices::check_local(&raw, &files, &table).unwrap();
        assert_eq!(notices::apply(&raw, &mut files, &changes).unwrap(), 0);
        assert_eq!(files, Tree::from([
            ("dest/Cargo.toml".into(), manifest.to_vec()), ("dest/src/lib.rs".into(), lib.to_vec()),
            ("dest/src/reader.rs".into(), reader.to_vec()), ("dest/LICENSE-MIT".into(), b"license".to_vec()),
            ("dest/NOTICE".into(), b"notice".to_vec()), ("dest/ATTRIBUTION.md".into(), section.as_bytes().to_vec()),
        ]));
        let scoped = [manifest.as_slice(), b"\n[package.metadata.relax]\napp-scope = false\n"].concat();
        tree.insert("sample/Cargo.toml".into(), scoped.clone());
        assert_eq!(generate(&tree, spec, &table, "pin").unwrap().as_bytes(), scoped);
        for extra in ["build = \"custom.rs\"", "[dependencies]\nforeign = \"1\"",
            "[package.metadata.relax]\napp-scope = true", "[package.metadata.relax]\napp-scope = \"false\"",
            "[package.metadata.relax]\napp-scope = false\nunknown = false"] {
            tree.insert("sample/Cargo.toml".into(), [manifest.as_slice(), extra.as_bytes()].concat());
            assert!(generate(&tree, spec, &table, "pin").is_err(), "accepted {extra}");
        }
    }

    #[test]
    fn manifest_resolves_workspace_keys_and_refuses_unknown_ones() {
        let mut rules = sample_rules();
        let spec = &mut rules.crates[0];
        spec.dest = "upstream/kernel".into();
        spec.sections = ["package", "dependencies", "features"].map(String::from).into();
        spec.dependencies.push("dep".into());
        rules.dependencies.insert("dep".into(), DepMap {
            target: DepTarget::Shim { package: "shim-dep".into(), shim: "dep".into() }, path: None,
            version: "1".into(), default_features: false, features: vec!["a".into()], dev_features: None,
        });
        let workspace = "[workspace.package]\nedition = \"2021\"\nlicense = \"Apache-2.0\"\nrust-version = \"1.85\"\n";
        let manifest = "[package]\nname = \"sample\"\nversion = \"1.0.1\"\nedition = \"2024\"\nlicense.workspace = true\n\
            rust-version.workspace = true\npublish = false\n[features]\np = [\"dep/p\"]\n[dependencies]\ndep = { version = \"1\", features = [\"a\"], default-features = false }";
        let mut tree = Tree::from([("Cargo.toml".into(), workspace.as_bytes().to_vec()),
            ("LICENSE".into(), Vec::new()), ("NOTICE".into(), Vec::new())]);
        for (a, b, expected) in [("edition = \"2024\"", "edition.workspace = true", "edition = \"2021\""),
            ("", "", "edition = \"2024\"")] {
            tree.insert("sample/Cargo.toml".into(), manifest.replace(a, b).into_bytes());
            let result = generate(&tree, &rules.crates[0], &rules, "pin").unwrap();
            assert!(result.contains("\n[package.metadata.relax]\napp-scope = false\n\n[package.metadata.source]\n"));
            assert_eq!(result.matches("publish = false").count(), 1, "generate one workspace publication setting");
            assert!(result.contains(expected) && result.contains("rust-version = \"1.85\"") && result.contains("../../shims/dep"));
        }
        for (a, b) in [("version = \"1\",", "version = \"2\","), ("[\"a\"]", "[\"b\"]"),
            ("dep = {", "dep = { path = \"x\","), ("publish = false", "publish = \"false\""),
            ("name = \"sample\"", "extra = true\nname = \"sample\"")] {
            tree.insert("sample/Cargo.toml".into(), manifest.replace(a, b).into_bytes());
            assert!(generate(&tree, &rules.crates[0], &rules, "pin").is_err(), "accepted {b}");
        }
        let local = manifest.replace("rust-version.workspace = true\n", "");
        tree.insert("sample/Cargo.toml".into(), local.as_bytes().to_vec());
        assert!(generate(&tree, &rules.crates[0], &rules, "pin").is_err(), "lost required rust-version");
        rules.crates[0].has_rust_version = false;
        rules.crates[0].sections.extend(["lints.rust".into(), "lints.clippy".into()]);
        rules.crates[0].local_lints = vec!["rust.unsafe_code=forbid".into(), "clippy.panic=deny".into()];
        let local = format!("{local}\n[lints.rust]\nunsafe_code = \"forbid\"\n[lints.clippy]\npanic = \"deny\"");
        tree.insert("sample/Cargo.toml".into(), local.as_bytes().to_vec());
        let result = generate(&tree, &rules.crates[0], &rules, "pin").unwrap();
        assert!(!result.contains("rust-version"), "inserted an undeclared rust-version");
        assert!(!result.contains("[lints"), "copied the upstream lint tables");
        tree.insert("sample/Cargo.toml".into(), local.replace("deny", "allow").into_bytes());
        assert!(generate(&tree, &rules.crates[0], &rules, "pin").is_err(), "accepted a changed local lint");
    }

    #[test]
    fn a_member_may_repeat_its_workspace_dependency() {
        let mut rules = sample_rules();
        let spec = &mut rules.crates[0];
        spec.sections = ["package", "dependencies"].map(String::from).into();
        spec.dependencies = vec!["dep".into()];
        rules.dependencies.insert("dep".into(), DepMap {
            target: DepTarget::Shim { package: "shim-dep".into(), shim: "dep".into() }, path: None,
            version: "1".into(), default_features: false, features: vec!["a".into()], dev_features: None,
        });
        let workspace = "[workspace.dependencies]\ndep = { version = \"1\", default-features = false, features = [\"a\"] }\n";
        let manifest = "[package]\nname = \"sample\"\nversion = \"1\"\nedition = \"2021\"\nrust-version = \"1.85\"\nlicense = \"Apache-2.0\"\n\
            [dependencies]\ndep = { workspace = true, default-features = false, features = [\"a\"] }";
        let mut tree = Tree::from([("Cargo.toml".into(), workspace.as_bytes().to_vec()),
            ("LICENSE".into(), Vec::new()), ("NOTICE".into(), Vec::new()),
            ("sample/Cargo.toml".into(), manifest.as_bytes().to_vec())]);
        assert!(generate(&tree, &rules.crates[0], &rules, "pin").unwrap().contains("dep = { package = \"shim-dep\""));
        for (old, new) in [("default-features = false", "default-features = true"), ("[\"a\"]", "[\"b\"]")] {
            tree.insert("sample/Cargo.toml".into(), manifest.replace(old, new).into_bytes());
            assert!(generate(&tree, &rules.crates[0], &rules, "pin").is_err(), "accepted {new}");
        }
    }

    #[test]
    fn a_dropped_dependency_leaves_its_target_table_and_features() {
        let mut rules = sample_rules();
        let name = "target.cfg(unix).dependencies";
        let spec = &mut rules.crates[0];
        spec.sections = ["package", "features", "dependencies", name].map(String::from).into();
        spec.dependencies = vec!["trimmed".into()];
        spec.target_dependencies = vec!["workers".into()];
        for name in ["trimmed", "workers"] {
            rules.dependencies.insert(name.into(), DepMap { target: DepTarget::Drop, path: None, version: "1".into(),
                default_features: true, features: Vec::new(), dev_features: None });
        }
        let manifest = "[package]\nname = \"sample\"\nversion = \"1\"\nedition = \"2021\"\nrust-version = \"1.85\"\nlicense = \"Apache-2.0\"\n\
            [features]\np = [\"trimmed/p\", \"q\"]\nq = []\n[dependencies]\ntrimmed = \"1\"\n[target.'cfg(unix)'.dependencies]\nworkers = \"1\"\n";
        let mut tree = Tree::from([("Cargo.toml".into(), Vec::new()),
            ("LICENSE".into(), Vec::new()), ("NOTICE".into(), Vec::new()),
            ("sample/Cargo.toml".into(), manifest.as_bytes().to_vec())]);
        let output = generate(&tree, &rules.crates[0], &rules, "pin").unwrap();
        assert!(!output.contains("workers") && !output.contains("trimmed") && output.contains("p = [\"q\"]"), "{output}");
        for (old, new) in [("trimmed/p", "other/p"), ("workers = \"1\"", "workers = \"2\""), ("workers", "others")] {
            tree.insert("sample/Cargo.toml".into(), manifest.replace(old, new).into_bytes());
            assert!(generate(&tree, &rules.crates[0], &rules, "pin").is_err(), "accepted {new}");
        }
        tree.insert("sample/Cargo.toml".into(), manifest.as_bytes().to_vec());
        rules.dependencies.get_mut("workers").unwrap().target = DepTarget::Shim { package: "p".into(), shim: "p".into() };
        assert!(generate(&tree, &rules.crates[0], &rules, "pin").err().unwrap().contains("must be dropped"));
    }

    #[test]
    fn sibling_version_and_test_features_are_checked_on_their_own_edges() {
        let mut rules = sample_rules();
        let mut sibling = sample_rules().crates.remove(0);
        sibling.upstream = "core".into();
        sibling.dest = "kernel-core".into();
        sibling.package = "local-core".into();
        rules.crates.push(sibling);
        let spec = &mut rules.crates[0];
        spec.sections.extend(["dependencies".into(), "dev-dependencies".into()]);
        spec.dependencies.push("core".into());
        spec.dev_dependencies.push("core".into());
        spec.path_only_dependencies.push("core".into());
        rules.dependencies.insert("core".into(), DepMap {
            target: DepTarget::Sibling("core".into()), path: Some("../core".into()),
            version: "1".into(), default_features: true, features: Vec::new(), dev_features: Some(vec!["test-support".into()]),
        });
        let manifest = "[package]\nname = \"sample\"\nversion = \"1\"\nedition = \"2021\"\nrust-version = \"1.85\"\nlicense = \"Apache-2.0\"\n\
            [dependencies]\ncore = { path = \"../core\" }\n\
            [dev-dependencies]\ncore = { version = \"1\", path = \"../core\", features = [\"test-support\"] }\n";
        let mut tree = Tree::from([("Cargo.toml".into(), Vec::new()),
            ("LICENSE".into(), Vec::new()), ("NOTICE".into(), Vec::new()),
            ("sample/Cargo.toml".into(), manifest.as_bytes().to_vec())]);
        let output = generate(&tree, &rules.crates[0], &rules, "pin").unwrap();
        assert!(output.contains("[dependencies]\ncore = { package = \"local-core\", path = \"../kernel-core\" }\n"));
        assert!(output.contains("[dev-dependencies]\ncore = { package = \"local-core\", path = \"../kernel-core\", features = [\"test-support\"] }\n"));
        for (old, new) in [("path = \"../core\" }", "path = \"../core\", version = \"1\" }"),
            ("version = \"1\", path", "path"), ("version = \"1\", path", "version = \"2\", path"),
            (", features = [\"test-support\"]", ""), ("path = \"../core\" }", "path = \"../core\", features = [\"test-support\"] }")] {
            tree.insert("sample/Cargo.toml".into(), manifest.replace(old, new).into_bytes());
            assert!(generate(&tree, &rules.crates[0], &rules, "pin").is_err(), "accepted {old:?} -> {new:?}");
        }
    }
}
