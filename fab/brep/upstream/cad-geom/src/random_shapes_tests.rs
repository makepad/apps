
    use super::*;

    /// A seed's shapes are fixed: a saved failure names its seed, so the draws and their order
    /// must not change. Pinned for seeds 1 and 7 (a cylinder, a box, a torus) as the boolean check
    /// drew them before the sampler moved here from kernel-api.
    #[test]
    fn a_seed_draws_the_same_shapes() {
        let (a, b) = boolean_shapes(1);
        assert!(
            matches!(
                a,
                Shape::Cylinder {
                    base: [15.0, 25.0, 22.5],
                    axis: [0.0, 0.0, 1.0],
                    radius: 7.5,
                    height: 22.5
                }
            ),
            "{a:?}"
        );
        assert!(
            matches!(
                b,
                Shape::Box {
                    a: [22.5, 22.5, 30.0],
                    b: [27.5, 50.0, 45.0]
                }
            ),
            "{b:?}"
        );
        let (a, b) = boolean_shapes(7);
        assert!(
            matches!(
                a,
                Shape::Cylinder {
                    base: [7.5, 0.0, 15.0],
                    axis: [1.0, 0.0, 0.0],
                    radius: 2.5,
                    height: 30.0
                }
            ),
            "{a:?}"
        );
        assert!(
            matches!(
                b,
                Shape::Torus {
                    center: [10.0, 17.5, 25.0],
                    major: 7.5,
                    minor: 5.0
                }
            ),
            "{b:?}"
        );
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
