
    use super::*;
    use crate::curve::line::Line;
    use crate::geom::extent1d::Extent1d;
    use crate::geom::extent2d::Extent2d;
    use crate::math::Vec2;
    use crate::nurbs::b_spline_curve::BSplineCurve;
    use crate::nurbs::crv_basic::Curve as NurbCurve;
    use crate::nurbs::math::{CPoint, NOW};
    use crate::surface::plane::Plane;
    use crate::topology::{
        Edge, Edgeuse, EdgeuseOwner, Face, FaceId, Faceuse, FaceuseId, Loop, Loopuse, LoopuseId,
        LoopuseStart, Region, RegionId, Shell, ShellId, Vertex, VertexId,
    };

    /// A degree-3 trim with only 2 control points: its basis fails to evaluate.
    fn bad_trim() -> Curve {
        let pw = vec![
            CPoint::new(1.0, 2.0, 0.0, NOW),
            CPoint::new(3.0, 4.0, 0.0, NOW),
        ];
        let cur = NurbCurve::new(pw, 3, vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0]).unwrap();
        Curve::from(BSplineCurve::from_nurb(cur, 2, false))
    }

    #[test]
    fn failed_trim_evaluation_is_returned() {
        let k = Kernel::default();
        let trim = bad_trim();
        assert!(trim.evaluate(&k, 0.0, 1, false, true).is_err());
        // the failure is returned (SM_POC_UNKNOWN at the caller)
        let mut pt_der = [Vec3::new(1.0, 2.0, 0.0), Vec3::new(0.0, 2.0, 0.0)];
        assert!(eval_with_tangent(&k, &trim, 0.0, OrientType::Same, &mut pt_der).is_err());
    }

    fn plane() -> Surface {
        Surface::from(Plane::new(
            Vec3::ZERO,
            Vec3::X,
            Vec3::Y,
            Vec2::new(1.0, 1.0),
            &Extent2d::from_bounds(-20.0, -20.0, 20.0, 20.0),
        ))
    }

    fn trim(a: [f64; 2], b: [f64; 2]) -> Curve {
        let pw = vec![
            CPoint::new(a[0], a[1], 0.0, NOW),
            CPoint::new(b[0], b[1], 0.0, NOW),
        ];
        let cur = NurbCurve::new(pw, 1, vec![0.0, 0.0, 1.0, 1.0]).unwrap();
        Curve::from(BSplineCurve::from_nurb(cur, 2, false))
    }

    /// A one-face B-rep on `surface` whose loop is the square `[-5, 5]^2`
    /// counter-clockwise (or clockwise) as 4 line edges, each edge use with its UV
    /// trim curve (except the ones in `without_trim`).
    fn square(surface: Surface, ccw: bool, without_trim: &[usize]) -> Brep {
        let mut v = [[-5.0, -5.0], [5.0, -5.0], [5.0, 5.0], [-5.0, 5.0]];
        if !ccw {
            v.reverse();
        }
        let mut b = Brep::new();
        b.add_region_record(Region {
            in_brep: true,
            ..Region::default()
        })
        .unwrap();
        b.add_shell_record(Shell {
            faces: vec![FaceId::from_index(0)],
            region: Some(RegionId::from_index(0)),
            ..Shell::default()
        })
        .unwrap();
        b.add_face_record(Face {
            loops: vec![LoopId::from_index(0)],
            surface: Some(surface),
            faceuse: Some(FaceuseId::from_index(0)),
            tolerance: 1e-6,
            ..Face::new(ShellId::from_index(0))
        })
        .unwrap();
        b.add_loop_record(Loop {
            face: FaceId::from_index(0),
            edges: Vec::new(),
            loopuse: Some(LoopuseId::from_index(0)),
        })
        .unwrap();
        b.add_faceuse_record(Faceuse {
            shell: Some(ShellId::from_index(0)),
            face: Some(FaceId::from_index(0)),
            mate: None,
            orientation: OrientType::Same,
            loopuses: vec![LoopuseId::from_index(0)],
            ..Faceuse::default()
        })
        .unwrap();
        b.add_loopuse_record(Loopuse {
            faceuse: Some(FaceuseId::from_index(0)),
            loop_: Some(LoopId::from_index(0)),
            mate: None,
            start: LoopuseStart::Edgeuse(Some(EdgeuseId::from_index(0))),
            orientation: OrientType::Same,
        })
        .unwrap();
        for i in 0..4_u32 {
            let (p, q) = (v[i as usize], v[(i as usize + 1) % 4]);
            b.add_vertex_record(Vertex {
                point: Vec3::new(p[0], p[1], 0.0),
                tolerance: 1e-6,
                ..Vertex::default()
            })
            .unwrap();
            b.add_edge_record(Edge {
                vertices: [VertexId::from_index(i), VertexId::from_index((i + 1) % 4)],
                edgeuses: vec![EdgeuseId::from_index(i)],
                interval: Extent1d::from_min_max(0.0, 1.0),
                tolerance: 1e-6,
                curve: Some(Curve::from(Line::from_points(
                    Vec3::new(p[0], p[1], 0.0),
                    Vec3::new(q[0], q[1], 0.0),
                    3,
                ))),
            })
            .unwrap();
            b.add_edgeuse_record(Edgeuse {
                edge: Some(EdgeId::from_index(i)),
                owner: EdgeuseOwner::Loopuse(Some(LoopuseId::from_index(0))),
                ccw: Some(EdgeuseId::from_index((i + 1) % 4)),
                cw: Some(EdgeuseId::from_index((i + 3) % 4)),
                orientation: OrientType::Same,
                uv_trim_curve: (!without_trim.contains(&(i as usize))).then(|| trim(p, q)),
                ..Edgeuse::default()
            })
            .unwrap();
        }
        b
    }

    /// A one-face B-rep on [`plane`] whose loop is the regular `n`-gon of radius 5 about
    /// the origin, counter-clockwise, its first corner at `angle`, each edge use with its
    /// UV trim: [`square`] with `n` sides.
    fn polygon(n: u32, angle: f64) -> Brep {
        let corner = |i: u32| {
            let a = angle + 2.0 * crate::math::PI * f64::from(i % n) / f64::from(n);
            [
                5.0 * crate::math::det::cos(a),
                5.0 * crate::math::det::sin(a),
            ]
        };
        let mut b = square(plane(), true, &[]);
        let ids = |i: u32| (EdgeuseId::from_index(i % n), VertexId::from_index(i % n));
        for i in 0..n {
            let (p, q) = (corner(i), corner(i + 1));
            let vertex = Vertex {
                point: Vec3::new(p[0], p[1], 0.0),
                tolerance: 1e-6,
                ..Vertex::default()
            };
            let edge = Edge {
                vertices: [ids(i).1, ids(i + 1).1],
                edgeuses: vec![ids(i).0],
                interval: Extent1d::from_min_max(0.0, 1.0),
                tolerance: 1e-6,
                curve: Some(Curve::from(Line::from_points(
                    Vec3::new(p[0], p[1], 0.0),
                    Vec3::new(q[0], q[1], 0.0),
                    3,
                ))),
            };
            let edgeuse = Edgeuse {
                edge: Some(EdgeId::from_index(i)),
                owner: EdgeuseOwner::Loopuse(Some(LoopuseId::from_index(0))),
                ccw: Some(ids(i + 1).0),
                cw: Some(ids(i + n - 1).0),
                orientation: OrientType::Same,
                uv_trim_curve: Some(trim(p, q)),
                ..Edgeuse::default()
            };
            if i < 4 {
                *b.vertex_mut(VertexId::from_index(i)).unwrap() = vertex;
                *b.edge_mut(EdgeId::from_index(i)).unwrap() = edge;
                *b.edgeuse_mut(EdgeuseId::from_index(i)).unwrap() = edgeuse;
            } else {
                b.add_vertex_record(vertex).unwrap();
                b.add_edge_record(edge).unwrap();
                b.add_edgeuse_record(edgeuse).unwrap();
            }
        }
        b
    }

    /// #12063: the walk steps along only the edge uses near the point's quadrant
    /// boundaries, not every edge use of the loop (a gear's outer loop holds a few edges
    /// per tooth, and is classified at a few points per tooth), and answers as before.
    #[test]
    fn a_walk_steps_along_the_edge_uses_near_the_point_only() {
        for n in [8, 64, 512] {
            // a first corner off the axes, so that every edge use but those crossing an
            // axis through the centre lies in one quadrant of it
            let mut b = polygon(n, 0.1);
            let k = Kernel::default();
            let mut walk = |uv: [f64; 2]| {
                k.work_counters.reset();
                let r = contains_uv_point(
                    &k,
                    &mut b,
                    LoopId::from_index(0),
                    None,
                    Point2::new(uv[0], uv[1]),
                    0.0,
                )
                .unwrap();
                (r.containment, k.work_counters.loop_walk_edge_uses())
            };
            // the centre: each axis through it crosses the loop twice
            let (inside, stepped) = walk([0.0, 0.0]);
            assert_eq!(inside, PointContainment::Inside, "{n}-gon");
            assert!(stepped <= 4, "{n}-gon: {stepped} edge uses stepped along");
            // far outside: the axes through it cross the loop at most twice each
            let (outside, stepped) = walk([20.0, 30.0]);
            assert_eq!(outside, PointContainment::Outside, "{n}-gon");
            assert!(stepped <= 4, "{n}-gon: {stepped} edge uses stepped along");
            // near a side, inside and outside, and on it (its midpoint)
            let a = 0.1 + crate::math::PI / f64::from(n);
            let mid = 5.0 * crate::math::det::cos(crate::math::PI / f64::from(n));
            let at = |r: f64| [r * crate::math::det::cos(a), r * crate::math::det::sin(a)];
            assert_eq!(walk(at(0.99 * mid)).0, PointContainment::Inside, "{n}-gon");
            assert_eq!(walk(at(1.01 * mid)).0, PointContainment::Outside, "{n}-gon");
            let (on, stepped) = walk(at(mid));
            assert_eq!(on, PointContainment::OnBoundary, "{n}-gon");
            assert!(stepped <= 6, "{n}-gon: {stepped} edge uses stepped along");
        }
    }

    fn contains(b: &mut Brep, uv: [f64; 2]) -> Result<UvContainment> {
        contains_uv_point(
            &Kernel::default(),
            b,
            LoopId::from_index(0),
            None,
            Point2::new(uv[0], uv[1]),
            0.0,
        )
    }

    #[test]
    fn issue_2009_unevaluable_trim_is_unknown() {
        // tangency-labs/smlib 7a35f33 (SmLoop::ContainsUVPoint): a trim point that
        // cannot be evaluated is not classified (SM_POC_UNKNOWN), where upstream ignores
        // the failed evaluation (its outputs keep their values) and classifies on.
        let mut b = square(plane(), true, &[]);
        b.edgeuse_mut(EdgeuseId::from_index(3))
            .unwrap()
            .uv_trim_curve = Some(Curve::from(BSplineCurve::new(2)));
        let k = Kernel::default();
        let r = contains_uv_point(
            &k,
            &mut b,
            LoopId::from_index(0),
            None,
            Point2::new(0.0, 0.0),
            0.0,
        )
        .unwrap();
        assert_eq!(r, UvContainment::of(PointContainment::Unknown));
    }

    #[test]
    fn square_inside_outside_on() {
        let mut b = square(plane(), true, &[]);
        let r = contains(&mut b, [0.0, 0.0]).unwrap();
        assert_eq!(r.containment, PointContainment::Inside);
        assert_eq!(r.orientation, OrientType::Same);
        let r = contains(&mut b, [8.0, 1.0]).unwrap();
        assert_eq!(r.containment, PointContainment::Outside);
        assert_eq!(r.on_edge, None);
        let r = contains(&mut b, [5.0, 0.0]).unwrap();
        assert_eq!(r.containment, PointContainment::OnBoundary);
        assert_eq!(r.on_edge, Some(EdgeId::from_index(1)));
        assert!((r.edge_param - 0.5).abs() < 1e-12);

        let mut b = square(plane(), false, &[]);
        let r = contains(&mut b, [1.0, -2.0]).unwrap();
        assert_eq!(r.containment, PointContainment::Inside);
        assert_eq!(r.orientation, OrientType::Opposite);
    }

    /// The square's winding hull is its box. Every point the hull excludes on a grid
    /// around it walks to an answer other than inside, and a point inside is not
    /// excluded; a point on a side of the surface's domain is never excluded.
    #[test]
    fn a_winding_hull_excludes_only_points_the_walk_finds_not_inside() {
        let b = square(plane(), true, &[]);
        let hull = WindingHull::of(&Kernel::default(), &b, LoopId::from_index(0)).unwrap();
        assert!(hull.excludes(Point2::new(8.0, 1.0), false));
        assert!(!hull.excludes(Point2::new(8.0, 1.0), true));
        assert!(!hull.excludes(Point2::new(0.0, 0.0), false));
        assert!(!hull.excludes(Point2::new(5.0, 0.0), false));
        let mut excluded = 0;
        for i in -17..=17 {
            for j in -17..=17 {
                let uv = [f64::from(i) * 0.7, f64::from(j) * 0.7];
                let r = contains(&mut b.clone_standing_for_self().unwrap(), uv).unwrap();
                if hull.excludes(Point2::new(uv[0], uv[1]), false) {
                    excluded += 1;
                    assert_ne!(r.containment, PointContainment::Inside, "{uv:?}");
                }
                if r.containment == PointContainment::Inside {
                    assert!(!hull.excludes(Point2::new(uv[0], uv[1]), false));
                }
            }
        }
        assert!(excluded > 500, "{excluded}");
    }

    /// The same with line trims (a line's points over its edge's interval lie between
    /// its ends): the hull is their ends' box.
    #[test]
    fn a_winding_hull_of_line_trims_excludes_only_not_inside_points() {
        let mut b = square(plane(), true, &[]);
        let v = [[-5.0, -5.0], [5.0, -5.0], [5.0, 5.0], [-5.0, 5.0]];
        for i in 0..4_usize {
            let (p, q) = (v[i], v[(i + 1) % 4]);
            b.edgeuse_mut(EdgeuseId::from_index(i as u32))
                .unwrap()
                .uv_trim_curve = Some(Curve::from(Line::from_points(
                Vec3::new(p[0], p[1], 0.0),
                Vec3::new(q[0], q[1], 0.0),
                2,
            )));
        }
        let k = Kernel::default();
        let Some(hull) = WindingHull::of(&k, &b, LoopId::from_index(0)) else {
            return; // a line trim the walk cannot evaluate over [0, 1]: no hull, nothing to check
        };
        for i in -17..=17 {
            for j in -17..=17 {
                let uv = [f64::from(i) * 0.7, f64::from(j) * 0.7];
                if hull.excludes(Point2::new(uv[0], uv[1]), false) {
                    let r = contains(&mut b.clone_standing_for_self().unwrap(), uv).unwrap();
                    assert_ne!(r.containment, PointContainment::Inside, "{uv:?}");
                }
            }
        }
        assert!(hull.excludes(Point2::new(8.0, 1.0), false));
        assert!(!hull.excludes(Point2::new(0.0, 0.0), false));
    }

    /// No hull where the walk could fail, build a trim or read past what the box holds.
    #[test]
    fn no_winding_hull_where_the_walk_could_do_more() {
        let l = LoopId::from_index(0);
        // a missing trim (the walk would make it)
        assert_eq!(
            WindingHull::of(&Kernel::default(), &square(plane(), true, &[3]), l),
            None
        );
        // a trim whose basis does not evaluate
        let mut b = square(plane(), true, &[]);
        b.edgeuse_mut(EdgeuseId::from_index(3))
            .unwrap()
            .uv_trim_curve = Some(bad_trim());
        assert_eq!(WindingHull::of(&Kernel::default(), &b, l), None);
        // a face without surface, and a vertex loop
        let mut b = square(plane(), true, &[]);
        b.face_mut(FaceId::from_index(0)).unwrap().surface = None;
        assert_eq!(WindingHull::of(&Kernel::default(), &b, l), None);
        let mut b = square(plane(), true, &[]);
        b.loopuse_mut(LoopuseId::from_index(0)).unwrap().start = LoopuseStart::Vertexuse(None);
        assert_eq!(WindingHull::of(&Kernel::default(), &b, l), None);
        // an edge interval past its trim's domain
        let mut b = square(plane(), true, &[]);
        b.edge_mut(EdgeId::from_index(2)).unwrap().interval = Extent1d::from_min_max(0.0, 1.5);
        assert_eq!(WindingHull::of(&Kernel::default(), &b, l), None);
    }

    /// No hull for a trim evaluated past its domain (it may extrapolate out of its
    /// control points' box) or one with a positive knot gap short enough for the
    /// evaluators' divisor guards (its evaluation may fail and read an undefined point).
    #[test]
    fn no_winding_hull_where_a_trim_may_leave_its_box() {
        let l = LoopId::from_index(0);
        let k = Kernel::default();
        let mut b = square(plane(), true, &[]);
        let mut out_of_bounds = BSplineCurve::from_nurb(
            NurbCurve::new(
                vec![
                    CPoint::new(-5.0, 5.0, 0.0, NOW),
                    CPoint::new(-5.0, -5.0, 0.0, NOW),
                ],
                1,
                vec![0.0, 0.0, 1.0, 1.0],
            )
            .unwrap(),
            2,
            false,
        );
        out_of_bounds.set_out_of_bounds_enabled(true);
        b.edgeuse_mut(EdgeuseId::from_index(3))
            .unwrap()
            .uv_trim_curve = Some(Curve::from(out_of_bounds));
        assert_eq!(WindingHull::of(&k, &b, l), None);

        let mut b = square(plane(), true, &[]);
        let nurb = NurbCurve::new(
            vec![
                CPoint::new(-5.0, 5.0, 0.0, NOW),
                CPoint::new(-5.0, 0.0, 0.0, NOW),
                CPoint::new(-5.0, -5.0, 0.0, NOW),
            ],
            1,
            vec![0.0, 0.0, 0.5, 1.0, 1.0],
        )
        .unwrap();
        let mut short_gap = BSplineCurve::from_nurb(nurb, 2, false);
        // (set on the curve as built, whose construction may tidy so close a knot)
        let knots = short_gap.nurb.as_mut().unwrap().knots_mut();
        knots[2] = 1e-15;
        assert_eq!(*knots, [0.0, 0.0, 1e-15, 1.0, 1.0]);
        b.edgeuse_mut(EdgeuseId::from_index(3))
            .unwrap()
            .uv_trim_curve = Some(Curve::from(short_gap));
        assert_eq!(WindingHull::of(&k, &b, l), None);
    }

    /// A copy of loop `l`'s face's surface (as the face's point classification gives
    /// the walk) and the face.
    fn surface_of(b: &Brep, l: LoopId) -> (Surface, FaceId) {
        let f = b.loop_(l).unwrap().face;
        let surface = b.face(f).unwrap().surface.as_ref().unwrap();
        (surface.clone_for_evaluation().unwrap(), f)
    }

    /// The walk exclusion's values at `uv` for loop `l`'s face.
    fn exclusion_at(k: &Kernel, b: &Brep, l: LoopId, uv: [f64; 2]) -> Option<WalkExclusion> {
        let (surface, f) = surface_of(b, l);
        WalkExclusion::at(k, b, f, &surface, Point2::new(uv[0], uv[1]))
    }

    /// Whether loop `l`'s walk from `uv` is left out, checking that the walk it leaves
    /// out answers neither inside nor on the loop; returns that and the walk's answer.
    fn left_out_and_walk(b: &Brep, l: LoopId, uv: [f64; 2]) -> (bool, PointContainment) {
        let k = Kernel::default();
        let left_out = exclusion_at(&k, b, l, uv).is_some_and(|x| x.excludes(&k, b, l));
        let (surface, _) = surface_of(b, l);
        let mut walked = b.clone_standing_for_self().unwrap();
        let r = contains_uv_point(
            &k,
            &mut walked,
            l,
            Some(&surface),
            Point2::new(uv[0], uv[1]),
            0.0,
        )
        .unwrap();
        if left_out {
            assert!(
                !matches!(
                    r.containment,
                    PointContainment::Inside | PointContainment::OnBoundary
                ),
                "{uv:?}: {r:?}"
            );
        }
        (left_out, r.containment)
    }

    /// The square of line edges with B-spline trims, on a plane whose UV is its (x, y):
    /// every walk the exclusion leaves out on a grid around it, and at points across its
    /// right side by fractions and multiples of the walk's tolerance, answers neither
    /// inside nor on it. A point just outside the hull's padding (the walk's UV tolerance
    /// `1e-6` and the rounding pad `1e-6 (1 + 10 + 5 + 5)`) is left out; a point within
    /// the tolerance of the side is walked and is on it.
    #[test]
    fn a_walk_exclusion_leaves_out_only_walks_off_a_square() {
        let b = square(plane(), true, &[]);
        let l = LoopId::from_index(0);
        let mut uvs = Vec::new();
        for i in -17..=17 {
            for j in -17..=17 {
                uvs.push([f64::from(i) * 0.7, f64::from(j) * 0.7]);
            }
        }
        for d in [
            0.0, 1e-7, 5e-7, 1e-6, 2e-6, 1e-5, 2.1e-5, 2.3e-5, 1e-4, 1e-2,
        ] {
            uvs.extend([[5.0 + d, 1.3], [5.0 - d, 1.3], [-0.4, -5.0 - d]]);
        }
        let mut left_out = 0;
        for &uv in &uvs {
            left_out += usize::from(left_out_and_walk(&b, l, uv).0);
        }
        assert!(left_out > 500, "{left_out}");
        assert!(left_out_and_walk(&b, l, [5.0 + 3e-5, 1.3]).0);
        assert_eq!(
            left_out_and_walk(&b, l, [5.0 + 5e-7, 1.3]),
            (false, PointContainment::OnBoundary)
        );
        assert_eq!(
            left_out_and_walk(&b, l, [0.0, 0.0]),
            (false, PointContainment::Inside)
        );
    }

    /// Puts loop 0 of the square B-rep `b` (face 0) as the inner loop of the outer
    /// square `[-30, 10]^2` (loop 1), with vertex uses on every edge use.
    fn hold_in_outer_square(b: &mut Brep) {
        let l = LoopId::from_index(0);
        let o = [[-30.0, -30.0], [10.0, -30.0], [10.0, 10.0], [-30.0, 10.0]];
        b.add_loop_record(Loop {
            face: FaceId::from_index(0),
            edges: Vec::new(),
            loopuse: Some(LoopuseId::from_index(1)),
        })
        .unwrap();
        b.add_loopuse_record(Loopuse {
            faceuse: Some(FaceuseId::from_index(0)),
            loop_: Some(LoopId::from_index(1)),
            mate: None,
            start: LoopuseStart::Edgeuse(Some(EdgeuseId::from_index(4))),
            orientation: OrientType::Same,
        })
        .unwrap();
        for i in 0..4_u32 {
            let ix = 4 + i;
            let p = Vec3::new(o[i as usize][0], o[i as usize][1], 0.0);
            let q = Vec3::new(
                o[((i + 1) % 4) as usize][0],
                o[((i + 1) % 4) as usize][1],
                0.0,
            );
            b.add_vertex_record(Vertex {
                point: p,
                tolerance: 1e-6,
                ..Vertex::default()
            })
            .unwrap();
            b.add_edge_record(Edge {
                vertices: [
                    VertexId::from_index(ix),
                    VertexId::from_index(4 + (i + 1) % 4),
                ],
                edgeuses: vec![EdgeuseId::from_index(ix)],
                interval: Extent1d::from_min_max(0.0, 1.0),
                tolerance: 1e-6,
                curve: Some(Curve::from(Line::from_points(p, q, 3))),
            })
            .unwrap();
            b.add_edgeuse_record(Edgeuse {
                edge: Some(EdgeId::from_index(ix)),
                owner: EdgeuseOwner::Loopuse(Some(LoopuseId::from_index(1))),
                ccw: Some(EdgeuseId::from_index(4 + (i + 1) % 4)),
                cw: Some(EdgeuseId::from_index(4 + (i + 3) % 4)),
                orientation: OrientType::Same,
                uv_trim_curve: Some(Curve::from(Line::from_points(p, q, 2))),
                ..Edgeuse::default()
            })
            .unwrap();
        }
        let f = FaceId::from_index(0);
        b.face_mut(f).unwrap().loops = vec![LoopId::from_index(1), l];
        b.faceuse_mut(FaceuseId::from_index(0)).unwrap().loopuses =
            vec![LoopuseId::from_index(1), LoopuseId::from_index(0)];
        b.face_mut(f).unwrap().uv_domain = Extent2d::from_bounds(-30.0, -30.0, 10.0, 10.0);
        for i in 0..8_u32 {
            let vu = b
                .add_vertexuse_record(crate::topology::Vertexuse {
                    vertex: Some(VertexId::from_index(i)),
                    owner: crate::topology::VertexuseOwner::Edgeuse(Some(EdgeuseId::from_index(i))),
                    ..crate::topology::Vertexuse::default()
                })
                .unwrap();
            b.edgeuse_mut(EdgeuseId::from_index(i)).unwrap().vertexuse = Some(vu);
        }
    }

    /// Face 0's point classification at `uv` (`SmFace::PointClassify`, every loop) with
    /// the shortcuts on and off, as debug text.
    fn classified_on_and_off(b: &Brep, uv: [f64; 2]) -> (String, String) {
        let classify = |memo: bool| {
            let mut k = Kernel::new(&crate::kernel::KernelOptions::default());
            k.memoize_curve_caches = memo;
            let mut copy = b.clone_standing_for_self().unwrap();
            let mut pc =
                crate::intersect::point_class::PointClassification::<crate::EntityRef>::new(1e-6);
            let r = crate::query::face::p2::point_classify(
                &k,
                &mut copy,
                FaceId::from_index(0),
                Point2::new(uv[0], uv[1]),
                &mut pc,
                crate::query::face::p2::PointClassifyOptions::default(),
            );
            format!("{r:?} {pc:?}")
        };
        (classify(true), classify(false))
    }

    /// A loop with an edge whose interval is within `SM_EFF_ZERO` (the square
    /// `[-20, -10]^2` clockwise, its first 10-long side parameterised over `[0, 5e-13]`):
    /// the walk does not step along it and tests the next chord from the undefined
    /// point, finding `(-5, -5)`, far outside the square, on the first edge. Such a loop
    /// has no hull, so it is walked, and a face holding it as an inner loop of an outer
    /// square classifies the point the same with the shortcut on and off.
    #[test]
    fn a_loop_with_an_edge_the_walk_does_not_step_along_has_no_hull() {
        let mut b = square(plane(), true, &[]);
        let v = [
            [-20.0, -10.0],
            [-10.0, -10.0],
            [-10.0, -20.0],
            [-20.0, -20.0],
        ];
        for i in 0..4_usize {
            let p = Vec3::new(v[i][0], v[i][1], 0.0);
            let q = Vec3::new(v[(i + 1) % 4][0], v[(i + 1) % 4][1], 0.0);
            let (end, max) = if i == 0 {
                (p + (q - p) / 5e-13, 5e-13)
            } else {
                (q, 1.0)
            };
            b.vertex_mut(VertexId::from_index(i as u32)).unwrap().point = p;
            let e = b.edge_mut(EdgeId::from_index(i as u32)).unwrap();
            e.interval = Extent1d::from_min_max(0.0, max);
            e.curve = Some(Curve::from(Line::from_points(p, end, 3)));
            b.edgeuse_mut(EdgeuseId::from_index(i as u32))
                .unwrap()
                .uv_trim_curve = Some(Curve::from(Line::from_points(p, end, 2)));
        }
        let (k, l, uv) = (Kernel::default(), LoopId::from_index(0), [-5.0, -5.0]);
        assert_eq!(WindingHull::of(&k, &b, l), None);
        assert!(!exclusion_at(&k, &b, l, uv).is_some_and(|x| x.excludes(&k, &b, l)));
        let walk = contains(&mut b.clone_standing_for_self().unwrap(), uv).unwrap();
        assert_eq!(walk.containment, PointContainment::OnBoundary);
        hold_in_outer_square(&mut b);
        let (on, off) = classified_on_and_off(&b, uv);
        assert_eq!(on, off);
    }

    /// A loop whose trims are unclamped B-splines (degree 1, knots `[-1, 0.25, 0.75, 2]`,
    /// so the convex hull property holds only over `[0.25, 0.75]`) over edge intervals
    /// `[0, 1]`: they extrapolate past their control points to the diamond
    /// `(-20, -15) (-15, -10) (-10, -15) (-15, -20)`, the hole. `(-11, -15)` is inside it
    /// and outside the control points' box `[-18.75, -11.25]^2`. Such a loop has no hull,
    /// so it is walked (inside), and the face holding it as a hole of the outer square
    /// classifies the point the same (outside the face) with the shortcut on and off. The
    /// plane is turned an eighth of a turn so the 3D edges' boxes do not reach the point
    /// either: only the hull's domain decides.
    #[test]
    fn a_loop_of_unclamped_trims_past_their_hull_domain_has_no_hull() {
        let k = Kernel::default();
        let mut b = square(plane(), true, &[]);
        let v = [
            [-20.0, -15.0],
            [-15.0, -10.0],
            [-10.0, -15.0],
            [-15.0, -20.0],
        ];
        for i in 0..4_usize {
            let p = Vec3::new(v[i][0], v[i][1], 0.0);
            let q = Vec3::new(v[(i + 1) % 4][0], v[(i + 1) % 4][1], 0.0);
            b.vertex_mut(VertexId::from_index(i as u32)).unwrap().point = p;
            let e = b.edge_mut(EdgeId::from_index(i as u32)).unwrap();
            e.interval = Extent1d::from_min_max(0.0, 1.0);
            e.curve = Some(Curve::from(Line::from_points(p, q, 3)));
            let (a, c) = (p * 0.75 + q * 0.25, p * 0.25 + q * 0.75);
            let nurb = NurbCurve::new(
                vec![
                    CPoint::new(a.x, a.y, 0.0, NOW),
                    CPoint::new(c.x, c.y, 0.0, NOW),
                ],
                1,
                vec![-1.0, 0.25, 0.75, 2.0],
            )
            .unwrap();
            let trim = Curve::from(BSplineCurve::from_nurb(nurb, 2, false));
            // the trim is the edge's line in UV over [0, 1] (as the walk evaluates it)
            for j in 0..=20 {
                let t = f64::from(j) / 20.0;
                let at = trim.evaluate(&k, t, 1, false, true).unwrap()[0];
                assert!(at.distance(p + (q - p) * t) < 1e-12, "edge {i} at {t}");
            }
            b.edgeuse_mut(EdgeuseId::from_index(i as u32))
                .unwrap()
                .uv_trim_curve = Some(trim);
        }
        let (l, uv) = (LoopId::from_index(0), [-11.0, -15.0]);
        assert_eq!(WindingHull::of(&k, &b, l), None);
        let walk = contains(&mut b.clone_standing_for_self().unwrap(), uv).unwrap();
        assert_eq!(walk.containment, PointContainment::Inside);
        hold_in_outer_square(&mut b);
        // the turned plane, with every vertex and edge moved onto it
        let turned = Surface::from(Plane::new(
            Vec3::ZERO,
            Vec3::new(1.0, -1.0, 0.0),
            Vec3::new(1.0, 1.0, 0.0),
            Vec2::new(1.0, 1.0),
            &Extent2d::from_bounds(-40.0, -40.0, 40.0, 40.0),
        ));
        let on_plane = |p: Vec3| turned.evaluate_point(&k, Point2::new(p.x, p.y)).unwrap();
        for i in 0..8_u32 {
            let vertex = b.vertex_mut(VertexId::from_index(i)).unwrap();
            vertex.point = on_plane(vertex.point);
            let edge = b.edge_mut(EdgeId::from_index(i)).unwrap();
            let line = edge.curve.as_ref().unwrap();
            let (p, q) = (
                on_plane(line.evaluate_point(&k, 0.0).unwrap()),
                on_plane(line.evaluate_point(&k, 1.0).unwrap()),
            );
            edge.curve = Some(Curve::from(Line::from_points(p, q, 3)));
        }
        b.face_mut(FaceId::from_index(0)).unwrap().surface = Some(turned);
        let (on, off) = classified_on_and_off(&b, uv);
        assert_eq!(on, off);
        assert!(off.contains("point_class: Unknown"), "{off}");
    }

    /// A loop with an unclamped circle edge, as a file can hold one (a quarter arc read
    /// back with its NURB replaced by a degree-2 rational one on knots
    /// `[-2, -1, 0, 1, 2, 3]`, the edge over `[0.1, 0.9]`, which reaches `x = 1`):
    /// `CalculateBoundingBox` refines its single span as if clamped and ends its box at
    /// `x = 0.7071`, so its box does not hold the curve. The drop's box is the circle's
    /// control points', which does: `(1.00001, 0)`, within the edge's tolerance `2e-5` of
    /// the circle, is walked and on it, and the face classifies it the same (on the edge)
    /// with the shortcut on and off.
    #[test]
    fn a_loop_with_an_unclamped_circle_edge_is_walked_near_it() {
        use crate::curve::ellipse::Ellipse;
        use crate::geom::axis2_placement::Axis2Placement;
        use crate::topology::database_io::{DatabaseReader, DatabaseWriter, FileType, InputStream};
        let k = Kernel::default();
        let s = std::f64::consts::FRAC_1_SQRT_2;
        let frame = Axis2Placement::new(Vec3::ZERO, Vec3::X, Vec3::Y);
        let arc = Ellipse::create_canonical_circle(
            &k,
            &frame,
            1.0,
            Some(&Extent1d::from_min_max(-45.0, 45.0)),
            None,
        )
        .unwrap();
        let nurb = NurbCurve::new(
            vec![
                CPoint::new(2.0 * s - 1.0, -2.0 * s, 0.0, 2.0 - s),
                CPoint::new(1.0, 0.0, 0.0, s),
                CPoint::new(2.0 * s - 1.0, 2.0 * s, 0.0, 2.0 - s),
            ],
            2,
            vec![-2.0, -1.0, 0.0, 1.0, 2.0, 3.0],
        )
        .unwrap();
        // the arc as written, its base NURB swapped for the unclamped one, read back
        let mut full = DatabaseWriter::open_for_write(FileType::Binary);
        arc.write_to_db(&mut full, 30).unwrap();
        let mut base = DatabaseWriter::open_for_write(FileType::Binary);
        arc.base().write_to_db(&mut base, 30).unwrap();
        let mut replacement = DatabaseWriter::open_for_write(FileType::Binary);
        BSplineCurve::from_nurb(nurb, 3, false)
            .write_to_db(&mut replacement, 30)
            .unwrap();
        let mut bytes = full.into_bytes();
        bytes.truncate(bytes.len() - base.bytes().len());
        bytes.extend_from_slice(replacement.bytes());
        let mut reader = DatabaseReader::with_stream(FileType::Binary, InputStream::new(bytes));
        let curve = Curve::from(Ellipse::read_from_db(&k, &mut reader, 3, 30, true).unwrap());
        let trim_nurb = NurbCurve::new(
            vec![
                CPoint::new(s, -s, 0.0, 1.0),
                CPoint::new((s + 1.0) / 2.0, -s / 2.0, 0.0, (1.0 + s) / 2.0),
                CPoint::new((s + 1.0) / 2.0, 0.0, 0.0, (1.0 + s) / 2.0),
                CPoint::new((s + 1.0) / 2.0, s / 2.0, 0.0, (1.0 + s) / 2.0),
                CPoint::new(s, s, 0.0, 1.0),
            ],
            2,
            vec![0.0, 0.0, 0.0, 0.5, 0.5, 1.0, 1.0, 1.0],
        )
        .unwrap();
        let trim_curve = || Curve::from(BSplineCurve::from_nurb(trim_nurb.clone(), 2, false));
        let ivl = Extent1d::from_min_max(0.1, 0.9);
        // the circle and its trim agree over the interval and reach x = 1
        for j in 0..=20 {
            let t = 0.1 + 0.8 * f64::from(j) / 20.0;
            let p = curve.evaluate_point(&k, t).unwrap();
            assert!(p.distance(trim_curve().evaluate_point(&k, t).unwrap()) < 1e-12);
            assert!((p.x * p.x + p.y * p.y - 1.0).abs() < 1e-12);
        }
        assert!((curve.evaluate_point(&k, 0.5).unwrap().x - 1.0).abs() < 1e-12);
        // a quad closed by three lines past the arc's ends
        let p = curve.evaluate_point(&k, 0.1).unwrap();
        let q = curve.evaluate_point(&k, 0.9).unwrap();
        let v = [p, q, q * 0.67 + p * 0.33, q * 0.33 + p * 0.67];
        let mut b = square(plane(), true, &[]);
        let mut edge_curve = Some(curve);
        for i in 0..4 {
            let (p, q) = (v[i], v[(i + 1) % 4]);
            b.vertex_mut(VertexId::from_index(i as u32)).unwrap().point = p;
            let e = b.edge_mut(EdgeId::from_index(i as u32)).unwrap();
            e.tolerance = 2e-5;
            let trim = if i == 0 {
                e.interval = ivl;
                e.curve = edge_curve.take();
                trim_curve()
            } else {
                e.curve = Some(Curve::from(Line::from_points(p, q, 3)));
                Curve::from(Line::from_points(p, q, 2))
            };
            b.edgeuse_mut(EdgeuseId::from_index(i as u32))
                .unwrap()
                .uv_trim_curve = Some(trim);
        }
        let (l, uv) = (LoopId::from_index(0), [1.00001, 0.0]);
        assert!(!exclusion_at(&k, &b, l, uv).is_some_and(|x| x.excludes(&k, &b, l)));
        let walk = contains(&mut b.clone_standing_for_self().unwrap(), uv).unwrap();
        assert_eq!(walk.containment, PointContainment::OnBoundary);
        hold_in_outer_square(&mut b);
        let (on, off) = classified_on_and_off(&b, uv);
        assert_eq!(on, off);
        assert!(off.contains("point_class: Edge"), "{off}");
    }

    /// A line edge whose NURB domain is within `SM_EFF_ZERO` (`[0, 1e-13]`, analytic
    /// domain `[0, 1]`, scale 10, from `(-5, -5)` along X): it evaluates between
    /// `x = -5` and `5`, but its drop converts the infinite line's foot to a NURB
    /// parameter that need not invert the evaluation and accepts `(8, -5)`, past the
    /// segment on its line, at distance 0. The exclusion mirrors that drop, so the loop
    /// is walked for such a point (the walk makes the drop only where the edge's box
    /// reaches, `curve_box_reaches`, so it is the walk that answers), and the face
    /// classifies it the same with the shortcut on and off.
    #[test]
    fn a_point_on_a_line_edges_infinite_line_is_walked() {
        let k = Kernel::default();
        let mut b = square(plane(), true, &[]);
        let nurb = NurbCurve::new(
            vec![
                CPoint::new(-5.0, -5.0, 0.0, NOW),
                CPoint::new(5.0, -5.0, 0.0, NOW),
            ],
            1,
            vec![0.0, 0.0, 1e-13, 1e-13],
        )
        .unwrap();
        let line = Line::from_parts(
            BSplineCurve::from_nurb(nurb, 3, false),
            Vec3::new(-5.0, -5.0, 0.0),
            Vec3::X,
            Extent1d::from_min_max(0.0, 1.0),
            10.0,
            false,
        );
        let (uv, l) = ([8.0, -5.0], LoopId::from_index(0));
        let point = Vec3::new(uv[0], uv[1], 0.0);
        let e = b.edge_mut(EdgeId::from_index(0)).unwrap();
        e.curve = Some(Curve::from(line));
        let dropped = e
            .curve
            .as_ref()
            .unwrap()
            .drop_point(
                &k,
                &e.interval,
                point,
                None,
                e.tolerance,
                None,
                SolverOperation::Intersect,
            )
            .unwrap();
        assert!(
            dropped.success,
            "the drop accepts the point past the segment"
        );
        assert!(!drop_cannot_reach(e, point));
        assert!(!exclusion_at(&k, &b, l, uv).is_some_and(|x| x.excludes(&k, &b, l)));
        hold_in_outer_square(&mut b);
        let (on, off) = classified_on_and_off(&b, uv);
        assert_eq!(on, off);
    }

    /// A line edge whose direction is shorter than `SM_EFF_ZERO` (`(1e-13, 0, 0)`, scale
    /// `1.3e14`, analytic domain `[1, 2]`, from `(-5, -5)`): `line_point_distance` takes
    /// such a vector for a point and reports 13 from `(8, -5)`, but the drop clamps its
    /// foot and evaluates a point of the line at `(8, -5)`, distance 0. The point is on
    /// the line, so it is walked (on the edge), and the face classifies it the same with
    /// the shortcut on and off.
    #[test]
    fn a_line_edge_with_a_tiny_direction_bounds_by_its_line() {
        let k = Kernel::default();
        let mut b = square(plane(), true, &[]);
        let nurb = NurbCurve::new(
            vec![
                CPoint::new(-5.0, -5.0, 0.0, NOW),
                CPoint::new(5.0, -5.0, 0.0, NOW),
            ],
            1,
            vec![0.0, 0.0, 1.0, 1.0],
        )
        .unwrap();
        let line = Line::from_parts(
            BSplineCurve::from_nurb(nurb, 3, false),
            Vec3::new(-5.0, -5.0, 0.0),
            Vec3::new(1e-13, 0.0, 0.0),
            Extent1d::from_min_max(1.0, 2.0),
            1.3e14,
            false,
        );
        let (uv, l) = ([8.0, -5.0], LoopId::from_index(0));
        let point = Vec3::new(uv[0], uv[1], 0.0);
        let e = b.edge_mut(EdgeId::from_index(0)).unwrap();
        e.curve = Some(Curve::from(line));
        let dropped = e
            .curve
            .as_ref()
            .unwrap()
            .drop_point(
                &k,
                &e.interval,
                point,
                None,
                e.tolerance,
                None,
                SolverOperation::Intersect,
            )
            .unwrap();
        assert!(dropped.success, "the drop finds the point on the line");
        assert!(!drop_cannot_reach(e, point));
        assert!(!exclusion_at(&k, &b, l, uv).is_some_and(|x| x.excludes(&k, &b, l)));
        let walk = contains(&mut b.clone_standing_for_self().unwrap(), uv).unwrap();
        assert_eq!(walk.containment, PointContainment::OnBoundary);
        hold_in_outer_square(&mut b);
        let (on, off) = classified_on_and_off(&b, uv);
        assert_eq!(on, off);
    }

    /// Line edges whose directions underflow or overflow a norm (`(d, 0, 0)` with
    /// `d = 1e-13, 1e-160, 1e-161, 1e160`, scale `13 / d`, analytic domain `[1, 2]`,
    /// either way round, written to a file and read back): wherever the exclusion says
    /// the drop of `(8, -5)` cannot succeed, it does not, and the face classifies the
    /// point the same with the shortcut on and off.
    #[test]
    fn a_line_edges_exclusion_holds_for_extreme_directions() {
        use crate::topology::database_io::{DatabaseReader, DatabaseWriter, FileType, InputStream};
        let k = Kernel::default();
        let uv = [8.0, -5.0];
        let point = Vec3::new(uv[0], uv[1], 0.0);
        for d in [1e-13_f64, 1e-160, 1e-161, 1e160] {
            for inside_out in [false, true] {
                let mut b = square(plane(), true, &[]);
                let nurb = NurbCurve::new(
                    vec![
                        CPoint::new(-5.0, -5.0, 0.0, NOW),
                        CPoint::new(5.0, -5.0, 0.0, NOW),
                    ],
                    1,
                    vec![0.0, 0.0, 1.0, 1.0],
                )
                .unwrap();
                let line = Line::from_parts(
                    BSplineCurve::from_nurb(nurb, 3, false),
                    Vec3::new(-5.0, -5.0, 0.0),
                    Vec3::new(d, 0.0, 0.0),
                    Extent1d::from_min_max(1.0, 2.0),
                    13.0 / d,
                    inside_out,
                );
                let mut writer = DatabaseWriter::open_for_write(FileType::Binary);
                line.write_to_db(&mut writer, 30).unwrap();
                let mut reader = DatabaseReader::with_stream(
                    FileType::Binary,
                    InputStream::new(writer.into_bytes()),
                );
                let line = Line::read_from_db(&mut reader, 3, 30).unwrap();
                let e = b.edge_mut(EdgeId::from_index(0)).unwrap();
                e.curve = Some(Curve::from(line));
                let dropped = e
                    .curve
                    .as_ref()
                    .unwrap()
                    .drop_point(
                        &k,
                        &e.interval,
                        point,
                        None,
                        e.tolerance,
                        None,
                        SolverOperation::Intersect,
                    )
                    .unwrap();
                let case = format!("d {d:e}, inside out {inside_out}");
                assert!(!(drop_cannot_reach(e, point) && dropped.success), "{case}");
                hold_in_outer_square(&mut b);
                let (on, off) = classified_on_and_off(&b, uv);
                assert_eq!(on, off, "{case}");
            }
        }
    }

    /// A point on a side of the surface's natural domain is always walked (the walk then
    /// reads the loop's corners and the surface's poles): the same point off the sides of
    /// a larger domain is left out.
    #[test]
    fn a_walk_exclusion_walks_a_point_on_a_side_of_the_domain() {
        let k = Kernel::default();
        let l = LoopId::from_index(0);
        let b = square(plane(), true, &[]);
        assert!(exclusion_at(&k, &b, l, [8.0, 1.0]).is_some_and(|x| x.excludes(&k, &b, l)));
        let on_side = Surface::from(Plane::new(
            Vec3::ZERO,
            Vec3::X,
            Vec3::Y,
            Vec2::new(1.0, 1.0),
            &Extent2d::from_bounds(-8.0, -8.0, 8.0, 8.0),
        ));
        let b = square(on_side, true, &[]);
        assert_eq!(exclusion_at(&k, &b, l, [8.0, 1.0]), None);
    }

    /// Edge curves that are B-splines keep the walk (a B-spline's drop may answer from an
    /// analytic replacement the edge's box does not hold), though the hull rules the
    /// point out.
    #[test]
    fn a_walk_exclusion_walks_loops_of_b_spline_edges() {
        let k = Kernel::default();
        let l = LoopId::from_index(0);
        let mut b = square(plane(), true, &[]);
        let v = [[-5.0, -5.0], [5.0, -5.0], [5.0, 5.0], [-5.0, 5.0]];
        for i in 0..4_usize {
            b.edge_mut(EdgeId::from_index(i as u32)).unwrap().curve =
                Some(trim(v[i], v[(i + 1) % 4]));
        }
        assert!(
            WindingHull::of(&k, &b, l).is_some_and(|h| h.excludes(Point2::new(8.0, 1.0), false))
        );
        for uv in [[8.0, 1.0], [0.0, 30.0], [-12.0, -12.0]] {
            assert!(!left_out_and_walk(&b, l, uv).0, "{uv:?}");
        }
    }

    /// A circle's loop (an ellipse edge, as a hole's loop is made): every walk left out
    /// on a grid over and around the face's domain answers neither inside nor on it, and
    /// most walks off the circle's box are left out.
    #[test]
    fn a_walk_exclusion_leaves_out_only_walks_off_a_circle() {
        use crate::curve::ellipse::Ellipse;
        use crate::geom::axis2_placement::Axis2Placement;
        let mut k = Kernel::default();
        let frame = Axis2Placement::new(Vec3::new(3.0, -2.0, 0.0), Vec3::X, Vec3::Y);
        let circle = Ellipse::create_canonical_circle(&k, &frame, 2.0, None, None).unwrap();
        let b = crate::primitive::api_trim_ops::create_planar_faces(&mut k, &[Curve::from(circle)])
            .unwrap();
        let f = b.face_list()[0];
        let l = b.face(f).unwrap().loops[0];
        let lu = b.loop_(l).unwrap().loopuse.unwrap();
        for eu in eu1::loopuse_edgeuses(&b, lu).unwrap() {
            let edge = b.edge(edge_of(&b, eu).unwrap()).unwrap();
            assert!(matches!(
                edge.curve.as_ref().unwrap().kind(),
                crate::curve::curve::CurveKind::Ellipse(_)
            ));
        }
        let domain = b.face(f).unwrap().uv_domain;
        let (lo, hi) = (domain.min(), domain.max());
        let mut left_out = 0;
        for i in -20..=60 {
            for j in -20..=60 {
                let uv = [
                    lo.x + (hi.x - lo.x) * f64::from(i) / 40.0,
                    lo.y + (hi.y - lo.y) * f64::from(j) / 40.0,
                ];
                left_out += usize::from(left_out_and_walk(&b, l, uv).0);
            }
        }
        assert!(left_out > 3000, "{left_out}");
    }

    /// A circle's loop whose ellipse edge has a NURB with decreasing knots, as a file
    /// can hold one: the convex hull property does not hold for it, so its control
    /// points' box certifies nothing, and a point far from the box, which is left out
    /// with the knots in order, is walked.
    #[test]
    fn a_loop_with_an_ellipse_edge_of_decreasing_knots_is_walked() {
        use crate::curve::ellipse::Ellipse;
        use crate::geom::axis2_placement::Axis2Placement;
        let mut k = Kernel::default();
        let frame = Axis2Placement::new(Vec3::new(3.0, -2.0, 0.0), Vec3::X, Vec3::Y);
        let circle = Ellipse::create_canonical_circle(&k, &frame, 2.0, None, None).unwrap();
        let mut b = crate::primitive::api_trim_ops::create_planar_faces(
            &mut k,
            &[Curve::from(circle.clone())],
        )
        .unwrap();
        let f = b.face_list()[0];
        let l = b.face(f).unwrap().loops[0];
        let lu = b.loop_(l).unwrap().loopuse.unwrap();
        let e = edge_of(&b, eu1::loopuse_edgeuses(&b, lu).unwrap()[0]).unwrap();
        let domain = b.face(f).unwrap().uv_domain;
        let (lo, hi) = (domain.min(), domain.max());
        let uv = [hi.x + 10.0 * (hi.x - lo.x), hi.y + 10.0 * (hi.y - lo.y)];
        let point = surface_of(&b, l)
            .0
            .evaluate_point(&k, Point2::new(uv[0], uv[1]))
            .unwrap();
        assert!(drop_cannot_reach(b.edge(e).unwrap(), point));
        assert!(exclusion_at(&k, &b, l, uv).is_some_and(|x| x.excludes(&k, &b, l)));

        let mut unordered = circle;
        let knots = unordered.base_mut().nurb.as_mut().unwrap().knots_mut();
        let i = (3..knots.len() - 4)
            .find(|&i| knots[i] < knots[i + 1])
            .unwrap();
        knots.swap(i, i + 1);
        b.edge_mut(e).unwrap().curve = Some(Curve::from(unordered));
        assert!(!drop_cannot_reach(b.edge(e).unwrap(), point));
        assert!(!exclusion_at(&k, &b, l, uv).is_some_and(|x| x.excludes(&k, &b, l)));
    }

    #[test]
    fn vertex_loop_face_and_missing_trim() {
        // a loop use without edge uses (a vertex loop) contains nothing
        let mut b = square(plane(), true, &[]);
        b.loopuse_mut(LoopuseId::from_index(0)).unwrap().start = LoopuseStart::Vertexuse(None);
        let r = contains(&mut b, [0.0, 0.0]).unwrap();
        assert_eq!(r, UvContainment::of(PointContainment::Outside));

        // a face without surface cannot classify
        let mut b = square(plane(), true, &[]);
        b.face_mut(FaceId::from_index(0)).unwrap().surface = None;
        let r = contains(&mut b, [0.0, 0.0]).unwrap();
        assert_eq!(r.containment, PointContainment::Unknown);

        // a missing trim curve is made (GetOrCreateUVTrimCurve): the lines drop onto the
        // plane or the creation defers on a callee that is not ported yet, but the
        // missing curve itself is not a stub
        let mut b = square(plane(), true, &[3]);
        let r = contains(&mut b, [0.0, 0.0]);
        assert!(!matches!(
            r,
            Err(SolidError::Unported {
                unit: "topology.edgeuse_p3",
                ..
            })
        ));
    }

    #[test]
    fn corner_boundaries_and_poles() {
        // a point on a domain side with the loop on that side reaches GetSingularities
        let dom = Extent2d::from_bounds(-5.0, -5.0, 5.0, 5.0);
        let s2 = Surface::from(Plane::new(
            Vec3::ZERO,
            Vec3::X,
            Vec3::Y,
            Vec2::new(1.0, 1.0),
            &dom,
        ));
        let mut b = square(s2, true, &[]);
        // a plane has no singular sides, so GetSingularities is wired and no longer defers
        let r = contains(&mut b, [-5.0, 0.0]);
        assert!(!matches!(r, Err(SolidError::Unported { .. })));
    }

    #[test]
    fn prepared_walk_keeps_lazy_trim_order() {
        let k = Kernel::default();
        // The final trim is read first. The first edge's 3D drop then exits before
        // needing its missing trim or the missing trims of later edge uses.
        let mut b = square(plane(), true, &[0, 1, 2]);
        let prepared = contains_uv_point_with_topology(
            &k,
            &mut QueryTopology::Prepared(&b),
            LoopId::from_index(0),
            None,
            Point2::new(0.0, -5.0),
            0.0,
        )
        .unwrap();
        assert_eq!(prepared.containment, PointContainment::OnBoundary);
        assert_eq!(prepared.on_edge, Some(EdgeId::from_index(0)));
        assert_eq!(prepared, contains(&mut b, [0.0, -5.0]).unwrap());
        for i in 0..3 {
            assert!(b
                .edgeuse(EdgeuseId::from_index(i))
                .unwrap()
                .uv_trim_curve
                .is_none());
        }

        // Conversely, a missing final trim is needed even for that same 3D drop.
        let b = square(plane(), true, &[3]);
        assert!(matches!(
            contains_uv_point_with_topology(
                &k,
                &mut QueryTopology::Prepared(&b),
                LoopId::from_index(0),
                None,
                Point2::new(0.0, -5.0),
                0.0,
            ),
            Err(SolidError::Unported {
                unit: "topology.edgeuse_p3",
                ..
            })
        ));
    }

    #[test]
    fn quadrants() {
        let o = Point3::ZERO;
        assert_eq!(calc_quad_num(o, Point3::new(1.0, 1.0, 0.0)), 0);
        assert_eq!(calc_quad_num(o, Point3::new(-1.0, 1.0, 0.0)), 1);
        assert_eq!(calc_quad_num(o, Point3::new(-1.0, -1.0, 0.0)), 2);
        assert_eq!(calc_quad_num(o, Point3::new(1.0, -1.0, 0.0)), 3);
        assert_eq!(calc_quad_num(o, o), 0);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
