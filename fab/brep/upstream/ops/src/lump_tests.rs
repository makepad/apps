
    use super::{stands, Bound};

    #[test]
    fn a_pin_short_of_its_top_falls_and_whole_stands() {
        let (wall, top, base) = (
            Bound::Axis { a: [0.0, 0.0, 1.0] },
            Bound::Plane { n: [0.0, 0.0, 1.0] },
            Bound::Base { n: [0.0, 0.0, 1.0] },
        );
        assert!(stands(&[wall, top, base], 1e-9));
        assert!(!stands(&[wall, base], 1e-9));
        assert!(stands(&[Bound::Closed, base], 1e-9));
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
