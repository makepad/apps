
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
            .calc_fillet_int_fillet(&k, v[0], CornerLookup::default(), &[], &Brep::new())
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
            .calc_fillet_int_fillet(&k, v[0], CornerLookup::default(), &[], &Brep::new())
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
            .calc_fillet_int_fillet(&k, v[0], CornerLookup::table(&corners), &[], &Brep::new())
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

    /// A bevel's split end on a support that is not planar: the split end is cut by a plane,
    /// so the construction is not built there. A refusal at the support face, no size
    /// deciding it, keeping upstream's `SM_ERR`; a planar support passes the check (and
    /// then fails on the missing rail, a defect).
    #[test]
    fn a_split_end_on_a_curved_support_is_refused_at_the_face() {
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
        let (mut fb, v) = fb_with_points(&k, &[Point3::ZERO]);
        fb.fillet_vertex_mut(v[0])
            .unwrap()
            .set_point_class(PointClassType::Face, Some(EntityRef::Face(curved)));
        let err = fb.planar_split_end_rail(&k, v[0], &target).unwrap_err();
        assert_eq!(
            err.blend_failure(),
            Some(&BlendFailure::SplitEndSupportNotPlanar { face: curved }),
            "{err:?}"
        );
        assert_eq!(err.kind(), crate::error::ErrorKind::SplitEndNotPlanar);
        assert!(err.is_refusal() && !err.is_defect() && !err.sized());
        assert_eq!(err.upstream_status(), Some(SM_ERR));
        assert_eq!(err.entity(), Some(EntityRef::Face(curved)));

        fb.fillet_vertex_mut(v[0])
            .unwrap()
            .set_point_class(PointClassType::Face, Some(EntityRef::Face(planar)));
        let err = fb.planar_split_end_rail(&k, v[0], &target).unwrap_err();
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
