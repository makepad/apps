//! Input-edge source sets observed during the existing planar boolean.
//! This changes no attributes or geometry. No recursion or global state.
//!
//! Not upstream: transient source metadata for the existing `Boolean2D` events.
//! Deviations: observer work is bounded by the existing sheet read budget;
//! exhaustion marks history unknown without changing geometry or attributes.
use std::collections::BTreeMap;

use crate::error::{EntityRef, Result};
use crate::geom::attribute::ObjectKey;
use crate::geom::context::{Context, NotifyCallback, ProofWork};
use crate::geom::object::{BoundaryEdit, NotifyOperation as N, ObjectRef};
use crate::kernel::Kernel;
use crate::primitive::primitive_creation::Boolean2d;
use crate::topology::brep::p2::copy_source_ref;
use crate::topology::loopuse::notify_ref;
use crate::topology::{edge, Brep, EdgeId};

use super::api_brep::{boolean_2d_observed, Boolean2dOutcome};

/// An opaque certificate in one operation-owned [`BoundaryHistory`].
#[derive(Clone, Debug)]
pub struct Certificate {
    index: usize,
    owner: ProofWork,
}

impl PartialEq for Certificate {
    fn eq(&self, other: &Self) -> bool {
        self.index == other.index && self.owner.same_operation(&other.owner)
    }
}
impl Eq for Certificate {}
/// Coverage of one exact original input-boundary token.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct BoundarySource {
    /// The operation's original input-boundary token.
    pub input: usize,
    /// The certificate retains the complete original boundary.
    pub whole: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Atom {
    Root(usize),
    Part { partition: usize, right: bool },
    Unproved { uncertainty: usize },
}

/// Optional construction evidence shared by all planar-boolean recipe rounds.
/// It owns logical certificates only: object keys and database identities are
/// rebound by each individual boolean call. Exhaustion only discards evidence.
#[derive(Debug)]
pub struct BoundaryHistory {
    owner: Option<ProofWork>,
    certificates: Vec<Vec<Atom>>,
    partitions: Vec<Certificate>,
    uncertainties: Vec<Certificate>,
    roots: BTreeMap<usize, Certificate>,
}

impl Default for BoundaryHistory {
    fn default() -> Self {
        Self {
            owner: Some(ProofWork::new(crate::prism::sheet::READ_WORK)),
            certificates: Vec::new(),
            partitions: Vec::new(),
            uncertainties: Vec::new(),
            roots: BTreeMap::new(),
        }
    }
}

impl BoundaryHistory {
    // A failed observer transfer must never reset the budget or reuse logical IDs.
    /// Disabled optional metadata, without allocating an arena identity.
    pub fn untracked() -> Self {
        Self {
            owner: None,
            certificates: Vec::new(),
            partitions: Vec::new(),
            uncertainties: Vec::new(),
            roots: BTreeMap::new(),
        }
    }

    fn owns(&self, id: &Certificate) -> bool {
        self.owner
            .as_ref()
            .is_some_and(|owner| owner.same_operation(&id.owner))
    }

    /// Borrows the same operation allowance for optional query-only work.
    pub(crate) fn proof_work(&self) -> Option<ProofWork> {
        self.owner.clone()
    }

    fn is_exhausted(&self) -> bool {
        self.owner.as_ref().is_none_or(ProofWork::is_disabled)
    }

    fn charge(&mut self, count: usize) -> bool {
        self.owner
            .as_ref()
            .is_some_and(|work| work.charge(u64::try_from(count).ok()))
    }

    fn copy_atoms(&mut self, id: &Certificate) -> Option<Vec<Atom>> {
        if !self.owns(id) {
            return None;
        }
        self.copy_index_atoms(id.index)
    }

    // Indices are local to this arena. Callers must validate ownership before
    // deduplicating or looking up a Certificate supplied from another operation.
    fn copy_index_atoms(&mut self, index: usize) -> Option<Vec<Atom>> {
        let count = self.certificates.get(index)?.len();
        if !self.charge(count.checked_add(1)?) {
            return None;
        }
        self.certificates.get(index).cloned()
    }

    fn store(&mut self, atoms: Vec<Atom>) -> Option<Certificate> {
        if atoms.is_empty() || !self.charge(1) {
            return None;
        }
        let id = Certificate {
            index: self.certificates.len(),
            owner: self.owner.as_ref()?.clone(),
        };
        self.certificates.push(atoms);
        Some(id)
    }

    // Comparisons/moves are charged before they happen; no guessed std-sort bound.
    fn sort(&mut self, atoms: &mut Vec<Atom>) -> Option<()> {
        for i in 1..atoms.len() {
            let mut j = i;
            while j > 0 {
                if !self.charge(1) {
                    return None;
                }
                if atoms.get(j - 1)? <= atoms.get(j)? {
                    break;
                }
                if !self.charge(2) {
                    return None;
                }
                let (left, right) = atoms.split_at_mut_checked(j)?;
                std::mem::swap(left.last_mut()?, right.first_mut()?);
                j -= 1;
            }
        }
        // At most one comparison and two compaction moves per input atom.
        if !self.charge(atoms.len().checked_mul(3)?) {
            return None;
        }
        atoms.dedup();
        Some(())
    }

