//! Exact-kernel parts through the tessellator: watertight meshes, guarded errors, edge convexity.
//!
//! Bodies and meshes are bit for bit stable within one run, and from run to run on one box. They
//! are not stable across operating systems, CPU architectures, or a native build against the JIT:
//! the host's math library decides the last bits, and a split test at its threshold can then add
//! or drop strips on a large curved face.
//! - A test may compare bits, digests and counts only between results built in the same run.
//! - A test may assert against a written number only where the number is exact by construction:
//!   the faces, edges and vertices of a body, the two triangles of a planar quad, a count the test
//!   derives.
//! - A measured quantity (volume, area, a distance) is asserted with a tolerance that says what it
//!   is a tolerance of.
//! - A test never pins a triangle count, a vertex count of a mesh, a mesh or body digest, or float
//!   bits taken from one machine.
//! - A series that compares against an earlier run names its box (`--node`) or its platform.
//!
//! A built body or mesh is never an identity across machines: the source (the script, the kernel
//! pin and the settings) identifies a part. See `fab/brep/SYNC.md`, "Platforms".
use makepad_csg_brep_model::iges::import_iges;
use makepad_csg_brep_model::ops::{self, Body};
use makepad_csg_brep_model::query;
use makepad_csg_brep_model::step::{export_step, import_step};
use makepad_csg_brep_model::{guard, new_kernel, stack_size, tessellate, BrepError, CancelToken, Modelling, TessOptions};
use makepad_csg_cad::{Shape, Sketch};
use makepad_csg_brep::kernel::Kernel;
use makepad_csg_brep::topology::FaceId;

/// A 2 × 3 × 4 mm AP214 solid. Each planar face shares its four points with its neighbours.
fn step_box() -> String {
    use std::fmt::Write;
    let mut text = String::from("ISO-10303-21;\nHEADER;\nFILE_DESCRIPTION(('box'),'2;1');\n\
        FILE_NAME('box','',(''),(''),'','','');\nFILE_SCHEMA(('AUTOMOTIVE_DESIGN'));\nENDSEC;\nDATA;\n");
    for (i, [x, y, z]) in [[0, 0, 0], [2, 0, 0], [2, 3, 0], [0, 3, 0],
                            [0, 0, 4], [2, 0, 4], [2, 3, 4], [0, 3, 4]].iter().enumerate() {
        writeln!(text, "#{}=CARTESIAN_POINT('',({x}.,{y}.,{z}.));", i + 1).unwrap();
    }
    for (i, [x, y, z]) in [[1, 0, 0], [-1, 0, 0], [0, 1, 0], [0, -1, 0],
                            [0, 0, 1], [0, 0, -1]].iter().enumerate() {
        writeln!(text, "#{}=DIRECTION('',({x}.,{y}.,{z}.));", i + 11).unwrap();
    }
    for (i, ([a, b, c, d], normal, axis)) in [
        ([1, 4, 3, 2], 16, 11), ([5, 6, 7, 8], 15, 11),
        ([1, 2, 6, 5], 14, 11), ([4, 8, 7, 3], 13, 11),
        ([1, 5, 8, 4], 12, 13), ([2, 3, 7, 6], 11, 13),
    ].into_iter().enumerate() {
        let n = 20 + i * 5;
        writeln!(text, "#{n}=POLY_LOOP('',(#{a},#{b},#{c},#{d}));").unwrap();
        writeln!(text, "#{}=FACE_OUTER_BOUND('',#{n},.T.);", n + 1).unwrap();
        writeln!(text, "#{}=AXIS2_PLACEMENT_3D('',#{a},#{normal},#{axis});", n + 2).unwrap();
        writeln!(text, "#{}=PLANE('',#{});", n + 3, n + 2).unwrap();
        writeln!(text, "#{}=FACE_SURFACE('',(#{}),#{},.T.);", n + 4, n + 1, n + 3).unwrap();
    }
    text.push_str("#50=CLOSED_SHELL('',(#24,#29,#34,#39,#44,#49));\n#51=FACETED_BREP('box',#50);\n\
        #52=(LENGTH_UNIT() NAMED_UNIT(*) SI_UNIT(.MILLI.,.METRE.));\n\
        #53=(GEOMETRIC_REPRESENTATION_CONTEXT(3) GLOBAL_UNIT_ASSIGNED_CONTEXT((#52)) REPRESENTATION_CONTEXT('',''));\n\
        #54=FACETED_BREP_SHAPE_REPRESENTATION('',(#51),#53);\nENDSEC;\nEND-ISO-10303-21;\n");
    text
}

/// Radius 2, height 3. Cap and wall uses share two circles and the wall uses the seam twice.
fn step_cylinder() -> &'static str {
    "ISO-10303-21; HEADER; FILE_SCHEMA(('AUTOMOTIVE_DESIGN')); ENDSEC; DATA;
#1=CARTESIAN_POINT('',(0.,0.,0.)); #2=CARTESIAN_POINT('',(0.,0.,3.));
#3=CARTESIAN_POINT('',(2.,0.,0.)); #4=CARTESIAN_POINT('',(2.,0.,3.));
#5=DIRECTION('',(0.,0.,1.)); #6=DIRECTION('',(1.,0.,0.)); #7=DIRECTION('',(0.,0.,-1.));
#8=AXIS2_PLACEMENT_3D('',#1,#5,#6); #9=AXIS2_PLACEMENT_3D('',#2,#5,#6);
#10=AXIS2_PLACEMENT_3D('',#1,#7,#6);
#11=CIRCLE('',#8,2.); #12=CIRCLE('',#9,2.);
#13=VECTOR('',#5,1.); #14=LINE('',#3,#13);
#15=VERTEX_POINT('',#3); #16=VERTEX_POINT('',#4);
#17=EDGE_CURVE('',#15,#15,#11,.T.); #18=EDGE_CURVE('',#16,#16,#12,.T.);
#19=EDGE_CURVE('',#15,#16,#14,.T.);
#20=ORIENTED_EDGE('',*,*,#17,.T.); #21=ORIENTED_EDGE('',*,*,#19,.T.);
#22=ORIENTED_EDGE('',*,*,#18,.F.); #23=ORIENTED_EDGE('',*,*,#19,.F.);
#24=ORIENTED_EDGE('',*,*,#17,.F.); #25=ORIENTED_EDGE('',*,*,#18,.T.);
#26=EDGE_LOOP('',(#20,#21,#22,#23)); #27=EDGE_LOOP('',(#24)); #28=EDGE_LOOP('',(#25));
#29=FACE_OUTER_BOUND('',#26,.T.); #30=FACE_OUTER_BOUND('',#27,.T.); #31=FACE_OUTER_BOUND('',#28,.T.);
#32=CYLINDRICAL_SURFACE('',#8,2.); #33=PLANE('',#10); #34=PLANE('',#9);
#35=ADVANCED_FACE('',(#29),#32,.T.); #36=ADVANCED_FACE('',(#30),#33,.T.); #37=ADVANCED_FACE('',(#31),#34,.T.);
#38=CLOSED_SHELL('',(#35,#36,#37)); #39=MANIFOLD_SOLID_BREP('cylinder',#38);
ENDSEC; END-ISO-10303-21;"
}

/// A manifold-solid unit cube (186). The directory pointers are the odd numbers
/// starting at 1. Each loop uses the shared edge list with its own orientations.
fn iges_box() -> String {
    use std::fmt::Write;
    let entities = [
        // Vertex list 1, then line segments 3..25 (bottom, top and upright edges).
        "502,8,0,0,0,1,0,0,1,1,0,0,1,0,0,0,1,1,0,1,1,1,1,0,1,1;",
        "110,0,0,0,1,0,0;", "110,1,0,0,1,1,0;", "110,1,1,0,0,1,0;", "110,0,1,0,0,0,0;",
        "110,0,0,1,1,0,1;", "110,1,0,1,1,1,1;", "110,1,1,1,0,1,1;", "110,0,1,1,0,0,1;",
        "110,0,0,0,0,0,1;", "110,1,0,0,1,0,1;", "110,1,1,0,1,1,1;", "110,0,1,0,0,1,1;",
        // Edge list 27. Each edge names its line and both indexed endpoints in list 1.
        concat!("504,12,3,1,1,1,2,5,1,2,1,3,7,1,3,1,4,9,1,4,1,1,\n",
                "11,1,5,1,6,13,1,6,1,7,15,1,7,1,8,17,1,8,1,5,\n",
                "19,1,1,1,5,21,1,2,1,6,23,1,3,1,7,25,1,4,1,8;"),
        // Outward planes 29..39 and counter-clockwise loops 41..51.
        "108,0,0,-1,0,0,0,0,0,0;", "108,0,0,1,1,0,0,0,0,0;",
        "108,0,-1,0,0,0,0,0,0,0;", "108,0,1,0,1,0,0,0,0,0;",
        "108,-1,0,0,0,0,0,0,0,0;", "108,1,0,0,1,0,0,0,0,0;",
        "508,4,0,27,4,0,0,0,27,3,0,0,0,27,2,0,0,0,27,1,0,0;",
        "508,4,0,27,5,1,0,0,27,6,1,0,0,27,7,1,0,0,27,8,1,0;",
        "508,4,0,27,1,1,0,0,27,10,1,0,0,27,5,0,0,0,27,9,0,0;",
        "508,4,0,27,12,1,0,0,27,7,0,0,0,27,11,0,0,0,27,3,1,0;",
        "508,4,0,27,9,1,0,0,27,8,0,0,0,27,12,0,0,0,27,4,1,0;",
        "508,4,0,27,2,1,0,0,27,11,1,0,0,27,6,0,0,0,27,10,0,0;",
        // Faces 53..63, outer shell 65, solid 67.
        "510,29,1,1,41;", "510,31,1,1,43;", "510,33,1,1,45;",
        "510,35,1,1,47;", "510,37,1,1,49;", "510,39,1,1,51;",
        "514,6,53,1,55,1,57,1,59,1,61,1,63,1;", "186,65,1,0;",
    ];
    let global = "1H,,1H;,3HFab,3Hbox,3HFab,3HFab,32,38,6,308,15,,1.,2,2HMM;";
    let mut text = format!("{:<72}S{:7}\n{global:<72}G{:7}\n", "Unit cube", 1, 1);
    let mut parameters = String::new();
    let mut next = 1;
    for (i, data) in entities.iter().enumerate() {
        let id = 2 * i + 1;
        let typ = data.split_once(',').unwrap().0.parse::<usize>().unwrap();
        let first = next;
        for line in data.lines() {
            assert!(line.len() <= 64);
            writeln!(parameters, "{line:<64} {id:7}P{next:7}").unwrap();
            next += 1;
        }
        let count = next - first;
        let zero = 0;
        let status = if typ == 186 { "00000000" } else { "00010000" };
        let form = usize::from(matches!(typ, 502 | 504 | 508 | 510 | 514));
        writeln!(text, "{typ:8}{first:8}{zero:8}{zero:8}{zero:8}{zero:8}{zero:8}{zero:8}{status}D{id:7}").unwrap();
        writeln!(text, "{typ:8}{zero:8}{zero:8}{count:8}{form:8}{zero:8}{zero:8}        {zero:8}D{:7}", id + 1).unwrap();
    }
    text.push_str(&parameters);
    let totals = format!("S{:7}G{:7}D{:7}P{:7}", 1, 1, entities.len() * 2, next - 1);
    writeln!(text, "{totals:<72}T{:7}", 1).unwrap();
    text
}

#[test]
fn an_iges_box_imports_as_one_solid() {
    use makepad_csg_brep::topology::brep::p1;
    let mut import = import_iges(&iges_box(), &CancelToken::new()).expect("read the IGES box");
    assert!(import.warnings.is_empty(), "IGES warnings: {:?}", import.warnings);
    assert!(import.failures.is_empty(), "STEP failures: {:?}", import.failures);
    assert_eq!(import.bodies.len(), 1, "one manifold solid");
    let body = &mut import.bodies[0].0;
    let m = query::measure(&new_kernel(Modelling::Exact), body).unwrap();
    assert!(m.solid, "the six faces form a closed solid");
    assert_eq!([m.faces, m.edges, p1::vertices(body, None).unwrap().len()], [6, 12, 8]);
    assert!((m.volume - 1.0).abs() < 1e-9, "unit cube volume: {}", m.volume);
}

#[test]
fn iges_import_stops_when_cancelled() {
    let cancel = CancelToken::new();
    cancel.cancel();
    assert!(matches!(import_iges("", &cancel), Err(BrepError::Cancelled)));
}

#[test]
fn step_box_imports_as_one_solid() {
    let mut imported = import_step(&step_box(), &CancelToken::new()).expect("import the millimetre box");
    assert!(imported.failures.is_empty(), "box failures: {:?}", imported.failures);
    assert_eq!(imported.bodies.len(), 1, "one box in the file");
    let (body, placement) = &mut imported.bodies[0];
    let m = query::measure(&new_kernel(Modelling::Exact), body).expect("measure the box");
    assert!(m.solid && m.faces == 6, "one closed solid with six faces: {m:?}");
    assert!((m.volume - 24.0).abs() < 1e-9, "2 × 3 × 4 mm box volume: {}", m.volume);
    assert_eq!(placement.transform, makepad_csg_brep::geom::step_matrix::IDENTITY, "standalone box placement");
}

#[test]
fn step_units_and_placement_are_honoured() {
    // The two mapped items place the same inch box at +1 inch along X and +2 inches along Y.
    let assembly = "#60=LENGTH_MEASURE_WITH_UNIT(LENGTH_MEASURE(25.4),#52);
#61=(CONVERSION_BASED_UNIT('inch',#60) LENGTH_UNIT() NAMED_UNIT(#62));
#62=DIMENSIONAL_EXPONENTS(1.,0.,0.,0.,0.,0.,0.);
#63=AXIS2_PLACEMENT_3D('',#1,#15,#11);
#64=REPRESENTATION_MAP(#63,#54);
#65=CARTESIAN_POINT('',(1.,0.,0.));
#66=CARTESIAN_POINT('',(0.,2.,0.));
#67=CARTESIAN_TRANSFORMATION_OPERATOR_3D('','',$,$,#65,1.,$);
#68=CARTESIAN_TRANSFORMATION_OPERATOR_3D('','',$,$,#66,1.,$);
#69=MAPPED_ITEM('first',#64,#67);
#70=MAPPED_ITEM('second',#64,#68);
#71=SHAPE_REPRESENTATION('',(#69,#70),#53);
#72=APPLICATION_CONTEXT('design');
#73=PRODUCT_DEFINITION_CONTEXT('',#72,'design');
#74=PRODUCT('board','board','',());
#75=PRODUCT_DEFINITION_FORMATION('','',#74);
#76=PRODUCT_DEFINITION('design','',#75,#73);
#77=PRODUCT_DEFINITION_SHAPE('','',#76);
#78=SHAPE_DEFINITION_REPRESENTATION(#77,#71);";
    let text = step_box().replace("((#52))", "((#61))").replace("ENDSEC;\nEND-ISO", &format!("{assembly}\nENDSEC;\nEND-ISO"));
    let mut import = import_step(&text, &CancelToken::new()).expect("import the inch assembly");
    assert!(import.failures.is_empty(), "assembly failures: {:?}", import.failures);
    assert_eq!(import.bodies.len(), 2, "both occurrences must be present");
    let kernel = new_kernel(Modelling::Exact);
    let expected = [[25.4, 0.0, 0.0, 1.0], [0.0, 50.8, 0.0, 1.0]];
    for ((body, placement), at) in import.bodies.iter_mut().zip(expected) {
        let m = query::measure(&kernel, body).expect("measure an inch box");
        assert!((m.volume - 24.0 * 25.4_f64.powi(3)).abs() < 1e-8, "inch volume in mm³: {}", m.volume);
        assert_eq!(placement.transform[3], at, "occurrence translation in millimetres");
    }
    let placed = makepad_csg_brep_model::engine::step_mesh(text.into(), &|| false).expect("tessellate the assembly");
    assert!(placed.failures.is_empty(), "assembly mesh failures: {:?}", placed.failures);
    for [x, y, z, _] in expected {
        assert!(placed.mesh.vertices.iter().any(|p| (p.x - x).abs() < 1e-9 && (p.y - y).abs() < 1e-9 && (p.z - z).abs() < 1e-9),
            "the combined mesh must contain the placed box origin at ({x}, {y}, {z}) mm");
    }
}

