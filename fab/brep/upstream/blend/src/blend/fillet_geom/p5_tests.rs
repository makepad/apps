
    use super::*;
    use crate::error::blend::BlendFailure;
    use crate::error::{SM_ERR, SM_ERR_NULL_POINTER};

    /// The typed blend failure of `e` and the upstream status it keeps (#13790).
    fn failure(e: &SolidError) -> (Option<&BlendFailure>, Option<i32>) {
        (e.blend_failure(), e.upstream_status())
    }

    fn kernel() -> Kernel {
        Kernel::default()
    }

    /// #14073 review: a rail-limited pair off a tangent seam takes the crossing main took
    /// whenever that one lies on the split end's face or no crossing does. Three crossings 1,
    /// 2 and 3 from the old end (listed out of order): with every one on the face, or the
    /// nearest on it, the pick is the nearest, as main's; with none on the face, the nearest
    /// still where main's fallback is asked, none where it is not (the seam's own search);
    /// with only the farthest on the face, that one, the face filter's own answer.
    #[test]
    fn a_rail_limited_end_takes_mains_crossing_unless_the_face_holds_another() {
        let k = kernel();
        let near = Point3::ZERO;
        let at = |d: f64| Point3::new(d, 0.0, 0.0);
        let crossings = || vec![(0.2, at(2.0)), (0.1, at(1.0)), (0.3, at(3.0))];
        let pick = |or_nearest: bool, on: &[f64]| {
            nearest_crossing_on_face(&k, crossings(), near, or_nearest, |q| Ok(on.contains(&q.x)))
                .unwrap()
        };
        for or_nearest in [true, false] {
            assert_eq!(pick(or_nearest, &[1.0, 2.0, 3.0]), Some(at(1.0)));
            assert_eq!(pick(or_nearest, &[1.0]), Some(at(1.0)));
            assert_eq!(pick(or_nearest, &[3.0]), Some(at(3.0)));
            assert_eq!(pick(or_nearest, &[2.0, 3.0]), Some(at(2.0)));
        }
        assert_eq!(pick(true, &[]), Some(at(1.0)));
        assert_eq!(pick(false, &[]), None);
        assert_eq!(
            nearest_crossing_on_face(&k, Vec::new(), near, true, |_| Ok(true)).unwrap(),
            None
        );
        // off a tangent seam a failed face test reads as off the face, so the pick is
        // main's; on the seam's own search it is the pick's error; a cancel always stops
        let failed = |or_nearest: bool, on: Option<f64>| {
            nearest_crossing_on_face(&k, crossings(), near, or_nearest, |q| {
                if on == Some(q.x) {
                    Ok(true)
                } else {
                    Err(SolidError::invalid_input(OP_INT_FILLET, "face test"))
                }
            })
        };
        assert_eq!(failed(true, None).unwrap(), Some(at(1.0)));
        assert_eq!(failed(true, Some(3.0)).unwrap(), Some(at(3.0)));
        let e = failed(false, None).unwrap_err();
        assert!(!e.is_cancelled(), "{e:?}");
        for or_nearest in [true, false] {
            let e = nearest_crossing_on_face(&k, crossings(), near, or_nearest, |_| {
                Err(SolidError::cancelled(OP_INT_FILLET))
            })
            .unwrap_err();
            assert!(e.is_cancelled(), "{e:?}");
        }
    }

    /// #14073 review: a refused rail-limited pair is built by main's route whatever refused
    /// it, seam or not (an end off the seam whose crossing on its face is not main's), and
    /// only a cancel, an unported call or a spent budget stops without it; a pair built
    /// never runs main's route.
    #[test]
    fn a_refused_rail_limited_pair_is_built_by_mains_route() {
        let mut ran = 0;
        let refused = |why| {
            Err::<i32, _>(SolidError::blend(
                OP_INT_FILLET,
                BlendFailure::SplitEndRailMissesFillet { tolerance: why },
            ))
        };
        assert_eq!(
            or_mains_route(refused(4e-5), || {
                ran += 1;
                Ok(2)
            })
            .unwrap(),
            2
        );
        assert_eq!(
            or_mains_route(Err(SolidError::invalid_input(OP_INT_FILLET, "ssi")), || {
                ran += 1;
                Ok(3)
            })
            .unwrap(),
            3
        );
        assert_eq!(ran, 2);
        // main's own refusal is the pair's
        let e = or_mains_route(refused(4e-5), || refused(1e-3)).unwrap_err();
        assert_eq!(
            e.blend_failure(),
            Some(&BlendFailure::SplitEndRailMissesFillet { tolerance: 1e-3 })
        );
        for stop in [
            SolidError::cancelled(OP_INT_FILLET),
            SolidError::unported("sm_SrfSrfIntersection", "fillet_geom"),
        ] {
            let e = or_mains_route(Err::<i32, _>(stop), || {
                ran += 1;
                Ok(4)
            })
            .unwrap_err();
            assert!(e.is_unported_or_cancelled(), "{e:?}");
        }
        assert_eq!(
            or_mains_route(Ok(1), || {
                ran += 1;
                Ok(5)
            })
            .unwrap(),
            1
        );
        assert_eq!(ran, 2);
    }

    /// #14073 review (krev-n15): the split Turn's side cut is main's intersection with the
    /// side face whatever refused its rib or the rib's inputs: the trim proof's refused
    /// certificate for a measured gap past tolerance (`prove_rib_trims`), a rib point not
    /// dropped and the defects of the section's other rail end (`section_other_rail_end`),
    /// a broken link, an invalid input. Only a cancel, a spent fuel budget or an unported
    /// call stops without it.
    #[test]
    fn a_refused_split_turn_rib_takes_mains_side_cut() {
        use crate::error::blend::RibPoint;
        let refusals = [
            SolidError::blend(
                OP_SIDE,
                BlendFailure::NotCertified {
                    halvings: 0,
                    stations: 7,
                },
            ),
            SolidError::blend(
                OP_SIDE,
                BlendFailure::RibPointNotDropped {
                    point: RibPoint::TangentEnd,
                    onto_end: false,
                    tolerance: 1e-6,
                },
            ),
            defect(OP_SIDE, "an end of the rib lies off the fillet"),
            broken_link(OP_SIDE, SOLVER_NO_SURFACE),
            SolidError::invalid_input(OP_SIDE, "rib"),
        ];
        for refused in refusals {
            let mut ran = false;
            let cut = or_mains_route(Err::<i32, _>(refused.clone()), || {
                ran = true;
                Ok(7)
            });
            assert_eq!(cut.ok(), Some(7), "{refused:?}");
            assert!(ran, "{refused:?}");
        }
        let stops = [
            SolidError::cancelled(OP_SIDE),
            SolidError::OutOfFuel {
                operation: OP_SIDE,
                spent: 10,
                limit: 10,
            },
            SolidError::unported("sm_SrfSrfIntersection", "fillet_geom"),
        ];
        for stop in stops {
            let mut ran = false;
            let e = or_mains_route(Err::<i32, _>(stop), || {
                ran = true;
                Ok(7)
            })
            .unwrap_err();
            assert!(e.is_cancelled() || e.is_unported(), "{e:?}");
            assert!(!ran, "{e:?}");
        }
    }

    fn fb_with_points(k: &Kernel, pts: &[Point3]) -> (FilletBrep, Vec<VertexId>) {
        let mut fb = FilletBrep::new();
        let mut ids = Vec::new();
        for &p in pts {
            let v = fb.brep_mut().add_vertex(p).unwrap();
            fb.insert_fillet_vertex(v, FilletVertex::new(k, None));
            ids.push(v);
        }
        (fb, ids)
    }

    /// A failed split Turn rib leaves a cut through the two support planes' common segment.
    #[test]
    fn a_split_turn_rib_whose_trim_cannot_be_proved_uses_the_side_intersection() {
        let k = kernel();
        let [start, end] = [Point3::ZERO, Point3::X];
        let (mut fb, ends) = fb_with_points(&k, &[start, end]);
        let domain = Extent2d::from_bounds(-2.0, -2.0, 2.0, 2.0);
        let plane = |v| {
            Surface::from(Plane::new(
                Point3::ZERO,
                Vec3::X,
                v,
                Vec2::new(1.0, 1.0),
                &domain,
            ))
        };
        let tol = 1e-6;
        let failed_trim = SolidError::blend(
            OP_SIDE,
            BlendFailure::NotCertified {
                halvings: 0,
                stations: 2,
            },
        );
        let curves = or_mains_route(Err(failed_trim), || {
            fb.side_face_intersection(
                &k,
                [ends[0], ends[1]],
                &mut (end - start),
                &plane(Vec3::Y),
                Some(&plane(Vec3::Z)),
                None,
                &mut Brep::new(),
                [tol; 2],
            )
        })
        .unwrap();
        let curve = curves.curve_3d.unwrap();
        let span = curve.natural_interval();
        for (t, want) in [
            (span.min(), start),
            (span.min().midpoint(span.max()), Point3::new(0.5, 0.0, 0.0)),
            (span.max(), end),
        ] {
            assert!(curve.evaluate_point(&k, t).unwrap().distance(want) <= tol);
        }
    }

    /// #21226 review: a side curve's pseudo edge use has no loop use, so no face to read a
    /// surface from; its UV curve is on the fillet surface, and the end move that follows the
    /// rail's end is judged there. On a fillet surface `(u, 100 v, 0)` a two-piece trim (end
    /// legs 4e-5, then 0.0156) whose start moves by a 32nd of its end leg across it: in (u, v)
    /// alone the start control point moves alone; judged on the fillet surface the move is
    /// spread to the first control point past the short piece, as `spread_end_move` spreads
    /// it on that surface.
    #[test]
    fn a_side_curves_end_move_is_judged_on_the_fillet_surface() {
        use crate::nurbs::b_spline_curve::BSplineCurve;
        use crate::nurbs::math::{CPoint, NOW};
        use crate::topology::edge::primary_edgeuse;
        let k = kernel();
        let (mut fb, v) = fb_with_points(
            &k,
            &[
                Point3::ZERO,
                Point3::new(1.0, 0.0, 0.0),
                Point3::new(0.0, 1.0, 0.0),
                Point3::new(1.0, 1.0, 0.0),
            ],
        );
        let g = fb.add_geom(FilletGeom::new(&k, None, FilletGeomType::Default).unwrap());
        fb.geom_mut(g)
            .unwrap()
            .set_fillet_surface(Some(Surface::from(Plane::new(
                Vec3::new(0.0, 0.0, 0.0),
                Vec3::new(1.0, 0.0, 0.0),
                Vec3::new(0.0, 1.0, 0.0),
                Vec2::new(1.0, 100.0),
                &Extent2d::from_bounds(-1.0, -1.0, 1.0, 1.0),
            ))));
        let side = fb.make_fillet_edge(Some(v[0]), Some(v[1]), None).unwrap();
        let rail = fb.make_fillet_edge(Some(v[2]), Some(v[3]), None).unwrap();
        let eu = primary_edgeuse(fb.brep(), side).unwrap().unwrap();
        assert!(
            crate::topology::face::p2::edgeuse_surface_copy(fb.brep(), eu)
                .unwrap()
                .is_none()
        );
        let (s, l) = (4e-5, 0.0156);
        let mut x = vec![0.0];
        for leg in [s, s, s, l, l, l] {
            x.push(x.last().unwrap() + leg);
        }
        let pw: Vec<CPoint> = x.iter().map(|&x| CPoint::new(x, 0.0, 0.0, NOW)).collect();
        let knots = [0.0, 0.0, 0.0, 0.0, 0.01, 0.01, 0.01, 1.0, 1.0, 1.0, 1.0];
        let trim = Curve::from(BSplineCurve::from_data(2, 6, 10, 3, &pw, &knots).unwrap());
        fb.set_uv(eu, Some(trim)).unwrap();
        fb.geom_mut(g).unwrap().side_eus.push(eu);
        let start_at_v0 = eu_vertex(fb.brep(), eu, "test").unwrap() == v[0];
        let same = fb.brep().edgeuse(eu).unwrap().orientation == OrientType::Same;
        assert!(start_at_v0 && same, "the use runs from v0 along its trim");
        let gap = s / 32.0;
        fb.end_curves_follow_rail_end(&k, g, rail, v[0], Point2::new(0.0, gap))
            .unwrap();
        let curve = fb
            .brep()
            .edgeuse(eu)
            .unwrap()
            .uv_trim_curve
            .clone()
            .unwrap();
        let CurveKind::BSpline(c) = curve.kind() else {
            panic!()
        };
        let p = c.control_polygon().unwrap().0;
        let d_j = 3.0 * s + l;
        for (i, d) in [0.0, s, 2.0 * s, 3.0 * s].into_iter().enumerate() {
            assert!(
                (p[i].y - gap * (1.0 - d / d_j)).abs() < 1e-18,
                "{i}: {:?}",
                p[i]
            );
        }
        assert!(p[4..].iter().all(|q| q.y == 0.0), "{p:?}");
    }

    /// A degree-1 UV line's two control points and its knot interval.
    fn line_ends(c: &Curve) -> (Point3, Point3, [f64; 2]) {
        let CurveKind::BSpline(b) = c.kind() else {
            panic!("not a B-spline: {c:?}")
        };
        assert_eq!(b.degree().unwrap(), 1);
        let (p, _) = b.control_polygon().unwrap();
        assert_eq!(p.len(), 2, "{p:?}");
        let ivl = c.natural_interval();
        (p[0], p[1], [ivl.min(), ivl.max()])
    }

    fn interval(lo: f64, hi: f64) -> Extent1d {
        let mut ivl = Extent1d::default();
        ivl.set_min_max(lo, hi).unwrap();
        ivl
    }

    /// solidcraft#10850 item 3: a rail's UV line `v = 0.25` on the fillet surface, made on
    /// the rail's interval [0, 30] and cut with the rail to [2, 20]. Knot insertion puts the
    /// cut line's far end at `alf * 30 + (1 - alf) * 2` with `alf = 18 / 28`, which rounds
    /// to 20.000000000000004 (`v` stays exact: both old ends have it). The line is built
    /// again on the interval the trim kept: its ends are exactly (2, 0.25) and (20, 0.25),
    /// on knots 2 and 20.
    #[test]
    fn a_trimmed_rail_line_ends_exactly_on_its_interval() {
        let k = kernel();
        let zone = crate::geom::tol::zone_tol_3d(&k, crate::geom::tol::SmallTopoType::NormalSize);
        let line = iso_v_line(&interval(0.0, 30.0), 0.25).unwrap();
        // the trim alone (upstream's line)
        let mut cut = interval(2.0, 20.0);
        let mut knot_inserted = line.clone();
        knot_inserted
            .trim_with_zone_tol(&k, &mut cut, TrimMode::Notify, zone)
            .unwrap();
        let (_, end, ivl) = line_ends(&knot_inserted);
        assert_eq!(
            (end.x, end.y, ivl),
            (20.000_000_000_000_004, 0.25, [2.0, 20.0])
        );
        // the line built again on the kept interval
        let mut cut = interval(2.0, 20.0);
        let mut exact = line;
        trim_iso_v_line(&k, &mut exact, &mut cut, zone, 0.25).unwrap();
        let (start, end, ivl) = line_ends(&exact);
        assert_eq!(
            (start.x, start.y, end.x, end.y, ivl),
            (2.0, 0.25, 20.0, 0.25, [2.0, 20.0])
        );
        assert_eq!((cut.min(), cut.max()), (2.0, 20.0));
    }

    /// solidcraft#10850 item 3: the line itself is made exact. On the rail interval
    /// [1.1, 7.3], `CreateLineSegment`'s far end `1.1 + (7.3 - 1.1)` rounds to
    /// 7.299999999999999; [`iso_v_line`] ends at 7.3 exactly, on knots 1.1 and 7.3.
    #[test]
    fn a_rail_line_is_made_exactly_on_its_interval() {
        let far = Point3::new(7.3, 0.75, 0.0);
        let plain = BSplineCurve::create_line_segment(2, Point3::new(1.1, 0.75, 0.0), far).unwrap();
        let (_, end, _) = line_ends(&Curve::from(plain));
        assert_eq!((end.x, end.y), (7.299_999_999_999_999, 0.75));
        let (start, end, ivl) = line_ends(&iso_v_line(&interval(1.1, 7.3), 0.75).unwrap());
        assert_eq!(
            (start.x, start.y, end.x, end.y, ivl),
            (1.1, 0.75, 7.3, 0.75, [1.1, 7.3])
        );
    }

    /// The copies stand for upstream's pointers (`pFace->GetSurface()`,
    /// `GetFilletSurface()`), so they keep the surface's owner.
    #[test]
    fn exact_surface_keeps_the_owner() {
        use crate::geom::assert_array::labels::FACE_TYPE;
        use crate::geom::attribute::ObjectKey;
        use crate::geom::object::ObjectRef;
        let mut plane = Surface::from(Plane::new(
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            Vec2::new(1.0, 1.0),
            &Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0),
        ));
        let owner = ObjectRef {
            type_code: FACE_TYPE,
            key: ObjectKey(7),
        };
        plane.set_owner(Some(owner));
        let copy = exact_surface(&plane).unwrap();
        assert_eq!(copy.owner(), Some(owner));
    }

    #[test]
    fn int_fillet_without_corner_is_null() {
        let k = kernel();
        let (mut fb, v) = fb_with_points(&k, &[Point3::ZERO]);
        let e = fb
            .calc_fillet_int_fillet(&k, v[0], CornerLookup::default(), &[], &mut Brep::new())
            .unwrap_err();
        assert_eq!(
            failure(&e),
            (
                Some(&BlendFailure::Defect {
                    why: VERTEX_NO_CORNER
                }),
                Some(SM_ERR_NULL_POINTER)
            )
        );
    }

    #[test]
    fn int_fillet_with_corner_reads_the_corner() {
        let k = kernel();
        let (mut fb, v) = fb_with_points(&k, &[Point3::ZERO]);
        fb.fillet_vertex_mut(v[0])
            .unwrap()
            .set_fillet_corner(Some(FilletCornerId(0)));
        // without a corner store: an empty table
        let e = fb
            .calc_fillet_int_fillet(&k, v[0], CornerLookup::default(), &[], &mut Brep::new())
            .unwrap_err();
        // a typed blend failure keeps the status of the bare `Upstream` (#13790)
        assert_eq!(e.upstream_status(), Some(SM_ERR_NULL_POINTER));
        // a corner in the table: no fillet/fillet edge at the vertex
        let corners = [FilletCorner::new(
            crate::blend::fillet_corner::p3::FilletCornerKind::FourByThree,
            None,
            None,
            None,
            1e-6,
            1e-3,
        )];
        let e = fb
            .calc_fillet_int_fillet(
                &k,
                v[0],
                CornerLookup::table(&corners),
                &[],
                &mut Brep::new(),
            )
            .unwrap_err();
        assert_eq!(
            failure(&e),
            (
                Some(&BlendFailure::Defect { why: NO_FXF_EDGE }),
                Some(SM_ERR_NULL_POINTER)
            )
        );
    }

    #[test]
    fn make_fillet_edge_needs_vertices_then_region() {
        let k = kernel();
        let (mut fb, v) = fb_with_points(&k, &[Point3::ZERO, Point3::new(1.0, 0.0, 0.0)]);
        assert_eq!(
            failure(&fb.make_fillet_edge(None, Some(v[1]), None).unwrap_err()),
            (
                Some(&BlendFailure::Defect {
                    why: NO_EDGE_VERTEX
                }),
                Some(SM_ERR_NULL_POINTER)
            )
        );
        // FilletBrep::new has its infinite region (SmBrep(), topology.brep_p3)
        fb.make_fillet_edge(Some(v[0]), Some(v[1]), None).unwrap();
    }

    #[test]
    fn make_rail_edgeuse_checks_solver_and_vertex_then_allocates() {
        let k = kernel();
        let (mut fb, v) = fb_with_points(&k, &[Point3::ZERO]);
        let g = fb.add_geom(FilletGeom::new(&k, None, FilletGeomType::Default).unwrap());
        let target = Brep::new();
        // NER(pFilletSolver)
        assert_eq!(
            failure(
                &fb.make_rail_edgeuse(
                    g,
                    0,
                    Some(v[0]),
                    OrientType::Same,
                    None,
                    CornerLookup::default(),
                    &[],
                    &target
                )
                .unwrap_err()
            ),
            (
                Some(&BlendFailure::Defect {
                    why: GEOM_NO_SOLVER
                }),
                Some(SM_ERR_NULL_POINTER)
            )
        );
        let solvers = [FilletSolver::new(1e-6, 1e-3, 1e-3)];
        fb.geom_mut(g).unwrap().solver = Some(FilletSolverId(0));
        // NER(pFilletVertex)
        assert_eq!(
            failure(
                &fb.make_rail_edgeuse(
                    g,
                    0,
                    None,
                    OrientType::Same,
                    None,
                    CornerLookup::default(),
                    &solvers,
                    &target
                )
                .unwrap_err()
            ),
            (
                Some(&BlendFailure::Defect {
                    why: NO_RAIL_VERTEX
                }),
                Some(SM_ERR_NULL_POINTER)
            )
        );
        // the edge use is allocated in the infinite region (SmBrep(), topology.brep_p3);
        // the bare fillet geometry then fails upstream, no longer as Unported
        assert_eq!(
            failure(
                &fb.make_rail_edgeuse(
                    g,
                    0,
                    Some(v[0]),
                    OrientType::Same,
                    None,
                    CornerLookup::default(),
                    &solvers,
                    &target
                )
                .unwrap_err()
            ),
            (
                Some(&BlendFailure::Defect { why: SOLVER_NO_EU }),
                Some(SM_ERR_NULL_POINTER)
            )
        );
    }

    #[test]
    fn trim_cliff_rails_rejects_other_types() {
        let k = kernel();
        let mut fb = FilletBrep::new();
        let g = fb.add_geom(FilletGeom::new(&k, None, FilletGeomType::Default).unwrap());
        assert_eq!(
            failure(&fb.trim_cliff_rails(&k, g, &[], &Brep::new()).unwrap_err()),
            (
                Some(&BlendFailure::Defect {
                    why: NOT_A_CLIFF_ROLLOVER
                }),
                Some(SM_ERR)
            )
        );
    }

    /// The body's face `surface` (no loops: the routines below read only its surface).
    fn face_with(target: &mut Brep, surface: Surface) -> FaceId {
        target
            .add_face_record(crate::topology::Face {
                surface: Some(surface),
                uv_domain: Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0),
                ..crate::topology::Face::new(crate::topology::ShellId::from_index(0))
            })
            .unwrap()
    }

    /// A split end on a curved support is cut by that face's surface, so a side edge
    /// whose other end is off the face cannot be built there: a refusal at the support
    /// face, no size deciding it, keeping upstream's `SM_ERR`. A planar support keeps
    /// the plane through the corner (and the rail search then fails on the missing
    /// rail, a defect).
    #[test]
    fn a_side_edge_leaving_a_curved_split_end_support_is_refused_at_the_face() {
        use crate::intersect::point_class::PointClassType;
        use crate::nurbs::b_spline_surface::BSplineSurface;
        let k = kernel();
        let p = Point3::new;
        let mut target = Brep::new();
        let twisted = BSplineSurface::create_bilinear_surface(
            p(0.0, 0.0, 0.0),
            p(1.0, 0.0, 0.0),
            p(0.0, 1.0, 0.0),
            p(1.0, 1.0, 1.0),
        )
        .unwrap();
        let curved = face_with(&mut target, Surface::from(twisted));
        let flat = BSplineSurface::create_bilinear_surface(
            p(0.0, 0.0, 0.0),
            p(1.0, 0.0, 0.0),
            p(0.0, 1.0, 0.0),
            p(1.0, 1.0, 0.0),
        )
        .unwrap();
        let planar = face_with(&mut target, Surface::from(flat));
        // one end on the twisted face, the other far above it
        let (mut fb, v) = fb_with_points(&k, &[Point3::ZERO, p(0.5, 0.5, 3.0)]);
        fb.fillet_vertex_mut(v[0])
            .unwrap()
            .set_point_class(PointClassType::Face, Some(EntityRef::Face(curved)));
        let err = fb
            .curved_split_end_support(&k, &mut target, [v[0], v[1]], 1e-3)
            .unwrap_err();
        assert_eq!(
            err.blend_failure(),
            Some(&BlendFailure::SplitEndSupportNotPlanar { face: curved }),
            "{err:?}"
        );
        assert_eq!(err.kind(), crate::error::ErrorKind::SplitEndNotPlanar);
        assert!(err.is_refusal() && !err.is_defect() && !err.sized());
        assert_eq!(err.upstream_status(), Some(SM_ERR));
        assert_eq!(err.entity(), Some(EntityRef::Face(curved)));

        // a planar support keeps the plane through the corner
        fb.fillet_vertex_mut(v[0])
            .unwrap()
            .set_point_class(PointClassType::Face, Some(EntityRef::Face(planar)));
        assert_eq!(
            fb.curved_split_end_support(&k, &mut target, [v[0], v[1]], 1e-3)
                .unwrap(),
            None
        );
        let err = fb.split_end_rail(v[0], &target).unwrap_err();
        assert_eq!(
            failure(&err),
            (
                Some(&BlendFailure::Defect {
                    why: SPLIT_END_NO_RAIL
                }),
                Some(SM_ERR_NULL_POINTER)
            )
        );
    }

    /// A fillet edge between two processed vertices along the body's edge `orig_edge`.
    fn edge_along(k: &Kernel, orig_edge: EdgeId) -> (FilletBrep, EdgeId) {
        let (mut fb, v) = fb_with_points(k, &[Point3::ZERO, Point3::new(1.0, 0.0, 0.0)]);
        let e = fb.make_fillet_edge(Some(v[0]), Some(v[1]), None).unwrap();
        for &v in &v {
            fb.fillet_vertex_mut(v)
                .unwrap()
                .set_status(FilStatus::Processed);
        }
        fb.fillet_edge_mut(e)
            .unwrap()
            .set_original_edge(Some(orig_edge));
        (fb, e)
    }

    /// An edge of the body with one face or none (a sheet's boundary) has no extension
    /// where two faces meet: the construction is not built, named at the edge with its
    /// face count, keeping upstream's `SM_ERR`.
    #[test]
    fn an_extended_edge_without_two_faces_is_not_built() {
        let k = kernel();
        let mut target = Brep::new();
        let a = target.add_vertex(Point3::ZERO).unwrap();
        let b = target.add_vertex(Point3::new(1.0, 0.0, 0.0)).unwrap();
        let te = target.add_edge(a, b).unwrap();
        let (mut fb, e) = edge_along(&k, te);
        let corners = [FilletCorner::new(
            crate::blend::fillet_corner::p3::FilletCornerKind::NByOne,
            Some(a),
            None,
            None,
            1e-3,
            1e-6,
        )];
        let err = fb
            .calc_edge_on_extended_edge(
                &k,
                e,
                Some(FilletCornerId(0)),
                CornerLookup::table(&corners),
                &target,
            )
            .unwrap_err();
        assert_eq!(
            err.blend_failure(),
            Some(&BlendFailure::ExtendedEdgeFaceCount { edge: te, faces: 0 }),
            "{err:?}"
        );
        assert_eq!(err.kind(), crate::error::ErrorKind::Unsupported);
        assert!(!err.is_refusal() && !err.is_defect());
        assert_eq!(err.upstream_status(), Some(SM_ERR));
        assert_eq!(err.entity(), Some(EntityRef::Edge(te)));
    }

    /// A tangent seam whose curve is not of a B-spline class (a Hermite curve here): the cap
    /// edge, a trimmed B-spline copy of it, is not built on that kind. An unsupported kind
    /// at the seam naming the kind, keeping the `SM_ERR_NULL_POINTER` of the `NER` it replaces.
    #[test]
    fn a_tangent_seam_of_a_kind_without_b_spline_is_an_unsupported_kind() {
        let k = kernel();
        let mut target = Brep::new();
        let (p0, p1) = (Point3::ZERO, Point3::new(1.0, 0.0, 0.0));
        let a = target.add_vertex(p0).unwrap();
        let b = target.add_vertex(p1).unwrap();
        let te = target.add_edge(a, b).unwrap();
        let hermite = Curve::from(HermiteCurve::new(
            p0,
            Vec3::new(1.0, 0.0, 0.0),
            p1,
            Vec3::new(1.0, 0.0, 0.0),
            3,
        ));
        let kind = hermite.type_string();
        target.edge_mut(te).unwrap().curve = Some(hermite);
        let (mut fb, e) = edge_along(&k, te);
        let corner = FilletCorner::new(
            crate::blend::fillet_corner::p3::FilletCornerKind::NByOne,
            Some(a),
            None,
            None,
            1e-3,
            1e-6,
        );
        let err = fb
            .calc_edge_on_tangent_seam(&k, e, &corner, &target, te)
            .unwrap_err();
        assert_eq!(
            err.blend_failure(),
            Some(&BlendFailure::CurveKindNotBuilt { edge: te, kind }),
            "{err:?}"
        );
        assert_eq!(err.kind(), crate::error::ErrorKind::Unsupported);
        assert!(!err.is_refusal() && !err.is_defect());
        assert_eq!(err.upstream_status(), Some(SM_ERR_NULL_POINTER));
        assert_eq!(err.entity(), Some(EntityRef::Edge(te)));
    }

    #[test]
    fn update_split_face_without_rail_is_null() {
        let k = kernel();
        let mut fb = FilletBrep::new();
        let g = fb.add_geom(FilletGeom::new(&k, None, FilletGeomType::Default).unwrap());
        assert_eq!(
            failure(
                &fb.update_geom_split_face(&k, g, None, None, &mut Brep::new(), &[])
                    .unwrap_err()
            ),
            (
                Some(&BlendFailure::Defect { why: GEOM_NO_RAIL }),
                Some(SM_ERR_NULL_POINTER)
            )
        );
    }

    /// The degree-1 rail (0,0,0) (1,0,0) (2,0,0), knots 0, 1, 2.
    fn polyline_rail() -> Curve {
        use crate::nurbs::b_spline_curve::p1::{BSplineCurveForm, CanonicalData, KnotType};
        let control = [
            Point3::new(0.0, 0.0, 0.0),
            Point3::new(1.0, 0.0, 0.0),
            Point3::new(2.0, 0.0, 0.0),
        ];
        Curve::from(
            BSplineCurve::create_canonical(&CanonicalData {
                dim: 3,
                degree: 1,
                control_points: &control,
                form: BSplineCurveForm::default(),
                knot_multiplicities: &[2, 1, 2],
                knots: &[0.0, 1.0, 2.0],
                knot_type: KnotType::default(),
                weights: None,
                trim: None,
            })
            .unwrap(),
        )
    }

    /// Fork tangency-labs/smlib@7d79866 (`sm_SnapRailEndToKnot`, WR-664): a vertex that
    /// drops 1e-8 before the rail's knot (SolidCraft's fillets/1207 r0.5 drop) trims at
    /// the knot, as one that drops 1e-8 after it from the other end does; 1e-3 away (more
    /// than the zone tolerance 1e-6) the drop stays, as does one with the knot outside
    /// the trim.
    #[test]
    fn rail_end_snaps_to_a_knot_within_the_zone_tolerance() {
        let k = kernel();
        let rail = polyline_rail();
        let whole = Extent1d::from_min_max(0.0, 2.0);
        let snap = |ivl: &Extent1d, start: bool, t: f64| {
            snap_rail_end_to_knot(&k, &rail, 1e-6, ivl, 1e-6, start, t).unwrap()
        };
        assert_eq!(snap(&whole, true, 1.0 - 1e-8), 1.0);
        assert_eq!(snap(&whole, false, 1.0 + 1e-8), 1.0);
        assert_eq!(snap(&whole, true, 1.0 - 1e-3), 1.0 - 1e-3);
        assert_eq!(snap(&whole, false, 1.0 + 1e-3), 1.0 + 1e-3);
        // the knot past the drop only: a start looks up, an end down
        assert_eq!(snap(&whole, true, 1.0 + 1e-8), 1.0 + 1e-8);
        assert_eq!(snap(&whole, false, 1.0 - 1e-8), 1.0 - 1e-8);
        // a knot at the trim's other end is not inside it
        let to_knot = Extent1d::from_min_max(0.0, 1.0);
        assert_eq!(snap(&to_knot, true, 1.0 - 1e-8), 1.0 - 1e-8);
        let from_knot = Extent1d::from_min_max(1.0, 2.0);
        assert_eq!(snap(&from_knot, false, 1.0 + 1e-8), 1.0 + 1e-8);
    }

    /// The degree-1 rail along x with knots at 0, `inner` and 2, at x = `speed` times each:
    /// its arc length is `speed` times its parameter.
    fn knot_rail(inner: &[f64], speed: f64) -> Curve {
        use crate::nurbs::b_spline_curve::p1::{BSplineCurveForm, CanonicalData, KnotType};
        let mut ts = vec![0.0];
        ts.extend_from_slice(inner);
        ts.push(2.0);
        let control: Vec<Point3> = ts
            .iter()
            .map(|&t| Point3::new(speed * t, 0.0, 0.0))
            .collect();
        let mut multiplicities = vec![1; ts.len()];
        multiplicities[0] = 2;
        multiplicities[ts.len() - 1] = 2;
        Curve::from(
            BSplineCurve::create_canonical(&CanonicalData {
                dim: 3,
                degree: 1,
                control_points: &control,
                form: BSplineCurveForm::default(),
                knot_multiplicities: &multiplicities,
                knots: &ts,
                knot_type: KnotType::default(),
                weights: None,
                trim: None,
            })
            .unwrap(),
        )
    }

    /// #19075: where two knots lie within the zone tolerance of the drop (2^-20 apart, as
    /// on `sphere_diff_3cylinders`' rails), the trim goes to the farther one; snapping to
    /// the nearer one left the 2^-20 span between them as the rail's end span. A drop
    /// 2.2e-8 past the second knot trims at x = 1 for an end, and one 2.2e-8 before the
    /// first knot at x = 1 + 2^-20 for a start: the rail from the drop to either knot is at
    /// most 9.8e-7 long, below the zone tolerance 1e-5. Where the farther knot is past the
    /// zone tolerance (2e-5 away) the trim stays on the nearer one, as before.
    ///
    /// Every length is the rail's from the drop, not the parameter's and not the step from
    /// the last knot taken: on a rail of speed 2 with knots 0.3 z apart in parameter
    /// (0.6 z along the rail), an end dropped 1e-9 past the third knot goes to the second
    /// (0.6 z + 2e-9 along the rail from the drop) and not to the first (1.2 z + 2e-9),
    /// where a parameter distance (0.6 z) or a step from the second (0.6 z) would take it;
    /// a start dropped before the first goes to the second too. A NaN drop takes no knot.
    #[test]
    fn rail_end_snaps_past_every_knot_within_the_zone_tolerance() {
        let k = kernel();
        let gap = 1.0 / 1_048_576.0; // 2^-20
        let close = knot_rail(&[1.0, 1.0 + gap], 1.0);
        let whole = Extent1d::from_min_max(0.0, 2.0);
        let zone = 1e-5;
        let snap = |rail: &Curve, start: bool, t: f64| {
            snap_rail_end_to_knot(&k, rail, 0.0, &whole, zone, start, t).unwrap()
        };
        assert_eq!(snap(&close, false, 1.0 + gap + 2.2e-8), 1.0);
        assert_eq!(snap(&close, true, 1.0 - 2.2e-8), 1.0 + gap);
        let apart = knot_rail(&[1.0, 1.0 + 2e-5], 1.0);
        assert_eq!(snap(&apart, false, 1.0 + 2e-5 + 2.2e-8), 1.0 + 2e-5);
        assert_eq!(snap(&apart, true, 1.0 - 2.2e-8), 1.0);

        let (first, second, third) = (1.0, 1.0 + 0.3 * zone, 1.0 + 0.6 * zone);
        let fast = knot_rail(&[first, second, third], 2.0);
        assert_eq!(snap(&fast, false, third + 1e-9), second);
        assert_eq!(snap(&fast, true, first - 1e-9), second);
        assert!(snap(&fast, false, f64::NAN).is_nan());
    }

    /// #32353: a rail of radius 2e-5 beside one of radius 4000, on one surface of revolution (a
    /// full turn, u from 0 to 1, a knot at each quarter), so the other rail's end moves 2e8 times
    /// as far as this one's. An end found 4e-6 along the small rail past the half turn stays: the
    /// knot there is within the zone tolerance 1e-5 along that rail, but 800 away along the
    /// other. One found 1e-11 along it (2e-3) stays too, and 2e-14 (4e-6) takes the knot. An end
    /// 1e-12 along it from the rail's own end, within the point's rounding, is that end.
    /// Where the part resolves nothing as wide as the other rail, every knot is taken.
    #[test]
    fn a_rail_far_shorter_than_the_other_takes_a_knot_only_with_the_whole_section() {
        use crate::curve::line::Line;
        use crate::nurbs::b_spline_surface::SurfParamType;
        use crate::surface::surf_of_revolution::SurfOfRevolution;
        let k = kernel();
        let (r, far_r) = (2e-5, 4000.0);
        let mut line = Line::from_points(Point3::new(r, 0.0, 1.0), Point3::new(far_r, 0.0, 0.0), 3);
        line.make_nurb().unwrap();
        let surface = Surface::from(
            SurfOfRevolution::create_canonical(&k, Curve::from(line), Point3::ZERO, Vec3::Z, false)
                .unwrap(),
        );
        let uv = surface.natural_uv_domain_with_nurb(&k).unwrap();
        let rail = surface
            .create_iso_parametric_curve(&k, SurfParamType::V, uv.min.y, 0.0, None, false)
            .unwrap()
            .curve;
        let whole = rail.natural_interval();
        assert_eq!((whole.min(), whole.max()), (0.0, 1.0));
        let zone = 1e-5;
        let snap = |start: bool, t: f64, app_tol: f64| {
            let across = (&surface, uv.max.y);
            snap_rail_end(&k, &rail, 0.0, &whole, zone, start, t, across, app_tol).unwrap()
        };
        let along = |d: f64| d / (2.0 * std::f64::consts::PI * r);
        for d in [4e-6, 1e-11] {
            assert_eq!(snap(false, 0.5 + along(d), zone), 0.5 + along(d));
            assert_eq!(snap(true, 0.5 - along(d), zone), 0.5 - along(d));
            assert_eq!(snap(false, 0.5 + along(d), 4000.0), 0.5);
        }
        assert_eq!(snap(false, 0.5 + along(2e-14), zone), 0.5);
        assert_eq!(snap(true, 0.5 - along(2e-14), zone), 0.5);
        // the rail's own ends (the point's rounding is 2e-12)
        assert_eq!(snap(false, 1.0 - along(1e-12), zone), 1.0);
        assert_eq!(snap(true, along(1e-12), zone), 0.0);
        assert_eq!(snap(false, 1.0 - along(1e-10), zone), 1.0 - along(1e-10));
    }

    /// The read-only pre-filter of the tangent-seam check on an extended edge: a box's
    /// edge meets its faces at 90 degrees, so it never can be a tangent seam and the
    /// B-rep is not copied for it; the edge where a round runs tangentially into a face
    /// can, and is checked in full.
    #[test]
    fn only_faces_meeting_near_tangentially_are_checked_in_full() {
        let mut k = Kernel::default();
        let mut b =
            crate::primitive::api_primitives::create_box(&mut k, Point3::ZERO, 4.0, 3.0, 2.0)
                .unwrap();
        let top_x = crate::topology::brep::p1::edges(&b, None)
            .unwrap()
            .into_iter()
            .find(|&e| {
                let [s, f] = b.edge(e).unwrap().vertices;
                let (s, f) = (b.vertex(s).unwrap().point, b.vertex(f).unwrap().point);
                s.z == 2.0 && f.z == 2.0 && s.y == 0.0 && f.y == 0.0
            })
            .unwrap();
        let sharp = |k: &Kernel, b: &Brep, e: EdgeId| {
            let faces = edge::faces(b, e, None).unwrap();
            let v = b.edge(e).unwrap().vertices[0];
            may_meet_tangentially(k, b, &faces, v, 11.0).unwrap()
        };
        assert!(!sharp(&k, &b, top_x));
        crate::blend::fillet_executive::api::fillet_edges(&mut k, &mut b, &[top_x], 0.5, 1, 1, 1.0)
            .unwrap();
        // the round's edge on the top face z = 2 (the line y = 0.5) meets it tangentially
        let seam = crate::topology::brep::p1::edges(&b, None)
            .unwrap()
            .into_iter()
            .find(|&e| {
                let [s, f] = b.edge(e).unwrap().vertices;
                let (s, f) = (b.vertex(s).unwrap().point, b.vertex(f).unwrap().point);
                (s.z - 2.0).abs() < 1e-9
                    && (f.z - 2.0).abs() < 1e-9
                    && (s.y - 0.5).abs() < 1e-9
                    && (f.y - 0.5).abs() < 1e-9
            })
            .unwrap();
        assert!(sharp(&k, &b, seam));
    }

    /// The cylinder of radius 10 about z, its seam at `seam_deg` degrees about z, and the
    /// plane z = 5: they meet in the circle a boss's foot edge lies on, closed, whose
    /// parameter starts and ends at the cylinder's seam.
    fn boss_and_floor(k: &Kernel, seam_deg: f64) -> [Surface; 2] {
        use crate::geom::axis2_placement::Axis2Placement;
        use crate::surface::cone::Cone;
        let t = seam_deg.to_radians();
        let frame = Axis2Placement::new(
            Point3::new(0.0, 0.0, 0.0),
            Vec3::new(det::cos(t), det::sin(t), 0.0),
            Vec3::new(-det::sin(t), det::cos(t), 0.0),
        );
        let mut cylinder = Cone::create_canonical_cylinder(k, &frame, 10.0).unwrap();
        let mut domain = Extent2d::default();
        domain.set_min_max_coords(0.0, 0.0, 360.0, 40.0).unwrap();
        cylinder.adjust_step_uv_domain(k, &domain).unwrap();
        let frame = Axis2Placement::new(
            Point3::new(0.0, 0.0, 5.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
        );
        let mut plane = Plane::create_canonical(&frame).unwrap();
        let mut domain = Extent2d::default();
        domain.set_min_max_coords(-30.0, -30.0, 30.0, 30.0).unwrap();
        plane.adjust_step_uv_domain(&domain).unwrap();
        [Surface::from(cylinder), Surface::from(plane)]
    }

    /// The point at `deg` degrees on the circle of [`boss_and_floor`].
    fn on_foot(deg: f64) -> Point3 {
        let t = deg.to_radians();
        Point3::new(10.0 * det::cos(t), 10.0 * det::sin(t), 5.0)
    }

    /// A turned-back rail's cap edge (`turned_back_arc`, not upstream) continues the foot edge
    /// N back past its vertex `far` (here at 0 degrees): it leaves `far` against N's tangent
    /// there. So it does at either end of the edge (rail 0's edge starts at `far`, rail 1's
    /// ends there), with N leaving either way round, with the seam at `far`, inside the edge
    /// or away from it, and for every angle the edge sweeps: also past a half turn, where the
    /// chord from the rail's end heads the short way round (the cap edge's heading before
    /// this). The edge is checked by its ends, by lying on the circle and by its length, 10
    /// times the angle it sweeps (the other way round differs by 10 (2 pi - 2 angles), at
    /// least 0.35 here).
    #[test]
    fn a_turned_back_cap_edge_continues_the_foot_edge_whatever_angle_it_sweeps() {
        let k = kernel();
        for seam in [0.0, 90.0, 200.0, 357.0] {
            let [cylinder, plane] = boss_and_floor(&k, seam);
            for n_way in [1.0, -1.0] {
                // N's tangent at `far`, at 0 degrees: along +y for N running up the angles
                let along_n = Vec3::new(0.0, n_way, 0.0);
                for swept in [10.0, 120.0, 179.0, 181.0, 240.0, 300.0, 350.0] {
                    // the rail's end, `swept` degrees from `far` the other way round from N
                    let rail_end = on_foot(-n_way * swept);
                    for far_at_start in [true, false] {
                        let ends = if far_at_start {
                            [on_foot(0.0), rail_end]
                        } else {
                            [rail_end, on_foot(0.0)]
                        };
                        let what = format!(
                            "seam {seam}, N {n_way:+}, swept {swept}, far at start {far_at_start}"
                        );
                        let curve = turned_back_arc(
                            &k,
                            ends,
                            far_at_start,
                            along_n,
                            [&cylinder, &plane],
                            1e-5,
                            2.0 * PI / 180.0,
                            false,
                        )
                        .unwrap_or_else(|e| panic!("{what}: {e:?}"))
                        .unwrap_or_else(|| panic!("{what}: no curve"));
                        let ivl = curve.natural_interval();
                        let start = curve.evaluate_point(&k, ivl.min()).unwrap();
                        let end = curve.evaluate_point(&k, ivl.max()).unwrap();
                        assert!(
                            start.distance(ends[0]) <= 1e-9,
                            "{what}: starts at {start:?}"
                        );
                        assert!(end.distance(ends[1]) <= 1e-9, "{what}: ends at {end:?}");
                        let n = 2000;
                        let mut last = start;
                        let mut length = 0.0;
                        for i in 1..=n {
                            let p = curve
                                .evaluate_point(&k, ivl.evaluate(f64::from(i) / f64::from(n)))
                                .unwrap();
                            let off = (det::hypot(p.x, p.y) - 10.0).abs().max((p.z - 5.0).abs());
                            assert!(off <= 1e-9, "{what}: {p:?} off the circle by {off}");
                            length += p.distance(last);
                            last = p;
                        }
                        let want = 10.0 * f64::to_radians(swept);
                        assert!(
                            (length - want).abs() <= 1e-4,
                            "{what}: length {length}, want {want}"
                        );
                    }
                }
            }
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
