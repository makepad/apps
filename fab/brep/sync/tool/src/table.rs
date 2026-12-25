use crate::{config, patch};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Component, Path, PathBuf};

pub type Tree = BTreeMap<String, Vec<u8>>;

pub fn dest_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

pub struct CrateSpec {
    pub upstream: String,
    pub dest: String,
    pub package: String,
    pub local: Option<String>,
    pub legal: Vec<String>,
    pub s1_min: Option<usize>,
    pub report_sites: Vec<String>,
    pub rust_roots: Vec<String>,
    pub copy: Vec<String>,
    pub keep: Vec<String>,
    pub sections: Vec<String>,
    pub has_rust_version: bool,
    pub local_lints: Vec<String>,
    pub dev_dependencies: Vec<String>,
    pub dependencies: Vec<String>,
    pub path_only_dependencies: Vec<String>,
    /// The dependencies of the `[target.*.dependencies]` tables. Each must be a dropped one.
    pub target_dependencies: Vec<String>,
}

pub const LOCAL_FILES: [&str; 2] = ["Cargo.toml", "src/lib.rs"];

impl CrateSpec {
    // An omitted list selects the workspace legal files. An explicit list
    // selects files at the root of the upstream repository.
    pub fn legal_names(&self) -> impl Iterator<Item = &str> {
        self.legal.iter().map(String::as_str).chain(
            ["LICENSE", "NOTICE", "ATTRIBUTION.md"].into_iter().filter(|_| self.legal.is_empty()))
    }

    pub fn legal_path(&self, workspace_manifest: &str, name: &str) -> String {
        if self.legal.is_empty() {
            if let Some((workspace, _)) = workspace_manifest.rsplit_once('/') {
                return format!("{workspace}/{name}");
            }
        }
        name.into()
    }
}

pub enum DepTarget {
    Shim { package: String, shim: String },
    Sibling(String),
    Drop,
}

pub struct DepMap {
    pub target: DepTarget,
    pub path: Option<String>,
    pub version: String,
    pub features: Vec<String>,
    pub dev_features: Option<Vec<String>>,
    pub default_features: bool,
}

#[derive(Clone)]
pub struct NamedRemoval {
    pub upstream: String,
    pub item: String,
    pub uses: String,
    pub reason: String,
    pub expected: usize,
}

#[derive(Clone)]
pub struct Orphan {
    pub upstream: String,
    pub item: String,
    pub name: Option<String>,
    pub production: bool,
    pub public: bool,
    pub shadowed: Option<usize>,
    pub trait_impl: Option<String>,
}

pub struct KnownFailure {
    pub upstream: String,
    pub test: String,
    pub ignore: String,
}

impl KnownFailure {
    pub fn key(&self) -> String { format!("{}::{}", self.upstream, self.test) }
}

pub struct Watch {
    pub file: String,
    pub item: String,
    pub ported: String,
}

impl Watch {
    pub fn key(&self) -> String { format!("{}::{}", self.file, self.item) }
}

pub struct DropModule {
    pub upstream: String,
    pub file: String,
    pub line: String,
    pub expected: usize,
}

pub struct Outcome {
    pub rule: String,
    pub crate_: String,
    pub count: usize,
    pub files: Vec<String>,
}

pub struct Literal {
    pub before_strip: bool,
    pub id: String,
    pub upstream: String,
    pub file: String,
    pub find: String,
    pub replace: String,
    pub expected: usize,
}

pub struct Expected {
    pub a1_per_crate: usize,
    pub c1_each_path_min: usize,
    pub c2_denied: usize,
    pub s1_min: usize,
    pub s2_min: usize,
    pub s3_each_pattern_min: usize,
}

pub struct Deny {
    pub names: Vec<String>,
    pub directories: Vec<String>,
    pub extensions: Vec<String>,
}

impl Deny {
    pub fn matches(&self, path: &str) -> bool {
        path.split('/').any(|p| self.names.iter().any(|s| s == p))
            || Path::new(path).ancestors().any(|p| self.directories.iter().any(|d| p.ends_with(d)))
            || path.rsplit_once('.').is_some_and(|(_, ext)| {
                self.extensions.iter().any(|x| ext.eq_ignore_ascii_case(x))
            })
    }
}