#[test]
fn step_cylinder_keeps_its_exact_surface() {
    let import = import_step(step_cylinder(), &CancelToken::new()).expect("import the cylinder");
    assert_eq!(import.bodies.len(), 1, "one exact cylinder: {:?}", import.failures);
    let body = &import.bodies[0].0;
    let faces = makepad_csg_brep::topology::brep::p1::faces(body, None).expect("list the imported faces");
    let radii: Vec<_> = faces.iter().filter_map(|&id| {
        use makepad_csg_brep::surface::surface::SurfaceKind;
        match body.face(id).unwrap().surface.as_ref().unwrap().kind() {
            SurfaceKind::Cone(side) if side.is_cylinder_class() => Some(side.base_radius()),
            _ => None,
        }
    }).collect();
    assert_eq!(radii, [2.0], "the imported body must have one analytic cylinder of radius 2 mm");
}

#[test]
fn a_body_exported_to_step_reads_back_the_same() {
    let cancel = CancelToken::new();
    let kernel = new_kernel(Modelling::Exact);
    let measure = |body: &mut Body| {
        let m = query::measure(&kernel, body).expect("measure the STEP body");
        let vertices = makepad_csg_brep::topology::brep::p1::vertices(body, None).expect("list the STEP vertices");
        (m, vertices.len())
    };
    let mut originals = Vec::new();
    let mut copies = Vec::new();
    let mut expected = Vec::new();
    for (name, source) in [("Box", step_box().as_str()), ("Round", step_cylinder())] {
        let mut import = import_step(source, &cancel).expect("read the source body");
        assert!(import.failures.is_empty(), "{name} source failures: {:?}", import.failures);
        let (mut body, _) = import.bodies.pop().expect("one source body");
        expected.push((name, measure(&mut body)));
        copies.push((name.into(), body.clone_standing_for_self_keeping_definitions().expect("copy the source body")));
        originals.push((name.into(), body));
    }
    let text = export_step(originals, "parts.step", &cancel).expect("write both bodies");
    assert!(text.starts_with("ISO-10303-21;"), "STEP exchange signature");
    for name in ["Box", "Round"] {
        assert!(text.contains(&format!("MANIFOLD_SOLID_BREP('{name}'")), "missing named solid {name}");
    }
    let again = export_step(copies, "parts.step", &cancel).expect("write the same bodies again");
    assert!(text == again, "equal inputs must give identical STEP text");

    let mut restored = import_step(&text, &cancel).expect("read the exported part");
    assert!(restored.failures.is_empty(), "round-trip failures: {:?}", restored.failures);
    assert_eq!(restored.bodies.len(), 2, "both bodies in the part");
    for ((body, placement), (name, (original, vertices))) in restored.bodies.iter_mut().zip(expected) {
        assert_eq!(placement.transform, makepad_csg_brep::geom::step_matrix::IDENTITY, "{name} placement");
        let (read, read_vertices) = measure(body);
        assert_eq!([read.faces, read.edges, read_vertices], [original.faces, original.edges, vertices],
            "{name} face, edge and vertex counts");
        assert!((read.volume - original.volume).abs() <= 1e-6 * original.volume.abs(),
            "{name} volume {} vs {}, within one millionth of the original volume", read.volume, original.volume);
        for axis in 0..3 {
            let span = original.max[axis] - original.min[axis];
            for (a, b) in [(read.min[axis], original.min[axis]), (read.max[axis], original.max[axis])] {
                assert!((a - b).abs() <= 1e-6 * span, "{name} bound {a} vs {b} on axis {axis}, within one millionth of its original span {span}");
            }
        }
    }

    let (good, _) = restored.bodies.pop().unwrap();
    let empty = Body::new_with_infinite_region().expect("an empty body");
    let mixed = vec![("Round".into(), good), ("Empty".into(), empty)];
    assert!(matches!(export_step(mixed, "mixed.step", &cancel), Err(BrepError::Input(reason)) if reason.starts_with("Empty:")),
        "an unwritable body must fail the whole part by name");
}

#[test]
fn step_export_stops_when_cancelled() {
    let cancel = CancelToken::new();
    assert_eq!(export_step(Vec::new(), "empty.step", &cancel), Err(BrepError::Input("nothing to export".into())));
    let mut imported = import_step(&step_box(), &cancel).expect("read the box");
    let (body, _) = imported.bodies.pop().expect("one box");
    cancel.cancel();
    assert_eq!(export_step(vec![("Box".into(), body)], "box.step", &cancel), Err(BrepError::Cancelled));
}

#[test]
fn step_partial_import_reports_failures() {
    let text = step_box().replace("#50=CLOSED_SHELL", "#200=MANIFOLD_SOLID_BREP('broken',#999);\n#50=CLOSED_SHELL");
    let import = import_step(&text, &CancelToken::new()).expect("import the good solid beside the broken one");
    assert_eq!(import.bodies.len(), 1, "the good box survives");
    assert_eq!(import.failures.len(), 1, "one refused item: {:?}", import.failures);
    assert_eq!(import.failures[0].item, 200, "the refusal names the broken solid");
    assert!(!import.failures[0].message.is_empty(), "the refusal carries its reason");
}

#[test]
fn step_garbage_is_an_error_not_a_panic() {
    assert!(matches!(import_step("This is not a STEP exchange", &CancelToken::new()), Err(BrepError::Input(_))),
        "the worker must return the parser's input error for malformed STEP");
    let cancel = CancelToken::new();
    cancel.cancel();
    assert!(matches!(import_step(&step_box(), &cancel), Err(BrepError::Cancelled)), "an obsolete import must report cancellation");
}

#[test]
fn step_read_stops_when_cancelled() {
    use makepad_csg_brep::kernel::CancelToken;
    use makepad_csg_brep_step::{p21, topology::read_solids_until};

    let exchange = p21::parse_with(&step_box(), None).expect("the millimetre box must parse");
    let token = CancelToken::new();
    let complete = read_solids_until(&exchange, None, &token);
    assert_eq!(complete.solids.len(), 1, "a fresh token should decode the box: {:?}", complete.failures);
    token.cancel();
    let stopped = read_solids_until(&exchange, None, &token);
    assert!(stopped.solids.is_empty(), "a pre-cancelled token must decode no solids");
    assert!(stopped.failures.is_empty(), "a pre-cancelled token must report no item failures");
    let during = read_solids_until(&exchange, None, &CancelToken::after_polls(3));
    assert!(during.solids.is_empty(), "a cancellation during the first shell must stop that solid");
}

#[test]
fn ops_box_round_trips_through_the_record() {
    use makepad_csg_brep_convert::brep::{to_kernel_body, to_record};
    use makepad_csg_brep_ops::{boolean::boolean, body::make_box, Body, BooleanOp};
    use makepad_csg_brep_record::brep::Brep;

    let size = [2.0, 3.0, 4.0];
    let original = make_box([0.0; 3], size).expect("make the box to round-trip");
    let faces = original.counts().expect("count the original box faces")[0];
    let volume = original.volume(1e-8).expect("measure the original box");
    let mut kernel = new_kernel(Modelling::Exact);
    let (record, _): (Brep, _) = to_record(&mut kernel, &mut original.kernel()).expect("record the box");
    let restored = Body::from_kernel(to_kernel_body(&mut kernel, &record, true).expect("rebuild the recorded box"));
    assert_eq!(restored.counts().expect("count the rebuilt box faces")[0], faces, "round-trip face count");
    let rebuilt_volume = restored.volume(1e-8).expect("measure the rebuilt box");
    assert!((rebuilt_volume - volume).abs() < 1e-8, "round-trip volume: expected {volume}, got {rebuilt_volume}");

    let offset = [1.0; 3];
    let other = make_box(offset, size).expect("make the overlapping box");
    let intersection = boolean(restored, other, BooleanOp::Intersect)
        .expect("intersect the two boxes").expect("overlapping boxes have a common solid");
    let measured = intersection.volume(1e-8).expect("measure the intersection");
    let expected = (size[0] - offset[0]) * (size[1] - offset[1]) * (size[2] - offset[2]);
    assert!((measured - expected).abs() < 1e-8, "intersection volume: expected {expected}, got {measured}");
}

/// Exact geometry in the body's traversal order. For a kind without a public content
/// ID, use its native binary geometry record, including its type and curve dimension.
fn body_and_trim_digests(b: &Body) -> makepad_csg_brep::Result<(u64, u64)> {
    use makepad_csg_brep::curve::curve::Curve;
    use makepad_csg_brep::topology::{
        brep::{p1, p2}, brep_data_write::DATABASE_VERSION,
        database_io::{DatabaseWriter, FileType}, edgeuse, geometry_write,
    };
    use std::hash::{DefaultHasher, Hash, Hasher};
    fn curve(d: &mut DefaultHasher, c: Option<&Curve>) -> makepad_csg_brep::Result<()> {
        c.is_some().hash(d);
        if let Some(c) = c {
            c.type_code().hash(d);
            c.dim().hash(d);
            if let Some(id) = c.content_id() {
                id.hash(d);
            } else {
                let mut db = DatabaseWriter::open_for_write(FileType::Binary);
                geometry_write::write_curve(c, &mut db, DATABASE_VERSION)?;
                db.bytes().hash(d);
            }
        }
        Ok(())
    }

    let mut d = DefaultHasher::new();
    b.tolerance().to_bits().hash(&mut d);
    let faces = p1::faces(b, None)?;
    faces.len().hash(&mut d);
    for id in faces {
        let face = b.face(id)?;
        face.tolerance.to_bits().hash(&mut d);
        [face.uv_domain.min().x, face.uv_domain.min().y, face.uv_domain.max().x,
            face.uv_domain.max().y].map(f64::to_bits).hash(&mut d);
        let surface = face.surface.as_ref().expect("a shell face has a surface");
        surface.type_code().hash(&mut d);
        if let Some(id) = surface.content_id() {
            id.hash(&mut d);
        } else {
            let mut db = DatabaseWriter::open_for_write(FileType::Binary);
            geometry_write::write_surface(surface, &mut db, DATABASE_VERSION)?;
            db.bytes().hash(&mut d);
        }
    }
    let edges = p1::edges(b, None)?;
    edges.len().hash(&mut d);
    for id in edges {
        let edge = b.edge(id)?;
        edge.vertices.hash(&mut d);
        edge.edgeuses.hash(&mut d);
        edge.tolerance.to_bits().hash(&mut d);
        [edge.interval.min(), edge.interval.max()].map(f64::to_bits).hash(&mut d);
        curve(&mut d, edge.curve.as_ref())?;
    }
    // Keep the original body digest and also report the edgeuse trims on their own.
    let mut trims = DefaultHasher::new();
    let uses = p2::edgeuses(b, None)?;
    uses.len().hash(&mut d);
    uses.len().hash(&mut trims);
    for eu in uses {
        let u = b.edgeuse(eu)?;
        let tolerance = edgeuse::p1::tolerance(b, eu)?.to_bits();
        for h in [&mut d, &mut trims] {
            u.orientation.hash(h);
            u.cw.hash(h);
            u.ccw.hash(h);
            tolerance.hash(h);
            curve(h, u.uv_trim_curve.as_ref())?;
        }
    }
    let vertices = p1::vertices(b, None)?;
    vertices.len().hash(&mut d);
    for id in vertices {
        let v = b.vertex(id)?;
        [v.point.x, v.point.y, v.point.z, v.tolerance].map(f64::to_bits).hash(&mut d);
    }
    Ok((d.finish(), trims.finish()))
}

/// Mesh positions and connectivity in tessellation order.
fn mesh_digest(mesh: &makepad_csg_mesh::mesh::TriMesh) -> u64 {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut d = DefaultHasher::new();
    mesh.vertices.len().hash(&mut d);
    for p in &mesh.vertices {
        [p.x, p.y, p.z].map(f64::to_bits).hash(&mut d);
    }
    mesh.triangles.hash(&mut d);
    d.finish()
}

/// Signed volume and open-edge count of a mesh.
fn mesh_check(m: &makepad_csg_mesh::mesh::TriMesh) -> (f64, usize) {
    let mut vol = 0.0;
    let mut edges = std::collections::HashMap::<(u32, u32), i32>::new();
    for t in &m.triangles {
        let (a, b, c) = (m.vertices[t[0] as usize], m.vertices[t[1] as usize], m.vertices[t[2] as usize]);
        vol += a.x * (b.y * c.z - b.z * c.y) + a.y * (b.z * c.x - b.x * c.z) + a.z * (b.x * c.y - b.y * c.x);
        for (x, y) in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
            let (lo, hi, s) = if x < y { (x, y, 1) } else { (y, x, -1) };
            *edges.entry((lo, hi)).or_default() += s;
        }
    }
    (vol / 6.0, edges.values().filter(|v| **v != 0).count())
}

/// Within the guard's margin: no stack to spare at all.
const STACK_MARGIN_FOR_TEST: usize = 1 << 20;

/// Watertight between faces: every primitive at both tolerances, and the mesh's volume
/// agrees with the exact one.
#[test]
fn primitives_are_watertight() {
    let handle = std::thread::Builder::new().stack_size(stack_size()).spawn(|| {
        guard::guarded(stack_size(), &CancelToken::new(), None, || {
            let mut k = new_kernel(Modelling::Exact);
            let parts: Vec<(&str, Body)> = vec![
                ("box", ops::make_box(&mut k, [10.0, 20.0, 30.0])?),
                ("cylinder", ops::make_cylinder(&mut k, 5.0, 20.0)?),
                ("cone", ops::make_cone(&mut k, 5.0, 2.0, 20.0)?),
                ("sphere", ops::make_sphere(&mut k, 10.0)?),
                ("torus", ops::make_torus(&mut k, 20.0, 5.0)?),
            ];
            for (name, mut b) in parts {
                let measured = query::measure(&k, &mut b)?;
                let exact = measured.volume;
                for chord in [0.1, 0.01] {
                    let t = tessellate(&k, &mut b, &TessOptions { chord, ..TessOptions::default() })?;
                    let (vol, open) = mesh_check(&t.mesh);
                    assert_eq!(open, 0, "{name} at {chord}: open edges");
                    assert!(vol > 0.0, "{name} at {chord}: inside out ({vol})");
                    // Within the chord, over the whole surface.
                    assert!((vol - exact).abs() <= measured.area * chord, "{name} at {chord}: mesh {vol} exact {exact}");
                }
            }
            Ok(())
        })
    }).unwrap();
    handle.join().unwrap().unwrap();
}

