
    use super::*;
    use crate::kernel::KernelOptions;
    use crate::math::Vec3;

    fn unit_box() -> Extent3d {
        Extent3d::from_bounds(0.0, 0.0, 0.0, 1.0, 1.0, 1.0)
    }

    fn sorted_item_pairs(v: &ObjsInVoxels<u32>, p: &CoincidentPairs) -> Vec<(u32, u32)> {
        assert_eq!(p.first.len(), p.second.len());
        let items = v.point_items();
        let mut pairs = Vec::new();
        for (&i, &j) in p.first.iter().zip(&p.second) {
            let a = items[i].item;
            let b = items[j].item;
            pairs.push((a.min(b), a.max(b)));
        }
        pairs.sort_unstable();
        pairs
    }

    fn point_item_bits(v: &ObjsInVoxels<u32>) -> Vec<[u64; 4]> {
        let mut out = Vec::new();
        for pi in v.point_items() {
            let x = pi.point.x.to_bits();
            let y = pi.point.y.to_bits();
            let z = pi.point.z.to_bits();
            let t = pi.zone_tol.to_bits();
            out.push([x, y, z, t]);
        }
        out
    }

    #[test]
    fn new_rejects_voxel_dimension_overflow() {
        assert!(matches!(
            ObjsInVoxels::<usize>::new(usize::MAX, usize::MAX, 1, None, 0),
            Err(SolidError::InvalidInput {
                operation: "geom::hash_table::ObjsInVoxels::set_size",
                reason: "voxel dimensions overflow",
            })
        ));
    }

    #[test]
    fn new_keeps_zero_dimension_success_despite_intermediate_overflow() {
        // pre-existing behaviour: a zero factor makes the product zero, so even
        // MAX x MAX x 0 succeeds with zero buckets instead of rejecting
        let v = ObjsInVoxels::<usize>::new(usize::MAX, usize::MAX, 0, None, 0).unwrap();
        assert_eq!(v.counts(), (usize::MAX, usize::MAX, 0));
        assert_eq!(v.hash_table().bucket_count(), 0);
    }

    #[test]
    fn new_rejects_third_voxel_factor_overflow() {
        assert!(matches!(
            ObjsInVoxels::<usize>::new(1, usize::MAX, 2, None, 0),
            Err(SolidError::InvalidInput {
                operation: "geom::hash_table::ObjsInVoxels::set_size",
                reason: "voxel dimensions overflow",
            })
        ));
    }

    #[test]
    fn overflowing_set_size_preserves_model() {
        let mut v = ObjsInVoxels::<usize>::new(2, 3, 4, Some(&unit_box()), 0).unwrap();
        v.add(7, Vec3::new(0.2, 0.2, 0.2), 0.0, None).unwrap();
        let before = v.clone();

        assert!(matches!(
            v.set_size(usize::MAX, usize::MAX, 1, None, 10),
            Err(SolidError::InvalidInput {
                operation: "geom::hash_table::ObjsInVoxels::set_size",
                reason: "voxel dimensions overflow",
            })
        ));
        assert_eq!(v.counts(), before.counts());
        assert_eq!(v.bbox(), before.bbox());
        assert_eq!(v.hash.bucket_count(), before.hash.bucket_count());
        assert_eq!(v.hash.buckets, before.hash.buckets);
        assert_eq!(v.hash.bucket_items, before.hash.bucket_items);
        assert_eq!(v.hash.capacity, before.hash.capacity);
        assert_eq!(v.hash.used_buckets, before.hash.used_buckets);
        assert_eq!(v.hash.used_bucket_count, before.hash.used_bucket_count);
        assert_eq!(
            v.hash.removed_bucket_item_count,
            before.hash.removed_bucket_item_count
        );
        assert_eq!(v.point_items(), before.point_items());
        assert_eq!(v.point_capacity(), before.point_capacity());
        assert_eq!(
            v.removed_point_item_count(),
            before.removed_point_item_count()
        );
    }

    #[test]
    fn voxel_dimensions_match_bucket_count() {
        let v = ObjsInVoxels::<usize>::new(2, 3, 4, None, 0).unwrap();
        assert_eq!(v.counts(), (2, 3, 4));
        assert_eq!(v.hash_table().bucket_count(), 24);
    }

    #[test]
    fn ulong_conversion_matches_x86_gcc() {
        assert_eq!(ulong_from_f64(-0.5), 0);
        assert_eq!(ulong_from_f64(-3.2), u64::MAX - 2);
        assert_eq!(ulong_from_f64(f64::NAN), 1 << 63);
        assert_eq!(ulong_from_f64(f64::INFINITY), 0);
        assert_eq!(ulong_from_f64(f64::NEG_INFINITY), 1 << 63);
        assert_eq!(ulong_from_f64(1e19), 10_000_000_000_000_000_000);
        assert_eq!(ulong_from_f64(2e19), 0);
        assert_eq!(ulong_from_f64(3.9), 3);
    }

    #[test]
    fn histogram_index() {
        assert_eq!(gap_histogram_index(0.0), 0);
        assert_eq!(gap_histogram_index(1e-9), 1);
        assert_eq!(gap_histogram_index(1e-7), 2);
        assert_eq!(gap_histogram_index(0.5), 8);
        assert_eq!(gap_histogram_index(10.0), 10);
        assert_eq!(gap_histogram_index(11.0), 10);
    }

    #[test]
    fn map_point_and_bbox() {
        let v: ObjsInVoxels<u32> = ObjsInVoxels::new(4, 2, 1, Some(&unit_box()), 0).unwrap();
        let h = v.map_point_to_voxel(Vec3::new(0.6, 0.7, 0.5)).unwrap();
        assert_eq!((h.ix, h.iy, h.iz, h.index), (2, 1, 0, 6));
        assert_eq!(
            h.extent,
            Extent3d::from_bounds(0.5, 0.5, 0.0, 0.75, 1.0, 1.0)
        );
        // before the box: the nearest voxel, the first along that axis (SCX catalogue 148:
        // it was the last, ix 3, across the box); past it: the last
        for x in [-0.1, -0.3, -2.0] {
            let h = v.map_point_to_voxel(Vec3::new(x, 0.1, 0.1)).unwrap();
            assert_eq!((h.ix, h.iy, h.iz, h.index), (0, 0, 0, 0), "x {x}");
        }
        let h = v.map_point_to_voxel(Vec3::new(0.6, -5.0, 3.0)).unwrap();
        assert_eq!((h.ix, h.iy, h.iz), (2, 0, 0));
        let h = v.map_point_to_voxel(Vec3::new(9.0, 0.1, 0.1)).unwrap();
        assert_eq!(h.ix, 3);
        assert_eq!(v.map_voxel_index_to_indices(6).unwrap(), (2, 1, 0));
        let u: ObjsInVoxels<u32> = ObjsInVoxels::new(2, 2, 2, None, 0).unwrap();
        assert!(u.map_point_to_voxel(Vec3::ZERO).is_none());
        assert!(u.map_voxel_index_to_bbox(0).is_init());
    }

    #[test]
    fn add_neighbours_and_find_pairs() {
        let k = Kernel::new(&KernelOptions::default());
        let mut v: ObjsInVoxels<u32> = ObjsInVoxels::new(2, 1, 1, Some(&unit_box()), 0).unwrap();
        let mut upd = Vec::new();
        assert_eq!(
            v.add(1, Vec3::new(0.5, 0.5, 0.5), 1e-3, Some(&mut upd))
                .unwrap(),
            Some(1)
        );
        assert_eq!(upd, vec![1, 0]);
        assert_eq!(v.len(), 2);
        assert_eq!(v.point_capacity(), 64);
        v.add(2, Vec3::new(0.2, 0.5, 0.5), 1e-3, None).unwrap();
        v.add(3, Vec3::new(0.2005, 0.5, 0.5), 1e-3, None).unwrap();
        let p = v
            .find_coincident_pairs(&k, FindPairsOptions::default())
            .unwrap();
        // bucket 0 holds [item1, item3, item2]: every pair is compared, item3 and
        // item2 coincide
        assert_eq!(p.first.len(), 1);
        assert_eq!(v.hash_table().used_bucket_count(), 2);
        assert_eq!(v.remove(1), 2);
        assert_eq!(v.removed_point_item_count(), 2);
        assert_eq!(v.hash_table().removed_bucket_item_count(), 2);
        assert_eq!(v.hash_table().used_bucket_count(), 1);
        let mut hist = [0u64; GAP_HISTOGRAM_BUCKETS];
        let p = v
            .find_coincident_pairs(
                &k,
                FindPairsOptions {
                    histogram: Some(&mut hist),
                    ..FindPairsOptions::default()
                },
            )
            .unwrap();
        assert_eq!(p.first.len(), 1);
        assert_eq!(hist.iter().sum::<u64>(), 1);
        assert!(v.add(9, Vec3::ZERO, 0.0, None).is_ok());
    }

    #[test]
    fn unsized_model_ignores_adds() {
        let mut v: ObjsInVoxels<u32> = ObjsInVoxels::new(0, 0, 0, None, 5).unwrap();
        assert_eq!(v.add(1, Vec3::ZERO, 0.1, None).unwrap(), None);
        assert_eq!(v.point_capacity(), 69);
        let mut w: ObjsInVoxels<u32> = ObjsInVoxels::new(0, 1, 1, Some(&unit_box()), 0).unwrap();
        assert!(w.add(1, Vec3::ZERO, 0.1, None).is_err());
    }

    #[test]
    fn wr12_single_voxel_clusters_report_all_unique_pairs_without_mutation() {
        let k = Kernel::new(&KernelOptions::default());

        // 3 coincident items in a single voxel: bucket 0 holds [10, 30, 20], so
        // (20, 30) does not involve the bucket head 10.
        let mut v3: ObjsInVoxels<u32> = ObjsInVoxels::new(1, 1, 1, Some(&unit_box()), 0).unwrap();
        let pts3 = [
            (10, Vec3::new(0.25, 0.25, 0.25)),
            (20, Vec3::new(0.2504, 0.25, 0.25)),
            (30, Vec3::new(0.2508, 0.25, 0.25)),
        ];
        for (id, pt) in pts3 {
            v3.add(id, pt, 1e-3, None).unwrap();
        }
        assert_eq!(v3.len(), 3);
        let before3_items = v3.point_items().to_vec();
        let before3_bits = point_item_bits(&v3);
        let p3 = v3
            .find_coincident_pairs(&k, FindPairsOptions::default())
            .unwrap();
        assert_eq!(p3.first, vec![0, 0, 2]);
        assert_eq!(p3.second, vec![2, 1, 1]);
        assert_eq!(sorted_item_pairs(&v3, &p3), [(10, 20), (10, 30), (20, 30)]);
        assert_eq!(v3.point_items(), before3_items.as_slice());
        assert_eq!(point_item_bits(&v3), before3_bits);

        // 4 coincident items in one voxel -> all 4 * 3 / 2 = 6 unique pairs, and a
        // 5-item voxel whose head (item 1) is far away still reports all 6 pairs.
        let cluster4 = [
            (4, Vec3::new(0.75, 0.75, 0.75)),
            (5, Vec3::new(0.7503, 0.75, 0.75)),
            (6, Vec3::new(0.75, 0.7504, 0.75)),
            (7, Vec3::new(0.75, 0.75, 0.7505)),
        ];
        let exp4 = [(4, 5), (4, 6), (4, 7), (5, 6), (5, 7), (6, 7)];

        let mut v4: ObjsInVoxels<u32> = ObjsInVoxels::new(1, 1, 1, Some(&unit_box()), 0).unwrap();
        for (id, pt) in cluster4 {
            v4.add(id, pt, 1e-3, None).unwrap();
        }
        let before4_items = v4.point_items().to_vec();
        let before4_bits = point_item_bits(&v4);
        let p4 = v4
            .find_coincident_pairs(&k, FindPairsOptions::default())
            .unwrap();
        assert_eq!(sorted_item_pairs(&v4, &p4), exp4);
        assert_eq!(v4.point_items(), before4_items.as_slice());
        assert_eq!(point_item_bits(&v4), before4_bits);

        let mut v5: ObjsInVoxels<u32> = ObjsInVoxels::new(1, 1, 1, Some(&unit_box()), 0).unwrap();
        v5.add(1, Vec3::new(0.1, 0.1, 0.1), 1e-3, None).unwrap();
        for (id, pt) in cluster4 {
            v5.add(id, pt, 1e-3, None).unwrap();
        }
        let before5_items = v5.point_items().to_vec();
        let before5_bits = point_item_bits(&v5);
        let p5 = v5
            .find_coincident_pairs(&k, FindPairsOptions::default())
            .unwrap();
        assert_eq!(sorted_item_pairs(&v5, &p5), exp4);
        assert_eq!(v5.point_items(), before5_items.as_slice());
        assert_eq!(point_item_bits(&v5), before5_bits);
    }

    #[test]
    fn wr12_voxel_boundary_deduplication_and_limit_index_and_histogram() {
        let k = Kernel::new(&KernelOptions::default());

        // 3 coincident items straddling x = 0.5 and y = 0.5 on a 2x2x1 grid: each
        // item is placed into 3 buckets, and every pair shares 2 buckets, yet each
        // coincident item pair is reported once while the histogram counts all 6
        // bucket-level comparisons (and accumulates across calls).
        let mut v: ObjsInVoxels<u32> = ObjsInVoxels::new(2, 2, 1, Some(&unit_box()), 0).unwrap();
        let mut upd1 = Vec::new();
        let mut upd2 = Vec::new();
        let mut upd3 = Vec::new();
        let p1 = Vec3::new(0.4998, 0.4998, 0.5);
        let p2 = Vec3::new(0.5002, 0.4998, 0.5);
        let p3 = Vec3::new(0.4998, 0.5002, 0.5);
        assert_eq!(v.add(1, p1, 1e-3, Some(&mut upd1)).unwrap(), Some(0));
        assert_eq!(v.add(2, p2, 1e-3, Some(&mut upd2)).unwrap(), Some(1));
        assert_eq!(v.add(3, p3, 1e-3, Some(&mut upd3)).unwrap(), Some(2));
        assert_eq!(upd1, vec![0, 1, 2]);
        assert_eq!(upd2, vec![1, 0, 3]);
        assert_eq!(upd3, vec![2, 3, 0]);
        assert_eq!(v.len(), 9);
        assert_eq!(v.hash_table().used_bucket_count(), 4);

        let mut hist = [0u64; GAP_HISTOGRAM_BUCKETS];
        let all = v
            .find_coincident_pairs(
                &k,
                FindPairsOptions {
                    histogram: Some(&mut hist),
                    ..FindPairsOptions::default()
                },
            )
            .unwrap();
        assert_eq!(sorted_item_pairs(&v, &all), [(1, 2), (1, 3), (2, 3)]);
        assert_eq!(hist, [0, 0, 0, 0, 0, 6, 0, 0, 0, 0, 0]);

        let subset_buckets = [1, 3];
        let sub = v
            .find_coincident_pairs(
                &k,
                FindPairsOptions {
                    buckets: Some(&subset_buckets),
                    histogram: Some(&mut hist),
                    ..FindPairsOptions::default()
                },
            )
            .unwrap();
        assert_eq!(sorted_item_pairs(&v, &sub), [(1, 2), (2, 3)]);
        assert_eq!(hist, [0, 0, 0, 0, 0, 8, 0, 0, 0, 0, 0]);

        let empty = v
            .find_coincident_pairs(
                &k,
                FindPairsOptions {
                    buckets: Some(&[]),
                    histogram: Some(&mut hist),
                    ..FindPairsOptions::default()
                },
            )
            .unwrap();
        assert!(empty.first.is_empty());
        assert_eq!(hist, [0, 0, 0, 0, 0, 8, 0, 0, 0, 0, 0]);
        assert!(matches!(
            v.find_coincident_pairs(
                &k,
                FindPairsOptions {
                    buckets: Some(&[4]),
                    ..FindPairsOptions::default()
                },
            ),
            Err(SolidError::InvalidInput {
                operation: "geom::hash_table::ObjsInVoxels::find_coincident_pairs",
                reason: "bucket index out of range",
            })
        ));

        // limit_index: items 1 (id 0) and 2 (id 1) are below lim = 2; items 3
        // (id 2), 4 (id 3) and non-coincident 5 (id 4) are >= lim. Bucket 0 order
        // is [0, 4, 3, 2, 1], exercising <lim vs >=lim, >=lim vs <lim, >=lim vs
        // >=lim, and skipping only (0, 1).
        let mut w: ObjsInVoxels<u32> = ObjsInVoxels::new(1, 1, 1, Some(&unit_box()), 0).unwrap();
        w.add(1, Vec3::new(0.5, 0.5, 0.5), 1e-3, None).unwrap();
        w.add(2, Vec3::new(0.5, 0.5, 0.5), 1e-3, None).unwrap();
        let lim = w.len();
        assert_eq!(lim, 2);
        let q3 = Vec3::new(0.5 + 5e-7, 0.5, 0.5);
        let q4 = Vec3::new(0.5 + 5e-5, 0.5, 0.5);
        let q5 = Vec3::new(0.9, 0.5, 0.5);
        w.add(3, q3, 1e-3, None).unwrap();
        w.add(4, q4, 1e-3, None).unwrap();
        w.add(5, q5, 1e-3, None).unwrap();

        let mut lim_hist = [0u64; GAP_HISTOGRAM_BUCKETS];
        let inc = w
            .find_coincident_pairs(
                &k,
                FindPairsOptions {
                    limit_index: Some(lim),
                    histogram: Some(&mut lim_hist),
                    ..FindPairsOptions::default()
                },
            )
            .unwrap();
        let exp_inc = [(1, 3), (1, 4), (2, 3), (2, 4), (3, 4)];
        assert_eq!(sorted_item_pairs(&w, &inc), exp_inc);
        assert_eq!(lim_hist, [0, 0, 2, 0, 3, 0, 0, 0, 4, 0, 0]);

        let mut full_hist = [0u64; GAP_HISTOGRAM_BUCKETS];
        let full = w
            .find_coincident_pairs(
                &k,
                FindPairsOptions {
                    histogram: Some(&mut full_hist),
                    ..FindPairsOptions::default()
                },
            )
            .unwrap();
        let exp_full = [(1, 2), (1, 3), (1, 4), (2, 3), (2, 4), (3, 4)];
        assert_eq!(sorted_item_pairs(&w, &full), exp_full);
        assert_eq!(full_hist, [1, 0, 2, 0, 3, 0, 0, 0, 4, 0, 0]);
    }

    /// Capacity growth preserves removed records and every table link and count.
    #[test]
    fn wr13_default_growth_preserves_all_removed_records() {
        let mut table = HashTable::new(0, 4).unwrap();
        table.add(101, 0, 11).unwrap();
        table.add(202, 2, 22).unwrap();
        assert_eq!(table.remove(&[0, 1]), 2);
        let records = table.bucket_items().to_vec();
        let buckets = table.buckets().to_vec();
        let used = table.first_used_bucket();
        let counts = (
            table.total_bucket_item_count(),
            table.removed_bucket_item_count(),
            table.used_bucket_item_count(),
            table.used_bucket_count(),
        );
        table.inc_max_item_count();
        assert_eq!(table.capacity(), 128);
        assert_eq!(table.bucket_items(), records);
        assert_eq!(table.buckets(), buckets);
        assert_eq!(table.first_used_bucket(), used);
        assert_eq!(
            (
                table.total_bucket_item_count(),
                table.removed_bucket_item_count(),
                table.used_bucket_item_count(),
                table.used_bucket_count()
            ),
            counts
        );
        assert_eq!(table.remove(&[0, 1]), 0);
    }

    /// Removed handles remain inert after growth and subsequent bucket reuse.
    #[test]
    fn wr13_removed_handles_remain_inert_after_growth() {
        let mut ht = HashTable::new(1, 4).unwrap();
        ht.add(101, 2, 11).unwrap();
        ht.add(202, 3, 22).unwrap();
        ht.add(303, 2, 33).unwrap();
        assert_eq!(ht.remove(&[0, 1, 2]), 3);
        let before_grow = ht.bucket_items().to_vec();

        ht.inc_max_item_count();
        assert_eq!(ht.capacity(), 129);
        assert_eq!(ht.bucket_items(), before_grow.as_slice());
        assert!(ht.bucket_items().iter().all(BucketItem::is_removed));
        assert_eq!(ht.buckets(), &[None, None, None, None]);

        // Re-removing already-removed handles skips them without walking bucket 0 or
        // perturbing counters.
        assert_eq!(ht.remove(&[1]), 0);
        assert_eq!(ht.remove(&[0, 1, 2]), 0);
        assert_eq!(ht.total_bucket_item_count(), 3);
        assert_eq!(ht.removed_bucket_item_count(), 3);
        assert_eq!(ht.used_bucket_item_count(), 0);
        assert_eq!(ht.used_bucket_count(), 0);

        // Subsequent additions (including into bucket 0) and removals keep exact counts.
        ht.add(404, 0, 44).unwrap();
        ht.add(505, 0, 55).unwrap();
        ht.add(606, 2, 66).unwrap();
        assert_eq!(ht.remove(&[0, 1, 2]), 0);
        assert_eq!(ht.total_bucket_item_count(), 6);
        assert_eq!(ht.removed_bucket_item_count(), 3);
        assert_eq!(ht.used_bucket_item_count(), 3);
        assert_eq!(ht.used_bucket_count(), 2);
        assert_eq!(ht.buckets(), &[Some(3), None, Some(5), None]);

        assert_eq!(ht.remove(&[3, 4, 5]), 3);
        assert_eq!(ht.total_bucket_item_count(), 6);
        assert_eq!(ht.removed_bucket_item_count(), 6);
        assert_eq!(ht.used_bucket_item_count(), 0);
        assert_eq!(ht.used_bucket_count(), 0);
        assert_eq!(ht.first_used_bucket(), None);
        assert!(ht.bucket_items().iter().all(BucketItem::is_removed));
    }

    /// Repeated automatic growth preserves historical records and voxel reuse.
    #[test]
    fn wr13_auto_growth_and_voxel_reuse() {
        let mut ht = HashTable::new(0, 4).unwrap();
        for i in 0..64 {
            ht.add(1000 + i, i % 4, i).unwrap();
        }
        assert_eq!(ht.remove(&(0..64).collect::<Vec<_>>()), 64);
        let old = ht.bucket_items().to_vec();
        ht.add(9999, 0, 0).unwrap();
        assert_eq!(ht.capacity(), 128);
        assert_eq!(&ht.bucket_items()[..64], old);
        assert_eq!(ht.remove(&[0]), 0);
        for i in 65..128 {
            ht.add(1000 + i, i % 4, i).unwrap();
        }
        // The first four additions are bucket heads; subsequent ones are
        // inserted immediately after their head, in reverse insertion order.
        let expected: Vec<_> = (0..128)
            .map(|i| {
                if i < 64 {
                    BucketItem {
                        next_used_bucket: None,
                        next_bucket_item: None,
                        bucket_index: None,
                        item: Some(1000 + i),
                        item_id: i,
                    }
                } else {
                    let next_bucket_item = match i {
                        64 => Some(124),
                        65 => Some(125),
                        66 => Some(128), // the new item is inserted here
                        67 => Some(127),
                        68..=71 => None,
                        _ => Some(i - 4),
                    };
                    BucketItem {
                        next_used_bucket: if (65..=67).contains(&i) {
                            Some(i - 1)
                        } else {
                            None
                        },
                        next_bucket_item,
                        bucket_index: Some(i % 4),
                        item: Some(if i == 64 { 9999 } else { 1000 + i }),
                        item_id: if i == 64 { 0 } else { i },
                    }
                }
            })
            .collect();
        ht.add(1234, 2, 1).unwrap();
        assert_eq!(ht.capacity(), 192);
        assert_eq!(&ht.bucket_items()[..128], expected);
        assert_eq!(&ht.bucket_items()[..64], old);
        assert_eq!(
            ht.bucket_items()[128],
            BucketItem {
                next_used_bucket: None,
                next_bucket_item: Some(126),
                bucket_index: Some(2),
                item: Some(1234),
                item_id: 1,
            }
        );
        assert_eq!(ht.buckets(), &[Some(64), Some(65), Some(66), Some(67)]);
        assert_eq!(ht.first_used_bucket(), Some(67));
        assert_eq!(ht.used_bucket_count(), 4);
        assert_eq!(ht.removed_bucket_item_count(), 64);
        assert_eq!(ht.total_bucket_item_count(), 129);
        assert_eq!(ht.remove(&[0]), 0);
        assert_eq!(ht.used_bucket_item_count(), 65);

        let k = Kernel::default();
        let mut voxels = ObjsInVoxels::<u32>::new(2, 2, 1, Some(&unit_box()), 0).unwrap();
        for id in 0..58 {
            voxels.add(id, Vec3::new(0.2, 0.2, 0.5), 0.0, None).unwrap();
        }
        for id in 0..58 {
            assert_eq!(voxels.remove(id), 1);
        }
        voxels
            .add(0, Vec3::new(0.75, 0.75, 0.5), 1e-3, None)
            .unwrap();
        voxels
            .add(100, Vec3::new(0.7502, 0.75, 0.5), 1e-3, None)
            .unwrap();
        assert_eq!(voxels.point_capacity(), 128);
        let pairs = voxels
            .find_coincident_pairs(&k, FindPairsOptions::default())
            .unwrap();
        assert_eq!(sorted_item_pairs(&voxels, &pairs), [(0, 100)]);
        assert_eq!(voxels.find_point_items(0), vec![0, 58]);
        assert_eq!(voxels.remove(0), 1);
        assert_eq!(voxels.removed_point_item_count(), 59);
        assert_eq!(voxels.hash_table().used_bucket_item_count(), 1);
    }

    /// Empty and mixed tables retain records, heads, links and counts on growth.
    #[test]
    fn wr13_fresh_empty_and_mixed_growth() {
        let mut empty = HashTable::new(0, 4).unwrap();
        empty.inc_max_item_count();
        assert_eq!(empty.capacity(), 64);
        assert!(empty.bucket_items().is_empty());
        assert_eq!(empty.buckets(), &[None; 4]);
        assert_eq!(empty.first_used_bucket(), None);
        assert_eq!(
            (
                empty.used_bucket_count(),
                empty.used_bucket_item_count(),
                empty.removed_bucket_item_count()
            ),
            (0, 0, 0)
        );
        let mut mixed = HashTable::new(1, 4).unwrap();
        for (item, bucket, id) in [(10, 0, 1), (20, 2, 2), (30, 0, 3), (40, 3, 4)] {
            mixed.add(item, bucket, id).unwrap();
        }
        assert_eq!(mixed.remove(&[0, 3]), 2);
        let records = mixed.bucket_items().to_vec();
        let heads = mixed.buckets().to_vec();
        let used = mixed.first_used_bucket();
        mixed.inc_max_item_count();
        assert_eq!(mixed.capacity(), 129);
        assert_eq!(mixed.bucket_items(), records);
        assert_eq!(mixed.buckets(), heads);
        assert_eq!(mixed.first_used_bucket(), used);
        assert_eq!(
            (
                mixed.total_bucket_item_count(),
                mixed.used_bucket_item_count(),
                mixed.removed_bucket_item_count(),
                mixed.used_bucket_count()
            ),
            (4, 2, 2, 2)
        );
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
