//! Screw threads from the kernel's catalogue: its items (series) with their names, groups and the
//! facts of each series, the threads of an item (as a side takes them, by their numbers), a thread
//! found by its designation with the same view whatever its family (its dimensions in the unit of
//! its standard and in millimetres, its form, its tolerance classes and how well founded it is,
//! and what the designation says besides the size), its full spelling, its limits of size in one
//! class, its tap drills, the one drill a tapped hole takes and the drills it accepts, the radii it
//! spans, the size a cylinder takes and whether a face takes a thread, the basic groove of one
//! side, the polygon a screw sweep cuts, with its geometry (its width and extents at a radius, the
//! same groove at another major diameter, where a taper thread starts, how far its cutting section
//! reaches into air and that section), and the groove a modelled thread is cut with (in a
//! tolerance class, at the middle of the class) with the diameter its face is set to first.
//!
//! A designation is any the kernel reads as its standard writes it: a catalogue thread in any
//! spelling its family takes, an internal pipe thread Rc or Rp, or a size off the catalogue's lists
//! that the kernel works out by its family's rule (`M7x0.9`, `1/4-21 UNS`, `Tr 25x5`), with a lead
//! (`M16xPh3P1.5`), a class (`1/4-20 UNC-2A`, after a hyphen or ISO 965-1's dash) and `LH` as the
//! thread and hole tools write them; or a custom thread of the last item, `Custom`, written
//! `Custom <d>x<P>x<angle>` for a V and `Custom <symbol><d>x<P>` for another profile, in
//! millimetres (`Custom 10x1.5x60`, `Custom Tr20x2.5`), which the
//! kernel builds as any other thread: no classes, one tap drill.
//!
//! A recipe of kernel calls (`solidcore::threads::catalogue`, which works out each number from the
//! rules of the standards): the kernel finds the thread and gives its numbers, and
//! [`solidcore_convert::threads`] turns them into the record's. It computes no number itself.
//!
//! Every function that can refuse returns its refusal as data, a [`ThreadRefusal`]: the kernel's
//! thread failure (what it is about and why), a class the thread does not offer, or what a
//! designation writes that its standard does not (a class that is none, a class written twice, a
//! unified symbol of another series than its size's). A client words a refusal for its users.

use solidcore::threads::{catalogue, custom};
use solidcore_convert::threads as convert;
use solidcore_record::threads::{
    CatalogueItem, CatalogueThread, ClassLimits, CustomProfile, DefaultDrill, FitRule, TapDrill,
    ThreadClass, ThreadGroove, ThreadItem, ThreadRefusal, ThreadSide,
};

/// Every item of the catalogue, in its order, with the catalogue's names for it and for its group
/// and the facts of its series.
#[must_use]
pub fn items() -> Vec<CatalogueItem> {
    catalogue::Item::ALL
        .into_iter()
        .map(convert::record_catalogue_item)
        .collect()
}

/// One item of the catalogue, as [`items`] lists it: its names and the facts of its series.
#[must_use]
pub fn item(item: ThreadItem) -> CatalogueItem {
    convert::record_catalogue_item(convert::item(item))
}

/// The threads of `item` by their designations, in the catalogue's order: by major diameter, then
/// from the coarsest pitch. [`find`] gives the view of each. Empty for `Custom`, which lists no
/// sizes.
#[must_use]
pub fn designations(item: ThreadItem) -> Vec<String> {
    convert::item(item)
        .threads()
        .into_iter()
        .map(catalogue::Thread::designation)
        .collect()
}

/// The threads of `item` as a side takes them, by their designations, in the catalogue's order:
/// ISO 7-1's R threads on a shaft and each size's Rc and then its Rp in a hole; any other item's
/// designations made on that side (a size with a class of the side, or with no class at all).
/// Empty for `Custom`.
#[must_use]
pub fn designations_on(item: ThreadItem, side: ThreadSide) -> Vec<String> {
    convert::item(item).designations_on(convert::side(side))
}

/// The thread `item` lists with this basic major diameter and pitch, millimetres (each to 1e-9
/// mm), by its designation as listed (`M8`, not `M8x1.25`); `None` where it lists none.
#[must_use]
pub fn size_of(item: ThreadItem, major_mm: f64, pitch_mm: f64) -> Option<String> {
    convert::item(item)
        .size_of(major_mm, pitch_mm)
        .map(catalogue::Thread::designation)
}

/// The threads `item` lists at this basic major diameter, millimetres (to 1e-9 mm), by their
/// designations, in the catalogue's order: from the coarsest pitch.
#[must_use]
pub fn sizes_at(item: ThreadItem, major_mm: f64) -> Vec<String> {
    convert::item(item)
        .sizes_at(major_mm)
        .into_iter()
        .map(catalogue::Thread::designation)
        .collect()
}

