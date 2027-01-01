# Staging the solidcore kernel for Fab

From the repository root, run the tool against a pack of upstream solidcore pins.
<!-- solidsync pin: begin -->

The kernel pin is `0db854caa3cfd1ff76abb815bbcfdec08e13965e` (2026-12-24). The first was `88c4e8eb9e548034e1af2a76f120a5727f2ef5ee`.

<!-- solidsync pin: end -->
The public `solidcore` facade lives in `upstream/kernel`. It re-exports the
implementation from `upstream/kernel-core` and the sweep, blend and offset layers.
Their local path dependencies include the failure types, the CAD values, refusals,
geometry and mesh crates, the numerics, NURBS, weld-value, local-operation and
development layers, and `solidcore-par`, which shares work out over threads. The same pin supplies record, convert, ops, STEP and
the IGES reader from `crates/kernel-solidcore`.

```sh
makepad run --unattended makepad-solidsync -- sync --dry-run --pin <full-sha> --pack <dir>
```

The pin must be one of the pack's two pins. The tool checks both trees against the hashes in `pack.txt`. The raw stage lives in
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

When a test module mixes portable helpers with fixture I/O, a `fixture` entry in
`skip.txt` can name one helper and the denied token in its body. The helper must
resolve uniquely in test-only code. Join several tokens with `+`; the body must use each
of them and no other. Record its callers and unused imports with the normal removal and
orphan checks.

A literal with `before_strip = true` applies only to a Rust file reached entirely
through test modules. S1 then checks the rewritten source. At this pin these
rules route ops tests through the same all-fixes preset as the upstream rig.
The watched functions in the rules record the source of that equivalence.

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

When a removal leaves a helper or import unused, record it in an `[[orphan]]` entry, and
name the removed caller in its reason. A `use` item is named by its path up to its leaf or
its group, plus the imported `name`. For example, `tests::convert` with `name =
"draft_rebuild"` stands for `use a::convert::{draft_rebuild, ..}`, and `tests::super` with
`name = "*"` stands for `use super::*`. O1 then looks for a surviving identifier of that
name wherever a reference could still resolve:
- for a private item or a plain `use`, its module and the modules under it;
- for a `pub(super)` item, its parent module and the modules under it;
- for any other `pub` form, the whole crate.

A glob needs its module to be empty after the cuts. A private item outside test code needs
`scope = "production"`; a public one is never an orphan.

Each line of `sync/skip.txt` names the upstream crate, qualified item, kind and reason.
Use `module` for a whole test module and name its import or helper, source line and denied token.
Use `slow` with the measured time and profile, `rustc` with the implicated shim or patch,
`platform` with the affected OS or architecture, or `relax-bug` with the pin for a JIT-only
failure. Use `trimmed` for a test of a crate or module D1 leaves out. For `feature`, start the reason with the Cargo feature name. The test or an
enclosing module must require it through `cfg`, and the generated manifest must leave
it off by default. These test skips and `#[ignore]` each remove one test. Every skip entry must match
once. Each named caller removal in `rules.toml` must also give the removed test or helper
path in `uses`. A stale entry stops the sync. An upstream rustc failure on the unpatched
source calls for another pin.

D1 drops the declared modules that Fab leaves out: the record crate's native format and the
wrappers of the trimmed crates (below). Each is public, or a `#[cfg(test)]` module. S3 keeps the build
script's Markdown inputs. B1 checks those inputs, the script's SHA-256, the output basename
and the generated include in the consumer. For a changed script, read the diff against the
installed script, or inspect the entire pinned script on a first sync. Review any additional
`include!` or `env!("OUT_DIR")` sites. To accept a reviewed change for this sync, pass
`--accept-build-rs <full SHA-256>`. The tool prints the accepted hash. Changing the tracked
hash in `sync/rules.toml` is a separate review decision.

M1 prints the generated Cargo manifest. It resolves inherited workspace settings and checks each
dependency's version, path, features and default-feature setting. Local dependency keys retain
their upstream names so feature forwarding continues to work. The kernel's dependency on the
spade shim leads to `makepad-csg-boolean`, which is independent of the kernel. The serde shim
provides the derives for the in-memory types. The generated library enables its unit tests and
disables doctests. Both production and test configurations must build warning-free when the
kernel is installed.

The sweep, blend and offset test suites use the kernel's `test-support` feature
via dev-dependencies. M1 validates these feature requests separately from the
production dependency on the same crate. S1 checks helpers reachable through
`cfg(any(test, feature = "test-support"))` as production code.

F1 requires exactly one crate-level `#![forbid(unsafe_code)]` once the patch queue has run. I1 counts the serde helpers and
thiserror forms in all kept library code, including the tests. I2 counts capability sites in
production library code. The summary shows up to ten original source locations per kind and
writes every site to `target/solidsync/<full-commit>/i2.txt`. A newly observed kind stops the
run for review. After the queue the tool scans the patched sources again. The pin records
both inventories. An increase in the number of sites the queue adds for any I2 kind stops
the sync and lists the sites for review. The dry run builds the transformed source and manifest in memory.

## Trimmed crates

Fab does not take these upstream crates. Nothing in its model layer reaches them, and each
kept crate builds without them:

- `solidcore-forms`, `solidcore-deform`, `solidcore-hlr`, `solidcore-meshfit`,
  `solidcore-faceted` and `solidcore-threads`;
- the ops modules that wrap them: `faceted_exchange`, `form_cage`, `form_clearance`,
  `form_curves`, `form_match`, `form_pipe`, `form_subdivision`, `hlr`, `mesh_fit`, `morph`,
  `threads` and `wall_scan`, with the re-exports `form_symmetry` and `reduce_mesh`;
- the `threads` module of convert.

The install keeps the directory of a crate that has left `rules.toml`. Delete it by hand in
the same change (at `0db854caa3`, `upstream/cad-nurbs`, now `numerics` and `nurbs`).

To take one back, add its `[[crate]]` row, drop its `[[drop_module]]` rows and the `trimmed`
skips, and run a dry run.

Rayon is not taken either. All shared work goes through `solidcore-par`, whose workers the app
installs (patches 0031 to 0033).

## Install and verify

Run the registered recipe once with `devhub upstream run solidcore`. The master fetches
the pin, runs the box round and patch guards, then checks Linux, macOS and Windows.
A green change makes one commit. If the tip matches the installed pin or the last attempted
pin, the run ends before opening a lane.

The timer defaults to off and hand-in defaults to hold. For the first three nights, the
lead sets `devhub upstream handin solidcore hold` and `devhub upstream on solidcore --every 24`.
The interval starts when a sync finishes, parks or is dropped. With no prior attempt, the
first nightly run is due immediately. An active or parked sync blocks the next one.
`devhub upstream off solidcore` stops future starts. After the three nights, main can set
`devhub upstream handin solidcore auto` to hand in a green commit automatically.

A stop posts the report path to the upstream inbox. `devhub upstream status solidcore` also
shows it. Make repairs in the parked lane. Run `devhub upstream resume solidcore` to retry.
Use `--accept` only for a key the report requests.

