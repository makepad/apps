# Staging the solidcore kernel for Fab

From the repository root, run the tool against a local clone of the upstream solidcore repository.
The first kernel pin is `88c4e8eb9e548034e1af2a76f120a5727f2ef5ee`.

```sh
makepad run --unattended makepad-solidsync -- sync --dry-run --no-fetch --pin <sha> --clone <dir>
```

The tool resolves the pin to a commit on the clone's local `origin/main`.
All objects must already be present in the clone. The raw stage lives in
`target/solidsync/<full-commit>/raw/` and uses the upstream directory names.
A repeat run checks the files there against a fresh archive of the same pin.

Pin-specific paths, expectations and shim mappings live in `sync/rules.toml`. Each crate's
`rust_roots` lists its copied Rust source directories. For the kernel, S1 and its
denied-token check cover every Rust file under `src/`. I2 inventories the production
code in those same files. The build script belongs to B1. Its content hash guards
every line, and the dry run lists its capability sites for review.

S1 removes a test function that uses an excluded dependency, fixture, filesystem
read or serde API. It checks each child module the same way, including modules in
separate files. Siblings keep their original source. If a module's own import or
shared helper needs an excluded capability, the whole module needs an entry in
`sync/skip.txt`. Other test-gated items with denied tokens leave individually.
A denied token in a test-gated statement or macro argument stops the sync at the
original location. The run also stops if a denied token survives under `src/`.

S2 follows module declarations, including literal `#[path]` and inline module directories.
A file loses its place in the tree when every route to it goes through a removed declaration.
Unresolved macro-generated modules stay on the review list. A surviving include or an
explicit keep pattern protects a data file. Fixtures outside the copy set that were used
only by removed code are checked against the pinned Git tree.

C1 stages the selected crate sources and manifests, any declared build script and the workspace
files named in the rules. It checks the archive against the pinned Git tree and rejects symlinks.
C2 rejects brand paths and media before they enter the stage. C3 checks each resolved crate
licence and the staged workspace LICENSE and NOTICE.

The denied tokens for S1 are `serde_json`, `flate2`, `include_str!`, `include_bytes!`,
`CARGO_MANIFEST_DIR`, `std::fs`, `fs::read*` and `serde::` paths other than imports or derives of
`Serialize` and `Deserialize`. The dry run names every surviving production occurrence.
Filesystem access also appears in I2. Any other production occurrence stops the run.
When a kept item names a removed test helper, record that caller in a `[[remove]]` entry with
its qualified name, reason and expected count of one. Run again to find any further callers.

Each line of `sync/skip.txt` names the upstream crate, qualified item, kind and reason.
Use `module` for a whole test module and name its import or helper, source line and denied token.
Use `slow` with the measured time and profile, `rustc` with the implicated shim or patch,
`platform` with the affected OS or architecture, or `relax-bug` with the pin for a JIT-only
failure. These four kinds and `#[ignore]` each remove one test. Every skip entry must match
once. Each named caller removal in `rules.toml` must also give the removed test or helper
path in `uses`. A stale entry stops the sync. An upstream rustc failure on the unpatched
source calls for another pin.

D1 drops the declared native module when the record crate is enabled. S3 keeps the build
script's Markdown inputs. B1 checks those inputs, the script's SHA-256, the output basename
and the generated include in the consumer. For a changed script, read the diff against the
installed script, or inspect the entire pinned script on a first sync. Review any additional
`include!` or `env!("OUT_DIR")` sites. To accept a reviewed change for this dry run, pass
`--accept-build-rs <full SHA-256>`. The tool prints the accepted hash. Changing the tracked
hash in `sync/rules.toml` is a separate review decision.

M1 prints the generated Cargo manifest. It resolves inherited workspace settings and checks each
dependency's version, path, features and default-feature setting. Local dependency keys retain
their upstream names so feature forwarding continues to work. The kernel's dependency on the
spade shim leads to `makepad-csg-boolean`, which is independent of the kernel. The serde shim
provides the derives for the in-memory types. The generated library enables its unit tests and
disables doctests. Both production and test configurations must build warning-free when the
kernel is installed.

F1 requires exactly one crate-level `#![forbid(unsafe_code)]`. I1 counts the serde helpers and
thiserror forms in all kept library code, including the tests. I2 counts capability sites in
production library code. The summary shows up to ten original source locations per kind and
writes every site to `target/solidsync/<full-commit>/i2.txt`. A newly observed kind stops the
run for review. The dry run builds the transformed source and manifest in memory.
