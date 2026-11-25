//! The kinetic type kits by name: every host of makepad-kinetic-type-live
//! (Motion's KineticText, the VJ's kinetic documents, Sandbox screens)
//! resolves `313_wave_line` and friends here. A kit file is its name.

mod table;

/// The kit of a name (`313_wave_line`, or with a `vjfx/` or `kinetic/`
/// prefix). `MAKEPAD_KINETIC_KITS=0` turns the kits off.
pub fn kit(name: &str) -> Option<&'static str> {
    static OFF: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    if *OFF.get_or_init(|| std::env::var("MAKEPAD_KINETIC_KITS").is_ok_and(|v| v == "0")) {
        return None;
    }
    let bare = name.strip_prefix("vjfx/").or_else(|| name.strip_prefix("kinetic/")).unwrap_or(name);
    table::KITS.iter().find(|(n, _)| *n == bare).map(|(_, src)| *src)
}

/// Every kit's name and source, in name order.
pub fn kits() -> &'static [(&'static str, &'static str)] {
    table::KITS
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_kits_are_compiled_in_by_name() {
        assert!(super::kits().len() >= 85);
        assert!(super::kit("vjfx/313_wave_line").is_some_and(|s| s.contains("Kinetic{")));
        assert!(super::kit("nope").is_none());
    }
}
