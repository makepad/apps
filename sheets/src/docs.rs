//! The document source/sink boundary for native and bundled-demo builds.

use crate::sheet;
use crate::sheet::{Sheet, Workbook};

use crate::xlsx::WorkbookMeta;
use std::path::Path;

pub(crate) fn is_xlsx(key: &str) -> bool {
    Path::new(key)
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("xlsx"))
}

fn separator(key: &str) -> Result<char, String> {
    match Path::new(key).extension().and_then(|s| s.to_str()) {
        Some(s) if s.eq_ignore_ascii_case("csv") => Ok(','),
        Some(s) if s.eq_ignore_ascii_case("tsv") => Ok('\t'),
        _ => Err("Choose an .xlsx, .csv or .tsv file".into()),
    }
}

pub fn supported(key: &str) -> bool {
    is_xlsx(key) || separator(key).is_ok()
}

/// Only standalone MakepadOS has access to the guest desktop's mounted home.
/// A storage key is always relative to the module's own namespace.
pub(crate) fn resolve(name: &str, storage: bool, guest: bool) -> Result<String, String> {
    if name.is_empty() {
        return Err("Enter a file name".into());
    }
    if !supported(name) {
        return Err("Choose an .xlsx, .csv or .tsv file".into());
    }
    if storage {
        if name.contains(['\\', ':']) || name.split('/').any(|s| matches!(s, "" | "." | "..")) {
            return Err("Use a relative storage name".into());
        }
    } else if guest && Path::new(name).parent() == Some(Path::new("")) {
        return Ok(Path::new("/home").join("Documents").join(name).to_string_lossy().into_owned());
    }
    Ok(name.into())
}

fn read_text(key: &str, bytes: &[u8]) -> Result<Sheet, String> {
    let delimiter = separator(key)?;
    let name = Path::new(key).file_stem().and_then(|s| s.to_str()).unwrap_or("Imported");
    let text = std::str::from_utf8(bytes).map_err(|e| e.to_string())?;
    Ok(sheet::from_delimited(name, text.trim_start_matches('\u{feff}'), delimiter))
}

pub(crate) fn decode(key: &str, bytes: &[u8]) -> Result<Document, String> {
    if is_xlsx(key) {
        crate::xlsx::read_workbook_bytes(bytes)
            .map(|(book, meta)| Document::Workbook(book, meta))
            .map_err(|e| e.to_string())
    } else {
        read_text(key, bytes).map(Document::Sheet)
    }
}

pub(crate) fn encode(key: &str, book: &Workbook, meta: &WorkbookMeta) -> Result<Vec<u8>, String> {
    if is_xlsx(key) {
        crate::xlsx::write_workbook_bytes(book, meta).map_err(|e| e.to_string())
    } else {
        Ok(sheet::to_delimited(book.sheet(), separator(key)?).into_bytes())
    }
}

pub enum Document {
    Sheet(Sheet),
    Workbook(Workbook, WorkbookMeta),
}

#[derive(Default, Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Version {
    pub id: u64,
    pub revision: u64,
}

pub(crate) struct Target {
    pub version: Version,
    pub path: String,
}

pub(crate) struct Save {
    pub target: Target,
    pub book: Workbook,
    pub meta: WorkbookMeta,
}

impl Save {
    pub fn warning(&self, exists: bool) -> Option<String> {
        let path = &self.target.path;
        if !is_xlsx(path) {
            let name = &self.book.sheet().name;
            let action = if exists { "Replace" } else { "Export to" };
            return Some(format!("{action} {path}? Only values from {name} will be written. Formulas, formatting and other sheets need XLSX."));
        }
        if exists {
            return Some(format!("Replace {path}? Unsupported features such as charts, merges and validation may be lost."));
        }
        self.book.sheets.iter().all(|s| s.used_range().is_none())
            .then(|| format!("Save an empty workbook to {path}?"))
    }

