//! BOM reads use the committed design and the host's offline rate snapshot. A group edit
//! resolves every target before submitting one document transaction.
use crate::edit_actions::{arg, board_unit, check_tool, error, Args};
use crate::{Docs, Plan};
use fab_elec_bom::{estimate_board, sheet, BoardFacts, Figure, Rates, Run, SheetView};
use fab_elec_circuit::CircuitOp;
use fab_elec_core::Diag;
use fab_elec_design::action::{ActionDef, FieldDef, FieldKind, Risk};
use fab_elec_design::{Design, DesignOp, Resolved};
use makepad_widgets_core::makepad_script::syntax::write::quote;
use std::{collections::{BTreeMap, BTreeSet}, fmt::Write};

const fn text(name: &'static str, required: bool, help: &'static str) -> FieldDef {
    FieldDef { name, kind: FieldKind::Text, required, default: "", help }
}
const UNIT: FieldDef = text("unit", false, "Board unit name. May be omitted for a single-board design.");
const BOM_READ: ActionDef = ActionDef {
    name: "elec.bom.read", label: "Read bill of materials", group: "BOM",
    help: "List the board's parts, sourcing fields, library inheritance and missing data. A line ID addresses exactly its member paths.",
    fields: &[UNIT, FieldDef { name: "group", kind: FieldKind::Bool, required: false, default: "true", help: "Group like parts." },
        text("filter", false, "Find text in the visible columns."), text("only", false, "One line ID, reference or path; path: forces an exact path."),
        FieldDef { name: "after", kind: FieldKind::Int { min: 0, max: i64::MAX }, required: false, default: "0", help: "Pass the previous page's next." }],
    returns: "total: int\nnext: int  cursor when another page exists\nlines: [{..}]
  line: text
  refs: [text]
  paths: [text]
  qty: int
  value: text
  footprint: text
  mpn: text
  supplier: text
  supplier_part: text
  description: text
  dnp: bool
  fields: {..}
  inherited: [text]
  alts: {..}
  checks: [text]",
    inputs: &[], risk: Risk::Read, keys: "",
};
pub const FIELD_SET: ActionDef = ActionDef {
    name: "elec.bom.field.set", label: "Edit BOM field", group: "BOM",
    help: "Set a component field on every listed part in one undo step. Omit text to remove the override.",
    fields: &[UNIT, text("parts", true, "One line ID, or comma-separated component paths or unique refs."),
        text("key", true, "Field name, such as mpn, supplier, supplier_part or description."),
        text("text", false, "New component override; omit to inherit.")],
    returns: "seq: int\nlabel: text", inputs: &[], risk: Risk::Edit, keys: "",
};
pub const COST_READ: ActionDef = ActionDef {
    name: "elec.cost.read", label: "Estimate board fabrication", group: "BOM",
    help: "Estimate board fabrication using a dated local rate profile. Each currency has its own subtotal.",
    fields: &[UNIT, FieldDef { name: "boards", kind: FieldKind::Int { min: 1, max: i64::MAX }, required: true, default: "", help: "Boards in the run." },
        text("profile", false, "The loaded rate profile's name."), FieldDef { name: "assembly", kind: FieldKind::Bool, required: false,
            default: "false", help: "Only board fabrication is currently estimated." }],
    returns: "header: text\ncoverage: text\nselected: {..}
  boards: int
  setup: {..}
  each: {..}
  surcharges: [{..}]
  totals: [{..}]
  per_board: [{..}]
  unavailable: text  reason when the profile cannot estimate this board\ncomparisons: [{..}]  amounts in currency millionths with source and date",
    inputs: &[], risk: Risk::Read, keys: "",
};
pub static ACTIONS: &[ActionDef] = &[BOM_READ, FIELD_SET, COST_READ];
const PAGE: usize = 20;

fn words<'a>(values: impl IntoIterator<Item = &'a str>) -> String {
    format!("[{}]", values.into_iter().map(quote).collect::<Vec<_>>().join(" "))
}

