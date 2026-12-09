//! The platform a compilation is for, as far as Kotlin source semantics depend on it. The type is
//! defined in `krusty-core`, where the language feature table that asks which platforms consult a
//! feature lives; this module is the frontend/backend contract's name for it.

pub use krusty_core::compilation_target::CompilationTarget;