/// Past its stack budget a kernel call comes back as an error, and it can be cancelled.
#[test]
fn stack_limit_and_cancel_are_errors() {
    let handle = std::thread::Builder::new().stack_size(stack_size()).spawn(|| {
        // A budget the very first probe is past: as if the kernel had recursed that deep.
        let deep = guard::guarded(STACK_MARGIN_FOR_TEST, &CancelToken::new(), None, || ops::make_box(&mut new_kernel(Modelling::Exact), [10.0, 10.0, 10.0]).map(|_| ()));
        assert!(matches!(deep, Err(BrepError::Internal(_))), "{deep:?}");
        let cancel = CancelToken::new();
        cancel.cancel();
        let cancelled = guard::guarded(stack_size(), &cancel, None, || ops::make_box(&mut new_kernel(Modelling::Exact), [10.0, 10.0, 10.0]).map(|_| ()));
        assert_eq!(cancelled, Err(BrepError::Cancelled));
        // The thread goes on working.
        let again = guard::guarded(stack_size(), &CancelToken::new(), None, || ops::make_box(&mut new_kernel(Modelling::Exact), [10.0, 10.0, 10.0]).map(|_| ()));
        assert_eq!(again, Ok(()));
    }).unwrap();
    handle.join().unwrap();
}

/// An L section has one concave edge, and a fillet of it or of the convex ones works.
#[test]
fn edges_know_concave_from_convex() {
    let handle = std::thread::Builder::new().stack_size(stack_size()).spawn(|| {
        guard::guarded(stack_size(), &CancelToken::new(), None, || {
            let s = Sketch::new(vec![Shape::Polygon { points: vec![[-20.0, 0.0], [20.0, 0.0], [20.0, 6.0], [-14.0, 6.0], [-14.0, 46.0], [-20.0, 46.0]], fillet: 0.0 }]);
            let frame = makepad_csg_brep_model::profile::Frame { origin: [-30.0, 0.0, 0.0], u: [0.0, 0.0, 1.0], v: [0.0, 1.0, 0.0] };
            let mut k = new_kernel(Modelling::Exact);
            let mut body = ops::extrude(&mut k, &s, &frame, [1.0, 0.0, 0.0], 60.0)?;
            let edges = query::edges(&k, &mut body)?;
            let concave: Vec<_> = edges.iter().filter(|e| !e.convex).collect();
            assert_eq!(concave.len(), 1, "{edges:?}");
            assert!((concave[0].mid[1] - 6.0).abs() < 1e-9 && (concave[0].mid[2] + 14.0).abs() < 1e-9);
            ops::fillet(&mut k, &mut body, &[concave[0].id], 2.0)?;
            ops::check_solid(&body, "fillet")?;
            Ok(())
        })
    }).unwrap();
    handle.join().unwrap().unwrap();
}

/// One body per recipe, whatever the engine did before: a part meshed at print detail on an
/// engine that built nothing else, and at display detail on another, is byte for byte the part
/// meshed after a history of its own (another width's part built step by step, shown, measured
/// and listed; the part's own steps shown before it is built, then a drag's coarser mesh), and
/// its exact measure is the same.
#[test]
fn a_body_is_the_same_whatever_was_built_before() {
    use makepad_csg_brep_model::engine::Engine;
    use makepad_csg_graph::edges::{EdgeFilter, EdgeSel};
    use makepad_csg_graph::{BoolMode, BrepOp, BrepStep};
    use makepad_csg_mesh::mesh::TriMesh;
    fn key(name: &str) -> [u8; 32] {
        let mut k = [0; 32];
        k[..name.len()].copy_from_slice(name.as_bytes());
        k
    }
    // A block with its top edges rounded and a bore through it: a fillet and a boolean, which draw
    // on the kernel's random numbers.
    let part = |width: f64| {
        let (block, round, bore, cut) = (key(&format!("block {width}")), key(&format!("round {width}")), key(&format!("bore {width}")), key(&format!("cut {width}")));
        vec![
            BrepStep { key: block, op: BrepOp::Box { size: [width, 20.0, 30.0] }, inputs: Vec::new() },
            BrepStep { key: round, op: BrepOp::Fillet { radius: 2.0, edges: EdgeSel { any: vec![EdgeFilter { top: true, ..EdgeFilter::default() }], ..EdgeSel::default() }, mode: makepad_csg_graph::FilletMode::Round, tension: None }, inputs: vec![block] },
            BrepStep { key: bore, op: BrepOp::Cylinder { radius: 5.0, top_radius: 5.0, height: 60.0 }, inputs: Vec::new() },
            BrepStep { key: cut, op: BrepOp::Boolean { mode: BoolMode::Difference }, inputs: vec![round, bore] },
        ]
    };
    let bits = |m: &TriMesh| {
        let words = |v: &[makepad_csg_math::Vec3d]| v.iter().flat_map(|p| [p.x.to_bits(), p.y.to_bits(), p.z.to_bits()]).collect::<Vec<u64>>();
        (words(&m.vertices), m.triangles.clone(), words(&m.corner_normals))
    };
    let part_40 = part(40.0);
    let print = std::sync::Arc::new(Engine::default()).for_mode(Modelling::Exact).mesh(part_40.clone(), 0.0125, None).expect("the part builds");
    let fresh = std::sync::Arc::new(Engine::default()).for_mode(Modelling::Exact);
    let display = fresh.mesh(part_40.clone(), 0.05, None).expect("the part builds");
    let measure = fresh.measure(part_40.clone()).expect("the part measures");
    let busy = std::sync::Arc::new(Engine::default()).for_mode(Modelling::Exact);
    let part_56 = part(56.0);
    for recipe in [&part_56[..1], &part_56[..2], &part_56[2..3], &part_56[..]] {
        busy.mesh(recipe.to_vec(), 0.05, None).expect("the other part builds");
    }
    busy.measure(part_56.clone()).expect("the other part measures");
    busy.entities(part_56).expect("the other part lists its entities");
    for recipe in [&part_40[..1], &part_40[..2], &part_40[2..3]] {
        busy.mesh(recipe.to_vec(), 0.05, None).expect("a step builds");
    }
    busy.mesh(part_40.clone(), 0.1, None).expect("the part builds");
    assert!(bits(&busy.mesh(part_40.clone(), 0.05, None).unwrap()) == bits(&display), "the display mesh depends on what was built before");
    assert_eq!(busy.measure(part_40.clone()).unwrap(), measure, "the measure depends on what was built before");
    busy.entities(part_40.clone()).expect("the part lists its entities");
    assert!(bits(&busy.mesh(part_40, 0.0125, None).unwrap()) == bits(&print), "the print mesh depends on what was built before");
}

#[test]
fn identity_placements_share_the_body_budget() {
    use makepad_csg_brep_model::engine::Engine;
    use makepad_csg_graph::edges::{EdgeName, EdgeSel, Face, FaceName, Role};
    use makepad_csg_graph::{BrepOp, BrepStep};

    let engine = std::sync::Arc::new(Engine::default()).for_mode(Modelling::Exact);
    let (block, placed, round) = ([0; 32], [1; 32], [2; 32]);
    let identity = BrepOp::Place { at: [0.0; 3], rotate: [0.0; 3], scale: [1.0; 3] };
    let face = |f| FaceName { origin: placed, role: Role::Named(f) };
    let edge = EdgeName { a: face(Face::Top), b: face(Face::Front), near: None, chain: false };
    let mut steps = vec![
        BrepStep { key: block, op: BrepOp::Box { size: [10.0; 3] }, inputs: vec![] },
        BrepStep { key: placed, op: identity.clone(), inputs: vec![block] },
        BrepStep { key: round, op: BrepOp::Fillet { radius: 1.0, edges: EdgeSel { named: vec![edge], ..EdgeSel::default() }, mode: makepad_csg_graph::FilletMode::Round, tension: None }, inputs: vec![placed] },
    ];

    // All these placement keys share the two allocations for the box and its fillet.
    let mut previous = round;
    for n in 3..65 {
        let key = [n; 32];
        steps.push(BrepStep { key, op: identity.clone(), inputs: vec![previous] });
        previous = key;
    }
    let rounded = engine.measure(steps.clone()).expect("the fillet on the placement's named edge builds");
    let keys: Vec<_> = steps.iter().map(|s| s.key).collect();
    assert!(engine.built(&keys), "every key for the two bodies must still be kept");
    let original = engine.measure(steps[..1].to_vec()).expect("the box measures");
    let moved = engine.measure(steps[..2].to_vec()).expect("the identity placement measures");
    assert_eq!(original, moved, "the box and its identity placement must have the same measure");
    let one_edge = (1.0 - std::f64::consts::FRAC_PI_4) * 10.0;
    assert!((original.volume - rounded.volume - one_edge).abs() < one_edge * 1e-3, "only the filleted body must lose one edge's volume");
}

