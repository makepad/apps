
    use super::*;

    #[derive(Debug, Clone, Copy, PartialEq)]
    struct Obj(u32, ObjectKind);

    impl SolutionObject for Obj {
        fn kind(&self) -> ObjectKind {
            self.1
        }
    }

    fn single(value: f64, params: &[f64]) -> Solution<Obj> {
        let mut s = Solution::new();
        s.solution_type = SolutionType::SingleValue;
        s.num_variables = params.len();
        s.start.solution_value = value;
        for (i, &p) in params.iter().enumerate() {
            *s.start.param_mut(i).unwrap() = p;
        }
        s
    }

    fn range(params0: &[f64], params1: &[f64]) -> Solution<Obj> {
        let mut s = single(0.0, params0);
        s.solution_type = SolutionType::RangeOfValues;
        for (i, &p) in params1.iter().enumerate() {
            *s.end.param_mut(i).unwrap() = p;
        }
        s
    }

    #[test]
    fn enums_and_types() {
        for t in SolutionType::ALL {
            assert_eq!(SolutionType::from_code(t.code()), Some(t));
        }
        assert_eq!(SolutionType::from_code(5), None);
        for k in SortKey::ALL {
            assert_eq!(SortKey::from_code(k.code()), Some(k));
        }
        assert!(ObjectKind::CPolyFace.is_kind_of(ObjectKind::PolyFace));
        assert!(!ObjectKind::PolyFace.is_kind_of(ObjectKind::CPolyFace));
        let a: SolutionArray<Obj> = SolutionArray::new();
        assert_eq!(a.type_code(), 12020);
        assert!(a.is_kind_of(12020) && a.is_kind_of(object::OBJECT_TYPE) && !a.is_kind_of(14001));
        assert_eq!(a.type_string(), "SmSolutionArray_TYPE");
        assert_eq!(
            Solution::<Obj>::zeroed().solution_type,
            SolutionType::NodesOnly
        );
        assert_eq!(Solution::<Obj>::new().solution_type, SolutionType::Unknown);
    }

    fn with_contact(mut s: Solution<Obj>, contact: Contact) -> Solution<Obj> {
        s.contact = contact;
        s
    }

    /// A new, zeroed or reset solution is unclassified; the contact travels with its
    /// solution through a copy, the sorted insertion and the handle change.
    #[test]
    fn contact_survives_copy_and_sort() {
        assert_eq!(Solution::<Obj>::new().contact, Contact::Unclassified);
        assert_eq!(Solution::<Obj>::zeroed().contact, Contact::Unclassified);
        assert_eq!(Contact::default(), Contact::Unclassified);
        let crossing = with_contact(single(3.0, &[3.0]), Contact::Crossing);
        let copy = crossing;
        assert_eq!(copy.contact, Contact::Crossing);
        let mut cleared = crossing;
        cleared.reset();
        assert_eq!(cleared.contact, Contact::Unclassified);

        let mut a: SolutionArray<Obj> = SolutionArray::new();
        for (v, contact) in [
            (3.0, Contact::Crossing),
            (1.0, Contact::Touching),
            (2.0, Contact::Undecided),
            (0.5, Contact::Unclassified),
        ] {
            a.add_sorted_solution(
                &with_contact(single(v, &[v]), contact),
                SortKey::BySolutionValue,
            )
            .unwrap();
        }
        let sorted: Vec<_> = a
            .as_slice()
            .iter()
            .map(|s| (s.start.solution_value, s.contact))
            .collect();
        assert_eq!(
            sorted,
            [
                (0.5, Contact::Unclassified),
                (1.0, Contact::Touching),
                (2.0, Contact::Undecided),
                (3.0, Contact::Crossing),
            ]
        );
        a.insert_at(0, &crossing, 1);
        a.swap(0, 4).unwrap();
        assert_eq!(a.get(4).map(|s| s.contact), Some(Contact::Crossing));
        let bare: SolutionArray<Obj> = a.without_objects();
        let contacts: Vec<_> = bare.as_slice().iter().map(|s| s.contact).collect();
        let held: Vec<_> = a.as_slice().iter().map(|s| s.contact).collect();
        assert_eq!(contacts, held);

        // the shared contact id: none on a new solution, kept by a copy, a sort, a swap, a
        // truncation and the objects' clearing, cleared by a reset
        assert_eq!(Solution::<Obj>::new().shared_contact, None);
        let id = core::num::NonZeroU32::new(7).map(ContactId);
        let mut linked = crossing;
        linked.shared_contact = id;
        let copy = linked;
        assert_eq!(copy.shared_contact, id);
        let mut cleared = linked;
        cleared.reset();
        assert_eq!(cleared.shared_contact, None);
        // the limit root mark: none on a new solution, kept by a copy, cleared by a reset, so
        // a solution reset and filled again for another root carries none
        assert!(!Solution::<Obj>::new().limit_root);
        let mut limit = crossing;
        limit.limit_root = true;
        let copy = limit;
        assert!(copy.limit_root);
        let mut reused = limit;
        reused.reset();
        assert!(!reused.limit_root);
        reused.solution_type = SolutionType::SingleValue;
        reused.contact = Contact::Crossing;
        assert!(!reused.limit_root);
        let mut a: SolutionArray<Obj> = SolutionArray::new();
        for v in [3.0, 1.0] {
            let mut s = single(v, &[v]);
            s.shared_contact = id;
            a.add_sorted_solution(&s, SortKey::BySolutionValue).unwrap();
        }
        a.add_sorted_solution(&single(2.0, &[2.0]), SortKey::BySolutionValue)
            .unwrap();
        a.swap(0, 1).unwrap();
        let ids: Vec<_> = a.as_slice().iter().map(|s| s.shared_contact).collect();
        assert_eq!(ids, [None, id, id]);
        let bare: SolutionArray<Obj> = a.without_objects();
        let kept: Vec<_> = bare.as_slice().iter().map(|s| s.shared_contact).collect();
        assert_eq!(kept, ids);
        a.swap(0, 1).unwrap();
        a.set_size(1);
        assert_eq!(a.get(0).map(|s| s.shared_contact), Some(id));
    }

    /// The merge rule: two solutions merged by a tolerance keep the shared type when both
    /// are unclassified or touching, and any other pair gives undecided: an unclassified one
    /// with a decided one (nothing shows the decided type is the other's), and two crossings
    /// (they may be two contacts). A range taking in a solution stays unclassified only when
    /// both are.
    #[test]
    fn merged_contacts() {
        use Contact::{Crossing, Touching, Unclassified, Undecided};
        let all = [Unclassified, Crossing, Touching, Undecided];
        for x in all {
            // the same type on both, two crossings apart (they may be two contacts)
            let same = if x == Crossing { Undecided } else { x };
            assert_eq!(x.merged(x), same);
            // undecided stays undecided
            assert_eq!(Undecided.merged(x), Undecided);
            assert_eq!(x.merged(Undecided), Undecided);
            // a range: unclassified with unclassified alone
            let range = if x == Unclassified {
                Unclassified
            } else {
                Undecided
            };
            assert_eq!(Unclassified.absorbed(x), range);
            assert_eq!(x.absorbed(Unclassified), range);
            for y in [Crossing, Touching, Undecided] {
                assert_eq!(x.absorbed(y), Undecided);
            }
        }
        // an unclassified one with a decided one, in either order
        for x in [Crossing, Touching] {
            assert_eq!(Unclassified.merged(x), Undecided);
            assert_eq!(x.merged(Unclassified), Undecided);
        }
        // two decided types that differ
        assert_eq!(Crossing.merged(Touching), Undecided);
        assert_eq!(Touching.merged(Crossing), Undecided);

        // a duplicate the sorted insertion drops leaves the kept one both contacts,
        // whichever of the two is kept
        let mut a: SolutionArray<Obj> = SolutionArray::new();
        a.add_sorted_solution(
            &with_contact(single(2.0, &[2.0]), Crossing),
            SortKey::BySolutionValue,
        )
        .unwrap();
        let dup = with_contact(single(2.0 + 1e-7, &[2.0]), Touching);
        assert_eq!(
            a.add_sorted_solution(&dup, SortKey::BySolutionValue)
                .unwrap(),
            None
        );
        assert_eq!(a.len(), 1);
        assert_eq!(
            a.get(0).map(|s| (s.start.solution_value, s.contact)),
            Some((2.0, Undecided))
        );
        let mut b: SolutionArray<Obj> = SolutionArray::new();
        b.add_sorted_solution(&single(2.0 + 1e-7, &[2.0]), SortKey::BySolutionValue)
            .unwrap();
        let better = with_contact(single(2.0, &[2.0]), Crossing);
        assert_eq!(
            b.add_sorted_solution(&better, SortKey::BySolutionValue)
                .unwrap(),
            None
        );
        // (an unclassified one with a decided one: undecided)
        assert_eq!(
            b.get(0).map(|s| (s.start.solution_value, s.contact)),
            Some((2.0, Undecided))
        );
        // a duplicate merged loses a shared contact id, either one kept (nothing shows the
        // kept one is still that contact)
        let id = core::num::NonZeroU32::new(1).map(ContactId);
        for first in [true, false] {
            let mut c: SolutionArray<Obj> = SolutionArray::new();
            let mut s = with_contact(single(2.0 + 1e-7, &[2.0]), Crossing);
            let mut t = with_contact(single(2.0, &[2.0]), Crossing);
            if first {
                s.shared_contact = id;
            } else {
                t.shared_contact = id;
            }
            c.add_sorted_solution(&s, SortKey::BySolutionValue).unwrap();
            c.add_sorted_solution(&t, SortKey::BySolutionValue).unwrap();
            assert_eq!(
                c.get(0).map(|s| (s.contact, s.shared_contact)),
                Some((Undecided, None))
            );
        }
        // two boxed crossings merged are undecided and keep no unique box, whether the one
        // held or the one coming in is kept; a crossing not merged keeps its box
        let boxed = |value: f64, unique: [[f64; 2]; 2]| {
            let mut s = with_contact(single(value, &[2.0]), Crossing);
            s.unique = Some(unique);
            s
        };
        let (p, q) = ([[0.1, 0.2], [0.3, 0.4]], [[0.2, 0.3], [0.3, 0.4]]);
        for (held, incoming) in [(2.0, 2.0 + 1e-7), (2.0 + 1e-7, 2.0), (2.0, 2.0)] {
            let mut d: SolutionArray<Obj> = SolutionArray::new();
            d.add_sorted_solution(&boxed(held, p), SortKey::BySolutionValue)
                .unwrap();
            d.add_sorted_solution(&boxed(incoming, q), SortKey::BySolutionValue)
                .unwrap();
            assert_eq!(d.len(), 1);
            assert_eq!(
                d.get(0).map(|s| (s.contact, s.unique)),
                Some((Undecided, None)),
                "{held} {incoming}"
            );
        }
        let mut e: SolutionArray<Obj> = SolutionArray::new();
        e.add_sorted_solution(&boxed(2.0, p), SortKey::BySolutionValue)
            .unwrap();
        e.add_sorted_solution(&boxed(5.0, q), SortKey::BySolutionValue)
            .unwrap();
        assert_eq!(e.len(), 2);
        assert_eq!(e.get(0).and_then(|s| s.unique), Some(p));
        assert_eq!(e.get(1).and_then(|s| s.unique), Some(q));
    }

    #[test]
    fn end_access() {
        let mut e = SolutionEnd::new();
        *e.param_mut(9).unwrap() = 2.0;
        assert_eq!(e.param(9).unwrap(), 2.0);
        assert!(e.param(10).is_err() && e.param_mut(10).is_err());
        e.solution_value = 1.0;
        e.reset();
        assert_eq!(e, SolutionEnd::new());
    }

    #[test]
    fn classify_points_and_ranges() {
        let a = single(0.0, &[1.0, 2.0]);
        assert_eq!(
            a.classify_solution_end(&single(0.0, &[1.0, 2.0]), true)
                .unwrap()
                .code(),
            0
        );
        assert_eq!(
            a.classify_solution_end(&single(0.0, &[0.5, 2.0]), true)
                .unwrap()
                .code(),
            -2
        );
        assert_eq!(
            a.classify_solution_end(&single(0.0, &[1.5, 2.0]), true)
                .unwrap()
                .code(),
            2
        );
        assert_eq!(
            a.classify_solution_end(&single(0.0, &[1.0, 3.0]), true)
                .unwrap()
                .code(),
            3
        );
        assert_eq!(
            a.classify_solution_end(&single(1.0, &[1.0, 2.0]), true)
                .unwrap()
                .code(),
            3
        );
        assert_eq!(
            a.classify_solution_end(&single(0.0, &[1.0]), true)
                .unwrap()
                .code(),
            3
        );
        let r = range(&[0.0, 0.0], &[1.0, 1.0]);
        assert_eq!(
            r.classify_solution_end(&single(0.0, &[0.5, 0.5]), true)
                .unwrap()
                .code(),
            0
        );
        assert_eq!(
            r.classify_solution_end(&single(0.0, &[0.0, 0.0]), true)
                .unwrap()
                .code(),
            -1
        );
        assert_eq!(
            r.classify_solution_end(&single(0.0, &[1.0, 1.0]), true)
                .unwrap()
                .code(),
            1
        );
        assert_eq!(
            r.classify_solution_end(&single(0.0, &[-1.0, -1.0]), true)
                .unwrap()
                .code(),
            -2
        );
        assert_eq!(
            r.classify_solution_end(&single(0.0, &[2.0, 2.0]), true)
                .unwrap()
                .code(),
            2
        );
        assert_eq!(
            r.classify_solution_end(&single(0.0, &[2.0, 0.5]), true)
                .unwrap()
                .code(),
            3
        );
        let other = range(&[5.0, 5.0], &[0.5, 0.5]);
        assert_eq!(r.classify_solution_end(&other, false).unwrap().code(), 0);
        let mut bad = single(0.0, &[]);
        bad.num_variables = 11;
        assert!(a.classify_solution_end(&bad, true).is_err());
    }

    #[test]
    fn indices_and_points() {
        let mut s = single(0.0, &[0.25, 0.0, 0.0, 7.0, 8.0, 9.0]);
        let objs = [
            Obj(1, ObjectKind::Curve),
            Obj(2, ObjectKind::Face),
            Obj(3, ObjectKind::PolyEdge),
            Obj(4, ObjectKind::Volume),
        ];
        s.num_objects = 4;
        for (i, o) in objs.iter().enumerate() {
            s.objects[i] = Some(*o);
        }
        assert_eq!(s.index_of(Some(objs[2]), true).unwrap(), Some((2, 3)));
        assert_eq!(s.index_of(Some(objs[0]), false).unwrap(), Some((1, 1)));
        assert_eq!(
            s.index_of(Some(Obj(9, ObjectKind::Other)), true).unwrap(),
            None
        );
        let (p, q) = s.point(2, true).unwrap().unwrap();
        assert_eq!(
            (p, q),
            (Vec3::new(7.0, 8.0, 9.0), Vec3::new(0.25, 0.0, 0.0))
        );
        assert_eq!(s.point(3, false).unwrap(), None);
        assert_eq!(s.point(4, false).unwrap(), None);
        assert!(matches!(
            s.point(0, false),
            Err(SolidError::Unported { .. })
        ));
        assert!(matches!(
            s.point(1, false),
            Err(SolidError::Unported { .. })
        ));
        assert_eq!(
            s.point_of(Some(objs[3]), true, false).unwrap(),
            Some((Vec3::UNDEF, Vec3::ZERO))
        );
        assert_eq!(s.point_of(None, true, false).unwrap(), None);
        // null objects are rejected where upstream dereferences them
        s.objects[0] = None;
        assert!(s.index_of(Some(objs[2]), true).is_err());
        assert!(s.point(2, false).is_err());
        assert_eq!(s.object_tolerance(0).unwrap(), 0.0);
        assert_eq!(s.object_tolerance(7).unwrap(), 0.0);
        assert!(s.object_tolerance(1).is_err());
    }

    #[test]
    fn parameter_index_scans_first_object() {
        let mut s = single(0.0, &[0.0; 6]);
        s.num_objects = 3;
        s.objects = [
            Some(Obj(1, ObjectKind::Surface)),
            Some(Obj(2, ObjectKind::Curve)),
            Some(Obj(3, ObjectKind::Curve)),
            None,
            None,
        ];
        assert_eq!(s.object_index_for_parameter_index(1).unwrap(), Some((0, 1)));
        // passes 2..: the first object is examined again with a grown base index
        assert_eq!(s.object_index_for_parameter_index(3).unwrap(), Some((1, 1)));
        assert_eq!(s.object_index_for_parameter_index(5).unwrap(), Some((2, 1)));
        assert_eq!(s.object_index_for_parameter_index(6).unwrap(), None);
        s.objects[0] = Some(Obj(1, ObjectKind::Vertex));
        assert_eq!(s.object_index_for_parameter_index(2).unwrap(), Some((0, 0)));
        assert_eq!(s.parameter_interval(2).unwrap(), None);
        s.objects[0] = Some(Obj(1, ObjectKind::Other));
        assert_eq!(s.object_index_for_parameter_index(2).unwrap(), None);
        s.objects[0] = None;
        assert_eq!(s.object_index_for_parameter_index(2).unwrap(), None);
        s.objects[0] = Some(Obj(1, ObjectKind::Volume));
        assert!(matches!(
            s.parameter_interval(0),
            Err(SolidError::Unported { .. })
        ));
    }

    #[test]
    fn a_curve_handle_without_its_interval_is_invalid_input() {
        // every library path resolves a curve handle's interval (see
        // `curve_natural_interval`): one that cannot is a caller error, not a deferral
        let mut s = single(0.0, &[0.5]);
        s.num_objects = 1;
        s.objects[0] = Some(Obj(1, ObjectKind::Curve));
        assert!(matches!(
            s.parameter_interval(0),
            Err(SolidError::InvalidInput { .. })
        ));
    }

    #[test]
    fn array_editing() {
        let mut a: SolutionArray<Obj> = SolutionArray::with_capacity(8);
        assert!(a.is_empty());
        for v in 0..4 {
            assert_eq!(a.add(&single(f64::from(v), &[])), v as usize);
        }
        a.insert_at(1, &single(9.0, &[]), 2);
        let vals = |a: &SolutionArray<Obj>| {
            a.as_slice()
                .iter()
                .map(|s| s.start.solution_value)
                .collect::<Vec<_>>()
        };
        assert_eq!(vals(&a), [0.0, 9.0, 9.0, 1.0, 2.0, 3.0]);
        a.remove_at(1, 2);
        assert_eq!(vals(&a), [0.0, 1.0, 2.0, 3.0]);
        a.remove_at(3, 2); // past the end: nothing moves, size drops by 2
        assert_eq!(vals(&a), [0.0, 1.0]);
        a.insert_at(4, &single(5.0, &[]), 1);
        assert_eq!(vals(&a), [0.0, 1.0, 0.0, 0.0, 5.0]);
        assert_eq!(a.get(2).unwrap().solution_type, SolutionType::NodesOnly);
        a.swap(0, 4).unwrap();
        assert!(a.swap(0, 5).is_err());
        assert_eq!(a.get_at(0).unwrap().start.solution_value, 5.0);
        a.set_at(1, &single(7.0, &[])).unwrap();
        assert!(a.set_at(5, &single(7.0, &[])).is_err() && a.get_at(5).is_err());
        let mut b = SolutionArray::new();
        b.add(&single(8.0, &[]));
        assert_eq!(a.append(&b), 5);
        assert_eq!(vals(&a), [5.0, 7.0, 0.0, 0.0, 0.0, 8.0]);
        a.set_size(2);
        assert_eq!(a.len(), 2);
        a.get_mut(0).unwrap().start.solution_value = -1.0;
        a.reset();
        assert!(a.is_empty() && a.get(0).is_none());
        a.remove_at(0, 3);
        assert!(a.is_empty());
    }

    /// Fuzz regression: caller-chosen sizes, indices and counts that cannot be
    /// allocated return `InvalidInput` instead of aborting, leaving the array as is.
    #[test]
    fn huge_sizes_fail_softly() {
        let mut a: SolutionArray<Obj> = SolutionArray::new();
        a.add(&single(1.0, &[]));
        a.add(&single(2.0, &[]));
        let keep = a.clone();
        // Byte counts past isize::MAX, so the reservation fails on every target; sizes
        // the OS merely cannot back (2^33 solutions, ~2.5 TB) are granted lazily on
        // macOS and the fill then commits them.
        assert!(a.try_set_size(1 << 58).is_err());
        assert!(a.try_set_size(usize::MAX).is_err());
        assert!(a
            .try_insert_at(1 << 57, &single(3.0, &[]), 1 << 57)
            .is_err());
        assert!(a.try_insert_at(usize::MAX, &single(3.0, &[]), 1).is_err());
        assert!(a.try_insert_at(1, &single(3.0, &[]), usize::MAX).is_err());
        assert!(SolutionArray::<Obj>::try_with_capacity(usize::MAX).is_err());
        assert_eq!(a, keep);
        a.try_set_size(3).unwrap();
        a.try_insert_at(1, &single(9.0, &[]), 2).unwrap();
        assert_eq!(a.len(), 5);
        assert_eq!(a.get(1).unwrap().start.solution_value, 9.0);
        assert_eq!(a.get(4).unwrap().solution_type, SolutionType::NodesOnly);
    }

    #[test]
    fn capacity_hint_does_not_allocate_from_caller_count() {
        let mut a = SolutionArray::<Obj>::with_capacity(usize::MAX);
        assert!(a.is_empty());
        let solution = single(3.0, &[1.0]);
        a.add(&solution);
        assert_eq!(a.len(), 1);
        assert_eq!(a.get(0), Some(&solution));
    }

    #[test]
    fn insertion_matches_a_plain_list() {
        let mut a: SolutionArray<Obj> = SolutionArray::new();
        let mut plain: Vec<f64> = Vec::new();
        // front, back, middle, two copies, none
        for (v, at, count) in [
            (1.0, 0, 1),
            (2.0, 0, 1),
            (3.0, 2, 1),
            (4.0, 1, 2),
            (5.0, 0, 1),
            (6.0, 6, 1),
            (7.0, 3, 0),
        ] {
            a.insert_at(at, &single(v, &[]), count);
            for _ in 0..count {
                plain.insert(at, v);
            }
            let held: Vec<_> = a
                .as_slice()
                .iter()
                .map(|s| s.start.solution_value)
                .collect();
            assert_eq!(held, plain);
        }

        // by first parameter: a repeat of a held (value, parameter) is dropped,
        // and another value at a held parameter goes after the one held
        let mut b: SolutionArray<Obj> = SolutionArray::new();
        for (v, p, want) in [
            (0.0, 5.0, Some(0)),
            (0.0, 1.0, Some(0)),
            (0.0, 9.0, Some(2)),
            (0.0, 1.0, None),
            (0.0, 3.0, Some(1)),
            (0.0, 9.0, None),
            (1.0, 3.0, Some(2)),
        ] {
            assert_eq!(
                b.add_sorted_solution(&single(v, &[p]), SortKey::ByFirstParameter)
                    .unwrap(),
                want
            );
        }
        let held: Vec<_> = b
            .as_slice()
            .iter()
            .map(|s| (s.start.parameters[0], s.start.solution_value))
            .collect();
        assert_eq!(
            held,
            [(1.0, 0.0), (3.0, 0.0), (3.0, 1.0), (5.0, 0.0), (9.0, 0.0)]
        );
    }

    #[test]
    fn sorted_insertion() {
        let mut a: SolutionArray<Obj> = SolutionArray::new();
        for (v, want) in [(3.0, 0), (1.0, 0), (2.0, 1), (5.0, 3)] {
            assert_eq!(
                a.add_sorted_solution(&single(v, &[v]), SortKey::BySolutionValue)
                    .unwrap(),
                Some(want)
            );
        }
        // duplicate: rejected, the smaller-magnitude value kept
        assert_eq!(
            a.add_sorted_solution(&single(2.0 + 1e-7, &[2.0]), SortKey::BySolutionValue)
                .unwrap(),
            None
        );
        assert_eq!(
            a.add_sorted_solution(&single(BIG_DOUBLE, &[0.0]), SortKey::BySolutionValue)
                .unwrap(),
            None
        );
        assert_eq!(a.len(), 4);

        let mut b: SolutionArray<Obj> = SolutionArray::new();
        for p in [[1.0, 5.0], [1.0, 2.0], [0.5, 9.0], [1.0, 3.0]] {
            b.add_sorted_solution(&single(0.0, &p), SortKey::ByAllParameters)
                .unwrap();
        }
        let firsts: Vec<_> = b
            .as_slice()
            .iter()
            .map(|s| (s.start.parameters[0], s.start.parameters[1]))
            .collect();
        assert_eq!(firsts, [(0.5, 9.0), (1.0, 2.0), (1.0, 3.0), (1.0, 5.0)]);

        let mut c: SolutionArray<Obj> = SolutionArray::new();
        c.add_sorted_solution(&single(1.0, &[2.0]), SortKey::ByValueWithParameter)
            .unwrap();
        assert_eq!(
            c.add_sorted_solution(&single(1.0, &[1.0]), SortKey::ByValueWithParameter)
                .unwrap(),
            Some(0)
        );
        assert_eq!(
            c.add_sorted_solution(&single(0.5, &[9.0]), SortKey::ByValueWithParameter)
                .unwrap(),
            Some(0)
        );
        assert_eq!(
            c.add_sorted_solution(&single(0.0, &[0.0, 1.0]), SortKey::ByFirstTwoParameters)
                .unwrap(),
            Some(0)
        );
        assert_eq!(
            c.add_sorted_solution(&single(0.0, &[99.0]), SortKey::ByFirstParameter)
                .unwrap(),
            Some(4)
        );

        // curves as first objects need their parameter intervals: a handle that reports
        // none is invalid input (no library path names one, see `curve_natural_interval`)
        let mut d = single(0.0, &[0.5]);
        d.num_objects = 1;
        d.objects[0] = Some(Obj(1, ObjectKind::Curve));
        let mut e: SolutionArray<Obj> = SolutionArray::new();
        e.add_sorted_solution(&d, SortKey::BySolutionValue).unwrap();
        assert!(matches!(
            e.add_sorted_solution(&d, SortKey::BySolutionValue),
            Err(SolidError::InvalidInput { .. })
        ));
    }

    #[test]
    fn equality() {
        let a = range(&[1.0], &[2.0]);
        assert!(a.is_equal(&range(&[1.0], &[2.0])).unwrap());
        assert!(!a.is_equal(&range(&[1.0], &[2.1])).unwrap());
        assert!(!a.is_equal(&single(0.0, &[1.0])).unwrap());
        let mut b = range(&[1.0], &[2.0]);
        b.num_objects = 1;
        b.objects[0] = Some(Obj(1, ObjectKind::PolyVertex));
        assert!(!a.is_equal(&b).unwrap());
        let mut c = b;
        assert!(b.is_equal(&c).unwrap());
        c.objects[0] = Some(Obj(2, ObjectKind::PolyVertex));
        assert!(!b.is_equal(&c).unwrap());
        let mut r = a;
        r.reset();
        assert_eq!(r.solution_type, SolutionType::Unknown);
        assert_eq!(r.start.parameters[0], 1.0);
    }

    /// `at` borrows what `get_at` copies; `pair_mut` hands out two distinct solutions and refuses
    /// a pair out of order, the same index twice or an index past the size.
    #[test]
    fn borrowed_access() {
        let mut a: SolutionArray<Obj> = SolutionArray::new();
        a.add(&single(1.0, &[1.0]));
        a.add(&single(2.0, &[2.0]));
        a.add(&single(3.0, &[3.0]));
        assert_eq!(*a.at(1).unwrap(), a.get_at(1).unwrap());
        assert!(matches!(a.at(3), Err(SolidError::InvalidInput { .. })));
        let (x, y) = a.pair_mut(0, 2).unwrap();
        assert_eq!((x.start.solution_value, y.start.solution_value), (1.0, 3.0));
        x.start.solution_value = 10.0;
        y.start.solution_value = 30.0;
        assert_eq!(a.get_at(0).unwrap().start.solution_value, 10.0);
        assert_eq!(a.get_at(2).unwrap().start.solution_value, 30.0);
        for (i, j) in [(1, 1), (2, 1), (0, 3)] {
            assert!(matches!(
                a.pair_mut(i, j),
                Err(SolidError::InvalidInput { .. })
            ));
        }
    }

    /// The side record of a line solve: not run by default and after a reset; an
    /// undecided record built from intervals merges them, and is never empty (built from
    /// none, it is the whole line); scaled back, each interval is rounded outward; a ray
    /// that keeps its first hit keeps the intervals starting at or before it, and is
    /// complete when none does.
    #[test]
    fn the_side_record_has_three_states_and_follows_the_line_parameter() {
        let mut a: SolutionArray<Obj> = SolutionArray::new();
        assert_eq!(a.side_record(), &SideRecord::NotRun);
        assert_eq!(SideRecord::default(), SideRecord::NotRun);
        a.set_side_record(SideRecord::Complete);
        a.reset();
        assert_eq!(a.side_record(), &SideRecord::NotRun);

        let r = SideRecord::undecided(vec![[4.0, 5.0], [0.0, 1.0], [0.5, 2.0]]);
        assert_eq!(r, SideRecord::Undecided(vec![[0.0, 2.0], [4.0, 5.0]]));
        assert_eq!(
            SideRecord::undecided(Vec::new()),
            SideRecord::Undecided(vec![[f64::NEG_INFINITY, f64::INFINITY]])
        );

        let SideRecord::Undecided(scaled) = r.clone().unscaled(10.0) else {
            panic!();
        };
        assert_eq!(scaled.len(), 2);
        for ([lo, hi], [a0, a1]) in scaled.iter().zip([[0.0, 2.0], [4.0, 5.0]]) {
            assert!(*lo <= a0 / 10.0 && *hi >= a1 / 10.0);
            assert!(a0 / 10.0 - lo < 1.0e-15 && hi - a1 / 10.0 < 1.0e-15);
        }
        assert_eq!(
            r.clone().unscaled(f64::NAN),
            SideRecord::Undecided(vec![[f64::NEG_INFINITY, f64::INFINITY]])
        );
        assert_eq!(SideRecord::Complete.unscaled(10.0), SideRecord::Complete);
        assert_eq!(SideRecord::NotRun.unscaled(10.0), SideRecord::NotRun);

        assert_eq!(
            r.clone().before(3.0),
            SideRecord::Undecided(vec![[0.0, 2.0]])
        );
        assert_eq!(r.clone().before(4.0), r);
        assert_eq!(
            SideRecord::Undecided(vec![[4.0, 5.0]]).before(3.0),
            SideRecord::Complete
        );
        assert_eq!(r.clone().before(f64::NAN), r);
        assert_eq!(SideRecord::NotRun.before(3.0), SideRecord::NotRun);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
