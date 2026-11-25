//! Board placement edits. The Board strip, keys and catalog share the plans in the view.
use crate::edit_actions::{arg, board_unit, check_tool, error, find_part, units, Args, PART_PLACE};
use crate::{legal_plan::{legal_plan, legalise_scope, PlacementEdit, LEGALISE}, Docs, Plan};
use fab_elec_core::{Angle, CompId, Diag};
use fab_elec_design::action::{ActionDef, FieldDef, FieldKind, Risk};
use fab_elec_design::{Design, Unit};
use fab_elec_view::board::plan::{self, Axis, Edge};

const PARTS: FieldDef = FieldDef {
    name: "parts", kind: FieldKind::Text, required: true, default: "",
    help: "Placed parts on one board, by reference or path, comma-separated (R1, mcu.boot_r).",
};
const UNIT: FieldDef = FieldDef {
    name: "unit", kind: FieldKind::Text, required: false, default: "",
    help: "The unit's name when references or paths match more than one unit.",
};

const ROTATE: ActionDef = ActionDef {
    name: "elec.part.rotate", label: "Rotate parts", group: "Board", risk: Risk::Edit, keys: "R",
    help: "Rotate one part about its anchor, or a group about its combined courtyard centre. Pad-anchored track ends follow their pads.",
    returns: PART_PLACE.returns, inputs: &[],
    fields: &[PARTS, FieldDef {
        name: "by", kind: FieldKind::Num { unit: "deg" }, required: false, default: "90",
        help: "Degrees counter-clockwise. Use a negative angle to turn clockwise.",
    }, LEGALISE, UNIT],
};

const FLIP: ActionDef = ActionDef {
    name: "elec.part.flip", label: "Flip parts", group: "Board", risk: Risk::Edit, keys: "B",
    help: "Switch board sides and mirror left-right about the part's anchor or the group's courtyard centre. Anchored ends follow pads on their layer. An SMD pad leaving that layer releases its end, which checks can report as Dangling.",
    returns: PART_PLACE.returns, inputs: &[], fields: &[PARTS, LEGALISE, UNIT],
};

const ALIGN: ActionDef = ActionDef {
    name: "elec.part.align", label: "Align parts", group: "Board", risk: Risk::Edit, keys: "",
    help: "Align two or more parts by their courtyard edges or centres. Pad-anchored track ends follow.",
    returns: PART_PLACE.returns, inputs: &[],
    fields: &[PARTS, FieldDef {
        name: "edge", kind: FieldKind::Choice(&["left", "right", "top", "bottom", "centre_x", "centre_y"]),
        required: true, default: "", help: "The edge or centre line of the selection to align to.",
    }, LEGALISE, UNIT],
};

const DISTRIBUTE: ActionDef = ActionDef {
    name: "elec.part.distribute", label: "Distribute parts", group: "Board", risk: Risk::Edit, keys: "",
    help: "Space three or more parts with equal courtyard gaps along an axis. The two outer parts stay in place and pad-anchored track ends follow the moved parts.",
    returns: PART_PLACE.returns, inputs: &[],
    fields: &[PARTS, FieldDef {
        name: "axis", kind: FieldKind::Choice(&["x", "y"]), required: true, default: "",
        help: "The board axis along which to space the parts.",
    }, LEGALISE, UNIT],
};

const PLACE: ActionDef = ActionDef {
    name: "elec.place", label: "Tidy parts", group: "Board", risk: Risk::Edit, keys: "",
    help: "Move illegally placed parts to the nearest legal spots. Locked parts stay fixed.",
    returns: PART_PLACE.returns, inputs: &[],
    fields: &[
        FieldDef { required: false, help: "Part references or paths, comma-separated. Empty selects every unlocked part on the board.", ..PARTS },
        FieldDef { name: "mode", kind: FieldKind::Choice(&["legalise"]), required: false, default: "legalise",
            help: "Legalise the current placement." },
        FieldDef { name: "pin", required: false, help: "Part references or paths to settle first, keeping their spots when legal.", ..PARTS },
        UNIT,
    ],
};

pub(crate) static ACTIONS: &[ActionDef] = &[ROTATE, FLIP, ALIGN, DISTRIBUTE, PLACE];

