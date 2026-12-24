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

A page has no tutor, so the build leaves the `ai` feature out. There are two bundles, both plain folders of static files. From `apps/apps`:

```sh
# One thread: works on any static host.
MAKEPAD_WASM_PREBUILT_STD=1 cargo makepad wasm --pack=app --panic=trap --no-location-detail --link-table --no-threads build -p makepad-maths --release --no-default-features

# Threads: the book is evaluated beside the page, which never waits for it.
cargo makepad wasm --compiler=relax --pack=app --panic=trap --no-location-detail --link-table build -p makepad-maths --release --no-default-features
```

The bundle is `target/makepad-wasm-app/release/makepad-maths`; the second build replaces the first, so copy it away in between. The threaded one needs a server that sends these headers:

```
Cross-Origin-Embedder-Policy: require-corp
Cross-Origin-Opener-Policy: same-origin
```

- `--link-table` lets the page link the code it compiles from formulas. Without it they are interpreted.
- `--pack=app` runs the app once natively, puts the shaders it saw in the bundle and leaves out the script modules and page code it does not use.
- `--panic=trap --no-location-detail` drops the panic messages and their source locations. What each trap was is in `makepad-maths.symbols.txt` beside the bundle.
- `MAKEPAD_WASM_PREBUILT_STD=1` takes the installed `wasm32-unknown-unknown` standard library. There is none with threads, so `rustc` has to build it for those, which needs the sources of its dependencies; `--compiler=relax` does not.

Let the server compress: gzip or brotli make the download about a quarter of the size.

## The language

```
# A chapter
## A step
Words with $x**2$ in them, or $\alpha^2$ in TeX.

a = slider(2, 0..5, 0.1)

f = |x| sin(a*x)

  plot(f, -5..5, {grid: true})

> sin(x)**2 + cos(x)**2 == 1 -- why it holds
```

The language is Splash. A line that starts with two spaces is a formula whose answer or picture is shown. `slider(start, from..to, step)` gives a number its slider, `|x| ...` or `fn f(x) { ... }` makes a function, and options are an object at the end. Lines with `>` are claims; `> = ...` goes on from the line above.
