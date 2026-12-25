
    use super::*;
    use crate::blend::{blend, Blend, Corners};
    use crate::session;

    /// A rod of radius 6, 3.5 long, threaded M12 x 1.75 as in `stitch`'s
    /// `a_thread_s_root_merged_across_its_seam_stays_valid`: the screw sweep of a 60-degree
    /// groove, root flat P/4 wide at 6 - 5H/8 (H = sqrt(3)/2 P), flanks out past the crest, the
    /// groove past both ends, so it crosses both rims.
    fn threaded_rod() -> Body {
        session::set_thread_fixes(solidcore::kernel::UpstreamFixes::NAMES.iter().copied()).unwrap();
        let pitch = 1.75;
        let (root, out) = (5.0527847146107705, 6.0875);
        let flank = 0.5973931485540923;
        let (low, high) = (-pitch - pitch / 8.0, -pitch + pitch / 8.0);
        let corners = [
            [0.0, root, low],
            [0.0, out, low - flank],
            [0.0, out, high + flank],
            [0.0, root, high],
        ];
        let groove: Vec<Curve> = (0..4)
            .map(|i| Curve::Line {
                start: corners[i],
                end: corners[(i + 1) % 4],
            })
            .collect();
        let tool = crate::sweep::screw_sweep(
            &groove,
            [0.0, 0.0, -pitch],
            [0.0, 0.0, 1.0],
            pitch,
            3.5,
            None,
            pitch / 1e4,
        )
        .unwrap();
        let rod = crate::make_cylinder([0.0; 3], 6.0, 2.0 * pitch).unwrap();
        boolean(rod, tool, BooleanOp::Subtract).unwrap().unwrap()
    }

    /// A rim's edge picked twice is refused as [`blend`] promises ([`Error::Argument`]), the
    /// body left as it was, also on a threaded rim whose chamfer is the cone's cut: there the
    /// one pick of the edge builds (the cone's whole rim), the same edge twice does not.
    #[test]
    fn a_threaded_rims_edge_picked_twice_is_refused() {
        let rod = threaded_rod();
        let d = 0.3;
        let edges = rod.counts().unwrap()[1];
        let rim = (0..edges)
            .find(|&i| {
                let copy = rod.copy().unwrap();
                matches!(
                    chamfer_by_cone(&copy, None, &[i], &[d], Contract::Closed),
                    Ok(Some(_))
                )
            })
            .expect("an edge of the rod's rim takes the cone's chamfer");
        let before = rod.volume(1e-8).unwrap();
        // the cone's helper alone takes the edge twice (the whole rim): `blend` must refuse
        // the repeat before it reaches the helper
        let helper = rod.copy().unwrap();
        assert!(matches!(
            chamfer_by_cone(&helper, None, &[rim, rim], &[d, d], Contract::Closed),
            Ok(Some(_))
        ));
        let twice = rod.copy().unwrap();
        assert_eq!(
            blend(
                &twice,
                Blend::Chamfer,
                &[rim, rim],
                &[d],
                &[],
                Corners::Filled
            )
            .unwrap_err(),
            Error::Argument
        );
        assert_eq!(twice.volume(1e-8).unwrap(), before);
        let once = rod.copy().unwrap();
        blend(&once, Blend::Chamfer, &[rim], &[d], &[], Corners::Filled).unwrap();
        assert!(once.volume(1e-8).unwrap() < before);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
