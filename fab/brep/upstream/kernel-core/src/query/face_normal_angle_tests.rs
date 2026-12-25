
    use super::*;
    use crate::geom::axis2_placement::Axis2Placement;
    use crate::geom::extent2d::Extent2d;
    use crate::math::det;
    use crate::math::Point3;
    use crate::nurbs::b_spline_curve::BSplineCurve;
    use crate::nurbs::b_spline_surface::{BSplineSurface, SurfParamType};
    use crate::nurbs::crv_basic::Curve as NurbCurve;
    use crate::nurbs::math::CPoint;
    use crate::surface::ball_patch::BallPatch;
    use crate::surface::sphere::Sphere;
    use crate::surface::torus::{Torus, TorusOptions};
    use crate::topology::brep::sheet::sheet_on;
    use std::f64::consts::PI;

    /// The angle between the unit vectors `n` and `d`.
    fn angle(n: Vec3, d: Vec3) -> f64 {
        det::atan2(n.cross(d).length(), n.dot(d))
    }

    /// A sheet of one face on `surface` over its whole box; each of the face's two uses'
    /// intervals from the unit `d`, checked against the outward normal (`face_normal_at_uv`)
    /// on an 11 x 11 grid of the box (a pole, where it has none, skipped): every angle lies in
    /// the interval, to the normal's own bound, and the interval is within `slack` of the
    /// grid's extremes. The two intervals, by their lower ends.
    fn sheet_intervals(k: &mut Kernel, surface: Surface, d: Vec3, slack: f64) -> [[f64; 2]; 2] {
        sheet_intervals_of(k, surface, d, slack, normal_angle_interval)
    }

    /// One of the module's bounds: [`normal_angle_interval`] or a narrowed one.
    type Bound = fn(&Kernel, &Brep, FaceId, FaceuseId, Vec3) -> Result<Option<[f64; 2]>>;

    /// [`sheet_intervals`] of the bound `query` gives.
    fn sheet_intervals_of(
        k: &mut Kernel,
        surface: Surface,
        d: Vec3,
        slack: f64,
        query: Bound,
    ) -> [[f64; 2]; 2] {
        let (b, f) = sheet_on(k, surface, 1e-6).unwrap();
        let (one, other) = fp2::faceuses(&b, f).unwrap();
        let bx = fp2::surface(&b, f)
            .unwrap()
            .unwrap()
            .natural_uv_domain_with_nurb(k)
            .unwrap();
        let mut got = Vec::new();
        for fu in [one.unwrap(), other.unwrap()] {
            let sense = b.faceuse(fu).unwrap().orientation;
            let [lo, hi] = query(k, &b, f, fu, d)
                .unwrap()
                .unwrap_or_else(|| panic!("{sense:?}: no interval"));
            let (mut least, mut most) = (f64::INFINITY, f64::NEG_INFINITY);
            for i in 0..=10 {
                for j in 0..=10 {
                    let (s, t) = (f64::from(i) / 10.0, f64::from(j) / 10.0);
                    let uv = Point2::new(
                        bx.min().x + s * (bx.max().x - bx.min().x),
                        bx.min().y + t * (bx.max().y - bx.min().y),
                    );
                    let Some(n) = outward_at(k, &b, f, uv, fu).unwrap() else {
                        continue;
                    };
                    let a = angle(n.value, d);
                    let off = 2.0 * n.bound + 1e-12;
                    assert!(
                        (lo - off..=hi + off).contains(&a),
                        "{sense:?} at {uv:?}: {a} outside [{lo}, {hi}]"
                    );
                    least = least.min(a);
                    most = most.max(a);
                }
            }
            assert!(
                lo >= least - slack && hi <= most + slack,
                "{sense:?}: [{lo}, {hi}] against the grid's [{least}, {most}]"
            );
            got.push([lo, hi]);
        }
        got.sort_by(|x, y| x[0].total_cmp(&y[0]));
        [got[0], got[1]]
    }

    /// The paraboloid `z = x^2 + y^2` over `[-a, a]^2`, an exact biquadratic Bezier net
    /// (normal `Du x Dv = (-2 x, -2 y, 1)`), as a B-spline surface.
    fn paraboloid(a: f64) -> Surface {
        let xs = [-a, 0.0, a];
        let zs = [a * a, -a * a, a * a];
        let rows = xs
            .iter()
            .zip(zs)
            .map(|(&x, zx)| {
                xs.iter()
                    .zip(zs)
                    .map(|(&y, zy)| CPoint::new(x, y, zx + zy, NOW))
                    .collect()
            })
            .collect();
        let knots = vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0];
        let net = NlSurface::new(rows, 2, 2, knots.clone(), knots).unwrap();
        Surface::from(BSplineSurface::from_nurb(net, false))
    }

    /// A B-spline face in both its senses (#23138 review): from `+z` one use's normals turn
    /// `0` to `atan(2 a sqrt 2)` (at the corners) and the other's `pi` less that to `pi`;
    /// from `+x` both a quarter turn less to more `atan(2 a)`. Each interval holds the
    /// outward normal over a grid of the face and its closed form, within `0.05`.
    #[test]
    fn a_b_spline_face_s_interval_holds_its_normals_in_both_senses() {
        let mut k = Kernel::default();
        let a = 0.25;
        let corner = det::atan(2.0 * a * 2.0_f64.sqrt());
        let [up, down] = sheet_intervals(&mut k, paraboloid(a), Vec3::new(0.0, 0.0, 1.0), 0.05);
        assert!(
            up[0] == 0.0 && (corner..=corner + 0.05).contains(&up[1]),
            "{up:?}"
        );
        assert!(
            (PI - corner - 0.05..=PI - corner).contains(&down[0]) && down[1] == PI,
            "{down:?}"
        );
        let side = det::atan(2.0 * a);
        let across = sheet_intervals(&mut k, paraboloid(a), Vec3::new(1.0, 0.0, 0.0), 0.05);
        for [lo, hi] in across {
            assert!(
                (0.5 * PI - side - 0.05..=0.5 * PI - side).contains(&lo),
                "{lo}"
            );
            assert!(
                (0.5 * PI + side..=0.5 * PI + side + 0.05).contains(&hi),
                "{hi}"
            );
        }
    }

    /// Each sense's [`normal_angle_interval_on_arc`] of a sheet of `surface` from `d`, sorted by
    /// its least angle: checked to hold the normals at a grid of points and to come within
    /// `slack` of the grid's range, as [`sheet_intervals`] checks [`normal_angle_interval`]'s, and
    /// never wider than [`normal_angle_interval`] for the same use.
    fn arc_sheet_intervals(k: &mut Kernel, surface: Surface, d: Vec3, slack: f64) -> [[f64; 2]; 2] {
        let (b, f) = sheet_on(k, surface, 1e-6).unwrap();
        let (one, other) = fp2::faceuses(&b, f).unwrap();
        let bx = fp2::surface(&b, f)
            .unwrap()
            .unwrap()
            .natural_uv_domain_with_nurb(k)
            .unwrap();
        let mut got = Vec::new();
        for fu in [one.unwrap(), other.unwrap()] {
            let sense = b.faceuse(fu).unwrap().orientation;
            let [lo, hi] = normal_angle_interval_on_arc(k, &b, f, fu, d)
                .unwrap()
                .unwrap_or_else(|| panic!("{sense:?}: no interval"));
            if let Some([wlo, whi]) = normal_angle_interval(k, &b, f, fu, d).unwrap() {
                assert!(
                    lo >= wlo - 1e-12 && hi <= whi + 1e-12,
                    "{sense:?}: [{lo}, {hi}] wider than [{wlo}, {whi}]"
                );
            }
            let (mut least, mut most) = (f64::INFINITY, f64::NEG_INFINITY);
            for i in 0..=10 {
                for j in 0..=10 {
                    let (s, t) = (f64::from(i) / 10.0, f64::from(j) / 10.0);
                    let uv = Point2::new(
                        bx.min().x + s * (bx.max().x - bx.min().x),
                        bx.min().y + t * (bx.max().y - bx.min().y),
                    );
                    let Some(n) = outward_at(k, &b, f, uv, fu).unwrap() else {
                        continue;
                    };
                    let a = angle(n.value, d);
                    let off = 2.0 * n.bound + 1e-12;
                    assert!(
                        (lo - off..=hi + off).contains(&a),
                        "{sense:?} at {uv:?}: {a} outside [{lo}, {hi}]"
                    );
                    least = least.min(a);
                    most = most.max(a);
                }
            }
            assert!(
                lo >= least - slack && hi <= most + slack,
                "{sense:?}: [{lo}, {hi}] against the grid's [{least}, {most}]"
            );
            got.push([lo, hi]);
        }
        got.sort_by(|x, y| x[0].total_cmp(&y[0]));
        [got[0], got[1]]
    }

    /// A cylinder face less than a whole turn bounds its normals by their own arc, to rounding
    /// (the net's pieces reached about 0.0175° past a quarter round's, more than a draft's
    /// undercut slack): about the axis `Z`, over the angles `[a0, a1]`, from `d` with
    /// `s = |d square to Z|`, one use's normals run over `acos(s cos(phi - phi_d))` on the
    /// arc, the other's `pi` less those, swapped parameters or not.
    #[test]
    fn a_partial_cylinder_bounds_its_normals_by_their_own_arc() {
        let sheet_intervals = arc_sheet_intervals;
        let mut k = Kernel::default();
        let deg = PI / 180.0;
        let acos = |c: f64| det::acos(c);
        for swap in [false, true] {
            for (a0, a1, d, want) in [
                // a quarter round seen across its axis from one end of the arc
                (0.0, 90.0, Vec3::X, [0.0, 0.5 * PI]),
                // an arc that holds neither phi_d nor its opposite: its ends bound it
                (30.0, 60.0, Vec3::X, [30.0 * deg, 60.0 * deg]),
                // phi_d inside the arc: the least angle is 0
                (
                    0.0,
                    90.0,
                    Vec3::new(1.0, 1.0, 0.0) * det::sqrt(0.5),
                    [0.0, 45.0 * deg],
                ),
                // d tilted toward the axis: s = 0.6
                (0.0, 90.0, Vec3::new(0.6, 0.0, 0.8), [acos(0.6), 0.5 * PI]),
            ] {
                let cylinder = Cone::new_bounded(
                    Vec3::ZERO,
                    Vec3::X,
                    Vec3::Y,
                    2.0,
                    2.0,
                    a0,
                    a1,
                    1.0,
                    swap,
                    false,
                    false,
                );
                let [out, inward] = sheet_intervals(&mut k, Surface::from(cylinder), d, 0.01);
                let close = |got: [f64; 2], want: [f64; 2]| {
                    (got[0] - want[0]).abs() < 1e-9 && (got[1] - want[1]).abs() < 1e-9
                };
                assert!(
                    close(out, want),
                    "{swap} [{a0}, {a1}] {d:?}: {out:?}, want {want:?}"
                );
                let other = [PI - want[1], PI - want[0]];
                assert!(
                    close(inward, other),
                    "{swap} [{a0}, {a1}] {d:?}: {inward:?}, want {other:?}"
                );
            }
        }
    }

    /// #35612 (QA): a half-cone (radius 2 to 2.5 over a height of 1, so a half angle `alpha =
    /// atan 0.5`, over the angles -90° to 90°) is bounded by its own normals' arc as a cylinder is:
    /// seen across its axis (from +x) its outward normals turn from `alpha` (at phi = 0) to a
    /// quarter turn (its edges), and the other use's from a quarter turn to `pi - alpha`; seen
    /// along its axis every normal makes one angle, a quarter turn plus `alpha`, or less it. Both
    /// within rounding, where the closed forms reach past a quarter turn (a tapered slot's ends
    /// read as undercuts).
    #[test]
    fn a_partial_cone_bounds_its_normals_by_their_own_arc() {
        let mut k = Kernel::default();
        let alpha = det::atan(0.5);
        for swap in [false, true] {
            for (d, want) in [
                (Vec3::X, [alpha, 0.5 * PI]),
                (
                    Vec3::new(0.0, 0.0, 1.0),
                    [0.5 * PI + alpha, 0.5 * PI + alpha],
                ),
            ] {
                let cone = Cone::new_bounded(
                    Vec3::ZERO,
                    Vec3::X,
                    Vec3::Y,
                    2.0,
                    2.5,
                    -90.0,
                    90.0,
                    1.0,
                    swap,
                    false,
                    false,
                );
                let [first, second] = arc_sheet_intervals(&mut k, Surface::from(cone), d, 0.01);
                let close = |got: [f64; 2], want: [f64; 2]| {
                    (got[0] - want[0]).abs() < 1e-9 && (got[1] - want[1]).abs() < 1e-9
                };
                let other = [PI - want[1], PI - want[0]];
                let (lower, upper) = if want[0] <= other[0] {
                    (want, other)
                } else {
                    (other, want)
                };
                assert!(
                    close(first, lower) && close(second, upper),
                    "{swap} {d:?}: {first:?} {second:?}, want {lower:?} {upper:?}"
                );
            }
        }
    }

    /// A whole turn of a cylinder has no arc to bound its normals by: its normals face every
    /// way square to its axis, so from a direction across the axis their angles run the whole
    /// `0..=pi`, and any bound must hold them all (or prove nothing). Its parameters' two ends
    /// can evaluate to one point, as about an axis at (0, 10, 0), which must not read as an arc
    /// of no width.
    #[test]
    fn a_whole_turn_of_a_cylinder_is_not_bounded_as_an_arc() {
        let mut k = Kernel::default();
        for origin in [Vec3::ZERO, Vec3::new(0.0, 10.0, 0.0)] {
            for swap in [false, true] {
                let cylinder = Cone::new_bounded(
                    origin,
                    Vec3::X,
                    Vec3::Y,
                    2.0,
                    2.0,
                    0.0,
                    360.0,
                    1.0,
                    swap,
                    false,
                    false,
                );
                let (b, f) = sheet_on(&mut k, Surface::from(cylinder), 1e-6).unwrap();
                let (one, other) = fp2::faceuses(&b, f).unwrap();
                for fu in [one.unwrap(), other.unwrap()] {
                    if let Some([lo, hi]) =
                        normal_angle_interval_on_arc(&k, &b, f, fu, Vec3::X).unwrap()
                    {
                        assert!(
                            lo <= 1e-9 && hi >= PI - 1e-9,
                            "{origin:?} {swap}: [{lo}, {hi}] leaves normals out"
                        );
                    }
                }
            }
        }
    }

    /// The round on a rim (#31821): a whole turn of a ring torus over a quarter of its minor
    /// circle, whose ball reaches the axis. From the axis the outward normals of one use turn
    /// `0` to a quarter turn (the upper outer quarter) or a quarter turn to `pi` (the lower
    /// one), and from a tilted direction by the tilt more to either side.
    #[test]
    fn a_whole_turn_of_a_torus_round_bounds_its_normals_by_their_heights() {
        let mut k = Kernel::default();
        let tilted = Vec3::new(0.6, 0.0, 0.8);
        let tilt = angle(Vec3::Z, tilted);
        for origin in [Vec3::ZERO, Vec3::new(3.0, -40.0, 8.0)] {
            for (from, to, centre) in [(0.0, 90.0, PI * 0.25), (270.0, 360.0, PI * 0.75)] {
                let torus = |k: &Kernel| {
                    let mut torus = Torus::new(
                        k,
                        origin,
                        Vec3::X,
                        Vec3::Y,
                        Extent2d::from_bounds(0.0, from, 360.0, to),
                        8.0,
                        2.0,
                        TorusOptions::default(),
                    )
                    .unwrap();
                    torus.make_nurb(k).unwrap();
                    Surface::from(torus)
                };
                let surface = torus(&k);
                let [near, far] = sheet_intervals_of(
                    &mut k,
                    surface,
                    Vec3::Z,
                    0.01,
                    normal_angle_interval_on_rounds,
                );
                // the outer use faces away from the minor circle, the other back at it
                let (outer, inner) = if centre < PI * 0.5 {
                    (near, far)
                } else {
                    (far, near)
                };
                for ([lo, hi], centre) in [(outer, centre), (inner, PI - centre)] {
                    assert!(
                        (lo - (centre - PI * 0.25)).abs() < 1e-5,
                        "{origin:?} {from}: {lo}"
                    );
                    assert!(
                        (hi - (centre + PI * 0.25)).abs() < 1e-5,
                        "{origin:?} {from}: {hi}"
                    );
                }
                // the grid's 36 degree steps about the axis miss the tilted direction itself
                let surface = torus(&k);
                let rounds = normal_angle_interval_on_rounds;
                for [lo, hi] in sheet_intervals_of(&mut k, surface, tilted, 0.05, rounds) {
                    let centre = if lo < PI * 0.25 { PI * 0.25 } else { PI * 0.75 };
                    assert!(
                        (lo - (centre - PI * 0.25 - tilt).max(0.0)).abs() < 1e-5,
                        "{lo}"
                    );
                    assert!(
                        (hi - (centre + PI * 0.25 + tilt).min(PI)).abs() < 1e-5,
                        "{hi}"
                    );
                }
                // the shared bound is as it was: the ball of a whole turn reaches the axis
                let surface = torus(&k);
                let (b, f) = sheet_on(&mut k, surface, 1e-6).unwrap();
                let (one, other) = fp2::faceuses(&b, f).unwrap();
                for fu in [one.unwrap(), other.unwrap()] {
                    assert_eq!(normal_angle_interval(&k, &b, f, fu, Vec3::Z).unwrap(), None);
                }
            }
        }
    }

    /// A partial ring torus whose bounding ball exceeds its minor radius (for example a fillet
    /// blend on a wide curved wall, major 46, minor 6, major arc 32 deg, minor arc 90..180 deg)
    /// proves nothing under the ball bound (`normal_angle_interval`), yet its exact UV arcs
    /// bound its normals to rounding (`normal_angle_interval_on_arcs`), including at exact
    /// 90-degree tangency, for any `swap_uv` and `inside_out`. A full torus (360 x 360 deg)
    /// still proves nothing.
    #[test]
    fn a_partial_ring_torus_bounds_its_normals_by_its_uv_arcs() {
        let mut k = Kernel::default();
        let origin = Vec3::new(0.0, 51.96152422706632, 24.0);
        let d = Vec3::new(0.0, -1.0, 0.0);
        for swap_uv in [false, true] {
            for inside_out in [false, true] {
                let opts = TorusOptions {
                    swap_uv,
                    inside_out,
                    ..TorusOptions::default()
                };
                let make = |k: &Kernel| {
                    let mut t = Torus::new(
                        k,
                        origin,
                        Vec3::X,
                        Vec3::Y,
                        Extent2d::from_bounds(-106.0, 90.0, -74.0, 180.0),
                        46.0,
                        6.0,
                        opts.clone(),
                    )
                    .unwrap();
                    t.make_nurb(k).unwrap();
                    Surface::from(t)
                };
                // The shared ball bound returns None because the 25 mm box's ball swallows the
                // minor-circle spine (radius 6).
                let s = make(&k);
                let (b, f) = sheet_on(&mut k, s, 1e-6).unwrap();
                let (one, other) = fp2::faceuses(&b, f).unwrap();
                for fu in [one.unwrap(), other.unwrap()] {
                    assert_eq!(normal_angle_interval(&k, &b, f, fu, d).unwrap(), None);
                }
                // Exact UV-arc bound: one use faces into -Y (0..pi/2, tangent at psi = 90 deg),
                // the other away (pi/2..pi).
                let s = make(&k);
                let [toward, away] =
                    sheet_intervals_of(&mut k, s, d, 1e-2, normal_angle_interval_on_arcs);
                assert!(
                    toward[0].abs() < 1e-9 && (toward[1] - 0.5 * PI).abs() < 1e-9,
                    "{swap_uv} {inside_out}: toward={toward:?}"
                );
                assert!(
                    (away[0] - 0.5 * PI).abs() < 1e-9 && (away[1] - PI).abs() < 1e-9,
                    "{swap_uv} {inside_out}: away={away:?}"
                );
            }
        }
        // An interior patch [15, 75] x [20, 70] against a tilted direction d = (0.6, 0, 0.8):
        // cos(phi) in [cos(75 deg), cos(15 deg)], A = 0.6 * cos(phi), dz = 0.8.
        let deg = PI / 180.0;
        let mut t = Torus::new(
            &k,
            Vec3::ZERO,
            Vec3::X,
            Vec3::Y,
            Extent2d::from_bounds(15.0, 20.0, 75.0, 70.0),
            20.0,
            4.0,
            TorusOptions::default(),
        )
        .unwrap();
        t.make_nurb(&k).unwrap();
        let tilted = Vec3::new(0.6, 0.0, 0.8);
        let [near, far] = sheet_intervals_of(
            &mut k,
            Surface::from(t),
            tilted,
            0.02,
            normal_angle_interval_on_arcs,
        );
        // Max dot on [15, 75] x [20, 70]: phi = 15 deg (A = 0.6 cos 15), psi* = atan2(0.8, A)
        // = 54.09 deg in [20, 70], so max = hypot(A, 0.8).
        // Min dot: phi = 75 deg (A = 0.6 cos 75), psi = 20 deg -> A cos 20 + 0.8 sin 20.
        let a_hi = 0.6 * det::cos(15.0 * deg);
        let a_lo = 0.6 * det::cos(75.0 * deg);
        let want_lo = det::acos(Vec3::new(a_hi, 0.8, 0.0).length());
        let want_hi = det::acos(a_lo * det::cos(20.0 * deg) + 0.8 * det::sin(20.0 * deg));
        assert!(
            (near[0] - want_lo).abs() < 1e-9 && (near[1] - want_hi).abs() < 1e-9,
            "near={near:?}, want=[{want_lo}, {want_hi}]"
        );
        assert!(
            (far[0] - (PI - want_hi)).abs() < 1e-9 && (far[1] - (PI - want_lo)).abs() < 1e-9,
            "far={far:?}"
        );
        // Full 360 x 360 torus: normals span all directions, so no narrowed interval is claimed.
        let mut full = Torus::new(
            &k,
            Vec3::ZERO,
            Vec3::X,
            Vec3::Y,
            Extent2d::from_bounds(0.0, 0.0, 360.0, 360.0),
            20.0,
            4.0,
            TorusOptions::default(),
        )
        .unwrap();
        full.make_nurb(&k).unwrap();
        let (b, f) = sheet_on(&mut k, Surface::from(full), 1e-6).unwrap();
        let (one, other) = fp2::faceuses(&b, f).unwrap();
        for fu in [one.unwrap(), other.unwrap()] {
            if let Some([lo, hi]) = normal_angle_interval_on_arcs(&k, &b, f, fu, d).unwrap() {
                assert!(lo <= 1e-9 && hi >= PI - 1e-9, "[{lo}, {hi}]");
            }
        }
    }

    /// A non-uniformly parameterised rational circle generator covering 330 degrees
    /// (`0 -> 90 -> 180 -> 270 -> 330` degrees with knot breaks at `0, 0.01, 0.02, 0.03, 1`):
    /// uniform sampling at 8 steps would jump 275 degrees in the first step and wrap onto the
    /// complementary 30-degree wedge, missing `psi = 180` degrees. Exact Bezier-patch
    /// decomposition certifies the true 330-degree arc and exact normal-angle bounds.
    #[test]
    fn a_non_uniformly_parameterised_torus_is_certified_without_sampling() {
        let mut k = Kernel::default();
        let major = 20.0;
        let minor = 4.0;
        let w45 = 0.5_f64.sqrt();
        let w30 = 0.75_f64.sqrt();
        let rpt = |x: f64, z: f64, w: f64| CPoint::new(x * w, 0.0, z * w, w);
        let pw = vec![
            rpt(major + minor, 0.0, 1.0),
            rpt(major + minor, minor, w45),
            rpt(major, minor, 1.0),
            rpt(major - minor, minor, w45),
            rpt(major - minor, 0.0, 1.0),
            rpt(major - minor, -minor, w45),
            rpt(major, -minor, 1.0),
            rpt(major + minor / 3.0_f64.sqrt(), -minor, w30),
            rpt(major + minor * w30, -0.5 * minor, 1.0),
        ];
        let knots = vec![
            0.0, 0.0, 0.0, 0.01, 0.01, 0.02, 0.02, 0.03, 0.03, 1.0, 1.0, 1.0,
        ];
        let cur = NurbCurve::new(pw, 2, knots).unwrap();
        let gen = Curve::from(BSplineCurve::from_nurb(cur, 3, false));
        let make = |k: &Kernel, swap_uv: bool| {
            let mut t = Torus::new(
                k,
                Vec3::ZERO,
                Vec3::X,
                Vec3::Y,
                Extent2d::from_bounds(-15.0, 0.0, 15.0, 330.0),
                major,
                minor,
                TorusOptions {
                    swap_uv,
                    inside_out: false,
                    circle_nurb: Some(gen.clone()),
                },
            )
            .unwrap();
            t.make_nurb(k).unwrap();
            Surface::from(t)
        };
        let deg = PI / 180.0;
        // Direction pointing into the centre of the missing 30-degree minor wedge (-15 deg):
        // outward normals span [15 deg, 180 deg] from `d_gap`, inward [0 deg, 165 deg].
        let d_gap = Vec3::new(det::cos(15.0 * deg), 0.0, -det::sin(15.0 * deg));
        for swap_uv in [false, true] {
            let s = make(&k, swap_uv);
            let (b, f) = sheet_on(&mut k, s, 1e-6).unwrap();
            let (one, other) = fp2::faceuses(&b, f).unwrap();
            // Against +X, psi = 0 gives angle 0 and psi = 180 gives angle pi: no narrower bound
            // may be claimed.
            for fu in [one.unwrap(), other.unwrap()] {
                if let Some([lo, hi]) =
                    normal_angle_interval_on_arcs(&k, &b, f, fu, Vec3::X).unwrap()
                {
                    assert!(lo <= 1e-9 && hi >= PI - 1e-9, "{swap_uv}: [{lo}, {hi}]");
                }
            }
            // Against `d_gap`, the exact certified intervals are [0, 165 deg] and [15 deg, 180 deg].
            let mut got = Vec::new();
            for fu in [one.unwrap(), other.unwrap()] {
                got.push(
                    normal_angle_interval_on_arcs(&k, &b, f, fu, d_gap)
                        .unwrap()
                        .expect("missing 30-degree wedge yields a nontrivial certified interval"),
                );
            }
            got.sort_by(|a, b| a[0].total_cmp(&b[0]));
            let (inward, outward) = (got[0], got[1]);
            assert!(
                inward[0].abs() < 1e-9 && (inward[1] - 165.0 * deg).abs() < 1e-9,
                "{swap_uv}: inward={inward:?}"
            );
            assert!(
                (outward[0] - 15.0 * deg).abs() < 1e-9 && (outward[1] - PI).abs() < 1e-9,
                "{swap_uv}: outward={outward:?}"
            );
        }
    }

    #[test]
    fn a_full_frustum_bounds_its_normal_angles_in_both_senses() {
        let mut k = Kernel::default();
        let d = Vec3::new(0.6, 0.0, 0.8);
        let tilt = angle(Vec3::Z, d);
        for swap in [false, true] {
            let cone = Cone::new_bounded(
                Vec3::ZERO,
                Vec3::X,
                Vec3::Y,
                2.0,
                3.0,
                0.0,
                360.0,
                1.0,
                swap,
                false,
                false,
            );
            let [up, down] = sheet_intervals(&mut k, Surface::from(cone), d, 0.01);
            for ([lo, hi], centre) in [(up, PI * 0.25), (down, PI * 0.75)] {
                assert!((lo - (centre - tilt)).abs() < 1e-12, "{swap}: {lo}");
                assert!((hi - (centre + tilt)).abs() < 1e-12, "{swap}: {hi}");
            }
        }
    }

    /// The parabola `y = x^2`, `x` in `[-a, a]` (a quadratic Bezier over `[0, 2]`), extruded
    /// 1 along `+z`, its generator along the net's `u` or, swapped, its `v`.
    fn parabola_extrusion(k: &Kernel, a: f64, swap: bool) -> Surface {
        let pw = vec![
            CPoint::new(-a, a * a, 0.0, NOW),
            CPoint::new(0.0, -a * a, 0.0, NOW),
            CPoint::new(a, a * a, 0.0, NOW),
        ];
        let cur = NurbCurve::new(pw, 2, vec![0.0, 0.0, 0.0, 2.0, 2.0, 2.0]).unwrap();
        let gen = Curve::from(BSplineCurve::from_nurb(cur, 3, false));
        let domain = Extent2d::from_bounds(0.0, 0.0, 2.0, 1.0);
        let start = Point3::new(-a, a * a, 0.0);
        let mut e =
            SurfOfExtrusion::new(k, gen, start, Vec3::new(0.0, 0.0, 1.0), domain, swap).unwrap();
        e.make_nurb(k).unwrap();
        Surface::from(e)
    }

    /// An extruded B-spline profile with and without `swap_uv` (#23138 review: a swapped
    /// extrusion's parameters were read as the generator's): its normal is along
    /// `(2 x, -1, 0)`, so from `+y` one use's normals turn `0` to `atan(2 a)` and the other's
    /// `pi` less that to `pi`, the same swapped or not; each holds a grid of the face. The
    /// swapped net's domain is the unswapped one's turned (generator `[0, 2]` along `v`).
    #[test]
    fn an_extruded_profile_s_interval_is_the_same_swapped_or_not() {
        let mut k = Kernel::default();
        let a = 0.5;
        let exact = det::atan(2.0 * a);
        let y = Vec3::new(0.0, 1.0, 0.0);
        for swap in [false, true] {
            let surface = parabola_extrusion(&k, a, swap);
            assert!(matches!(surface.kind(), SurfaceKind::SurfOfExtrusion(_)));
            let bx = surface.natural_uv_domain_with_nurb(&k).unwrap();
            let generator_along_v = bx.max().y > 1.5;
            assert_eq!(generator_along_v, swap, "{bx:?}");
            let [toward, away] = sheet_intervals(&mut k, surface, y, 0.05);
            assert!(
                toward[0] == 0.0 && (exact..=exact + 0.05).contains(&toward[1]),
                "{swap}: {toward:?}"
            );
            assert!(
                (PI - exact - 0.05..=PI - exact).contains(&away[0]) && away[1] == PI,
                "{swap}: {away:?}"
            );
        }
    }

    /// The piece `[u0, u1] x [v0, v1]` (fractions of its box) of the net of the sphere of
    /// radius `r` about `c`.
    fn sphere_piece(k: &Kernel, c: Point3, r: f64, u: [f64; 2], v: [f64; 2]) -> BSplineSurface {
        let sp = Sphere::create_canonical(k, &Axis2Placement::new(c, Vec3::X, Vec3::Y), r).unwrap();
        let mut s = Surface::from(sp.base().base().copy());
        for (param, [lo, hi]) in [(SurfParamType::U, u), (SurfParamType::V, v)] {
            let bx = s.natural_uv_domain_with_nurb(k).unwrap();
            let (a, b) = match param {
                SurfParamType::U => (bx.min().x, bx.max().x),
                _ => (bx.min().y, bx.max().y),
            };
            if hi < 1.0 {
                s = s.split_at(k, a + hi * (b - a), param).unwrap().0;
            }
            if lo > 0.0 {
                // the new box's start is `a`; the cut at `lo` of the old box
                s = s.split_at(k, a + lo * (b - a), param).unwrap().1;
            }
        }
        match s.kind() {
            SurfaceKind::BSpline(net) => net.copy(),
            other => panic!("a sphere's piece is a B-spline: {other:?}"),
        }
    }

    /// A ball patch is bounded by its sphere (#23138 review): a piece of a sphere's net as a
    /// ball patch, from the direction to its middle, has one use's normals from `0` and the
    /// other's to `pi`, each holding a grid of the face; the same net on a sphere it is not
    /// on (its centre moved) proves nothing. A cap to the pole: as a ball patch it is
    /// bounded (the sphere's normal is radial at the pole), as a plain B-spline net it is
    /// not (`Du x Dv` vanishes at the pole, so no cone holds it).
    #[test]
    fn a_ball_patch_is_bounded_by_its_sphere_and_a_net_s_pole_by_nothing() {
        let mut k = Kernel::default();
        let c = Point3::new(0.5, -1.0, 2.0);
        let r = 1.5;
        let piece = sphere_piece(&k, c, r, [0.3, 0.4], [0.55, 0.65]);
        let patch = Surface::from(BallPatch::create(&piece, c, r).unwrap());
        let bx = patch.natural_uv_domain_with_nurb(&k).unwrap();
        let mid = patch.evaluate_point(&k, bx.evaluate(0.5, 0.5)).unwrap();
        let d = (mid - c) / (mid - c).length();
        let [out, inward] = sheet_intervals(&mut k, patch, d, 0.3);
        assert!(out[0] == 0.0 && inward[1] == PI, "{out:?} {inward:?}");
        let off =
            Surface::from(BallPatch::create(&piece, c + Vec3::new(0.1, 0.0, 0.0), r).unwrap());
        let (b, f) = sheet_on(&mut k, off, 1e-6).unwrap();
        let (one, other) = fp2::faceuses(&b, f).unwrap();
        for fu in [one.unwrap(), other.unwrap()] {
            assert_eq!(normal_angle_interval(&k, &b, f, fu, d).unwrap(), None);
        }
        let cap = sphere_piece(&k, c, r, [0.25, 0.5], [0.8, 1.0]);
        let up = Vec3::new(0.0, 0.0, 1.0);
        sheet_intervals(
            &mut k,
            Surface::from(BallPatch::create(&cap, c, r).unwrap()),
            up,
            0.6,
        );
        let (b, f) = sheet_on(&mut k, Surface::from(cap), 1e-6).unwrap();
        let (one, other) = fp2::faceuses(&b, f).unwrap();
        for fu in [one.unwrap(), other.unwrap()] {
            assert_eq!(normal_angle_interval(&k, &b, f, fu, up).unwrap(), None);
        }
    }

    /// A B-spline sheet on `surface` over the parameter box `bx` (a face on part of the
    /// surface), and that face.
    fn sheet_over(k: &mut Kernel, surface: Surface, bx: &Extent2d) -> (Brep, FaceId) {
        let mut b = crate::topology::brep::p3::new_brep(
            k,
            crate::geom::tol::USE_DEFAULT,
            crate::geom::tol::USE_DEFAULT,
        )
        .unwrap();
        b.set_tolerance(1e-6);
        let f = crate::topology::brep::sheet::face_on(k, &mut b, surface, bx).unwrap();
        b.refresh_cached_topology();
        (b, f)
    }

    /// `0.01°`, the threshold the tests below ask about, in radians.
    const HUNDREDTH: f64 = 0.01 * PI / 180.0;

    /// [`normal_angle_past`] of face `f`'s use `fu` from `d` past `angle`; a point it gives is
    /// checked: on the face's surface at its `uv`, and its outward normal there turns past
    /// `angle` from `d`.
    fn past_checked(
        k: &Kernel,
        b: &mut Brep,
        f: FaceId,
        fu: FaceuseId,
        d: Vec3,
        angle: f64,
    ) -> Option<NormalPast> {
        let found = normal_angle_past(k, b, f, fu, d, angle).unwrap();
        if let Some(NormalPast::Somewhere { uv, point }) = found {
            let surface = fp2::surface(b, f).unwrap().unwrap();
            let at = surface.evaluate_point(k, uv).unwrap();
            assert!(
                point.distance(at) < 1e-12,
                "{point:?} is not the surface at {uv:?}"
            );
            let n = outward_at(k, b, f, uv, fu).unwrap().unwrap();
            let a = angle_between(n.value, d);
            assert!(
                a > angle,
                "the witness at {uv:?} turns {a}, not past {angle}"
            );
        }
        found
    }

    /// The angle between `n` and `d`, of any lengths.
    fn angle_between(n: Vec3, d: Vec3) -> f64 {
        det::atan2(n.cross(d).length(), n.dot(d))
    }

    /// A wall along `+x` swept along a cubic in the `yz` plane (the line from `x = 0` to
    /// `x = 10` moved along the curve: Model C's line faces, #35612): every normal is square to
    /// `x`, exactly. The cubic's normals turn, so the interval's cones reach past a quarter
    /// turn by their half angle (up to 1.15°), past `0.01°`; `normal_angle_past` proves no
    /// normal past `90.01°`, in both senses, and finds one past `89°` (all are).
    fn swept_wall() -> Surface {
        let curve = [[0.0, 0.0], [0.0, 20.0], [10.0, 35.0], [10.0, 60.0]];
        let rows = [0.0, 10.0]
            .iter()
            .map(|&x| {
                curve
                    .iter()
                    .map(|&[y, z]| CPoint::new(x, y, z, NOW))
                    .collect()
            })
            .collect();
        let net = NlSurface::new(
            rows,
            1,
            3,
            vec![0.0, 0.0, 1.0, 1.0],
            vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0],
        )
        .unwrap();
        Surface::from(BSplineSurface::from_nurb(net, false))
    }

    #[test]
    fn a_wall_along_a_direction_is_proved_within_a_quarter_turn_where_its_interval_reaches_past() {
        let mut k = Kernel::default();
        let x = Vec3::new(1.0, 0.0, 0.0);
        let (mut b, f) = sheet_on(&mut k, swept_wall(), 1e-6).unwrap();
        let (one, other) = fp2::faceuses(&b, f).unwrap();
        for fu in [one.unwrap(), other.unwrap()] {
            let [_, hi] = normal_angle_interval(&k, &b, f, fu, x).unwrap().unwrap();
            assert!(hi > FRAC_PI_2 + HUNDREDTH, "the interval reaches only {hi}");
            assert_eq!(
                past_checked(&k, &mut b, f, fu, x, FRAC_PI_2 + HUNDREDTH),
                Some(NormalPast::Nowhere)
            );
            assert!(matches!(
                past_checked(&k, &mut b, f, fu, x, 89.0_f64.to_radians()),
                Some(NormalPast::Somewhere { .. })
            ));
        }
    }

    /// The paraboloid's half `x <= 0` (a face on part of its net, #35612's loft at its parting
    /// line): from `+x` its normals `(-2 x, -2 y, 1)` turn up to a quarter turn exactly, on the
    /// edge `x = 0`, and lean away elsewhere. In the sense whose normals rise along `+z`, nothing
    /// is past `90.01°` (the interval reaches past it), and something is past `88°`, beside the
    /// edge; in the other sense the normals lean back, so a point is past `90.01°`. The rest of
    /// the surface, `x > 0`, which leans back in the first sense, is not the face's.
    #[test]
    fn a_face_square_to_a_direction_only_along_its_edge_leans_back_nowhere() {
        let mut k = Kernel::default();
        let x = Vec3::new(1.0, 0.0, 0.0);
        let half = Extent2d::from_bounds(0.0, 0.0, 0.5, 1.0);
        let (mut b, f) = sheet_over(&mut k, paraboloid(0.25), &half);
        let (one, other) = fp2::faceuses(&b, f).unwrap();
        for fu in [one.unwrap(), other.unwrap()] {
            let rising = outward_at(&k, &b, f, Point2::new(0.25, 0.5), fu)
                .unwrap()
                .unwrap()
                .value
                .z
                > 0.0;
            let past = past_checked(&k, &mut b, f, fu, x, FRAC_PI_2 + HUNDREDTH);
            if rising {
                let [_, hi] = normal_angle_interval(&k, &b, f, fu, x).unwrap().unwrap();
                assert!(hi > FRAC_PI_2 + HUNDREDTH, "the interval reaches only {hi}");
                assert_eq!(past, Some(NormalPast::Nowhere));
                assert!(matches!(
                    past_checked(&k, &mut b, f, fu, x, 88.0_f64.to_radians()),
                    Some(NormalPast::Somewhere { .. })
                ));
            } else {
                assert!(
                    matches!(past, Some(NormalPast::Somewhere { .. })),
                    "{past:?}"
                );
            }
        }
    }

    /// A flat net (the square `[0, 10]^2` of `z = 0`, normal `+z` in the sense the net's `Du x
    /// Dv` gives) and a direction turned `lean` past a quarter turn from `+z`.
    fn flat_and_leaning(lean: f64) -> (Surface, Vec3) {
        let rows = [0.0, 10.0]
            .iter()
            .map(|&x| {
                [0.0, 10.0]
                    .iter()
                    .map(|&y| CPoint::new(x, y, 0.0, NOW))
                    .collect()
            })
            .collect();
        let knots = vec![0.0, 0.0, 1.0, 1.0];
        let net = NlSurface::new(rows, 1, 1, knots.clone(), knots).unwrap();
        let d = Vec3::new(det::cos(lean), 0.0, -det::sin(lean));
        (Surface::from(BSplineSurface::from_nurb(net, false)), d)
    }

    /// The sense of face `f` whose outward normal is `+z` at the middle of its box.
    fn up_use(k: &Kernel, b: &Brep, f: FaceId) -> FaceuseId {
        let (one, other) = fp2::faceuses(b, f).unwrap();
        [one.unwrap(), other.unwrap()]
            .into_iter()
            .find(|&fu| {
                outward_at(k, b, f, Point2::new(0.5, 0.5), fu)
                    .unwrap()
                    .is_some_and(|n| n.value.z > 0.5)
            })
            .unwrap()
    }

    /// A face leaning back `0.02°` and `0.011°` past square to a direction is past `0.01°`
    /// (with a point), and nowhere past `0.03°` or `0.012°`; one at exactly `0.01°` is never
    /// proved past it (the tie can't be proved either way: a caller reads it as not past).
    #[test]
    fn a_face_leaning_back_past_a_hundredth_of_a_degree_has_a_point_that_does_and_a_tie_has_none() {
        let mut k = Kernel::default();
        for (lean, beyond) in [(0.02, 0.03), (0.011, 0.012)] {
            let (surface, d) = flat_and_leaning(lean * PI / 180.0);
            let (mut b, f) = sheet_on(&mut k, surface, 1e-6).unwrap();
            let fu = up_use(&k, &b, f);
            assert!(
                matches!(
                    past_checked(&k, &mut b, f, fu, d, FRAC_PI_2 + HUNDREDTH),
                    Some(NormalPast::Somewhere { .. })
                ),
                "{lean}° isn't past 0.01°"
            );
            assert_eq!(
                past_checked(&k, &mut b, f, fu, d, FRAC_PI_2 + beyond * PI / 180.0),
                Some(NormalPast::Nowhere),
                "{lean}° is past {beyond}°"
            );
        }
        let (surface, d) = flat_and_leaning(HUNDREDTH);
        let (mut b, f) = sheet_on(&mut k, surface, 1e-6).unwrap();
        let fu = up_use(&k, &b, f);
        let tie = past_checked(&k, &mut b, f, fu, d, FRAC_PI_2 + HUNDREDTH);
        assert!(
            !matches!(tie, Some(NormalPast::Somewhere { .. })),
            "{tie:?}"
        );
    }

    /// A direction stored in the top binade (`1e308`, up to `f64::MAX`) is scaled to the same
    /// direction as a unit one and answers as it does (a review of #36095: its `2^-1023` has
    /// no normal form, so it was turned away and answered nothing).
    #[test]
    fn a_direction_as_long_as_a_float_can_be_answers_as_its_unit_direction_does() {
        let top = f64::from_bits(2046 << 52);
        for d in [
            Vec3::new(0.0, 0.0, f64::MAX),
            Vec3::new(top, -top, 3.0),
            Vec3::new(1e308, 0.0, -1e-300),
        ] {
            let s = scaled_direction(d).unwrap();
            let m = s.x.abs().max(s.y.abs()).max(s.z.abs());
            assert!((1.0..2.0).contains(&m), "{d:?} scaled to {s:?}");
            assert!(
                s.x * d.x >= 0.0 && s.y * d.y >= 0.0 && s.z * d.z >= 0.0,
                "{d:?} to {s:?}"
            );
        }
        let mut k = Kernel::default();
        for (lean, angle) in [
            (0.02, FRAC_PI_2 + HUNDREDTH),
            (0.02, FRAC_PI_2 + 0.03 * PI / 180.0),
        ] {
            let (surface, d) = flat_and_leaning(lean * PI / 180.0);
            let (mut b, f) = sheet_on(&mut k, surface, 1e-6).unwrap();
            let fu = up_use(&k, &b, f);
            let unit = normal_angle_past(&k, &mut b, f, fu, d, angle).unwrap();
            let long = normal_angle_past(&k, &mut b, f, fu, d * 1e308, angle).unwrap();
            assert!(unit.is_some(), "{lean}° at {angle}: {unit:?}");
            assert_eq!(
                std::mem::discriminant(&unit.unwrap()),
                std::mem::discriminant(&long.unwrap()),
                "{lean}° at {angle}"
            );
        }
    }

    /// A surface other than a net is read from its proved interval: a whole sphere's normals
    /// straddle any angle (nothing proved), and a ball patch's (a cap about the pole, its
    /// interval from `+x` tight) are nowhere past its upper end and somewhere past less than its
    /// lower end, at a point of it. A direction of no length or an angle past a half turn
    /// proves nothing, and a cancel stops the search.
    #[test]
    fn past_an_angle_reads_other_surfaces_by_their_interval_and_stops_on_a_cancel() {
        let mut k = Kernel::default();
        let c = Point3::new(1.0, -2.0, 0.5);
        let cap = sphere_piece(&k, c, 3.0, [0.25, 0.5], [0.8, 1.0]);
        let patch = Surface::from(BallPatch::create(&cap, c, 3.0).unwrap());
        let (mut b, f) = sheet_on(&mut k, patch, 1e-6).unwrap();
        let (one, _) = fp2::faceuses(&b, f).unwrap();
        let fu = one.unwrap();
        let x = Vec3::new(1.0, 0.0, 0.0);
        let [lo, hi] = normal_angle_interval(&k, &b, f, fu, x).unwrap().unwrap();
        assert!(lo > 0.1, "[{lo}, {hi}]");
        assert_eq!(
            past_checked(&k, &mut b, f, fu, x, hi + 0.01),
            Some(NormalPast::Nowhere)
        );
        assert!(matches!(
            past_checked(&k, &mut b, f, fu, x, lo - 0.05),
            Some(NormalPast::Somewhere { .. })
        ));
        let sphere = Sphere::create_canonical(
            &k,
            &Axis2Placement::new(Point3::ZERO, Vec3::X, Vec3::Y),
            5.0,
        )
        .unwrap();
        let (mut b, f) = sheet_on(&mut k, Surface::from(sphere), 1e-6).unwrap();
        let (one, _) = fp2::faceuses(&b, f).unwrap();
        let x = Vec3::new(1.0, 0.0, 0.0);
        assert_eq!(
            normal_angle_past(&k, &mut b, f, one.unwrap(), x, 1.0).unwrap(),
            None
        );
        let (mut b, f) = sheet_on(&mut k, swept_wall(), 1e-6).unwrap();
        let (one, _) = fp2::faceuses(&b, f).unwrap();
        let fu = one.unwrap();
        assert_eq!(
            normal_angle_past(&k, &mut b, f, fu, Vec3::ZERO, 1.0).unwrap(),
            None
        );
        assert_eq!(normal_angle_past(&k, &mut b, f, fu, x, 4.0).unwrap(), None);
        let token = crate::kernel::CancelToken::new();
        token.cancel();
        k.set_cancel_token(token);
        let e = normal_angle_past(&k, &mut b, f, fu, x, FRAC_PI_2).unwrap_err();
        assert!(e.is_cancelled(), "{e:?}");
    }

    /// A piece of the net past the angle everywhere is a witness only where the face takes its
    /// centre (a face's box can hold more of the surface than the face): on the flat net leaning
    /// back 0.02°, offered only the corner `u, v < 0.2`, the search finds a point there within a
    /// few tries, the pieces' quarters tried breadth first; offered nothing, it proves nothing
    /// after the piece's share of the tries; a classification's error stops it.
    #[test]
    fn a_piece_past_the_angle_is_a_witness_only_where_the_face_takes_its_centre() {
        use crate::surface::surface::fold_certificate::PIECE_TRIES;
        let mut k = Kernel::default();
        let (surface, d) = flat_and_leaning(0.02 * PI / 180.0);
        let (b, f) = sheet_on(&mut k, surface, 1e-6).unwrap();
        let fu = up_use(&k, &b, f);
        let s = fp2::surface(&b, f).unwrap().unwrap();
        let (normals, domain, reversed) = net_sense(&k, &b, f, fu, s).unwrap().unwrap();
        let angle = FRAC_PI_2 + HUNDREDTH;
        let mut offered = 0;
        let found = normals
            .past(&k, &domain, reversed, d, angle, &mut |uv| {
                offered += 1;
                Ok(uv.x < 0.2 && uv.y < 0.2)
            })
            .unwrap();
        let NetPast::Somewhere(uv) = found else {
            panic!("{found:?}")
        };
        assert!(uv.x < 0.2 && uv.y < 0.2, "{uv:?}");
        assert!(offered <= 1 + 4 + 16, "{offered} tries");
        let mut offered = 0;
        let none = normals
            .past(&k, &domain, reversed, d, angle, &mut |_| {
                offered += 1;
                Ok(false)
            })
            .unwrap();
        assert_eq!((none, offered), (NetPast::Unknown, PIECE_TRIES));
        let e = normals
            .past(&k, &domain, reversed, d, angle, &mut |_| {
                Err(SolidError::invalid_input(
                    "test",
                    "a classification that fails",
                ))
            })
            .unwrap_err();
        assert!(matches!(e, SolidError::InvalidInput { .. }), "{e:?}");
    }

    /// The witness's trim check (`inside_face`) takes a point decisively inside the face; a point
    /// outside it is not taken (the classification's answer, not an error); and an error that
    /// [`native_failure`] passes on, here a face the body doesn't have, stops it rather than
    /// reading as "not the face's".
    #[test]
    fn the_trim_check_takes_points_inside_the_face_and_passes_the_kernel_s_errors_on() {
        let mut k = Kernel::default();
        let half = Extent2d::from_bounds(0.0, 0.0, 0.5, 1.0);
        let (mut b, f) = sheet_over(&mut k, paraboloid(0.25), &half);
        assert!(inside_face(&k, &mut b, f, Point2::new(0.25, 0.5)).unwrap());
        assert!(!inside_face(&k, &mut b, f, Point2::new(0.75, 0.5)).unwrap());
        let e =
            inside_face(&k, &mut b, FaceId::from_index(999), Point2::new(0.25, 0.5)).unwrap_err();
        assert!(native_failure::<()>(Err(e.clone())).is_err(), "{e:?}");
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
