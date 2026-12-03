    use super::*;
    use fab::api::{MeasureAction, MeasureKind, Units};
    use fab::tools::measure;
    use fab_model::{project, Change, FabModel, HistoryAction};

    #[test]
    fn fit_job_seats_the_lid_on_the_clicked_plate_planes() {
        use fab_model::params::{xf_dir, xf_point};
        use makepad_csg_mech::geom::{len, scale, sub};
        use std::sync::mpsc::channel;

        let _owner = crate::cx_owned();
        let (answered, replies) = channel();
        let mut cx = Cx::new(Box::new(move |_, event| {
            if let Event::Actions(actions) = event {
                for action in actions {
                    if let Some(HostAction::Fit { id, result }) = action.downcast_ref::<HostAction>() {
                        answered.send((*id, result.clone())).unwrap();
                    }
                }
            }
        }));
        let mut host = ModelHost::start_in(&cx, false, &crate::dirs::FabDirs::system());
        let (built, plate) = channel();
        let (resume, wait) = channel();
        host.strand.submit(Class::Interactive, Ticket::none(), move |state| {
            let session = state.session.as_mut().expect("the host should own the fixture session");
            let source = r#"use mod.model.*
use mod.fab.*
let m = mod.model
let outer = m.box({size: [20mm 10mm 14mm] at: [0 5mm 0]})
let cavity = m.box({size: [17.6mm 10mm 11.6mm] at: [0 6.2mm 0]})
let tray = m.subtract(outer, cavity)
let plate = m.box({size: [20mm 2mm 14mm] at: [30mm 1mm 0]})
let lip_outer = m.box({size: [17.2mm 3mm 11.2mm] at: [30mm 2.5mm 0]})
let lip_inner = m.box({size: [14.8mm 5mm 8.8mm] at: [30mm 2.5mm 0]})
let lip = m.subtract(lip_outer, lip_inner)
let lid = m.union(plate, lip)
let peg = m.cylinder({radius: 2mm height: 2mm segments: 12 at: [50mm 1mm 0]})
let block = m.sdf({
    bounds: [[59.375mm, -0.125mm, -0.625mm], [60.625mm, 1.125mm, 0.625mm]]
    cell: 0.25mm
    field: fn(p) { return sdf_box(p - vec3(60mm, 0.5mm, 0), vec3(1mm, 1mm, 1mm)) }
})
object(tray)
object(lid)
object(peg, name: "Locating pin")
object(block)
"#;
            session.model = FabModel::with_script("Case", "case.cad.splash", source);
            built.send(session.rebuild()).unwrap();
            // Both initial requests are queued before the strand can take either.
            let _ = wait.recv();
        }).detach();
        let ev = plate.recv().expect("the fixture build should answer").expect("the tray, lid, peg and field box should build");
        let frame = |part: &str| {
            let i = ev.plate.placed_parts().position(|p| p.object == part).expect("the fixture part should be placed");
            ev.placed_frame(i).expect("the fixture part should have a model-to-plate frame")
        };
        let pick = |part: &str, point, normal| FitPick {
            element: fab::model::ElementId(0), part: part.into(), point: xf_point(frame(part), point), normal: xf_dir(frame(part), normal),
        };
        let rim = pick("case/tray", [9.4, 10.0, 0.0], [0.0, 1.0, 0.0]);
        let lid = pick("case/lid", [30.0, 2.0, 6.5], [0.0, 1.0, 0.0]);
        let mut receive = |host: &ModelHost, id| {
            let (done, fence) = channel();
            host.strand.submit(Class::Interactive, Ticket::none(), move |_| done.send(()).unwrap()).detach();
            fence.recv().expect("the model strand should finish the fit");
            cx.handle_action_receiver();
            let (got, result) = replies.try_recv().expect("a finished fit should post its answer");
            assert_eq!(got, id, "only the newest queued fit should run and answer with its reserved id");
            result
        };
        host.fit(rim.clone(), rim.clone(), 0.0);
        let id = host.fit(rim.clone(), lid.clone(), 0.0);
        resume.send(()).expect("the fixture strand should resume with both requests queued");
        let fitted = receive(&host, id).expect("the lid should fit from its two plate picks");
        let mut ask = |a, b, turn| {
            let id = host.fit(a, b, turn);
            receive(&host, id)
        };
        assert!(fitted.seat && fitted.overlap_mm3 == 0.0 && fitted.overlap_bounds.is_none(), "the lid should seat with no interference");
        assert_eq!(fitted.part_b, "case/lid", "the fitted copy should belong to the lid");
        let small = fitted.smallest.and_then(|i| fitted.gaps[i]).expect("the seated lip should identify its smallest side");
        for (i, gap) in fitted.gaps.iter().enumerate() {
            let gap = gap.expect("the rectangular lip should have witnesses on all four sides");
            let model_dir = [[1.0, 0.0, 0.0], [-1.0, 0.0, 0.0], [0.0, 0.0, 1.0], [0.0, 0.0, -1.0]][i];
            let plate_dir = xf_dir(frame("case/tray"), model_dir);
            assert!((gap.distance_mm - 0.2).abs() < 0.01, "side {i} should have a 0.20 mm gap, got {gap:?}");
            assert!(len(sub(gap.direction, plate_dir)) < 1e-6 && len(sub(sub(gap.to, gap.from), scale(plate_dir, gap.distance_mm))) < 1e-6,
                "side {i}'s plate witnesses should span its labelled gap in the seating face's side direction");
            assert!(small.distance_mm <= gap.distance_mm, "the highlighted side should have the smallest gap");
        }
        let corner = xf_point(frame("case/lid"), [40.0, 2.0, 7.0]);
        let expected = xf_point(frame("case/tray"), [10.0, 10.0, -7.0]);
        assert!(len(sub(xf_point(&fitted.ghost, corner), expected)) < 1e-6, "the placed lid's underside corner should land on the corresponding rim corner");

        {
            let mesh = fitted.ghost_mesh.lock().unwrap();
            let mesh = mesh.as_ref().expect("the view needs a prepared ghost mesh");
            assert!(mesh.indices.iter().any(|&i| {
                let p = mesh.position(i);
                len(sub([p.x, p.y, p.z].map(|m| m as f64 * 1000.0), expected)) < 1e-4
            }), "the ghost the pass draws must include the fitted corner in plate metres");
        }

        let turned = ask(rim.clone(), lid.clone(), 90.0).expect("the crosswise fit should report its interference");
        assert_eq!(turned.turn, 90.0, "the result should identify the quarter turn");
        assert!(!turned.seat && (turned.overlap_mm3 - 11.52).abs() < 0.01, "the crosswise lid should overlap by 11.52 mm³, got {}", turned.overlap_mm3);
        let bounds = turned.overlap_bounds.expect("the crossing walls should have interference bounds on the plate");
        let crossing = xf_point(frame("case/tray"), [5.0, 9.0, 6.4]);
        assert!((0..3).all(|k| bounds.iter().any(|p| p[k] < crossing[k]) && bounds.iter().any(|p| p[k] > crossing[k])),
            "the plate-space interference bounds should enclose the crossing of the lip and tray walls");
        let same = ask(rim.clone(), rim, 0.0).expect_err("the second pick on the tray should be refused");
        assert!(same.contains("two different parts"), "the refusal should explain how to choose the second part: {same}");

        let edge = [9.999, 10.0, 0.0];
        let edge_rim = ask(pick("case/tray", edge, [0.0, 1.0, 0.0]), lid.clone(), 0.0).expect("the rim plane should seed the rim beside the edge");
        assert!(edge_rim.seat && edge_rim.overlap_mm3 == 0.0 && len(sub(xf_point(&edge_rim.ghost, corner), expected)) < 1e-6,
            "clicking near the rim edge should give the same clean seat and fitted corner as clicking inside the rim");
        for (i, gap) in edge_rim.gaps.iter().enumerate() {
            assert!(gap.is_some_and(|g| (g.distance_mm - 0.2).abs() < 0.01), "edge pick should preserve the 0.20 mm gap on side {i}");
        }
        let wall = ask(pick("case/tray", edge, [1.0, 0.0, 0.0]), lid.clone(), 0.0).expect("the wall plane at the same point should seed the outer wall");
        let underside = xf_point(frame("case/lid"), [30.0, 2.0, 0.0]);
        let wall_center = xf_point(frame("case/tray"), [10.0, 5.0, 0.0]);
        assert!(len(sub(xf_point(&wall.ghost, underside), wall_center)) < 1e-6, "the wall pick should place the lid's underside centre on the outer wall");

        // At the cylinder's outermost generator its true tangent plane contains neither neighbouring facet.
        let peg = pick("case/peg", [52.0, 1.0, 0.0], [1.0, 0.0, 0.0]);
        let curved = ask(peg, lid, 0.0).expect_err("the cylinder's curved side should refuse a flat seat");
        assert_eq!(curved, "Measure Fit seats flat faces: the surface picked on Locating pin is curved", "the curved-seat refusal should use the displayed part name");

        // The bounds extend half a cell beyond each face. The box's analytic +Y face is
        // at centre Y + half the height = 1 mm, halfway between adjacent grid planes.
        let block = pick("case/block", [60.0625, 1.0, -0.03125], [0.0, 1.0, 0.0]);
        let i = ev.plate.placed_parts().position(|p| p.object == block.part).expect("the field box should be on the plate");
        assert!(!ev.view.meshes, "the fixture must draw field parts from their distance fields");
        let distance = ev.placed_field(i).and_then(|f| f.on_plate()).expect("the box must have a distance field on the plate");
        let [x, y, z] = block.point;
        assert!(distance(x, y, z).abs() < 1e-6, "the analytic pick must lie on the drawn field's zero surface");
        let lid_outer_face = pick("case/lid", [30.0, 0.0, 0.0], [0.0, -1.0, 0.0]);
        let seating = "a field box clicked on its analytic face must seat; if the seed misses, it needs the part's mesher cell as its reach";
        let field_fit = ask(lid_outer_face, block, 0.0).expect(seating);
        assert!(field_fit.seat, "{seating}");
        assert_eq!(field_fit.overlap_mm3, 0.0, "the seated field box must have zero overlap with the lid");
    }

    #[test]
    fn measurement_points_and_kinds_round_trip_in_plate_millimetres() {
        let cases = [
            (MeasureKind::Distance, vec![[10.0, -20.0, 5.0], [40.0, 20.0, 5.0]]),
            (MeasureKind::Area, vec![[0.0, 0.0, 2.0], [30.0, 0.0, 2.0], [30.0, 40.0, 2.0], [0.0, 40.0, 2.0]]),
            (MeasureKind::Angle, vec![[10.0, 0.0, 0.0], [0.0; 3], [0.0, 20.0, 0.0]]),
            (MeasureKind::EdgeLength, vec![[10.0, 20.0, 0.0], [10.0, 20.0, 30.0], [50.0, 20.0, 30.0]]),
            (MeasureKind::Radius, vec![[10.0, 0.0, 7.0], [0.0, 10.0, 7.0], [-10.0, 0.0, 7.0], [0.0, -10.0, 7.0]]),
        ];
        for (kind, points) in cases {
            let saved = project::Measure { name: Some("Dimension".into()), kind: measure::kind_name(kind).into(), points };
            let shown = measurement_from_model(&saved);
            assert_eq!(shown.kind, kind);
            assert!(shown.value.is_finite());
            assert_eq!(shown.name, saved.name);
            for (point, mm) in shown.points.iter().zip(&saved.points) {
                for (metres, mm) in measure::position(*point).iter().zip(mm) {
                    assert!((metres * 1000.0 - mm).abs() < 0.0001);
                }
            }
            let back = measurement_to_model(&shown);
            assert_eq!(back.kind, saved.kind);
            assert_eq!(back.name, saved.name);
            assert_eq!(back.points.len(), saved.points.len());
            for (got, expected) in back.points.iter().flatten().zip(saved.points.iter().flatten()) {
                assert!((got - expected).abs() < 0.0001);
            }
            let again = measurement_from_model(&back);
            assert!((again.value - shown.value).abs() < 1e-6);
            assert_eq!(again.label, shown.label);
        }
    }

    #[test]
    fn face_rulers_preserve_parallel_gap_and_nonparallel_angle() {
        for second in [vec3(0.0, 0.0, 1.0), vec3(1.0, 0.0, 0.0)] {
            let m = measure::commit_with_normals(MeasureKind::FaceDistance,
                vec![vec3(0.03, 0.02, 0.005), vec3(0.07, 0.04, 0.025)],
                vec![vec3(0.0, 0.0, 1.0), second], &Units::millimeters()).unwrap();
            let saved = measurement_to_model(&m);
            assert_eq!(saved.kind, "face_distance");
            assert_eq!(saved.points.len(), 4);
            let loaded = measurement_from_model(&saved);
            assert_eq!(loaded.points, m.points);
            assert_eq!(loaded.normals, m.normals);
            assert_eq!(loaded.label, m.label);
            assert!((loaded.value - m.value).abs() < 1e-6);
            assert_eq!(loaded.gap.unwrap().parallel, m.gap.unwrap().parallel);
        }
    }

    #[test]
    fn measurement_delete_action_is_undoable_and_rename_keeps_points() {
        let mut model = FabModel::new("measurements");
        let mut eval = fab_model::eval::Evaluator::new(Machine::dual_nozzle_350(), fab_model::Modelling::Exact);
        let saved = project::Measure { name: None, kind: "distance".into(), points: vec![[0.0; 3], [30.0, 40.0, 0.0]] };
        model.apply(&mut eval, "add", model.head(), &[Change::MeasureAdd { measure: saved.clone() }], None).unwrap();
        let rename = measurement_action(&MeasureAction::Rename(0, "Width".into())).unwrap();
        model.apply(&mut eval, "rename", model.head(), &[rename], None).unwrap();
        assert_eq!(model.project().measures[0].points, saved.points);
        assert_eq!(model.project().measures[0].name.as_deref(), Some("Width"));
        let change = measurement_action(&MeasureAction::Delete(0)).unwrap();
        assert!(matches!(change, Change::MeasureRemove { index: 0 }));
        model.apply(&mut eval, "remove", model.head(), &[change], None).unwrap();
        assert!(model.project().measures.is_empty());
        model.history(&mut eval, model.head(), HistoryAction::Undo, None).unwrap();
        assert_eq!(model.project().measures.len(), 1);
        let shown = measurement_from_model(&model.project().measures[0]);
        assert!((shown.value - 0.05).abs() < 1e-6);
        assert!(measurement_action(&MeasureAction::Select(0)).is_none());
        assert_eq!(project::parse(&model.project_text()).unwrap().measures, model.project().measures);
    }

    #[test]
    fn incomplete_or_unknown_rulers_keep_their_model_indices() {
        let saved = project::Measure { name: Some("Pending".into()), kind: "future_kind".into(), points: Vec::new() };
        let shown = measurement_from_model(&saved);
        assert_eq!(shown.name, saved.name);
        assert!(!shown.value.is_finite());
        assert!(shown.label.contains("future_kind"));
    }
