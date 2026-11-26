use makepad_motion::{layers, plain::{self, subset, Source}, MotionDoc};

#[test]
fn peer_subset_classifies_every_motion_constructor() {
    let mut missing = Vec::new();
    for layer in layers::LAYERS {
        if subset::layer(layer.name).is_none() {
            missing.push(layer.name.to_owned());
        }
        let fields = layers::field_specs(layer.name);
        assert!(!fields.is_empty(), "no fields reflected for {}", layer.name);
        for spec in fields {
            if subset::field(layer.name, &spec.name).is_none() {
                missing.push(format!("{}.{}", layer.name, spec.name));
            }
            if layers::is_common(&spec.name) && subset::field("Common", &spec.name).is_none() {
                missing.push(format!("Common.{}", spec.name));
            }
        }
    }
    for spec in layers::document_specs() {
        if subset::field("Motion", &spec.name).is_none() {
            missing.push(format!("Motion.{}", spec.name));
        }
    }

    // The fixture enumerates the fully installed module, after the forms and
    // shared vocabulary have been re-exported. Only this oracle runs Splash.
    // The scene installer registers these two names by numeric LiveId. Supply
    // their spellings for key.to_string(), just as an author using them does.
    for name in ["Kernel", "Sim"] {
        makepad_motion::input_id(name);
    }
    let doc = MotionDoc::load(r#"use mod.motion.*
        let names = []
        for key, value in mod.motion { names.push(key.to_string()) }
        Motion{duration: 1 layers: [] tags: names}"#).unwrap();
    assert!(doc.tags.iter().any(|name| name == "keys"), "missing forms re-export");
    for name in doc.tags {
        if subset::constructor(&name).is_none() {
            missing.push(format!("mod.motion.{name}"));
        }
    }
    missing.sort();
    missing.dedup();
    assert!(missing.is_empty(), "unclassified names: {}", missing.join(", "));
}

fn a_use_after_a_prototype_changes_the_picture() {
    // Keep both sources byte-aligned so locations are identical too.
    let imported = "use mod.motion.*\nlet Rect = Ellipse{fill: #f00}\nuse mod.motion.Rect\nMotion{duration: 1 layers: [Rect{size: vec2(20, 10) fill: #f00}]}";
    let local = imported.replace("use mod.motion.Rect", "//  mod.motion.Rect");
    let syntax = makepad_splash_syntax::parse(imported);
    assert!(syntax.errors.is_empty(), "{:?}", syntax.errors);
    let local_syntax = makepad_splash_syntax::parse(&local);
    assert!(local_syntax.errors.is_empty(), "{:?}", local_syntax.errors);
    assert_eq!(syntax.stmts, local_syntax.stmts);
    assert_ne!(syntax.uses, local_syntax.uses);

    let both = plain::read(imported).unwrap_err();
    assert!(both.iter().any(|d| d.message.contains("`use mod.motion.Rect`") && d.loc.line == 3));
    for src in [imported, &local] {
        let errors = plain::read(src).unwrap_err();
        assert!(errors.iter().any(|d| d.message.contains("`let Rect` shadows Motion's `Rect`") && d.loc.line == 2));
    }
    let a = MotionDoc::load(imported).unwrap();
    let b = MotionDoc::load(&local).unwrap();
    assert!(matches!(a.layers[0].kind, makepad_motion::LayerKind::Rect { .. }));
    assert!(matches!(b.layers[0].kind, makepad_motion::LayerKind::Ellipse { .. }));
}

#[test]
fn peer_reader_refuses_the_hostile_corpus() {
    a_use_after_a_prototype_changes_the_picture();
    // The full loader also refuses color(...): the form produces an array.
    let channels = r#"use mod.motion.*
        Motion{duration: 1 layers: [Ellipse{size: [32, 20] fill: color(0.5, 0.25, 1)}]}"#;
    let errors = plain::read(channels).unwrap_err();
    assert!(errors.iter().any(|d| d.path == "layers[0].fill" && d.message == "`color(...)` is not in the data subset: write the colour as `#rrggbb` or `#rrggbbaa`"));
    assert!(MotionDoc::load(channels).is_err());
    let prefix = "use mod.motion.*\n";
    for (name, body, expected) in [
        ("cycle", "let a = b\nlet b = a\nMotion{duration: 1 layers: []}", "cycle"),
        ("number", "Motion{duration: 1e999 layers: []}", "1e999"),
        ("nonfinite channel", "Motion{duration: 1 background: color(1e999, 0, 1) layers: []}", "1e999"),
        ("asset", "Motion{duration: 1 layers: [Rect{size: [1, 2] fill: asset(1, 2)}]}", "asset"),
        ("shader", "Motion{duration: 1 layers: [Shader{}]}", "Shader"),
        ("future layer", "Motion{duration: 1 layers: [Sparkle{}]}", "newer Work"),
        ("subtraction", "Motion{duration: 1 layers: [Rect{size: [8 -2]}]}", "subtraction"),
        ("index", "let a = [2, 4]\nMotion{duration: 1 layers: [Rect{size: [a[0], 4]}]}", "indexing"),
        ("function", "Motion{duration: 1 layers: [Rect{x: fn(t) { t } size: [1, 1]}]}", "`fn` is code"),
        ("font file", r#"Motion{duration: 1 layers: [Text{text: "hi" font: Font{family: "folder/face.TTF"}}]}"#, "path"),
        ("file extension", r#"Motion{duration: 1 layers: [Text{text: "hi" font: Font{family: "face.WoFf2"}}]}"#, "path"),
        ("invalid path", r#"Motion{duration: 1 layers: [Path{svg: "M0 0 ?"}]}"#, "SVG path data"),
        ("missing path operand", r#"Motion{duration: 1 layers: [Path{svg: "M0 0 L"}]}"#, "expects"),
        ("nonfinite path operand", r#"Motion{duration: 1 layers: [Path{svg: "M0 0 L1e999 0"}]}"#, "finite"),
        ("key handles", "Motion{duration: 1 layers: [Rect{size: [2, 2] x: keys([0, 1], [1, 2, @bezier])}]}", "bezier"),
        ("key record", "Motion{duration: 1 layers: [Rect{size: [2, 2] y: keys([0, 1, {out: [1, 2]}])}]}", "handles"),
        ("path morph", r#"Motion{duration: 1 layers: [Path{svg: tween("M0 0", "M1 0", 0, 1)}]}"#, "keyed"),
        ("repeat count", "let n = 3\nMotion{duration: 1 layers: [Repeat{count: n layer: Rect{size: [1,1]}}]}", "literal"),
    ] {
        let errors = plain::read(&format!("{prefix}{body}")).unwrap_err();
        assert!(errors.iter().any(|d| d.message.contains(expected)), "{name}: {errors:?}");
    }
    let refusals = plain::read(&format!("{prefix}let unused = keys([0, 1, @bezier], [1, 2, @wiggle])\nlet unused_input = input(@list)\nMotion{{duration: 1 post: [] layers: [Rect{{size: [1, 2] x: fn(t) {{ t }} y: beat(2)}} Shader{{}}]}}")).unwrap_err();
    for (path, term) in [("post", "post"), ("layers[0].x", "fn"), ("layers[0].y", "beat"), ("layers[1]", "Shader")] {
        assert!(refusals.iter().any(|d| d.path == path && d.message.contains(term) && d.loc.line == 4), "{path}: {refusals:?}");
    }

    for (path, term) in [("unused[0][2]", "bezier"), ("unused[1][2]", "wiggle"), ("unused_input[0]", "@list")] {
        assert!(refusals.iter().any(|d| d.path == path && d.message.contains(term)), "{path}: {refusals:?}");
    }

    let deep = format!("{prefix}Motion{{duration: 1 layers: {}0{}}}", "[".repeat(100_000), "]".repeat(100_000));
    match Source::parse(&deep) {
        Err(errors) => assert!(errors.iter().any(|d| d.message.contains("deep")), "missing nesting diagnostic: {:?}", errors.first()),
        Ok(source) => assert!(source.lower().is_err(), "nested arrays cannot form a layer"),
    }

    let mut fan = format!("{prefix}let a0 = Rect{{size: [1, 1]}}\n");
    for i in 1..=32 {
        let prev = format!("a{}", i - 1);
        fan.push_str(&format!("let a{i} = [{prev} {prev} {prev} {prev}]\n"));
        if i == 20 || i == 32 {
            let src = Source::parse(&format!("{fan}Motion{{duration: 1 layers: a{i}}}")).unwrap();
            assert_eq!(src.cost(), if i == 20 { 1 << 40 } else { u64::MAX }, "fan-out at {i}");
        }
    }
    let repeated = Source::parse(&format!("{prefix}let R = Repeat{{count: 4 layer: Rect{{size: [1, 1]}}}}\nMotion{{duration: 1 layers: [Repeat{{layer: R count: 3}}]}}")).unwrap();
    assert_eq!(repeated.cost(), 12);
    // A zero-copy Repeat still owns the expanded template in both layer models.
    let zero = format!("{prefix}let A = Rect{{size: [1, 1]}}\nlet B = Group{{layers: [A A A A]}}\nMotion{{duration: 1 layers: [Repeat{{count: 0 layer: B}}]}}");
    let parsed = Source::parse(&zero).unwrap();
    assert_eq!(parsed.cost(), 6, "lowering builds the template even when nothing repeats");
    let data = parsed.lower().unwrap();
    let vm = MotionDoc::load(&zero).unwrap();
    assert_eq!(data.layers, vm.layers, "zero-copy repeat retains its template");
    let makepad_motion::LayerKind::Repeat { layer, .. } = &data.layers[0].kind else { panic!("missing repeat") };
    assert!(matches!(&layer.kind, makepad_motion::LayerKind::Group { layers, .. } if layers.len() == 4));

    let mixed = format!("{prefix}let A = Rect{{size: [1, 1]}}\nMotion{{duration: 1 layers: [Repeat{{count: 0 layer: A}} Repeat{{count: 3 layer: A}}]}}");
    assert_eq!(Source::parse(&mixed).unwrap().cost(), 4, "the whole document lowers four layers and draws three");

    let long = "a".repeat(4 * 1024 * 1024);
    let doc = plain::read(&format!("{prefix}Motion{{duration: 1 layers: [Text{{text: \"{long}\"}}]}}")).unwrap();
    assert!(matches!(&doc.layers[0].kind, makepad_motion::LayerKind::Text { source: makepad_motion::TextSource::Text(t), .. } if t.len() == long.len()));

    let whole = format!("{prefix}Motion{{duration: 1 layers: [Rect{{size: [2, 3] fill: #fed}}]}}");
    for end in 0..whole.len() {
        assert!(plain::read(&whole[..end]).is_err(), "accepted truncated source at byte {end}");
    }
    plain::read(&whole).unwrap();
    let root = "Motion{duration: 1 layers: []}";
    for (source, message) in [
        (root.to_string(), "a data source starts with `use mod.motion.*`"),
        (format!("// use mod.motion.*\n{root}"), "a data source starts with"),
        (format!("use mod.motion.Rect\n{root}"), "`use mod.motion.Rect` is not in the data subset"),
        (format!("use mod.motion.*\nuse mod.other.*\n{root}"), "`use mod.other.*` is not in the data subset"),
        (format!("use mod.motion.*\nlet A = 1\nuse mod.motion.*\n{root}"), "`use mod.motion.*` is not in the data subset"),
        (format!("use mod.motion.*; let keys = 1; {root}"), "`let keys` shadows Motion's `keys`"),
        (format!("use mod.motion.*; let Motion = 1; {root}"), "`let Motion` shadows Motion's `Motion`"),
    ] {
        let errors = Source::parse(&source).unwrap_err();
        assert!(errors.iter().any(|d| d.message.contains(message)), "{source}: {errors:?}");
    }
    plain::read(&format!("/* header */ use mod.motion.*; use mod.motion.*; {root}")).unwrap();
}

fn compare(name: &str, source: &str) {
    let vm = MotionDoc::load(source).unwrap_or_else(|e| panic!("{name} VM: {e:?}"));
    let data = plain::read(source).unwrap_or_else(|e| panic!("{name} data: {e:?}"));
    macro_rules! equal {
        ($($field:ident),*) => {
            $(assert_eq!(data.$field, vm.$field, "{name}: {}", stringify!($field));)*
        }
    }
    equal!(size, duration, fps, bpm, background, stops, inputs, input_values, layers);
    for i in 0..6 {
        let t = data.duration * i as f64 / 5.0;
        assert_eq!(data.eval(t).frame().hash(), vm.eval(t).hash(), "{name} frame at {t}");
    }
    let scripted = source.replacen("Motion{", "Motion{color: @display ", 1);
    assert!(plain::read(&scripted).is_err(), "{name} admitted scripted field");
    MotionDoc::load(&scripted).unwrap_or_else(|e| panic!("{name} scripted VM: {e:?}"));
}

#[test]
fn peer_subset_reads_like_motion_load() {
    compare("prototype", r#"use mod.motion.*
        let Card = Rect{size: [10, 20] radius: 2 fill: #f00}
        Motion{label: "slide" brief: "shapes" tags: ["slide", @title] size: vec2(440, 320)
            duration: 3 fps: 48 bpm: 92 background: #202020 layers: [
            Card{name: "card" size: vec2(10.3, 12.2) fill: #0af stroke: #cdf width: 4
                 trim_start: 0.1 trim_end: 0.9 cap: @round at: [5, 12] x: 2 y: 7
                 scale: [1, 2] rotate: 16 anchor: [0.2, 0.3] opacity: 0.8 blend: @screen
                 span: [0, 2] blur: 0.3 feather: 1 feather_side: @outer visible: true locked: true hard_cut: true}
            Ellipse{size: vec2(16, 9)}
        ]}"#);
    compare("animated shapes", r#"use mod.motion.*
        Motion{duration: 4 stops: [0, 1.5, 4] layers: [
            Ellipse{name: "orbit" size: tween(vec2(12, 15), [40, 30], 0, 2, @ease_out)
                fill: keys([0, #fff], [2, #369, @ease_in_sine]) stroke: #abcd width: 3
                trim_start: 0.1 trim_end: 0.8 cap: @square
                x: repeat(keys([0, 1], [1, 50]), 1.25, @pingpong, 3)
                at: keys([0, [1, 2]], [2, vec2(6, 8), @hold])}
            Rect{size: [3, 5] stroke: #def rotate: repeat(tween(0, 90, 0, 2), 0)}
        ]}"#);
    compare("structural inputs", r#"use mod.motion.*
        Motion{duration: 4 inputs: {
            w: input(@number, 12, "width") frame: input(@vec2, [222.25, 108], "canvas")
            ink: input(@color, #bcdefaaa, "accent") show: input(@bool, true, "visible")
            title: input(@text, "Introduction", "label")
        } size: in(@frame) background: in(@ink)
        layers: [Rect{name: in(@title) size: vec2(in(@w), 8) fill: in(@ink) visible: in(@show) x: in(@show)}]}"#);

    compare("masked group", r#"use mod.motion.*
        Motion{duration: 3 layers: [Group{size: [180, 90] stagger: 0.25 mask_mode: @luma
            mask: Ellipse{size: [50, 30]}
            layers: [Rect{size: [30, 10] fill: #baf x: tween(0, 80, 0, 1)}
                     Group{layers: []}]
        }]}"#);
    compare("repeat layouts", r#"use mod.motion.*
        let DotShape = Ellipse{size: [10, 10] fill: #fed}
        Motion{duration: 4 layers: [
            Repeat{layer: DotShape count: 6 layout: @grid columns: 3 spacing: [20, 15] delay: 0.12
                step: {x: 1 y: 2 rotate: 5 scale: 0.05 opacity: -0.04} jitter: {x: 2} seed: 13}
            Repeat{layer: DotShape count: 3 layout: @radial radius: 30 start: 15 sweep: 270 face: true}
            Repeat{layer: DotShape}
        ]}"#);
    compare("paths", r#"use mod.motion.*
        Motion{duration: 2 layers: [
            Path{svg: "M0 0 L20 30 Z" stroke: #fd8 width: 3 trim_start: 0.1
                 trim_end: tween(0, 1, 0, 1) cap: @butt join: @bevel}
            Path{points: [[0, 0], vec2(20, 10), [16, 25]] fill: #26a closed: true smooth: true}
        ]}"#);

    compare("title slide", r#"use mod.motion.*
        let Title = Font{family: "Inter" weight: 640 italic: true}
        Motion{duration: 3 inputs: {title: input(@text, "A new beginning", "Headline")}
            layers: [Text{text: in(@title) font: Title by: @word stagger: 0.14
                size: 52 color: #aef align: @center valign: @bottom line_height: 1.3
                tracking: tween(-1, 1.5, 0, 2) wrap: 350 fit: @safe reveal: tween(0, 1, 0, 2)}
                Text{text: "Sübtitle \u{2605} \x41 \n \other"}]}"#);
    compare("input declaration order", r#"use mod.motion.*
        let n = 1
        Motion{duration: 2 layers: [] inputs: {amount: input(@number, n) ink: input(@color, #f80) amount: input(@number, 3)}}"#);

}
