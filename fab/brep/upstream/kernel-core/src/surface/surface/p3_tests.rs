
    use super::*;

    #[test]
    fn issue_2009_unevaluable_tight_box_corners_are_passed_on() {
        // tangency-labs/smlib 21dcf69 (CalculateTightBoundingBox: SER on the corner
        // evaluations of a 2x2 B-spline). Upstream boxes the unset points.
        let s = Surface::from(crate::nurbs::b_spline_surface::BSplineSurface::default());
        let dom = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
        let k = Kernel::default();
        assert!(s.calculate_tight_bounding_box(&k, &dom).is_err());
    }

    use crate::curve::curve::Curve;
    use crate::curve::line::Line;
    use crate::nurbs::b_spline_curve::BSplineCurve as Bsc;
    use crate::surface::surf_of_revolution::p1::gen_base;
    use crate::surface::surf_of_revolution::SurfOfRevolution;

    /// The temporary out-of-bounds change sets only the surface's own flag member: a
    /// surface of revolution's generator keeps its flag (upstream
    /// `SmTemporaryChangeValue` never calls the virtual `SetOutOfBoundsEnabled`).
    #[test]
    fn out_of_bounds_change_leaves_the_generator_flag() {
        let k = Kernel::default();
        let mut l = Line::from_points(Vec3::new(0.0, 1.0, 0.0), Vec3::new(0.0, 1.0, 2.0), 3);
        l.make_nurb().unwrap();
        let mut rev =
            SurfOfRevolution::create_canonical(&k, Curve::from(l), Vec3::ZERO, Vec3::Z, false)
                .unwrap();
        rev.set_out_of_bounds_enabled(false);
        let gen_flag = |s: &Surface| match s.kind() {
            SurfaceKind::Cone(r) => r
                .rev()
                .gen_curve()
                .and_then(|g| gen_base(g).ok())
                .map(Bsc::is_out_of_bounds_enabled),
            SurfaceKind::SurfOfRevolution(r) => r
                .gen_curve()
                .and_then(|g| gen_base(g).ok())
                .map(Bsc::is_out_of_bounds_enabled),
            _ => None,
        };
        let mut s = Surface::from(rev);
        assert_eq!(out_of_bounds_enabled(&s), Some(false));
        assert_eq!(gen_flag(&s), Some(false));
        let copy = out_of_bounds_copy(&s).unwrap().unwrap();
        assert_eq!(out_of_bounds_enabled(&copy), Some(true));
        assert_eq!(gen_flag(&copy), Some(false));
        set_out_of_bounds_enabled(&mut s, true);
        set_out_of_bounds_enabled(&mut s, false);
        assert_eq!(gen_flag(&s), Some(false));
    }

    /// A B-spline surface covers past its natural domain by continuing its end spans, and
    /// that continuation need not be one sheet. This one's u derivative vanishes at
    /// `u = 1.5` and turns back; `other` is a coincident plane that needs that
    /// continuation. Returns the cover and the surface's u domain end after it.
    fn issue_434_cover_across_a_fold(k: &Kernel) -> Result<(CoverCoincident, f64)> {
        use crate::nurbs::b_spline_surface::p1::BSplineSurface as Bss;
        use crate::nurbs::math::CPoint;
        use crate::nurbs::srf_basic::Surface as NlSurface;

        // u: the cubic Bezier through x = 0, 1, 2, 23/9 (its x derivative is zero at
        // u = 1.5: 0.25 - 1.5 + 2.25 * 5/9); v: straight in y. The sheet is z = 0 and the
        // natural u domain is [0, 1], so only the continuation past u = 1 folds.
        let xs = [0.0, 1.0, 2.0, 2.0 + 5.0 / 9.0];
        let net = xs
            .iter()
            .map(|x| {
                vec![
                    CPoint::from_point(Vec3::new(*x, 0.0, 0.0)),
                    CPoint::from_point(Vec3::new(*x, 1.0, 0.0)),
                ]
            })
            .collect();
        let nl = NlSurface::new(
            net,
            3,
            1,
            vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0],
            vec![0.0, 0.0, 1.0, 1.0],
        )?;
        let mut this = Surface::from(Bss::from_nurb(nl, false));
        // The coincident plane patch from x = 0 to x = 3 (u = 1.5 on the surface above).
        let net = vec![
            vec![
                CPoint::from_point(Vec3::new(0.0, 0.0, 0.0)),
                CPoint::from_point(Vec3::new(0.0, 1.0, 0.0)),
            ],
            vec![
                CPoint::from_point(Vec3::new(3.0, 0.0, 0.0)),
                CPoint::from_point(Vec3::new(3.0, 1.0, 0.0)),
            ],
        ];
        let other = Surface::from(Bss::from_nurb(
            NlSurface::new(
                net,
                1,
                1,
                vec![0.0, 0.0, 1.0, 1.0],
                vec![0.0, 0.0, 1.0, 1.0],
            )?,
            false,
        ));

        let covered = this.cover_coincident_surface_deferring_trims(k, &other, 1.0e-6, None)?;
        Ok((covered, this.step_uv_domain().u_interval().max()))
    }

    /// The flat sheet is planar to `SM_EFF_ZERO` (`IsPlanar` tests the unpadded pseudo
    /// box, `SmSurface.cpp:22371` at `3fd5b95`), so `GetMaxAnalyticDomain` expands it
    /// relatively by 100 instead of by half a span per cubic direction. The search over
    /// that domain reaches the folded continuation, and the fold rule (WR-407, #434)
    /// refuses the cover, changing nothing: the sheet's x derivative is, in closed
    /// form, `x'(u) = 3 (1 - 4 u^2 / 9)` (the Bezier's derivative net `3 (1, 1, 5/9)`),
    /// zero at `u = 1.5` only, and the two samples the rule reports straddle it with
    /// the unit normals turned back. (Before #17856 the search failed first, at a pole
    /// inversion answer 0.487 from its test point while the guess was within 1e-10:
    /// [`issue_434_the_inversion_answer_behind_the_old_search_failure_was_not_the_closest_point`].)
    /// At `c9c5979` the padded box was not planar; the domain ended at the fold
    /// (u = 1.5) and the fold rule refused the cover too.
    #[test]
    fn issue_434_default_refuses_the_fold_of_a_planar_sheet() -> Result<()> {
        let k = Kernel::default();
        let (covered, u_max) = issue_434_cover_across_a_fold(&k)?;
        assert!(
            !covered.success,
            "the planar sheet's cover across the fold fails: {covered:?}"
        );
        // The fold rule refused the cover at the closed-form fold: `x'` changes sign
        // between the two samples (each value far above its rounding, a few ulps of 3),
        // so u = 1.5, its only root, lies between them, and the normals are reversed.
        let x_prime = |u: f64| 3.0 * (1.0 - 4.0 * u * u / 9.0);
        assert_eq!(x_prime(1.5), 0.0);
        let Some(ContinuationFold::TurnsBack { uv, neighbour, dot }) = covered.fold else {
            panic!("the fold rule refuses the cover: {covered:?}");
        };
        assert!(dot < 0.0, "{dot}");
        assert!(
            (uv.x - 1.5) * (neighbour.x - 1.5) < 0.0,
            "{uv:?} {neighbour:?}"
        );
        assert!(
            x_prime(uv.x).min(x_prime(neighbour.x)) < -1e-12
                && x_prime(uv.x).max(x_prime(neighbour.x)) > 1e-12,
            "{uv:?} {neighbour:?}"
        );
        assert_eq!(u_max, 1.0);
        Ok(())
    }

    /// #17856: why `issue_434_default_refuses_the_fold_of_a_planar_sheet`'s search
    /// failed before the fold rule ran. Its pole inversion, for the test point
    /// `(3, 0, 0)` from a guess at `u = 1.4999983` (on the continuation, where the
    /// sheet's x is `3` to 1e-11), reported the iso curve `u = 0.975` found: by the
    /// sheet's Bezier x(u) (control x 0, 1, 2, 23/9) x(0.975) = 2.5130625, so that
    /// answer is 0.487 from the point (certified) while the guess is within 1e-10 of
    /// it. No answer proven farther than its guess is the closest point; the
    /// inversion now refuses it, the search finds its points, and the fold rule
    /// (`ContinuationFold::TurnsBack`) refuses the cover instead. The guess lies
    /// outside the `[0, 1]` u domain passed: the cover evaluates the sheet's
    /// continuation, and the evaluation's rounding is bounded there too (the basis
    /// grows by at most `(1 + 2 * 0.5)^3 = 8` at u = 1.5).
    #[test]
    fn issue_434_the_inversion_answer_behind_the_old_search_failure_was_not_the_closest_point(
    ) -> Result<()> {
        use crate::geom::certified;
        let k = Kernel::default();
        // the sheet of `issue_434_cover_across_a_fold`, evaluated past its domain as
        // the cover does
        let mut sheet = wr_407_bezier_sheet(&[
            &[[0.0, 0.0], [0.0, 1.0]],
            &[[1.0, 0.0], [1.0, 1.0]],
            &[[2.0, 0.0], [2.0, 1.0]],
            &[[2.0 + 5.0 / 9.0, 0.0], [2.0 + 5.0 / 9.0, 1.0]],
        ])?;
        set_out_of_bounds_enabled(&mut sheet, true);
        let test = Vec3::new(3.0, 0.0, 0.0);
        let guess = Point2::new(1.4999983138763073, 0.0);
        let domain = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
        // the old answer's point: closed form, and as evaluated
        let old = sheet.evaluate_point(&k, Point2::new(0.975, 0.0))?;
        let x = |u: f64| {
            let w = 1.0 - u;
            3.0 * w * w * u + 2.0 * 3.0 * w * u * u + (2.0 + 5.0 / 9.0) * u * u * u
        };
        assert!((old.x - x(0.975)).abs() < 1e-12 && (x(0.975) - 2.5130625).abs() < 1e-12);
        let guess_d = certified::distance(sheet.evaluate_point(&k, guess)?, test);
        assert!(guess_d.at_most(1e-10).is_yes(), "{guess_d:?}");
        let old_d = certified::distance(old, test);
        assert!(old_d.above(0.48).is_yes(), "{old_d:?}");
        // the inversion refuses that answer
        assert!(sheet
            .invert_point_near_singularity(&k, test, &domain, guess, 4e-12)
            .is_err());
        Ok(())
    }

    /// The Bezier surface over `[0, 1]^2` with control net `net` (`net[i][j]`: u index
    /// `i`, v index `j`), with out-of-bounds evaluation on, as `CoverCoincidentSurface`
    /// evaluates it.
    fn wr_407_bezier_sheet(net: &[&[[f64; 2]]]) -> Result<Surface> {
        use crate::nurbs::b_spline_surface::p1::BSplineSurface as Bss;
        use crate::nurbs::math::CPoint;
        use crate::nurbs::srf_basic::Surface as NlSurface;
        let bezier = |n: usize| [vec![0.0; n], vec![1.0; n]].concat();
        let (rows, cols) = (net.len(), net.first().map_or(0, |r| r.len()));
        let net = net
            .iter()
            .map(|r| {
                r.iter()
                    .map(|[x, y]| CPoint::from_point(Vec3::new(*x, *y, 0.0)))
                    .collect()
            })
            .collect();
        let nl = NlSurface::new(net, rows - 1, cols - 1, bezier(rows), bezier(cols))?;
        let mut s = Surface::from(Bss::from_nurb(nl, false));
        set_out_of_bounds_enabled(&mut s, true);
        Ok(s)
    }

    /// WR-407, tangency-labs/solidcraft#17215: a degenerate edge of the surface's own
    /// domain is no fold. `P(u, v) = (u + v, v^3)` has `Du = (1, 0)` and
    /// `Dv = (1, 3 v^2)`, parallel on its edge v = 0, so its normal `(0, 0, 3 v^2)` is
    /// exactly zero on the grid column v = 0 of `[0, 1] x [-1, 1]` (sample 10 of 20) and
    /// points along +z everywhere else, on the continuation v < 0 too. The fork's rule
    /// refused this cover (a zero normal is below any cut-off).
    #[test]
    fn wr_407_degenerate_edge_of_the_domain_is_no_fold() -> Result<()> {
        let k = Kernel::default();
        let s = wr_407_bezier_sheet(&[
            &[[0.0, 0.0], [1.0 / 3.0, 0.0], [2.0 / 3.0, 0.0], [1.0, 1.0]],
            &[[1.0, 0.0], [4.0 / 3.0, 0.0], [5.0 / 3.0, 0.0], [2.0, 1.0]],
        ])?;
        let domain = Extent2d::from_bounds(0.0, -1.0, 1.0, 1.0);
        let edge = domain.evaluate(0.25, 0.5);
        assert_eq!(edge.y, 0.0);
        assert_eq!(
            s.step_normal(&k, edge)?.map(|(_, length)| length),
            Some(0.0)
        );
        assert_eq!(s.continuation_fold(&k, &domain)?, None);
        Ok(())
    }

    /// The real defect next to the case above is still caught: `P(u, v) = (u + v, v^2)`
    /// has the normal `(0, 0, 2 v)`, exactly zero on its edge v = 0 and reversed on the
    /// continuation v < 0. The zero sample is passed over, and v = 0.1 is compared with
    /// v = -0.1 on the first grid row: their normals are +z and -z.
    #[test]
    fn wr_407_fold_through_a_zero_normal_is_still_a_fold() -> Result<()> {
        let k = Kernel::default();
        let s = wr_407_bezier_sheet(&[
            &[[0.0, 0.0], [0.5, 0.0], [1.0, 1.0]],
            &[[1.0, 0.0], [1.5, 0.0], [2.0, 1.0]],
        ])?;
        let domain = Extent2d::from_bounds(0.0, -1.0, 1.0, 1.0);
        let edge = domain.evaluate(0.0, 0.5);
        assert_eq!(edge.y, 0.0);
        assert_eq!(
            s.step_normal(&k, edge)?.map(|(_, length)| length),
            Some(0.0)
        );
        let fold = s.continuation_fold(&k, &domain)?;
        assert_eq!(
            fold,
            Some(ContinuationFold::TurnsBack {
                uv: domain.evaluate(0.0, 11.0 / 20.0),
                neighbour: domain.evaluate(0.0, 9.0 / 20.0),
                dot: -1.0,
            })
        );
        Ok(())
    }

    /// A fold between samples is not accepted (tangency-labs/solidcraft#17453 review):
    /// `P(u, v) = (u + v, 64 v^3 + 3 v^2)` (Bezier y controls `0, 0, 1, 67`) has the
    /// normal `(0, 0, 192 v^2 + 6 v)`, zero on its own edge v = 0 and at v = -1/32, and
    /// negative between them, on the continuation. Over `[0, 1] x [-1, 1]` the grid's
    /// samples step 0.1 in v, so none lies in `(-1/32, 0)`; the zero at v = 0 is passed
    /// over and every sampled normal is +z. The certificate finds the turn back.
    #[test]
    fn wr_407_fold_between_samples_is_not_accepted() -> Result<()> {
        let k = Kernel::default();
        let s = wr_407_bezier_sheet(&[
            &[[0.0, 0.0], [1.0 / 3.0, 0.0], [2.0 / 3.0, 1.0], [1.0, 67.0]],
            &[[1.0, 0.0], [4.0 / 3.0, 0.0], [5.0 / 3.0, 1.0], [2.0, 67.0]],
        ])?;
        let domain = Extent2d::from_bounds(0.0, -1.0, 1.0, 1.0);
        // the normal there is reversed, and no grid sample lies there
        let (normal, _) = s.step_normal(&k, Point2::new(0.5, -1.0 / 64.0))?.unwrap();
        assert!(normal.z < 0.0, "{normal:?}");
        let fold = s.continuation_fold(&k, &domain)?;
        assert!(
            matches!(fold, Some(ContinuationFold::NotCertified { uv, reason })
                if uv.y < 0.0 && matches!(reason, NotProvedReason::NormalZero
                    | NotProvedReason::TurnBackAcrossSide)),
            "{fold:?}"
        );
        Ok(())
    }

    /// The certificate proves what it should: the degenerate edge `(u + v, v^3)` (normal
    /// `3 v^2 z`, zero on the natural domain's edge, positive elsewhere) and the
    /// collapsed edge `(u, u^2 v)` continue without a fold, and a planar bilinear sheet
    /// whose normal `(1 - u / 2) z` vanishes at u = 2 does not, past it.
    #[test]
    fn wr_407_fold_certificate_proves_and_refuses() -> Result<()> {
        use super::super::fold_certificate::{certify_no_fold, FoldCertificate};
        let k = Kernel::default();
        let natural = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
        let cubic = wr_407_bezier_sheet(&[
            &[[0.0, 0.0], [1.0 / 3.0, 0.0], [2.0 / 3.0, 0.0], [1.0, 1.0]],
            &[[1.0, 0.0], [4.0 / 3.0, 0.0], [5.0 / 3.0, 0.0], [2.0, 1.0]],
        ])?;
        let below = Extent2d::from_bounds(0.0, -1.0, 1.0, 1.0);
        assert_eq!(
            certify_no_fold(&k, &cubic, &natural, &below)?,
            FoldCertificate::Proved
        );
        let collapsed = wr_407_bezier_sheet(&[
            &[[0.0, 0.0], [0.0, 0.0]],
            &[[0.5, 0.0], [0.5, 0.0]],
            &[[1.0, 0.0], [1.0, 1.0]],
        ])?;
        let left = Extent2d::from_bounds(-1.0, 0.0, 1.0, 1.0);
        assert_eq!(
            certify_no_fold(&k, &collapsed, &natural, &left)?,
            FoldCertificate::Proved
        );
        // (u, v (1 - u / 2)): bilinear, planar, normal (1 - u / 2) z
        let sheet = wr_407_bezier_sheet(&[&[[0.0, 0.0], [0.0, 1.0]], &[[1.0, 0.0], [1.0, 0.5]]])?;
        let short = Extent2d::from_bounds(0.0, 0.0, 1.9, 1.0);
        assert_eq!(
            certify_no_fold(&k, &sheet, &natural, &short)?,
            FoldCertificate::Proved
        );
        let past = Extent2d::from_bounds(0.0, 0.0, 2.5, 1.0);
        // refused at the zero of the normal (u = 2), not for want of a direction
        let refused = certify_no_fold(&k, &sheet, &natural, &past)?;
        assert!(
            matches!(refused, FoldCertificate::NotProved { uv, reason }
                if uv.x < 2.0 + 0.25
                    && matches!(reason, NotProvedReason::NormalZero
                    | NotProvedReason::TurnBackAcrossSide)),
            "{refused:?}"
        );
        Ok(())
    }

    /// A cone face covering a coincident cone face that runs up to the apex is refused, as
    /// upstream refuses every drop at a pole (`sm_CheckSeamDrop`): the cone's apex is a pole,
    /// and the drop there that a sphere covering a sphere takes (a cap split along a meridian,
    /// solidcraft#20980) is not taken on a cone. Taking it covered a tapered glyph's cone
    /// across its apex in a boolean's merge of coincident faces, and the imprint after it
    /// failed (`a_tapered_text_joins_a_block_on_its_face_or_hanging_over_its_edge`). Both
    /// faces: the cone of semi-angle 45 degrees about z through the bottom circle r 1 at z = 0
    /// (its apex at z = 1), over 0 to 90 degrees; `this` up to z = 0.5, the other up to the apex.
    /// The refusal is the pole drop's, before any fold verdict: taking the drop went on to the
    /// fold rule (`fold` set) instead.
    #[test]
    fn a_cone_covering_its_own_cone_up_to_the_apex_is_refused_as_upstream() -> Result<()> {
        use crate::surface::cone::Cone;
        let k = Kernel::default();
        let cone = |top: f64, height: f64| {
            Surface::from(Cone::new_bounded(
                Point3::new(0.0, 0.0, 0.0),
                Vec3::X,
                Vec3::Y,
                1.0,
                top,
                0.0,
                90.0,
                height,
                false,
                false,
                false,
            ))
        };
        let mut this = cone(0.5, 0.5);
        let before = this.step_uv_domain();
        let covered =
            this.cover_coincident_surface_deferring_trims(&k, &cone(0.0, 1.0), 1.0e-6, None)?;
        assert!(!covered.success && covered.fold.is_none(), "{covered:?}");
        assert_eq!(this.step_uv_domain(), before);
        Ok(())
    }

    /// The torus about z with major radius 10 and minor radius 3, over the sweep `[0, 90]` and
    /// the tube angles `tube` (solidcraft#14418).
    fn quarter_torus(k: &Kernel, tube: (f64, f64)) -> Result<Surface> {
        use crate::geom::axis2_placement::Axis2Placement;
        use crate::surface::torus::{Torus, TorusOptions};
        let domain = Extent2d::from_bounds(0.0, tube.0, 90.0, tube.1);
        Ok(Surface::from(Torus::create_canonical(
            k,
            &Axis2Placement::IDENTITY,
            10.0,
            3.0,
            TorusOptions::default(),
            Some(&domain),
        )?))
    }

    /// `cover_window` (solidcraft#14418): a torus's tube angle v is its generator circle's
    /// maximum analytic domain. That is the tube itself when the tube is a whole turn
    /// (`[-180, 180]`, `[-90, 270]`, `[0, 360]`), the turn from its start when it runs across 0
    /// (`[-90, 90]` gives `[-90, 270]`), `[0, 360]` above 0 and `[-360, 0]` below 0. The sweep
    /// angle u is `big`'s (here `[-5, 365]`, to tell it from the torus's `[0, 90]` and from
    /// `[0, 360]`). A plane and a cone get `big` itself.
    #[test]
    fn the_cover_window_is_a_torus_generator_turn_in_v_and_big_elsewhere() -> Result<()> {
        use crate::geom::axis2_placement::Axis2Placement;
        use crate::surface::cone::Cone;
        let k = Kernel::default();
        let big = Extent2d::from_bounds(-5.0, 0.0, 365.0, 360.0);
        for (tube, window) in [
            ((-180.0, 180.0), (-180.0, 180.0)),
            ((-90.0, 270.0), (-90.0, 270.0)),
            ((0.0, 360.0), (0.0, 360.0)),
            ((-90.0, 90.0), (-90.0, 270.0)),
            ((30.0, 120.0), (0.0, 360.0)),
            ((-120.0, -30.0), (-360.0, 0.0)),
        ] {
            let torus = quarter_torus(&k, tube)?;
            assert_eq!(
                cover_window(&k, &torus, &big)?,
                Extent2d::from_bounds(-5.0, window.0, 365.0, window.1),
                "tube {tube:?}"
            );
        }
        let plane = Surface::from(Plane::create_canonical(&Axis2Placement::IDENTITY)?);
        assert_eq!(cover_window(&k, &plane, &big)?, big);
        let cone = Surface::from(Cone::new_bounded(
            Point3::new(0.0, 0.0, 0.0),
            Vec3::X,
            Vec3::Y,
            1.0,
            0.5,
            -270.0,
            90.0,
            0.5,
            false,
            false,
            false,
        ));
        assert_eq!(cover_window(&k, &cone, &big)?, big);
        Ok(())
    }

    /// A torus whose tube is a whole turn from -180 to 180 degrees covers the same torus's
    /// face over the quarter of the tube next to its seam, `[-180, -90]` or `[90, 180]`
    /// (solidcraft#14418 review). The other face's edge on the seam drops onto this torus's
    /// seam, where a drop is read at v = -180 or 180 (`check_seam_drop` moves a drop it finds
    /// on the seam to an end of the window, not to `GetMaxAnalyticDomain`'s 0 or 360, the far
    /// side of the tube). For `[-180, -90]` the covered v is the drops' `[-180, -90]` widened
    /// by 2 % of its 90 degrees (1.8) and cut at the seam: `[-180, -88.2]`. Clipped to
    /// `[0, 360]`, as before, the drops did not meet it and the cover was an error. For
    /// `[90, 180]` the drops on the seam come back at -180, the boundary walk steps across the
    /// seam, and the cover keeps the tube's whole turn (WR-599), with or without the window.
    /// The tube keeps `[-180, 180]` in both.
    #[test]
    fn a_torus_tube_from_minus_180_covers_its_own_face_at_the_seam() -> Result<()> {
        let k = Kernel::default();
        for (tube, covered_v) in [
            ((-180.0, -90.0), (-180.0, -88.2)),
            ((90.0, 180.0), (-180.0, 180.0)),
        ] {
            let mut this = quarter_torus(&k, (-180.0, 180.0))?;
            let other = quarter_torus(&k, tube)?;
            let covered =
                this.cover_coincident_surface_deferring_trims(&k, &other, 1.0e-6, None)?;
            assert!(covered.success, "tube {tube:?}: {covered:?}");
            let v = covered
                .covered_step_domain
                .map_or_else(Extent1d::new, |d| d.v_interval());
            assert!(
                (v.min() - covered_v.0).abs() < 1.0e-9 && (v.max() - covered_v.1).abs() < 1.0e-9,
                "tube {tube:?}: covered v {v:?}"
            );
            let own = this.step_uv_domain().v_interval();
            assert_eq!((own.min(), own.max()), (-180.0, 180.0), "tube {tube:?}");
        }
        Ok(())
    }

    /// A torus whose tube is the half turn `[-90, 90]` covers the same torus's face over
    /// `[-80, -10]` (solidcraft#14418 review). The drops' v lie in the generator circle's
    /// `[-90, 270]`, and the covered v is `[-80, -10]` widened by 2 % of its 70 degrees (1.4):
    /// `[-81.4, -8.6]`. Clipped to `GetMaxAnalyticDomain`'s `[0, 360]`, as before, the drops
    /// did not meet the clip and the cover was an error. The tube keeps `[-90, 90]`.
    #[test]
    fn a_half_tube_across_zero_covers_its_own_face_below_zero() -> Result<()> {
        let k = Kernel::default();
        let mut this = quarter_torus(&k, (-90.0, 90.0))?;
        let other = quarter_torus(&k, (-80.0, -10.0))?;
        let covered = this.cover_coincident_surface_deferring_trims(&k, &other, 1.0e-6, None)?;
        assert!(covered.success, "{covered:?}");
        let v = covered
            .covered_step_domain
            .map_or_else(Extent1d::new, |d| d.v_interval());
        assert!(
            (v.min() + 81.4).abs() < 1.0e-9 && (v.max() + 8.6).abs() < 1.0e-9,
            "covered v {v:?}"
        );
        let own = this.step_uv_domain().v_interval();
        assert_eq!((own.min(), own.max()), (-90.0, 90.0));
        Ok(())
    }

    /// `analytic_far_from` decides only far points, in closed form: the plane z = 0 is 1 from
    /// (0, 0, 1) and 1e-9 from (5, 7, 1e-9), the torus about z (major 10, minor 3) is 0.5
    /// from (13.5, 0, 0) and 0 from (13, 0, 0). At a cover tolerance of 1e-6 the far ones
    /// (above 1e-3, the larger of 1000 tol and 10 zone tolerances) are far, the near ones
    /// are not; a cone is never far (its implicit form holds its other nappe too).
    #[test]
    fn only_points_far_past_the_tolerance_are_far_from_an_analytic_surface() -> Result<()> {
        use crate::geom::axis2_placement::Axis2Placement;
        use crate::surface::cone::Cone;
        let k = Kernel::default();
        let plane = Surface::from(Plane::create_canonical(&Axis2Placement::IDENTITY)?);
        assert!(analytic_far_from(
            &k,
            &plane,
            Point3::new(0.0, 0.0, 1.0),
            1.0e-6
        ));
        assert!(!analytic_far_from(
            &k,
            &plane,
            Point3::new(5.0, 7.0, 1.0e-9),
            1.0e-6
        ));
        let torus = quarter_torus(&k, (0.0, 90.0))?;
        assert!(analytic_far_from(
            &k,
            &torus,
            Point3::new(13.5, 0.0, 0.0),
            1.0e-6
        ));
        assert!(!analytic_far_from(
            &k,
            &torus,
            Point3::new(13.0, 0.0, 0.0),
            1.0e-6
        ));
        // far at a tolerance of 1e-6, not at one of 1e-3 (0.5 is below 1000 x 1e-3)
        assert!(!analytic_far_from(
            &k,
            &torus,
            Point3::new(13.5, 0.0, 0.0),
            1.0e-3
        ));
        let cone = Surface::from(Cone::new_bounded(
            Point3::new(0.0, 0.0, 0.0),
            Vec3::X,
            Vec3::Y,
            1.0,
            0.5,
            0.0,
            90.0,
            0.5,
            false,
            false,
            false,
        ));
        assert!(!analytic_far_from(
            &k,
            &cone,
            Point3::new(0.0, 0.0, 100.0),
            1.0e-6
        ));
        Ok(())
    }

    /// The plane z = 0 does not cover the torus face (major 10, minor 3) over the tube's
    /// first quarter, which starts on the plane (the circle at v = 0) and rises to z = 3: the
    /// face's middle (v = 45 degrees, z = 2.12) is far from the plane, decided in closed form
    /// before any drop, and the plane keeps its domain. The torus over the whole tube still
    /// covers its own quarter (the near point goes on to the drops,
    /// `a_half_tube_across_zero_covers_its_own_face_below_zero`).
    #[test]
    fn a_plane_does_not_cover_a_torus_face_that_rises_off_it() -> Result<()> {
        use crate::geom::axis2_placement::Axis2Placement;
        let k = Kernel::default();
        let mut plane = Surface::from(Plane::create_canonical(&Axis2Placement::IDENTITY)?);
        let before = plane.step_uv_domain();
        let torus = quarter_torus(&k, (0.0, 90.0))?;
        let covered = plane.cover_coincident_surface_deferring_trims(&k, &torus, 1.0e-6, None)?;
        assert!(!covered.success && covered.fold.is_none(), "{covered:?}");
        assert_eq!(plane.step_uv_domain(), before);
        let mut whole = quarter_torus(&k, (-180.0, 180.0))?;
        assert!(
            whole
                .cover_coincident_surface_deferring_trims(&k, &torus, 1.0e-6, None)?
                .success
        );
        Ok(())
    }

    /// The bilinear shortcut of `CoverCoincidentSurface` runs the fold rule
    /// (tangency-labs/solidcraft#17453 review): the planar bilinear sheet
    /// `(u, v (1 - u / 2))` on `[0, 1]^2`, covering the bilinear patch that is the same
    /// sheet over `[0, 2.5] x [0, 1]`, folds at u = 2 (its normal `(1 - u / 2) z`
    /// reverses), so the cover is refused; the patch over `[0, 1.9] x [0, 1]` is covered.
    #[test]
    fn wr_407_bilinear_shortcut_runs_the_fold_rule() -> Result<()> {
        let k = Kernel::default();
        let sheet = || wr_407_bezier_sheet(&[&[[0.0, 0.0], [0.0, 1.0]], &[[1.0, 0.0], [1.0, 0.5]]]);
        let over = |u: f64| {
            wr_407_bezier_sheet(&[&[[0.0, 0.0], [0.0, 1.0]], &[[u, 0.0], [u, 1.0 - u / 2.0]]])
        };
        let mut this = sheet()?;
        let other = over(2.5)?;
        assert!(this.is_bilinear(&k) && other.is_bilinear(&k));
        let covered = this.cover_coincident_surface_deferring_trims(&k, &other, 1.0e-6, None)?;
        assert!(!covered.success && covered.fold.is_some(), "{covered:?}");
        assert_eq!(
            this.step_uv_domain(),
            Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0)
        );
        let mut this = sheet()?;
        let covered =
            this.cover_coincident_surface_deferring_trims(&k, &over(1.9)?, 1.0e-6, None)?;
        assert!(covered.success && covered.fold.is_none(), "{covered:?}");
        Ok(())
    }

    /// The certificate's rational branch: a quarter cylinder (the rational quadratic
    /// arc `(1, 0)`, `(1, 1)` weight `sqrt(2) / 2`, `(0, 1)`, extruded along z) continues
    /// along its circle past both arc ends (the weight stays positive on
    /// `[-0.25, 1.25]`; the normal is radial), and past its two knot spans' joint.
    #[test]
    fn wr_407_fold_certificate_proves_a_rational_cylinder() -> Result<()> {
        use super::super::fold_certificate::{certify_no_fold, FoldCertificate};
        use crate::nurbs::b_spline_surface::p1::BSplineSurface as Bss;
        use crate::nurbs::math::CPoint;
        use crate::nurbs::srf_basic::Surface as NlSurface;
        let k = Kernel::default();
        let w = core::f64::consts::FRAC_1_SQRT_2;
        let row = |x: f64, y: f64, wt: f64| {
            vec![
                CPoint::new(x * wt, y * wt, 0.0, wt),
                CPoint::new(x * wt, y * wt, wt, wt),
            ]
        };
        // two quadratic spans in u, a quarter circle each, joined at the double knot 0.5
        let net = vec![
            row(1.0, 0.0, 1.0),
            row(1.0, 1.0, w),
            row(0.0, 1.0, 1.0),
            row(-1.0, 1.0, w),
            row(-1.0, 0.0, 1.0),
        ];
        let nl = NlSurface::new(
            net,
            2,
            1,
            vec![0.0, 0.0, 0.0, 0.5, 0.5, 1.0, 1.0, 1.0],
            vec![0.0, 0.0, 1.0, 1.0],
        )?;
        let mut s = Surface::from(Bss::from_nurb(nl, false));
        set_out_of_bounds_enabled(&mut s, true);
        let natural = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
        let wider = Extent2d::from_bounds(-0.1, -0.5, 1.1, 1.5);
        assert_eq!(
            certify_no_fold(&k, &s, &natural, &wider)?,
            FoldCertificate::Proved
        );
        Ok(())
    }

    /// A piece an ulp wide keeps its precision (thickening an L of two flat faces,
    /// `issue_1973_a_thickened_l_of_two_flat_faces_keeps_its_edges_marks`): the bilinear
    /// trapezoid `x = v (20 - 2 u)`, `y = 2 u` has the normal `2 (20 - 2 u) z`, at least
    /// `20` on `u <= 5`. Over `[0, 5 + 2 ulp] x [0, 2]` the grid line `5 (1 + ulp) / 5`
    /// falls an ulp past the natural side u = 1, so the cut there leaves a piece
    /// `[1, 1 + 4e-16]`, where the differences of the restricted coefficients lose all
    /// of their size: the derivatives are taken before the restriction.
    #[test]
    fn wr_407_fold_certificate_keeps_precision_on_a_thin_piece() -> Result<()> {
        use super::super::fold_certificate::{certify_no_fold, FoldCertificate};
        let k = Kernel::default();
        let s = wr_407_bezier_sheet(&[
            &[[0.0, 0.0], [20.0, 0.0]],
            &[[8.881784197001252e-16, 2.0], [18.0, 2.0]],
        ])?;
        let natural = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
        for domain in [
            Extent2d::from_bounds(0.0, 0.0, 5.000000000000002, 2.0),
            Extent2d::from_bounds(0.0, 0.0, 5.0, 2.000000000000003),
        ] {
            assert_eq!(
                certify_no_fold(&k, &s, &natural, &domain)?,
                FoldCertificate::Proved,
                "{domain:?}"
            );
        }
        // a genuine zero, u = 10, past the merge domain's side is still refused
        let past = Extent2d::from_bounds(0.0, 0.0, 12.0, 2.0);
        assert!(
            matches!(
                certify_no_fold(&k, &s, &natural, &past)?,
                FoldCertificate::NotProved { uv, .. } if uv.x > 9.0 && uv.x < 11.0
            ),
            "{past:?}"
        );
        Ok(())
    }

    /// A turn back across a `C0` knot line of the continuation is not proved away (#17724
    /// review): the degree-1 (in u) sheet with u rows at x = 0, 1, 0 (knots
    /// `0, 0, 1, 2, 2`) folds flat back onto itself at the knot u = 1, where its normal
    /// jumps from +z to -z without vanishing: each piece alone has a normal that never
    /// vanishes. Over `[0, 1.5] x [0, 1]` past the natural `[0, 0.9] x [0, 1]` it is
    /// refused, at the knot line. The real crease next to it, x = 0, 1, 2 with
    /// z = 0, 0, 1 (the normal turns from +z to `(-1, 0, 1)`, never back), is proved.
    #[test]
    fn wr_407_fold_certificate_refuses_a_turn_back_at_a_c0_knot() -> Result<()> {
        use super::super::fold_certificate::{certify_no_fold, FoldCertificate};
        use crate::nurbs::b_spline_surface::p1::BSplineSurface as Bss;
        use crate::nurbs::math::CPoint;
        use crate::nurbs::srf_basic::Surface as NlSurface;
        let k = Kernel::default();
        let sheet = |rows: [[f64; 2]; 3]| -> Result<Surface> {
            let net = rows
                .iter()
                .map(|&[x, z]| {
                    vec![
                        CPoint::from_point(Vec3::new(x, 0.0, z)),
                        CPoint::from_point(Vec3::new(x, 1.0, z)),
                    ]
                })
                .collect();
            let nl = NlSurface::new(
                net,
                1,
                1,
                vec![0.0, 0.0, 1.0, 2.0, 2.0],
                vec![0.0, 0.0, 1.0, 1.0],
            )?;
            let mut s = Surface::from(Bss::from_nurb(nl, false));
            set_out_of_bounds_enabled(&mut s, true);
            Ok(s)
        };
        let natural = Extent2d::from_bounds(0.0, 0.0, 0.9, 1.0);
        let domain = Extent2d::from_bounds(0.0, 0.0, 1.5, 1.0);
        let folded = sheet([[0.0, 0.0], [1.0, 0.0], [0.0, 0.0]])?;
        // the fold: u = 1.1 lands on u = 0.9, on the face
        let at = |s: &Surface, u: f64| {
            s.evaluate_step(&k, Point2::new(u, 0.5), 0, 0, EvaluateFlags::default())
                .map(|p| p[0][0])
        };
        assert!(at(&folded, 1.1)?.distance(at(&folded, 0.9)?) < 1e-12);
        let refused = certify_no_fold(&k, &folded, &natural, &domain)?;
        assert!(
            matches!(refused, FoldCertificate::NotProved { uv, reason }
                if reason == NotProvedReason::TurnBackAcrossKnot && (uv.x - 1.0).abs() < 0.1),
            "{refused:?}"
        );
        let crease = sheet([[0.0, 0.0], [1.0, 0.0], [2.0, 1.0]])?;
        assert_eq!(
            certify_no_fold(&k, &crease, &natural, &domain)?,
            FoldCertificate::Proved
        );
        Ok(())
    }

    /// Overflowing arithmetic proves nothing (#17724 review): the planar bilinear sheet
    /// `(S u, S v)`, `S = 1e80`, has the normal `S^2 z`, so `N . d = S^4` overflows on
    /// every piece; its bounds are not finite either. The same sheet at `S = 1` is proved.
    #[test]
    fn wr_407_fold_certificate_refuses_overflowing_coefficients() -> Result<()> {
        use super::super::fold_certificate::{certify_no_fold, FoldCertificate};
        let k = Kernel::default();
        let natural = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
        let domain = Extent2d::from_bounds(0.0, 0.0, 1.5, 1.0);
        let sheet = |s: f64| wr_407_bezier_sheet(&[&[[0.0, 0.0], [0.0, s]], &[[s, 0.0], [s, s]]]);
        assert_eq!(
            certify_no_fold(&k, &sheet(1.0)?, &natural, &domain)?,
            FoldCertificate::Proved
        );
        let refused = certify_no_fold(&k, &sheet(1e80)?, &natural, &domain)?;
        assert!(
            matches!(
                refused,
                FoldCertificate::NotProved {
                    reason: NotProvedReason::NotFinite,
                    ..
                }
            ),
            "{refused:?}"
        );
        Ok(())
    }

    /// An extrusion of a B-spline generator continues along the generator's end spans
    /// (`wr_593_nx1_tangent_corner_edge`: the two half-cylinder walls of a peg join as
    /// one face): the rational quadratic half circle about `(20, 0)` of radius 5,
    /// extruded along z, continues past both ends (its normal is radial, its weight
    /// positive there). The parabola `C(t) = (t + t^2, t^2, 0)`, extruded along y, has
    /// the normal `C' x E = (1 + 2 t) (0, 0, 1)` (its tangent is along y at `t = -0.5`):
    /// it continues to `t = -0.4` but not past its turn back at `t = -0.5`.
    #[test]
    fn wr_407_extruded_b_spline_generator_continues_to_its_turn() -> Result<()> {
        use super::super::fold_certificate::{certify_no_fold, FoldCertificate};
        use crate::curve::curve::{Curve, CurveKind};
        use crate::nurbs::b_spline_curve::p1::BSplineCurve;
        use crate::nurbs::crv_basic::Curve as NlCurve;
        use crate::nurbs::math::CPoint;
        use crate::surface::surf_of_extrusion::p1::SurfOfExtrusion;
        let k = Kernel::default();
        let extrude = |pw: Vec<CPoint>, p: usize, knots: Vec<f64>, e: Vec3| -> Result<Surface> {
            let c = BSplineCurve::from_nurb(NlCurve::new(pw, p, knots)?, 3, false);
            let mut x = SurfOfExtrusion::create_canonical(&k, Curve::from(c), e)?;
            x.set_out_of_bounds_enabled(true);
            let s = Surface::from(x);
            assert!(matches!(
                s.kind(),
                SurfaceKind::SurfOfExtrusion(x)
                    if matches!(x.gen_curve().map(Curve::kind), Some(CurveKind::BSpline(_)))
            ));
            Ok(s)
        };
        let w = core::f64::consts::FRAC_1_SQRT_2;
        let hw = |x: f64, y: f64, wt: f64| CPoint::new(x * wt, y * wt, 0.0, wt);
        let wall = extrude(
            vec![
                hw(20.0, -5.0, 1.0),
                hw(25.0, -5.0, w),
                hw(25.0, 0.0, 1.0),
                hw(25.0, 5.0, w),
                hw(20.0, 5.0, 1.0),
            ],
            2,
            vec![0.0, 0.0, 0.0, 0.5, 0.5, 1.0, 1.0, 1.0],
            Vec3::new(0.0, 0.0, 10.0),
        )?;
        let natural = wall.step_uv_domain();
        let wider = Extent2d::from_bounds(
            natural.u_min() - 0.02,
            natural.v_min() - 1.0,
            natural.u_max() + 0.02,
            natural.v_max() + 1.0,
        );
        assert_eq!(
            certify_no_fold(&k, &wall, &natural, &wider)?,
            FoldCertificate::Proved
        );
        let p = |x: f64, y: f64| CPoint::from_point(Vec3::new(x, y, 0.0));
        let turn = extrude(
            vec![p(0.0, 0.0), p(0.5, 0.0), p(2.0, 1.0)],
            2,
            vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            Vec3::new(0.0, 1.0, 0.0),
        )?;
        let natural = turn.step_uv_domain();
        assert_eq!((natural.u_min(), natural.u_max()), (0.0, 1.0));
        let (v0, v1) = (natural.v_min(), natural.v_max());
        let short = Extent2d::from_bounds(-0.4, v0, 1.0, v1);
        assert_eq!(
            certify_no_fold(&k, &turn, &natural, &short)?,
            FoldCertificate::Proved
        );
        let past = Extent2d::from_bounds(-1.0, v0, 1.0, v1);
        let refused = certify_no_fold(&k, &turn, &natural, &past)?;
        assert!(
            matches!(refused, FoldCertificate::NotProved { uv, .. } if uv.x < -0.4),
            "{refused:?}"
        );
        Ok(())
    }

    /// Two stacked `SurfOfExtrusion` faces sharing the same cubic B-spline generator with a short
    /// end control leg: the 2% sample-boundary pad pushes `u` past `1.0` into a folding
    /// continuation (`continuation_fold` is `Some`), even though the dropped points stay inside
    /// `orig_domain`'s `u` interval. `cover_coincident_surface_deferring_trims` drops the 2% pad
    /// on the folding side while keeping the non-folding `v` extension, and still refuses a peer
    /// whose actual dropped points cross into a fold.
    #[test]
    fn cover_drops_spurious_two_percent_pad_fold_without_masking_real_fold() -> Result<()> {
        use crate::curve::curve::Curve;
        use crate::nurbs::b_spline_curve::p1::BSplineCurve;
        use crate::nurbs::crv_basic::Curve as NlCurve;
        use crate::nurbs::math::CPoint;
        use crate::surface::surf_of_extrusion::p1::SurfOfExtrusion;

        let k = Kernel::default();
        let make_extrusion = |z0: f64, height: f64, pts: &[Vec3]| -> Result<Surface> {
            let pw: Vec<CPoint> = pts
                .iter()
                .map(|p| CPoint::from_point(Vec3::new(p.x, p.y, 0.0)))
                .collect();
            let c = BSplineCurve::from_nurb(
                NlCurve::new(pw, 3, vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0])?,
                3,
                false,
            );
            let mut x =
                SurfOfExtrusion::create_canonical(&k, Curve::from(c), Vec3::new(0.0, 0.0, 1.0))?;
            x.adjust_step_uv_domain(&k, &Extent2d::from_bounds(0.0, z0, 1.0, z0 + height))?;
            Ok(Surface::from(x))
        };

        // Short end control leg (0.01 vs 1.0): C'(u) vanishes near u = 1.005, well inside the
        // 2% widened domain [-0.02, 1.02], while u in [0, 1] is strictly regular.
        let pts = [
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 0.8, 0.0),
            Vec3::new(2.0, 1.0, 0.0),
            Vec3::new(2.01, 1.001, 0.0),
        ];
        let mut lower = make_extrusion(0.0, 21.0, &pts)?;
        let upper = make_extrusion(21.0, 40.0, &pts)?;

        // Confirm the 2%-padded domain genuinely folds on the continuation.
        let padded = Extent2d::from_bounds(-0.02, 0.0, 1.02, 61.8);
        let mut probe = lower.clone();
        set_out_of_bounds_enabled(&mut probe, true);
        assert!(
            probe.continuation_fold(&k, &padded)?.is_some(),
            "expected 2%-padded domain to fold past u = 1"
        );

        let covered = lower.cover_coincident_surface_deferring_trims(&k, &upper, 1e-6, None)?;
        assert!(covered.success, "expected cover to succeed: {covered:?}");
        assert_eq!(covered.fold, None);
        let dom = lower.step_uv_domain();
        assert!(
            dom.u_max() <= 1.0 + 1e-9,
            "u_max should not extrapolate past folding end: {dom:?}"
        );
        assert!(
            dom.v_min() <= 1e-9 && dom.v_max() >= 61.0 - 1e-9,
            "v domain should cover stacked extrusion [0, 61]: {dom:?}"
        );

        // Negative control 1: when `other`'s dropped points genuinely extend past `orig_domain`
        // (cubic `x(u) = 3u - (4/9)u^3` folds at `u = 1.5`; `x = 2.9992` drops at `u ≈ 1.48 > 1.0`,
        // fold-free unpadded, while its 2% pad reaches `u ≈ 1.51 > 1.5`), the extended side must
        // keep its 2% sample-boundary pad so curved edges between samples stay inside the face
        // domain — so cover must still refuse with a ContinuationFold witness instead of returning
        // an unpadded extrapolated domain.
        {
            use crate::nurbs::b_spline_surface::p1::BSplineSurface as Bss;
            use crate::nurbs::srf_basic::Surface as NlSurface;

            let xs = [0.0, 1.0, 2.0, 2.0 + 5.0 / 9.0];
            let net = xs
                .iter()
                .map(|x| {
                    vec![
                        CPoint::from_point(Vec3::new(*x, 0.0, 0.0)),
                        CPoint::from_point(Vec3::new(*x, 1.0, 0.0)),
                    ]
                })
                .collect();
            let nl = NlSurface::new(
                net,
                3,
                1,
                vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0],
                vec![0.0, 0.0, 1.0, 1.0],
            )?;
            let mut this = Surface::from(Bss::from_nurb(nl, false));
            let other_net = vec![
                vec![
                    CPoint::from_point(Vec3::new(0.0, 0.0, 0.0)),
                    CPoint::from_point(Vec3::new(0.0, 1.0, 0.0)),
                ],
                vec![
                    CPoint::from_point(Vec3::new(2.9992, 0.0, 0.0)),
                    CPoint::from_point(Vec3::new(2.9992, 1.0, 0.0)),
                ],
            ];
            let other = Surface::from(Bss::from_nurb(
                NlSurface::new(
                    other_net,
                    1,
                    1,
                    vec![0.0, 0.0, 1.0, 1.0],
                    vec![0.0, 0.0, 1.0, 1.0],
                )?,
                false,
            ));
            let extended_refused =
                this.cover_coincident_surface_deferring_trims(&k, &other, 1e-6, None)?;
            assert!(
                !extended_refused.success,
                "genuinely extended side whose 2% pad folds must still be refused: {extended_refused:?}"
            );
            assert!(
                extended_refused.fold.is_some(),
                "expected ContinuationFold witness when extended side's 2% pad folds: {extended_refused:?}"
            );
        }

        // Negative control 2: when the peer's dropped points themselves cross a real fold, cover
        // still refuses with a ContinuationFold witness and leaves `u_max` untouched.
        let (refused, u_max) = issue_434_cover_across_a_fold(&k)?;
        assert!(!refused.success, "real fold must still be refused");
        assert!(
            refused.fold.is_some(),
            "expected ContinuationFold witness for real fold: {refused:?}"
        );
        assert_eq!(u_max, 1.0);
        Ok(())
    }

    /// A revolution of a line continues past its rim but not through its pole: the cone
    /// swept by `C(v) = v (1, 0, 1)` about the z axis has `M(v) = v (1, 0, -1)` (module
    /// `fold_certificate`, `swept`), zero at the apex v = 0 (the face's own pole, on its
    /// natural domain's side) and reversed past it, on the cone's other nappe.
    #[test]
    fn wr_407_revolved_line_continues_past_its_rim_not_its_pole() -> Result<()> {
        use super::super::fold_certificate::{certify_no_fold, FoldCertificate};
        use crate::curve::curve::Curve;
        use crate::curve::line::Line;
        use crate::surface::surf_of_revolution::p1::SurfOfRevolution;
        let k = Kernel::default();
        let mut line = Line::from_points(Vec3::ZERO, Vec3::new(1.0, 0.0, 1.0), 3);
        line.make_nurb()?;
        let mut r = SurfOfRevolution::create_canonical(
            &k,
            Curve::from(line),
            Vec3::ZERO,
            Vec3::new(0.0, 0.0, 1.0),
            false,
        )?;
        r.set_out_of_bounds_enabled(true);
        let s = Surface::from(r);
        let natural = s.step_uv_domain();
        let (v0, v1) = (natural.v_min(), natural.v_max());
        // the pole is the generator's start
        let pole = s.evaluate_step(
            &k,
            Point2::new(natural.u_min(), v0),
            0,
            0,
            EvaluateFlags::default(),
        )?;
        assert!(pole[0][0].length() < 1e-12, "{pole:?}");
        let h = 0.02 * (v1 - v0);
        let rim = Extent2d::from_bounds(natural.u_min(), v0, natural.u_max(), v1 + h);
        assert_eq!(
            certify_no_fold(&k, &s, &natural, &rim)?,
            FoldCertificate::Proved
        );
        let apex = Extent2d::from_bounds(natural.u_min(), v0 - h, natural.u_max(), v1);
        let refused = certify_no_fold(&k, &s, &natural, &apex)?;
        assert!(
            matches!(refused, FoldCertificate::NotProved { reason, .. }
                if reason == NotProvedReason::GeneratorTurnsOrVanishes),
            "{refused:?}"
        );
        Ok(())
    }

    /// A degenerate point that only the continuation has still refuses, as the fork's
    /// rule did (the pole a hemisphere's continuation reaches; solidcore-ops'
    /// `a_dome_1e_8_off_its_circle_joins_to_its_mirror`). `P(u, v) = (u, (u + 1)^2 v)`
    /// has the normal `(0, 0, (u + 1)^2)`, along +z everywhere but on the line u = -1,
    /// which it collapses to a point. The natural domain `[0, 1]^2` has no such point;
    /// over `[-1, 1] x [0, 1]` the first grid row lies on it, so the cover would give the
    /// face a collapsed edge it does not have.
    #[test]
    fn wr_407_collapsed_edge_of_the_continuation_refuses() -> Result<()> {
        let k = Kernel::default();
        let s = wr_407_bezier_sheet(&[
            &[[0.0, 0.0], [0.0, 1.0]],
            &[[0.5, 0.0], [0.5, 2.0]],
            &[[1.0, 0.0], [1.0, 4.0]],
        ])?;
        let domain = Extent2d::from_bounds(-1.0, 0.0, 1.0, 1.0);
        let fold = s.continuation_fold(&k, &domain)?;
        let Some(ContinuationFold::Vanishes {
            uv,
            length,
            cutoff,
            noise,
        }) = fold
        else {
            panic!("the collapsed edge at u = -1 refuses: {fold:?}");
        };
        assert_eq!(uv, Point2::new(-1.0, 0.0));
        assert!(length <= cutoff && cutoff > 0.0, "{length} {cutoff}");
        assert!(noise.is_finite() && noise >= 0.0, "{noise}");
        // Within the natural domain the same surface is no fold.
        let inside = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
        assert_eq!(s.continuation_fold(&k, &inside)?, None);
        Ok(())
    }

    /// A collapsed edge: `P(u, v) = (u, u^2 v)` collapses its edge u = 0 to the origin.
    /// The evaluation replaces the zero `Dv` there by a short tangent along the limit
    /// direction +y, so the normal on the grid row u = 0 of `[-1, 1] x [0, 1]` is
    /// shorter than the fork's cut-off (`SM_EFF_ZERO_SQRT` times the normal at the
    /// centre of the natural domain) but points along +z, as `(0, 0, u^2)` does on every
    /// other row and on the continuation u < 0. The fork refused this cover; it is no
    /// fold.
    #[test]
    fn wr_407_collapsed_edge_of_the_domain_is_no_fold() -> Result<()> {
        let k = Kernel::default();
        let s = wr_407_bezier_sheet(&[
            &[[0.0, 0.0], [0.0, 0.0]],
            &[[0.5, 0.0], [0.5, 0.0]],
            &[[1.0, 0.0], [1.0, 1.0]],
        ])?;
        let domain = Extent2d::from_bounds(-1.0, 0.0, 1.0, 1.0);
        let edge = domain.evaluate(0.5, 0.25);
        assert_eq!(edge.x, 0.0);
        let (normal, length) = s.step_normal(&k, edge)?.unwrap();
        let (_, reference) = s.step_normal(&k, Point2::new(0.5, 0.5))?.unwrap();
        assert!(
            length > 0.0 && length <= EFF_ZERO_SQRT * reference,
            "{length} {reference}"
        );
        assert!(normal.z / length > 0.999, "{normal:?}");
        assert_eq!(s.continuation_fold(&k, &domain)?, None);
        Ok(())
    }

    /// The solver evaluators' failures keep the operation, status, kind and entity of the bare
    /// `Upstream` statuses they replace (a sample).
    #[test]
    fn typed_surface_failures_keep_their_upstream_answers() {
        use crate::error::surface::SurfaceFailure;
        use crate::error::ErrorKind;
        let samples: [(&'static str, SurfaceFailure, i32, ErrorKind); 3] = [
            (
                OP_FIND_PS_NORMAL,
                SurfaceFailure::ZeroLengthTangent,
                crate::error::SM_ERR,
                ErrorKind::Degenerate,
            ),
            (
                OP_SSS_INTERSECT,
                SurfaceFailure::ZeroLengthTangent,
                crate::error::SM_ERR,
                ErrorKind::Degenerate,
            ),
            (
                OP_FIND_PS_NORMAL,
                SurfaceFailure::TooFewSolverVariables { needed: 2 },
                crate::error::SM_ERR,
                ErrorKind::InvalidInput,
            ),
        ];
        for (operation, failure, code, kind) in samples {
            let typed = SolidError::surface(operation, failure);
            let before = SolidError::Upstream {
                operation,
                code,
                entity: None,
            };
            assert_eq!(typed.sm_status(), before.sm_status(), "{typed:?}");
            assert_eq!(typed.upstream_status(), Some(code), "{typed:?}");
            assert_eq!(typed.kind(), kind, "{typed:?}");
            assert_eq!(typed.operation(), before.operation(), "{typed:?}");
            assert_eq!(typed.entity(), None, "{typed:?}");
            assert_eq!(typed.is_port_failure(), before.is_port_failure());
            assert_eq!(typed.is_status_answer(), before.is_status_answer());
            assert_eq!(typed.surface_failure(), Some(&failure));
        }
    }

    /// The memo of singular sides answers a search it made before with the search itself,
    /// to the bit (the pole points and normals too): every face surface of a sphere
    /// (poles), a torus, a cone (an apex) and a box (planes), searched with the memo off,
    /// then twice with it on, with and without the face's tolerance and the pole data. A
    /// copy starts with an empty memo, an edit empties it, and other tolerances miss and
    /// search again, with the result a fresh search gives.
    #[test]
    fn remembered_singular_sides_are_the_search() {
        use crate::primitive::api_primitives::{
            create_box, create_cone, create_sphere, create_torus,
        };
        let mut k = Kernel::default();
        let bodies = [
            create_sphere(&mut k, Point3::ZERO, 5.0).unwrap(),
            create_torus(&mut k, Point3::ZERO, 8.0, 2.0).unwrap(),
            create_cone(&mut k, Point3::ZERO, 4.0, 0.0, 6.0).unwrap(),
            create_box(&mut k, Point3::ZERO, 2.0, 3.0, 4.0).unwrap(),
        ];
        let off = Kernel {
            memoize_curve_caches: false,
            ..Kernel::default()
        };
        let on = Kernel {
            memoize_curve_caches: true,
            ..Kernel::default()
        };
        let searches = |k: &Kernel, s: &Surface, tol: f64| -> Vec<String> {
            [(false, false), (true, true)]
                .into_iter()
                .flat_map(|(points, normals)| {
                    [
                        format!("{:?}", s.get_singularities(k, points, normals)),
                        format!("{:?}", s.get_singularities_of_face(k, tol, points, normals)),
                    ]
                })
                .collect()
        };
        let mut singular = 0;
        for b in &bodies {
            for (_, face) in b.faces().iter() {
                let s = face.surface.as_ref().unwrap();
                let tol = face.tolerance;
                // (the body's making may have searched its surfaces already)
                let made = s.singularities_memo().len();
                let fresh = searches(&off, s, tol);
                assert_eq!(
                    s.singularities_memo().len(),
                    made,
                    "the memo off keeps nothing"
                );
                let first = searches(&on, s, tol);
                let kept = s.singularities_memo().len();
                assert!(kept > 0);
                let again = searches(&on, s, tol);
                assert_eq!(s.singularities_memo().len(), kept, "a hit adds nothing");
                assert_eq!(first, fresh);
                assert_eq!(again, fresh);
                if s.get_singularities(&on, false, false).unwrap().singular != SS_NONE {
                    singular += 1;
                }
                // a copy starts empty
                assert_eq!(s.clone().singularities_memo().len(), 0);
                // other tolerances miss and search again, as a fresh search does
                let mut loose_on = Kernel {
                    memoize_curve_caches: true,
                    ..Kernel::default()
                };
                loose_on.tolerances.zone_tol_3d *= 10.0;
                let mut loose_off = Kernel {
                    memoize_curve_caches: false,
                    ..Kernel::default()
                };
                loose_off.tolerances.zone_tol_3d *= 10.0;
                assert_eq!(
                    searches(&loose_on, s, 10.0 * tol),
                    searches(&loose_off, s, 10.0 * tol)
                );
                // an edit empties the memo
                let mut edited = s.clone_for_evaluation().unwrap();
                let _ = edited.get_singularities(&on, false, false).unwrap();
                assert!(edited.singularities_memo().len() > 0);
                let _ = edited.kind_mut();
                assert_eq!(edited.singularities_memo().len(), 0);
            }
        }
        assert!(singular > 0, "no surface had a singular side");
    }

    /// A guess the local solve's equations cannot evaluate is kept only as a zero gap
    /// of a minimum: a cone's apex on the plane through it is the least distance, so a
    /// minimum keeps it; a maximum, a normalization, or a guess a unit away, is no
    /// solution.
    #[test]
    fn unevaluated_guess_is_kept_only_as_a_zero_gap() {
        use crate::geom::extent2d::Extent2d;
        use crate::math::Vec2;
        use crate::surface::cone::Cone;
        let k = Kernel::default();
        // apex (radius 0) at the origin, opening along +z
        let cone = Surface::from(Cone::new_bounded(
            Point3::ZERO,
            Vec3::X,
            Vec3::Y,
            0.0,
            1.0,
            0.0,
            360.0,
            3.0,
            false,
            false,
            false,
        ));
        let d = Extent2d::from_bounds(-1.0, -1.0, 1.0, 1.0);
        let plane = Surface::from(Plane::new(
            Point3::ZERO,
            Vec3::X,
            Vec3::Y,
            Vec2::new(1.0, 1.0),
            &d,
        ));
        let corners = |dom: Extent2d| {
            let (lo, hi) = (dom.min(), dom.max());
            [lo, hi, Point2::new(lo.x, hi.y), Point2::new(hi.x, lo.y)]
        };
        let natural = cone.natural_uv_domain_with_nurb(&k).unwrap();
        let apex_uv = corners(natural)
            .into_iter()
            .chain(corners(cone.step_uv_domain()))
            .find(|uv| {
                let p = cone.evaluate_point_written(&k, *uv).unwrap().unwrap();
                p.length() < 1e-12
            })
            .expect("a domain corner is the apex");
        let guess = [apex_uv.x, apex_uv.y, 0.0, 0.0];
        let found = cone
            .unevaluated_guess_solution(&k, &plane, SolverOperation::Minimize, &guess)
            .unwrap()
            .expect("the apex touches the plane");
        assert_eq!((found.uv, found.other_uv), (apex_uv, Point2::new(0.0, 0.0)));
        assert!(found.distance.abs() < 1e-12);
        let maximum = cone
            .unevaluated_guess_solution(&k, &plane, SolverOperation::Maximize, &guess)
            .unwrap();
        assert!(maximum.is_none());
        // a normalization needs parallel normals, which cannot be checked here
        let normalize = cone
            .unevaluated_guess_solution(&k, &plane, SolverOperation::Normalize, &guess)
            .unwrap();
        assert!(normalize.is_none());
        let away = [apex_uv.x, apex_uv.y, 1.0, 0.0];
        let gap = cone
            .unevaluated_guess_solution(&k, &plane, SolverOperation::Minimize, &away)
            .unwrap();
        assert!(gap.is_none());
    }

    /// #19957 review: the shape match accepts only a finite curvature difference within the
    /// tolerance. Two evaluations of the saddle z = xy at the origin match; when the second
    /// one's twist derivative is NaN, its curvatures are NaN and it does not match.
    #[test]
    fn a_nan_curvature_is_no_shape_match() {
        let saddle = |twist: f64| {
            let mut pvv = [[Vec3::ZERO; 3]; 3];
            pvv[1][0] = Vec3::new(1.0, 0.0, 0.0);
            pvv[0][1] = Vec3::new(0.0, 1.0, 0.0);
            pvv[1][1] = Vec3::new(0.0, 0.0, twist);
            pvv
        };
        let matches =
            |twist: f64| check_shape_match(&mut saddle(1.0), &mut saddle(twist), 1e-6, 1e-6).ok();
        assert_eq!(matches(1.0), Some(true));
        assert_eq!(matches(f64::NAN), Some(false));
    }

    /// #29999: a rational B-spline surface whose boundary row is an exact pole far from the
    /// origin (`(100000, -200000, 50000)` or `x = 2^27`) with varying weights carries
    /// `O(eps * |P|)` evaluation rounding across the pole row; `get_singularities` must
    /// classify that side as both `singular` and `approx_singular` (no false `Bad Surf Pole
    /// Approximation`), while genuinely separated boundaries — including the non-rational
    /// bilinear patch `S(u, v) = (2^27 + 2^-20 u, v, 0)` and its rational weighted version —
    /// must remain `approx_singular` only.
    #[test]
    fn rational_pole_far_from_origin_is_singular_while_split_pole_is_approx_only() {
        use crate::nurbs::b_spline_curve::KnotType;
        use crate::nurbs::b_spline_surface::{
            BSplineSurface, BSplineSurfaceForm, CanonicalSurfaceData,
        };

        let k = Kernel::default();
        let origin = Point3::new(100000.0, -200000.0, 50000.0);
        let pole = origin + Vec3::new(0.0, 0.0, 8.0);
        let make_patch = |pole_gap: f64| {
            // u_degree = 2 (3 control points along u), v_degree = 1 (2 rows along v).
            // Row j = 0 is the pole row with non-uniform rational weights [1, 0.7071..., 1];
            // row j = 1 is a quarter-circle arc of radius 8.
            let w_mid = std::f64::consts::FRAC_1_SQRT_2;
            let points = [
                pole,
                origin + Vec3::new(8.0, 0.0, 0.0),
                pole + Vec3::new(pole_gap, 0.0, 0.0),
                origin + Vec3::new(8.0, 8.0, 0.0),
                pole,
                origin + Vec3::new(0.0, 8.0, 0.0),
            ];
            let weights = [1.0, 1.0, w_mid, w_mid, 1.0, 1.0];
            let knots = [0.0, 1.0];
            Surface::from(
                BSplineSurface::create_canonical(&CanonicalSurfaceData {
                    u_degree: 2,
                    v_degree: 1,
                    control_points: &points,
                    form: BSplineSurfaceForm::Unspecified,
                    u_multiplicities: &[3, 3],
                    v_multiplicities: &[2, 2],
                    u_knots: &knots,
                    v_knots: &knots,
                    knot_type: KnotType::PiecewiseBezierKnots,
                    weights: Some(&weights),
                    uv_domain: None,
                })
                .unwrap(),
            )
        };

        let exact = make_patch(0.0);
        let sing_exact = exact.get_singularities(&k, false, false).unwrap();
        assert_eq!(
            sing_exact.singular & SS_VMIN,
            SS_VMIN,
            "exact pole far from origin must be singular: {sing_exact:?}"
        );
        assert_eq!(
            sing_exact.approx_singular, sing_exact.singular,
            "exact pole must not report an un-tightened approx singularity: {sing_exact:?}"
        );

        let split = make_patch(1e-6);
        let sing_split = split.get_singularities(&k, false, false).unwrap();
        assert_eq!(
            sing_split.approx_singular & SS_VMIN,
            SS_VMIN,
            "1e-6 split pole must still be approx_singular: {sing_split:?}"
        );
        assert_eq!(
            sing_split.singular & SS_VMIN,
            0,
            "1e-6 split pole must NOT be classified as an exact pole: {sing_split:?}"
        );

        // Translated non-rational bilinear patch S(u, v) = (2^27 + 2^-20 u, v, 0): real
        // boundary length ~9.54e-7 must stay approx_singular only, identical to at the origin.
        let x_far = f64::from(1_i32 << 27);
        let gap = 1.0 / f64::from(1_i32 << 20);
        let bilinear_pts = [
            Point3::new(x_far, 0.0, 0.0),
            Point3::new(x_far, 1.0, 0.0),
            Point3::new(x_far + gap, 0.0, 0.0),
            Point3::new(x_far + gap, 1.0, 0.0),
        ];
        let knots = [0.0, 1.0];
        let nonrational = Surface::from(
            BSplineSurface::create_canonical(&CanonicalSurfaceData {
                u_degree: 1,
                v_degree: 1,
                control_points: &bilinear_pts,
                form: BSplineSurfaceForm::Unspecified,
                u_multiplicities: &[2, 2],
                v_multiplicities: &[2, 2],
                u_knots: &knots,
                v_knots: &knots,
                knot_type: KnotType::PiecewiseBezierKnots,
                weights: None,
                uv_domain: None,
            })
            .unwrap(),
        );
        let sing_nr = nonrational.get_singularities(&k, false, false).unwrap();
        assert_eq!(
            sing_nr.approx_singular,
            SS_VMIN | SS_VMAX,
            "translated non-rational strip must stay approx_singular on VMIN/VMAX: {sing_nr:?}"
        );
        assert_eq!(
            sing_nr.singular, SS_NONE,
            "translated non-rational strip with 2^-20 separation must NOT be singular: {sing_nr:?}"
        );

        // Same 2^-20 separation at x = 2^27 on a rational patch with non-uniform weights
        // must also remain approx_singular only, while 0.0 separation IS singular.
        let make_far_rational = |sep: f64| {
            let w_mid = std::f64::consts::FRAC_1_SQRT_2;
            let pts = [
                Point3::new(x_far, 0.0, 0.0),
                Point3::new(x_far, 1.0, 0.0),
                Point3::new(x_far + 0.5 * sep, 0.0, 0.0),
                Point3::new(x_far + 0.5 * sep, 1.0, 0.0),
                Point3::new(x_far + sep, 0.0, 0.0),
                Point3::new(x_far + sep, 1.0, 0.0),
            ];
            let weights = [1.0, 1.0, w_mid, w_mid, 1.0, 1.0];
            Surface::from(
                BSplineSurface::create_canonical(&CanonicalSurfaceData {
                    u_degree: 2,
                    v_degree: 1,
                    control_points: &pts,
                    form: BSplineSurfaceForm::Unspecified,
                    u_multiplicities: &[3, 3],
                    v_multiplicities: &[2, 2],
                    u_knots: &knots,
                    v_knots: &knots,
                    knot_type: KnotType::PiecewiseBezierKnots,
                    weights: Some(&weights),
                    uv_domain: None,
                })
                .unwrap(),
            )
        };
        let sing_rat_sep = make_far_rational(gap)
            .get_singularities(&k, false, false)
            .unwrap();
        assert_eq!(sing_rat_sep.approx_singular, SS_VMIN | SS_VMAX);
        assert_eq!(
            sing_rat_sep.singular, SS_NONE,
            "translated rational strip with 2^-20 separation must NOT be singular: {sing_rat_sep:?}"
        );
        let sing_rat_exact = make_far_rational(0.0)
            .get_singularities(&k, false, false)
            .unwrap();
        assert_eq!(sing_rat_exact.singular, SS_VMIN | SS_VMAX);
        assert_eq!(sing_rat_exact.approx_singular, sing_rat_exact.singular);
    }

    #[test]
    fn plane_cover_step_inversion_and_continuation_fold_match_general_path() {
        use crate::geom::axis2_placement::Axis2Placement;

        let k = Kernel::default();
        // Tilted, scaled plane over [0, 1] x [0, 1].
        let origin = Point3::new(1.5, -2.0, 0.75);
        let x_axis = Vec3::new(1.0, 1.0, 0.0).unitize().unwrap();
        let y_axis = Vec3::new(-1.0, 1.0, 1.0).unitize().unwrap();
        let frame = Axis2Placement::new(origin, x_axis, y_axis);
        let mut p1 = Plane::new(
            frame.origin(),
            frame.x_axis(),
            frame.y_axis(),
            crate::math::Vec2::new(2.0, 3.0),
            &Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0),
        );
        p1.make_nurb().unwrap();
        let mut s1 = Surface::from(p1.clone());

        // Adjacent coplanar patch strictly outside s1's original domain [0, 1]^2.
        let mut p2 = Plane::new(
            frame.origin(),
            frame.x_axis(),
            frame.y_axis(),
            crate::math::Vec2::new(2.0, 3.0),
            &Extent2d::from_bounds(2.0, -3.0, 4.0, -1.0),
        );
        p2.make_nurb().unwrap();
        let s2 = Surface::from(p2);

        let big = Extent2d::from_bounds(-10.0, -10.0, 10.0, 10.0);
        let tol = 1e-6;
        let on_pt = s2.evaluate_point(&k, Point2::new(3.0, -2.0)).unwrap();
        let (uv_fast, loc_fast) =
            cover_step_inversion_in::<NoObject>(&s1, &k, &big, on_pt, tol, None, &mut None)
                .unwrap();
        let (uv_gen, loc_gen) = s1.step_inversion(&k, &big, on_pt, tol, None).unwrap();
        assert_eq!(loc_fast, loc_gen);
        assert!(
            uv_fast.distance(uv_gen) <= 1e-12,
            "{uv_fast:?} vs {uv_gen:?}"
        );

        // Off-plane point is rejected identically.
        let off_pt = on_pt + frame.z_axis() * 1e-2;
        assert!(
            cover_step_inversion_in::<NoObject>(&s1, &k, &big, off_pt, tol, None, &mut None)
                .is_err()
        );
        assert!(s1.step_inversion(&k, &big, off_pt, tol, None).is_err());

        // Covering s2 expands s1's domain cleanly with no continuation fold.
        let covered = s1
            .cover_coincident_surface_deferring_trims(&k, &s2, tol, None)
            .unwrap();
        assert!(covered.success);
        assert!(covered.fold.is_none());
        let dom = s1.step_uv_domain();
        assert!(dom.min().x <= 0.0 + 1e-9 && dom.max().x >= 4.0 - 1e-9);
        assert!(dom.min().y <= -3.0 + 1e-9 && dom.max().y >= 1.0 - 1e-9);

        // Degenerate zero-scale plane still falls through in both cover_step_inversion_in
        // (matching general step_inversion instead of clamping inf to a finite domain edge)
        // and continuation_fold.
        let mut degen = Plane::new(
            frame.origin(),
            frame.x_axis(),
            frame.y_axis(),
            crate::math::Vec2::new(0.0, 1.0),
            &Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0),
        );
        degen.make_nurb().unwrap();
        let mut s_degen = Surface::from(degen);
        let degen_pt = frame.origin() + frame.x_axis() * 1e-9 + frame.y_axis() * 0.5;
        let fast_degen =
            cover_step_inversion_in::<NoObject>(&s_degen, &k, &big, degen_pt, tol, None, &mut None);
        let gen_degen = s_degen.step_inversion(&k, &big, degen_pt, tol, None);
        assert_eq!(fast_degen.is_ok(), gen_degen.is_ok());
        if let (Ok((uv_f, loc_f)), Ok((uv_g, loc_g))) = (fast_degen, gen_degen) {
            assert_eq!(loc_f, loc_g);
            assert!(uv_f.distance(uv_g) <= 1e-12, "{uv_f:?} vs {uv_g:?}");
        }
        set_out_of_bounds_enabled(&mut s_degen, true);
        let fold = s_degen
            .continuation_fold(&k, &Extent2d::from_bounds(0.0, 0.0, 2.0, 2.0))
            .unwrap();
        assert!(fold.is_some());

        // Slightly skewed axes (`|X·Y| = 5e-13 <= EFF_ZERO`) with a distant origin must fall
        // through to the general solver instead of returning an early PointOffSurface error.
        let mut skewed = Plane::new(
            Point3::new(1.0e6, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(5.0e-13, 1.0, 0.0),
            crate::math::Vec2::new(1.0, 1.0),
            &Extent2d::from_bounds(-2.0e6, -2.0, 2.0e6, 2.0),
        );
        skewed.make_nurb().unwrap();
        let s_skew = Surface::from(skewed);
        let skew_dom = s_skew.step_uv_domain();
        let skew_pt = Point3::new(2.5e-13, 0.5, 0.0);
        let skew_tol = 1.0e-7;
        let fast_skew = cover_step_inversion_in::<NoObject>(
            &s_skew, &k, &skew_dom, skew_pt, skew_tol, None, &mut None,
        );
        let gen_skew = s_skew.step_inversion(&k, &skew_dom, skew_pt, skew_tol, None);
        assert!(gen_skew.is_ok(), "gen_skew={gen_skew:?}");
        assert!(fast_skew.is_ok(), "fast_skew={fast_skew:?}");
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