pub struct Generated {
    pub inputs: String,
    pub hash: String,
    pub producer: String,
    pub consumer: String,
    pub output: String,
}

pub struct InventorySpec {
    pub licenses: Vec<String>,
    pub license_files: Vec<String>,
    pub serde_shim: Vec<String>,
    pub i1: Vec<String>,
    pub i2: Vec<String>,
}

pub struct Table {
    pub(crate) source: String,
    pub attribution_section: String,
    pub inventory: InventorySpec,
    pub first_pin: Option<String>,
    pub known_failures: Vec<KnownFailure>,
    pub watches: Vec<Watch>,
    pub workspace_manifest: String,
    pub root_files: Vec<String>,
    pub shim_root: String,
    pub crates: Vec<CrateSpec>,
    pub dependencies: BTreeMap<String, DepMap>,
    pub removals: Vec<NamedRemoval>,
    pub orphans: Vec<Orphan>,
    pub orphan_reasons: BTreeMap<(String, String, Option<String>), String>,
    pub drops: Vec<DropModule>,
    pub literals: Vec<Literal>,
    pub deny: Deny,
    pub expect: Expected,
    pub build: Generated,
}

pub struct Rules {
    pub table: Table,
    pub skips: String,
    pub attribution: String,
}

impl Rules {
    pub fn working() -> Result<Self, String> {
        let table = Table::load()?;
        let root = dest_root();
        let skips = fs::read_to_string(root.join("sync/skip.txt")).map_err(|e| format!("skip.txt: {e}"))?;
        let attribution = fs::read_to_string(root.join(&table.attribution_section))
            .map_err(|e| format!("A1 {}: {e}", table.attribution_section))?;
        Ok(Self { table, skips, attribution })
    }

    pub fn committed(dest: &Path) -> Result<Self, String> {
        let text = |path: &str| {
            let data = patch::committed_file(dest, path)?.ok_or_else(|| format!("missing HEAD:{path}"))?;
            String::from_utf8(data).map_err(|e| format!("HEAD:{path}: {e}"))
        };
        let table = Table::parse("HEAD:sync/rules.toml", &text("sync/rules.toml")?)?;
        let skips = text("sync/skip.txt")?;
        let attribution = text(&table.attribution_section)?;
        Ok(Self { table, skips, attribution })
    }
}

fn relative(path: &str, at: &str) -> Result<(), String> {
    if path.is_empty() || path.contains(['\\', ':']) || path.bytes().any(|b| b.is_ascii_control())
        || !Path::new(path).components().all(|p| matches!(p, Component::Normal(_)))
    {
        return Err(format!("{at}: expected a relative path: {path:?}"));
    }
    Ok(())
}

impl Table {
    pub fn load() -> Result<Self, String> {
        let path = dest_root().join("sync/rules.toml");
        let source = fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        Self::parse(&path.display().to_string(), &source)
    }

