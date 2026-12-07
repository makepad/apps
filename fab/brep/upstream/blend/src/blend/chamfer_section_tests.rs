
    use super::*;

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() <= 1e-12 * (1.0 + b.abs())
    }

    fn fits(wedge: f64, kappa: [f64; 2], size: ChamferSize) -> [f64; 2] {
        match offsets(wedge, kappa, size).unwrap() {
            Section::Fits(r) => r,
            Section::NoChamfer(why) => panic!("no chamfer: {why}"),
        }
    }

    #[test]
    fn straight_faces_give_the_planar_offsets() {
        let w = 0.7 * crate::math::PI;
        let [r1, r2] = fits(w, [0.0, 0.0], ChamferSize::Distances([1.0, 2.0]));
        let (s, c) = det::sin_cos(w);
        assert!(close(r1, (2.0 - c) / s) && close(r2, (1.0 - 2.0 * c) / s));
        let [q1, q2] = fits(
            w,
            [0.0, 0.0],
            ChamferSize::DistanceAngle {
                distance: 1.0,
                angle: 0.4,
            },
        );
        let d2 = det::sin(0.4) / det::sin(w + 0.4);
        assert!(close(q1, (d2 - c) / s) && close(q2, (1.0 - d2 * c) / s));
    }

    /// The feet are the asked straight distance from the edge: on the sphere's circle r 3 the
    /// chord 0.3 from the edge is `2 x 3 asin(0.3 / 6)` of arc round it.
    #[test]
    fn a_sphere_s_feet_are_the_asked_distance_from_the_edge() {
        // a cylinder r 2 with a spherical end r 3: they meet at 131.81 degrees inside
        let w = 2.3;
        let kappa = [0.0, 1.0 / 3.0];
        let [ra, rb] = fits(w, kappa, ChamferSize::Distances([0.3, 0.3]));
        let [a, b] = supports(w, kappa);
        let on_sphere = 6.0 * det::asin(0.3 / 6.0);
        let foot = b.point(on_sphere);
        assert!(close(dot(foot, foot).sqrt(), 0.3));
        let pa = add(a.point(0.3), scale(a.inward(0.3), ra));
        let pb = add(foot, scale(b.inward(on_sphere), rb));
        assert!(close(pa[0], pb[0]) && close(pa[1], pb[1]));
    }

    /// A face that bends very little keeps its rise off the tangent: 10 along a bend of
    /// 1e-10 rises k s^2 / 2 = 5e-9 (less 2e-28), where 1 - cos(k s) would cancel to nothing.
    #[test]
    fn a_slight_bend_keeps_its_rise() {
        let [a, _] = supports(1.0, [1e-10, 0.0]);
        let p = a.point(10.0);
        assert!((p[1] - 5e-9).abs() <= 1e-12 * 5e-9, "{}", p[1]);
        assert!((p[0] - 10.0).abs() <= 1e-12, "{}", p[0]);
    }

    /// Sizes the section has no chamfer for are a [`Section::NoChamfer`], not an error: a
    /// chord of 5 at a wedge of 1 between faces that bend away from each other on circles of
    /// radius 1, whose points are never more than 2 + 2 cos(1/2) = 3.76 apart, and distances 1
    /// and 0.1 at a wedge of 0.3 pi on straight faces, which fold (0.1 < cos(0.3 pi) = 0.59). A
    /// wedge outside (0, pi) is an error.
    #[test]
    fn sizes_with_no_chamfer_on_the_section_are_not_an_error() {
        let chord = offsets(1.0, [-1.0, -1.0], ChamferSize::Chord(5.0)).unwrap();
        assert!(matches!(chord, Section::NoChamfer(_)), "{chord:?}");
        let fold = offsets(
            0.3 * crate::math::PI,
            [0.0, 0.0],
            ChamferSize::Distances([1.0, 0.1]),
        );
        assert!(matches!(fold, Ok(Section::NoChamfer(_))), "{fold:?}");
        assert!(offsets(4.0, [0.0, 0.0], ChamferSize::Distances([1.0, 1.0])).is_err());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