    fn outcome(&self) -> SaveOutcome {
        let sheet = self.book.sheet();
        if !is_xlsx(&self.target.path) && (self.book.xlsx_imported || self.book.sheets.len() != 1
            || !sheet.col_widths.is_empty()
            || sheet.cells_iter().any(|(_, cell)| {
                cell.ast.is_some() || !cell.format.is_default() || cell.hyperlink.is_some()
            })) {
            SaveOutcome::Export
        } else {
            SaveOutcome::Document
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SaveOutcome {
    Document,
    Export,
}

/// A PDF export of the active sheet, rendered from its own snapshot.
pub(crate) struct Pdf {
    pub book: Workbook,
    pub options: crate::pdf::SheetPdfOptions,
    /// A file path, or a storage key when the view has storage.
    pub path: String,
    pub storage: bool,
}

/// One pending operation per view. A save owns its snapshot from the time
/// the person presses Save until encoding is complete, including any prompt.
pub(crate) enum Job {
    Open(Target),
    Decode(Target, Vec<u8>),
    Check(Box<Save>),
    Encode(Box<Save>),
    Write(Box<Save>),
    Pdf(Box<Pdf>),
}

pub(crate) enum Reply {
    Opened(Target, Document),
    Checked(Box<Save>, bool),
    Encoded(Target, SaveOutcome, Vec<u8>),
    Saved(Target, SaveOutcome),
    /// Rendered for the view to put in storage under this key.
    PdfRendered(String, Vec<u8>),
    PdfExported(String),
}

impl Job {
    pub fn run(self) -> Result<Reply, String> {
        match self {
            Self::Open(target) => {
                let doc = docs().load_document(&target.path)?;
                Ok(Reply::Opened(target, doc))
            }
            Self::Decode(target, bytes) => {
                let doc = decode(&target.path, &bytes)?;
                Ok(Reply::Opened(target, doc))
            }
            Self::Check(save) => {
                let exists = match std::fs::symlink_metadata(&save.target.path) {
                    Ok(_) => true,
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => false,
                    Err(e) => return Err(e.to_string()),
                };
                Ok(Reply::Checked(save, exists))
            }
            Self::Encode(save) => {
                let outcome = save.outcome();
                let bytes = encode(&save.target.path, &save.book, &save.meta)?;
                Ok(Reply::Encoded(save.target, outcome, bytes))
            }
            Self::Write(save) => {
                let outcome = save.outcome();
                docs().save_document(&save.target.path, &save.book, &save.meta)?;
                Ok(Reply::Saved(save.target, outcome))
            }
            Self::Pdf(pdf) => {
                let bytes = crate::pdf::export(pdf.book.sheet(), &pdf.options)?;
                if pdf.storage {
                    Ok(Reply::PdfRendered(pdf.path, bytes))
                } else {
                    write_atomic(Path::new(&pdf.path), &bytes)?;
                    Ok(Reply::PdfExported(pdf.path))
                }
            }
        }
    }
}

pub trait SheetDocs {
    fn initial(&self) -> Workbook;
    fn demos(&self) -> &[DemoDoc];
    fn load(&self, key: &str) -> Result<Sheet, String>;
    fn save(&self, key: &str, sheet: &Sheet) -> Result<(), String>;
    fn load_document(&self, key: &str) -> Result<Document, String> {
        self.load(key).map(Document::Sheet)
    }
    fn save_document(&self, key: &str, wb: &Workbook, _meta: &WorkbookMeta) -> Result<(), String> {
        self.save(key, wb.sheet())
    }
    fn can_save(&self) -> bool;
    /// Whether something already exists at `key`, so Save can ask before
    /// replacing a file that is not the sheet's own.
    fn exists(&self, key: &str) -> bool;
}

#[derive(Clone, Copy, Debug)]
pub struct DemoDoc {
    pub id: &'static str,
    pub title: &'static str,
}

#[cfg(any(feature = "demo", test))]
const DEMOS: [DemoDoc; 3] = [
    DemoDoc {
        id: "household-budget",
        title: "Household Budget",
    },
    DemoDoc {
        id: "project-plan",
        title: "Project Plan",
    },
    DemoDoc {
        id: "sales-table",
        title: "Sales Table",
    },
];

#[cfg(any(feature = "demo", test))]
pub struct BundledDocs;

#[cfg(any(feature = "demo", test))]
impl SheetDocs for BundledDocs {
    fn initial(&self) -> Workbook {
        let first = self.demos().first().expect("demo build needs a bundled sheet");
        let mut workbook = Workbook::default();
        workbook.sheets = vec![self.load(first.id).expect("first bundled sheet should load")];
        workbook
    }

    fn demos(&self) -> &[DemoDoc] {
        &DEMOS
    }

    fn load(&self, key: &str) -> Result<Sheet, String> {
        let (title, csv) = match key {
            "household-budget" => (
                "Household Budget",
                include_str!("../demos/household_budget.csv"),
            ),
            "project-plan" => ("Project Plan", include_str!("../demos/project_plan.csv")),
            "sales-table" => ("Sales Table", include_str!("../demos/sales_table.csv")),
            _ => return Err(format!("unknown bundled sheet: {key}")),
        };
        Ok(sheet::sheet_from_csv(title, csv))
    }

    fn save(&self, _key: &str, _sheet: &Sheet) -> Result<(), String> {
        Err("demo build: saving is off".to_string())
    }

    fn can_save(&self) -> bool {
        false
    }

    fn exists(&self, _key: &str) -> bool {
        false
    }
}

#[cfg(not(feature = "demo"))]
pub struct FsDocs;

#[cfg(not(feature = "demo"))]
impl SheetDocs for FsDocs {
    fn initial(&self) -> Workbook {
        Workbook::with_demo()
    }

    fn demos(&self) -> &[DemoDoc] {
        &[]
    }

    fn load(&self, key: &str) -> Result<Sheet, String> {
        #[cfg(target_arch = "wasm32")]
        {
            let _ = key;
            Err("disk access is unavailable on the web".to_string())
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            let bytes = std::fs::read(key).map_err(|e| e.to_string())?;
            read_text(key, &bytes)
        }
    }

    fn save(&self, key: &str, sheet: &Sheet) -> Result<(), String> {
        #[cfg(target_arch = "wasm32")]
        {
            let _ = (key, sheet);
            Err("disk access is unavailable on the web".to_string())
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            write_atomic(Path::new(key), sheet::to_delimited(sheet, separator(key)?).as_bytes())
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn load_document(&self, key: &str) -> Result<Document, String> {
        if is_xlsx(key) {
            crate::xlsx::load_workbook(Path::new(key))
                .map(|(book, meta)| Document::Workbook(book, meta))
                .map_err(|e| e.to_string())
        } else {
            self.load(key).map(Document::Sheet)
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn save_document(&self, key: &str, wb: &Workbook, meta: &WorkbookMeta) -> Result<(), String> {
        if is_xlsx(key) {
            crate::xlsx::save_workbook_atomic(Path::new(key), wb, meta).map_err(|e| e.to_string())
        } else {
            self.save(key, wb.sheet())
        }
    }

    fn can_save(&self) -> bool {
        cfg!(not(target_arch = "wasm32"))
    }

    fn exists(&self, key: &str) -> bool {
        #[cfg(target_arch = "wasm32")]
        {
            let _ = key;
            false
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            // symlink_metadata: a dangling link is still something Save
            // would replace.
            std::fs::symlink_metadata(key).is_ok()
        }
    }
}

#[cfg(target_arch = "wasm32")]
pub fn write_atomic(_target: &Path, _bytes: &[u8]) -> Result<(), String> {
    Err("disk access is unavailable on the web".into())
}

/// Write `bytes` to `path` so a crash or a full disk never leaves a
/// half-written file: the bytes go to a temporary file in the same folder
/// (same volume, so the rename is atomic), are flushed, and only then
/// renamed over the target. On failure the target is untouched and the
/// temporary file is removed.
#[cfg(not(target_arch = "wasm32"))]
pub fn write_atomic(target: &Path, bytes: &[u8]) -> Result<(), String> {
    use std::io::Write;
    use std::sync::atomic::{AtomicUsize, Ordering};
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let name = target
        .file_name()
        .ok_or_else(|| "no file name".to_string())?
        .to_string_lossy();
    let folder = target.parent().unwrap_or_else(|| Path::new("."));
    #[cfg(makepad_os)]
    if folder == Path::new("/home").join("Documents") {
        std::fs::create_dir_all(folder).map_err(|e| e.to_string())?;
    }
    let (temp, mut file) = loop {
        let seq = NEXT.fetch_add(1, Ordering::Relaxed);
        let temp = folder.join(format!(".{name}.tmp.{}.{seq}", std::process::id()));
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temp)
        {
            Ok(file) => break (temp, file),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e.to_string()),
        }
    };
    let result = (|| {
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        std::fs::rename(&temp, target)
    })();
    if let Err(e) = result {
        // Only the temporary file this call created; the target is intact.
        let _ = std::fs::remove_file(&temp);
        return Err(e.to_string());
    }
    Ok(())
}

pub fn docs() -> Box<dyn SheetDocs> {
    #[cfg(feature = "demo")]
    {
        Box::new(BundledDocs)
    }
    #[cfg(not(feature = "demo"))]
    {
        Box::new(FsDocs)
    }
}

pub fn copy_text(cx: &mut makepad_widgets::Cx, text: &str) {
    #[cfg(not(target_arch = "wasm32"))]
    cx.copy_to_clipboard(text);
    #[cfg(target_arch = "wasm32")]
    let _ = (cx, text);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::formula::Value;
    use std::collections::HashSet;

    #[test]
    fn document_names_stay_in_their_own_namespace() {
        let documents = Path::new("/home").join("Documents");
        assert_eq!(Path::new(&resolve("data.XLSX", false, true).unwrap()), documents.join("data.XLSX"));
        assert_eq!(resolve("data.Tsv", true, true).unwrap(), "data.Tsv");
        assert_eq!(resolve("nested/data.csv", true, false).unwrap(), "nested/data.csv");
        assert_eq!(resolve("/shared/budget.csv", false, true).unwrap(), "/shared/budget.csv");
        for key in ["data.xls", "data", "", "../a.xlsx", "/shared/b.xlsx", "a\\b.csv"] {
            assert!(resolve(key, true, true).is_err(), "{key}");
        }
    }

    #[test]
    fn csv_and_tsv_open_as_values_at_their_original_coordinates() {
        for (key, separator) in [("book.csv", ','), ("book.TSV", '\t')] {
            let source = format!("\u{feff}\r\n\r\n{separator}{separator}\"a{separator}b\n\"\"hi\"\"\"{separator}=2+2{separator}001");
            let Document::Sheet(sheet) = decode(key, source.as_bytes()).unwrap() else { panic!() };
            let mut book = Workbook::default();
            book.sheets = vec![sheet];
            let bytes = encode(key, &book, &WorkbookMeta::default()).unwrap();
            let Document::Sheet(reopened) = decode(key, &bytes).unwrap() else { panic!() };
            assert_eq!(reopened.used_range(), Some(((2, 2), (2, 4))));
            assert_eq!(reopened.input((2, 2)), format!("a{separator}b\n\"hi\""));
            assert_eq!(reopened.value((2, 3)), Value::Text("=2+2".into()));
            assert_eq!(reopened.value((2, 4)), Value::Text("001".into()));
        }
        assert!(decode("invalid.tsv", &[0xff]).is_err());
    }

    #[test]
    #[cfg(all(not(feature = "demo"), not(target_arch = "wasm32")))]
    fn a_named_workbook_reopens_in_a_fresh_document_source_and_check_does_not_replace_it() {
        let nonce = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let home = std::env::temp_dir().join(format!("sheets-home-{}-{nonce}", std::process::id()));
        let path = home.join("Documents").join("budget.xlsx");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let name = path.to_str().unwrap();
        {
            let mut book = Workbook::default();
            book.add_sheet();
            book.set_input((2, 2), "=40+2");
            docs().save_document(name, &book, &WorkbookMeta::default()).unwrap();
        }
        let attempted = Box::new(Save {
            target: Target { version: Version::default(), path: name.into() },
            book: Workbook::default(),
            meta: WorkbookMeta::default(),
        });
        let Reply::Checked(save, exists) = Job::Check(attempted).run().unwrap() else { panic!() };
        assert!(exists && save.warning(exists).unwrap().contains("charts"));
        let Document::Workbook(reopened, _) = docs().load_document(name).unwrap() else { panic!() };
        assert_eq!(reopened.active, 1);
        assert_eq!(reopened.sheet().value((2, 2)), Value::Num(42.0));
        std::fs::remove_file(&path).unwrap();
        std::fs::remove_dir(path.parent().unwrap()).unwrap();
        std::fs::remove_dir(home).unwrap();
    }

    #[test]
    fn bundled_demos_load_with_valid_formulas_names_and_results() {
        let docs = BundledDocs;
        let mut titles = HashSet::new();

        for demo in docs.demos() {
            assert!(titles.insert(demo.title), "duplicate title: {}", demo.title);
            let sheet = docs.load(demo.id).expect("bundled demo should load");
            assert_eq!(sheet.name, demo.title);
            let ((r0, c0), (r1, c1)) = sheet.used_range().expect("demo should not be empty");
            let mut formula_count = 0;
            for row in r0..=r1 {
                for col in c0..=c1 {
                    if sheet.input((row, col)).starts_with('=') {
                        formula_count += 1;
                        assert!(
                            !matches!(sheet.value((row, col)), Value::Err(_)),
                            "{} formula {} failed",
                            demo.title,
                            sheet::pos_name((row, col))
                        );
                    }
                }
            }
            assert!(formula_count > 0, "{} needs a formula", demo.title);

            let (cell, expected) = match demo.id {
                "household-budget" => ((7, 1), 3825.0),
                "project-plan" => ((6, 6), 12100.0),
                "sales-table" => ((8, 3), 5250.0),
                _ => unreachable!(),
            };
            let actual = sheet.value(cell).as_num().expect("key result should be numeric");
            assert!((actual - expected).abs() < 1e-9, "{} key result", demo.title);
        }
    }
}
