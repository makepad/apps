
    use super::*;
    use crate::math::det;

    /// The planar model at r = 1 (generic-blend's Roll-over, the ledge's planar twin): A1
    /// at u = 1, w = -1 (local up = w + 1, side = 1 - u), the wall and the round's other
    /// face both the plane u = 0, their seam at w = 0.
    fn planar() -> (TorusFrame, Profile) {
        let frame = TorusFrame::new(
            Point3::new(1.0, -1.0, -1.0),
            Vec3::new(0.0, 1.0, 0.0),
            Vec3::new(0.0, 0.0, 1.0),
            Radii { r1: 1.0, r2: 1.0 },
        )
        .unwrap();
        let profile = Profile {
            seam: frame.local(Point3::new(0.0, 0.0, 0.0)),
            wall_dir: [1.0, 0.0],
            round_face: CliffShape::Line {
                at: frame.local(Point3::new(0.0, 0.0, -1.0)),
                dir: [1.0, 0.0],
            },
        };
        (frame, profile)
    }

    #[test]
    fn the_planar_frame_puts_the_cliff_at_side_one() {
        let (frame, profile) = planar();
        // side = axis x up = y x z = x: local side of (0, *, w) is -1 ... the wall is
        // side = -1 here, the tangent point at (0, -1)
        assert!((frame.local(Point3::new(0.0, 0.0, 0.0))[1].abs() - 1.0).abs() < 1e-15);
        let qa = profile.tangent_point(1.0);
        assert!((norm2(qa) - 1.0).abs() < 1e-15);
    }

    #[test]
    fn the_planar_crease_meets_the_wall_at_the_rail_and_fades_at_the_round() {
        let (frame, profile) = planar();
        let pieces = profile.pieces(frame.radii, 1e-12).unwrap();
        assert_eq!(pieces.len(), 2);
        let k = Kernel::default();
        for p in &pieces {
            let (curve, bound) = certified_crease(&k, &frame, &p.piece, 1e-10).unwrap();
            assert!(bound <= 1e-10);
            let ivl = curve.natural_interval();
            for i in 0..=8 {
                let x = curve
                    .evaluate_point(&k, ivl.evaluate(f64::from(i) / 8.0))
                    .unwrap();
                // on the plane u = 0 to rounding
                assert!(x.x.abs() < 1e-14, "{x:?}");
                // on the torus: sin t (2 - cos p) = 1 with rho = sqrt(up^2 + side^2)
                let q = frame.local(x);
                let rho = norm2(q);
                let h = frame.height(x);
                let want = ((rho - 1.0) * (3.0 - rho)).max(0.0).sqrt();
                assert!((h - want).abs() <= bound + 1e-14, "{h} {want}");
            }
        }
        // the wall piece starts on the rail: u = 0, rho = 2, so up = sqrt 3 (w = 0.732)
        let Piece::Segment { a, .. } = pieces[0].piece else {
            panic!("the wall piece is a segment");
        };
        assert!((norm2(a) - 2.0).abs() < 1e-15);
        assert!((frame.at(a, 0.0).z - (3f64.sqrt() - 1.0)).abs() < 1e-15);
    }

    /// The planar twin's torus (centre (1, -1, -1), axis along y, radii 2 and 1) against the
    /// wall x = 0, tangent to the round's circle at (0, -1, -1): four certified pieces (each
    /// side of the tangent point, each side of the centre plane), every point on the wall and,
    /// within the bound asked plus rounding, on the torus, and on the closed form
    /// `sin t (2 - cos p) = 1`.
    /// The planar twin's torus: centre (1, -1, -1), axis along y, radii 2 and 1.
    fn planar_torus(k: &Kernel) -> Surface {
        use crate::geom::axis2_placement::Axis2Placement;
        use crate::surface::torus::{Torus, TorusOptions};
        let frame = Axis2Placement::new(
            Point3::new(1.0, -1.0, -1.0),
            Vec3::new(0.0, 0.0, 1.0),
            Vec3::new(1.0, 0.0, 0.0),
        );
        Surface::from(
            Torus::create_canonical(k, &frame, 2.0, 1.0, TorusOptions::default(), None).unwrap(),
        )
    }

    /// The wall x = `x`, parallel to the planar twin's torus's axis, `1 - x` from it (the
    /// round's circle, radius 1, is touched at x = 0).
    fn wall_at(x: f64) -> Surface {
        use crate::geom::extent2d::Extent2d;
        use crate::geom::vector2d::Vec2;
        use crate::surface::plane::Plane;
        let domain = Extent2d::from_bounds(-10.0, -10.0, 10.0, 10.0);
        Surface::from(Plane::new(
            Point3::new(x, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            Vec3::new(0.0, 0.0, 1.0),
            Vec2::new(1.0, 1.0),
            &domain,
        ))
    }

    /// The distance of `p` from the planar twin's torus (exact but for rounding).
    fn off_torus(p: Point3) -> f64 {
        let (dx, dz, h) = (p.x - 1.0, p.z + 1.0, p.y + 1.0);
        let rho = (dx * dx + dz * dz).sqrt();
        ((det::powi(rho - 2.0, 2) + h * h).sqrt() - 1.0).abs()
    }

    /// A wall within `tol` of touching the round's circle (moved `delta = 5e-10` clear of it,
    /// `tol = 1e-9`) is taken as touching, moved back by `delta`: its four pieces lie on the
    /// wall x = -delta and within the target of the real torus (the move counted in the
    /// bound). A wall moved further than the target allows (`delta = 5e-7`, within
    /// `tol = 1e-6` but past `target = 1e-8`) is not certified: `None`, the general
    /// intersection stands. Without the move counted, its pieces would lie about
    /// `sqrt(2 r2 delta) = 1e-3` off the torus at the tangent point.
    #[test]
    fn a_wall_near_touching_is_moved_and_the_move_is_in_the_bound() {
        let k = Kernel::default();
        let torus = planar_torus(&k);
        let (delta, target) = (5e-10, 1e-8);
        let curves = torus_creases(&k, &torus, &wall_at(-delta), 1e-9, target)
            .unwrap()
            .unwrap();
        assert_eq!(curves.len(), 4);
        for c in &curves {
            let ivl = c.natural_interval();
            for i in 0..=64 {
                let p = c
                    .evaluate_point(&k, ivl.evaluate(f64::from(i) / 64.0))
                    .unwrap();
                assert!((p.x + delta).abs() < 1e-14, "{p:?}");
                assert!(off_torus(p) <= target, "{p:?} {}", off_torus(p));
            }
        }
        // the moved wall's height error at the tangent point, which the bound must carry
        assert!((2.0 * 5e-7_f64).sqrt() > 1e-8);
        let far = torus_creases(&k, &torus, &wall_at(-5e-7), 1e-6, target).unwrap();
        assert!(far.is_none());
    }

    /// The wall `x = -0.5 + eps y` (through `(-0.5 + eps y0, y0, 0)`), tilted `eps` from
    /// parallel to the torus's axis (y), clear of the round: a plain segment's crease.
    fn tilted_wall(eps: f64, y0: f64) -> Surface {
        use crate::geom::extent2d::Extent2d;
        use crate::geom::vector2d::Vec2;
        use crate::surface::plane::Plane;
        let domain = Extent2d::from_bounds(-1e5, -1e5, 1e5, 1e5);
        let along = Vec3::new(eps, 1.0, 0.0).unitize().unwrap();
        Surface::from(Plane::new(
            Point3::new(-0.5 + eps * y0, y0, 0.0),
            along,
            Vec3::new(0.0, 0.0, 1.0),
            Vec2::new(1.0, 1.0),
            &domain,
        ))
    }

    /// A wall tilted within `tol` of parallel to the axis, whose own point lies far along
    /// it, is profiled where it crosses the torus's centre plane, and its tilt is charged:
    /// tilted 1e-11 with its point at y = 1e4 (where the wall is 1e-7 off its crossing),
    /// its crease lies within the target of the torus and on the real wall; tilted 1e-7 with
    /// its point at y = 30 (the tilt alone 1e-7 off over the crease's heights, past the
    /// target 1e-8) it is not certified, `None`. Profiled at its own point instead, its
    /// crease would lie 1e-7 and 3e-6 off the wall.
    #[test]
    fn a_tilted_wall_is_profiled_in_the_centre_plane_and_its_tilt_charged() {
        let k = Kernel::default();
        let torus = planar_torus(&k);
        let (eps, target) = (1e-11, 1e-8);
        let curves = torus_creases(&k, &torus, &tilted_wall(eps, 1e4), 1e-6, target)
            .unwrap()
            .unwrap();
        assert_eq!(curves.len(), 2);
        for c in &curves {
            let ivl = c.natural_interval();
            for i in 0..=64 {
                let p = c
                    .evaluate_point(&k, ivl.evaluate(f64::from(i) / 64.0))
                    .unwrap();
                assert!((p.x - (-0.5 + eps * p.y)).abs() < 1e-10, "{p:?}");
                assert!(off_torus(p) <= target, "{p:?} {}", off_torus(p));
            }
        }
        let steep = torus_creases(&k, &torus, &tilted_wall(1e-7, 30.0), 1e-6, target).unwrap();
        assert!(steep.is_none());
    }

    /// The cliff profile whose round's other face is a circle (a cylinder of radius 2 about
    /// (-3, 0) in local coordinates, touching the round's circle, radius 1, at (-1, 0)), with
    /// r1 = r2 = 1 (the rim rho = 2), and the wall tangent to the cylinder at the seam. With
    /// the seam at 30 degrees round the cylinder (rho 1.6, inside the rim) the rail leaves the
    /// end face across the wall: a segment from the rim to the seam, then the arc from the
    /// tangent point to the seam. With the seam at 90 degrees (rho 3.6, outside the rim) it
    /// leaves across the cylinder: one arc from the tangent point to the rim, on the seam's
    /// side. Each arc lies on the cylinder and is certified.
    #[test]
    fn a_profile_whose_round_face_is_a_cylinder_has_its_arc_to_the_rim() {
        let k = Kernel::default();
        let radii = Radii { r1: 1.0, r2: 1.0 };
        let frame = TorusFrame::new(
            Point3::new(0.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            radii,
        )
        .unwrap();
        let (c, rb) = ([-3.0, 0.0], 2.0);
        let on_cylinder = |q: [f64; 2]| (norm2(sub2(q, c)) - rb).abs() < 1e-12;
        for (deg, pieces_n) in [(30.0_f64, 2), (90.0, 1)] {
            let t = deg.to_radians();
            let seam = [c[0] + rb * det::cos(t), c[1] + rb * det::sin(t)];
            let profile = Profile {
                seam,
                wall_dir: [-det::sin(t), det::cos(t)],
                round_face: CliffShape::Circle {
                    centre: c,
                    radius: rb,
                },
            };
            let pieces = profile.pieces(radii, 1e-12).unwrap();
            assert_eq!(pieces.len(), pieces_n, "{deg}");
            let Some(CreasePiece {
                piece: Piece::Arc { a, b, .. },
                on_wall: false,
            }) = pieces.last().copied()
            else {
                panic!("the last piece is the arc on the cylinder: {pieces:?}");
            };
            assert!((a[0] + 1.0).abs() < 1e-12 && a[1].abs() < 1e-12, "{a:?}");
            assert!(on_cylinder(b), "{b:?}");
            if pieces_n == 2 {
                let Piece::Segment { a: exit, b: to } = pieces[0].piece else {
                    panic!("the wall piece is a segment");
                };
                assert!((norm2(exit) - 2.0).abs() < 1e-12, "{exit:?}");
                assert!(norm2(sub2(to, seam)) < 1e-12 && norm2(sub2(b, seam)) < 1e-12);
            } else {
                assert!((norm2(b) - 2.0).abs() < 1e-12, "{b:?}");
                assert!(b[1] > 0.0, "on the seam's side: {b:?}");
            }
            let last = pieces.last().unwrap();
            let (_, bound) = certified_crease(&k, &frame, &last.piece, 1e-10).unwrap();
            assert!(bound <= 1e-10);
        }
    }

    /// A cylinder of radius 2 along the axis (y), its axis at x = -2, z = -1 (3 from the
    /// round's axis: touching the round's circle from outside at (0, -1)), placed at y = 50:
    /// its two arcs from the tangent point to the rim, on each side of the centre plane,
    /// lie on the cylinder (to rounding) and within the target of the torus.
    #[test]
    fn a_cylinder_touching_the_round_has_certified_arc_creases() {
        use crate::geom::axis2_placement::Axis2Placement;
        use crate::surface::cone::Cone;
        let k = Kernel::default();
        let torus = planar_torus(&k);
        let frame = Axis2Placement::new(
            Point3::new(-2.0, 50.0, -1.0),
            Vec3::new(0.0, 0.0, 1.0),
            Vec3::new(1.0, 0.0, 0.0),
        );
        let wall = Surface::from(Cone::create_canonical_cylinder(&k, &frame, 2.0).unwrap());
        let target = 1e-8;
        let curves = torus_creases(&k, &torus, &wall, 1e-9, target)
            .unwrap()
            .unwrap();
        assert_eq!(curves.len(), 4);
        for c in &curves {
            let ivl = c.natural_interval();
            for i in 0..=64 {
                let p = c
                    .evaluate_point(&k, ivl.evaluate(f64::from(i) / 64.0))
                    .unwrap();
                let (dx, dz) = (p.x + 2.0, p.z + 1.0);
                assert!(((dx * dx + dz * dz).sqrt() - 2.0).abs() < 1e-12, "{p:?}");
                assert!(off_torus(p) <= target, "{p:?} {}", off_torus(p));
            }
        }
    }

    /// A cylinder tilted `5e-10` rad from the torus's axis (its axis `(eps, 1, 0)` through
    /// `(-2, -1, -1)`, radius 2, touching the round's circle in the centre plane), far under
    /// the `~1e-8` where `cos t` rounds to 1: its tilt is charged at its size, at least
    /// `r2 tan t + radius (1 / cos t - 1)` (taken from `1 - cos^2 t` it was 0, and the
    /// crease's distance off the tilted cylinder, about `|h| t`, went uncounted), and not
    /// past it by more than the rounding allowance. Its four arcs lie on the tilted
    /// cylinder within that tilt and within the target of the torus.
    #[test]
    fn a_cylinder_tilted_under_root_epsilon_has_its_tilt_charged() {
        use crate::geom::axis2_placement::Axis2Placement;
        use crate::surface::cone::Cone;
        let k = Kernel::default();
        let torus = planar_torus(&k);
        let eps = 5e-10;
        let (origin, radius) = (Point3::new(-2.0, -1.0, -1.0), 2.0);
        let place =
            Axis2Placement::new(origin, Vec3::new(0.0, 0.0, 1.0), Vec3::new(1.0, -eps, 0.0));
        let wall = Surface::from(Cone::create_canonical_cylinder(&k, &place, radius).unwrap());
        let zhat = Vec3::new(eps, 1.0, 0.0).unitize().unwrap();
        // the exact bound at t = atan(eps): sin t = eps / sqrt(1 + eps^2), cos t its twin
        let (sin_t, cos_t) = (
            eps / (1.0 + eps * eps).sqrt(),
            1.0 / (1.0 + eps * eps).sqrt(),
        );
        let exact = sin_t / cos_t + radius * sin_t * sin_t / (cos_t * (1.0 + cos_t));
        assert!(exact > 4.9e-10);
        let mut charged = 0.0_f64;
        for sign in [1.0, -1.0] {
            let frame = TorusFrame::new(
                Point3::new(1.0, -1.0, -1.0),
                Vec3::new(0.0, sign, 0.0),
                Vec3::new(1.0, 0.0, 0.0),
                Radii { r1: 1.0, r2: 1.0 },
            )
            .unwrap();
            let (pieces, _, tilt) = face_pieces(&frame, &wall, 1e-9).unwrap();
            assert_eq!(pieces.len(), 2);
            assert!(tilt >= exact, "{tilt} under {exact}");
            assert!(tilt <= exact * (1.0 + 1e-12) + 1e-14, "{tilt} past {exact}");
            charged = charged.max(tilt);
        }
        let target = 1e-8;
        let curves = torus_creases(&k, &torus, &wall, 1e-9, target)
            .unwrap()
            .unwrap();
        assert_eq!(curves.len(), 4);
        for c in &curves {
            let ivl = c.natural_interval();
            for i in 0..=64 {
                let p = c
                    .evaluate_point(&k, ivl.evaluate(f64::from(i) / 64.0))
                    .unwrap();
                let v = p - origin;
                let off_axis = (v - zhat * v.dot(zhat)).length();
                let off_wall = (off_axis - radius).abs();
                assert!(off_wall <= charged + 1e-12, "{p:?} {off_wall}");
                assert!(off_torus(p) <= target, "{p:?} {}", off_torus(p));
            }
        }
    }

    /// A wall just clear of the round's circle, past the touching tolerance (x = -2 tol, so
    /// `rho = r1 + 2 tol` at its nearest point), is a plain segment whose crease's height
    /// `sqrt(rho^2 - r1^2) ...` is steep (its second derivative about `tol^-1/2`) at its
    /// middle: the fit is not certified within the halvings, and that is `None` (the general
    /// intersection stands), not an error.
    #[test]
    fn a_wall_just_clear_of_the_round_is_left_to_the_general_intersection() {
        let k = Kernel::default();
        let torus = planar_torus(&k);
        let tol = 1e-9;
        let got = torus_creases(&k, &torus, &wall_at(-2.0 * tol), tol, 1e-10).unwrap();
        assert!(got.is_none());
    }

    #[test]
    fn torus_creases_on_the_planar_wall_are_certified_and_closed_form() {
        let k = Kernel::default();
        let torus = planar_torus(&k);
        let wall = wall_at(0.0);
        let target = 1e-10;
        let curves = torus_creases(&k, &torus, &wall, 1e-9, target)
            .unwrap()
            .unwrap();
        assert_eq!(curves.len(), 4);
        for c in &curves {
            let ivl = c.natural_interval();
            for i in 0..=16 {
                let p = c
                    .evaluate_point(&k, ivl.evaluate(f64::from(i) / 16.0))
                    .unwrap();
                assert!(p.x.abs() < 1e-12, "{p:?}");
                // about the axis: rho, and the height off the centre plane y = -1
                let (dx, dz, h) = (p.x - 1.0, p.z + 1.0, p.y + 1.0);
                let rho = (dx * dx + dz * dz).sqrt();
                let off = (det::powi(rho - 2.0, 2) + h * h).sqrt() - 1.0;
                assert!(off.abs() <= target + 1e-12, "{p:?} {off}");
                // the crease's closed form: sin t = (1 - x) / rho = 1 / rho at x = 0, and
                // cos p = 2 - rho
                let sin_t = (1.0 - p.x) / rho;
                assert!((sin_t * (2.0 - (2.0 - rho)) - 1.0).abs() < 1e-12);
            }
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
