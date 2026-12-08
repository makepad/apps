//! In-memory checks of the thread oracle. The CSV parser reads sample strings, and the
//! comparator checks row order, keys and cell values. The generated tables also retain the
//! upstream row counts, with a matching tap drill row for each catalogue entry.

use super::common;

use crate::threads::oracle::{Cell, Row};
use crate::threads::Provenance;
use common::{compare, parse_csv, Comparison, Covered, Table};

/// Upstream's thread-family comparisons fix the number of records in each table and
/// require a unique key for every record. These properties also hold without CSV input.
#[test]
fn generated_thread_tables_cover_the_registered_rows() {
    use crate::threads::{
        acme, buttress, catalogue, hose, metric, pipe, sti, tap_drills, trapezoidal, unified, unj,
        whitworth,
    };
    use std::collections::HashSet;

    fn check_rows(name: &str, rows: Vec<Row>, expected: usize) {
        assert_eq!(rows.len(), expected, "{name} row count");
        let mut keys = HashSet::new();
        for row in &rows {
            assert!(keys.insert(&row.key), "{name} repeats {}", row.key);
        }
    }

    check_rows("acme", acme::oracle::limits_file_rows().unwrap(), 386);
    check_rows("buttress", buttress::oracle::limits_file_rows().unwrap(), 1428);
    check_rows("hose", hose::oracle::limits_file_rows().unwrap(), 36);
    check_rows("metric", metric::oracle::limits_file_rows().unwrap(), 9298);
    check_rows("pipe G", pipe::oracle::limits_g_rows().unwrap(), 72);
    check_rows("pipe R", pipe::oracle::limits_r_rows().unwrap(), 45);
    check_rows("pipe NPT", pipe::oracle::limits_npt_rows().unwrap(), 72);
    check_rows("pipe straight", pipe::oracle::limits_straight_rows().unwrap(), 93);
    check_rows("STI", sti::oracle::limits_file_rows().unwrap(), 104);
    check_rows("trapezoidal", trapezoidal::oracle::limits_file_rows().unwrap(), 520);
    check_rows("unified", unified::oracle::limits_file_rows().unwrap(), 2024);
    check_rows("UNJ", unj::oracle::limits_file_rows().unwrap(), 442);
    check_rows("Whitworth", whitworth::oracle::limits_file_rows().unwrap(), 328);
    check_rows("ISO tap drills", tap_drills::oracle::iso_file_rows().unwrap(), 198);
    check_rows("unified tap drills", tap_drills::oracle::unified_file_rows().unwrap(), 719);

    let catalogue = catalogue::oracle::catalogue_rows().unwrap();
    let drills = tap_drills::oracle::catalogue_rows().unwrap();
    let drill_keys: HashSet<_> = drills.iter().map(|row| &row.key).collect();
    for row in &catalogue {
        let Some(Cell::Text(item)) = row.get("item") else {
            panic!("missing item in {}", row.key);
        };
        let designation = catalogue::oracle::designation_of(row);
        assert_eq!(row.key, format!("{item}|{designation}"));
        assert!(drill_keys.contains(&row.key), "missing drill row for {}", row.key);
    }
    // The upstream comparison checks drills for 1844 rows and names the collected drills for 332.
    check_rows("catalogue", catalogue, 1844 + 332);
    check_rows("catalogue tap drills", drills, 1844 + 332);
}

#[test]
fn csv_reader_handles_quotes_and_the_byte_order_mark() {
    let text = "\u{feff}a,b,c\r\n1,\"x, y\",\"say \"\"hi\"\"\"\r\n2,\"two\nlines\",\r\n";
    let r = parse_csv(text).unwrap();
    assert_eq!(r.len(), 3);
    assert_eq!(r[0], vec!["a", "b", "c"]);
    assert_eq!(r[1], vec!["1", "x, y", "say \"hi\""]);
    assert_eq!(r[2], vec!["2", "two\nlines", ""]);
    assert!(parse_csv("a,\"b\n").is_err());
    assert!(parse_csv("a,b\"c\n").is_err());
    assert_eq!(parse_csv("x,y").unwrap(), vec![vec!["x", "y"]]);
}

