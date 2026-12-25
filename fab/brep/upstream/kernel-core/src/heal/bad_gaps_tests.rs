
    use super::*;
    use crate::topology::brep::p3::edit_brep;
    use crate::topology::brep::validation::{check_brep, CheckLevel};

    #[test]
    fn global_width_pass_tightens_a_body_wider_than_its_thin_faces() {
        let height = 0.001;
        let mut k = Kernel::default();
        let mut b =
            crate::primitive::api_primitives::create_box(&mut k, Point3::ZERO, 10.0, 10.0, height)
                .unwrap();
        let wide = 0.00105;
        b.set_tolerance(wide);
        for f in b.face_list().to_vec() {
            face::p3::set_tolerance(&mut b, f, wide, false, false).unwrap();
        }
        for e in b.edge_list().to_vec() {
            edge::set_tolerance(&mut b, e, wide, false, true).unwrap();
            assert!(trims_cover_faces(&b, e).unwrap());
        }
        let failures = |k: &mut Kernel, b: &Brep| {
            b.face_list()
                .iter()
                .filter(|&&f| fails_spacing_tests(k, b, f).unwrap())
                .count()
        };
        assert_eq!(failures(&mut k, &b), 4);
        // No local candidates. Only the global spacing pass can lower the widths.
        let result = tighten_wide_tolerances(&mut k, &mut b, []).unwrap();
        assert!(result.body);
        assert_eq!(result.edges, 12);
        assert!(b.tolerance() < height);
        assert_eq!(failures(&mut k, &b), 0);
    }

    #[test]
    fn edge_width_reuses_the_proved_trim_bound_on_both_box_faces() {
        let mut k = Kernel::default();
        let mut b =
            crate::primitive::api_primitives::create_box(&mut k, Point3::ZERO, 10.0, 10.0, 10.0)
                .unwrap();
        for e in b.edge_list().to_vec() {
            assert_eq!(edge::faces(&b, e, None).unwrap().len(), 2);
            assert!(trims_cover_faces(&b, e).unwrap());
            let limit = 0.01;
            let (needed, _) = geometric_needs(&k, &mut b, e, limit).unwrap().unwrap();
            assert_eq!(
                certified_edge_width(&k, &mut b, e, limit).unwrap(),
                Some(needed)
            );
        }
    }

    #[test]
    fn trims_on_one_face_cannot_certify_the_other_face() {
        let mut k = Kernel::default();
        let mut b =
            crate::primitive::api_primitives::create_box(&mut k, Point3::ZERO, 10.0, 10.0, 10.0)
                .unwrap();
        let e = b.edge_list()[0];
        let f = edge::faces(&b, e, None).unwrap()[0];
        for eu in b.edge(e).unwrap().edgeuses.clone() {
            if eu1::face(&b, eu).unwrap() == Some(f) {
                b.edgeuse_mut(eu).unwrap().uv_trim_curve = None;
            }
        }
        assert!(!trims_cover_faces(&b, e).unwrap());
        assert_eq!(certified_edge_width(&k, &mut b, e, 0.01).unwrap(), None);
    }

    #[test]
    fn heals_lifted_edge_and_displaced_vertex_on_box() {
        let mut k = Kernel::default();
        let mut b =
            crate::primitive::api_primitives::create_box(&mut k, Point3::ZERO, 10.0, 10.0, 10.0)
                .unwrap();

        // Displace vertex 0 by 3e-4 mm (fails #0-#3, within 0.2 mm max_gap and within 1000 * tol).
        let v0 = b.vertex_list()[0];
        let old_pt = b.vertex(v0).unwrap().point;
        b.vertex_mut(v0).unwrap().point = old_pt + Vec3::new(3.0e-4, 0.0, 0.0);

        // Lift an edge's curve far from vertex 0 so Test #4 fails cleanly.
        let e_target = b
            .edge_list()
            .iter()
            .copied()
            .find(|&e| {
                let (s, t) = edge::start_end_vertices(&b, e).unwrap();
                s != Some(v0) && t != Some(v0)
            })
            .unwrap();
        let shift = crate::geom::axis2_placement::Axis2Placement::new(
            Point3::new(0.0, 0.0, 2.5e-4),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
        );
        b.edge_mut(e_target)
            .unwrap()
            .curve
            .as_mut()
            .unwrap()
            .transform(&k, &shift, None)
            .unwrap();

        let before = check_brep(&mut k, &mut b, CheckLevel::Level2).unwrap();
        assert!(!before.is_valid(), "expected Bad Gap failures before heal");

        let healed = edit_brep(&mut k, &mut b, |k, b, scope| {
            heal_bad_gaps(k, b, scope.env, 0.2)
        })
        .unwrap();
        assert!(!healed.moved_vertices.is_empty());
        assert!(!healed.grown_edges.is_empty());

        let after_check = check_brep(&mut k, &mut b, CheckLevel::Level2).unwrap();
        assert!(
            after_check.is_valid(),
            "expected valid brep after heal_bad_gaps, failed: {:?}",
            after_check
                .reports
                .reports()
                .iter()
                .chain(after_check.pointer_reports.reports().iter())
                .filter(|r| !r.ok)
                .collect::<Vec<_>>()
        );
    }

    #[test]
    fn rebuild_edgeuse_trim_preserves_non_unit_line_interval() {
        use crate::curve::line::Line;

        let mut k = Kernel::default();
        let mut b =
            crate::primitive::api_primitives::create_box(&mut k, Point3::ZERO, 10.0, 10.0, 10.0)
                .unwrap();
        let e = b
            .edge_list()
            .iter()
            .copied()
            .find(|&e| {
                matches!(
                    b.edge(e).unwrap().curve.as_ref().map(Curve::kind),
                    Some(CurveKind::Line(_))
                )
            })
            .unwrap();
        let (sv, ev) = edge::start_end_vertices(&b, e).unwrap();
        let p0 = vertex::point(&b, sv.unwrap()).unwrap();
        let p1 = vertex::point(&b, ev.unwrap()).unwrap();
        let custom_ivl = Extent1d::from_min_max(2.0, 4.0);
        let new_line = Line::create_line_segment(3, p0, p1, Some(&custom_ivl)).unwrap();
        let eus = b.edge(e).unwrap().edgeuses.clone();
        edit_brep(&mut k, &mut b, |k, b, scope| {
            edge::replace_3d_curve(b, e, Some(Curve::from(new_line)), scope.env)?;
            edge::set_interval(b, e, &custom_ivl)?;
            for &eu in &eus {
                rebuild_edgeuse_trim(k, b, e, eu)?;
            }
            Ok(())
        })
        .unwrap();

        for &eu in &eus {
            if let Some(trim) = eu1::uv_trim_curve(&b, eu).unwrap().0 {
                assert_eq!(trim.natural_interval(), custom_ivl);
            }
        }
        assert!(check_brep(&mut k, &mut b, CheckLevel::Level2)
            .unwrap()
            .is_valid());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
