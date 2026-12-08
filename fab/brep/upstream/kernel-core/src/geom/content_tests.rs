
    use super::*;
    use crate::primitive::api_primitives::{create_box, create_cylinder, create_sphere};
    use crate::topology::Brep;
    use crate::{Kernel, Point3};

    /// The keys are pi's first two fraction words reduced mod `P`, and the folds reduce.
    #[test]
    fn the_keys_and_the_reduction_are_mod_p() {
        assert_eq!(KEYS, [0x243f_6a88_85a3_08d3 % P, 0x1319_8a2e_0370_7344 % P]);
        assert!(KEYS.iter().all(|&k| k > 0 && k < P));
        for x in [
            0,
            1,
            P - 1,
            P,
            P + 1,
            u64::MAX,
            1 << 61,
            0x0123_4567_89ab_cdef,
        ] {
            assert_eq!(reduce(x), x % P, "{x:#x}");
        }
        for (a, b) in [(P - 1, P - 1), (P, 5), (1 << 60, 3), (P - 1, 2)] {
            let want = (u128::from(a) * u128::from(b) % u128::from(P)) as u64;
            assert_eq!(reduce(mul_mod(a, b)), want, "{a:#x} * {b:#x}");
        }
    }

    /// A word is the same bytes wherever it falls in the stream, so the word path and the
    /// byte path give one digest; a different stream, or the same bytes cut shorter, does not.
    #[test]
    fn the_digest_is_of_the_byte_stream() {
        let words = |xs: &[u64], lead: &[u8]| {
            let mut d = Digest::new();
            d.bytes(lead);
            for &x in xs {
                d.u64(x);
            }
            d.finish()
        };
        let bytes = |xs: &[u64], lead: &[u8]| {
            let mut d = Digest::new();
            d.bytes(lead);
            for &x in xs {
                d.bytes(&x.to_le_bytes());
            }
            d.finish()
        };
        let xs = [1u64, u64::MAX, 0, 1 << 61, 0x0123_4567_89ab_cdef];
        assert_eq!(words(&xs, &[]), bytes(&xs, &[]));
        assert_eq!(words(&xs, &[7, 8, 9]), bytes(&xs, &[7, 8, 9]));
        assert_ne!(words(&xs, &[]), words(&xs[..4], &[]));
        assert_ne!(words(&[0], &[]), words(&[0, 0], &[]));
        assert_ne!(words(&[0], &[]), Digest::new().finish());
        assert_ne!(words(&[1, 2], &[]), words(&[2, 1], &[]));
        let mut z = Digest::new();
        z.f64(0.0);
        let mut nz = Digest::new();
        nz.f64(-0.0);
        assert_ne!(z.finish(), nz.finish());
    }

    /// The digests of a body's face surfaces and edge curves, in arena order.
    fn digests(b: &Brep) -> (Vec<Option<ContentId>>, Vec<Option<ContentId>>) {
        let faces = b
            .faces()
            .iter()
            .map(|(_, f)| {
                f.surface
                    .as_ref()
                    .and_then(crate::surface::surface::Surface::content_id)
            })
            .collect();
        let edges = b
            .edges()
            .iter()
            .map(|(_, e)| {
                e.curve
                    .as_ref()
                    .and_then(crate::curve::curve::Curve::content_id)
            })
            .collect();
        (faces, edges)
    }

    #[test]
    fn a_body_built_twice_has_the_same_digests() {
        type Make = fn(&mut Kernel) -> crate::Result<Brep>;
        let mut k = Kernel::default();
        let makers: [(Make, bool); 3] = [
            (
                |k| create_box(k, Point3::new(1.0, -2.0, 3.0), 10.0, 20.0, 30.0),
                true,
            ),
            (
                |k| create_cylinder(k, Point3::new(0.0, 0.0, 0.0), 4.0, 7.0),
                true,
            ),
            (|k| create_sphere(k, Point3::new(0.0, 1.0, 0.0), 3.0), false),
        ];
        for (make, every_edge) in makers {
            let a = make(&mut k).unwrap();
            let b = make(&mut k).unwrap();
            let (fa, ea) = digests(&a);
            assert!(fa.iter().all(Option::is_some), "{fa:?}");
            if every_edge {
                assert!(ea.iter().all(Option::is_some), "{ea:?}");
            }
            assert_eq!(digests(&a), digests(&b));
        }
    }

    #[test]
    fn a_copy_has_its_value_s_digest() {
        let mut k = Kernel::default();
        let a = create_cylinder(&mut k, Point3::new(0.0, 0.0, 0.0), 4.0, 7.0).unwrap();
        for (_, f) in a.faces().iter() {
            let s = f.surface.as_ref().unwrap();
            assert_eq!(s.clone().content_id(), s.content_id());
        }
        for (_, e) in a.edges().iter() {
            let c = e.curve.as_ref().unwrap();
            assert_eq!(c.clone().content_id(), c.content_id());
        }
    }

    #[test]
    fn another_shape_has_other_digests() {
        let mut k = Kernel::default();
        let a = create_box(&mut k, Point3::new(0.0, 0.0, 0.0), 1.0, 1.0, 1.0).unwrap();
        let b = create_box(&mut k, Point3::new(0.0, 0.0, 0.0), 1.0, 1.0, 1.0 + 1e-12).unwrap();
        let (fa, ea) = digests(&a);
        let (fb, eb) = digests(&b);
        // the top face and the four vertical edges moved; their digests differ
        assert_ne!(fa, fb);
        assert_ne!(ea, eb);
        let shared_faces = fa.iter().filter(|d| fb.contains(d)).count();
        assert!(shared_faces < fa.len(), "{shared_faces}");
    }

    #[test]
    fn a_float_is_written_bit_for_bit() {
        let id = |x: f64| {
            let mut d = Digest::new();
            d.f64(x);
            d.finish()
        };
        assert_ne!(id(0.0), id(-0.0));
        assert_ne!(id(1.0), id(1.0 + f64::EPSILON));
        assert_eq!(id(0.5), id(0.5));
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
