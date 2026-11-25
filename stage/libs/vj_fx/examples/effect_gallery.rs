//! Effect gallery — the development/preview rig for the VJ effect
//! renderstack (this library, `makepad_stage_vj_fx::effects`).
//!
//!   cargo build --release -p makepad-stage-vj-fx --example effect_gallery
//!   ./target/release/examples/effect_gallery --remote
//!
//! Loads every `.splash` document from the workspace's `resources/effects/`
//! (`VJFX_DIR=<dir>` reads another folder),
//! shows one at a time in a `VjFxView`, and cycles with Left/Right or picks
//! from the dropdown; a lane chip (GENERATIVE, TRANSFORM, TEXT, TRANSITION)
//! narrows both to its documents (`VJFX_DOC=<name>` starts on a given
//! document and lights its lane). Documents that declare
//! `input0: "test"` get a generated color test pattern bound to texture
//! input 0 — the stand-in for a channel's live video frame in effect-pass
//! mode. The beat is the widget's free-running clock (VJFX_BPM, default
//! 122) so every effect pulses like it would on the VJ's beat bus.
//!
//! Kinetic text: every frame the gallery hands the widget a SYNTHETIC text
//! feed keyed on the widget's own beat — `input` from `VJFX_TEXT` (default
//! "KINETIC TEXT"), a built-in four-line verse on `lyrics` whose sung
//! progress ramps 0..1 over four beats and whose line advances each cycle
//! (with `lyrics_next`, `lyrics_window` and a growing `lyrics_words`), the
//! title "Effect Gallery" by "Stage", and three canned chat lines. Clock,
//! date, bpm, rss and file are the view's own, so they are real here.
//!
//! THE DIAL ROW under the picture: the document's dials as knobs, in its
//! list order (CARD on the first three, the ones a deck card's knobs take).
//! A moved knob drives its slot; an untouched one leaves the document's
//! own binding. `<` and `>` move a dial along the list; SAVE writes the
//! order and the knob values as defaults into the document's `dials:`
//! block, the palette row's colours into its four colour lines while
//! they are not the document's own, and the WIPE row's pick into its
//! `wipe:` line (every other byte kept), and reloads it; REVERT reloads
//! it.
//!
//! THE PALETTE ROW, under the picture on a document that draws with any of
//! its four colours (its measured row in `colors_used.txt` beside the
//! documents, by the digest of its text; a text with no row counts as
//! coloured): PALETTE puts the document's own colours on, or a palette the
//! app saved for an effect (Stage's `effect-palettes.txt` in its user
//! state, `stage-product` under the makepad home, listed by effect name; a
//! gallery that cannot read it lists the document's own alone). The four
//! swatches BG, A, B and C show the colours drawn now; a press on one
//! puts its colour in the hex field, where `#xrrggbb` and Enter set it.
//! Every change shows at once (the view's colour override), and the next
//! document starts on its own colours.
//!
//! THE WIPE ROW, under the lanes on a document with a `wipe:` line (the
//! gradient wipe its shader reads, effects/wipe_library.rs): a combobox of
//! the wipes folder's names (`VJFX_WIPES`, else Stage's
//! `stage-product/wipes` under the makepad home), "none" first, where
//! typing narrows the list. A pick shows at once in the document's place
//! (the view's `set_wipe`), and the next document starts on its own.
//! OPEN… picks a lab export in the file dialog, and a `.png` dropped
//! anywhere on the window does the same: a lab export is copied into the
//! folder (a number added on a name clash) and picked, anything else is
//! refused, and the row's status says why.
//!
//! THE RATINGS: keys 1 to 5 rate the shown document, 0 clears its rating.
//! The stars beside its name show it, its dropdown line ends ` ★N`, and
//! BY RATING lists the rated documents first, five stars down to one, each
//! rating in the library's order. The table is the documents' folder's
//! `ratings.txt` (`effects::ratings`), written on every change.
//!
//! THE INPUT SLOTS: SLOT A and SLOT B at the lanes row's end pick a
//! picture each in the platform's file dialog. Slot A is input 0 of every
//! shown effect and a two-deck transition's deck A, slot B is its deck B;
//! an empty slot leaves the stand-in (the test pattern or the animated
//! fallback, the deck pictures), and STAND-INS empties both. The paths are
//! remembered in `local/vjfx/gallery.txt` under the workspace root
//! (`effects::gallery_state`) and bound again at start. `VJFX_INPUT=<image
//! path>` is slot A for one run and is not written. A sweep reads no
//! settings: its grabs bind what they always did.
//!
//! THE TRANSITION ROW, under the picture on a transition only: the mixer
//! slider from deck A to deck B drives the host's lever (p3) as the
//! transition slot does (a two-deck transition takes the mix as it is, a
//! premix one rides a triangle, `transition_lever`). AUTOMIX runs the mix
//! from where it stands to the far end, and back on the next press,
//! over DURATION (0.25 s to 8 s) along EASE (straight, the smooth S, a
//! snap), driving the slider and the lever every frame until it arrives
//! (`effects::automix`). A hand on the mixer stops a run. A sweep hides
//! the row.
//!
//! THE THREE CLOCK LEVERS (effects/timeline.rs, "The three clocks"), each
//! holding one clock and independent of the others: `VJFX_TIME=<seconds>`
//! holds RUN TIME (the text counts as arrived at run time zero, so an
//! entrance counts from zero), `VJFX_BEAT=<beats>` holds THE BEAT (at
//! `VJFX_BPM`), and `VJFX_CYCLE=<phase 0..1>` holds THE CYCLE of a document
//! that declares `loop_secs` (a document without one ignores it, and the
//! log says so). Any lever turns the music bed off. Sweeps that change one
//! lever and hold the others show what a document does on that clock:
//! with `VJFX_AUDIO=0` and a static `VJFX_INPUT`, two cycle phases at one
//! run time and one beat differ only where the cycle drives the picture.

// Native preview rig uses std profiling clocks outside the web application.
#![allow(clippy::disallowed_types, clippy::disallowed_methods)]
use makepad_widgets::*;

// The effects library itself: the widget, the text feed, the seed catalog.
use makepad_stage_vj_fx::effects;
// The ratings table, by its bare name: the App's `Script` derive reads a
// field's type as one name (its generics apart), not a path.
use makepad_stage_vj_fx::effects::ratings::Ratings;
// The gallery's settings file, by its bare name for the same reason.
use makepad_stage_vj_fx::effects::gallery_state::GalleryState;
// An AUTOMIX run, by its bare name for the same reason.
use makepad_stage_vj_fx::effects::automix::AutoMix;
// The platform's file dialog, which picks a slot's picture.
use makepad_widgets::makepad_platform::file_dialogs::{FileDialog, FileDialogAction};
// The colour table by text digest, by its bare name for the Script derive.
use std::collections::HashMap;
// The palette model the app keeps its effect palettes in.
use makepad_stage_vj_fx::effects::palette::{ChannelPalette, FxPalette};
// The gradient wipes the WIPE row lists, imports into and picks from.
use makepad_stage_vj_fx::effects::wipe_library::with_library;

app_main!(App);

