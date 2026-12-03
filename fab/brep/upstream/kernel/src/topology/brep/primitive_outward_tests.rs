
    use super::*;
    use crate::primitive::api_primitives as p;

    fn pt(o: [f64; 3]) -> Point3 {
        Point3::new(o[0], o[1], o[2])
    }

    fn agree(k: &mut Kernel, b: &mut Brep, t: &Template, what: &str) {
        assert!(is_outward_primitive(k, b, t).unwrap(), "{what}");
        let sign = crate::mass::enclosure::volume_sign(k, b).unwrap();
        assert!(
            matches!(sign, crate::mass::enclosure::VolumeSign::Positive(_)),
            "{what}"
        );
    }

    /// Each primitive the constructors build is certified, at several sizes and places, and
    /// the full proof agrees (Positive).
    #[test]
    fn each_primitive_is_certified_by_its_closed_form() {
        for (o, s) in [
            ([1.0, 2.0, 3.0], [2.0, 3.0, 4.0]),
            ([0.0, 0.0, 0.0], [1.0, 1.0, 1.0]),
            ([-5.5, 0.1, 7.3], [0.3, 12.0, 0.7]),
            ([1e3, -2e3, 5e2], [10.0, 20.0, 30.0]),
        ] {
            let mut k = Kernel::default();
            let mut b = p::create_box(&mut k, pt(o), s[0], s[1], s[2]).unwrap();
            agree(
                &mut k,
                &mut b,
                &Template::Block {
                    origin: pt(o),
                    size: s,
                },
                "box",
            );
        }
        for (o, r, h) in [
            ([1.0, 2.0, 3.0], 3.0, 10.0),
            ([0.0, 0.0, 0.0], 5.0, 10.0),
            ([-4.0, 7.5, 0.25], 0.4, 12.0),
        ] {
            let mut k = Kernel::default();
            let mut b = p::create_cylinder(&mut k, pt(o), r, h).unwrap();
            let t = Template::Cylinder {
                origin: pt(o),
                radius: r,
                height: h,
            };
            agree(&mut k, &mut b, &t, "cylinder");
        }
        for (c, r) in [([1.0, 2.0, 3.0], 5.0), ([0.0, 0.0, 0.0], 0.75)] {
            let mut k = Kernel::default();
            let mut b = p::create_sphere(&mut k, pt(c), r).unwrap();
            agree(
                &mut k,
                &mut b,
                &Template::Sphere {
                    center: pt(c),
                    radius: r,
                },
                "sphere",
            );
        }
        for (c, bigr, r) in [([1.0, 2.0, 3.0], 10.0, 3.0), ([0.0, 0.0, 0.0], 2.0, 1.5)] {
            let mut k = Kernel::default();
            let mut b = p::create_torus(&mut k, pt(c), bigr, r).unwrap();
            let t = Template::Torus {
                center: pt(c),
                major: bigr,
                minor: r,
            };
            agree(&mut k, &mut b, &t, "torus");
        }
    }

    /// The deviation terms are what certify: a template far from the body has V(T) > 0 alone,
    /// but its faces' terms exceed it, so nothing is certified; nor for a template elsewhere,
    /// or of another kind.
    #[test]
    fn a_body_far_from_its_template_is_not_certified() {
        let mut k = Kernel::default();
        let mut b = p::create_box(&mut k, pt([0.0, 0.0, 0.0]), 1.0, 1.0, 1.0).unwrap();
        for t in [
            Template::Block {
                origin: pt([0.0, 0.0, 0.0]),
                size: [1000.0, 1000.0, 1000.0],
            },
            Template::Block {
                origin: pt([500.0, 0.0, 0.0]),
                size: [1.0, 1.0, 1.0],
            },
            Template::Sphere {
                center: pt([0.0, 0.0, 0.0]),
                radius: 1.0,
            },
        ] {
            assert!(!certify(&k, &mut b, &t).unwrap(), "{t:?}");
        }
        let mut b = p::create_cylinder(&mut k, pt([0.0, 0.0, 0.0]), 1.0, 1.0).unwrap();
        for t in [
            Template::Cylinder {
                origin: pt([0.0, 0.0, 0.0]),
                radius: 300.0,
                height: 1.0,
            },
            Template::Cylinder {
                origin: pt([0.0, 0.0, 50.0]),
                radius: 1.0,
                height: 1.0,
            },
        ] {
            assert!(!certify(&k, &mut b, &t).unwrap(), "{t:?}");
        }
    }

    /// A mutation: one control point of the cylinder side's net moved far from its recipe value
    /// (by ten radii) makes that face's term exceed V(T), so the certificate refuses; unmoved,
    /// the same face's term is far below V(T).
    #[test]
    fn a_side_net_moved_from_its_recipe_is_refused() {
        let mut k = Kernel::default();
        let (o, r, h) = (pt([1.0, 2.0, 3.0]), 3.0, 10.0);
        let mut b = p::create_cylinder(&mut k, o, r, h).unwrap();
        let model = model(&Template::Cylinder {
            origin: o,
            radius: r,
            height: h,
        })
        .unwrap();
        let ModelFace::Patch { net, kind } = model.faces.first().unwrap() else {
            panic!("the side comes first");
        };
        let side = super::super::p1::faces(&b, None)
            .unwrap()
            .into_iter()
            .find(|&f| {
                let s = b.face(f).unwrap().surface.clone().unwrap();
                Nurbs::of(&as_b_spline(&k, &s).unwrap().unwrap()).unwrap().p == 2
            })
            .unwrap();
        let (sign, up) = face_sign(&b, side).unwrap().unwrap();
        let s = b.face(side).unwrap().surface.clone().unwrap();
        let cn = Nurbs::of(&as_b_spline(&k, &s).unwrap().unwrap()).unwrap();
        let walk = the_loop(&k, &mut b, up).unwrap().unwrap();
        let bnet = quads(&cn.pw);
        let (fc, _, _) = patch_face(&cn, &bnet, &walk, sign, net, *kind, model.z0).unwrap();
        assert!(
            fc.term.hi < 1e-6 * model.volume.lo,
            "unmoved: {:?}",
            fc.term
        );
        let mut moved = bnet.clone();
        let w = moved[2][3];
        moved[2][0] = moved[2][0] + Ivl::from(10.0 * r) * w;
        let (fc, _, _) = patch_face(&cn, &moved, &walk, sign, net, *kind, model.z0).unwrap();
        assert!(
            fc.term.hi > model.volume.hi,
            "moved: {:?} against {:?}",
            fc.term,
            model.volume
        );
    }

    /// Inputs out of the constructors' domain give no template, so no certificate.
    #[test]
    fn no_template_out_of_domain() {
        let mut k = Kernel::default();
        let mut b = p::create_box(&mut k, pt([0.0, 0.0, 0.0]), 1.0, 1.0, 1.0).unwrap();
        for t in [
            Template::Block {
                origin: pt([0.0, 0.0, 0.0]),
                size: [0.0, 1.0, 1.0],
            },
            Template::Block {
                origin: pt([0.0, 0.0, 0.0]),
                size: [f64::NAN, 1.0, 1.0],
            },
            Template::Torus {
                center: pt([0.0, 0.0, 0.0]),
                major: 1.0,
                minor: 1.0,
            },
            Template::Cylinder {
                origin: pt([0.0, 0.0, 0.0]),
                radius: -1.0,
                height: 1.0,
            },
        ] {
            assert!(!certify(&k, &mut b, &t).unwrap(), "{t:?}");
        }
    }

    /// The behaviour change on tiny primitives. The certificate either certifies or refuses
    /// (never an error), a certified body is never Negative under the full proof, and the 1e-3
    /// box and cylinder are certified. Below the constructors' size resolution they refuse:
    /// `InvalidInput` for the box at 1e-12, and at 1e-6 and 1e-9 the typed failure of the
    /// face that cannot be made (WR-596; main built no face there and returned the empty
    /// body). The size that builds is 1e-3: a closed six-face box that passes the level-2
    /// check. What the full proof says at each size is printed for the change list.
    #[test]
    fn tiny_primitives_and_the_full_proof() {
        fn sign(k: &Kernel, b: &mut Brep) -> &'static str {
            match crate::mass::enclosure::volume_sign(k, b) {
                Ok(crate::mass::enclosure::VolumeSign::Positive(_)) => "Positive",
                Ok(crate::mass::enclosure::VolumeSign::Negative(_)) => "Negative",
                Ok(crate::mass::enclosure::VolumeSign::Undecided(_)) => "Undecided",
                Err(_) => "Err",
            }
        }
        for s in [1e-3, 1e-6, 1e-9, 1e-12] {
            let o = pt([0.0, 0.0, 0.0]);
            let mut k = Kernel::default();
            match p::create_box(&mut k, o, s, s, s) {
                Ok(mut b) => {
                    let t = Template::Block {
                        origin: o,
                        size: [s, s, s],
                    };
                    let cert = is_outward_primitive(&mut k, &mut b, &t).unwrap();
                    let full = sign(&k, &mut b);
                    println!("TINY box {s:e}: certificate {cert} full proof {full}");
                    assert!(!(cert && full == "Negative"), "box {s:e}");
                    assert!(cert || s < 1e-3, "box {s:e} not certified");
                    // the size the refusals below name builds: six faces, level-2 clean
                    assert_eq!(crate::topology::brep::p1::faces(&b, None).unwrap().len(), 6);
                    let lines = crate::topology::brep::validation::check_brep(
                        &mut k,
                        &mut b,
                        crate::topology::brep::validation::CheckLevel::Level2,
                    )
                    .unwrap()
                    .lines();
                    assert!(lines.is_empty(), "box {s:e}: {lines:?}");
                }
                Err(e) => {
                    println!("TINY box {s:e}: constructor refuses: {e:?}");
                    assert!(s < 1e-3, "box {s:e}: {e:?}");
                    if s < 1e-9 {
                        assert!(
                            matches!(e, crate::SolidError::InvalidInput { .. }),
                            "box {s:e}: {e:?}"
                        );
                    } else {
                        // the face construction's failure is kept as the cause, and gives
                        // the class
                        let cause = e.cause().expect("the face construction's failure");
                        assert_eq!(
                            e.topology_failure(),
                            Some(&crate::error::topology::TopologyFailure::FaceNotMade {
                                class: cause.kind()
                            }),
                            "box {s:e}"
                        );
                        assert_eq!(e.operation(), "topology::brep::p8", "box {s:e}");
                        assert_eq!(e.upstream_status(), Some(crate::error::SM_ERR), "box {s:e}");
                        assert_eq!(e.kind(), cause.kind(), "box {s:e}");
                    }
                }
            }
            let mut k = Kernel::default();
            match p::create_cylinder(&mut k, o, s, s) {
                Ok(mut b) => {
                    let t = Template::Cylinder {
                        origin: o,
                        radius: s,
                        height: s,
                    };
                    let cert = is_outward_primitive(&mut k, &mut b, &t).unwrap();
                    let full = sign(&k, &mut b);
                    println!("TINY cylinder {s:e}: certificate {cert} full proof {full}");
                    assert!(!(cert && full == "Negative"), "cylinder {s:e}");
                    assert!(cert || s < 1e-3, "cylinder {s:e} not certified");
                }
                Err(e) => {
                    println!("TINY cylinder {s:e}: constructor refuses: {e:?}");
                }
            }
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