/// The largest basic major diameter of the threads `item` lists, millimetres; `None` for `Custom`,
/// which lists none.
#[must_use]
pub fn largest_major(item: ThreadItem) -> Option<f64> {
    convert::item(item).largest_major()
}

/// A size of `item` by its basic major diameter and pitch, millimetres: the designation of the
/// thread it lists with them ([`size_of`]); else, for an item with sizes off its lists
/// ([`CatalogueItem::off_list_sizes`]), its family's spelling (`M8.5x1`, `Tr 25x5`, `1/4-21 UNS`).
///
/// # Errors
///
/// [`ThreadRefusal::NotFound`] for an item that has its listed sizes alone, for millimetre numbers
/// of more than six decimals and for inch numbers that make no inch size; the kernel's refusal of
/// numbers that are no length above zero or that the family's rule makes no thread of.
pub fn write_size(item: ThreadItem, major_mm: f64, pitch_mm: f64) -> Result<String, ThreadRefusal> {
    convert::item(item)
        .write_size(major_mm, pitch_mm)
        .map_err(|e| convert::record_refusal(&e))
}

/// The thread a designation names, as data, with what the designation says besides the size (its
/// starts, its hand, a class): the catalogue's own spelling (`1/4-20 UNC`, `M8`), any spelling the
/// thread's family accepts (`M8x1.25`, `1-1/8-7 UNC`), an internal pipe thread (`Rc 1/2`,
/// `Rp 1/2`), a size off the catalogue's lists (`M7x0.9`, `1/4-21 UNS`, `Tr 25x5`), which the
/// kernel works out by its family's rule, or a custom thread (`Custom 10x1.5x60`)
/// ([`CatalogueThread::listed`] is false for the last three). A class may follow ISO 965-1's
/// dash, an en dash (`M20 × 2 – 5H`). The designation is read as its standard writes it
/// (`solidcore::threads::catalogue::read_as_written`).
///
/// # Errors
///
/// [`ThreadRefusal::NotFound`] where the kernel reads the text as no thread; the kernel's
/// refusal where it reads it as numbers that make no thread (a lead that is no whole number of
/// pitches, a pitch too coarse for the diameter, a custom V's angle outside 20 to 90 degrees), and
/// working out the thread's dimensions; [`ThreadRefusal::NotAClass`] for an ISO metric size
/// followed by an end shaped as a class that is no class of ISO 965-1 (`M8-5g`);
/// [`ThreadRefusal::SymbolMismatch`] for a unified callout whose symbol names another series than
/// its size and pitch stand in (`1/4-20 UNF`, which is `1/4-20 UNC`); and
/// [`ThreadRefusal::RepeatedClass`] for an ISO metric class written the same for both diameters
/// (`M8-6g6g`).
pub fn find(designation: &str) -> Result<CatalogueThread, ThreadRefusal> {
    let reading =
        catalogue::read_as_written(designation).map_err(|m| convert::record_misread(&m))?;
    let dimensions = reading
        .thread
        .dimensions()
        .map_err(|e| convert::record_refusal(&e))?;
    let dimensions_mm = dimensions.to_mm();
    Ok(convert::record_reading(
        &reading,
        &dimensions,
        &dimensions_mm,
    ))
}

/// The kernel's thread a designation names, read as [`find`] reads it: as its standard writes it.
///
/// # Errors
///
/// As [`find`].
fn as_written(designation: &str) -> Result<catalogue::Thread, ThreadRefusal> {
    catalogue::read_as_written(designation)
        .map(|r| r.thread)
        .map_err(|m| convert::record_misread(&m))
}

/// The full designation of the thread a designation names: its size as [`find`] spells it, then a
/// hyphen and `class` where one is given, then `-LH` for a left hand (`M8x1-6g-LH`,
/// `1/4-20 UNC-2A-LH`).
///
/// # Errors
///
/// As [`find`]; [`ThreadRefusal::NotFound`] for a class longer than a designation the kernel
/// reads.
pub fn spell(
    designation: &str,
    class: Option<&str>,
    left_hand: bool,
) -> Result<String, ThreadRefusal> {
    as_written(designation)?
        .spelled(class, left_hand)
        .map_err(|e| convert::record_refusal(&e))
}