fn parts<'a>(design: &'a Design, tool: &str, action: &ActionDef, args: &Args) -> Result<(&'a Unit, Vec<CompId>), Diag> {
    check_tool(tool, action, args)?;
    let (board, parts) = named_parts(units(design, args)?, "parts", arg(args, "parts").expect("required field checked"))?;
    Ok((board.ok_or_else(|| error("parts", "name at least one part"))?, parts))
}

fn named_parts<'a>(scope: &'a [Unit], field: &str, text: &str) -> Result<(Option<&'a Unit>, Vec<CompId>), Diag> {
    let text = text.trim();
    let text = text.strip_prefix('[').and_then(|s| s.strip_suffix(']')).unwrap_or(text);
    let mut board: Option<&Unit> = None;
    let mut parts = Vec::new();
    for name in text.split(|c: char| c == ',' || c.is_whitespace()).map(|s| s.trim_matches('"')).filter(|s| !s.is_empty()) {
        let (unit, comp) = find_part(scope, field, name)?
            .ok_or_else(|| error(field, format_args!("no part {name}; elec.design.read lists them")))?;
        if board.is_some_and(|other| other.id != unit.id) {
            return Err(error(field, "select parts on one board"));
        }
        board = Some(unit);
        parts.push(comp.id);
    }
    Ok((board, parts))
}

pub(crate) fn place(design: &Design, _: Option<&Docs>, tool: &str, args: &Args) -> Result<Plan, Diag> {
    check_tool(tool, &PLACE, args)?;
    let (unit, ids) = named_parts(units(design, args)?, "parts", arg(args, "parts").unwrap_or(""))?;
    let unit = match unit {
        Some(unit) => unit,
        None => board_unit(design, "unit", arg(args, "unit"))?,
    };
    let (_, pin) = named_parts(std::slice::from_ref(unit), "pin", arg(args, "pin").unwrap_or(""))?;
    legalise_scope(unit, &ids, pin)
}

pub(crate) fn rotate(design: &Design, _: Option<&Docs>, tool: &str, args: &Args) -> Result<Plan, Diag> {
    let (unit, ids) = parts(design, tool, &ROTATE, args)?;
    let by = arg(args, "by").unwrap_or("90").trim();
    let degrees = by.strip_suffix("deg").or_else(|| by.strip_suffix('°')).unwrap_or(by).trim_end()
        .parse::<f64>().ok().filter(|n| n.is_finite()).ok_or_else(|| error("by", "expected an angle in degrees"))?;
    let edit = plan::rotate(design, unit.id, &ids, Angle::deg(degrees % 360.0)).map_err(|why| error("parts", why))?;
    legal_plan(unit, args, edit, PlacementEdit::Group(&ids))
}

pub(crate) fn flip(design: &Design, _: Option<&Docs>, tool: &str, args: &Args) -> Result<Plan, Diag> {
    let (unit, ids) = parts(design, tool, &FLIP, args)?;
    let edit = plan::flip(design, unit.id, &ids).map_err(|why| error("parts", why))?;
    legal_plan(unit, args, edit, PlacementEdit::Group(&ids))
}

pub(crate) fn align(design: &Design, _: Option<&Docs>, tool: &str, args: &Args) -> Result<Plan, Diag> {
    let (unit, ids) = parts(design, tool, &ALIGN, args)?;
    let edge = match arg(args, "edge").expect("required field checked").trim().trim_start_matches('@') {
        "left" => Edge::Left, "right" => Edge::Right, "top" => Edge::Top, "bottom" => Edge::Bottom,
        "centre_x" => Edge::CentreX, "centre_y" => Edge::CentreY,
        _ => unreachable!("choice checked"),
    };
    let edit = plan::align(design, unit.id, &ids, edge).map_err(|why| error("parts", why))?;
    legal_plan(unit, args, edit, PlacementEdit::Group(&ids))
}

pub(crate) fn distribute(design: &Design, _: Option<&Docs>, tool: &str, args: &Args) -> Result<Plan, Diag> {
    let (unit, ids) = parts(design, tool, &DISTRIBUTE, args)?;
    let axis = match arg(args, "axis").expect("required field checked").trim().trim_start_matches('@') {
        "x" => Axis::X, "y" => Axis::Y, _ => unreachable!("choice checked"),
    };
    let edit = plan::distribute(design, unit.id, &ids, axis).map_err(|why| error("parts", why))?;
    legal_plan(unit, args, edit, PlacementEdit::Group(&ids))
}
