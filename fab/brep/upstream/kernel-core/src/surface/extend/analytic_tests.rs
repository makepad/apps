
    #![allow(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::indexing_slicing
    )]

    use super::*;
    use crate::surface::cone::p1::Cone;

    /// The limit `certify_iso` holds point `j` of a parallel of `form` across `side` to, for
    /// a net of degree 1 across with one span (both rows the stencil, one de Boor level),
    /// the axis's origin at 0, written out from the count in `certify_iso`'s docs so a change
    /// to the count fails here: `(γ_18 A_j + γ_19 A_0 |w_j| / (|w_0| - γ_12 W_0)) (1 + γ_16)`,
    /// `A = 1.75 H + |height| W`.
    fn limit(form: &BSplineSurface, side: BoxSide, j: usize, height: f64) -> f64 {
        let net = form.gw_nurb().unwrap();
        let w = |c: &CPoint| if c.w == NOW { 1.0 } else { c.w };
        // (H, W) over the points whose index along the iso is `i`: the whole stencil
        let stencil = |i: usize| {
            let mut hw = (0.0_f64, 0.0_f64);
            for (a, row) in net.cpts().iter().enumerate() {
                for (b, c) in row.iter().enumerate() {
                    if (if side.is_u() { a } else { b }) == i {
                        hw.0 = hw.0.max(c.x.abs()).max(c.y.abs()).max(c.z.abs());
                        hw.1 = hw.1.max(w(c).abs());
                    }
                }
            }
            hw
        };
        let (hj, wwj) = stencil(j);
        let (h0, ww0) = stencil(0);
        let a = |h: f64, ww: f64| 1.75 * h + height.abs() * ww;
        // both rows share their weights here, so the iso's weight is the stencil's
        (gamma(18) * a(hj, wwj) + gamma(19) * a(h0, ww0) * wwj / (ww0 - gamma(12) * ww0))
            * (1.0 + gamma(16))
    }

    /// A cylinder of radius 1 about z, 60 degrees round, 1000 long: rows far larger than
    /// the turn's own points, so a limit taken at the rows' size would be about 1000 times
    /// the one at the iso's.
    fn long_cylinder() -> BSplineSurface {
        cylinder(60.0)
    }

    /// The cylinder of radius 1 about z, 1000 long, `turn` degrees round.
    fn cylinder(turn: f64) -> BSplineSurface {
        let k = Kernel::default();
        let s = Surface::from(Cone::new_cylinder_bounded(
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            1.0,
            0.0,
            turn,
            1000.0,
            false,
            false,
            false,
        ));
        crate::blend::fillet_section::station::as_b_spline(&k, &s)
            .unwrap()
            .unwrap()
            .into_owned()
    }

    /// The net with every control point of index `i` along the iso across `side` moved
    /// `delta` along the axis (its homogeneous `delta w`): the iso's point `i` moves by
    /// `delta`, the rest stay.
    fn moved(form: &BSplineSurface, side: BoxSide, i: usize, delta: f64) -> BSplineSurface {
        let net = form.gw_nurb().unwrap();
        let mut cpts = net.cpts();
        for (a, row) in cpts.iter_mut().enumerate() {
            for (b, c) in row.iter_mut().enumerate() {
                let along = if side.is_u() { a } else { b };
                if along == i {
                    let w = if c.w == NOW { 1.0 } else { c.w };
                    c.z += delta * w;
                }
            }
        }
        let (p, q) = net.degrees();
        BSplineSurface::from_gw_nurb(
            &Net::new(cpts, p, q, net.u_knots().to_vec(), net.v_knots().to_vec()).unwrap(),
        )
    }

    /// `certify_iso` refuses a parallel whose control point is off its plane by a fifth past
    /// the counted limit and passes one off by a fifth within it (#15039). The margin is the
    /// test's own rounding: the offset is computed at the size the limit bounds, so it is
    /// known only to a few of the limit's ulps-of-size, not to one ulp. The limit is at the
    /// stencil's size: both rows, 0 and 1000 along the axis, for the parallel at 500.
    #[test]
    fn the_turn_certificate_holds_the_iso_to_its_counted_rounding() {
        let form = long_cylinder();
        let frame = Frame {
            origin: Vec3::new(0.0, 0.0, 0.0),
            axis: Vec3::new(0.0, 0.0, 1.0),
            apex: None,
            size: 1.0,
            quarter: 0.0,
            tube_left: 0.0,
        };
        let dom = knot_box(&form).unwrap();
        let mut tested = 0;
        for side in BoxSide::ALL {
            let middle = side.point(&dom, 0.5);
            let (t, dir) = if side.is_u() {
                (middle.y, Direction::U)
            } else {
                (middle.x, Direction::V)
            };
            let iso = extract_iso_crv(form.gw_nurb().unwrap(), t, dir).unwrap();
            let pts = iso.cpts();
            // the parallel: every point at one height (the other side's iso is a ruling)
            let z = |c: &CPoint| c.z / if c.w == NOW { 1.0 } else { c.w };
            if pts.len() < 3 || pts.iter().any(|c| (z(c) - z(&pts[0])).abs() > 1e-9) {
                continue;
            }
            assert!(certify_iso(&form, side, middle, &frame, Iso::Parallel).is_ok());
            let lim = limit(&form, side, 1, z(&pts[0]));
            // the stencil's size, the rows at 0 and 1000, not the point's at 500
            assert!(lim > 1000.0 * 1.75 * gamma(18), "{side:?}: {lim:e}");
            let w1 = if pts[1].w == NOW { 1.0 } else { pts[1].w };
            let over = moved(&form, side, 1, 1.2 * lim / w1);
            assert!(
                certify_iso(&over, side, middle, &frame, Iso::Parallel).is_err(),
                "{side:?}: 1.2 times the limit passes"
            );
            let under = moved(&form, side, 1, 0.8 * lim / w1);
            assert!(
                certify_iso(&under, side, middle, &frame, Iso::Parallel).is_ok(),
                "{side:?}: 0.8 times the limit is refused"
            );
            tested += 1;
        }
        assert!(tested > 0, "no side's iso is the parallel");
    }

    /// `certify_iso` holds the span past the joint to the parallel's plane, and not the
    /// source's own spans before it: a cylinder of three arcs, one control point of a parallel
    /// moved ten times the limit along the axis, is refused where the point is one of the last
    /// arc's three at the side asked, and taken where it is one before them. A chamfer's cone
    /// read off its net is off its label by that much, and was refused an extension.
    #[test]
    fn the_turn_certificate_leaves_the_source_before_the_joint() {
        let form = cylinder(200.0);
        let frame = Frame {
            origin: Vec3::new(0.0, 0.0, 0.0),
            axis: Vec3::new(0.0, 0.0, 1.0),
            apex: None,
            size: 1.0,
            quarter: 0.0,
            tube_left: 0.0,
        };
        let dom = knot_box(&form).unwrap();
        let mut tested = 0;
        for side in BoxSide::ALL {
            let middle = side.point(&dom, 0.5);
            let (t, dir) = if side.is_u() {
                (middle.y, Direction::U)
            } else {
                (middle.x, Direction::V)
            };
            let n = extract_iso_crv(form.gw_nurb().unwrap(), t, dir)
                .unwrap()
                .cpts()
                .len();
            // the parallel: three arcs of three points sharing their ends (the other side's
            // iso is a ruling)
            if n != 7 {
                continue;
            }
            assert!(certify_iso(&form, side, middle, &frame, Iso::Parallel).is_ok());
            for i in 0..n {
                let bent = moved(&form, side, i, 10.0 * limit(&form, side, i, 500.0));
                let past = if side.is_high() { i + 3 >= n } else { i < 3 };
                assert_eq!(
                    certify_iso(&bent, side, middle, &frame, Iso::Parallel).is_err(),
                    past,
                    "{side:?}, point {i}"
                );
            }
            tested += 1;
        }
        assert_eq!(tested, 2, "the two sides round the axis");
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
