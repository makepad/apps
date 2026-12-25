//! Which application protocol a STEP file declares in its `FILE_SCHEMA`: AP203, AP214, or AP242 and
//! its edition. A file is read the same whatever it declares; an AP242 edition that isn't given or
//! isn't known, and a schema that isn't one of these, read with a warning, never a refusal.
//!
//! Every AP242 edition has the same schema name; only the object identifier after it, in braces,
//! tells the editions apart. Written from public descriptions of the schema names and identifiers
//! (STEP Tools' notes on each protocol, MBx-IF's table of EXPRESS schemas). They differ on Edition
//! 4's identifier (`442 5 1 4` and `442 7 1 4`), so both are read as Edition 4.
//!
//! Input is hostile: at most [`MAX_SCHEMAS`] names are looked at, at most `MAX_ARCS` arcs of one
//! identifier are read, and a warning repeats at most `MAX_SHOWN` characters of the file's text.
//!
//! Origin: new in solidcore, with no SolidCraft or SMLib counterpart.
//!
//! Deviations: none.

use std::fmt;

/// Most `FILE_SCHEMA` names looked at for a protocol.
pub const MAX_SCHEMAS: usize = 16;
/// Most arcs read from one object identifier: the AP242 identifiers have seven.
const MAX_ARCS: usize = 16;
/// Most characters of the file's own text one warning repeats.
const MAX_SHOWN: usize = 80;

/// The AP242 schema name, shared by every edition.
const AP242: &str = "AP242_MANAGED_MODEL_BASED_3D_ENGINEERING_MIM_LF";
/// AP203's names: Edition 1, Edition 2, and the interim name met in older files.
const AP203: [&str; 3] = [
    "CONFIG_CONTROL_DESIGN",
    "AP203_CONFIGURATION_CONTROLLED_3D_DESIGN_OF_MECHANICAL_PARTS_AND_ASSEMBLIES_MIM_LF",
    "CONFIGURATION_CONTROL_3D_DESIGN_MIM_LF",
];
/// AP214's names: every edition's, and the older conformance-class name.
const AP214: [&str; 2] = ["AUTOMOTIVE_DESIGN", "AUTOMOTIVE_DESIGN_CC2"];

/// An edition of AP242.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum Ap242Edition {
    /// Edition 1: `{ 1 0 10303 442 1 1 4 }`. What a written file declares unless asked otherwise.
    #[default]
    First,
    /// Edition 2: `{ 1 0 10303 442 3 1 4 }`.
    Second,
    /// Edition 3: `{ 1 0 10303 442 4 1 4 }`.
    Third,
    /// Edition 4: `{ 1 0 10303 442 7 1 4 }`, or `{ 1 0 10303 442 5 1 4 }` as some sources give it.
    Fourth,
}

impl Ap242Edition {
    /// The edition's number, 1 to 4.
    pub fn number(self) -> u8 {
        match self {
            Ap242Edition::First => 1,
            Ap242Edition::Second => 2,
            Ap242Edition::Third => 3,
            Ap242Edition::Fourth => 4,
        }
    }

    /// The year ISO published the edition of ISO 10303-242, which a written file states as its
    /// application protocol's year.
    pub fn year(self) -> i64 {
        match self {
            Ap242Edition::First => 2014,
            Ap242Edition::Second => 2020,
            Ap242Edition::Third => 2022,
            Ap242Edition::Fourth => 2025,
        }
    }

    /// The `FILE_SCHEMA` name a written file declares the edition with. Edition 4 is written as
    /// `442 7 1 4`, the identifier MBx-IF's table gives and NIST's STEP File Analyzer asks for;
    /// `442 5 1 4` is only read.
    pub fn schema(self) -> String {
        let version = match self {
            Ap242Edition::First => 1,
            Ap242Edition::Second => 3,
            Ap242Edition::Third => 4,
            Ap242Edition::Fourth => 7,
        };
        format!("{AP242} {{ 1 0 10303 442 {version} 1 4 }}")
    }
}

/// The application protocol a file declares.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Protocol {
    /// AP203, configuration controlled design.
    Ap203,
    /// AP214, automotive design.
    Ap214,
    /// AP242, managed model-based 3D engineering: the edition, when the file gives one that is known.
    Ap242(Option<Ap242Edition>),
    /// No schema, or none of the above.
    Unknown,
}

