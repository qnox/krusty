use crate::fir::{DeclarationId, ResolvedModuleIndex, ResolvedTy, StreamedHeaderModule};
use crate::fx_hash::HashMap;
use crate::types::TypeName;

use super::super::Signature;
use super::stable_property_index::StableMemberIndex;
use super::SymbolTable;

pub(super) struct PublishedTypes<'a> {
    pub receivers: &'a HashMap<DeclarationId, ResolvedTy>,
    pub backing_fields: &'a HashMap<DeclarationId, ResolvedTy>,
}

pub(super) fn publish(
    index: &mut ResolvedModuleIndex,
    headers: &StreamedHeaderModule,
    table: &SymbolTable,
    classifier_types: &HashMap<DeclarationId, TypeName>,
    types: &PublishedTypes<'_>,
    failed: &[DeclarationId],
    stable_members: &StableMemberIndex,
) -> Result<(), DeclarationId> {
    super::property_shapes::publish_source_property_shapes(
        headers,
        index,
        types.receivers,
        types.backing_fields,
    );
    use crate::fir::DeclarationKind;
    let failed_declarations: crate::fx_hash::HashSet<_> = failed.iter().copied().collect();
    for stub in headers.stubs.iter().filter(|stub| {
        stub.kind == DeclarationKind::Function && failed_declarations.contains(&stub.id)
    }) {
        if index.signature(stub.id).is_some() {
            continue;
        }
        let Some(name) = stub
            .lookup_name
            .and_then(|name| headers.lookup_names.get(name))
        else {
            continue;
        };
        let Some(declaration) = headers.syntax.declaration(stub.id) else {
            continue;
        };
        let crate::fir::HeaderDeclarationKind::Callable {
            parameters,
            context_count,
            ..
        } = declaration.kind
        else {
            continue;
        };
        let packed_parameters = headers.syntax.parameters(parameters);
        let context_value_count = packed_parameters
            .iter()
            .take(context_count as usize)
            .filter(|parameter| parameter.context_kind == crate::types::ContextParameterKind::Named)
            .count() as u32;
        let callable = crate::fir::CallableId::from_raw(stub.id.raw());
        index.publish_failed_function_shape(
            callable,
            stub.id,
            name,
            crate::fir::ResolvedCallableShape {
                context_parameter_count: context_count,
                context_value_count,
                extension_receiver: types.receivers.get(&stub.id).copied(),
            },
        );
        index.publish_callable_parameters(
            callable,
            packed_parameters.iter().map(|parameter| {
                let name = headers
                    .lookup_names
                    .get(parameter.name)
                    .expect("a compact failed callable parameter must retain its spelling");
                (
                    name,
                    super::value_parameter_publication::published_flags(parameter),
                )
            }),
        );
    }
    for stub in headers.stubs.iter().filter(|stub| {
        matches!(
            stub.kind,
            DeclarationKind::Function | DeclarationKind::Constructor
        )
    }) {
        if index.signature(stub.id).is_none() {
            continue;
        }
        let callable = crate::fir::CallableId::from_raw(stub.id.raw());
        match stub.kind {
            DeclarationKind::Function => {
                let name = stub
                    .lookup_name
                    .and_then(|name| headers.lookup_names.get(name))
                    .expect("a function stub must retain its Pass-1 emission spelling");
                if stub
                    .flags
                    .has(crate::fir::DeclarationFlags::COMPILER_GENERATED)
                {
                    let Some((signature, receiver)) =
                        super::stable_function_signature(table, headers, classifier_types, stub.id)
                    else {
                        return Err(stub.id);
                    };
                    let extension_receiver =
                        match receiver.map(crate::fir::ResolvedTy::new).transpose() {
                            Ok(receiver) => receiver,
                            Err(_) => return Err(stub.id),
                        };
                    let header_parameters =
                        super::value_parameter_publication::header_parameters(headers, stub.id);
                    let Some(context_parameters) = header_parameters.get(..signature.context_count)
                    else {
                        return Err(stub.id);
                    };
                    index.publish_function_shape(
                        callable,
                        stub.id,
                        name,
                        crate::fir::ResolvedCallableShape {
                            context_parameter_count: signature.context_count as u32,
                            context_value_count: context_parameters
                                .iter()
                                .filter(|parameter| {
                                    parameter.context_kind
                                        == crate::types::ContextParameterKind::Named
                                })
                                .count() as u32,
                            extension_receiver,
                        },
                        false,
                    );
                    index.publish_callable_parameters(
                        callable,
                        signature
                            .param_names
                            .iter()
                            .enumerate()
                            .map(|(ordinal, name)| {
                                (
                                    name.as_str(),
                                    signature_parameter_flags(
                                        signature,
                                        ordinal,
                                        header_parameters.get(ordinal).map_or(
                                            crate::types::ContextParameterKind::None,
                                            |parameter| parameter.context_kind,
                                        ),
                                    ),
                                )
                            }),
                    );
                    index.publish_callable_behavior(
                        callable,
                        crate::fir::ResolvedCallableBehavior {
                            requires_splice: signature.requires_splice(),
                            projected_return_hazard: signature.projected_return_hazard,
                            plugin_expression: signature.plugin_expression,
                        },
                    );
                    if equality_bound_failed(index, callable, signature.equality_bound) {
                        return Err(stub.id);
                    }
                    continue;
                }
                let declaration = headers
                    .syntax
                    .declaration(stub.id)
                    .expect("a function stub must retain its compact header");
                let crate::fir::HeaderDeclarationKind::Callable {
                    receiver: _,
                    parameters,
                    type_parameters,
                    context_count,
                    ..
                } = declaration.kind
                else {
                    unreachable!("a function stub must own a callable header")
                };
                let context_value_count = headers
                    .syntax
                    .parameters(parameters)
                    .iter()
                    .take(context_count as usize)
                    .filter(|parameter| {
                        parameter.context_kind == crate::types::ContextParameterKind::Named
                    })
                    .count() as u32;
                index.publish_function_shape(
                    callable,
                    stub.id,
                    name,
                    crate::fir::ResolvedCallableShape {
                        context_parameter_count: context_count,
                        context_value_count,
                        extension_receiver: types.receivers.get(&stub.id).copied(),
                    },
                    stub.flags.has(crate::fir::DeclarationFlags::INLINE),
                );
                let stable_signature =
                    super::stable_function_signature(table, headers, classifier_types, stub.id)
                        .map(|(signature, _)| signature);
                let parameters = headers
                    .syntax
                    .parameters(parameters)
                    .iter()
                    .enumerate()
                    .map(|(ordinal, parameter)| {
                        let name = headers
                            .lookup_names
                            .get(parameter.name)
                            .expect("a compact callable parameter must retain its spelling");
                        (
                            name,
                            constrain_parameter_flags(
                                super::value_parameter_publication::published_flags(parameter),
                                stable_signature,
                                ordinal,
                            ),
                        )
                    })
                    .collect::<Vec<_>>();
                index.publish_callable_parameters(callable, parameters);
                index.publish_callable_behavior(
                    callable,
                    crate::fir::ResolvedCallableBehavior {
                        requires_splice: stable_signature.map_or_else(
                            || {
                                headers
                                    .syntax
                                    .type_parameters(type_parameters)
                                    .iter()
                                    .any(|parameter| parameter.flags.is_reified())
                            },
                            Signature::requires_splice,
                        ),
                        projected_return_hazard: stable_signature
                            .is_some_and(|signature| signature.projected_return_hazard),
                        plugin_expression: stable_signature
                            .and_then(|signature| signature.plugin_expression),
                    },
                );
                let equality_bound =
                    stable_signature.and_then(|signature| signature.equality_bound);
                if equality_bound_failed(index, callable, equality_bound) {
                    return Err(stub.id);
                }
            }
            DeclarationKind::Constructor => {
                if stub
                    .flags
                    .has(crate::fir::DeclarationFlags::COMPILER_GENERATED)
                    && headers.syntax.declaration(stub.id).is_none()
                {
                    index.publish_constructor_shape(
                        callable,
                        stub.id,
                        crate::fir::ResolvedCallableShape {
                            context_parameter_count: 0,
                            context_value_count: 0,
                            extension_receiver: None,
                        },
                    );
                    index.publish_callable_parameters(
                        callable,
                        std::iter::empty::<(&str, crate::fir::ResolvedValueParameterFlags)>(),
                    );
                    continue;
                }
                let declaration = headers
                    .syntax
                    .declaration(stub.id)
                    .expect("a constructor stub must retain its compact header");
                let crate::fir::HeaderDeclarationKind::Constructor {
                    context_parameters,
                    parameters,
                } = declaration.kind
                else {
                    unreachable!("a constructor stub must own a constructor header")
                };
                let packed_context_parameters = headers.syntax.parameters(context_parameters);
                let context_parameter_count = u32::try_from(packed_context_parameters.len())
                    .expect("too many constructor context parameters");
                let context_value_count = u32::try_from(
                    packed_context_parameters
                        .iter()
                        .filter(|parameter| {
                            parameter.context_kind == crate::types::ContextParameterKind::Named
                        })
                        .count(),
                )
                .expect("too many named constructor context parameters");
                index.publish_constructor_shape(
                    callable,
                    stub.id,
                    crate::fir::ResolvedCallableShape {
                        context_parameter_count,
                        context_value_count,
                        extension_receiver: None,
                    },
                );
                let mut published_parameters = packed_context_parameters
                    .iter()
                    .map(|parameter| {
                        let name = headers
                            .lookup_names
                            .get(parameter.name)
                            .expect("a compact context parameter must retain its spelling");
                        (
                            name,
                            crate::fir::ResolvedValueParameterFlags::new(
                                false, false, false, false,
                            )
                            .with_context_kind(parameter.context_kind),
                        )
                    })
                    .collect::<Vec<_>>();
                published_parameters.extend(
                    headers
                        .syntax
                        .parameters(parameters)
                        .iter()
                        .enumerate()
                        .map(|(ordinal, parameter)| {
                            let name = headers
                                .lookup_names
                                .get(parameter.name)
                                .expect("a compact constructor parameter must retain its spelling");
                            (
                                name,
                                super::value_parameter_publication::published_flags(parameter)
                                    .with_implicit_integer_coercion(
                                        stable_members.constructor_implicit_integer_coercion(
                                            stub.id, ordinal,
                                        ),
                                    ),
                            )
                        }),
                );
                index.publish_callable_parameters(callable, published_parameters);
            }
            DeclarationKind::Property
            | DeclarationKind::Classifier
            | DeclarationKind::EnumEntry
            | DeclarationKind::TypeAlias
            | DeclarationKind::Accessor
            | DeclarationKind::Initializer => unreachable!("callable publication filter"),
        }
    }
    Ok(())
}

