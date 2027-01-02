//! Streaming frontend ownership model.
//!
//! The module tree follows frontend lifetime boundaries: stable header inventory, temporary
//! signature solving, checked body ownership, and exhaustive parser coverage.

mod active_source;
mod annotation_constructor_defaults;
mod body;
mod body_check;
#[cfg(test)]
pub(crate) use body_check::test_support as body_check_test_support;
pub(crate) use body_check::{
    is_string_plus_call, is_string_plus_extension_callable, ExternalParameterSignature,
    ExternalReceiverParameter,
};
mod body_work;
mod builtin_implementation;
mod capture;
mod char_sequence_protocol;
mod class_member_override;
mod constant_operations;
pub mod coverage;
mod declaration_kind_and_owner;
mod declaration_stub;
mod declared_receiver;
mod delegate_calls;
mod dependency_superclasses;
mod entry_point;
mod enum_entries;
mod enum_entries_factory;
mod field_layout;
pub(crate) use field_layout::property_stores_field;
pub(crate) mod header;
mod identities;
mod inherited_defaults;
mod inherited_superclass_members;
mod inline_body;
mod interface_delegation;
mod layered_tables;
mod local_callables;
mod local_class_capture;
mod local_class_names;
mod local_delegated_properties;
mod lookup_scope;
mod member_carriers;
mod member_slots;
mod module_symbols;
pub(crate) use module_symbols::member_property_read_stability;
mod overrides;
mod parameters;
mod retained_bodies;
mod return_value_facts;
mod signature;
mod signature_extract;
mod signature_source;
mod source_coordinates;
mod source_lambda;
mod source_map;
mod type_parameters;

pub(crate) use crate::types::GeneratedClassifierPurpose;
pub(crate) use active_source::*;
pub(crate) use annotation_constructor_defaults::publish_checked_annotation_defaults;
pub use body::value_parameters::FirValueParameterName;
pub use body::*;
pub use body_check::*;
pub use body_work::*;
pub use builtin_implementation::*;
pub use capture::*;
pub use char_sequence_protocol::CharSequenceProtocol;
pub use class_member_override::ClassMemberOverride;
pub(crate) use class_member_override::ExternalMemberFacts;
pub use constant_operations::*;
pub use declared_receiver::DeclaredReceiver;
pub use delegate_calls::*;
pub use dependency_superclasses::*;
pub use entry_point::{result_is_string_in_source, MainEntryShape, ResolvedEntryPoint};
pub use enum_entries_factory::EnumEntriesFactory;
pub use header::*;
// The candidate facts an unactualized declaration's report lists, for the frontend's renderer.
pub(crate) use header::actualization::{
    IncompatibilityReason, IncompatibleActual, IncompatibleCandidate, InheritedDependencyMember,
    ShapeMismatch,
};
pub use inherited_defaults::*;
pub use inherited_superclass_members::*;
pub use inline_body::*;
pub use interface_delegation::*;
pub use local_callables::BodyLocalCallableDeclarationId;
pub use local_class_capture::*;
pub use local_class_names::*;
pub use local_delegated_properties::LocalDelegatedPropertyId;
pub(crate) use local_delegated_properties::{
    FirLocalDelegateDispatchParameter, FirLocalDelegatePlan, LocalDelegateBinding,
};
pub use member_slots::*;
pub(crate) use module_symbols::*;
pub use overrides::*;
pub use parameters::*;
pub use retained_bodies::*;
pub use signature::*;
pub use signature_extract::*;
pub use source_lambda::*;
pub use type_parameters::*;

#[cfg(test)]
mod body_check_tests;
#[cfg(test)]
mod entry_point_tests;
#[cfg(test)]
mod enum_entry_tests;
#[cfg(test)]
mod index_tests;
#[cfg(test)]
mod signature_publication_tests;
#[cfg(test)]
mod signature_tests;
#[cfg(test)]
mod tests;
