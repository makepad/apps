//! # solidcore
//!
//! The kernel's one public crate (`docs/layers.md`): it holds no code, only the re-exports of the
//! crates the kernel is built from, so every `solidcore::<module>::…` path names the same item
//! wherever the module lives. The kernel's documentation is [`solidcore_kernel`]'s.
#![forbid(unsafe_code)]

pub use solidcore_blend::blend;
pub use solidcore_develop::develop;
pub use solidcore_kernel::*;
pub use solidcore_local::{
    cone_plug, flat_cap, gap_wedge, line_layers, line_split, open_direction, vertex_chamfer,
};
pub use solidcore_numerics as numerics;
pub use solidcore_offset::{offset, topology};
pub use solidcore_sweep::{prism, sweep};
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): D3.
