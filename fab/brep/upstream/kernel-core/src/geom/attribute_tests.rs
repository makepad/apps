
    use super::*;

    const O1: ObjectKey = ObjectKey(1);
    const O2: ObjectKey = ObjectKey(2);
    const O3: ObjectKey = ObjectKey(3);

    #[test]
    fn behavior_codes_round_trip() {
        for c in 0..5 {
            assert_eq!(Behavior::from_code(c).unwrap().code(), c);
        }
        assert!(Behavior::from_code(5).is_err());
        assert!(Behavior::StandaloneCopy.is_copy() && Behavior::StandaloneCopy.is_standalone());
        assert!(!Behavior::Temp.is_copy() && !Behavior::Temp.is_reference());
    }

    #[test]
    fn make_copy_drops_behavior_for_long_vector_color() {
        let l = Attribute::long(7, 5, Behavior::StandaloneCopy).make_copy();
        assert_eq!(l.behavior(), Behavior::Copy);
        let t = Attribute::tag(ids::TAG, TagData::default(), Behavior::StandaloneCopy).make_copy();
        assert_eq!(t.behavior(), Behavior::StandaloneCopy);
        let c = Attribute::color(ids::COLOR, Vec3::new(1.0, 0.0, 0.0), Behavior::Reference);
        assert_eq!(c.make_copy().behavior(), Behavior::Copy);
        assert_eq!(
            c.make_copy().vector3d_value(),
            Some(Vec3::new(1.0, 0.0, 0.0))
        );
    }

    #[test]
    fn types_and_kinds() {
        let m = Attribute::merge_region(O1, 0, O2, 2);
        assert_eq!(m.type_code(), type_code::POINTER);
        assert!(m.is_kind_of(type_code::MERGE_REGION));
        assert!(!m.is_kind_of(type_code::POINTER));
        let c = Attribute::color(ids::COLOR, Vec3::new(0.0, 0.0, 0.0), Behavior::Copy);
        assert_eq!(c.type_string(), "SmVector3dAttribute_TYPE");
        assert!(c.is_kind_of(type_code::COLOR) && c.is_kind_of(type_code::VECTOR3D));
        assert!(c.is_kind_of(type_code::OBJECT) && c.is_propagated_through_booleans());
        assert!(!Attribute::new(1, Behavior::Copy).is_kind_of(type_code::LONG));
    }

    #[test]
    fn add_remove_and_delete() {
        let mut s = AttributeStore::new();
        let a = s.insert(Attribute::long(500, 1, Behavior::Copy)).unwrap();
        s.add_attribute(O1, a).unwrap();
        s.add_attribute(O1, a).unwrap(); // same attribute: ignored
        assert_eq!(s.attributes(O1), vec![a]);
        assert_eq!(s.users(a).unwrap(), vec![O1]);
        assert!(s.remove_attribute(O1, a, false).unwrap());
        assert!(!s.is_live(a));
        assert!(s.users(a).is_err());
    }

    #[test]
    fn standalone_survives_and_duplicates_are_added() {
        let mut s = AttributeStore::new();
        let a1 = s.insert(Attribute::new(9, Behavior::Copy)).unwrap();
        let a2 = s
            .insert(Attribute::new(9, Behavior::StandaloneReference))
            .unwrap();
        s.add_attribute(O1, a1).unwrap();
        s.add_attribute(O1, a2).unwrap();
        s.add_attribute(O1, a2).unwrap(); // find(9) is a1, so a2 goes in twice
        assert_eq!(s.attributes(O1), vec![a1, a2, a2]);
        assert_eq!(s.users(a2).unwrap(), vec![O1, O1]);
        s.clear_attributes(O1).unwrap();
        assert!(!s.is_live(a1));
        assert!(s.is_live(a2));
        assert!(s.users(a2).unwrap().is_empty());
    }

    #[test]
    fn split_copies_or_references() {
        let mut s = AttributeStore::new();
        let a = s.insert(Attribute::long(5, 3, Behavior::Copy)).unwrap();
        let r = s.insert(Attribute::new(6, Behavior::Reference)).unwrap();
        s.add_attribute(O1, a).unwrap();
        s.add_attribute(O1, r).unwrap();
        s.split(a, O1, O1, O2).unwrap();
        s.split(r, O1, O2, O3).unwrap();
        let on2 = s.attributes(O2);
        assert_eq!(on2.len(), 2);
        assert_ne!(on2[0], a);
        assert_eq!(s.get(on2[0]).unwrap().long_value(), Some(3));
        assert_eq!(on2[1], r);
        assert_eq!(s.users(r).unwrap(), vec![O1, O2, O3]);
        // temp attributes do not propagate
        let t = s.insert(Attribute::new(7, Behavior::Temp)).unwrap();
        s.copy(t, O1, O3).unwrap();
        assert_eq!(s.find_attribute(O3, 7), None);
    }

    #[test]
    fn color_average() {
        let mut s = AttributeStore::new();
        let c1 = s
            .insert(Attribute::color(
                ids::COLOR,
                Vec3::new(1.0, 0.0, 0.5),
                Behavior::Copy,
            ))
            .unwrap();
        let c2 = s
            .insert(Attribute::vector3d(
                ids::COLOR,
                Vec3::new(0.0, 1.0, 0.5),
                Behavior::Copy,
            ))
            .unwrap();
        s.add_attribute(O1, c1).unwrap();
        s.add_attribute(O2, c2).unwrap();
        s.propagate_regions_through_booleans(c1, O1, O2, O1)
            .unwrap();
        assert_eq!(
            s.get(c1).unwrap().vector3d_value(),
            Some(Vec3::new(0.5, 0.5, 0.5))
        );
        // only one colour: copied onto the result
        s.propagate_regions_through_booleans(c1, O1, O3, O3)
            .unwrap();
        assert!(s.find_attribute(O3, ids::COLOR).is_some());
    }

    #[test]
    fn region_lookup_preserves_brep_identity_null_owners_and_native_void_truth() {
        use crate::topology::shell::{RegionLookup, RegionRef};
        use crate::topology::{Brep, BrepId, Region, RegionId};
        struct Lookup {
            left: Brep,
            right: Brep,
            detached: Brep,
            void: RegionId,
        }
        impl RegionLookup for Lookup {
            fn resolve_region(&self, key: ObjectKey) -> Result<RegionRef<'_>> {
                let (brep, brep_id, region_id) = match key.0 {
                    1 => (&self.left, BrepId::from_index(0), RegionId::from_index(0)),
                    2 => (&self.right, BrepId::from_index(1), RegionId::from_index(0)),
                    3 => (&self.left, BrepId::from_index(0), self.void),
                    4 => (
                        &self.detached,
                        BrepId::from_index(2),
                        RegionId::from_index(0),
                    ),
                    _ => return Err(SolidError::invalid_input("test::regions", "unknown object")),
                };
                Ok(RegionRef {
                    brep,
                    brep_id,
                    region_id,
                })
            }
        }
        let mut left = Brep::new();
        let inf = left
            .add_region_record(Region {
                in_brep: true,
                ..Region::new()
            })
            .unwrap();
        left.set_infinite_region_record(Some(inf));
        let void = left
            .add_region_record(Region {
                in_brep: true,
                is_void: 2,
                ..Region::new()
            })
            .unwrap();
        let mut right = Brep::new();
        let right_inf = right
            .add_region_record(Region {
                in_brep: true,
                ..Region::new()
            })
            .unwrap();
        right.set_infinite_region_record(Some(right_inf));
        assert_eq!(
            inf, right_inf,
            "identical scoped indices belong to distinct B-reps"
        );
        let mut detached = Brep::new();
        detached.add_region_record(Region::new()).unwrap();
        let lookup = Lookup {
            left,
            right,
            detached,
            void,
        };
        assert_eq!(
            lookup.resolve_region(O1).unwrap().owning_brep().unwrap(),
            Some(BrepId::from_index(0))
        );
        assert_eq!(
            lookup
                .resolve_region(ObjectKey(4))
                .unwrap()
                .owning_brep()
                .unwrap(),
            None
        );
        assert!(lookup.resolve_region(O1).unwrap().is_infinite().unwrap());
        assert!(!lookup.resolve_region(O3).unwrap().is_infinite().unwrap());
        assert_eq!(lookup.resolve_region(O3).unwrap().void_state().unwrap(), 2);
        let mut store = AttributeStore::new();
        let h = store.insert(Attribute::merge_region(O1, 0, O2, 1)).unwrap();
        store.add_attribute(O1, h).unwrap();
        let before = store.clone();
        store.merge_with_regions(h, O1, O2, O3, &lookup).unwrap();
        assert_eq!(store, before, "different owner identities do not merge");
        store
            .merge_with_regions(h, O1, ObjectKey(4), O3, &lookup)
            .unwrap();
        assert_eq!(
            store, before,
            "NULL must differ from valid B-rep identity zero"
        );
        store.merge_with_regions(h, O1, O3, O1, &lookup).unwrap();
        let data = store.get(h).unwrap().merge_region_data().unwrap();
        assert_eq!(data.this_regions().last().copied(), Some(O3));
        assert_eq!(
            data.this_region_types().last().copied(),
            Some(region_type::VOID)
        );
    }

    #[test]
    fn merge_region_merge_requires_region_context() {
        let mut s = AttributeStore::new();
        let m = s.insert(Attribute::merge_region(O1, 0, O2, 1)).unwrap();
        s.add_attribute(O1, m).unwrap();
        assert!(matches!(
            s.merge(m, O1, O3, O1),
            Err(SolidError::Unported {
                unit: "topology.shell",
                ..
            })
        ));
        assert!(!s.has_any_other_propagated_attribs(m).unwrap());
        let c = s
            .insert(Attribute::color(
                ids::COLOR,
                Vec3::new(0.0, 0.0, 0.0),
                Behavior::Copy,
            ))
            .unwrap();
        s.add_attribute(O2, c).unwrap();
        assert!(s.has_any_other_propagated_attribs(m).unwrap());
    }

    #[test]
    fn merge_region_queries() {
        let mut d = Attribute::merge_region(O1, 0, O2, 2)
            .merge_region_data()
            .cloned()
            .unwrap();
        assert!(d.has_other_infinite_region() && !d.has_this_infinite_region());
        assert!(d.has_any_solid(1) && !d.has_any_solid(2));
        assert!(matches!(
            d.set_regions(1, O1, 1, O2, 1),
            Err(e) if e.upstream_status() == Some(1001)
        ));
        d.set_regions(0, O3, 1, O1, 0).unwrap();
        assert_eq!(d.this_region(0), Some(O3));
        assert!(d.has_any_solid(2));
    }

    #[test]
    fn destroy_standalone_with_users() {
        let mut s = AttributeStore::new();
        let a = s
            .insert(Attribute::new(1, Behavior::StandaloneCopy))
            .unwrap();
        s.add_attribute(O1, a).unwrap();
        s.add_attribute(O2, a).unwrap();
        s.destroy(a).unwrap();
        assert!(!s.is_live(a));
        assert!(s.attributes(O1).is_empty() && s.attributes(O2).is_empty());
    }

    #[test]
    fn read_indexed_ascii() {
        let mut s = AttributeStore::new();
        let mut all = Vec::new();
        let mut db = DatabaseReader::with_stream(
            FileType::Ascii,
            InputStream::new(b"  2 3 1 tail\n 0\nx".to_vec()),
        );
        assert_eq!(
            s.read_indexed_attributes_from_db(&mut all, &mut db)
                .unwrap(),
            vec![3, 1]
        );
        assert_eq!(all.len(), 4);
        assert!(all[0].is_none() && all[1].is_some() && all[3].is_some());
        assert_eq!(s.get(all[1].unwrap()).unwrap().attribute_id(), ids::UNKNOWN);
        let before_store = s.clone();
        let before_all = all.clone();
        assert!(s
            .read_indexed_attributes_from_db(&mut all, &mut db)
            .unwrap()
            .is_empty());
        assert_eq!(s, before_store);
        assert_eq!(all, before_all);
        assert!(matches!(
            s.read_indexed_attributes_from_db(&mut all, &mut db),
            Err(e) if e.upstream_status() == Some(1001)
        ));
    }

    #[test]
    fn read_indexed_ascii_max_count_without_payload() {
        let mut s = AttributeStore::new();
        let h = s.insert(Attribute::long(7, 42, Behavior::Copy)).unwrap();
        let mut all = vec![Some(h), None];
        let before_store = s.clone();
        let before_all = all.clone();
        let mut db = DatabaseReader::with_stream(
            FileType::Ascii,
            InputStream::new(format!("{MAX_INDEXED_ATTRIBUTES}\n").into_bytes()),
        );
        assert!(matches!(
            s.read_indexed_attributes_from_db_partial(&mut all, &mut db),
            Err(SolidError::InvalidInput { .. })
        ));
        assert_eq!(s, before_store);
        assert_eq!(all, before_all);
    }

    #[test]
    fn read_indexed_ascii_rejects_incomplete_extraction() {
        for data in ["3 1  \n", "3 1 2", "2 1 tail\n"] {
            let mut s = AttributeStore::new();
            let mut all = vec![None];
            let before_store = s.clone();
            let before_all = all.clone();
            let mut db = DatabaseReader::with_stream(
                FileType::Ascii,
                InputStream::new(data.as_bytes().to_vec()),
            );
            assert!(matches!(
                s.read_indexed_attributes_from_db_partial(&mut all, &mut db),
                Err(SolidError::InvalidInput { .. })
            ));
            assert_eq!(s, before_store);
            assert_eq!(all, before_all);
        }
    }

    #[test]
    fn read_indexed_ascii_preserves_indices_on_failed_line_skip() {
        let mut s = AttributeStore::new();
        let mut all = vec![None];
        let before_store = s.clone();
        let before_all = all.clone();
        let mut db =
            DatabaseReader::with_stream(FileType::Ascii, InputStream::new(b"2 3 1".to_vec()));
        let read = s
            .read_indexed_attributes_from_db_partial(&mut all, &mut db)
            .unwrap();
        assert_eq!(read.indices, vec![3, 1]);
        assert!(matches!(
            read.status,
            Some(e) if e.upstream_status() == Some(1001)
        ));
        assert_eq!(s, before_store);
        assert_eq!(all, before_all);
    }

    #[test]
    fn read_indexed_binary() {
        let mut s = AttributeStore::new();
        let mut all = vec![None; 1];
        let mut data = Vec::new();
        for v in [2u64, 0, 2] {
            data.extend_from_slice(&v.to_le_bytes());
        }
        let mut db = DatabaseReader::with_stream(FileType::Binary, InputStream::new(data));
        assert_eq!(
            s.read_indexed_attributes_from_db(&mut all, &mut db)
                .unwrap(),
            vec![0, 2]
        );
        assert_eq!(all.len(), 3);
        assert!(all[1].is_none());
    }

    #[test]
    fn retain_listed_drops_unlisted_attributes_and_keeps_handles() {
        let mut s = AttributeStore::new();
        let listed = s
            .insert(Attribute::long(10_007, 1, Behavior::Reference))
            .unwrap();
        let orphan = s
            .insert(Attribute::long(10_008, 2, Behavior::StandaloneCopy))
            .unwrap();
        let shared = s
            .insert(Attribute::long(10_009, 3, Behavior::Reference))
            .unwrap();
        s.add_attribute(O1, listed).unwrap();
        s.add_attribute(O1, shared).unwrap();
        s.add_attribute(O2, shared).unwrap();
        s.retain_listed();
        assert!(s.is_live(listed));
        assert!(!s.is_live(orphan));
        // a reference shared by two objects of the store stays one attribute
        assert!(s.is_live(shared));
        assert_eq!(s.attributes(O2), vec![shared]);
        assert_eq!(s.users(shared).unwrap(), vec![O1, O2]);
    }

    #[test]
    fn goto_next_attline_reports_bytes_consumed() {
        let fail = |data: Vec<u8>| {
            goto_next_attline(&mut InputStream::new(data))
                .unwrap_err()
                .geom_failure()
                .copied()
        };
        let unterminated = |bytes, end_of_input| {
            Some(GeomFailure::AttributeLineUnterminated {
                bytes,
                end_of_input,
            })
        };
        // EOF at once: no byte consumed.
        assert_eq!(fail(Vec::new()), unterminated(0, true));
        // A 0xFF byte reads as EOF upstream; it is counted as consumed.
        assert_eq!(fail(vec![b'a', 0xFF, b'\n']), unterminated(2, true));
        // EOF right after the limit's 1000 bytes: the input ended, 1000 bytes in.
        assert_eq!(fail(vec![b'a'; 1000]), unterminated(1000, true));
        // A 1001st byte that is not a line end passes the limit.
        assert_eq!(fail(vec![b'a'; 1001]), unterminated(1001, false));
        assert!(goto_next_attline(&mut InputStream::new(b"abc\nx".to_vec())).is_ok());
    }

    // ---- lists renamed in key order are placed in one pass (#28867) ---------------

    /// `absorb` as it was: one search of the map per list placed (returned).
    fn absorb_by_search(
        s: &mut AttributeStore,
        source: AttributeStore,
        rekey: &dyn Fn(ObjectKey) -> Result<ObjectKey>,
    ) -> Result<usize> {
        let mut handles = Vec::new();
        for slot in source.slots {
            handles.push(match slot {
                Some(mut a) => {
                    a.users = a.users.iter().map(|&u| rekey(u)).collect::<Result<_>>()?;
                    Some(s.insert(a)?)
                }
                None => None,
            });
        }
        let mut searches = 0;
        for (key, list) in source.lists {
            let renamed: Vec<AttributeHandle> = list
                .iter()
                .filter_map(|h| handles.get(h.index()).copied().flatten())
                .collect();
            if !renamed.is_empty() {
                s.lists.entry(rekey(key)?).or_default().extend(renamed);
                searches += 1;
            }
        }
        Ok(searches)
    }

    /// `retain_rekeyed` as it was, with its searches.
    fn retain_by_search(
        s: &mut AttributeStore,
        keep: &dyn Fn(ObjectKey) -> Option<ObjectKey>,
    ) -> Result<usize> {
        let gone: Vec<ObjectKey> = s
            .lists
            .keys()
            .copied()
            .filter(|&k| keep(k).is_none())
            .collect();
        for key in gone {
            s.clear_attributes(key)?;
        }
        let mut searches = 0;
        for (key, list) in core::mem::take(&mut s.lists) {
            if let Some(renamed) = keep(key) {
                s.lists.entry(renamed).or_default().extend(list);
                searches += 1;
            }
        }
        for a in s.slots.iter_mut().flatten() {
            a.users = a.users.iter().filter_map(|&u| keep(u)).collect();
        }
        Ok(searches)
    }

    /// Shared, standalone and dependent attributes on keys 1..=60, deleted slots, an
    /// empty list, lists naming a deleted handle or one past the slots, and a list (80)
    /// no user names.
    fn random_store(seed: u64) -> AttributeStore {
        let mut x = seed;
        let mut next = move |n: u64| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            x % n
        };
        let behaviors = [
            Behavior::Copy,
            Behavior::StandaloneCopy,
            Behavior::Reference,
        ];
        let mut s = AttributeStore::new();
        for i in 0..40 {
            let b = behaviors[next(3) as usize];
            s.insert(Attribute::long(500 + next(4), i, b)).unwrap();
        }
        for _ in 0..120 {
            let h = AttributeHandle(next(40) as u32);
            s.add_attribute(ObjectKey(1 + next(60)), h).unwrap();
        }
        let dead = AttributeHandle(next(40) as u32);
        s.destroy(dead).unwrap();
        s.lists.insert(ObjectKey(70), Vec::new());
        s.lists
            .insert(ObjectKey(71), vec![AttributeHandle(999), dead]);
        let live = (0..40)
            .map(AttributeHandle)
            .find(|&h| s.is_live(h))
            .unwrap();
        s.lists.insert(ObjectKey(80), vec![live]);
        s
    }

    #[test]
    fn lists_renamed_in_key_order_are_placed_without_a_search() {
        type Rekey<'a> = &'a dyn Fn(ObjectKey) -> Result<ObjectKey>;
        type Keep<'a> = &'a dyn Fn(ObjectKey) -> Option<ObjectKey>;
        let count = || LISTS_SEARCHED.with(|n| n.replace(0));
        let up = |k: ObjectKey| Ok(ObjectKey(3 * k.0 + 1000));
        let fold = |k: ObjectKey| Ok(ObjectKey(k.0 % 7));
        let refuse = |k: ObjectKey| match k.0 {
            80 => Err(SolidError::invalid_input("test", "no name")),
            _ => Ok(k),
        };
        let keep_up = |k: ObjectKey| (k.0 % 2 == 0).then_some(ObjectKey(k.0 + 5));
        let keep_fold = |k: ObjectKey| (k.0 % 3 != 0).then_some(ObjectKey(k.0 % 11));
        let rekeys: [(Rekey, bool); 3] = [(&up, true), (&fold, false), (&refuse, true)];
        let keeps: [(Keep, bool); 2] = [(&keep_up, true), (&keep_fold, false)];
        for seed in 1..=20 {
            for (rekey, ordered) in rekeys {
                for into_empty in [true, false] {
                    let base = if into_empty {
                        AttributeStore::new()
                    } else {
                        random_store(seed + 100)
                    };
                    let (mut old, mut new) = (base.clone(), base);
                    let searched = absorb_by_search(&mut old, random_store(seed), rekey);
                    count();
                    let result = new.absorb(random_store(seed), rekey);
                    assert_eq!(result, searched.as_ref().map(|_| ()).map_err(Clone::clone));
                    assert_eq!(new, old, "absorb, seed {seed}");
                    if into_empty && ordered && result.is_ok() {
                        assert_eq!((count(), searched.as_ref().ok() > Some(&30)), (0, true));
                    }
                    for (keep, kept_order) in keeps {
                        let (mut old, mut new) = (old.clone(), new.clone());
                        let searched = retain_by_search(&mut old, keep);
                        count();
                        let result = new.retain_rekeyed(keep);
                        assert_eq!(result, searched.as_ref().map(|_| ()).map_err(Clone::clone));
                        assert_eq!(new, old, "retain_rekeyed, seed {seed}");
                        if ordered && kept_order && result.is_ok() {
                            assert_eq!((count(), searched.as_ref().ok() > Some(&10)), (0, true));
                        }
                    }
                }
            }
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
