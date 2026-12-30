//! Overrides between a Kotlin extension and a declaration of a language without extension
//! receivers.
//!
//! Context parameters flatten the same way, ahead of the receiver.
//!
//! Java has no extension receivers, so kotlinc's Java override checker matches a Kotlin
//! extension's receiver against a Java method's first parameter: `void foo(T t)` in a Java
//! interface overrides `fun B.foo()` of its Kotlin supertype `Base<T>`, and a Kotlin class then
//! overrides both with one `fun T.foo()`, which overrides the Java method through its receiver:
//! the Java parameter's flexible `T!` admits `fun (T & Any).foo()` too. A Kotlin declaration
//! never overrides a Java method that overrides no extension this way: `override fun T.foo()`
//! directly under such a Java interface overrides nothing.

use super::{
    function_override_input_shape, override_input_shapes_match, resolution_subtype,
    OverrideInputShape,
};
use crate::libraries::{FnKind, FunctionInfo};
use crate::symbol_source::SymbolSource;
use crate::types::{Ty, TypeName};

/// Whether `function` overrides a Kotlin extension through its first parameter, as its provider
/// published ([`FunctionInfo::receiver_as_first_parameter`]).
fn declares_receiver_as_parameter(function: &FunctionInfo) -> bool {
    function.receiver_as_first_parameter
        && function.kind == FnKind::Member
        && function.context_count == 0
}

/// Whether the Java member `implementation` overrides the Kotlin extension `inherited` that its
/// own classifier inherits: the extension's receiver is compared as the Java method's first
/// parameter. Only the Java declaration's own checker matches this way; a Kotlin extension never
/// overrides a Java method.
pub(super) fn function_receiver_parameter_slots_match(
    source: &dyn SymbolSource,
    inherited: &FunctionInfo,
    implementation: &FunctionInfo,
) -> bool {
    if inherited.kind != FnKind::Extension && inherited.context_count == 0
        || !declares_receiver_as_parameter(implementation)
        || implementation.callable.owner == inherited.callable.owner
        || !resolution_subtype(
            source,
            Ty::obj_name(implementation.callable.owner),
            Ty::obj_name(inherited.callable.owner),
        )
    {
        return false;
    }
    let mut inherited_params = inherited.semantic_params().into_owned();
    if inherited.kind == FnKind::Extension {
        let Some(receiver) = inherited.semantic_receiver() else {
            return false;
        };
        inherited_params.insert(inherited.context_count, receiver);
    }
    let implementation_params = implementation.semantic_params();
    override_input_shapes_match(
        source,
        OverrideInputShape {
            params: &inherited_params,
            receiver: None,
            context_count: 0,
            ..function_override_input_shape(inherited, &[])
        },
        function_override_input_shape(implementation, &implementation_params),
    )
}

/// Whether a Kotlin extension of `implementation_owner`, with input shape `implementation`,
/// overrides the Java member `inherited` through its receiver. Only a Java member that itself
/// overrides a Kotlin extension of its own hierarchy has that slot; the extension's receiver is
/// compared as the Java method's first parameter.
pub(crate) fn extension_overrides_receiver_parameter(
    source: &dyn SymbolSource,
    inherited: &FunctionInfo,
    implementation_owner: TypeName,
    implementation: OverrideInputShape<'_>,
) -> bool {
    let owner = inherited.callable.owner;
    if implementation.receiver.is_none() && implementation.context_count == 0
        || !declares_receiver_as_parameter(inherited)
        || implementation_owner == owner
        || !resolution_subtype(
            source,
            Ty::obj_name(implementation_owner),
            Ty::obj_name(owner),
        )
    {
        return false;
    }
    // The Java member as its own classifier declares it, before a use site specialized it.
    let owner_type = source.classifier(owner).map_or_else(
        || Ty::obj_name(owner),
        |classifier| classifier.declared_self_type(owner),
    );
    let declarations =
        super::member_declarations_in_hierarchy(source, owner_type, &inherited.callable.name);
    let functions = declarations.functions();
    let overrides_extension = functions
        .iter()
        .filter(|declared| {
            declared.callable.owner == owner
                && declared.callable.external_identity == inherited.callable.external_identity
        })
        .any(|declared| {
            functions.iter().any(|extension| {
                function_receiver_parameter_slots_match(source, extension, declared)
            })
        });
    if !overrides_extension {
        return false;
    }
    let mut implementation_params = implementation.params.to_vec();
    if let Some(receiver) = implementation.receiver {
        implementation_params.insert(implementation.context_count, receiver);
    }
    let inherited_params = inherited.semantic_params();
    override_input_shapes_match(
        source,
        function_override_input_shape(inherited, &inherited_params),
        OverrideInputShape {
            params: &implementation_params,
            receiver: None,
            context_count: 0,
            ..implementation
        },
    )
}