script_mod! {
    use mod.prelude.widgets.*

    // A lane chip at rest; the lit one takes the accent (App::paint_chips,
    // which keeps these colours as LANE_CHIP_*).
    let LaneChip = Button{
        height: 24.0
        padding: Inset{left: 10.0 right: 10.0 top: 4.0 bottom: 4.0}
        draw_text +: {text_style +: {font_size: 8.0}}
        draw_bg +: {
            color: #x1a1f2a
            color_hover: #x232a38
            color_focus: #x1a1f2a
            color_down: #x2b3445
        }
    }

    // One of the document's four colours (App::paint_swatches, which fills
    // its face with the colour and writes its name in black or white).
    let Swatch = Button{
        width: 44.0
        height: 24.0
        draw_text +: {text_style +: {font_size: 8.0}}
    }

    // One of the document's dials, in list order (App::lay_dials): its
    // knob, its name, `<` and `>` to move it along the list, and CARD on
    // the first three, the ones a deck card's knobs take.
    let DialCell = View{
        width: 100.0
        height: Fit
        flow: Down
        spacing: 2.0
        align: Align{x: 0.5 y: 0.0}
        visible: false

        knob := Rotary{width: 56.0 height: 56.0 min: 0.0 max: 1.0 text: ""}
        name := Label{
            text: ""
            draw_text +: {color: #xf0f4ff text_style +: {font_size: 8.0}}
        }
        moves := View{
            width: Fit
            height: Fit
            flow: Right
            spacing: 4.0
            up := Button{text: "<"}
            down := Button{text: ">"}
        }
        card := Label{
            text: ""
            draw_text +: {color: #x3a7bd5 text_style +: {font_size: 7.0}}
        }
    }

    load_all_resources() do #(App::script_component(vm)){
        ui: Root{
            main_window := Window{
                window.inner_size: vec2(1280, 800)
                body +: {
                    app_view := SolidView{
                        width: Fill
                        height: Fill
                        flow: Down
                        draw_bg +: {color: #x05060a}

                        header := SolidView{
                            width: Fill
                            height: 40.0
                            flow: Right
                            align: Align{x: 0.0 y: 0.5}
                            padding: Inset{left: 12.0 right: 12.0}
                            spacing: 12.0
                            draw_bg +: {color: #x11141c}

                            fx_name := H3{
                                text: "loading…"
                                draw_text +: {color: #xf0f4ff}
                            }
                            // The shown document's rating (keys 1 to 5, 0
                            // clears it).
                            stars := Label{
                                text: ""
                                draw_text +: {color: #xe8b84a}
                            }
                            fx_status := Label{
                                text: ""
                                draw_text +: {color: #x8391a0}
                            }
                            hint := Label{
                                text: "left/right: switch effect"
                                draw_text +: {color: #x5a6472}
                            }
                            View{width: Fill height: Fit}
                            // SAVE writes the dial row's order and knob
                            // values, the colours and the wipe picked into
                            // the document; REVERT reloads it.
                            save := Button{text: "SAVE"}
                            revert := Button{text: "REVERT"}
                        }

                        // The lanes: a lit chip narrows the dropdown and the
                        // arrow keys to its documents; none lit walks them all.
                        lanes := View{
                            width: Fill
                            height: Fit
                            flow: Right
                            spacing: 6.0
                            align: Align{x: 0.0 y: 0.5}
                            padding: Inset{left: 12.0 right: 12.0 top: 6.0 bottom: 6.0}

                            lane_generative := LaneChip{text: "GENERATIVE"}
                            lane_transform := LaneChip{text: "TRANSFORM"}
                            lane_text := LaneChip{text: "TEXT"}
                            lane_transition := LaneChip{text: "TRANSITION"}
                            fx_pick := DropDown{width: 320.0 popup_max_height: 560.0 labels: []}
                            // BY RATING, lit when on: the dropdown and the arrow keys
                            // walk the rated documents first, five stars down.
                            sort := LaneChip{text: "BY RATING"}
                            View{width: Fill height: Fit}
                            // The input slots: a picture each for slot A
                            // (input 0, a transition's deck A) and slot B
                            // (its deck B); STAND-INS empties both.
                            slot_a := Button{text: "SLOT A"}
                            slot_b := Button{text: "SLOT B"}
                            clear_slots := Button{text: "STAND-INS"}
                        }

                        // The document's gradient wipe (App::lay_wipe),
                        // shown when it has a `wipe:` line: the wipes
                        // folder's names with typed search, OPEN… to
                        // import a lab export, and what the last pick or
                        // drop said.
                        wipe_row := View{
                            width: Fill
                            height: Fit
                            flow: Right
                            spacing: 8.0
                            align: Align{x: 0.0 y: 0.5}
                            padding: Inset{left: 12.0 right: 12.0 top: 0.0 bottom: 6.0}
                            visible: false

                            wipe_label := Label{
                                text: "WIPE"
                                draw_text +: {color: #xf0f4ff}
                            }
                            wipe_pick := mod.widgets.ComboBox{width: 320.0 labels: [] max_visible_items: 12 no_match_text: "no wipe matches"}
                            wipe_open := LaneChip{text: "OPEN…"}
                            wipe_status := Label{
                                text: ""
                                draw_text +: {color: #x8391a0}
                            }
                        }

                        fx_view := mod.widgets.VjFxView{}

                        // A transition's mixer (App::lay_trans): the mix
                        // from deck A to deck B on the host's lever,
                        // AUTOMIX to run it to the far end, DURATION and
                        // EASE for the run. Shown on a transition only.
                        trans_row := View{
                            width: Fill
                            height: Fit
                            flow: Right
                            spacing: 8.0
                            align: Align{x: 0.0 y: 0.5}
                            padding: Inset{left: 12.0 right: 12.0 top: 6.0 bottom: 0.0}
                            visible: false

                            mix_a := Label{
                                text: "A"
                                draw_text +: {color: #xf0f4ff}
                            }
                            mix := Slider{width: 320.0 min: 0.0 max: 1.0 text: ""}
                            mix_b := Label{
                                text: "B"
                                draw_text +: {color: #xf0f4ff}
                            }
                            automix := Button{text: "AUTOMIX"}
                            duration_label := Label{
                                text: "DURATION 1.41 s"
                                draw_text +: {color: #xf0f4ff}
                            }
                            duration := Slider{width: 160.0 min: 0.0 max: 1.0 default: 0.5 text: ""}
                            ease_label := Label{
                                text: "EASE"
                                draw_text +: {color: #xf0f4ff}
                            }
                            ease := Slider{width: 160.0 min: 0.0 max: 1.0 default: 0.5 text: ""}
                        }

                        // The document's four colours (App::lay_palette),
                        // shown when it draws with any of them: PALETTE
                        // puts its own or a saved palette on, a swatch
                        // chooses the colour the hex field sets.
                        palette_row := View{
                            width: Fill
                            height: Fit
                            flow: Right
                            spacing: 6.0
                            align: Align{x: 0.0 y: 0.5}
                            padding: Inset{left: 12.0 right: 12.0 top: 6.0 bottom: 0.0}
                            visible: false

                            palette_label := Label{
                                text: "PALETTE"
                                draw_text +: {color: #xf0f4ff}
                            }
                            palette_pick := DropDown{width: 220.0 popup_max_height: 400.0 labels: []}
                            sw_bg := Swatch{text: "BG"}
                            sw_a := Swatch{text: "A"}
                            sw_b := Swatch{text: "B"}
                            sw_c := Swatch{text: "C"}
                            hex_label := Label{
                                text: "A"
                                draw_text +: {color: #xf0f4ff}
                            }
                            hex := TextInput{width: 110.0 empty_text: "#xrrggbb"}
                        }

                        // The document's dials as knobs, in list order;
                        // cells past the document's count stay hidden.
                        dial_row := View{
                            width: Fill
                            height: Fit
                            flow: Right
                            spacing: 4.0
                            padding: Inset{left: 12.0 right: 12.0 top: 6.0 bottom: 6.0}

                            dial_0 := DialCell{}
                            dial_1 := DialCell{}
                            dial_2 := DialCell{}
                            dial_3 := DialCell{}
                            dial_4 := DialCell{}
                            dial_5 := DialCell{}
                            dial_6 := DialCell{}
                            dial_7 := DialCell{}
                            dial_8 := DialCell{}
                            dial_9 := DialCell{}
                        }
                    }
                }
            }
        }
    }
}

#[derive(Script, ScriptHook)]
pub struct App {
    #[live]
    ui: WidgetRef,
    #[rust]
    docs: Vec<(String, String)>,
    /// Each document's lane and dropdown line, beside `docs`.
    #[rust]
    lanes: Vec<Lane>,
    #[rust]
    labels: Vec<String>,
    /// The lit chip's lane (`None`: every document).
    #[rust]
    lit: Option<Lane>,
    /// The documents' ratings, the table beside them (`effects::ratings`).
    #[rust]
    ratings: Ratings,
    /// BY RATING: the dropdown and the arrow keys walk the rated documents
    /// first ([`rated_first`]).
    #[rust]
    by_rating: bool,
    #[rust]
    current: usize,
    #[rust]
    started: bool,
    /// THE INPUT SLOTS' pictures, [slot A, slot B], each decoded once from
    /// its path: slot A binds as REAL content on input 0 for every shown
    /// effect (without it, effects run standalone on the animated
    /// fallback) and is a two-deck transition's deck A; slot B is its deck
    /// B. `VJFX_INPUT=<image path>` is slot A for the run, the
    /// content-coupling verify lever.
    #[rust]
    slot_tex: [Option<Texture>; 2],
    /// The gallery's settings (`effects::gallery_state`): the slots' paths,
    /// read at start and written when a slot is picked or emptied.
    #[rust]
    state: GalleryState,
    /// `VJFX_INPUT_FRAMES=<dir>`: the decoded frames (width, height,
    /// pixels), the texture they play through, the frame it shows, and
    /// whether the folder was read (once a run).
    #[rust]
    footage: Vec<(usize, usize, Vec<u32>)>,
    #[rust]
    footage_tex: Option<Texture>,
    #[rust]
    footage_shown: Option<usize>,
    #[rust]
    footage_read: bool,
    /// Deck stand-ins for transition docs: [deck A, deck B, premix]. A
    /// transition rendered with nothing bound is a BLACK frame — and a
    /// black gallery grab reads as a broken document.
    #[rust]
    trans_tex: [Option<Texture>; 3],
    /// `VJFX_SWEEP=<dir>`: the parity sweep — grab every document once at
    /// the pinned clock, then quit. See [`Sweep`].
    #[rust]
    sweep: Option<Sweep>,
    #[rust]
    frame: NextFrame,
    /// THE MUSIC BED (effects/audio_bed.rs), played into the widget's
    /// analyser every frame unless `VJFX_AUDIO=0`, so audio-reactive
    /// documents show what they do.
    #[rust]
    bed: Option<makepad_audio_reactive::bed::BedPlayer>,
    #[rust]
    bed_off: bool,
    /// `VJFX_TEXT`: what the synthetic feed's `input` channel says.
    #[rust]
    input_text: String,
    /// `VJFX_PERF_FRAMES=<n>` (with `VJFX_PERF=1`): frames shown of the
    /// current document; after n the gallery moves on, after the last it quits.
    #[rust]
    perf_frames: u32,
    /// THE THREE CLOCK LEVERS: what every shown document is held at.
    #[rust]
    holds: ClockHolds,
    /// Where the pointer is over the window (window points), or None once it
    /// has left; the shown effect gets it as a uv on the picture every frame.
    #[rust]
    hover: Option<DVec2>,
    /// The shown document's dials, the working list: the knob row's order,
    /// which `<` and `>` change and SAVE writes.
    #[rust]
    dials: Vec<effects::doc::DialDecl>,
    /// Each user slot's knob value (the dial's default until it moves).
    #[rust]
    dial_values: [f32; effects::expr::USER_SLOTS],
    /// The slots whose knob moved (or `VJFX_DIALS` pinned); an untouched
    /// slot leaves the document's own binding showing.
    #[rust]
    dial_touched: [bool; effects::expr::USER_SLOTS],
    /// THE TRANSITION ROW's mix, 0 deck A to 1 deck B, as the mixer slider
    /// shows it; the lever (p3) it drives is [`transition_lever`] of it.
    #[rust]
    mix: f32,
    /// The shown transition takes two decks (the mix is the lever as it
    /// is), else it is a premix one (the lever rides a triangle).
    #[rust]
    two_decks: bool,
    /// The AUTOMIX run under way, if one is.
    #[rust]
    auto: Option<AutoMix>,
    /// The DURATION and EASE knobs (0..1), kept from one document to the
    /// next.
    #[rust]
    duration_knob: f32,
    #[rust]
    ease_knob: f32,
    /// The last frame's time (`NextFrameEvent::time`), the clock an
    /// AUTOMIX run is on.
    #[rust]
    frame_time: f64,
    /// THE PALETTE ROW: the shown document's own four colours (bg, a, b,
    /// c), as the view read them from it.
    #[rust]
    doc_palette: [Vec4f; 4],
    /// The colours drawn in the document's place (the view's colour
    /// override), `None` while they are the document's own; SAVE writes
    /// them.
    #[rust]
    color_over: Option<[Vec4f; 4]>,
    /// The swatch the hex field sets: 0 bg, 1 a, 2 b, 3 c.
    #[rust]
    swatch: usize,
    /// The palettes the app saved, by effect name ([`saved_palettes_path`]),
    /// the dropdown's lines after "document"; none when the gallery cannot
    /// read the file.
    #[rust]
    saved: Vec<(String, ChannelPalette)>,
    /// The measured colour table beside the documents, by the digest of
    /// the text measured ([`colors_table`]).
    #[rust]
    colors_table: HashMap<u64, [bool; 4]>,
    /// THE WIPE ROW: the wipe picked in the document's place (the view's
    /// `set_wipe`, "" for none), `None` while the document's own shows;
    /// SAVE writes it.
    #[rust]
    wipe_over: Option<String>,
    /// The combobox's lines: [`NO_WIPE`], then the wipes folder's names.
    #[rust]
    wipe_labels: Vec<String>,
    /// The row shows (the shown document has a `wipe:` line).
    #[rust]
    wipe_shown: bool,
}

/// The ten dial cells under the picture, in list order.
const DIAL_CELLS: [LiveId; effects::doc::MAX_DIALS] = [
    id!(dial_0),
    id!(dial_1),
    id!(dial_2),
    id!(dial_3),
    id!(dial_4),
    id!(dial_5),
    id!(dial_6),
    id!(dial_7),
    id!(dial_8),
    id!(dial_9),
];

/// How many of the list's dials a deck card's knobs take (the CARD mark).
const CARD_KNOBS: usize = 3;

/// The input slots' file dialogs, [slot A, slot B]: the id says which slot
/// a dialog's answer is for.
const SLOT_DIALOGS: [LiveId; 2] = [id!(gallery_slot_a), id!(gallery_slot_b)];

/// The input slots' names, as their buttons say them.
const SLOT_NAMES: [&str; 2] = ["A", "B"];

/// OPEN…'s file dialog: the id says the answer is a wipe to import.
const WIPE_DIALOG: LiveId = id!(gallery_wipe_open);

/// The WIPE row's first line, the document's empty `wipe:` (the plain top
/// to bottom). It is a line of its own so the face never names a wipe the
/// picture does not show, and a pick of the first wipe is a change.
const NO_WIPE: &str = "none";

/// The palette row's swatches in the document's order bg, a, b, c, and the
/// names they and the hex field's label give the colours.
const SWATCHES: [LiveId; 4] = [id!(sw_bg), id!(sw_a), id!(sw_b), id!(sw_c)];
const SWATCH_NAMES: [&str; 4] = ["BG", "A", "B", "C"];

/// A colour as the hex field and the documents write it: `#xrrggbb`, each
/// byte rounded as the palette files round it.
fn hex_word(color: Vec4f) -> String {
    format!("#x{:06x}", effects::palette::to_packed(color) >> 8)
}

/// The colour typed in the hex field: `#xrrggbb`, or `#rrggbb` or the six
/// digits alone, opaque; `None` for anything else.
fn parse_hex_word(text: &str) -> Option<Vec4f> {
    let text = text.trim();
    let text = text.strip_prefix('#').unwrap_or(text);
    let digits = text.strip_prefix(['x', 'X']).unwrap_or(text);
    if digits.len() != 6 {
        return None;
    }
    effects::palette::parse_color(&format!("#{digits}"))
}

/// Two colours a document would write the same (`#xrrggbb`, alpha apart).
fn same_rgb(a: Vec4f, b: Vec4f) -> bool {
    effects::palette::to_packed(a) >> 8 == effects::palette::to_packed(b) >> 8
}

/// Where the app keeps its effect palettes (`product/effect_palettes.rs`,
/// through its user state): `stage-product/effect-palettes.txt` under the
/// makepad home (`MAKEPAD_HOME`, else `.makepad` in the user's home). A
/// hidden app writes a throwaway copy of its own instead, which the
/// gallery does not see.
fn saved_palettes_path() -> std::path::PathBuf {
    makepad_widgets::makepad_platform::home::makepad_home().join("stage-product").join("effect-palettes.txt")
}

/// The palettes `effect-palettes.txt` holds, by effect name in name order,
/// read as the app's `decode_effects` reads them: an `effect <name>` line,
/// then that effect's palette lines; an untouched palette is left out.
fn decode_saved(text: &str) -> Vec<(String, ChannelPalette)> {
    let mut by_effect: std::collections::BTreeMap<String, ChannelPalette> = Default::default();
    let mut current: Option<String> = None;
    for line in text.lines() {
        if let Some(name) = line.strip_prefix("effect ") {
            let name = name.trim().to_string();
            current = (!name.is_empty()).then_some(name);
            continue;
        }
        if let Some(name) = &current {
            by_effect.entry(name.clone()).or_default().decode_line(line);
        }
    }
    by_effect.into_iter().filter(|(_, palette)| !palette.is_default()).collect()
}

/// The colours a saved palette draws with over its effect's own `document`
/// colours: the picked palette under PICKED, the document's otherwise, the
/// hand tweaks over them. TEXTURE and SHOW need the app's pictures and
/// show palette, so here they draw what the hand left.
fn hand_colors(document: [Vec4f; 4], palette: &ChannelPalette) -> [Vec4f; 4] {
    let mut colors = effects::palette::underneath(document, palette);
    for (color, tweak) in colors.iter_mut().zip(palette.tweak) {
        if let Some(tweak) = tweak {
            *color = tweak;
        }
    }
    colors
}

/// The measured colour table (`colors_used.txt`, `effects::colors_used`'s
/// format) by the digest of the text each row measured; two rows of one
/// text answer together. A row that could not be measured is no row.
fn colors_table(text: &str) -> HashMap<u64, [bool; 4]> {
    let mut rows: HashMap<u64, [bool; 4]> = HashMap::new();
    for (_, used, digest) in effects::colors_used::parse_table(text) {
        let Some(used) = used else { continue };
        let row = rows.entry(digest).or_insert([false; 4]);
        for (slot, used) in row.iter_mut().zip(used) {
            *slot |= used;
        }
    }
    rows
}

/// Whether the document `source` draws with any of its four colours: its
/// row in `table`, by the digest of its text; a text with no row (an
/// edited or unmeasured one) counts as coloured.
fn draws_colors(table: &HashMap<u64, [bool; 4]>, source: &str) -> bool {
    table.get(&effects::colors_used::text_digest(source)).is_none_or(|used| used.iter().any(|used| *used))
}

/// Whether `doc_edit::rewrite_colors` has a place for the four colour
/// lines in `source`: a colour line, or a `category:` or `engine:` line to
/// write them after. Without one it hands the text back unchanged.
fn colors_have_a_place(source: &str) -> bool {
    const PLACES: [&str; 6] = ["color_bg:", "color_a:", "color_b:", "color_c:", "category:", "engine:"];
    source.lines().any(|line| PLACES.iter().any(|key| line.trim_start().starts_with(key)))
}

/// The gallery's clock levers, one per clock, each `None` when that clock
/// runs free: `VJFX_TIME` run time (document seconds), `VJFX_BEAT` the beat
/// (beats), `VJFX_CYCLE` the cycle (its phase, 0..1).
#[derive(Clone, Copy, Debug, Default)]
pub struct ClockHolds {
    time: Option<f64>,
    beat: Option<f64>,
    cycle: Option<f64>,
}

impl ClockHolds {
    fn from_env() -> ClockHolds {
        let read = |name: &str| {
            std::env::var(name)
                .ok()
                .and_then(|v| v.trim().parse::<f64>().ok())
                .filter(|v| v.is_finite())
        };
        ClockHolds {
            time: read("VJFX_TIME").map(|t| t.max(0.0)),
            beat: read("VJFX_BEAT"),
            cycle: read("VJFX_CYCLE").map(|c| c.clamp(0.0, 1.0)),
        }
    }

    fn any(&self) -> bool {
        self.time.is_some() || self.beat.is_some() || self.cycle.is_some()
    }
}

/// The gallery's four lanes, the VJ's chips: what an effect does to the
/// picture (GENERATIVE, TRANSFORM), the kinetic text, and the transitions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lane {
    Generative,
    Transform,
    Text,
    Transition,
}

impl Lane {
    const ALL: [Lane; 4] = [Lane::Generative, Lane::Transform, Lane::Text, Lane::Transition];

    /// The chip in the header that lights this lane.
    fn chip(self) -> LiveId {
        match self {
            Lane::Generative => id!(lane_generative),
            Lane::Transform => id!(lane_transform),
            Lane::Text => id!(lane_text),
            Lane::Transition => id!(lane_transition),
        }
    }
}

/// The lane a document walks in: TRANSITION when the bundled transition
/// list names its stem or the stem says `_trans_`; TEXT when it shows text
/// (the kinetic engine, the library's `source_shows_text`); else what it
/// does to the picture (the store's `effect_category`), a hybrid with the
/// transforms.
pub fn lane_of(stem: &str, source: &str) -> Lane {
    if effects::seed::is_transition_preset(stem) || stem.contains("_trans_") {
        return Lane::Transition;
    }
    if effects::seed::source_shows_text(source) {
        return Lane::Text;
    }
    picture_lane(source)
}

#[cfg(feature = "catalog")]
fn picture_lane(source: &str) -> Lane {
    use makepad_asset_data::effect_doc::{effect_category, EffectCategory};
    match effect_category(source) {
        EffectCategory::Generative => Lane::Generative,
        EffectCategory::Transform | EffectCategory::Hybrid => Lane::Transform,
    }
}

/// Without the store's categories (`catalog` off) every effect that is not
/// text or a transition walks with the generatives.
#[cfg(not(feature = "catalog"))]
fn picture_lane(_source: &str) -> Lane {
    Lane::Generative
}

/// The host's lever (p3) for the mix `mix` (0 deck A, 1 deck B), as the
/// transition slot drives it (live_video's renderer): a two-deck transition
/// takes the mix as it is; a premix one rides a triangle, 0 at both ends
/// and 1 in the middle.
fn transition_lever(mix: f32, two_decks: bool) -> f32 {
    let mix = mix.clamp(0.0, 1.0);
    if two_decks {
        mix
    } else {
        1.0 - (2.0 * mix - 1.0).abs()
    }
}

/// Where AUTOMIX runs to: with a run under way, back where it came from
/// (its end turned round); else the far end from `mix` (deck B from the A
/// half, deck A from the B half).
fn automix_target(mix: f32, running: Option<&AutoMix>) -> f32 {
    match running {
        Some(run) => 1.0 - run.to,
        None if mix < 0.5 => 1.0,
        None => 0.0,
    }
}

/// The DURATION knob's label: `DURATION 1.41 s`.
fn duration_label(knob: f32) -> String {
    format!("DURATION {:.2} s", effects::automix::duration_secs(knob))
}

/// A lane chip's fills (RGBA): at rest as the script's `LaneChip` draws it,
/// and lit in the accent.
const LANE_CHIP_REST: u32 = 0x1a1f2aff;
const LANE_CHIP_HOVER: u32 = 0x232a38ff;
const LANE_CHIP_DOWN: u32 = 0x2b3445ff;
const LANE_CHIP_LIT: u32 = 0x3a7bd5ff;
const LANE_CHIP_LIT_DOWN: u32 = 0x4a8be5ff;

/// A document's line in the dropdown: `NNN Name`, the stem's number and
/// the document's title.
fn doc_label(stem: &str, source: &str) -> String {
    let number: String = stem.chars().take_while(|c| c.is_ascii_digit()).collect();
    let title = effects::seed::preset_title(stem, source);
    if number.is_empty() {
        title
    } else {
        format!("{number} {title}")
    }
}

/// A document's dropdown line with its rating: `NNN Name ★3`, the line
/// alone when it is unrated.
fn rated_label(label: &str, rating: Option<u8>) -> String {
    match rating {
        Some(rating) => format!("{label} ★{rating}"),
        None => label.to_string(),
    }
}

/// BY RATING's order of `visible`: the rated documents first, five stars
/// down to one, then the unrated, each rating in the order `visible` had
/// (the library's, by stem).
fn rated_first(mut visible: Vec<usize>, rating: impl Fn(usize) -> Option<u8>) -> Vec<usize> {
    visible.sort_by_key(|i| std::cmp::Reverse(rating(*i).unwrap_or(0)));
    visible
}

/// The gallery's tempo: `VJFX_BPM`, 122 by default.
fn gallery_bpm() -> f64 {
    std::env::var("VJFX_BPM")
        .ok()
        .and_then(|v| v.parse::<f64>().ok())
        .unwrap_or(122.0)
}

/// The gallery's built-in verse for the `lyrics*` channels (written for the
/// rig — four lines, one per four-beat cycle).
const GALLERY_VERSE: [&str; 4] = [
    "Lights come up over the water",
    "Every voice becomes the beat",
    "Hold the line until the morning",
    "Letters rising from the street",
];

/// Beats per sung line in the synthetic lyric feed.
const GALLERY_LINE_BEATS: f64 = 4.0;

/// The synthetic text feed at beat position `beat`: a pure function of the
/// widget's beat clock, so a capture sweep sees the same text every run.
fn gallery_text_feed(beat: f64, input: &str) -> effects::text_feed::TextFeed {
    use effects::text_feed::{lyric_window, TextFeed};
    let mut feed = TextFeed::default();
    feed.set_line("input", input, 0.0);
    let pos = (beat / GALLERY_LINE_BEATS).max(0.0);
    let cycle = pos.floor() as usize;
    let progress = pos.fract() as f32;
    let n = GALLERY_VERSE.len();
    let current = cycle % n;
    feed.set_line("lyrics", GALLERY_VERSE[current], progress);
    feed.set_line("lyrics_next", GALLERY_VERSE[(current + 1) % n], 0.0);
    let verse: Vec<String> = GALLERY_VERSE.iter().map(|l| l.to_string()).collect();
    let (window, index) = lyric_window(&verse, current, 2, 5);
    feed.set("lyrics_window", window, index);
    // Every word sung so far, one per line: the lines passed plus the words
    // of the current one already reached. Bounded (64 lines) so an hour of
    // gallery does not grow it forever.
    let mut words: Vec<String> = Vec::new();
    for line in 0..cycle.min(64) {
        words.extend(GALLERY_VERSE[line % n].split_whitespace().map(|w| w.to_string()));
    }
    let cur: Vec<&str> = GALLERY_VERSE[current].split_whitespace().collect();
    let reached = ((cur.len() as f32) * progress).ceil() as usize;
    words.extend(cur.iter().take(reached).map(|w| w.to_string()));
    feed.set("lyrics_words", words, 0.0);
    feed.set_line("title", "Effect Gallery", 0.0);
    feed.set_line("artist", "Stage", 0.0);
    feed.set(
        "chat",
        vec![
            "user: make the letters dance".to_string(),
            "assistant: wave mode, lit and extruded".to_string(),
            "user: now paper the tunnel with it".to_string(),
        ],
        0.0,
    );
    feed
}

/// THE PARITY SWEEP (`VJFX_SWEEP=<dir>`, with `VJFX_CAPTURE=<frames>`).
///
/// A self-terminating capture run: load document i, let the widget advance
/// its fixed frame budget and freeze, write one PNG, move on, quit after
/// the last one. Every grab is then a pure function of the document, so
/// two sweeps over two builds compare pixel for pixel — which is how a
/// shader migration proves it changed no look. Existing PNGs are skipped,
/// so an interrupted sweep resumes instead of restarting.
#[derive(Default)]
pub struct Sweep {
    dir: std::path::PathBuf,
    /// Frames still to let pass before asking for this document's grab.
    settle: u32,
    /// Frames spent waiting for the PNG file to appear (bounded).
    waited: u32,
    /// Where the current grab is being written (None = still settling).
    pending: Option<std::path::PathBuf>,
    done: bool,
}

impl App {
    /// Hand the widget this frame's synthetic text feed, keyed on its beat.
    fn update_text_feed(&mut self, cx: &mut Cx) {
        let widget = self.ui.widget(cx, ids!(fx_view));
        let Some(mut view) = widget.borrow_mut::<effects::VjFxView>() else { return };
        let feed = gallery_text_feed(view.beat_position(), &self.input_text);
        view.set_text_feed(&feed);
        if self.bed_off {
            return;
        }
        let bed = self.bed.get_or_insert_with(makepad_audio_reactive::bed::BedPlayer::new);
        let binding = bed.pump(cx, makepad_audio_reactive::bed::BedPlayer::beat_secs(view.beat_position()));
        view.set_audio(binding);
    }

    /// `VJFX_DIR=<dir>` points the gallery at another preset directory —
    /// how the migration measured its own cost, by running ONE binary over
    /// the pre- and post-migration document sets.
    fn docs_dir() -> std::path::PathBuf {
        match std::env::var("VJFX_DIR") {
            Ok(dir) if !dir.is_empty() => std::path::PathBuf::from(dir),
            // The workspace root's documents, two levels above this library.
            _ => std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../resources/effects"),
        }
    }

    fn load_docs(&mut self) {
        let mut docs = Vec::new();
        if let Ok(entries) = std::fs::read_dir(Self::docs_dir()) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.extension().and_then(|e| e.to_str()) == Some("splash") {
                    if let Ok(source) = std::fs::read_to_string(&path) {
                        let name = path
                            .file_stem()
                            .and_then(|s| s.to_str())
                            .unwrap_or("effect")
                            .to_string();
                        docs.push((name, source));
                    }
                }
            }
        }
        docs.sort_by(|a, b| a.0.cmp(&b.0));
        // `VJFX_ONLY=a,b,c` keeps just the documents whose name contains one
        // of the fragments — a one-family sweep instead of the whole
        // library (and a much shorter capture run).
        if let Ok(only) = std::env::var("VJFX_ONLY") {
            let want: Vec<String> = only.split(',').map(|s| s.trim().to_string()).collect();
            docs.retain(|(n, _)| want.iter().any(|w| !w.is_empty() && n.contains(w.as_str())));
        }
        self.lanes = docs.iter().map(|(n, s)| lane_of(n, s)).collect();
        self.labels = docs.iter().map(|(n, s)| doc_label(n, s)).collect();
        self.docs = docs;
        self.ratings = Ratings::load(&effects::ratings::ratings_path(&Self::docs_dir()));
        let table = std::fs::read_to_string(Self::docs_dir().join("colors_used.txt")).unwrap_or_default();
        self.colors_table = colors_table(&table);
    }

    /// The palettes the app saved ([`saved_palettes_path`]), the palette
    /// row's dropdown lines after "document"; none when the file cannot be
    /// read (another makepad home, or no palette saved yet).
    fn load_saved_palettes(&mut self) {
        let path = saved_palettes_path();
        match std::fs::read_to_string(&path) {
            Ok(text) => {
                self.saved = decode_saved(&text);
                log!("effect_gallery: {} saved palettes from {}", self.saved.len(), path.display());
            }
            Err(e) => {
                self.saved = Vec::new();
                log!("effect_gallery: no saved palettes ({}: {e}), the document's own alone", path.display());
            }
        }
    }

    /// The documents the lit lane holds, as indices into `docs` (all of
    /// them when no chip is lit), in the library's order, or BY RATING's
    /// ([`rated_first`]) when it is on.
    fn visible_docs(&self) -> Vec<usize> {
        let visible = (0..self.docs.len())
            .filter(|i| match self.lit {
                Some(lane) => self.lanes[*i] == lane,
                None => true,
            })
            .collect();
        if self.by_rating {
            rated_first(visible, |i| self.ratings.get(&self.docs[i].0))
        } else {
            visible
        }
    }

    /// Light `lane` (or none): the chips show it and the dropdown lists its
    /// documents.
    fn light(&mut self, cx: &mut Cx, lane: Option<Lane>) {
        self.lit = lane;
        self.paint_chips(cx);
        self.fill_pick(cx);
    }

    /// The lit chips in the accent, the others at rest: the lit lane's,
    /// and BY RATING when it is on.
    fn paint_chips(&mut self, cx: &mut Cx) {
        for lane in Lane::ALL {
            self.paint_chip(cx, lane.chip(), self.lit == Some(lane));
        }
        self.paint_chip(cx, id!(sort), self.by_rating);
        self.ui.redraw(cx);
    }

    /// One chip's fills, lit in the accent or at rest.
    fn paint_chip(&mut self, cx: &mut Cx, chip: LiveId, lit: bool) {
        let [rest, hover, focus, down] = if lit {
            [LANE_CHIP_LIT, LANE_CHIP_LIT, LANE_CHIP_LIT, LANE_CHIP_LIT_DOWN]
        } else {
            [LANE_CHIP_REST, LANE_CHIP_HOVER, LANE_CHIP_REST, LANE_CHIP_DOWN]
        };
        let (rest, hover, focus, down) =
            (Vec4f::from_u32(rest), Vec4f::from_u32(hover), Vec4f::from_u32(focus), Vec4f::from_u32(down));
        let mut chip = self.ui.button(cx, &[chip]);
        script_apply_eval!(cx, chip, {
            draw_bg +: {
                color: #(rest)
                color_hover: #(hover)
                color_focus: #(focus)
                color_down: #(down)
            }
        });
    }

    /// The dropdown's lines: the lit lane's documents in the walking order,
    /// each `NNN Name` with ` ★N` when it is rated, on the shown document.
    fn fill_pick(&mut self, cx: &mut Cx) {
        let labels = self
            .visible_docs()
            .iter()
            .map(|i| rated_label(&self.labels[*i], self.ratings.get(&self.docs[*i].0)))
            .collect();
        self.ui.drop_down(cx, ids!(fx_pick)).set_labels(cx, labels);
        self.sync_pick(cx);
    }

    /// The header's stars on the shown document's rating.
    fn paint_stars(&mut self, cx: &mut Cx) {
        let rating = self.docs.get(self.current).and_then(|(stem, _)| self.ratings.get(stem));
        self.ui.label(cx, ids!(stars)).set_text(cx, &effects::ratings::stars(rating));
        self.ui.redraw(cx);
    }

    /// Keys 1 to 5 rate the shown document, 0 (`None`) clears its rating:
    /// on a change the table is written, and the stars, the dropdown's
    /// lines and BY RATING's order follow.
    fn rate(&mut self, cx: &mut Cx, rating: Option<u8>) {
        let Some(stem) = self.docs.get(self.current).map(|(stem, _)| stem.clone()) else { return };
        if self.ratings.get(&stem) == rating {
            return;
        }
        self.ratings.set(&stem, rating);
        let path = effects::ratings::ratings_path(&Self::docs_dir());
        match self.ratings.save(&path) {
            Ok(()) => log!("effect_gallery: rated {stem} {}", rating.map_or("none".to_string(), |r| r.to_string())),
            Err(e) => {
                log!("effect_gallery: cannot write {}: {e}", path.display());
                self.set_status(cx, &format!("{stem}: cannot write the ratings"));
            }
        }
        self.paint_stars(cx);
        self.fill_pick(cx);
    }

    /// The dropdown's face on the shown document.
    fn sync_pick(&mut self, cx: &mut Cx) {
        if let Some(at) = self.visible_docs().iter().position(|i| *i == self.current) {
            self.ui.drop_down(cx, ids!(fx_pick)).set_selected_item(cx, at);
        }
    }

    /// Left/Right (and the scripted `n`/`p`): the next or previous document
    /// in the lit lane, round the end.
    fn step(&mut self, cx: &mut Cx, forward: bool) {
        let visible = self.visible_docs();
        if visible.is_empty() {
            return;
        }
        let n = visible.len();
        let at = match visible.iter().position(|i| *i == self.current) {
            Some(at) if forward => (at + 1) % n,
            Some(at) => (at + n - 1) % n,
            None => 0,
        };
        self.show(cx, visible[at]);
    }

    /// `VJFX_CAPTURE=<frames>` or `<frames>@<dt seconds>` (default step
    /// 1/60 s). Unset = the live free-running clock.
    fn capture_config() -> Option<(f64, u32)> {
        let spec = std::env::var("VJFX_CAPTURE").ok()?;
        let (frames, dt) = match spec.split_once('@') {
            Some((f, d)) => (f, d.parse::<f64>().ok()?),
            None => (spec.as_str(), 1.0 / 60.0),
        };
        Some((dt.clamp(0.0001, 1.0), frames.parse::<u32>().ok()?.clamp(1, 100_000)))
    }

    /// One sweep step, driven off the app's own frame timer. Waits out the
    /// widget's capture budget, asks for the PNG, waits for it to land,
    /// advances — and quits when the library is exhausted.
    fn sweep_step(&mut self, cx: &mut Cx) {
        let Some(sweep) = &mut self.sweep else { return };
        if sweep.done {
            return;
        }
        if let Some(path) = sweep.pending.clone() {
            sweep.waited += 1;
            if !path.exists() && sweep.waited < 240 {
                return;
            }
            if !path.exists() {
                log!("effect_gallery sweep: NO GRAB for {}", path.display());
            }
            sweep.pending = None;
            sweep.waited = 0;
            let next = self.current + 1;
            if next >= self.docs.len() {
                if let Some(sweep) = &mut self.sweep {
                    sweep.done = true;
                }
                log!("effect_gallery sweep: complete ({} documents)", self.docs.len());
                cx.quit();
                return;
            }
            self.sweep_show(cx, next);
            return;
        }
        if sweep.settle > 0 {
            sweep.settle -= 1;
            return;
        }
        // The widget has frozen on its last capture frame: whatever is on
        // screen now is the document's deterministic frame.
        let (name, _) = self.docs[self.current].clone();
        let path = sweep.dir.join(format!("{name}.png"));
        sweep.pending = Some(path.clone());
        cx.capture_next_frame_to_file(path);
    }

    /// Load document `index` for the sweep, skipping any already grabbed.
    fn sweep_show(&mut self, cx: &mut Cx, index: usize) {
        let mut index = index;
        let (budget, dir) = match &self.sweep {
            Some(s) => (Self::capture_config().map(|c| c.1).unwrap_or(90), s.dir.clone()),
            None => return,
        };
        while index < self.docs.len() {
            let name = self.docs[index].0.clone();
            if !dir.join(format!("{name}.png")).exists() {
                break;
            }
            index += 1;
        }
        if index >= self.docs.len() {
            if let Some(sweep) = &mut self.sweep {
                sweep.done = true;
            }
            log!("effect_gallery sweep: complete (nothing left to grab)");
            cx.quit();
            return;
        }
        self.show(cx, index);
        if let Some(sweep) = &mut self.sweep {
            // The widget freezes after `budget` frames; a small margin
            // covers the load frame and the compositor catching up.
            sweep.settle = budget + 12;
            sweep.waited = 0;
            sweep.pending = None;
        }
    }

    fn show(&mut self, cx: &mut Cx, index: usize) {
        if self.docs.is_empty() {
            self.ui
                .label(cx, ids!(fx_name))
                .set_text(cx, "no documents in resources/effects");
            return;
        }
        self.current = index % self.docs.len();
        // A document shown from outside the lit lane (the `g<name>` jump,
        // the perf walk) lights its own lane; the dropdown follows it.
        match self.lit {
            Some(lane) if self.lanes[self.current] != lane => {
                let lane = self.lanes[self.current];
                self.light(cx, Some(lane));
            }
            _ => self.sync_pick(cx),
        }
        let (key, source) = self.docs[self.current].clone();
        let widget = self.ui.widget(cx, ids!(fx_view));
        let Some(mut view) = widget.borrow_mut::<effects::VjFxView>() else {
            return;
        };
        let bpm = gallery_bpm();
        view.set_bpm(bpm);
        // DETERMINISTIC CAPTURE (the parity harness): `VJFX_CAPTURE=<frames>`
        // — optionally `<frames>@<dt>` — makes the widget advance by a fixed
        // step for exactly that many frames after the load and then freeze,
        // so a grab is a pure function of the document. This is what a
        // before/after migration sweep compares; without it the wall clock
        // decides what is on screen and no two grabs match.
        view.set_capture(Self::capture_config());
        // LOAD COST: document eval + hook-object build + engine build. The
        // shader itself compiles lazily on first draw, so this is the CPU
        // half of "what does a document with its own shader cost?".
        let t0 = std::time::Instant::now();
        let result = view.set_effect_source(cx, &key, &source);
        let load_ms = t0.elapsed().as_secs_f64() * 1000.0;
        // A document that does not load shows nothing, not the one before
        // it under its name (a grab of it would be the previous document's).
        if result.is_err() {
            view.clear_effect(cx);
        }
        // THE DIAL ROW's working list: the document's dials in its order,
        // every knob at its default and untouched, so the document's own
        // bindings show until a knob moves.
        self.dials = if result.is_ok() { view.dials().to_vec() } else { Vec::new() };
        self.dial_values = [0.0; effects::expr::USER_SLOTS];
        self.dial_touched = [false; effects::expr::USER_SLOTS];
        for dial in &self.dials {
            if let Some(value) = self.dial_values.get_mut(dial.index) {
                *value = dial.default;
            }
        }
        // THE DIAL LEVER (`VJFX_DIALS=p0,p1,..,p11`, up to twelve, each a
        // 0..1 float or `-` to leave that dial at the document's default):
        // pins the user dials for this run, so a capture sweep can
        // photograph one dial at its extremes and JUDGE whether the range
        // is a real creative spectrum or a nothing-to-slow shrug. A pinned
        // slot is a touched knob at that value.
        if let Ok(spec) = std::env::var("VJFX_DIALS") {
            for (i, part) in spec.split(',').take(effects::expr::USER_SLOTS).enumerate() {
                if let Ok(v) = part.trim().parse::<f32>() {
                    self.dial_values[i] = v.clamp(0.0, 1.0);
                    self.dial_touched[i] = true;
                }
            }
        }
        view.set_user_override(self.user_override());
        // THE PALETTE ROW: the document's own colours, nothing over them
        // (the view keeps an override across a load, so it lets go here).
        self.doc_palette = match result {
            Ok(_) => view.document_palette().unwrap_or_default(),
            Err(_) => Default::default(),
        };
        self.color_over = None;
        view.set_color_override(None);
        // THE WIPE ROW: the document's own wipe (the view keeps the host's
        // across a load too, so it lets go here as well).
        self.wipe_over = None;
        view.set_wipe(None);
        // THE TRANSITION ROW: no run, and the mix at deck A, or where a
        // `VJFX_DIALS` pin of the lever puts it (a premix transition's
        // lever on its A half).
        self.two_decks = result.is_ok() && view.wants_deck_inputs();
        self.auto = None;
        let lever = effects::doc::HOST_LEVER;
        self.mix = match self.dial_touched[lever] {
            true if self.two_decks => self.dial_values[lever],
            true => self.dial_values[lever] * 0.5,
            false => 0.0,
        };
        // THE VIEW LEVER (`VJFX_VIEW=yaw,pitch,roll,pan_x,pan_y[,zoom]`,
        // radians and eye-to-target distances, then the ZOOM the gizmo's
        // dolly moves, 0.5..2): the deck gizmo's view override and zoom for
        // the shown document, for capture proofs. Missing or malformed
        // fields are 0 (the zoom 1); a document without a camera (`2d`)
        // takes the roll, the pan and the zoom as its flat view.
        if let Ok(spec) = std::env::var("VJFX_VIEW") {
            let mut v = [0.0f32; 5];
            for (i, part) in spec.split(',').take(5).enumerate() {
                v[i] = part.trim().parse::<f32>().unwrap_or(0.0);
            }
            let zoom = spec.split(',').nth(5).and_then(|z| z.trim().parse::<f32>().ok()).unwrap_or(1.0);
            view.set_zoom(zoom);
            view.set_view_override(Some(effects::view_gizmo::ViewOverride {
                yaw: v[0],
                pitch: v[1],
                roll: v[2],
                pan_x: v[3],
                pan_y: v[4],
            }));
            log!("effect_gallery: VJFX_VIEW {:?} zoom {} on {} (3d: {}, 2d: {})", view.view_override(), zoom, key, view.is_3d(), view.is_2d());
        }
        // THE WIPE LEVER (`VJFX_WIPE=<gradient wipe png>`): the gradient wipe a
        // document that reads one takes, as Stage's mixer WIPE row gives it
        // (Grid Shift's GRADIENT drive, Time Wipe's time; over the WIPE row's
        // wipe by name), for capture proofs. An unreadable file is logged and
        // the document's own wipe stays.
        if let Ok(path) = std::env::var("VJFX_WIPE") {
            match effects::gradient_wipe::read_file(std::path::Path::new(&path)) {
                Ok(wipe) => view.set_wipe_image(Some(std::sync::Arc::new(wipe))),
                Err(e) => log!("effect_gallery: VJFX_WIPE {path}: {e}"),
            }
        }
        // THE INPUT SLOTS ([`Self::bind_inputs`]): slot A on input 0, and a
        // transition's two decks (a transition renders BLACK with nothing
        // bound).
        self.bind_inputs(cx, &mut view, &key);
        // Otherwise texture-input docs get the runtime's built-in animated
        // fallback automatically — the gallery binds nothing, and unbinds
        // what it bound for the document before (the inputs are the host's
        // and stay bound across loads: a transition's deck stand-ins would
        // otherwise feed every later document).
        // THE CLOCK LEVERS, each on its own clock: run time held (the view's
        // own clock keeps the beat running unless that is held too), the
        // beat held, and the cycle handed in at the asked phase exactly as
        // a touched deck transport hands it.
        if result.is_ok() && self.holds.any() {
            let h = self.holds;
            view.hold_run_time(h.time);
            if let Some(beat) = h.beat {
                view.set_beat(beat, bpm);
            }
            let period = view.loop_secs();
            if let (Some(phase), Some(period)) = (h.cycle, period) {
                view.set_cycle(Some(effects::timeline::FxFeed { secs: phase * period, dir: 1.0 }));
            }
            log!(
                "effect_gallery: holds on {}: run time {:?}, beat {:?} at {} bpm, cycle {:?} {}",
                key,
                h.time,
                h.beat,
                bpm,
                h.cycle,
                match period {
                    Some(p) => format!("of a {p} s cycle"),
                    None => "(the document has no cycle)".to_string(),
                }
            );
        }
        let loaded = result.is_ok();
        let (title, status) = match result {
            Ok(_) => (
                format!("[{}/{}] {}", self.current + 1, self.docs.len(), key),
                view.status.clone(),
            ),
            Err(e) => (format!("[{}/{}] {} FAILED", self.current + 1, self.docs.len(), key), e),
        };
        drop(view);
        log!("effect_gallery: {} — {} [load {:.2} ms]", title, status, load_ms);
        self.ui.label(cx, ids!(fx_name)).set_text(cx, &title);
        self.ui.label(cx, ids!(fx_status)).set_text(cx, &status);
        // The text feed follows the view's beat, which a load restarts:
        // hand the document the feed of its own first beat, not the one
        // computed for the document before it this frame.
        self.update_text_feed(cx);
        self.paint_stars(cx);
        self.lay_dials(cx);
        self.lay_trans(cx);
        self.lay_palette(cx, loaded);
        self.lay_wipe(cx, loaded);
    }

    /// The view's user overrides from the working values: a touched slot
    /// is `Some(value)`, an untouched one `None`, so the document's own
    /// binding shows there.
    fn user_override(&self) -> [Option<f32>; effects::expr::USER_SLOTS] {
        std::array::from_fn(|slot| self.dial_touched[slot].then_some(self.dial_values[slot]))
    }

    /// Hand the view the working values ([`Self::user_override`]).
    fn apply_dials(&mut self, cx: &mut Cx) {
        let over = self.user_override();
        let widget = self.ui.widget(cx, ids!(fx_view));
        if let Some(mut view) = widget.borrow_mut::<effects::VjFxView>() {
            view.set_user_override(over);
        };
    }

    /// THE POINTER: the hover over the picture as a uv on it, for the effects
    /// that read it (Grid Shift's MOUSE drive). Once a frame: the view takes
    /// the move between two frames, so a pointer at rest pushes nothing. A
    /// sweep never has one, so its grabs never depend on where a hand is.
    fn feed_pointer(&mut self, cx: &mut Cx) {
        let widget = self.ui.widget(cx, ids!(fx_view));
        let rect = widget.area().rect(cx);
        let at = self
            .hover
            .filter(|a| self.sweep.is_none() && rect.size.x > 0.0 && rect.size.y > 0.0 && rect.contains(*a))
            .map(|a| [((a.x - rect.pos.x) / rect.size.x) as f32, ((a.y - rect.pos.y) / rect.size.y) as f32]);
        if let Some(mut view) = widget.borrow_mut::<effects::VjFxView>() {
            view.set_pointer(at);
        };
    }

    /// The knob row from the working list: cell k shows dial k (its name,
    /// its knob at the slot's working value, CARD on the first three), and
    /// the cells past the list hide.
    fn lay_dials(&mut self, cx: &mut Cx) {
        for (k, cell) in DIAL_CELLS.iter().enumerate() {
            let dial = self.dials.get(k);
            self.ui.view(cx, &[*cell]).set_visible(cx, dial.is_some());
            let Some(dial) = dial else { continue };
            self.ui.label(cx, &[*cell, id!(name)]).set_text(cx, &effects::doc::shown_dial_name(&dial.label));
            let value = self.dial_values.get(dial.index).copied().unwrap_or(dial.default);
            self.ui.slider(cx, &[*cell, id!(knob)]).set_value(cx, value as f64);
            let card = if k < CARD_KNOBS { "CARD" } else { "" };
            self.ui.label(cx, &[*cell, id!(card)]).set_text(cx, card);
        }
        self.ui.redraw(cx);
    }

    /// THE TRANSITION ROW: shown on a transition (never in a sweep), the
    /// mixer at the mix, DURATION and EASE at their knobs.
    fn lay_trans(&mut self, cx: &mut Cx) {
        let transition = self.lanes.get(self.current) == Some(&Lane::Transition) && self.sweep.is_none();
        self.ui.view(cx, ids!(trans_row)).set_visible(cx, transition);
        self.ui.slider(cx, ids!(mix)).set_value(cx, self.mix as f64);
        self.ui.slider(cx, ids!(duration)).set_value(cx, self.duration_knob as f64);
        self.ui.slider(cx, ids!(ease)).set_value(cx, self.ease_knob as f64);
        self.ui.label(cx, ids!(duration_label)).set_text(cx, &duration_label(self.duration_knob));
        self.ui.redraw(cx);
    }

    /// The mix to `mix`: the lever (p3) through the override, as a touched
    /// slot ([`transition_lever`]), and the mixer slider when `slider` (a
    /// run moves it; a hand on it has already).
    fn set_mix(&mut self, cx: &mut Cx, mix: f32, slider: bool) {
        self.mix = mix.clamp(0.0, 1.0);
        let lever = effects::doc::HOST_LEVER;
        self.dial_values[lever] = transition_lever(self.mix, self.two_decks);
        self.dial_touched[lever] = true;
        self.apply_dials(cx);
        if slider {
            self.ui.slider(cx, ids!(mix)).set_value(cx, self.mix as f64);
        }
    }

    /// AUTOMIX: a run from the mix to [`automix_target`], over the
    /// DURATION knob's time along the EASE knob, from this frame on.
    fn start_automix(&mut self, cx: &mut Cx) {
        let to = automix_target(self.mix, self.auto.as_ref());
        let run = AutoMix {
            from: self.mix,
            to,
            started: self.frame_time,
            duration: effects::automix::duration_secs(self.duration_knob),
            ease: self.ease_knob,
        };
        log!("effect_gallery: automix {:.3} to {} over {:.2} s, ease {:.2}", run.from, run.to, run.duration, run.ease);
        self.auto = Some(run);
        self.step_automix(cx);
    }

    /// One frame of the AUTOMIX run: its mix into the slider and the
    /// lever, and the run done once it has arrived.
    fn step_automix(&mut self, cx: &mut Cx) {
        let Some(run) = self.auto else { return };
        let (mix, arrived) = run.value(self.frame_time);
        self.set_mix(cx, mix, true);
        if arrived {
            self.auto = None;
            log!("effect_gallery: automix arrived at {mix}");
        }
    }

    /// THE PALETTE ROW: shown when the shown document (`loaded`) draws with
    /// any of its colours ([`draws_colors`]), never in a sweep; the
    /// dropdown on "document" with the saved palettes after it, the
    /// swatches and the hex field on the document's colours.
    fn lay_palette(&mut self, cx: &mut Cx, loaded: bool) {
        let coloured = self.docs.get(self.current).is_some_and(|(_, source)| draws_colors(&self.colors_table, source));
        let shown = loaded && coloured && self.sweep.is_none();
        self.ui.view(cx, ids!(palette_row)).set_visible(cx, shown);
        // A field left focused would keep the keys from the next document.
        if self.ui.widget(cx, ids!(hex)).key_focus(cx) {
            cx.set_key_focus(Area::Empty);
        }
        let mut labels = vec!["document".to_string()];
        labels.extend(self.saved.iter().map(|(name, _)| name.clone()));
        let pick = self.ui.drop_down(cx, ids!(palette_pick));
        pick.set_labels(cx, labels);
        pick.set_selected_item(cx, 0);
        self.paint_swatches(cx);
    }

    /// The colours drawn now: the override, else the document's own.
    fn palette_now(&self) -> [Vec4f; 4] {
        self.color_over.unwrap_or(self.doc_palette)
    }

    /// Each swatch's face in its colour, its name in black or white over
    /// it, and the hex field on the chosen swatch's colour.
    fn paint_swatches(&mut self, cx: &mut Cx) {
        const INK_DARK: u32 = 0x05060aff;
        const INK_LIGHT: u32 = 0xf0f4ffff;
        for (color, swatch) in self.palette_now().into_iter().zip(SWATCHES) {
            let fill = effects::palette::opaque(color);
            let ink = Vec4f::from_u32(if effects::palette::oklch(fill)[0] > 0.6 { INK_DARK } else { INK_LIGHT });
            let mut button = self.ui.button(cx, &[swatch]);
            script_apply_eval!(cx, button, {
                draw_bg +: {
                    color: #(fill)
                    color_hover: #(fill)
                    color_focus: #(fill)
                    color_down: #(fill)
                }
                draw_text +: {
                    color: #(ink)
                    color_hover: #(ink)
                    color_focus: #(ink)
                    color_down: #(ink)
                }
            });
        }
        let color = self.palette_now()[self.swatch];
        self.ui.label(cx, ids!(hex_label)).set_text(cx, SWATCH_NAMES[self.swatch]);
        self.ui.text_input(cx, ids!(hex)).set_text(cx, &hex_word(color));
        self.ui.redraw(cx);
    }

    /// Draw with `colors` from now on: the view's override, let go when
    /// they are the document's own; the swatches follow.
    fn set_palette(&mut self, cx: &mut Cx, colors: [Vec4f; 4]) {
        let own = colors.iter().zip(self.doc_palette).all(|(color, doc)| same_rgb(*color, doc));
        self.color_over = (!own).then_some(colors);
        let widget = self.ui.widget(cx, ids!(fx_view));
        if let Some(mut view) = widget.borrow_mut::<effects::VjFxView>() {
            view.set_color_override(self.color_over);
        };
        self.paint_swatches(cx);
    }

    /// The dropdown's line `at`: the document's own colours (0), or the
    /// saved palette after it over its effect's own colours
    /// ([`hand_colors`]).
    fn pick_palette(&mut self, cx: &mut Cx, at: usize) {
        let colors = match at.checked_sub(1).and_then(|k| self.saved.get(k)) {
            Some((name, palette)) => hand_colors(self.effect_palette(name), palette),
            None => self.doc_palette,
        };
        log!("effect_gallery: palette {} on: {}", at, colors.map(hex_word).join(" "));
        self.set_palette(cx, colors);
    }

    /// The effect `name`'s own colours: the shown document's as the view
    /// read them, another's as its text declares them (the document
    /// default for those it leaves out, or for an effect not found).
    fn effect_palette(&self, name: &str) -> [Vec4f; 4] {
        if self.docs.get(self.current).is_some_and(|(stem, _)| stem == name) {
            return self.doc_palette;
        }
        let source = match self.docs.iter().find(|(stem, _)| stem == name) {
            Some((_, source)) => Some(source.clone()),
            None => std::fs::read_to_string(Self::docs_dir().join(format!("{name}.splash"))).ok(),
        };
        source.as_deref().and_then(effects::palette::declared_palette).unwrap_or(FxPalette::DOCUMENT_DEFAULT).0
    }

    /// A press on swatch `swatch`: its colour in the hex field, the field
    /// focused with its text chosen, so what is typed next replaces it.
    fn choose_swatch(&mut self, cx: &mut Cx, swatch: usize) {
        self.swatch = swatch;
        self.paint_swatches(cx);
        let hex = self.ui.widget(cx, ids!(hex));
        hex.set_key_focus(cx);
        if let Some(mut input) = hex.borrow_mut::<TextInput>() {
            input.select_all(cx);
        };
    }

    /// Enter in the hex field: the chosen swatch's colour set to the one
    /// typed; anything else leaves it, and the status line says so.
    fn type_hex(&mut self, cx: &mut Cx, text: &str) {
        let Some(color) = parse_hex_word(text) else {
            self.set_status(cx, &format!("not a colour: {} (#xrrggbb)", text.trim()));
            self.paint_swatches(cx);
            return;
        };
        let mut colors = self.palette_now();
        colors[self.swatch] = color;
        log!("effect_gallery: colour {} is {}", SWATCH_NAMES[self.swatch], hex_word(color));
        self.set_palette(cx, colors);
    }

    /// THE WIPE ROW: shown when the shown document (`loaded`) has a
    /// `wipe:` line (`doc_edit::has_wipe_line`, the line SAVE writes),
    /// never in a sweep; the combobox on the wipe the view shows. The
    /// status line says when the document names a wipe the folder lacks,
    /// or when the folder has none yet.
    fn lay_wipe(&mut self, cx: &mut Cx, loaded: bool) {
        let declared = self.docs.get(self.current).is_some_and(|(_, source)| effects::doc_edit::has_wipe_line(source));
        self.wipe_shown = loaded && declared && self.sweep.is_none();
        self.ui.view(cx, ids!(wipe_row)).set_visible(cx, self.wipe_shown);
        if !self.wipe_shown {
            return;
        }
        let status = match self.fill_wipes(cx) {
            Some(name) => format!("{name}: not in the wipes folder"),
            None if self.wipe_labels.len() < 2 => "no wipes yet: drop a lab export on the window".to_string(),
            None => String::new(),
        };
        self.set_wipe_status(cx, &status);
    }

    /// The combobox's lines from the wipes folder as it is now
    /// ([`NO_WIPE`], then each wipe's name), on the wipe the view shows. A
    /// name the folder lacks comes back, and the face shows none, as the
    /// picture does.
    fn fill_wipes(&mut self, cx: &mut Cx) -> Option<String> {
        let names = with_library(|library| {
            library.scan();
            library.names()
        });
        let widget = self.ui.widget(cx, ids!(fx_view));
        let shown = widget.borrow::<effects::VjFxView>().and_then(|view| view.wipe_name());
        let mut labels = vec![NO_WIPE.to_string()];
        labels.extend(names);
        // Looked for past the first line, so a wipe that is called "none"
        // is still its own line.
        let at = shown.as_ref().and_then(|name| labels.iter().skip(1).position(|label| label == name)).map_or(0, |k| k + 1);
        let pick = self.ui.combo_box(cx, ids!(wipe_pick));
        pick.set_labels(cx, labels.clone());
        pick.set_selected_item(cx, at);
        self.wipe_labels = labels;
        self.ui.redraw(cx);
        shown.filter(|_| at == 0)
    }

    /// The combobox's line `at` picked: that wipe in the document's place,
    /// [`NO_WIPE`] none.
    fn pick_wipe(&mut self, cx: &mut Cx, at: usize) {
        let name = match (at, self.wipe_labels.get(at)) {
            (_, None) => return,
            (0, _) => String::new(),
            (_, Some(name)) => name.clone(),
        };
        self.set_wipe_over(cx, name);
        self.set_wipe_status(cx, "");
    }

    /// Show the wipe `name` ("" none) in the document's place from now on
    /// (the view's `set_wipe`), kept for SAVE.
    fn set_wipe_over(&mut self, cx: &mut Cx, name: String) {
        log!("effect_gallery: wipe {}", if name.is_empty() { NO_WIPE } else { name.as_str() });
        let widget = self.ui.widget(cx, ids!(fx_view));
        if let Some(mut view) = widget.borrow_mut::<effects::VjFxView>() {
            view.set_wipe(Some(name.clone()));
        };
        self.wipe_over = Some(name);
        self.ui.redraw(cx);
    }

    fn set_wipe_status(&mut self, cx: &mut Cx, text: &str) {
        self.ui.label(cx, ids!(wipe_status)).set_text(cx, text);
        self.ui.redraw(cx);
    }

    /// OPEN…: the file dialog for a lab export. Its answer comes back as an
    /// action and is imported as a drop is ([`Self::import_wipes`]).
    fn open_wipe_dialog(&mut self, cx: &mut Cx) {
        let dialog = FileDialog::new()
            .set_id(WIPE_DIALOG)
            .set_title("A gradient wipe from the lab".to_string())
            .add_filter("Gradient wipes".into(), vec!["png".into()]);
        cx.open_select_file_dialog(dialog);
    }

    /// Copy each of `paths` into the wipes folder (`WipeLibrary::import`,
    /// which takes a lab export only and never writes over a wipe). On a
    /// document with the WIPE row the last one taken is picked and the
    /// row's status says what came in and what was refused; elsewhere the
    /// header's status line says it.
    fn import_wipes(&mut self, cx: &mut Cx, paths: &[std::path::PathBuf]) {
        let mut added: Vec<String> = Vec::new();
        let mut said: Vec<String> = Vec::new();
        for path in paths {
            match with_library(|library| library.import(path)) {
                Ok(name) => {
                    log!("effect_gallery: wipe {name} imported from {}", path.display());
                    added.push(name);
                }
                Err(e) => {
                    log!("effect_gallery: wipe refused: {e}");
                    said.push(e);
                }
            }
        }
        if !added.is_empty() {
            said.insert(0, format!("added {}", added.join(", ")));
        }
        let said = said.join("; ");
        if !self.wipe_shown {
            self.set_status(cx, &said);
            return;
        }
        if let Some(name) = added.last() {
            self.set_wipe_over(cx, name.clone());
        }
        self.fill_wipes(cx);
        self.set_wipe_status(cx, &said);
    }

    /// A `.png` dragged over the window is taken as a copy; dropped, the
    /// `.png` files go to [`Self::import_wipes`] and the drop is marked
    /// handled. Other files are not the gallery's.
    fn handle_wipe_drop(&mut self, cx: &mut Cx, event: &Event) {
        let pngs = |items: &[DragItem]| -> Vec<std::path::PathBuf> {
            items
                .iter()
                .filter_map(|item| match item {
                    DragItem::FilePath { path, internal_id: None } => Some(std::path::PathBuf::from(path)),
                    _ => None,
                })
                .filter(|path| path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("png")))
                .collect()
        };
        match event {
            Event::Drag(drag) if !pngs(&drag.items).is_empty() => {
                let mut handled = drag.handled.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                if !*handled {
                    *handled = true;
                    *drag.response.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = DragResponse::Copy;
                }
            }
            Event::Drop(dropped) => {
                let paths = pngs(&dropped.items);
                if paths.is_empty() {
                    return;
                }
                {
                    let mut handled = dropped.handled.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                    if *handled {
                        return;
                    }
                    *handled = true;
                }
                self.import_wipes(cx, &paths);
            }
            _ => {}
        }
    }

    /// Whether the WIPE row's combobox has the keys: its list is open, or
    /// the text field drawn inside it holds the key focus (a press there
    /// takes it, and typing opens the list).
    fn wipe_pick_has_keys(&self, cx: &mut Cx) -> bool {
        if !self.wipe_shown {
            return false;
        }
        if self.ui.combo_box(cx, ids!(wipe_pick)).is_open() {
            return true;
        }
        let focus = cx.key_focus();
        if focus == Area::Empty {
            return false;
        }
        let field = self.ui.widget(cx, ids!(wipe_pick)).area().rect(cx);
        field.size.x > 0.0 && field.contains(focus.rect(cx).center())
    }

    fn set_status(&mut self, cx: &mut Cx, text: &str) {
        self.ui.label(cx, ids!(fx_status)).set_text(cx, text);
        self.ui.redraw(cx);
    }

    /// SAVE: the shown document's `dials:` block rewritten from the working
    /// list, in its order, each default the knob's value (a knob that never
    /// moved keeps its default as written, a moved one to three places)
    /// (`doc_edit::rewrite_dials`), and, while the palette row's colours
    /// are not the document's own, its four colour lines written from them
    /// on the same text (`doc_edit::rewrite_colors`), and the WIPE row's
    /// pick into its `wipe:` line (`doc_edit::rewrite_wipe`); every other
    /// byte and the file's own line ending kept; then the document reloads
    /// from the file. A document without a `dials:` block keeps its dials
    /// as written, one with no colour line and no `category:` or `engine:`
    /// line to put them after keeps its colours, and the status line says
    /// which.
    fn save_document(&mut self, cx: &mut Cx) {
        let Some(stem) = self.docs.get(self.current).map(|(stem, _)| stem.clone()) else { return };
        let colors = self.color_over;
        let wipe = self.wipe_over.clone();
        if self.dials.is_empty() && colors.is_none() && wipe.is_none() {
            self.set_status(cx, &format!("{stem}: no dials to save, nothing written"));
            return;
        }
        let path = Self::docs_dir().join(format!("{stem}.splash"));
        let source = match std::fs::read_to_string(&path) {
            Ok(source) => source,
            Err(e) => {
                log!("effect_gallery: cannot read {}: {e}", path.display());
                self.set_status(cx, &format!("{stem}: cannot read the file, nothing written"));
                return;
            }
        };
        let list: Vec<effects::doc::DialDecl> = self
            .dials
            .iter()
            .map(|dial| {
                let touched = self.dial_touched.get(dial.index).copied().unwrap_or(false);
                let default = if touched { (self.dial_values[dial.index] * 1000.0).round() / 1000.0 } else { dial.default };
                effects::doc::DialDecl { label: dial.label.clone(), index: dial.index, default }
            })
            .collect();
        // The dials, then the colours, on the same text; what the text has
        // no place for is kept as written: (why, what).
        let mut saved = source;
        let mut wrote = false;
        let mut kept: Vec<(&str, &str)> = Vec::new();
        if !list.is_empty() {
            match effects::doc_edit::rewrite_dials(&saved, &list) {
                Some(text) => (saved, wrote) = (text, true),
                None => kept.push(("no dials block", "the dials")),
            }
        }
        if let Some(colors) = colors {
            if colors_have_a_place(&saved) {
                saved = effects::doc_edit::rewrite_colors(&saved, colors.map(effects::palette::to_rgba));
                wrote = true;
            } else {
                kept.push(("no colour line nor a category or engine line", "the colours"));
            }
        }
        // The WIPE row shows only on a document with a `wipe:` line, so a
        // pick always has its line; the check stays for a file edited on
        // disk since it was shown.
        if let Some(name) = &wipe {
            match effects::doc_edit::rewrite_wipe(&saved, name) {
                Some(text) => (saved, wrote) = (text, true),
                None => kept.push(("no wipe line", "the wipe")),
            }
        }
        if !wrote {
            let why = kept.iter().map(|(why, _)| *why).collect::<Vec<_>>().join(" and ");
            log!("effect_gallery: {stem} has {why}, nothing written");
            self.set_status(cx, &format!("{stem} has {why}: nothing written"));
            return;
        }
        if let Err(e) = std::fs::write(&path, &saved) {
            log!("effect_gallery: cannot write {}: {e}", path.display());
            self.set_status(cx, &format!("{stem}: cannot write the file"));
            return;
        }
        let note = match kept.first() {
            Some((why, what)) => format!(" ({what} not: it has {why})"),
            None => String::new(),
        };
        log!("effect_gallery: saved {stem}{note}");
        self.reload_document(cx);
        self.set_status(cx, &format!("saved {stem}{note}"));
    }

    /// The shown document again from its file (SAVE's reload, REVERT): the
    /// knobs go back to its defaults in its order, nothing touched (the
    /// `VJFX_DIALS` pins apart).
    fn reload_document(&mut self, cx: &mut Cx) {
        let at = self.current;
        let Some(stem) = self.docs.get(at).map(|(stem, _)| stem.clone()) else { return };
        let path = Self::docs_dir().join(format!("{stem}.splash"));
        match std::fs::read_to_string(&path) {
            Ok(source) => self.docs[at].1 = source,
            Err(e) => log!("effect_gallery: cannot read {}: {e}", path.display()),
        }
        self.show(cx, at);
    }

    /// The gallery's settings file: `local/vjfx/gallery.txt` under the
    /// makepad workspace root, five levels above this library (the
    /// `/local` folder is git-ignored; the first save makes the file).
    fn state_path() -> std::path::PathBuf {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../../..");
        effects::gallery_state::state_path(&root)
    }

    /// The input slots at start: `VJFX_INPUT` is slot A for this run (and
    /// never written), else the settings file's slot A; slot B is the
    /// file's. A sweep (`sweep`) reads no settings, so its grabs bind what
    /// they always did.
    fn load_slots(&mut self, cx: &mut Cx, sweep: bool) {
        if !sweep {
            self.state = GalleryState::load(&Self::state_path());
        }
        let input = std::env::var("VJFX_INPUT").ok().filter(|p| !p.is_empty()).map(std::path::PathBuf::from);
        let paths = [input.or_else(|| self.state.slot_a.clone()), self.state.slot_b.clone()];
        for (slot, path) in paths.into_iter().enumerate() {
            let Some(path) = path else { continue };
            match self.load_slot(cx, slot, &path) {
                Ok(()) => log!("effect_gallery: slot {} is {}", SLOT_NAMES[slot], path.display()),
                Err(e) => log!("effect_gallery: slot {} {}: {e}", SLOT_NAMES[slot], path.display()),
            }
        }
    }

    /// Decode the picture at `path` into slot `slot` (0 A, 1 B). On a read
    /// or decode failure the slot keeps what it had and the reason comes
    /// back.
    fn load_slot(&mut self, cx: &mut Cx, slot: usize, path: &std::path::Path) -> Result<(), String> {
        let bytes = std::fs::read(path).map_err(|e| format!("cannot read it: {e}"))?;
        let image = decode_image_from_data(&bytes).map_err(|e| format!("cannot decode it: {e:?}"))?;
        self.slot_tex[slot] = Some(image.into_new_texture(cx));
        Ok(())
    }

    /// Decode the footage folder once: its jpg/png files by name, at most
    /// 600, every frame the first one's size.
    fn load_footage(&mut self, cx: &mut Cx, dir: &str) {
        let mut paths: Vec<std::path::PathBuf> = match std::fs::read_dir(dir) {
            Ok(entries) => entries
                .filter_map(|e| e.ok().map(|e| e.path()))
                .filter(|p| p.extension().and_then(|x| x.to_str()).is_some_and(|x| matches!(x.to_ascii_lowercase().as_str(), "jpg" | "jpeg" | "png")))
                .collect(),
            Err(e) => {
                log!("VJFX_INPUT_FRAMES {dir}: {e}");
                return;
            }
        };
        paths.sort();
        if paths.len() > 600 {
            log!("VJFX_INPUT_FRAMES {dir}: {} files, using the first 600", paths.len());
            paths.truncate(600);
        }
        for path in &paths {
            let decoded = std::fs::read(path).map_err(|e| format!("{e}")).and_then(|bytes| decode_image_from_data(&bytes).map_err(|e| format!("{e:?}")));
            match decoded {
                Ok(buf) => {
                    if let Some((w, h, _)) = self.footage.first() {
                        if (*w, *h) != (buf.width, buf.height) {
                            log!("VJFX_INPUT_FRAMES {}: {}x{}, not {w}x{h} -- skipped", path.display(), buf.width, buf.height);
                            continue;
                        }
                    }
                    self.footage.push((buf.width, buf.height, buf.data));
                }
                Err(e) => log!("VJFX_INPUT_FRAMES {}: {e}", path.display()),
            }
        }
        if let Some((w, h, data)) = self.footage.first() {
            self.footage_tex = Some(Texture::new_with_format(
                cx,
                TextureFormat::VecBGRAu8_32 { width: *w, height: *h, data: Some(data.clone()), updated: TextureUpdated::Full },
            ));
            log!("VJFX_INPUT_FRAMES {dir}: {} frames of {w}x{h}", self.footage.len());
        } else {
            log!("VJFX_INPUT_FRAMES {dir}: no frames ({} jpg/png files found, none decoded)", paths.len());
        }
    }

    /// Bind the input slots on the shown document `key`. Slot A's picture
    /// goes on input 0 of every effect. A two-deck transition takes slot A
    /// as deck A and slot B as deck B, and where a slot is empty the deck
    /// stand-in the thumbnail renderer uses (a transition with nothing
    /// bound is a BLACK frame, and a black grab reads as a broken
    /// document); a premix transition without slot A gets one
    /// mid-dissolve frame of the stand-ins on input 0. In a sweep deck A
    /// stays the stand-in under `VJFX_INPUT`, as it always was.
    fn bind_inputs(&mut self, cx: &mut Cx, view: &mut effects::VjFxView, key: &str) {
        // Footage lever: VJFX_INPUT_FRAMES=<dir> plays a folder of frames
        // on input 0 (the frame tick picks the frame), ahead of slot A.
        if !self.footage_read {
            self.footage_read = true;
            if let Ok(dir) = std::env::var("VJFX_INPUT_FRAMES") {
                if !dir.is_empty() {
                    self.load_footage(cx, &dir);
                }
            }
        }
        if let Some(tex) = &self.footage_tex {
            view.set_input_texture(0, Some(tex.clone()));
            self.footage_shown = None;
            if !view.wants_deck_inputs() {
                return;
            }
        }
        if let Some(tex) = &self.slot_tex[0] {
            view.set_input_texture(0, Some(tex.clone()));
        }
        if view.wants_deck_inputs() {
            let a = match &self.slot_tex[0] {
                Some(tex) if self.sweep.is_none() => tex.clone(),
                _ => gallery_deck_pattern(cx, &mut self.trans_tex[0], 0.0),
            };
            let b = match &self.slot_tex[1] {
                Some(tex) => tex.clone(),
                None => gallery_deck_pattern(cx, &mut self.trans_tex[1], 1.0),
            };
            view.set_input_texture(0, Some(a));
            view.set_input_texture(1, Some(b));
        } else {
            if effects::seed::is_transition_preset(key) && self.slot_tex[0].is_none() {
                let premix = gallery_deck_pattern(cx, &mut self.trans_tex[2], 0.5);
                view.set_input_texture(0, Some(premix));
            } else if self.slot_tex[0].is_none() {
                view.set_input_texture(0, None);
            }
            view.set_input_texture(1, None);
        }
    }

    /// The shown document's inputs bound again from the slots, its knobs
    /// and clocks as they are: both inputs are unbound first, so an emptied
    /// slot goes back to what the document shows without one.
    fn rebind(&mut self, cx: &mut Cx) {
        let Some(key) = self.docs.get(self.current).map(|(key, _)| key.clone()) else { return };
        let widget = self.ui.widget(cx, ids!(fx_view));
        let Some(mut view) = widget.borrow_mut::<effects::VjFxView>() else { return };
        view.set_input_texture(0, None);
        view.set_input_texture(1, None);
        self.bind_inputs(cx, &mut view, &key);
        drop(view);
        self.ui.redraw(cx);
    }

    /// SLOT A or SLOT B: the file dialog for slot `slot` (0 A, 1 B). Its
    /// answer comes back as an action ([`Self::pick_slot`]).
    fn open_slot_dialog(&mut self, cx: &mut Cx, slot: usize) {
        let dialog = FileDialog::new()
            .set_id(SLOT_DIALOGS[slot])
            .set_title(format!("Picture for slot {}", SLOT_NAMES[slot]))
            .add_filter("Images".into(), vec!["png".into(), "jpg".into(), "jpeg".into()]);
        cx.open_select_file_dialog(dialog);
    }

    /// The picture picked for slot `slot`: decoded, bound on the shown
    /// document and remembered. One that does not decode leaves the slot
    /// as it was, and the status line says why.
    fn pick_slot(&mut self, cx: &mut Cx, slot: usize, path: std::path::PathBuf) {
        let name = SLOT_NAMES[slot];
        if let Err(e) = self.load_slot(cx, slot, &path) {
            log!("effect_gallery: slot {name} {}: {e}", path.display());
            self.set_status(cx, &format!("slot {name}: {e}"));
            return;
        }
        match slot {
            0 => self.state.slot_a = Some(path.clone()),
            _ => self.state.slot_b = Some(path.clone()),
        }
        let kept = self.save_state();
        self.rebind(cx);
        log!("effect_gallery: slot {name} is {}", path.display());
        let file = path.file_name().map(|f| f.to_string_lossy().into_owned()).unwrap_or_default();
        self.set_status(cx, &format!("slot {name}: {file}{kept}"));
    }

    /// STAND-INS: both slots empty, remembered so, and the shown document
    /// back on its stand-ins.
    fn clear_slots(&mut self, cx: &mut Cx) {
        self.slot_tex = [None, None];
        self.state.slot_a = None;
        self.state.slot_b = None;
        let kept = self.save_state();
        self.rebind(cx);
        log!("effect_gallery: slots emptied, the stand-ins show");
        self.set_status(cx, &format!("stand-ins{kept}"));
    }

    /// Write the settings file: "" when it is written, else a note for the
    /// status line.
    fn save_state(&self) -> String {
        let path = Self::state_path();
        match self.state.save(&path) {
            Ok(()) => String::new(),
            Err(e) => {
                log!("effect_gallery: cannot write {}: {e}", path.display());
                " (not remembered: cannot write the settings)".to_string()
            }
        }
    }
}

/// Two visibly different deck stand-ins, dissolved by `m`: a dim warm slate
/// with a soft disc (m = 0, "deck A") and a dim cool slate ruled by a grid
/// and a bar (m = 1, "deck B"). The pixel math is the SHARED one
/// (`effects::deck_pattern`), so what the gallery previews is exactly what
/// the thumbnail bank bakes; only the drift is dropped, so capture sweeps
/// stay deterministic.
fn gallery_deck_pattern(cx: &mut Cx, slot: &mut Option<Texture>, m: f32) -> Texture {
    use effects::deck_pattern;
    const W: usize = deck_pattern::W;
    const H: usize = deck_pattern::H;
    if let Some(tex) = slot {
        return tex.clone();
    }
    let mut data = vec![0u32; W * H];
    for y in 0..H {
        let v = y as f32 / H as f32;
        for x in 0..W {
            let u = x as f32 / W as f32;
            // Frozen drift/bar: a still frame of the same two pictures.
            data[y * W + x] = deck_pattern::texel_bgra(u, v, m, (0.12, -0.10), 0.30);
        }
    }
    let tex = Texture::new_with_format(
        cx,
        TextureFormat::VecBGRAu8_32 {
            width: W,
            height: H,
            data: Some(data),
            updated: TextureUpdated::Full,
        },
    );
    *slot = Some(tex.clone());
    tex
}

impl MatchEvent for App {
    fn handle_actions(&mut self, cx: &mut Cx, actions: &Actions) {
        // A chip lights its lane; the lit chip again clears it. The shown
        // document stays when the lane holds it, else the lane's first shows.
        for lane in Lane::ALL {
            if self.ui.button(cx, &[lane.chip()]).clicked(actions) {
                let lit = if self.lit == Some(lane) { None } else { Some(lane) };
                self.light(cx, lit);
                let visible = self.visible_docs();
                if !visible.contains(&self.current) {
                    if let Some(first) = visible.first() {
                        self.show(cx, *first);
                    }
                }
            }
        }
        if let Some(at) = self.ui.drop_down(cx, ids!(fx_pick)).selected(actions) {
            if let Some(index) = self.visible_docs().get(at) {
                self.show(cx, *index);
            }
        }
        // BY RATING on or off: the dropdown re-lists, the shown document
        // stays.
        if self.ui.button(cx, ids!(sort)).clicked(actions) {
            self.by_rating = !self.by_rating;
            self.paint_chips(cx);
            self.fill_pick(cx);
        }
        // A knob drives its dial's slot from then on; `<` and `>` move a
        // dial one place along the list.
        for k in 0..self.dials.len().min(DIAL_CELLS.len()) {
            let cell = DIAL_CELLS[k];
            if let Some(v) = self.ui.slider(cx, &[cell, id!(knob)]).slided(actions) {
                let slot = self.dials[k].index;
                if slot < effects::expr::USER_SLOTS {
                    self.dial_values[slot] = (v as f32).clamp(0.0, 1.0);
                    self.dial_touched[slot] = true;
                    self.apply_dials(cx);
                }
            }
            if self.ui.button(cx, &[cell, id!(moves), id!(up)]).clicked(actions) && k > 0 {
                self.dials.swap(k - 1, k);
                self.lay_dials(cx);
            }
            if self.ui.button(cx, &[cell, id!(moves), id!(down)]).clicked(actions) && k + 1 < self.dials.len() {
                self.dials.swap(k, k + 1);
                self.lay_dials(cx);
            }
        }
        // THE TRANSITION ROW: a hand on the mixer takes the mix (and stops
        // a run); AUTOMIX starts one; DURATION and EASE set the next run.
        if let Some(v) = self.ui.slider(cx, ids!(mix)).slided(actions) {
            self.auto = None;
            self.set_mix(cx, v as f32, false);
        }
        if self.ui.button(cx, ids!(automix)).clicked(actions) {
            self.start_automix(cx);
        }
        if let Some(v) = self.ui.slider(cx, ids!(duration)).slided(actions) {
            self.duration_knob = (v as f32).clamp(0.0, 1.0);
            self.ui.label(cx, ids!(duration_label)).set_text(cx, &duration_label(self.duration_knob));
        }
        if let Some(v) = self.ui.slider(cx, ids!(ease)).slided(actions) {
            self.ease_knob = (v as f32).clamp(0.0, 1.0);
        }
        // THE PALETTE ROW: a pick puts the document's own colours or a
        // saved palette on at once; a swatch chooses the colour the hex
        // field sets, Enter there sets it, Escape lets it be.
        if let Some(at) = self.ui.drop_down(cx, ids!(palette_pick)).selected(actions) {
            self.pick_palette(cx, at);
        }
        for (swatch, id) in SWATCHES.into_iter().enumerate() {
            if self.ui.button(cx, &[id]).clicked(actions) {
                self.choose_swatch(cx, swatch);
            }
        }
        let hex = self.ui.text_input(cx, ids!(hex));
        if let Some((text, _)) = hex.returned(actions) {
            self.type_hex(cx, &text);
        }
        if hex.escaped(actions) {
            cx.set_key_focus(Area::Empty);
            self.paint_swatches(cx);
        }
        if self.ui.button(cx, ids!(save)).clicked(actions) {
            self.save_document(cx);
        }
        if self.ui.button(cx, ids!(revert)).clicked(actions) {
            log!("effect_gallery: reverted {}", self.docs.get(self.current).map(|d| d.0.as_str()).unwrap_or(""));
            self.reload_document(cx);
        }
        // SLOT A and SLOT B open the file dialog for their slot; its answer
        // arrives as an action, long after the click, and a picked picture
        // binds and is remembered (a cancelled dialog changes nothing).
        // STAND-INS empties both slots.
        if self.ui.button(cx, ids!(slot_a)).clicked(actions) {
            self.open_slot_dialog(cx, 0);
        }
        if self.ui.button(cx, ids!(slot_b)).clicked(actions) {
            self.open_slot_dialog(cx, 1);
        }
        if self.ui.button(cx, ids!(clear_slots)).clicked(actions) {
            self.clear_slots(cx);
        }
        // THE WIPE ROW: a committed line shows that wipe at once (the
        // first line none), in the document's place until SAVE writes it;
        // OPEN… imports a lab export picked in the file dialog, its answer
        // arriving as an action as a slot's does.
        if let Some(at) = self.ui.combo_box(cx, ids!(wipe_pick)).selected(actions) {
            self.pick_wipe(cx, at);
        }
        if self.ui.button(cx, ids!(wipe_open)).clicked(actions) {
            self.open_wipe_dialog(cx);
        }
        for action in actions {
            let Some(answer) = action.downcast_ref::<FileDialogAction>() else { continue };
            if answer.id() == WIPE_DIALOG {
                if let Some(path) = answer.path() {
                    self.import_wipes(cx, std::slice::from_ref(path));
                }
                continue;
            }
            let Some(slot) = SLOT_DIALOGS.iter().position(|id| *id == answer.id()) else { continue };
            if let Some(path) = answer.path() {
                self.pick_slot(cx, slot, path.clone());
            }
        }
    }
}

impl AppMain for App {
    fn script_mod(vm: &mut ScriptVm) -> ScriptValue {
        makepad_widgets::script_mod(vm);
        makepad_stage_vj_fx::script_mod(vm);
        self::script_mod(vm)
    }

    fn handle_event(&mut self, cx: &mut Cx, event: &Event) {
        // A `.png` dropped on the window is a wipe to import, before any
        // widget could take the drop.
        self.handle_wipe_drop(cx, event);
        self.match_event(cx, event);
        match event {
            Event::MouseMove(e) => self.hover = Some(e.abs),
            Event::MouseLeave(_) => self.hover = None,
            _ => {}
        }
        self.ui.handle_event(cx, event, &mut Scope::empty());
        if !self.started {
            // First event after the UI exists: load the library and show
            // the requested (or first) document.
            self.started = true;
            // DURATION (1.41 s) and EASE (the smooth S) at their middles.
            self.duration_knob = 0.5;
            self.ease_knob = 0.5;
            // A hidden run (`MAKEPAD_HIDE_WINDOWS=1`, a capture sweep on
            // someone's desk) keeps out of the Dock as well as off screen.
            if std::env::var_os("MAKEPAD_HIDE_WINDOWS").is_some() {
                cx.show_in_dock(false);
            }
            self.bed_off = std::env::var("VJFX_AUDIO").is_ok_and(|v| v == "0");
            self.holds = ClockHolds::from_env();
            if self.holds.any() {
                // The music bed would move the audio-reactive signals.
                self.bed_off = true;
            }
            self.input_text = std::env::var("VJFX_TEXT")
                .ok()
                .filter(|t| !t.trim().is_empty())
                .unwrap_or_else(|| "KINETIC TEXT".to_string());
            self.load_docs();
            // THE PALETTE ROW: colour A in the hex field, and the app's
            // saved palettes in the dropdown (a sweep shows no row).
            self.swatch = 1;
            if std::env::var("VJFX_SWEEP").is_err() {
                self.load_saved_palettes();
            }
            // THE INPUT SLOTS' pictures (a sweep reads no settings).
            self.load_slots(cx, std::env::var("VJFX_SWEEP").is_ok());
            if let Ok(dir) = std::env::var("VJFX_SWEEP") {
                let dir = std::path::PathBuf::from(dir);
                let _ = std::fs::create_dir_all(&dir);
                // The sweep's grabs keep the window they always had: no
                // lanes row above the effect (nor its slot buttons) nor
                // the wipe row, no dial row below it, no stars, SAVE or
                // REVERT in the header.
                self.ui.view(cx, ids!(lanes)).set_visible(cx, false);
                self.ui.view(cx, ids!(wipe_row)).set_visible(cx, false);
                self.ui.view(cx, ids!(dial_row)).set_visible(cx, false);
                self.ui.view(cx, ids!(trans_row)).set_visible(cx, false);
                self.ui.view(cx, ids!(palette_row)).set_visible(cx, false);
                self.ui.widget(cx, ids!(stars)).set_visible(cx, false);
                self.ui.button(cx, ids!(save)).set_visible(cx, false);
                self.ui.button(cx, ids!(revert)).set_visible(cx, false);
                self.sweep = Some(Sweep { dir, ..Default::default() });
                self.frame = cx.new_next_frame();
                self.sweep_show(cx, 0);
                self.update_text_feed(cx);
                return;
            }
            // `VJFX_DOC` picks by name across every document and lights
            // that document's lane.
            let wanted = std::env::var("VJFX_DOC")
                .ok()
                .and_then(|want| self.docs.iter().position(|(n, _)| *n == want));
            self.light(cx, wanted.map(|at| self.lanes[at]));
            self.show(cx, wanted.unwrap_or(0));
            // The frame loop that feeds the text channels every frame.
            self.frame = cx.new_next_frame();
            self.update_text_feed(cx);
        }
        if let Some(ne) = self.frame.is_event(event) {
            self.frame = cx.new_next_frame();
            self.frame_time = ne.time;
            self.step_automix(cx);
            self.feed_pointer(cx);
            // The footage frame for the shown document's time (30 a second
            // of document time; a hair over an exact frame boundary).
            if let Some(tex) = &self.footage_tex {
                let widget = self.ui.widget(cx, ids!(fx_view));
                let time = widget.borrow::<effects::VjFxView>().map(|view| view.document_time());
                if let Some(time) = time {
                    let n = self.footage.len().max(1);
                    let at = ((time.max(0.0) * 30.0 + 1e-6).floor() as usize) % n;
                    if self.footage_shown != Some(at) {
                        let (w, h, data) = &self.footage[at];
                        tex.set_data_u32(cx, *w, *h, data.clone());
                        self.footage_shown = Some(at);
                    }
                }
            }
            // A held beat: the same beat again (the view's own clock still
            // runs, so run time and the cycle do what their levers say).
            if let Some(beat) = self.holds.beat {
                let widget = self.ui.widget(cx, ids!(fx_view));
                if let Some(mut view) = widget.borrow_mut::<effects::VjFxView>() {
                    let bpm = gallery_bpm();
                    view.set_beat(beat, bpm);
                };
            }
            self.update_text_feed(cx);
            self.sweep_step(cx);
            if let Some(limit) = std::env::var("VJFX_PERF_FRAMES").ok().and_then(|v| v.parse::<u32>().ok()) {
                self.perf_frames += 1;
                if self.perf_frames >= limit {
                    self.perf_frames = 0;
                    if self.current + 1 >= self.docs.len() {
                        log!("effect_gallery perf: done");
                        cx.quit();
                    } else {
                        let next = self.current + 1;
                        self.show(cx, next);
                    }
                }
            }
        }
        // What is typed into the hex field or the WIPE row's search is the
        // field's: it neither walks nor rates the documents, nor is it a
        // scripted command (a `p` typed to find a wipe would step back).
        // Only a real focus counts: a field never drawn (the palette row
        // hidden since the start) has the empty area, which "has" the
        // focus while nothing does, and the keys went nowhere.
        if matches!(event, Event::KeyDown(_) | Event::TextInput(_))
            && cx.key_focus() != Area::Empty
            && (self.ui.widget(cx, ids!(hex)).key_focus(cx) || self.wipe_pick_has_keys(cx))
        {
            return;
        }
        if let Event::KeyDown(ke) = event {
            match ke.key_code {
                KeyCode::ArrowRight => self.step(cx, true),
                KeyCode::ArrowLeft => self.step(cx, false),
                // 1 to 5 rate the shown document, 0 clears its rating.
                KeyCode::Key1 => self.rate(cx, Some(1)),
                KeyCode::Key2 => self.rate(cx, Some(2)),
                KeyCode::Key3 => self.rate(cx, Some(3)),
                KeyCode::Key4 => self.rate(cx, Some(4)),
                KeyCode::Key5 => self.rate(cx, Some(5)),
                KeyCode::Key0 => self.rate(cx, None),
                _ => {}
            }
        }
        // Scripted driving (the remote bridge's /t goes through the IME
        // path, immune to key repeat): "n" next, "p" prev (in the lit lane,
        // as the arrows), "g<name>" jump.
        if let Event::TextInput(te) = event {
            let cmd = te.input.trim();
            if cmd == "n" {
                self.step(cx, true);
            } else if cmd == "p" {
                self.step(cx, false);
            } else if cmd == "i" {
                // Perf info for the current effect (regen/tick costs).
                let widget = self.ui.widget(cx, ids!(fx_view));
                let line = widget.borrow::<effects::VjFxView>().map(|view| {
                    format!(
                        "effect_gallery perf: regen {:.3} ms, tick {:.3} ms ({} instr){}",
                        view.regen_ms,
                        view.tick_ms,
                        view.tick_instructions,
                        view.tick_error
                            .as_deref()
                            .map(|e| format!(", tick error: {e}"))
                            .unwrap_or_default()
                    )
                });
                if let Some(line) = line {
                    log!("{}", line);
                }
            } else if let Some(name) = cmd.strip_prefix("g") {
                if let Some(at) = self.docs.iter().position(|(n, _)| n == name) {
                    self.show(cx, at);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Four tiny documents, one per lane: a transition goes by its stem (the
    /// bundled list, or `_trans_`) whatever its engine, a kinetic one is
    /// text, and the rest go by what they do to the picture, a hybrid with
    /// the transforms.
    #[test]
    fn lane_of_files_each_document() {
        let particles = "{\n    engine: \"particles\"\n}";
        let screen = "{\n    engine: \"screen\"\n}";
        let hybrid = "{\n    engine: \"particles\"\n    category: \"hybrid\"\n}";
        let kinetic = "{\n    engine: \"kinetic\"\n}";
        assert_eq!(lane_of("01_sparks", particles), Lane::Generative);
        assert_eq!(lane_of("02_mirror", screen), Lane::Transform);
        assert_eq!(lane_of("03_smear", hybrid), Lane::Transform);
        assert_eq!(lane_of("04_words", kinetic), Lane::Text);
        assert_eq!(lane_of("05_trans_slide", screen), Lane::Transition);
        // On the bundled transition list without `_trans_` in its stem.
        assert_eq!(lane_of("17_video_trails", screen), Lane::Transition);
    }

    /// The mix drives the lever as the transition slot does: as it is on a
    /// two-deck transition, a triangle on a premix one.
    #[test]
    fn the_mix_drives_the_lever_as_the_slot_does() {
        assert_eq!(transition_lever(0.0, true), 0.0);
        assert_eq!(transition_lever(0.3, true), 0.3);
        assert_eq!(transition_lever(1.0, true), 1.0);
        assert_eq!(transition_lever(0.0, false), 0.0);
        assert_eq!(transition_lever(0.5, false), 1.0);
        assert_eq!(transition_lever(1.0, false), 0.0);
        assert!((transition_lever(0.25, false) - 0.5).abs() < 1e-6);
    }

    /// AUTOMIX runs to the far end, and back on the next press; pressed
    /// during a run it turns round.
    #[test]
    fn automix_runs_to_the_far_end_and_back() {
        assert_eq!(automix_target(0.0, None), 1.0);
        assert_eq!(automix_target(0.3, None), 1.0);
        assert_eq!(automix_target(1.0, None), 0.0);
        assert_eq!(automix_target(0.7, None), 0.0);
        let run = AutoMix { from: 0.0, to: 1.0, started: 0.0, duration: 1.0, ease: 0.5 };
        assert_eq!(automix_target(0.6, Some(&run)), 0.0);
        assert_eq!(duration_label(0.5), "DURATION 1.41 s");
    }

    /// A rated document's dropdown line ends ` ★N`; an unrated one is the
    /// line alone.
    #[test]
    fn a_rated_line_carries_its_rating() {
        assert_eq!(rated_label("189 Vortex", Some(3)), "189 Vortex ★3");
        assert_eq!(rated_label("189 Vortex", None), "189 Vortex");
    }

    /// BY RATING: five stars down to one, then the unrated, each rating in
    /// the order the list had; a lane's few the same way.
    #[test]
    fn by_rating_lists_the_rated_first() {
        let ratings = [None, Some(3), Some(5), None, Some(3), Some(1)];
        assert_eq!(rated_first(vec![0, 1, 2, 3, 4, 5], |i| ratings[i]), vec![2, 1, 4, 5, 0, 3]);
        assert_eq!(rated_first(vec![0, 3, 5], |i| ratings[i]), vec![5, 0, 3]);
    }

    /// The hex field reads `#xrrggbb` (or `#rrggbb`, or the digits alone)
    /// and writes `#xrrggbb`, to the byte.
    #[test]
    fn the_hex_field_reads_and_writes_a_colour() {
        let red = parse_hex_word("#xff0000").unwrap();
        assert_eq!(hex_word(red), "#xff0000");
        assert_eq!(parse_hex_word(" #FF2CD8 ").map(hex_word).as_deref(), Some("#xff2cd8"));
        assert_eq!(parse_hex_word("0c0018").map(hex_word).as_deref(), Some("#x0c0018"));
        for bad in ["", "#x", "#xff00", "#xff00000", "#xgg0000", "red"] {
            assert_eq!(parse_hex_word(bad), None, "{bad}");
        }
    }

    /// A saved effect palette is read as the app writes it and draws its
    /// hand tweaks over its effect's own colours, or over the picked
    /// palette under PICKED.
    #[test]
    fn a_saved_palette_draws_its_tweaks_over_its_effect() {
        let text = "effect 09_synthwave\npalette_source own\npalette_tweak 1 #fff62cff\neffect 01_fireworks\neffect 02_tunnel\npalette_source picked\npalette_picked #000000ff #ff0000ff #00ff00ff #0000ffff\npalette_tweak 3 #ffffffff\n";
        let saved = decode_saved(text);
        let names: Vec<&str> = saved.iter().map(|(name, _)| name.as_str()).collect();
        assert_eq!(names, ["02_tunnel", "09_synthwave"]);
        let doc = ["#x0c0018", "#xff2cd8", "#x2cd8ff", "#xffffff"].map(|w| parse_hex_word(w).unwrap());
        assert_eq!(hand_colors(doc, &saved[1].1).map(hex_word), ["#x0c0018", "#xfff62c", "#x2cd8ff", "#xffffff"]);
        assert_eq!(hand_colors(doc, &saved[0].1).map(hex_word), ["#x000000", "#xff0000", "#x00ff00", "#xffffff"]);
    }

    /// The palette row shows on a document whose measured row uses any
    /// colour, and on one the table has no row for; never on one measured
    /// to draw with none. SAVE writes colours only where the text has a
    /// place for them.
    #[test]
    fn the_palette_row_follows_the_measured_table() {
        let (coloured, plain, unmeasured) = ("{\n    engine: \"heightmap\"\n}", "{\n    engine: \"screen\"\n}", "{\n    engine: \"ribbons\"\n}");
        let digest = effects::colors_used::text_digest;
        let table = colors_table(&format!(
            "a 0 1 0 0 {:016x}\nb 0 0 0 0 {:016x}\nc - - - - {:016x}\n",
            digest(coloured),
            digest(plain),
            digest(unmeasured)
        ));
        assert!(draws_colors(&table, coloured));
        assert!(!draws_colors(&table, plain));
        assert!(draws_colors(&table, unmeasured));
        assert!(draws_colors(&table, "{\n    engine: \"particles\"\n}"));
        assert!(colors_have_a_place(coloured));
        assert!(colors_have_a_place("{\n    color_a: #xff0000\n}"));
        assert!(!colors_have_a_place("{\n    name: \"X\"\n}"));
    }
}
