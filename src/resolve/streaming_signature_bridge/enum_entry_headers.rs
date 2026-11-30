//! Callable headers for methods declared in an enum entry.
//!
//! Pass 1 solves those signatures with every other function. A later publication failure can
//! return before their callable identities are recorded, and the checker then has no header to
//! read while it walks the entry. Record the identity as soon as the signature attempt is done:
//! the solved shape when publication succeeded, and the coordinate-free declaration shape when it
//! did not. The unresolved type that stopped publication stays the frontend diagnostic.

use crate::fir::{DeclarationFlags, DeclarationId, DeclarationKind, ResolvedTy};
use crate::fx_hash::HashMap;
use crate::types::TypeName;

use super::SymbolTable;

struct HeaderPublication<'a> {
    index: &'a mut crate::fir::ResolvedModuleIndex,
    headers: &'a crate::fir::StreamedHeaderModule,
    table: &'a SymbolTable,
    classifier_types: &'a HashMap<DeclarationId, TypeName>,
    resolved_receivers: &'a HashMap<DeclarationId, ResolvedTy>,
}

pub(super) fn publish_callable_headers(
    index: &mut crate::fir::ResolvedModuleIndex,
    headers: &crate::fir::StreamedHeaderModule,
    table: &SymbolTable,
    classifier_types: &HashMap<DeclarationId, TypeName>,
    resolved_receivers: &HashMap<DeclarationId, ResolvedTy>,
) {
    let mut publication = HeaderPublication {
        index,
        headers,
        table,
        classifier_types,
        resolved_receivers,
    };
    for stub in headers.stubs.iter() {
        if stub.kind != DeclarationKind::Function
            || stub.flags.has(DeclarationFlags::COMPILER_GENERATED)
            || publication
                .index
                .callable_for_declaration(stub.id)
                .is_some()
            || !super::super::enum_entry_method_owner::is_entry_method(headers, stub.id)
        {
            continue;
        }
        let Some(name) = stub
            .lookup_name
            .and_then(|name| headers.lookup_names.get(name))
        else {
            continue;
        };
        if publication.index.signature(stub.id).is_some() {
            publication.publish_solved(stub, name);
        } else {
            publication.publish_failed(stub, name);
        }
    }
}

impl HeaderPublication<'_> {
    fn publish_failed(&mut self, stub: &crate::fir::DeclarationStub, name: &str) {
        let Some(declaration) = self.headers.syntax.declaration(stub.id) else {
            return;
        };
        let crate::fir::HeaderDeclarationKind::Callable {
            parameters,
            context_count,
            ..
        } = declaration.kind
        else {
            return;
        };
        let packed_parameters = self.headers.syntax.parameters(parameters);
        let context_value_count = packed_parameters
            .iter()
            .take(context_count as usize)
            .filter(|parameter| parameter.context_kind == crate::types::ContextParameterKind::Named)
            .count() as u32;
        let callable = crate::fir::CallableId::from_raw(stub.id.raw());
        self.index.publish_failed_function_shape(
            callable,
            stub.id,
            name,
            crate::fir::ResolvedCallableShape {
                context_parameter_count: context_count,
                context_value_count,
                extension_receiver: self.resolved_receivers.get(&stub.id).copied(),
            },
        );
        self.index.publish_callable_parameters(
            callable,
            packed_parameters.iter().map(|parameter| {
                let name = self
                    .headers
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

    fn publish_solved(&mut self, stub: &crate::fir::DeclarationStub, name: &str) {
        let Some(declaration) = self.headers.syntax.declaration(stub.id) else {
            return;
        };
        let crate::fir::HeaderDeclarationKind::Callable {
            parameters,
            type_parameters,
            context_count,
            ..
        } = declaration.kind
        else {
            return;
        };
        let packed_parameters = self.headers.syntax.parameters(parameters);
        let context_value_count = packed_parameters
            .iter()
            .take(context_count as usize)
            .filter(|parameter| parameter.context_kind == crate::types::ContextParameterKind::Named)
            .count() as u32;
        let callable = crate::fir::CallableId::from_raw(stub.id.raw());
        self.index.publish_function_shape(
            callable,
            stub.id,
            name,
            crate::fir::ResolvedCallableShape {
                context_parameter_count: context_count,
                context_value_count,
                extension_receiver: self.resolved_receivers.get(&stub.id).copied(),
            },
            stub.flags.has(DeclarationFlags::INLINE),
        );
        let stable_signature = super::stable_function_signature(
            self.table,
            self.headers,
            self.classifier_types,
            stub.id,
        )
        .map(|(signature, _)| signature);
        let published_parameters = packed_parameters
            .iter()
            .enumerate()
            .map(|(ordinal, parameter)| {
                let name = self
                    .headers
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
                                .and_then(|signature| signature.no_infer_params.get(ordinal))
                                .copied()
                                .unwrap_or(false),
                        ),
                )
            })
            .collect::<Vec<_>>();
        self.index
            .publish_callable_parameters(callable, published_parameters);
        self.index.publish_callable_behavior(
            callable,
            crate::fir::ResolvedCallableBehavior {
                requires_splice: stable_signature.map_or_else(
                    || {
                        self.headers
                            .syntax
                            .type_parameters(type_parameters)
                            .iter()
                            .any(|parameter| parameter.flags.is_reified())
                    },
                    super::super::Signature::requires_splice,
                ),
                projected_return_hazard: stable_signature
                    .is_some_and(|signature| signature.projected_return_hazard),
                plugin_expression: stable_signature
                    .and_then(|signature| signature.plugin_expression),
            },
        );
        let Some(bound) = stable_signature.and_then(|signature| signature.equality_bound) else {
            return;
        };
        // The header is already recorded. An unpublishable bound is the signature diagnostic,
        // not a reason to drop the callable the checker reads.
        let _ = self.index.publish_callable_equality_bound(callable, bound);
    }
}
