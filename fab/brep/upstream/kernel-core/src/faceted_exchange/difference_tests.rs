
    use super::*;

    #[test]
    fn a_budget_refusal_is_not_an_empty_solid() {
        let points = [[0., 0., 0.], [1., 0., 0.], [0., 1., 0.], [0., 0., 1.]];
        let faces = [[0, 2, 1], [0, 1, 3], [0, 3, 2], [1, 2, 3]];
        let t = (points.as_slice(), faces.as_slice());
        assert!(matches!(subtract(t, t, 1e-5, 1), Err(Refusal::Limit)));
        assert!(
            matches!(subtract(t,t,1e-5,10000),Ok(Difference::Facets{triangles,..}) if triangles.is_empty())
        );
        assert_eq!(orient(&points, &mut [[0, 1, 4]]), Err(Refusal::Invalid));
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