/// A small file with every kind of cell: key, number, text, provenance, free text, an empty cell.
fn table() -> Table {
    let text = "key,size,name,limits_from,note,spare\n\
                a,0.25,one,the handbook's table,,\n\
                b,-0.0,two,the handbook's construction,see the text,\n\
                c,1.5,three,the handbook's table,,\n";
    let mut records = parse_csv(text).unwrap();
    let header = records.remove(0);
    Table {
        file: "memory/test.csv".to_string(),
        header,
        records,
    }
}

fn row(key: &str, size: f64, name: &str, from: Provenance, note: bool) -> Row {
    let mut r = Row::new(key);
    r.push("key", Cell::text(key));
    r.push("size", Cell::Number(size));
    r.push("name", Cell::text(name));
    r.push("limits_from", Cell::Provenance(from));
    r.push("note", Cell::Present(note));
    r.push("spare", Cell::Empty);
    r
}

fn rows() -> Vec<Row> {
    vec![
        row("a", 0.25, "one", Provenance::HandbookTable, false),
        row("b", -0.0, "two", Provenance::HandbookConstruction, true),
        row("c", 1.5, "three", Provenance::HandbookTable, false),
    ]
}

const HOW: Comparison<'static> = Comparison {
    selects: &|_, _| true,
    key_columns: &["key"],
    not_compared: &[],
    in_order: true,
};

#[test]
fn equal_rows_pass_and_are_counted() {
    assert_eq!(
        compare(&table(), &rows(), &HOW),
        Covered { rows: 3, cells: 18 }
    );
}

#[test]
#[should_panic(expected = "row a: column size: expected \"0.25\", produced 0.26")]
fn a_wrong_number_fails() {
    let mut r = rows();
    r[0] = row("a", 0.26, "one", Provenance::HandbookTable, false);
    compare(&table(), &r, &HOW);
}

#[test]
#[should_panic(expected = "row b: column size: expected \"-0.0\", produced 0.0")]
fn the_sign_of_a_zero_counts() {
    let mut r = rows();
    r[1] = row("b", 0.0, "two", Provenance::HandbookConstruction, true);
    compare(&table(), &r, &HOW);
}

#[test]
#[should_panic(expected = "row c: column name: expected \"three\", produced \"Three\"")]
fn a_wrong_text_fails() {
    let mut r = rows();
    r[2] = row("c", 1.5, "Three", Provenance::HandbookTable, false);
    compare(&table(), &r, &HOW);
}

#[test]
#[should_panic(
    expected = "row a: column limits_from: expected \"the handbook's table\", produced \"the handbook's construction\""
)]
fn a_wrong_provenance_fails() {
    let mut r = rows();
    r[0] = row("a", 0.25, "one", Provenance::HandbookConstruction, false);
    compare(&table(), &r, &HOW);
}

#[test]
#[should_panic(expected = "row b: column note: expected \"see the text\", produced (no text)")]
fn a_missing_note_fails() {
    let mut r = rows();
    r[1] = row("b", -0.0, "two", Provenance::HandbookConstruction, false);
    compare(&table(), &r, &HOW);
}

#[test]
#[should_panic(expected = "row a: column spare: expected (empty), produced 7.0")]
fn a_value_where_the_file_is_empty_fails() {
    let mut r = rows();
    r[0].cells.retain(|(c, _)| *c != "spare");
    r[0].push("spare", Cell::Number(7.0));
    compare(&table(), &r, &HOW);
}

#[test]
#[should_panic(expected = "row b: in the file, but not produced")]
fn a_missing_row_fails() {
    let mut r = rows();
    r.remove(1);
    compare(&table(), &r, &HOW);
}

