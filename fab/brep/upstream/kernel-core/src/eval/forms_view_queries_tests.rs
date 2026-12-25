
    use super::*;

    /// The kernel's ray frame before it moved to `cad_geom::ray_frame`, verbatim.
    mod oracle {
        use crate::Vec3;

        /// A ray in the frame of a watertight triangle test: its dominant axis becomes z; x and
        /// y follow it cyclically, swapped to keep the frame right-handed when the ray runs towards −z.
        pub struct RayFrame {
            o: Vec3,
            kx: usize,
            ky: usize,
            kz: usize,
            s: [f64; 3],
        }

        fn comp(v: Vec3, k: usize) -> f64 {
            match k {
                0 => v.x,
                1 => v.y,
                _ => v.z,
            }
        }

        impl RayFrame {
            /// `None` for a direction that is zero or not finite.
            pub fn new(o: Vec3, dir: Vec3) -> Option<RayFrame> {
                let a = [dir.x.abs(), dir.y.abs(), dir.z.abs()];
                let kz = if a[0] >= a[1] && a[0] >= a[2] {
                    0
                } else if a[1] >= a[2] {
                    1
                } else {
                    2
                };
                let dz = comp(dir, kz);
                if !(dz.is_finite() && dz != 0.0) {
                    return None;
                }
                let (mut kx, mut ky) = ((kz + 1) % 3, (kz + 2) % 3);
                if dz < 0.0 {
                    std::mem::swap(&mut kx, &mut ky);
                }
                Some(RayFrame {
                    o,
                    kx,
                    ky,
                    kz,
                    s: [comp(dir, kx) / dz, comp(dir, ky) / dz, 1.0 / dz],
                })
            }

            /// A vertex in the ray's frame: (x, y) across the ray, z scaled along it.
            fn frame(&self, p: Vec3) -> (f64, f64, f64) {
                let q = p - self.o;
                let z = comp(q, self.kz);
                (
                    comp(q, self.kx) - self.s[0] * z,
                    comp(q, self.ky) - self.s[1] * z,
                    self.s[2] * z,
                )
            }

            /// The distance along the ray to triangle `[pa, pb, pc]` (`None`: missed, or not in front).
            pub fn hit(&self, [pa, pb, pc]: [Vec3; 3]) -> Option<f64> {
                let ((ax, ay, az), (bx, by, bz), (cx, cy, cz)) =
                    (self.frame(pa), self.frame(pb), self.frame(pc));
                let u = cx * by - cy * bx;
                let v = ax * cy - ay * cx;
                let w = bx * ay - by * ax;
                if (u < 0.0 || v < 0.0 || w < 0.0) && (u > 0.0 || v > 0.0 || w > 0.0) {
                    return None;
                }
                let det = u + v + w;
                if det == 0.0 {
                    return None;
                }
                let t = (u * az + v * bz + w * cz) / det;
                (t.is_finite() && t > 1e-9).then_some(t)
            }
        }
    }

    #[test]
    fn ray_frame_matches_the_kernel_code_it_came_from_bit_for_bit() {
        let mut seed = 0x2545_f491_4f6c_dd1d_u64;
        let mut next = move || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed >> 11) as f64 / (1u64 << 53) as f64 * 2.0 - 1.0
        };
        let special = [0.0, -0.0, f64::NAN, f64::INFINITY, 1e-300, 1e300];
        let mut hits = 0;
        for case in 0..20_000 {
            let scale = [1e-6, 1e-3, 1.0, 1e3, 1e6][case % 5];
            let mut v = || Vec3::new(next() * scale, next() * scale, next() * scale);
            let (o, mut dir) = (v(), v());
            if case % 30 == 0 {
                dir.y = special[case / 30 % special.len()];
            }
            if case % 7 == 0 {
                dir.x = 0.0;
            }
            let triangle = [v(), v(), v()];
            let ours = RayFrame::new(o.to_array(), dir.to_array());
            let theirs = oracle::RayFrame::new(o, dir);
            assert_eq!(ours.is_some(), theirs.is_some(), "case {case}");
            if let (Some(ours), Some(theirs)) = (ours, theirs) {
                let hit = ours.hit(triangle.map(Vec3::to_array));
                hits += usize::from(hit.is_some());
                assert_eq!(
                    hit.map(f64::to_bits),
                    theirs.hit(triangle).map(f64::to_bits),
                    "case {case}"
                );
            }
        }
        assert!(hits > 200, "{hits}");
    }

    const ORTHO: Projection = Projection {
        matrix: [
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
            [0.0, 0.0, 0.0, 1.0],
        ],
        origin: [10.0, 20.0],
        size: [800.0, 600.0],
    };

    #[test]
    fn projected_curve_reports_its_source_fraction() {
        let hits = curve_hits(ORTHO, [315.0, 320.0], 9.0, |t| {
            Some(Vec3::new(t - 0.5, 0.0, 0.0))
        });
        let hit = hits.first().unwrap();
        assert!((hit.fraction - 0.2625).abs() < 1e-6);
        assert!(hit.point.dist(Vec3::new(-0.2375, 0.0, 0.0)) < 1e-6);
        assert!(curve_hits(ORTHO, [315.0, 340.0], 9.0, |t| Some(Vec3::new(
            t - 0.5,
            0.0,
            0.0
        )))
        .is_empty());
    }

    #[test]
    fn projected_segment_witness_uses_clip_weights() {
        let mut perspective = ORTHO;
        perspective.matrix[2][3] = 1.0;
        perspective.matrix[3][3] = 0.0;
        let [start, end] = [Vec3::new(-1.0, 0.0, 2.0), Vec3::new(5.0, 0.0, 10.0)];
        let screen_midpoint = [410.0, 320.0];
        let hit = segment_hit(perspective, screen_midpoint, [start, end]).unwrap();
        assert_eq!(hit.distance2, 0.0);
        assert!((hit.fraction - 1.0 / 6.0).abs() < 1e-12);
        assert_eq!(perspective.screen(hit.point), Some(screen_midpoint));
        let reverse = segment_hit(perspective, screen_midpoint, [end, start]).unwrap();
        assert!(reverse.point.dist(hit.point) < 1e-12);
        let orthographic = segment_hit(ORTHO, [1_210.0, 320.0], [start, end]).unwrap();
        assert_eq!(orthographic.fraction, 0.5);
        assert_eq!(orthographic.point, Vec3::new(2.0, 0.0, 6.0));
    }

    #[test]
    fn projected_bounds_refuse_a_truncated_candidate_list() {
        let left = Bounds {
            min: Vec3::new(-0.8, -0.2, 0.0),
            max: Vec3::new(-0.4, 0.2, 0.0),
        };
        let right = Bounds {
            min: Vec3::new(0.4, -0.2, 0.0),
            max: Vec3::new(0.8, 0.2, 0.0),
        };
        let mut boxes = vec![right; 9];
        boxes.extend([left, left]);
        let index = BoundsIndex::new(boxes).unwrap();
        assert_eq!(index.candidates(ORTHO, [170.0, 320.0], 9.0, 1), None);
        assert_eq!(
            index.candidates(ORTHO, [170.0, 320.0], 9.0, 2),
            Some(vec![9, 10])
        );
        assert_eq!(
            index.candidates(ORTHO, [410.0, 320.0], 9.0, 1),
            Some(Vec::new())
        );
    }

    #[test]
    fn exact_context_ray_preserves_a_touching_support() {
        let point = Vec3::new(1.0, 0.0, 10.0);
        let view = visibility(point, Vec3::ZERO, Vec3::Z, Vec3::X * 0.01, 0.05, true).unwrap();
        assert!((view.origin + view.direction * view.context_depth).dist(point) < 1e-12);
        assert!(!occludes(
            view.origin,
            view.context_depth,
            view.context_depth
        ));
        assert!(occludes(
            view.origin,
            view.context_depth,
            view.context_depth - 1e-6
        ));
        assert!(own_surface_visible(view.depth, view.tolerance, Some(9.95)));
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
