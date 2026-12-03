    use super::*;
    use makepad_csg_brep_model::{new_kernel, query, step::import_step, CancelToken};
    use makepad_csg_graph::StepSchema;

    const HEAD: &str = "use mod.model.*\nuse mod.fab.*\nlet m = mod.model\n\n";

    fn built(body: &str) -> (Evaluator, Compiled, Evaluated) {
        let model = crate::FabModel::with_script("test", "t.cad.splash", &format!("{HEAD}{body}"));
        let mut e = Evaluator::new(fab_plate::machine::Machine::dual_nozzle_350(), crate::Modelling::Exact);
        let (c, ev) = model.evaluate(&mut e, None).unwrap_or_else(|f| panic!("{f}"));
        (e, c, ev)
    }

    /// A plate with an exact part and a distance-field part exports the exact one and lists
    /// the other as skipped; in the plate frame the exact body reads back where the plate laid
    /// it out. A selection or a plate with no exact part is refused with what to do.
    #[test]
    fn step_export_reports_skipped_mesh_parts() {
        let (mut e, c, ev) = built(
            "let block = m.brep.box({size: [13mm 7mm 9mm] at: [0 3.5mm 0]})\nobject(block)\n\
             let blob = m.sdf({bounds: [[-9mm, 0, -9mm], [9mm, 17mm, 9mm]] field: fn(p) { return sdf_sphere(p - vec3(0, 8mm, 0), 6mm) }})\nobject(blob)\n",
        );
        assert_eq!(ev.plate.parts.len(), 2, "both objects are on the plate");
        let block = ev.plate.parts.iter().position(|p| p.object.ends_with("block")).expect("the exact part");
        let blob = ev.plate.parts[1 - block].object.clone();
        assert_eq!((ev.engine(block), ev.engine(1 - block)), (Engine::Exact, Engine::Field));

        let model = e.export_step(&c, &ev, None, ExportFrame::Model, StepSchema::Ap214, "mixed.step", None).unwrap_or_else(|m| panic!("{m}"));
        assert_eq!(model.exported_parts, [ev.plate.parts[block].object.clone()], "the exact part is written");
        assert_eq!(model.skipped_non_brep, [blob.clone()], "the field part is listed, not faceted");
        assert!(model.text.contains("FILE_SCHEMA(('AUTOMOTIVE_DESIGN { 1 0 10303 214 1 1 1 1 }'));") && model.text.matches("MANIFOLD_SOLID_BREP(").count() == 1, "one exact solid, in the schema asked");
        assert!(model.text.contains("COLOUR_RGB("), "the part's colour is written");

        // The plate frame: the body under its occurrence is the plate's part.
        let plate = e.export_step(&c, &ev, Some("block"), ExportFrame::Plate, StepSchema::Ap242, "plate.step", None).unwrap_or_else(|m| panic!("{m}"));
        assert!(plate.skipped_non_brep.is_empty(), "a selection skips nothing it did not select");
        let kernel = new_kernel(crate::Modelling::Exact);
        let bounds_of = |text: &str| {
            let mut import = import_step(text, &CancelToken::new()).unwrap_or_else(|e| panic!("the export reads back: {e}"));
            assert!(import.failures.is_empty() && import.bodies.len() == 1, "one body reads back: {:?}", import.failures);
            let (body, placement) = &mut import.bodies[0];
            let (min, max) = query::bounds(&kernel, body).unwrap();
            let m = placement.transform;
            let mut b = Bounds::EMPTY;
            for i in 0..8 {
                let p = [if i & 1 == 0 { min[0] } else { max[0] }, if i & 2 == 0 { min[1] } else { max[1] }, if i & 4 == 0 { min[2] } else { max[2] }];
                b.add_point(std::array::from_fn(|d| m[0][d] * p[0] + m[1][d] * p[1] + m[2][d] * p[2] + m[3][d]));
            }
            b
        };
        let (read, want) = (bounds_of(&plate.text), ev.plate.parts[block].mesh.bounds());
        for d in 0..3 {
            assert!((read.min[d] - want.min[d]).abs() < 1e-6 && (read.max[d] - want.max[d]).abs() < 1e-6, "the plate frame's box {read:?} for the part's {want:?}");
        }
        assert!(want.min[2].abs() < 1e-6 && (want.size()[2] - 7.0).abs() < 1e-6, "the part lies on the bed, its model Y up the printer's Z: {want:?}");
        // The model frame keeps the script's: Y up, the box from 0 to 7 mm.
        let read = bounds_of(&model.text);
        assert!(read.min[1].abs() < 1e-6 && (read.max[1] - 7.0).abs() < 1e-6 && (read.size()[0] - 13.0).abs() < 1e-6, "the model frame's box: {read:?}");

        let refused = e.export_step(&c, &ev, Some("blob"), ExportFrame::Model, StepSchema::Ap242, "blob.step", None).unwrap_err();
        assert!(refused.contains(&blob) && refused.contains("m.brep") && refused.contains("stl"), "a field part alone says what to do: {refused}");
        let unknown = e.export_step(&c, &ev, Some("nope"), ExportFrame::Model, StepSchema::Ap242, "nope.step", None).unwrap_err();
        assert!(unknown.contains("'nope'") && unknown.contains(&blob), "an unknown part lists the plate's: {unknown}");

        // A plate of meshes only.
        let (mut e, c, ev) = built("let ball = m.sphere({radius: 5mm at: [0 5mm 0]})\nobject(ball)\n");
        assert_eq!(ev.engine(0), Engine::Mesh);
        let refused = e.export_step(&c, &ev, None, ExportFrame::Plate, StepSchema::Ap242, "ball.step", None).unwrap_err();
        assert!(refused.contains(&ev.plate.parts[0].object) && refused.contains("m.brep") && refused.contains("3mf"), "a mesh plate says what to do: {refused}");
    }
