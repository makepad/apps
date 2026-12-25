
    use super::*;

    #[test]
    fn shared_rows_reject_weight_changes_at_large_model_scale() {
        let knots = [0.0, 0.0, 0.0, 1.0, 1.0, 1.0];
        let a = [
            [-1e6, 0.0, 0.0, 1.0],
            [0.0, 1e6, 0.0, 1.0],
            [1e6, 0.0, 0.0, 1.0],
        ];
        let mut b = a;
        // 2^-30, a weight change far below the tolerance.
        let w = 1.0 + 1.0 / 1_073_741_824.0;
        b[1] = [0.0, 1e6 * w, 0.0, w];
        assert!(!same_row((&knots, &a), (&knots, &b), false));
        assert!(same_row((&knots, &a), (&knots, &a), false));
    }

    #[test]
    fn shared_rows_reject_rulings_that_diverge_at_an_extended_cap() {
        let knots = [0.0, 0.0, 1.0, 1.0];
        let a = [[0.0, 0.0, 0.0, 1.0], [0.0, 0.0, 1.0, 1.0]];
        let b = [[0.0, 0.0, 0.0, 1.0], [0.0, 0.75e-6, 1.0, 1.0]];
        assert!(!same_row((&knots, &a), (&knots, &b), false));
        let reversed = [a[1], a[0]];
        assert!(same_row((&knots, &a), (&knots, &reversed), true));
    }

    #[test]
    // The plane x=2 is tangent to the cylindrical spline wall; moving it to x=1
    // makes the new wall cross it, so the executive must mate rather than extend.
    fn transverse_net_meeting_marks_the_edge_for_mating() {
        use super::super::{net_pair_piece, Dv, PieceBound};
        let k = Kernel::default();
        let a = net(&k, &quarter_cylinder());
        let b = net(&k, &plane_net_at_x(1.0));
        let p = [1.0, 1.5, 1.5].map(Ivl::from);
        let section = Moving {
            p,
            p_rate: [Ivl::from(0.0); 3],
            t: [0.0, 0.0, 1.0].map(Ivl::from),
            t_rate: [Ivl::from(0.0); 3],
        };
        let hit = section_nets_meet(&a, &b, &section, &section, Ivl::from(0.0), &Cell::new(None))
            .unwrap()
            .unwrap();
        assert!(hit.2, "a transverse intersection must select mating");
        assert!(hit.0 >= 3.0_f64.sqrt() - 1.5);
        let edge = (
            Dv::constant(Vec3::new(1.0, 1.5, 1.5)),
            Dv::constant(Vec3::Z),
        );
        let piece = net_pair_piece(edge, edge, Ivl::from(0.0), &a, &b, &Cell::new(None)).unwrap();
        assert!(matches!(piece, PieceBound::Value { crosses: true, .. }));
    }

    /// A bilinear net over three rows in u and two in v whose middle row is at height
    /// `middle`: a plane at 0, a crease in u at its knot otherwise (degree 1: the knot of
    /// multiplicity 1 is C0).
    fn creased(middle: f64) -> Nurbs {
        let mut pw = Vec::new();
        for (x, z) in [(0.0, 0.0), (1.0, middle), (2.0, 0.0)] {
            for y in [0.0, 1.0] {
                pw.extend([x, y, z, 1.0]);
            }
        }
        Nurbs {
            p: 1,
            q: 1,
            nu: 3,
            nv: 2,
            u: vec![0.0, 0.0, 1.0, 2.0, 2.0],
            v: vec![0.0, 0.0, 1.0, 1.0],
            pw,
        }
    }

    /// An offset of a base whose normal turns across a C0 knot jumps there, and is not
    /// taken as a net; a flat base, or a distance of nought, is.
    #[test]
    fn an_offset_is_continuous_only_across_joins_of_the_base_that_keep_its_normal() {
        assert!(offset_is_continuous(&creased(0.0), 0.5, 1e-6));
        assert!(!offset_is_continuous(&creased(0.75), 0.5, 1e-6));
        assert!(offset_is_continuous(&creased(0.75), 0.0, 1e-6));
    }
    use crate::nurbs::b_spline_surface::BSplineSurface;
    use crate::nurbs::math::{CPoint, NOW};
    use crate::nurbs::srf_basic::Surface as Patch;

    /// The quarter of the cylinder r 2 about z from (2, 0) to (0, 2), z from 0 to 3, as its
    /// bare rational net: u along the arc (degree 2), v along the axis (degree 1), both on
    /// [0, 1].
    fn quarter_cylinder() -> Surface {
        let w = core::f64::consts::FRAC_1_SQRT_2;
        let row = |x: f64, y: f64, w: f64| {
            vec![
                CPoint::new(x * w, y * w, 0.0, w),
                CPoint::new(x * w, y * w, 3.0 * w, w),
            ]
        };
        let net = vec![row(2.0, 0.0, 1.0), row(2.0, 2.0, w), row(0.0, 2.0, 1.0)];
        let patch = Patch::new(
            net,
            2,
            1,
            vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            vec![0.0, 0.0, 1.0, 1.0],
        )
        .unwrap();
        Surface::from(BSplineSurface::from_gw_nurb(&patch))
    }

    /// A saddle as a bilinear net: corners (0, 0, 0), (10, 0, 0), (0, 10, −5), (10, 10, 5),
    /// so `z = v (10 u − 5)`: the plane z = 0 holds its row v = 0 (y = 0) and its line
    /// u = ½ (x = 5).
    fn saddle() -> Surface {
        let row =
            |x: f64, z1: f64| vec![CPoint::new(x, 0.0, 0.0, NOW), CPoint::new(x, 10.0, z1, NOW)];
        let patch = Patch::new(
            vec![row(0.0, -5.0), row(10.0, 5.0)],
            1,
            1,
            vec![0.0, 0.0, 1.0, 1.0],
            vec![0.0, 0.0, 1.0, 1.0],
        )
        .unwrap();
        Surface::from(BSplineSurface::from_gw_nurb(&patch))
    }

    /// A boundary row on a plane is the corner's only where it passes the corner's vertex:
    /// the saddle's row v = 0 lies on z = 0, which also holds its line x = 5; at a vertex on
    /// that line, (5, 8, 0), the row is no curve of the corner and is not taken, at a vertex
    /// on the row, (3, 0, 0) or its end (0, 0, 0), it is (`BoxSide::VMin`, 2).
    #[test]
    fn a_row_on_the_plane_is_the_corners_only_through_its_vertex() {
        let k = Kernel::default();
        let n = net(&k, &saddle());
        let plane = super::super::Tangent {
            point: Vec3::ZERO,
            normal: Vec3::Z,
            raw: Vec3::Z,
        };
        assert!(n
            .rows_through(plane, 1e-6, Vec3::new(5.0, 8.0, 0.0))
            .unwrap()
            .is_empty());
        assert_eq!(
            n.rows_through(plane, 1e-6, Vec3::new(3.0, 0.0, 0.0))
                .unwrap(),
            vec![2]
        );
        assert_eq!(n.rows_through(plane, 1e-6, Vec3::ZERO).unwrap(), vec![2]);
    }

    /// The net x = 0 ends at z = 5. A plane parallel to that row's plane and apart
    /// from it cannot make a corner. A plane tilted by less than the angular tolerance
    /// still cuts the row: z = 5 + (d - y)/1024 crosses it `d` from the vertex, even
    /// on the extension beyond y = 5.
    #[test]
    fn a_row_meets_a_nearly_parallel_plane_but_not_a_disjoint_one() {
        use super::super::{corner_with_net, CornerMeeting, Tangent};
        let k = Kernel::default();
        let wall = net(&k, &plane_net_at_x(0.0));
        let p = Vec3::new(0.0, 0.0, 5.0);
        let plane = |point, raw: Vec3| Tangent {
            point,
            normal: raw.unitize().unwrap(),
            raw,
        };
        let cap = plane(p, Vec3::Z);
        let slope = 1.0 / 1024.0;
        for crossing in [None, Some(1.0), Some(6.0)] {
            let other = match crossing {
                None => plane(p + Vec3::Z * slope, -Vec3::Z),
                Some(d) => plane(p + Vec3::Z * (d * slope), Vec3::new(0.0, slope, 1.0)),
            };
            for (a, b) in [(cap, other), (other, cap)] {
                let mut horizons = Vec::new();
                let hit = corner_with_net(p, a, b, &wall, 0.01, 1e-6, &mut horizons).unwrap();
                if let Some(d) = crossing {
                    assert!(
                        matches!(hit, CornerMeeting::Within(r) if (d..d + 1e-8).contains(&r)),
                        "{hit:?}"
                    );
                    let ball = super::super::planes_apart_near(a, b, 1e-6).unwrap();
                    assert!(ball.radius < (ball.pivot - Vec3::new(0.0, d, 5.0)).length());
                } else {
                    assert_eq!(hit, CornerMeeting::Nowhere);
                }
                assert!(horizons.is_empty());
            }
        }
    }

    /// The closed rim is inside the separation ball, but the planes really do meet at
    /// y = 64. The corner must pass the finite ball back to the full-face check, not
    /// declare the planes globally parallel. The bottom of this wall is outside it.
    #[test]
    fn a_disjoint_closed_row_records_the_limit_of_the_separation() {
        use super::super::{corner_with_net, CornerMeeting, Tangent};
        let rows = [
            (0.0, -5.0),
            (0.0, 5.0),
            (1.0, 5.0),
            (1.0, -5.0),
            (0.0, -5.0),
        ]
        .map(|(x, y)| vec![CPoint::new(x, y, -100.0, NOW), CPoint::new(x, y, 5.0, NOW)]);
        let patch = Patch::new(
            rows.into(),
            1,
            1,
            vec![0.0, 0.0, 1.0, 2.0, 3.0, 4.0, 4.0],
            vec![0.0, 0.0, 1.0, 1.0],
        )
        .unwrap();
        let wall = net(
            &Kernel::default(),
            &Surface::from(BSplineSurface::from_gw_nurb(&patch)),
        );
        let p = Vec3::new(0.0, 0.0, 5.0);
        let cap = Tangent {
            point: p,
            normal: Vec3::Z,
            raw: Vec3::Z,
        };
        let raw = Vec3::new(0.0, 1.0 / 1024.0, 1.0);
        let tilted = |y: f64| Tangent {
            point: p + Vec3::Z * (y / 1024.0),
            normal: raw.unitize().unwrap(),
            raw,
        };
        let mut horizons = Vec::new();
        let hit = corner_with_net(p, cap, tilted(64.0), &wall, 0.01, 1e-6, &mut horizons).unwrap();
        assert_eq!(hit, CornerMeeting::Nowhere);
        assert!(
            matches!(&horizons[..], [ball] if ball.pivot == p && (sqrt(26.0)..64.0).contains(&ball.radius)),
            "{horizons:?}"
        );
        // The same tilt with the line at y = 1 cuts the closed rim.
        horizons.clear();
        let hit = corner_with_net(p, cap, tilted(1.0), &wall, 0.01, 1e-6, &mut horizons).unwrap();
        assert!(
            matches!(hit, CornerMeeting::Within(r) if (1.0..1.0 + 1e-8).contains(&r)),
            "{hit:?}"
        );
        assert!(horizons.is_empty());
    }

    /// Newton's start for Krawczyk's box settles wherever the part lies: a quarter cylinder
    /// of radius 0.002 about (1000, 1000), z 1000 to 1000.003, whose points round at about
    /// 1e-13, while its parameters move 500 per unit length. The line through its axis at
    /// z 1000.0015 along (1, 1, 0) / √2 meets it 0.002 along.
    #[test]
    fn a_small_part_far_from_the_origin_is_met() {
        let k = Kernel::default();
        let (c, r, h) = (1000.0, 0.002, 0.003);
        let w = core::f64::consts::FRAC_1_SQRT_2;
        let row = |x: f64, y: f64, w: f64| {
            vec![
                CPoint::new((c + x) * w, (c + y) * w, c * w, w),
                CPoint::new((c + x) * w, (c + y) * w, (c + h) * w, w),
            ]
        };
        let patch = Patch::new(
            vec![row(r, 0.0, 1.0), row(r, r, w), row(0.0, r, 1.0)],
            2,
            1,
            vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            vec![0.0, 0.0, 1.0, 1.0],
        )
        .unwrap();
        let n = net(&k, &Surface::from(BSplineSurface::from_gw_nurb(&patch)));
        let guess = Cell::new(None);
        let (x0, u) = (Vec3::new(c, c, c + h / 2.0), Vec3::new(w, w, 0.0));
        let tau = line_meets(&n, (point(x0), point(u)), (x0, u), &guess)
            .unwrap()
            .unwrap();
        assert!(
            tau.lo <= r && r <= tau.hi && tau.hi - tau.lo < 1e-9,
            "{tau:?}"
        );
    }

    /// The plane x = `x` as a bilinear net over y in [−5, 5], z in [−5, 5].
    fn plane_net_at_x(x: f64) -> Surface {
        plane_net_at_height(x, 0.0)
    }

    fn plane_net_at_height(x: f64, height: f64) -> Surface {
        let row = |y: f64| {
            vec![
                CPoint::new(x, y, height - 5.0, NOW),
                CPoint::new(x, y, height + 5.0, NOW),
            ]
        };
        let patch = Patch::new(
            vec![row(-5.0), row(5.0)],
            1,
            1,
            vec![0.0, 0.0, 1.0, 1.0],
            vec![0.0, 0.0, 1.0, 1.0],
        )
        .unwrap();
        Surface::from(BSplineSurface::from_gw_nurb(&patch))
    }

    /// #36571: half an ellipsoid of revolution, a = 40 across and c = 48 up about z, met by
    /// the cone r(z) = 10 − (z − 48) t, t = tan 5°, a boss's drafted wall. They cross on the
    /// circle where (z / c)² + ((k − t z) / a)² = 1, k = 10 + 48 t: A z² − 2 B z + C = 0 with
    /// A = 1/c² + t²/a², B = k t / a², C = k²/a² − 1, so z* = (B + √(B² − A C)) / A and
    /// r* = k − t z*. Found whether the surface says it is a surface of revolution or is its
    /// bare B-spline net, and whichever of its parameters goes round.
    #[test]
    #[allow(clippy::disallowed_methods)] // the test's own oracle
    fn an_ellipsoid_dome_and_a_coaxial_cone_meet_on_the_circle_their_closed_form_says() {
        use crate::surface::surf_of_revolution::SurfOfRevolution;
        let k = Kernel::default();
        let (a, c, t) = (40.0_f64, 48.0_f64, 0.087_488_663_525_924);
        let w = core::f64::consts::FRAC_1_SQRT_2;
        let quarter = crate::nurbs::crv_basic::Curve::new(
            vec![
                CPoint::new(a, 0.0, 0.0, 1.0),
                CPoint::new(a * w, 0.0, c * w, w),
                CPoint::new(0.0, 0.0, c, 1.0),
            ],
            2,
            vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
        )
        .unwrap();
        let cone = Implicit::Cone {
            origin: Vec3::new(0.0, 0.0, 48.0),
            axis: Vec3::Z,
            radius: 10.0,
            tan_angle: -t,
        };
        let big = 10.0 + 48.0 * t;
        let qa = 1.0 / (c * c) + t * t / (a * a);
        let qb = big * t / (a * a);
        let qc = big * big / (a * a) - 1.0;
        let z = (qb + (qb * qb - qa * qc).sqrt()) / qa;
        let r = big - t * z;
        for swap_uv in [false, true] {
            let profile = Curve::from(BSplineCurve::from_nurb(quarter.clone(), 3, false));
            let turned =
                SurfOfRevolution::create_canonical(&k, profile, Vec3::ZERO, Vec3::Z, swap_uv)
                    .unwrap();
            let turned = Surface::from(turned);
            let made = match turned.kind() {
                SurfaceKind::SurfOfRevolution(rev) => rev.base().gw_nurb(),
                _ => None,
            };
            let bare = Surface::from(BSplineSurface::from_gw_nurb(made.unwrap()));
            for surface in [&turned, &bare] {
                let n = Net::of(&k, surface, 1e-6).unwrap().unwrap();
                // near points of the drafted wall's old edge, on two sides of the dome
                for near in [[10.0, 0.0, 46.475_8], [-7.071, -7.071, 46.475_8]] {
                    let near = point(Vec3::new(near[0], near[1], near[2]));
                    let circle = n.meeting_circle(&k, &cone, near).unwrap().unwrap();
                    let along = circle.axis.z;
                    let height = circle.h * Ivl::from(along) + Ivl::from(circle.origin.z);
                    assert!((circle.rho.mid() - r).abs() < 1e-9, "{:?} {r}", circle.rho);
                    assert!((height.mid() - z).abs() < 1e-9, "{height:?} {z}");
                }
            }
        }
    }

    /// The plane z = 0 over x in [9, 11] as a bilinear net, y (its u) from `y0` to `y1`.
    fn strip(y0: f64, y1: f64) -> Surface {
        let row = |y: f64| {
            vec![
                CPoint::new(9.0, y, 0.0, NOW),
                CPoint::new(11.0, y, 0.0, NOW),
            ]
        };
        let patch = Patch::new(
            vec![row(y0), row(y1)],
            1,
            1,
            vec![0.0, 0.0, 1.0, 1.0],
            vec![0.0, 0.0, 1.0, 1.0],
        )
        .unwrap();
        Surface::from(BSplineSurface::from_gw_nurb(&patch))
    }

    /// Two strips of the plane z = 0 share the row y = 0, x in [9, 11], and run on into each
    /// other across it. Continued, that row meets the cylinder r 12 about z at (12, 0, 0), 1
    /// from its end (11, 0, 0), and the cylinder r 10 at (10, 0, 0), 1 the other way. Both
    /// offset by 0.5 off that plane, to one side, they share the row over y = 0, which meets the
    /// cylinder r 12 `√(1 + 0.25)` from that end and lies 0.5 from every point of the old row. One offset alone shares no row with the other: nothing is proved.
    #[test]
    fn nets_joined_along_a_row_meet_a_quadric_where_the_row_does() {
        let k = Kernel::default();
        let (a, b) = (net(&k, &strip(-1.0, 0.0)), net(&k, &strip(0.0, 1.0)));
        let moved = |n: &Net| Net {
            offset: Some(0.5),
            ..n.clone()
        };
        let cylinder = |radius: f64| Implicit::Cone {
            origin: Vec3::ZERO,
            axis: Vec3::Z,
            radius,
            tan_angle: 0.0,
        };
        let (end, inside) = (Vec3::new(11.0, 0.0, 0.0), Vec3::new(10.0, 0.0, 0.0));
        let meets = |a: &Net, b: &Net, r: f64| {
            quadric_and_joined_nets_meet(a, b, &cylinder(r), end, 1e-6).unwrap()
        };
        for radius in [12.0, 10.0] {
            let reach = meets(&a, &b, radius).unwrap();
            assert!((reach - 1.0).abs() < 1e-9, "{radius}: {reach}");
        }
        let reach = meets(&moved(&a), &moved(&b), 12.0).unwrap();
        assert!((reach - sqrt(1.25)).abs() < 1e-9, "{reach}");
        assert_eq!(meets(&moved(&a), &b, 12.0), None);

        // the last row of `a` (`UMax`) is the first of `b` (`UMin`), offset alike or not
        assert_eq!(joined_rows(&k, &a, &b, inside, 1e-6).unwrap(), Some([1, 0]));
        let rows = joined_rows(&k, &moved(&a), &moved(&b), inside, 1e-6)
            .unwrap()
            .unwrap();
        assert_eq!(rows, [1, 0]);
        let apart = joined_row_distance(&moved(&a), &moved(&b), rows, inside)
            .unwrap()
            .unwrap();
        assert!((apart - 0.5).abs() < 1e-9, "{apart}");
        assert_eq!(joined_rows(&k, &moved(&a), &b, inside, 1e-6).unwrap(), None);
    }

    /// Half a turn of a trapezoid swept about Z: a slanted side's wall keeps its sweep's
    /// definition. Moved, it has no net of its own here; kept, its net stands, since the
    /// executive's extension of it keeps no definition.
    #[test]
    fn a_kept_sweep_wall_is_bounded_on_the_net_its_extension_is_made_of() {
        use crate::curve::curve::Curve;
        use crate::curve::line::Line;
        use crate::sweep::screw::screw_sweep_walls;

        let mut k = Kernel::default();
        let corners = [
            Vec3::new(9.2, 0.0, -2.1),
            Vec3::new(9.2, 0.0, -1.1),
            Vec3::new(7.1, 0.0, -0.6),
            Vec3::new(7.1, 0.0, -2.6),
        ];
        let profile: [Curve; 4] = core::array::from_fn(|i| {
            Curve::from(Line::from_points(
                corners[i],
                corners[(i + 1) % corners.len()],
                3,
            ))
        });
        let swept =
            screw_sweep_walls(&mut k, &profile, Vec3::ZERO, Vec3::Z, 3.4, 0.5, 1e-4).unwrap();
        let wall = swept
            .walls
            .iter()
            .filter_map(|&(id, _)| swept.brep.face(id).unwrap().surface.as_ref())
            .find(|surface| surface.procedural_sweep().is_some())
            .unwrap();

        assert!(Net::of(&k, wall, 1e-4).unwrap().is_none());
        assert!(Net::of_kept_sweep(&k, wall, 1e-4).unwrap().is_some());
        let extended = super::super::extended_by_margin(&k, wall, 0.1).unwrap();
        assert!(extended.procedural_sweep().is_none());
        assert!(Net::of(&k, &extended, 1e-4).unwrap().is_some());
        // no sweep, nothing to add to `Net::of`
        let plain = strip(0.0, 1.0);
        assert!(Net::of_kept_sweep(&k, &plain, 1e-4).unwrap().is_none());
    }

    #[test]
    fn cancelling_joined_rows_stops_the_boundary_certificate() {
        use crate::kernel::CancelToken;

        let mut k = Kernel::default();
        let (a, b) = (net(&k, &strip(-1.0, 0.0)), net(&k, &strip(0.0, 1.0)));
        k.set_cancel_token(CancelToken::after_polls(1));
        let error = joined_rows(&k, &a, &b, Vec3::new(10.0, 0.0, 0.0), 1e-6).unwrap_err();
        assert!(error.is_cancelled(), "{error}");
    }

    fn net(k: &Kernel, s: &Surface) -> Net {
        Net::of(k, s, 0.0).unwrap().unwrap()
    }

    fn holds(x: Ivl, want: f64) -> bool {
        x.lo <= want && want <= x.hi && x.hi - x.lo <= 1e-12
    }

    /// Past the top (v = 1) the quarter cylinder runs on along its rulings, on the cylinder:
    /// `G + (v − 1) G_v` with `G_v` the ruling, so v = 1.25 is z = 3.75 at
    /// radius 2. Past the arc's end (u = 1, at (0, 2)) it is the tangent line along −x there,
    /// y = 2, and past both its corner is their plane y = 2, above z = 3. Each point is
    /// enclosed tightly about its closed form.
    #[test]
    fn past_its_sides_a_net_runs_on_its_tangent_lines_and_past_a_corner_their_plane() {
        let k = Kernel::default();
        let n = net(&k, &quarter_cylinder());
        let up = n.jet(Ivl::from(0.5), Ivl::from(1.25)).unwrap().unwrap();
        let [x, y, z] = up.p;
        assert!(holds(z, 3.75), "{z:?}");
        let radius = (x * x + y * y).sqrt();
        assert!(
            holds(radius, 2.0) || (radius.lo - 2.0).abs() < 1e-12,
            "{radius:?}"
        );
        let along = n.jet(Ivl::from(1.5), Ivl::from(0.5)).unwrap().unwrap();
        let [x, y, z] = along.p;
        assert!(holds(y, 2.0) && holds(z, 1.5) && x.hi < 0.0, "{along:?}");
        let corner = n.jet(Ivl::from(1.5), Ivl::from(1.5)).unwrap().unwrap();
        let [x, y, z] = corner.p;
        assert!(holds(y, 2.0) && z.lo > 3.0 && x.hi < 0.0, "{corner:?}");
        // the jets agree across the side (C1): the extension's partials at v = 1 are the
        // net's there
        let on = n.jet(Ivl::from(0.5), Ivl::from(1.0)).unwrap().unwrap();
        let past = n
            .jet(Ivl::from(0.5), Ivl::new(1.0, 1.0 + 1e-9))
            .unwrap()
            .unwrap();
        for (a, b) in on.sv.iter().zip(&past.sv) {
            assert!((a.mid() - b.mid()).abs() < 1e-6, "{on:?} {past:?}");
        }
    }

    /// The distance of `x`, the built extension's point at `(u, v)`, from the model's
    /// extension of `form` (module docs): on the v knots the model's point at `(u, v)` (past
    /// a u side the parameters are the construction's own); past a v side, from the line
    /// `E + λ E_v` the model runs from that side at `u` (the built extension runs the same
    /// line at another pace).
    fn model_distance(n: &Net, form: Form, x: Vec3, (u, v): (f64, f64)) -> f64 {
        let at = |u: f64, v: f64| {
            let j = n
                .jet_as(Ivl::from(u), Ivl::from(v), form, None)
                .unwrap()
                .unwrap();
            (middle(j.p), middle(j.sv))
        };
        let [_, (v0, v1)] = n.range;
        if (v0..=v1).contains(&v) {
            return (at(u, v).0 - x).length();
        }
        let (e, ev) = at(u, if v < v0 { v0 } else { v1 });
        let r = x - e;
        (r - ev * (r.dot(ev) / ev.dot(ev))).length()
    }

    /// The points of `source` extended `Ruled` by `distance` on every side
    /// (`extended_sides_keeping_parameters`, as the offset executive asks) past its unit
    /// box, on a 9 × 9 grid over the result's box, each with its distance from the model's
    /// extension of `form`.
    fn built_against_model(source: &Surface, distance: f64, form: Form) -> Vec<((f64, f64), f64)> {
        use crate::surface::extend::Continuity;
        let k = Kernel::default();
        let n = net(&k, source);
        let built = source
            .extended_sides_keeping_parameters(&k, &BoxSide::ALL, Continuity::Ruled, distance)
            .unwrap()
            .surface;
        let dom = built.natural_uv_domain_with_nurb(&k).unwrap();
        let (lo, hi) = (dom.min(), dom.max());
        let mut out = Vec::new();
        for i in 0..=8 {
            for j in 0..=8 {
                let u = lo.x + (hi.x - lo.x) * f64::from(i) / 8.0;
                let v = lo.y + (hi.y - lo.y) * f64::from(j) / 8.0;
                if (0.0..=1.0).contains(&u) && (0.0..=1.0).contains(&v) {
                    continue;
                }
                let x = built
                    .evaluate_point(&k, crate::geom::vector2d::Point2::new(u, v))
                    .unwrap();
                let x = Vec3::new(x.x, x.y, x.z);
                out.push(((u, v), model_distance(&n, form, x, (u, v))));
            }
        }
        out
    }

    /// The model of the extension past the sides and the corner (module docs) is the surface
    /// the executive builds: the quarter cylinder extended by 1.5, whose rows end in one
    /// weight ratio, and the uneven bump extended by 1, whose rows do not (the homogeneous
    /// lines past its u sides, their corners with the v sides carrying the lines'
    /// parameters), and by 200, past the lines' reach (the product form past its u sides,
    /// `κ = 0`): every point past the sides and the corners lies on the model within
    /// rounding.
    #[test]
    fn the_extension_model_is_the_ruled_extension_the_executive_builds() {
        let cases = [
            (quarter_cylinder(), 1.5, Form::Lines),
            (uneven_bump(), 1.0, Form::Lines),
            (uneven_bump(), 200.0, Form::Product),
        ];
        for (source, distance, form) in cases {
            let found = built_against_model(&source, distance, form);
            for ((u, v), d) in &found {
                assert!(*d < 1e-9, "({u}, {v}): {d}");
            }
            // past the two ends in u, the two in v, and the four corners
            assert!(found.len() >= 32, "{}", found.len());
        }
        // the two forms' corners differ there: the lines' model misses the product form's
        let lines = built_against_model(&uneven_bump(), 200.0, Form::Lines);
        let most = lines.iter().map(|(_, d)| *d).fold(0.0, f64::max);
        assert!(most > 1e-6, "{most}");
    }

    /// A line through the axis at z 1.5 along (1, 1, 0) / √2 meets the cylinder 2 along it;
    /// the line x = −1, z = 1.5 along +y from y = 0 meets the extension past the arc's end,
    /// the plane y = 2, 2 along it.
    #[test]
    fn a_line_meets_a_net_and_its_extension_where_the_closed_forms_say() {
        let k = Kernel::default();
        let n = net(&k, &quarter_cylinder());
        let h = core::f64::consts::FRAC_1_SQRT_2;
        let guess = Cell::new(None);
        let (x0, u) = (Vec3::new(0.0, 0.0, 1.5), Vec3::new(h, h, 0.0));
        let tau = line_meets(&n, (point(x0), point(u)), (x0, u), &guess)
            .unwrap()
            .unwrap();
        assert!(
            tau.lo <= 2.0 && 2.0 <= tau.hi && tau.hi - tau.lo < 1e-9,
            "{tau:?}"
        );
        let guess = Cell::new(None);
        let (x0, u) = (Vec3::new(-1.0, 0.0, 1.5), Vec3::new(0.0, 1.0, 0.0));
        let tau = line_meets(&n, (point(x0), point(u)), (x0, u), &guess)
            .unwrap()
            .unwrap();
        assert!(
            tau.lo <= 2.0 && 2.0 <= tau.hi && tau.hi - tau.lo < 1e-9,
            "{tau:?}"
        );
    }

    /// A bump 10 × 10 over the square, biquadratic, whose rows end in different weight
    /// ratios across every side (as a variable round's): middle weights 0.8, 0.9, 0.7 along
    /// u, so the ratios across u = 0 are 0.8, 0.9, 0.7 and across v = 0 are 1, 1.125, 1.
    fn uneven_bump() -> Surface {
        let w = [[1.0, 1.0, 1.0], [0.8, 0.9, 0.7], [1.0, 1.0, 1.0]];
        let z = [[0.0, 0.0, 0.0], [0.0, 2.0, 0.0], [0.0, 0.0, 0.0]];
        let net = (0..3_u8)
            .map(|i| {
                (0..3_u8)
                    .map(|j| {
                        let (x, y) = (5.0 * f64::from(i), 5.0 * f64::from(j));
                        let (a, b) = (usize::from(i), usize::from(j));
                        let (z, w) = (z[a][b], w[a][b]);
                        CPoint::new(x * w, y * w, z * w, w)
                    })
                    .collect()
            })
            .collect();
        let knots = vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0];
        let patch = Patch::new(net, 2, 2, knots.clone(), knots).unwrap();
        Surface::from(BSplineSurface::from_gw_nurb(&patch))
    }

    /// A quadratic strip given the knots 0, 0, 0, 1 − 1e-13, 1, 1, 1 in u: a span narrower
    /// than the knots' scaled zero, which the stored surface takes as a repeat, so its u knots
    /// are 0, 0, 0, a, a, a, a (`a = 1 − 1e-13`), the end knot four times for degree 2. Its
    /// rows run at z = 0 but the last, at z = 1.
    fn strip_with_a_sliver_of_a_span() -> Surface {
        let row = |x: f64, z: f64| vec![CPoint::new(x, 0.0, z, NOW), CPoint::new(x, 10.0, z, NOW)];
        let patch = Patch::new(
            vec![row(0.0, 0.0), row(5.0, 0.0), row(10.0, 0.0), row(10.0, 1.0)],
            2,
            1,
            vec![0.0, 0.0, 0.0, 1.0 - 1e-13, 1.0, 1.0, 1.0],
            vec![0.0, 0.0, 1.0, 1.0],
        )
        .unwrap();
        Surface::from(BSplineSurface::from_gw_nurb(&patch))
    }

    /// A net is its surface at its sides: the strip ends on its last row (z = 1 at the end
    /// of its domain), while the rows before it, which a net clamped `p + 1` times would end
    /// on, are at z = 0. Where the net is taken at all, what it encloses at the side holds
    /// the surface's point there.
    #[test]
    fn a_net_is_taken_only_where_it_ends_on_its_surfaces_side() {
        let k = Kernel::default();
        let s = strip_with_a_sliver_of_a_span();
        let side = s.natural_uv_domain_with_nurb(&k).unwrap().max().x;
        let Some(n) = Net::of(&k, &s, 0.0).unwrap() else {
            return;
        };
        for v in [0.0, 0.5, 1.0] {
            let want = s
                .evaluate_point(&k, crate::geom::vector2d::Point2::new(side, v))
                .unwrap();
            assert!((want.z - 1.0).abs() < 1e-9, "{want:?}");
            let Some(jet) = n.jet(Ivl::from(side), Ivl::from(v)).unwrap() else {
                continue;
            };
            let [x, y, z] = jet.p;
            let holds = |i: Ivl, w: f64| i.lo <= w && w <= i.hi;
            assert!(
                holds(x, want.x) && holds(y, want.y) && holds(z, want.z),
                "at v {v}: {:?} against {want:?}",
                jet.p
            );
        }
    }

    /// The net point nearest a point among the stations (the knots and span middles) is looked
    /// for on every piece of an edge ([`Net::foot`]'s fallback), where a thread's flank has
    /// thousands of stations: they are enclosed once, on the first look, and held, so a
    /// reach over a many-turn thread does not enclose the whole grid again on each piece of
    /// each edge (#15715: a one-face Offset Faces of a thread's root ran for hours).
    #[test]
    fn the_stations_nearest_a_point_are_enclosed_once_and_held() {
        let k = Kernel::default();
        let n = net(&k, &quarter_cylinder());
        assert!(n.stations.get().is_none());
        // the middle of the arc at the top, then its start at the bottom
        let top = core::f64::consts::SQRT_2;
        let first = n
            .nearest_on_knots(Vec3::new(top, top, 3.0))
            .unwrap()
            .unwrap();
        assert!(
            (first.0 - 0.5).abs() < 1e-9 && (first.1 - 1.0).abs() < 1e-9,
            "{first:?}"
        );
        let held = n.stations.get().map(|s| (s.len(), s.as_ptr()));
        assert_eq!(
            held.map(|h| h.0),
            Some(9),
            "3 stations along the arc, 3 up the axis"
        );
        let second = n
            .nearest_on_knots(Vec3::new(2.0, 0.0, 0.0))
            .unwrap()
            .unwrap();
        assert!(second.0.abs() < 1e-9 && second.1.abs() < 1e-9, "{second:?}");
        assert_eq!(n.stations.get().map(|s| (s.len(), s.as_ptr())), held);
    }

    /// A line along the normal through the bump's corner (u, v) = (1, 0), from 0.5 below it,
    /// meets it at the corner, 0.5 along: Krawczyk's box about the corner runs past both sides
    /// there, whose rows end in different weight ratios, and is enclosed all the same.
    #[test]
    fn a_line_through_the_corner_of_a_net_with_uneven_end_weights_meets_it() {
        let k = Kernel::default();
        let n = net(&k, &uneven_bump());
        let (x, su, sv) = n.at(1.0, 0.0).unwrap().unwrap();
        let normal = su.cross(sv).unitize().unwrap();
        let x0 = x - normal * 0.5;
        let guess = Cell::new(None);
        let tau = line_meets(&n, (point(x0), point(normal)), (x0, normal), &guess)
            .unwrap()
            .unwrap();
        assert!(
            tau.lo <= 0.5 + 1e-12 && 0.5 - 1e-12 <= tau.hi && tau.hi - tau.lo < 1e-9,
            "{tau:?}"
        );
    }

    /// The plane z = 2, the quarter cylinder and the plane x = 1 as a net meet at
    /// (1, √3, 2); and the plane x = 1 with the cylinder and the sphere about (0, 0, 1.5) of
    /// radius √5 at (1, √3, 2.5). Each bound holds the distance from `p` within rounding.
    #[test]
    fn a_plane_meets_two_nets_and_a_net_and_a_quadric_where_the_closed_forms_say() {
        let k = Kernel::default();
        let (a, b) = (net(&k, &quarter_cylinder()), net(&k, &plane_net_at_x(1.0)));
        let p = Vec3::new(1.0, 1.5, 2.0);
        let want = 3.0_f64.sqrt() - 1.5;
        let found = plane_and_nets_meet(&a, &b, Vec3::new(0.0, 0.0, 2.0), Vec3::Z, p)
            .unwrap()
            .unwrap();
        assert!(found >= want && found <= want + 1e-9, "{found} vs {want}");
        let sphere = Implicit::Sphere {
            centre: Vec3::new(0.0, 0.0, 1.5),
            radius: 5.0_f64.sqrt(),
        };
        let p = Vec3::new(1.0, 1.5, 2.5);
        let found = plane_quadric_and_net_meet(&a, &sphere, Vec3::new(1.0, 0.0, 0.0), Vec3::X, p)
            .unwrap()
            .unwrap();
        assert!(found >= want && found <= want + 1e-9, "{found} vs {want}");
    }
    /// The shared cone evaluator preserves the previous projected expression's value
    /// and gradient enclosures exactly for cardinal unit axes, even at large heights.
    /// The expanded v.v-z² form loses that sharpness by subtracting large squares.
    #[test]
    fn a_cardinal_cones_enclosures_match_the_previous_projected_form() {
        use super::super::{quadric, Di, Dv};
        for axis in [Vec3::X, Vec3::Y, Vec3::Z, -Vec3::Z] {
            for height in [0.0, 1000.0, -1e6, 1e6, 1e8] {
                for slope in [0.0, 0.02, -0.05] {
                    let q = Implicit::Cone {
                        origin: Vec3::ZERO,
                        axis,
                        radius: 2.0,
                        tan_angle: slope,
                    };
                    let centre = axis * height + Vec3::new(1.0, 1.5, 0.5);
                    let x = [centre.x, centre.y, centre.z].map(|c| Ivl::new(c - 1e-4, c + 1e-4));
                    let [xx, yy, zz] = x.map(|v| Di {
                        v,
                        d: Ivl::from(0.0),
                    });
                    let v = Dv {
                        x: xx,
                        y: yy,
                        z: zz,
                    }
                    .sub(Dv::constant(Vec3::ZERO));
                    let a = Dv::constant(axis);
                    let z = v.dot(a);
                    let t = Di::constant(slope);
                    let r = Di::constant(2.0) + t * z;
                    let pv = v.sub(a.scale(z));
                    let old_f = (pv.dot(pv) - r * r).v;
                    let old_g = pv
                        .scale(Di::constant(2.0))
                        .sub(a.scale(Di::constant(2.0) * r * t));
                    let (f, g) = quadric::value_and_gradient(&q, x).unwrap();
                    let bits = |v: Ivl| (v.lo.to_bits(), v.hi.to_bits());
                    assert_eq!(bits(f), bits(old_f));
                    assert_eq!(g.map(bits), [old_g.x.v, old_g.y.v, old_g.z.v].map(bits));
                }
            }
        }
    }

    /// A plane/net x = 1, a cylinder r = 2 and the plane z = H meet at
    /// (1, √3, H), distance √3-1.5 from (1, 1.5, H), independently of H.
    /// This exercises the existing plane/quadric/net corner certificate itself.
    #[test]
    fn a_plane_quadric_net_corner_still_certifies_at_large_axial_heights() {
        let k = Kernel::default();
        let q = Implicit::Cone {
            origin: Vec3::ZERO,
            axis: Vec3::Z,
            radius: 2.0,
            tan_angle: 0.0,
        };
        let want = 3.0_f64.sqrt() - 1.5;
        for height in [0.0, -1e6, 1e6, 1000.0] {
            let n = net(&k, &plane_net_at_height(1.0, height));
            let p = Vec3::new(1.0, 1.5, height);
            let found = plane_quadric_and_net_meet(&n, &q, Vec3::new(0.0, 0.0, height), Vec3::Z, p)
                .unwrap()
                .unwrap_or_else(|| panic!("H={height}: the corner was not certified"));
            assert!(
                found >= want && found <= want + 1e-8,
                "H={height}: {found} vs {want}"
            );
        }
    }

    /// #22808: on a curved net (quarter cylinder r = 2) moved vertically by +2 past its top
    /// side, a non-axis-aligned arc piece around θ = π/4 has exact meeting τ(s) = 0 across
    /// the whole piece. Linear-predictor Krawczyk (`line_meets_piece`) shrinks the residual
    /// quadratically (`O(h²)`) instead of suffering first-order box wrapping (`O(h)`).
    #[test]
    fn line_meets_piece_eliminates_first_order_wrapping_on_curved_net() {
        use crate::math::det;
        let k = Kernel::default();
        let n = net(&k, &quarter_cylinder());
        let r = 2.0_f64;
        let z = 5.0_f64;
        let theta_m = core::f64::consts::FRAC_PI_4;
        let half = 0.05_f64;
        let dt = Ivl::checked(-half, half);
        let t0 = theta_m - half;
        let t1 = theta_m + half;
        let cos_over = Ivl::new(det::cos(t1), det::cos(t0));
        let sin_over = Ivl::new(det::sin(t0), det::sin(t1));
        let (cm, sm) = (det::cos(theta_m), det::sin(theta_m));
        let x0_mid = [Ivl::from(r * cm), Ivl::from(r * sm), Ivl::from(z)];
        let u_mid = [Ivl::from(-cm), Ivl::from(-sm), Ivl::from(0.0)];
        let dx0_over = [
            Ivl::from(-r) * sin_over,
            Ivl::from(r) * cos_over,
            Ivl::from(0.0),
        ];
        let du_over = [sin_over, Ivl::from(-1.0) * cos_over, Ivl::from(0.0)];
        let x0_over = [
            x0_mid[0] + dx0_over[0] * dt,
            x0_mid[1] + dx0_over[1] * dt,
            Ivl::from(z),
        ];
        let u_over = [
            u_mid[0] + du_over[0] * dt,
            u_mid[1] + du_over[1] * dt,
            Ivl::from(0.0),
        ];
        let mid_x0 = Vec3::new(r * cm, r * sm, z);
        let mid_u = Vec3::new(-cm, -sm, 0.0);
        let mid_dx0 = Vec3::new(-r * sm, r * cm, 0.0);
        let mid_du = Vec3::new(sm, -cm, 0.0);
        let piece = LinePiece {
            x0_mid,
            u_mid,
            x0_over,
            dx0_over,
            u_over,
            du_over,
            mid_x0,
            mid_u,
            mid_dx0,
            mid_du,
            dt,
        };
        let guess = Cell::new(None);
        let (tau_piece, tau_mid) = line_meets_piece(&n, &piece, &guess)
            .unwrap()
            .expect("linear-predictor Krawczyk certifies the piece");
        assert!(
            tau_piece.lo <= 0.0 && tau_piece.hi >= 0.0,
            "tau_piece must enclose 0: {tau_piece:?}"
        );
        let tau_mid = tau_mid.expect("midpoint root certified");
        assert!(
            tau_mid.lo <= 0.0 && tau_mid.hi >= 0.0 && tau_mid.mag() < 1e-11,
            "tau_mid must tightly enclose 0: {tau_mid:?}"
        );
        // Compare against plain box wrapping (without linear predictor): at `half = 0.05`,
        // plain box wrapping either fails to certify altogether or produces a >=5x wider
        // enclosure (O(h) wrapping vs O(h^2) linear-predictor residual).
        let guess_plain = Cell::new(None);
        if let Some(tau_plain) =
            line_meets(&n, (x0_over, u_over), (mid_x0, mid_u), &guess_plain).unwrap()
        {
            assert!(
                tau_piece.mag() * 5.0 < tau_plain.mag(),
                "expected >=5x tighter tau bound: piece={tau_piece:?} vs plain={tau_plain:?}"
            );
        }
    }

    /// `Net::bits` produces identical bits for equal nets and differs when geometry or
    /// tolerance changes.
    #[test]
    fn net_bits_tracks_geometry_and_tolerance() {
        let k = Kernel::default();
        let surf = quarter_cylinder();
        let a = Net::of(&k, &surf, 1e-6).unwrap().unwrap();
        let b = Net::of(&k, &surf, 1e-6).unwrap().unwrap();
        let c = Net::of(&k, &surf, 2e-6).unwrap().unwrap();
        let d = Net::of(&k, &plane_net_at_height(1.0, 0.0), 1e-6)
            .unwrap()
            .unwrap();
        assert_eq!(a.bits(), b.bits());
        assert_ne!(a.bits(), c.bits());
        assert_ne!(a.bits(), d.bits());
    }

    /// `section_quadric_boundary_meets` certifies a tangent edge point on the certified
    /// boundary (`VMin`, `z = 20`) and refuses edge points away from that boundary (both in
    /// the interior of the net and past the end where `net.foot` clamps to `VMin`).
    #[test]
    fn section_quadric_boundary_meets_certifies_tangent_edge_and_refuses_distant_points() {
        use crate::surface::offset_surface::OffsetSurface;
        let k = Kernel::default();
        let w = core::f64::consts::FRAC_1_SQRT_2;
        let arc = [(1.0, 0.0, 1.0), (1.0, 1.0, w), (0.0, 1.0, 1.0)];
        let gen = [(25.0, 20.0), (25.0, 31.0), (15.0, 45.0), (15.0, 60.0)];
        let ctrl: Vec<Vec<CPoint>> = arc
            .iter()
            .map(|&(cx, cy, wt)| {
                gen.iter()
                    .map(|&(r, z)| CPoint::new(cx * r * wt, cy * r * wt, z * wt, wt))
                    .collect()
            })
            .collect();
        let patch = Patch::new(
            ctrl,
            2,
            3,
            vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0],
        )
        .unwrap();
        let base = Surface::from(BSplineSurface::from_gw_nurb(&patch));
        let off = Surface::from(OffsetSurface::new(&k, 3.0, base, true, 0).unwrap());
        let n = Net::of(&k, &off, 1e-5).unwrap().unwrap();
        let q = Implicit::Cone {
            origin: Vec3::ZERO,
            axis: Vec3::Z,
            radius: 28.0,
            tan_angle: 0.0,
        };
        let moving_at = |p: Vec3, t: Vec3| Moving {
            p: [Ivl::from(p.x), Ivl::from(p.y), Ivl::from(p.z)],
            p_rate: [Ivl::from(t.x), Ivl::from(t.y), Ivl::from(t.z)],
            t: [Ivl::from(t.x), Ivl::from(t.y), Ivl::from(t.z)],
            t_rate: [Ivl::from(0.0); 3],
        };
        let h = Ivl::new(-1e-4, 1e-4);

        // On the tangent VMin circle (r = 25, z = 20, angle pi/4): certifies distance ~3.0.
        let s = core::f64::consts::FRAC_1_SQRT_2;
        let on_vmin = moving_at(Vec3::new(25.0 * s, 25.0 * s, 20.0), Vec3::new(-s, s, 0.0));
        let guess = Cell::new(None);
        let sides = Cell::new(None);
        let (upper, lower) =
            section_quadric_boundary_meets(&n, &q, &on_vmin, &on_vmin, h, &guess, &sides)
                .unwrap()
                .expect("tangent point on VMin must certify");
        assert!(
            (upper - 3.0).abs() < 1e-2 && (lower - 3.0).abs() < 1e-2,
            "{upper} {lower}"
        );

        // Interior point near the middle of the wall (z = 40): foot is away from VMin -> None.
        let interior = moving_at(Vec3::new(20.0 * s, 20.0 * s, 40.0), Vec3::new(-s, s, 0.0));
        assert!(
            section_quadric_boundary_meets(
                &n,
                &q,
                &interior,
                &interior,
                h,
                &Cell::new(None),
                &sides,
            )
            .unwrap()
            .is_none(),
            "interior point must not snap to VMin"
        );

        // Point past the VMin end (z = 5): foot clamps to VMin, but root is 15 mm from mp -> None.
        let past_end = moving_at(Vec3::new(25.0 * s, 25.0 * s, 5.0), Vec3::new(-s, s, 0.0));
        assert!(
            section_quadric_boundary_meets(
                &n,
                &q,
                &past_end,
                &past_end,
                h,
                &Cell::new(None),
                &sides,
            )
            .unwrap()
            .is_none(),
            "point past VMin must not snap to VMin"
        );
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
