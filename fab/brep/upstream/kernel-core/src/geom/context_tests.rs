
    #[test]
    fn a_shared_context_claims_and_unlocks_a_mark() {
        let mut k = Kernel::default();
        let before = k.context.current_mark(MarkType::Mark2);
        let m = with_mark_lock(&mut k, ALL_MARKS, |k, outer| {
            assert_eq!(outer, MarkType::Mark);
            let lock = k.context.claim_mark(ALL_MARKS);
            // the first mark is locked by the enclosing lock: the second is claimed
            assert_eq!(lock.mark_type(), MarkType::Mark2);
            assert!(k.context.is_mark_locked(MarkType::Mark2));
            lock.mark_type()
        })
        .unwrap();
        assert_eq!(m, MarkType::Mark2);
        assert!(!k.context.is_mark_locked(MarkType::Mark2));
        assert_eq!(k.context.current_mark(MarkType::Mark2), before + 2);
    }

    use super::*;

    const ALL: [MarkType; 7] = [
        MarkType::NoMark,
        MarkType::Mark,
        MarkType::Mark2,
        MarkType::Mark3,
        MarkType::MarkIo,
        MarkType::MarkAssert,
        MarkType::AllMarks,
    ];

    #[test]
    fn mark_type_codes_round_trip() {
        for m in ALL {
            assert_eq!(MarkType::from_code(m.code()), Some(m));
        }
        assert_eq!(MarkType::from_code(3), None);
    }

    #[test]
    fn new_context_defaults() {
        let k = Kernel::default();
        let c = Context::default();
        for m in ALL {
            assert!(!c.is_mark_locked(m));
        }
        assert_eq!(c.current_mark(MarkType::Mark), 1);
        assert_eq!(c.current_mark(MarkType::NoMark), 2);
        assert_eq!(c.current_mark(MarkType::AllMarks), 1);
        assert!(!c.doing_boolean());
        assert_eq!(c.this_zone_tol_3d(), 1.0e-5);
        assert_eq!(c.this_model_size_estimate(&k), 50.0);
        assert!(c.user_notify_callback().is_none());
        assert!(c.sys_notify_callback().is_none());
    }

    #[test]
    fn model_size_sets_zone_tol() {
        let k = Kernel::default();
        let mut c = Context::new(1000.0, tol::USE_DEFAULT);
        assert_eq!(c.this_zone_tol_3d(), 1.0e-4);
        assert_eq!(c.this_model_size_estimate(&k), 1000.0);
        assert_eq!(c.set_this_model_size_estimate(0.01), 1.0e-6);
        assert_eq!(c.set_this_model_size_estimate(tol::USE_DEFAULT), 1.0e-5);
        assert_eq!(c.this_model_size_estimate(&k), 50.0);
        c.set_this_large_small_size_ratio(10.0);
        *c.doing_boolean_mut() = true;
        assert!(c.doing_boolean());
    }

    #[test]
    fn single_lock_cycle() {
        let mut cs = [Context::default()];
        let mut a = MarkLock::new(&mut cs, 0, ALL_MARKS).unwrap();
        assert_eq!(a.mark_type(), MarkType::Mark);
        assert_eq!(cs[0].current_mark(MarkType::Mark), 3);
        assert!(cs[0].is_mark_locked(MarkType::Mark));
        let mut b = MarkLock::new(&mut cs, 0, ALL_MARKS).unwrap();
        assert_eq!(b.mark_type(), MarkType::Mark2);
        b.new_mark(&mut cs).unwrap();
        assert_eq!(cs[0].current_mark(MarkType::Mark2), 5);
        b.release(&mut cs).unwrap();
        a.release(&mut cs).unwrap();
        assert!(!cs[0].is_mark_locked(MarkType::Mark));
        assert!(!cs[0].is_mark_locked(MarkType::Mark2));
        assert_eq!(cs[0].current_mark(MarkType::NoMark), 6);
        assert!(MarkLock::unbound().new_mark(&mut cs).is_err());
    }

    #[test]
    fn exhausted_marks_fall_back() {
        let mut cs = [Context::default()];
        let locks: Vec<MarkLock> = (0..5)
            .map(|_| MarkLock::new(&mut cs, 0, ALL_MARKS).unwrap())
            .collect();
        assert_eq!(locks[4].mark_type(), MarkType::MarkAssert);
        let x = MarkLock::new(&mut cs, 0, ALL_MARKS).unwrap();
        assert_eq!(x.mark_type(), MarkType::MarkIo);
        let y = MarkLock::new(&mut cs, 0, MarkType::Mark3.code()).unwrap();
        assert_eq!(y.mark_type(), MarkType::Mark3);
    }

    #[test]
    fn pair_lock_claims_each_context_once() {
        let mut cs = [Context::default(), Context::default()];
        let _first = MarkLock::new(&mut cs, 1, ALL_MARKS).unwrap();
        let mut p = MarkLock::new_pair(&mut cs, 0, 1).unwrap();
        assert_eq!(p.mark_type1(), MarkType::Mark);
        assert_eq!(p.mark_type2(), MarkType::Mark2);
        // each context advanced once and locked on its own mark (WR-1)
        assert_eq!(cs[0].current_mark(MarkType::Mark), 3);
        assert_eq!(cs[1].current_mark(MarkType::Mark2), 3);
        assert!(cs[1].is_mark_locked(MarkType::Mark));
        assert!(cs[1].is_mark_locked(MarkType::Mark2));
        p.release(&mut cs).unwrap();
        assert!(!cs[0].is_mark_locked(MarkType::Mark));
        assert!(!cs[1].is_mark_locked(MarkType::Mark2));
        assert!(cs[1].is_mark_locked(MarkType::Mark));
        let same = MarkLock::new_pair(&mut cs, 0, 0).unwrap();
        assert_eq!(same.mark_type2(), same.mark_type1());
        assert!(MarkLock::new_pair(&mut cs, 0, 2).is_err());
    }

    #[test]
    fn set_context_rebinds() {
        let mut cs = [Context::default(), Context::default()];
        let mut l = MarkLock::unbound();
        assert_eq!(
            l.set_context(&mut cs, 1, ALL_MARKS).unwrap(),
            MarkType::Mark
        );
        assert_eq!(cs[1].current_mark(MarkType::Mark), 1);
        assert_eq!(l.set_context_pair(&mut cs, 0, 1).unwrap(), MarkType::Mark);
        assert!(cs[0].is_mark_locked(MarkType::Mark));
        assert!(cs[1].is_mark_locked(MarkType::Mark));
        l.release(&mut cs).unwrap();
        assert!(!cs[0].is_mark_locked(MarkType::Mark));
        assert!(!cs[1].is_mark_locked(MarkType::Mark));
    }

    #[test]
    fn scoped_kernel_lock() {
        let mut k = Kernel::default();
        let m = with_mark_lock(&mut k, ALL_MARKS, |k, m| {
            assert!(k.context.is_mark_locked(m));
            m
        })
        .unwrap();
        assert_eq!(m, MarkType::Mark);
        assert!(!k.context.is_mark_locked(m));
    }

    #[test]
    fn api_context_slot() {
        let mut slot = None;
        create_context(&mut slot);
        get_or_create_context(&mut slot).set_doing_boolean(true);
        create_context(&mut slot);
        assert!(get_or_create_context(&mut slot).doing_boolean());
        let mp = MassPropertyBehavior::default();
        assert_eq!(mp.density, 1.0);
        assert_eq!(mp.face_area_behavior, 0);
    }

    #[test]
    fn wr1_two_contexts_each_advance_and_lock_their_own_mark() {
        // Case A: context 0 already holds `Mark`, so context 0 picks `Mark2` while
        // context 1 picks `Mark`. Pinned v1.0.1 advanced context 0's `Mark2` twice,
        // left context 1's `Mark` unadvanced and unlocked, and locked context 1's
        // `Mark2`, which `release` then left locked.
        {
            let mut cs = [Context::default(), Context::default()];
            let mut outer0 = MarkLock::new(&mut cs, 0, ALL_MARKS).unwrap();
            let mut pair = MarkLock::new_pair(&mut cs, 0, 1).unwrap();
            assert_eq!(pair.mark_type1(), MarkType::Mark2);
            assert_eq!(pair.mark_type2(), MarkType::Mark);
            // Each context is advanced once on its own claimed mark and locks
            // `(ctx2, mark_type2)`.
            assert_eq!(cs[0].current_mark(MarkType::Mark2), 3);
            assert!(cs[0].is_mark_locked(MarkType::Mark2));
            assert_eq!(cs[1].current_mark(MarkType::Mark), 3);
            assert!(cs[1].is_mark_locked(MarkType::Mark));
            assert_eq!(cs[1].current_mark(MarkType::Mark2), 1);
            assert!(!cs[1].is_mark_locked(MarkType::Mark2));
            pair.new_mark(&mut cs).unwrap();
            assert_eq!(cs[0].current_mark(MarkType::Mark2), 5);
            assert_eq!(cs[1].current_mark(MarkType::Mark), 5);
            pair.release(&mut cs).unwrap();
            outer0.release(&mut cs).unwrap();
            for m in ALL {
                assert!(!cs[0].is_mark_locked(m));
                assert!(!cs[1].is_mark_locked(m));
            }
        }

        // Case B (vice versa): context 1 already holds `Mark`, so context 0 picks `Mark`
        // while context 1 picks `Mark2`. Pinned v1.0.1 left `(1, Mark2)` unlocked, so a
        // nested claim on context 1 collided with `pair.mark_type2()`.
        {
            let mut cs = [Context::default(), Context::default()];
            let mut outer1 = MarkLock::new(&mut cs, 1, ALL_MARKS).unwrap();
            let mut pair = MarkLock::new_pair(&mut cs, 0, 1).unwrap();
            assert_eq!(pair.mark_type1(), MarkType::Mark);
            assert_eq!(pair.mark_type2(), MarkType::Mark2);
            assert_eq!(cs[0].current_mark(MarkType::Mark), 3);
            assert_eq!(cs[1].current_mark(MarkType::Mark2), 3);
            assert!(cs[0].is_mark_locked(MarkType::Mark));
            assert!(cs[1].is_mark_locked(MarkType::Mark));
            assert!(cs[1].is_mark_locked(MarkType::Mark2));
            let mut nested = MarkLock::new(&mut cs, 1, ALL_MARKS).unwrap();
            assert_eq!(nested.mark_type(), MarkType::Mark3);
            nested.release(&mut cs).unwrap();
            pair.release(&mut cs).unwrap();
            assert!(!cs[0].is_mark_locked(MarkType::Mark));
            assert!(!cs[1].is_mark_locked(MarkType::Mark2));
            assert!(cs[1].is_mark_locked(MarkType::Mark));
            outer1.release(&mut cs).unwrap();
            for m in ALL {
                assert!(!cs[0].is_mark_locked(m));
                assert!(!cs[1].is_mark_locked(m));
            }
        }
    }

    #[test]
    fn wr1_same_context_and_out_of_bounds() {
        {
            let mut cs = [Context::default(), Context::default()];
            let mut held = MarkLock::new(&mut cs, 1, ALL_MARKS).unwrap();
            assert_eq!(held.mark_type(), MarkType::Mark);

            let mut same0 = MarkLock::new_pair(&mut cs, 0, 0).unwrap();
            assert_eq!(same0.mark_type1(), MarkType::Mark);
            assert_eq!(same0.mark_type2(), MarkType::Mark);
            assert_eq!(same0.context(), Some(0));
            assert_eq!(same0.context2(), Some(0));
            assert_eq!(cs[0].current_mark(MarkType::Mark), 3);
            assert!(cs[0].is_mark_locked(MarkType::Mark));
            same0.release(&mut cs).unwrap();
            assert!(!cs[0].is_mark_locked(MarkType::Mark));

            let mut same1 = MarkLock::new_pair(&mut cs, 1, 1).unwrap();
            assert_eq!(same1.mark_type1(), MarkType::Mark2);
            assert_eq!(same1.mark_type2(), MarkType::Mark2);
            assert_eq!(cs[1].current_mark(MarkType::Mark2), 3);
            assert!(cs[1].is_mark_locked(MarkType::Mark2));
            same1.release(&mut cs).unwrap();
            held.release(&mut cs).unwrap();
            for m in ALL {
                assert!(!cs[0].is_mark_locked(m));
                assert!(!cs[1].is_mark_locked(m));
            }

            // Out-of-bounds indices fail without mutating any context.
            let mut fresh = [Context::default(), Context::default()];
            for (c1, c2) in [(0, 2), (2, 0), (2, 2)] {
                assert!(matches!(
                    MarkLock::new_pair(&mut fresh, c1, c2),
                    Err(SolidError::InvalidInput {
                        operation: "geom::context::MarkLock::new_pair",
                        ..
                    })
                ));
                for c in &fresh {
                    assert_eq!(c.current_mark(MarkType::Mark), 1);
                    for m in ALL {
                        assert!(!c.is_mark_locked(m));
                    }
                }
            }
            let mut empty: [Context; 0] = [];
            assert!(MarkLock::new_pair(&mut empty, 0, 0).is_err());
        }
    }
    #[test]
    fn old_observers_keep_generic_notifications_without_boundary_event_storage() {
        use std::sync::{
            atomic::{AtomicUsize, Ordering},
            Arc,
        };
        #[derive(Debug)]
        struct OldObserver(Arc<AtomicUsize>);
        impl NotifyCallback for OldObserver {
            fn execute(
                &mut self,
                _operation: object::NotifyOperation,
                _caller: object::ObjectRef,
                _first: Option<object::ObjectRef>,
                _second: Option<object::ObjectRef>,
                _third: Option<object::ObjectRef>,
            ) -> Result<()> {
                self.0.fetch_add(1, Ordering::Relaxed);
                Ok(())
            }
        }
        let calls = Arc::new(AtomicUsize::new(0));
        let mut context = Context::default();
        context.set_user_notify_callback(Some(Box::new(OldObserver(calls.clone()))));
        context.pending_notifications = Some(Vec::new());
        let source = object::ObjectRef {
            type_code: crate::topology::edge::TYPE,
            key: ObjectKey(101),
        };
        let target = object::ObjectRef {
            key: ObjectKey(102),
            ..source
        };
        object::report_boundary_edit(
            Some(&mut context),
            object::BoundaryEdit::Copied { source, target },
        );
        assert!(
            context.pending_notifications.as_ref().unwrap().is_empty(),
            "default observers opt out before the optional boxed event can be queued"
        );
        assert_eq!(calls.load(Ordering::Relaxed), 0);
        context.notify_observers(CallbackEvent::Notify(
            object::NotifyOperation::Copy,
            source,
            [Some(target), None, None],
        ));
        let pending = context.pending_notifications.take().unwrap();
        assert_eq!(
            pending.len(),
            1,
            "the old generic notification is retained unchanged"
        );
        for event in pending {
            event.send(context.user_notify_callback_mut().unwrap(), 0);
        }
        assert_eq!(calls.load(Ordering::Relaxed), 1);
    }

    #[test]
    fn producer_event_storage_fits_the_canonical_architecture_independent_charge() {
        let payload = size_of::<object::BoundaryEdit>();
        let queued = size_of::<CallbackEvent>();
        assert!(payload + queued + 8 <= object::BOUNDARY_EVENT_WORK);
        assert_eq!(object::BOUNDARY_EVENT_WORK, 24 * 8);
    }
    #[test]
    fn optional_proof_work_clones_spend_one_operation_allowance() {
        let work = ProofWork::new(80);
        let second_direction = work.clone();
        assert!(work.charge(Some(8)));
        assert!(second_direction.charge(Some(8)));
        assert!(!work.charge(Some(1)));
        assert!(second_direction.is_disabled());
        assert!(!second_direction.charge(Some(0)));
    }

    #[test]
    fn optional_proof_work_overflow_cannot_reset_or_rebind_its_owner() {
        let work = ProofWork::new(2_000_000);
        let same_round = work.clone();
        let other_operation = ProofWork::new(2_000_000);
        assert!(work.same_operation(&same_round));
        assert!(!work.same_operation(&other_operation));
        assert!(!work.charge(None));
        assert!(!same_round.charge(Some(1)));
        assert!(other_operation.charge(Some(1)));
        assert!(matches!(
            work.stopped("optional proof"),
            SolidError::OutOfFuel { .. }
        ));
    }

    #[derive(Debug)]
    struct RelayLog(Arc<Mutex<Vec<ObjectKey>>>);

    impl NotifyCallback for RelayLog {
        fn execute(
            &mut self,
            _operation: object::NotifyOperation,
            caller: object::ObjectRef,
            _first: Option<object::ObjectRef>,
            _second: Option<object::ObjectRef>,
            _third: Option<object::ObjectRef>,
        ) -> Result<()> {
            self.0.lock().unwrap().push(caller.key);
            Ok(())
        }

        fn boundary_edit(&mut self, _event: object::BoundaryEdit) {
            self.0.lock().unwrap().push(ObjectKey(u64::MAX));
        }
    }

    fn relay_event(context: &mut Context, key: u64) {
        context.notify_observers(CallbackEvent::Notify(
            object::NotifyOperation::PreEdit,
            object::ObjectRef {
                type_code: crate::topology::edge::TYPE,
                key: ObjectKey(key),
            },
            [None; 3],
        ));
    }

    fn relay_destination(work: &ProofWork, log: &Arc<Mutex<Vec<ObjectKey>>>) -> Context {
        let mut context = Context::default();
        context.set_proof_work(Some(work.clone()));
        context.set_user_notify_callback(Some(Box::new(RelayLog(log.clone()))));
        context
    }

    #[test]
    fn metadata_relay_records_nested_commit_emissions_once_with_or_without_callbacks() {
        for old_callback in [false, true] {
            let mut k = Kernel::default();
            let old = Arc::new(Mutex::new(Vec::new()));
            if old_callback {
                k.context
                    .set_user_notify_callback(Some(Box::new(RelayLog(old.clone()))));
            }
            let callback = k
                .context
                .user_notify_callback()
                .map(|c| std::ptr::from_ref(c).cast::<()>());
            let work = ProofWork::new(32_000);
            let relay = MetadataRelay::new(work.clone()).unwrap();
            Context::with_metadata_relay(&mut k, Some(relay.clone()), |k| {
                Context::with_committed_notifications(k, |k| {
                    relay_event(&mut k.context, 1);
                    Context::with_committed_notifications(k, |k| {
                        relay_event(&mut k.context, 2);
                        Ok(())
                    })?;
                    relay_event(&mut k.context, 3);
                    Ok(())
                })
            })
            .unwrap();
            assert_eq!(
                callback,
                k.context
                    .user_notify_callback()
                    .map(|c| std::ptr::from_ref(c).cast::<()>())
            );
            assert!(k.context.metadata_relay.is_none());
            let expected = vec![ObjectKey(1), ObjectKey(2), ObjectKey(3)];
            assert_eq!(
                *old.lock().unwrap(),
                if old_callback {
                    expected.clone()
                } else {
                    vec![]
                }
            );
            let log = Arc::new(Mutex::new(Vec::new()));
            relay.drain_into(&mut relay_destination(&work, &log));
            assert_eq!(*log.lock().unwrap(), expected);
            assert!(!work.is_disabled());
        }
    }

    #[test]
    fn metadata_relay_survives_leases_and_drains_before_outer_callback_commit() {
        let mut k = Kernel::default();
        let old = Arc::new(Mutex::new(Vec::new()));
        k.context
            .set_user_notify_callback(Some(Box::new(RelayLog(old.clone()))));
        let work = ProofWork::new(32_000);
        let relay = MetadataRelay::new(work.clone()).unwrap();
        let log = Arc::new(Mutex::new(Vec::new()));
        let mut destination = relay_destination(&work, &log);
        Context::with_committed_notifications(&mut k, |k| {
            Context::with_metadata_relay(k, Some(relay.clone()), |k| {
                Context::with_committed_notifications(k, |k| {
                    relay_event(&mut k.context, 11);
                    Context::with_notification_context(k, |k, notifications| {
                        assert!(k.context.metadata_relay.is_none());
                        assert!(notifications.metadata_relay.is_some());
                        assert!(notifications.metadata_copy().metadata_relay.is_none());
                        relay_event(notifications, 12);
                    })?;
                    Ok(())
                })
            })?;
            assert!(
                old.lock().unwrap().is_empty(),
                "original outer transaction remains pending"
            );
            relay.drain_into(&mut destination);
            assert_eq!(*log.lock().unwrap(), vec![ObjectKey(11), ObjectKey(12)]);
            relay_event(&mut k.context, 13);
            Ok(())
        })
        .unwrap();
        assert_eq!(
            *old.lock().unwrap(),
            vec![ObjectKey(11), ObjectKey(12), ObjectKey(13)]
        );
        assert_eq!(*log.lock().unwrap(), vec![ObjectKey(11), ObjectKey(12)]);
        assert!(k.context.metadata_relay.is_none());
    }

    #[test]
    fn metadata_relay_failed_or_unwound_edits_restore_scope_and_disable_evidence() {
        for unwind in [false, true] {
            let mut k = Kernel::default();
            let old = Arc::new(Mutex::new(Vec::new()));
            if unwind {
                k.context
                    .set_user_notify_callback(Some(Box::new(RelayLog(old.clone()))));
            }
            let work = ProofWork::new(32_000);
            let relay = MetadataRelay::new(work.clone()).unwrap();
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                Context::with_metadata_relay(&mut k, Some(relay.clone()), |k| {
                    Context::with_committed_notifications(k, |k| {
                        relay_event(&mut k.context, 21);
                        assert!(!unwind, "test atomic edit unwind");
                        Err::<(), _>(SolidError::invalid_input("relay test", "refused edit"))
                    })
                })
            }));
            if unwind {
                assert!(result.is_err());
            } else {
                assert!(matches!(
                    result.unwrap(),
                    Err(SolidError::InvalidInput {
                        operation: "relay test",
                        ..
                    })
                ));
            }
            assert!(k.context.metadata_relay.is_none());
            assert!(old.lock().unwrap().is_empty());
            assert!(work.is_disabled());
            let log = Arc::new(Mutex::new(Vec::new()));
            relay.drain_into(&mut relay_destination(&work, &log));
            assert!(log.lock().unwrap().is_empty());
        }
    }

    #[test]
    fn metadata_relay_exhaustion_keeps_original_callback_and_result() {
        let mut k = Kernel::default();
        let old = Arc::new(Mutex::new(Vec::new()));
        k.context
            .set_user_notify_callback(Some(Box::new(RelayLog(old.clone()))));
        let work = ProofWork::new(1_000);
        let relay = MetadataRelay::new(work.clone()).unwrap();
        let value = Context::with_metadata_relay(&mut k, Some(relay.clone()), |k| {
            relay_event(&mut k.context, 31);
            Ok(7)
        })
        .unwrap();
        assert_eq!(value, 7);
        assert_eq!(*old.lock().unwrap(), vec![ObjectKey(31)]);
        assert!(work.is_disabled());
        assert!(k.context.metadata_relay.is_none());
        let log = Arc::new(Mutex::new(Vec::new()));
        relay.drain_into(&mut relay_destination(&work, &log));
        assert!(log.lock().unwrap().is_empty());
    }

    #[test]
    fn metadata_relay_conflict_preserves_outer_stream_and_pending_destination() {
        let mut k = Kernel::default();
        let work = ProofWork::new(32_000);
        let relay = MetadataRelay::new(work.clone()).unwrap();
        let other_work = ProofWork::new(32_000);
        let other = MetadataRelay::new(other_work.clone()).unwrap();
        Context::with_metadata_relay(&mut k, Some(relay.clone()), |k| {
            Context::with_metadata_relay(k, Some(other.clone()), |k| {
                relay_event(&mut k.context, 41);
                Ok(())
            })
        })
        .unwrap();
        assert!(other_work.is_disabled());
        assert!(!work.is_disabled());
        let log = Arc::new(Mutex::new(Vec::new()));
        let mut destination = relay_destination(&work, &log);
        destination.pending_notifications = Some(Vec::new());
        relay.drain_into(&mut destination);
        assert!(log.lock().unwrap().is_empty());
        let events = destination.pending_notifications.take().unwrap();
        assert_eq!(events.len(), 1);
        for event in events {
            destination.deliver_observers(event);
        }
        assert_eq!(*log.lock().unwrap(), vec![ObjectKey(41)]);
    }

    #[test]
    fn metadata_relay_typed_producers_opt_in_without_replacing_old_observer() {
        let mut k = Kernel::default();
        let old = Arc::new(Mutex::new(Vec::new()));
        k.context
            .set_user_notify_callback(Some(Box::new(RelayLog(old.clone()))));
        let work = ProofWork::new(32_000);
        let relay = MetadataRelay::new(work.clone()).unwrap();
        Context::with_metadata_relay(&mut k, Some(relay.clone()), |k| {
            assert!(object::reserve_boundary_source_work(
                Some(&mut k.context),
                2
            ));
            let source = object::ObjectRef {
                type_code: crate::topology::edge::TYPE,
                key: ObjectKey(51),
            };
            object::report_boundary_edit(
                Some(&mut k.context),
                object::BoundaryEdit::Copied {
                    source,
                    target: object::ObjectRef {
                        key: ObjectKey(52),
                        ..source
                    },
                },
            );
            Ok(())
        })
        .unwrap();
        let events = relay.state.lock().unwrap();
        assert_eq!(events.events.len(), 1);
        assert!(
            matches!(&events.events[0], CallbackEvent::BoundaryEdit(edit, _)
            if matches!(**edit, object::BoundaryEdit::Copied { source, target }
                if source.key == ObjectKey(51) && target.key == ObjectKey(52)))
        );
        assert!(
            old.lock().unwrap().is_empty(),
            "the original observer opted out and must receive no boundary callback"
        );
    }

    #[derive(Debug)]
    struct AdmittedBoundaryObserver {
        admitted: bool,
        log: Arc<Mutex<Vec<ObjectKey>>>,
    }

    impl NotifyCallback for AdmittedBoundaryObserver {
        fn execute(
            &mut self,
            _operation: object::NotifyOperation,
            caller: object::ObjectRef,
            _first: Option<object::ObjectRef>,
            _second: Option<object::ObjectRef>,
            _third: Option<object::ObjectRef>,
        ) -> Result<()> {
            self.log.lock().unwrap().push(caller.key);
            Ok(())
        }

        fn reserve_boundary_edit(&mut self, _work: usize) -> bool {
            self.admitted
        }

        fn boundary_edit(&mut self, _event: object::BoundaryEdit) {
            self.log.lock().unwrap().push(ObjectKey(u64::MAX));
        }
    }

    fn install_admitted_observers(
        context: &mut Context,
        admitted: [bool; 2],
    ) -> [Arc<Mutex<Vec<ObjectKey>>>; 2] {
        let logs = [
            Arc::new(Mutex::new(Vec::new())),
            Arc::new(Mutex::new(Vec::new())),
        ];
        context.set_user_notify_callback(Some(Box::new(AdmittedBoundaryObserver {
            admitted: admitted[0],
            log: logs[0].clone(),
        })));
        context.set_sys_notify_callback(Some(Box::new(AdmittedBoundaryObserver {
            admitted: admitted[1],
            log: logs[1].clone(),
        })));
        logs
    }

    #[test]
    fn typed_admission_is_per_callback_and_retained_through_nested_commit() {
        for admitted in [[true, false], [false, true]] {
            let mut k = Kernel::default();
            let logs = install_admitted_observers(&mut k.context, admitted);
            Context::with_committed_notifications(&mut k, |k| {
                Context::with_committed_notifications(k, |k| {
                    relay_event(&mut k.context, 71);
                    let target = object::ObjectRef {
                        type_code: crate::topology::edge::TYPE,
                        key: ObjectKey(72),
                    };
                    object::report_boundary_edit(
                        Some(&mut k.context),
                        object::BoundaryEdit::FreshAllocated { target },
                    );
                    Ok(())
                })
            })
            .unwrap();
            for (index, log) in logs.iter().enumerate() {
                assert_eq!(
                    *log.lock().unwrap(),
                    if admitted[index] {
                        vec![ObjectKey(71), ObjectKey(u64::MAX)]
                    } else {
                        vec![ObjectKey(71)]
                    }
                );
            }
        }
    }

    #[test]
    fn relayed_typed_admission_is_reserved_for_each_destination_callback() {
        for source_admitted in [[true, false], [false, true]] {
            let mut k = Kernel::default();
            let original = install_admitted_observers(&mut k.context, source_admitted);
            let work = ProofWork::new(32_000);
            let relay = MetadataRelay::new(work.clone()).unwrap();
            Context::with_metadata_relay(&mut k, Some(relay.clone()), |k| {
                let target = object::ObjectRef {
                    type_code: crate::topology::edge::TYPE,
                    key: ObjectKey(81),
                };
                object::report_boundary_edit(
                    Some(&mut k.context),
                    object::BoundaryEdit::FreshAllocated { target },
                );
                Ok(())
            })
            .unwrap();
            let mut destination = Context::default();
            destination.set_proof_work(Some(work.clone()));
            let admitted = [!source_admitted[0], !source_admitted[1]];
            let delivered = install_admitted_observers(&mut destination, admitted);
            destination.pending_notifications = Some(Vec::new());
            relay.drain_into(&mut destination);
            for event in destination.pending_notifications.take().unwrap() {
                destination.deliver_observers(event);
            }
            for index in 0..2 {
                assert_eq!(
                    original[index].lock().unwrap().len(),
                    usize::from(source_admitted[index])
                );
                assert_eq!(
                    delivered[index].lock().unwrap().len(),
                    usize::from(admitted[index])
                );
            }
            assert!(!work.is_disabled());
        }
    }

    #[test]
    fn a_conflicting_relay_with_the_same_owner_does_not_disable_the_outer_stream() {
        let mut k = Kernel::default();
        let work = ProofWork::new(32_000);
        let outer = MetadataRelay::new(work.clone()).unwrap();
        let inner = MetadataRelay::new(work.clone()).unwrap();
        Context::with_metadata_relay(&mut k, Some(outer.clone()), |k| {
            relay_event(&mut k.context, 91);
            Context::with_metadata_relay(k, Some(inner.clone()), |k| {
                relay_event(&mut k.context, 92);
                Ok(())
            })?;
            relay_event(&mut k.context, 93);
            Ok(())
        })
        .unwrap();
        assert!(!work.is_disabled());
        let log = Arc::new(Mutex::new(Vec::new()));
        outer.drain_into(&mut relay_destination(&work, &log));
        assert_eq!(
            *log.lock().unwrap(),
            vec![ObjectKey(91), ObjectKey(92), ObjectKey(93)]
        );
        let rejected = Arc::new(Mutex::new(Vec::new()));
        inner.drain_into(&mut relay_destination(&work, &rejected));
        assert!(rejected.lock().unwrap().is_empty());
        assert!(!work.is_disabled());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
