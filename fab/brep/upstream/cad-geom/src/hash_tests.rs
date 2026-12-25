
    use super::*;
    use std::hash::{BuildHasher, Hash};

    fn hash<T: Hash>(t: &T) -> u64 {
        BuildHasherDefault::<BitsHasher>::default().hash_one(t)
    }

    /// Fixed: the same key hashes the same in every process (no seed), keys differing in one
    /// word differ, and round floats' bits (zeros at the bottom) still spread over the low bits
    /// a table takes its bucket from.
    #[test]
    fn fixed_and_spread() {
        assert_eq!(hash(&(3u32, 4u32)), hash(&(3u32, 4u32)));
        assert_ne!(hash(&(3u32, 4u32)), hash(&(4u32, 3u32)));
        let low: std::collections::BTreeSet<u64> = (0..64)
            .map(|i| hash(&[f64::from(i) * 0.25, 0.5].map(f64::to_bits)) & 0x3f)
            .collect();
        assert!(low.len() > 32, "{} of 64 low-bit patterns", low.len());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
