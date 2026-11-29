# Staging the solidcore kernel for Fab

From the repository root, run the tool against a pack of upstream solidcore pins.
<!-- solidsync pin: begin -->

The kernel pin is `faa0d7aaf1c8a59729bf6edad2d3a150a0fdbda8` (2026-11-29). The first was `88c4e8eb9e548034e1af2a76f120a5727f2ef5ee`.

<!-- solidsync pin: end -->
The same pin supplies `upstream/kernel` (solidcore), `upstream/record` (solidcore-record),
`upstream/convert` (solidcore-convert), `upstream/ops` (solidcore-ops) and
`upstream/step` (solidcore-step).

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
failure. For `feature`, start the reason with the Cargo feature name. The test or an
enclosing module must require it through `cfg`, and the generated manifest must leave
it off by default. These test skips and `#[ignore]` each remove one test. Every skip entry must match
once. Each named caller removal in `rules.toml` must also give the removed test or helper
path in `uses`. A stale entry stops the sync. An upstream rustc failure on the unpatched
source calls for another pin.

D1 drops the declared native module when the record crate is enabled. S3 keeps the build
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

F1 requires exactly one crate-level `#![forbid(unsafe_code)]`. I1 counts the serde helpers and
thiserror forms in all kept library code, including the tests. I2 counts capability sites in
production library code. The summary shows up to ten original source locations per kind and
writes every site to `target/solidsync/<full-commit>/i2.txt`. A newly observed kind stops the
run for review. After the queue the tool scans the patched sources again. The pin records
both inventories. An increase in the number of sites the queue adds for any I2 kind stops
the sync and lists the sites for review. The dry run builds the transformed source and manifest in memory.

## Install and verify

From the root of a real checkout, run a dry sync with either full commit ID named in
the pack. Review its counts, inventory changes and private scan before installing.

```sh
makepad run --unattended makepad-solidsync -- sync --dry-run --pin <full-sha> --pack <dir>
makepad run --unattended makepad-solidsync -- sync --pin <full-sha> --pack <dir>
makepad run --unattended makepad-solidsync -- verify
```

For a trial install, add `--dest target/solidsync/dest-test` to the sync and verify commands.
An empty trial destination takes its initial patch queue from `sync/patches/`.
Subsequent trial runs use that destination's own queue.
The tool copies each crate's `src/`, declared `build.rs`, generated `Cargo.toml` and the
workspace's root `LICENSE`, `NOTICE` and `ATTRIBUTION.md`. Other crate files, including
`ci.toml`, belong to Fab. A1 appends the section from `sync/attribution.md` once per crate.
If upstream already has its heading, review the attribution before continuing.

After applying the patches, N1 compares each surviving file with its raw-stage bytes.
Every changed Rust, TOML or Markdown file ends in a single comment naming its rules and
patch numbers. A Rust line uses `//`, TOML uses `#` and Markdown uses an HTML comment.
The notice goes below the existing content to preserve source line numbers. LICENSE
and NOTICE keep their upstream bytes.

The tool private-scans the diff with paths relative to the apps repository. A hit stops
installation. After a clean scan it records the destination, staged replacements and file
hashes in `target/solidsync/<pin>/install.journal`. If interrupted, repeat the install
command. The tool resumes the journal for that destination, checks the result, writes
`summary.txt` beside the stage and removes the journal.

`sync/manifest.txt` records the SHA-256, byte count and destination-relative path of each
owned crate file and patch, sorted by path. Run `verify` to find changed, missing or extra
files. `sync/pin.toml` records the commit, committer date, subject, tool version and inventory
counts. The summary compares inventories, fix flags, manifest settings and file and line counts.