/// A Background build gives way to a preview sent while it builds: the preview's answer comes
/// first, at the build's next checkpoint, and the build then goes on from the steps it finished
/// to the body it builds alone. An engine holding a body's steps says so at once, whatever it is
/// building meanwhile.
#[test]
fn a_background_build_gives_way_to_a_preview() {
    use makepad_csg_brep_model::engine::Engine;
    use makepad_csg_graph::edges::{EdgeFilter, EdgeSel};
    use makepad_csg_graph::{BrepOp, BrepStep, Open};
    use std::sync::mpsc::channel;
    fn key(name: &str) -> [u8; 32] {
        let mut k = [0; 32];
        k[..name.len()].copy_from_slice(name.as_bytes());
        k
    }
    // A demo's housing: a block, its top edges rounded, hollowed with its bottom open.
    let (block, round, hollow) = (key("demo block"), key("demo round"), key("demo hollow"));
    let demo = vec![
        BrepStep { key: block, op: BrepOp::Box { size: [96.0, 30.0, 96.0] }, inputs: Vec::new() },
        BrepStep { key: round, op: BrepOp::Fillet { radius: 4.0, edges: EdgeSel { any: vec![EdgeFilter { top: true, ..EdgeFilter::default() }], ..EdgeSel::default() }, mode: makepad_csg_graph::FilletMode::Round, tension: None }, inputs: vec![block] },
        BrepStep { key: hollow, op: BrepOp::Shell { thickness: 2.4, open: Open::Bottom }, inputs: vec![round] },
    ];
    let preview = vec![BrepStep { key: key("preview block"), op: BrepOp::Box { size: [20.0, 20.0, 20.0] }, inputs: Vec::new() }];
    let bits = |m: &makepad_csg_mesh::mesh::TriMesh| (m.vertices.iter().flat_map(|p| [p.x.to_bits(), p.y.to_bits(), p.z.to_bits()]).collect::<Vec<u64>>(), m.triangles.clone());
    let alone = bits(&std::sync::Arc::new(Engine::default()).for_mode(Modelling::Exact).mesh(demo.clone(), 0.05, None).expect("the demo builds"));
    let engine = std::sync::Arc::new(Engine::default()).for_mode(Modelling::Exact);
    assert!(!engine.built(&[block]), "an engine that built nothing holds no body");
    let (done, answers) = channel();
    let background = {
        let (engine, demo, done) = (engine.clone(), demo.clone(), done.clone());
        std::thread::spawn(move || {
            makepad_cpu_budget::set_thread_class(makepad_cpu_budget::BACKGROUND);
            let mesh = engine.mesh(demo, 0.05, None).expect("the demo builds after the preview");
            done.send(("background", Some(mesh))).unwrap();
        })
    };
    // The preview is sent once the build is under way: its first body is in, the others to come.
    while !engine.built(&[block]) {
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    let preview = {
        let engine = engine.clone();
        std::thread::spawn(move || {
            makepad_cpu_budget::set_thread_class(makepad_cpu_budget::INTERACTIVE);
            engine.mesh(preview, 0.05, None).expect("the preview builds");
            done.send(("preview", None)).unwrap();
        })
    };
    let (first, _) = answers.recv().unwrap();
    assert_eq!(first, "preview", "the preview waited for the background build");
    let (second, mesh) = answers.recv().unwrap();
    assert_eq!(second, "background");
    assert!(bits(&mesh.unwrap()) == alone, "the build that gave way made another body than one built alone");
    assert!(engine.built(&[block, round, hollow]), "the engine holds the demo's bodies");
    preview.join().unwrap();
    background.join().unwrap();
}

#[test]
fn give_way_then_real_cancel() {
    use makepad_csg_brep_model::engine::Engine;
    use makepad_csg_graph::{BrepOp, BrepStep};
    use std::cell::Cell;
    use std::sync::mpsc::channel;

    let engine = std::sync::Arc::new(Engine::default()).for_mode(Modelling::Exact);
    let (background_key, preview_key, next_key) = ([1; 32], [2; 32], [3; 32]);
    let sphere = |key, radius| vec![BrepStep { key, op: BrepOp::Sphere { radius }, inputs: vec![] }];
    std::thread::scope(|scope| {
        let (started, ready) = channel();
        let engine = &engine;
        let background = scope.spawn(move || {
            makepad_cpu_budget::set_thread_class(makepad_cpu_budget::BACKGROUND);
            let started = Cell::new(Some(started));
            let cancel = || {
                // Start the preview while the worker is meshing the background sphere.
                if engine.built(&[background_key]) {
                    if let Some(started) = started.take() {
                        started.send(()).unwrap();
                    }
                }
                // Only the worker building the preview can publish this key. The
                // background request is back in the queue while the preview meshes.
                engine.built(&[preview_key])
            };
            engine.mesh(sphere(background_key, 25.0), 0.01, Some(&cancel))
        });
        ready.recv().expect("the background sphere must start meshing");
        let preview = engine.mesh(sphere(preview_key, 15.0), 0.02, None).expect("the preview must get a fresh kernel token");
        assert!(!preview.triangles.is_empty());
        let failure = background.join().unwrap().expect_err("the requeued background build was cancelled");
        assert_eq!(failure.message, BrepError::Cancelled.to_string());
        assert_eq!(failure.step, None, "a queued cancel does not fail a modeling step");
    });
    let next = vec![BrepStep { key: next_key, op: BrepOp::Box { size: [2.0; 3] }, inputs: vec![] }];
    let volume = engine.measure(next).expect("the worker must serve the next job").volume;
    assert!((volume - 8.0).abs() < 1e-6);
}

#[test]
fn upstream_fixes_at_the_pin() {
    use makepad_csg_brep::kernel::UpstreamFixes;
    // The pin's eight flags plus Fab's tangent open-face bridge from patch 0003.
    assert_eq!(UpstreamFixes::NAMES, [
        "closed_smooth_pole_tangent_limit",
        "fillet_chamfer_cone_on_arc",
        "fillet_exact_round_classes",
        "fillet_knife_edge_rounds",
        "fillet_patch_keeps_fillet_edges",
        "fillet_trace_reaches_rails",
        "keep_exact_pcurves",
        "linear_sweep_arc_is_cylinder",
        "shell_tangent_open_face_bridge",
    ]);
    assert!(new_kernel(Modelling::Exact).fixes.flags().all(|(_, enabled)| enabled));
}

/// The platform entry for `blend::fillet_section::section::tests::equal_area_thumbweights_are_the_fork_s`
/// in `sync/skip.txt` gates the fork's bit comparison on Windows x64. Its values and refusals hold here.
#[test]
fn equal_area_thumbweights_hold_on_every_platform() {
    use core::f64::consts::{FRAC_PI_2, PI};
    use makepad_csg_brep::blend::fillet_section::section::{GnSectionFsg, GN_DEFAULT_THUMBWEIGHT};

    let angles = [0.05, 0.3, 1.0, FRAC_PI_2, 2.0, 2.5, 3.0, 3.1];
    let fork: [[f64; 8]; 3] = [
        [-40.158432198687606, -5.9593132523273784, -1.2200674332497643, -0.52521240458755813,
         -0.29072725674815347, -0.1505880430432826, -0.097163726970223796, -0.094769962349426001],
        [-41.536688806991449, -6.1966199386802323, -1.299175030152564, -0.58094928730219575,
         -0.3385247245324452, -0.19361792885821072, -0.13837023281846145, -0.13589468192029808],
        [-42.664956195284432, -6.3873279899518245, -1.3609708400917411, -0.62397886337619157,
         -0.37522338561877655, -0.22652960634299257, -0.16983693311526854, -0.16729661577416338],
    ];
    for (order, row) in (2..=4).zip(fork) {
        for (alpha, want) in angles.into_iter().zip(row) {
            let got = GnSectionFsg::equal_area_thumbweight(order, alpha).unwrap();
            assert!((got - want).abs() <= 1e-12 * want.abs(),
                "order {order}, alpha {alpha}: got {got}, expected {want} within 1e-12 relative for the root solve under a last-bit difference in the host's sin and cos; measured 3.4e-15 on Windows x64");
        }
    }
    for order in [1, 5] {
        for alpha in angles {
            assert!(GnSectionFsg::equal_area_thumbweight(order, alpha).is_err(), "accepted order {order}, alpha {alpha}");
        }
    }
    for alpha in [0.0, PI] {
        assert!(GnSectionFsg::equal_area_thumbweight(2, alpha).is_err(), "accepted wedge angle {alpha}");
    }
    let k = new_kernel(Modelling::Exact);
    assert_eq!(GnSectionFsg::new(2, 0.3).thumbweight_at(&k, 0.7).unwrap(), 0.3, "given thumbweight");
    let equal_area = GnSectionFsg::new(2, GN_DEFAULT_THUMBWEIGHT);
    for cos_radii in [1.0, -1.0] {
        assert!(equal_area.thumbweight_at(&k, cos_radii).is_err(), "accepted cos_radii {cos_radii}");
    }
}

/// How far a point is from a mesh's surface.
fn nearest(m: &makepad_csg_mesh::mesh::TriMesh, p: makepad_csg_math::Vec3d) -> f64 {
    m.triangles.iter().map(|t| {
        let (a, b, c) = (m.vertices[t[0] as usize], m.vertices[t[1] as usize], m.vertices[t[2] as usize]);
        // The closest point of the triangle: inside it, else on one of its sides.
        let n = (b - a).cross(c - a);
        let side = |u: makepad_csg_math::Vec3d, v: makepad_csg_math::Vec3d| (v - u).cross(p - u).dot(n) >= 0.0;
        if n.length() > 0.0 && side(a, b) && side(b, c) && side(c, a) {
            return ((p - a).dot(n) / n.length()).abs();
        }
        [(a, b), (b, c), (c, a)].iter().map(|&(u, v)| {
            let e = v - u;
            let s = if e.dot(e) > 0.0 { ((p - u).dot(e) / e.dot(e)).clamp(0.0, 1.0) } else { 0.0 };
            (p - (u + e * s)).length()
        }).fold(f64::MAX, f64::min)
    }).fold(f64::MAX, f64::min)
}

/// A sweep runs through every point of its path at that point's size: a tapered lock from six
/// points, and paths of three and two points (a parabola, a line). A straight sweep from size 1
/// to 0.5 is the cone frustum between them.
#[test]
fn a_sweep_runs_through_its_points_at_their_sizes() {
    let handle = std::thread::Builder::new().stack_size(stack_size()).spawn(|| {
        guard::guarded(stack_size(), &CancelToken::new(), None, || {
            let r = 1.5;
            let round = Sketch::new(vec![Shape::Circle { center: [0.0, 0.0], r }]);
            let lock = vec![[0.0, 0.0, 0.0], [2.0, 6.0, 1.0], [6.0, 11.0, 0.0], [9.0, 17.0, -3.0], [8.0, 23.0, -6.0], [4.0, 27.0, -7.0]];
            let paths: [(&str, Vec<[f64; 3]>, Vec<f64>); 3] = [
                ("lock", lock, vec![1.0, 0.9, 0.75, 0.6, 0.4, 0.2]),
                ("three points", vec![[0.0, 0.0, 0.0], [0.0, 20.0, 5.0], [10.0, 40.0, 10.0]], vec![1.2, 1.0, 0.5]),
                ("two points", vec![[0.0, 0.0, 0.0], [0.0, 20.0, 0.0]], Vec::new()),
            ];
            for (name, path, scale) in paths {
                let chord = 0.01;
                let mut b = compare_builds(name, chord, [false; 4], |k| ops::sweep(k, &round, &path, &scale))?;
                let k = new_kernel(Modelling::Exact);
                let measured = query::measure(&k, &mut b)?;
                let t = tessellate(&k, &mut b, &TessOptions { chord, ..TessOptions::default() })?;
                let (vol, open) = mesh_check(&t.mesh);
                assert_eq!(open, 0, "{name}: open edges");
                assert!((vol - measured.volume).abs() <= measured.area * chord, "{name}: mesh {vol} exact {}", measured.volume);
                // The surface's nearest point to each inner path point is that point's radius away
                // (the end points lie on the flat end caps).
                for (i, p) in path.iter().enumerate().take(path.len() - 1).skip(1) {
                    let want = r * scale.get(i).copied().unwrap_or(1.0);
                    let near = nearest(&t.mesh, makepad_csg_math::Vec3d::new(p[0], p[1], p[2]));
                    assert!((near - want).abs() < 0.02 * r, "{name}: point {i} is {near} from the surface, its radius {want}");
                }
            }
            let mut k = new_kernel(Modelling::Exact);
            let mut cone = compare_builds("two-point taper", 0.01, [false; 4], |k| {
                ops::sweep(k, &round, &[[0.0, 0.0, 0.0], [0.0, 20.0, 0.0]], &[1.0, 0.5])
            })?;
            let frustum = std::f64::consts::PI * 20.0 / 3.0 * (r * r + r * r * 0.5 + r * r * 0.25);
            let volume = query::measure(&k, &mut cone)?.volume;
            assert!((volume - frustum).abs() < 1e-3 * frustum, "the taper holds {volume}, a frustum {frustum}");
            for (path, scale, why) in [
                (vec![[0.0, 0.0, 0.0]], vec![], "one point"),
                (vec![[0.0, 0.0, 0.0], [0.0, 0.0, 0.0]], vec![], "two points in one place"),
                (vec![[0.0, 0.0, 0.0], [0.0, 9.0, 0.0]], vec![1.0], "one size for two points"),
                (vec![[0.0, 0.0, 0.0], [0.0, 9.0, 0.0]], vec![1.0, 0.0], "a size of zero"),
            ] {
                assert!(matches!(ops::sweep(&mut k, &round, &path, &scale), Err(BrepError::Input(_))), "{why} is not a sweep");
            }
            Ok(())
        })
    }).unwrap();
    handle.join().unwrap().unwrap();
}

/// A shell or an inward offset never builds a wall the part has no room for: the kernel trims
/// inner faces that ran past each other into a closed solid of the wrong shape (a 40 x 32 x 20
/// box shelled 15.6 mm came out with 4.4 mm walls one way), so the op refuses in words, with
/// where, or (a wall past half the part's thinnest extent) how thin the part is. Walls that fit still build, on a box, a cylinder and an L-shaped extrude.
#[test]
fn a_shell_never_builds_a_wall_the_part_has_no_room_for() {
    let handle = std::thread::Builder::new().stack_size(stack_size()).spawn(|| {
        guard::guarded(stack_size(), &CancelToken::new(), None, || {
            let mut k = new_kernel(Modelling::Exact);
            let ell = Sketch::new(vec![Shape::Polygon { points: vec![[0.0, 0.0], [40.0, 0.0], [40.0, 6.0], [6.0, 6.0], [6.0, 40.0], [0.0, 40.0]], fillet: 0.0 }]);
            let frame = makepad_csg_brep_model::profile::Frame { origin: [0.0; 3], u: [1.0, 0.0, 0.0], v: [0.0, 0.0, -1.0] };
            let pi = std::f64::consts::PI;
            // (part, wall, the volume it leaves, or None: refused, with these words)
            let cases: Vec<(&str, Body, f64, Result<f64, &str>)> = vec![
                ("box", ops::make_box(&mut k, [40.0, 32.0, 20.0])?, 2.0, Ok(40.0 * 32.0 * 20.0 - 36.0 * 30.0 * 16.0)),
                ("box", ops::make_box(&mut k, [40.0, 32.0, 20.0])?, 15.6, Err("a wall of 15.6 mm is thicker than the part allows: it is 20 mm across at its thinnest")),
                ("cylinder", ops::make_cylinder(&mut k, 10.0, 20.0)?, 2.0, Ok(pi * 100.0 * 20.0 - pi * 64.0 * 18.0)),
                ("cylinder", ops::make_cylinder(&mut k, 10.0, 20.0)?, 12.0, Err("a wall of 12 mm ")),
                ("L extrude", ops::extrude(&mut k, &ell, &frame, [0.0, 1.0, 0.0], 20.0)?, 2.5, Ok(f64::NAN)),
                ("L extrude", ops::extrude(&mut k, &ell, &frame, [0.0, 1.0, 0.0], 20.0)?, 4.0, Err("a wall of 4 mm ")),
            ];
            for (name, mut b, wall, want) in cases {
                let faces = query::faces(&k, &mut b)?;
                let top: Vec<_> = faces.iter().filter(|f| f.normal.is_some_and(|n| n[1] > 0.9)).map(|f| f.id).collect();
                assert_eq!(top.len(), 1, "{name}: one top face to leave open");
                match (ops::shell(&mut k, &b, wall, &top), want) {
                    (Ok(mut s), Ok(volume)) => {
                        let got = query::measure(&k, &mut s)?.volume;
                        if volume.is_nan() {
                            // the L's walls: its outline's length times the wall, give or take its corners
                            assert!(got > 0.0 && got < query::measure(&k, &mut b)?.volume, "{name} shelled {wall} mm keeps less than it had: {got}");
                        } else {
                            assert!((got - volume).abs() < 1e-3 * volume, "{name} shelled {wall} mm leaves {volume} mm³, built {got}");
                        }
                    }
                    (Err(e), Err(words)) => assert!(e.to_string().contains(words), "{name} shelled {wall} mm is refused in words ({words}...), said: {e}"),
                    (Ok(mut s), Err(words)) => panic!("{name} shelled {wall} mm must be refused ({words}...), built {:?}", query::measure(&k, &mut s)?),
                    (Err(e), Ok(_)) => panic!("{name} shelled {wall} mm must build, refused: {e}"),
                }
            }
            // An inward offset deeper than the part allows is refused the same way.
            let mut b = ops::make_box(&mut k, [40.0, 32.0, 20.0])?;
            let thin = ops::offset(&mut k, &mut b, -4.0).and_then(|mut o| query::measure(&k, &mut o));
            assert!(thin.as_ref().is_ok_and(|m| (m.volume - 32.0 * 24.0 * 12.0).abs() < 1e-2), "a 4 mm inward offset of the box: {thin:?}");
            assert!(ops::offset(&mut k, &mut b, -12.0).is_err(), "a 12 mm inward offset of a 20 mm box must be refused");
            Ok(())
        })
    }).unwrap();
    handle.join().unwrap().unwrap();
}

/// A 40 × 32 × 20 box with a 3 mm round, and the top faces to open.
fn rounded_box_for_shell(k: &mut Kernel, top_only: bool) -> Result<(Body, Vec<FaceId>), BrepError> {
    let mut b = ops::make_box(k, [40.0, 32.0, 20.0])?;
    let edges = query::edges(k, &mut b)?.into_iter()
        .filter(|e| !top_only || (e.start[1] > 0.0 && e.end[1] > 0.0))
        .map(|e| e.id).collect::<Vec<_>>();
    ops::fillet(k, &mut b, &edges, 3.0)?;
    let top = query::faces(k, &mut b)?.into_iter()
        .filter(|f| f.normal.is_some_and(|n| n[1] > 0.9)).map(|f| f.id).collect();
    Ok((b, top))
}

fn bound(part: &str, property: &str, delta: f64, limit: f64) {
    assert!(delta.is_finite() && limit.is_finite() && delta <= limit, "{part} {property}: deviation {delta:e}, bound {limit:e}");
}

struct ReferenceMeasure {
    volume: f64,
    area: f64,
    volume_bound: f64,
    area_bound: f64,
}

impl ReferenceMeasure {
    fn check(&self, part: &str, (volume, area): (f64, f64)) {
        let volume = (self.volume - volume).abs();
        let area = (self.area - area).abs();
        eprintln!("{part} measure: volume {volume:e}/{:e}, area {area:e}/{:e}", self.volume_bound, self.area_bound);
        bound(part, "volume", volume, self.volume_bound);
        bound(part, "area", area, self.area_bound);
    }
}

/// Independent proofs-on reads against the Exact reference.
fn fast_matches_exact(part: &str, exact: &Body, fast: &Body, chord: f64) -> Result<ReferenceMeasure, BrepError> {
    use makepad_csg_brep::kernel::Kernel;
    use makepad_csg_brep::mass::integrator::properties::{edge_length, face_area};
    use makepad_csg_brep::query::api_queries::{brep_bounding_box, brep_closest_point};
    use makepad_csg_brep::query::brep::{BrepQuery, LiveBrepObjects};
    use makepad_csg_brep::topology::{
        brep::{p1, p3::brep_copy}, brep_cache::CacheObject, edgeuse, face,
    };
    use std::collections::{BTreeMap, HashMap};

    fn topology(k: &Kernel, body: &mut Body) -> Result<([usize; 3], BTreeMap<i64, usize>, BTreeMap<(&'static str, bool, bool), usize>), BrepError> {
        let faces = p1::faces(body, None)?;
        let counts = [faces.len(), p1::edges(body, None)?.len(), p1::vertices(body, None)?.len()];
        let mut surfaces = BTreeMap::new();
        for f in faces {
            let surface = body.face(f)?.surface.as_ref().expect("topology: face must have a surface");
            *surfaces.entry(surface.type_code()).or_default() += 1;
        }
        let mut edges = BTreeMap::new();
        for e in query::edges(k, body)? {
            let shape = match e.shape {
                query::EdgeShape::Line => "line", query::EdgeShape::Circle => "circle", query::EdgeShape::Curve => "curve",
            };
            *edges.entry((shape, e.convex, e.smooth)).or_default() += 1;
        }
        Ok((counts, surfaces, edges))
    }

    fn dimensions(k: &Kernel, body: &mut Body) -> Result<(Vec<(f64, f64)>, Vec<f64>), BrepError> {
        let mut lengths = HashMap::new();
        for e in p1::edges(body, None)? {
            lengths.insert(e, edge_length(k, body, e, 1e-9)?);
        }
        let mut faces = Vec::new();
        for f in p1::faces(body, None)? {
            let mut perimeter = 0.0;
            for eu in face::p4::upward_edgeuses(body, f, false, None)? {
                let e = edgeuse::p1::edge(body, eu)?.expect("face perimeter: an edge use must have an edge");
                perimeter += lengths[&e];
            }
            faces.push((face_area(k, body, f, 1e-9)?, perimeter));
        }
        faces.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)));
        let mut lengths: Vec<_> = lengths.into_values().collect();
        lengths.sort_by(f64::total_cmp);
        Ok((faces, lengths))
    }

    fn distance(k: &Kernel, from: &mut Body, to: &mut Body, chord: f64) -> Result<f64, BrepError> {
        let mesh = tessellate(k, from, &TessOptions { chord, ..TessOptions::default() })?.mesh;
        let n = mesh.vertices.len();
        assert!(n > 0, "shape: a solid must mesh to vertices");
        let count = n.min(256);
        let query = BrepQuery::of_brep(to);
        let id = query.effective_identity();
        let cache = query.cache(k, to)?;
        let objects = LiveBrepObjects::new(to, &id, Some(cache))?;
        let mut worst = 0.0_f64;
        for i in 0..count {
            let v = mesh.vertices[i * (n - 1) / (count - 1).max(1)];
            let p = makepad_csg_brep::math::Point3::new(v.x, v.y, v.z);
            let near = brep_closest_point(k, &objects, CacheObject::Brep, p)?;
            let gap = near.point.distance(p);
            assert!(gap.is_finite(), "shape: non-finite closest-point distance at {p:?}");
            worst = worst.max(gap);
        }
        Ok(worst)
    }

    let mut k = new_kernel(Modelling::Exact);
    ops::check_solid(fast, part)?;
    if let Err(failure) = ops::check_valid(&mut k, fast, "corpus validity") {
        let reference = ops::check_valid(&mut k, exact, "reference validity");
        panic!("{part} validity: {failure}; Exact reference {reference:?}");
    }
    let mut f = brep_copy(&mut k, fast)?;
    let mut e = brep_copy(&mut k, exact)?;
    let (ec, es, ee) = topology(&k, &mut e)?;
    let (fc, fs, fe) = topology(&k, &mut f)?;
    assert_eq!(fc, ec, "{part} topology: face, edge and vertex counts");
    assert_eq!(fs, es, "{part} topology: face counts by surface type");
    assert_eq!(fe, ee, "{part} topology: edge counts by selector shape and convexity");

    let linear = 10.0 * k.tolerances.zone_tol_3d;
    let (efaces, elengths) = dimensions(&k, &mut e)?;
    let perimeter: f64 = efaces.iter().map(|(_, p)| p).sum();
    let (volume, area) = query::volume_area(&k, &mut e, 1e-9)?;
    let reference = ReferenceMeasure { volume, area, volume_bound: area * linear, area_bound: area * 1e-6 + linear * perimeter };
    reference.check(part, query::volume_area(&k, &mut f, 1e-9)?);
    let extent = |b: &mut Body| -> Result<_, BrepError> {
        let bb = brep_bounding_box(&k, b, true)?;
        let (a, z) = (bb.min(), bb.max());
        Ok([a.x, a.y, a.z, z.x, z.y, z.z])
    };
    let mut bounds = 0.0_f64;
    for (ev, fv) in extent(&mut e)?.into_iter().zip(extent(&mut f)?) {
        let delta = (ev - fv).abs();
        bound(part, "extent", delta, linear);
        bounds = bounds.max(delta);
    }
    eprintln!("{part} extent: {bounds:e}/{linear:e}");
    let ef = distance(&k, &mut e, &mut f, chord)?;
    let fe = distance(&k, &mut f, &mut e, chord)?;
    eprintln!("{part} shape: [{ef:e}, {fe:e}]/{:e}", chord + linear);
    bound(part, "Exact mesh to Fast surface", ef, chord + linear);
    bound(part, "Fast mesh to Exact surface", fe, chord + linear);

    let (ffaces, flengths) = dimensions(&k, &mut f)?;
    let mut edge_gap = 0.0_f64;
    for (ev, fv) in elengths.into_iter().zip(flengths) {
        let delta = (ev - fv).abs();
        bound(part, "sorted edge lengths", delta, linear);
        edge_gap = edge_gap.max(delta);
    }
    // Report the face nearest its own bound, including the bound for that face.
    let mut face_margin: Option<(f64, f64)> = None;
    for ((ea, perimeter), (fa, _)) in efaces.into_iter().zip(ffaces) {
        let (delta, limit) = ((ea - fa).abs(), linear * perimeter);
        bound(part, "sorted face areas", delta, limit);
        if face_margin.is_none_or(|(d, l)| limit - delta < l - d) { face_margin = Some((delta, limit)); }
    }
    eprintln!("{part} parts: edge {edge_gap:e}/{linear:e}, face {face_margin:?}");
    Ok(reference)
}