| Stop | Who acts | What to do |
|---|---|---|
| `rules` | Lead, architect or user, as named in the row | Fix the rule in the lane and resume. |
| `patch` | Agent briefed by the lead | Resolve the conflicting patch seeds in `target/solidsync/carry/work/` and resume. |
| `review` | Architect through main | Review the changed patch or file set. Resume with the exact `--accept <patch>@<sha256>` from the report, once per reviewed patch. |
| `inventory` | Architect | Review the capability sites the patch adds. Fix the patch and resume. |
| `docs` | Architect | Check the newly enabled upstream test or changed watched item. Update prose or code and resume. |
| `gate` | Lead | Read the failing guard, gate or warning. Fix it and resume. |
| `handin` | Main | Inspect the green commit and resume to hand it in. |
| `land` | Lead | Resolve the conflict or refusal and resume the hand-in. Resume runs a same-pin round if the sync and a landing both changed a path or the bot carried the sync commit onto a new tip. |
| `merge` | Lead | Resolve the marked file using the person's copy under `kept/` and resume. |
| `internal` | Lead | Inspect the parse, journal or re-derive error. If the tool needs a fix, land it with a same-pin sync first. |

The driver reruns a red test once natively. A JIT error (exit 3) with a clean native pass
can proceed. A failing JIT test with a native pass goes to main as a Relax bug. If both
fail on one platform only, measure the difference before adding a platform skip.

Under `hold`, accepting a review item lets the run hand in once green. Add `--no-land` to
a manual run to require a hand-in stop even after review. Resuming a `handin` or `land`
stop uses the existing commit.

For a trial or repair, run these tool arguments after `makepad run --unattended makepad-solidsync --`.

```text
sync --dry-run --pin <full-sha> --pack <pack-dir>
sync --pin <full-sha> --pack <pack-dir> --dest <trial-dir>
verify --dest <trial-dir>
drive --pack <pack-dir> --out <outbox>
```

Omit `--dest` to install or verify in the checkout. Repeat an interrupted install with the
same arguments to finish its journal. Keep pin-move edits together until install verifies.
To retry a manual box round, read `report.md` in the outbox, edit the seeds if needed and
pass `--carry <previous-outbox>/carry` to `drive` with a fresh outbox.

## Behaviour patches

Keep one behaviour fix or hook per `sync/patches/NNNN-name.patch`. The queue runs in filename
order after A1 and before N1. Each header gives its crate destination, a one-line description, the last
applied pin, its reason, its guard tests and its upstreamability. Each file entry names a
crate-relative path and its before and after hashes. A dash denotes an absent file. The tool checks applicability, applies the diff and checks both
the changed files and their result hashes.

Dry-run the target pin to prepare its source. To start a patch, give its number, name,
review fields and one `--file` per destination-relative path, all in one crate.
Pass `--pin <full-sha>` when preparing work for a pin other than the installed one.

```sh
makepad run --unattended makepad-solidsync -- patch new <NNNN> <name> --pin <full-sha> \
  --file <dest/path> --what "<description>" --why "<reason>" \
  --guard "<package>/<lib-or-test-target>::<test-fn>" --upstreamable "yes: <note>"
```

Each patch has its own directory under `target/solidsync/<pin>/work/NNNN/`. Edit the files
under `tree/<dest>/` and the review fields in `header`. The files in `base/<dest>/` are their
before-images. Removing a file from `tree/` deletes it in the patch. The queue makes and
checks the patch from this directory at its turn, after applying the lower patches.

When a patch conflicts or goes stale, the queue recovers its base and result by reversing
HEAD's patches on the installed source, then seeds the directory with the three-way merge.
Resolve the files marked with `<<<<<<< new upstream` and `>>>>>>> installed patch`, then
run sync again. Patches that share a blocked path wait. If a lower patch moves a resolved
file's base, the queue archives the old directory under `work/.archive/` and merges the
resolution onto the new base. A clean merge continues in the same run.

To write a resolved patch to the working queue explicitly, run `patch save <NNNN>` at the
target pin. Use `--files-changed` to accept a change to HEAD's file set. A moved base needs
a sync first. Each patch made from work records its comparison with HEAD in `lines.txt`.
The same change has the same header except for `Refreshed-At`, the same files and, in each
file, the same added and removed lines with the same multiplicities. Review other changes
before landing and run the patch guards. `Guard:` accepts a semicolon-separated list.
The sync checks the named functions and writes one devhub test argument line per distinct
guard to `target/solidsync/<pin>/guards.txt`.

## Our changes since 1.0.1

Before the sync, Fab kept a hand-maintained copy of solidcore 1.0.1 in the makepad repository
(`libs/csg/csg_brep`, from 787e2c4939, which also replaced thiserror with hand-written `Error`
impls). Sixteen commits of ours changed it after that. Their fates at pin `88c4e8eb9e`:

| Commit | What it did | Fate at the pin |
|---|---|---|
| 7a44af894e | the first kernel hooks for the model layer (`limits.rs`, `kernel.rs`) | replaced: see 8fa39f5e1f |
| 8fa39f5e1f | stack and cancel probes that unwind, `Kernel::renewed`, `Context::continue_marks`, `UpstreamFixes::all()` | patch 0001 is a poll observer on `CancelToken`. The stack floor lives in `fab/brep/model`. Cancellation is upstream's `CancelToken`. `ops::renewed` lives in the model. Mark continuation is retired, because a body carries no marks at the pin. Fab names its fix flags |
| 4c353c46e8 | the geometry key counter as a compare-exchange loop | retired: upstream keeps `fetch_update` with its own reasoned `allow(deprecated)` |
| c04b13e331 | a test audit that dropped 79 tests | retired: the sync keeps upstream's self-contained tests, cut only by the rules and `sync/skip.txt` |
| 43153e9dfb | an ignored round-collapse test and its fixture deleted | retired, as for c04b13e331 |
| 50f176e3c2, 94d85e211b, af5bdaa8cc | CI proof units in `ci.toml` | kept: `ci.toml` is Fab's file, outside the synced set |
| 43f4edb181 | dead code the JIT check flagged | retired: the installed kernel checks with zero warnings, and O1 removes what the strips orphan |
| 856bc7edd0 | a lent notify context given back on unwind | retired: cancellation no longer unwinds, and upstream restores leases on drop |
| ae13e630f2 | one worker builds each body once, under the CPU budget | moved to `fab/brep/model`: the budget's tick runs from patch 0001's poll observer |
| 907890bab8 | neutral examples for machine numbers in comments, and ATTRIBUTION's "References in comments" | kept: A1 appends `sync/attribution.md`, and the private scan runs on every sync |
| 471b4360e2 | a shell closes where a round runs tangent onto its open face | patch 0003 `shell-tangent-open-face-bridge`: its guard fails without it |
| eb4b44171a | offsets round a smooth vertex related, not intersected (WR-572) | retired: no Fab guard fails without it |
| aec0583963 | an exact offset of a right extrusion's line or arc generator (WR-573) | retired: with `linear_sweep_arc_is_cylinder`, an extruded arc is an exact cylinder whose offset is exact |
| 527d5981ad | a boolean's face surface caches kept across its solves (WR-574, performance) | retired: ported at the pin behind a flag, safely (a cache is kept only from a build made under default kernel modes that left its face unchanged, and served only when the face, the kernel inputs and the seed match bit for bit; 300 shadow rebuilds matched, bodies and meshes bit-equal). The native A/B on one bench box gained 1%: a shelled rounded box 1,230 to 1,218 ms, the motor mount 1,687 to 1,670 ms. That is too little for about 400 lines carried at every sync |

