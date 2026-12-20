//! Materialization of dependency callable references from provider-owned stable identities.

use crate::fir::{
    FirAdaptedReferenceArgument, FirCallableReferenceBinding, FirCallableReferenceTarget,
    FirReceiver, FirReferenceAdaptation,
};
use crate::ir::{ExprId, IrCallableReference, IrCheckedArgument, IrExpr};
use crate::types::{Ty, TyKind};

use super::callable_reference_adapters::CallableReferenceAdapterSpec;
use super::{BodyLowering, FirLoweringFailure};

pub(super) struct CheckedExternalReference {
    pub(super) ty: Ty,
    pub(super) reflection_owner: Option<crate::types::TypeName>,
}

/// The dispatch, extension and context arguments bound into a dependency callable reference.
pub(super) struct ExternalReferenceReceivers<'a> {
    pub(super) dispatch: Option<FirReceiver>,
    pub(super) extension: Option<FirReceiver>,
    pub(super) contexts: &'a [FirReceiver],
}

impl BodyLowering<'_> {
    /// A dependency callable reference is an ordinary [`IrExpr::CallableReference`]: a generated
    /// adapter calls the provider-selected declaration, and the target backend chooses its carrier
    /// exactly as for a module declaration. Bound contexts precede the optional captured receiver
    /// in the adapter's argument frame.
    pub(super) fn checked_external_callable_reference(
        &mut self,
        target: FirCallableReferenceTarget,
        binding: FirCallableReferenceBinding,
        receivers: ExternalReferenceReceivers<'_>,
        substitutions: &[crate::fir::FirTypeSubstitution],
        adaptation: Option<&FirReferenceAdaptation>,
        reference: CheckedExternalReference,
    ) -> Result<ExprId, FirLoweringFailure> {
        let ExternalReferenceReceivers {
            dispatch: dispatch_receiver,
            extension: extension_receiver,
            contexts: context_receivers,
        } = receivers;
        let FirCallableReferenceTarget::External {
            declaration,
            singleton_dispatch,
            default_provider,
            receiver,
            declared_receiver,
            extension_receiver: target_is_extension,
            parameters,
            vararg_parameter,
            result,
            declared_result,
            semantic_role,
            overridden_declarations,
            suspend: declaration_suspend,
            inline,
        } = target
        else {
            unreachable!("module references stay on the module materializer")
        };
        let CheckedExternalReference {
            ty: reference_ty,
            reflection_owner,
        } = reference;
        let TyKind::Fun(reference) = reference_ty.non_null().kind() else {
            return Err(FirLoweringFailure::UnsupportedExternalCallableReference(
                declaration,
            ));
        };
        let enum_entry_owner = self.enum_entry_dispatch_class(dispatch_receiver);
        let dispatch_capture = dispatch_receiver
            .map(|receiver| self.expression_with_conversion(receiver.value, receiver.conversion))
            .transpose()?;
        let extension_capture = extension_receiver
            .map(|receiver| self.expression_with_conversion(receiver.value, receiver.conversion))
            .transpose()?;
        if dispatch_capture.is_some() && extension_capture.is_some() {
            return Err(FirLoweringFailure::UnsupportedExternalCallableReference(
                declaration,
            ));
        }

        let context_count = context_receivers.len();
        if context_count > parameters.len() || (context_count != 0 && adaptation.is_none()) {
            return Err(FirLoweringFailure::UnsupportedExternalCallableReference(
                declaration,
            ));
        }
        let mut captures = Vec::with_capacity(context_count + 1);
        let mut capture_types = Vec::with_capacity(context_count + 1);
        for (context, parameter) in context_receivers.iter().zip(parameters.iter()) {
            captures.push(self.expression_with_conversion(context.value, context.conversion)?);
            capture_types.push(parameter.get());
        }
        let captured_receiver = dispatch_capture.or(extension_capture).map(|value| {
            let slot = captures.len() as u32;
            captures.push(value);
            capture_types.push(
                dispatch_capture
                    .and(enum_entry_owner)
                    .map(Ty::obj_name)
                    .unwrap_or_else(|| {
                        receiver
                            .expect("a checked bound reference has a receiver")
                            .get()
                    }),
            );
            slot
        });
        let own_start = captures.len() as u32;
        let mut adapter_input_types = reference.params.clone();
        let mut own_parameter_slots = (0..reference.params.len() as u32).collect::<Vec<_>>();
        let unbound_receiver = if binding == FirCallableReferenceBinding::Unbound {
            let receiver_type = receiver.ok_or(
                FirLoweringFailure::UnsupportedExternalCallableReference(declaration),
            )?;
            let Some(input) = adapter_input_types.first_mut() else {
                return Err(FirLoweringFailure::UnsupportedExternalCallableReference(
                    declaration,
                ));
            };
            IrCallableReference::apply_adapter_target_type(
                input,
                declared_receiver.unwrap_or(receiver_type).get(),
            );
            own_parameter_slots.remove(0);
            Some(self.ir.add_expr(IrExpr::GetValue(own_start)))
        } else {
            None
        };
        let selected_receiver = captured_receiver
            .map(|slot| self.ir.add_expr(IrExpr::GetValue(slot)))
            .or(unbound_receiver);
        let (dispatch_receiver, extension_receiver) = if target_is_extension {
            (None, selected_receiver)
        } else {
            (selected_receiver, None)
        };

        let arguments = if let Some(adaptation) = adaptation {
            if adaptation.arguments.len() != parameters.len() {
                return Err(FirLoweringFailure::UnsupportedExternalCallableReference(
                    declaration,
                ));
            }
            adaptation
                .arguments
                .iter()
                .enumerate()
                .map(|(parameter, argument)| {
                    let parameter = parameter as u32;
                    Ok(match argument {
                        FirAdaptedReferenceArgument::Value(source) => {
                            let Some(input) = adapter_input_types.get_mut(*source as usize) else {
                                return Err(
                                    FirLoweringFailure::UnsupportedExternalCallableReference(
                                        declaration,
                                    ),
                                );
                            };
                            let target = parameters[parameter as usize].get();
                            IrCallableReference::apply_vararg_adapter_target_type(
                                input,
                                target,
                                vararg_parameter == Some(parameter),
                            );
                            let value = self.ir.add_expr(IrExpr::GetValue(own_start + *source));
                            super::checked_arguments::reference_argument(
                                self.ir,
                                parameter,
                                value,
                                target,
                                vararg_parameter,
                            )
                        }
                        FirAdaptedReferenceArgument::Context => {
                            if parameter as usize >= context_count {
                                return Err(
                                    FirLoweringFailure::UnsupportedExternalCallableReference(
                                        declaration,
                                    ),
                                );
                            }
                            IrCheckedArgument::Expression {
                                parameter,
                                value: self.ir.add_expr(IrExpr::GetValue(parameter)),
                                context: Default::default(),
                            }
                        }
                        FirAdaptedReferenceArgument::Default => {
                            IrCheckedArgument::Default { parameter }
                        }
                        FirAdaptedReferenceArgument::Vararg {
                            values,
                            whole_array,
                            ..
                        } => {
                            let array_type = parameters[parameter as usize].get();
                            let input_type = if *whole_array {
                                Some(array_type)
                            } else {
                                array_type.array_read_elem()
                            };
                            let elements = values
                                .iter()
                                .copied()
                                .map(|source| {
                                    adapter_input_types.get_mut(source as usize).map(|input| {
                                        if let Some(input_type) = input_type {
                                            IrCallableReference::apply_vararg_adapter_target_type(
                                                input,
                                                input_type,
                                                *whole_array,
                                            );
                                        }
                                        (
                                            self.ir.add_expr(IrExpr::GetValue(own_start + source)),
                                            *whole_array,
                                        )
                                    })
                                })
                                .collect::<Option<Vec<_>>>()
                                .ok_or(FirLoweringFailure::UnsupportedExternalCallableReference(
                                    declaration,
                                ))?;
                            IrCheckedArgument::Vararg {
                                parameter,
                                array_type,
                                elements,
                                source_line: 0,
                            }
                        }
                    })
                })
                .collect::<Result<Vec<_>, FirLoweringFailure>>()?
        } else {
            if own_parameter_slots.len() != parameters.len() {
                return Err(FirLoweringFailure::UnsupportedExternalCallableReference(
                    declaration,
                ));
            }
            own_parameter_slots
                .into_iter()
                .enumerate()
                .map(|(parameter, source)| {
                    let target = parameters[parameter].get();
                    IrCallableReference::apply_vararg_adapter_target_type(
                        &mut adapter_input_types[source as usize],
                        target,
                        vararg_parameter == Some(parameter as u32),
                    );
                    let value = self.ir.add_expr(IrExpr::GetValue(own_start + source));
                    super::checked_arguments::reference_argument(
                        self.ir,
                        parameter as u32,
                        value,
                        target,
                        vararg_parameter,
                    )
                })
                .collect()
        };
        // Call normalization belongs to the synthesized adapter method, whose capture and own
        // parameters occupy the prefix of its value-slot namespace. Do not allocate its spills in
        // the enclosing source body's namespace: those indices are interpreted afresh when the
        // adapter method is emitted.
        let enclosing_temporary = self.next_temporary;
        self.next_temporary = u32::try_from(captures.len() + reference.params.len())
            .expect("too many external callable-reference adapter parameters");
        let call = self.external_call(super::source_calls::ExternalCallRequest {
            target: declaration,
            singleton_dispatch,
            default_provider,
            receiver_ty: receiver,
            declared_receiver,
            declaring_receiver: None,
            parameters: &parameters,
            result,
            declared_result,
            overridden_results: &[],
            semantic_role,
            overridden_declarations: &overridden_declarations,
            suspend: declaration_suspend,
            inline,
            inline_plan: None,
            substitutions,
            extension_receiver_parameter: None,
            dispatch_receiver,
            dispatch_class: (!target_is_extension)
                .then(|| enum_entry_owner.or_else(|| Self::static_class(receiver)))
                .flatten(),
            extension_receiver,
            arguments: &arguments,
            source_line: None,
        });
        self.next_temporary = enclosing_temporary;
        let call = call.ok_or(FirLoweringFailure::UnsupportedExternalCallableReference(
            declaration,
        ))?;
        let body = self
            .ir
            .callable_reference_adapter_body(call, result.get(), reference.ret);
        let function = self
            .add_callable_reference_adapter(CallableReferenceAdapterSpec::from_signature(
                "$fir_external_ref",
                capture_types,
                reference,
                body,
            ))
            .function;
        self.ir
            .lambda_own_params_from
            .insert(function, captures.len() as u32);
        self.attach_generated_static_to_lexical_class(function);
        let bound_receiver = captured_receiver.map(|slot| captures.remove(slot as usize));
        Ok(self.ir.add_expr(IrExpr::CallableReference(Box::new(
            crate::ir::IrCallableReference {
                target: crate::ir::IrCallableReferenceTarget::External {
                    declaration,
                    receiver: dispatch_capture
                        .and(enum_entry_owner)
                        .map(Ty::obj_name)
                        .or_else(|| receiver.map(crate::fir::ResolvedTy::get)),
                },
                adapter: function,
                captures,
                bound_receiver,
                bound_contexts: u32::try_from(context_count)
                    .expect("too many bound context arguments"),
                function_type: reference_ty,
                declaration_parameters: parameters
                    .iter()
                    .map(|parameter| parameter.get())
                    .collect(),
                declaration_result: result.get(),
                declaration_suspend,
                adaptation: adaptation.cloned().map(Box::new),
                adapter_input_types: adapter_input_types.into_boxed_slice(),
                reflection_owner,
                reflective_classifiers: None,
            },
        ))))
    }
}
