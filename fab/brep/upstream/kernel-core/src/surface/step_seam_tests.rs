
    use super::*;
    use crate::curve::curve::Curve;
    use crate::curve::ellipse::Ellipse;
    use crate::curve::line::Line;
    use crate::geom::extent2d::Extent2d;
    use crate::math::Vec3;
    use crate::nurbs::b_spline_curve::{BSplineCurve, BSplineCurveForm, CanonicalData, KnotType};
    use crate::surface::cone::Cone;
    use crate::surface::plane::Plane;
    use crate::surface::sphere::Sphere;
    use crate::surface::surf_of_revolution::SurfOfRevolution;
    use crate::surface::torus::{Torus, TorusOptions};
    use std::f64::consts::FRAC_1_SQRT_2;

    /// The face tolerance of the cases (a usual STEP distance uncertainty).
    const TOL: f64 = 1e-6;

    const KEPT: ClosedSeam = ClosedSeam {
        angle: None,
        gap: None,
    };

    fn k() -> Kernel {
        Kernel::default()
    }

    fn p(x: f64, y: f64, z: f64) -> Point3 {
        Point3::new(x, y, z)
    }

    fn v3(x: f64, y: f64, z: f64) -> Vec3 {
        Vec3::new(x, y, z)
    }

    /// The circle of `radius` about `centre`, its 0 degree point along `x` and its 90
    /// degree point along `y` (the full curve; edges take their intervals on it).
    fn circle(k: &Kernel, centre: Point3, x: Vec3, y: Vec3, radius: f64) -> Curve {
        let frame = Axis2Placement::new(centre, x, y);
        Curve::from(Ellipse::create_canonical_circle(k, &frame, radius, None, None).unwrap())
    }

    /// The segment from `a` to `b`, its STEP parameter 0 at `a` and 1 at `b`.
    fn line(a: Point3, b: Point3) -> Curve {
        Curve::from(Line::create_line_segment(3, a, b, None).unwrap())
    }

    fn edge(curve: &Curve, lo: f64, hi: f64, forward: bool) -> BoundaryEdge<'_> {
        BoundaryEdge {
            curve,
            interval: Extent1d::from_min_max(lo, hi),
            forward,
        }
    }

    /// A line used from its start to its end (`forward`) or back.
    fn along(curve: &Curve, forward: bool) -> BoundaryEdge<'_> {
        edge(curve, 0.0, 1.0, forward)
    }

    fn seam(k: &Kernel, s: &Surface, loops: &[Vec<BoundaryEdge<'_>>]) -> PlacedSeam {
        seam_into_widest_gap(k, s, loops, &[], None, TOL).unwrap()
    }

    fn position(s: &Surface) -> Axis2Placement {
        match s.kind() {
            SurfaceKind::Cone(c) => *c.rev().position(),
            SurfaceKind::Sphere(s) => *s.base().position(),
            SurfaceKind::Torus(t) => *t.base().position(),
            SurfaceKind::SurfOfRevolution(r) => *r.position(),
            _ => panic!("not a closed surface"),
        }
    }

    /// The placed surface has the input's points: its point at `(u, v)` is the input's
    /// at `(u + turn, v)`, for 16 angles round the turn and each `v`. Both are
    /// evaluated with their own `cos`/`sin` of the angle in radians (each within an
    /// ulp) on placements that agree to rounding, so the points agree within a few
    /// ulps of the coordinates' size `scale`: the bound is 8 ulps of it.
    #[track_caller]
    fn assert_same_points(
        k: &Kernel,
        old: &Surface,
        new: &Surface,
        turn: f64,
        vs: &[f64],
        scale: f64,
    ) {
        let bound = 8.0 * f64::EPSILON * scale;
        for i in 0..16 {
            let u = 22.5 * f64::from(i) + 3.25;
            for &v in vs {
                let a = new.evaluate_step_point(k, Point2::new(u, v)).unwrap();
                let b = old
                    .evaluate_step_point(k, Point2::new((u + turn).rem_euclid(360.0), v))
                    .unwrap();
                assert!(
                    a.distance(b) <= bound,
                    "at ({u}, {v}): {a:?} is not {b:?} (distance {}, bound {bound})",
                    a.distance(b)
                );
            }
        }
    }

    /// `a` equals the closed form `b` to rounding (the window's angles are exact to a
    /// few ulps of 360 degrees).
    #[track_caller]
    fn assert_angle(a: f64, b: f64) {
        assert!((a - b).abs() <= 1e-12, "{a} is not {b}");
    }

    /// The vector `a` is the closed form `b` to rounding (two ulps of 1).
    #[track_caller]
    fn assert_unit(a: Vec3, b: Vec3) {
        assert!(a.distance(b) <= 2.0 * f64::EPSILON, "{a:?} is not {b:?}");
    }

    fn cylinder(k: &Kernel, frame: &Axis2Placement, r: f64) -> Surface {
        Surface::from(Cone::create_canonical_cylinder(k, frame, r).unwrap())
    }

    /// The face of a cylinder of radius 2 about the frame's Z between the heights 0
    /// and 3 and the angles 0 and 180 degrees (its arcs split at 90): boundary points
    /// at 0, 90 and 180 degrees.
    struct HalfCylinder {
        bottom: Curve,
        top: Curve,
        at0: Curve,
        at180: Curve,
    }

    impl HalfCylinder {
        fn new(k: &Kernel, frame: &Axis2Placement) -> Self {
            let (o, x, y, z) = (
                frame.origin(),
                frame.x_axis(),
                frame.y_axis(),
                frame.z_axis(),
            );
            Self {
                bottom: circle(k, o, x, y, 2.0),
                top: circle(k, o + 3.0 * z, x, y, 2.0),
                at0: line(o + 2.0 * x, o + 2.0 * x + 3.0 * z),
                at180: line(o - 2.0 * x, o - 2.0 * x + 3.0 * z),
            }
        }

        /// Counterclockwise in (u, v): along the bottom, up at 180, back along the top,
        /// down at 0.
        fn loops(&self) -> Vec<Vec<BoundaryEdge<'_>>> {
            vec![vec![
                edge(&self.bottom, 0.0, 90.0, true),
                edge(&self.bottom, 90.0, 180.0, true),
                along(&self.at180, true),
                edge(&self.top, 90.0, 180.0, false),
                edge(&self.top, 0.0, 90.0, false),
                along(&self.at0, false),
            ]]
        }
    }

    #[test]
    fn cylinder_seam_into_its_widest_gap() {
        let k = k();
        let frame = Axis2Placement::IDENTITY;
        let s = cylinder(&k, &frame, 2.0);
        let face = HalfCylinder::new(&k, &frame);
        let placed = seam(&k, &s, &face.loops());

        // The boundary covers 0..180 degrees: the gap is 180..360, its middle 270.
        assert_eq!(placed.u.angle, Some(270.0));
        let gap = placed.u.gap.unwrap();
        assert_eq!((gap.min(), gap.length()), (180.0, 180.0));
        assert!(placed.v.is_none());

        // The new X axis is exactly the direction at 270 degrees.
        let pos = position(&placed.surface);
        assert_eq!(pos.x_axis(), v3(0.0, -1.0, 0.0));
        assert_eq!(pos.y_axis(), v3(1.0, 0.0, 0.0));
        assert_eq!(pos.z_axis(), v3(0.0, 0.0, 1.0));
        assert_eq!(pos.origin(), p(0.0, 0.0, 0.0));
        assert_same_points(&k, &s, &placed.surface, 270.0, &[-1.0, 0.0, 1.5, 3.0], 4.0);
    }

    #[test]
    fn cylinder_seam_in_a_general_frame() {
        // The same face on a cylinder whose axis is (4/5, -3/5, 0) through (1, 2, 3).
        let k = k();
        let frame = Axis2Placement::new(p(1.0, 2.0, 3.0), v3(0.6, 0.8, 0.0), v3(0.0, 0.0, 1.0));
        let s = cylinder(&k, &frame, 2.0);
        let face = HalfCylinder::new(&k, &frame);
        let placed = seam(&k, &s, &face.loops());

        assert_angle(placed.u.angle.unwrap(), 270.0);
        let pos = position(&placed.surface);
        // At 270 degrees: -Y of the frame.
        assert_unit(pos.x_axis(), v3(0.0, 0.0, -1.0));
        assert_unit(pos.z_axis(), frame.z_axis());
        let turn = placed.u.angle.unwrap();
        assert_same_points(&k, &s, &placed.surface, turn, &[-1.0, 0.0, 1.5, 3.0], 8.0);
    }

    #[test]
    fn cylinder_full_band_keeps_its_seam() {
        let k = k();
        let frame = Axis2Placement::IDENTITY;
        let s = cylinder(&k, &frame, 2.0);
        let bottom = circle(&k, p(0.0, 0.0, 0.0), Vec3::X, Vec3::Y, 2.0);
        let top = circle(&k, p(0.0, 0.0, 3.0), Vec3::X, Vec3::Y, 2.0);
        let loops = vec![
            vec![edge(&bottom, 0.0, 360.0, true)],
            vec![edge(&top, 0.0, 360.0, false)],
        ];
        let placed = seam(&k, &s, &loops);

        assert_eq!(placed.u, KEPT);
        assert_eq!(position(&placed.surface), frame);
        assert_same_points(&k, &s, &placed.surface, 0.0, &[0.0, 3.0], 4.0);

        // The circles as two half edges each: still the full turn.
        let halves = vec![
            vec![
                edge(&bottom, 0.0, 180.0, true),
                edge(&bottom, 180.0, 360.0, true),
            ],
            vec![
                edge(&top, 180.0, 360.0, false),
                edge(&top, 0.0, 180.0, false),
            ],
        ];
        assert_eq!(seam(&k, &s, &halves).u, KEPT);
    }

    #[test]
    fn cylinder_full_band_seam_through_its_seam_point() {
        // A band of radius 5 with a seam vertex at (3, 4, 1): the X axis is exactly
        // its radial direction (3/5, 4/5, 0).
        let k = k();
        let s = cylinder(&k, &Axis2Placement::IDENTITY, 5.0);
        let bottom = circle(&k, p(0.0, 0.0, 0.0), Vec3::X, Vec3::Y, 5.0);
        let top = circle(&k, p(0.0, 0.0, 3.0), Vec3::X, Vec3::Y, 5.0);
        let loops = vec![
            vec![edge(&bottom, 0.0, 360.0, true)],
            vec![edge(&top, 0.0, 360.0, false)],
        ];
        let placed =
            seam_into_widest_gap(&k, &s, &loops, &[], Some(p(3.0, 4.0, 1.0)), TOL).unwrap();

        let angle = placed.u.angle.unwrap();
        assert_angle(angle, det::atan2(4.0_f64, 3.0).to_degrees());
        assert!(placed.u.gap.is_none());
        let pos = position(&placed.surface);
        assert_eq!(pos.x_axis(), v3(3.0 / 5.0, 4.0 / 5.0, 0.0));
        assert_unit(pos.y_axis(), v3(-4.0 / 5.0, 3.0 / 5.0, 0.0));
        assert_same_points(&k, &s, &placed.surface, angle, &[0.0, 3.0], 8.0);
    }

    #[test]
    fn cylinder_oblique_ellipse_across_the_seam() {
        // The cylinder of radius 1 cut by the plane z = x: the ellipse (cos t, sin t,
        // cos t) over -90..90 degrees (across the seam). The face below it, down to the
        // arc at z = -2, covers -90..90: the gap is 90..270, the seam at 180.
        let k = k();
        let s = cylinder(&k, &Axis2Placement::IDENTITY, 1.0);
        let ellipse = Curve::from(
            Ellipse::create_canonical(
                &k,
                &Axis2Placement::new(p(0.0, 0.0, 0.0), v3(1.0, 0.0, 1.0), Vec3::Y),
                2.0_f64.sqrt(),
                1.0,
                None,
                None,
            )
            .unwrap(),
        );
        let bottom = circle(&k, p(0.0, 0.0, -2.0), Vec3::X, Vec3::Y, 1.0);
        let up = line(p(0.0, 1.0, -2.0), p(0.0, 1.0, 0.0));
        let down = line(p(0.0, -1.0, 0.0), p(0.0, -1.0, -2.0));
        let loops = vec![vec![
            edge(&bottom, -90.0, 90.0, true),
            along(&up, true),
            edge(&ellipse, -90.0, 90.0, false),
            along(&down, true),
        ]];
        let placed = seam(&k, &s, &loops);

        let angle = placed.u.angle.unwrap();
        assert_angle(angle, 180.0);
        let gap = placed.u.gap.unwrap();
        assert_angle(gap.min(), 90.0);
        assert_angle(gap.length(), 180.0);
        assert_unit(position(&placed.surface).x_axis(), v3(-1.0, 0.0, 0.0));
        assert_same_points(&k, &s, &placed.surface, angle, &[-2.0, 0.0, 1.0], 4.0);
    }

    #[test]
    fn cylinder_with_a_spline_edge() {
        // The quarter circle 0..90 degrees at z = 0 as a rational quadratic spline,
        // up the line at 90, back along the circle at z = 1, down the line at 0: the
        // gap is 90..360, the seam at 225.
        let k = k();
        let s = cylinder(&k, &Axis2Placement::IDENTITY, 1.0);
        let points = [p(1.0, 0.0, 0.0), p(1.0, 1.0, 0.0), p(0.0, 1.0, 0.0)];
        let quarter = Curve::from(
            BSplineCurve::create_canonical(&CanonicalData {
                dim: 3,
                degree: 2,
                control_points: &points,
                form: BSplineCurveForm::Unspecified,
                knot_multiplicities: &[3, 3],
                knots: &[0.0, 1.0],
                knot_type: KnotType::Unspecified,
                weights: Some(&[1.0, FRAC_1_SQRT_2, 1.0]),
                trim: None,
            })
            .unwrap(),
        );
        let top = circle(&k, p(0.0, 0.0, 1.0), Vec3::X, Vec3::Y, 1.0);
        let up = line(p(0.0, 1.0, 0.0), p(0.0, 1.0, 1.0));
        let down = line(p(1.0, 0.0, 1.0), p(1.0, 0.0, 0.0));
        let loops = vec![vec![
            edge(&quarter, 0.0, 1.0, true),
            along(&up, true),
            edge(&top, 0.0, 90.0, false),
            along(&down, true),
        ]];
        let placed = seam(&k, &s, &loops);

        let angle = placed.u.angle.unwrap();
        assert_angle(angle, 225.0);
        assert_unit(
            position(&placed.surface).x_axis(),
            v3(-FRAC_1_SQRT_2, -FRAC_1_SQRT_2, 0.0),
        );
        assert_same_points(&k, &s, &placed.surface, angle, &[0.0, 1.0], 2.0);
    }

    #[test]
    fn cone_seam_with_its_apex_on_the_boundary() {
        // A cone of semi-angle 30 degrees and radius 1 at height 0: its apex at height
        // -sqrt(3). The face runs from the apex up the line at 180 degrees, back along
        // the arc 180..90 at height 0 and down the line at 90: the face covers 90..180,
        // the gap is 180..450, its middle 315.
        let k = k();
        let s = Surface::from(
            Cone::create_canonical_with_semi_angle(
                &k,
                &Axis2Placement::IDENTITY,
                1.0,
                30.0,
                None,
                false,
                false,
            )
            .unwrap(),
        );
        let apex = p(0.0, 0.0, -(3.0_f64.sqrt()));
        let arc = circle(&k, p(0.0, 0.0, 0.0), Vec3::X, Vec3::Y, 1.0);
        let up180 = line(apex, p(-1.0, 0.0, 0.0));
        let down90 = line(p(0.0, 1.0, 0.0), apex);
        let loops = vec![vec![
            along(&up180, true),
            edge(&arc, 90.0, 180.0, false),
            along(&down90, true),
        ]];
        let placed = seam(&k, &s, &loops);

        let angle = placed.u.angle.unwrap();
        assert_angle(angle, 315.0);
        let gap = placed.u.gap.unwrap();
        assert_angle(gap.min(), 180.0);
        assert_angle(gap.length(), 270.0);
        assert_unit(
            position(&placed.surface).x_axis(),
            v3(FRAC_1_SQRT_2, -FRAC_1_SQRT_2, 0.0),
        );
        assert_same_points(&k, &s, &placed.surface, angle, &[-1.0, 0.0, 2.0], 4.0);
    }

    fn sphere(k: &Kernel, r: f64) -> Surface {
        Surface::from(Sphere::create_canonical(k, &Axis2Placement::IDENTITY, r).unwrap())
    }

    #[test]
    fn sphere_lune_seam_into_its_longitude_gap() {
        // The lune of a sphere of radius 2 between the meridians at 0 and 90 degrees:
        // north along the one at 90, south along the one at 0, through both poles
        // (where the longitude is undefined), each meridian as two edges meeting at the
        // equator. The gap is 90..360, its middle 225.
        let k = k();
        let s = sphere(&k, 2.0);
        let o = p(0.0, 0.0, 0.0);
        let at0 = circle(&k, o, Vec3::X, Vec3::Z, 2.0);
        let at90 = circle(&k, o, Vec3::Y, Vec3::Z, 2.0);
        let loops = vec![vec![
            edge(&at90, -90.0, 0.0, true),
            edge(&at90, 0.0, 90.0, true),
            edge(&at0, 0.0, 90.0, false),
            edge(&at0, -90.0, 0.0, false),
        ]];
        let placed = seam(&k, &s, &loops);

        let angle = placed.u.angle.unwrap();
        assert_angle(angle, 225.0);
        let gap = placed.u.gap.unwrap();
        assert_angle(gap.min(), 90.0);
        assert_angle(gap.length(), 270.0);
        assert!(placed.v.is_none());
        assert_unit(
            position(&placed.surface).x_axis(),
            v3(-FRAC_1_SQRT_2, -FRAC_1_SQRT_2, 0.0),
        );
        let vs = [-90.0, -45.0, 0.0, 30.0, 90.0];
        assert_same_points(&k, &s, &placed.surface, angle, &vs, 2.0);
    }

    #[test]
    fn sphere_cap_at_the_pole() {
        // The cap above latitude 60 of a sphere of radius 2: its circle (radius 1 at
        // height sqrt(3)) covers every longitude, so the seam stays, or goes through
        // the seam point (0, 1, sqrt(3)) at exactly 90 degrees.
        let k = k();
        let s = sphere(&k, 2.0);
        let h = 3.0_f64.sqrt();
        let rim = circle(&k, p(0.0, 0.0, h), Vec3::X, Vec3::Y, 1.0);
        let loops = vec![vec![edge(&rim, 0.0, 360.0, true)]];

        let kept = seam(&k, &s, &loops);
        assert_eq!(kept.u, KEPT);
        assert_eq!(position(&kept.surface), Axis2Placement::IDENTITY);

        let through = seam_into_widest_gap(&k, &s, &loops, &[], Some(p(0.0, 1.0, h)), TOL).unwrap();
        assert_eq!(through.u.angle, Some(90.0));
        assert_eq!(position(&through.surface).x_axis(), v3(0.0, 1.0, 0.0));
        assert_same_points(&k, &s, &through.surface, 90.0, &[60.0, 75.0, 90.0], 2.0);
    }

    #[test]
    fn a_face_without_boundary_keeps_its_seam() {
        // A whole sphere: no edges, every angle.
        let k = k();
        let s = sphere(&k, 1.0);
        let placed = seam(&k, &s, &[]);
        assert_eq!(placed.u, KEPT);
        assert_eq!(position(&placed.surface), Axis2Placement::IDENTITY);
    }

    fn torus(k: &Kernel) -> Surface {
        Surface::from(
            Torus::create_canonical(
                k,
                &Axis2Placement::IDENTITY,
                3.0,
                1.0,
                TorusOptions::default(),
                None,
            )
            .unwrap(),
        )
    }

    #[test]
    fn torus_seam_about_its_axis() {
        // Half a torus (major radius 3, minor 1): along the outer equator 0..180, round
        // the tube circle at 180, back along the equator (its seam round the tube, used
        // twice) and round the tube circle at 0 against it. About the axis the gap is
        // 180..360; round the tube the face covers the full turn, so that seam stays.
        let k = k();
        let s = torus(&k);
        let tube0 = circle(&k, p(3.0, 0.0, 0.0), Vec3::X, Vec3::Z, 1.0);
        let tube180 = circle(&k, p(-3.0, 0.0, 0.0), -Vec3::X, Vec3::Z, 1.0);
        let equator = circle(&k, p(0.0, 0.0, 0.0), Vec3::X, Vec3::Y, 4.0);
        let loops = vec![vec![
            edge(&equator, 0.0, 180.0, true),
            edge(&tube180, 0.0, 360.0, true),
            edge(&equator, 0.0, 180.0, false),
            edge(&tube0, 0.0, 360.0, false),
        ]];
        let placed = seam(&k, &s, &loops);

        assert_eq!(placed.u.angle, Some(270.0));
        assert_eq!(position(&placed.surface).x_axis(), v3(0.0, -1.0, 0.0));
        assert_eq!(placed.v, Some(KEPT));
        let vs = [0.0, 45.0, 180.0, 300.0];
        assert_same_points(&k, &s, &placed.surface, 270.0, &vs, 4.0);
    }

    #[test]
    fn torus_seam_round_its_tube() {
        // The outer band of the torus between the tube angles -30 and 30 degrees: its
        // circles of radius 3 + cos 30 at heights -/+ 1/2 cover every angle about the
        // axis (that seam stays); round the tube the gap is 30..330, its middle 180
        // (the inner equator).
        let k = k();
        let s = torus(&k);
        let r = 3.0 + 3.0_f64.sqrt() / 2.0;
        let low = circle(&k, p(0.0, 0.0, -0.5), Vec3::X, Vec3::Y, r);
        let high = circle(&k, p(0.0, 0.0, 0.5), Vec3::X, Vec3::Y, r);
        let loops = vec![
            vec![edge(&low, 0.0, 360.0, true)],
            vec![edge(&high, 0.0, 360.0, false)],
        ];
        let placed = seam(&k, &s, &loops);

        assert_eq!(placed.u, KEPT);
        let v = placed.v.unwrap();
        assert_angle(v.angle.unwrap(), 180.0);
        let gap = v.gap.unwrap();
        assert_angle(gap.min(), 30.0);
        assert_angle(gap.length(), 300.0);
        assert_eq!(position(&placed.surface), Axis2Placement::IDENTITY);
    }

    #[test]
    fn torus_v_seam_through_its_seam_point() {
        // The whole tube between the tube circles at 0 and 90 degrees about the axis,
        // its seam round the tube on the top circle (tube angle 90), whose vertex
        // (3, 0, 1) is the seam point: round the tube the seam goes through it.
        let k = k();
        let s = torus(&k);
        let tube0 = circle(&k, p(3.0, 0.0, 0.0), Vec3::X, Vec3::Z, 1.0);
        let tube90 = circle(&k, p(0.0, 3.0, 0.0), Vec3::Y, Vec3::Z, 1.0);
        let top = circle(&k, p(0.0, 0.0, 1.0), Vec3::X, Vec3::Y, 3.0);
        let loops = vec![vec![
            edge(&top, 0.0, 90.0, true),
            edge(&tube90, -270.0, 90.0, true),
            edge(&top, 0.0, 90.0, false),
            edge(&tube0, -270.0, 90.0, false),
        ]];
        let placed =
            seam_into_widest_gap(&k, &s, &loops, &[], Some(p(3.0, 0.0, 1.0)), TOL).unwrap();

        assert_angle(placed.u.angle.unwrap(), 225.0);
        assert_eq!(
            placed.v,
            Some(ClosedSeam {
                angle: Some(90.0),
                gap: None
            })
        );
    }

    #[test]
    fn revolution_of_a_line_profile() {
        // The line from (2, 0, 0) to (3, 0, 2) about Z; the face along the circle of
        // radius 2 from 0 to 180 degrees, up the profile's copy at 180, back along the
        // circle of radius 3 and down the profile: the gap is 180..360.
        let k = k();
        let profile = line(p(2.0, 0.0, 0.0), p(3.0, 0.0, 2.0));
        let s = Surface::from(
            SurfOfRevolution::create_canonical(
                &k,
                profile.clone(),
                p(0.0, 0.0, 0.0),
                Vec3::Z,
                false,
            )
            .unwrap(),
        );
        let at180 = line(p(-2.0, 0.0, 0.0), p(-3.0, 0.0, 2.0));
        let bottom = circle(&k, p(0.0, 0.0, 0.0), Vec3::X, Vec3::Y, 2.0);
        let top = circle(&k, p(0.0, 0.0, 2.0), Vec3::X, Vec3::Y, 3.0);
        let loops = vec![vec![
            edge(&bottom, 0.0, 180.0, true),
            along(&at180, true),
            edge(&top, 0.0, 180.0, false),
            along(&profile, false),
        ]];
        let placed = seam(&k, &s, &loops);

        assert_eq!(placed.u.angle, Some(270.0));
        assert_eq!(position(&placed.surface).x_axis(), v3(0.0, -1.0, 0.0));
        assert!(placed.v.is_none());
        assert_same_points(&k, &s, &placed.surface, 270.0, &[0.0, 0.5, 1.0], 4.0);
    }

    #[test]
    fn revolution_of_an_arc_profile() {
        // The half circle of radius 1 about (3, 0, 0) in the XZ plane, from -90 to 90
        // degrees, about Z; the face along the circle of radius 3 at height -1 from 0
        // to 90 degrees, up the profile's copy at 90, back along the circle at height 1
        // and down the profile: the gap is 90..360, its middle 225.
        let k = k();
        let profile = circle(&k, p(3.0, 0.0, 0.0), Vec3::X, Vec3::Z, 1.0);
        let half = Curve::from(
            Ellipse::create_canonical_circle(
                &k,
                &Axis2Placement::new(p(3.0, 0.0, 0.0), Vec3::X, Vec3::Z),
                1.0,
                Some(&Extent1d::from_min_max(-90.0, 90.0)),
                None,
            )
            .unwrap(),
        );
        let s = Surface::from(
            SurfOfRevolution::create_canonical(&k, half, p(0.0, 0.0, 0.0), Vec3::Z, false).unwrap(),
        );
        let at90 = circle(&k, p(0.0, 3.0, 0.0), Vec3::Y, Vec3::Z, 1.0);
        let low = circle(&k, p(0.0, 0.0, -1.0), Vec3::X, Vec3::Y, 3.0);
        let high = circle(&k, p(0.0, 0.0, 1.0), Vec3::X, Vec3::Y, 3.0);
        let loops = vec![vec![
            edge(&low, 0.0, 90.0, true),
            edge(&at90, -90.0, 90.0, true),
            edge(&high, 0.0, 90.0, false),
            edge(&profile, -90.0, 90.0, false),
        ]];
        let placed = seam(&k, &s, &loops);

        let angle = placed.u.angle.unwrap();
        assert_angle(angle, 225.0);
        assert_unit(
            position(&placed.surface).x_axis(),
            v3(-FRAC_1_SQRT_2, -FRAC_1_SQRT_2, 0.0),
        );
        let vs = [-90.0, 0.0, 45.0, 90.0];
        assert_same_points(&k, &s, &placed.surface, angle, &vs, 4.0);
    }

    #[test]
    fn revolution_of_an_unbounded_line_measures_from_its_profile() {
        // An unbounded line profile through (2, 0, 0), placed from the line's far
        // start (upstream's `CreateCanonical`), its X axis (-1, 0, 0), while its u = 0
        // is the profile at +X (u = 90 at +Y): the frame of its angles is turned half a
        // turn from its position. (The kernel's `create_canonical` places it from the
        // profile's origin, X = (1, 0, 0).)
        let k = k();
        let profile = || Curve::from(Line::create_canonical(p(2.0, 0.0, 0.0), v3(1.0, 0.0, 2.0)));
        let canonical =
            SurfOfRevolution::create_canonical(&k, profile(), p(0.0, 0.0, 0.0), Vec3::Z, false)
                .unwrap();
        assert_eq!(canonical.position().x_axis(), v3(1.0, 0.0, 0.0));
        let domain = Extent2d::from_bounds(
            0.0,
            -crate::math::INFINITE_PARAMETER,
            360.0,
            crate::math::INFINITE_PARAMETER,
        );
        let mut far_start = SurfOfRevolution::new(
            &k,
            profile(),
            p(0.0, 0.0, 0.0),
            v3(-1.0, 0.0, 0.0),
            v3(0.0, -1.0, 0.0),
            domain,
            false,
        )
        .unwrap();
        far_start.make_nurb(&k).unwrap();
        let s = Surface::from(far_start);
        assert_eq!(position(&s).x_axis(), v3(-1.0, 0.0, 0.0));
        let at90 = s.evaluate_step_point(&k, Point2::new(90.0, 0.0)).unwrap();
        assert!(at90.distance(p(0.0, 2.0, 0.0)) <= 1e-15);
        let c = closed(&k, &s, TOL).unwrap();
        assert_eq!(c.side, -1.0);
        assert_eq!(c.frame.x_axis(), v3(1.0, 0.0, 0.0));
        assert_eq!(c.frame.z_axis(), v3(0.0, 0.0, 1.0));
    }

    #[test]
    fn invalid_inputs_are_refused() {
        let k = k();
        let frame = Axis2Placement::IDENTITY;
        let s = cylinder(&k, &frame, 2.0);
        let face = HalfCylinder::new(&k, &frame);
        let loops = face.loops();
        let invalid = |r: Result<PlacedSeam>| {
            assert!(
                matches!(r, Err(SolidError::InvalidInput { operation: OP, .. })),
                "{r:?}"
            );
        };
        let run = |s: &Surface, loops: &[Vec<BoundaryEdge<'_>>], at: Option<Point3>, tol| {
            seam_into_widest_gap(&k, s, loops, &[], at, tol)
        };

        // a tolerance negative or not finite
        invalid(run(&s, &loops, None, -1.0));
        invalid(run(&s, &loops, None, f64::NAN));
        // a seam point not finite, or on the axis where the band needs it
        let bottom = circle(&k, p(0.0, 0.0, 0.0), Vec3::X, Vec3::Y, 2.0);
        let top = circle(&k, p(0.0, 0.0, 3.0), Vec3::X, Vec3::Y, 2.0);
        let band = vec![
            vec![edge(&bottom, 0.0, 360.0, true)],
            vec![edge(&top, 0.0, 360.0, false)],
        ];
        invalid(run(&s, &band, Some(p(f64::INFINITY, 0.0, 0.0)), TOL));
        invalid(run(&s, &band, Some(p(0.0, 0.0, 1.0)), TOL));
        // an edge interval not finite
        let open = vec![vec![edge(&bottom, 0.0, f64::INFINITY, true)]];
        invalid(run(&s, &open, None, TOL));
        // a surface that is not closed
        let plane = Surface::from(Plane::create_canonical(&frame).unwrap());
        invalid(run(&plane, &loops, None, TOL));
        // a cylinder over less than a full turn
        let mut part = Cone::create_canonical_cylinder(&k, &frame, 2.0).unwrap();
        part.adjust_step_uv_domain(&k, &Extent2d::from_bounds(0.0, 0.0, 180.0, 3.0))
            .unwrap();
        invalid(run(&Surface::from(part), &loops, None, TOL));
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
