
    use super::*;

    fn v(x: f64, y: f64, z: f64) -> Vec3 {
        Vec3::new(x, y, z)
    }

    /// A small deterministic generator for the vectors below (no seed from outside).
    fn lcg(state: &mut u64) -> f64 {
        *state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        // the top 53 bits, in [-1, 1)
        ((*state >> 11) as f64) / ((1u64 << 52) as f64) - 1.0
    }

    #[test]
    fn region_angles_are_the_tangents_along_the_basis() {
        // the formula Clearance rests on: in a region box, x = atan(-x2 / x0) and
        // y = atan(x1 / x0), with x_i = v . basis[i]
        let mut b = PolarBox::new();
        for w in [
            v(0.0, 0.0, 1.0),
            v(0.3, 0.0, 1.0),
            v(0.0, 0.4, 1.0),
            v(-0.2, -0.3, 1.0),
        ] {
            b.add_vector(w, None);
        }
        assert_eq!(b.state(), PolarBoxState::Region);
        let [b0, b1, b2] = *b.basis();
        let mut s = 7;
        for _ in 0..1000 {
            let w = v(lcg(&mut s), lcg(&mut s), 1.5 + lcg(&mut s));
            let (x0, x1, x2) = (b0.dot(w), b1.dot(w), b2.dot(w));
            let p = b.compute_polar_coord(w).unwrap_or(Vec2::UNDEF);
            assert!((p.x - det::atan(-x2 / x0)).abs() < 1e-7, "{w:?} {p:?}");
            assert!((p.y - det::atan(x1 / x0)).abs() < 1e-7, "{w:?} {p:?}");
        }
    }

    #[test]
    fn add_vector_memo_grows_the_box_add_vector_grows_bit_for_bit() {
        // boxes grown both ways from the same vectors stay the same to the bit after
        // every vector: wide and thin spreads, an arc that stays one, vectors behind the
        // basis (unbounded), tiny and zero vectors, with and without a basis hint
        let mut s = 11;
        let mut held = 0usize;
        for case in 0..400 {
            let spread = [1e-9, 1e-7, 1e-4, 0.05, 0.5, 2.0][case % 6];
            let thin = case % 5 == 0;
            let hint = (case % 3 == 0).then(|| v(0.0, 1.0, 0.0));
            let centre = v(lcg(&mut s), lcg(&mut s), lcg(&mut s));
            let (mut plain, mut fast, mut memo) =
                (PolarBox::new(), PolarBox::new(), AddMemo::default());
            for i in 0..300 {
                let scale = [1.0, 1e3, 1e-6, 1e-12, 0.0][i % 5];
                let off = v(
                    lcg(&mut s),
                    if thin { 0.0 } else { lcg(&mut s) },
                    lcg(&mut s),
                );
                let w = (centre + off * spread) * scale;
                plain.add_vector(w, hint);
                let before = fast.bits();
                fast.add_vector_memo(w, hint, &mut memo);
                assert_eq!(plain.bits(), fast.bits(), "case {case} vector {i}: {w:?}");
                if fast.state() == PolarBoxState::Region && before == fast.bits() {
                    held += 1;
                }
            }
        }
        // the cases do reach regions that hold vectors
        assert!(held > 1000, "{held}");
    }

    #[test]
    fn clearance_needs_a_region_with_room() {
        let mut b = PolarBox::new();
        b.add_vector(v(0.0, 0.0, 1.0), None);
        assert!(Clearance::of(&b).is_none());
        for w in [v(0.3, 0.0, 1.0), v(0.0, 0.4, 1.0), v(-0.2, -0.3, 1.0)] {
            b.add_vector(w, None);
        }
        let c = Clearance::of(&b);
        assert!(c.is_some_and(|c| c.holds(&b, v(0.0, 0.0, 1.0))));
        // a vector on the domain's edge is left to add_vector
        assert!(c.is_some_and(|c| !c.holds(&b, v(0.3, 0.0, 1.0))));
        // behind the basis, and tiny: left to add_vector
        assert!(c.is_some_and(|c| !c.holds(&b, v(0.0, 0.0, -1.0))));
        assert!(c.is_some_and(|c| !c.holds(&b, v(0.0, 0.0, 1e-10))));
    }

    #[test]
    fn states_progress() {
        let mut b = PolarBox::new();
        assert_eq!(b.state(), PolarBoxState::Uninitialized);
        b.add_vector(v(0.0, 0.0, 0.0), None);
        assert_eq!(b.state(), PolarBoxState::Uninitialized);
        b.add_vector(v(0.0, 0.0, 2.0), None);
        assert_eq!(b.state(), PolarBoxState::SinglePoint);
        assert_eq!(b.basis()[0], v(0.0, 0.0, 1.0));
        b.add_vector(v(0.0, 0.0, 5.0), None);
        assert_eq!(b.state(), PolarBoxState::SinglePoint);
        b.add_vector(v(1.0, 0.0, 1.0), None);
        assert_eq!(b.state(), PolarBoxState::Arc);
        let d = b.domain();
        assert!((d.x_length() - PI / 4.0).abs() < 1e-12);
        b.add_vector(v(0.0, 1.0, 1.0), None);
        assert_eq!(b.state(), PolarBoxState::Region);
        assert!(b.polar_area() > 0.0);
        b.add_vector(v(0.0, 0.0, -1.0), None);
        assert_eq!(b.state(), PolarBoxState::Unbounded);
        assert_eq!(b.polar_area(), 4.0 * PI);
        assert!(b.compute_polar_coord(v(1.0, 0.0, 0.0)).is_err());
    }

    #[test]
    fn polar_coord_round_trip() {
        let mut b = PolarBox::from_vector(v(1.0, 1.0, 1.0));
        b.add_vector(v(1.0, 0.2, 0.9), None);
        b.add_vector(v(0.8, 1.1, 0.7), None);
        assert_eq!(b.state(), PolarBoxState::Region);
        for (a, c) in [(0.0, 0.0), (0.3, 0.7), (1.0, 1.0)] {
            let dir = b.evaluate_normalized(a, c);
            let p = b.compute_polar_coord(dir).unwrap_or(Vec2::UNDEF);
            let q = b.domain().evaluate(a, c);
            assert!((p.x - q.x).abs() < 1e-9 && (p.y - q.y).abs() < 1e-9);
        }
        assert_eq!(b.boundary_vectors().map(|v| v.len()).ok(), Some(4));
    }

    #[test]
    fn opposite_is_unbounded() {
        let mut b = PolarBox::from_vector(v(1.0, 0.0, 0.0));
        b.add_vector(v(-1.0, 0.0, 0.0), None);
        assert_eq!(b.state(), PolarBoxState::Unbounded);
        assert!(!b.are_disjoint(&PolarBox::from_vector(v(0.0, 1.0, 0.0))));
        assert!(b.has_perpendicular_to_vector(v(1.0, 0.0, 0.0)));
    }

    #[test]
    fn disjoint_points_and_cones() {
        let a = PolarBox::from_vector(v(1.0, 0.0, 0.0));
        let b = PolarBox::from_vector(v(0.0, 1.0, 0.0));
        assert!(a.are_disjoint(&b));
        assert!(!a.are_disjoint(&PolarBox::from_vector(v(-2.0, 0.0, 0.0))));
        assert!(a.is_disjoint_with_cone(v(0.0, 1.0, 0.0), 0.1));
        assert!(!a.is_disjoint_with_cone(v(1.0, 0.05, 0.0), 0.1));
        assert!(!a.is_perpendicular_disjoint_with_cone(v(0.0, 1.0, 0.0), 0.1));
    }

    #[test]
    fn cross_and_union() {
        let mut du = PolarBox::from_vector(v(1.0, 0.0, 0.0));
        du.add_vector(v(1.0, 0.1, 0.0), None);
        let dv = PolarBox::from_vector(v(0.0, 1.0, 0.0));
        let n = du.cross(&dv);
        assert!(n.state() >= PolarBoxState::SinglePoint);
        let nd = n.evaluate_normalized(0.5, 0.5);
        assert!(nd.z > 0.9);

        let u = du.union(&dv);
        assert!(u.is_ok());
        let unb = PolarBox::from_vector(v(1.0, 0.0, 0.0))
            .union(&PolarBox::from_vector(v(-1.0, 0.0, 0.0)))
            .map(|b| b.state());
        assert_eq!(unb.ok(), Some(PolarBoxState::Unbounded));

        let mut stale = PolarBox::from_vector(v(1.0, 0.0, 0.0));
        stale.reset();
        assert!(stale.union(&dv).is_ok());
        assert!(stale
            .union(&PolarBox::from_vector(v(1.0, 0.1, 0.0)))
            .is_err());

        let mut p = du;
        assert!(p
            .union_assign(&PolarBox::from_vector(v(1.0, 0.0, 0.2)))
            .is_ok());
        assert_eq!(p.state(), PolarBoxState::Arc);
        assert!(p.domain().x_length() > 0.0);
    }

    #[test]
    fn expand_absolute_unbounds() {
        let mut b = PolarBox::from_vector(v(1.0, 0.0, 0.0));
        b.add_vector(v(1.0, 0.5, 0.0), None);
        assert_eq!(b.state(), PolarBoxState::Arc);
        b.expand_absolute(0.1);
        assert_eq!(b.state(), PolarBoxState::Arc);
        b.expand_absolute(3.0);
        assert_eq!(b.state(), PolarBoxState::Unbounded);
    }

    #[test]
    fn optional_basis() {
        let mut b = PolarBox::new();
        b.add_vector(v(1.0, 0.0, 1.0), Some(v(0.0, 0.0, 1.0)));
        assert_eq!(b.basis()[2], v(0.0, 0.0, 1.0));
        assert_eq!(b.state(), PolarBoxState::Arc);
        let mut c = PolarBox::new();
        c.assign(&b);
        assert_eq!(c, b);
        let mut d = PolarBox::new();
        d.add_vector(v(0.0, 0.0, 3.0), Some(v(0.0, 0.0, 1.0)));
        assert_eq!(d.state(), PolarBoxState::SinglePoint);
    }

    fn dir_from_polar(b0: Vec3, b1: Vec3, b2: Vec3, ax: f64, ay: f64) -> Vec3 {
        let (sa1, ca1) = det::sin_cos(ax);
        let (sa2, ca2) = det::sin_cos(ay);
        (ca1 * b0 - sa1 * b2 + sa2 * ca1 / ca2 * b1).unitize_or_z()
    }

    #[test]
    fn wr9_preset_basis_region_collapse_transposes_arc_domain() {
        let basis2 = v(0.0, 0.0, 1.0);
        let v0 = v(1.0, 0.0, 0.0);
        let v1 = v(det::cos(0.25_f64), det::sin(0.25_f64), 0.0);
        let v2 = v(det::cos(-0.15_f64), det::sin(-0.15_f64), 0.0);

        let mut b_fix = PolarBox::new();
        b_fix.add_vector(v0, Some(basis2));
        b_fix.add_vector(v1, None);
        b_fix.add_vector(v2, None);
        assert_eq!(b_fix.state(), PolarBoxState::Arc);
        assert_eq!(
            *b_fix.basis(),
            [v(1.0, 0.0, 0.0), v(0.0, 0.0, 1.0), v(0.0, -1.0, 0.0)]
        );
        assert!((b_fix.domain().min().x - (-0.15)).abs() < 1e-14);
        assert!((b_fix.domain().max().x - 0.25).abs() < 1e-14);
        assert!(b_fix.domain().y_length().abs() < 1e-14);
        assert!((b_fix.evaluate_normalized(0.0, 0.0) - v2).length() < 1e-12);
        assert!((b_fix.evaluate_normalized(1.0, 1.0) - v1).length() < 1e-12);
        let corners = b_fix.boundary_vectors().unwrap();
        assert_eq!(corners.len(), 2);
        assert!((corners[0] - v2).length() < 1e-12);
        assert!((corners[1] - v1).length() < 1e-12);

        for w in [v0, v1, v2] {
            let pc = b_fix.compute_polar_coord(w).unwrap();
            assert!(b_fix.domain().contains_point(pc, 1e-12));
            let norm = b_fix.domain().inversion(pc, EFF_ZERO).unwrap();
            let recon = b_fix.evaluate_normalized(norm.x, norm.y);
            assert!((recon - w).length() < 1e-12);
            assert!(!b_fix.is_disjoint_with_cone(w, 1e-12));
        }
    }

    #[test]
    fn wr9_nonzero_subthreshold_x_span_negates_into_y_bounds() {
        let (b0, b1, b2) = (v(1.0, 0.0, 0.0), v(0.0, 1.0, 0.0), v(0.0, 0.0, 1.0));
        let v0 = b0;
        let v_a = dir_from_polar(b0, b1, b2, 2.0e-5, 0.35);
        let v_b = dir_from_polar(b0, b1, b2, 1.0e-5, -0.20);

        let mut b_fix = PolarBox::new();
        b_fix.add_vector(v0, Some(b2));
        b_fix.add_vector(v_a, None);
        b_fix.add_vector(v_b, None);
        assert_eq!(b_fix.state(), PolarBoxState::Region);

        // Shrink `x` from `[0, 2e-5]` to `[9.8e-6, 1.02e-5]` (`x_length = 4e-7 < EFF_ZERO_SQRT`,
        // while staying above `projected_angle`'s `dot > 1 - EFF_ZERO` zero-clamp at ~1.41e-6),
        // then add a vector inside that narrow strip to trigger `Region -> Arc` collapse.
        b_fix.expand_absolute(-9.8e-6);
        let lo_before = b_fix.domain().min();
        let hi_before = b_fix.domain().max();
        assert!((lo_before.x - 9.8e-6).abs() < 1e-9);
        assert!((hi_before.x - 1.02e-5).abs() < 1e-9);
        assert!(b_fix.domain().x_length() < EFF_ZERO_SQRT);

        let v_mid = dir_from_polar(b0, b1, b2, 1.0e-5, 0.10);
        b_fix.add_vector(v_mid, None);
        assert_eq!(b_fix.state(), PolarBoxState::Arc);

        // Under `(b1, b2) -> (b2, -b1)`, `(u, v)` maps to `(v, -u)`, so
        // `[lo_x, hi_x] × [lo_y, hi_y]` becomes `[lo_y, hi_y] × [-hi_x, -lo_x]`.
        assert!((b_fix.domain().min().x - lo_before.y).abs() < 1e-12);
        assert!((b_fix.domain().max().x - hi_before.y).abs() < 1e-12);
        assert!((b_fix.domain().min().y - (-hi_before.x)).abs() < 1e-12);
        assert!((b_fix.domain().max().y - (-lo_before.x)).abs() < 1e-12);

        let pc_mid = b_fix.compute_polar_coord(v_mid).unwrap();
        assert!(b_fix.domain().contains_point(pc_mid, 1e-9));
        assert!(!b_fix.is_disjoint_with_cone(v_mid, 1e-9));

        // Promoting the collapsed arc back to a region preserves containment of both
        // `v_mid` and the newly added out-of-plane vector.
        let [nb0, nb1, nb2] = *b_fix.basis();
        let v_c = dir_from_polar(nb0, nb1, nb2, 0.10, 0.12);
        b_fix.add_vector(v_c, None);
        assert_eq!(b_fix.state(), PolarBoxState::Region);
        for w in [v_mid, v_c] {
            let pc = b_fix.compute_polar_coord(w).unwrap();
            assert!(b_fix.domain().contains_point(pc, 1e-9));
            let norm = b_fix.domain().inversion(pc, EFF_ZERO).unwrap();
            let recon = b_fix.evaluate_normalized(norm.x, norm.y);
            assert!((recon - w).length() < 1e-9);
        }
    }

    #[test]
    fn wr9_single_point_arc_region_collapse() {
        let v0 = v(1.0, 0.0, 0.0);
        let v1 = v(1.0, 0.0, 4.0e-7).unitize_or_z();
        let v2 = v(det::cos(0.30_f64), det::sin(0.30_f64), 0.0);
        let v3 = v(det::cos(-0.18_f64), det::sin(-0.18_f64), 0.0);

        let mut b_k_on = PolarBox::new();
        for w in [v0, v1, v2, v3] {
            b_k_on.add_vector(w, None);
        }

        assert_eq!(b_k_on.state(), PolarBoxState::Arc);
        assert!((b_k_on.domain().x_length() - 0.48).abs() < 1e-12);
        assert!(b_k_on.domain().y_length() < EFF_ZERO_SQRT);

        for w in [v0, v1, v2, v3] {
            let pc = b_k_on.compute_polar_coord(w).unwrap();
            assert!(b_k_on.domain().contains_point(pc, 1e-13));
        }
        for w in [v0, v2, v3] {
            let pc = b_k_on.compute_polar_coord(w).unwrap();
            let norm = b_k_on.domain().inversion(pc, EFF_ZERO).unwrap();
            let recon = b_k_on.evaluate_normalized(norm.x, norm.y);
            assert!((recon - w).length() < 1e-12);
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
