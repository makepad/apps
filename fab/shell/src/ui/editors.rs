//! The editors an area can show (design FABWS: Blender's editor types): each one's dock tab, its
//! body's kind, its names and whether two areas can show it at once, in one table.
//!
//! An editor shows in the dock as a tab whose body the shell's `Dock` template of the same kind
//! makes. A repeatable editor has one body per instance ([`crate::ui::areas::Instance`]); any
//! other has one body for the window.

use makepad_widgets_core::makepad_micro_serde::*;
use makepad_widgets_core::*;

/// An editor type.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, SerRon, DeRon)]
pub enum Editor {
    Viewport,
    Device,
    /// Every plate and the demos: the first tab on the left.
    Plates,
    /// Retired: the plate's parts outliner is a sidebar of the Plate view in Design (`stage`'s
    /// `part_side`). Kept so a saved layout that names it still reads.
    Parts,
    /// Retired: the selected part's editor is a sidebar of the Plate view in Design (`stage`'s
    /// `part_side`). Kept so a saved layout that names it still reads.
    Part,
    Slicer,
    Settings,
    Printer,
    Calibrate,
    /// Retired: the printer's camera floats over the window (the title bar's camera button).
    /// Kept so a saved layout that names it still reads.
    Camera,
    Features,
    /// Retired: the selected part's build as a row of steps, under the plate view (removed
    /// 2026-11-29; the Plate view's step line stays). Kept so a saved layout that names it still reads.
    Steps,
    Code,
    /// Retired: consolidated into [`Editor::Analysis`]. Kept so saved layouts still read.
    Mechanics,
    /// Retired: consolidated into [`Editor::Analysis`]. Kept so saved layouts still read.
    Slice,
    /// The Arm workspace's run controls, figures and checks, and its view of the cell.
    Arm,
    ArmCell,
    /// The Arm workspace's comparison of every option's time against the H2D's.
    ArmCompare,
    /// Retired: consolidated into [`Editor::Analysis`]. Kept so saved layouts still read.
    Force,
    /// The Scan workspace's controls and figures, and its view of the scan.
    Scan,
    ScanView,
    /// The board canvas (the shared drawing of the design's board).
    Board,
    /// The circuit explorer: the schematic that draws itself.
    Circuit,
    /// The evaluated bench's drive cards and scope cards.
    Bench,
    /// The logic analyser shows each probe on a shared time axis.
    Scope,
    /// The Electronics frame's top row (the layouts).
    Transport,
    /// The bench's firmware source and build status.
    Firmware,
    /// The plate's print settings overrides: every override, the print settings volumes, and the
    /// picked volume's size and place.
    Overrides,
    /// Test prints: the small prints that try a setting before the whole plate.
    TestPrints,
    /// Retired: consolidated into [`Editor::Analysis`]. Kept so saved layouts still read.
    Strength,
    /// The selected part's shape parameters.
    /// Retired: the part's parameters are a section of the Part editor. Kept so a saved layout
    /// that names it still reads; [`Editor::retired`] editors leave a layout as it loads.
    Parameters,
    /// The electronics library: search, pin and place parts (the Schematic's float is its quick
    /// open while no area shows it).
    Library,
    /// The shown unit's checks: the circuit's findings over its board's.
    Checks,
    /// The run board's keys and knobs (the Transport's controls header brings it forward).
    BoardControls,
    /// Retired: the paint brush's colour and settings are in the plate view's row of the
    /// chosen tool's tools. Kept so a saved layout that names it still reads.
    Paint,
    /// Saved print jobs and the printer's progress.
    Jobs,
    /// Retired: the frame profiler graph, a debugging tool. Kept so a saved layout that names it
    /// still reads.
    Performance,
    /// Retired: 3D Model Sources is a tab of the About dialog (`FabAbout`). Kept so saved layouts
    /// that name it still read.
    ModelSources,
    /// The project's targets and the evidence for each verdict.
    Requirements,
    Bom,
    /// Retired: the plate journal's records, a debugging view (the journal itself is still
    /// written). Kept so a saved layout that names it still reads.
    Journal,
    /// Consolidated analysis editor: Slice, Strength, Force and Mechanics in folding sections.
    Analysis,
    /// Retired: the AI chat floats over the 3D view (`FabAiFloat`). Kept so saved layouts still read.
    Ai,
}

/// The kinds of editor the app's gates ask about: a sim, a host or a park follows whether an
/// editor of the family is on screen, not which workspace is chosen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Family {
    /// The Plate editor: the plate mode ([`crate::api::PlateMode`]) acts while it shows.
    Plate,
    /// The arm cell, its run's controls and the comparison.
    Arm,
    /// The scan's view and its controls.
    Scan,
    /// The schematic, the board, the bench, the scope, the firmware and the recorder.
    Electronics,
}

