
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

    /// A ring of tube radius 3 standing square on a plate (its section bends away from the
    /// plate's normal line by 1/3) is in the way of a chamfer wider than 3, where the line from
    /// the plate's foot, 6 from the tube's centre, touches the tube 60 degrees round, its foot:
    /// short of the tube's top (3 sqrt(2) from the edge), past it and past the tube's far side
    /// (6), whichever face the first size is along. Nothing is in the way of a narrower one, or
    /// where no face bends away.
    #[test]
    fn a_face_that_bends_away_is_in_the_way_of_a_chamfer_past_its_tangent() {
        let wedge = 0.5 * crate::math::PI;
        let ring = -1.0 / 3.0;
        let on_plate = |size| blocked_by(wedge, [0.0, ring], size);
        let on_ring = |size| blocked_by(wedge, [ring, 0.0], size);
        let distances = ChamferSize::Distances;
        for d in [1.0, 2.0, 2.99] {
            assert_eq!(on_plate(distances([d, d])), None, "{d}");
            assert_eq!(on_ring(distances([d, d])), None, "{d}");
        }
        for d in [3.01, 4.2, 4.5, 5.0, 7.0] {
            assert_eq!(on_plate(distances([d, d])), Some(1), "{d}");
            assert_eq!(on_ring(distances([d, d])), Some(0), "{d}");
        }
        assert_eq!(on_plate(distances([5.0, 2.0])), None);
        // from 5 out the tube is seen at up to asin(3 / 8) = 22.02 degrees
        let angle = |degrees: f64| ChamferSize::DistanceAngle {
            distance: 5.0,
            angle: degrees.to_radians(),
        };
        assert_eq!(on_plate(angle(22.0)), None);
        assert_eq!(on_plate(angle(22.1)), Some(1));
        for kappa in [[0.0, -ring], [0.0, 0.0]] {
            let size = distances([7.0, 7.0]);
            assert_eq!(blocked_by(wedge, kappa, size), None);
        }
    }

    /// The feet of given offsets: those of the offsets an exact section gives are the asked
    /// setbacks, and the offsets 5 and 5 beside the ring above stand at height 5, 8 from the
    /// tube's centre, so their foot on the tube is asin(5 / 8) round from the edge and the one
    /// on the plate sqrt(39) - 3 = 3.245 out.
    #[test]
    fn offsets_give_back_their_feet() {
        for (wedge, kappa, size) in [
            (1.2, [-0.05, 0.1], [2.0, 3.0]),
            (2.0, [0.0, -0.2], [1.5, 1.0]),
            (1.5, [0.0, 0.0], [2.0, 2.5]),
        ] {
            let r = fits(wedge, kappa, ChamferSize::Distances(size));
            for on in [0, 1] {
                let s = foot_of_offsets(wedge, kappa, r, on).unwrap();
                let asked = supports(wedge, kappa)[on].arc_at(size[on]).unwrap();
                assert!(
                    (s - asked).abs() < 1e-9,
                    "{wedge} {on}: {s} against {asked}"
                );
            }
        }
        let foot = |on| foot_of_offsets(0.5 * crate::math::PI, [0.0, -1.0 / 3.0], [5.0; 2], on);
        assert!(close(foot(0).unwrap(), 39.0_f64.sqrt() - 3.0));
        assert!(close(foot(1).unwrap(), 3.0 * det::asin(0.625)));
    }

    /// The half-round groove's knife edge: a wall (straight) and the groove of radius 5 that
    /// meets it tangentially, bending away from it, chamfered 3 on each. The wall's foot is 3
    /// down it; the groove's is the chord 3 round it, `2 asin(3 / 10)` about its axis, so
    /// `(3 sqrt(91) / 10, 9 / 10)` from the edge (down, out from the wall). The chamfer is the
    /// line between them, `sqrt(18 - 1.8 sqrt(91))` long, and its offsets stand off both
    /// faces there: `r_b = (3 - 3 sqrt(91) / 10) / (3 sqrt(91) / 50)` along the groove's normal
    /// (away from its axis), `r_a = 9 / 10 - (41 / 50) r_b` off the wall. Not the ball of
    /// radius 3 that touches both (its contact on the wall is `sqrt(60) = 7.75` down).
    #[test]
    fn a_knife_edge_s_feet_are_the_asked_distances_along_its_faces() {
        let kappa = [0.0, -0.2];
        let Section::Fits([ra, rb]) = knife(kappa, [3.0, 3.0]).unwrap() else {
            panic!("no chamfer");
        };
        let root = 91.0_f64.sqrt();
        let want_b = (3.0 - 0.3 * root) / (0.06 * root);
        assert!(close(rb, want_b), "{rb} vs {want_b}");
        assert!(close(ra, 0.9 - 0.82 * want_b), "{ra}");
        let [a, b] = supports(0.0, kappa);
        let (fa, fb) = (a.arc_at(3.0).unwrap(), b.arc_at(3.0).unwrap());
        let (pa, pb) = (a.point(fa), b.point(fb));
        assert!(close(pa[0], 3.0) && pa[1].abs() < 1e-15, "{pa:?}");
        // the groove bends away from the wall, so its foot is 0.9 off the wall's line
        assert!(close(pb[0], 0.3 * root) && close(pb[1], 0.9), "{pb:?}");
        let chord = sub(pb, pa);
        assert!(close(dot(chord, chord), 18.0 - 1.8 * root));
        // the faces in the other order give the offsets in the other order
        let Section::Fits(swapped) = knife([-0.2, 0.0], [3.0, 3.0]).unwrap() else {
            panic!("no chamfer");
        };
        assert!(
            close(swapped[0], rb) && close(swapped[1], ra),
            "{swapped:?}"
        );
        // unequal distances near enough: 3 down the wall, 3.1 round the groove
        let Section::Fits([qa, qb]) = knife(kappa, [3.0, 3.1]).unwrap() else {
            panic!("no chamfer");
        };
        assert!(qa > 0.0 && qb > 0.0, "{qa} {qb}");
        let foot = b.point(b.arc_at(3.1).unwrap());
        let p = add(a.point(3.0), scale(a.inward(3.0), qa));
        let q = add(foot, scale(b.inward(b.arc_at(3.1).unwrap()), qb));
        assert!(close(p[0], q[0]) && close(p[1], q[1]), "{p:?} {q:?}");
    }

    /// A knife edge's distance past its face's diameter has no foot, and distances that put
    /// the point behind a face are no chamfer either: at the edge the faces' normals are one
    /// line, so the point runs far off as the feet part (2 down the wall and 4 round the
    /// groove put it 3.15 off the wall and -2.27 off the groove). A distance that is not
    /// positive is an error.
    #[test]
    fn a_knife_edge_s_sizes_with_no_chamfer() {
        let kappa = [0.0, -0.2];
        assert!(matches!(
            knife(kappa, [3.0, 10.5]),
            Ok(Section::NoChamfer(_))
        ));
        // far down the wall and a hair round the groove: the groove's normal there crosses
        // the wall's line below the wall (its foot is behind the edge's tangent)
        assert!(matches!(
            knife(kappa, [9.0, 0.01]),
            Ok(Section::NoChamfer(_))
        ));
        assert!(matches!(
            knife(kappa, [2.0, 4.0]),
            Ok(Section::NoChamfer(_))
        ));
        assert!(knife(kappa, [0.0, 1.0]).is_err());
    }

    /// An offset may be negative: distances 1 and 0.1 at a wedge of 0.3 pi on straight faces
    /// stand off at the planar offsets `((0.1 - cos w) / sin w, (1 - 0.1 cos w) / sin w)`, the
    /// first -0.603 (0.1 < cos(0.3 pi) = 0.588: the point is past the first face), as
    /// `ChamferDefinition::offsets` signs them. On the bored ball's rim (as below), 1 round the
    /// ball and 2 down the bore stand 0.188 inside the bore: the point `F_a + r_a m_a` is the
    /// point `F_b + r_b m_b` with `r_b` negative, and each foot is still its point's nearest on
    /// its face's circle.
    #[test]
    fn an_offset_past_its_face_is_negative() {
        let w = 0.3 * crate::math::PI;
        let (s, c) = det::sin_cos(w);
        let [r1, r2] = fits(w, [0.0, 0.0], ChamferSize::Distances([1.0, 0.1]));
        assert!(
            close(r1, (0.1 - c) / s) && close(r2, (1.0 - 0.1 * c) / s),
            "{r1} {r2}"
        );
        assert!(r1 < 0.0);
        let [ra, rb] = fits(
            det::acos(0.4),
            [0.2, 0.0],
            ChamferSize::Distances([1.0, 2.0]),
        );
        // the feet: the chord 1 round the circle of radius 5 from the rim (2, sqrt 21), and
        // (2, sqrt 21 - 2) on the bore; the point is on the ball's radius through its foot at
        // the bore foot's height: ra = 5 (1 - z_P / z_Q), rb = rho_Q (1 - ra / 5) - 2
        let t = det::atan2(21f64.sqrt(), 2.0) - 2.0 * det::asin(0.1);
        let (sin_t, cos_t) = det::sin_cos(t);
        let (rho_q, z_q) = (5.0 * cos_t, 5.0 * sin_t);
        let want_a = 5.0 * (1.0 - (21f64.sqrt() - 2.0) / z_q);
        let want_b = rho_q * (1.0 - want_a / 5.0) - 2.0;
        assert!(
            close(ra, want_a) && close(rb, want_b),
            "{ra} {rb} against {want_a} {want_b}"
        );
        assert!(rb < 0.0);
    }

    /// Sizes the section has no chamfer for are a [`Section::NoChamfer`], not an error: a
    /// chord of 5 at a wedge of 1 between faces that bend away from each other on circles of
    /// radius 1, whose points are never more than 2 + 2 cos(1/2) = 3.76 apart, and distances 3
    /// and 1 at a bored ball's rim (the ball, radius 5, bending towards the bore by 1/5, at a
    /// wedge of acos(2/5) to the straight bore). Their feet, 3 round the ball and 1 down the
    /// bore, stand off at offsets -1.855 from the ball and 3.845 from the bore, whose setbacks on
    /// the straight section, `(r_b + r_a cos w) / sin w` and `(r_a + r_b cos w) / sin w`, are
    /// 3.386 and -0.346: the second is behind the edge. Distances 2 and 0.1 at a wedge of
    /// 0.05 pi, the first face bending towards the second by 1/2 and the second away from the
    /// first by 2, stand off -2.61 from the second face, past its circle's centre 1/2 behind it:
    /// the second foot is the farthest point of that circle from the point, not its nearest. A
    /// wedge outside (0, pi) is an error.
    #[test]
    fn sizes_with_no_chamfer_on_the_section_are_not_an_error() {
        let chord = offsets(1.0, [-1.0, -1.0], ChamferSize::Chord(5.0)).unwrap();
        assert!(matches!(chord, Section::NoChamfer(_)), "{chord:?}");
        let behind = offsets(
            det::acos(0.4),
            [0.2, 0.0],
            ChamferSize::Distances([3.0, 1.0]),
        );
        assert!(matches!(behind, Ok(Section::NoChamfer(_))), "{behind:?}");
        let past = offsets(
            0.05 * crate::math::PI,
            [0.5, -2.0],
            ChamferSize::Distances([2.0, 0.1]),
        );
        assert!(matches!(past, Ok(Section::NoChamfer(_))), "{past:?}");
        assert!(offsets(4.0, [0.0, 0.0], ChamferSize::Distances([1.0, 1.0])).is_err());
    }

    /// The cone of radius 12 at z = 0 narrowing by 4 in 30 about the z axis.
    fn narrowing() -> ConeAbout {
        ConeAbout {
            origin: Point3::new(0.0, 0.0, 0.0),
            axis: Vec3::new(0.0, 0.0, 1.0),
            radius: 12.0,
            tan_angle: -4.0 / 30.0,
        }
    }

    /// The cone cut through its axis by the plane y = 0, the material at y < 0 (#38176), at the
    /// middle of its edge, (10, 0, 15). With `t = 4/30` and `c = 1 / sqrt(1 + t^2)`, the section
    /// square to the ruling is the conic `Y^2 = 2 p X - (1 - t^2) X^2` of depth `Y` under the flat
    /// at `X` along it, `p = 10 / c`. Its point 1 from the edge has `t^2 X^2 + 2 p X = 1`, so
    /// `X = 1 / (p + sqrt(p^2 + t^2))` and `Y = sqrt(1 - X^2)`. The cone's unit normal there, to
    /// the axis, has the parts `(p - (1 - t^2) X) / D` along the flat and `-Y / D` down, `D = p +
    /// t^2 X`. So the offset from the cone is `r = (1 - X) D / (p - (1 - t^2) X)` and the one from
    /// the flat `Y - r Y / D`. The other side of the flat (a bore: the material at y < 0 outside
    /// the cone) has the flat's foot at X = -1 and the normal turned: `r = (1 + X) D / (p - (1 -
    /// t^2) X)` and `Y + r Y / D`.
    #[test]
    fn a_cone_s_foot_is_the_asked_distance_from_the_edge_on_its_own_section() {
        let t: f64 = 4.0 / 30.0;
        let c = 1.0 / (1.0 + t * t).sqrt();
        let p = 10.0 / c;
        let x = 1.0 / (p + (p * p + t * t).sqrt());
        let y = (1.0 - x * x).sqrt();
        let d = p + t * t * x;
        let along = (p - (1.0 - t * t) * x) / d;
        let at = Point3::new(10.0, 0.0, 15.0);
        // square to the ruling (-t, 0, 1) in the flat, towards the axis
        let inward = Vec3::new(-c, 0.0, -t * c);
        let down = Vec3::new(0.0, -1.0, 0.0);
        let solid = beside_a_cone(at, inward, down, &narrowing(), [1.0, 1.0]).unwrap();
        let r = (1.0 - x) / along;
        assert!(close(solid[1], r), "{solid:?} against {r}");
        assert!(close(solid[0], y - r * y / d), "{solid:?}");
        let bore = beside_a_cone(at, -inward, down, &narrowing(), [1.0, 1.0]).unwrap();
        let r = (1.0 + x) / along;
        assert!(close(bore[1], r), "{bore:?} against {r}");
        assert!(close(bore[0], y + r * y / d), "{bore:?}");
    }

    /// A cone that does not narrow is a cylinder, whose section is a circle: the offsets are
    /// those [`offsets`] gives there, on a flat through the axis and on one 9 beside it, where the
    /// circle of radius 12 meets the flat at `acos(-9 / 12)`.
    #[test]
    fn a_cylinder_s_offsets_are_its_circle_s() {
        let cylinder = ConeAbout {
            tan_angle: 0.0,
            ..narrowing()
        };
        for beside in [0.0_f64, 9.0] {
            let across = (144.0 - beside * beside).sqrt();
            let at = Point3::new(across, beside, 15.0);
            let into_flat = Vec3::new(-1.0, 0.0, 0.0);
            let into_cone = Vec3::new(beside / 12.0, -across / 12.0, 0.0);
            for size in [[1.0, 1.0], [0.8, 1.2]] {
                let got = beside_a_cone(at, into_flat, into_cone, &cylinder, size).unwrap();
                let wedge = det::acos(-beside / 12.0);
                let want = fits(wedge, [0.0, 1.0 / 12.0], ChamferSize::Distances(size));
                assert!(
                    close(got[0], want[0]) && close(got[1], want[1]),
                    "{beside} {size:?}: {got:?} against {want:?}"
                );
            }
        }
    }

    /// No chamfer: a distance past the cone's far side (20 across at that height), and one that
    /// is not positive.
    #[test]
    fn a_distance_a_cone_is_not_across_has_no_chamfer() {
        let c = 1.0 / (1.0_f64 + 16.0 / 900.0).sqrt();
        let at = Point3::new(10.0, 0.0, 15.0);
        let inward = Vec3::new(-c, 0.0, -4.0 / 30.0 * c);
        let down = Vec3::new(0.0, -1.0, 0.0);
        for size in [[1.0, 25.0], [1.0, 0.0], [f64::NAN, 1.0]] {
            let got = beside_a_cone(at, inward, down, &narrowing(), size);
            assert_eq!(got, None, "{size:?}");
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
