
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

    #[test]
    fn fused_word_and_chunk_paths_match_byte_by_byte_reference() {
        // Pure reference polynomial over F_{2^61 - 1} matching the original byte-by-byte stream.
        fn reference_digest(stream: &[u8]) -> ContentId {
            let mut acc = [0u64; 2];
            let mut pending = 0u64;
            let mut held = 0u32;
            let step = |acc: &mut [u64; 2], m: u64| {
                for (a, &k) in acc.iter_mut().zip(&KEYS) {
                    let v = mul_mod(*a, k) + m;
                    *a = if v >= P { v - P } else { v };
                }
            };
            for &b in stream {
                pending |= u64::from(b) << (8 * held);
                held += 1;
                if held == 4 {
                    step(&mut acc, pending);
                    pending = 0;
                    held = 0;
                }
            }
            if held > 0 {
                step(&mut acc, pending);
            }
            step(&mut acc, reduce(stream.len() as u64));
            let [a, b] = acc.map(|x| if x >= P { x - P } else { x });
            (u128::from(a) << 64) | u128::from(b)
        }

        // Check every starting alignment held in 0..4 across u8, u32, u64, u128, f64s, and bytes.
        for lead_len in 0..=4usize {
            let lead: Vec<u8> = (0..lead_len)
                .map(|i| 0xA1u8.wrapping_add(i as u8))
                .collect();
            let mut raw = Vec::new();
            let mut d = Digest::new();
            for &b in &lead {
                d.write_u8(b);
                raw.push(b);
            }
            let x32 = 0xDEAD_BEEFu32;
            d.u32(x32);
            raw.extend_from_slice(&x32.to_le_bytes());

            let x64 = 0x0123_4567_89AB_CDEFu64;
            d.u64(x64);
            raw.extend_from_slice(&x64.to_le_bytes());

            let x128 = 0xFEDC_BA98_7654_3210_1122_3344_5566_7788u128;
            d.u128(x128);
            raw.extend_from_slice(&x128.to_le_bytes());

            let fs = [1.25f64, -0.0, f64::MAX, 3.5, -7.125];
            d.f64s(&fs);
            raw.extend_from_slice(&(fs.len() as u64).to_le_bytes());
            for &f in &fs {
                raw.extend_from_slice(&f.to_bits().to_le_bytes());
            }

            let blob: Vec<u8> = (0..37u8).map(|i| i.wrapping_mul(29)).collect();
            d.bytes(&blob);
            raw.extend_from_slice(&blob);

            assert_eq!(d.finish(), reference_digest(&raw), "lead_len={lead_len}");
        }

        // Check Hasher::write_* matches native-endian byte stream for all alignments.
        for lead_len in 0..=3usize {
            let lead: Vec<u8> = (0..lead_len).map(|i| 0x33 + i as u8).collect();
            let mut d = Digest::new();
            let mut raw = Vec::new();
            d.write(&lead);
            raw.extend_from_slice(&lead);
            d.write_u8(0x7F);
            raw.push(0x7F);
            d.write_u32(0x1357_9BDF);
            raw.extend_from_slice(&0x1357_9BDFu32.to_ne_bytes());
            d.write_u64(0xCAFE_BABE_1234_5678);
            raw.extend_from_slice(&0xCAFE_BABE_1234_5678u64.to_ne_bytes());
            d.write_u128(0x0102_0304_0506_0708_090A_0B0C_0D0E_0F10);
            raw.extend_from_slice(&0x0102_0304_0506_0708_090A_0B0C_0D0E_0F10u128.to_ne_bytes());
            d.write_usize(0x4242);
            raw.extend_from_slice(&0x4242usize.to_ne_bytes());
            assert_eq!(
                d.finish(),
                reference_digest(&raw),
                "hasher lead_len={lead_len}"
            );
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
