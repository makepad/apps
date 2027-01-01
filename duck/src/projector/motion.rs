//! Films: a Splash document that says what is where at every moment, in 2D and with whole 3D scenes.
use super::{faults, LoopMode};
use makepad_motion::scene::{scene_diagnostics, SceneFiles, SceneMedia};
use makepad_motion::MotionDoc;
use makepad_score_live::PrepareControl;
use std::cell::RefCell;
use std::sync::Arc;

/// A film that was looked through once. Whoever plays it takes the document out.
pub struct Film {
    pub doc: RefCell<Option<MotionDoc>>,
    pub seconds: f64,
}

/// The longest film, s.
const LONGEST_S: f64 = 600.;
/// Where it is looked at, as shares of its length.
const LOOKS: [f64; 5] = [0., 0.25, 0.5, 0.75, 0.999];

/// Nothing on this computer belongs to a film.
struct NoFiles;

impl SceneFiles for NoFiles {
    fn load(&self, _media: &SceneMedia) -> Result<Arc<Vec<u8>>, String> {
        Err("a projected film has no files".into())
    }
}

/// Reads a film and looks at some of its pictures, without drawing them.
pub fn load(source: &str, seconds: Option<f64>, control: &PrepareControl) -> Result<Film, String> {
    let doc = MotionDoc::load(source).map_err(|all| faults(all.iter().map(ToString::to_string)))?;
    let seconds = seconds.unwrap_or(doc.duration);
    if !(seconds > 0. && seconds <= LONGEST_S) {
        return Err(format!("the film's duration must be more than 0 and at most {LONGEST_S:.0} s"));
    }
    let times = LOOKS.map(|part| part * seconds);
    let mut found = Vec::new();
    for t in times {
        if control.is_cancelled() {
            return Err("called off".into());
        }
        found.extend(doc.eval(t).errors.iter().filter(|fault| fault.is_error()).map(ToString::to_string));
    }
    found.extend(scene_diagnostics(&doc, &times, &NoFiles).iter().filter(|fault| fault.is_error()).map(ToString::to_string));
    // The same fault shows in every picture.
    let mut told = std::collections::HashSet::new();
    found.retain(|fault| told.insert(fault.clone()));
    if found.is_empty() { Ok(Film { doc: RefCell::new(Some(doc)), seconds }) } else { Err(faults(found)) }
}

/// The moment of the film that is shown `at` s after its start.
pub fn moment(at: f64, seconds: f64, mode: LoopMode) -> f64 {
    match mode {
        LoopMode::Loop => at.rem_euclid(seconds),
        LoopMode::Once => at.clamp(0., seconds * 0.9999),
    }
}

#[cfg(test)]
mod tests {
    use super::super::presets::{HINT_MOTION, SOLAR_SYSTEM};
    use super::*;

    #[test]
    fn the_films_that_come_with_the_app_have_no_fault_and_move() {
        for source in [SOLAR_SYSTEM, HINT_MOTION] {
            let film = load(source, None, &PrepareControl::default()).unwrap_or_else(|why| panic!("{why}"));
            let doc = film.doc.take().unwrap();
            // Not even a warning.
            let warnings: Vec<_> = doc.warnings.iter().chain(&scene_diagnostics(&doc, &[0., 3.], &NoFiles)).map(ToString::to_string).collect();
            assert!(warnings.is_empty(), "{warnings:?}");
            let [a, b] = [0.1, 3.].map(|t| doc.eval(t));
            assert!(a.errors.is_empty() && b.errors.is_empty() && !b.items.is_empty());
            assert_ne!(format!("{:?}", a.items), format!("{:?}", b.items));
        }
    }

    #[test]
    fn a_film_goes_round_or_stops_at_its_end() {
        assert_eq!([0., 5., 12., 25.].map(|at| moment(at, 12., LoopMode::Loop)), [0., 5., 0., 1.]);
        let last = moment(99., 12., LoopMode::Once);
        assert!(last < 12. && last > 11.99 && moment(5., 12., LoopMode::Once) == 5.);
        for seconds in [0., -1., f64::NAN, 1e9] {
            assert!(load(HINT_MOTION, Some(seconds), &PrepareControl::default()).is_err(), "{seconds}");
        }
        assert_eq!(load(HINT_MOTION, Some(2.), &PrepareControl::default()).ok().unwrap().seconds, 2.);
    }
}