    fn contains(&mut self, atoms: &[Atom], needle: Atom) -> Option<bool> {
        let (mut lo, mut hi) = (0, atoms.len());
        while lo < hi {
            if !self.charge(1) {
                return None;
            }
            let mid = lo + (hi - lo) / 2;
            match atoms.get(mid)?.cmp(&needle) {
                std::cmp::Ordering::Less => lo = mid + 1,
                std::cmp::Ordering::Greater => hi = mid,
                std::cmp::Ordering::Equal => return Some(true),
            }
        }
        Some(false)
    }

    // A search visits at most every stored key. Retain the conservative two-scalar
    // comparison envelope and one insertion/end bookkeeping item per operation.
    fn charge_tree(&mut self, entries: usize, operations: usize) -> bool {
        entries
            .checked_add(1)
            .and_then(|n| n.checked_mul(2))
            .and_then(|n| n.checked_mul(operations))
            .is_some_and(|n| self.charge(n))
    }

    fn normalize(&mut self, mut atoms: Vec<Atom>) -> Option<Certificate> {
        self.sort(&mut atoms)?;
        // A successful producer partition is an exact disjoint cover. Only its
        // two distinct children, never duplicate copies, recover the parent.
        let mut changed = true;
        while changed {
            changed = false;
            for partition in (0..self.partitions.len()).rev() {
                if !self.charge(1) {
                    return None;
                }
                let left = Atom::Part {
                    partition,
                    right: false,
                };
                let right = Atom::Part {
                    partition,
                    right: true,
                };
                if self.contains(&atoms, left)? && self.contains(&atoms, right)? {
                    let parent = self.partitions.get(partition)?.clone();
                    let parent_atoms = self.copy_atoms(&parent)?;
                    // Two child comparisons and at most one compaction move per
                    // retained input, followed by the parent-atom extension.
                    let work = atoms
                        .len()
                        .checked_mul(3)?
                        .checked_add(parent_atoms.len())?;
                    if !self.charge(work) {
                        return None;
                    }
                    atoms.retain(|atom| *atom != left && *atom != right);
                    atoms.extend(parent_atoms);
                    self.sort(&mut atoms)?;
                    changed = true;
                }
            }
        }
        self.store(atoms)
    }

    /// Certifies one original whole constructor boundary, seeded exactly once.
    pub fn original(&mut self, input: usize) -> Option<Certificate> {
        if self.is_exhausted() {
            return None;
        }
        if !self.charge_tree(self.roots.len(), 1) {
            return None;
        }
        if let Some(id) = self.roots.get(&input).cloned() {
            return Some(id);
        }
        if !self.charge(2) {
            return None;
        }
        let id = self.store(vec![Atom::Root(input)])?;
        if !self.charge_tree(self.roots.len(), 1) {
            return None;
        }
        self.roots.insert(input, id.clone());
        Some(id)
    }

    /// Unites complete current-edge construction certificates. Unknown is not
    /// the empty set, and two copies never count as two partition children.
    pub fn united(
        &mut self,
        a: Option<Certificate>,
        b: Option<Certificate>,
    ) -> Option<Certificate> {
        let (a, b) = (a?, b?);
        if !self.owns(&a) || !self.owns(&b) {
            return None;
        }
        if a == b {
            return (!self.is_exhausted()).then_some(a);
        }
        let mut atoms = self.copy_atoms(&a)?;
        let other = self.copy_atoms(&b)?;
        if !self.charge(other.len()) {
            return None;
        }
        atoms.extend(other);
        self.normalize(atoms)
    }

    // Called only by a complete successful producer partition, not by generic
    // coincidence, a count, a geometric match, or the existence of descendants.
    /// Records coarse ancestry that proves neither containment nor contribution.
    /// It cannot project to a known singleton or combine with copies into a whole.
    pub fn uncertain(&mut self, parent: Option<Certificate>) -> Option<Certificate> {
        let parent = parent?;
        if !self.owns(&parent) || !self.charge(3) {
            return None;
        }
        let uncertainty = self.uncertainties.len();
        self.uncertainties.push(parent);
        self.store(vec![Atom::Unproved { uncertainty }])
    }

    fn partition(&mut self, parent: Certificate) -> Option<[Certificate; 2]> {
        if !self.owns(&parent) {
            return None;
        }
        self.certificates.get(parent.index)?;
        if !self.charge(5) {
            return None;
        }
        let partition = self.partitions.len();
        self.partitions.push(parent);
        let left = self.store(vec![Atom::Part {
            partition,
            right: false,
        }])?;
        let right = self.store(vec![Atom::Part {
            partition,
            right: true,
        }])?;
        Some([left, right])
    }

