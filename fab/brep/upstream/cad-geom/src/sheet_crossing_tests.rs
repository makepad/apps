
    use super::*;

    /// A sheet on the plane y = x (its parameters (u, v) at (u, u, v), 0 to 2 each way, normal
    /// (1, -1, 0) / sqrt 2) read against the face z-free plane x = 1 for |y| and |z| under 5
    /// (normal +x): they cross along the line (1, 1, v), at 45 degrees. A sheet on the plane
    /// x = 3 never reaches the face, and one on the face's own plane, x = 1 + 1e-12, lies on it.
    struct Planes {
        sheet: fn([f64; 2]) -> [f64; 3],
        du: [f64; 3],
        dv: [f64; 3],
    }

    impl SheetQueries for Planes {
        type Error = ();
        fn point(&self, uv: [f64; 2]) -> Option<[f64; 3]> {
            Some((self.sheet)(uv))
        }
        fn partials(&self, _: [f64; 2]) -> Option<([f64; 3], [f64; 3])> {
            Some((self.du, self.dv))
        }
        fn inside(&mut self, _: [f64; 3]) -> Result<bool, ()> {
            Ok(true)
        }
        fn nearest(&mut self, p: [f64; 3]) -> Result<Nearest, ()> {
            Ok((p[1].abs() < 5.0 && p[2].abs() < 5.0)
                .then_some(([1.0, p[1], p[2]], [1.0, 0.0, 0.0])))
        }
    }

    #[test]
    fn a_sheet_through_a_face_crosses_it_where_they_meet_and_one_beside_it_never_does() {
        let mut diagonal = Planes {
            sheet: |[u, v]| [u, u, v],
            du: [1.0, 1.0, 0.0],
            dv: [0.0, 0.0, 1.0],
        };
        let found = crossings_on_grid(
            &mut diagonal,
            [[0.0, 2.0], [0.0, 2.0]],
            8,
            1e-9,
            0.999_847_695_156_391,
        )
        .unwrap();
        assert!(!found.is_empty());
        for c in &found {
            assert!(
                (c[0] - 1.0).abs() < 1e-15
                    && (c[1] - 1.0).abs() < 1e-9
                    && (0.0..=2.0).contains(&c[2]),
                "{c:?}"
            );
        }
        let mut apart = Planes {
            sheet: |[u, v]| [3.0, u, v],
            du: [0.0, 1.0, 0.0],
            dv: [0.0, 0.0, 1.0],
        };
        assert!(
            crossings_on_grid(&mut apart, [[0.0, 2.0], [0.0, 2.0]], 8, 1e-9, 0.9998)
                .unwrap()
                .is_empty()
        );
        let mut on = Planes {
            sheet: |[u, v]| [1.0 + 1e-12, u, v],
            du: [0.0, 1.0, 0.0],
            dv: [0.0, 0.0, 1.0],
        };
        assert!(
            crossings_on_grid(&mut on, [[0.0, 2.0], [0.0, 2.0]], 8, 1e-9, 0.9998)
                .unwrap()
                .is_empty()
        );
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
