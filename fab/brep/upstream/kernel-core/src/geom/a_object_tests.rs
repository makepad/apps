
    use super::*;
    use crate::error::SM_ERR;
    use crate::geom::attribute::Behavior;

    fn region(k: u64) -> ObjectRef {
        ObjectRef {
            type_code: REGION_TYPE,
            key: ObjectKey(k),
        }
    }

    fn plain(k: u64) -> ObjectRef {
        ObjectRef {
            type_code: TYPE,
            key: ObjectKey(k),
        }
    }

    fn long_on(
        store: &mut AttributeStore,
        obj: u64,
        id: u64,
        v: i64,
        b: Behavior,
    ) -> AttributeHandle {
        let h = store.insert(Attribute::long(id, v, b)).unwrap();
        store.add_attribute(ObjectKey(obj), h).unwrap();
        h
    }

    fn ids_of(store: &AttributeStore, obj: u64) -> Vec<u64> {
        store
            .attributes(ObjectKey(obj))
            .into_iter()
            .map(|h| store.get(h).unwrap().attribute_id())
            .collect()
    }

    #[test]
    fn type_chain() {
        assert!(is_kind_of(TYPE) && is_kind_of(object::OBJECT_TYPE) && !is_kind_of(SAG_TYPE));
        assert!(
            sag_is_kind_of(SAG_TYPE) && sag_is_kind_of(TYPE) && sag_is_kind_of(object::OBJECT_TYPE)
        );
        assert!(!sag_is_kind_of(16000));
        assert!(assert_valid(false) && assert_valid(true));
    }

    #[test]
    fn split_copies_to_children() {
        let mut s = AttributeStore::new();
        long_on(&mut s, 0, 5, 7, Behavior::Copy);
        notify(
            &mut s,
            None,
            NotifyOperation::Split,
            plain(0),
            Some(plain(1)),
            Some(plain(2)),
            None,
        )
        .unwrap();
        assert_eq!(ids_of(&s, 1), vec![5]);
        assert_eq!(ids_of(&s, 2), vec![5]);
        // a missing child is upstream's null dereference
        let e = notify(
            &mut s,
            None,
            NotifyOperation::Split,
            plain(0),
            Some(plain(1)),
            None,
            None,
        );
        assert!(matches!(e, Err(SolidError::InvalidInput { .. })));
    }

    #[test]
    fn merge_skips_ids_of_first_source() {
        let mut s = AttributeStore::new();
        long_on(&mut s, 0, 5, 1, Behavior::Copy);
        long_on(&mut s, 1, 5, 2, Behavior::Copy);
        long_on(&mut s, 1, 6, 3, Behavior::Copy);
        notify(
            &mut s,
            None,
            NotifyOperation::Merge,
            plain(2),
            Some(plain(0)),
            Some(plain(1)),
            None,
        )
        .unwrap();
        assert_eq!(ids_of(&s, 2), vec![5, 6]);
        let first = s.attributes(ObjectKey(2))[0];
        assert_eq!(s.get(first).unwrap().long_value(), Some(1));
    }

    #[test]
    fn construction_and_change_geometry_sources() {
        let mut s = AttributeStore::new();
        long_on(&mut s, 1, 5, 1, Behavior::Copy);
        // no copy-from object: nothing to copy
        notify(
            &mut s,
            None,
            NotifyOperation::Construction,
            plain(0),
            Some(plain(0)),
            None,
            None,
        )
        .unwrap();
        assert!(ids_of(&s, 0).is_empty());
        notify(
            &mut s,
            None,
            NotifyOperation::Construction,
            plain(0),
            Some(plain(0)),
            Some(plain(1)),
            None,
        )
        .unwrap();
        assert_eq!(ids_of(&s, 0), vec![5]);
        // without new geometry the old geometry's attributes are not read
        notify(
            &mut s,
            None,
            NotifyOperation::ChangeGeometry,
            plain(3),
            None,
            None,
            Some(plain(1)),
        )
        .unwrap();
        notify(
            &mut s,
            None,
            NotifyOperation::ChangeGeometry,
            plain(3),
            Some(plain(4)),
            None,
            Some(plain(1)),
        )
        .unwrap();
        assert_eq!(ids_of(&s, 4), vec![5]);
    }

    #[test]
    fn region_propagation() {
        let mut s = AttributeStore::new();
        // not a region: nothing happens
        notify(
            &mut s,
            None,
            NotifyOperation::RegPropagation,
            plain(0),
            None,
            None,
            None,
        )
        .unwrap();
        // a region without merge-region attribute
        let e = notify(
            &mut s,
            None,
            NotifyOperation::RegPropagation,
            region(0),
            None,
            None,
            None,
        );
        assert!(matches!(e, Err(SolidError::InvalidInput { .. })));
        let mr = s
            .insert(Attribute::merge_region(ObjectKey(0), 1, ObjectKey(1), 1))
            .unwrap();
        s.add_attribute(ObjectKey(0), mr).unwrap();
        // nothing propagated through Booleans: no region query
        long_on(&mut s, 1, 5, 1, Behavior::Copy);
        notify(
            &mut s,
            None,
            NotifyOperation::RegPropagation,
            region(0),
            None,
            None,
            None,
        )
        .unwrap();
        // a colour on the other region needs SmRegion::IsVoid
        let c = s
            .insert(Attribute::color(
                ids::COLOR,
                Vec3::new(1.0, 0.0, 0.0),
                Behavior::Copy,
            ))
            .unwrap();
        s.add_attribute(ObjectKey(1), c).unwrap();
        let e = notify(
            &mut s,
            None,
            NotifyOperation::RegPropagation,
            region(0),
            None,
            None,
            None,
        );
        assert!(matches!(
            e,
            Err(SolidError::Unported {
                unit: "topology.shell",
                ..
            })
        ));
    }

    #[test]
    fn copy_constructor_copies_attributes() {
        let mut s = AttributeStore::new();
        long_on(&mut s, 0, 5, 1, Behavior::Copy);
        let r = s.insert(Attribute::new(6, Behavior::Reference)).unwrap();
        s.add_attribute(ObjectKey(0), r).unwrap();
        let t = s.insert(Attribute::new(7, Behavior::Temp)).unwrap();
        s.add_attribute(ObjectKey(0), t).unwrap();
        copy_construct(&mut s, ObjectKey(0), ObjectKey(1)).unwrap();
        assert_eq!(ids_of(&s, 1), vec![5, 6]);
        assert_eq!(s.attributes(ObjectKey(1))[1], r);
    }

    #[test]
    fn cache_use_counts_delay_deletion() {
        let mut c: CacheStore<u8> = CacheStore::new();
        let id = c.insert(1).unwrap();
        let g = CacheCheckOutIn::new(&mut c, Some(id)).unwrap();
        let mut o = AObject::new();
        o.set_cache_obj(Some(id));
        delete_objects_cache(&mut c, &mut o).unwrap();
        assert_eq!(o.cache_obj(), None);
        assert!(c.get(id).unwrap().is_deleted());
        g.release(&mut c).unwrap();
        assert!(!c.is_live(id));
        assert!(c.check_out_cache(Some(id)).is_err());
        c.check_out_cache(None).unwrap();
        // check-in without check-out wraps the count
        let id2 = c.insert(2).unwrap();
        c.check_in_cache(Some(id2)).unwrap();
        assert_eq!(c.get(id2).unwrap().use_count(), u64::MAX);
        assert!(!c.soft_delete(id2).unwrap());
    }

    #[test]
    fn object_caches() {
        let mut c: CacheStore<()> = CacheStore::new();
        let id = c.insert(()).unwrap();
        let mut o = AObject::new();
        let ctx = Context::default();
        assert_eq!(get_object_cache(ObjectCacheType::Brep, None), None);
        o.set_cache_obj(Some(id));
        assert_eq!(get_object_cache(ObjectCacheType::Curve, Some(&o)), Some(id));
        let get = |m, t, o: &AObject, ctx: Option<&Context>| {
            get_or_create_object_cache(ObjectCacheType::Brep, ctx, m, t, o)
        };
        assert_eq!(
            get(CacheMaker::AObject, REGION_TYPE, &o, Some(&ctx)).unwrap(),
            None
        );
        assert_eq!(
            get(CacheMaker::SagObject, BREP_TYPE, &o, Some(&ctx)).unwrap(),
            Some(id)
        );
        assert_eq!(
            get(CacheMaker::SagObject, BREP_TYPE, &o, None).unwrap(),
            None
        );
        assert_eq!(
            get(CacheMaker::SagObject, SAG_TYPE, &o, Some(&ctx)).unwrap(),
            None
        );
        assert!(matches!(
            sag_cache_make_or_validate(ObjectCacheType::Brep, REGION_TYPE, Some(id)),
            Err(e) if e.upstream_status() == Some(SM_ERR)
        ));
        assert!(matches!(
            get(
                CacheMaker::SagObject,
                POLY_BREP_TYPE,
                &AObject::new(),
                Some(&ctx)
            ),
            Err(SolidError::InvalidInput { .. })
        ));
        // a curve cache of the wrong type: SM_ERR, so no cache
        assert_eq!(get(CacheMaker::Curve, 0, &o, Some(&ctx)).unwrap(), None);
        // a curve cache reuses the old one; a new one needs the curve
        assert_eq!(
            get_or_create_object_cache(
                ObjectCacheType::Curve,
                Some(&ctx),
                CacheMaker::Curve,
                0,
                &o
            )
            .unwrap(),
            Some(id)
        );
        assert!(matches!(
            get_or_create_object_cache(
                ObjectCacheType::Curve,
                Some(&ctx),
                CacheMaker::Curve,
                0,
                &AObject::new()
            ),
            Err(SolidError::InvalidInput { .. })
        ));
        let mut s = AttributeStore::new();
        long_on(&mut s, 3, 5, 1, Behavior::Copy);
        o.destroy(ObjectKey(3), &mut s, &mut c).unwrap();
        assert!(!c.is_live(id));
        assert!(s.attributes(ObjectKey(3)).is_empty());
    }

    #[test]
    fn nli_helpers() {
        let p = cpt_to_pt_euclid_specialized(false, false, CPoint::new(2.0, 4.0, 6.0, 2.0));
        assert_eq!(p, Vec3::new(1.0, 2.0, 3.0));
        let p = cpt_to_pt_euclid_specialized(true, true, CPoint::new(2.0, 4.0, 6.0, 2.0));
        assert_eq!(p, Vec3::new(2.0, 4.0, 0.0));
        let b = vector_blend_cpt_specialized(
            false,
            true,
            2.0,
            CPoint::new(1.0, 1.0, 1.0, 1.0),
            CPoint::new(0.0, 1.0, 2.0, 3.0),
        );
        assert_eq!(b, CPoint::new(2.0, 3.0, 4.0, NOW));
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