/// The costly trim proofs. A trim bound that a closed form answers at once is not one.
fn trim_bisections(k: &Kernel) -> u64 {
    k.work_counters.fitted_trim_bisections() + k.work_counters.same_parameter_bisections()
}

fn exact_work(name: &str, k: &Kernel) {
    let counts = makepad_csg_brep::makepad_fast::hits(k);
    let trims = k.work_counters.trim_deviation_bounds();
    eprintln!("{name} Exact: {counts:?}, trim bounds {trims}, bisected {}", trim_bisections(k));
    assert_eq!(counts, [0; 4], "{name} engaged: Exact skipped a proof");
    assert!(trims > 0, "{name} engaged: Exact must run the trim bound");
}

fn built_direct(
    name: &str, mode: Modelling,
    build: &impl Fn(&mut makepad_csg_brep::kernel::Kernel) -> Result<Body, BrepError>,
) -> Result<(Body, [u64; 4]), BrepError> {
    use makepad_csg_brep::makepad_fast::hits;
    let start = std::time::Instant::now();
    let mut k = new_kernel(mode);
    let body = build(&mut k).map_err(|e| BrepError::Kernel(format!("{name} {mode:?} direct build: {e}")))?;
    let counts = hits(&k);
    let leaves = k.work_counters.line_leaves_finished();
    let trims = k.work_counters.trim_deviation_bounds();
    let bisected = trim_bisections(&k);
    eprintln!("{name} {mode:?}: {counts:?}, finished leaves {leaves}, trim bounds {trims}, bisected {bisected}, build {:.3}s", start.elapsed().as_secs_f64());
    if mode == Modelling::Fast {
        assert_eq!(leaves, 0, "{name} engaged: S1 left finished certified leaves");
        assert_eq!(bisected, 0, "{name} engaged: Fast bisects no trim deviation bound ({trims} calls, {} S5 hits)", counts[3]);
    } else {
        exact_work(name, &k);
    }
    Ok((body, counts))
}

fn compare_builds(
    name: &str, chord: f64, gates: [bool; 4],
    build: impl Fn(&mut makepad_csg_brep::kernel::Kernel) -> Result<Body, BrepError>,
) -> Result<Body, BrepError> {
    let start = std::time::Instant::now();
    let (exact, _) = built_direct(name, Modelling::Exact, &build)?;
    compare_fast(name, chord, gates, &exact, build)?;
    eprintln!("{name} all checks {:.3}s", start.elapsed().as_secs_f64());
    Ok(exact)
}

fn compare_fast(
    name: &str, chord: f64, gates: [bool; 4], exact: &Body,
    build: impl Fn(&mut makepad_csg_brep::kernel::Kernel) -> Result<Body, BrepError>,
) -> Result<(), BrepError> {
    let fast = fast_with_gates(name, gates, &build)?;
    fast_matches_exact(name, exact, &fast, chord)?;
    Ok(())
}

fn fast_with_gates(
    name: &str, gates: [bool; 4], build: &impl Fn(&mut Kernel) -> Result<Body, BrepError>,
) -> Result<Body, BrepError> {
    let (fast, counts) = built_direct(name, Modelling::Fast, build)?;
    for ((gate, count), expected) in ["S1", "S2", "S3", "S5"].into_iter().zip(counts).zip(gates) {
        if expected { assert!(count > 0, "{name} engaged: {gate} must fire"); }
    }
    Ok(fast)
}

fn compare_bench_part(
    name: &str, gates: [bool; 4], build: impl Fn(&mut Kernel) -> Result<Body, BrepError>,
) -> Result<Body, BrepError> {
    let start = std::time::Instant::now();
    let (exact, _) = built_direct(name, Modelling::Exact, &build)?;
    let fast = fast_with_gates(name, gates, &build)?;
    fast_matches_exact(name, &exact, &fast, 0.05)?;
    eprintln!("{name} all checks {:.3}s", start.elapsed().as_secs_f64());
    Ok(exact)
}

fn crossed_cylinders(k: &mut Kernel) -> Result<Body, BrepError> {
    let base = ops::make_cylinder(k, 2.0, 6.0)?;
    let mut tool = ops::make_cylinder(k, 1.5, 6.0)?;
    ops::place(k, &mut tool, [0.0; 3], [0.0, 0.0, 90.0])?;
    ops::boolean(k, ops::BoolMode::Difference, base, tool)
}

fn closed_triangular_loft_shell(k: &mut Kernel) -> Result<Body, BrepError> {
    // One shifted tip twists the loft walls and gives the inward shell fitted trims.
    let sections = [(0.0, 0.0), (3.0, 0.5)].map(|(y, tip)| (
        Sketch::new(vec![Shape::Polygon {
            points: vec![[-2.0, -1.0], [2.0, -1.0], [tip, 2.0]], fillet: 0.0,
        }]),
        makepad_csg_brep_model::profile::Frame {
            origin: [0.0, y, 0.0], u: [1.0, 0.0, 0.0], v: [0.0, 0.0, -1.0],
        },
    ));
    let loft = ops::loft(k, &sections, 1)?;
    ops::shell(k, &loft, 0.2, &[])
}

// The perf corpus's block and four central through-bores at quarter scale, with 2.75 mm pitch.
fn perforated_block_inputs(k: &mut Kernel) -> Result<(Body, Body), BrepError> {
    let block = ops::make_box(k, [24.0, 7.5, 24.0])?;
    let mut cutters = Vec::new();
    for z in [-1.375, 1.375] {
        for x in [-1.375, 1.375] {
            let mut cutter = ops::make_cylinder(k, 0.75, 10.0)?;
            ops::place(k, &mut cutter, [x, 0.0, z], [0.0; 3])?;
            cutters.push(cutter);
        }
    }
    while cutters.len() > 1 {
        let mut pairs = cutters.into_iter();
        cutters = Vec::new();
        while let Some(left) = pairs.next() {
            let right = pairs.next().expect("power-of-two grid of cutters");
            cutters.push(ops::boolean(k, ops::BoolMode::Union, left, right)?);
        }
    }
    Ok((block, cutters.pop().unwrap()))
}

fn cut_block(k: &mut Kernel, (block, cutter): (Body, Body)) -> Result<Body, BrepError> {
    ops::boolean(k, ops::BoolMode::Difference, block, cutter)
}

fn housing_edges() -> makepad_csg_graph::edges::EdgeSel {
    use makepad_csg_graph::edges::{EdgeFilter, EdgeSel};
    EdgeSel { any: vec![EdgeFilter { top: true, ..Default::default() }], ..Default::default() }
}

const HOUSING_SIZE: [f64; 3] = [24.0, 8.0, 24.0];
const HOUSING_ROUND: f64 = 1.0;
const HOUSING_WALL: f64 = 0.6;

fn housing_inputs(k: &mut Kernel) -> Result<(Body, Vec<FaceId>), BrepError> {
    let mut b = ops::make_box(k, HOUSING_SIZE)?;
    let top = makepad_csg_brep_model::engine::select_edges(k, &mut b, &housing_edges(), None, None, &mut Vec::new())?;
    ops::fillet(k, &mut b, &top, HOUSING_ROUND)?;
    let bottom: Vec<_> = query::faces(k, &mut b)?.into_iter()
        .filter(|f| f.normal.is_some_and(|n| n[1] < -0.999)).map(|f| f.id).collect();
    assert_eq!(bottom.len(), 1, "housing has one flat bottom to leave open");
    Ok((b, bottom))
}

fn housing_via_worker(direct_exact: &Body) -> Result<(), BrepError> {
    use makepad_csg_graph::{BrepOp, BrepStep, Open, edges::{Face, FaceName, Role}};
    use makepad_csg_brep_model::{engine_for, engine::{fallbacks, fast_panics, flawed, recipe_body}};
    let start = std::time::Instant::now();
    let (block, round, hollow) = ([131; 32], [132; 32], [133; 32]);
    // Name the housing's bottom so the selection comparison observes an actual face.
    let open = Open::Faces(vec![FaceName { origin: block, role: Role::Named(Face::Bottom) }]);
    let steps = vec![
        BrepStep { key: block, op: BrepOp::Box { size: HOUSING_SIZE }, inputs: vec![] },
        BrepStep { key: round, op: BrepOp::Fillet { radius: HOUSING_ROUND, edges: housing_edges(), mode: makepad_csg_graph::FilletMode::Round, tension: None }, inputs: vec![block] },
        BrepStep { key: hollow, op: BrepOp::Shell { thickness: HOUSING_WALL, open }, inputs: vec![round] },
    ];
    let read = |mode| {
        let engine = engine_for(mode);
        let before = fallbacks();
        let flawed_before = flawed();
        let mesh = engine.mesh(steps.clone(), 0.05, None).expect("worker housing meshes");
        let taken: Vec<_> = steps.iter().map(|s| engine.taken(s.key).expect("worker kept the step's selections")).collect();
        assert_eq!(taken[2].len(), 1, "worker housing recorded its named opening");
        let body = recipe_body(steps.clone(), mode).expect("read the worker housing");
        let retries = fallbacks() - before;
        eprintln!("worker housing {mode:?} fallbacks {retries}");
        assert_eq!(retries, 0, "worker housing {mode:?} required a fallback");
        assert_eq!(flawed() - flawed_before, 0, "worker housing {mode:?} failed the full check with proofs on");
        assert_eq!(fast_panics(), 0, "worker housing {mode:?} encountered a Fast panic");
        (body, taken, mesh)
    };
    let (mut exact, exact_taken, exact_mesh) = read(Modelling::Exact);
    let (fast, fast_taken, fast_mesh) = read(Modelling::Fast);
    assert!(!std::sync::Arc::ptr_eq(&exact_mesh, &fast_mesh), "worker housing keeps a mesh per mode");
    assert_eq!(fast_taken, exact_taken, "housing topology: selections taken at every step");
    let reference = fast_matches_exact("worker housing Fast", direct_exact, &fast, 0.05)?;
    reference.check("worker housing Exact", query::volume_area(&new_kernel(Modelling::Exact), &mut exact, 1e-9)?);
    eprintln!("worker housing all checks {:.3}s", start.elapsed().as_secs_f64());
    Ok(())
}

/// Fast inputs feed a final step with proofs on. Compare it to the same all-Exact body
/// used for the full Fast build.
fn compare_final_step<I>(
    name: &str, gates: [bool; 4],
    inputs: impl Fn(&mut Kernel) -> Result<I, BrepError>,
    last: impl Fn(&mut Kernel, I) -> Result<Body, BrepError>,
) -> Result<Body, BrepError> {
    let exact = compare_bench_part(name, gates, |k| {
        let bodies = inputs(k)?;
        last(k, bodies)
    })?;
    let start = std::time::Instant::now();
    let mixed = format!("mixed {name} (a_fast_body_feeds_a_step_with_proofs_on)");
    let mut fast = new_kernel(Modelling::Fast);
    let bodies = inputs(&mut fast)?;
    let input_hits = makepad_csg_brep::makepad_fast::hits(&fast);
    let mut proof = new_kernel(Modelling::Exact);
    let body = last(&mut proof, bodies)?;
    let proof_hits = makepad_csg_brep::makepad_fast::hits(&proof);
    eprintln!("{mixed} Fast inputs {input_hits:?}, proofs-on last {proof_hits:?}");
    assert_eq!(proof_hits, [0; 4], "{mixed}: the final step ran with proofs on");
    fast_matches_exact(&mixed, &exact, &body, 0.05)?;
    eprintln!("{mixed} all checks {:.3}s", start.elapsed().as_secs_f64());
    Ok(exact)
}