Land a tool or rule change with a re-sync at the installed pin. A same-pin sync installs the
current rules and restores owned source files to the derived bytes. A pin move first derives
the installed pin again, with the tool being run and the `rules.toml`, `skip.txt`,
`attribution.md` and patch queue committed at the lane's HEAD, and compares the result with
the installed manifest. It then checks the installed crate files and derives the new pin with
the working rules and queue. So a rule that upstream made stale, or a patch re-ported at the
new pin, is fixed in the working copy during the move, while the installed pin keeps the
inputs that made it. A pin move is one commit: the rules, skips, queue, attribution and the
installed tree go in together. Committing the new pin's rules or a re-ported patch before the
install makes the next run's re-derive fail, by design. Resolve any difference at the
installed pin before advancing it. A `--dest` trial has no HEAD of its own, so both of its
derivations use the working inputs.

For an automated box round, pass the pack tar to devhub with
`--tree --input UPSTREAM_PACK=<tar>`. Devhub unpacks it at `$UPSTREAM_PACK`.
Its `pack.txt` has two lines, `old <sha> <tree>` and `new <sha> <tree>`.
Its `pins.bundle` carries `refs/pins/<sha>` for both commits. A same-pin round uses
the same ref and tree for both lines. The tool opens a temporary shallow repository
under `target/solidsync/` and checks both tree hashes before using the pack.

```sh
makepad run --unattended makepad-solidsync -- drive --pack "$UPSTREAM_PACK" --out "$DEVHUB_KEEP/outbox"
```

`drive` syncs the new pin with `--fix-rules` and runs `doc` and `verify` after install.
Read `status` (`ok` or `stop`), `stops.txt` and `report.md` in the outbox. Apply
the files under `tree/` and the deletions in `deleted.txt` relative to the apps repository.
They include rule fixes made before a stop. `guards.txt` lists the patch guards and
`commit.txt` supplies the commit message. To resume, pass `--carry <previous-outbox>/carry`.
The carry contains the patch work directories and, for a conflict or stale patch, the
ruled tree needed for the re-port. On a stop, `carry/made/` contains a review copy of
each patch made from an editable work directory. Compare it with `carry/work/NNNN/lines.txt`.
The next round reads `carry/work/` and remakes those patches from the seeds.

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

When updating solidcore from `faa0d7aaf1c8a59729bf6edad2d3a150a0fdbda8`, compare `model/src/tess.rs` with `solidcore/crates/solidcore-tess/src/mesher/mod.rs::split_thin_loops` and `solidcore/crates/solidcore-tess/src/mesher/edges.rs::split_segments`. From `88c4e8eb9e` to `faa0d7aaf1` `split_thin_loops` changed only in formatting and `split_segments` is unchanged.

<!-- solidsync watch: end -->

Fab splits parameters only,
omits the node cap, and fails tessellation with the face ID if its loop still cannot enclose area.

### Behaviour patch queue at the pin

<!-- solidsync patches: begin -->

