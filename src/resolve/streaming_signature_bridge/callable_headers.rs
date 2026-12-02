use crate::fir::{
    CallableId, DeclarationFlags, DeclarationId, DeclarationKind, HeaderDeclarationKind,
    HeaderParameter, ResolvedCallableBehavior, ResolvedCallableShape, ResolvedModuleIndex,
    ResolvedTy, ResolvedValueParameterFlags as Flags, StreamedHeaderModule,
};
use crate::fx_hash::HashMap;
use crate::types::{ContextParameterKind, Ty, TypeName};

use super::super::Signature;
use super::stable_function_signature;
use super::stable_property_index::StableMemberIndex;
use super::value_parameter_publication::{header_parameters, published_flags};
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
    super::property_shapes::publish(headers, index, types.receivers, types.backing_fields);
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
        let HeaderDeclarationKind::Callable {
            parameters,
            context_count,
            ..
        } = declaration.kind
        else {
            continue;
        };
        let packed_parameters = headers.syntax.parameters(parameters);
        let context_value_count =
            named_count(packed_parameters.iter().take(context_count as usize)) as u32;
        let callable = CallableId::from_raw(stub.id.raw());
        index.publish_failed_function_shape(
            callable,
            stub.id,
            name,
            ResolvedCallableShape {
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
                    .expect("parameter spelling");
                (name, published_flags(parameter))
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
        let callable = CallableId::from_raw(stub.id.raw());
        match stub.kind {
            DeclarationKind::Function => {
                let name = stub
                    .lookup_name
                    .and_then(|name| headers.lookup_names.get(name))
                    .expect("function spelling");
                if stub.flags.has(DeclarationFlags::COMPILER_GENERATED) {
                    let Some((signature, receiver)) =
                        stable_function_signature(table, headers, classifier_types, stub.id)
                    else {
                        return Err(stub.id);
                    };
                    let extension_receiver = match receiver.map(ResolvedTy::new).transpose() {
                        Ok(receiver) => receiver,
                        Err(_) => return Err(stub.id),
                    };
                    let header_parameters = header_parameters(headers, stub.id);
                    let Some(context_parameters) = header_parameters.get(..signature.context_count)
                    else {
                        return Err(stub.id);
                    };
                    index.publish_function_shape(
                        callable,
                        stub.id,
                        name,
                        ResolvedCallableShape {
                            context_parameter_count: signature.context_count as u32,
                            context_value_count: named_count(context_parameters.iter()) as u32,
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
                                        header_parameters,
                                        ordinal,
                                    ),
                                )
                            }),
                    );
                    index.publish_callable_behavior(
                        callable,
                        ResolvedCallableBehavior {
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
                let declaration = headers.syntax.declaration(stub.id).expect("compact header");
                let HeaderDeclarationKind::Callable {
                    receiver: _,
                    parameters,
                    type_parameters,
                    context_count,
                    ..
                } = declaration.kind
                else {
                    unreachable!("function header")
                };
                let context_value_count = named_count(
                    headers
                        .syntax
                        .parameters(parameters)
                        .iter()
                        .take(context_count as usize),
                ) as u32;
                index.publish_function_shape(
                    callable,
                    stub.id,
                    name,
                    ResolvedCallableShape {
                        context_parameter_count: context_count,
                        context_value_count,
                        extension_receiver: types.receivers.get(&stub.id).copied(),
                    },
                    stub.flags.has(DeclarationFlags::INLINE),
                );
                let stable_signature =
                    stable_function_signature(table, headers, classifier_types, stub.id)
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
                            .expect("parameter spelling");
                        (
                            name,
                            constrain_parameter_flags(
                                published_flags(parameter),
                                stable_signature,
                                ordinal,
                            ),
                        )
                    })
                    .collect::<Vec<_>>();
                index.publish_callable_parameters(callable, parameters);
                index.publish_callable_behavior(
                    callable,
                    ResolvedCallableBehavior {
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
                if stub.flags.has(DeclarationFlags::COMPILER_GENERATED)
                    && headers.syntax.declaration(stub.id).is_none()
                {
                    index.publish_constructor_shape(
                        callable,
                        stub.id,
                        ResolvedCallableShape {
                            context_parameter_count: 0,
                            context_value_count: 0,
                            extension_receiver: None,
                        },
                    );
                    index
                        .publish_callable_parameters(callable, std::iter::empty::<(&str, Flags)>());
                    continue;
                }
                let declaration = headers.syntax.declaration(stub.id).expect("compact header");
                let HeaderDeclarationKind::Constructor {
                    context_parameters,
                    parameters,
                } = declaration.kind
                else {
                    unreachable!("constructor header")
                };
                let packed_context_parameters = headers.syntax.parameters(context_parameters);
                let context_parameter_count = u32::try_from(packed_context_parameters.len())
                    .expect("too many context parameters");
                let context_value_count =
                    u32::try_from(named_count(packed_context_parameters.iter()))
                        .expect("too many named context parameters");
                index.publish_constructor_shape(
                    callable,
                    stub.id,
                    ResolvedCallableShape {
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
                            .expect("parameter spelling");
                        (
                            name,
                            Flags::new(false, false, false, false)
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
                                .expect("parameter spelling");
                            (
                                name,
                                published_flags(parameter).with_implicit_integer_coercion(
                                    stable_members
                                        .constructor_implicit_integer_coercion(stub.id, ordinal),
                                ),
                            )
                        }),
                );
                index.publish_callable_parameters(callable, published_parameters);
            }
            _ => unreachable!("callable publication filter"),
        }
    }
    Ok(())
}

