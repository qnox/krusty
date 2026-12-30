//! Compiler-owned integration with the real plugin and KSP hosts.

#[path = "../../crates/krusty-plugin-host/tests/support/power_assert.rs"]
mod power_assert_support;
#[path = "../../crates/krusty-plugin-host/tests/support/mod.rs"]
mod support;

mod cli;
mod header_types;
mod ksp;
mod ksp_library_classes;
mod module_ir;
mod provisioning;
mod unrelocated;
