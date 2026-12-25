//! The units of a representation context (ISO 10303-41 measures and units, ISO 10303-43
//! representation contexts): GLOBAL_UNIT_ASSIGNED_CONTEXT's length and plane angle units and
//! GLOBAL_UNCERTAINTY_ASSIGNED_CONTEXT's distance uncertainty. Missing or malformed units read
//! as millimetres and radians; nothing here fails.

use crate::p21::{Exchange, Param};
use crate::read::Units;
use std::collections::HashSet;

/// What a representation context says about its numbers.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Context {
    pub units: Units,
    /// The context's distance uncertainty in millimetres (the last applicable
    /// UNCERTAINTY_MEASURE_WITH_UNIT it lists), if any.
    pub uncertainty: Option<f64>,
}

fn si_prefix(p: Option<&Param>) -> f64 {
    match p.and_then(Param::as_enum) {
        Some("EXA") => 1e18,
        Some("PETA") => 1e15,
        Some("TERA") => 1e12,
        Some("GIGA") => 1e9,
        Some("MEGA") => 1e6,
        Some("KILO") => 1e3,
        Some("HECTO") => 1e2,
        Some("DECA") => 1e1,
        Some("DECI") => 1e-1,
        Some("CENTI") => 1e-2,
        Some("MILLI") => 1e-3,
        Some("MICRO") => 1e-6,
        Some("NANO") => 1e-9,
        Some("PICO") => 1e-12,
        Some("FEMTO") => 1e-15,
        Some("ATTO") => 1e-18,
        _ => 1.0,
    }
}

/// Whether `p` names an SI prefix STEP defines (the table [`si_prefix`] reads).
fn is_si_prefix(p: &Param) -> bool {
    matches!(
        p.as_enum(),
        Some(
            "EXA"
                | "PETA"
                | "TERA"
                | "GIGA"
                | "MEGA"
                | "KILO"
                | "HECTO"
                | "DECA"
                | "DECI"
                | "CENTI"
                | "MILLI"
                | "MICRO"
                | "NANO"
                | "PICO"
                | "FEMTO"
                | "ATTO"
        )
    )
}

/// What a unit measures.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnitKind {
    Length,
    Angle,
    Other,
}

/// A unit's kind and size: millimetres for lengths, radians for plane angles (1 for anything
/// else, or a unit that cannot be read).
pub fn unit_factor(ex: &Exchange, id: u64) -> Option<(UnitKind, f64)> {
    factor(ex, id, 0, false)
}

/// The millimetres in length unit `#id`, when its size can be read: an `SI_UNIT` of the metre with
/// its prefix, or a `CONVERSION_BASED_UNIT` of such a length. `None` for a unit that is not a
/// length, or one whose size is not stated (a `CONTEXT_DEPENDENT_UNIT`, an `SI_UNIT` that is not
/// the metre, such as a `LENGTH_UNIT` naming the radian, a conversion to either), which
/// [`unit_factor`] takes as 1 mm so that geometry still reads. A quantity that is not geometry,
/// such as a density, must not guess its size.
pub fn length_mm(ex: &Exchange, id: u64) -> Option<f64> {
    match factor(ex, id, 0, true)? {
        (UnitKind::Length, mm) => Some(mm),
        _ => None,
    }
}