pub fn bom_read(design: &Design, args: &Args) -> Result<String, Diag> {
    BOM_READ.check_args(args)?;
    let (unit, line) = board_and_line(design, args, "only")?;
    let mut view = SheetView::default();
    view.cam.group_symbols = arg(args, "group").is_none_or(|v| v.trim() != "false");
    view.cam.filter_string = arg(args, "filter").unwrap_or("").into();
    if let Some(only) = arg(args, "only") {
        let paths = match line {
            Some(paths) => {
                let known: BTreeSet<_> = unit.circuit.comps.iter().map(|c| c.path.as_str()).collect();
                if let Some(path) = paths.iter().find(|p| !known.contains(p.as_str())) {
                    return Err(error("only", format!("no component at {path}")));
                }
                paths
            }
            None => vec![sheet::component(&unit.circuit, only.trim()).map_err(|e| error("only", e))?.path.clone()],
        };
        view.only = Some(paths.into_iter().collect());
    }
    let sheet = sheet(design, unit.id, &view).map_err(|e| error("unit", e))?;
    let after = arg(args, "after").unwrap_or("0").trim().replace('_', "").parse::<u64>().map_err(|e| error("after", e))?;
    let total = sheet.rows.len();
    let start = usize::try_from(after).unwrap_or(usize::MAX).min(total);
    let end = start.saturating_add(PAGE).min(total);
    let mut out = format!("{{total: {total}");
    if end < total { write!(out, " next: {end}").unwrap(); }
    out.push_str(" lines: [");
    for row in &sheet.rows[start..end] {
        write!(out, "{{line: {} refs: {} paths: {} qty: {} dnp: {}", quote(&row.key),
            words(row.refs.iter().map(String::as_str)), words(row.paths.iter().map(String::as_str)), row.qty, row.dnp).unwrap();
        for (name, column) in [("value", "Value"), ("footprint", "Footprint"), ("mpn", "MPN"),
            ("supplier", "Supplier"), ("supplier_part", "Supplier part"), ("description", "Description")] {
            let index = sheet.header.iter().position(|v| v == column).expect("default BOM column");
            write!(out, " {name}: {}", quote(&row.cells[index])).unwrap();
        }
        for (name, alternatives) in [("fields", false), ("alts", true)] {
            write!(out, " {name}: {{").unwrap();
            for (key, values) in row.fields.iter().filter(|(key, _)| !alternatives || key.starts_with("alt.")) {
                write!(out, "{}: {} ", quote(key), words(values.iter().map(String::as_str))).unwrap();
            }
            out.push('}');
        }
        write!(out, " inherited: {} checks: {}}} ", words(row.inherited.iter().map(String::as_str)), words(row.checks.iter().copied())).unwrap();
    }
    out.push_str("]}");
    Ok(out)
}

fn board_and_line<'a>(design: &'a Design, args: &Args, field: &str)
    -> Result<(&'a fab_elec_design::Unit, Option<Vec<String>>), Diag> {
    let line = arg(args, field).map(str::trim).filter(|s| s.starts_with("line:"))
        .map(sheet::line_members).transpose().map_err(|e| error(field, e))?;
    let named = arg(args, "unit");
    if line.as_ref().is_some_and(|(u, _)| named.is_some_and(|name| name != u)) {
        return Err(error("unit", "the line belongs to a different board"));
    }
    let unit = board_unit(design, "unit", named.or_else(|| line.as_ref().map(|(u, _)| u.as_str())))?;
    Ok((unit, line.map(|(_, paths)| paths)))
}

