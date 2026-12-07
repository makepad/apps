
    use super::*;

    #[test]
    fn a_frame_is_proper_and_keeps_its_first_axis() {
        let axes = frame([2.0, 0.0, 0.0], [1.0, 3.0, 0.0]).unwrap();
        assert_eq!(axes, [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]]);
        assert!(proper_axes(axes, 1e-12));
        assert!(!proper_axes([axes[1], axes[0], axes[2]], 1e-12));
        assert!(frame([1.0, 0.0, 0.0], [2.0, 0.0, 0.0]).is_none());
        assert!(frame([1e-10, 0.0, 0.0], [0.0, 1.0, 0.0]).is_none());
        assert!(!proper_axes(axes, 1.0));
    }

    #[test]
    fn transport_turns_a_perpendicular_with_its_tangent() {
        let x = transport([0.0, 1.0, 0.0], [0.0, 0.0, 1.0], [0.0, 1.0, 0.0]).unwrap();
        assert!(dot(x, [0.0, 0.0, -1.0]) > 1.0 - 1e-15);
        assert_eq!(
            transport([0.0, 1.0, 0.0], [0.0, 0.0, 1.0], [0.0, 0.0, -1.0]),
            Err(TransportRefused::Reverses)
        );
        assert_eq!(
            transport([0.0, 0.0, 1.0], [0.0, 0.0, 1.0], [0.0, 0.0, 1.0]),
            Err(TransportRefused::LostPerpendicular)
        );
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