/// The limits of size of the thread a designation names, in one of its classes
/// ([`CatalogueThread::classes`]): in the unit of its standard and in millimetres as the limits
/// files write them, with where they come from.
///
/// # Errors
///
/// [`ThreadRefusal::NotFound`] where the kernel reads the designation as no thread;
/// [`ThreadRefusal::ClassNotOffered`] where the thread has no class of that name and side; the
/// kernel's [`ThreadRefusal::Invalid`] for a taper pipe thread (R, NPT, NPTF), which is toleranced
/// by gauging and has no limits of size.
pub fn limits(designation: &str, class: &ThreadClass) -> Result<ClassLimits, ThreadRefusal> {
    let thread = as_written(designation)?;
    let Some(offered) = convert::class(thread, class) else {
        return Err(ThreadRefusal::ClassNotOffered {
            class: class.clone(),
        });
    };
    thread
        .limits(offered)
        .map(|made| convert::record_class_limits(&made))
        .map_err(|e| convert::record_refusal(&e))
}

/// The tap drills of the thread a designation names: every drill of every table that has the
/// thread (ISO 2306 for the ISO metric, UNC, UNF and G threads and, for an R thread, the drill of
/// the Rp thread of its size; the federal handbook's tables for the unified threads), and for a Pg
/// thread the Pg rule's drill. Empty for a thread the kernel holds no drill for.
///
/// # Errors
///
/// [`ThreadRefusal::NotFound`] where the kernel reads the designation as no thread; any other
/// refusal is the kernel's, working out the drills.
pub fn tap_drills(designation: &str) -> Result<Vec<TapDrill>, ThreadRefusal> {
    as_written(designation)?
        .tap_drill()
        .map(|drills| drills.iter().map(convert::record_tap_drill).collect())
        .map_err(|e| convert::record_refusal(&e))
}

/// The basic groove of one side of the thread a designation names, millimetres and radians: the
/// standard's basic profile of that side's member between its crest and its root, with straight
/// flanks and flat crests and roots, the polygon a screw sweep cuts. A taper thread's radii are
/// those at its gauge plane, with its taper, gauge length and thread length.
///
/// # Errors
///
/// [`ThreadRefusal::NotFound`] where the kernel reads the text as no thread; the kernel's
/// [`ThreadRefusal::Invalid`] for the knuckle thread, whose round form is no polygon, and for a
/// size whose groove would have no root.
pub fn groove(designation: &str, side: ThreadSide) -> Result<ThreadGroove, ThreadRefusal> {
    as_written(designation)?
        .groove(convert::side(side))
        .map(|made| convert::record_groove(&made))
        .map_err(|e| convert::record_refusal(&e))
}

/// The groove a modelled thread of one side of the thread a designation names is cut with,
/// millimetres and radians, its face first set to [`modelled_crest_diameter`]. With no class, the
/// basic groove ([`groove`]); with a class of the side ([`CatalogueThread::classes`]), the thread
/// at the middle of the class's limits of size with the basic groove's flanks: its pitch diameter,
/// crest and root each at the middle of the class's limits of it, and a crest or root the class
/// leaves open on one side or both moved with the flanks, but not past the limit given. The class
/// is `class`, by its name and side; a class the designation writes is not read.
///
/// # Errors
///
/// [`ThreadRefusal::NotFound`] where the kernel reads the designation as no thread;
/// [`ThreadRefusal::ClassNotOffered`] where the thread has no class of that name and side; the
/// kernel's [`ThreadRefusal::Invalid`] for a class of the other side, for any class of a taper
/// thread (R, Rc, NPT, NPTF: toleranced by gauging, it has no limits of size) and for the knuckle
/// thread, whose round form is no polygon.
pub fn modelled_groove(
    designation: &str,
    side: ThreadSide,
    class: Option<&ThreadClass>,
) -> Result<ThreadGroove, ThreadRefusal> {
    let (thread, class) = thread_and_class(designation, class)?;
    thread
        .modelled_groove(convert::side(side), class.as_ref())
        .map(|made| convert::record_groove(&made))
        .map_err(|e| convert::record_refusal(&e))
}

/// The diameter the face of a modelled thread of one side of the thread a designation names is
/// set to before its groove is cut, millimetres: the crest of [`modelled_groove`]. With no class,
/// a shaft's basic major diameter or a hole's basic minor diameter as the basic groove takes them
/// (a taper thread's at its gauge plane, where its face is a cone); with a class of the side, the
/// middle of the class's limits of that diameter.
///
/// # Errors
///
/// As [`modelled_groove`].
pub fn modelled_crest_diameter(
    designation: &str,
    side: ThreadSide,
    class: Option<&ThreadClass>,
) -> Result<f64, ThreadRefusal> {
    let (thread, class) = thread_and_class(designation, class)?;
    thread
        .modelled_crest_diameter(convert::side(side), class.as_ref())
        .map_err(|e| convert::record_refusal(&e))
}

