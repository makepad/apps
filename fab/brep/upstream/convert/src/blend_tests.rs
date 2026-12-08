
    use super::*;

    /// A chamfer of setbacks, its kind and its radius the edge, crosses both ways unchanged.
    #[test]
    fn a_chamfer_of_setbacks_crosses_both_ways() {
        for kind in [
            r::ChamferKindRecord::Offsets,
            r::ChamferKindRecord::Setbacks,
        ] {
            let c = r::ChamferRecord {
                size: r::ChamferSizeRecord::Chord(1.5),
                wedge: 0.,
                kind,
            };
            let there = chamfer(&c);
            assert_eq!(
                there.kind.is_offsets(),
                kind == r::ChamferKindRecord::Offsets
            );
            assert_eq!(record_chamfer(there), c);
        }
        let curve = r::NurbsCurveRecord {
            dim: 3,
            points_3d: true,
            degree: 1,
            knots: vec![0., 0., 1., 1.],
            points: vec![[0., 0., 0.], [1., 2., 3.]],
            weights: None,
        };
        let form = r::NurbsSurfaceRecord {
            u_degree: 1,
            v_degree: 1,
            u_count: 2,
            v_count: 2,
            u_knots: vec![0., 0., 1., 1.],
            v_knots: vec![0., 0., 1., 1.],
            points: vec![[0., 0., 0.], [0., 1., 0.], [1., 0., 0.], [1., 1., 0.]],
            weights: None,
        };
        let plane = r::SupportRecord::Nurbs {
            kind: r::SupportKindRecord::Plane,
            form,
            revolution: None,
            plane: None,
        };
        let d = r::BlendDefinition::Procedural(Box::new(r::BlendDefinitionRecord {
            supports: [plane.clone(), plane],
            sides: [1., 1.],
            radius: r::RadiusRecord::Edge,
            order: 0,
            thumbweight: 0.,
            leader: curve.clone(),
            seeds: [curve.clone(), curve],
            bound: 1e-7,
            map: r::ParameterMapRecord {
                a: [0., 0.],
                b: [1., 1.],
                swapped: false,
            },
            chamfer: Some(r::ChamferRecord {
                size: r::ChamferSizeRecord::Distances([1., 2.]),
                wedge: 0.,
                kind: r::ChamferKindRecord::Setbacks,
            }),
        }));
        assert_eq!(record_blend(blend(&d)), d);
    }

    /// A definition crosses to the kernel's record and back field for field.
    #[test]
    fn a_definition_crosses_both_ways_unchanged() {
        let form = r::NurbsSurfaceRecord {
            u_degree: 1,
            v_degree: 1,
            u_count: 2,
            v_count: 2,
            u_knots: vec![0., 0., 1., 1.],
            v_knots: vec![0., 0., 1., 1.],
            points: vec![[0., 0., 0.], [0., 1., 0.], [1., 0., 0.], [1., 1., 0.]],
            weights: Some(vec![1., 0.5, 1., 0.5]),
        };
        let curve = |dim: u32| r::NurbsCurveRecord {
            dim,
            points_3d: dim == 3,
            degree: 1,
            knots: vec![0., 0., 1., 1.],
            points: vec![[0., 0., 0.], [1., 2., 3.]],
            weights: None,
        };
        let inner = r::BlendDefinitionRecord {
            supports: [
                r::SupportRecord::Nurbs {
                    kind: r::SupportKindRecord::Cylinder,
                    form: form.clone(),
                    revolution: None,
                    plane: None,
                },
                r::SupportRecord::Nurbs {
                    kind: r::SupportKindRecord::Free,
                    form: form.clone(),
                    revolution: None,
                    plane: None,
                },
            ],
            sides: [1., -1.],
            radius: r::RadiusRecord::Law(curve(2)),
            order: 2,
            thumbweight: 0.25,
            leader: curve(3),
            seeds: [curve(2), curve(2)],
            bound: 1e-7,
            map: r::ParameterMapRecord {
                a: [0.5, 1.],
                b: [2., -1.],
                swapped: true,
            },
            chamfer: Some(r::ChamferRecord {
                size: r::ChamferSizeRecord::DistanceAngle {
                    distance: 1.,
                    angle: 0.5,
                },
                wedge: 1.5,
                kind: r::ChamferKindRecord::Offsets,
            }),
        };
        let procedural = r::BlendDefinition::Procedural(Box::new(r::BlendDefinitionRecord {
            supports: [
                r::SupportRecord::Blend(Box::new(r::ProceduralBlendRecord {
                    definition: inner.clone(),
                    net: form.clone(),
                })),
                r::SupportRecord::Nurbs {
                    kind: r::SupportKindRecord::Plane,
                    form: form.clone(),
                    revolution: None,
                    plane: None,
                },
            ],
            radius: r::RadiusRecord::Constant { offsets: [2., 3.] },
            chamfer: None,
            ..inner
        }));
        let exact = r::BlendDefinition::ExactRound(Box::new(r::ExactRoundDefinition {
            class: r::ExactClassRecord::Circle,
            supports: [
                r::SupportRecord::Nurbs {
                    kind: r::SupportKindRecord::Plane,
                    form: form.clone(),
                    revolution: None,
                    plane: None,
                },
                r::SupportRecord::Nurbs {
                    kind: r::SupportKindRecord::Cylinder,
                    form,
                    revolution: None,
                    plane: None,
                },
            ],
            radius: 0.3,
            order: 1,
            leader: Some(curve(3)),
            inputs: r::ClassInputsRecord {
                uv: [[0.1, 0.2], [0.3, 0.4]],
                offsets: [0.3, -0.3],
                centre: [15., 15., 9.7],
                tol: 1e-6,
                ball_on_collapsed: false,
                radii_can_change: true,
            },
            chamfer: None,
            leader_map: r::LeaderMapRecord {
                a: 0.5,
                b: 2.,
                along_v: true,
            },
            net_kind: r::ExactNetKindRecord::Revolution,
        }));
        let base = r::NurbsSurfaceRecord {
            u_degree: 1,
            v_degree: 1,
            u_count: 2,
            v_count: 2,
            u_knots: vec![0., 0., 1., 1.],
            v_knots: vec![0., 0., 1., 1.],
            points: vec![[0., 0., 0.], [0., 1., 0.], [1., 0., 0.], [1., 1., 0.]],
            weights: None,
        };
        let offset = r::BlendDefinition::Offset(Box::new(r::OffsetDefinitionRecord {
            base: base.clone(),
            distance: -0.25,
            bound: 1e-9,
            map: r::ParameterMapRecord {
                a: [0.5, 0.],
                b: [1., -1.],
                swapped: true,
            },
        }));
        let blend_offset = r::BlendDefinition::BlendOffset(Box::new(r::BlendOffsetRecord {
            blend: r::ProceduralBlendRecord {
                definition: match &procedural {
                    r::BlendDefinition::Procedural(d) => (**d).clone(),
                    _ => unreachable!("the procedural fixture above is a procedural blend"),
                },
                net: base,
            },
            distance: 0.5,
            net_bound: 1e-8,
        }));
        for d in [procedural, exact, offset, blend_offset] {
            assert_eq!(record_blend(blend(&d)), d);
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