/// [`unit_factor`]; `strict`: `None`, rather than 1, for a unit whose size is not stated, for an
/// `SI_UNIT` whose base is not its kind's (the metre for a length, the radian for an angle), and
/// for a conversion to a unit of another kind; and a conversion factor read from its measure
/// record wherever a complex factor lists it.
fn factor(ex: &Exchange, id: u64, depth: usize, strict: bool) -> Option<(UnitKind, f64)> {
    if depth > 4 {
        return None;
    }
    let e = ex.get(id)?;
    let kind = if e.has("LENGTH_UNIT") {
        UnitKind::Length
    } else if e.has("PLANE_ANGLE_UNIT") {
        UnitKind::Angle
    } else {
        UnitKind::Other
    };
    if let Some(si) = e.record("SI_UNIT") {
        let (of, base) = match si.get(1).and_then(Param::as_enum) {
            Some("METRE") => (UnitKind::Length, 1000.0),
            Some("RADIAN") => (UnitKind::Angle, 1.0),
            _ => return (!strict).then_some((kind, 1.0)),
        };
        // A length unit naming the radian (or an angle unit naming the metre) has no size a
        // quantity can trust; geometry still reads the base's size, as it always has.
        if strict && of != kind {
            return None;
        }
        return Some((kind, si_prefix(si.first()) * base));
    }
    if let Some(cb) = e.record("CONVERSION_BASED_UNIT") {
        let m = ex.get(cb.get(1)?.as_ref_id()?)?;
        // Strict: the factor's value and unit are its measure record's, as for a mass ([`grams`]),
        // whichever record a complex factor lists first. Geometry reads the first record, so a
        // complex factor that lists an empty record first is not read and the context keeps
        // 1 mm per unit, as it always has: reading it would change the size of existing imports.
        let mp = match m.records.iter().find(|r| strict && r.name.ends_with("MEASURE_WITH_UNIT") && r.params.len() >= 2) {
            Some(r) => &r.params[..],
            None => m.params(),
        };
        let v = mp.first()?.as_f64()?;
        let (of, f) = factor(ex, mp.get(1)?.as_ref_id()?, depth + 1, strict)?;
        if strict && of != kind {
            return None;
        }
        let x = v * f;
        return (x.is_finite() && x > 0.0).then_some((kind, x));
    }
    (!strict).then_some((kind, 1.0))
}

/// The grams in mass unit `#id` (ISO 10303-41 `mass_unit`): an `SI_UNIT` of the gram with its
/// prefix (a kilogram is 1000), or a `CONVERSION_BASED_UNIT` of a mass unit (a pound given as
/// 0.45359237 kg). The conversion factor's value and unit are read from its measure record (the
/// record named `...MEASURE_WITH_UNIT` that holds them), whichever record a complex factor lists
/// first. `None` for a unit that is not a mass, or one whose size cannot be read.
pub fn grams(ex: &Exchange, id: u64) -> Option<f64> {
    grams_at(ex, id, 0)
}

fn grams_at(ex: &Exchange, id: u64, depth: usize) -> Option<f64> {
    let e = ex.get(id).filter(|e| e.has("MASS_UNIT") && depth <= 4)?;
    if let Some(si) = e.record("SI_UNIT") {
        return (si.get(1).and_then(Param::as_enum) == Some("GRAM")).then(|| si_prefix(si.first()));
    }
    let cb = e.record("CONVERSION_BASED_UNIT")?;
    let factor = ex.get(cb.get(1)?.as_ref_id()?)?;
    let mp = &factor.records.iter().find(|r| r.name.ends_with("MEASURE_WITH_UNIT") && r.params.len() >= 2)?.params;
    let g = mp.first()?.as_f64()? * grams_at(ex, mp.get(1)?.as_ref_id()?, depth + 1)?;
    (g.is_finite() && g > 0.0).then_some(g)
}

/// The units and uncertainty of the representation context `id`.
pub fn context(ex: &Exchange, id: u64) -> Context {
    let mut c = Context::default();
    let Some(e) = ex.get(id) else { return c };
    if let Some(units) = e.record("GLOBAL_UNIT_ASSIGNED_CONTEXT").and_then(|r| r.first()).and_then(Param::as_list) {
        for uid in units.iter().filter_map(Param::as_ref_id) {
            match unit_factor(ex, uid) {
                Some((UnitKind::Length, f)) if f.is_finite() && f > 0.0 => c.units.len = f,
                Some((UnitKind::Angle, f)) if f.is_finite() && f > 0.0 => c.units.ang = f,
                _ => {}
            }
        }
    }
    if let Some(unc) = e.record("GLOBAL_UNCERTAINTY_ASSIGNED_CONTEXT").and_then(|r| r.first()).and_then(Param::as_list) {
        for uid in unc.iter().filter_map(Param::as_ref_id) {
            if let Some(m) = ex.get(uid)
                && let Some(v) = m.params().first().and_then(Param::as_f64)
            {
                let f = match m.params().get(1).and_then(Param::as_ref_id).and_then(|x| unit_factor(ex, x)) {
                    Some((UnitKind::Length, factor)) => factor,
                    // Other dimensions cannot describe a distance tolerance.
                    Some(_) => continue,
                    None => c.units.len,
                };
                c.uncertainty = Some(v * f).filter(|t| t.is_finite() && *t > 0.0);
            }
        }
    }
    c
}

