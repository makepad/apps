//! Parametric characters use the same worker, revision cache and installation
//! queue as a model assembled with `m.humanoid`.
#![forbid(unsafe_code)]

use crate::humanoid_spec;
use crate::model_verbs::{op_key, request_model_for, script_model_state, slug, ScriptModelState, SCRIPT_MODEL_PREFIX};
use crate::value::*;
use crate::ModelHost;
use makepad_model::ProgramOp;
use makepad_script::*;

/// Shared by `game.humanoid_new` and the inline `humanoid` option on actors.
pub fn request(vm: &mut ScriptVm, host: &dyn ModelHost, value: ScriptValue) -> Result<String, String> {
    let spec = humanoid_spec::read(vm, value)?;
    for warning in &spec.warnings { host.log(format!("game.humanoid_new: {warning}")); }
    let mut alias = format!("{SCRIPT_MODEL_PREFIX}humanoid-{}", slug(&spec.name));
    // The store accepts 48 ASCII bytes per alias segment. Long names need
    // their full name's identity to survive both slug and catalog truncation.
    const MAX_ALIAS: usize = SCRIPT_MODEL_PREFIX.len() + 48;
    let mut suffix = (alias.len() > MAX_ALIAS).then(|| format!("-{:012x}", LiveId::from_str_lc(spec.name.trim()).0));
    let mut op = ProgramOp::Humanoid(Box::new(spec));
    // Two unnamed variants of a preset in the same scene must coexist.
    // Key the semantic alias before applying device-local archive metadata.
    if value.as_object().is_some_and(|o| opts_value(vm, o, id!(name)).is_nil()) {
        let (key, _) = op_key(&op)?;
        suffix = Some(format!("-{key:016x}"));
    }
    if let Some(suffix) = suffix {
        alias.truncate(MAX_ALIAS - suffix.len());
        if alias.ends_with('-') { alias.pop(); }
        alias.push_str(&suffix);
    }
    if let ProgramOp::Humanoid(spec) = &mut op { humanoid_spec::use_archive(host, spec); }
    request_model_for(host, &alias, "character", vec![op]);
    if let ScriptModelState::Failed(e) = script_model_state(&alias) {
        host.log(format!("game.humanoid_new('{alias}'): build failed: {e}"));
    }
    Ok(alias)
}

pub fn v_humanoid_new(vm: &mut ScriptVm, host: &dyn ModelHost, args: ScriptObject) -> ScriptValue {
    let value = arg(vm, args, 0);
    match request(vm, host, value) {
        Ok(alias) => vm.bx.heap_mut().new_string_from_str(&alias),
        Err(e) => { host.error(format!("game.humanoid_new: {e}")); NIL }
    }
}

pub fn v_humanoid_presets(vm: &mut ScriptVm) -> ScriptValue {
    let list = vm.bx.heap_mut().new_array();
    for name in humanoid_spec::preset_names() {
        let value = vm.bx.heap_mut().new_string_from_str(&name);
        vm.array_push_trap(list, value);
    }
    list.into()
}
