
    use super::*;

    #[test]
    fn weighted_transforms_preserve_the_requested_order_and_frame() {
        let basis = [Vec3::X, Vec3::Y, Vec3::Z];
        let pivot = Vec3::new(4.0, 5.0, 6.0);
        let point = pivot + Vec3::X;
        assert_eq!(translate(point, Vec3::Y * 4.0, 0.25), point + Vec3::Y);
        assert_eq!(
            scale(point, pivot, basis, [3.0; 3], 0.5),
            pivot + Vec3::X * 2.0
        );
        let angle = std::f64::consts::FRAC_PI_2;
        let diagonal = 0.5_f64.sqrt();
        let turned = rotate(point, pivot, Vec3::Z, angle, 0.5).unwrap();
        assert!(turned.dist(pivot + Vec3::new(diagonal, diagonal, 0.0)) < 1e-12);
        assert_eq!(rotate(point, pivot, Vec3::Z, angle, 0.0), Some(point));
        let transformed = numeric(
            point,
            pivot,
            basis,
            [0.0, 0.0, 4.0],
            [0.0, 0.0, angle],
            [3.0; 3],
            0.5,
        )
        .unwrap();
        assert!(transformed.dist(pivot + Vec3::new(2.0 * diagonal, 2.0 * diagonal, 2.0)) < 1e-12);
    }

    #[test]
    fn a_snap_preserves_its_oriented_plane_and_refuses_unrepresentable_ticks() {
        let normal = Vec3::new(0.6, 0.8, 0.0);
        let axis = Vec3::new(0.8, -0.6, 0.0);
        let frame = Frame::plane([axis, Vec3::Z]).unwrap();
        let snapped = frame.quantise(axis * 1.4 + Vec3::Z * 0.6, 1.0).unwrap();
        assert!(snapped.dot(normal).abs() < 1e-12);
        assert!(snapped.dist(axis + Vec3::Z) < 1e-12);
        assert!(frame.quantise(Vec3::Z * 1e20, 1.0).is_none());
        assert!(frame.quantise(Vec3::Z, f64::NAN).is_none());
        let axes = view_plane_basis(normal, Vec3::X).unwrap();
        assert!(axes.iter().all(|a| a.dot(normal).abs() < 1e-12));
        assert!(axes[0].dot(axes[1]).abs() < 1e-12);
    }

    #[test]
    fn soft_weights_follow_edges_and_leave_disconnected_points_unchanged() {
        let points = [Vec3::ZERO, Vec3::X, Vec3::X + Vec3::Y, Vec3::Y, Vec3::ZERO];
        let faces = vec![vec![0, 1, 2, 3]];
        let selected = BTreeSet::from([0]);
        let editable = (0..5).collect();
        let got = weights(
            &points,
            &faces,
            &selected,
            &editable,
            &BTreeSet::from([3]),
            3.0,
            0,
        )
        .unwrap();
        assert_eq!(got[&0], 1.0);
        assert!(got[&1] > got[&2] && got[&2] > 0.0);
        assert!(!got.contains_key(&3) && !got.contains_key(&4));
        assert_eq!(
            weights(
                &points,
                &faces,
                &selected,
                &editable,
                &BTreeSet::new(),
                f64::NAN,
                0
            ),
            Err(WeightError::InvalidRadius)
        );
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
