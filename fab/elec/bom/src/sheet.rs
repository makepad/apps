use fab_elec_cam::bom_export::{build_rows_with_paths, BomField, BomFormat, BomView, FilterScope, ResolvedBomOptions, SymbolScope};
use fab_elec_cam::tables::{bom_from_board, bom_from_circuit};
use fab_elec_circuit::{Circuit, Component};
use fab_elec_core::{BoardId, CompId};
use fab_elec_design::Design;
use std::collections::{BTreeMap, BTreeSet};

pub struct SheetView {
    pub cam: BomView,
    pub placed_only: bool,
    /// Resolved member paths for a single part or an explicitly selected line.
    pub only: Option<BTreeSet<String>>,
}

impl Default for SheetView {
    fn default() -> Self {
        let columns = [
            ("Reference", "Refs", false), ("${QUANTITY}", "Qty", false),
            ("Value", "Value", true), ("Footprint", "Footprint", true), ("mpn", "MPN", true),
            ("supplier", "Supplier", false), ("supplier_part", "Supplier part", true),
            ("Description", "Description", false), ("${DNP}", "DNP", true),
        ];
        Self {
            cam: BomView {
                fields: columns.into_iter().map(|(name, label, group_by)| BomField {
                    name: name.into(), label: label.into(), group_by, show: true,
                }).collect(),
                sort_field: "Reference".into(), filter_scope: FilterScope::Visible, ..BomView::default()
            },
            only: None, placed_only: false,
        }
    }
}

impl SheetView {
    pub fn options(&self) -> ResolvedBomOptions {
        ResolvedBomOptions {
            view: self.cam.clone(), symbol_scope: SymbolScope::Project,
            format: BomFormat { ref_delimiter: ", ".into(), ..BomFormat::default() },
        }
    }
}

#[derive(Debug)]
pub struct BomSheet {
    pub header: Vec<String>,
    pub rows: Vec<BomRow>,
}

#[derive(Debug)]
pub struct BomRow {
    pub cells: Vec<String>,
    pub refs: Vec<String>,
    pub paths: Vec<String>,
    /// Mechanical footprints may have no corresponding circuit component.
    pub comps: Vec<CompId>,
    pub qty: usize,
    pub dnp: bool,
    /// Membership frozen at read time, including the unit and each member path.
    pub key: String,
    pub checks: BTreeSet<&'static str>,
    pub fields: BTreeMap<String, BTreeSet<String>>,
    /// Keys supplied by the part library on at least one member of this row.
    pub inherited: BTreeSet<String>,
}

pub fn component<'a>(circuit: &'a Circuit, selector: &str) -> Result<&'a Component, String> {
    let path = selector.strip_prefix("path:");
    let mut found = circuit.comps.iter().filter(|c| match path {
        Some(path) => c.path == path,
        None => c.path == selector || c.refdes == selector,
    });
    let first = found.next().ok_or_else(|| format!("no component named {selector}"))?;
    if let Some(second) = found.next() {
        let paths = [first, second].into_iter().chain(found)
            .map(|c| format!("path:{}", c.path)).collect::<Vec<_>>().join(", ");
        return Err(format!("{selector} matches several components: {paths}"));
    }
    Ok(first)
}

pub fn sheet(design: &Design, unit: BoardId, view: &SheetView) -> Result<BomSheet, String> {
    let unit = design.unit(unit).ok_or("the unit no longer exists")?;
    let board = unit.board.as_deref();
    let mut doc = if view.placed_only {
        bom_from_board(board.ok_or("the unit has no board")?, &unit.circuit)
    } else {
        bom_from_circuit(&unit.circuit, board)
    };
    if let Some(paths) = &view.only {
        doc.items.retain(|i| paths.contains(&i.symbol_id));
    }
    let items: BTreeMap<_, _> = doc.items.iter().map(|i| (i.symbol_id.as_str(), i)).collect();
    let components: BTreeMap<_, _> = unit.circuit.comps.iter().map(|c| (c.path.as_str(), c)).collect();
    let placed: BTreeSet<_> = board.into_iter().flat_map(|b| &b.placed).map(|p| p.path.as_str()).collect();
    let header = view.cam.fields.iter().filter(|f| f.show).map(|f| f.label.clone()).collect();
    let rows = build_rows_with_paths(&doc, &view.options(), "").into_iter().map(|built| {
        let mut checks = BTreeSet::new();
        let mut fields = BTreeMap::<String, BTreeSet<String>>::new();
        let mut comps = Vec::new();
        let mut inherited = BTreeSet::new();
        let mut dnp = true;
        for path in &built.paths {
            let item = items[path.as_str()];
            dnp &= item.attributes.dnp;
            for (field, check) in [("mpn", "no MPN"), ("supplier_part", "no supplier part")] {
                if item.fields.get(field).is_none_or(|v| v.trim().is_empty()) { checks.insert(check); }
            }
            if item.footprint.trim().is_empty() { checks.insert("no footprint"); }
            if placed.contains(path.as_str()) {
                if item.attributes.dnp { checks.insert("placed but DNP"); }
            } else if board.is_some() {
                checks.insert("in circuit but not placed");
            }
            for (key, value) in &item.fields {
                fields.entry(key.clone()).or_default().insert(value.clone());
            }
            if let Some(c) = components.get(path.as_str()) {
                comps.push(c.id);
                inherited.extend(c.part.fields.0.iter().filter(|(k, _)| c.fields.get(k).is_none()).map(|(k, _)| k.clone()));
            }
        }
        let identity = std::iter::once(&unit.name).chain(&built.paths)
            .map(|v| makepad_strict_json::s(v.as_str())).collect();
        let key = format!("line:{}", makepad_strict_json::Value::Arr(identity).to_json());
        BomRow { cells: built.row.cells, refs: built.row.refs, qty: built.paths.len(), paths: built.paths,
            comps, dnp, key, checks, fields, inherited }
    }).collect();
    Ok(BomSheet { header, rows })
}

/// Decode only explicit paths from a line key. An edit must resolve every one on the current design.
pub fn line_members(key: &str) -> Result<(String, Vec<String>), String> {
    let value = makepad_strict_json::parse(key.strip_prefix("line:").ok_or("expected a BOM line")?.as_bytes())?;
    let members = value.as_arr().ok_or("invalid BOM line")?;
    let (unit, paths) = members.split_first().ok_or("empty BOM line")?;
    if paths.is_empty() { return Err("empty BOM line".into()); }
    Ok((unit.as_str().ok_or("invalid unit")?.into(),
        paths.iter().map(|v| v.as_str().map(str::to_owned).ok_or("invalid member path")).collect::<Result<_, _>>()?))
}
