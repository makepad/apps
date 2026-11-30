//! Stock boards: designs Fab ships, which a case script reads by name (`board("ledctl")`) without the person
//! designing them. Each is built when a script first reads it; the edited design's boards come first.
//!
//! The controller (`ledctl`) is evaluated from its documents in `stock/`, which ship with the crate.
//! Cost: one evaluation of those documents per process on first use, then a clone per call. A
//! `Design` clone shares each unit's circuit and board through Arcs; `ledctl_eval` also clones the
//! source map, bench specifications and evaluation metadata.

use crate::{evaluate, std_libs, Evaluated, Libs, SourceRange, Sources, UnitState};
use fab_elec_core::{Diag, Sel};
use fab_elec_design::fixture::{devboard, sbc};
use fab_elec_design::options::{Field, Refused};
use fab_elec_design::Design;
use std::sync::OnceLock;

/// ledctl's documents, as (name, text).
pub const LEDCTL: [(&str, &str); 3] = [
    ("ledctl.ckt.splash", include_str!("../stock/ledctl.ckt.splash")),
    ("ledctl.pcb.splash", include_str!("../stock/ledctl.pcb.splash")),
    ("ledctl.bench.splash", include_str!("../stock/ledctl.bench.splash")),
];

/// A stock board: `build` makes a design whose board unit is named `name`.
pub struct StockBoard {
    pub name: &'static str,
    pub build: fn() -> Design,
    /// The board built over a case's override record, as its leaves (dotted key, value), for a
    /// board whose measurements a script sets (`board("devboard", {usb: {height: 7.9mm}})`);
    /// None: the board takes no record.
    pub with: Option<fn(&[(String, Field)]) -> Result<Design, Refused>>,
}

/// Every stock board, by name (sorted).
pub fn boards() -> &'static [StockBoard] {
    &[
        StockBoard { name: "devboard", build: devboard, with: Some(devboard::devboard_over) },
        StockBoard { name: "ledctl", build: ledctl, with: None },
        StockBoard { name: "sbc", build: sbc, with: None },
    ]
}

/// The stock board named `name`.
pub fn board(name: &str) -> Option<&'static StockBoard> {
    boards().iter().find(|entry| entry.name == name)
}

/// The controller's evaluated documents, cloned from the process-wide cache.
/// Panics with located diagnostics if the checked-in documents do not build.
pub fn ledctl_eval() -> Evaluated {
    cached_ledctl().clone()
}

/// The controller design, sharing the cached evaluation's circuits and boards.
pub fn ledctl() -> Design {
    cached_ledctl().design.clone()
}

fn cached_ledctl() -> &'static Evaluated {
    static CACHE: OnceLock<Evaluated> = OnceLock::new();
    CACHE.get_or_init(|| {
        let mut sources = Sources::new();
        for (name, text) in LEDCTL {
            sources.add(name, text).expect("stock documents have distinct electronics names");
        }
        sources.ensure_system().expect("the stock project has a system document");
        let libs = std_libs();
        let evaluated = evaluate(&sources, &libs)
            .unwrap_or_else(|diags| document_failure(&sources, &libs, &diags));
        for state in evaluated
            .units
            .iter()
            .map(|unit| &unit.state)
            .chain(evaluated.benches.iter().map(|bench| &bench.state))
        {
            if !matches!(state, UnitState::Built) {
                document_failure(&sources, &libs, state.diags());
            }
        }
        evaluated
    })
}

fn document_failure(sources: &Sources, libs: &Libs, diags: &[Diag]) -> ! {
    let messages = diags
        .iter()
        .map(|diag| {
            let locations = diag
                .sel
                .iter()
                .filter_map(|sel| match sel {
                    Sel::Source { doc, start, end } => Some(sources.describe(
                        libs,
                        &SourceRange {
                            doc: *doc,
                            span: *start..*end,
                        },
                    )),
                    _ => None,
                })
                .collect::<Vec<_>>();
            if locations.is_empty() {
                diag.message.clone()
            } else {
                format!("{}: {}", locations.join(", "), diag.message)
            }
        })
        .collect::<Vec<_>>();
    panic!(
        "the checked-in controller documents must build:\n{}",
        messages.join("\n")
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stock_names_are_sorted_unique_and_name_boards() {
        for pair in boards().windows(2) {
            assert!(pair[0].name < pair[1].name, "stock board '{}' must sort before '{}': names must be sorted and unique", pair[0].name, pair[1].name);
        }
        for entry in boards() {
            let design = (entry.build)();
            assert!(design.units.iter().any(|unit| unit.name == entry.name && unit.board.is_some()), "stock board '{}' must build a board unit with that name", entry.name);
        }
    }
}