impl fmt::Display for Protocol {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Protocol::Ap203 => f.write_str("AP203"),
            Protocol::Ap214 => f.write_str("AP214"),
            Protocol::Ap242(Some(edition)) => write!(f, "AP242 edition {}", edition.number()),
            Protocol::Ap242(None) => f.write_str("AP242"),
            Protocol::Unknown => f.write_str("an unknown protocol"),
        }
    }
}

/// What a file's `FILE_SCHEMA` declares, and what a reader should be told about it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Declared {
    /// The protocol of the first name that is a known one.
    pub protocol: Protocol,
    /// Why the protocol is not fully known, when it isn't: the file is read anyway.
    pub warning: Option<String>,
}

/// The protocol the `FILE_SCHEMA` names `schemas` declare ([`p21::Exchange::schemas`]): the first of
/// the first [`MAX_SCHEMAS`] names that is AP203, AP214 or AP242, compared without case. An AP242
/// edition comes from the identifier after the name.
///
/// [`p21::Exchange::schemas`]: super::p21::Exchange::schemas
pub fn declared(schemas: &[String]) -> Declared {
    let known = schemas.iter().take(MAX_SCHEMAS).find_map(|schema| {
        let (name, identifier) = split(schema);
        let named = |names: &[&str]| names.iter().any(|n| n.eq_ignore_ascii_case(name));
        if name.eq_ignore_ascii_case(AP242) {
            Some(match identifier {
                None => warned(
                    Protocol::Ap242(None),
                    "the file declares AP242 without its edition; it is read as AP242".into(),
                ),
                Some((id, closed)) => match edition(id).filter(|_| closed) {
                    Some(edition) => known(Protocol::Ap242(Some(edition))),
                    None => warned(
                        Protocol::Ap242(None),
                        format!(
                            "the file declares AP242 with the identifier {{ {} }}, which names no edition known here; it is read as AP242",
                            shown(id)
                        ),
                    ),
                },
            })
        } else if named(&AP203) {
            Some(known(Protocol::Ap203))
        } else if named(&AP214) {
            Some(known(Protocol::Ap214))
        } else {
            None
        }
    });
    known.unwrap_or_else(|| {
        let warning = match schemas.first().map(|s| s.trim()).filter(|s| !s.is_empty()) {
            Some(first) => format!(
                "the file's schema {} is not AP203, AP214 or AP242; it is read as far as it goes",
                shown(first)
            ),
            None => "the file declares no schema; it is read as far as it goes".into(),
        };
        warned(Protocol::Unknown, warning)
    })
}

fn known(protocol: Protocol) -> Declared {
    Declared {
        protocol,
        warning: None,
    }
}

fn warned(protocol: Protocol, warning: String) -> Declared {
    Declared {
        protocol,
        warning: Some(warning),
    }
}

/// A schema's name and its identifier, both trimmed: the text inside the braces, and whether its
/// `}` closes it. An identifier that isn't closed names no edition, but is shown in the warning.
fn split(schema: &str) -> (&str, Option<(&str, bool)>) {
    match schema.split_once('{') {
        Some((name, rest)) => {
            let identifier = match rest.split_once('}') {
                Some((inside, _)) => (inside.trim(), true),
                None => (rest.trim(), false),
            };
            (name.trim(), Some(identifier))
        }
        None => (schema.trim(), None),
    }
}

/// The AP242 edition an identifier's arcs name, if it names one.
fn edition(identifier: &str) -> Option<Ap242Edition> {
    let arcs: Option<Vec<u32>> = identifier
        .split_ascii_whitespace()
        .take(MAX_ARCS + 1)
        .map(|arc| arc.parse().ok())
        .collect();
    match arcs?.as_slice() {
        [1, 0, 10303, 442, 1, 1, 4] => Some(Ap242Edition::First),
        [1, 0, 10303, 442, 3, 1, 4] => Some(Ap242Edition::Second),
        [1, 0, 10303, 442, 4, 1, 4] => Some(Ap242Edition::Third),
        [1, 0, 10303, 442, 7 | 5, 1, 4] => Some(Ap242Edition::Fourth),
        _ => None,
    }
}

/// `text` as a warning repeats it: at most [`MAX_SHOWN`] characters, then `…`.
fn shown(text: &str) -> String {
    let mut chars = text.chars();
    let mut out: String = chars.by_ref().take(MAX_SHOWN).collect();
    if chars.next().is_some() {
        out.push('…');
    }
    out
}

#[cfg(test)]
#[path = "protocol_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
