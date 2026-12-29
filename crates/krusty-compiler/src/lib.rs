//! The stages above the checker (lowering to common IR, the KLIB serializer and reader lowering,
//! the facts every backend shares and the driver that runs them), compiled as a crate of their own
//! so that no single rustc process holds them together with the front end.
//!
//! The crate re-exports `krusty`, so a dependent that renames it to `krusty` sees one compiler.

pub use krusty::*;

pub mod backend;
pub mod compiler;
pub mod fir_lower;
pub mod js;
pub mod klib_lowering;
pub mod klib_writer;
pub mod plugin_callee_binding;
pub mod plugin_ir;
pub mod plugin_ir_apply;
