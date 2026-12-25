
    use super::*;
    use crate::det;

    /// A square of half side `r` about (`x`, 0, `z`), counter-clockwise seen from above unless
    /// `back`, as one closed polyline.
    fn square(x: f64, z: f64, r: f64, back: bool) -> (Vec<Vec3>, Curve) {
        let mut c = vec![[x - r, -r, z], [x + r, -r, z], [x + r, r, z], [x - r, r, z]];
        if back {
            c.reverse();
        }
        let points = c.iter().map(|p| Vec3::new(p[0], p[1], p[2])).collect();
        c.push(c[0]);
        (points, Curve::Polyline { points: c })
    }

    fn groups(squares: &[(Vec<Vec3>, Curve)]) -> Vec<HoledOutline> {
        let loops: Vec<_> = squares
            .iter()
            .map(|(p, c)| LoopOutline {
                flat: FlatLoop::through(p.clone(), &[c], 1e-6).unwrap(),
                curves: vec![c],
                drawn: p.clone(),
            })
            .collect();
        holed_outlines(&loops)
    }

    /// The circle of radius `r` about the z axis at height `z`, from the angle `seam`.
    fn circle(r: f64, z: f64, seam: f64) -> (Curve, impl Fn(f64) -> Option<Vec3>) {
        let at = move |t: f64| {
            let a = seam + std::f64::consts::TAU * t;
            Some(Vec3::new(r * det::cos(a), r * det::sin(a), z))
        };
        let frame = Frame {
            origin: [0.0, 0.0, z],
            x_axis: [1.0, 0.0, 0.0],
            y_axis: [0.0, 1.0, 0.0],
        };
        (Curve::Circle { frame, radius: r }, at)
    }

    /// The rims of a tube whose wall is a 10⁻⁴ of its radius, the inner one's seam turned.
    #[test]
    fn a_thin_rings_rims_bound_one_face_wherever_their_seams_are() {
        for seam in [0.0, 0.1, 0.19634954084936207, 1.0, 3.0] {
            let rims = [circle(10.0, 0.0, 0.0), circle(9.999, 0.0, seam)];
            let loops: Vec<_> = rims
                .iter()
                .map(|(c, at)| {
                    let points = (0..16).map(|k| at(f64::from(k) / 16.0).unwrap()).collect();
                    LoopOutline {
                        flat: FlatLoop::through(points, &[c], 1e-6).unwrap(),
                        curves: vec![c],
                        drawn: draw(&mut |t| at(t)).unwrap(),
                    }
                })
                .collect();
            let want = HoledOutline {
                outline: 0,
                holes: vec![(1, true)],
            };
            assert_eq!(holed_outlines(&loops), [want], "seam {seam}");
        }
    }

    /// A loose loop elsewhere does not bring a square 0.05 above the outline into its plane; the
    /// square's own tolerance does.
    #[test]
    fn a_loop_is_compared_within_its_own_tolerance() {
        let squares = [
            square(0.0, 0.0, 10.0, false),
            square(0.0, 0.05, 2.0, false),
            square(40.0, 0.0, 2.0, false),
        ];
        let found = |tols: [f64; 3]| {
            let loops: Vec<_> = squares
                .iter()
                .zip(tols)
                .map(|((p, c), tol)| LoopOutline {
                    flat: FlatLoop::through(p.clone(), &[c], tol).unwrap(),
                    curves: vec![c],
                    drawn: p.clone(),
                })
                .collect();
            holed_outlines(&loops).len()
        };
        assert_eq!(found([1e-6, 1e-6, 0.1]), 0);
        assert_eq!(found([1e-6, 0.1, 1e-6]), 1);
    }

    #[test]
    fn a_loop_in_a_hole_is_the_outline_of_a_face_of_its_own() {
        // A hole at 5 that runs the outline's way, one at -5 that runs the other way with a pin
        // in it, and a square beside them all.
        let found = groups(&[
            square(5.0, 0.0, 2.0, false),
            square(0.0, 0.0, 10.0, false),
            square(-5.0, 0.0, 3.0, true),
            square(-5.0, 0.0, 1.0, false),
            square(30.0, 0.0, 1.0, false),
        ]);
        let want = [
            HoledOutline {
                outline: 1,
                holes: vec![(0, true), (2, false)],
            },
            HoledOutline {
                outline: 3,
                holes: vec![],
            },
        ];
        assert_eq!(found, want);
    }

    #[test]
    fn loops_in_other_planes_or_beside_each_other_are_apart() {
        let outline = square(0.0, 0.0, 10.0, false);
        assert!(groups(&[outline.clone(), square(0.0, 1.0, 2.0, false)]).is_empty());
        assert!(groups(&[outline.clone(), square(13.0, 0.0, 2.0, false)]).is_empty());
        assert!(groups(&[outline]).is_empty());
    }

    #[test]
    fn a_spline_that_leaves_the_plane_between_the_points_is_not_flat() {
        let (points, flat) = square(0.0, 0.0, 10.0, false);
        let bulge = Curve::Spline {
            knots: vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            points: vec![[-10.0, -10.0, 0.0], [0.0, -10.0, 0.1], [10.0, -10.0, 0.0]],
        };
        assert!(FlatLoop::through(points.clone(), &[&flat], 1e-6).is_some());
        assert!(FlatLoop::through(points, &[&flat, &bulge], 1e-6).is_none());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