/// What the file leaves unsaid or unreadable about the length unit of the representation context
/// `id`, in words that say what geometry is read as: `None` when the context names a length unit
/// whose size is stated (an `SI_UNIT` of the metre with a prefix STEP defines, or a conversion
/// based unit of such a length). [`context`] reads every other case as it always has (a missing
/// or unreadable unit as millimetres, an unknown prefix as none); this only says so.
pub fn length_unit_note(ex: &Exchange, id: u64) -> Option<String> {
    let c = context(ex, id);
    let Some(e) = ex.get(id) else { return Some(format!("it is missing, so lengths are read as {} mm per unit", c.units.len)) };
    let units: Vec<u64> = e
        .record("GLOBAL_UNIT_ASSIGNED_CONTEXT")
        .and_then(|r| r.first())
        .and_then(Param::as_list)
        .map(|l| l.iter().filter_map(Param::as_ref_id).collect())
        .unwrap_or_default();
    // The unit geometry takes: the last length unit the context lists.
    let Some(unit) = units.iter().rev().copied().find(|u| ex.get(*u).is_some_and(|e| e.has("LENGTH_UNIT"))) else {
        return Some(format!("it names no length unit, so lengths are read as {} mm per unit", c.units.len));
    };
    if let Some(prefix) = ex.get(unit).and_then(|e| e.record("SI_UNIT")).and_then(|si| si.first()).filter(|p| !matches!(p, Param::Null))
        && !is_si_prefix(prefix)
    {
        let shown = prefix.as_enum().map_or_else(|| "that is not a name".to_string(), |n| format!(".{n}."));
        return Some(format!(
            "length unit #{unit} has the SI prefix {shown}, which STEP does not define, so it is read as no prefix ({} mm per unit)",
            c.units.len
        ));
    }
    length_mm(ex, unit)
        .is_none()
        .then(|| format!("length unit #{unit} has no size this reader can read, so lengths are read as {} mm per unit", c.units.len))
}

/// Whether plane angle unit `#id` states its size: an `SI_UNIT` of the radian with no prefix or one
/// STEP defines, or a conversion based unit, readable by [`unit_factor`], of such a unit.
fn angle_stated(ex: &Exchange, id: u64, depth: usize) -> bool {
    let Some(e) = ex.get(id).filter(|_| depth <= 4) else {
        return false;
    };
    if let Some(si) = e.record("SI_UNIT") {
        return si.get(1).and_then(Param::as_enum) == Some("RADIAN") && si.first().is_none_or(|p| matches!(p, Param::Null) || is_si_prefix(p));
    }
    let base = e
        .record("CONVERSION_BASED_UNIT")
        .and_then(|cb| cb.get(1))
        .and_then(Param::as_ref_id)
        .and_then(|m| ex.get(m))
        .and_then(|m| m.params().get(1))
        .and_then(Param::as_ref_id);
    unit_factor(ex, id).is_some() && base.is_some_and(|b| angle_stated(ex, b, depth + 1))
}