/// The area menu's groups (Blender's editor-type menu): a heading and its editors, in order.
/// Experimental's editors are offered only while View › Experimental has their family on.
pub const MENU: [(&str, &[Editor]); 5] = [
    ("3D views", &[Editor::Viewport]),
    ("Plate data", &[Editor::Plates, Editor::Code]),
    ("Print", &[Editor::Slicer, Editor::Overrides, Editor::Printer]),
    ("Electronics", &[Editor::Circuit, Editor::Board, Editor::Library, Editor::Checks, Editor::Requirements, Editor::Bom, Editor::Bench, Editor::BoardControls, Editor::Scope, Editor::Transport, Editor::Firmware]),
    ("Experimental", &[Editor::Arm, Editor::ArmCell, Editor::ArmCompare, Editor::Scan, Editor::ScanView]),
];

/// What the app knows of an editor type.
pub struct EditorDef {
    pub editor: Editor,
    /// The dock tab of its first instance.
    pub tab: LiveId,
    /// The kind of its body: the name of its template in the shell's `Dock`.
    pub kind: LiveId,
    /// Its tab's name.
    pub name: &'static str,
    /// Its name in an area's menu.
    pub title: &'static str,
    /// Whether two areas can show it at once, each its own instance (two Scopes at two zooms).
    pub repeatable: bool,
}

const fn def(editor: Editor, tab: LiveId, kind: LiveId, name: &'static str, title: &'static str, repeatable: bool) -> EditorDef {
    EditorDef { editor, tab, kind, name, title, repeatable }
}

/// Every editor, in [`Editor`]'s order.
pub const EDITORS: [EditorDef; 43] = [
    def(Editor::Viewport, id!(tab_viewport), id!(Viewport), "3D", "3D", true),
    def(Editor::Device, id!(tab_device), id!(Device), "Product", "Product", false),
    def(Editor::Plates, id!(tab_plates), id!(Plates), "Project browser", "Project browser", false),
    def(Editor::Parts, id!(tab_parts), id!(Parts), "Parts", "Parts", false),
    def(Editor::Part, id!(tab_part), id!(Part), "Part", "Part", false),
    def(Editor::Slicer, id!(tab_slicer), id!(Slicer), "Slicer", "Slicer", false),
    def(Editor::Settings, id!(tab_settings), id!(Settings), "Job", "Job", false),
    def(Editor::Printer, id!(tab_printer), id!(Printer), "Printers", "Printers", false),
    def(Editor::Calibrate, id!(tab_calibrate), id!(Calibrate), "Calibrate", "Calibrate", false),
    def(Editor::Camera, id!(tab_camera), id!(Camera), "Camera", "Camera", false),
    def(Editor::Features, id!(tab_features), id!(Features), "Features", "Features", false),
    def(Editor::Steps, id!(tab_steps), id!(Steps), "Steps", "Steps", false),
    def(Editor::Code, id!(tab_code), id!(Code), "Program", "Program", false),
    def(Editor::Mechanics, id!(tab_mechanics), id!(Mechanics), "Mechanics", "Mechanics", false),
    def(Editor::Slice, id!(tab_slice), id!(Slice), "Slice", "Slice", false),
    def(Editor::Arm, id!(tab_arm), id!(Arm), "Arm", "Arm", false),
    def(Editor::ArmCell, id!(tab_arm_cell), id!(ArmCell), "Cell", "Arm cell", false),
    def(Editor::ArmCompare, id!(tab_arm_compare), id!(ArmCompare), "Compare", "Compare", false),
    def(Editor::Force, id!(tab_force), id!(Force), "Force", "Force", false),
    def(Editor::Scan, id!(tab_scan), id!(Scan), "Scan", "Scan", false),
    def(Editor::ScanView, id!(tab_scan_view), id!(ScanView), "Scan view", "Scan view", false),
    def(Editor::Board, id!(tab_board), id!(Board), "Board", "Board", false),
    def(Editor::Circuit, id!(tab_circuit), id!(Circuit), "Schematic", "Schematic", false),
    def(Editor::Bench, id!(tab_bench), id!(Bench), "Bench", "Bench", false),
    def(Editor::Scope, id!(tab_scope), id!(Scope), "Scope", "Scope", true),
    def(Editor::Transport, id!(tab_transport), id!(Transport), "Transport", "Transport", false),
    def(Editor::Firmware, id!(tab_firmware), id!(Firmware), "Firmware", "Firmware", false),
    def(Editor::Overrides, id!(tab_overrides), id!(Overrides), "Overrides", "Overrides", false),
    def(Editor::TestPrints, id!(tab_test_prints), id!(TestPrints), "Test prints", "Test prints", false),
    def(Editor::Strength, id!(tab_strength), id!(Strength), "Strength", "Strength", false),
    def(Editor::Parameters, id!(tab_parameters), id!(Parameters), "Parameters", "Parameters", false),
    def(Editor::Library, id!(tab_library), id!(Library), "Library", "Library", false),
    def(Editor::Checks, id!(tab_checks), id!(Checks), "Checks", "Checks", false),
    def(Editor::BoardControls, id!(tab_board_controls), id!(BoardControls), "Board controls", "Board controls", false),
    def(Editor::Paint, id!(tab_paint), id!(Paint), "Paint", "Paint", false),
    def(Editor::Jobs, id!(tab_jobs), id!(Jobs), "Jobs", "Jobs", false),
    def(Editor::Performance, id!(tab_performance), id!(Performance), "Performance", "Performance", false),
    def(Editor::ModelSources, id!(tab_model_sources), id!(ModelSources), "Model sources", "Model sources", false),
    def(Editor::Requirements, id!(tab_requirements), id!(Requirements), "Requirements", "Requirements", false),
    def(Editor::Bom, id!(tab_bom), id!(Bom), "BOM", "BOM", false),
    def(Editor::Journal, id!(tab_journal), id!(Journal), "Journal", "Journal", false),
    def(Editor::Analysis, id!(tab_analysis), id!(Analysis), "Analysis", "Analysis", false),
    def(Editor::Ai, id!(tab_ai), id!(Ai), "AI", "AI assistant", false),
];

