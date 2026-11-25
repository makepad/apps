//! Private Stage VJ effects extracted from the donor console.
//!
//! Splash documents configure mesh engines and shaders; this crate owns
//! that runtime. Register draw shaders with [`script_mod`].

pub mod effects;
pub use effects::script_mod;
