use super::*;
use fab_elec_cam::{bom_export::build_table, profile::ResolvedProfile, tables::{bom_from_circuit, fill_generic_tables, PlacementRules}};
use fab_elec_circuit::CircuitOp;
use fab_elec_design::DesignOp;
use fab_elec_lang::{evaluate, splice, std_libs, Sources};

#[test]
fn ledctl_sheet_identity_and_fabrication() {
    let mut sources = Sources::new();
    for doc in fab_elec_fixtures::docs("ledctl").unwrap().docs() {
        let text = doc.text.replace("volts: 10V}", "volts: 10V ref: \"Cap.Pair\"}");
        sources.add(&doc.name, text).unwrap();
    }
    let libs = std_libs();
    let evaluated = evaluate(&sources, &libs).unwrap();
    let design = evaluated.design;
    let unit = &design.units[0];
    let id = unit.id;
    let view = SheetView::default();
    let sheet = sheet(&design, id, &view).unwrap();
    let table = build_table(&bom_from_circuit(&unit.circuit, unit.board.as_deref()), &view.options(), "");
    assert_eq!(sheet.header, table.header);
    assert_eq!(sheet.rows.len(), table.rows.len());
    for (row, cam) in sheet.rows.iter().zip(table.rows) {
        assert_eq!((&row.cells, &row.refs), (&cam.cells, &cam.refs));
        let refs: Vec<_> = row.comps.iter().map(|c| &unit.circuit.comps[c.ix()].refdes).collect();
        assert_eq!(refs, row.refs.iter().collect::<Vec<_>>(), "component identities match CAM membership");
    }
    assert!(sheet.rows.iter().any(|r| r.checks.contains("no MPN")));
    let facts = BoardFacts::from_board(unit.board.as_ref().unwrap());
    assert_eq!((facts.bounds.max.x - facts.bounds.min.x, facts.bounds.max.y - facts.bounds.min.y, facts.layers),
        (50_000_000, 30_000_000, 2));
    assert_eq!(facts.area2_nm2, 3000 * 1_000_000_000_000);
    let rates = Rates::example();
    assert_eq!(Rates::from_json(&rates.to_json()).unwrap(), rates);
    let estimate = estimate_board(&facts, &rates, 10);
    let run = estimate.selected.unwrap();
    assert_eq!(run.surcharges.iter().map(|(n, _)| n.as_str()).collect::<Vec<_>>(), ["Small drill"]);
    assert_eq!((run.totals[0].micros, run.per_board[0].micros), (23_000_000, 2_300_000));
    assert_eq!(estimate.comparisons.len(), 2);
    let mut mixed = rates.clone();
    mixed.setup.currency = "EUR".into();
    let amounts = estimate_board(&facts, &mixed, 10).selected.unwrap().totals;
    assert_eq!(amounts.iter().map(|v| (v.currency.as_str(), v.micros)).collect::<Vec<_>>(),
        [("EUR", 10_000_000), ("USD", 13_000_000)], "currencies are subtotalled separately");
    mixed.prices.clear();
    assert!(estimate_board(&facts, &mixed, 10).selected.is_err(), "no matching amount stays unavailable");

    let circuit = &design.units[0].circuit;
    let a = circuit.comp("reg.c_in").unwrap().id;
    let b = circuit.comp("reg.c_out").unwrap().id;
    assert_eq!(circuit.comps[a.ix()].refdes, circuit.comps[b.ix()].refdes);
    let reference = circuit.comps[a.ix()].refdes.clone();
    let (ap, bp) = (circuit.comps[a.ix()].path.clone(), circuit.comps[b.ix()].path.clone());
    let mut view = SheetView::default();
    view.cam.group_symbols = false;
    let duplicate = super::sheet(&design, id, &view).unwrap();
    let rows: Vec<_> = duplicate.rows.iter().filter(|r| r.refs == [reference.as_str()]).collect();
    assert_eq!(rows.len(), 2, "duplicate display refs survive grouping");
    assert_ne!(rows[0].key, rows[1].key);
    for row in rows {
        assert_eq!(row.paths, [design.units[0].circuit.comps[row.comps[0].ix()].path.as_str()]);
    }
    let mut profile = ResolvedProfile::jlc_2_layer("ledctl", "A");
    let board = unit.board.as_deref().unwrap();
    fill_generic_tables(&mut profile, board, circuit, &PlacementRules::jlc());
    let pair = profile.bom.rows.iter().find(|r| r.refs == [reference.as_str(), reference.as_str()]).unwrap();
    assert_eq!(pair.cells[1], format!("{reference},{reference}"), "factory CSV enumerates both physical parts");

    // The factory's legacy supplier field also separates the live sheet's order lines.
    let mut sourced = design.clone();
    let components = std::sync::Arc::make_mut(&mut sourced.units[0].circuit);
    components.comps[a.ix()].fields.0.push(("lcsc".into(), "C123".into()));
    fill_generic_tables(&mut profile, board, components, &PlacementRules::jlc());
    let fitted = super::sheet(&sourced, id, &SheetView::default()).unwrap();
    assert_eq!(fitted.rows.iter().filter(|r| r.refs == [reference.as_str()]).count(), 2);
    assert_eq!(fitted.rows.iter().map(|r| &r.refs).collect::<Vec<_>>(),
        profile.bom.rows.iter().map(|r| &r.refs).collect::<Vec<_>>(), "tab and factory agree on every group's membership");

    // A fitted part excluded from ordering still has a placement row.
    let components = std::sync::Arc::make_mut(&mut sourced.units[0].circuit);
    let header = components.comps.iter_mut().find(|c| c.refdes == "J1").unwrap();
    header.fields.0.push(("exclude_from_bom".into(), "true".into()));
    profile.files.retain(|file| file.kind == fab_elec_cam::profile::FileKind::Bom);
    fill_generic_tables(&mut profile, board, components, &PlacementRules::jlc());
    assert!(!profile.bom.rows.iter().flat_map(|r| &r.refs).any(|r| r == "J1"));
    assert!(profile.placement.rows.iter().any(|r| r.refdes == "J1"));
    let export = fab_elec_cam::export::export(board, components, &[], &profile).unwrap();
    assert!(export.validation.ok(), "excluded BOM member must validate: {:?}", export.validation.failures().collect::<Vec<_>>());

    let resolve = |selector| sheet::component(&design.units[0].circuit, selector).map(|c| c.id);
    let ambiguity = resolve(&reference).unwrap_err();
    assert!(ambiguity.contains(&ap) && ambiguity.contains(&bp), "{ambiguity}");
    let target = resolve(&bp).unwrap();
    let before = design.units[0].circuit.comps[a.ix()].fields.clone();
    let change = splice(&sources, &evaluated.map, &design, &[DesignOp::Circuit { unit: id, op: CircuitOp::SetField {
        comp: target, key: "mpn".into(), text: Some("sample".into()),
    }}]).unwrap();
    sources.apply(&change.edits).unwrap();
    let design = evaluate(&sources, &libs).unwrap().design;
    assert_eq!(design.units[0].circuit.comps[b.ix()].fields.get("mpn"), Some("sample"));
    assert_eq!(design.units[0].circuit.comps[a.ix()].fields, before);
}