fn named_count<'a>(parameters: impl Iterator<Item = &'a HeaderParameter>) -> usize {
    parameters
        .filter(|parameter| parameter.context_kind == ContextParameterKind::Named)
        .count()
}

fn signature_parameter_flags(
    signature: &Signature,
    header_parameters: &[HeaderParameter],
    ordinal: usize,
) -> Flags {
    let bit = |values: &[bool]| values.get(ordinal).copied().unwrap_or(false);
    let context = header_parameters
        .get(ordinal)
        .map_or(ContextParameterKind::None, |parameter| {
            parameter.context_kind
        });
    Flags::new(
        signature.vararg_index == Some(ordinal),
        bit(&signature.param_defaults),
        false,
        false,
    )
    .with_context_kind(context)
    .with_implicit_integer_coercion(bit(&signature.implicit_integer_coercion))
    .with_exact(bit(&signature.exact_params))
    .with_no_infer(bit(&signature.no_infer_params))
}

fn flag_at(
    signature: Option<&Signature>,
    ordinal: usize,
    values: impl Fn(&Signature) -> &[bool],
) -> bool {
    signature
        .and_then(|signature| values(signature).get(ordinal).copied())
        .unwrap_or(false)
}

fn constrain_parameter_flags(flags: Flags, signature: Option<&Signature>, ordinal: usize) -> Flags {
    let coercion = flag_at(signature, ordinal, |s| &s.implicit_integer_coercion);
    let exact = flag_at(signature, ordinal, |signature| &signature.exact_params);
    let no_infer = flag_at(signature, ordinal, |signature| &signature.no_infer_params);
    flags
        .with_implicit_integer_coercion(coercion)
        .with_exact(exact)
        .with_no_infer(no_infer)
}

fn equality_bound_failed(
    index: &mut ResolvedModuleIndex,
    callable: CallableId,
    bound: Option<Ty>,
) -> bool {
    bound.is_some_and(|bound| {
        index
            .publish_callable_equality_bound(callable, bound)
            .is_err()
    })
}

/// Default retention of every annotation class whose classifier header finalized.
///
/// The checked-annotation pass replaces this default with a declared `@Retention`. That pass
/// still runs when another declaration stops signature finalization, so each return of a
/// finalized index publishes these policies once, before that pass.
pub(super) fn publish_annotation_policies(index: &mut ResolvedModuleIndex, table: &SymbolTable) {
    for (&classifier, &retention) in &table.annotation_retentions {
        if index.classifier_declaration(classifier).is_some() {
            index.publish_annotation_policy(classifier, retention);
        }
    }
}