/// The thread a designation names and, for a class by its name and side, the kernel's class of
/// the thread that it names.
///
/// # Errors
///
/// The kernel's refusal of the designation; [`ThreadRefusal::ClassNotOffered`] where the thread
/// has no class of that name and side.
fn thread_and_class(
    designation: &str,
    class: Option<&ThreadClass>,
) -> Result<(catalogue::Thread, Option<catalogue::Class>), ThreadRefusal> {
    let thread = as_written(designation)?;
    let Some(asked) = class else {
        return Ok((thread, None));
    };
    match convert::class(thread, asked) {
        Some(offered) => Ok((thread, Some(offered))),
        None => Err(ThreadRefusal::ClassNotOffered {
            class: asked.clone(),
        }),
    }
}

/// The one drill to make a tapped hole of the thread a designation names with, millimetres: the
/// federal handbook's drill for classes 1B and 2B that leaves nearest 75 per cent of thread, else
/// ISO 2306's drill (from its tables, or by its rule for any other ISO metric size) or the Pg
/// rule's, else the internal thread's minor diameter to 0.001 mm (a taper thread's at its small
/// end, its thread length in from the gauge plane).
///
/// # Errors
///
/// [`ThreadRefusal::NotFound`] where the kernel reads the text as no thread; any other refusal is
/// the kernel's, working out the drill.
pub fn default_tap_drill(designation: &str) -> Result<f64, ThreadRefusal> {
    as_written(designation)?
        .default_tap_drill()
        .map_err(|e| convert::record_refusal(&e))
}

/// The one drill to make a tapped hole of the thread a designation names with
/// ([`default_tap_drill`]), with the unit of the table it comes from and that table: the federal
/// handbook's in inches, ISO 2306's in millimetres; millimetres and no table for the Pg rule, ISO
/// 2306's rule for a size its tables do not list and an internal minor diameter.
///
/// # Errors
///
/// As [`default_tap_drill`].
pub fn default_drill(designation: &str) -> Result<DefaultDrill, ThreadRefusal> {
    as_written(designation)?
        .default_drill()
        .map(|d| convert::record_default_drill(&d))
        .map_err(|e| convert::record_refusal(&e))
}

/// The drills a tapped hole of the thread a designation names accepts, (smallest, largest),
/// millimetres, by its standard: the drilled hole is the internal thread's minor diameter. In a
/// class whose limits give it, the class's internal minor diameter limits (1/4-20 UNC 2B: 4.9784
/// to 5.2578; M8 6H: 6.647 to 6.912, ISO 965-1); with no class, from the basic minor diameter to
/// the standard's tap drill (M8: 6.646835 to 6.8, ISO 724 and ISO 2306); a taper thread, from its
/// drill (its minor diameter at the small end) to its internal minor diameter at the gauge plane.
///
/// # Errors
///
/// As [`find`]; [`ThreadRefusal::ClassNotOffered`] where the thread has no class of that name and
/// side; the kernel's [`ThreadRefusal::Invalid`] for a class of the external thread; and the
/// refusals of [`default_tap_drill`].
pub fn tap_drill_range(
    designation: &str,
    class: Option<&ThreadClass>,
) -> Result<(f64, f64), ThreadRefusal> {
    let (thread, class) = thread_and_class(designation, class)?;
    thread
        .tap_drill_range(class.as_ref())
        .map_err(|e| convert::record_refusal(&e))
}

/// The radii the thread a designation names spans on a side, (inner, outer), millimetres, from its
/// basic dimensions: an external thread from its root radius to its major radius, an internal
/// thread from its minor radius to its root (the knuckle thread's DIN 405's: the external root
/// d - P, the internal minor d - 0.9 P and major d + 0.1 P).
///
/// # Errors
///
/// As [`find`]; the kernel's refusal working out the thread's dimensions.
pub fn span(designation: &str, side: ThreadSide) -> Result<(f64, f64), ThreadRefusal> {
    as_written(designation)?
        .span(convert::side(side))
        .map_err(|e| convert::record_refusal(&e))
}

