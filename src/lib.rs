//! krusty — a memory-lean Kotlin→JVM compiler PoC.
//!
//! The pipeline is intentionally *linear and per-file streaming*: signatures are collected
//! globally (cheap), then each file is typechecked → lowered → emitted → dropped, so the working
//! set is bounded by a single file rather than the whole-module IR graph that makes kotlinc's
//! memory scale with module size.

// Re-exported under the `dhat-heap` feature so the integration-test crate can name dhat's global
// allocator (`krusty::dhat::Alloc`) without a separate dev-dependency. Not compiled otherwise.
#[cfg(feature = "dhat-heap")]
pub use dhat;

pub mod analysis_round;
pub mod archive;
pub mod assignable;
pub mod ast;
pub mod ast_print;
mod ast_validate;
pub mod backend;
mod callable_access;
pub mod checker_registry;
pub mod classifier_facts;
pub mod compilation_target;
pub mod compiler;
pub mod conformance;
pub(crate) mod numeric_class;
pub use krusty_core::canonical;
pub(crate) use krusty_core::context_parameters;
pub mod contracts;
mod declaration_validation;
pub mod diag;
pub mod diagnostic_wording;
pub mod dump;
pub mod enclosing_declarations;
pub(crate) mod erased_upper_bound;
pub use krusty_core::features;
pub mod fir;
pub mod fir_lower;
pub mod frontend;
pub use krusty_core::fx_hash;
mod inline_expansion;
pub mod integer_constant;
pub mod ir;
pub mod ir_print;
pub mod java_source;
pub mod js;
pub mod jvm;
pub mod klib;
pub mod klib_libraries;
pub mod klib_lowering;
pub mod klib_writer;
pub use krusty_core::kotlin_version;
pub mod ksp_round;
pub use krusty_core::kt_string;
pub mod language_settings;
pub use krusty_core::language_version;
pub mod lexer;
pub mod lexical_policy;
pub mod libraries;
pub mod lifting_provenance;
pub mod lru;
pub mod metadata;
pub mod module_symbols;
pub mod plugin_callee_binding;
pub mod plugin_ir;
pub mod plugin_ir_apply;
pub(crate) mod plugin_types;
pub use krusty_core::name_tree;
pub mod names;
pub mod native_target;
pub mod parser;
pub mod plugins;
mod program_entry;
mod resolve;
pub mod runtime;
pub mod script_definitions;
pub mod source;
pub mod spelling;
pub mod symbol_resolver;
pub mod symbol_source;
pub mod synthetics;
pub mod token;
pub mod toolchain;
pub mod trace;
pub mod type_engine;
pub use krusty_core::types;
pub mod value_classes;
pub mod weighted_lru;
pub mod wide_stack;
pub mod worker_cells;
pub mod worker_pool;

#[cfg(test)]
mod architecture;
#[cfg(test)]
mod local_property_accessor_tests;