pub fn field_set(design: &Design, _docs: Option<&Docs>, tool: &str, args: &Args) -> Result<Plan, Diag> {
    check_tool(tool, &FIELD_SET, args)?;
    let parts = arg(args, "parts").unwrap().trim();
    let key = arg(args, "key").unwrap().trim();
    if key.is_empty() || !key.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') ||
        ["value", "footprint", "refs", "reference", "qty", "quantity", "dnp"].iter().any(|s| key.eq_ignore_ascii_case(s)) {
        return Err(error("key", "choose an editable text field such as mpn, supplier or supplier_part"));
    }
    let (unit, line) = board_and_line(design, args, "parts")?;
    let targets = if let Some(paths) = line {
        let by_path: BTreeMap<_, _> = unit.circuit.comps.iter().map(|c| (c.path.as_str(), c)).collect();
        paths.iter().map(|p| by_path.get(p.as_str()).copied().ok_or_else(|| error("parts", format!("no circuit component at {p}"))))
            .collect::<Result<Vec<_>, _>>()?
    } else {
        parts.split(',').map(|p| sheet::component(&unit.circuit, p.trim()).map_err(|e| error("parts", e))).collect::<Result<Vec<_>, _>>()?
    };
    let text = arg(args, "text");
    let mut seen = BTreeSet::new();
    let mut refs = Vec::new();
    let mut ops = Vec::new();
    for c in targets {
        if !seen.insert(c.id) { continue; }
        // CAM reads Description before description. Override the actual inherited spelling.
        let field = if key.eq_ignore_ascii_case("description") {
            if c.fields.get("Description").or(c.part.fields.get("Description")).is_some() { "Description" } else { "description" }
        } else { key };
        if c.fields.get(field) == text { continue; }
        ops.push(DesignOp::Circuit { unit: unit.id, op: CircuitOp::SetField { comp: c.id, key: field.into(), text: text.map(str::to_owned) } });
        refs.push(c.refdes.as_str());
    }
    if ops.is_empty() { return Err(error("text", "the selected components already have that field state")); }
    let mut label = format!("{} {key} of {}", if text.is_some() { "Set" } else { "Clear" }, refs[..refs.len().min(2)].join(", "));
    if refs.len() > 2 { write!(label, " (+{})", refs.len() - 2).unwrap(); }
    Ok(Plan::Edit(Resolved { ops, place: vec![], label }))
}

fn figure(f: &Figure) -> String {
    format!("{{micros: {} currency: {} source: {} date: {}}}", f.micros, quote(&f.currency), quote(&f.source), quote(&f.date))
}
fn run(boards: i64, result: &Result<Run, String>) -> String {
    match result {
        Err(why) => format!("{{boards: {boards} unavailable: {}}}", quote(why)),
        Ok(r) => {
            let list = |v: &[Figure]| v.iter().map(figure).collect::<Vec<_>>().join(" ");
            let surcharges = r.surcharges.iter().map(|(n, v)| format!("{{name: {} fee: {}}}", quote(n), figure(v))).collect::<Vec<_>>().join(" ");
            format!("{{boards: {boards} setup: {} each: {} surcharges: [{surcharges}] totals: [{}] per_board: [{}]}}",
                figure(&r.setup), figure(&r.each), list(&r.totals), list(&r.per_board))
        }
    }
}