/// The size of `item` a cylinder of `diameter_mm` takes on a side, by its designation: by the
/// standards' sizes, their basic diameters and tap drills, among the item's sizes as the side takes
/// them ([`designations_on`]) and, for a face past the item's largest size, its family's sizes
/// beyond it at their coarsest pitch (a 100 mm shaft of the ISO metric coarse series takes
/// `M100x6`). A shaft takes the size whose basic major diameter is nearest; a hole, by the
/// [`FitRule::Nominal`] rule, the size whose basic major diameter it is drawn at (to 1e-6 mm),
/// else the one whose tap drill is nearest, by the [`FitRule::DrillOnly`] rule by the drill alone.
/// `None` for a diameter that is no length above zero or lies outside every size's basic span, and
/// for `Custom`.
#[must_use]
pub fn fit(item: ThreadItem, diameter_mm: f64, side: ThreadSide, rule: FitRule) -> Option<String> {
    convert::item(item)
        .fit(diameter_mm, convert::side(side), convert::fit_rule(rule))
        .map(catalogue::Thread::designation)
}

/// Whether a face of `diameter_mm` takes the thread a designation names on a side: within one
/// pitch of the thread's diameters (a shaft of its major, a hole of its internal minor to major),
/// or [`fit`] on the thread's series, with the thread itself among its sizes, picks a size of the
/// thread's basic major diameter for it by the [`FitRule::Nominal`] rule.
///
/// # Errors
///
/// As [`find`].
pub fn fits(designation: &str, side: ThreadSide, diameter_mm: f64) -> Result<bool, ThreadRefusal> {
    as_written(designation)?
        .fits(convert::side(side), diameter_mm)
        .map_err(|e| convert::record_refusal(&e))
}

/// A groove's axial width at radius `r`, millimetres: its pitch less the tooth's width there.
#[must_use]
pub fn groove_width(g: &ThreadGroove, r: f64) -> f64 {
    convert::groove(g).width(r)
}

/// A groove's (-z, +z) extents at radius `r`, millimetres, its root flat centred on z = 0.
#[must_use]
pub fn groove_extents(g: &ThreadGroove, r: f64) -> (f64, f64) {
    convert::groove(g).extents(r)
}

/// A groove's major radius, millimetres: an external groove's crest, an internal one's root.
#[must_use]
pub fn groove_major_r(g: &ThreadGroove) -> f64 {
    convert::groove(g).major_r()
}

/// The same groove where the thread's major diameter is `major_diameter`, millimetres: every radius
/// moved by as much as the major radius moves (a taper thread's groove along its cone).
#[must_use]
pub fn groove_at_major(g: &ThreadGroove, major_diameter: f64) -> ThreadGroove {
    convert::record_groove(&convert::groove(g).at_major(major_diameter))
}

/// The major diameter where a thread of a groove starts at its free end, millimetres: a taper
/// external thread's at its small end, its gauge length before the gauge plane; an internal one's
/// and a parallel thread's, the groove's own.
#[must_use]
pub fn groove_start_major(g: &ThreadGroove) -> f64 {
    convert::groove(g).start_major()
}

/// How far a groove's cutting section reaches past the face or the crest into air, millimetres:
/// 0.05 P out from an external thread and 0.1 P in from an internal one, never more than half the
/// distance past the crest at which the groove would meet its neighbouring turn (an ISO thread
/// takes the whole 0.05 P or 0.1 P, a 90 degree V's narrower crest P/32).
#[must_use]
pub fn groove_reach(g: &ThreadGroove) -> f64 {
    convert::groove(g).reach()
}

/// The section a screw sweep carries to cut a groove from a face of radius `face_r`, millimetres:
/// its (radius, axial) points, the root flat centred on z = 0, and its axial width at its
/// outermost radius into the air (`solidcore::threads::catalogue::Groove::section`).
#[must_use]
pub fn groove_section(g: &ThreadGroove, face_r: f64) -> (Vec<[f64; 2]>, f64) {
    convert::groove(g).section(face_r)
}

/// The designation of a custom thread (the item `Custom`) of a profile at a major diameter and a
/// pitch in millimetres, each to six decimals: a V's `Custom <d>x<P>x<angle>`, another profile's
/// `Custom <symbol><d>x<P>`, as the kernel writes it
/// (`Custom 10x1.5x60`, `Custom Tr20x2.5`).
///
/// # Errors
///
/// The kernel's refusal of the numbers: a V's angle outside 20 to 90 degrees, a diameter or a pitch
/// not above zero, a pitch above the diameter or too coarse for it.
pub fn custom_designation(
    profile: CustomProfile,
    major_mm: f64,
    pitch_mm: f64,
) -> Result<String, ThreadRefusal> {
    convert::custom_profile(profile)
        .and_then(|p| custom::Thread::of_mm(p, major_mm, pitch_mm))
        .map(custom::Thread::designation)
        .map_err(|e| convert::record_refusal(&e))
}

#[cfg(test)]
#[path = "threads_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
