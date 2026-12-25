
    use super::*;
    use std::f64::consts::FRAC_1_SQRT_2;

    const R: f64 = 5.0;

    /// 20 mm along +X, a quarter turn of radius [`R`] about Z to +Y, and 20 mm along +Y.
    fn corner() -> Vec<PathSpan> {
        let a = Vec3::new(20.0, 0.0, 0.0);
        let center = Vec3::new(20.0, R, 0.0);
        let end = Vec3::new(20.0 + R, R, 0.0);
        vec![
            PathSpan::Line {
                a: Vec3::ZERO,
                b: a,
            },
            PathSpan::Arc {
                a,
                center,
                axis: Vec3::Z,
                angle: FRAC_PI_2,
            },
            PathSpan::Line {
                a: end,
                b: end + Vec3::new(0.0, 20.0, 0.0),
            },
        ]
    }

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-9
    }

    #[test]
    fn a_ribbon_takes_a_corner_flat_when_its_face_looks_into_the_bend() {
        // The bend turns in XY: a face normal in XY (square to Z) bends the ribbon over its face.
        let path = corner();
        let lay = lay(
            &path,
            &[
                Hold::Joint {
                    span: 0,
                    normal: Vec3::Y,
                },
                Hold::Arc {
                    span: 1,
                    normal: None,
                },
            ],
        )
        .unwrap();
        assert_eq!(lay.bends.len(), 1);
        assert!(close(lay.bends[0].edgewise, 0.0), "{:?}", lay.bends);
        assert!(close(lay.bends[0].radius, R));
        assert!(!lay.twisted(), "{:?}", lay.twists);
        // Along the last straight the face looks back along -X, its width along Z.
        let end = lay.station(2, 1.0).unwrap();
        assert!(close(end.normal.x.abs(), 1.0), "{end:?}");
        assert!(close(end.width.z.abs(), 1.0), "{end:?}");
    }

    #[test]
    fn a_ribbon_standing_on_its_edge_through_a_corner_bends_edgewise() {
        let path = corner();
        let on_edge = lay(
            &path,
            &[
                Hold::Joint {
                    span: 0,
                    normal: Vec3::Z,
                },
                Hold::Arc {
                    span: 1,
                    normal: Some(Vec3::Z),
                },
            ],
        )
        .unwrap();
        assert!(
            close(on_edge.bends[0].edgewise, FRAC_PI_2),
            "{:?}",
            on_edge.bends
        );
        // Held halfway between Z and the bend's inward direction, it leans by 45°.
        let inward = Vec3::new(-FRAC_1_SQRT_2, FRAC_1_SQRT_2, 0.0);
        let leaning = lay(
            &path,
            &[Hold::Arc {
                span: 1,
                normal: Some(Vec3::Z + inward),
            }],
        )
        .unwrap();
        assert!(
            close(leaning.bends[0].edgewise, PI / 4.0),
            "{:?}",
            leaning.bends
        );
    }

    #[test]
    fn twist_between_two_held_normals_is_spread_evenly() {
        let path = vec![PathSpan::Line {
            a: Vec3::ZERO,
            b: Vec3::new(40.0, 0.0, 0.0),
        }];
        let lay = lay(
            &path,
            &[
                Hold::Joint {
                    span: 0,
                    normal: Vec3::Z,
                },
                Hold::Joint {
                    span: 1,
                    normal: Vec3::Y,
                },
            ],
        )
        .unwrap();
        assert_eq!(lay.twists.len(), 1);
        let twist = lay.twists[0];
        assert!(
            close(twist.angle.abs(), FRAC_PI_2) && close(twist.length, 40.0),
            "{twist:?}"
        );
        // A quarter of the way, the face has turned a quarter of the twist.
        let quarter = lay.station(0, 0.25).unwrap();
        let turned = PI / 8.0;
        assert!(
            close(quarter.normal.z, crate::det::cos(turned))
                && close(quarter.normal.y.abs(), crate::det::sin(turned)),
            "{quarter:?}"
        );
        // 10° stations: 9 pieces and both ends.
        assert_eq!(lay.stations(PI / 18.0, 100.0).unwrap().len(), 10);
        // At most 2 mm apart: 20 pieces.
        assert_eq!(lay.stations(PI / 18.0, 2.0).unwrap().len(), 21);
    }

    /// A quarter circle turning the negative way about +Z from +X, then a line along -X: the
    /// same path as the arc turning the positive way about -Z. Both lay alike, the joint read in
    /// the direction of travel.
    #[test]
    fn an_arc_turning_the_negative_way_lays_as_its_mirror_axis_does() {
        let end = Vec3::new(0.0, -1.0, 0.0) * R;
        let line = PathSpan::Line {
            a: end,
            b: end + Vec3::new(-20.0, 0.0, 0.0),
        };
        let hold = [Hold::Joint {
            span: 0,
            normal: Vec3::Z,
        }];
        let start = Vec3::new(R, 0.0, 0.0);
        let negative = [
            PathSpan::Arc {
                a: start,
                center: Vec3::ZERO,
                axis: Vec3::Z,
                angle: -FRAC_PI_2,
            },
            line,
        ];
        let mirrored = [
            PathSpan::Arc {
                a: start,
                center: Vec3::ZERO,
                axis: Vec3::Z * -1.0,
                angle: FRAC_PI_2,
            },
            line,
        ];
        let (a, b) = (
            lay(&negative, &hold).unwrap(),
            lay(&mirrored, &hold).unwrap(),
        );
        let (sa, sb) = (a.station(1, 1.0).unwrap(), b.station(1, 1.0).unwrap());
        assert!(len3(sa.normal - sb.normal) < 1e-9, "{sa:?} {sb:?}");
        assert!(close(sa.tangent.x, -1.0), "{sa:?}");
    }

    /// Two holds at one place: agreeing ones lay with no twist, disagreeing ones are refused.
    #[test]
    fn holds_at_one_place_must_agree() {
        let path = [PathSpan::Line {
            a: Vec3::ZERO,
            b: Vec3::new(40.0, 0.0, 0.0),
        }];
        let at = |normal| Hold::Joint { span: 0, normal };
        let end = Hold::Joint {
            span: 1,
            normal: Vec3::Y,
        };
        assert_eq!(
            lay(&path, &[at(Vec3::Z), at(Vec3::Y), end]),
            Err(RibbonRefused::Conflicting { hold: 1 })
        );
        let agreeing = lay(&path, &[at(Vec3::Z), at(Vec3::Z * 2.0), end]).unwrap();
        assert_eq!(agreeing.twists.len(), 1, "{:?}", agreeing.twists);
    }

    #[test]
    fn a_ribbon_needs_a_hold_and_a_normal_across_the_path() {
        let path = corner();
        assert_eq!(lay(&path, &[]), Err(RibbonRefused::Unheld));
        assert_eq!(
            lay(
                &path,
                &[Hold::Joint {
                    span: 0,
                    normal: Vec3::X
                }]
            ),
            Err(RibbonRefused::AlongPath { hold: 0 })
        );
        assert_eq!(
            lay(
                &path,
                &[Hold::Arc {
                    span: 0,
                    normal: None
                }]
            ),
            Err(RibbonRefused::Invalid)
        );
        assert_eq!(
            lay(
                &[],
                &[Hold::Joint {
                    span: 0,
                    normal: Vec3::Z
                }]
            ),
            Err(RibbonRefused::Invalid)
        );
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