#[test]
fn fast_bench_parts_match_exact() {
    let handle = std::thread::Builder::new().stack_size(stack_size()).spawn(|| {
        guard::guarded(stack_size(), &CancelToken::new(), None, || {
            compare_final_step("four-bore boolean", [false, false, true, false],
                perforated_block_inputs, cut_block)?;
            let exact = compare_final_step("housing", [true, true, false, false],
                housing_inputs, |k, (b, open)| ops::shell(k, &b, HOUSING_WALL, &open))?;
            housing_via_worker(&exact)
        })
    }).unwrap();
    handle.join().unwrap().unwrap();
}

/// The cutter's long edge follows the line whose first crossing the guesses miss near the torus crown.
#[test]
fn fast_matches_exact_when_certification_adds_a_torus_crown_crossing() {
    use makepad_csg_brep::{makepad_fast::hits, math::Vec3};

    let handle = std::thread::Builder::new().stack_size(stack_size()).spawn(|| {
        guard::guarded(stack_size(), &CancelToken::new(), None, || {
            // p10's 30/5 torus and unit line, rotated from the kernel's +Z axis to Fab's +Y.
            let origin = Vec3::new(82.388_988_497_226_59, 10.000_04, -82.388_988_497_226_59);
            let along = Vec3::new(-0.850_300_871_283_819_5, -0.049_801_099_552_871_67, 0.523_935_376_527_776_1);
            let across = along.cross(Vec3::Y).unitize()?;
            let down = along.cross(across);
            // One edge spans t = 99..105, including the crossings at 100.40993 and 103.16392.
            let center = origin + along * 102.0 + across - down;
            let build = |mode| -> Result<_, BrepError> {
                let mut k = new_kernel(mode);
                let torus = ops::make_torus(&mut k, 30.0, 5.0)?;
                let mut cutter = ops::make_box(&mut k, [6.0, 2.0, 2.0])?;
                ops::place_frame(&mut k, &mut cutter, center.to_array(), along.to_array(), across.to_array())?;
                let roots = k.work_counters.line_roots_added();
                let skips = hits(&k)[0];
                let body = ops::boolean(&mut k, ops::BoolMode::Difference, torus, cutter)?;
                Ok((body, k.work_counters.line_roots_added() - roots, hits(&k)[0] - skips))
            };
            let (exact, roots, _) = build(Modelling::Exact)?;
            assert!(roots > 0, "torus crown: Exact certification must add a crossing during the cut");
            let (fast, _, skips) = build(Modelling::Fast)?;
            assert!(skips > 0, "torus crown: Fast must skip line certification during the cut");
            eprintln!("torus crown boolean: {roots} Exact roots added, {skips} Fast S1 hits");
            fast_matches_exact("torus crown", &exact, &fast, 0.01)?;
            Ok::<(), BrepError>(())
        })
    }).unwrap();
    handle.join().unwrap().expect("the torus crown cut must build in both modes and Fast must match Exact");
}

#[test]
fn fast_matches_exact_on_seams_poles_and_trims() {
    use ops::BoolMode::{Difference, Union};
    let handle = std::thread::Builder::new().stack_size(stack_size()).spawn(|| {
        guard::guarded(stack_size(), &CancelToken::new(), None, || {
            compare_bench_part("crossed cylinders", [true; 4], crossed_cylinders)?;
            compare_bench_part("sphere pole cut", [false, false, true, false], |k| {
                let sphere = ops::make_sphere(k, 2.0)?;
                let mut tool = ops::make_box(k, [2.0, 2.0, 3.0])?;
                ops::place(k, &mut tool, [1.0, 0.0, 2.0], [0.0; 3])?;
                ops::boolean(k, Difference, sphere, tool)
            })?;
            compare_bench_part("tangent torus cut", [true, false, true, false], |k| {
                let torus = ops::make_torus(k, 3.0, 1.0)?;
                let mut tool = ops::make_box(k, [2.0, 1.0, 4.0])?;
                // The edge along Z touches the top of the tube.
                ops::place(k, &mut tool, [2.0, 0.5, 0.0], [0.0; 3])?;
                ops::boolean(k, Difference, torus, tool)
            })?;
            compare_bench_part("carried fillet trim", [false, false, false, true], |k| {
                let mut rounded = ops::make_box(k, [4.0; 3])?;
                let edges = query::edges(k, &mut rounded)?.into_iter().map(|e| e.id).collect::<Vec<_>>();
                ops::fillet(k, &mut rounded, &edges, 0.5)?;
                let mut overlap = ops::make_box(k, [1.5; 3])?;
                ops::place(k, &mut overlap, [1.75, 1.25, 1.75], [0.0; 3])?;
                let joined = ops::boolean(k, Union, rounded, overlap)?;
                let mut cut = ops::make_box(k, [1.0, 4.5, 1.0])?;
                ops::place(k, &mut cut, [1.75, 0.0, 1.25], [0.0; 3])?;
                ops::boolean(k, Difference, joined, cut)
            })?;
            Ok::<(), BrepError>(())
        })
    }).unwrap();
    handle.join().unwrap().unwrap();
}

#[test]
fn fast_gates_fire_and_exact_never_does() {
    use makepad_csg_brep::kernel::Kernel;
    use makepad_csg_brep::makepad_fast::{shortcuts, Shortcuts};

    let handle = std::thread::Builder::new().stack_size(stack_size()).spawn(|| {
        guard::guarded(stack_size(), &CancelToken::new(), None, || {
            assert_eq!(shortcuts(&Kernel::default()), Shortcuts::EXACT, "a new kernel must default to Exact");
            let seam: fn(&mut Kernel) -> Result<Body, BrepError> = |k| {
                let block = ops::make_box(k, [4.0, 2.0, 4.0])?;
                let cutter = ops::make_cylinder(k, 1.0, 4.0)?;
                ops::boolean(k, ops::BoolMode::Difference, block, cutter)
            };
            let parts = [
                ("cylinder seam cut", [false, true, true, true], seam),
                ("crossed cylinders", [true; 4], crossed_cylinders),
                ("closed triangular loft shell", [true, true, false, true], closed_triangular_loft_shell),
            ];
            for gate in 0..4 {
                assert!(parts.iter().any(|(_, gates, _)| gates[gate]), "no guard part names gate {gate}");
            }
            for (name, gates, build) in parts {
                let (exact, _) = built_direct(name, Modelling::Exact, &build)?;
                let fast = fast_with_gates(name, gates, &build)?;
                let (again, _) = built_direct(name, Modelling::Fast, &build)?;
                assert_eq!(body_and_trim_digests(&fast)?, body_and_trim_digests(&again)?, "{name} stability: fresh Fast body digests");
                fast_matches_exact(name, &exact, &fast, 0.05)?;
            }
            Ok::<(), BrepError>(())
        })
    }).unwrap();
    handle.join().unwrap().unwrap();
}

/// The most common enclosure: a box rounded on every edge, shelled open at the top. Where a round
/// runs tangent onto the open face its inside ends short of the rim, and the shell closes it with a
/// strip up to the rim (the kernel paired the two sides of that edge apart: status 1001). Its walls
/// follow the rounds, the rim tapers as the shape does and passes the crossing check, which still
/// refuses anything else nearer than the wall, beside the rim too; a wall the rounds have no room
/// for is refused in words, with where.
#[test]
fn a_rounded_box_shells_open_with_walls_that_follow_its_rounds() {
    use makepad_csg_brep::makepad_seam_memo;
    let handle = std::thread::Builder::new().stack_size(stack_size()).spawn(|| {
        guard::guarded(stack_size(), &CancelToken::new(), None, || {
            let fine = TessOptions { chord: 0.01, ..TessOptions::default() };
            let (mut b, top) = rounded_box_for_shell(&mut new_kernel(Modelling::Exact), false)?;
            let before_off = makepad_seam_memo::hits();
            let ((off_body, off_trim), off_mesh, off_bisections) = {
                let mut off = new_kernel(Modelling::Exact);
                off.memoize_curve_caches = false;
                let mut shell = ops::shell(&mut off, &b, 2.0, &top)?;
                let bisections = off.work_counters.same_parameter_bisections();
                let digest = body_and_trim_digests(&shell)?;
                query::measure(&off, &mut shell)?;
                (digest, mesh_digest(&tessellate(&off, &mut shell, &fine)?.mesh), bisections)
            };
            let off_hits = makepad_seam_memo::hits() - before_off;
            eprintln!("rounded shell off: body={off_body:016x} trim={off_trim:016x} mesh={off_mesh:016x} hits={off_hits}");
            assert_eq!(off_hits, 0, "rounded shell served seam hits with memos off");
            let mut k = new_kernel(Modelling::Exact);
            k.memoize_curve_caches = true;
            let before_on = makepad_seam_memo::hits();
            let mut s = ops::shell(&mut k, &b, 2.0, &top)?;
            let on_hits = makepad_seam_memo::hits() - before_on;
            assert!(on_hits > 0, "rounded shell did not reuse any seam answers with memos on");
            // Closed forms bound every trim this shell's Booleans copy, with memos on or off.
            let on_bisections = k.work_counters.same_parameter_bisections();
            assert_eq!([off_bisections, on_bisections], [0, 0], "2 mm wall same-parameter bisections, memos off and on");
            let (on_body, on_trim) = body_and_trim_digests(&s)?;
            assert_eq!(off_body, on_body, "curve memos changed the rounded shell body");
            assert_eq!(off_trim, on_trim, "curve memos changed the rounded shell trims");
            exact_work("rounded-box shell", &k);
            let mut fast = new_kernel(Modelling::Fast);
            let (rounded, open) = rounded_box_for_shell(&mut fast, false)?;
            let shell = ops::shell(&mut fast, &rounded, 2.0, &open)?;
            ops::check_valid(&mut new_kernel(Modelling::Exact), &shell, "rounded-box Fast shell").expect("rounded-box Fast shell passes Level 2");
            let counts = |body: &Body| -> Result<_, BrepError> {
                use makepad_csg_brep::topology::brep::p1;
                Ok([p1::faces(body, None)?.len(), p1::edges(body, None)?.len(), p1::vertices(body, None)?.len()])
            };
            assert_eq!(counts(&shell)?, counts(&s)?, "rounded-box Fast shell has Exact's face, edge and vertex counts");
            let hits = makepad_csg_brep::makepad_fast::hits(&fast);
            assert!(hits[0] > 0 && hits[1] > 0, "rounded-box Fast shell exercised S1 and S2: {hits:?}");
            // a box of core a x b x c grown by a ball of r; the inside is the core grown by r - t,
            // up to the rim over the core's top (a x c, t tall)
            let pi = std::f64::consts::PI;
            let (a, h, c) = (34.0, 26.0, 14.0);
            let grown = |r: f64| a * h * c + 2.0 * r * (a * h + h * c + c * a) + pi * r * r * (a + h + c) + 4.0 / 3.0 * pi * r * r * r;
            let volume = query::measure(&k, &mut s)?.volume;
            let want = grown(3.0) - grown(1.0) - a * c * 2.0;
            assert!((volume - want).abs() < 0.05, "a 2 mm wall leaves {want:.3} mm³ of the rounded box, built {volume:.3}");
            // the wall at a round: on a vertical edge's round, halfway round, the inside is 2 mm in
            let q = [17.0 + 0.5f64.sqrt(), 0.0, 7.0 + 0.5f64.sqrt()];
            let (inside, outside) = (tessellate(&k, &mut s, &fine)?, tessellate(&k, &mut b, &fine)?);
            let on_mesh = mesh_digest(&inside.mesh);
            eprintln!("rounded shell on: body={on_body:016x} trim={on_trim:016x} mesh={on_mesh:016x} hits={on_hits}");
            assert_eq!(off_mesh, on_mesh, "curve memos changed the rounded shell mesh");
            let on_shell = query::nearest_face(&inside.mesh, &inside.tri_face, q).map_or(f64::INFINITY, |(_, d)| d);
            let wall = query::nearest_face(&outside.mesh, &outside.tri_face, q).map_or(0.0, |(_, d)| d);
            assert!(on_shell < 0.02 && (wall - 2.0).abs() < 0.02, "the inside of the round is the shell's surface ({on_shell:.3} off it), 2 mm from the outside ({wall:.3})");
            // the rim's taper passes, and only it: straight under the rim of a top round (1 mm under
            // it, a 2 mm wall) is the shape's own; beside the rim, about as near, is a crossing
            let (mut r, open) = rounded_box_for_shell(&mut k, true)?;
            let probe = |k: &mut makepad_csg_brep::kernel::Kernel, at: [f64; 3]| -> Result<Option<[f64; 3]>, BrepError> {
                let mut dot = ops::make_box(k, [0.02; 3])?;
                ops::place(k, &mut dot, at, [0.0; 3])?;
                ops::crossed(k, &r, &open, &mut dot, 2.0)
            };
            assert_eq!(probe(&mut k, [0.0, 15.0, 7.0])?, None, "1 mm straight under a round's rim is the rim's taper");
            let beside = probe(&mut k, [0.0, 15.3, 6.0])?;
            assert!(beside.is_some_and(|p| (p[1] - 15.3).abs() < 0.1 && (p[2] - 6.0).abs() < 0.1), "beside the rim, 1.2 mm from the round, is a crossing, found there: {beside:?}");
            // a wall thicker than the rounds: their inside goes sharp, so the cavity is the box's
            // core, 4 mm in from each side and the floor (x 32, y 28, z 12), open under the top face
            let mut thick = ops::shell(&mut k, &r, 4.0, &open)?;
            exact_work("4 mm wall on 3 mm rounds", &k);
            let (outer, walls) = (query::measure(&k, &mut r)?.volume, query::measure(&k, &mut thick)?.volume);
            let cavity = 32.0 * 28.0 * 12.0;
            assert!((outer - walls - cavity).abs() < 1e-3 * cavity, "a 4 mm wall on 3 mm rounds leaves a sharp 32 x 28 x 12 cavity: {} mm³", outer - walls);
            Ok::<(), BrepError>(())
        })
    }).unwrap();
    handle.join().unwrap().unwrap();
}

#[test]
fn a_rounded_shell_matches_with_the_seam_memo_verified() {
    use makepad_csg_brep::makepad_seam_memo;

    let handle = std::thread::Builder::new().stack_size(stack_size()).spawn(|| {
        guard::guarded(stack_size(), &CancelToken::new(), None, || {
            let mut setup = new_kernel(Modelling::Exact);
            let mut rounded = ops::make_box(&mut setup, [40.0, 32.0, 20.0])?;
            // The three fillets meet in a corner patch where the line solver repeats seam queries.
            let corner = |point: [f64; 3]| point.iter().all(|&v| v > 0.0);
            let edges: Vec<_> = query::edges(&setup, &mut rounded)?.into_iter()
                .filter(|e| corner(e.start) || corner(e.end)).map(|e| e.id).collect();
            ops::fillet(&mut setup, &mut rounded, &edges, 3.0)?;
            let open = query::faces(&setup, &mut rounded)?.into_iter()
                .filter(|f| f.normal.is_some_and(|n| n[1] > 0.9)).map(|f| f.id).collect::<Vec<_>>();
            let tess_options = TessOptions { chord: 0.05, ..TessOptions::default() };
            let build = |verify| -> Result<_, BrepError> {
                let mut k = new_kernel(Modelling::Exact);
                k.memoize_curve_caches = true;
                makepad_seam_memo::set_verify(verify);
                let hits = makepad_seam_memo::hits();
                let mut shell = ops::shell(&mut k, &rounded, 2.0, &open)?;
                assert!(makepad_seam_memo::hits() > hits, "rounded shell must exercise the seam memo");
                let (body, trims) = body_and_trim_digests(&shell)?;
                query::measure(&k, &mut shell)?;
                let mesh = mesh_digest(&tessellate(&k, &mut shell, &tess_options)?.mesh);
                Ok((body, trims, mesh))
            };
            let ordinary = build(false)?;
            let verified = build(true)?;
            makepad_seam_memo::set_verify(false);
            assert_eq!(verified, ordinary, "verified seam hits changed the body, trim or mesh digest");
            Ok::<(), BrepError>(())
        })
    }).unwrap();
    handle.join().unwrap().unwrap();
}

