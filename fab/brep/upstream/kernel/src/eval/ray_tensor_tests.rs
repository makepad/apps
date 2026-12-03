
    use super::*;

    #[test]
    fn triangle_bounds_keep_tiny_crossings_and_reject_parallel_misses() {
        let vertices = [[0.0, 0.0, 1.0], [1e-12, 0.0, 1.0], [0.0, 1e-12, 1.0]];
        assert!(ray_meets_triangle_bounds(
            vertices,
            [1e-13, 1e-13, 0.0],
            [0.0, 0.0, 1.0]
        ));
        assert!(!ray_meets_triangle_bounds(
            vertices,
            [1e-11, 1e-13, 0.0],
            [0.0, 0.0, 1.0]
        ));
        assert!(!ray_meets_triangle_bounds(
            vertices,
            [1e-13, 1e-13, 2.0],
            [0.0, 0.0, 1.0]
        ));
    }

    fn plane(f: impl Fn(f64, f64) -> [f64; 3]) -> [[f64; 4]; 4] {
        [[0.0, 0.0], [1.0, 0.0], [0.0, 1.0], [1.0, 1.0]].map(|[u, v]| {
            let [x, y, z] = f(u, v);
            [x, y, z, 1.0]
        })
    }

    fn run(
        degree: [usize; 2],
        controls: &[[f64; 4]],
        origin: [f64; 3],
        direction: [f64; 3],
        ray: [f64; 2],
    ) -> RayProof {
        prove(degree, controls, origin, direction, ray, &mut 1_000_000).unwrap()
    }

    fn contains_hit(proof: RayProof, expected: [f64; 3]) {
        let RayProof::Unique { uv, depth } = proof else {
            panic!("expected unique hit, got {proof:?}")
        };
        for ([lo, hi], value) in uv.into_iter().chain([depth]).zip(expected) {
            assert!(
                lo <= value && value <= hi,
                "{lo:.16e}..{hi:.16e} excludes {value:.16e}"
            );
            assert!(hi - lo < 1e-7, "enclosure too wide: {lo:.16e}..{hi:.16e}");
        }
    }

    #[test]
    fn affine_tile_certifies_depth_along_negative_nonunit_and_oblique_rays() {
        let p = plane(|u, v| [u, v, 2.0 + u + 2.0 * v]);
        contains_hit(
            run(
                [1, 1],
                &p,
                [0.25, 0.75, 10.0],
                [0.0, 0.0, -2.0],
                [0.0, 10.0],
            ),
            [0.25, 0.75, 3.125],
        );
        let flat = plane(|u, v| [u, v, 3.0]);
        contains_hit(
            run(
                [1, 1],
                &flat,
                [-0.25, 0.5, 0.0],
                [0.5, 0.25, 3.0],
                [0.0, 2.0],
            ),
            [0.25, 0.75, 1.0],
        );
        let side = plane(|u, v| [3.0, u, v]);
        contains_hit(
            run(
                [1, 1],
                &side,
                [0.0, -0.25, 0.5],
                [3.0, 0.5, 0.25],
                [0.0, 2.0],
            ),
            [0.25, 0.75, 1.0],
        );
    }

    #[test]
    fn rational_coefficients_keep_the_homogeneous_uv_and_depth() {
        // x = 3u/(1+2u), y = v and z = 2+2v.
        let p = [
            [0.0, 0.0, 2.0, 1.0],
            [3.0, 0.0, 6.0, 3.0],
            [0.0, 1.0, 4.0, 1.0],
            [3.0, 3.0, 12.0, 3.0],
        ];
        contains_hit(
            run([1, 1], &p, [0.5, 0.75, 0.0], [0.0, 0.0, 1.0], [0.0, 5.0]),
            [0.25, 0.75, 3.5],
        );
    }

    #[test]
    fn curved_tensor_hit_is_certified_inside_a_narrow_depth_interval() {
        let quadratic = [0.0, 0.0, 1.0, 3.0];
        let gain = 0.125;
        let controls: [[f64; 4]; 16] = std::array::from_fn(|index| {
            let (i, j) = (index % 4, index / 4);
            let (x, y) = (i as f64, j as f64);
            [
                x + gain * quadratic[i] * y,
                y + gain * x * quadratic[j],
                2.0 + x + 2.0 * y + x * y * 0.5,
                1.0,
            ]
        });
        let (u, v) = (0.375, 0.625);
        let origin = [
            3.0 * u + 9.0 * gain * u * u * v,
            3.0 * v + 9.0 * gain * u * v * v,
            0.0,
        ];
        let depth = 2.0 + 3.0 * u + 6.0 * v + 4.5 * u * v;
        let direction = [0.0, 0.0, 1.0];
        contains_hit(
            run(
                [3, 3],
                &controls,
                origin,
                direction,
                [depth - 0.01, depth + 0.01],
            ),
            [u, v, depth],
        );
        assert_eq!(
            run(
                [3, 3],
                &controls,
                origin,
                direction,
                [depth + 0.01, depth + 0.02]
            ),
            RayProof::Miss
        );
    }

    fn fold(x: [f64; 3]) -> [[f64; 4]; 6] {
        std::array::from_fn(|i| [x[i % 3], (i / 3) as f64, (i % 3) as f64 * 0.5, 1.0])
    }

    #[test]
    fn folded_surface_uses_the_segment_to_qualify_one_root_or_neither() {
        // x = (u-3/16)(u-13/16), y = v and z = u.
        let k = 39.0 / 256.0;
        let p = fold([k, k - 0.5, k]);
        let (origin, dir) = ([0.0, 0.375, 0.0], [0.0, 0.0, 1.0]);
        contains_hit(
            run([2, 1], &p, origin, dir, [0.0, 0.5]),
            [0.1875, 0.375, 0.1875],
        );
        contains_hit(
            run([2, 1], &p, origin, dir, [0.5, 1.0]),
            [0.8125, 0.375, 0.8125],
        );
        assert_eq!(run([2, 1], &p, origin, dir, [0.25, 0.75]), RayProof::Miss);
        assert_eq!(
            run([2, 1], &p, origin, dir, [0.0, 1.0]),
            RayProof::Unresolved
        );
    }

    #[test]
    fn tangent_contact_cannot_become_a_miss_or_a_transverse_hit() {
        // x = (u-0.5)^2, a double root at a subdivision seam.
        let p = fold([0.25, -0.25, 0.25]);
        let dir = [0.0, 0.0, 1.0];
        assert_eq!(
            run([2, 1], &p, [0.0, 0.375, 0.0], dir, [0.0, 1.0]),
            RayProof::Unresolved
        );
        assert_eq!(
            run([2, 1], &p, [-0.0001, 0.375, 0.0], dir, [0.0, 1.0]),
            RayProof::Miss
        );
        assert_eq!(
            run([2, 1], &p, [0.0001, 0.375, 0.0], dir, [0.0, 1.0]),
            RayProof::Unresolved
        );
    }

    #[test]
    fn adjoining_tile_boundary_is_neither_a_duplicate_hit_nor_an_empty_space_click() {
        let left = plane(|u, v| [u - 1.0, v, 1.0]);
        let right = plane(|u, v| [u, v, 1.0]);
        let (origin, dir) = ([0.0, 0.375, 0.0], [0.0, 0.0, 1.0]);
        assert_eq!(
            run([1, 1], &left, origin, dir, [0.0, 2.0]),
            RayProof::Unresolved
        );
        assert_eq!(
            run([1, 1], &right, origin, dir, [0.0, 2.0]),
            RayProof::Unresolved
        );
        contains_hit(
            run([1, 1], &right, [0.5, 0.5, 0.0], dir, [0.0, 2.0]),
            [0.5, 0.5, 1.0],
        );
    }

    #[test]
    fn depth_endpoint_and_line_coincidence_are_conservative() {
        let p = plane(|u, v| [u, v, 1.0]);
        let dir = [0.0, 0.0, 1.0];
        assert_eq!(
            run([1, 1], &p, [0.25, 0.375, 0.0], dir, [1.01, 2.0]),
            RayProof::Miss
        );
        assert_eq!(
            run([1, 1], &p, [0.25, 0.375, 0.0], dir, [1.0, 2.0]),
            RayProof::Unresolved
        );
        assert_eq!(
            run([1, 1], &p, [0.0, 0.375, 1.0], [1.0, 0.0, 0.0], [0.0, 2.0]),
            RayProof::Unresolved
        );
    }

    #[test]
    fn rounded_split_stores_both_sides_of_an_unrepresentable_midpoint() {
        let [a, b] = [1.0_f64, 1.0_f64.next_up()].map(Interval::point);
        let net = [[a; 4], [b; 4], [a; 4], [b; 4]];
        let search = Search {
            size: [2, 2],
            segment: Interval::UNIT,
        };
        let [left, right] = search.split(&net, 0, &mut 1_000).unwrap();
        for mid in [left[1], left[3], right[0], right[2]].iter().flatten() {
            assert!(mid.lo <= a.lo && b.hi <= mid.hi);
        }
    }

    #[test]
    fn malformed_input_overflow_and_budget_exhaustion_never_produce_false_misses() {
        let p = plane(|u, v| [u, v, 1.0]);
        let (origin, dir, ray) = ([0.25, 0.375, 0.0], [0.0, 0.0, 1.0], [0.0, 2.0]);
        assert_eq!(
            prove([1, 1], &p, origin, dir, ray, &mut 100),
            Err(ProofError::WorkExhausted)
        );
        assert_eq!(
            prove([1, 1], &p, origin, [0.0; 3], ray, &mut 1_000),
            Err(ProofError::InvalidRay)
        );
        assert_eq!(
            prove([usize::MAX, 1], &p, origin, dir, ray, &mut 1_000),
            Err(ProofError::InvalidTile)
        );
        assert_eq!(
            prove([1, 1], &p[..3], origin, dir, ray, &mut 1_000),
            Err(ProofError::InvalidTile)
        );
        let mut invalid = p;
        invalid[2][3] = 0.0;
        assert_eq!(
            prove([1, 1], &invalid, origin, dir, ray, &mut 1_000),
            Err(ProofError::InvalidTile)
        );
        let large = plane(|u, v| [(u - 0.5) * f64::MAX, v, 1.0]);
        assert_eq!(
            run([1, 1], &large, [0.0, 0.375, 0.0], [0.0, 0.0, 4.0], ray),
            RayProof::Unresolved
        );
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