pub fn cost_read(design: &Design, rates: &Rates, args: &Args) -> Result<String, Diag> {
    COST_READ.check_args(args)?;
    let unit = board_unit(design, "unit", arg(args, "unit"))?;
    if arg(args, "profile").is_some_and(|p| p != rates.name) { return Err(error("profile", format!("loaded profile is {}", rates.name))); }
    let boards = arg(args, "boards").unwrap().trim().replace('_', "").parse().map_err(|e| error("boards", e))?;
    let facts = BoardFacts::from_board(unit.board.as_ref().unwrap());
    let est = estimate_board(&facts, rates, boards);
    Ok(format!("{{header: {} coverage: {} selected: {} comparisons: [{}]}}", quote(est.header), quote(est.excludes),
        run(boards, &est.selected), est.comparisons.iter().map(|(q, r)| run(*q, r)).collect::<Vec<_>>().join(" ")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Cmd, Engine, Mailbox, Ticket};
    use fab_elec_board::Factories;
    use fab_elec_design::By;
    use std::sync::Arc;

    #[test]
    fn ledctl_read_group_commit_undo_and_cost() {
        let docs = fab_elec_fixtures::docs("ledctl").unwrap();
        let (design, docs) = Docs::from_evaluated(docs, fab_elec_fixtures::ledctl_eval());
        let args = |pairs: &[(&str, &str)]| pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect::<Vec<_>>();
        let unit = &design.units[0];
        let sheet = sheet(&design, unit.id, &SheetView::default()).unwrap();
        let group = sheet.rows.iter().find(|r| r.paths.iter().any(|p| p == "reg.c_in")).unwrap();
        assert!(group.paths.iter().any(|p| p == "reg.c_out"));
        let one_group = bom_read(&design, &args(&[("only", &group.key)])).unwrap();
        assert!(one_group.starts_with("{total: 1 ") && one_group.contains(&quote(&group.key)));
        let grouped = bom_read(&design, &[]).unwrap();
        assert!(grouped.contains(&quote(&group.key)) && grouped.contains("no MPN"), "{grouped}");
        let first = bom_read(&design, &args(&[("group", "false")])).unwrap();
        let second = bom_read(&design, &args(&[("group", "false"), ("after", &PAGE.to_string())])).unwrap();
        let total = sheet.rows.iter().map(|r| r.qty).sum::<usize>();
        assert!(first.contains(&format!("total: {total} next: {PAGE}")));
        assert_eq!((first.matches("{line:").count(), second.matches("{line:").count()), (PAGE, total - PAGE));
        assert!(!second.contains(" next:"));
        let mut duplicate = design.clone();
        let circuit = Arc::make_mut(&mut duplicate.units[0].circuit);
        for path in ["reg.c_in", "reg.c_out"] {
            let id = circuit.comp(path).unwrap().id;
            circuit.comps[id.ix()].refdes = "Cap.Pair".into();
        }
        let read = bom_read(&duplicate, &args(&[("only", "Cap.Pair")])).unwrap_err();
        let edit = field_set(&duplicate, None, FIELD_SET.name, &args(&[("parts", "Cap.Pair"), ("key", "mpn")])).unwrap_err();
        for failure in [read, edit] {
            assert!(failure.message.contains("path:reg.c_in") && failure.message.contains("path:reg.c_out"), "{failure:?}");
        }
        assert!(bom_read(&duplicate, &args(&[("only", "path:reg.c_in")])).unwrap().contains("qty: 1"));
        let estimate = cost_read(&design, &Rates::example(), &args(&[("boards", "10")])).unwrap();
        let figures = estimate.matches("micros:").count();
        assert!(figures >= 5 && estimate.contains("Estimate, not a quote"));
        assert_eq!(estimate.matches("source: \"example, edit me\" date: \"2026-11-24\"").count(), figures);
        let circuit = unit.circuit.clone();
        let mut engine = Engine::new(design, Arc::new(Factories::new()), Arc::default(), Arc::default(), "BOM".into())
            .with_docs(docs).with_resolver(FIELD_SET.name, field_set);
        let mailbox = Mailbox::default();
        let apply = |engine: &mut Engine, cmd| {
            mailbox.push(cmd);
            let mut step = engine.step(mailbox.take(), &mut |_| {});
            loop {
                assert!(step.rejected.is_empty(), "{:?}", step.rejected);
                if step.evals.is_empty() { break; }
                for job in step.evals { mailbox.result(job.run()); }
                step = engine.step(mailbox.take(), &mut |_| {});
            }
        };
        apply(&mut engine, Cmd::Invoke { tool: FIELD_SET.name.into(), args: args(&[("parts", &group.key), ("key", "mpn"), ("text", "DEMO")]),
            by: By::Person, preview: false, ticket: Ticket(1) });
        assert_eq!(engine.log().entries.len(), 1);
        assert!(engine.log().entries[0].label.starts_with("Set mpn of "));
        for c in &group.comps {
            assert_eq!(engine.design().units[0].circuit.comps[c.ix()].fields.get("mpn"), Some("DEMO"));
        }
        apply(&mut engine, Cmd::Undo);
        assert_eq!(engine.design().units[0].circuit, circuit, "one undo restores every component override");
    }
}