    fn covered_by(&mut self, witness: &[Atom], certificate: &Certificate) -> Option<bool> {
        if !self.owns(certificate) || !self.charge(3) {
            return None;
        }
        let mut todo = vec![certificate.clone()];
        let mut seen = std::collections::BTreeSet::new();
        while let Some(id) = todo.pop() {
            if !self.charge_tree(seen.len(), 1) {
                return None;
            }
            if !self.owns(&id) {
                return None;
            }
            if !seen.insert(id.index) {
                continue;
            }
            let atoms = self.copy_atoms(&id)?;
            for atom in atoms {
                if !self.charge(1) {
                    return None;
                }
                let parent = match atom {
                    Atom::Part { partition, .. } if !self.contains(witness, atom)? => {
                        self.partitions.get(partition).cloned()
                    }
                    Atom::Root(_) | Atom::Part { .. } | Atom::Unproved { .. } => None,
                };
                if let Some(parent) = parent {
                    if !self.charge(1) {
                        return None;
                    }
                    todo.push(parent);
                }
            }
        }
        // All references point to older certificate indices. BTreeSet already
        // orders those indices in this same arena, without a second sort/copy.
        let mut covered = BTreeMap::new();
        for key in seen {
            let atoms = self.copy_index_atoms(key)?;
            let mut yes = true;
            for atom in atoms {
                if !self.charge(1) {
                    return None;
                }
                let holds = match atom {
                    Atom::Unproved { .. } => false,
                    Atom::Root(_) => self.contains(witness, atom)?,
                    Atom::Part { partition, .. } => {
                        if self.contains(witness, atom)? {
                            true
                        } else {
                            if !self.charge_tree(covered.len(), 1) {
                                return None;
                            }
                            self.partitions
                                .get(partition)
                                .filter(|parent| self.owns(parent))
                                .and_then(|parent| covered.get(&parent.index))
                                .copied()
                                .unwrap_or(false)
                        }
                    }
                };
                if !holds {
                    yes = false;
                    break;
                }
            }
            if !self.charge_tree(covered.len(), 1) {
                return None;
            }
            covered.insert(key, yes);
        }
        if !self.charge_tree(covered.len(), 1) {
            return None;
        }
        covered.get(&certificate.index).copied()
    }

    fn roots_of(&mut self, certificate: Certificate) -> Option<Vec<usize>> {
        if !self.owns(&certificate) || !self.charge(2) {
            return None;
        }
        let mut todo = vec![certificate];
        let mut visited = std::collections::BTreeSet::new();
        let mut roots = std::collections::BTreeSet::new();
        while let Some(id) = todo.pop() {
            if !self.charge(1) {
                return None;
            }
            if !self.charge_tree(visited.len(), 1) {
                return None;
            }
            if !self.owns(&id) {
                return None;
            }
            if !visited.insert(id.index) {
                continue;
            }
            let atoms = self.copy_atoms(&id)?;
            if !self.charge(atoms.len().checked_mul(3)?) {
                return None;
            }
            for atom in atoms {
                match atom {
                    Atom::Root(input) => {
                        if !self.charge_tree(roots.len(), 1) {
                            return None;
                        }
                        roots.insert(input);
                    }
                    Atom::Part { partition, .. } => {
                        todo.push(self.partitions.get(partition)?.clone());
                    }
                    Atom::Unproved { .. } => return None,
                }
            }
        }
        if !self.charge(roots.len()) {
            return None;
        }
        Some(roots.into_iter().collect())
    }

    /// Projects retained producer evidence to complete input-token coverage.
    /// Partial pieces of a mixed parent remain unknown until a complete rejoin.
    pub fn sources(&mut self, id: &Certificate) -> Option<Vec<BoundarySource>> {
        let atoms = self.copy_atoms(id)?;
        let mut result = BTreeMap::<usize, bool>::new();
        for atom in &atoms {
            if !self.charge(1) {
                return None;
            }
            match *atom {
                Atom::Root(input) => {
                    if !self.charge_tree(result.len(), 1) {
                        return None;
                    }
                    result.insert(input, true);
                }
                // Generic ancestry carries no finite-domain proof, even if a
                // numerically identical root occurs elsewhere in this certificate.
                Atom::Unproved { .. } => return None,
                Atom::Part { partition, .. } => {
                    let parent = self.partitions.get(partition)?.clone();
                    // A complete parent already present makes a copied partial
                    // descendant redundant, without manufacturing coverage.
                    if self.covered_by(&atoms, &parent)? {
                        continue;
                    }
                    let roots = self.roots_of(parent)?;
                    let [input] = roots.as_slice() else {
                        return None;
                    };
                    if !self.charge_tree(result.len(), 1) {
                        return None;
                    }
                    result.entry(*input).or_insert(false);
                }
            }
        }
        if result.is_empty() || !self.charge(result.len()) {
            return None;
        }
        Some(
            result
                .into_iter()
                .map(|(input, whole)| BoundarySource { input, whole })
                .collect(),
        )
    }
}

/// Optional logical certificates bound to actual live edges of one working sheet.
/// Their arena is owned by the enclosing planar operation, never the object-key map.
pub type EdgeSources = BTreeMap<EdgeId, Option<Certificate>>;

#[derive(Debug)]
enum Pending {
    Split {
        parent: ObjectKey,
        lower: ObjectKey,
        upper: ObjectKey,
        bounds: [f64; 2],
        source: Option<Certificate>,
    },
    Join {
        survivor: ObjectKey,
        removed: ObjectKey,
        first: Option<Certificate>,
        second: Option<Certificate>,
    },
    Alias {
        first: ObjectKey,
        second: ObjectKey,
        sources: [Option<Certificate>; 2],
        dependencies: [Option<ObjectKey>; 2],
        copies: u8,
        valid: bool,
    },
}