| Patch | What | Why | Upstreamable | Guard |
|---|---|---|---|---|
| 0001 `makepad-hooks` | a poll observer on `CancelToken` | Fab checks the guarded worker stack and gives way to previews at kernel cancellation polls. | yes: a poll observer on CancelToken | makepad-csg-brep-model/corpus::stack_limit_and_cancel_are_errors; makepad-csg-brep/lib::poll_observer_runs_once_per_public_poll |
| 0003 `shell-tangent-open-face-bridge` | a shell closes where a round runs tangent onto its open face | Pair an inset round with the mapped use of the copied open face so the shell closes along its tangent rim. | yes: pairs an inset shell's offset and copied face uses across a tangent open-face edge | makepad-csg-brep-model/corpus::a_rounded_box_shells_open_with_walls_that_follow_its_rounds |
| 0006 `face-copy-trim-bound-memo` | memoizes the face-copy trim deviation bound (`trim_same_parameter_deviation_bound`, WR-450) by its exact inputs and entry evaluation flags, in `Caches::trim_copy_bounds` beside #22467's `TrimBoundMemo`; off with `memoize_curve_caches` | Memoize the face-copy trim deviation bound by its exact inputs and entry evaluation flags, so a shell's successive Booleans stop recomputing it on identical inputs (performance only: bodies, trims and meshes are bit-for-bit unchanged). | yes: a sibling of #22467's TrimBoundMemo for the WR-450 face-copy bound, off with memoize_curve_caches | makepad-csg-brep-model/corpus::a_rounded_box_shells_open_with_walls_that_follow_its_rounds; makepad-csg-brep/lib::face_copy_bound_reuses_only_identical_inputs |
| 0007 `step-read-polls-cancel` | Adds `read_solids_until`, which polls the kernel cancellation token before each item and each shell face. | A cancelled STEP import must release the model worker while decoding a large solid. | yes: callers can interrupt STEP topology at item and face boundaries using the kernel cancellation token. | makepad-csg-brep-model/corpus::step_read_stops_when_cancelled |
| 0008 `fast-shortcuts` | Adds per-kernel Fast flags, four shared gate counters and a trim floor of 10,000 zone tolerances. New kernels use Exact. The boolean's `cache_kernel` copies the flags onto upstream's `metadata_view`; the assignment stays there, so optional proof views (`optional_proof_view`) start in Exact. | Share four per-kernel modelling gate counts and require the trim-image shortcut to span the configured number of zone tolerances. New kernels use Exact. | no: this opt-in modelling mode trades proofs for speed. | makepad-csg-brep-model/corpus::fast_gates_fire_and_exact_never_does |
| 0009 `fast-line-solve-keeps-guesses` | S1 lets the line solver keep its guesses when Fast skips certification. | When Fast skips the line certificate, the existing line solver keeps its leaf guesses. | no: this opt-in modelling mode trades proofs for speed. | makepad-csg-brep-model/corpus::fast_gates_fire_and_exact_never_does |
| 0010 `fast-trim-carry-unproved` | S2 lets the merge carry the trim when Fast skips the same-parameter deviation bound. | When Fast skips the deviation bound, the merge carries the trim on its existing unproved path. | no: this opt-in modelling mode trades proofs for speed. | makepad-csg-brep-model/corpus::fast_gates_fire_and_exact_never_does |
| 0011 `fast-seam-reach-unbounded` | S3 returns an unproved intersection reach. Callers use their unbounded reach and the summed tolerance band. | When Fast skips the normal-cone reach enclosure, callers use their existing unbounded reach. | no: this opt-in modelling mode trades proofs for speed. | makepad-csg-brep-model/corpus::fast_gates_fire_and_exact_never_does |
| 0012 `fast-trim-image-unbounded` | S5 skips the fitted trim-image gap bound in Fast only when the 3D edge spans the trim floor, at both entries of the bound: `trim_image_gap_bound_within` and, since `faa0d7aaf1`, `trim_image_gap_bound_within_any`, which the trim-deviation callers now use. An edited trim keeps its tolerance, a raised trim adds no bound to the maximum, and the curve-class calculation makes no tube. | Fast may skip the fitted trim-image gap bound on a trim spanning the modelling floor. Smaller trims retain the fit proof. | no: this opt-in modelling mode trades proofs for speed. | makepad-csg-brep-model/corpus::fast_gates_fire_and_exact_never_does |
| 0014 `line-solve-seam-memo` | `LsiGlobalSolver::new` in `surface/surface/p1.rs` creates a memo for one line/surface walk. Exact and Fast reuse a seam answer only for identical UV bits and equal kernel inputs. | Performance only. The line solver in surface/surface/p1.rs keeps repeated seam answers. Bodies, trims and meshes are bit for bit unchanged. | yes: a per-solve memo of a pure predicate, off with memoize_curve_caches | makepad-csg-brep-model/corpus::a_rounded_box_shells_open_with_walls_that_follow_its_rounds; makepad-csg-brep-model/corpus::a_rounded_shell_matches_with_the_seam_memo_verified |
| 0015 `read-only-face-point-class` | The read-only adapter resolves the face in its owning B-rep and runs `sm_ComputeFacePointClass` using prepared classification. It builds no cache or UV trim. | WR-647 reaches the read-only face point classification while shelling a box cut by a three-circle loft. Resolve the face and classify on its prepared B-rep. | yes: a read-only twin of sm_ComputeFacePointClass on upstream's prepared classification; the head's diff does not touch the lines it edits | makepad-csg-brep-model/corpus::a_box_less_a_three_circle_loft_shells_open_at_its_floor |

