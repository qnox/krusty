//! External corpus and reference-toolchain conformance suites. Kept separate from product e2e tests
//! so fast/coverage runs can skip this binary and the full harness can schedule it deliberately.
//! This avoids result filtering after expensive tests have already run.

// Heap profiling (`--features dhat-heap`): swap in dhat's global allocator so the profiler in the box
// conformance harness records every allocation. Zero cost without the feature (dhat isn't compiled).
#[cfg(feature = "dhat-heap")]
#[global_allocator]
static DHAT_ALLOC: krusty::dhat::Alloc = krusty::dhat::Alloc;

mod failure_evidence;

mod common;
use common::jdk_homes;

#[path = "common/asm_text.rs"]
mod asm_text;

#[path = "common/assignment_program.rs"]
mod assignment_program;
#[path = "box_byte_ratchet.rs"]
mod box_byte_ratchet;
#[path = "box_byte_score.rs"]
mod box_byte_score;
mod box_inventory;
#[path = "box_junit.rs"]
mod box_junit;
#[path = "box_jvm_compile.rs"]
mod box_jvm_compile;
mod box_klib_bytes;
#[path = "box_lane.rs"]
mod box_lane;
#[path = "box_lane_klib_route.rs"]
mod box_lane_klib_route;
#[path = "box_lane_node_runner.rs"]
mod box_lane_node_runner;
#[path = "box_lane_profile.rs"]
mod box_lane_profile;
#[path = "box_plugin_host.rs"]
mod box_plugin_host;
#[path = "box_ratchet.rs"]
mod box_ratchet;
#[path = "box_reference_classes.rs"]
mod box_reference_classes;
#[path = "box_selection_reference.rs"]
mod box_selection_reference;
#[path = "bytecode_corpus.rs"]
mod bytecode_corpus;
mod class_initialization_order;
#[path = "common/compiler_plugin_reference.rs"]
mod compiler_plugin_reference;
#[path = "common/composable_kind.rs"]
mod composable_kind;
mod dependency_template_rejections;
#[path = "diagnostic_markers.rs"]
mod diagnostic_markers;
#[path = "common/reference_targets/fixture_klib.rs"]
mod fixture_klib_support;
#[path = "hosted_fir_extensions.rs"]
mod hosted_fir_extensions;
#[path = "kotlin_box_ir_jvm_conformance.rs"]
mod kotlin_box_ir_jvm_conformance;
#[path = "kotlin_box_native_conformance.rs"]
mod kotlin_box_native_conformance;
#[path = "kotlin_box_wasm_conformance.rs"]
mod kotlin_box_wasm_conformance;
#[path = "kotlin_bytecode_listing_conformance.rs"]
mod kotlin_bytecode_listing_conformance;
#[path = "kotlin_bytecode_text_conformance.rs"]
mod kotlin_bytecode_text_conformance;
#[path = "kotlin_cli_jvm_conformance.rs"]
mod kotlin_cli_jvm_conformance;
#[path = "kotlin_diagnostics_jvm_conformance.rs"]
mod kotlin_diagnostics_jvm_conformance;
#[path = "kotlin_diagnostics_ledger_jvm_conformance.rs"]
mod kotlin_diagnostics_ledger_jvm_conformance;
#[path = "common/kotlin_native_multimodule.rs"]
mod kotlin_native_multimodule_support;
#[path = "kotlinc_argument_conformance.rs"]
mod kotlinc_argument_conformance;
#[path = "krusty_case_workers.rs"]
mod krusty_case_workers;
#[path = "common/mock_runtime.rs"]
mod mock_runtime_support;
#[path = "native_dependency_body_conversions.rs"]
mod native_dependency_body_conversions;
#[path = "native_dependency_crossinline_storage.rs"]
mod native_dependency_crossinline_storage;
#[path = "native_dependency_default_lambda_twice.rs"]
mod native_dependency_default_lambda_twice;
#[path = "native_dependency_delegated_property_setter.rs"]
mod native_dependency_delegated_property_setter;
#[path = "native_dependency_file_private_class_properties.rs"]
mod native_dependency_file_private_class_properties;
#[path = "native_dependency_generic_member_reference.rs"]
mod native_dependency_generic_member_reference;
#[path = "native_dependency_inherited_stable_property.rs"]
mod native_dependency_inherited_stable_property;
#[path = "native_dependency_initializer_captures.rs"]
mod native_dependency_initializer_captures;
#[path = "native_dependency_local_function_reference.rs"]
mod native_dependency_local_function_reference;
#[path = "native_dependency_range_loop_mixed_bounds.rs"]
mod native_dependency_range_loop_mixed_bounds;
#[path = "native_dependency_super_secondary_constructor.rs"]
mod native_dependency_super_secondary_constructor;
#[path = "native_dependency_suspend_value_when_in_try.rs"]
mod native_dependency_suspend_value_when_in_try;
#[path = "plugin_box_corpus.rs"]
mod plugin_box_corpus;
#[path = "common/reference_targets/recorded_library.rs"]
mod reference_invocation_support;
#[path = "common/reference_recording.rs"]
mod reference_recording_support;
#[path = "common/reference_targets/wasm_program.rs"]
mod reference_wasm_program;
#[path = "common/sam_with_receiver_program.rs"]
mod sam_with_receiver_program;
#[path = "serialization_conformance.rs"]
mod serialization_conformance;