impl Pending {
    fn contains(&self, key: ObjectKey) -> bool {
        match self {
            Self::Split {
                parent,
                lower,
                upper,
                ..
            } => [*parent, *lower, *upper].contains(&key),
            Self::Join {
                survivor, removed, ..
            } => [*survivor, *removed].contains(&key),
            Self::Alias { .. } => false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FreshBirth {
    AwaitCurve,
    Initialized,
}

#[derive(Debug)]
struct Collector {
    // These keys exist only inside this single current Context/boolean call.
    sources: BTreeMap<ObjectKey, Option<Certificate>>,
    history: BoundaryHistory,
    deferred: BTreeMap<ObjectKey, ObjectKey>,
    births: BTreeMap<ObjectKey, FreshBirth>,
    pending: Vec<Option<Pending>>,
    incomplete: bool,
}

impl Collector {
    fn value(&mut self, key: ObjectKey) -> Option<Certificate> {
        if !self.history.charge_tree(self.sources.len(), 1) {
            return None;
        }
        self.sources.get(&key).cloned().flatten()
    }

    fn protected(&mut self, key: ObjectKey) -> bool {
        // One optional-slot test and at most three edge-key comparisons.
        if !self
            .pending
            .len()
            .checked_mul(4)
            .is_some_and(|work| self.history.charge(work))
        {
            return true;
        }
        self.pending.iter().flatten().any(|edit| edit.contains(key))
    }

    fn join(&mut self, target: ObjectKey, incoming: Option<Certificate>) {
        if !self.history.charge_tree(self.sources.len(), 2) {
            return;
        }
        let previous = self.sources.get(&target).cloned();
        let merged = match previous {
            None => incoming,
            Some(old) => self.history.united(old, incoming),
        };
        self.sources.insert(target, merged);
    }

    fn changed_extent(&mut self, key: ObjectKey) {
        if !self.protected(key) {
            let old = self.value(key);
            let uncertain = self.history.uncertain(old);
            if self.history.charge_tree(self.sources.len(), 1) {
                self.sources.insert(key, uncertain);
            }
        }
    }

    fn edge(r: Option<ObjectRef>) -> Option<ObjectKey> {
        r.filter(|r| r.type_code == edge::TYPE).map(|r| r.key)
    }

    fn begin_split(
        &mut self,
        parent: ObjectRef,
        lower: ObjectRef,
        upper: ObjectRef,
        bounds: [f64; 2],
        at: f64,
    ) {
        let (Some(parent), Some(lower), Some(upper)) = (
            Self::edge(Some(parent)),
            Self::edge(Some(lower)),
            Self::edge(Some(upper)),
        ) else {
            self.incomplete = true;
            return;
        };
        let source = self.value(parent);
        if !(lower != upper
            && bounds.into_iter().chain([at]).all(f64::is_finite)
            && bounds[0] < at
            && at < bounds[1]
            && self.history.charge(1))
        {
            self.incomplete = true;
            return;
        }
        if !self.reserve_pending_slot() {
            return;
        }
        self.pending.push(Some(Pending::Split {
            parent,
            lower,
            upper,
            bounds,
            source,
        }));
    }

    fn reserve_pending_slot(&mut self) -> bool {
        // The same canonical growth/move bound used for an alias bracket also
        // covers split/join slots. Reserve before constructing any queued record.
        let cost = self
            .pending
            .len()
            .checked_add(1)
            .and_then(|n| n.checked_mul(384));
        if !cost.is_some_and(|work| self.history.charge(work)) {
            return false;
        }
        if self.pending.try_reserve_exact(1).is_err() {
            if let Some(work) = self.history.proof_work() {
                work.disable();
            }
            return false;
        }
        true
    }

    fn take_pending(&mut self, at: usize) -> Option<Pending> {
        // Every slot is checked once and may move once. The existing canonical
        // 384-byte bracket envelope bounds its retained record and move.
        if !self
            .pending
            .len()
            .checked_mul(386)
            .is_some_and(|work| self.history.charge(work))
        {
            return None;
        }
        let taken = self.pending.get_mut(at)?.take();
        self.pending.retain(Option::is_some);
        taken
    }

    fn commit_split(
        &mut self,
        parent: ObjectRef,
        copy_source: crate::nurbs::b_spline_curve_n_lib::CopySourceOutcome,
        lower_source: crate::nurbs::b_spline_curve_n_lib::TrimSourceOutcome,
        upper_source: crate::nurbs::b_spline_curve_n_lib::TrimSourceOutcome,
    ) {
        let Some(parent) = Self::edge(Some(parent)) else {
            self.incomplete = true;
            return;
        };
        // Optional/variant tests and one parent-key comparison per slot.
        if !self
            .pending
            .len()
            .checked_mul(3)
            .is_some_and(|work| self.history.charge(work))
        {
            return;
        }
        let Some(at_pending) = self
            .pending
            .iter()
            .rposition(|p| matches!(p, Some(Pending::Split { parent: p, .. }) if *p == parent))
        else {
            self.incomplete = true;
            return;
        };
        // rposition proves the remove index is present.
        let Some(pending) = self.take_pending(at_pending) else {
            self.incomplete = true;
            return;
        };
        let Pending::Split {
            lower,
            upper,
            bounds,
            source,
            ..
        } = pending
        else {
            self.incomplete = true;
            return;
        };
        let exact_partition = match (copy_source, lower_source, upper_source) {
            (
                crate::nurbs::b_spline_curve_n_lib::CopySourceOutcome::Preserved,
                crate::nurbs::b_spline_curve_n_lib::TrimSourceOutcome::Retained(lower),
                crate::nurbs::b_spline_curve_n_lib::TrimSourceOutcome::Retained(upper),
            ) => {
                let endpoints = [lower.min(), lower.max(), upper.min(), upper.max()];
                endpoints.into_iter().all(f64::is_finite)
                    && lower.min() == bounds[0]
                    && upper.max() == bounds[1]
                    && lower.max() == upper.min()
                    && bounds[0] < lower.max()
                    && lower.max() < bounds[1]
            }
            _ => false,
        };
        let children = if exact_partition {
            source.and_then(|s| self.history.partition(s))
        } else {
            None
        };
        let (left, right) = match children {
            Some([a, b]) => (Some(a), Some(b)),
            None => (None, None),
        };
        if self
            .history
            .charge_tree(self.sources.len().saturating_add(1), 2)
        {
            self.sources.insert(lower, left);
            self.sources.insert(upper, right);
        }
    }

    fn begin_join(&mut self, survivor: ObjectRef, removed: ObjectRef) {
        let (Some(survivor), Some(removed)) =
            (Self::edge(Some(survivor)), Self::edge(Some(removed)))
        else {
            self.incomplete = true;
            return;
        };
        let first = self.value(survivor);
        let second = self.value(removed);
        if survivor == removed || !self.history.charge(1) {
            self.incomplete = true;
            return;
        }
        if !self.reserve_pending_slot() {
            return;
        }
        self.pending.push(Some(Pending::Join {
            survivor,
            removed,
            first,
            second,
        }));
    }

    fn commit_join(&mut self, survivor: ObjectRef, removed: ObjectRef) {
        let (Some(survivor), Some(removed)) =
            (Self::edge(Some(survivor)), Self::edge(Some(removed)))
        else {
            self.incomplete = true;
            return;
        };
        // Optional/variant tests and up to two edge-key comparisons per slot.
        if !self
            .pending
            .len()
            .checked_mul(4)
            .is_some_and(|work| self.history.charge(work))
        {
            return;
        }
        let Some(at) = self.pending.iter().rposition(|p| matches!(p, Some(Pending::Join { survivor: a, removed: b, .. }) if *a == survivor && *b == removed)) else { self.incomplete = true; return };
        // rposition proves the remove index is present.
        let Some(Pending::Join { first, second, .. }) = self.take_pending(at) else {
            self.incomplete = true;
            return;
        };
        let joined = self.history.united(first, second);
        if self
            .history
            .charge_tree(self.sources.len().saturating_add(1), 2)
        {
            self.sources.insert(survivor, joined);
            self.sources.remove(&removed);
        }
    }

    fn verified_alias(&mut self, first: ObjectRef, second: ObjectRef) {
        let (Some(first), Some(second)) = (Self::edge(Some(first)), Self::edge(Some(second)))
        else {
            self.incomplete = true;
            return;
        };
        let a = self.value(first);
        let b = self.value(second);
        let alias = self.history.united(a, b);
        if self
            .history
            .charge_tree(self.sources.len().saturating_add(1), 2)
        {
            self.sources.insert(first, alias.clone());
            self.sources.insert(second, alias);
        }
    }

    fn verified_copy(&mut self, source: ObjectRef, target: ObjectRef) {
        let (Some(source), Some(target)) = (Self::edge(Some(source)), Self::edge(Some(target)))
        else {
            self.incomplete = true;
            return;
        };
        if self.protected(source) {
            if self.history.charge_tree(self.sources.len(), 1) {
                self.sources.insert(target, None);
            }
            return;
        }
        let value = self.value(source);
        // A typed constructor copy owns the NEW target's entire boundary;
        // coarse creation notifications are not additional contributors.
        if self.history.charge_tree(self.sources.len(), 1) {
            self.sources.insert(target, value);
        }
    }

    fn invalidate_dependencies(&mut self, key: ObjectKey) {
        if !self.history.charge_tree(self.births.len(), 1)
            || !self.history.charge_tree(self.sources.len(), 1)
        {
            return;
        }
        if self.births.remove(&key).is_some() {
            self.sources.insert(key, None);
        }
        // Each removed dependency can also seed one explicit unknown target.
        let n = self.deferred.len();
        if !self
            .history
            .charge_tree(self.sources.len().saturating_add(n), n)
            || !n.checked_mul(3).is_some_and(|w| self.history.charge(w))
        {
            return;
        }
        let sources = &mut self.sources;
        self.deferred.retain(|target, opposite| {
            let keep = *target != key && *opposite != key;
            if !keep {
                sources.insert(*target, None);
            }
            keep
        });
        if !self
            .pending
            .len()
            .checked_mul(3)
            .is_some_and(|w| self.history.charge(w))
        {
            return;
        }
        for pending in self.pending.iter_mut().flatten() {
            if let Pending::Alias {
                first,
                second,
                valid,
                ..
            } = pending
            {
                if *first == key || *second == key {
                    *valid = false;
                }
            }
        }
    }

    fn fresh_allocated(&mut self, target: ObjectRef) {
        let Some(target) = Self::edge(Some(target)) else {
            return;
        };
        if !self.history.charge_tree(self.sources.len(), 1)
            || !self.history.charge_tree(self.deferred.len(), 1)
            || !self.history.charge_tree(self.births.len(), 2)
            || !self.history.charge(512)
        {
            return;
        }
        if !self.sources.contains_key(&target)
            && !self.deferred.contains_key(&target)
            && !self.births.contains_key(&target)
        {
            self.births.insert(target, FreshBirth::AwaitCurve);
        }
    }

    fn initialize_fresh_curve(&mut self, key: ObjectKey) -> bool {
        if !self.history.charge_tree(self.births.len(), 1) {
            return false;
        }
        let Some(state) = self.births.get_mut(&key) else {
            return false;
        };
        if *state != FreshBirth::AwaitCurve {
            return false;
        }
        *state = FreshBirth::Initialized;
        true
    }

    fn fresh_dependency(&mut self, target: ObjectRef, opposite: ObjectRef) {
        let (Some(target), Some(opposite)) = (Self::edge(Some(target)), Self::edge(Some(opposite)))
        else {
            self.incomplete = true;
            return;
        };
        if target == opposite
            || !self.history.charge_tree(self.sources.len(), 1)
            || !self.history.charge_tree(self.deferred.len(), 2)
            || !self.history.charge_tree(self.births.len(), 1)
            || !self.history.charge(512)
        {
            return;
        }
        // Absence alone is not evidence: ONLY the typed fresh constructor can
        // enter here. An existing None/uncertain contributor is never repaired.
        if self.births.remove(&target) == Some(FreshBirth::Initialized)
            && !self.sources.contains_key(&target)
            && !self.deferred.contains_key(&target)
        {
            self.deferred.insert(target, opposite);
        }
    }

    fn begin_alias(&mut self, first: ObjectRef, second: ObjectRef) {
        let (Some(first), Some(second)) = (Self::edge(Some(first)), Self::edge(Some(second)))
        else {
            self.incomplete = true;
            return;
        };
        if first == second
            || !self
                .pending
                .len()
                .checked_mul(2)
                .is_some_and(|w| self.history.charge(w))
        {
            self.incomplete = true;
            return;
        }
        if self
            .pending
            .iter()
            .flatten()
            .any(|p| matches!(p, Pending::Alias { .. }))
        {
            self.incomplete = true;
            return;
        }
        // This executes on delivery, after every preceding queued producer edit.
        let sources = [self.value(first), self.value(second)];
        if !self.history.charge_tree(self.deferred.len(), 2) {
            return;
        }
        let dependencies = [
            self.deferred.get(&first).copied(),
            self.deferred.get(&second).copied(),
        ];
        if !self.reserve_pending_slot() {
            return;
        }
        self.pending.push(Some(Pending::Alias {
            first,
            second,
            sources,
            dependencies,
            copies: 0,
            valid: true,
        }));
    }

    fn alias_copy(&mut self, source: ObjectKey, target: ObjectKey) -> bool {
        if !self
            .pending
            .len()
            .checked_mul(6)
            .is_some_and(|w| self.history.charge(w))
        {
            return false;
        }
        let mut owned = false;
        for pending in self.pending.iter_mut().flatten() {
            if let Pending::Alias {
                first,
                second,
                copies,
                valid,
                ..
            } = pending
            {
                let expected = match *copies {
                    0 => source == *second && target == *first,
                    1 => source == *first && target == *second,
                    _ => false,
                };
                if *valid && expected {
                    *copies += 1;
                    owned = true;
                } else {
                    *valid = false;
                }
            }
        }
        owned
    }

    fn commit_alias(&mut self, first: ObjectRef, second: ObjectRef) {
        let (Some(first), Some(second)) = (Self::edge(Some(first)), Self::edge(Some(second)))
        else {
            self.incomplete = true;
            return;
        };
        if !self
            .pending
            .len()
            .checked_mul(4)
            .is_some_and(|w| self.history.charge(w))
        {
            return;
        }
        let Some(at) = self.pending.iter().rposition(|p| matches!(p, Some(Pending::Alias { first: a, second: b, .. }) if *a == first && *b == second)) else {
            self.incomplete = true;
            return;
        };
        let Some(Pending::Alias {
            sources: [a, b],
            dependencies: [da, db],
            copies,
            valid,
            ..
        }) = self.take_pending(at)
        else {
            self.incomplete = true;
            return;
        };
        if !valid || copies != 2 || self.incomplete {
            return;
        }
        // At most ONE deferred side may borrow its actual named opposite's
        // CURRENT snapshot. None and two mutually deferred sides stay unknown.
        let first_value = a
            .clone()
            .or_else(|| (da == Some(second)).then(|| b.clone()).flatten());
        let second_value = b.or_else(|| (db == Some(first)).then_some(a).flatten());
        let alias = self.history.united(first_value, second_value);
        if self
            .history
            .charge_tree(self.sources.len().saturating_add(1), 2)
            && self.history.charge_tree(self.deferred.len(), 2)
        {
            self.sources.insert(first, alias.clone());
            self.sources.insert(second, alias);
            self.deferred.remove(&first);
            self.deferred.remove(&second);
        }
    }

    fn prepare_notification(
        &mut self,
        operation: N,
        caller: ObjectRef,
        first: Option<ObjectRef>,
        second: Option<ObjectRef>,
        third: Option<ObjectRef>,
    ) -> bool {
        // Only the exact two bracket-owned generic Copies are exempt from
        // dependency invalidation. Their ordinary metadata effects still run.
        // Only one producer-bracketed installation on the actual newly allocated
        // edge may precede its final dependency. No generic None is reclassified.
        let initializing = operation == N::ChangeGeometry
            && caller.type_code == edge::TYPE
            && first.is_some()
            && second.is_none()
            && third.is_none()
            && self.initialize_fresh_curve(caller.key);
        let own_copy = operation == N::Copy
            && caller.type_code == edge::TYPE
            && second.is_none()
            && third.is_none()
            && Self::edge(first).is_some_and(|target| self.alias_copy(caller.key, target));
        if !own_copy && !initializing {
            match operation {
                N::Copy if caller.type_code == edge::TYPE => {
                    if let Some(target) = Self::edge(first) {
                        self.invalidate_dependencies(target);
                    }
                }
                N::PreEdit | N::ChangeGeometry | N::Destruction
                    if caller.type_code == edge::TYPE =>
                {
                    self.invalidate_dependencies(caller.key);
                }
                N::SplitInBrep | N::MergeInBrep | N::Coincident => {
                    for key in [first, second, third].into_iter().filter_map(Self::edge) {
                        self.invalidate_dependencies(key);
                    }
                }
                N::Split | N::Merge => {
                    if let Some(key) = Self::edge(third) {
                        self.invalidate_dependencies(key);
                    }
                }
                N::TrimNoSplitInBrep => {
                    if let Some(key) = Self::edge(first) {
                        self.invalidate_dependencies(key);
                    }
                }
                _ => {}
            }
        }
        initializing
    }

    fn edit(&mut self, event: BoundaryEdit) {
        if !self.history.charge(1) {
            return;
        }
        match event {
            BoundaryEdit::UncertifiedExtentChanged { edge: current } => {
                let Some(key) = Self::edge(Some(current)) else {
                    self.incomplete = true;
                    return;
                };
                self.invalidate_dependencies(key);
                if self.protected(key) {
                    // This edit is outside a typed producer's coverage contract.
                    // An older pending snapshot cannot certify it on commit.
                    self.incomplete = true;
                } else {
                    self.changed_extent(key);
                }
            }
            BoundaryEdit::FreshAllocated { target } => self.fresh_allocated(target),
            BoundaryEdit::FreshDependency { target, opposite } => {
                self.fresh_dependency(target, opposite);
            }
            BoundaryEdit::BeginAlias { first, second } => self.begin_alias(first, second),
            BoundaryEdit::CommitAlias { first, second } => self.commit_alias(first, second),
            BoundaryEdit::BeginSplit {
                parent,
                lower,
                upper,
                bounds,
                at,
            } => {
                for r in [parent, lower, upper] {
                    self.invalidate_dependencies(r.key);
                }
                self.begin_split(parent, lower, upper, bounds, at);
            }
            BoundaryEdit::CommitSplit {
                parent,
                copy_source,
                lower_source,
                upper_source,
            } => {
                self.invalidate_dependencies(parent.key);
                self.commit_split(parent, copy_source, lower_source, upper_source);
            }
            BoundaryEdit::BeginJoin { survivor, removed } => {
                self.invalidate_dependencies(survivor.key);
                self.invalidate_dependencies(removed.key);
                self.begin_join(survivor, removed);
            }
            BoundaryEdit::CommitJoin { survivor, removed } => {
                self.invalidate_dependencies(survivor.key);
                self.invalidate_dependencies(removed.key);
                self.commit_join(survivor, removed);
            }
            BoundaryEdit::Aliased { first, second } => {
                self.invalidate_dependencies(first.key);
                self.invalidate_dependencies(second.key);
                self.verified_alias(first, second);
            }
            BoundaryEdit::Copied { source, target } => {
                self.invalidate_dependencies(target.key);
                self.verified_copy(source, target);
            }
        }
    }
}

impl NotifyCallback for Collector {
    fn execute(
        &mut self,
        operation: N,
        caller: ObjectRef,
        first: Option<ObjectRef>,
        second: Option<ObjectRef>,
        third: Option<ObjectRef>,
    ) -> Result<()> {
        if !self.history.charge(1) {
            return Ok(());
        }
        let initializing = self.prepare_notification(operation, caller, first, second, third);
        match operation {
            N::Copy if caller.type_code == edge::TYPE => {
                if let Some(target) = Self::edge(first) {
                    // Generic Copy is also used for alias attribute propagation.
                    // Only a later typed producer can certify finite coverage.
                    let source = self.value(caller.key);
                    let ancestry = self.history.uncertain(source);
                    self.join(target, ancestry);
                } else {
                    self.incomplete = true;
                }
            }
            N::SplitInBrep => {
                if let (Some(parent), Some(left), Some(right)) =
                    (Self::edge(first), Self::edge(second), Self::edge(third))
                {
                    if !self.protected(parent) {
                        let source = self.value(parent);
                        let ancestry = self.history.uncertain(source);
                        if self
                            .history
                            .charge_tree(self.sources.len().saturating_add(1), 2)
                        {
                            self.sources.insert(left, ancestry.clone());
                            self.sources.insert(right, ancestry);
                        }
                    }
                }
            }
            N::MergeInBrep => {
                if let (Some(target), Some(source)) = (Self::edge(first), Self::edge(second)) {
                    if !self.protected(target) {
                        let source = self.value(source);
                        let ancestry = self.history.uncertain(source);
                        self.join(target, ancestry);
                    }
                }
            }
            N::Coincident => {
                if let (Some(a), Some(b)) = (Self::edge(first), Self::edge(second)) {
                    let av = self.value(a);
                    let bv = self.value(b);
                    let unproved_a = self.history.uncertain(av);
                    let unproved_b = self.history.uncertain(bv);
                    self.join(a, unproved_b);
                    self.join(b, unproved_a);
                }
            }
            N::ChangeGeometry if caller.type_code == edge::TYPE && !initializing => {
                self.changed_extent(caller.key);
            }
            N::Split | N::Merge => {
                if let Some(owner) = Self::edge(third) {
                    self.changed_extent(owner);
                }
            }
            N::TrimNoSplitInBrep => {
                if let Some(target) = Self::edge(first) {
                    self.changed_extent(target);
                }
            }
            N::Destruction if caller.type_code == edge::TYPE => {
                if self.history.charge_tree(self.sources.len(), 1) {
                    self.sources.remove(&caller.key);
                }
            }
            N::Unknown if caller.type_code == edge::TYPE => self.incomplete = true,
            _ => {}
        }
        Ok(())
    }
    fn as_any(&self) -> Option<&dyn core::any::Any> {
        Some(self)
    }
    fn as_any_mut(&mut self) -> Option<&mut dyn core::any::Any> {
        Some(self)
    }
    fn reserve_boundary_edit(&mut self, logical_work: usize) -> bool {
        self.history.charge(logical_work)
    }
    fn boundary_edit(&mut self, event: BoundaryEdit) {
        self.edit(event);
    }
}

pub(super) fn run(
    k: &mut Kernel,
    a: Brep,
    b: Brep,
    op: Boolean2d,
    first: &EdgeSources,
    second: &EdgeSources,
    history: &mut BoundaryHistory,
) -> Result<(Boolean2dOutcome, EdgeSources)> {
    // If extraction ever fails, leave a permanently disabled sentinel. A fresh
    // arena must never reinterpret intermediate handles or reset the allowance.
    let mut collector = Collector {
        sources: BTreeMap::new(),
        history: core::mem::replace(history, BoundaryHistory::untracked()),
        deferred: BTreeMap::new(),
        births: BTreeMap::new(),
        pending: Vec::new(),
        incomplete: false,
    };
    for (body, sources, key) in [
        (&a, first, notify_ref as fn(EntityRef) -> ObjectRef),
        (&b, second, copy_source_ref as fn(EntityRef) -> ObjectRef),
    ] {
        // edges(body, None) copies exactly this list; metadata needs no copy.
        for &edge in body.edge_list() {
            if !collector.history.charge(1)
                || !collector.history.charge_tree(sources.len(), 1)
                || !collector.history.charge_tree(collector.sources.len(), 1)
            {
                break;
            }
            let value = sources
                .get(&edge)
                .cloned()
                .flatten()
                .filter(|id| collector.history.owns(id));
            collector
                .sources
                .insert(key(EntityRef::Edge(edge)).key, value);
        }
    }
    let mut context = Context::default();
    context.set_proof_work(collector.history.proof_work());
    context.set_user_notify_callback(Some(Box::new(collector)));
    let result = boolean_2d_observed(k, a, b, op, Some(&mut context));
    let mut sources = EdgeSources::new();
    if let Some(observed) = context
        .user_notify_callback_mut()
        .and_then(|c| c.as_any_mut())
        .and_then(|c| c.downcast_mut::<Collector>())
    {
        let complete = !observed.incomplete
            && observed.history.charge(observed.pending.len())
            && !observed.pending.iter().any(Option::is_some)
            && !observed.history.is_exhausted();
        if let Ok(Boolean2dOutcome::Result(body)) = &result {
            for &edge in body.edge_list() {
                if !observed.history.charge(1)
                    || (complete && !observed.history.charge_tree(observed.sources.len(), 1))
                    || !observed.history.charge_tree(sources.len(), 1)
                {
                    break;
                }
                let value = if complete {
                    observed
                        .sources
                        .get(&notify_ref(EntityRef::Edge(edge)).key)
                        .cloned()
                        .flatten()
                } else {
                    None
                };
                sources.insert(edge, value);
            }
        }
        if result.is_err() {
            if let Some(work) = observed.history.proof_work() {
                work.disable();
            }
        }
        *history = core::mem::replace(&mut observed.history, BoundaryHistory::untracked());
    } else if let Some(work) = context.proof_work() {
        work.disable();
    }
    Ok((result?, sources))
}

#[cfg(test)]
#[path = "edge_history_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
