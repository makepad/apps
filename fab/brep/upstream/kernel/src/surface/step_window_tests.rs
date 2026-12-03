
    use super::*;
    use crate::curve::ellipse::Ellipse;
    use crate::curve::line::Line;
    use crate::nurbs::b_spline_curve::{BSplineCurve, BSplineCurveForm, CanonicalData, KnotType};
    use crate::surface::cone::Cone;
    use crate::surface::plane::Plane;
    use crate::surface::sphere::Sphere;
    use crate::surface::surf_of_revolution::SurfOfRevolution;
    use crate::surface::torus::{Torus, TorusOptions};

    const TOL: f64 = 1e-9;

    fn k() -> Kernel {
        Kernel::default()
    }

    fn p(x: f64, y: f64, z: f64) -> Point3 {
        Point3::new(x, y, z)
    }

    fn rad(deg: f64) -> f64 {
        deg.to_radians()
    }

    /// `a` equals the closed form `b` to rounding.
    #[track_caller]
    fn assert_close(a: f64, b: f64) {
        assert!(
            (a - b).abs() <= 1e-12 * (1.0 + b.abs()),
            "{a} is not {b} (difference {})",
            a - b
        );
    }

    #[track_caller]
    fn assert_window(w: &Extent2d, u: [f64; 2], v: [f64; 2]) {
        assert_close(w.u_min(), u[0]);
        assert_close(w.u_max(), u[1]);
        assert_close(w.v_min(), v[0]);
        assert_close(w.v_max(), v[1]);
    }

    /// The circle of radius `r` about `center`, its 0 degree point along `x` and its
    /// 90 degree point along `y`.
    fn circle(k: &Kernel, center: Point3, x: Vec3, y: Vec3, r: f64) -> Curve {
        let frame = Axis2Placement::new(center, x, y);
        Curve::from(Ellipse::create_canonical_circle(k, &frame, r, None, None).unwrap())
    }

    /// The circle of radius `r` about Z at height `z`.
    fn level(k: &Kernel, z: f64, r: f64) -> Curve {
        circle(k, p(0.0, 0.0, z), Vec3::X, Vec3::Y, r)
    }

    /// The point at `deg` degrees on the circle of radius `r` about Z at height `z`.
    fn round(r: f64, deg: f64, z: f64) -> Point3 {
        p(r * det::cos(rad(deg)), r * det::sin(rad(deg)), z)
    }

    /// The segment from `a` to `b`, its STEP parameter 0 at `a` and 1 at `b`.
    fn segment(a: Point3, b: Point3) -> Curve {
        Curve::from(Line::create_line_segment(3, a, b, None).unwrap())
    }

    fn edge(curve: &Curve, lo: f64, hi: f64, forward: bool) -> BoundaryEdge<'_> {
        BoundaryEdge {
            curve,
            interval: Extent1d::from_min_max(lo, hi),
            forward,
        }
    }

    /// A segment used from its start to its end.
    fn along(curve: &Curve) -> BoundaryEdge<'_> {
        edge(curve, 0.0, 1.0, true)
    }

    fn window(k: &Kernel, s: &Surface, loops: &[Vec<BoundaryEdge<'_>>]) -> Extent2d {
        face_window(k, s, loops, &[], WindowMargin::default(), TOL).unwrap()
    }

    fn cylinder(k: &Kernel) -> Surface {
        Surface::from(Cone::create_canonical_cylinder(k, &Axis2Placement::IDENTITY, 1.0).unwrap())
    }

    /// The edges of a band of the cylinder r = 1 between z = 0 and z = 3 and the angles
    /// `a` and `b`.
    struct Band {
        bottom: Curve,
        top: Curve,
        up: Curve,
        down: Curve,
        a: f64,
        b: f64,
    }

    impl Band {
        fn new(k: &Kernel, a: f64, b: f64) -> Self {
            Self {
                bottom: level(k, 0.0, 1.0),
                top: level(k, 3.0, 1.0),
                up: segment(round(1.0, b, 0.0), round(1.0, b, 3.0)),
                down: segment(round(1.0, a, 3.0), round(1.0, a, 0.0)),
                a,
                b,
            }
        }

        /// Counterclockwise in (u, v): along the bottom, up, back along the top, down.
        fn outer(&self) -> Vec<BoundaryEdge<'_>> {
            vec![
                edge(&self.bottom, self.a, self.b, true),
                along(&self.up),
                edge(&self.top, self.a, self.b, false),
                along(&self.down),
            ]
        }
    }

    /// Cylinder r = 1, the band z in [0, 3] over a quarter: u = [0, 90], v = [0, 3].
    #[test]
    fn a_cylinder_band_over_a_quarter() {
        let k = k();
        let band = Band::new(&k, 0.0, 90.0);
        let w = window(&k, &cylinder(&k), &[band.outer()]);
        assert_window(&w, [0.0, 90.0], [0.0, 3.0]);
    }

    /// The band from 300 degrees over the seam to 60, its arcs as #2609 gives them
    /// (-60..60) or split at the seam (300..360 and 0..60): either way u = [-60, 60],
    /// the kernel's convention for an angle over the seam.
    #[test]
    fn an_arc_across_the_seam() {
        let k = k();
        let s = cylinder(&k);
        let band = Band::new(&k, -60.0, 60.0);
        assert_window(&window(&k, &s, &[band.outer()]), [-60.0, 60.0], [0.0, 3.0]);

        let split = vec![
            edge(&band.bottom, 300.0, 360.0, true),
            edge(&band.bottom, 0.0, 60.0, true),
            along(&band.up),
            edge(&band.top, 0.0, 60.0, false),
            edge(&band.top, 300.0, 360.0, false),
            along(&band.down),
        ];
        assert_window(&window(&k, &s, &[split]), [-60.0, 60.0], [0.0, 3.0]);
    }

    /// Two full circles bound the whole band: u is exactly one period. From 0 degrees
    /// it is 0..360; from 90 degrees (#2609's -270..90 for a full turn from there) it
    /// starts at 90, one period down: -270..90.
    #[test]
    fn a_full_circle_is_one_period() {
        let k = k();
        let s = cylinder(&k);
        let (bottom, top) = (level(&k, 0.0, 1.0), level(&k, 3.0, 1.0));
        let full = |lo: f64, hi: f64| {
            vec![
                vec![edge(&bottom, lo, hi, true)],
                vec![edge(&top, lo, hi, false)],
            ]
        };
        assert_window(&window(&k, &s, &full(0.0, 360.0)), [0.0, 360.0], [0.0, 3.0]);
        assert_window(
            &window(&k, &s, &full(-270.0, 90.0)),
            [-270.0, 90.0],
            [0.0, 3.0],
        );
    }

    /// A rectangle on a plane whose frame is moved and turned: its box exactly.
    #[test]
    fn a_rectangle_on_a_plane() {
        let k = k();
        let (o, x, y) = (p(1.0, -2.0, 0.5), Vec3::Y, Vec3::Z);
        let s = Surface::from(Plane::create_canonical(&Axis2Placement::new(o, x, y)).unwrap());
        let at = |u: f64, v: f64| o + u * x + v * y;
        let sides = [
            segment(at(1.0, 2.0), at(4.0, 2.0)),
            segment(at(4.0, 2.0), at(4.0, 5.0)),
            segment(at(4.0, 5.0), at(1.0, 5.0)),
            segment(at(1.0, 5.0), at(1.0, 2.0)),
        ];
        let l: Vec<_> = sides.iter().map(along).collect();
        assert_window(&window(&k, &s, &[l]), [1.0, 4.0], [2.0, 5.0]);
    }

    /// An ellipse (a = 3, b = 1) turned by 30 degrees in a plane tilted by 45 degrees,
    /// centred at (2, 1) in the plane's frame: its box is the centre plus or minus
    /// sqrt(a^2 cos^2 30 + b^2 sin^2 30) = sqrt(7) in u and
    /// sqrt(a^2 sin^2 30 + b^2 cos^2 30) = sqrt(3) in v. On the arc -45..135 closed by
    /// its chord, the u and v maxima are inside the arc (at -10.9 and 30 degrees) and
    /// the u minimum is at an end.
    #[test]
    fn a_turned_ellipse_on_a_tilted_plane() {
        let k = k();
        let h = 0.5f64.sqrt();
        let (x, y) = (Vec3::new(h, 0.0, h), Vec3::Y);
        let s =
            Surface::from(Plane::create_canonical(&Axis2Placement::new(Vec3::ZERO, x, y)).unwrap());
        let (c30, s30) = (det::cos(rad(30.0)), det::sin(rad(30.0)));
        let (ex, ey) = (c30 * x + s30 * y, -s30 * x + c30 * y);
        let centre = 2.0 * x + y;
        let frame = Axis2Placement::new(centre, ex, ey);
        let e = Curve::from(Ellipse::create_canonical(&k, &frame, 3.0, 1.0, None, None).unwrap());
        let (r7, r3) = (7f64.sqrt(), 3f64.sqrt());
        let w = window(&k, &s, &[vec![edge(&e, 0.0, 360.0, true)]]);
        assert_window(&w, [2.0 - r7, 2.0 + r7], [1.0 - r3, 1.0 + r3]);

        let at = |t: f64| centre + 3.0 * det::cos(rad(t)) * ex + det::sin(rad(t)) * ey;
        let chord = segment(at(135.0), at(-45.0));
        let w = window(&k, &s, &[vec![edge(&e, -45.0, 135.0, true), along(&chord)]]);
        let u = |t: f64| at(t).dot(x);
        let v = |t: f64| at(t).dot(y);
        assert_window(
            &w,
            [u(135.0).min(u(-45.0)), 2.0 + r7],
            [v(135.0).min(v(-45.0)), 1.0 + r3],
        );
    }

    fn sphere(k: &Kernel) -> Surface {
        Surface::from(Sphere::create_canonical(k, &Axis2Placement::IDENTITY, 2.0).unwrap())
    }

    /// Sphere r = 2: the cap above latitude 30, bounded by its rim alone (running up u,
    /// the pole on its left), reaches the pole: u one period, v = [30, 90]. The quarter
    /// of it between the meridians at 0 and 90 degrees, up one to the pole and down the
    /// other: u = [0, 90], v = [30, 90]. The cap below latitude -30, its rim running
    /// down u: v = [-90, -30].
    #[test]
    fn a_spherical_cap_to_the_pole() {
        let k = k();
        let s = sphere(&k);
        let (z, r) = (2.0 * det::sin(rad(30.0)), 2.0 * det::cos(rad(30.0)));
        let rim = level(&k, z, r);
        let w = window(&k, &s, &[vec![edge(&rim, 0.0, 360.0, true)]]);
        assert_window(&w, [0.0, 360.0], [30.0, 90.0]);

        let east = circle(&k, Vec3::ZERO, Vec3::Y, Vec3::Z, 2.0);
        let west = circle(&k, Vec3::ZERO, Vec3::X, Vec3::Z, 2.0);
        let quarter = vec![
            edge(&rim, 0.0, 90.0, true),
            edge(&east, 30.0, 90.0, true),
            edge(&west, 30.0, 90.0, false),
        ];
        assert_window(&window(&k, &s, &[quarter]), [0.0, 90.0], [30.0, 90.0]);

        let south = level(&k, -z, r);
        let w = window(&k, &s, &[vec![edge(&south, 0.0, 360.0, false)]]);
        assert_window(&w, [0.0, 360.0], [-90.0, -30.0]);
    }

    /// A great circle of the sphere tilted by 20 degrees about Y: its latitude reaches
    /// +-20 inside the edge (at 0 and 180 degrees on it) and its longitude goes round
    /// once, so the face on its left reaches the north pole: v = [-20, 90].
    #[test]
    fn a_tilted_great_circle_on_a_sphere() {
        let k = k();
        let tilt = Vec3::new(det::cos(rad(20.0)), 0.0, det::sin(rad(20.0)));
        let g = circle(&k, Vec3::ZERO, tilt, Vec3::Y, 2.0);
        let w = window(&k, &sphere(&k), &[vec![edge(&g, 0.0, 360.0, true)]]);
        assert_window(&w, [0.0, 360.0], [-20.0, 90.0]);
    }

    /// A lune of the sphere r = 2 between the meridians at 0 and 90 degrees, each one
    /// edge from pole to pole (up the one at 90, down the one at 0): every node of the
    /// loop but the edges' middles is a pole: u = [0, 90], v = [-90, 90].
    #[test]
    fn a_lune_between_two_meridians_from_pole_to_pole() {
        let k = k();
        let east = circle(&k, Vec3::ZERO, Vec3::Y, Vec3::Z, 2.0);
        let west = circle(&k, Vec3::ZERO, Vec3::X, Vec3::Z, 2.0);
        let lune = vec![
            edge(&east, -90.0, 90.0, true),
            edge(&west, -90.0, 90.0, false),
        ];
        assert_window(
            &window(&k, &sphere(&k), &[lune]),
            [0.0, 90.0],
            [-90.0, 90.0],
        );
    }

    fn frustum(k: &Kernel) -> Surface {
        Surface::from(
            Cone::create_canonical(k, &Axis2Placement::IDENTITY, 2.0, 1.0, 2.0, false, false)
                .unwrap(),
        )
    }

    /// The cone from radius 2 at z = 0 to radius 1 at z = 2 (apex at z = 4): the band
    /// between its rims is u one period, v = [0, 2]; the part between the generators
    /// at 0 and 120 degrees is u = [0, 120]; bounded by its lower rim alone (running up
    /// u), the face reaches the apex: v = [0, 4].
    #[test]
    fn a_cone_frustum() {
        let k = k();
        let s = frustum(&k);
        let (bottom, top) = (level(&k, 0.0, 2.0), level(&k, 2.0, 1.0));
        let w = window(
            &k,
            &s,
            &[
                vec![edge(&bottom, 0.0, 360.0, true)],
                vec![edge(&top, 0.0, 360.0, false)],
            ],
        );
        assert_window(&w, [0.0, 360.0], [0.0, 2.0]);

        let up = segment(round(2.0, 120.0, 0.0), round(1.0, 120.0, 2.0));
        let down = segment(round(1.0, 0.0, 2.0), round(2.0, 0.0, 0.0));
        let part = vec![
            edge(&bottom, 0.0, 120.0, true),
            along(&up),
            edge(&top, 0.0, 120.0, false),
            along(&down),
        ];
        assert_window(&window(&k, &s, &[part]), [0.0, 120.0], [0.0, 2.0]);

        let w = window(&k, &s, &[vec![edge(&bottom, 0.0, 360.0, true)]]);
        assert_window(&w, [0.0, 360.0], [0.0, 4.0]);
    }

    fn torus(k: &Kernel) -> Surface {
        let opts = TorusOptions::default();
        Surface::from(
            Torus::create_canonical(k, &Axis2Placement::IDENTITY, 3.0, 1.0, opts, None).unwrap(),
        )
    }

    /// The tube circle of the torus (R = 3, r = 1) at `deg` degrees about Z, its angle
    /// the torus's v.
    fn tube(k: &Kernel, deg: f64) -> Curve {
        let radial = Vec3::new(det::cos(rad(deg)), det::sin(rad(deg)), 0.0);
        circle(k, 3.0 * radial, radial, Vec3::Z, 1.0)
    }

    /// Torus R = 3, r = 1: the quarter between 0 and 90 degrees over the upper half of
    /// the tube (outer equator over the top to the inner one): u = [0, 90],
    /// v = [0, 180]; the outer half of the tube (v from -90 over the seam to 90):
    /// v = [-90, 90].
    #[test]
    fn a_torus_section() {
        let k = k();
        let s = torus(&k);
        let (outer, inner) = (level(&k, 0.0, 4.0), level(&k, 0.0, 2.0));
        let (t0, t90) = (tube(&k, 0.0), tube(&k, 90.0));
        let upper = vec![
            edge(&outer, 0.0, 90.0, true),
            edge(&t90, 0.0, 180.0, true),
            edge(&inner, 0.0, 90.0, false),
            edge(&t0, 0.0, 180.0, false),
        ];
        assert_window(&window(&k, &s, &[upper]), [0.0, 90.0], [0.0, 180.0]);

        let (low, high) = (level(&k, -1.0, 3.0), level(&k, 1.0, 3.0));
        let outside = vec![
            edge(&low, 0.0, 90.0, true),
            edge(&t90, -90.0, 90.0, true),
            edge(&high, 0.0, 90.0, false),
            edge(&t0, -90.0, 90.0, false),
        ];
        assert_window(&window(&k, &s, &[outside]), [0.0, 90.0], [-90.0, 90.0]);
    }

    /// The profile segment from (1, 0, 0) to (2, 0, 1) turned about Z: the band between
    /// its end circles over a quarter is u = [0, 90] and v the profile's [0, 1].
    #[test]
    fn a_revolution_of_a_line() {
        let k = k();
        let profile = segment(p(1.0, 0.0, 0.0), p(2.0, 0.0, 1.0));
        let s = Surface::from(
            SurfOfRevolution::create_canonical(&k, profile, Vec3::ZERO, Vec3::Z, false).unwrap(),
        );
        let (bottom, top) = (level(&k, 0.0, 1.0), level(&k, 1.0, 2.0));
        let up = segment(round(1.0, 90.0, 0.0), round(2.0, 90.0, 1.0));
        let down = segment(round(2.0, 0.0, 1.0), round(1.0, 0.0, 0.0));
        let l = vec![
            edge(&bottom, 0.0, 90.0, true),
            along(&up),
            edge(&top, 0.0, 90.0, false),
            along(&down),
        ];
        assert_window(&window(&k, &s, &[l]), [0.0, 90.0], [0.0, 1.0]);
    }

    /// A band of the cylinder from 150 to 270 degrees (across the angle's branch at 180)
    /// with a hole between 200 and 220 at z in [1, 2]: the hole's angles come out
    /// -160..-140 on their own and are moved into the outer loop's period, so the
    /// window stays u = [150, 270]. The hole alone is 200..220.
    #[test]
    fn a_hole_in_the_period_of_the_outer_loop() {
        let k = k();
        let s = cylinder(&k);
        let band = Band::new(&k, 150.0, 270.0);
        let (lower, upper) = (level(&k, 1.0, 1.0), level(&k, 2.0, 1.0));
        let left = segment(round(1.0, 200.0, 1.0), round(1.0, 200.0, 2.0));
        let right = segment(round(1.0, 220.0, 2.0), round(1.0, 220.0, 1.0));
        // clockwise in (u, v): the face on its left is outside it
        let hole = vec![
            along(&left),
            edge(&upper, 200.0, 220.0, true),
            along(&right),
            edge(&lower, 200.0, 220.0, false),
        ];
        let w = window(&k, &s, &[band.outer(), hole.clone()]);
        assert_window(&w, [150.0, 270.0], [0.0, 3.0]);
        assert_window(&window(&k, &s, &[hole]), [200.0, 220.0], [1.0, 2.0]);
    }

    /// A margin widens every direction that is not a full turn by exactly itself, but
    /// never past a pole.
    #[test]
    fn a_margin_widens_by_exactly_itself() {
        let k = k();
        let band = Band::new(&k, 0.0, 90.0);
        let m = WindowMargin { u: 5.0, v: 0.5 };
        let w = face_window(&k, &cylinder(&k), &[band.outer()], &[], m, TOL).unwrap();
        assert_window(&w, [-5.0, 95.0], [-0.5, 3.5]);

        let rim = level(&k, 2.0 * det::sin(rad(30.0)), 2.0 * det::cos(rad(30.0)));
        let m = WindowMargin { u: 5.0, v: 10.0 };
        let cap = [vec![edge(&rim, 0.0, 360.0, true)]];
        let w = face_window(&k, &sphere(&k), &cap, &[], m, TOL).unwrap();
        assert_window(&w, [0.0, 360.0], [20.0, 90.0]);
    }

    /// A vertex loop bounds the directions that are not periodic: a cone's apex.
    #[test]
    fn a_vertex_loop_at_the_apex() {
        let k = k();
        let bottom = level(&k, 0.0, 2.0);
        let rim = [vec![edge(&bottom, 0.0, 360.0, true)]];
        let apex = [p(0.0, 0.0, 4.0)];
        let w = face_window(&k, &frustum(&k), &rim, &apex, WindowMargin::default(), TOL).unwrap();
        assert_window(&w, [0.0, 360.0], [0.0, 4.0]);
    }

    /// Faces without edge loops: the whole sphere and torus; a plane has no whole.
    #[test]
    fn faces_without_edge_loops() {
        let k = k();
        assert_window(&window(&k, &sphere(&k), &[]), [0.0, 360.0], [-90.0, 90.0]);
        assert_window(&window(&k, &torus(&k), &[]), [0.0, 360.0], [0.0, 360.0]);
        let plane = Surface::from(Plane::create_canonical(&Axis2Placement::IDENTITY).unwrap());
        assert!(matches!(
            face_window(&k, &plane, &[], &[], WindowMargin::default(), TOL),
            Err(SolidError::InvalidInput { .. })
        ));
    }

    /// The quadratic Bezier from (0, 0) over (1, 2) to (2, 0) on the XY plane, closed
    /// by its chord: y = 4 t (1 - t) peaks at 1 inside the edge, found as the root of
    /// its rate (a spline has no closed form here): u = [0, 2], v = [0, 1].
    #[test]
    fn a_spline_arc_on_a_plane() {
        let k = k();
        let s = Surface::from(Plane::create_canonical(&Axis2Placement::IDENTITY).unwrap());
        let arc = Curve::from(
            BSplineCurve::create_canonical(&CanonicalData {
                dim: 3,
                degree: 2,
                control_points: &[p(0.0, 0.0, 0.0), p(1.0, 2.0, 0.0), p(2.0, 0.0, 0.0)],
                form: BSplineCurveForm::PolylineForm,
                knot_multiplicities: &[3, 3],
                knots: &[0.0, 1.0],
                knot_type: KnotType::Unspecified,
                weights: None,
                trim: None,
            })
            .unwrap(),
        );
        let chord = segment(p(2.0, 0.0, 0.0), p(0.0, 0.0, 0.0));
        let w = window(&k, &s, &[vec![edge(&arc, 0.0, 1.0, true), along(&chord)]]);
        assert_window(&w, [0.0, 2.0], [0.0, 1.0]);
    }

    /// A quartic Bezier on the XY plane, `x = t` and
    /// `y = -K (t^4 / 4 - s1 t^3 / 3 + s2 t^2 / 2 - s3 t)`, so that
    /// `y' = -K (t - a) (t - b) (t - c)` with a = 0.53, b = 0.57, c = 0.602: a narrow
    /// bump whose top (a) and the dip after it (b) lie in one of the ten sampled
    /// brackets of a quartic span (`[0.5, 0.6]`, the rate positive at both ends), with
    /// a lower second top at c. The top at a is the highest point of the edge:
    /// v = [min(y(0), y(1)), y(a)], u = [0, 1].
    #[test]
    fn two_stationary_points_close_together_on_a_spline() {
        let k = k();
        let s = Surface::from(Plane::create_canonical(&Axis2Placement::IDENTITY).unwrap());
        let (a, b, c, big) = (0.53, 0.57, 0.602, 1000.0);
        let (s1, s2, s3) = (a + b + c, a * b + b * c + c * a, a * b * c);
        let power = [0.0, big * s3, -big * s2 / 2.0, big * s1 / 3.0, -big / 4.0];
        let y = |t: f64| power.iter().rev().fold(0.0, |acc, q| acc * t + q);
        // the Bernstein coefficients of the power form
        let choose =
            |n: usize, r: usize| (0..r).fold(1.0, |acc, i| acc * (n - i) as f64 / (i + 1) as f64);
        let bernstein: Vec<f64> = (0..=4)
            .map(|i| {
                (0..=i)
                    .map(|j| choose(i, j) / choose(4, j) * power[j])
                    .sum()
            })
            .collect();
        let points: Vec<Point3> = bernstein
            .iter()
            .enumerate()
            .map(|(i, &yi)| p(i as f64 / 4.0, yi, 0.0))
            .collect();
        let bump = Curve::from(
            BSplineCurve::create_canonical(&CanonicalData {
                dim: 3,
                degree: 4,
                control_points: &points,
                form: BSplineCurveForm::PolylineForm,
                knot_multiplicities: &[5, 5],
                knots: &[0.0, 1.0],
                knot_type: KnotType::Unspecified,
                weights: None,
                trim: None,
            })
            .unwrap(),
        );
        assert!(y(a) > y(c) && y(a) > y(0.0) && y(a) > y(1.0));
        let chord = segment(p(1.0, y(1.0), 0.0), p(0.0, 0.0, 0.0));
        let w = window(&k, &s, &[vec![edge(&bump, 0.0, 1.0, true), along(&chord)]]);
        assert_window(&w, [0.0, 1.0], [y(0.0).min(y(1.0)), y(a)]);
    }

    /// `circle` as its rational B-spline (the kernel's NURB of it), over its natural
    /// interval.
    fn as_spline(c: &Curve) -> (Curve, Extent1d) {
        let CurveKind::Ellipse(e) = c.kind() else {
            panic!("not a conic");
        };
        let b = Curve::from(e.base().clone());
        let ivl = b.natural_interval();
        (b, ivl)
    }

    /// The cylinder band, a torus section and the tilted great circle of the sphere
    /// with their circles as B-splines: the angles unwind along the splines' natural
    /// parameters, and the great circle's latitude extremes (+-20) are the roots of its
    /// rate.
    #[test]
    fn spline_circles_on_a_cylinder_and_a_sphere() {
        let k = k();
        let (bottom, bi) = as_spline(&level(&k, 0.0, 1.0));
        let (top, ti) = as_spline(&level(&k, 3.0, 1.0));
        let spline = |c, i: Extent1d, forward| edge(c, i.min(), i.max(), forward);
        let band = [
            vec![spline(&bottom, bi, true)],
            vec![spline(&top, ti, false)],
        ];
        assert_window(&window(&k, &cylinder(&k), &band), [0.0, 360.0], [0.0, 3.0]);

        // the upper quarter of `a_torus_section`, its tube circles' halves 0..180 as
        // the splines' 0..0.5 (their knots at the quarter turns)
        let (outer, inner) = (level(&k, 0.0, 4.0), level(&k, 0.0, 2.0));
        let ((t0, _), (t90, _)) = (as_spline(&tube(&k, 0.0)), as_spline(&tube(&k, 90.0)));
        let upper = vec![
            edge(&outer, 0.0, 90.0, true),
            edge(&t90, 0.0, 0.5, true),
            edge(&inner, 0.0, 90.0, false),
            edge(&t0, 0.0, 0.5, false),
        ];
        assert_window(&window(&k, &torus(&k), &[upper]), [0.0, 90.0], [0.0, 180.0]);

        let tilt = Vec3::new(det::cos(rad(20.0)), 0.0, det::sin(rad(20.0)));
        let (g, gi) = as_spline(&circle(&k, Vec3::ZERO, tilt, Vec3::Y, 2.0));
        let w = window(&k, &sphere(&k), &[vec![spline(&g, gi, true)]]);
        assert_window(&w, [0.0, 360.0], [-20.0, 90.0]);
    }

    /// [`Surface::step_inversion_unbounded`], which the window reads every point's
    /// parameters with, inverts the kernel's STEP evaluation
    /// ([`Surface::evaluate_step_point`]) on a plane with scales, a cone, a cylinder, a
    /// sphere, a torus and a surface of revolution, to rounding.
    #[test]
    fn the_unbounded_inversion_inverts_the_step_evaluation() {
        let k = k();
        let frame = Axis2Placement::new(
            p(1.0, 2.0, 3.0),
            Vec3::new(0.0, 1.0, 0.0),
            Vec3::new(-1.0, 0.0, 0.0),
        );
        let mut plane = Plane::new(
            frame.origin(),
            frame.x_axis(),
            frame.y_axis(),
            Point2::new(2.0, 0.5),
            &Extent2d::from_bounds(-10.0, -10.0, 10.0, 10.0),
        );
        plane.make_nurb().unwrap();
        let revolution = SurfOfRevolution::create_canonical(
            &k,
            segment(p(1.0, 0.0, 0.0), p(2.0, 0.0, 1.0)),
            Vec3::ZERO,
            Vec3::Z,
            false,
        )
        .unwrap();
        let surfaces = [
            Surface::from(plane),
            Surface::from(Cone::create_canonical(&k, &frame, 2.0, 1.0, 2.0, false, false).unwrap()),
            Surface::from(Cone::create_canonical_cylinder(&k, &frame, 1.5).unwrap()),
            Surface::from(Sphere::create_canonical(&k, &frame, 2.0).unwrap()),
            Surface::from(
                Torus::create_canonical(&k, &frame, 3.0, 1.0, TorusOptions::default(), None)
                    .unwrap(),
            ),
            Surface::from(revolution),
        ];
        for (i, s) in surfaces.iter().enumerate() {
            let dom = s.step_uv_domain();
            let map = Map::of(s, TOL).unwrap();
            for (fu, fv) in [(0.1, 0.2), (0.45, 0.5), (0.7, 0.9), (0.95, 0.3)] {
                let u = dom.u_min().max(-1e3) + fu * (dom.u_max().min(1e3) - dom.u_min().max(-1e3));
                let v = dom.v_min().max(-1e3) + fv * (dom.v_max().min(1e3) - dom.v_min().max(-1e3));
                let point = s.evaluate_step_point(&k, Point2::new(u, v)).unwrap();
                let (q, _) = s.step_inversion_unbounded(&k, point, TOL).unwrap();
                let du = if map.periodic(0) {
                    nearest(q.x - u)
                } else {
                    q.x - u
                };
                assert!(
                    du.abs() <= 1e-12 * (1.0 + u.abs()),
                    "surface {i}: u {u} -> {q:?}"
                );
                let dv = if map.periodic(1) {
                    nearest(q.y - v)
                } else {
                    q.y - v
                };
                assert!(
                    dv.abs() <= 1e-12 * (1.0 + v.abs()),
                    "surface {i}: v {v} -> {q:?}"
                );
            }
        }
    }

    /// Outside a surface's current STEP domain the bounded inversion refuses a point
    /// on the surface and the unbounded one answers: the cylinder r = 1 with v in
    /// [0, 3] at z = 5 (u 180, v 5), the cone of `frustum` (v in [0, 2]) at the height
    /// 3 (radius 0.5) and beyond its apex mirrored (the far nappe at height 6, radius
    /// 1, gives v 6), the torus over a quarter at u 180, the plane far out.
    #[test]
    fn the_unbounded_inversion_answers_outside_the_domain() {
        let k = k();
        let mut cyl = Cone::create_canonical_cylinder(&k, &Axis2Placement::IDENTITY, 1.0).unwrap();
        cyl.adjust_step_uv_domain(&k, &Extent2d::from_bounds(0.0, 0.0, 360.0, 3.0))
            .unwrap();
        let cyl = Surface::from(cyl);
        let far = p(-1.0, 0.0, 5.0);
        let dom = cyl.step_uv_domain();
        assert!(cyl.step_inversion(&k, &dom, far, TOL, None).is_err());
        let (uv, _) = cyl.step_inversion_unbounded(&k, far, TOL).unwrap();
        assert_close(uv.x, 180.0);
        assert_close(uv.y, 5.0);

        let cone = frustum(&k);
        let (uv, _) = cone
            .step_inversion_unbounded(&k, round(0.5, 90.0, 3.0), TOL)
            .unwrap();
        assert_close(uv.x, 90.0);
        assert_close(uv.y, 3.0);
        let (uv, _) = cone
            .step_inversion_unbounded(&k, round(1.0, 0.0, 6.0), TOL)
            .unwrap();
        assert_close(uv.y, 6.0);

        let quarter = Extent2d::from_bounds(0.0, 0.0, 90.0, 360.0);
        let torus = Surface::from(
            Torus::create_canonical(
                &k,
                &Axis2Placement::IDENTITY,
                3.0,
                1.0,
                TorusOptions::default(),
                Some(&quarter),
            )
            .unwrap(),
        );
        let (uv, _) = torus
            .step_inversion_unbounded(&k, p(-4.0, 0.0, 0.0), TOL)
            .unwrap();
        assert_close(nearest(uv.x - 180.0), 0.0);
        assert_close(nearest(uv.y), 0.0);

        let plane = Surface::from(Plane::create_canonical(&Axis2Placement::IDENTITY).unwrap());
        let (uv, _) = plane
            .step_inversion_unbounded(&k, p(3e6, -2.0, 0.0), TOL)
            .unwrap();
        assert_close(uv.x, 3e6);
        assert_close(uv.y, -2.0);
        assert!(plane
            .step_inversion_unbounded(&k, p(0.0, 0.0, 1.0), TOL)
            .is_err());
    }

    /// The circle about (3, 0, 0) of radius 1 in the XZ plane (`tube(0)`) turned about
    /// Z, a surface of revolution (not a torus), its sweep set to `[0, 90]` (its
    /// profile keeps `[0, 360]`).
    fn quarter_revolution_of_a_circle(k: &Kernel) -> Surface {
        let mut s = SurfOfRevolution::create_canonical(k, tube(k, 0.0), Vec3::ZERO, Vec3::Z, false)
            .unwrap();
        s.adjust_step_uv_domain(k, &Extent2d::from_bounds(0.0, 0.0, 90.0, 360.0))
            .unwrap();
        Surface::from(s)
    }

    /// tangency-labs/solidcore#2628 item 6: the rates of the parameters at a point
    /// outside the surface's current domain are the surface's own there, not those at
    /// the domain's nearest point. On `quarter_revolution_of_a_circle` the point
    /// `(u, v) = (200, 90)` (the top of the profile turned by 200 degrees, outside the
    /// sweep) has `S(u, v) = Rz(u) ((3 + cos v) X + sin v Z)`; along
    /// `Sv = (pi / 180) Rz(u) (-sin v X + cos v Z)` the rates are `(0, 1)` (u's in
    /// radians), along `Su = (pi / 180) (3 + cos v) Rz(u) Y` they are `(pi / 180, 0)`.
    #[test]
    fn rates_outside_the_domain_are_the_surfaces_own() {
        let k = k();
        let s = quarter_revolution_of_a_circle(&k);
        let map = Map::of(&s, TOL).unwrap();
        let (u, v) = (200.0, 90.0);
        let radial = Vec3::new(det::cos(rad(u)), det::sin(rad(u)), 0.0);
        let along = Vec3::new(-det::sin(rad(u)), det::cos(rad(u)), 0.0);
        let p = (3.0 + det::cos(rad(v))) * radial + det::sin(rad(v)) * Vec3::Z;
        let q = map.params(&k, p).unwrap();
        assert_close(q.u.unwrap(), u);
        assert_close(q.v, v);
        let sv = rad(1.0) * (-det::sin(rad(v)) * radial + det::cos(rad(v)) * Vec3::Z);
        let su = rad(1.0) * (3.0 + det::cos(rad(v))) * along;
        let [du, dv] = map.rates(&k, p, sv, &q).unwrap();
        assert_close(du, 0.0);
        assert_close(dv, 1.0);
        let [du, dv] = map.rates(&k, p, su, &q).unwrap();
        assert_close(du, rad(1.0));
        assert_close(dv, 0.0);
    }

    /// The band of `quarter_revolution_of_a_circle` between its profile circles turned
    /// by 200 and 220 degrees, both outside the sweep, each one closed edge round the
    /// profile (up v at 220, down at 200, the band on their left): u = [200, 220] and
    /// v one period from the circles' start, [0, 360].
    #[test]
    fn a_band_outside_the_sweep_of_a_revolution() {
        let k = k();
        let s = quarter_revolution_of_a_circle(&k);
        let (a, b) = (tube(&k, 200.0), tube(&k, 220.0));
        let band = [
            vec![edge(&b, 0.0, 360.0, true)],
            vec![edge(&a, 0.0, 360.0, false)],
        ];
        assert_window(&window(&k, &s, &band), [200.0, 220.0], [0.0, 360.0]);
    }

    /// A circle of radius 1 extruded by (0, 0, 3): the band over a quarter is u its
    /// profile's angles [0, 90] and v the extrusion's [0, 1].
    #[test]
    fn an_extrusion_of_a_circle() {
        let k = k();
        let s = Surface::from(
            crate::surface::surf_of_extrusion::SurfOfExtrusion::create_canonical(
                &k,
                level(&k, 0.0, 1.0),
                Vec3::new(0.0, 0.0, 3.0),
            )
            .unwrap(),
        );
        let band = Band::new(&k, 0.0, 90.0);
        assert_window(&window(&k, &s, &[band.outer()]), [0.0, 90.0], [0.0, 1.0]);
    }

    #[test]
    fn invalid_inputs_are_refused() {
        let k = k();
        let s = cylinder(&k);
        let (bottom, top) = (level(&k, 0.0, 1.0), level(&k, 3.0, 1.0));
        let band = vec![
            vec![edge(&bottom, 0.0, 360.0, true)],
            vec![edge(&top, 0.0, 360.0, false)],
        ];
        let refused = |loops: &[Vec<BoundaryEdge<'_>>], m: WindowMargin, tol: f64| {
            matches!(
                face_window(&k, &s, loops, &[], m, tol),
                Err(SolidError::InvalidInput { .. })
            )
        };
        let none = WindowMargin::default();
        assert!(refused(&band, none, -1.0));
        assert!(refused(&band, none, f64::NAN));
        assert!(refused(&band, WindowMargin { u: -1.0, v: 0.0 }, TOL));
        assert!(refused(
            &band,
            WindowMargin {
                u: 0.0,
                v: f64::INFINITY
            },
            TOL
        ));
        assert!(refused(&[vec![]], none, TOL));
        let not_finite = BoundaryEdge {
            curve: &bottom,
            interval: Extent1d::from_raw(0.0, f64::NAN),
            forward: true,
        };
        assert!(refused(&[vec![not_finite]], none, TOL));
        let reversed = BoundaryEdge {
            curve: &bottom,
            interval: Extent1d::from_raw(90.0, 0.0),
            forward: true,
        };
        assert!(refused(&[vec![reversed]], none, TOL));
        // a circle off the cylinder
        let off = level(&k, 0.0, 1.5);
        assert!(refused(&[vec![edge(&off, 0.0, 360.0, true)]], none, TOL));
        // one circle does not bound a cylinder
        assert!(refused(&[vec![edge(&bottom, 0.0, 360.0, true)]], none, TOL));
        // both circles round the same way
        let twice = vec![
            vec![edge(&bottom, 0.0, 360.0, true)],
            vec![edge(&top, 0.0, 360.0, true)],
        ];
        assert!(refused(&twice, none, TOL));
    }

    /// #13790: a typed `SM_ERR_NOT_WITHIN_TOLERANCE` that replaced the inversion's
    /// `Upstream` is the same off-surface answer.
    #[test]
    fn off_surface_reads_the_status_of_a_typed_failure() {
        use crate::error::replaced_upstream_samples::{native_failures, replaced_upstream};
        let upstream = SolidError::Upstream {
            operation: "surface::x",
            code: SM_ERR_NOT_WITHIN_TOLERANCE,
            entity: None,
        };
        assert!(is_off_surface(&upstream));
        for typed in replaced_upstream("surface::x", SM_ERR_NOT_WITHIN_TOLERANCE, None) {
            assert!(is_off_surface(&typed), "{typed:?}");
        }
        for other in replaced_upstream("surface::x", crate::error::SM_ERR, None)
            .into_iter()
            .chain(native_failures("surface::x", SM_ERR_NOT_WITHIN_TOLERANCE))
        {
            assert!(!is_off_surface(&other), "{other:?}");
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
