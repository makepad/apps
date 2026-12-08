
    use super::{multiplicities, multiplicity, multiplicity_in, root};

    /// The table gives every knot's multiplicity and last copy as the scan of the whole vector
    /// does: clamped and repeated knots, signed zeros, a NaN, and an unsorted vector.
    #[test]
    fn the_multiplicity_table_reads_as_the_scan() {
        let vectors: [&[f64]; 6] = [
            &[],
            &[0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 2.0, 3.0, 3.0, 3.0, 3.0],
            &[-0.0, 0.0, 0.0, 0.5, 1.0, 1.0, -0.0],
            &[0.0, f64::NAN, 1.0, f64::NAN, 1.0],
            &[2.0, 1.0, 2.0, 0.0, 1.0, 2.0],
            &[5.0],
        ];
        for u in vectors {
            let table = multiplicities(u);
            for i in 0..u.len() + 2 {
                assert_eq!(
                    multiplicity_in(&table, i),
                    multiplicity(u, i),
                    "{u:?} at {i}"
                );
            }
        }
    }

    /// A cluster joined as a chain (each vertex's parent the one before) is walked once: after
    /// one root lookup every vertex on the walk points at the root, which is unchanged.
    #[test]
    fn a_root_lookup_compresses_the_chain_it_walks() {
        let n: usize = 1000;
        let mut parent: Vec<usize> = (0..n).map(|i| i.saturating_sub(1)).collect();
        assert_eq!(root(&mut parent, n - 1), 0);
        assert!(
            parent.iter().all(|&q| q == 0),
            "every vertex walked points at the root"
        );
        // a lookup off the forest is its own root, and changes nothing
        assert_eq!(root(&mut parent, n + 5), n + 5);
        let mut forest = vec![0, 0, 2, 2, 3];
        assert_eq!(root(&mut forest, 4), 2);
        assert_eq!(forest, vec![0, 0, 2, 2, 2]);
    }

    #[test]
    fn try_certified_edit_rolls_back_tolerance_growth_and_check_regression() {
        use super::*;
        use crate::primitive::api_primitives::create_box;
        use crate::topology::brep::p3::edit_brep;
        use crate::topology::brep::validation::{check_brep, CheckLevel};

        let mut k = Kernel::default();
        let mut b = create_box(&mut k, Point3::ZERO, 10.0, 10.0, 10.0).unwrap();
        let e0 = b.edge_list()[0];
        let v0 = edge::start_end_vertices(&b, e0).unwrap().0.unwrap();
        let orig_tol = edge::tolerance(&b, e0).unwrap();
        let orig_pt = vertex::point(&b, v0).unwrap();
        let faces = affected_faces(&b, &[e0], &[v0]).unwrap();

        edit_brep(&mut k, &mut b, |k, b, scope| {
            // 1. Tolerance growth triggers TrimWouldGrow and rolls back.
            let res = try_certified_edit(
                k,
                b,
                scope.env,
                EditCheckScope {
                    watched_edges: &[e0],
                    extra_vertices: &[v0],
                    check_faces: &faces,
                    check_edges: &[e0],
                    cut: false,
                },
                |_k, b, _env| {
                    b.edge_mut(e0)?.tolerance = orig_tol * 2.0;
                    Ok(Ok(()))
                },
            )?;
            assert_eq!(res, Err(Refusal::TrimWouldGrow { cut: false }));
            assert_eq!(edge::tolerance(b, e0)?, orig_tol);

            // 2. Geometry break triggers CheckRegressed and rolls back.
            let res = try_certified_edit(
                k,
                b,
                scope.env,
                EditCheckScope {
                    watched_edges: &[e0],
                    extra_vertices: &[v0],
                    check_faces: &faces,
                    check_edges: &[e0],
                    cut: false,
                },
                |_k, b, _env| {
                    b.vertex_mut(v0)?.point = orig_pt + Vec3::new(1.0, 0.0, 0.0);
                    Ok(Ok(()))
                },
            )?;
            assert_eq!(res, Err(Refusal::CheckRegressed { cut: false }));
            assert_eq!(vertex::point(b, v0)?, orig_pt);

            // 3. Out-of-domain UV trim (#70/#71/#72) triggers CheckRegressed and rolls back.
            let eu0 = b.edge(e0)?.edgeuses[0];
            let res = try_certified_edit(
                k,
                b,
                scope.env,
                EditCheckScope {
                    watched_edges: &[e0],
                    extra_vertices: &[v0],
                    check_faces: &faces,
                    check_edges: &[e0],
                    cut: false,
                },
                |_k, b, _env| {
                    let bad_nurb = Nurbs::new(
                        vec![
                            CPoint {
                                x: 1000.0,
                                y: 1000.0,
                                z: NOZ,
                                w: NOW,
                            },
                            CPoint {
                                x: 1001.0,
                                y: 1000.0,
                                z: NOZ,
                                w: NOW,
                            },
                        ],
                        1,
                        vec![0.0, 0.0, 1.0, 1.0],
                    )?;
                    let trim = Curve::from(BSplineCurve::from_nurb(bad_nurb, 2, false));
                    eu1::delete_uv_trim_curve(b, eu0)?;
                    eu1::set_uv_trim_curve(
                        b,
                        eu0,
                        eu1::UvTrimCurveArg::New(Box::new(trim)),
                        0.0,
                        true,
                        None,
                    )?;
                    Ok(Ok(()))
                },
            )?;
            assert_eq!(res, Err(Refusal::CheckRegressed { cut: false }));
            Ok(())
        })
        .unwrap();

        let check = check_brep(&mut k, &mut b, CheckLevel::Level2).unwrap();
        assert!(check.is_valid());
    }

    #[test]
    fn collapse_short_edge_into_preserves_unmoved_survivor_neighbours() {
        use super::*;
        use crate::primitive::api_primitives::create_box;
        use crate::topology::brep::p3::edit_brep;
        use crate::topology::brep::validation::{check_brep, CheckLevel};

        let mut k = Kernel::default();
        let mut b = create_box(&mut k, Point3::ZERO, 2e-4, 10.0, 10.0).unwrap();
        let e0 = b
            .edge_list()
            .iter()
            .copied()
            .find(|&e| {
                edge::start_end_vertices(&b, e).is_ok_and(|(s, t)| {
                    if let (Some(vs), Some(vt)) = (s, t) {
                        vs != vt
                            && vertex::point(&b, vs)
                                .unwrap()
                                .distance(vertex::point(&b, vt).unwrap())
                                < 1e-3
                    } else {
                        false
                    }
                })
            })
            .unwrap();
        let (Some(v), Some(w)) = edge::start_end_vertices(&b, e0).unwrap() else {
            panic!("expected open edge");
        };
        let pv = vertex::point(&b, v).unwrap();
        let n_v = vertex::edges(&b, v, None)
            .unwrap()
            .into_iter()
            .find(|&n| n != e0)
            .unwrap();
        let n_v_interval_before = edge::interval(&b, n_v).unwrap();

        for e in b.edge_list().to_vec() {
            b.edge_mut(e).unwrap().tolerance = 1e-3;
        }
        b.vertex_mut(v).unwrap().tolerance = 1e-3;
        b.vertex_mut(w).unwrap().tolerance = 1e-3;
        let check_before = check_brep(&mut k, &mut b, CheckLevel::Level2).unwrap();

        let squeezed = edit_brep(&mut k, &mut b, |k, b, scope| {
            collapse_short_edge_into(k, b, scope.env, e0, v, w, pv, false)
        })
        .unwrap()
        .unwrap();

        assert_eq!(squeezed.survivor, v);
        assert_eq!(squeezed.removed, w);
        assert_eq!(squeezed.moved, 0.0);
        assert!(!squeezed.re_ended.iter().any(|(id, _)| *id == n_v));
        assert_eq!(edge::interval(&b, n_v).unwrap(), n_v_interval_before);
        let check_after = check_brep(&mut k, &mut b, CheckLevel::Level2).unwrap();
        assert_eq!(check_after.failures_beyond(&check_before), vec![]);
    }

    #[test]
    fn standalone_collapse_short_edge_does_not_leave_unchecked_two_edge_face() {
        use super::*;
        use crate::primitive::api_primitives::create_box;
        use crate::topology::brep::p3::edit_brep;
        use crate::topology::brep::validation::{check_brep, CheckLevel};

        let mut k = Kernel::default();
        let mut b = create_box(&mut k, Point3::ZERO, 2e-4, 10.0, 10.0).unwrap();
        for e in b.edge_list().to_vec() {
            b.edge_mut(e).unwrap().tolerance = 1e-3;
        }
        for v in b.vertex_list().to_vec() {
            b.vertex_mut(v).unwrap().tolerance = 1e-3;
        }
        let is_short_x = |b: &Brep, e: EdgeId| {
            edge::start_end_vertices(b, e).is_ok_and(|(s, t)| {
                if let (Some(vs), Some(vt)) = (s, t) {
                    let ps = vertex::point(b, vs).unwrap();
                    let pt = vertex::point(b, vt).unwrap();
                    ps.distance(pt) < 1e-3
                } else {
                    false
                }
            })
        };
        let e0 = b
            .edge_list()
            .iter()
            .copied()
            .find(|&e| is_short_x(&b, e))
            .unwrap();
        let face_of_e0 = affected_faces(&b, &[e0], &[]).unwrap()[0];
        // First squeeze turns `face_of_e0` from a 4-edge quad into a 3-edge triangle.
        edit_brep(&mut k, &mut b, |k, b, scope| {
            collapse_short_edge(k, b, scope.env, e0, None)
        })
        .unwrap()
        .unwrap();
        let e1 = affected_faces(&b, b.edge_list(), &[])
            .ok()
            .and_then(|_| {
                b.edge_list().iter().copied().find(|&e| {
                    is_short_x(&b, e) && becomes_two_edge_face(&b, e, face_of_e0).unwrap_or(false)
                })
            })
            .expect("expected opposite short edge on triangle face");
        let check_before = check_brep(&mut k, &mut b, CheckLevel::Level2).unwrap();
        let res = edit_brep(&mut k, &mut b, |k, b, scope| {
            collapse_short_edge(k, b, scope.env, e1, None)
        })
        .unwrap();
        assert!(
            matches!(res, Err(Refusal::CheckRegressed { cut: false })),
            "expected standalone collapse on triangle face to check/refuse zero-area two-edge face, got {res:?}"
        );
        let check_after = check_brep(&mut k, &mut b, CheckLevel::Level2).unwrap();
        assert_eq!(check_after.failures_beyond(&check_before), vec![]);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
