
    use super::*;
    use std::error::Error as _;

    #[test]
    fn a_bounded_update_refusal_keeps_the_geometry_cause() {
        let geom = SolidError::geom(
            "geom::tol",
            GeomFailure::ToleranceGrowthPastBound {
                needed: 6.0,
                bound: 5.0,
            },
        );
        let refusal = growth_past_bound(geom.clone());
        assert!(refusal.is_edge_merge_overreach(), "{refusal:?}");
        assert_eq!(
            refusal.boolean_failure(),
            Some(&BooleanFailure::EdgeMergeOverreaches {
                needed: 6.0,
                limit: 5.0,
            })
        );
        assert_eq!(
            refusal
                .failure()
                .and_then(|failure| failure.source())
                .map(ToString::to_string),
            Some(geom.to_string()),
            "the typed geometry failure is the cause"
        );
        // the class is the geometry failure's, so the hard refusal is unchanged
        assert_eq!(refusal.kind(), geom.kind());
        assert_eq!(refusal.is_defect(), geom.is_defect());
        assert_eq!(refusal.is_refusal(), geom.is_refusal());

        // a failure that is not the bound passes through unchanged
        let other = invalid("not the bound");
        assert_eq!(growth_past_bound(other.clone()), other);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
