//! makepad-csg-brep-model: what a modelling language needs from the exact B-rep kernel.
//!
//! Units are millimetres, the frame is Y up, like the solid graph. A [`Body`] is a
//! solid bound to exact surfaces. Every operation returns a [`BrepError`] instead of
//! panicking, and runs through [`guard`], which turns a panic or runaway recursion in
//! the kernel into an error. [`tess`] turns a body into a watertight triangle mesh to a
//! chord tolerance; [`query`] answers exact questions (mass, edges, faces, distances).

pub mod engine;
pub mod guard;
pub mod iges;
pub mod names;
pub mod ops;
pub mod profile;
pub mod query;
mod stack;
pub mod step;
pub mod tess;
pub mod text_bevel;

pub use engine::{draft_mesh_recipe, engine_for, evaluated_body, probe_recipe, resolve_durable_face, EvaluatedBody, FeatureMap};
pub use makepad_csg_graph::edges::{DurableFaceRef, FaceResolve, FeatureRef, RigidFaceFrame};
pub use guard::{guarded, on_helper_stack, stack_size, BrepError, CancelToken};
/// The kernel's work shared out over threads: an app installs its workers there.
pub use makepad_csg_brep_par as par;
pub use ops::{new_kernel, Body, Modelling};
pub use tess::{tessellate, TessMesh, TessOptions};
