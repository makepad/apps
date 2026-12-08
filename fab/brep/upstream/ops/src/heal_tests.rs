
    use super::heal_tolerance_defects;
    use crate::{Body, Order};
    use solidcore::geom::axis2_placement::Axis2Placement;
    use solidcore::primitive::api_primitives::create_box;
    use solidcore::topology::edgeuse::p1 as eu1;
    use solidcore::{Kernel, Point3, Vec3};

    #[test]
    fn missing_trim_on_unrelated_edge_does_not_reject_heal_as_grown_tolerance() {
        let mut k = Kernel::default();
        let mut b = create_box(&mut k, Point3::ZERO, 10.0, 10.0, 10.0).unwrap();
        let e0 = b.edge_list()[0];
        let eu0 = b.edge(e0).unwrap().edgeuses[0];
        eu1::delete_uv_trim_curve(&mut b, eu0).unwrap();
        let shift = Axis2Placement::new(
            Point3::new(2.0e-5, 2.0e-5, 2.0e-5),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
        );
        b.edge_mut(e0)
            .unwrap()
            .curve
            .as_mut()
            .unwrap()
            .transform(&k, &shift, None)
            .unwrap();
        b.edge_mut(e0).unwrap().tolerance = 1e-6;
        let order = Order {
            faces: b.face_list().to_vec(),
            edges: b.edge_list().to_vec(),
            vertices: b.vertex_list().to_vec(),
            split_edges: 0,
        };
        let body = Body::new(b);
        let (healed, report) = heal_tolerance_defects(&body, &order).unwrap();
        assert!(healed.is_none());
        assert_eq!(
            report.why_not.as_deref(),
            Some("nothing the heal takes could be proved")
        );
    }

    #[test]
    fn missing_trim_with_accepted_squeeze_checks_post_finish_and_to_record_tolerances() {
        use solidcore::topology::brep::p3::edit_brep;
        use solidcore::topology::brep::p9::{
            issue_curve_identity, make_vertex_split_edge_with_curve_identity, CurveIdentity,
        };
        use solidcore::topology::edge;

        let make_fixture = |shift_untouched: bool| {
            let mut k = Kernel::default();
            let mut b = create_box(&mut k, Point3::ZERO, 10.0, 10.0, 10.0).unwrap();
            let e_split = b.edge_list()[0];
            let ivl = edge::interval(&b, e_split).unwrap();
            let split_p = ivl.min() + 1.0e-5 * (ivl.max() - ivl.min());
            edit_brep(&mut k, &mut b, |k, b, scope| {
                let out = make_vertex_split_edge_with_curve_identity(
                    k,
                    b,
                    e_split,
                    split_p,
                    scope.env,
                    CurveIdentity::Actual(&issue_curve_identity),
                )?;
                assert!(out.split);
                Ok(())
            })
            .unwrap();
            // Pick an unrelated edge on the box (disjoint vertices from `e_split`).
            let (sv0, sv1) = edge::start_end_vertices(&b, e_split).unwrap();
            let e_untouched = b
                .edge_list()
                .iter()
                .copied()
                .find(|&e| {
                    edge::start_end_vertices(&b, e)
                        .is_ok_and(|(a, c)| a != sv0 && a != sv1 && c != sv0 && c != sv1)
                })
                .unwrap();
            let (uv0, uv1) = edge::start_end_vertices(&b, e_untouched).unwrap();
            for &e in &b.edge_list().to_vec() {
                b.edge_mut(e).unwrap().tolerance = if e == e_untouched { 1e-5 } else { 5e-4 };
            }
            for &v in &b.vertex_list().to_vec() {
                let tol = if Some(v) == uv0 || Some(v) == uv1 {
                    1e-5
                } else {
                    5e-4
                };
                b.vertex_mut(v).unwrap().tolerance = tol;
            }
            let eu_untouched = b.edge(e_untouched).unwrap().edgeuses[0];
            eu1::delete_uv_trim_curve(&mut b, eu_untouched).unwrap();
            if shift_untouched {
                let shift = Axis2Placement::new(
                    Point3::new(2.0e-4, 2.0e-4, 2.0e-4),
                    Vec3::new(1.0, 0.0, 0.0),
                    Vec3::new(0.0, 1.0, 0.0),
                );
                b.edge_mut(e_untouched)
                    .unwrap()
                    .curve
                    .as_mut()
                    .unwrap()
                    .transform(&k, &shift, None)
                    .unwrap();
            }
            let order = Order {
                faces: b.face_list().to_vec(),
                edges: b.edge_list().to_vec(),
                vertices: b.vertex_list().to_vec(),
                split_edges: 0,
            };
            let orig_edge_tols: Vec<(solidcore::topology::EdgeId, f64)> = b
                .edge_list()
                .iter()
                .map(|&e| (e, b.edge(e).unwrap().tolerance))
                .collect();
            let orig_vertex_tols: Vec<(solidcore::topology::VertexId, f64)> = b
                .vertex_list()
                .iter()
                .map(|&v| (v, b.vertex(v).unwrap().tolerance))
                .collect();
            (Body::new(b), order, orig_edge_tols, orig_vertex_tols)
        };

        // 1. Untouched edge with missing exact trim: squeeze + trim rebuild succeeds without growth.
        let (body_ok, order_ok, orig_et, orig_vt) = make_fixture(false);
        let max_et = orig_et.iter().map(|(_, t)| *t).fold(0.0_f64, f64::max);
        let max_vt = orig_vt.iter().map(|(_, t)| *t).fold(0.0_f64, f64::max);
        let (healed_ok, rep_ok) = heal_tolerance_defects(&body_ok, &order_ok).unwrap();
        let healed_ok = healed_ok.expect("squeeze with exact missing trim should be kept");
        assert!(rep_ok.kept && rep_ok.squeezed_edges >= 1, "{rep_ok:?}");
        {
            let g = healed_ok.body.lock();
            for &e in g.edge_list() {
                assert!(g.edge(e).unwrap().tolerance <= max_et);
            }
            for &v in g.vertex_list() {
                assert!(g.vertex(v).unwrap().tolerance <= max_vt);
            }
        }
        let (before_rec, _) = body_ok.to_record().unwrap();
        let max_rec_et = before_rec
            .edges
            .iter()
            .map(|e| e.tolerance)
            .fold(0.0_f64, f64::max);
        let max_rec_vt = before_rec
            .vertices
            .iter()
            .map(|v| v.tolerance)
            .fold(0.0_f64, f64::max);
        for e in &healed_ok.record.edges {
            assert!(e.tolerance <= max_rec_et);
        }
        for v in &healed_ok.record.vertices {
            assert!(v.tolerance <= max_rec_vt);
        }

        // 2. Untouched edge shifted off face + missing trim: finish raises tolerance -> refused!
        let (body_bad, order_bad, _, _) = make_fixture(true);
        let (healed_bad, rep_bad) = heal_tolerance_defects(&body_bad, &order_bad).unwrap();
        assert!(healed_bad.is_none(), "{rep_bad:?}");
        assert!(
            rep_bad
                .why_not
                .as_deref()
                .is_some_and(|w| w.contains("would grow")),
            "expected post-finish growth refusal, got: {:?}",
            rep_bad.why_not
        );
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
