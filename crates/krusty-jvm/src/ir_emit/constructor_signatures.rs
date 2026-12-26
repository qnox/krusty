//! The parameters a constructor's generic `Signature` is written over
//! (`signature_formatter::constructor_positions` writes it).
//!
//! A primary constructor's parameters are its declared ones, each with its source type, behind the
//! outer instance an inner class takes. An enum constructor and the constructor of an enum entry's
//! subclass take the entry's name and ordinal first.

use super::capture_order::physical;
use super::declaration_types::class_ctor_jvm_tys;
use super::signature_formatter::{ConstructorParameter, JvmSignatureFormatter};
use super::type_descriptor;
use krusty::ir::{ClassId, IrClass, IrCtorArg, IrCtorParameterProvenance, IrFile};
use krusty::types::{Ty, TyKind};

/// The primary constructor's `Signature`, or `None` when it needs none.
pub(super) fn primary_constructor_signature(
    formatter: &JvmSignatureFormatter<'_>,
    ir: &IrFile,
    class_id: ClassId,
    class: &IrClass,
) -> Option<String> {
    formatter
        .for_class(class)
        .constructor_signature(&primary_constructor_parameters(ir, Some(class_id), class))
}

/// The `Signature` of a `@JvmOverloads` overload of the primary constructor that keeps the source
/// parameters `kept` and every prefix parameter, or `None` when it needs none.
pub(super) fn primary_constructor_signature_keeping(
    formatter: &JvmSignatureFormatter<'_>,
    ir: &IrFile,
    class: &IrClass,
    kept: &[usize],
) -> Option<String> {
    let prefix = class.constructor_prefix_count as usize;
    let parameters = primary_constructor_parameters(ir, None, class)
        .into_iter()
        .enumerate()
        .filter(|(position, _)| *position < prefix || kept.contains(&(position - prefix)))
        .map(|(_, parameter)| parameter);
    // An enum's overloads, like its constructor, lead with the constant's name and ordinal.
    let parameters = class
        .is_enum
        .then(enum_prefix)
        .into_iter()
        .flatten()
        .chain(parameters)
        .collect::<Vec<_>>();
    formatter
        .for_class(class)
        .constructor_signature(&parameters)
}

/// An enum's constructor `Signature`: its source parameters behind the name and ordinal.
pub(super) fn enum_constructor_signature(
    formatter: &JvmSignatureFormatter<'_>,
    ir: &IrFile,
    class: &IrClass,
) -> Option<String> {
    let parameters = enum_prefix()
        .chain(primary_constructor_parameters(ir, None, class))
        .collect::<Vec<_>>();
    formatter
        .for_class(class)
        .constructor_signature(&parameters)
}

/// The `Signature` of an enum entry subclass's constructor over the entry's selected parameters.
pub(super) fn enum_entry_constructor_signature(
    formatter: &JvmSignatureFormatter<'_>,
    parameters: &[Ty],
    descriptors: &[Ty],
) -> Option<String> {
    assert_eq!(
        parameters.len(),
        descriptors.len(),
        "an enum entry subclass's selected parameters match its JVM parameters"
    );
    let parameters = enum_prefix()
        .chain(
            parameters
                .iter()
                .zip(descriptors)
                .map(|(&ty, &descriptor)| ConstructorParameter::Regular {
                    ty,
                    descriptor: type_descriptor(descriptor),
                }),
        )
        .collect::<Vec<_>>();
    formatter.constructor_signature(&parameters)
}

fn enum_prefix() -> impl Iterator<Item = ConstructorParameter> {
    [
        ConstructorParameter::EnumSynthetic,
        ConstructorParameter::EnumSynthetic,
    ]
    .into_iter()
}

fn primary_constructor_parameters(
    ir: &IrFile,
    class_id: Option<ClassId>,
    class: &IrClass,
) -> Vec<ConstructorParameter> {
    let descriptors = class_ctor_jvm_tys(ir, class);
    assert_eq!(
        class.ctor_args.len(),
        descriptors.len(),
        "{}: a primary constructor's recorded parameters match its JVM parameters",
        class.fq_name()
    );
    physical(ir, class, class.ctor_args.iter().collect())
        .into_iter()
        .zip(descriptors)
        .map(|(argument, descriptor)| {
            if argument.provenance == IrCtorParameterProvenance::EnclosingInstance {
                let TyKind::Obj(outer, _) = argument.ty.non_null().kind() else {
                    panic!("an inner class's outer instance is a classifier type");
                };
                return ConstructorParameter::OuterInstance(outer);
            }
            if capture_is_added_by_descriptor(ir, class_id, argument) {
                return ConstructorParameter::Descriptor(type_descriptor(descriptor));
            }
            ConstructorParameter::Regular {
                ty: argument.declared_ty.unwrap_or(argument.ty),
                descriptor: type_descriptor(descriptor),
            }
        })
        .collect()
}

/// Whether kotlinc adds the capture parameter to the class by descriptor, so it carries no generic
/// signature: a capture the inlined call supplies, or any capture of an anonymous object
/// regenerated at an inline call.
fn capture_is_added_by_descriptor(
    ir: &IrFile,
    class_id: Option<ClassId>,
    capture: &IrCtorArg,
) -> bool {
    capture.capture.as_ref().is_some_and(|capture| {
        capture.inlined
            || class_id.is_some_and(|id| ir.specialized_anonymous_classes.contains_key(&id))
    })
}

/// Whether the field at `field_index` stores a capture parameter added by descriptor without a
/// generic field signature.
pub(super) fn field_is_inlined_capture(
    ir: &IrFile,
    class_id: Option<ClassId>,
    c: &IrClass,
    field_index: usize,
) -> bool {
    c.ctor_args.iter().any(|argument| {
        argument.field_index == u32::try_from(field_index).ok()
            && capture_is_added_by_descriptor(ir, class_id, argument)
    })
}
