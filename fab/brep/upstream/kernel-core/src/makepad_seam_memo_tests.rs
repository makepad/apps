
    use super::*;
    use crate::geom::axis2_placement::Axis2Placement;
    use crate::surface::cone::Cone;

    #[test]
    fn a_kept_seam_answer_equals_a_fresh_one() -> Result<()> {
        let mut k = Kernel::default();
        k.memoize_curve_caches = true;
        let cylinder = Surface::from(Cone::create_canonical_cylinder(&k, &Axis2Placement::IDENTITY, 1.0)?);
        let domain = cylinder.natural_uv_domain_with_nurb(&k)?;
        let interior = domain.mid();
        let seam = Point2::new(domain.min().x, interior.y);
        let memo = SeamMemo::default();
        let ask_twice = |k: &Kernel| -> Result<()> {
            for (uv, expected) in [(seam, true), (interior, false)] {
                let fresh = cylinder.is_on_seam(k, uv, None)?.on_seam;
                assert_eq!(fresh, expected, "unit cylinder seam classification at {uv:?}");
                for _ in 0..2 {
                    assert_eq!(on_seam(Some(&memo), k, &cylinder, uv)?, fresh,
                        "unit cylinder memo differs from fresh evaluation at {uv:?}");
                }
            }
            Ok(())
        };
        set_verify(true);
        let before = hits();
        ask_twice(&k)?;
        assert_eq!(hits() - before, 2, "each repeated UV must hit once");

        k.tolerances.zone_tol_3d *= 2.0;
        let before_change = hits();
        let fresh = cylinder.is_on_seam(&k, seam, None)?.on_seam;
        assert_eq!(on_seam(Some(&memo), &k, &cylinder, seam)?, fresh,
            "the new tolerance must give the fresh seam answer");
        assert_eq!(hits(), before_change, "a change of tolerance must miss at a kept UV");

        k.memoize_curve_caches = false;
        ask_twice(&k)?;
        assert_eq!(hits(), before_change, "disabled memos must serve neither point");
        set_verify(false);
        Ok(())
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