#[rustfmt::skip]
fn signature_parameter_flags(signature: &Signature, ordinal: usize, context: crate::types::ContextParameterKind) -> crate::fir::ResolvedValueParameterFlags {
    let bit = |values: &[bool]| values.get(ordinal).copied().unwrap_or(false);
    crate::fir::ResolvedValueParameterFlags::new(signature.vararg_index == Some(ordinal), bit(&signature.param_defaults), false, false)
        .with_context_kind(context)
        .with_implicit_integer_coercion(bit(&signature.implicit_integer_coercion))
        .with_exact(bit(&signature.exact_params))
        .with_no_infer(bit(&signature.no_infer_params))
}

#[rustfmt::skip]
fn flag_at(signature: Option<&Signature>, ordinal: usize, values: impl Fn(&Signature) -> &[bool]) -> bool {
    signature.and_then(|signature| values(signature).get(ordinal).copied()).unwrap_or(false)
}

#[rustfmt::skip]
fn constrain_parameter_flags(flags: crate::fir::ResolvedValueParameterFlags, signature: Option<&Signature>, ordinal: usize) -> crate::fir::ResolvedValueParameterFlags {
    flags
        .with_implicit_integer_coercion(flag_at(signature, ordinal, |signature| &signature.implicit_integer_coercion))
        .with_exact(flag_at(signature, ordinal, |signature| &signature.exact_params))
        .with_no_infer(flag_at(signature, ordinal, |signature| &signature.no_infer_params))
}

#[rustfmt::skip]
fn equality_bound_failed(index: &mut ResolvedModuleIndex, callable: crate::fir::CallableId, bound: Option<crate::types::Ty>) -> bool {
    bound.is_some_and(|bound| index.publish_callable_equality_bound(callable, bound).is_err())
}
