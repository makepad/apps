
    use super::*;

    /// A box's volume is exact, and agrees with the integration to its accuracy; a record with an
    /// edge that is no line has none.
    #[test]
    fn a_faceted_records_volume_is_exact() {
        let body = crate::make_box([1.0, -2.0, 3.0], [2.0, 3.0, 4.0]).unwrap();
        let (record, _) = body.to_record().unwrap();
        let v = faceted_volume(&record).unwrap().unwrap();
        assert!((v - 24.0).abs() < 1e-12, "{v}");
        let integrated = body.mass_properties(1e-6).unwrap().volume;
        assert!(
            (integrated - v).abs() < 1e-4 * v,
            "{integrated} against {v}"
        );
        let mut curved = record;
        if let Some(e) = curved.edges.first_mut() {
            e.curve = Curve::Polyline {
                points: vec![[0.0; 3], [1.0, 0.0, 0.0]],
            };
        }
        assert_eq!(faceted_volume(&curved).unwrap(), None);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