// The table is in the enum's order, so an editor finds its row by its discriminant; each editor
// has a bit of `UiState::screen`.
const _: () = {
    assert!(EDITORS.len() <= 64);
    let mut i = 0;
    while i < EDITORS.len() {
        assert!(EDITORS[i].editor as usize == i);
        i += 1;
    }
};

impl Editor {
    pub fn def(self) -> &'static EditorDef {
        &EDITORS[self as usize]
    }

    pub fn tab(self) -> LiveId {
        self.def().tab
    }

    pub fn kind(self) -> LiveId {
        self.def().kind
    }

    pub fn name(self) -> &'static str {
        self.def().name
    }

    pub fn title(self) -> &'static str {
        self.def().title
    }

    pub fn repeatable(self) -> bool {
        self.def().repeatable
    }

    pub fn has_tools(self) -> bool {
        self == Editor::Circuit
    }

    pub fn tools_move(self) -> bool {
        self == Editor::Circuit
    }

    /// Its body keeps the top-left corner clear for its area's nub: a view, not a list. Every
    /// other editor alone keeps a tab bar of one, the nub at its left end, so the nub covers none
    /// of it.
    pub fn keeps_corner(self) -> bool {
        matches!(self, Editor::Viewport | Editor::Code | Editor::Device | Editor::Board | Editor::Circuit | Editor::Bench | Editor::Scope | Editor::Transport | Editor::Firmware)
    }

    /// Alone in an area it shows no tab bar, only the nub: a view that keeps the corner clear and
    /// has no toolbar of its own (the Plate view's, the Program's and the Product view's nub is
    /// their toolbar's first button, under a tab bar as every panel's).
    pub fn bare_alone(self) -> bool {
        self.keeps_corner() && !matches!(self, Editor::Viewport | Editor::Code | Editor::Device)
    }

    /// The editor whose bodies are of `kind`.
    /// The family whose work it shows: the Plate view makes a plate on screen ([`Family::Plate`]);
    /// the plate's panels belong to none.
    pub fn family(self) -> Option<Family> {
        match self {
            Editor::Viewport => Some(Family::Plate),
            Editor::Arm | Editor::ArmCell | Editor::ArmCompare => Some(Family::Arm),
            Editor::Scan | Editor::ScanView => Some(Family::Scan),
            Editor::Device | Editor::Board | Editor::Circuit | Editor::Bench | Editor::Scope | Editor::Transport | Editor::Firmware
            | Editor::Library | Editor::Checks | Editor::Requirements | Editor::Bom | Editor::BoardControls => Some(Family::Electronics),
            _ => None,
        }
    }

    /// An editor no area shows any more (it went into another), kept for the layouts that name it.
    pub fn retired(self) -> bool {
        matches!(self, Editor::Device | Editor::Parts | Editor::Part | Editor::Parameters | Editor::Paint | Editor::Camera | Editor::Calibrate | Editor::Jobs | Editor::Settings | Editor::TestPrints | Editor::Performance | Editor::Journal | Editor::Steps | Editor::Slice | Editor::Strength | Editor::Force | Editor::Mechanics | Editor::Analysis | Editor::ModelSources | Editor::Ai)
    }

    pub fn of_kind(kind: LiveId) -> Option<Editor> {
        EDITORS.iter().find(|d| d.kind == kind).map(|d| d.editor)
    }

    /// The [`crate::api::UiState::screen`] bits of the editors whose bodies are of `kinds` (each
    /// instance's body has its editor's kind). O(kinds).
    pub fn screen_bits(kinds: impl Iterator<Item = LiveId>) -> u64 {
        kinds.filter_map(Editor::of_kind).fold(0, |bits, editor| bits | 1 << editor as u64)
    }

    /// Every editor, in the table's order.
    pub fn all() -> impl Iterator<Item = Editor> {
        EDITORS.iter().map(|d| d.editor)
    }
}