#[test]
#[should_panic(expected = "row d: produced, but the file has no such row")]
fn an_extra_row_fails() {
    let mut r = rows();
    r.push(row("d", 2.0, "four", Provenance::HandbookTable, false));
    compare(&table(), &r, &HOW);
}

#[test]
#[should_panic(expected = "row a: produced twice")]
fn a_doubled_row_fails() {
    let mut r = rows();
    r.push(row("a", 0.25, "one", Provenance::HandbookTable, false));
    compare(&table(), &r, &HOW);
}

#[test]
#[should_panic(expected = "not in the file's order from position 1")]
fn rows_out_of_order_fail() {
    let mut r = rows();
    r.swap(0, 2);
    compare(&table(), &r, &HOW);
}

#[test]
fn rows_out_of_order_pass_when_order_is_not_asked() {
    let mut r = rows();
    r.swap(0, 2);
    let how = Comparison {
        in_order: false,
        ..HOW
    };
    assert_eq!(compare(&table(), &r, &how), Covered { rows: 3, cells: 18 });
}

#[test]
#[should_panic(expected = "column note is neither produced nor listed as not compared")]
fn a_column_neither_produced_nor_listed_fails() {
    let mut r = rows();
    for x in &mut r {
        x.cells.retain(|(c, _)| *c != "note");
    }
    compare(&table(), &r, &HOW);
}

#[test]
fn a_column_listed_with_a_reason_is_not_compared() {
    let mut r = rows();
    for x in &mut r {
        x.cells.retain(|(c, _)| *c != "note");
    }
    let how = Comparison {
        not_compared: &[("note", "free text")],
        ..HOW
    };
    assert_eq!(compare(&table(), &r, &how), Covered { rows: 3, cells: 15 });
}

#[test]
#[should_panic(expected = "column note is produced and also listed as not compared")]
fn a_column_produced_and_listed_fails() {
    let how = Comparison {
        not_compared: &[("note", "free text")],
        ..HOW
    };
    compare(&table(), &rows(), &how);
}

#[test]
#[should_panic(
    expected = "column nothing is listed as not compared (no reason) but the file has no such column"
)]
fn a_listed_column_the_file_lacks_fails() {
    let how = Comparison {
        not_compared: &[("nothing", "no reason")],
        ..HOW
    };
    compare(&table(), &rows(), &how);
}

#[test]
#[should_panic(expected = "produced column extra is not in the file")]
fn a_produced_column_the_file_lacks_fails() {
    let mut r = rows();
    r[0].push("extra", Cell::Number(1.0));
    compare(&table(), &r, &HOW);
}

#[test]
#[should_panic(expected = "key column id is not in the file")]
fn a_key_column_the_file_lacks_fails() {
    let how = Comparison {
        key_columns: &["id"],
        ..HOW
    };
    compare(&table(), &rows(), &how);
}

/// Every difference is reported, not only the first.
#[test]
fn every_difference_is_reported() {
    let mut r = rows();
    r[0] = row("a", 0.26, "One", Provenance::HandbookConstruction, true);
    r.remove(2);
    let message = std::panic::catch_unwind(|| compare(&table(), &r, &HOW))
        .err()
        .and_then(|e| e.downcast_ref::<String>().cloned())
        .unwrap();
    assert!(
        message.starts_with("6 differences in memory/test.csv"),
        "{message}"
    );
    for part in [
        "row a: column size",
        "row a: column name",
        "row a: column limits_from",
        "row a: column note",
        "row c: in the file, but not produced",
        "not in the file's order from position 3",
    ] {
        assert!(message.contains(part), "{part} missing from: {message}");
    }
}

/// A filter that selects nothing compares nothing, and the pinned counts of a family's test catch it; an empty
/// produced list fails for every selected record.
#[test]
#[should_panic(expected = "in the file, but not produced")]
fn producing_nothing_fails() {
    compare(&table(), &[], &HOW);
}








// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): S1, O1, patch 0017.
