//! The class `Signature` and `@Metadata` a source lambda class carries, including a SAM class
//! whose implementation is the lambda body.
//!
//! `Lambda.toString()` asks kotlin-reflect to read that record and render the function type.
//! Without it, reflection falls back to the raw function/SAM interface. The record names the
//! class's typed lambda method (`invoke`, or the selected SAM method), which the class declares
//! beside any erased bridge.

use krusty::ir::type_reflection::type_parameters_named_by;
use krusty::ir::{IrFile, IrParameterRole, IrTypeParameter};
use krusty::types::{Ty, TyKind};

use super::signature_formatter::{JvmSignatureFormatter, Wildcards};

/// What kotlin-reflect reads off the lambda class.
#[derive(Clone, Debug)]
pub(super) struct ClassLambdaReflection {
    pub(super) d1: Vec<String>,
    pub(super) d2: Vec<String>,
}

/// The reflection record of a source lambda whose class was realized in IR: its function type and
/// source form are kept on the class record, since the implementation became its `invoke`.
pub(super) fn reflect_source(
    ir: &IrFile,
    function_type: Ty,
    impl_fn: u32,
    origin: &krusty::ir::IrLambdaOrigin,
    method_name: &str,
    formatter: &JvmSignatureFormatter<'_>,
    annotations_in_metadata: bool,
) -> Result<ClassLambdaReflection, String> {
    let recorded = ir
        .recorded_lambda_type_parameters(impl_fn)
        .ok_or("a source class lambda does not publish its type parameters")?;
    let function_type = approximate_unpublished_type_parameters(function_type, recorded);
    let TyKind::Fun(signature) = function_type.non_null().kind() else {
        return Err("a source class lambda's type is not a function type".to_string());
    };
    let own = signature
        .params
        .get(signature.context_count..)
        .ok_or("a class lambda's context parameters run past its function type")?;
    let (receiver, values) = if signature.has_receiver {
        let (receiver, values) = own
            .split_first()
            .ok_or("a class lambda's receiver is missing from its function type")?;
        (Some(*receiver), values)
    } else {
        (None, own)
    };
    let names = value_parameter_names(ir, impl_fn, values.len())?
        .ok_or("a source class lambda has no parameter identities")?;
    formatter
        .ty_at(&function_type.non_null(), Wildcards::Suppressed)
        .ok_or("a class lambda's function type has no JVM signature")?;
    let parameters = names
        .iter()
        .copied()
        .zip(values.iter().copied())
        .collect::<Vec<_>>();
    let local_classifiers = krusty::metadata::local_classifiers::names(ir);
    let enum_entry_bodies = krusty::metadata::local_classifiers::enum_entry_bodies(ir);
    let anonymous_classifiers = krusty::metadata::local_classifiers::anonymous_names(ir);
    // Realization has fixed the exact typed `invoke` declaration. Its result may be the boxed
    // generic override used by a numbered FunctionN or the scalar implementation reached through
    // FunctionN's packed-array bridge; metadata must describe that declaration, not rebuild a
    // second physical shape from the source function type.
    let implementation = ir
        .functions
        .get(impl_fn as usize)
        .ok_or("a source class lambda has no realized invoke declaration")?;
    let physical = super::method_descriptor(
        &super::jvm_function_params(ir, impl_fn),
        super::jvm_declared_ty(&implementation.ret),
    );
    let record_descriptor = super::super::metadata_method_signatures::requires_function_signature(
        receiver,
        values.iter().copied(),
        signature.ret,
        &physical,
        &local_classifiers,
    );
    let approximate_intersection = |ty| formatter.declaration_approximation(ty);
    let classifier_application = |classifier| formatter.classifier_application(classifier);
    let annotations =
        krusty::metadata::MetadataAnnotations::of_optional(ir.function_annotations.get(&impl_fn));
    let (bytes, strings) = krusty::metadata::lambda_function::build(
        &krusty::metadata::lambda_function::LambdaFunction {
            function_name: krusty::metadata::lambda_function::function_name(origin.form),
            jvm_method: Some(krusty::metadata::lambda_function::JvmMethod {
                name: method_name,
                descriptor: record_descriptor.then_some(physical.as_str()),
            }),
            explicit_suspend: origin.explicit_suspend,
            receiver,
            parameters: &parameters,
            result: signature.ret,
            enhanced_result: origin.enhanced_result,
            result_spelling: &origin.result_spelling,
            type_parameters: recorded,
            local_classifiers: &local_classifiers,
            enum_entry_bodies: &enum_entry_bodies,
            anonymous_classifiers: &anonymous_classifiers,
            intersection_approximation: &approximate_intersection,
            classifier_applications: &classifier_application,
            annotations: &annotations,
            annotations_in_metadata,
        },
    )?;
    Ok(ClassLambdaReflection {
        d1: krusty::metadata::encoding::bytes_to_strings(&bytes),
        d2: strings,
    })
}