/// Shelling a rounded extrusion open at the bottom preserves its analytic corner walls, even
/// just below the top fillet's radius. Fresh kernels agree on the geometry, tolerances and names.
#[test]
fn a_shell_of_smooth_corners_keeps_exact_corner_walls_and_its_derived_volume() {
    let handle = std::thread::Builder::new().stack_size(stack_size()).spawn(|| {
        guard::guarded(stack_size(), &CancelToken::new(), None, || {
            use makepad_csg_brep::kernel::Kernel;
            use makepad_csg_brep::topology::{brep::p1 as bp1, edge, face, vertex};
            use makepad_csg_brep_model::names;
            use makepad_csg_graph::{BrepOp, Plane};
            use std::f64::consts::PI;

            // Each skin has three eight-piece rings (rim, shoulder, roof), with four straight
            // runs and four quarter arcs each. Eight seams join each consecutive pair of rings.
            const VERTICES: usize = 2 * 3 * 8;
            const EDGES: usize = 2 * (3 + 2) * 8;
            const FACES: usize = 2 * (8 + 8 + 1) + 1; // walls, fillets and roof per skin, plus the rim
            // A cylinder is a cone of the kernel's: the quarter-arc walls are exact cylinders,
            // and so is their inward offset.
            const FACE_KINDS: [(&str, usize); 3] = [
                ("plane", 2 * (4 + 1) + 1), // four flat walls and a roof per skin, plus the annular rim
                ("cone", 2 * (4 + 4)),      // per skin: the four quarter-arc walls, and the fillets along the four straight top edges
                ("revolution", 2 * 4),      // a circular fillet revolved around each corner
            ];

            // For either skin the corner centres form a square of side L = 20 - 2*4. Growing
            // that square by radius x gives area A(x) = L² + 4Lx + πx². The bottom prism is
            // 10 - 2 = 8 high on both skins, with corner radius R = 4 outside or 4 - w inside.
            // Each inner corner wall therefore has area (π/2)(4 - w)*8.
            //
            // Above the shoulder the top fillet has radius t = 2 or 2 - w. The roof has
            // corner radius q = R - t = 2. Its footprint contributes t*A(q). Around it the
            // four straight runs sweep a quarter disk of area D = πt²/4 over length 4L.
            // Around the four corners that disk's centroid (4t/(3π) out from the roof edge)
            // makes one full turn. Pappus gives 2π(q + 4t/(3π))*D for their volume.
            // Subtract the inner solid from the outer, both measured up from the open bottom.
            const RUN: f64 = 20.0 - 2.0 * 4.0;
            const STRAIGHT_HEIGHT: f64 = 10.0 - 2.0;
            fn solid_volume(inset: f64) -> f64 {
                let (r, t) = (4.0 - inset, 2.0 - inset);
                let q = r - t;
                let footprint = |x: f64| RUN * RUN + 4.0 * RUN * x + PI * x * x;
                let disk = PI * t * t / 4.0;
                STRAIGHT_HEIGHT * footprint(r) + t * footprint(q)
                    + disk * (4.0 * RUN + 2.0 * PI * (q + 4.0 * t / (3.0 * PI)))
            }

            fn sorted_tolerances<I>(
                b: &Body, ids: Vec<I>, tolerance: fn(&Body, I) -> makepad_csg_brep::Result<f64>,
            ) -> makepad_csg_brep::Result<Vec<u64>> {
                let mut bits: Vec<_> = ids.into_iter().map(|id| tolerance(b, id).map(f64::to_bits))
                    .collect::<makepad_csg_brep::Result<_>>()?;
                bits.sort_unstable();
                Ok(bits)
            }
            let mut setup = new_kernel(Modelling::Exact);
            // 20 x 20, corners r 4, 10 tall (+Y), its top edges rounded r 2
            let sketch = Sketch::new(vec![Shape::Rect { center: [0.0, 0.0], size: [20.0, 20.0], corner: 4.0, chamfer: 0.0 }]);
            let frame = makepad_csg_brep_model::profile::Frame { origin: [0.0; 3], u: [1.0, 0.0, 0.0], v: [0.0, 0.0, -1.0] };
            let mut b = ops::extrude(&mut setup, &sketch, &frame, [0.0, 1.0, 0.0], 10.0)?;
            let top_edges = |k: &Kernel, body: &mut Body| -> Result<Vec<_>, BrepError> {
                Ok(query::edges(k, body)?.into_iter().filter(|e| [e.start[1], e.end[1], e.mid[1]].iter().all(|y| (y - 10.0).abs() < 1e-6)).map(|e| e.id).collect())
            };
            // Name the generator and the picked edges on a copy, as the model worker does.
            let mut naming = new_kernel(Modelling::Exact);
            let mut extrusion = [ops::copy_body(&mut naming, &b, 2)?];
            let op = BrepOp::Extrude { sketch: sketch.clone(), plane: Plane::Xz, height: 10.0, both: false };
            let source_names = [names::classify(&naming, &mut extrusion[0], [1; 32], &op)?];
            let selected = top_edges(&naming, &mut extrusion[0])?;
            let picked = names::picked(&naming, &mut extrusion[0], &source_names[0], &selected)?;
            let round_and_open = |k: &mut Kernel, b: &mut Body| -> Result<Vec<_>, BrepError> {
                let top = top_edges(k, b)?;
                ops::fillet(k, b, &top, 2.0)?;
                Ok(query::faces(k, b)?.iter().filter(|f| f.normal.is_some_and(|n| n[1] < -0.9)).map(|f| f.id).collect())
            };
            let open = round_and_open(&mut setup, &mut b)?;
            let blend = names::Step { key: [2; 32], offset: 0.0, shell: 0.0, blend: Some((&picked, 2.0, true)), vertex_bevel: None, boolean: false };
            let mut rounded = ops::copy_body(&mut naming, &b, 1)?;
            let rounded_names = [names::carry(&naming, &mut rounded, &mut extrusion, &source_names, &blend)?];
            let shell_names = |shell: &mut Body, wall| {
                let mut k = new_kernel(Modelling::Exact);
                let mut inputs = [ops::copy_body(&mut k, &b, 2)?];
                let step = names::Step { key: [3; 32], offset: 0.0, shell: wall, blend: None, vertex_bevel: None, boolean: false };
                names::carry(&k, shell, &mut inputs, &rounded_names, &step)
            };
            struct Snapshot {
                vertex_tol: Vec<u64>,
                edge_tol: Vec<u64>,
                face_tol: Vec<u64>,
                faces: Vec<String>,
                names: Vec<names::Names>,
                volume: f64,
            }

            let build = |wall: f64| -> Result<Snapshot, BrepError> {
                let mut k = new_kernel(Modelling::Exact);
                let mut shell = ops::shell(&mut k, &b, wall, &open)?;
                exact_work(&format!("smooth corners {wall} mm wall"), &k);
                let vertex_tol = sorted_tolerances(&shell, bp1::vertices(&shell, None)?, vertex::tolerance)?;
                let edge_tol = sorted_tolerances(&shell, bp1::edges(&shell, None)?, edge::tolerance)?;
                let face_tol = sorted_tolerances(&shell, bp1::faces(&shell, None)?, face::p2::tolerance)?;
                assert_eq!(vertex_tol.len(), VERTICES, "{wall} mm wall vertex count");
                assert_eq!(edge_tol.len(), EDGES, "{wall} mm wall edge count");

                let faces = query::faces(&k, &mut shell)?;
                assert_eq!(faces.len(), FACES, "{wall} mm wall face count");
                let mut kinds = std::collections::BTreeMap::new();
                for f in &faces {
                    *kinds.entry(f.kind).or_insert(0) += 1;
                }
                assert_eq!(kinds, FACE_KINDS.into_iter().collect(), "{wall} mm wall face kinds");

                let inner_radius = 4.0 - wall;
                let corner_area = (PI / 2.0) * inner_radius * STRAIGHT_HEIGHT;
                for sx in [-1.0, 1.0] {
                    for sz in [-1.0, 1.0] {
                        // The two arc walls' centroids lie on this corner's bisector, past the
                        // square of corner centres on both axes (a straight top fillet's is
                        // inside it on one). The smaller radius puts the inner centroid closer.
                        let mut arcs: Vec<_> = faces.iter().filter(|f| f.kind == "cone"
                            && sx * f.centroid[0] > RUN / 2.0 && sz * f.centroid[2] > RUN / 2.0).collect();
                        arcs.sort_by(|a, b| a.centroid[0].abs().total_cmp(&b.centroid[0].abs()));
                        let [inner, outer] = arcs.as_slice() else {
                            panic!("{wall} mm wall, corner ({sx}, {sz}) needs two arc walls, found {}", arcs.len());
                        };
                        assert!((inner.area - corner_area).abs() <= 1e-6 * corner_area,
                            "{wall} mm wall, inner corner ({sx}, {sz}) area {} mm², expected {corner_area}", inner.area);

                        // At the same UV the inward offset scales the radial vector about the
                        // corner axis by (4 - wall)/4 and preserves height. Off-centre samples
                        // distinguish a changed arc parameterization from the right shape.
                        let outer = shell.face(outer.id)?;
                        let outer_surface = outer.surface.as_ref().expect("outer corner has a surface");
                        let inner_surface = face::p2::surface(&shell, inner.id)?.expect("inner corner has a surface");
                        let (cx, cz) = (sx * RUN / 2.0, sz * RUN / 2.0);
                        for (u, v) in [(0.25, 0.75), (0.75, 0.25)] {
                            let uv = outer.uv_domain.evaluate(u, v);
                            let p = outer_surface.evaluate_point(&k, uv)?;
                            let expected = makepad_csg_brep::math::Point3::new(
                                cx + (p.x - cx) * inner_radius / 4.0, p.y,
                                cz + (p.z - cz) * inner_radius / 4.0);
                            let actual = inner_surface.evaluate_point(&k, uv)?;
                            assert!(actual.distance(expected) <= k.tolerances.zone_tol_3d,
                                "{wall} mm wall, corner ({sx}, {sz}) at UV {uv:?} gave {actual:?}, expected {expected:?}");
                        }
                    }
                }

                // Request finer quadrature than the 1e-7 relative volume assertion.
                let (volume, _) = query::volume_area(&k, &mut shell, 1e-9)?;
                let expected = solid_volume(0.0) - solid_volume(wall);
                assert!((volume - expected).abs() <= 1e-7 * expected,
                    "{wall} mm wall volume {volume} mm³, expected {expected}");
                let mut face_strings: Vec<_> = faces.iter().map(|f| format!("{} {:.6} [{:.6} {:.6} {:.6}]",
                    f.kind, f.area, f.centroid[0], f.centroid[1], f.centroid[2])).collect();
                face_strings.sort();
                let names = shell_names(&mut shell, wall)?;
                assert!(names.iter().any(|n| !n.is_empty()), "{wall} mm wall has no named faces");
                Ok(Snapshot { vertex_tol, edge_tol, face_tol, faces: face_strings, names, volume })
            };
            build(1.0)?;
            let wall = 1.9;
            let a = build(wall)?;
            let again = build(wall)?;
            assert_eq!(a.vertex_tol, again.vertex_tol, "{wall} mm wall vertex tolerances differ between builds");
            assert_eq!(a.edge_tol, again.edge_tol, "{wall} mm wall edge tolerances differ between builds");
            assert_eq!(a.face_tol, again.face_tol, "{wall} mm wall face tolerances differ between builds");
            assert_eq!(a.faces, again.faces, "{wall} mm wall face kinds, areas or centroids differ between builds");
            assert_eq!(a.names, again.names, "{wall} mm wall face names differ between builds");
            assert!((a.volume - again.volume).abs() < 1e-9 * a.volume,
                "{wall} mm wall volumes differ between builds, {} and {}", a.volume, again.volume);
            Ok::<(), BrepError>(())
        })
    }).unwrap();
    handle.join().unwrap().unwrap();
}

/// A shell holds the volume of its wall: about the wall times the area of the walls (the part's
/// area less its open faces), here within 0.75-1.25 (rounded housings measure 0.86-0.98). A
/// housing shelled just over its top round (a 1.2 mm wall on a 1 mm round) came out 10 times
/// that at 100 mm across, solid inside with its open face uncut; at 120 mm it failed in the
/// kernel's bare words, and at 100 mm with tight corners it was refused for a crossing. Each now
/// builds the right body or is refused naming the round. (Walls that fit still build: the shells
/// of the tests above.)
#[test]
fn a_shell_holds_the_volume_of_its_wall() {
    let handle = std::thread::Builder::new().stack_size(stack_size()).spawn(|| {
        guard::guarded(stack_size(), &CancelToken::new(), None, || {
            let frame = makepad_csg_brep_model::profile::Frame { origin: [0.0; 3], u: [1.0, 0.0, 0.0], v: [0.0, 0.0, -1.0] };
            // (size, corner, wall): 30 tall (+Y), its top edges rounded 1 mm; stayed solid, failed
            // bare, crossed
            for (size, corner, wall) in [(100.0, 10.0, 1.2), (120.0, 10.0, 1.2), (100.0, 4.0, 1.2)] {
                let name = format!("{size} mm, corners {corner}, a {wall} mm wall");
                let sketch = Sketch::new(vec![Shape::Rect { center: [0.0, 0.0], size: [size, size], corner, chamfer: 0.0 }]);
                let build = |k: &mut makepad_csg_brep::kernel::Kernel| -> Result<_, BrepError> {
                    let mut b = ops::extrude(k, &sketch, &frame, [0.0, 1.0, 0.0], 30.0)?;
                    let top: Vec<_> = query::edges(k, &mut b)?.into_iter().filter(|e| [e.start[1], e.end[1], e.mid[1]].iter().all(|y| (y - 30.0).abs() < 1e-6)).map(|e| e.id).collect();
                    ops::fillet(k, &mut b, &top, 1.0)?;
                    let faces = query::faces(k, &mut b)?;
                    let open: Vec<_> = faces.iter().filter(|f| f.normal.is_some_and(|n| n[1] < -0.9)).map(|f| f.id).collect();
                    let walls: f64 = faces.iter().filter(|f| !open.contains(&f.id)).map(|f| f.area).sum();
                    Ok((ops::shell(k, &b, wall, &open)?, walls))
                };
                let mut k = new_kernel(Modelling::Exact);
                let exact = build(&mut k);
                exact_work(&name, &k);
                match exact {
                    Ok((mut s, walls)) => {
                        let ratio = query::measure(&k, &mut s)?.volume / (wall * walls);
                        assert!((0.75..=1.25).contains(&ratio), "{name}: the volume of its wall, not {ratio:.2} times it");
                    }
                    Err(e) => {
                        let words = e.to_string();
                        assert!(words.contains(&format!("a wall of {wall} mm is just over the 1 mm round at [")), "{name}: refused naming the round: {words}");
                    }
                }
            }
            Ok::<(), BrepError>(())
        })
    }).unwrap();
    handle.join().unwrap().unwrap();
}

