# Makepad Maths

A living maths book. A page is text with formulas in it; every formula is evaluated, every picture is sampled by machine code compiled from its formula, and every claim is proved, enclosed, sampled or refuted in front of the reader.

- **Steps or Scroll.** Each `##` heading of a book is a step. *Steps* shows one at a time, with the progress dots, *Previous* and *Got it · Next* below it (also Alt+Left/Right and PageUp/PageDown). The whole book is evaluated either way.
- **Course.** "From High School to the Frontier" is built in: 24 chapters in 8 stages. What you have finished is kept on the device.
- **Your own course.** *Open Course Folder…* takes any folder of `.maths` files, grouped by subfolder and sorted by name, titled by their `# Title` line. Or start with `--course <folder>`, or set `MAKEPAD_MATHS_COURSE=<folder>`.
- **AI Tutor.** A chat beside the page with the model you pick. It sees the open step with its values and errors, moves sliders, and writes new steps into the book. What it writes is evaluated first, and each change is one step of undo.

## Run

From the repository's root:

```sh
makepad run makepad-maths
makepad run makepad-maths -- --course path/to/course
```

## The browser

A page has no tutor, so the build leaves the `ai` feature out. From `apps/apps`:

```sh
cargo makepad wasm --compiler=relax --link-table build -p makepad-maths --release --no-default-features
```

The bundle is `target/makepad-wasm-app/release/makepad-maths`. Serve it with the two headers that threads need:

```
Cross-Origin-Embedder-Policy: require-corp
Cross-Origin-Opener-Policy: same-origin
```

For a server that cannot send them, add `--no-threads` after `--link-table`: the same page on one thread.

## The language

```
# A chapter
## A step
Words with $x^2$ in them.

a = 2 from 0 to 5 step 0.1

f(x) = Sin[a x]

  Plot[f(x), {x, -5, 5}]

> Sin[x]^2 + Cos[x]^2 == 1 -- why it holds
```

A line that starts with two spaces is a formula whose answer or picture is shown. `from .. to .. step` gives a number its slider. Lines with `>` are claims; `> = ...` goes on from the line above.