/// `function_type` with each type parameter the checker did not publish for the lambda replaced
/// by its bound. A builder-inferred lambda can name a type parameter of the library function that
/// inferred it, an inference variable outside the lambda's scope; kotlinc's declaration
/// approximation replaces it the same way.
pub(super) fn approximate_unpublished_type_parameters(
    function_type: Ty,
    published: &[IrTypeParameter],
) -> Ty {
    let mut named = Vec::new();
    type_parameters_named_by(function_type, &mut named);
    let mut unpublished = Vec::new();
    let mut index = 0;
    while let Some(&name) = named.get(index) {
        index += 1;
        match published
            .iter()
            .find(|parameter| parameter.semantic_name == name)
        {
            Some(parameter) => {
                for &(bound, _) in &parameter.bounds {
                    type_parameters_named_by(bound, &mut named);
                }
            }
            None => unpublished.push(name),
        }
    }
    approximate_type_parameters(function_type, &unpublished)
}

/// `ty` with each type parameter in `names` replaced by its bound, itself approximated.
fn approximate_type_parameters(ty: Ty, names: &[&str]) -> Ty {
    if names.is_empty() {
        return ty;
    }
    let approximate = |ty: Ty| approximate_type_parameters(ty, names);
    match ty.kind() {
        TyKind::TyParam(name, bound) if names.contains(&name.as_str()) => approximate(bound),
        TyKind::Fun(signature) => signature.with_components(
            signature
                .params
                .iter()
                .map(|&parameter| approximate(parameter))
                .collect(),
            approximate(signature.ret),
        ),
        TyKind::Obj(name, arguments) if !arguments.is_empty() => Ty::obj_args_name(
            name,
            &arguments
                .iter()
                .map(|&argument| approximate(argument))
                .collect::<Vec<_>>(),
        ),
        TyKind::Nullable(inner) => Ty::nullable(approximate(inner)),
        TyKind::DefinitelyNotNull(inner) => approximate(inner).non_null(),
        TyKind::PlatformNullable(inner) => Ty::platform_nullable(approximate(inner)),
        TyKind::MutabilityFlexible(inner) => Ty::mutability_flexible(approximate(inner)),
        TyKind::InProjection(inner) => Ty::in_projection(approximate(inner)),
        TyKind::OutProjection(inner) => Ty::out_projection(approximate(inner)),
        TyKind::Intersection(parts) => Ty::intersection(
            &parts
                .iter()
                .map(|&part| approximate(part))
                .collect::<Vec<_>>(),
        ),
        _ => ty,
    }
}

/// Metadata names of the lambda's value parameters, in order. `None` when the implementation has
/// no parameter identities at all.
fn value_parameter_names(
    ir: &IrFile,
    impl_fn: u32,
    value_count: usize,
) -> Result<Option<Vec<&str>>, String> {
    let Some(identities) = ir.function_parameter_identities(impl_fn) else {
        return Ok(None);
    };
    let own_from = ir
        .lambda_own_params_from
        .get(&impl_fn)
        .copied()
        .unwrap_or(0) as usize;
    let own = identities
        .get(own_from..)
        .ok_or("a class lambda's capture prefix is longer than its parameter identities")?;
    let mut names = Vec::new();
    for identity in own {
        if !is_value_parameter(identity.role) {
            continue;
        }
        let Some(name) = crate::parameter_names::metadata(identity) else {
            return Err("a class lambda value parameter has no metadata name".to_string());
        };
        names.push(name);
    }
    if names.len() != value_count {
        return Err(format!(
            "a class lambda records {value_count} value parameters and {} metadata names",
            names.len()
        ));
    }
    Ok(Some(names))
}

fn is_value_parameter(role: IrParameterRole) -> bool {
    matches!(
        role,
        IrParameterRole::Value | IrParameterRole::UnusedValue | IrParameterRole::DestructuredValue
    )
}
