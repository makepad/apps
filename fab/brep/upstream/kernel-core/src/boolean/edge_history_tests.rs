
    #![allow(clippy::unwrap_used, clippy::panic, clippy::float_cmp)]
    use super::*;

    #[test]
    fn copies_do_not_replace_a_missing_partition_sibling() {
        let mut h = BoundaryHistory::default();
        let root = h.original(7).unwrap();
        let [left, right] = h.partition(root).unwrap();
        let copied_left = h.united(Some(left.clone()), Some(left)).unwrap();
        assert_eq!(
            h.sources(&copied_left),
            Some(vec![BoundarySource {
                input: 7,
                whole: false
            }])
        );
        let whole = h.united(Some(copied_left), Some(right)).unwrap();
        assert_eq!(
            h.sources(&whole),
            Some(vec![BoundarySource {
                input: 7,
                whole: true
            }])
        );
    }

    #[test]
    fn nested_partitions_rejoin_to_the_complete_mixed_parent() {
        let mut h = BoundaryHistory::default();
        let a = h.original(0).unwrap();
        let b = h.original(1).unwrap();
        let parent = h.united(Some(a), Some(b)).unwrap();
        let [left, right] = h.partition(parent.clone()).unwrap();
        assert_eq!(h.sources(&left), None);
        let [near, far] = h.partition(left).unwrap();
        let incomplete = h.united(Some(near), Some(right)).unwrap();
        assert_eq!(h.sources(&incomplete), None);
        let restored = h.united(Some(incomplete), Some(far)).unwrap();
        assert_eq!(
            h.sources(&restored),
            Some(vec![
                BoundarySource {
                    input: 0,
                    whole: true
                },
                BoundarySource {
                    input: 1,
                    whole: true
                }
            ])
        );
        // A real complete parent also dominates a duplicated nested partial.
        let [piece, _] = h.partition(parent.clone()).unwrap();
        let [nested, _] = h.partition(piece).unwrap();
        let with_copy = h.united(Some(parent), Some(nested)).unwrap();
        assert_eq!(
            h.sources(&with_copy),
            Some(vec![
                BoundarySource {
                    input: 0,
                    whole: true
                },
                BoundarySource {
                    input: 1,
                    whole: true
                }
            ])
        );
    }

    #[test]
    fn unproved_ancestry_is_not_a_certified_singleton_subpiece() {
        let mut h = BoundaryHistory::default();
        let a = h.original(3).unwrap();
        let uncertain = h.uncertain(Some(a.clone())).unwrap();
        assert_eq!(h.sources(&uncertain), None);
        let [left, right] = h.partition(uncertain).unwrap();
        assert_eq!(h.sources(&left), None);
        let reunited_unknown = h.united(Some(left), Some(right)).unwrap();
        assert_eq!(h.sources(&reunited_unknown), None);
        // Matching a root never proves the generic event's current finite domain.
        let root_also_present = h.united(Some(a), Some(reunited_unknown)).unwrap();
        assert_eq!(h.sources(&root_also_present), None);
    }

    #[test]
    fn certificate_indices_from_other_arenas_are_never_reinterpreted() {
        let mut first = BoundaryHistory::default();
        let alien = first.original(11).unwrap();
        let mut second = BoundaryHistory::default();
        let local = second.original(22).unwrap();
        assert_eq!(alien.index, local.index);
        assert_eq!(second.sources(&alien), None);
        assert_eq!(second.copy_atoms(&alien), None);
        assert_eq!(second.covered_by(&[Atom::Root(22)], &alien), None);
        assert_eq!(second.roots_of(alien.clone()), None);
        assert_eq!(second.united(Some(alien), Some(local)), None);
    }

    #[test]
    fn exhausted_or_disabled_history_never_reseeds_certificates() {
        let mut h = BoundaryHistory::default();
        let root = h.original(8).unwrap();
        h.proof_work().unwrap().disable();
        assert_eq!(h.sources(&root), None);
        assert_eq!(h.original(8), None);
        assert_eq!(h.original(9), None);
        let mut disabled = BoundaryHistory::untracked();
        assert_eq!(disabled.original(0), None);
        assert!(disabled.owner.is_none());
    }
    fn rectangle(
        k: &mut Kernel,
        history: &mut BoundaryHistory,
        lower: [f64; 2],
        upper: [f64; 2],
        base: usize,
    ) -> (Brep, EdgeSources) {
        use crate::curve::{curve::Curve, line::Line};
        use crate::geom::vector3d::Point3;
        let points = [
            Point3::new(lower[0], lower[1], 0.0),
            Point3::new(upper[0], lower[1], 0.0),
            Point3::new(upper[0], upper[1], 0.0),
            Point3::new(lower[0], upper[1], 0.0),
        ];
        let curves: Vec<Curve> = points
            .iter()
            .zip(points.iter().cycle().skip(1))
            .take(4)
            .map(|(a, b)| Line::create_line_segment(3, *a, *b, None).unwrap().into())
            .collect();
        let (body, made) =
            crate::primitive::api_trim_ops::create_planar_faces_with_edges(k, &curves).unwrap();
        let sources = made
            .into_iter()
            .map(|(edge, original)| (edge, history.original(base + original)))
            .collect();
        (body, sources)
    }

    #[test]
    fn exhausted_history_keeps_the_actual_planar_boolean_geometry() {
        let fixture = |exhaust: Option<bool>| {
            let mut k = Kernel::default();
            let mut history = BoundaryHistory::default();
            let (a, first) = rectangle(&mut k, &mut history, [0.0, 0.0], [10.0, 10.0], 0);
            let (b, second) = rectangle(&mut k, &mut history, [5.0, -5.0], [15.0, 5.0], 4);
            if exhaust == Some(true) {
                history.proof_work().unwrap().disable();
            }
            assert!(k.context.proof_work().is_none());
            let (outcome, sources) = if exhaust.is_some() {
                run(
                    &mut k,
                    a,
                    b,
                    Boolean2d::Intersection,
                    &first,
                    &second,
                    &mut history,
                )
                .unwrap()
            } else {
                (
                    super::super::api_brep::boolean_2d(&mut k, a, b, Boolean2d::Intersection)
                        .unwrap(),
                    EdgeSources::new(),
                )
            };
            assert!(k.context.proof_work().is_none());
            let Boolean2dOutcome::Result(body) = outcome else {
                panic!("the intersection must exist")
            };
            let mut points: Vec<_> = crate::topology::brep::p1::vertices(&body, None)
                .unwrap()
                .into_iter()
                .map(|v| {
                    let p = body.vertex(v).unwrap().point;
                    [p.x, p.y, p.z]
                })
                .collect();
            points.sort_by(|a, b| {
                a[0].total_cmp(&b[0])
                    .then(a[1].total_cmp(&b[1]))
                    .then(a[2].total_cmp(&b[2]))
            });
            assert_eq!(
                points,
                vec![
                    [5.0, 0.0, 0.0],
                    [5.0, 5.0, 0.0],
                    [10.0, 0.0, 0.0],
                    [10.0, 5.0, 0.0]
                ]
            );
            let known = sources
                .values()
                .filter_map(Clone::clone)
                .any(|id| history.sources(&id).is_some());
            if exhaust == Some(false) {
                assert!(
                    known,
                    "the normal producer path must actually preserve a certificate"
                );
            } else {
                assert!(!known);
            }
            points
                .into_iter()
                .map(|p| p.map(f64::to_bits))
                .collect::<Vec<_>>()
        };
        let ordinary = fixture(None);
        assert_eq!(
            ordinary,
            fixture(Some(false)),
            "an active observer must preserve the unobserved geometry bits"
        );
        assert_eq!(
            ordinary,
            fixture(Some(true)),
            "optional observer exhaustion must preserve the unobserved geometry bits"
        );
    }

    fn actual_bottom_sources(
        body: &Brep,
        sources: &EdgeSources,
        history: &mut BoundaryHistory,
        right: f64,
    ) -> Vec<BoundarySource> {
        let mut bottoms = Vec::new();
        for (&edge, certificate) in sources {
            let (a, b) = edge::start_end_vertices(body, edge).unwrap();
            let mut ends = [a, b].map(|vertex| {
                let point = body.vertex(vertex.unwrap()).unwrap().point;
                [point.x, point.y, point.z]
            });
            ends.sort_by(|a, b| a[0].total_cmp(&b[0]));
            if ends == [[0.0, 0.0, 0.0], [right, 0.0, 0.0]] {
                bottoms.push(certificate);
            }
        }
        assert_eq!(
            bottoms.len(),
            1,
            "select the one actual complete bottom edge"
        );
        history.sources(bottoms[0].as_ref().unwrap()).unwrap()
    }

    #[test]
    fn actual_boolean_rounds_rejoin_every_original_boundary_partition() {
        let mut k = Kernel::default();
        let mut history = BoundaryHistory::default();
        let (a, sa) = rectangle(&mut k, &mut history, [0.0, 0.0], [10.0, 10.0], 0);
        let (b, sb) = rectangle(&mut k, &mut history, [5.0, 0.0], [15.0, 10.0], 4);
        let (c, sc) = rectangle(&mut k, &mut history, [12.0, 0.0], [20.0, 10.0], 8);
        let (first, sources) = run(&mut k, a, b, Boolean2d::Union, &sa, &sb, &mut history).unwrap();
        let Boolean2dOutcome::Result(first) = first else {
            panic!("the first union must exist")
        };
        let complete_bottom = |values: &[BoundarySource], inputs: &[usize]| {
            inputs.iter().all(|input| {
                values.contains(&BoundarySource {
                    input: *input,
                    whole: true,
                })
            })
        };
        assert!(
            complete_bottom(
                &actual_bottom_sources(&first, &sources, &mut history, 15.0),
                &[0, 4]
            ),
            "the first actual split/alias/rejoin must retain both whole bottom parents"
        );
        // Rebind these actual current edges in a fresh Collector; never reseed
        // the already mixed intermediate edge as a new whole original root.
        let (second, sources) = run(
            &mut k,
            first,
            c,
            Boolean2d::Union,
            &sources,
            &sc,
            &mut history,
        )
        .unwrap();
        let Boolean2dOutcome::Result(second) = second else {
            panic!("the second union must exist")
        };
        assert!(
            complete_bottom(
                &actual_bottom_sources(&second, &sources, &mut history, 20.0),
                &[0, 4, 8]
            ),
            "nested partitions of the mixed intermediate must rejoin across all actual rounds"
        );
        let points: Vec<_> = crate::topology::brep::p1::vertices(&second, None)
            .unwrap()
            .into_iter()
            .map(|v| {
                let p = second.vertex(v).unwrap().point;
                [p.x, p.y]
            })
            .collect();
        for expected in [[0.0, 0.0], [20.0, 0.0], [20.0, 10.0], [0.0, 10.0]] {
            assert!(points.contains(&expected));
        }
        assert_eq!(points.len(), 4);
    }

    #[test]
    fn generic_edge_alias_notifications_do_not_certify_disjoint_finite_domains() {
        let mut k = Kernel::default();
        let mut history = BoundaryHistory::default();
        let (a, sa) = rectangle(&mut k, &mut history, [0.0, 0.0], [1.0, 1.0], 0);
        let (b, sb) = rectangle(&mut k, &mut history, [3.0, 0.0], [4.0, 1.0], 4);
        let first = *crate::topology::brep::p1::edges(&a, None)
            .unwrap()
            .first()
            .unwrap();
        let second = *crate::topology::brep::p1::edges(&b, None)
            .unwrap()
            .first()
            .unwrap();
        let ar = notify_ref(EntityRef::Edge(first));
        let br = copy_source_ref(EntityRef::Edge(second));
        let mut collector = Collector {
            sources: BTreeMap::from([
                (ar.key, sa.get(&first).cloned().flatten()),
                (br.key, sb.get(&second).cloned().flatten()),
            ]),
            history,
            deferred: BTreeMap::new(),
            births: BTreeMap::new(),
            pending: Vec::new(),
            incomplete: false,
        };
        // These notification contracts do not carry a finite-domain predicate.
        // Receiver safety cannot assume a real geometric alias from the names.
        collector
            .execute(N::Coincident, ar, Some(ar), Some(br), None)
            .unwrap();
        let value = collector.value(ar.key).unwrap();
        assert_eq!(collector.history.sources(&value), None);
        collector
            .execute(N::Copy, br, Some(ar), None, None)
            .unwrap();
        let value = collector.value(ar.key).unwrap();
        assert_eq!(collector.history.sources(&value), None);
    }
    #[test]
    fn proof_queries_and_later_recipe_rounds_share_the_certificate_allowance() {
        let mut history = BoundaryHistory::default();
        let root = history.original(13).unwrap();
        let query = history.proof_work().unwrap();
        assert!(query.same_operation(&root.owner));
        assert!(!query.charge(Some(u64::MAX)));
        assert_eq!(history.sources(&root), None);
        assert_eq!(history.original(13), None);
        assert!(BoundaryHistory::untracked().proof_work().is_none());
    }

    #[test]
    fn actual_planar_iir_split_notifications_reach_the_custom_observer_for_both_operands() {
        use std::sync::{Arc, Mutex};

        #[derive(Debug)]
        struct Splits {
            work: ProofWork,
            parents: Arc<Mutex<Vec<ObjectKey>>>,
        }
        impl NotifyCallback for Splits {
            fn execute(
                &mut self,
                _operation: N,
                _caller: ObjectRef,
                _a: Option<ObjectRef>,
                _b: Option<ObjectRef>,
                _c: Option<ObjectRef>,
            ) -> Result<()> {
                Ok(())
            }
            fn reserve_boundary_edit(&mut self, work: usize) -> bool {
                self.work.charge(u64::try_from(work).ok())
            }
            fn boundary_edit(&mut self, event: BoundaryEdit) {
                if let BoundaryEdit::BeginSplit { parent, .. } = event {
                    self.parents.lock().unwrap().push(parent.key);
                }
            }
        }

        // The intersection cuts two edges of each rectangle. Later cleanup only
        // joins/removes edges; the actual split constructors are in planar IIR.
        let mut k = Kernel::default();
        let mut history = BoundaryHistory::default();
        let (a, _) = rectangle(&mut k, &mut history, [0.0, 0.0], [10.0, 10.0], 0);
        let (b, _) = rectangle(&mut k, &mut history, [5.0, -5.0], [15.0, 5.0], 4);
        let first_keys: Vec<_> = a
            .edge_list()
            .iter()
            .map(|e| notify_ref(EntityRef::Edge(*e)).key)
            .collect();
        let second_keys: Vec<_> = b
            .edge_list()
            .iter()
            .map(|e| copy_source_ref(EntityRef::Edge(*e)).key)
            .collect();
        let work = ProofWork::new(crate::prism::sheet::READ_WORK);
        let parents = Arc::new(Mutex::new(Vec::new()));
        let mut context = Context::default();
        context.set_proof_work(Some(work.clone()));
        context.set_user_notify_callback(Some(Box::new(Splits {
            work: work.clone(),
            parents: parents.clone(),
        })));
        let outcome =
            boolean_2d_observed(&mut k, a, b, Boolean2d::Intersection, Some(&mut context)).unwrap();
        let Boolean2dOutcome::Result(body) = outcome else {
            panic!("overlapping rectangles must intersect");
        };
        assert_eq!(body.edge_list().len(), 4);
        let parents = parents.lock().unwrap();
        assert!(
            parents.iter().any(|parent| first_keys.contains(parent)),
            "primary IIR split reaches custom observer"
        );
        assert!(
            parents.iter().any(|parent| second_keys.contains(parent)),
            "other IIR split uses its distinct caller keys"
        );
        assert!(!work.is_disabled());
        assert!(k.context.user_notify_callback().is_none());
        assert!(k.context.sys_notify_callback().is_none());
    }

    fn alias_fixture() -> (Collector, [ObjectRef; 4]) {
        // Pure protocol identities in one synthetic notification domain, not a
        // geometric alias assertion; actual geometry proof is a separate gate.
        let refs = [11, 22, 33, 44].map(|key| ObjectRef {
            type_code: edge::TYPE,
            key: ObjectKey(key),
        });
        let mut history = BoundaryHistory::default();
        let second = history.original(7).unwrap();
        let third = history.original(8).unwrap();
        let collector = Collector {
            sources: BTreeMap::from([(refs[1].key, Some(second)), (refs[2].key, Some(third))]),
            history,
            deferred: BTreeMap::new(),
            births: BTreeMap::new(),
            pending: Vec::new(),
            incomplete: false,
        };
        (collector, refs)
    }

    fn construct_dependency(c: &mut Collector, target: ObjectRef, opposite: ObjectRef) {
        c.edit(BoundaryEdit::FreshAllocated { target });
        c.execute(
            N::ChangeGeometry,
            target,
            Some(ObjectRef {
                type_code: -1,
                key: ObjectKey(99),
            }),
            None,
            None,
        )
        .unwrap();
        c.edit(BoundaryEdit::FreshDependency { target, opposite });
    }

    fn alias_copies(c: &mut Collector, first: ObjectRef, second: ObjectRef) {
        c.execute(N::Copy, second, Some(first), None, None).unwrap();
        c.execute(N::Copy, first, Some(second), None, None).unwrap();
    }

    fn projected(c: &mut Collector, r: ObjectRef) -> Option<Vec<BoundarySource>> {
        c.value(r.key).and_then(|id| c.history.sources(&id))
    }

    #[test]
    fn delivered_alias_bracket_resolves_only_the_exact_clean_fresh_dependency() {
        let (mut c, [a, b, _, _]) = alias_fixture();
        construct_dependency(&mut c, a, b);
        assert!(c.value(a.key).is_none());
        c.edit(BoundaryEdit::BeginAlias {
            first: a,
            second: b,
        });
        alias_copies(&mut c, a, b);
        assert_eq!(
            projected(&mut c, a),
            None,
            "generic copies alone remain unproved"
        );
        c.edit(BoundaryEdit::CommitAlias {
            first: a,
            second: b,
        });
        let expected = Some(vec![BoundarySource {
            input: 7,
            whole: true,
        }]);
        assert_eq!(projected(&mut c, a), expected);
        assert_eq!(projected(&mut c, b), expected);
        assert!(!c.incomplete);

        let (mut c, [a, b, other, _]) = alias_fixture();
        construct_dependency(&mut c, a, other);
        c.edit(BoundaryEdit::BeginAlias {
            first: a,
            second: b,
        });
        alias_copies(&mut c, a, b);
        c.edit(BoundaryEdit::CommitAlias {
            first: a,
            second: b,
        });
        assert_eq!(
            projected(&mut c, a),
            None,
            "a different current pair cannot resolve the dependency"
        );
    }

    #[test]
    fn mutually_deferred_current_pair_cannot_seed_a_certificate() {
        let (mut c, [a, b, _, _]) = alias_fixture();
        c.sources.remove(&b.key);
        construct_dependency(&mut c, a, b);
        construct_dependency(&mut c, b, a);
        c.edit(BoundaryEdit::BeginAlias {
            first: a,
            second: b,
        });
        alias_copies(&mut c, a, b);
        c.edit(BoundaryEdit::CommitAlias {
            first: a,
            second: b,
        });
        assert_eq!(projected(&mut c, a), None);
        assert_eq!(projected(&mut c, b), None);
        assert!(!c.incomplete);
    }

    #[test]
    fn alias_proof_does_not_heal_prior_unknown_or_reused_constructor_targets() {
        for unknown in [false, true] {
            let (mut c, [a, b, other, _]) = alias_fixture();
            if unknown {
                c.sources.insert(a.key, None);
            } else {
                c.execute(N::Copy, other, Some(a), None, None).unwrap();
            }
            construct_dependency(&mut c, a, b);
            assert!(!c.deferred.contains_key(&a.key));
            c.edit(BoundaryEdit::BeginAlias {
                first: a,
                second: b,
            });
            alias_copies(&mut c, a, b);
            c.edit(BoundaryEdit::CommitAlias {
                first: a,
                second: b,
            });
            assert_eq!(projected(&mut c, a), None);
            assert_eq!(projected(&mut c, b), None);
        }
    }

    #[test]
    fn extra_copy_or_unknown_inside_alias_bracket_never_restores_known_sources() {
        for unknown in [false, true] {
            let (mut c, [a, b, other, _]) = alias_fixture();
            construct_dependency(&mut c, a, b);
            c.edit(BoundaryEdit::BeginAlias {
                first: a,
                second: b,
            });
            c.execute(N::Copy, b, Some(a), None, None).unwrap();
            if unknown {
                c.execute(N::Unknown, other, None, None, None).unwrap();
            } else {
                c.execute(N::Copy, other, Some(a), None, None).unwrap();
            }
            c.execute(N::Copy, a, Some(b), None, None).unwrap();
            c.edit(BoundaryEdit::CommitAlias {
                first: a,
                second: b,
            });
            assert_eq!(projected(&mut c, a), None);
        }
    }

    #[test]
    fn incomplete_copy_pair_has_no_alias_commit_certificate() {
        for copies in 0..2 {
            let (mut c, [a, b, _, _]) = alias_fixture();
            construct_dependency(&mut c, a, b);
            c.edit(BoundaryEdit::BeginAlias {
                first: a,
                second: b,
            });
            if copies == 1 {
                c.execute(N::Copy, b, Some(a), None, None).unwrap();
            }
            // A failed original notify returns before CommitAlias is emitted.
            assert!(c
                .pending
                .iter()
                .any(|p| matches!(p, Some(Pending::Alias { .. }))));
            assert_eq!(projected(&mut c, a), None);
        }
    }

    #[test]
    fn stale_or_unfinished_fresh_dependencies_remain_unknown_per_edge() {
        for event in [N::PreEdit, N::ChangeGeometry, N::Destruction] {
            let (mut c, [a, b, _, _]) = alias_fixture();
            construct_dependency(&mut c, a, b);
            c.execute(event, b, None, None, None).unwrap();
            assert!(!c.deferred.contains_key(&a.key));
            c.edit(BoundaryEdit::BeginAlias {
                first: a,
                second: b,
            });
            alias_copies(&mut c, a, b);
            c.edit(BoundaryEdit::CommitAlias {
                first: a,
                second: b,
            });
            assert_eq!(projected(&mut c, a), None);
        }
        let (mut c, [a, b, _, _]) = alias_fixture();
        c.edit(BoundaryEdit::FreshAllocated { target: a });
        assert_eq!(projected(&mut c, a), None);
        assert!(projected(&mut c, b).is_some());
        assert!(
            !c.incomplete,
            "unsupported birth does not discard unrelated known edges"
        );
        // Two installations are not one clean constructor initialization.
        c.execute(N::ChangeGeometry, a, Some(b), None, None)
            .unwrap();
        c.execute(N::ChangeGeometry, a, Some(b), None, None)
            .unwrap();
        c.edit(BoundaryEdit::FreshDependency {
            target: a,
            opposite: b,
        });
        assert!(!c.deferred.contains_key(&a.key));
    }

    #[test]
    fn queued_alias_begin_snapshots_after_prior_delivered_producer_events() {
        use crate::geom::object::{notify, report_boundary_edit};
        let (mut c, [a, b, other, _]) = alias_fixture();
        let old = c.history.original(1).unwrap();
        c.sources.insert(a.key, Some(old));
        let mut k = Kernel::default();
        k.context.set_proof_work(c.history.proof_work());
        k.context.set_user_notify_callback(Some(Box::new(c)));
        Context::with_committed_notifications(&mut k, |k| {
            // This must replace the old snapshot BEFORE BeginAlias is delivered.
            report_boundary_edit(
                Some(&mut k.context),
                BoundaryEdit::Copied {
                    source: other,
                    target: a,
                },
            );
            report_boundary_edit(
                Some(&mut k.context),
                BoundaryEdit::BeginAlias {
                    first: a,
                    second: b,
                },
            );
            notify(Some(&mut k.context), N::Copy, b, Some(a), None, None);
            notify(Some(&mut k.context), N::Copy, a, Some(b), None, None);
            report_boundary_edit(
                Some(&mut k.context),
                BoundaryEdit::CommitAlias {
                    first: a,
                    second: b,
                },
            );
            Ok(())
        })
        .unwrap();
        let c = k
            .context
            .user_notify_callback_mut()
            .unwrap()
            .as_any_mut()
            .unwrap()
            .downcast_mut::<Collector>()
            .unwrap();
        let expected = Some(vec![
            BoundarySource {
                input: 7,
                whole: true,
            },
            BoundarySource {
                input: 8,
                whole: true,
            },
        ]);
        assert_eq!(projected(c, a), expected);
        assert_eq!(projected(c, b), expected);
        assert!(!c.incomplete);
        assert!(!c.pending.iter().any(Option::is_some));
    }

    #[test]
    fn alias_copy_with_extra_payload_is_not_a_bracket_owned_copy() {
        for third_payload in [false, true] {
            let (mut c, [a, b, contributor, _]) = alias_fixture();
            construct_dependency(&mut c, a, b);
            c.edit(BoundaryEdit::BeginAlias {
                first: a,
                second: b,
            });
            // The same source/target does not authorize an extra contribution.
            let (second, third) = if third_payload {
                (None, Some(contributor))
            } else {
                (Some(contributor), None)
            };
            c.execute(N::Copy, b, Some(a), second, third).unwrap();
            c.execute(N::Copy, a, Some(b), None, None).unwrap();
            c.edit(BoundaryEdit::CommitAlias {
                first: a,
                second: b,
            });
            assert_eq!(projected(&mut c, a), None);
            assert_eq!(projected(&mut c, b), None);
        }
    }

    #[test]
    fn alias_pending_storage_fits_the_canonical_growth_credit() {
        // The work allowance is target-independent. This catches a future
        // representation growth; it never changes quota based on host sizeof.
        assert!(size_of::<Option<Pending>>() <= 192);
    }

    #[test]
    fn an_uncertified_interval_edit_discards_an_existing_whole_certificate() {
        let (mut c, [fresh, edited, _, _]) = alias_fixture();
        assert_eq!(
            projected(&mut c, edited),
            Some(vec![BoundarySource {
                input: 7,
                whole: true,
            }])
        );
        // PreEdit itself precedes both proved splits and unsupported interval
        // edits. Only the actual producer knows which subsequently occurred.
        c.execute(N::PreEdit, edited, Some(edited), None, None)
            .unwrap();
        c.edit(BoundaryEdit::UncertifiedExtentChanged { edge: edited });
        assert_eq!(projected(&mut c, edited), None);
        construct_dependency(&mut c, fresh, edited);
        c.edit(BoundaryEdit::BeginAlias {
            first: fresh,
            second: edited,
        });
        alias_copies(&mut c, fresh, edited);
        c.edit(BoundaryEdit::CommitAlias {
            first: fresh,
            second: edited,
        });
        assert_eq!(projected(&mut c, fresh), None);
        assert_eq!(projected(&mut c, edited), None);
    }

    #[test]
    fn an_uncertified_interval_edit_cannot_be_hidden_by_a_pending_partition() {
        let (mut c, [upper, parent, _, _]) = alias_fixture();
        c.edit(BoundaryEdit::BeginSplit {
            parent,
            lower: parent,
            upper,
            bounds: [0.0, 1.0],
            at: 0.5,
        });
        c.edit(BoundaryEdit::UncertifiedExtentChanged { edge: parent });
        assert!(
            c.incomplete,
            "a pending snapshot cannot repair an unrelated domain edit"
        );
    }

    #[test]
    fn completed_alias_brackets_do_not_accumulate_empty_slots() {
        let (mut collector, [first, second, ..]) = alias_fixture();
        construct_dependency(&mut collector, first, second);
        for _ in 0..32 {
            collector.begin_alias(first, second);
            assert_eq!(collector.pending.len(), 1);
            alias_copies(&mut collector, first, second);
            collector.commit_alias(first, second);
            assert!(collector.pending.is_empty());
            assert!(!collector.incomplete);
            assert!(!collector.history.is_exhausted());
            assert_eq!(
                projected(&mut collector, first),
                Some(vec![BoundarySource {
                    input: 7,
                    whole: true
                },])
            );
        }
    }

    #[test]
    fn pending_compaction_keeps_outer_brackets_and_declines_only_metadata() {
        let (mut collector, [first, second, third, fourth]) = alias_fixture();
        collector.begin_join(first, second);
        collector.begin_join(third, fourth);
        collector.commit_join(third, fourth);
        assert_eq!(collector.pending.len(), 1);
        assert!(matches!(collector.pending[0],
            Some(Pending::Join { survivor, removed, .. })
                if survivor == first.key && removed == second.key));
        collector.commit_join(first, second);
        assert!(collector.pending.is_empty());
        collector.begin_join(first, second);
        collector.history.proof_work().unwrap().disable();
        collector.commit_join(first, second);
        assert!(collector.history.is_exhausted());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
