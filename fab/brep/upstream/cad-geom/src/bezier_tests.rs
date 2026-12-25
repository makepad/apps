
    use super::*;

    /// The cubic x = 5 (s³ − 3s), y = 5 s² for s in −3…3 crosses itself at (0, 15), at
    /// s = ±√3, so does it halved at s = 0, where the crossing is between the halves. A wave
    /// that only goes forward does not, nor do a closed diamond's four sides, which do where two
    /// opposite corners are swapped.
    #[test]
    fn a_chain_that_crosses_itself_is_told_from_one_that_does_not() {
        let at = |x: f64, y: f64| HPoint {
            x,
            y,
            z: 0.0,
            w: 1.0,
        };
        let looped = vec![
            at(-90.0, 45.0),
            at(150.0, -15.0),
            at(-150.0, -15.0),
            at(90.0, 45.0),
        ];
        let (first, second) = split(&looped, 0.5);
        assert!(chain_meets_itself(&[looped], false));
        assert!(chain_meets_itself(&[first, second], false));
        let wave = vec![at(0.0, 0.0), at(10.0, 30.0), at(20.0, -30.0), at(30.0, 0.0)];
        assert!(!chain_meets_itself(&[wave], false));
        let corners = [at(1.0, 0.0), at(0.0, 1.0), at(-1.0, 0.0), at(0.0, -1.0)];
        let sides = |order: [usize; 5]| -> Vec<Vec<HPoint>> {
            let p: Vec<HPoint> = order
                .iter()
                .filter_map(|&i| corners.get(i).copied())
                .collect();
            p.windows(2).map(<[HPoint]>::to_vec).collect()
        };
        assert!(!chain_meets_itself(&sides([0, 1, 2, 3, 0]), true));
        assert!(chain_meets_itself(&sides([0, 2, 1, 3, 0]), true));
    }

    fn spans() -> Vec<SpaceBezier> {
        let h = |x: f64, y: f64, z: f64, w: f64| HPoint::weighted(Vec3::new(x, y, z), w);
        vec![
            SpaceBezier::cubic([
                Vec3::new(0.0, 0.0, 0.0),
                Vec3::new(1.0, 2.0, 0.5),
                Vec3::new(3.0, -1.0, 1.5),
                Vec3::new(4.0, 0.25, -2.0),
            ])
            .unwrap(),
            SpaceBezier::new(&[
                h(5.0, 0.0, 0.0, 1.0),
                h(5.0, 5.0, 1.0, std::f64::consts::FRAC_1_SQRT_2),
                h(0.0, 5.0, 2.0, 1.0),
            ])
            .unwrap(),
            SpaceBezier::new(&[
                h(0.0, 0.0, 0.0, 1.0),
                h(1.0, 3.0, 0.0, 2.5),
                h(2.0, -1.0, 4.0, 0.4),
                h(3.5, 2.0, 1.0, 1.3),
                h(5.0, 0.5, -1.0, 0.9),
                h(7.0, 1.0, 0.0, 1.0),
            ])
            .unwrap(),
        ]
    }

    fn bits(v: Vec3) -> [u64; 3] {
        [v.x.to_bits(), v.y.to_bits(), v.z.to_bits()]
    }

    /// The results the adapter's `SpaceBezier` gave before it moved here, to the bit: a cubic,
    /// a rational quarter-turn quadratic and a rational quintic (point, derivative, length, the
    /// point and direction 0.4 of the way along, the polyline within 0.01, the reversed and the
    /// mapped span's length).
    #[test]
    fn results_are_the_adapters_to_the_bit() {
        struct Pin {
            point: [u64; 3],
            derivative: [u64; 3],
            length: u64,
            along: ([u64; 3], [u64; 3]),
            polyline: (usize, [u64; 3]),
            reversed: u64,
            mapped: u64,
        }
        let pins = [
            Pin {
                point: [0x3ff1db22d0e56041, 0x3fe6645a1cac0830, 0x3fdccccccccccccb],
                derivative: [0x40110a3d70a3d70a, 0xbff670a3d70a3d72, 0xc00dfffffffffffd],
                length: 0x4017b81435d924ad,
                along: (
                    [0x3fff1ca0b21c709c, 0x3fdb9dc9a3e22891, 0x3fe044646dca6369],
                    [0x3fecf372ebaeefa3, 0xbfda21d7a54711ce, 0xbfbf1b14897b3d13],
                ),
                polyline: (
                    22,
                    [0x4047000000000000, 0x401bf745d1745d18, 0xbff0ba2e8ba2e8ba],
                ),
                reversed: 0x4017b81435d924ac,
                mapped: 0x40209baf609e473e,
            },
            Pin {
                point: [0x4011f2903643232a, 0x4001a69415f77ee9, 0x3fe1678fbac0fa10],
                derivative: [0xc01cf120febef083, 0x400c7698c463fa2b, 0x400144f88d2d2bd7],
                length: 0x402036b51be673d0,
                along: (
                    [0x40102b1b108af6eb, 0x40078b56c821e95c, 0x3fe8f74d526ffc6c],
                    [0xbfe224013ec41747, 0x3fe8ea479d5b8bcf, 0x3fd138e9f1a6413c],
                ),
                polyline: (
                    11,
                    [0x4040260bfc78a2a1, 0x4042a60bfc78a2a0, 0x4028000000000000],
                ),
                reversed: 0x402036b51be673d0,
                mapped: 0x4021a449ff4a8caf,
            },
            Pin {
                point: [0x3ff5c55f1f8575f5, 0x4000e1431f456cc7, 0x3fdd7247ea4fb6b8],
                derivative: [0x40206baa5c00c69a, 0xc000ff89da00061f, 0xc008dde69c46c2b6],
                length: 0x402193487af59ec3,
                along: (
                    [0x4000244b301cef52, 0x3fff13318dfca0cf, 0x3fe4b222b65df636],
                    [0x3fee41d5cd869fac, 0xbfd289ecda161905, 0x3fc30220becd32d3],
                ),
                polyline: (
                    101,
                    [0x4073257a94e9b557, 0x40632a1d05e37a7b, 0x403b56b9feae3faf],
                ),
                reversed: 0x402193487af59ec2,
                mapped: 0x4022fddef16ef2f4,
            },
        ];
        let spans = spans();
        assert_eq!(spans.len(), pins.len());
        for (s, pin) in spans.iter().zip(pins) {
            let (ap, ad) = s.along(0.4).unwrap();
            let pl = s.polyline(0.01);
            let sum = pl.iter().fold(Vec3::new(0.0, 0.0, 0.0), |a, p| a + *p);
            let m = s.mapped(|p| Vec3::new(p.y + 1.0, -p.x, p.z * 2.0)).unwrap();
            assert_eq!(bits(s.point(0.3).unwrap()), pin.point);
            assert_eq!(bits(s.derivative(0.7).unwrap()), pin.derivative);
            assert_eq!(s.length().unwrap().to_bits(), pin.length);
            assert_eq!((bits(ap), bits(ad)), pin.along);
            assert_eq!((pl.len(), bits(sum)), pin.polyline);
            assert_eq!(s.reversed().length().unwrap().to_bits(), pin.reversed);
            assert_eq!(m.length().unwrap().to_bits(), pin.mapped);
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
