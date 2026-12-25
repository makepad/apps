//! Write stamps on a [`super::Brep`]'s fields (not upstream).
//!
//! Every field of a B-rep is a [`Stamped`] value: reads go through `Deref`, and every
//! mutable access (`DerefMut`: a `*_mut` accessor, an arena insert, a list push, a
//! whole-value assignment through `*`) counts as a write. The fields of one B-rep
//! value share an [`Origin`]: a fresh allocation made when the value is (`Default`, or
//! the B-rep's copy), compared by address, as the B-rep's progress and removal tags are.
//! A [`Stamp`] keeps its origin alive, so the address cannot be reused while a reading is
//! held. Two equal stamps therefore name the same field of the same value with no
//! mutable access between them, with no global state. The B-rep check uses this to tell
//! that a pass left the body as it found it ([`super::Brep::write_stamps`]).
//!
//! A stamp is conservative: a mutable access that changes nothing still counts. Interior
//! caches that geometry fills through `&self` are not writes; they never change a result.
//!
//! A [`WriteLog`] notes the items an arena's accessors write; the arena's stamp tells
//! whether it saw every write.

use std::sync::Arc;

/// The identity of one B-rep value, shared by its fields: an allocation of its own,
/// compared by address.
#[derive(Debug, Clone)]
pub(crate) struct Origin(Arc<()>);

impl Origin {
    /// An origin no other live value has.
    pub(crate) fn new() -> Self {
        Self(Arc::new(()))
    }
}

impl PartialEq for Origin {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl Eq for Origin {}

/// Which value a [`Stamped`] is and how many mutable accesses it has had.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Stamp {
    origin: Origin,
    writes: u64,
}

/// A value that counts its mutable accesses (see the module docs).
pub(crate) struct Stamped<T> {
    value: T,
    origin: Origin,
    writes: u64,
}

impl<T> Stamped<T> {
    /// `value` under `origin`, with no writes yet.
    pub(crate) fn new(value: T, origin: &Origin) -> Self {
        Self {
            value,
            origin: origin.clone(),
            writes: 0,
        }
    }

    /// The value, for `const` readers (`Deref` is not `const`).
    pub(crate) const fn inner(&self) -> &T {
        &self.value
    }

    /// The identity of the B-rep value the field belongs to ([`Origin`]): the same for as long
    /// as that value lives, whatever is written to it.
    pub(crate) fn origin(&self) -> &Origin {
        &self.origin
    }

    /// How many mutable accesses this field has had (paired with the B-rep's shared [`Origin`]).
    pub(crate) const fn writes(&self) -> u64 {
        self.writes
    }

    /// The value's stamp now.
    pub(crate) fn stamp(&self) -> Stamp {
        Stamp {
            origin: self.origin.clone(),
            writes: self.writes,
        }
    }
}

impl<T> core::ops::Deref for Stamped<T> {
    type Target = T;
    fn deref(&self) -> &T {
        &self.value
    }
}

impl<T> core::ops::DerefMut for Stamped<T> {
    fn deref_mut(&mut self) -> &mut T {
        self.writes = self.writes.wrapping_add(1);
        &mut self.value
    }
}

impl<T: core::fmt::Debug> core::fmt::Debug for Stamped<T> {
    /// The value alone, as without the stamp.
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        self.value.fmt(f)
    }
}

/// The ids of the items written through one stamped arena since a stamp of it: each
/// mutable access noted with the one item it reaches. The arena's stamp proves the log
/// whole: when it has moved by exactly the writes noted, no other access wrote.
#[derive(Debug)]
pub(crate) struct WriteLog<I> {
    since: Stamp,
    writes: u64,
    ids: Vec<I>,
    /// More distinct ids than the arena has slots were noted (ids of no item): `ids` was
    /// dropped and the log proves nothing.
    lost: bool,
}

impl<I: Copy + Ord> WriteLog<I> {
    /// An empty log from `since`, the arena's stamp now.
    pub(crate) fn new(since: Stamp) -> Self {
        Self {
            since,
            writes: 0,
            ids: Vec::new(),
            lost: false,
        }
    }

    /// Notes one mutable access of the arena, reaching item `id` at most. `slots`, the
    /// arena's slot count, bounds the ids kept: past twice that, repeats are dropped.
    pub(crate) fn note(&mut self, id: I, slots: usize) {
        self.writes = self.writes.wrapping_add(1);
        if self.lost || self.ids.last() == Some(&id) {
            return;
        }
        self.ids.push(id);
        let bound = slots.saturating_add(64);
        if self.ids.len() > bound.saturating_mul(2) {
            self.ids.sort_unstable();
            self.ids.dedup();
            if self.ids.len() > bound {
                self.lost = true;
                self.ids = Vec::new();
            }
        }
    }

    /// The ids written, ascending and once each, when `now` (the arena's stamp) shows that
    /// the log noted every write since it began; `None` otherwise.
    pub(crate) fn written(&self, now: &Stamp) -> Option<Vec<I>> {
        let whole = !self.lost
            && now.origin == self.since.origin
            && now.writes.wrapping_sub(self.since.writes) == self.writes;
        whole.then(|| {
            let mut ids = self.ids.clone();
            ids.sort_unstable();
            ids.dedup();
            ids
        })
    }
}

#[cfg(test)]
#[path = "stamped_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