/// As [`length_unit_note`], for the plane angle unit of the representation context `id`: `None`
/// when the context names one whose size is stated, and for a context that is missing (which
/// [`length_unit_note`] says). Only worth saying where an angle is read ([`reads_angle`]).
pub fn angle_unit_note(ex: &Exchange, id: u64) -> Option<String> {
    let e = ex.get(id)?;
    let ang = context(ex, id).units.ang;
    let read_as = if ang.to_bits() == 1f64.to_bits() { "radians".to_string() } else { format!("{ang} radians per unit") };
    // The last plane angle unit the context lists.
    let unit = e
        .record("GLOBAL_UNIT_ASSIGNED_CONTEXT")
        .and_then(|r| r.first())
        .and_then(Param::as_list)
        .and_then(|l| l.iter().rev().filter_map(Param::as_ref_id).find(|u| ex.get(*u).is_some_and(|e| e.has("PLANE_ANGLE_UNIT"))));
    match unit {
        None => Some(format!("it names no plane angle unit, so angles are read as {read_as}")),
        Some(u) if !angle_stated(ex, u, 0) => {
            Some(format!("plane angle unit #{u} has no size this reader can read, so angles are read as {read_as}"))
        }
        Some(_) => None,
    }
}

/// The curve an edge on geometry `id` is read on, as the topology reader takes it: the 3D curve
/// of a surface curve (never its pcurves), the basis of a trimmed curve (the edge's vertices
/// bound it, not its trims) and the parent of a curve replica.
fn edge_basis(ex: &Exchange, mut id: u64) -> Option<u64> {
    for _ in 0..32 {
        let e = ex.get(id)?;
        let wraps =
            matches!(e.name(), "SURFACE_CURVE" | "SEAM_CURVE" | "INTERSECTION_CURVE" | "BOUNDED_SURFACE_CURVE" | "TRIMMED_CURVE" | "CURVE_REPLICA");
        if e.is_complex() || !wraps {
            return Some(id);
        }
        id = e.params().get(1)?.as_ref_id()?;
    }
    None
}

/// Whether reading the representation items `items` reads a number as an angle: a cone's semi
/// angle, or the parameters that trim a circle or an ellipse where the curve is not an edge's (a
/// swept profile). An edge is followed to its 3D curve only, and a PCURVE not at all, as neither
/// its trims nor its pcurves are used. Nor are the bounds of a RECTANGULAR_TRIMMED_SURFACE, which
/// is read by its basis. A mapped item is not followed: its representation has its own context.
/// `seen` holds the entities already looked at, and is not looked at again.
pub fn reads_angle(ex: &Exchange, items: &[u64], seen: &mut HashSet<u64>) -> bool {
    fn refs(p: &Param, out: &mut Vec<u64>, depth: usize) {
        match p {
            Param::Ref(r) => out.push(*r),
            Param::List(v) | Param::Typed(_, v) if depth < 4 => v.iter().for_each(|x| refs(x, out, depth + 1)),
            _ => {}
        }
    }
    let named = |p: Option<&Param>, names: &[&str]| p.and_then(Param::as_ref_id).and_then(|id| ex.get(id)).is_some_and(|e| names.contains(&e.name()));
    // A swept profile's range is read where both trims give a parameter, whichever of
    // parameters and points the curve prefers.
    let parameter = |p: Option<&Param>| p.and_then(Param::as_list).is_some_and(|trim| trim.iter().any(|t| !matches!(t, Param::Ref(_))));
    let mut queue = items.to_vec();
    while let Some(id) = queue.pop() {
        if !seen.insert(id) {
            continue;
        }
        let Some(e) = ex.get(id) else { continue };
        let p = e.params();
        let angle = match e.name() {
            "MAPPED_ITEM" | "PCURVE" => continue,
            "EDGE_CURVE" => {
                queue.extend(p.get(3).and_then(Param::as_ref_id).and_then(|c| edge_basis(ex, c)));
                continue;
            }
            "CONICAL_SURFACE" => true,
            "TRIMMED_CURVE" => named(p.get(1), &["CIRCLE", "ELLIPSE"]) && parameter(p.get(2)) && parameter(p.get(3)),
            _ => false,
        };
        if angle {
            return true;
        }
        for p in e.records.iter().flat_map(|r| &r.params) {
            refs(p, &mut queue, 0);
        }
    }
    false
}

#[cfg(test)]
#[path = "units_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