    pub fn parse(path: &str, src: &str) -> Result<Self, String> {
        let (mut workspace, mut deny, mut expect, mut build) = (None, None, None, None);
        let mut inventory = None;
        let mut first_pin = None;
        let mut known_failures = Vec::new();
        let mut watches = Vec::new();
        let mut crates = Vec::new();
        let mut dependencies = BTreeMap::new();
        let mut removals = Vec::new();
        let mut orphans = Vec::new();
        let mut orphan_reasons = BTreeMap::new();
        let mut drops = Vec::new();
        let mut literals = Vec::new();
        let mut upstreams = BTreeSet::new();
        let mut destinations = BTreeSet::new();
        let mut packages = BTreeSet::new();
        for mut row in config::parse(path, src)? {
            let at = row.location.clone();
            match (row.name.as_str(), row.array) {
                ("workspace", false) => {
                    if row.fields.contains_key("first_pin") {
                        let pin = row.string("first_pin")?;
                        if !crate::stage::full_sha(&pin) { return Err(format!("{at}: invalid first_pin")); }
                        first_pin = Some(pin);
                    }
                    let manifest = row.string("manifest")?;
                    let root_files = row.strings("root_files")?;
                    let shim_root = row.string("shim_root")?;
                    let attribution = row.string("attribution_section")?;
                    relative(&attribution, &at)?;
                    relative(&shim_root, &at)?;
                    for file in &root_files { relative(file, &at)?; }
                    if !root_files.contains(&manifest) { return Err(format!("{at}: root_files must include {manifest}")); }
                    workspace = Some((manifest, root_files, shim_root, attribution));
                }
                ("deny", false) => deny = Some(Deny {
                    names: row.strings("names")?, directories: row.strings("directories")?,
                    extensions: row.strings("extensions")?,
                }),
                ("expect", false) => {
                    let counts = Expected {
                        a1_per_crate: row.count("a1_per_crate")?,
                        c1_each_path_min: row.count("c1_each_path_min")?, c2_denied: row.count("c2_denied")?,
                        s1_min: row.count("s1_min")?, s2_min: row.count("s2_min")?,
                        s3_each_pattern_min: row.count("s3_each_pattern_min")?,
                    };
                    if counts.a1_per_crate != 1 { return Err(format!("{at}: A1 requires exactly one section per crate")); }
                    if counts.c1_each_path_min == 0 || counts.c2_denied != 0 || counts.s3_each_pattern_min == 0 {
                        return Err(format!("{at}: C1/S3 require a match, C2 requires zero denied paths"));
                    }
                    expect = Some(counts);
                }
                ("inventory", false) => inventory = Some(InventorySpec {
                    licenses: row.strings("licenses")?, license_files: row.strings("license_files")?,
                    serde_shim: row.strings("serde_shim")?, i1: row.strings("i1")?, i2: row.strings("i2")?,
                }),
                ("build", false) => {
                    let record = Generated {
                        inputs: row.string("inputs")?, hash: row.string("sha256")?,
                        producer: row.string("producer")?, consumer: row.string("consumer")?, output: row.string("output")?,
                    };
                    for file in [&record.producer, &record.consumer, &record.output] { relative(file, &at)?; }
                    build = Some(record);
                }
                ("crate", true) => {
                    let spec = CrateSpec {
                        upstream: row.string("upstream")?, dest: row.string("dest")?, package: row.string("package")?,
                        local: row.fields.contains_key("local").then(|| row.string("local")).transpose()?,
                        legal: if row.fields.contains_key("legal") {
                            let names = row.strings("legal")?;
                            if names.is_empty() || names.iter().collect::<BTreeSet<_>>().len() != names.len() {
                                return Err(format!("{at}: expected a nonempty list of distinct legal files"));
                            }
                            for name in &names {
                                crate::files::local(name)?;
                                if name.contains('/') || matches!(name.as_str(), "Cargo.toml" | "src" | "build.rs") {
                                    return Err(format!("{at}: expected an upstream root legal file: {name}"));
                                }
                            }
                            names
                        } else { Vec::new() },
                        s1_min: if row.fields.contains_key("s1_min") { Some(row.count("s1_min")?) } else { None },
                        sections: row.strings("sections")?, dev_dependencies: row.strings("dev_dependencies")?,
                        has_rust_version: !row.fields.contains_key("has_rust_version") || row.boolean("has_rust_version")?,
                        local_lints: if row.fields.contains_key("local_lints") { row.strings("local_lints")? } else { Vec::new() },
                        report_sites: row.strings("report_sites")?,
                        rust_roots: row.strings("rust_roots")?,
                        copy: row.strings("copy")?, keep: row.strings("keep")?, dependencies: row.strings("dependencies")?,
                        path_only_dependencies: if row.fields.contains_key("path_only_dependencies") {
                            row.strings("path_only_dependencies")?
                        } else { Vec::new() },
                        target_dependencies: if row.fields.contains_key("target_dependencies") {
                            row.strings("target_dependencies")?
                        } else { Vec::new() },
                    };
                    relative(&spec.upstream, &at)?;
                    relative(&spec.dest, &at)?;
                    if let Some(local) = &spec.local {
                        crate::files::local(local)?;
                        for path in &spec.copy {
                            crate::files::local(path.strip_suffix('/').unwrap_or(path))?;
                            if LOCAL_FILES.iter().any(|file| path == file || path.ends_with('/') && file.starts_with(path))
                                || path.trim_end_matches('/') == "build.rs" {
                                return Err(format!("{at}: local crate copy overlaps a local root or build script: {path}"));
                            }
                        }
                    }
                    if spec.rust_roots.is_empty() { return Err(format!("{at}: missing Rust source roots")); }
                    for root in &spec.rust_roots {
                        relative(root, &at)?;
                        if !root.ends_with('/') || spec.local.is_none() && !spec.copy.contains(root) {
                            return Err(format!("{at}: Rust root {root} must be a copied directory"));
                        }
                    }
                    for file in spec.copy.iter().chain(&spec.keep) { relative(file, &at)?; }
                    if !upstreams.insert(spec.upstream.clone()) || !destinations.insert(spec.dest.clone())
                        || !packages.insert(spec.package.clone())
                    { return Err(format!("{at}: duplicate crate path or package in {}", spec.upstream)); }
                    if spec.copy.is_empty() { return Err(format!("{at}: empty crate copy set")); }
                    crates.push(spec);
                }
                ("known_failure", true) => {
                    let rule = KnownFailure { upstream: row.string("upstream")?, test: row.string("test")?, ignore: row.string("ignore")? };
                    if rule.test.trim().is_empty() || rule.ignore.trim().is_empty()
                        || known_failures.iter().any(|r: &KnownFailure| r.upstream == rule.upstream && r.test == rule.test) {
                        return Err(format!("{at}: empty or duplicate known failure {}", rule.key()));
                    }
                    known_failures.push(rule);
                }
                ("watch", true) => {
                    let rule = Watch { file: row.string("file")?, item: row.string("item")?, ported: row.string("ported")? };
                    crate::files::local(&rule.file)?;
                    crate::files::local(&rule.ported)?;
                    if rule.item.split("::").any(|s| s.is_empty() || !s.chars().all(|c| c.is_alphanumeric() || c == '_'))
                        || watches.iter().any(|r: &Watch| r.file == rule.file && r.item == rule.item) {
                        return Err(format!("{at}: invalid or duplicate watch {}", rule.key()));
                    }
                    watches.push(rule);
                }
                ("dependency", true) => {
                    let name = row.string("name")?;
                    let version = row.string("version")?;
                    let path = if row.fields.contains_key("path") { Some(row.string("path")?) } else { None };
                    let target = if row.fields.contains_key("shim") {
                        let shim = row.string("shim")?;
                        relative(&shim, &at)?;
                        DepTarget::Shim { package: row.string("package")?, shim }
                    } else if row.fields.contains_key("sibling") {
                        DepTarget::Sibling(row.string("sibling")?)
                    } else if row.boolean("drop")? {
                        DepTarget::Drop
                    } else { return Err(format!("{at}: missing dependency target")); };
                    let mapping = DepMap { target, version, path,
                        dev_features: row.fields.contains_key("dev_features").then(|| row.strings("dev_features")).transpose()?,
                        features: row.strings("features")?, default_features: row.boolean("default_features")? };
                    if dependencies.insert(name.clone(), mapping).is_some() { return Err(format!("{at}: duplicate dependency {name}")); }
                }
                ("remove", true) => {
                    let rule = NamedRemoval { upstream: row.string("upstream")?, item: row.string("item")?,
                        uses: row.string("uses")?, reason: row.string("reason")?, expected: row.count("expected")? };
                    if rule.expected != 1 || rule.reason.trim().is_empty() || rule.uses.trim().is_empty() {
                        return Err(format!("{at}: named removal requires uses, a reason and expected = 1"));
                    }
                    removals.push(rule);
                }
                ("orphan", true) => {
                    let upstream = row.string("upstream")?;
                    let item = row.string("item")?;
                    let name = if row.fields.contains_key("name") { Some(row.string("name")?) } else { None };
                    let production = row.fields.contains_key("scope");
                    if production && row.string("scope")? != "production" {
                        return Err(format!("{at}: O1 {item}: unknown scope"));
                    }
                    let reason = row.string("reason")?;
                    if row.count("expected")? != 1 || reason.trim().is_empty() {
                        return Err(format!("{at}: O1 {item}: expected = 1 and a reason required"));
                    }
                    let shadowed = row.fields.contains_key("shadowed").then(|| row.count("shadowed")).transpose()?;
                    let trait_impl = if row.fields.contains_key("trait_impl") { Some(row.string("trait_impl")?) } else { None };
                    let public = row.fields.contains_key("public") && row.boolean("public")?;
                    if public && !production { return Err(format!("{at}: public orphan needs production scope")); }
                    orphan_reasons.insert((upstream.clone(), item.clone(), name.clone()), reason);
                    orphans.push(Orphan { upstream, item, name, production, public, shadowed, trait_impl });
                }
                ("literal", true) => {
                    let before_strip = row.fields.contains_key("before_strip") && row.boolean("before_strip")?;
                    let rule = Literal { before_strip, id: row.string("id")?, upstream: row.string("upstream")?, file: row.string("file")?,
                        find: row.string("find")?, replace: row.string("replace")?, expected: row.count("expected")? };
                    relative(&rule.file, &at)?;
                    if rule.id.is_empty() || rule.find.is_empty() { return Err(format!("{at}: empty literal rule id or search text")); }
                    literals.push(rule);
                }
                ("drop_module", true) => drops.push(DropModule {
                    upstream: row.string("upstream")?, file: row.string("file")?,
                    line: row.string("line")?, expected: row.count("expected")?,
                }),
                _ => return Err(format!("{at}: unknown table or wrong table type: {}", row.name)),
            }
            row.finish()?;
        }
        let missing = |key: &str| format!("{path}:1: missing [{key}]");
        let (workspace_manifest, root_files, shim_root, attribution_section) = workspace.ok_or_else(|| missing("workspace"))?;
        if crates.is_empty() { return Err(missing("[crate]")); }
        for spec in &crates {
            for name in spec.dependencies.iter().chain(&spec.dev_dependencies).chain(&spec.target_dependencies) {
                if !dependencies.contains_key(name) { return Err(format!("{path}:1: {}: no dependency map for {name}", spec.upstream)); }
            }
            for name in &spec.path_only_dependencies {
                if !spec.dependencies.contains(name) || dependencies[name].path.is_none() || dependencies[name].version.is_empty() {
                    return Err(format!("{path}: {}: {name} has no versioned path dependency to override", spec.upstream));
                }
            }
        }
        for rule in &known_failures {
            if !upstreams.contains(&rule.upstream) { return Err(format!("{path}: known failure {} has unknown crate", rule.key())); }
        }
        for rule in &orphans {
            if !upstreams.contains(&rule.upstream) { return Err(format!("{path}: O1 {}: unknown crate {}", rule.item, rule.upstream)); }
        }
        Ok(Self { first_pin, known_failures, watches, source: src.into(), attribution_section, inventory: inventory.ok_or_else(|| missing("inventory"))?, workspace_manifest, root_files, shim_root, dependencies, crates, drops, literals, removals, orphans, orphan_reasons,
            expect: expect.ok_or_else(|| missing("expect"))?, deny: deny.ok_or_else(|| missing("deny"))?,
            build: build.ok_or_else(|| missing("build"))? })
    }

    pub fn stage_local(&self, tree: &mut Tree,
        read: impl Fn(&str) -> Result<Option<Vec<u8>>, String>) -> Result<(), String> {
        for spec in &self.crates {
            let Some(local) = &spec.local else { continue; };
            for file in LOCAL_FILES {
                let source = format!("{local}/{file}");
                let bytes = read(&source)?.ok_or_else(|| format!("missing local file {source}"))?;
                let path = format!("{}/{file}", spec.upstream);
                if tree.insert(path.clone(), bytes).is_some() {
                    return Err(format!("local file overlaps the upstream copy set: {path}"));
                }
            }
        }
        Ok(())
    }

    pub fn copy_set(&self) -> Vec<String> {
        let mut paths = self.root_files.clone();
        for spec in &self.crates {
            for name in &spec.legal {
                if !paths.contains(name) { paths.push(name.clone()); }
            }
            paths.extend(spec.copy.iter().map(|file| format!("{}/{file}", spec.upstream)));
        }
        paths
    }
}

pub(crate) fn at_least(rule: &str, minimum: usize, found: usize) -> Result<(), String> {
    if found < minimum { Err(format!("{rule}: expected at least {minimum}, found {found}")) } else { Ok(()) }
}
