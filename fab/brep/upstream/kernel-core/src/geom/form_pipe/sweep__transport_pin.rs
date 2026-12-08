
    use super::*;

    /// The transport before it moved to `cad-geom`, kept verbatim as the oracle.
    fn oracle(u: Vec3, a: Vec3, b: Vec3) -> Result<Vec3> {
        let dot = a.dot(b).clamp(-1.0, 1.0);
        if dot < -1.0 + 1e-10 {
            return Err(bad("pipe path reverses direction"));
        }
        let axis = a.cross(b);
        let rotated = u + axis.cross(u) + axis.cross(axis.cross(u)) / (1.0 + dot);
        (rotated - b * rotated.dot(b))
            .normalized()
            .ok_or_else(|| bad("pipe frame lost a perpendicular direction"))
    }

    #[test]
    fn transport_matches_the_kernel_code_it_came_from_bit_for_bit() {
        let mut seed = 0x1234_5678_9abc_def1_u64;
        let mut next = move || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed >> 11) as f64 / (1u64 << 53) as f64 * 2.0 - 1.0
        };
        let unit = |v: Vec3| v.normalized().unwrap_or(Vec3::Z);
        let bits = |r: Result<Vec3>| {
            r.map(|v| v.to_array().map(f64::to_bits))
                .map_err(|e| e.to_string())
        };
        for case in 0..20_000 {
            let a = unit(Vec3::new(next(), next(), next()));
            let mut b =
                unit(a + Vec3::new(next(), next(), next()) * [1e-9, 1e-3, 0.3, 2.0][case % 4]);
            if case % 97 == 0 {
                b = -a;
            }
            let mut u = a.cross(Vec3::new(next(), next(), next()));
            if case % 89 == 0 {
                u = b;
            }
            assert_eq!(
                bits(transport(u, a, b)),
                bits(oracle(u, a, b)),
                "{u:?} {a:?} {b:?}"
            );
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
