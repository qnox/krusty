//! Kotlin extension and context properties and the accessor methods of a language without
//! either, which override each other: the method takes the context parameters and the receiver as
//! its leading parameters (and a setter the new value after them), as kotlinc's Java override checker matches them. The
//! provider records which properties a method's spelling names.

use crate::libraries::{Callables, FunctionInfo, PropKind, PropertyInfo};
use crate::symbol_source::SymbolSource;

/// Whether `method` is the getter, or with `setter` the setter, of `property`, which takes
/// context parameters or an extension receiver that the method declares as parameters.
fn accesses(
    source: &dyn SymbolSource,
    method: &FunctionInfo,
    property: &PropertyInfo,
    setter: bool,
) -> bool {
    let Some(role) = method.callable.property_accessor_role.as_deref() else {
        return false;
    };
    let receiver = (property.kind == PropKind::MemberExtension)
        .then_some(property.receiver)
        .flatten();
    if !method.receiver_as_first_parameter
        || role.setter != setter
        || receiver.is_none() && property.context_count == 0
        || !role
            .candidates
            .iter()
            .any(|candidate| candidate.property == property.name)
    {
        return false;
    }
    let mut expected = property
        .getter
        .params
        .iter()
        .take(property.context_count)
        .copied()
        .collect::<Vec<_>>();
    expected.extend(receiver);
    expected.extend(setter.then_some(property.ty));
    let method_formals = method
        .generic_sig
        .as_ref()
        .map(|signature| signature.formals.as_slice())
        .unwrap_or_default();
    crate::symbol_resolver::override_parameter_types_match(
        source,
        &expected,
        &property.formals,
        &method.semantic_params(),
        method_formals,
    )
}

/// Whether an accessor method among `families` implements the abstract getter (or with `setter`,
/// setter) of `property`: a concrete one, or one a concrete property implements in turn.
pub(super) fn method_implements_property(
    source: &dyn SymbolSource,
    families: &[(String, Callables)],
    property: &PropertyInfo,
    setter: bool,
) -> bool {
    families
        .iter()
        .flat_map(|(_, callables)| callables.functions())
        .any(|method| {
            accesses(source, method, property, setter)
                && (!method.flags.is_abstract
                    || property_implements_method(source, families, method))
        })
}

/// Whether a concrete property among `families` implements the abstract accessor
/// `method`.
pub(super) fn property_implements_method(
    source: &dyn SymbolSource,
    families: &[(String, Callables)],
    method: &FunctionInfo,
) -> bool {
    families
        .iter()
        .flat_map(|(_, callables)| callables.properties())
        .any(|property| {
            let getter = !property.getter.is_abstract && accesses(source, method, property, false);
            getter
                || property
                    .setter
                    .as_ref()
                    .is_some_and(|setter| !setter.is_abstract)
                    && accesses(source, method, property, true)
        })
}
