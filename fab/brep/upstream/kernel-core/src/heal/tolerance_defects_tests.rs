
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

    #[test]
    fn cpoint_euclid_maps_2d_noz_to_zero_and_keeps_bounds_finite() {
        use super::{cpoint_euclid, piece_deviation_bound};
        use crate::nurbs::math::{CPoint, NOW, NOZ};

        let rat_2d = CPoint {
            x: 1.5,
            y: -0.5,
            z: NOZ,
            w: 0.5,
        };
        let p_rat = cpoint_euclid(&rat_2d);
        assert!(p_rat.x.is_finite() && p_rat.y.is_finite());
        assert_eq!(p_rat.z, 0.0);
        assert!((p_rat.x - 3.0).abs() < 1e-12);
        assert!((p_rat.y + 1.0).abs() < 1e-12);

        let poly_2d = CPoint {
            x: 2.0,
            y: 4.0,
            z: NOZ,
            w: NOW,
        };
        let p_poly = cpoint_euclid(&poly_2d);
        assert_eq!(p_poly.z, 0.0);

        let piece = [
            rat_2d,
            CPoint {
                x: 1.5 + 1e-8,
                y: -0.5,
                z: NOZ,
                w: 0.5,
            },
        ];
        let bound = piece_deviation_bound(&piece, p_rat, true).unwrap();
        assert!(bound.is_finite() && bound >= 0.0);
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

    /// solidcraft#31383: the observers hear of a squeeze that is kept, and nothing of one refused
    /// after it ran (here the second short edge of a face, which would leave it two edges), whose
    /// vertex and edge the rollback restores.
    #[test]
    fn a_squeeze_refused_after_it_ran_notifies_no_observer() {
        use super::*;
        use crate::geom::attribute::{AttributeStore, ObjectKey};
        use crate::geom::object::ObjectRef;
        use crate::primitive::api_primitives::create_box;
        use crate::topology::edge::notification_test_support as callbacks;
        use crate::topology::topology::NotifyRecords;

        let mut k = Kernel::default();
        let mut b = create_box(&mut k, Point3::ZERO, 2e-4, 10.0, 10.0).unwrap();
        for e in b.edge_list().to_vec() {
            b.edge_mut(e).unwrap().tolerance = 1e-3;
        }
        for v in b.vertex_list().to_vec() {
            b.vertex_mut(v).unwrap().tolerance = 1e-3;
        }
        let short = |b: &Brep, e: EdgeId| {
            let (Some(v), Some(w)) = edge::start_end_vertices(b, e).unwrap() else {
                return None;
            };
            let (p, q) = (vertex::point(b, v).unwrap(), vertex::point(b, w).unwrap());
            (p.distance(q) < 1e-3).then_some((e, v, w))
        };
        let key_of = |e: EntityRef| {
            let (type_code, index) = match e {
                EntityRef::Brep(v) => (1, v.index()),
                EntityRef::Region(v) => (2, v.index()),
                EntityRef::Shell(v) => (3, v.index()),
                EntityRef::Face(v) => (4, v.index()),
                EntityRef::Faceuse(v) => (5, v.index()),
                EntityRef::Loop(v) => (6, v.index()),
                EntityRef::Loopuse(v) => (7, v.index()),
                EntityRef::Edge(v) => (8, v.index()),
                EntityRef::Edgeuse(v) => (9, v.index()),
                EntityRef::Vertex(v) => (10, v.index()),
                EntityRef::Vertexuse(v) => (11, v.index()),
            };
            ObjectRef {
                type_code,
                key: ObjectKey((type_code as u64) << 32 | u64::from(index)),
            }
        };
        let mut context = Context::default();
        let events = callbacks::install(&mut context);
        let (mut records, mut attributes) = (NotifyRecords::new(), AttributeStore::default());
        let mut env = NotifyEnv {
            records: &mut records,
            attributes: &mut attributes,
            context: Some(&mut context),
            key_of: &key_of,
        };
        b.set_editing_enabled(true);

        let (e, v, w) = b.edge_list().iter().find_map(|&e| short(&b, e)).unwrap();
        let face = affected_faces(&b, &[e], &[]).unwrap()[0];
        let kept = collapse_short_edge_onto(&mut k, &mut b, &mut env, e, v).unwrap();
        assert!(kept.is_ok(), "{kept:?}");
        let told = std::mem::take(&mut *events.lock().unwrap());
        let gone = [EntityRef::Edge(e), EntityRef::Vertex(w)].map(key_of);
        for entity in gone {
            assert!(
                told.iter().any(|t| t.caller == entity),
                "{entity:?} is told"
            );
        }

        let other = b.edge_list().iter().find_map(|&e| {
            short(&b, e).filter(|_| becomes_two_edge_face(&b, e, face).unwrap_or(false))
        });
        let (e, v, w) = other.expect("the face's other short edge");
        let edges = b.edge_list().to_vec();
        for survivor in [v, w] {
            let refused = collapse_short_edge_onto(&mut k, &mut b, &mut env, e, survivor).unwrap();
            assert_eq!(refused.err(), Some(Refusal::CheckRegressed { cut: false }));
            assert_eq!(b.edge_list(), edges, "the edge is back");
            let told = events.lock().unwrap().len();
            assert_eq!(told, 0, "a refused squeeze reached observers");
        }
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

    #[test]
    fn cone_face_gap_bound_declines_near_full_turn_and_encloses_simple_knots() {
        use super::*;
        use crate::primitive::api_primitives::create_cylinder;

        let mut k = Kernel::default();
        let b_full = create_cylinder(&mut k, Point3::ZERO, 5.0, 4.0).unwrap();
        let cyl_face = b_full
            .face_list()
            .iter()
            .copied()
            .find(|&f| {
                matches!(
                    b_full.face(f).unwrap().surface.as_ref().map(Surface::kind),
                    Some(SurfaceKind::Cone(_))
                )
            })
            .unwrap();
        let face_edge = crate::topology::face::p4::edges(&b_full, cyl_face, None, false, None)
            .unwrap()
            .into_iter()
            .find(|&e| {
                matches!(
                    b_full.edge(e).unwrap().curve.as_ref().map(Curve::kind),
                    Some(CurveKind::Ellipse(_))
                )
            })
            .unwrap();
        let edge_curve = edge::create_trimmed_nurbs_curve(&k, &b_full, face_edge)
            .unwrap()
            .unwrap();
        let CurveKind::BSpline(bs) = edge_curve.kind() else {
            panic!("expected bspline");
        };
        let ivl = bs.natural_interval();
        assert!(
            cone_face_gap_bound(&k, &b_full, cyl_face, bs, [ivl.min(), ivl.max()])
                .unwrap()
                .is_some()
        );

        // Simple interior knot insertion on rational circle must also produce a finite bound.
        let mid_u = 0.5 * (ivl.min() + ivl.max());
        let inserted_nurb = bs.nurb_ref().unwrap().insert_knot(mid_u, 1).unwrap();
        let inserted = BSplineCurve::from_nurb(inserted_nurb, 3, false);
        let bnd = cone_face_gap_bound(&k, &b_full, cyl_face, &inserted, [ivl.min(), ivl.max()])
            .unwrap()
            .expect("simple knot span should certify");
        assert!((0.0..1e-9).contains(&bnd), "got {bnd:e}");

        // A cylinder sweep [0, 359.9999995] deg must decline the full-turn fast path.
        let (mut b_part, map) =
            crate::topology::brep::p3::brep_copy_mapped(&mut k, &b_full).unwrap();
        let Some(EntityRef::Face(part_face)) = map.get_at(Some(EntityRef::Face(cyl_face))).unwrap()
        else {
            panic!("mapped cyl face");
        };
        let cyl_surf = b_part
            .face(part_face)
            .unwrap()
            .surface
            .as_ref()
            .unwrap()
            .clone();
        if let SurfaceKind::Cone(c) = cyl_surf.kind() {
            let p_lo = c
                .convert_uv_from_step_to_nurbs(&k, Point2::new(0.0, 0.0))
                .unwrap();
            let p_hi = c
                .convert_uv_from_step_to_nurbs(&k, Point2::new(359.9999995, 4.0))
                .unwrap();
            let dom = Extent2d::from_bounds(
                p_lo.x.min(p_hi.x),
                p_lo.y.min(p_hi.y),
                p_lo.x.max(p_hi.x),
                p_lo.y.max(p_hi.y),
            );
            b_part.face_mut(part_face).unwrap().uv_domain = dom;
        }
        assert!(
            cone_face_gap_bound(&k, &b_part, part_face, bs, [ivl.min(), ivl.max()])
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn ellipse_quadric_bound_detects_displaced_interior_and_interior_uv_shift() {
        use super::*;
        use crate::curve::ellipse::Ellipse;
        use crate::geom::axis2_placement::Axis2Placement;

        let k = Kernel::default();
        let pl = Axis2Placement::new(Point3::ZERO, Vec3::X, Vec3::Y);
        let deg_ivl = Extent1d::from_min_max(0.0, 360.0);
        let el = Ellipse::create_canonical_circle(&k, &pl, 5.0, Some(&deg_ivl), None).unwrap();
        let nurb = el.base().nurb_ref().unwrap();
        let mut cpts = nurb.cpts().to_vec();
        cpts[1].x += 0.25;
        let displaced = Nurbs::new(cpts, nurb.degree(), nurb.knots().to_vec()).unwrap();
        let ivl = [
            displaced.knots()[displaced.degree()],
            displaced.knots()[displaced.cpts().len()],
        ];
        let (d_out, sweep, _) = ellipse_curve_to_analytic_bound(
            &k,
            &displaced,
            ivl,
            Point3::ZERO,
            Vec3::X,
            Vec3::Y,
            5.0,
            5.0,
        )
        .unwrap()
        .expect("should certify displaced circle distance");
        assert!(
            d_out > 0.1,
            "expected displaced interior > 0.1, got {d_out}"
        );
        assert!(sweep.lo.abs().max(sweep.hi.abs()) > std::f64::consts::PI);

        // Two-span interior UV shift counterexample: [0, 1/8] and [1/4, 3/8] stay constant
        // while the coarse polyline is piecewise linear (`|1.0 - 1.5| = 0.5` at `t = 3/8`).
        let p0 = CPoint {
            x: 0.0,
            y: 0.0,
            z: NOZ,
            w: NOW,
        };
        let p1 = CPoint {
            x: 0.0,
            y: 0.0,
            z: NOZ,
            w: NOW,
        };
        let p2 = CPoint {
            x: 1.0,
            y: 0.0,
            z: NOZ,
            w: NOW,
        };
        let p3 = CPoint {
            x: 1.0,
            y: 0.0,
            z: NOZ,
            w: NOW,
        };
        let p4 = CPoint {
            x: 2.0,
            y: 0.0,
            z: NOZ,
            w: NOW,
        };
        let orig_nurb = Nurbs::new(
            vec![p0, p1, p2, p3, p4],
            1,
            vec![0.0, 0.0, 0.125, 0.25, 0.375, 0.5, 0.5],
        )
        .unwrap();
        let edited_nurb = Nurbs::new(vec![p0, p2, p4], 1, vec![0.0, 0.0, 0.25, 0.5, 0.5]).unwrap();
        let orig_bs = BSplineCurve::from_nurb(orig_nurb, 2, false);
        let edit_bs = BSplineCurve::from_nurb(edited_nurb, 2, false);
        let diff = bounds::curves(
            &Curve::from(orig_bs),
            [0.0, 0.5],
            &Curve::from(edit_bs),
            [0.0, 0.5],
        )
        .unwrap();
        assert!(
            diff >= 0.5 - 1e-12,
            "interior shift at t=3/8 is 0.5: got {diff}"
        );

        // Coincident start CPs with tiny budget must yield OverBudget rather than None.
        let bad_nurb = Nurbs::new(
            vec![
                CPoint {
                    x: 0.0,
                    y: 0.0,
                    z: 0.0,
                    w: NOW,
                },
                CPoint {
                    x: 0.0,
                    y: 0.0,
                    z: 0.0,
                    w: NOW,
                },
                CPoint {
                    x: 5.0,
                    y: 0.0,
                    z: 0.0,
                    w: NOW,
                },
                CPoint {
                    x: 10.0,
                    y: 0.0,
                    z: 0.0,
                    w: NOW,
                },
            ],
            3,
            vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0],
        )
        .unwrap();
        let bad_bs = BSplineCurve::from_nurb(bad_nurb, 3, false);
        let out = trim_coincident_end_pair(&k, &bad_bs, 1e-14, 3, None, true, false).unwrap();
        assert!(
            matches!(out, EndTrimOutcome::OverBudget(b) if b > 1e-14),
            "expected OverBudget(> 1e-14), got {}",
            match out {
                EndTrimOutcome::OverBudget(b) => format!("OverBudget({b:e})"),
                EndTrimOutcome::Trimmed(_, b) => format!("Trimmed({b:e})"),
                EndTrimOutcome::None => "None".to_string(),
            }
        );
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