/// The full part's three-circle loft at 1/16 scale, with the box widened for a 1 mm wall.
/// This reproduces the full part's trace in both modes: four calls at `point_lies_on`
/// on face 6 of operand 0, with its trim cache Stored (Edge, Vertex, Edge, Vertex).
/// The guard asserts that Exact reaches patch 0015's read-only face point classification.
#[test]
fn a_box_less_a_three_circle_loft_shells_open_at_its_floor() {
    use makepad_csg_brep_model::profile::Frame;

    let handle = std::thread::Builder::new().stack_size(stack_size()).spawn(|| {
        guard::guarded(stack_size(), &CancelToken::new(), None, || {
            let build = |mode| -> Result<(Body, u64), BrepError> {
                let mut k = new_kernel(mode);
                let mut block = ops::make_box(&mut k, [9.40625, 3.125, 7.0])?;
                ops::place(&mut k, &mut block, [1.484375, 1.5625, 0.28125], [0.0; 3])?;
                let sections = [(-0.375, 0.25, 1.0), (1.5625, 1.71875, 0.84375), (3.5, 3.125, 0.691875)].map(|(y, x, r)| (
                    Sketch::new(vec![Shape::Circle { center: [x, 0.28125], r }]),
                    Frame { origin: [0.0, y, 0.0], u: [1.0, 0.0, 0.0], v: [0.0, 0.0, -1.0] },
                ));
                let tunnel = ops::loft(&mut k, &sections, 2)?;
                let mut cut = ops::boolean(&mut k, ops::BoolMode::Difference, block, tunnel)?;
                let floor: Vec<_> = query::faces(&k, &mut cut)?.into_iter()
                    .filter(|f| f.normal.is_some_and(|n| n[1] < -0.99)).map(|f| f.id).collect();
                assert_eq!(floor.len(), 1, "{mode:?}: one bottom face to open");
                let body = ops::shell(&mut k, &cut, 1.0, &floor)?;
                Ok((body, k.work_counters.read_only_face_point_classes()))
            };
            let (exact, exact_hits) = build(Modelling::Exact)?;
            assert!(exact_hits > 0, "the Exact build no longer reaches the read-only face point classification, so patch 0015 has no guard: find a part that reaches it, or retire the patch if upstream filled the gap (SYNC.md)");
            let (fast, fast_hits) = build(Modelling::Fast)?;
            ops::check_solid(&exact, "Exact tunnel shell")?;
            if let Err(failure) = ops::check_valid(&mut new_kernel(Modelling::Exact), &exact, "Exact tunnel shell") {
                let fast_check = ops::check_valid(&mut new_kernel(Modelling::Exact), &fast, "Fast tunnel shell");
                panic!("Exact tunnel shell Level 2: {failure}; Fast: {fast_check:?}");
            }
            let shells: usize = exact.regions().iter().filter(|(_, r)| r.is_void() == 0).map(|(_, r)| r.shells.len()).sum();
            assert_eq!(shells, 1, "one closed shell bounds the material");
            assert_eq!([exact.face_list().len(), exact.edge_list().len(), exact.vertex_list().len()], [13, 33, 22],
                "faces, edges and vertices of the open-floor tunnel shell (read-only face point classifications: Exact {exact_hits}, Fast {fast_hits})");
            // The comparison checks Fast at Level 2 and measures the Exact reference volume.
            let reference = fast_matches_exact("three-circle tunnel shell", &exact, &fast, 0.05)?;
            let volume = 146.9903;
            assert!((reference.volume - volume).abs() <= 1e-3 * volume,
                "1 mm wall volume {} mm³, allowing 0.1% for a refit of the offset loft", reference.volume);
            Ok::<(), BrepError>(())
        })
    }).unwrap();
    handle.join().unwrap().unwrap();
}

/// A vase: three circles lofted (quadratic), shelled 0.25 mm inward and open at its top. The
/// model's shell offsets as upstream's `SmApiShellBrepFull` does, convex edges extended. Without
/// that the kernel built a non-manifold body here and the shell was refused, where upstream's own
/// ops shell of the same loft builds it. That ops shell, of the same loft built again, is the
/// reference: a valid solid of the same volume.
#[test]
fn a_lofted_vase_shells_open_at_its_top_as_upstream_does() {
    use makepad_csg_brep_ops::{offset::shell, CheckLevel};
    let handle = std::thread::Builder::new().stack_size(stack_size()).spawn(|| {
        guard::guarded(stack_size(), &CancelToken::new(), None, || {
            let vase_loft = |k: &mut makepad_csg_brep::kernel::Kernel| {
                let sections = [(0.0, 4.0), (3.0, 3.75), (6.0, 3.0)].map(|(y, r)| (
                    Sketch::new(vec![Shape::Circle { center: [0.0; 2], r }]),
                    makepad_csg_brep_model::profile::Frame { origin: [0.0, y, 0.0], u: [1.0, 0.0, 0.0], v: [0.0, 0.0, -1.0] },
                ));
                ops::loft(k, &sections, 2)
            };
            let mut k = new_kernel(Modelling::Exact);
            let mut loft = vase_loft(&mut k)?;
            let top: Vec<_> = query::faces(&k, &mut loft)?.into_iter()
                .filter(|f| f.normal.is_some_and(|n| n[1] > 0.99)).map(|f| f.id).collect();
            assert_eq!(top.len(), 1, "the loft has one top cap");
            let mut vase = ops::shell(&mut k, &loft, 0.25, &top)?;
            let ours = query::measure(&k, &mut vase)?;
            assert!(ours.solid, "the vase is a solid");
            assert_eq!(ours.faces, 5, "the vase's faces: its outside and inside, its base's two sides, its rim");

            // upstream's shell of the same loft, built again: the same faces, so the same top
            let reference = makepad_csg_brep_ops::Body::from_kernel(vase_loft(&mut new_kernel(Modelling::Exact))?);
            let order = reference.to_record().expect("record the reference loft").1;
            let open = order.faces.iter().position(|f| *f == top[0]).expect("the reference loft has the same top cap");
            shell(&reference, &order, &[open], -0.25).expect("upstream's ops shell builds the vase");
            assert!(reference.check(CheckLevel::All).expect("check upstream's vase").is_valid(), "upstream's vase is valid");
            let theirs = reference.volume(1e-8).expect("measure upstream's vase");
            assert!((ours.volume - theirs).abs() <= 1e-8 * theirs, "the vase's volume: ours {} against upstream's {theirs}", ours.volume);
            Ok::<(), BrepError>(())
        })
    }).unwrap();
    handle.join().unwrap().unwrap();
}

/// A short arc and its straight chord can bound a real planar face even when the
/// entire arc is within display tolerance of the chord.
#[test]
fn thin_lens_faces_tessellate_at_the_display_chord() {
    use makepad_csg_brep::blend::fillet_overflow::distance_to_surface;
    use makepad_csg_brep::math::{Point3, Vec3};
    use makepad_csg_brep::topology::brep::{p1::faces, p3::brep_copy};
    use std::collections::{HashMap, HashSet};

    type Operands = fn(&mut Kernel) -> Result<(Body, Body), BrepError>;

    fn rounded_corner(k: &mut Kernel) -> Result<(Body, Body), BrepError> {
        let mut stock = ops::make_box(k, [8.0; 3])?;
        let edges = query::edges(k, &mut stock)?.into_iter().map(|e| e.id).collect::<Vec<_>>();
        ops::fillet(k, &mut stock, &edges, 2.0)?;
        let q = std::f64::consts::FRAC_1_SQRT_2;
        let along = Vec3::new(q, -q, 0.0);
        let across = Vec3::new(q, q, 0.0);
        let height = 99.325_240_096_431_43_f64 - 98.0;
        let offset = (4.0 - height * height - 0.3 * 0.3).sqrt();
        let midpoint = Vec3::new(2.0, 2.0, 2.0) + across * offset + Vec3::Z * height;
        let center = midpoint + across * (-0.075) + Vec3::Z * 0.5;
        let mut cutter = ops::make_box(k, [4.0, 0.15, 1.0])?;
        ops::place_frame(k, &mut cutter, center.to_array(), along.to_array(), across.to_array())?;
        Ok((stock, cutter))
    }

    // The long edge of the cutter follows the secant from lo to hi.
    fn secant_cutter(k: &mut Kernel, origin: Vec3, dir: Vec3, lo: f64, hi: f64, depth: f64) -> Result<Body, BrepError> {
        let along = dir / dir.length();
        let side = Vec3::new(-dir.z, 0.0, dir.x);
        let across = side / side.length();
        let center = origin + dir * (0.5 * (lo + hi)) + across + along.cross(across) * (0.5 * depth);
        let mut cutter = ops::make_box(k, [(hi - lo) * dir.length(), 2.0, depth.abs()])?;
        ops::place_frame(k, &mut cutter, center.to_array(), along.to_array(), across.to_array())?;
        Ok(cutter)
    }

    fn shallow_cylinder(k: &mut Kernel) -> Result<(Body, Body), BrepError> {
        let (sin, cos) = 67.5_f64.to_radians().sin_cos();
        let radial = Vec3::new(cos, 0.0, -sin);
        let tangent = Vec3::new(-sin, 0.0, -cos);
        let dir = radial * 1e-5 + tangent * 0.01 + Vec3::Y;
        let stock = ops::make_cylinder(k, 500.0, 2000.0)?;
        Ok((stock, secant_cutter(k, radial * 500.0, dir, -500.0, 250.0, 3.0)?))
    }

    fn unit_cylinder(k: &mut Kernel) -> Result<(Body, Body), BrepError> {
        let stock = ops::make_cylinder(k, 1.0, 1.0)?;
        let boundary = -(1.0 - 2e-3 / 22.0);
        let mut cutter = ops::make_box(k, [2.0, 0.25, 0.15])?;
        ops::place(k, &mut cutter, [0.0, 0.125, boundary - 0.075], [0.0; 3])?;
        Ok((stock, cutter))
    }

    fn torus_cap(k: &mut Kernel) -> Result<(Body, Body), BrepError> {
        let origin = Vec3::new(82.388_988_497_226_59, 10.000_04, -82.388_988_497_226_59);
        let dir = Vec3::new(-0.850_300_871_283_819_5, -0.049_801_099_552_871_67, 0.523_935_376_527_776_1);
        let stock = ops::make_torus(k, 30.0, 5.0)?;
        Ok((stock, secant_cutter(k, origin, dir, 99.0, 105.0, -2.0)?))
    }

    fn check(name: &str, operands: Operands, mode: Modelling, lens: &[u32]) -> Result<(), BrepError> {
        let mut k = new_kernel(mode);
        let (stock, cutter) = operands(&mut k)?;
        let input = ops::boolean(&mut k, ops::BoolMode::Difference, stock, cutter)?;
        let mut read = new_kernel(Modelling::Exact);
        let mut body = brep_copy(&mut read, &input)?;
        let tess = tessellate(&read, &mut body, &TessOptions { chord: 0.05, ..TessOptions::default() })
            .unwrap_or_else(|e| panic!("{name} {mode:?} at the display chord: {e}"));
        let mesh = &tess.mesh;
        assert_eq!(tess.chord, 0.05, "{name} {mode:?} must use the display chord");
        assert_eq!(tess.tri_face.len(), mesh.triangle_count(), "{name} {mode:?} must name every triangle's face");
        let drawn: HashSet<_> = tess.tri_face.iter().copied().collect();
        for face in faces(&body, None)? {
            assert!(drawn.contains(&face.index()), "{name} {mode:?} face {} has no triangles", face.index());
        }
        assert_eq!(mesh.corner_normals.len(), 3 * mesh.triangle_count(), "{name} {mode:?} must have a normal at every corner");
        assert!(mesh.corner_normals.iter().all(|n| n.is_finite()), "{name} {mode:?} has a non-finite corner normal");
        assert!(mesh.triangles.iter().flatten().all(|&i| mesh.vertices[i as usize].is_finite()),
            "{name} {mode:?} has a non-finite triangle corner");
        let mut edges = HashMap::<(u32, u32), [usize; 2]>::new();
        for &[a, b, c] in &mesh.triangles {
            for (i, j) in [(a, b), (b, c), (c, a)] {
                edges.entry((i.min(j), i.max(j))).or_default()[usize::from(i > j)] += 1;
            }
        }
        for (edge, uses) in edges {
            assert_eq!(uses, [1, 1], "{name} {mode:?} mesh edge {edge:?} must occur once in each direction");
        }
        // A body's whole count rests on the platform's sampling of its large faces; a lens face's
        // count rests only on the split: one arc segment and one line segment each halved.
        for &f in lens {
            let tris: Vec<_> = tess.tri_face.iter().zip(&mesh.triangles).filter(|(g, _)| **g == f).map(|(_, t)| *t).collect();
            assert_eq!(tris.len(), 2, "{name} {mode:?} lens face {f} triangles");
            for t in tris {
                let [a, b, c] = t.map(|i| mesh.vertices[i as usize]);
                let at = |w: [f64; 3]| Point3::new(w[0] * a.x + w[1] * b.x + w[2] * c.x,
                    w[0] * a.y + w[1] * b.y + w[2] * c.y, w[0] * a.z + w[1] * b.z + w[2] * c.z);
                // A flat triangle strays furthest from the surface between its corners.
                let third = 1.0 / 3.0;
                for w in [[third; 3], [0.5, 0.5, 0.0], [0.0, 0.5, 0.5], [0.5, 0.0, 0.5]] {
                    let gap = distance_to_surface(&read, &body, FaceId::from_index(f), at(w))?;
                    assert!(gap <= tess.chord, "{name} {mode:?} lens face {f} triangle {t:?} is {gap} mm off its surface at {w:?}");
                }
            }
        }
        eprintln!("{name} {mode:?} display mesh: {} triangles", mesh.triangle_count());
        Ok(())
    }

    // Each body's lens faces: the faces T0 found with no triangles at this chord.
    let cases: [(&str, Operands, &[u32]); 4] = [
        ("rounded corner", rounded_corner, &[28]), ("radius-500 shallow cut", shallow_cylinder, &[3, 5]),
        ("unit-cylinder secant", unit_cylinder, &[4, 5]), ("torus-crown cap", torus_cap, &[2]),
    ];
    let mut jobs = Vec::new();
    for mode in [Modelling::Exact, Modelling::Fast] {
        for (name, operands, lens) in cases {
            jobs.push((name, operands, mode, lens));
        }
    }
    // Each independent build needs a guarded kernel stack. Use the core budget for the test process.
    let group_size = jobs.len().div_ceil(makepad_cpu_budget::cores() as usize);
    std::thread::scope(|scope| {
        for group in jobs.chunks(group_size) {
            std::thread::Builder::new().stack_size(stack_size()).spawn_scoped(scope, move || {
                guard::guarded(stack_size(), &CancelToken::new(), None, || {
                    for &(name, operands, mode, lens) in group {
                        check(name, operands, mode, lens)?;
                    }
                    Ok(())
                }).unwrap();
            }).unwrap();
        }
    });
}
