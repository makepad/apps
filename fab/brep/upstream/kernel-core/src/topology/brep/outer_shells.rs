//! Each bounded region's outer shell, found from the topology alone.
//!
//! Not upstream in SMLib. SMLib's convention is that a region's first shell is its outer shell
//! (`SmBrep::AssertValid` test 12), but its own operations do not always keep it: a union that
//! seals a void can leave the void's shell first in the material region's list. An exporter or
//! record that needs the outer shell takes it from [`outer_shells`] instead of from the list
//! order.
//!
//! The region tree is walked from the infinite region through the shells' mates (each face use's
//! mate, the other side of its face). A region's outer shell is the shell mated to the region it
//! was first reached from: the region enclosing it. Its other shells bound regions nested inside
//! it. The walk is breadth first over regions in list order, shells in list order and face uses
//! in list order, so the result is deterministic and does not depend on the shells' order within
//! a region. It reads the B-rep only (no geometry, no kernel marks).

use std::collections::BTreeMap;

use crate::error::{Result, SolidError};
use crate::topology::{Brep, RegionId, ShellId};

const OP: &str = "topology::brep::outer_shells";

/// The shells on the other side of `shell`'s faces, distinct, in first-seen face-use order
/// (`SmShell::GetMatedShells`'s order, without its context marks).
fn mated_shells(b: &Brep, shell: ShellId) -> Result<Vec<ShellId>> {
    let mut out: Vec<ShellId> = Vec::new();
    for faceuse in b.shell(shell)?.get_faceuses()? {
        let mate = b
            .faceuse(faceuse)?
            .mate
            .ok_or(SolidError::invalid_input(OP, "a face use without its mate"))?;
        let other = b.faceuse(mate)?.shell.ok_or(SolidError::invalid_input(
            OP,
            "a face use without its shell",
        ))?;
        if !out.contains(&other) {
            out.push(other);
        }
    }
    Ok(out)
}

/// Each bounded region's outer shell, by region: the shell mated to the region enclosing it.
/// The infinite region has none, and neither has a region no shell walk from the infinite
/// region reaches (a B-rep without an infinite region gives an empty map).
///
/// # Errors
///
/// A dangling id, or a face use without its mate or shell.
pub fn outer_shells(b: &Brep) -> Result<BTreeMap<RegionId, ShellId>> {
    let mut outer = BTreeMap::new();
    let Some(infinite) = b.infinite_region() else {
        return Ok(outer);
    };
    let mut reached = vec![infinite];
    let mut next = 0;
    while let Some(&region) = reached.get(next) {
        next += 1;
        for &shell in &b.region(region)?.shells {
            for mate in mated_shells(b, shell)? {
                let Some(beyond) = b.shell(mate)?.region else {
                    continue;
                };
                if !reached.contains(&beyond) {
                    reached.push(beyond);
                    outer.insert(beyond, mate);
                }
            }
        }
    }
    Ok(outer)
}

#[cfg(test)]
#[path = "outer_shells_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
