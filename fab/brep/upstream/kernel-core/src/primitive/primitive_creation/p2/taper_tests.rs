
    use super::*;

    #[test]
    fn split_curves_are_found_among_the_segments_by_interval_and_ends() -> Result<()> {
        let a = BSplineCurve::create_line_segment(3, Vec3::ZERO, Vec3::X)?;
        let b = BSplineCurve::create_line_segment(3, Vec3::X, Vec3::X + Vec3::Y)?;
        let reversed = BSplineCurve::create_line_segment(3, Vec3::X, Vec3::ZERO)?;
        assert!(same_curve(&a, &a.clone()));
        assert!(!same_curve(&a, &b));
        assert!(!same_curve(&a, &reversed));

        // the composite holds the segments in its own order; the link reads the
        // segment's current state, else the split curve's
        let split = vec![a.clone(), b.clone()];
        let mut generators = vec![b.clone(), a.clone()];
        let links = [Some(1), Some(0)];
        let before = current_curve(&split, links, &generators, 0)?;
        assert_eq!(before.map(|(i, _)| (i.min(), i.max())), Some((0.0, 1.0)));
        let mut edited = BSplineCurve::create_line_segment(3, Vec3::ZERO, Vec3::X)?;
        edited.edit_parameterization(&Extent1d::from_min_max(2.0, 5.0))?;
        if let Some(target) = generators.get_mut(1) {
            *target = edited;
        }
        let after = current_curve(&split, links, &generators, 0)?;
        assert_eq!(after.map(|(i, _)| (i.min(), i.max())), Some((2.0, 5.0)));
        assert!(current_curve(&split, [None, None], &generators, 2)?.is_none());
        Ok(())
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
