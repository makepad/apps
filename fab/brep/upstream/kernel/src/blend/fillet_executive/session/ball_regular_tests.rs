
    use super::*;

    #[test]
    fn solve4_solves_and_flags_singular() {
        let a = [
            [2.0, 0.0, 0.0, 1.0],
            [0.0, 3.0, 0.0, 0.0],
            [0.0, 0.0, 4.0, 0.0],
            [1.0, 0.0, 0.0, 5.0],
        ];
        let x = solve4(&a, &[3.0, 3.0, 4.0, 6.0]).unwrap();
        for v in x {
            assert!((v - 1.0).abs() < 1e-14);
        }
        let s = [
            [1.0, 2.0, 0.0, 0.0],
            [2.0, 4.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
            [0.0, 0.0, 0.0, 1.0],
        ];
        assert!(solve4(&s, &[1.0; 4]).is_none());
    }

    /// The wall of the cylinder of `radius` about `(cx, cy)`, 15 tall along z, its circle
    /// starting at `seam_deg` (a swept arc, as SolidCraft's cylinders), with its offset sign: the
    /// one that moves the wall away from its axis.
    fn wall(k: &mut Kernel, cx: f64, cy: f64, radius: f64, seam_deg: f64) -> (Surface, f64) {
        use crate::surface::surface::SurfaceKind;
        let circle = Curve::from(
            crate::primitive::api_curves::create_arc(
                Point3::new(cx, cy, 0.0),
                radius,
                seam_deg - 360.0,
                seam_deg,
            )
            .unwrap(),
        );
        let b = crate::sweep::api_brep::create_linear_sweep(
            k,
            &[Some(&circle)],
            Vec3::new(0.0, 0.0, 1.0),
            15.0,
            true,
        )
        .unwrap();
        // the wall's surface, on its own (not owned by the face)
        let mut surface = b
            .face_list()
            .iter()
            .find_map(|&f| {
                let s = crate::topology::face::p2::surface(&b, f).unwrap()?;
                matches!(s.kind(), SurfaceKind::Cone(_)).then(|| s.clone_for_evaluation().unwrap())
            })
            .unwrap();
        surface.set_owner(None);
        let domain = surface.natural_uv_domain_with_nurb(k).unwrap();
        let uv = domain.evaluate(0.5, 0.5);
        let p = surface.evaluate_point(k, uv).unwrap();
        let n = surface
            .evaluate_normal(k, uv, Side::Left, Side::Left)
            .unwrap();
        let outward = (p - Point3::new(cx, cy, p.z)).dot(n);
        (surface, if outward > 0.0 { 1.0 } else { -1.0 })
    }

    /// SolidCraft #17345's lobes (ø82 at (40, 0), ø60 at (-20, 15), each with its seam at 35.13
    /// deg about its axis): the R10 ball along their crossing near (8.036, 25.677) touches the
    /// ø60 wall at 41.16 deg about its axis, 6 deg past its seam, where the wall's domain ends.
    /// The ball's section there is found on the same closed surface across its seam, on either
    /// rail (the solve's own first surface, and the second the solver sets up), at the closed
    /// form's contacts: on each wall towards the ball's centre (10.115, 41.327), its distances
    /// 51 and 40 from the centres. Before, the solve stopped at the domain's end: its contact on
    /// the ø60 wall was the seam's point (4.536, 32.262), not the ball's.
    #[test]
    fn a_ball_section_past_a_closed_surface_s_seam_is_found_across_it() {
        use crate::blend::fillet_custom_solver::{
            ConstantRadiusAssistedFs, OffsetSurface as SolverOffset, SurfaceId,
        };
        use crate::surface::offset_surface::SS_UNKNOWN;
        let mut k = Kernel::default();
        let seam = 0.6131_f64.to_degrees();
        let r = 10.0;
        let lobes = [((-20.0, 15.0), 30.0), ((40.0, 0.0), 41.0)];
        // the crossing on the ball's side and the ball's centre, in closed form
        let cross = |(a, ra): ((f64, f64), f64), (b, rb): ((f64, f64), f64)| {
            let (dx, dy) = (b.0 - a.0, b.1 - a.1);
            let d = (dx * dx + dy * dy).sqrt();
            let along = (d * d + ra * ra - rb * rb) / (2.0 * d);
            let h = (ra * ra - along * along).sqrt();
            let (ux, uy) = (dx / d, dy / d);
            (a.0 + ux * along - uy * h, a.1 + uy * along + ux * h)
        };
        let p = cross(lobes[0], lobes[1]);
        assert!(
            (p.0 - 8.03584).abs() < 1e-4 && (p.1 - 25.67669).abs() < 1e-4,
            "{p:?}"
        );
        let centre = cross((lobes[0].0, lobes[0].1 + r), (lobes[1].0, lobes[1].1 + r));
        assert!((centre.0 - 10.115).abs() < 1e-3 && (centre.1 - 41.327).abs() < 1e-3);
        let contact = |((cx, cy), radius): ((f64, f64), f64)| {
            let (dx, dy) = (centre.0 - cx, centre.1 - cy);
            let l = (dx * dx + dy * dy).sqrt();
            Point3::new(cx + radius * dx / l, cy + radius * dy / l, 7.5)
        };
        // the premise: the ø60 contact lies past that wall's seam
        let small = contact(lobes[0]);
        let angle = det::atan2(small.y - 15.0, small.x + 20.0).to_degrees();
        assert!(angle > seam + 5.0 && angle < seam + 7.0, "{angle}");
        let edge = Curve::from(
            crate::primitive::api_curves::create_line_segment(
                Point3::new(p.0, p.1, 0.0),
                Point3::new(p.0, p.1, 15.0),
            )
            .unwrap(),
        );
        let walls = lobes.map(|((cx, cy), radius)| wall(&mut k, cx, cy, radius, seam));
        for first in [0, 1] {
            let order = [first, 1 - first];
            let mut surfaces = Vec::new();
            let mut signs = [0.0; 2];
            for (rail, &lobe) in order.iter().enumerate() {
                let (surface, sign) = &walls[lobe];
                let mut s = SolverOffset::new(
                    &k,
                    sign * r,
                    surface.clone_for_evaluation().unwrap(),
                    SurfaceId::Free(rail as u32),
                    SS_UNKNOWN,
                )
                .unwrap();
                s.set_allow_extension(true);
                surfaces.push(Some(s));
                signs[rail] = *sign;
            }
            let s1 = surfaces.pop().unwrap();
            let s0 = surfaces.pop().unwrap();
            let fs = ConstantRadiusAssistedFs::from_parts(
                1e-6,
                30.0_f64.to_radians(),
                2.0_f64.to_radians(),
                [r, r],
                [s0, s1],
                signs,
                [None, None],
            );
            let mut solver = SolverObject::ConstantRadius(Box::new(fs));
            let mut target = crate::sweep::api_brep::create_linear_sweep(
                &mut k,
                &[Some(&edge)],
                Vec3::new(1.0, 0.0, 0.0),
                1.0,
                false,
            )
            .unwrap();
            let t = edge.natural_interval().evaluate(0.5);
            let section = ball_section_at(
                &k,
                &mut target,
                &mut solver,
                &edge,
                t,
                None,
                SeamDomain::Wrapped,
            )
            .unwrap()
            .unwrap_or_else(|| {
                panic!(
                    "ø60 on rail {}: no section",
                    order.iter().position(|&l| l == 0).unwrap()
                )
            });
            assert!(
                ops_of(&mut solver).solver().seam_domain == SeamDomain::Extended,
                "the flag is restored"
            );
            for (rail, &lobe) in order.iter().enumerate() {
                let uv = section.uv_pos(if rail == 0 {
                    SrfIndex::First
                } else {
                    SrfIndex::Second
                });
                let got = walls[lobe].0.evaluate_point(&k, uv).unwrap();
                let want = contact(lobes[lobe]);
                assert!(
                    got.distance(want) < 1e-6,
                    "first {first} rail {rail}: {got:?} vs {want:?}"
                );
            }
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
