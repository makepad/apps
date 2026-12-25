
    use super::*;

    fn closed(points: &[(f64, f64, f64)]) -> Vec<Vec3> {
        let mut v: Vec<Vec3> = points.iter().map(|&(x, y, z)| Vec3::new(x, y, z)).collect();
        if let Some(first) = v.first().copied() {
            v.push(first);
        }
        v
    }

    fn rect(z: f64) -> Vec<Vec3> {
        closed(&[
            (0.0, 0.0, 0.0),
            (10.0, 0.0, 0.0),
            (10.0, 5.0, z),
            (0.0, 5.0, 0.0),
        ])
    }

    fn deviation(ring: &[Vec3]) -> f64 {
        let (c, n) = newell_plane(ring).unwrap();
        ring.iter()
            .map(|p| signed_distance(*p, c, n).abs())
            .fold(0.0, f64::max)
    }

    #[test]
    fn a_loop_flat_within_the_tolerance_is_snapped_and_a_worse_one_is_left() {
        let (mut near, mut far) = (rect(0.4), rect(3.0));
        let r = flatten_closed_loops(&mut [&mut near], 0.5);
        assert_eq!(r, (1, 0));
        assert!(deviation(&near[..4]) < 1e-9);
        let before = far.clone();
        assert_eq!(flatten_closed_loops(&mut [&mut far], 0.5), (0, 1));
        assert_eq!(far, before);
        assert_eq!(flatten_closed_loops(&mut [&mut rect(0.4)], 0.0), (0, 0));
    }

    #[test]
    fn within_is_a_euclidean_distance() {
        assert!(within(
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(3.0, 4.0, 0.0),
            5.0
        ));
        assert!(!within(
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(3.0, 4.0, 0.0),
            4.9
        ));
    }

    /// Two loops that share an edge and each bend the same way cannot both be met by the joint
    /// projection: whatever is reported as flattened must lie on its plane, and the rest is left.
    #[test]
    fn loops_that_cannot_be_flattened_together_are_not_reported_as_flat() {
        let mut a = closed(&[
            (0.0, 0.0, 0.0),
            (10.0, 0.0, 0.0),
            (10.0, 10.0, 0.0),
            (0.0, 10.0, 0.4),
        ]);
        let mut b = closed(&[
            (10.0, 0.0, 0.0),
            (20.0, 0.0, 0.4),
            (20.0, 10.0, 0.0),
            (10.0, 10.0, 0.0),
        ]);
        let (flat, left) = flatten_closed_loops(&mut [&mut a, &mut b], 0.5);
        assert_eq!(flat + left, 2, "every loop is either flattened or left");
        let flattened = [&a, &b]
            .iter()
            .filter(|r| deviation(&r[..4]) < 1e-5)
            .count();
        assert!(
            flattened >= flat,
            "each loop reported flat lies on its plane: {flat} reported, {flattened} flat"
        );
    }

    #[test]
    fn loops_that_share_a_corner_stay_joined() {
        let mut a = closed(&[
            (0.0, 0.0, 0.0),
            (10.0, 0.0, 0.0),
            (10.0, 10.0, 0.0),
            (0.0, 10.0, 0.1),
        ]);
        let mut b = closed(&[
            (10.0, 0.0, 0.0),
            (10.0, 10.0, 0.0),
            (10.0, 10.0, 5.0),
            (10.0, 0.0, 5.0),
        ]);
        assert_eq!(flatten_closed_loops(&mut [&mut a, &mut b], 0.5), (2, 0));
        assert!(deviation(&a[..4]) < 1e-6 && deviation(&b[..4]) < 1e-6);
        assert_eq!(a.get(1), b.first(), "the shared corner is one point");
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
