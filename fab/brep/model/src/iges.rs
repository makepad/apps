//! Exact IGES geometry through the STEP reader on the model worker.
use crate::step::{import_step, StepImport};
use crate::{engine, BrepError, CancelToken};
use makepad_csg_brep_import::{iges_to_step, watch};
use std::sync::Arc;

impl watch::Watch for CancelToken {
    fn cancelled(&self) -> bool { self.is_cancelled() }

    fn progress(&self, _: &'static str, _: usize, _: usize) {}
}

/// Read IGES text with the same units, placements and cancellation as STEP.
pub fn import_iges(text: &str, cancel: &CancelToken) -> Result<StepImport, BrepError> {
    cancel.check()?;
    if !engine::on_worker() {
        return engine::iges_bodies(text, cancel);
    }
    let translated = watch::watching(Arc::new(cancel.clone()), || iges_to_step(text));
    cancel.check()?;
    let (step, mut warnings) = translated.map_err(BrepError::Input)?;
    let mut import = import_step(&step, cancel)?;
    warnings.append(&mut import.warnings);
    import.warnings = warnings;
    Ok(import)
}