<!-- solidsync patches: end -->

#### Notes on the patches

- **0006** — performance: a shelled rounded box repeats 56 of its 172 face-copy bounds on identical inputs across its Booleans. The native A/B on one bench box: the shell 1,230 to 976 ms (-21%), the motor mount 1,686 to 1,673 ms, the housing build 241 to 238 ms, and a boolean with no repeats 241 to 244 ms (its keys' cost). Bodies, trims and meshes are unchanged bit for bit. The guards are `a_rounded_box_shells_open_with_walls_that_follow_its_rounds` (memos off vs on: equal body, trim and mesh digests) and `face_copy_bound_reuses_only_identical_inputs`.
- **0007** — An import can release the worker while decoding a large solid. The guard is `step_read_stops_when_cancelled`.
- **0008** — Cache clears preserve the mode and boolean cache kernels count hits for the same operation.
- **0009** — Line certification used 11.92% of Exact time on the motor mount. The leave-one-out saving is pending the F3 benchmark.
- **0010** — The bound used 31.89% of Exact time when thickening the whole closed loft. The leave-one-out saving is pending F3.
- **0011** — The reach calculation used 21.63% of Exact time on the boolean difference. The leave-one-out saving is pending F3.
- **0012** — F0 measured 17.3% of Exact time across the closed-loft thickens and 29.9% on the cut loft. The bound used under 5% on all kernel-direct workloads and up to 6.1% on individual ops shells. The leave-one-out saving is pending F3.
- **0014** — Rounded-box corner patches repeatedly test the same points. The rounded-shell guard compares body, trim and mesh digests with memos off and on. The verification guard repeats the memo-on build with `set_verify(true)` and compares all three digests in the same run.
- **0015** — WR-647 reaches this path while shelling a box cut by a three-circle loft. The guard is `a_box_less_a_three_circle_loft_shells_open_at_its_floor`.

A patch's guard proves the patched code runs. Where a passing build does not prove that, the
patch carries a work counter and the guard asserts it is above zero. When that assert fails
after a sync, the test is not edited to pass: either a part that reaches the site replaces the
fixture, or upstream filled the gap and the patch retires.

The guard for 0008–0012 is `fast_gates_fire_and_exact_never_does`. It covers S1, S2, S3 and S5.

At `faa0d7aaf1` upstream added observation-only cancel tokens for optional proof work. Patch 0001
calls Fab's poll observer once per public poll on them too (`is_cancelled` and `check`); its
unit test `poll_observer_runs_once_per_public_poll` counts the calls on ordinary, joined and
observed tokens.

### Known upstream failures at the pin

Fab carries no fix for these: a fix would change Exact's bodies, and upstream's own fix is pending.
Each one comes back with the sync that un-ignores its upstream test.

- **A box with a lofted tunnel, shelled 1 mm inward, open at its side or at its floor.**
  - **What fails.** Fast and Exact build the same closed shell of the right shape (14 faces, 30 edges, 20 vertices). It fails the kernel's full check with `SmFace::Test #36 Face Near missing Seam: Face Surface Seam has suspicious Edge near seam`. The inner offset loft is a B-spline surface with its seam along U, and the seam edge ends just off the vertex beside the seam.
  - **Open at the side.** The seam edge misses the vertex on the inner floor by 4.33e-9 of the loft's turn, which is 3.58e-7 mm. This is the case upstream's comment names.
  - **Open at the floor.** The seam edge misses the vertex on the inner side wall by -1.07e-8 of a turn, which is 7.32e-7 mm. Its trim ends at V = 0.999999989250789. Upstream's comment does not name this case.
  - **Upstream.** Upstream ignores `a_box_with_a_lofted_tunnel_shelled_passes_the_full_check` (`solidcore-ops/src/offset/tests.rs`) "until #17608 is fixed", so the sync drops it. The active tests on the same fixture check counts, one manifold shell, Level 0 validity and outward volume, and they pass.
  - **Before the sync**, the kernel refused both shells.
  <!-- solidsync known solidcore/crates/solidcore-ops::offset::tests::a_box_with_a_lofted_tunnel_shelled_passes_the_full_check: begin -->

  - **At `faa0d7aaf1`** upstream still ignores `offset::tests::a_box_with_a_lofted_tunnel_shelled_passes_the_full_check` for #17608.

  <!-- solidsync known solidcore/crates/solidcore-ops::offset::tests::a_box_with_a_lofted_tunnel_shelled_passes_the_full_check: end -->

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
batch is the five upstream suites (`makepad-csg-brep`, `makepad-csg-brep-record`,
`makepad-csg-brep-convert`, `makepad-csg-brep-ops`, `makepad-csg-brep-step`),
`makepad-csg-brep-model` (lib and corpus) and `fab-model`. A red test is rerun with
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
| C1 | Archive the configured root files and crate copy sets. Reject symlinks and compare archive paths to the pinned tree. | At least 1 file per copy path across 6 configured crate(s) |
| C2 | Reject the configured directory names, paths and media extensions. | 0 denied paths |
| C3 | Resolve the crate license and require the legal files in the stage. | Apache-2.0 or MIT OR Apache-2.0 |
| B1 | Check the build script, its inputs and its generated include. | One consumer of `upstream_fixes.rs` and the reviewed script hash `03d5f435fc971cd42b3917bfba3aa7df82d0249380c25eec014fca6699911949` |
| D1 | Remove the configured module declaration in a copied crate. | 1 × `pub mod native;` when `solidcore/crates/solidcore-record` is copied |
| S1 | Strip test items that use excluded capabilities, ignored tests and named callers. Check the surviving references. | Default minimum of 1 cut(s) per crate, overridable with `[[crate]].s1_min`. 67 configured caller(s) each matched once, zero surviving denied tokens |
| O1 | Remove reviewed items and import names left unused by earlier removals. | 58 configured orphan(s), each matched once with zero surviving uses in scope. A configured `shadowed` count must match the kept local let bindings exactly. A named `trait_impl` must match one implementation for the test struct. |
| S2 | Remove files whose module or include edges were all removed. | At least 0 deleted files per crate |
| S3 | Preserve files matching the explicit keep patterns. | At least 1 file per pattern |
| S4 | Remove tests named in the skip list for a reviewed runtime, test failure or default-off feature, and gate a `platform` entry's test off its platform. | Each entry matches once |
| D3 | Replace literal text in `solidcore/crates/solidcore-record/src/lib.rs` after the source cuts. | Exactly 1 match(es) of ``([`native`])`` → ``(`native`)`` |
| M1 | Generate the local manifest from the crate and workspace manifests. Check sections, local lint settings, rust-version presence and dependency mappings. | One manifest per crate, 10 dependency mappings |
| F1 | Check the crate-level prohibition on unsafe code. | Exactly one per library |
| I1 | Count serde helpers and thiserror forms across kept production and test code. | Only the 19 reviewed kinds |
| I2 | Count production capability sites before and after the queue. Check the patches' increase against the installed pin. | Only the 4 reviewed kinds |
| A1 | Append the attribution section. Refuse a heading already present upstream. | 1 section per crate from `sync/attribution.md` |
| N1 | Append a language-appropriate last-line notice naming the rules and patches that changed the bytes. | One per changed, surviving file |
| C1/M1/N1 | Stage the local manifest and library root. Validate the package and mapped path dependencies and keep both files byte-identical. | makepad-csg-brep-import from `sync/local/import` |
| S1/S2 | A subset skip removes the declared test module and its unreachable files. | Each subset skip in `makepad-csg-brep-import` matches one cfg(test) module |
| C3/A1 | Copy the listed upstream root legal files. Create the attribution file when absent. | makepad-csg-brep-import: LICENSE-MIT, LICENSE-APACHE, NOTICE |
| O1 | Remove the public item of a private module after checking for uses throughout the crate. | `crates/kernel::iges_in::iges_import` has zero surviving uses |

<!-- solidsync doc: end -->
