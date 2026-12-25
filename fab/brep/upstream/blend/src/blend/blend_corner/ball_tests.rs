
    use super::*;
    use crate::math::det;

    /// A sphere of centre `c` and radius `r`, as `x . x + 2 b . x + c` ([`BallImplicit`]).
    fn sphere(c: [f64; 3], r: f64) -> BallImplicit {
        BallImplicit {
            a: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
            b: [-c[0], -c[1], -c[2]],
            c: c[0] * c[0] + c[1] * c[1] + c[2] * c[2] - r * r,
        }
    }

    /// #15140: three spheres of radius 1 centred at `p + e_i`, which meet at `p` (near the
    /// origin, where Newton starts) and at `p + (2/3)(1, 1, 1)`: the ball's centre is proved
    /// through the crate's Krawczyk operator on the box `x ± half`, and that box holds the
    /// exact meeting point `p`.
    #[test]
    fn three_spheres_meeting_near_the_origin_are_proved_at_their_point() {
        let p = [1e-4, -2e-4, 3e-4];
        let f = [
            sphere([p[0] + 1.0, p[1], p[2]], 1.0),
            sphere([p[0], p[1] + 1.0, p[2]], 1.0),
            sphere([p[0], p[1], p[2] + 1.0], 1.0),
        ];
        let half = 1e-12;
        let (x, proved) = ball_certified_root(&f, half);
        assert!(proved, "not proved at {x:?}");
        for (xi, pi) in x.iter().zip(&p) {
            assert!((xi - pi).abs() <= half, "{x:?} against {p:?}");
        }
    }

    /// #15140: two of the spheres tangent at `p` (one inside the other, both normal to z
    /// there), so the three gradients at the meeting are dependent: no ball centre is proved.
    #[test]
    fn spheres_tangent_at_their_meeting_are_refused() {
        let p = [1e-4, -2e-4, 3e-4];
        let f = [
            sphere([p[0], p[1], p[2] + 1.0], 1.0),
            sphere([p[0], p[1], p[2] + 2.0], 2.0),
            sphere([p[0] + 1.0, p[1], p[2]], 1.0),
        ];
        let (x, proved) = ball_certified_root(&f, 1e-12);
        assert!(!proved, "proved at {x:?}");
    }

    /// Three planes through one line meet in no single point: the ball's offset planes are
    /// degenerate there (neither a defect nor a refusal), with the `SM_ERR` status the bare
    /// status had.
    #[test]
    fn planes_through_one_line_are_degenerate() {
        let on = [Point3::ZERO; 3];
        let normal = [Vec3::X, Vec3::Y, (Vec3::X + Vec3::Y).unitize().unwrap()];
        let err = planes_meet(&on, &normal).unwrap_err();
        assert_eq!(
            err.blend_failure(),
            Some(&BlendFailure::CornerUnbuildable(
                CornerStep::BallOffsetPlanesDegenerate
            ))
        );
        assert!(!err.is_defect() && !err.is_refusal(), "{err:?}");
        assert_eq!(
            crate::error::upstream_status(&err),
            Some(crate::error::SM_ERR)
        );
    }

    #[test]
    fn choose_is_binomial() {
        assert_eq!(choose(4, 2), 6.0);
        assert_eq!(choose(2, 0), 1.0);
        assert_eq!(choose(3, 3), 1.0);
    }

    /// Three unit directions each `angle` from the other two, about +z.
    fn equal_sides(angle: f64) -> [Vec3; 3] {
        let z = ((1.0 + 2.0 * det::cos(angle)) / 3.0).sqrt();
        let r = (1.0 - z * z).sqrt();
        [0.0_f64, 120.0, 240.0].map(|a| {
            let a = a.to_radians();
            Vec3::new(r * det::cos(a), r * det::sin(a), z)
        })
    }

    /// One patch holds a triangle only while its far side's image is under a half turn. That
    /// image is a half turn where its ends and its circle's centre are in line: with the
    /// projection from `-p` and the far side from `f` to `t`,
    /// `((f + p) x (t + p)) . (f x t) = 0`. For three directions with one cosine `c` between
    /// them that is `(1 - c)(1 + 3 c) = 0`: `c = -1/3`, the corner of a regular tetrahedron
    /// (its faces' normals stand arccos(-1/3) = 109.47 degrees apart). Under that angle
    /// the triangle is one patch from any pole; over it, from none.
    #[test]
    fn a_triangle_is_one_patch_up_to_a_regular_tetrahedrons_corner() {
        let limit = det::acos(-1.0_f64 / 3.0);
        for (angle, one) in [
            (90.0_f64.to_radians(), true),
            (limit - 1e-3, true),
            (limit + 1e-3, false),
            (116.0_f64.to_radians(), false),
        ] {
            let dirs = equal_sides(angle);
            for pole in 0..3 {
                assert_eq!(
                    far_side(&dirs, pole).unwrap().unwrap().is_one_arc(),
                    one,
                    "{angle} {pole}"
                );
                let patch = ball_triangle_patch(Point3::ZERO, 1.0, &dirs, pole, false);
                assert_eq!(patch.is_ok(), one, "{angle} {pole}");
            }
        }
    }

    /// A triangle too large for one patch, fanned about the point equally far from its three
    /// corners (+z for equal sides): each of the three triangles (centre, i, i + 1) is one
    /// patch, on the sphere, its corners the centre and the two contacts.
    #[test]
    fn a_large_triangle_fans_into_three_patches_on_the_sphere() {
        let k = Kernel::default();
        let dirs = equal_sides(116.0_f64.to_radians());
        let c = Point3::new(1.0, 2.0, 3.0);
        let mid = fan_centre(&dirs).unwrap();
        assert!((mid - Vec3::new(0.0, 0.0, 1.0)).length() < 1e-15);
        for i in 0..3 {
            let tri = [mid, dirs[i], dirs[(i + 1) % 3]];
            assert!(far_side(&tri, 0).unwrap().unwrap().is_one_arc());
            let (net, from, to) = ball_triangle_patch(c, 2.0, &tri, 0, false).unwrap();
            assert_eq!((from, to), (1, 2));
            let s = Surface::from(net);
            let dom = s.natural_uv_domain_with_nurb(&k).unwrap();
            for a in 0..=8 {
                for b in 0..=8 {
                    let p = s
                        .evaluate_point(&k, dom.evaluate(f64::from(a) / 8.0, f64::from(b) / 8.0))
                        .unwrap();
                    assert!(((p - c).length() - 2.0).abs() < 1e-13);
                }
            }
            let (lo, hi) = (dom.min(), dom.max());
            let at = |u: f64, v: f64| s.evaluate_point(&k, Point2::new(u, v)).unwrap();
            assert!((at(lo.x, lo.y) - (c + mid * 2.0)).length() < 1e-13);
            assert!((at(lo.x, hi.y) - (c + tri[1] * 2.0)).length() < 1e-13);
            assert!((at(hi.x, hi.y) - (c + tri[2] * 2.0)).length() < 1e-13);
        }
    }

    /// A fan's centre has to lie inside its triangle. Three corners nearly on one great circle,
    /// the middle one 0.05 off it (40 degrees between neighbours along the equator): the circle
    /// through them is nearly that great circle, and the point equally far from the three is
    /// near its pole, far outside the thin triangle. About it the three triangles would
    /// overlap, so no centre is given. Three corners on one great circle have none either.
    #[test]
    fn a_fan_centre_outside_its_triangle_is_not_taken() {
        let on_equator = |degrees: f64| {
            let a = degrees.to_radians();
            Vec3::new(det::cos(a), det::sin(a), 0.0)
        };
        let lifted = (on_equator(40.0) + Vec3::new(0.0, 0.0, 0.05))
            .unitize()
            .unwrap();
        let thin = [on_equator(0.0), lifted, on_equator(80.0)];
        // the point equally far from the three is within 26 degrees of the pole: not in the triangle
        let pole = (thin[1] - thin[0])
            .cross(thin[2] - thin[0])
            .unitize()
            .unwrap();
        assert!(pole.z.abs() > 0.9, "{pole:?}");
        assert_eq!(fan_centre(&thin), None);
        let flat = [on_equator(0.0), on_equator(120.0), on_equator(240.0)];
        assert_eq!(fan_centre(&flat), None);
        // and the same corners turned the other way round
        assert_eq!(fan_centre(&[thin[2], thin[1], thin[0]]), None);
        assert!(fan_centre(&equal_sides(116.0_f64.to_radians())).is_some());
        let turned = equal_sides(116.0_f64.to_radians());
        assert!(fan_centre(&[turned[2], turned[1], turned[0]]).is_some());
    }

    #[test]
    fn sphere_offset_gap_is_bounded_in_local_coordinates() {
        for translation in [0.0, 1e12] {
            let sphere = BlendQuadric {
                kind: QuadricKind::Sphere,
                point: Point3::new(translation, translation, 0.0),
                radius: 5.0,
                ..BlendQuadric::default()
            };
            let origin = Point3::new(translation + 2.75, translation + 3.75, 0.0);
            assert!(sphere_offset_contains_root(
                &sphere,
                origin,
                ball_root_box([0.25, 0.25, 0.0], 1e-10),
                1e-8,
            ));
            assert!(!sphere_offset_contains_root(
                &sphere,
                origin,
                ball_root_box([0.25, 0.25, f64::NAN], 1e-10),
                1e-8,
            ));
        }
    }

    /// The octant of the unit sphere (contacts +x, +y, +z, pole at +x): every net point's
    /// rational image is on the sphere.
    #[test]
    fn triangle_patch_is_on_the_sphere() {
        let k = Kernel::default();
        let dirs = [
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            Vec3::new(0.0, 0.0, 1.0),
        ];
        let c = Point3::new(1.0, 2.0, 3.0);
        for rev in [false, true] {
            let (net, from, to) = ball_triangle_patch(c, 2.0, &dirs, 0, rev).unwrap();
            assert_eq!((from, to), if rev { (2, 1) } else { (1, 2) });
            let s = Surface::from(net);
            let dom = s.natural_uv_domain_with_nurb(&k).unwrap();
            for i in 0..=8 {
                for j in 0..=8 {
                    let p = s
                        .evaluate_point(&k, dom.evaluate(f64::from(i) / 8.0, f64::from(j) / 8.0))
                        .unwrap();
                    assert!(((p - c).length() - 2.0).abs() < 1e-13);
                }
            }
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
