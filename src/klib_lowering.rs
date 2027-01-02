//! Lowering of decoded KLIB IR bodies into checked common IR.
//!
//! A selected dependency callable is joined to its serialized body by the exact module-qualified
//! signature its
//! provider published ([`crate::klib_libraries::KlibDeclarationBodies`]), and the body is lowered
//! into the same common IR checked FIR lowering produces for equivalent source, so a backend
//! compiles it as it compiles a module function. A body's calls follow the serialized `IdSignature`
//! kotlinc resolved, never re-selecting an overload: each callee is joined to its serialized
//! declaration by that identity, declared from its header (cross-checked against the provider
//! record a checked call selected, [`KlibCalleeFacts`], when there is one), and its body lowered
//! into the same unit. Nothing here names a target: Native and Wasm share it. A body using a form
//! this lowering does not model declines by the form's name.

mod accessor_calls;
mod array_content_members;
mod atomic_references;
mod body_lowering;
mod body_unit;
mod callable_references;
mod callee_facts;
mod class_headers;
mod class_hierarchies;
mod class_initialization;
mod class_storage;
mod closure_forms;
mod constructor_calls;
mod continuation_intrinsics;
mod decline;
mod enum_classes;
mod enum_reflection;
mod for_loops;
mod foreign_type_parameters;
mod function_lowering;
mod function_type_invoke;
mod indices_bounds;
mod inline_templates;
mod intercepted_continuation;
pub(crate) mod ir_builtins;
pub(crate) mod js_externals;
mod klib_types;
mod lateinit_initialization;
pub(crate) mod local_values;
mod lowering_checkpoint;
mod member_override_abi;
mod object_instances;
mod plugin_function;
mod primitive_calls;
mod private_signature_classes;
mod program_redeclarations;
mod property_references;
mod receiver_members;
mod same_library_class;
mod serialized_class_contract;
mod site_containers;
#[cfg(test)]
mod tests;
mod type_evidence;

pub use crate::libraries::KlibBodyCallable as KlibCallable;
#[cfg(test)]
pub(crate) use body_unit::derive_emitted_body;
pub(crate) use body_unit::{emitted_body, is_private_class_member, EmittedDependencyCallable};
pub use body_unit::{DependencyBodyUnit, ExternalStaticField, MaterializedStaticEntry};
pub use callee_facts::KlibCalleeFacts;
pub(crate) use callee_facts::{CallEdge, DeclaredInstancesInitialization};
pub(crate) use class_headers::is_unpublished_member;
pub(crate) use class_initialization::{
    declaring_class_constructors, declaring_class_members, delegated_constructor_chain,
    delegated_superclass_constructor, initializing_constructors, value_class_overrides,
    InheritedDefault,
};
pub(crate) use closure_forms::emitted_closure_function;
pub(crate) use function_type_invoke::invoke_targets as function_type_invoke_targets;
pub(crate) use indices_bounds::bound_member as indices_bound_member;
pub(crate) use intercepted_continuation::expansion_member;
pub(crate) use lateinit_initialization::authenticate as is_lateinit_initialization;
pub use plugin_function::module_function_signature;
pub use plugin_function::{klib_function, ExternalCallees, KlibFunction};
pub use program_redeclarations::ProgramRedeclarations;
pub(crate) use receiver_members::{emits_represented_final_member, is_receiver_member};
pub(crate) use same_library_class::file_private::declared_supertypes;
pub(crate) use serialized_class_contract::serialized_class_contract;

/// The classifier a serialized object symbol names, when its signature names a class.
pub(crate) fn object_classifier(
    signature: &crate::metadata::id_signature::KlibPublicIdSignature,
) -> Option<crate::types::TypeName> {
    klib_types::classifier_name(signature).ok()
}

/// The serialized forms common body lowering realizes without the declaration edges they name.
pub(crate) const EMITTED_CALL_FORMS: crate::metadata::klib_ir::tree::EmittedCallForms =
    crate::metadata::klib_ir::tree::EmittedCallForms {
        closure: emitted_closure_function,
        folded_calls: for_loops::folded_loop_calls,
        implied_callee: array_content_members::implied_callee,
        converted_closure: closure_forms::converted_closure,
        reflected_accessors: property_references::reflected_accessor_symbols,
    };
pub use decline::{KlibBodyDecline, KlibBodyDeclineReason};
pub(crate) use inline_templates::lower_serialized_inline_template;
pub use inline_templates::{lower_inline_template, KlibInlineTemplate, TemplateCallees};
