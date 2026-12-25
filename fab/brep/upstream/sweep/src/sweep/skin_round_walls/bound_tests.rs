
    use super::*;

    /// The patch of a cylinder of radius `r` about Z: a rational quadratic quarter arc in u
    /// from angle 0 to 90 degrees, raised linearly in v from 0 to `height`, its v knots
    /// `v_knots` (degree 1, clamped) and its rows (one per v control point) pushed `push[j]`
    /// out from the axis.
    fn quarter_wall(r: f64, height: f64, v_knots: &[f64], push: &[f64]) -> Nurbs {
        let w = std::f64::consts::FRAC_1_SQRT_2;
        let nv = push.len();
        let mut pw = Vec::new();
        for (i, (px, py, wi)) in [(1.0, 0.0, 1.0), (1.0, 1.0, w), (0.0, 1.0, 1.0)]
            .into_iter()
            .enumerate()
        {
            let _ = i;
            for (j, &out) in push.iter().enumerate() {
                let t = (j as f64) / ((nv - 1) as f64);
                let rr = r + out;
                pw.extend_from_slice(&[px * rr * wi, py * rr * wi, t * height * wi, wi]);
            }
        }
        Nurbs {
            p: 2,
            q: 1,
            nu: 3,
            nv,
            u: vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            v: v_knots.to_vec(),
            pw,
        }
    }

    fn about_z(r: f64) -> Cylinder {
        Cylinder {
            origin: Point3::new(0.0, 0.0, 0.0),
            axis: Vec3::new(0.0, 0.0, 1.0),
            radius: r,
        }
    }

    /// Bézier extraction keeps the surface: a B-spline of two v spans gives two patches
    /// whose corner points are the net's.
    #[test]
    fn a_net_is_cut_into_its_patches() {
        let n = quarter_wall(8.0, 10.0, &[0.0, 0.0, 0.5, 1.0, 1.0], &[0.0, 0.0, 0.0]);
        let patches = surface_patches(&n).expect("patches");
        assert_eq!(patches.len(), 2);
        let [x, _, z, w] = &patches[1];
        // the second patch starts at the middle row: (8, 0, 5), weight 1
        assert!((x.at(0, 0).mid() - 8.0).abs() < 1e-12 && (w.at(0, 0).mid() - 1.0).abs() < 1e-12);
        assert!((z.at(0, 0).mid() - 5.0).abs() < 1e-12);
    }

    /// An exact cylinder wall is within any positive bound; a wall half a unit out is not
    /// within a tenth.
    #[test]
    fn an_exact_wall_is_within_and_an_offset_one_is_not() {
        let n = quarter_wall(8.0, 10.0, &[0.0, 0.0, 0.5, 1.0, 1.0], &[0.0, 0.0, 0.0]);
        let mut budget = PIECE_BUDGET;
        for p in surface_patches(&n).expect("patches") {
            assert!(within(&p, &about_z(8.0), 1e-9, &mut budget));
            assert!(!within(&p, &about_z(8.5), 0.1, &mut budget));
            let h = heights(&p, &about_z(8.0));
            assert!(h.lo >= -1e-12 && h.hi <= 10.0 + 1e-12, "{h:?}");
        }
    }

    /// A bump of 0.01 on a knot span of width 1e-4 in the middle of the wall's height: every
    /// point of a sampling grid of any modest size misses it, the enclosure does not.
    #[test]
    fn a_narrow_bump_between_samples_is_not_within() {
        let v = [0.0, 0.0, 0.5, 0.50005, 0.5001, 1.0, 1.0];
        let n = quarter_wall(8.0, 10.0, &v, &[0.0, 0.0, 0.01, 0.0, 0.0]);
        let mut budget = PIECE_BUDGET;
        let proved = surface_patches(&n)
            .expect("patches")
            .iter()
            .all(|p| within(p, &about_z(8.0), 1e-3, &mut budget));
        assert!(!proved, "the bump strays 0.01 from the cylinder");
    }

    /// The quarter wall from 0 to 90 degrees is clear of the half-plane at 180 and at 225
    /// degrees, not of the one at 45.
    #[test]
    fn a_wall_is_clear_of_a_seam_outside_it() {
        let n = quarter_wall(8.0, 10.0, &[0.0, 0.0, 1.0, 1.0], &[0.0, 0.0]);
        let o = Point3::new(0.0, 0.0, 0.0);
        let z = Vec3::new(0.0, 0.0, 1.0);
        let seam = |deg: f64| {
            let (s, c) = crate::math::det::sin_cos(deg.to_radians());
            let x = Vec3::new(c, s, 0.0);
            (x, z.cross(x))
        };
        let patches = surface_patches(&n).expect("patches");
        for (deg, clear) in [(180.0, true), (225.0, true), (45.0, false)] {
            let (x, y) = seam(deg);
            let mut budget = PIECE_BUDGET;
            assert_eq!(
                patches.iter().all(|p| clear_of(p, o, x, y, &mut budget)),
                clear,
                "{deg}"
            );
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