db12878e8b then moved the copy into this repository, beside Fab, and the sync replaced it.

### Ported into Fab's own code

<!-- solidsync watch: begin -->

When updating solidcore from `0db854caa3cfd1ff76abb815bbcfdec08e13965e`, compare `model/src/tess.rs` with `solidcore/crates/solidcore-tess/src/mesher/mod.rs::split_thin_loops` and `solidcore/crates/solidcore-tess/src/mesher/edges.rs::split_segments`. From `643b185a3f` to `0db854caa3` `split_thin_loops` is unchanged and `split_segments` is unchanged.

When updating solidcore from `0db854caa3cfd1ff76abb815bbcfdec08e13965e`, compare `sync/rules.toml` with `solidcore/crates/solidcore/tests/support/solidcraft_fixes.rs::solidcraft_fixes`, `solidcore/crates/solidcore/tests/support/solidcraft_fixes.rs::solidcraft_fix_names`, `solidcore/crates/solidcore-ops/src/test_corpus.rs::rig_fixes` and `solidcore/crates/solidcore-ops/src/offset/tests.rs::all_fixes`. From `643b185a3f` to `0db854caa3` `solidcraft_fixes` is unchanged, `solidcraft_fix_names` is unchanged, `rig_fixes` is unchanged and `all_fixes` is unchanged.

<!-- solidsync watch: end -->

Fab splits parameters only,
omits the node cap, and fails tessellation with the face ID if its loop still cannot enclose area.

### Behaviour patch queue at the pin

<!-- solidsync patches: begin -->

