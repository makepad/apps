
    use super::*;

    /// The projection test as it read before the hull stopped early: both whole
    /// projections, then the gap.
    fn whole_fold_disjoint(k: &Kernel, a: &NativeSupport<'_>, b: &NativeSupport<'_>) -> bool {
        let ((Geometry::Hull(hull), _) | (_, Geometry::Hull(hull))) = (&a.geometry, &b.geometry)
        else {
            unreachable!()
        };
        let mut best = Vec3::ZERO;
        let mut largest = 0.0;
        for triple in hull.windows(3) {
            let [(p, _), (q, _), (r, _)] = triple else {
                continue;
            };
            let candidate = (*q - *p).cross(*r - *p);
            let length = candidate.length();
            if length.is_finite() && length > largest {
                largest = length;
                best = candidate;
            }
        }
        let Some(axis) = best.unitize().ok().and_then(|n| unit(xyz(n))) else {
            return false;
        };
        let origin = a.origin().unwrap();
        let (Some(pa), Some(pb)) = (a.project(origin, axis), b.project(origin, axis)) else {
            return false;
        };
        let gap = pa - pb;
        let size = a.size().max(b.size());
        gap.is_finite() && size.is_finite() && gap.mig() > coincidence_reach_3d(k, 0.0, 0.0, size)
    }

    #[allow(clippy::cast_precision_loss)]
    fn fraction(state: u64) -> f64 {
        (state >> 11) as f64 / (1_u64 << 53) as f64
    }

    #[test]
    fn a_hull_stopped_early_answers_as_its_whole_projection() {
        let k = Kernel::default();
        let mut state = 0x9e37_79b9_7f4a_7c15_u64;
        let mut next = move || {
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1);
            fraction(state)
        };
        let (mut apart, mut near) = (0, 0);
        for case in 0..4000 {
            let count = 3 + case % 9;
            // a roughly planar hull (the normal comes from its triples) at a height
            // from far below to through the point
            let height = (next() - 0.7) * 2e-6 * f64::from(1 << (case % 12));
            let hull: Vec<(Point3, f64)> = (0..count)
                .map(|_| {
                    let p = Point3::new(next() * 10.0, next() * 10.0, height + next() * 1e-7);
                    (p, next() * 1e-8)
                })
                .collect();
            let point = NativeSupport::point(Point3::new(next() * 10.0, next() * 10.0, 0.0));
            let support = NativeSupport {
                geometry: Geometry::Hull(hull),
                owner_zone: None,
            };
            let expected = whole_fold_disjoint(&k, &point, &support);
            assert_eq!(
                point.disjoint(&k, 0.0, &support, 0.0),
                expected,
                "case {case}"
            );
            assert_eq!(
                support.disjoint(&k, 0.0, &point, 0.0),
                whole_fold_disjoint(&k, &support, &point),
                "case {case} reversed"
            );
            if expected {
                apart += 1;
            } else {
                near += 1;
            }
        }
        assert!(apart > 500 && near > 500, "apart {apart}, near {near}");
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
