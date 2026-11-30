use crate::fir::{DeclarationId, ResolvedModuleIndex, ResolvedTy, StreamedHeaderModule};
use crate::fx_hash::HashMap;
use crate::types::TypeName;

use super::super::Signature;
use super::stable_property_index::StableMemberIndex;
use super::SymbolTable;

pub(super) fn publish(
    index: &mut ResolvedModuleIndex,
    headers: &StreamedHeaderModule,
    table: &SymbolTable,
    classifier_types: &HashMap<DeclarationId, TypeName>,
    resolved_receivers: &HashMap<DeclarationId, ResolvedTy>,
    failed: &[DeclarationId],
    stable_members: &StableMemberIndex,
) -> Result<(), DeclarationId> {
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
                extension_receiver: resolved_receivers.get(&stub.id).copied(),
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
                                    crate::fir::ResolvedValueParameterFlags::new(
                                        signature.vararg_index == Some(ordinal),
                                        signature
                                            .param_defaults
                                            .get(ordinal)
                                            .copied()
                                            .unwrap_or(false),
                                        false,
                                        false,
                                    )
                                    .with_context_kind(header_parameters.get(ordinal).map_or(
                                        crate::types::ContextParameterKind::None,
                                        |parameter| parameter.context_kind,
                                    ))
                                    .with_implicit_integer_coercion(
                                        signature
                                            .implicit_integer_coercion
                                            .get(ordinal)
                                            .copied()
                                            .unwrap_or(false),
                                    )
                                    .with_exact(
                                        signature
                                            .exact_params
                                            .get(ordinal)
                                            .copied()
                                            .unwrap_or(false),
                                    )
                                    .with_no_infer(
                                        signature
                                            .no_infer_params
                                            .get(ordinal)
                                            .copied()
                                            .unwrap_or(false),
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
                    if let Some(bound) = signature.equality_bound {
                        if index
                            .publish_callable_equality_bound(callable, bound)
                            .is_err()
                        {
                            return Err(stub.id);
                        }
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
                        extension_receiver: resolved_receivers.get(&stub.id).copied(),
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
                            super::value_parameter_publication::published_flags(parameter)
                                .with_implicit_integer_coercion(
                                    stable_signature
                                        .and_then(|signature| {
                                            signature.implicit_integer_coercion.get(ordinal)
                                        })
                                        .copied()
                                        .unwrap_or(false),
                                )
                                .with_exact(
                                    stable_signature
                                        .and_then(|signature| signature.exact_params.get(ordinal))
                                        .copied()
                                        .unwrap_or(false),
                                )
                                .with_no_infer(
                                    stable_signature
                                        .and_then(|signature| {
                                            signature.no_infer_params.get(ordinal)
                                        })
                                        .copied()
                                        .unwrap_or(false),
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
                if let Some(bound) = equality_bound {
                    if index
                        .publish_callable_equality_bound(callable, bound)
                        .is_err()
                    {
                        return Err(stub.id);
                    }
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