| Patch | What | Why | Upstreamable | Guard |
|---|---|---|---|---|
| 0001 `makepad-hooks` | a poll observer on `CancelToken` | Fab checks the guarded worker stack and gives way to previews at kernel cancellation polls. | yes: a poll observer on CancelToken | makepad-csg-brep-model/corpus::stack_limit_and_cancel_are_errors; makepad-csg-brep-kernel-core/lib::poll_observer_runs_once_per_public_poll |
| 0002 `shell-tangent-open-face-flag` | Adds the kernel fix flag used by patch 0003 to close a shell along its tangent open face. | Pair an inset round with the mapped use of the copied open face so the shell closes along its tangent rim. | yes: pairs an inset shell's offset and copied face uses across a tangent open-face edge | makepad-csg-brep-model/corpus::a_rounded_box_shells_open_with_walls_that_follow_its_rounds |
| 0003 `shell-tangent-open-face-bridge` | a shell closes where a round runs tangent onto its open face | Pair an inset round with the mapped use of the copied open face so the shell closes along its tangent rim. | yes: pairs an inset shell's offset and copied face uses across a tangent open-face edge | makepad-csg-brep-model/corpus::a_rounded_box_shells_open_with_walls_that_follow_its_rounds |
| 0006 `face-copy-trim-bound-memo` | Memoizes the face-copy trim deviation bound in a per-kernel CopyTrimMemo keyed by the exact input words and entry evaluation flags. The trim-move path uses upstream’s certificate store. | Memoize the face-copy trim deviation bound by its exact inputs and entry evaluation flags, so a shell's successive Booleans stop recomputing it on identical inputs (performance only: bodies, trims and meshes are bit-for-bit unchanged). | yes: the WR-450 face-copy bound reuses identical inputs and honors memoize_curve_caches. | makepad-csg-brep-model/corpus::a_rounded_box_shells_open_with_walls_that_follow_its_rounds; makepad-csg-brep-kernel-core/lib::face_copy_bound_reuses_only_identical_inputs |
| 0007 `step-read-polls-cancel` | Adds `read_solids_until`, which polls the kernel cancellation token before each item and each shell face. | A cancelled STEP import must release the model worker while decoding a large solid. | yes: callers can interrupt STEP topology at item and face boundaries using the kernel cancellation token. | makepad-csg-brep-model/corpus::step_read_stops_when_cancelled |
| 0008 `fast-shortcuts` | Adds per-kernel Fast flags, four shared gate counters and a trim floor of 10,000 zone tolerances. New kernels use Exact. The boolean's `cache_kernel` copies the flags onto upstream's `metadata_view`; the assignment stays there, so optional proof views (`optional_proof_view`) start in Exact. | Share four per-kernel modelling gate counts and require the trim-image shortcut to span the configured number of zone tolerances. New kernels use Exact. | no: this opt-in modelling mode trades proofs for speed. | makepad-csg-brep-model/corpus::fast_gates_fire_and_exact_never_does |
| 0009 `fast-line-solve-keeps-guesses` | S1 lets the line solver keep its guesses when Fast skips certification. | When Fast skips the line certificate, the existing line solver keeps its leaf guesses. | no: this opt-in modelling mode trades proofs for speed. | makepad-csg-brep-model/corpus::fast_gates_fire_and_exact_never_does |
| 0010 `fast-trim-carry-unproved` | S2 lets the merge carry the trim when Fast skips the same-parameter deviation bound. | When Fast skips the deviation bound, the merge carries the trim on its existing unproved path. | no: this opt-in modelling mode trades proofs for speed. | makepad-csg-brep-model/corpus::fast_gates_fire_and_exact_never_does |
| 0011 `fast-seam-reach-unbounded` | S3 returns an unproved intersection reach. Callers use their unbounded reach and the summed tolerance band. | When Fast skips the normal-cone reach enclosure, callers use their existing unbounded reach. | no: this opt-in modelling mode trades proofs for speed. | makepad-csg-brep-model/corpus::fast_gates_fire_and_exact_never_does |
| 0012 `fast-trim-image-unbounded` | S5 skips the fitted trim-image gap bound in Fast only when the 3D edge spans the trim floor, at every entry of the bound: `trim_image_gap_bound_within`, `trim_image_gap_bound_within_any` and, since `0db854caa3`, the yes-or-no `trim_image_gap_within`, which then answers no. An edited trim keeps its tolerance, a raised trim adds no bound to the maximum, and the curve-class calculation makes no tube. | Fast may skip the fitted trim-image gap bound on a trim spanning the modelling floor. Smaller trims retain the fit proof. | no: this opt-in modelling mode trades proofs for speed. | makepad-csg-brep-model/corpus::fast_gates_fire_and_exact_never_does |
| 0014 `line-solve-seam-memo` | `LsiGlobalSolver::new` in `surface/surface/p1.rs` creates a memo for one line/surface walk. Exact and Fast reuse a seam answer only for identical UV bits and equal kernel inputs. | Performance only. The line solver in surface/surface/p1.rs keeps repeated seam answers. Bodies, trims and meshes are bit for bit unchanged. | yes: a per-solve memo of a pure predicate, off with memoize_curve_caches | makepad-csg-brep-model/corpus::a_rounded_box_shells_open_with_walls_that_follow_its_rounds; makepad-csg-brep-model/corpus::a_rounded_shell_matches_with_the_seam_memo_verified |
| 0015 `read-only-face-point-class` | The read-only adapter resolves the face in its owning B-rep and runs `sm_ComputeFacePointClass` using prepared classification. It builds no cache or UV trim. | WR-647 reaches the read-only face point classification while shelling a box cut by a three-circle loft. Resolve the face and classify on its prepared B-rep. | yes: a read-only twin of sm_ComputeFacePointClass on upstream's prepared classification; the head's diff does not touch the lines it edits | makepad-csg-brep-model/corpus::a_box_less_a_three_circle_loft_shells_open_at_its_floor |
| 0016 `step-schema-variants` | Adds `StepSchema` (`Ap242`, `Ap214`, `Ap203Ed2`) and `Header::schema`, AP242 by default. The product writer takes its `FILE_SCHEMA`, application context and protocol definition from it, and writes no colours or layers for AP203 edition 2. | Fab exports exact assemblies for CAD systems that read AP214 or AP203 edition 2 and not AP242. | yes: the header picks the application protocol; the default output is unchanged byte for byte. | makepad-csg-brep-step/lib::schema_variants_write_their_headers; makepad-csg-brep-model/lib::step_export_round_trip_ap242_ap214_ap203 |
| 0018 `sweep-profile-macros` | Call the kernel's exported profiling macros directly in the sweep layer. | The layer uses the profile module alias only in macro paths. Relax reports that import as unused after expansion. | yes: the kernel exports the macros at its crate root with either profile setting. | makepad-csg-brep-sweep/lib::consuming_sweeps_copy_then_run_or_defer |
| 0019 `blend-profile-macros` | Call the kernel's exported profiling macros directly in the blend layer. | The layer uses the profile module alias only in macro paths. Relax reports that import as unused after expansion. | yes: the kernel exports the macros at its crate root with either profile setting. | makepad-csg-brep-blend/lib::single_box_edge_fillet_is_a_closed_manifold_solid |
| 0020 `offset-profile-macros` | Call the kernel's exported profiling macros directly in the offset layer. | The layer uses the profile module alias only in macro paths. Relax reports that import as unused after expansion. | yes: the kernel exports the macros at its crate root with either profile setting. | makepad-csg-brep-offset/lib::shell_manifold_query_precedes_strict_distance_guard_and_retains_input |
| 0021 `sweep-exact-cross-tangent` | The sweep's cross-tangent curve is the affine image of the section's control points on the section's own knots and weights, in place of a least-squares fit through samples. | The fit kinks a rational section's wall by about 7e-8 across its closed seam next to both caps. The map is affine, so its image of the control points is exact. | yes: exact for polynomial and rational sections, and less work than the fit | makepad-csg-brep-model/lib::sweep_caps_fillet_chamfer_and_g2_watertight |
| 0022 `blend-leader-closes` | `build` and `build_chord` close a centre line whose ends, and both rails' ends, meet within the tolerance before the stations are solved, and hand the closed curve back. | A blend round a closed edge reads its definition at both ends of the leader. The ends must be one point for the face to read as periodic. | yes: only a leader and rails already closed within the tolerance change | makepad-csg-brep-kernel-core/lib::a_nearly_closed_leader_is_closed_exactly; makepad-csg-brep-model/lib::sweep_caps_fillet_chamfer_and_g2_watertight |
| 0023 `wall-plane-chamfer` | Upstream's closed form for a round between a plane and a wall pushed straight out of it also builds and certifies a straight-chord chamfer. | The traced chamfer of a spline rim has one Hermite piece per station: 3,254 control points where the closed form has 276. | yes: the round's rows without the corner row, under the same certificate | makepad-csg-brep-kernel-core/lib::a_closed_form_chamfer_is_proved_again_by_its_own_certificate; makepad-csg-brep-model/lib::ellipse_and_circle_extrude_top_bevel_fast_and_watertight |
| 0024 `wall-plane-direct-build` | Adds `wall_and_plane_direct`, the closed form built from the two faces and the seam's station on the profile's own parameter. The wall may also be a surface of extrusion. | The closed form replaces the traced curves, so the trace is only needed for its first station. The build shares one core with the traced entry. | yes: the traced entry keeps its checks and calls the same core | makepad-csg-brep-kernel-core/lib::the_direct_build_runs_on_the_profile_s_own_parameter; makepad-csg-brep-model/lib::ellipse_and_circle_extrude_top_bevel_fast_and_watertight |
| 0025 `planar-offset-near-curvature` | Lowers the least proved speed of a fitted planar offset, `MIN_SPEED_RATIO`, from 0.1 to 1e-3, and also proves that the fit itself runs forward. | At 0.1 a bevel over 90% of the profile's least radius falls back to the trace, though Fab offers sizes up to that radius. The distance bound does not use the floor; the forward proof covers what a low floor leaves open. | yes: the wall-and-plane blend is the only caller, and a refused fit still goes to the trace | makepad-csg-brep-kernel-core/lib::an_offset_close_to_a_radius_of_curvature_is_fitted_and_runs_forward; makepad-csg-brep-kernel-core/lib::a_fit_that_turns_back_is_not_proved; makepad-csg-brep-model/lib::ellipse_near_curvature_limit_builds_compact_and_overflow_refuses_instantly |
| 0026 `wall-plane-min-radius` | Adds the least inward radius of curvature of a planar profile and of a wall extruded from one: `min_offset_radius`, `wall_inward_min_radius` and `wall_and_plane_min_radius`. | Fab refuses an oversized bevel on a spline rim at once and names the size that fits. Patch 0030 judges the rolling ball by the same radius. | yes: read-only queries on the closed form's own profile | makepad-csg-brep-kernel-core/lib::the_least_inward_radius_is_where_the_offset_folds; makepad-csg-brep-model/lib::ellipse_near_curvature_limit_builds_compact_and_overflow_refuses_instantly |
| 0027 `blend-trace-closes` | A traced blend that ends where it began, centre and rails within the tolerance, takes its first station's centre, and its direction where the two agree, as its last. | The first and last stations of a closed trace are solved apart and differ by rounding. The curves fitted through them should close exactly, also where the blend has no definition for patch 0022 to close. | yes: only a trace already closed within the tolerance changes | makepad-csg-brep-model/lib::sweep_caps_fillet_chamfer_and_g2_watertight |
| 0028 `chamfer-wall-plane` | The traced chamfer tries the closed form of patch 0023 before it solves a chord at every station, as the round already does. | A traced chamfer that patch 0029 does not take still gets the compact net. | yes: the chamfer's counterpart of the round's existing call | makepad-csg-brep-model/lib::ellipse_and_circle_extrude_top_bevel_fast_and_watertight; makepad-csg-brep-model/lib::ellipse_near_curvature_limit_builds_compact_and_overflow_refuses_instantly |
| 0029 `solver-wall-plane-direct` | The solver builds a constant round or chamfer on a closed edge between a plane and its extruded wall with patch 0024 before it traces. | The trace is most of the cost of bevelling a spline rim, and the closed form then discards its curves (performance; the shape is the closed form's either way). | yes: anything the closed form declines goes to the trace as before | makepad-csg-brep-model/lib::ellipse_and_circle_extrude_top_bevel_fast_and_watertight |
| 0030 `ball-regular-wall-plane` | `ball_is_regular` judges a constant ball on a closed edge between a plane and its extruded wall by the wall's least inward radius from patch 0026. | The scan and its dip pass solve 148 ball sections to answer what the profile's curvature settles (performance). | yes: the exact answer for this pair; every other pair is scanned as before | makepad-csg-brep-model/lib::ellipse_and_circle_extrude_top_bevel_fast_and_watertight; makepad-csg-brep-model/lib::ellipse_near_curvature_limit_builds_compact_and_overflow_refuses_instantly |
| 0031 `par-bounded-helpers` | Forbids unsafe code, and bounds the threads `run` starts on the desktop to one fewer than the cores over the whole process. A copy past the bound runs on the calling thread after its own. | Every synced crate forbids unsafe code. Patch 0032 lets shared items share items of their own, and each such call would start a thread per core without a bound. | yes: run already gives a copy whose thread cannot start to the calling thread | makepad-csg-brep-par/lib::helpers_stay_within_the_cores |
| 0032 `beside-through-par` | Work shared out beside the caller runs through `solidcore_par::run` on every target, in place of a kept Rayon pool on the desktop. | Fab takes no Rayon. Its app installs Makepad's task pool in solidcore_par, so kernel work shares the app's workers and CPU budget. Without that pool the copies are scoped threads. | yes: one thread provider for all targets | makepad-csg-brep-kernel-core/lib::a_nesting_calls_items_share_their_own_items_once; makepad-csg-brep-kernel-core/lib::shared_items_run_on_several_threads_within_the_cores |
| 0033 `worker-views-keep-shortcuts` | The kernels of work shared out over threads keep the caller's Fast modelling flags. | A metadata view starts Exact (patch 0008), so in Fast an item worked out on a worker took other proofs than one the caller worked out, and the answer depended on the threads free. | no: the flags are Fab's | makepad-csg-brep-kernel-core/lib::shared_items_keep_the_callers_shortcuts |
| 0034 `boundary-refusal-names-fit` | A round refused because its piece past the faces lies on the body's boundary names the largest size whose rails stay on their faces. | Since 0db854caa3 this refusal takes over from one that named the size (a 3.5 mm fillet of two crossed cylinders, which fits up to 2.9 mm). Fab shows that size and caps its size handle at it. | yes: the fork's other overflow refusals note the same size | makepad-csg-brep-model/lib::union_seam_blends_equal_chamfer_fallback_fit_hint_and_cone_names |
| 0035 `shared-solver-handles` | The curve, surface and point solvers take one plain handle, `ObjRef` (an object's kind and number), in place of a handle type per caller. A composite curve's piece number is checked before it is packed, and too many curves are an error. | Every handle type compiled its own copy of the solvers, a large part of Fab's cold build. | yes: no change in results | makepad-csg-brep-kernel-core/lib::piece_ids_are_distinct_or_refused; makepad-csg-brep-model/corpus::a_rounded_box_shells_open_with_walls_that_follow_its_rounds |
| 0036 `handle-free-solver-cores` | The span cache, the edge-end search and the curve drop work on spans and indices alone. A small adapter puts the caller's handles on the results. | The cores were compiled once per handle type. They never read the handle. | yes: no change in results | makepad-csg-brep-kernel-core/lib::edge_end_vertex_snap_lifts_2d_trim_curve_at_sphere_pole; makepad-csg-brep-kernel-core/lib::spans_cover_the_interval |
| 0037 `setback-phases` | The setback corner's fill, between planes and beside curved faces, is built in named phases that share one state per degree. | Each fill was one very long function, the curved one the slowest in Fab to compile. The curved fill had no test of its own. | yes: no change in results | makepad-csg-brep-kernel-core/lib::a_corner_beside_a_cylinder_fills_inside_its_faces; makepad-csg-brep-kernel-core/lib::fill_hole_is_fill_hole_to_both_orders |
| 0038 `blend-solver-handles` | The blend solves use the kernel's `ObjRef` handle. The public `CurveObjectHandle` stays and converts to it. | Follows patch 0035: the blend's own handle types each compiled the solvers again. | yes: with 0035 | makepad-csg-brep-blend/lib::a_curve_object_handle_keeps_its_name_in_a_solve |
| 0039 `trim-at-creases-phases` | Trimming a round at creases is split into named phases. | It was one function, among the slowest in Fab to compile. | yes: no change in results | makepad-csg-brep-blend/lib::single_box_edge_fillet_is_a_closed_manifold_solid |
| 0040 `offset-phases` | The offset's crossing loops, its executive and its geometry creation are split into named phases. | They were single functions, among the slowest in Fab to compile. | yes: no change in results | makepad-csg-brep-offset/lib::extended_scope_preserves_an_outer_mark_lock_and_releases_its_own; makepad-csg-brep-offset/lib::crossing_loops_skip_kept_faces_of_a_local_operation; makepad-csg-brep-model/corpus::a_rounded_box_shells_open_with_walls_that_follow_its_rounds |
| 0041 `sweep-solver-handles` | The sweep's profile and screw overlap solves use the kernel's unnamed handle `NoObject`. | Follows patch 0035: their own handle types each compiled the solvers again. | yes: with 0035 | makepad-csg-brep-sweep/lib::crossing_bspline_profile_is_refused_before_prevalidated_sweep; makepad-csg-brep-sweep/lib::the_issues_trapezoid_is_arranged_against_its_neighbours |
| 0042 `shared-sorted-insertion` | Putting a solution in its sorted place is one function for every solver. It reaches the solver through `GlobalSolve::as_dyn`. | The insertion was compiled again for every solver type, though it only asks the solver a few questions. | yes: no change in results | makepad-csg-brep-kernel-core/lib::add_sorted_solution_sorts_and_absorbs_points; makepad-csg-brep-kernel-core/lib::wr21_add_sorted_solution_keeps_true_interior_maximum |
| 0043 `class-geometry-as-dyn` | Curve and point classification, the face queries and the edge intersections take the caller's geometry as a trait object. | Every geometry adapter compiled its own copy of the classification, among the largest repeated code in Fab's cold build. | yes: no change in results | makepad-csg-brep-kernel-core/lib::the_write_watch_records_every_way_a_curve_could_be_written; makepad-csg-brep-kernel-core/lib::a_kept_source_cache_intersects_edges_as_fresh_caches; makepad-csg-brep-kernel-core/lib::seam_edge_solutions_localize_crossing_reach_near_sphere_pole |
| 0044 `borrowed-operand` | A solve between a borrowed curve and a borrowed surface names them with one shared handle, `BorrowedOperand`. Solves that name no object use `NoObject`. | Each such handle type compiled its own copy of the solvers. | yes: no change in results | makepad-csg-brep-kernel-core/lib::curve_plane_crossings_include_both_arc_ends_and_respect_the_interval; makepad-csg-brep-kernel-core/lib::intersect_breps_of_overlapping_boxes_gives_curves |
| 0045 `blend-shared-operand` | The blend's rail and trim solves use the kernel's `BorrowedOperand` and `NoObject`, and its solver takes the geometry as a trait object. | Follows patches 0043 and 0044: the blend's own handle and adapter types each compiled the solvers again. | yes: with 0043 and 0044 | makepad-csg-brep-blend/lib::trim_geom_keeps_successful_snapping_and_trims_all_geometry; makepad-csg-brep-blend/lib::seam_checks_move_points_by_a_period |
| 0046 `offset-class-geometry` | The offset's geometry lookups accept a trait object. | Follows patch 0043, which passes the geometry that way. | yes: with 0043 | makepad-csg-brep-model/corpus::a_rounded_box_shells_open_with_walls_that_follow_its_rounds |

<!-- solidsync patches: end -->

#### Notes on the patches

- **0006** — performance: a shelled rounded box repeats 56 of its 172 face-copy bounds on identical inputs across its Booleans. The native A/B on one bench box: the shell 1,230 to 976 ms (-21%), the motor mount 1,686 to 1,673 ms, the housing build 241 to 238 ms, and a boolean with no repeats 241 to 244 ms (its keys' cost). Bodies, trims and meshes are unchanged bit for bit. The guards are `a_rounded_box_shells_open_with_walls_that_follow_its_rounds` (memos off vs on: equal body, trim and mesh digests) and `face_copy_bound_reuses_only_identical_inputs`. At `0db854caa3` upstream's closed forms and certificate store cover these bounds: the model corpus took 4.9 s with the memo and with it off. The patch is a candidate to retire.
- **0007** — An import can release the worker while decoding a large solid. The guard is `step_read_stops_when_cancelled`.
- **0008** — Cache clears preserve the mode and boolean cache kernels count hits for the same operation.
- **0009** — Line certification used 11.92% of Exact time on the motor mount. The leave-one-out saving is pending the F3 benchmark.
- **0010** — The bound used 31.89% of Exact time when thickening the whole closed loft. The leave-one-out saving is pending F3.
- **0011** — The reach calculation used 21.63% of Exact time on the boolean difference. The leave-one-out saving is pending F3.
- **0012** — F0 measured 17.3% of Exact time across the closed-loft thickens and 29.9% on the cut loft. The bound used under 5% on all kernel-direct workloads and up to 6.1% on individual ops shells. The leave-one-out saving is pending F3.
- **0014** — Rounded-box corner patches repeatedly test the same points. The rounded-shell guard compares body, trim and mesh digests with memos off and on. The verification guard repeats the memo-on build with `set_verify(true)` and compares all three digests in the same run.
- **0015** — WR-647 reaches this path while shelling a box cut by a three-circle loft. The guard is `a_box_less_a_three_circle_loft_shells_open_at_its_floor`.

- **0021–0030** — These came from three Fab commits (`d3ef7946`, `100bd9ea`, `14ca8997`) that edited the installed kernel by hand. Edit a patch, never `upstream/`: the next sync stops on a file that differs from the manifest. Each guard was run with its patch taken out. 0021, 0025, 0029 and 0030 each fail their model guard alone. Two pairs cover for each other there, and only fail with both out: 0022 with 0027 (either closes the leader), and 0028 with 0029 (either builds the compact chamfer). 0022 also has a kernel guard of its own; 0027 and 0028 have none. The model and 0030 do not build without 0026, nor 0029 without 0024.
- **0025** — The floor picks the build; it is not the accuracy proof. Under it the blend is traced: still valid, with about 12 times the control points. The 15 mm guard sits at a speed ratio of 0.055, so it needs a floor under that. Fab offers sizes up to the least radius rounded down to 0.1 mm (15.8 of 15.88 mm in the guard, a ratio of 0.005), which a floor of 0.05 would still trace. The offset is short near the floor, where a fit close to it in position could turn back, so the fit is also proved to run forward.

- **0031–0033** — `makepad-fab` installs its task pool in `solidcore_par` at startup (`app/src/kernel_pool.rs`). Copies run in a `TaskPool::scope`, on helper threads with the model layer's stack and stack limit. On the UI thread, or with the pool closed, the kernel works alone. A process that installs no pool (the tests, tools) gets scoped threads, at most one fewer than the cores over the process. The Fast flags follow the work (0033), so an answer does not depend on which thread worked it out.
- **0034** — since `0db854caa3` a 3.5 mm fillet of two crossed cylinders is refused where its round lies on the boundary past the faces, a refusal that named no size. It names 2.9 mm again, and the guard builds that size.
- **0035–0041** — compile time, with no change in results. The solvers were compiled once per handle type, and a few functions took seconds each. Solves that name no object use the zero-sized `NoObject`, which the kernel already compiled for, so their solutions hold no handle. Three patches depend on 0035: 0036, 0038 and 0041. No test built a fill beside a curved face before 0037. Its guard's corner, at eleven setbacks, gave the same patches bit for bit, the same work counts and the same refusals before and after the split.
- **0042–0046** — compile time, with no change in results. The classification code was still compiled once per geometry adapter, the sorted insertion once per solver type, and the solves of borrowed geometry once per private handle type. 0045 depends on 0043 and 0044, and 0046 on 0043. In the blend crate `SurfaceHandle` is now another name for `BorrowedOperand`, so its constructor is `SurfaceHandle::Surface(s)`. Two per-type copies stay on purpose: the numeric solver loops, and operands that read their domain only when asked.
- **0047–0050** — compile time, with no change in results. Most handle types left were one thing under several names, so they are now names of `ObjRef`, and the face and sweep classifications use `IntersectObject`. 0049 and 0050 depend on 0047. `ObjRef::Edge(e)` and its like name the one B-rep of a solve, and `ObjRef::Owned` the objects of several; they never equal each other, so a solve keeps to one form. Do not merge a handle type that makes temporaries (`ClassObject::temporary`) into one that does not: the missing temporary is an error on purpose.

A patch's guard proves the patched code runs. Where a passing build does not prove that, the
patch carries a work counter and the guard asserts it is above zero. When that assert fails
after a sync, the test is not edited to pass: either a part that reaches the site replaces the
fixture, or upstream filled the gap and the patch retires.

The guard for 0008–0012 is `fast_gates_fire_and_exact_never_does`. It covers S1, S2, S3 and S5.

At `faa0d7aaf1` upstream added observation-only cancel tokens for optional proof work. Patch 0001
calls Fab's poll observer once per public poll on them too (`is_cancelled` and `check`); its
unit test `poll_observer_runs_once_per_public_poll` counts the calls on ordinary, joined and
observed tokens.

### Lofted tunnel shell regression

At `5bc7fcb3fd`, upstream ignored the full-check regression for #17608. The
shell closed, but the offset loft's seam ended just outside the vertex tolerance.
At `643b185a3f`, upstream enabled
`offset::tests::a_box_with_a_lofted_tunnel_shelled_passes_the_full_check`.
The ops library gate exercises seven combinations of floor, top or side opening
and wall thickness, and checks each shell at all validation levels.

### For upstream: restarts in `with_face_caches` (measured, not sent)

The port's `with_face_caches` restarts a boolean's solve on each face-cache preparation request. Its comment says it "keeps no record" of a cache an earlier call built, where upstream's C++ does. Measured natively on a rounded shell (a box with every edge filleted, shelled open at the top) after carry 0014:
- **Invocations.** 112 per build. 28 finish on the first attempt and 84 take 3 to 10. Together they discard 348 attempts.
- **Discarded time.** The intermediate attempts (every discarded attempt but the first discovery one), net of retained searches, take 10.9% of the build in Exact and 13.7% in Fast.
- **No exact local fix.**
  - A kept cache keyed by the B-rep's write stamps would serve none of them: `faces` and `surface_owner_cleared` move between a build and its next request in every case.
  - Pairing each face's state with its tree would write UV trims that the fast-drop test avoids.

The saving is upstream's to make. The measurements are in the lane's local notes.

## Platforms

A built body or mesh is never an identity across machines. What identifies a part is its
source: the script, the kernel pin and the settings. A machine that needs another machine's
exact body or mesh receives it as data; it does not rebuild it and expect the same bits.

Bodies and meshes are bit for bit stable within one run, and from run to run on one box. They
are not stable across operating systems, CPU architectures, or a native build against the JIT:
the host's math library decides the last bits, and a split test at its threshold can then add
or drop strips on a large curved face.
- A test may compare bits, digests and counts only between results built in the same run.
- A test may assert against a written number only where the number is exact by construction:
  the faces, edges and vertices of a body, the two triangles of a planar quad, a count the test
  derives.
- A measured quantity (volume, area, a distance) is asserted with a tolerance that says what it
  is a tolerance of.
- A test never pins a triangle count, a vertex count of a mesh, a mesh or body digest, or float
  bits taken from one machine.
- A series that compares against an earlier run names its box (`--node`) or its platform.

Before a sync lands, its suites run once per platform under the JIT (`devhub test` without
`--live`), each run stating its platform: Linux, macOS and Windows (`--needs os=...`). The
batch in `sync/upstream.toml` includes the facade and each split implementation
crate, record, convert, ops, STEP and import, plus the model library, its corpus
and `fab-model`. The sync tool has a separate once-per-run gate. A red test is rerun with
`--native "platform spread baseline"` only to tell a JIT miss from a platform difference.
A test red on one platform only, and red there natively too, is a platform difference.

- **An upstream test** goes on `sync/skip.txt` as `platform`, naming the operating system and,
  when only one was measured, the architecture. S4 gates it off that platform with a `cfg` and
  leaves it whole on the others; it is never removed for a platform's sake. The entry gives the
  measured values and what the platform loses.
- If the gated test also holds checks that pass on that platform and nothing else there covers
  them, a test of ours in `fab/brep/model` asserts them on every platform, to the rule above.
  Upstream's test file is not patched for it.
- **A test of ours** is rewritten to the rule above.
- A platform nobody measured is not named: the test runs there and reports.

## Rule table

Run `makepad run --unattended makepad-solidsync -- doc` after changing the rules.

<!-- solidsync doc: begin -->

| Rule | Operation | Expectation |
|---|---|---|
| C1 | Archive the configured root files and crate copy sets. Reject symlinks and compare archive paths to the pinned tree. | At least 1 file per copy path across 21 configured crate(s) |
| C2 | Reject the configured directory names, paths and media extensions. | 0 denied paths |
| C3 | Resolve the crate license and require the legal files in the stage. | Apache-2.0 or MIT OR Apache-2.0 |
| B1 | Check the build script, its inputs and its generated include. | One consumer of `upstream_fixes.rs` and the reviewed script hash `03d5f435fc971cd42b3917bfba3aa7df82d0249380c25eec014fca6699911949` |
| D1 | Remove the configured module declaration in a copied crate. | 1 × `pub mod native;` when `solidcore/crates/solidcore-record` is copied, 1 × `pub mod faceted_exchange;` when `solidcore/crates/solidcore-ops` is copied, 1 × `pub mod form_cage;` when `solidcore/crates/solidcore-ops` is copied, 1 × `pub mod form_clearance;` when `solidcore/crates/solidcore-ops` is copied, 1 × `pub mod form_curves;` when `solidcore/crates/solidcore-ops` is copied, 1 × `pub mod form_match;` when `solidcore/crates/solidcore-ops` is copied, 1 × `pub mod form_pipe;` when `solidcore/crates/solidcore-ops` is copied, 1 × `pub mod form_subdivision;` when `solidcore/crates/solidcore-ops` is copied, 1 × `pub mod hlr;` when `solidcore/crates/solidcore-ops` is copied, 1 × `pub mod mesh_fit;` when `solidcore/crates/solidcore-ops` is copied, 1 × `pub mod morph;` when `solidcore/crates/solidcore-ops` is copied, 1 × `pub mod threads;` when `solidcore/crates/solidcore-ops` is copied, 1 × `pub mod wall_scan;` when `solidcore/crates/solidcore-ops` is copied, 1 × `#[cfg(test)]
mod wall_scan_tests;` when `solidcore/crates/solidcore-ops` is copied, 1 × `pub mod threads;` when `solidcore/crates/solidcore-convert` is copied |
| S1 | Strip test items that use excluded capabilities, ignored tests and named callers. Check the surviving references. | Default minimum of 1 cut(s) per crate, overridable with `[[crate]].s1_min`. 70 configured caller(s) each matched once, zero surviving denied tokens |
| O1 | Remove reviewed items and import names left unused by earlier removals. | 54 configured orphan(s), each matched once with zero surviving uses in scope. A configured `shadowed` count must match the kept local let bindings exactly. A named `trait_impl` must match one implementation for the test struct. |
| S2 | Remove files whose module or include edges were all removed. | At least 0 deleted files per crate |
| S3 | Preserve files matching the explicit keep patterns. | At least 1 file per pattern |
| S4 | Remove tests named in the skip list for a reviewed runtime, test failure or default-off feature, and gate a `platform` entry's test off its platform. | Each entry matches once |
| D3 | Replace literal text in `solidcore/crates/solidcore/src/lib.rs` after the source cuts. | Exactly 1 match(es) of ``pub use solidcore_deform::deform;
`` → ```` |
| D3 | Replace literal text in `solidcore/crates/solidcore/src/lib.rs` after the source cuts. | Exactly 1 match(es) of ``pub use solidcore_faceted::{faceted_exchange, mesh_reduce};
`` → ```` |
| D3 | Replace literal text in `solidcore/crates/solidcore/src/lib.rs` after the source cuts. | Exactly 1 match(es) of ``pub use solidcore_forms::{
    form_cage, form_clearance, form_curves, form_limit, form_match, form_pipe, form_subdivision,
    form_symmetry,
};
`` → ```` |
| D3 | Replace literal text in `solidcore/crates/solidcore/src/lib.rs` after the source cuts. | Exactly 1 match(es) of ``pub use solidcore_hlr::hlr;
`` → ```` |
| D3 | Replace literal text in `solidcore/crates/solidcore/src/lib.rs` after the source cuts. | Exactly 1 match(es) of ``pub use solidcore_meshfit::mesh_reconstruction;
`` → ```` |
| D3 | Replace literal text in `solidcore/crates/solidcore/src/lib.rs` after the source cuts. | Exactly 1 match(es) of ``pub use solidcore_threads::threads;
`` → ```` |
| D3 | Replace literal text in `solidcore/crates/solidcore-ops/src/lib.rs` after the source cuts. | Exactly 1 match(es) of ``/// The controls of a cage made symmetric, on the record's points.
pub use solidcore::form_symmetry;
`` → ```` |
| D3 | Replace literal text in `solidcore/crates/solidcore-ops/src/lib.rs` after the source cuts. | Exactly 1 match(es) of ``pub use solidcore::mesh_reduce::ReducedMesh;
`` → ```` |
| D3 | Replace literal text in `solidcore/crates/solidcore-ops/src/body.rs` after the source cuts. | Exactly 1 match(es) of ``    /// [`Expect::of`] under `contract`, for an input that holds no proof (one made from a
    /// record). [`Contract::Proved`]: [`Expect::of`]'s. [`Contract::Closed`]: a solid's when
    /// `input` is a closed manifold solid, by the topology test alone; a solid input still gets
    /// its missing trims, as [`Expect::of`] gives them before its proof, so the B-rep an edit
    /// then works on is the one it would be under [`Contract::Proved`].
    ///
    /// # Errors
    /// As [`Expect::of`].
    pub(crate) fn of_under(
        k: &mut Kernel,
        input: &mut Brep,
        contract: Contract,
    ) -> solidcore::Result<Expect> {
        match contract {
            Contract::Proved => Expect::of(k, input),
            Contract::Closed => {
                let solid = is_manifold_solid(input)?;
                if solid {
                    give_missing_trims(k, input)?;
                }
                Ok(Expect {
                    solid,
                    touching: false,
                    valid: false,
                    judge: None,
                })
            }
        }
    }

`` → ```` |
| D3 | Replace literal text in `solidcore/crates/solidcore-ops/src/lib.rs` after the source cuts. | Exactly 1 match(es) of ``/// Reduce a mesh under the current cooperative cancellation context.
pub fn reduce_mesh(
    positions: &[[f64; 3]],
    indices: &[u32],
    corner_normals: Option<&[[f64; 3]]>,
    target_triangles: usize,
) -> Result<ReducedMesh> {
    solidcore::mesh_reduce::reduce_mesh_normalized_outward_with_cancel(
        positions,
        indices,
        corner_normals,
        target_triangles,
        cancel::is_cancelled,
    )
    .map_err(error::status)
}

`` → ```` |
| D3 | Replace literal text in `solidcore/crates/solidcore-record/src/lib.rs` after the source cuts. | Exactly 1 match(es) of ``([`native`])`` → ``(`native`)`` |
| S1 | Replace literal text in `solidcore/crates/cad-geom/src/space_section_tests.rs` after the source cuts. | Exactly 1 match(es) of ``(its arc from `` → ``(its arc starting at `` |
| S1 | Replace literal text in `solidcore/crates/solidcore-kernel/src/blend/fillet_section/section.rs` after the source cuts. | Exactly 1 match(es) of ``How many the first round leaves says nothing: on `` → ``How many the first round leaves says nothing: over `` |
| S1 | Replace literal text in `solidcore/crates/solidcore-kernel/src/blend/fillet_section/section.rs` after the source cuts. | Exactly 1 match(es) of ``&[10, 0, 0, 0`` → ``&[10, 0, 0, 0,`` |
| S1 | Replace literal text in `solidcore/crates/solidcore-kernel/src/blend/blend_corner/mixed/algebra.rs` after the source cuts. | Exactly 1 match(es) of ``a quarter circle's rational quadratic, weights 1, sqrt(1/2), 1 scaled by 2`` → ``a quarter circle's rational quadratic: weights 1, sqrt(1/2) and 1, scaled by 2`` |
| S1 | Replace literal text in `solidcore/crates/solidcore-ops/src/offset/tests.rs` in a test-only file before the source cuts. | Exactly 13 match(es) of ``crate::test_corpus::rig_fixes();`` → ``all_fixes();`` |
| S1 | Replace literal text in `solidcore/crates/solidcore-ops/src/tspline_attach/tests.rs` in a test-only file before the source cuts. | Exactly 26 match(es) of ``crate::test_corpus::rig_fixes();`` → ``crate::session::set_thread_fixes(solidcore::kernel::UpstreamFixes::NAMES.iter().copied()).unwrap();`` |
| S1 | Replace literal text in `solidcore/crates/solidcore-ops/src/tspline_fill/tests.rs` in a test-only file before the source cuts. | Exactly 25 match(es) of ``crate::test_corpus::rig_fixes();`` → ``crate::session::set_thread_fixes(solidcore::kernel::UpstreamFixes::NAMES.iter().copied()).unwrap();`` |
| S1 | Replace literal text in `solidcore/crates/solidcore-ops/src/tspline_fill/replace/tests.rs` in a test-only file before the source cuts. | Exactly 4 match(es) of ``crate::test_corpus::rig_fixes();`` → ``crate::session::set_thread_fixes(solidcore::kernel::UpstreamFixes::NAMES.iter().copied()).unwrap();`` |
| S1 | Replace literal text in `solidcore/crates/solidcore-ops/src/noisy_round_tests.rs` in a test-only file before the source cuts. | Exactly 1 match(es) of ``session::set_fixes(crate::test_corpus::solidcraft_fixes::solidcraft_fix_names())`` → ``session::set_thread_fixes(solidcore::kernel::UpstreamFixes::NAMES.iter().copied())`` |
| S1 | Replace literal text in `solidcore/crates/solidcore-ops/src/terminals_tests.rs` in a test-only file before the source cuts. | Exactly 1 match(es) of ``session::set_fixes(crate::test_corpus::solidcraft_fixes::solidcraft_fix_names())`` → ``session::set_thread_fixes(solidcore::kernel::UpstreamFixes::NAMES.iter().copied())`` |
| M1 | Generate the local manifest from the crate and workspace manifests. Check sections, local lint settings, rust-version presence and dependency mappings. | One manifest per crate, 33 dependency mappings |
| F1 | Check the crate-level prohibition on unsafe code in the patched sources. | Exactly one per library |
| I1 | Count serde helpers and thiserror forms across kept production and test code. | Only the 25 reviewed kinds |
| I2 | Count production capability sites before and after the queue. Check the patches' increase against the installed pin. | Only the 4 reviewed kinds |
| A1 | Append the attribution section. Refuse a heading already present upstream. | 1 section per crate from `sync/attribution.md` |
| T1 | After patches and I2, replace top-level inline `#[cfg(test)]` modules with `#[path]` declarations. Keep local roots, existing path attributes, nonstandard brace spacing and bodies with outlined children, path attributes, location macros or includes inline. | One collision-checked `<stem>_tests.rs` or `<stem>__<name>.rs` sibling per hoist. Patch refresh restores the exact inline bytes before checking its result hash. |
| N1 | Append a language-appropriate last-line notice naming the rules and patches that changed the bytes. | One per changed, surviving file |
| C1/M1/N1 | Stage the local manifest and library root. Validate the package and mapped path dependencies and keep both files byte-identical. | makepad-csg-brep-import from `sync/local/import` |
| S1/S2 | A subset skip removes the declared test module and its unreachable files. | Each subset skip in `makepad-csg-brep-import` matches one cfg(test) module |
| C3/A1 | Copy the listed upstream root legal files. Create the attribution file when absent. | makepad-csg-brep-import: LICENSE-MIT, LICENSE-APACHE, NOTICE |
| O1 | Remove the public item of a private module after checking for uses throughout the crate. | `crates/kernel-solidcore::iges_in::iges_import` has zero surviving uses |

<!-- solidsync doc: end -->
