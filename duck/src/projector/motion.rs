//! Films: a Splash document that says what is where at every moment, in 2D and with whole 3D scenes.
//!
//! Anybody may have written one. So its scripts run on a worker alone, which can be stopped at any time,
//! and the document has no files: see [`makepad_motion_draw::evaluated`].
use super::{faults, Cancel, LoopMode};
use makepad_motion_draw::evaluated::{EvaluatedDoc, EvaluationStop};
use std::cell::RefCell;

/// A film that was looked through once. Whoever plays it takes the document out.
pub struct Film {
    pub doc: RefCell<Option<EvaluatedDoc>>,
    /// Ends its scripts, wherever they run.
    pub stop: EvaluationStop,
    pub seconds: f64,
}

/// The longest film, s.
const LONGEST_S: f64 = 600.;
/// Where it is looked at, as shares of its length.
const LOOKS: [f64; 5] = [0., 0.25, 0.5, 0.75, 0.999];

/// Reads a film and all that is in it at any time, and looks at some of its pictures without drawing them.
pub fn load(source: &str, seconds: Option<f64>, cancel: &Cancel) -> Result<Film, String> {
    let mut doc = EvaluatedDoc::load(source, &cancel.films).map_err(|all| faults(all.iter().map(ToString::to_string)))?;
    let seconds = seconds.unwrap_or(doc.doc().duration);
    if !(seconds > 0. && seconds <= LONGEST_S) {
        return Err(format!("the film's duration must be more than 0 and at most {LONGEST_S:.0} s"));
    }
    let mut found = Vec::new();
    for part in LOOKS {
        match doc.eval(part * seconds) {
            Ok(shown) => found.extend(shown.frame.errors.iter().filter(|fault| fault.is_error()).map(ToString::to_string)),
            Err(why) => found.push(why),
        }
        if cancel.is_cancelled() {
            return Err("called off".into());
        }
    }
    // The same fault shows in every picture.
    let mut told = std::collections::HashSet::new();
    found.retain(|fault| told.insert(fault.clone()));
    if found.is_empty() { Ok(Film { doc: RefCell::new(Some(doc)), stop: cancel.films.clone(), seconds }) } else { Err(faults(found)) }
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
            let film = load(source, None, &Cancel::default()).unwrap_or_else(|why| panic!("{why}"));
            let mut doc = film.doc.take().unwrap();
            // Not even a warning.
            let warnings: Vec<_> = doc.doc().warnings.iter().map(ToString::to_string).collect();
            assert!(warnings.is_empty(), "{warnings:?}");
            let [a, b] = [0.1, 3.].map(|t| doc.eval(t).unwrap().frame);
            assert!(a.errors.is_empty() && b.errors.is_empty() && !b.items.is_empty());
            assert_ne!(format!("{:?}", a.items), format!("{:?}", b.items));
        }
    }

    #[test]
    fn a_film_reaches_for_no_file_at_any_time_of_it() {
        for path in ["/etc/passwd", "/dev/zero"] {
            for child in [format!("scene.Model{{src: \"{path}\"}}"), format!("scene.Mesh{{geometry: scene.SvgGeometry{{src: \"{path}\"}}}}")] {
                // Between two looks, so that none of them shows it.
                let source = format!("use mod.motion.*; use mod.scene\nMotion{{size: vec2(320, 180) duration: 12.0 layers: [Scene3D{{span: [0.5, 1.5] camera: Camera{{}} lights: [scene.AmbientLight{{}}] children: [{child}]}}]}}");
                let why = load(&source, None, &Cancel::default()).err().unwrap_or_else(|| panic!("{source}"));
                assert!(why.contains("a projected film has no files"), "{why}");
            }
        }
    }

    #[test]
    fn a_film_goes_round_or_stops_at_its_end() {
        assert_eq!([0., 5., 12., 25.].map(|at| moment(at, 12., LoopMode::Loop)), [0., 5., 0., 1.]);
        let last = moment(99., 12., LoopMode::Once);
        assert!(last < 12. && last > 11.99 && moment(5., 12., LoopMode::Once) == 5.);
        for seconds in [0., -1., f64::NAN, 1e9] {
            assert!(load(HINT_MOTION, Some(seconds), &Cancel::default()).is_err(), "{seconds}");
        }
        assert_eq!(load(HINT_MOTION, Some(2.), &Cancel::default()).ok().unwrap().seconds, 2.);
    }
}
