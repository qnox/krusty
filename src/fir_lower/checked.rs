use crate::fir::{
    CallableId, FirCall, FirCallArgument, FirCallTarget, FirConstructorCall,
    FirConstructorCaptureArgument, FirConstructorTarget, FirExprKind, FirPropertyReferenceTarget,
    FirPropertyTarget, FirReceiver, FirTypeParameterRef, FirTypeSubstitution,
};
use crate::ir::{
    ExprId, IrCheckedArgument, IrCheckedConstructorTarget, IrCheckedOperation,
    IrCheckedSubstitution, IrExpr,
};

use super::source_calls::{
    ConstructorExpansion, ExternalConstructorRequest, ModuleConstructorRequest,
};
use super::{BodyLowering, FirLoweringFailure};

/// A checked callable reference as FIR records it: the resolved target, how it binds its
/// receivers, and the function type it is used at.
pub(super) struct CheckedCallableReference<'a> {
    pub(super) target: crate::fir::FirCallableReferenceTarget,
    pub(super) binding: crate::fir::FirCallableReferenceBinding,
    pub(super) dispatch_receiver: Option<FirReceiver>,
    pub(super) extension_receiver: Option<FirReceiver>,
    pub(super) context_arguments: &'a [FirReceiver],
    pub(super) substitutions: &'a [FirTypeSubstitution],
    pub(super) adaptation: Option<&'a crate::fir::FirReferenceAdaptation>,
    pub(super) reference_ty: crate::types::Ty,
    pub(super) reflective: bool,
    pub(super) reflection_owner: Option<crate::types::TypeName>,
}

struct MaterializedCallableReference {
    ty: crate::types::Ty,
    reflection_owner: Option<crate::types::TypeName>,
    bound_member_vararg: Option<crate::fir::ResolvedTy>,
}

/// Dispatch and extension receivers already lowered for one callable reference.
struct BoundCallableReceivers {
    dispatch: Option<ExprId>,
    extension: Option<ExprId>,
    /// Values the reference site selected for the declaration's leading context parameters.
    contexts: Vec<ExprId>,
}

/// The receivers a checked property read or write carries together.
pub(super) struct CheckedPropertyReceivers<'a> {
    pub(super) dispatch_receiver: Option<FirReceiver>,
    pub(super) extension_receiver: Option<FirReceiver>,
    pub(super) context_arguments: &'a [FirReceiver],
}

impl BodyLowering<'_> {
    fn constructor_capture_argument(
        &mut self,
        argument: FirConstructorCaptureArgument,
    ) -> Result<(ExprId, crate::types::Ty), FirLoweringFailure> {
        let expression = self
            .body
            .expr(argument.value)
            .ok_or(FirLoweringFailure::MissingExpression(argument.value))?;
        let ty = expression.ty.get();
        if !argument.shared_cell_holder {
            return Ok((self.expression(argument.value)?, ty));
        }
        let holder = match expression.kind {
            FirExprKind::ValueRead(value) => {
                if self.shared_local_type(value).is_none() {
                    return Err(FirLoweringFailure::InvalidConstructorCaptureArgument(
                        argument.value,
                    ));
                }
                self.ir.add_expr(IrExpr::GetValue(self.value_slot(value)))
            }
            FirExprKind::CapturedValueRead {
                enclosing_depth,
                source,
            } => self.captured_value_holder(enclosing_depth, source)?,
            _ => {
                return Err(FirLoweringFailure::InvalidConstructorCaptureArgument(
                    argument.value,
                ));
            }
        };
        Ok((holder, ty))
    }

    pub(super) fn shared_cell_new(
        &mut self,
        element: crate::fir::ResolvedTy,
        initial: Option<ExprId>,
    ) -> ExprId {
        self.ir.add_expr(IrExpr::RefNew {
            elem: element.get(),
            init: initial,
        })
    }

    pub(super) fn shared_cell_read(
        &mut self,
        slot: u32,
        element: crate::fir::ResolvedTy,
    ) -> ExprId {
        let holder = self.ir.add_expr(IrExpr::GetValue(slot));
        self.ir.add_expr(IrExpr::RefGet {
            elem: element.get(),
            holder,
        })
    }

    pub(super) fn shared_cell_write(
        &mut self,
        slot: u32,
        element: crate::fir::ResolvedTy,
        value: ExprId,
    ) -> ExprId {
        let holder = self.ir.add_expr(IrExpr::GetValue(slot));
        self.ir.add_expr(IrExpr::RefSet {
            elem: element.get(),
            holder,
            value,
        })
    }

    pub(super) fn checked_singleton(&mut self, classifier: crate::types::TypeName) -> ExprId {
        self.ir.add_expr(IrExpr::SingletonValue { classifier })
    }

    pub(super) fn checked_class_literal(
        &mut self,
        classifier: Option<crate::fir::ResolvedTy>,
        value: Option<crate::fir::FirExprId>,
    ) -> Result<ExprId, FirLoweringFailure> {
        let value = value.map(|value| self.expression(value)).transpose()?;
        let classifier = classifier.map(crate::fir::ResolvedTy::get);
        Ok(self.ir.add_expr(IrExpr::KClassLiteral {
            classifier,
            value,
            type_argument: classifier.is_some_and(|ty| ty.ty_param_name().is_some()),
        }))
    }

    /// Read one parameter of a structural callable-reference adapter at the checker-selected target
    /// boundary. Source and target are both final FIR facts; a differing type therefore requires an
    /// explicit common-IR coercion. Backends consume that operation for representation changes such
    /// as `Int` -> `Number`/`Any` boxing or nullable-bottom -> reference narrowing without repeating
    /// assignability analysis.
    fn adapted_reference_argument_read(
        &mut self,
        slot: u32,
        source: crate::types::Ty,
        target: crate::types::Ty,
    ) -> ExprId {
        let read = self.ir.add_expr(IrExpr::GetValue(slot));
        // Like any checked read, the parameter has its semantic type: a function value is one
        // the backend reads where it lives instead of copying it.
        self.ir.set_logical_type(read, source);
        if source != target {
            self.ir.add_expr(IrExpr::type_op(
                crate::ir::IrTypeOp::ImplicitCoercion,
                read,
                target,
            ))
        } else {
            read
        }
    }

    pub(super) fn checked_callable_reference(
        &mut self,
        reference: CheckedCallableReference<'_>,
    ) -> Result<ExprId, FirLoweringFailure> {
        let CheckedCallableReference {
            target,
            binding,
            dispatch_receiver,
            extension_receiver,
            context_arguments,
            substitutions,
            adaptation,
            reference_ty,
            reflective,
            reflection_owner,
        } = reference;
        if let crate::fir::FirCallableReferenceTarget::Constructor {
            target,
            classifier,
            outer,
            parameters,
            vararg_parameter,
            result,
        } = &target
        {
            return self.materialize_constructor_reference(
                super::classifier_references::ConstructorReferenceTarget {
                    target,
                    classifier: *classifier,
                    outer: *outer,
                    parameters,
                    vararg_parameter: *vararg_parameter,
                    result: *result,
                },
                binding,
                dispatch_receiver,
                adaptation,
                reference_ty,
                reflective,
            );
        }
        if let crate::fir::FirCallableReferenceTarget::Classifier {
            classifier,
            operation,
            parameters,
            result,
        } = &target
        {
            if dispatch_receiver.is_some() || extension_receiver.is_some() {
                return Err(FirLoweringFailure::UnsupportedClassifierCallableReference(
                    *classifier,
                ));
            }
            return self.checked_classifier_callable_reference(
                super::classifier_references::ClassifierCallable {
                    classifier: *classifier,
                    operation: operation.clone(),
                    parameters,
                    result: *result,
                },
                binding,
                adaptation,
                reference_ty,
                reflective,
            );
        }
        if let crate::fir::FirCallableReferenceTarget::ArrayFactory {
            declaration,
            operation,
            array_type,
            element_type,
            parameters,
        } = &target
        {
            if dispatch_receiver.is_some() || extension_receiver.is_some() {
                return Err(FirLoweringFailure::UnsupportedIntrinsicCall);
            }
            return self.checked_array_factory_reference(
                super::array_references::ArrayFactoryReference {
                    declaration: *declaration,
                    operation: *operation,
                    array_type: *array_type,
                    element_type: *element_type,
                    parameters,
                    reflection_owner,
                },
                binding,
                adaptation,
                reference_ty,
            );
        }
        let crate::fir::FirCallableReferenceTarget::Module {
            callable: target,
            bound_member_vararg,
        } = target
        else {
            return self.checked_external_callable_reference(
                target,
                binding,
                super::external_references::ExternalReferenceReceivers {
                    dispatch: dispatch_receiver,
                    extension: extension_receiver,
                    contexts: context_arguments,
                },
                substitutions,
                adaptation,
                super::external_references::CheckedExternalReference {
                    ty: reference_ty,
                    reflection_owner,
                },
            );
        };
        let target = super::expect_realization::realized_callable(self.index, target);
        let callable = self
            .index
            .callable(target)
            .ok_or(FirLoweringFailure::MissingCallable(target))?;
        let dispatch_receiver = self.receiver(dispatch_receiver)?;
        let extension_receiver = self.receiver(extension_receiver)?;
        let contexts = context_arguments
            .iter()
            .map(|argument| self.receiver(Some(*argument)))
            .collect::<Result<Vec<_>, _>>()?
            .into_iter()
            .flatten()
            .collect::<Vec<_>>();
        if let Some(reference) = self.materialize_callable_reference(
            callable,
            binding,
            BoundCallableReceivers {
                dispatch: dispatch_receiver,
                extension: extension_receiver,
                contexts,
            },
            substitutions,
            adaptation,
            MaterializedCallableReference {
                ty: reference_ty,
                reflection_owner,
                bound_member_vararg,
            },
        )? {
            return Ok(reference);
        }
        Err(FirLoweringFailure::UnsupportedCallableReference(target))
    }

    fn materialize_callable_reference(
        &mut self,
        callable: crate::fir::ResolvedCallableHeader,
        binding: crate::fir::FirCallableReferenceBinding,
        receivers: BoundCallableReceivers,
        substitutions: &[FirTypeSubstitution],
        adaptation: Option<&crate::fir::FirReferenceAdaptation>,
        reference: MaterializedCallableReference,
    ) -> Result<Option<ExprId>, FirLoweringFailure> {
        let BoundCallableReceivers {
            dispatch: dispatch_capture,
            extension: extension_capture,
            contexts: context_captures,
        } = receivers;
        let MaterializedCallableReference {
            ty: reference_ty,
            reflection_owner,
            bound_member_vararg,
        } = reference;
        let crate::types::TyKind::Fun(reference) = reference_ty.non_null().kind() else {
            return Ok(None);
        };
        let signature = self
            .index
            .signature(callable.declaration)
            .ok_or(FirLoweringFailure::MissingCallable(callable.id))?;
        let enclosing = self.index.enclosing_classifier(callable.declaration);
        let substitution_bindings = self.module_substitution_bindings(substitutions);
        let specialize = |ty| crate::types::ty_subst_keep_unbound(ty, &substitution_bindings);
        let signature_parameters = signature
            .parameters
            .iter()
            .map(|parameter| specialize(parameter.get()))
            .collect::<Vec<_>>();
        let signature_result = specialize(signature.result.get());
        crate::trace_compiler!(
            "lower",
            "materialize callable reference target={:?} binding={binding:?} reference={reference:?} signature={signature:?} enclosing={:?} dispatch={} extension={} adaptation={adaptation:?} substitutions={substitutions:?}",
            callable.id,
            enclosing.map(|owner| owner.classifier),
            dispatch_capture.is_some(),
            extension_capture.is_some(),
        );

        let mut captures = Vec::new();
        let mut capture_types = Vec::new();
        // The declaration's leading context parameters are bound at the reference site: each is
        // one more captured value, read by the adapter in declaration order.
        if context_captures.len() > signature_parameters.len() {
            return Ok(None);
        }
        let context_capture_slots = context_captures
            .iter()
            .zip(&signature_parameters)
            .map(|(value, &declared)| {
                let slot = captures.len() as u32;
                captures.push(*value);
                capture_types.push(declared);
                slot
            })
            .collect::<Vec<_>>();
        let receiver_capture_start = captures.len();
        let dispatch_capture_slot = dispatch_capture.map(|value| {
            let slot = captures.len() as u32;
            captures.push(value);
            capture_types.push(crate::types::Ty::obj_name(reflection_owner.unwrap_or_else(
                || {
                    enclosing
                        .expect("a checked dispatch receiver has a classifier")
                        .classifier
                },
            )));
            slot
        });
        let extension_capture_slot = extension_capture.map(|value| {
            let slot = captures.len() as u32;
            captures.push(value);
            capture_types.push(specialize(
                callable
                    .shape
                    .extension_receiver
                    .expect("a checked extension receiver has a type")
                    .get(),
            ));
            slot
        });

        let own_start = captures.len() as u32;
        let mut own_parameters = reference.params.clone();
        let mut adapter_input_types = reference.params.clone();
        let mut own_parameter_slots = (0..reference.params.len() as u32).collect::<Vec<_>>();
        let mut dispatch_receiver =
            dispatch_capture_slot.map(|slot| self.ir.add_expr(IrExpr::GetValue(slot)));
        let mut extension_receiver =
            extension_capture_slot.map(|slot| self.ir.add_expr(IrExpr::GetValue(slot)));
        if binding == crate::fir::FirCallableReferenceBinding::Unbound {
            match enclosing {
                Some(enclosing) if dispatch_receiver.is_none() => {
                    let Some(receiver_ty) = own_parameters.first().copied() else {
                        return Ok(None);
                    };
                    // A receiver that already applies the declaring class (`Box<*>::total`) is that
                    // class's dispatch receiver as it stands: kotlinc's IR has no conversion for
                    // it, whatever its type arguments.
                    let expected = if matches!(
                        receiver_ty.kind(),
                        crate::types::TyKind::Obj(owner, _) if owner == enclosing.classifier
                    ) {
                        receiver_ty
                    } else {
                        crate::types::Ty::obj_name(enclosing.classifier)
                    };
                    crate::ir::IrCallableReference::apply_adapter_target_type(
                        &mut adapter_input_types[0],
                        expected,
                    );
                    dispatch_receiver = Some(self.adapted_reference_argument_read(
                        own_start,
                        receiver_ty,
                        expected,
                    ));
                    own_parameters.remove(0);
                    own_parameter_slots.remove(0);
                }
                _ if extension_receiver.is_none() => {
                    if let Some(expected) = callable.shape.extension_receiver {
                        // Context parameters the reference site binds are not inputs of the
                        // reference, so the receiver follows only the ones it still exposes.
                        let position = (callable.shape.context_parameter_count as usize)
                            .saturating_sub(context_capture_slots.len());
                        let Some(source) = own_parameters.get(position).copied() else {
                            return Ok(None);
                        };
                        let expected = specialize(expected.get());
                        crate::ir::IrCallableReference::apply_adapter_target_type(
                            &mut adapter_input_types[position],
                            expected,
                        );
                        extension_receiver = Some(self.adapted_reference_argument_read(
                            own_start + position as u32,
                            source,
                            expected,
                        ));
                        own_parameters.remove(position);
                        own_parameter_slots.remove(position);
                    }
                }
                _ => {}
            }
        }
        if adaptation.is_none() && own_parameters.len() != signature_parameters.len() {
            return Ok(None);
        }

        let vararg_parameter = (0..signature_parameters.len() as u32).find(|&parameter| {
            self.index
                .callable_parameter(callable.id, parameter)
                .is_some_and(|parameter| parameter.flags().is_vararg())
        });
        let adapter_target = |declared: crate::types::Ty, whole_vararg: bool| {
            if whole_vararg {
                bound_member_vararg.map_or(declared, crate::fir::ResolvedTy::get)
            } else {
                declared
            }
        };
        let arguments = if let Some(adaptation) = adaptation {
            if adaptation.arguments.len() != signature_parameters.len() {
                return Ok(None);
            }
            let mut arguments = Vec::with_capacity(adaptation.arguments.len());
            for (parameter, argument) in adaptation.arguments.iter().enumerate() {
                let parameter = parameter as u32;
                arguments.push(match argument {
                    crate::fir::FirAdaptedReferenceArgument::Value(source) => {
                        let Some(&source_ty) = reference.params.get(*source as usize) else {
                            return Ok(None);
                        };
                        let ty = signature_parameters[parameter as usize];
                        let whole_vararg = vararg_parameter == Some(parameter);
                        let adapter_type = adapter_target(ty, whole_vararg);
                        crate::ir::IrCallableReference::apply_vararg_adapter_target_type(
                            &mut adapter_input_types[*source as usize],
                            adapter_type,
                            whole_vararg,
                        );
                        let value = self.adapted_reference_argument_read(
                            own_start + *source,
                            source_ty,
                            adapter_type,
                        );
                        super::checked_arguments::reference_argument(
                            self.ir,
                            parameter,
                            value,
                            ty,
                            vararg_parameter,
                        )
                    }
                    crate::fir::FirAdaptedReferenceArgument::Context => {
                        let Some(&slot) = context_capture_slots.get(parameter as usize) else {
                            return Ok(None);
                        };
                        IrCheckedArgument::Expression {
                            parameter,
                            value: self.ir.add_expr(IrExpr::GetValue(slot)),
                            context: Default::default(),
                        }
                    }
                    crate::fir::FirAdaptedReferenceArgument::Default => {
                        IrCheckedArgument::Default { parameter }
                    }
                    crate::fir::FirAdaptedReferenceArgument::Vararg {
                        values,
                        whole_array,
                        ..
                    } => {
                        let array_type = signature_parameters[parameter as usize];
                        let element_type = if *whole_array {
                            array_type
                        } else {
                            array_type.array_read_elem().ok_or(
                                FirLoweringFailure::UnsupportedCallableReference(callable.id),
                            )?
                        };
                        let adapter_type = adapter_target(element_type, *whole_array);
                        let mut elements = Vec::with_capacity(values.len());
                        for source in values.iter().copied() {
                            let Some(&source_type) = reference.params.get(source as usize) else {
                                return Ok(None);
                            };
                            crate::ir::IrCallableReference::apply_vararg_adapter_target_type(
                                &mut adapter_input_types[source as usize],
                                adapter_type,
                                *whole_array,
                            );
                            elements.push((
                                self.adapted_reference_argument_read(
                                    own_start + source,
                                    source_type,
                                    adapter_type,
                                ),
                                *whole_array,
                            ));
                        }
                        // An adapted reference's arguments are generated; they have no position.
                        IrCheckedArgument::Vararg {
                            parameter,
                            array_type,
                            elements,
                            source_line: 0,
                        }
                    }
                });
            }
            arguments
        } else {
            own_parameters
                .iter()
                .zip(own_parameter_slots)
                .enumerate()
                .map(|(parameter, (&source_type, source))| {
                    let ty = signature_parameters[parameter];
                    let whole_vararg = vararg_parameter == Some(parameter as u32);
                    let adapter_type = adapter_target(ty, whole_vararg);
                    crate::ir::IrCallableReference::apply_vararg_adapter_target_type(
                        &mut adapter_input_types[source as usize],
                        adapter_type,
                        whole_vararg,
                    );
                    let value = self.adapted_reference_argument_read(
                        own_start + source,
                        source_type,
                        adapter_type,
                    );
                    super::checked_arguments::reference_argument(
                        self.ir,
                        parameter as u32,
                        value,
                        ty,
                        vararg_parameter,
                    )
                })
                .collect::<Vec<_>>()
        };
        // The adapter body is a separate JVM method. Its value slots start with the captured
        // receivers followed by the function-type parameters; call normalization may allocate
        // temporaries and must place them above that wrapper-local prefix, not above the enclosing
        // source body's locals.
        let enclosing_temporary = self.next_temporary;
        self.next_temporary = u32::try_from(captures.len() + reference.params.len())
            .expect("too many callable-reference adapter parameters");
        let call = self.same_file_call(super::source_calls::SameFileCall {
            target: callable.id,
            dispatch: super::source_calls::DispatchOperand {
                receiver: dispatch_receiver,
                class: dispatch_capture_slot.and(reflection_owner),
            },
            extension_receiver,
            arguments: &arguments,
            specialized_parameters: &signature_parameters,
            substitutions,
            source_line: None,
        });
        self.next_temporary = enclosing_temporary;
        let Some(call) = call.transpose()? else {
            return Ok(None);
        };
        let body = self
            .ir
            .callable_reference_adapter_body(call, signature_result, reference.ret);
        let function = self
            .add_callable_reference_adapter(
                super::callable_reference_adapters::CallableReferenceAdapterSpec::from_signature(
                    "$fir_callable_ref",
                    capture_types,
                    reference,
                    body,
                ),
            )
            .function;
        let total_params = self.ir.functions[function as usize].params.len();
        self.ir
            .lambda_own_params_from
            .insert(function, total_params as u32);
        self.attach_generated_static_to_lexical_class(function);
        let declaration_suspend = self
            .index
            .declaration_header(callable.declaration)
            .is_some_and(|header| header.flags.has(crate::fir::DeclarationFlags::SUSPEND));
        let (context_captures, receiver_captures) = captures.split_at(receiver_capture_start);
        let bound_receiver = match receiver_captures {
            [] => None,
            [receiver] => Some(*receiver),
            _ => return Ok(None),
        };
        let context_captures = context_captures.to_vec();
        // The declaration's own parameter list: its extension receiver follows its context
        // parameters, as the declaration takes them. A companion-associated declaration's receiver
        // names the classifier whose static scope it joins; it is not a physical parameter.
        let mut declaration_parameters = signature_parameters;
        if let Some(receiver) = self
            .index
            .callable_receiver(callable)
            .and_then(crate::fir::DeclaredReceiver::value)
        {
            let position =
                (callable.shape.context_parameter_count as usize).min(declaration_parameters.len());
            declaration_parameters.insert(position, specialize(receiver.get()));
        }
        Ok(Some(
            self.ir.add_expr(IrExpr::CallableReference(Box::new(
                crate::ir::IrCallableReference {
                    target: crate::ir::IrCallableReferenceTarget::Module(callable.id),
                    adapter: function,
                    bound_contexts: u32::try_from(context_captures.len())
                        .expect("too many bound context arguments"),
                    captures: context_captures,
                    bound_receiver,
                    function_type: reference_ty,
                    declaration_parameters: declaration_parameters.into_boxed_slice(),
                    declaration_result: signature_result,
                    declaration_suspend,
                    adaptation: adaptation.cloned().map(Box::new),
                    adapter_input_types: adapter_input_types.into_boxed_slice(),
                    reflection_owner,
                    reflective_classifiers: None,
                },
            ))),
        ))
    }

    pub(super) fn checked_property_reference(
        &mut self,
        reference: super::property_references::CheckedPropertyReference<'_>,
        receivers: CheckedPropertyReceivers<'_>,
        reflective: bool,
    ) -> Result<ExprId, FirLoweringFailure> {
        let realized =
            super::expect_realization::realized_property_reference(self.index, reference.target);
        let reference = super::property_references::CheckedPropertyReference {
            target: realized.as_ref().unwrap_or(reference.target),
            ..reference
        };
        match reference.target {
            FirPropertyReferenceTarget::Module(target) => {
                self.index
                    .property(*target)
                    .ok_or(FirLoweringFailure::MissingProperty(*target))?;
            }
            FirPropertyReferenceTarget::SpecializedModule { property, .. } => {
                self.index
                    .property(*property)
                    .ok_or(FirLoweringFailure::MissingProperty(*property))?;
            }
            FirPropertyReferenceTarget::Classifier { .. } => {}
            // Only a KLIB body lowering records an emitted property, and it builds the checked
            // reference itself.
            FirPropertyReferenceTarget::Emitted { .. } => {
                return Err(FirLoweringFailure::UnsupportedPropertyReferenceTarget);
            }
            FirPropertyReferenceTarget::External { getter, setter, .. } => {
                if !matches!(getter.as_ref(), FirPropertyTarget::External { .. })
                    || setter
                        .as_deref()
                        .is_some_and(|setter| !matches!(setter, FirPropertyTarget::External { .. }))
                {
                    return Err(FirLoweringFailure::UnsupportedPropertyReferenceTarget);
                }
            }
        }
        let dispatch_receiver = self.receiver(receivers.dispatch_receiver)?;
        let extension_receiver = self.receiver(receivers.extension_receiver)?;
        let context_arguments = receivers
            .context_arguments
            .iter()
            .map(|argument| self.receiver(Some(*argument)))
            .collect::<Result<Vec<_>, _>>()?
            .into_iter()
            .flatten()
            .collect::<Vec<_>>();
        if !reflective {
            if let Some(function) = self.materialize_property_function_reference(
                &reference,
                dispatch_receiver,
                extension_receiver,
                &context_arguments,
            )? {
                return Ok(function);
            }
        }
        Ok(self.ir.add_expr(IrExpr::Checked(Box::new(
            IrCheckedOperation::PropertyReference {
                target: reference.target.clone(),
                delegated: false,
                binding: reference.binding,
                dispatch_receiver,
                extension_receiver,
                context_arguments,
                mutable: reference.mutable,
                substitutions: lower_substitutions(reference.substitutions),
                adaptation: reference.adaptation.cloned().map(Box::new),
                function_type: Some(reference.reference_ty),
            },
        ))))
    }

    /// The declaration and substitutions a library serializes for a primitive that lowering
    /// expands in place.
    pub(super) fn kept_suspension_call(
        kept: &crate::fir::FirKeptCall,
    ) -> Option<Box<crate::ir::IrKeptSuspensionCall>> {
        let FirCallTarget::External {
            declaration,
            result,
            ..
        } = &kept.target
        else {
            return None;
        };
        Some(Box::new(crate::ir::IrKeptSuspensionCall {
            target: *declaration,
            ret: result.get(),
            substitutions: lower_substitutions(&kept.substitutions),
        }))
    }

    pub(super) fn checked_call(
        &mut self,
        call: &FirCall,
        source_line: u32,
    ) -> Result<ExprId, FirLoweringFailure> {
        let dispatch_class = self.dispatch_class(call.dispatch_receiver);
        let dispatch_receiver = self.receiver(call.dispatch_receiver)?;
        let extension_receiver = self.receiver(call.extension_receiver)?;
        if let Some(forwarder_id) = call.dispatched_forwarder() {
            return self.checked_delegated_function_call(
                forwarder_id,
                call,
                dispatch_receiver,
                dispatch_class,
                extension_receiver,
            );
        }
        match &call.target {
            FirCallTarget::Module(target) => {
                let target = &super::expect_realization::realized_callable(self.index, *target);
                self.index
                    .callable(*target)
                    .ok_or(FirLoweringFailure::MissingCallable(*target))?;
                let parameter_types = call
                    .parameter_types
                    .iter()
                    .map(|parameter| parameter.get())
                    .collect::<Vec<_>>();
                let arguments = self.arguments(*target, &call.arguments, &parameter_types)?;
                if let Some(call) = self
                    .same_file_call(super::source_calls::SameFileCall {
                        target: *target,
                        dispatch: super::source_calls::DispatchOperand {
                            receiver: dispatch_receiver,
                            class: dispatch_class,
                        },
                        extension_receiver,
                        arguments: &arguments,
                        specialized_parameters: &parameter_types,
                        substitutions: &call.substitutions,
                        source_line: Some(source_line),
                    })
                    .transpose()?
                {
                    return Ok(call);
                }
                let operation = IrCheckedOperation::Call {
                    target: *target,
                    dispatch_receiver,
                    extension_receiver,
                    arguments,
                    substitutions: lower_substitutions(&call.substitutions),
                };
                let call = self.ir.add_expr(IrExpr::Checked(Box::new(operation)));
                self.record_dispatch_class(call, dispatch_class);
                Ok(call)
            }
            FirCallTarget::External {
                declaration,
                singleton_dispatch,
                default_provider,
                receiver,
                declared_receiver,
                declaring_receiver,
                parameters,
                declared_parameters,
                inline_modifiers,
                result,
                declared_result,
                overridden_results,
                semantic_role,
                intrinsic_const: _,
                numeric_unary: _,
                overridden_declarations,
                suspend,
                inline,
                inline_plan,
                extension_receiver_parameter,
            } => {
                let arguments = self.external_arguments(&call.arguments, parameters)?;
                self.external_call(super::source_calls::ExternalCallRequest {
                    target: *declaration,
                    singleton_dispatch: *singleton_dispatch,
                    default_provider: *default_provider,
                    receiver_ty: *receiver,
                    declared_receiver: *declared_receiver,
                    declaring_receiver: *declaring_receiver,
                    parameters,
                    declared_parameters: declared_parameters.as_deref(),
                    inline_modifiers,
                    result: *result,
                    declared_result: *declared_result,
                    overridden_results,
                    semantic_role: *semantic_role,
                    overridden_declarations,
                    suspend: *suspend,
                    inline: *inline,
                    inline_plan: inline_plan.as_deref(),
                    substitutions: &call.substitutions,
                    extension_receiver_parameter: *extension_receiver_parameter,
                    dispatch_receiver,
                    dispatch_class,
                    extension_receiver,
                    arguments: &arguments,
                    source_line: Some(source_line),
                })
                .ok_or(FirLoweringFailure::UnsupportedExternalCall(*declaration))
            }
            FirCallTarget::Super {
                qualifier,
                owner,
                dispatch_owner,
                enclosing_dispatch,
                kind,
                name,
                parameters,
                declared_parameters,
                result,
                interface,
                realization,
                descriptor,
                physical_result,
                declaration,
                overridden_declarations,
                source_member,
                suspend,
            } => {
                let checked = self.external_arguments(&call.arguments, &call.parameter_types)?;
                let parameter_types = call
                    .parameter_types
                    .iter()
                    .map(|parameter| parameter.get())
                    .collect::<Vec<_>>();
                let super::source_calls::SelectedSemanticOperands {
                    statements,
                    receiver,
                    args: arguments,
                    defaults,
                } = self
                    .selected_semantic_operands(super::source_calls::SelectedOperandRequest {
                        receiver_ty: None,
                        parameter_types: &parameter_types,
                        dispatch_receiver: None,
                        extension_receiver: None,
                        arguments: &checked,
                        defaults: super::source_calls::SelectedDefaultMode::Materialize,
                        preserve_inline_lambdas: false,
                        extension_receiver_parameter: None,
                        mode: super::source_calls::SelectedOperandMode::DirectWhenOrdered,
                    })
                    .ok_or(FirLoweringFailure::UnsupportedIntrinsicCall)?;
                debug_assert!(receiver.is_none());
                let dispatch_receiver =
                    dispatch_receiver.ok_or(FirLoweringFailure::UnsupportedCallableReference(
                        crate::fir::CallableId::from_raw(0),
                    ))?;
                // A call selected in a common fragment enters the actual declaration the
                // backend publishes for the module.
                let realized_declaration = declaration.map(|target| match target {
                    crate::fir::ResolvedFunctionOverrideTarget::Module(callable) => {
                        crate::fir::ResolvedFunctionOverrideTarget::Module(
                            super::expect_realization::realized_callable(self.index, callable),
                        )
                    }
                    external => external,
                });
                // A class that supplies the selected interface member by delegation declares it as
                // its own forwarder does, which can be narrower than the interface's declaration.
                let delegated = call
                    .delegated_forwarder
                    .map(|forwarder| self.delegated_super_member(forwarder, (*kind).into()))
                    .transpose()?;
                let (name, params, ret, forwarder, interface, descriptor) = match delegated {
                    Some(member) => (
                        member.name,
                        member.parameters,
                        member.result,
                        Some(member.forwarder),
                        false,
                        String::new(),
                    ),
                    // A parameter holds a value, and a getter answers one: typed `Unit`, it is the
                    // singleton.
                    None => (
                        name.clone(),
                        parameters
                            .iter()
                            .map(|parameter| crate::types::stored_value_ty(parameter.get()))
                            .collect(),
                        match kind {
                            crate::fir::FirSuperCallKind::PropertyGetter(_) => {
                                crate::types::stored_value_ty(physical_result.get())
                            }
                            _ => physical_result.get(),
                        },
                        None,
                        *interface,
                        descriptor.clone(),
                    ),
                };
                let declared_parameters: Option<Box<[crate::types::Ty]>> = match &forwarder {
                    Some(_) => Some(params.clone().into_boxed_slice()),
                    None => declared_parameters
                        .as_ref()
                        .map(|declared| declared.iter().map(|parameter| parameter.get()).collect()),
                };
                // The semantic super target stays explicit through common lowering. A provider may
                // already have fixed its physical descriptor; source declarations leave it empty.
                let callee = crate::ir::Callee::Super {
                    qualifier: *qualifier,
                    owner: *owner,
                    dispatch_owner: *dispatch_owner,
                    enclosing_dispatch: *enclosing_dispatch,
                    kind: match kind {
                        crate::fir::FirSuperCallKind::Function => {
                            crate::ir::IrSuperCallKind::Function
                        }
                        crate::fir::FirSuperCallKind::PropertyGetter(property) => {
                            crate::ir::IrSuperCallKind::PropertyGetter(
                                crate::fir::ResolvedPropertyOverrideTarget::Module(*property),
                            )
                        }
                        crate::fir::FirSuperCallKind::PropertySetter(property) => {
                            crate::ir::IrSuperCallKind::PropertySetter(
                                crate::fir::ResolvedPropertyOverrideTarget::Module(*property),
                            )
                        }
                    },
                    name,
                    params,
                    ret,
                    interface,
                    realization: *realization,
                    descriptor,
                    declaration: realized_declaration,
                    forwarder,
                    defaults,
                    source_member: *source_member,
                };
                let call = self.ir.add_expr(IrExpr::Call {
                    callee: Box::new(callee),
                    dispatch_receiver: Some(dispatch_receiver),
                    args: arguments,
                });
                // The selected declaration's own parameters, not the call site's substituted ones,
                // are the representation boundary of every argument: a generic `T` slot takes a
                // box even where the call applies it to a value class.
                if let Some(declared) = declared_parameters {
                    self.ir.call_declared_params.insert(call, declared);
                }
                // A suspend super call keeps its checked suspension on the concrete expression, as
                // any other selected suspend call does; JVM coroutine lowering appends the
                // continuation and must not infer suspendness from the realized descriptor.
                if *suspend {
                    self.ir.suspend_calls.insert(call, result.get());
                }
                // A dependency declaration keeps what it overrides, as at an ordinary dependency
                // call, so a target realizing a language member keys on that declaration.
                if let Some(crate::fir::ResolvedFunctionOverrideTarget::External(target)) =
                    declaration
                {
                    self.ir
                        .record_external_overridden_declarations(*target, overridden_declarations);
                }
                // A generic super declaration leaves its physical result on the call; the logical
                // result is the coercion the caller wraps around it, as at any selected call.
                if physical_result.get() != result.get() {
                    self.ir.call_declared_ret.insert(call, ret);
                }
                Ok(self.wrap_call_statements(statements, call))
            }
            FirCallTarget::Intrinsic {
                operation,
                receiver,
                parameters,
                result,
            } => {
                if let crate::fir::FirIntrinsic::Assert { mode } = operation {
                    return self.assertion_call(
                        *mode,
                        dispatch_receiver,
                        extension_receiver,
                        &call.arguments,
                        parameters,
                        *result,
                    );
                }
                if matches!(
                    operation,
                    crate::fir::FirIntrinsic::SuspendCoroutineUninterceptedOrReturn { .. }
                ) {
                    return self
                        .suspend_coroutine_primitive(
                            operation,
                            dispatch_receiver,
                            extension_receiver,
                            &call.arguments,
                            *result,
                            source_line,
                        )
                        .ok_or(FirLoweringFailure::UnsupportedIntrinsicCall);
                }
                let arguments = self.external_arguments(&call.arguments, parameters)?;
                self.intrinsic_call(super::source_calls::IntrinsicCall {
                    operation: lower_fir_intrinsic(operation),
                    receiver_ty: *receiver,
                    parameters,
                    result: *result,
                    dispatch_receiver,
                    extension_receiver,
                    arguments: &arguments,
                })
                .ok_or(FirLoweringFailure::UnsupportedIntrinsicCall)
            }
            FirCallTarget::Classifier {
                classifier,
                operation,
                parameters,
                result,
            } => {
                if dispatch_receiver.is_some() || extension_receiver.is_some() {
                    return Err(FirLoweringFailure::UnsupportedIntrinsicCall);
                }
                let arguments = self.external_arguments(&call.arguments, parameters)?;
                let arguments = arguments
                    .into_iter()
                    .map(|argument| match argument {
                        crate::ir::IrCheckedArgument::Expression { value, .. } => Ok(value),
                        crate::ir::IrCheckedArgument::Default { .. }
                        | crate::ir::IrCheckedArgument::Vararg { .. } => {
                            Err(FirLoweringFailure::UnsupportedIntrinsicCall)
                        }
                    })
                    .collect::<Result<Vec<_>, _>>()?;
                match (operation, arguments.as_slice()) {
                    (crate::fir::FirClassifierCallable::EnumValues, []) => {
                        Ok(self.ir.add_expr(IrExpr::EnumValues {
                            classifier: *classifier,
                        }))
                    }
                    (crate::fir::FirClassifierCallable::EnumEntries, []) => {
                        Ok(self.ir.add_expr(IrExpr::EnumEntries {
                            classifier: *classifier,
                        }))
                    }
                    (crate::fir::FirClassifierCallable::EnumValueOf, [argument]) => {
                        Ok(self.ir.add_expr(IrExpr::EnumValueOf {
                            classifier: *classifier,
                            arg: *argument,
                            declaration: crate::ir::EnumValueOfDeclaration::Member,
                        }))
                    }
                    (crate::fir::FirClassifierCallable::TopLevelEnumValueOf, [argument]) => {
                        Ok(self.ir.add_expr(IrExpr::EnumValueOf {
                            classifier: *classifier,
                            arg: *argument,
                            declaration: crate::ir::EnumValueOfDeclaration::StandardLibraryTopLevel,
                        }))
                    }
                    (crate::fir::FirClassifierCallable::ArrayConstructor { element }, [size]) => {
                        self.array_construction_from_values(*result, *element, *size, None)
                    }
                    (
                        crate::fir::FirClassifierCallable::ArrayConstructor { element },
                        [size, initializer],
                    ) => {
                        let direct_inlined =
                            super::shared_cells::array_constructor_direct_lambda(self.body, call)
                                .is_some();
                        self.array_construction_from_values(
                            *result,
                            *element,
                            *size,
                            Some(super::arrays::ArrayInitializerInput {
                                value: *initializer,
                                ty: parameters[1].get(),
                                direct_inlined,
                            }),
                        )
                    }
                    _ => Err(FirLoweringFailure::UnsupportedIntrinsicCall),
                }
            }
        }
    }

    pub(super) fn checked_constructor_call(
        &mut self,
        call: &FirConstructorCall,
        constructed: crate::types::Ty,
    ) -> Result<ExprId, FirLoweringFailure> {
        match &call.target {
            FirConstructorTarget::Module {
                declaration: target,
                annotation,
            } => {
                let target = super::expect_realization::realized_callable(self.index, *target);
                let callable = self
                    .index
                    .callable(target)
                    .ok_or(FirLoweringFailure::MissingCallable(target))?;
                let classifier = self
                    .index
                    .enclosing_classifier(callable.declaration)
                    .ok_or(FirLoweringFailure::MissingCallable(target))?;
                let parameter_types = call
                    .parameter_types
                    .iter()
                    .map(|parameter| parameter.get())
                    .collect::<Vec<_>>();
                let declaration_parameter_types = self
                    .index
                    .signature(callable.declaration)
                    .ok_or(FirLoweringFailure::MissingCallable(target))?
                    .parameters
                    .iter()
                    .map(|parameter| parameter.get())
                    .collect::<Vec<_>>();
                let arguments = self.arguments(target, &call.arguments, &parameter_types)?;
                let outer_receiver = self.receiver(call.outer_receiver)?;
                let external_capture_arguments = call
                    .external_capture_arguments
                    .as_deref()
                    .map(|arguments| {
                        arguments
                            .iter()
                            .copied()
                            .map(|argument| self.constructor_capture_argument(argument))
                            .collect::<Result<Vec<_>, FirLoweringFailure>>()
                    })
                    .transpose()?;
                let anchor = self
                    .index
                    .declaration_anchor(callable.declaration)
                    .ok_or(FirLoweringFailure::MissingCallable(target))?;
                let primary_in_current_file = anchor.sibling == 0
                    && self.ir.class_id_by_name(classifier.classifier).is_some();
                let constructor_target = super::constructors::module_constructor_target(
                    self.index,
                    callable.declaration,
                )
                .ok_or(FirLoweringFailure::MissingCallable(target))?;
                self.module_constructor_call(ModuleConstructorRequest {
                    classifier: classifier.classifier,
                    constructor: callable.declaration,
                    argument_parameter_types: &parameter_types,
                    declaration_parameter_types: &declaration_parameter_types,
                    primary_in_current_file,
                    target: constructor_target,
                    context_parameter_count: call.context_parameter_count,
                    outer_receiver,
                    external_capture_arguments: external_capture_arguments.as_deref(),
                    arguments: &arguments,
                    annotation: annotation.as_deref(),
                })
                .ok_or(FirLoweringFailure::UnsupportedModuleConstructor(target))
            }
            FirConstructorTarget::External {
                declaration,
                classifier,
                parameters,
                declared_parameters,
                annotation,
            } => {
                let arguments = self.external_arguments(&call.arguments, parameters)?;
                let outer_receiver = self.receiver(call.outer_receiver)?;
                if outer_receiver.is_none() && call.context_parameter_count == 0 {
                    let parameter_types = parameters
                        .iter()
                        .map(|parameter| parameter.get())
                        .collect::<Vec<_>>();
                    if let Some(expanded) = self.constructor_expansion(ConstructorExpansion {
                        declaration: *declaration,
                        classifier: *classifier,
                        constructed,
                        parameter_types: &parameter_types,
                        arguments: &arguments,
                    })? {
                        return Ok(expanded);
                    }
                }
                self.external_constructor_call(ExternalConstructorRequest {
                    declaration: *declaration,
                    classifier: *classifier,
                    parameters,
                    declared_parameters,
                    context_parameter_count: call.context_parameter_count,
                    outer_parameter: call.outer_parameter,
                    outer_receiver,
                    arguments: &arguments,
                    annotation: annotation.as_deref(),
                })
                .ok_or(FirLoweringFailure::UnsupportedExternalConstructor(
                    *declaration,
                ))
            }
        }
    }

    pub(super) fn checked_constructor_delegation(
        &mut self,
        call: &FirConstructorCall,
    ) -> Result<ExprId, FirLoweringFailure> {
        let capture_arguments = call
            .external_capture_arguments
            .as_deref()
            .map(|arguments| {
                arguments
                    .iter()
                    .copied()
                    .map(|argument| self.constructor_capture_argument(argument))
                    .collect::<Result<Vec<_>, _>>()
            })
            .transpose()?;
        let (target, parameter_types, mut arguments) =
            self.constructor_target_and_arguments(call)?;
        // Like a call's, only supplied operands evaluated out of parameter order are held in
        // temporaries; an omitted default is filled by the callee and orders nothing.
        let reordered =
            !super::source_calls::argument_boundaries::follow_parameter_order(&arguments, None);
        let mut prelude = Vec::new();
        if reordered {
            for argument in &mut arguments {
                match argument {
                    IrCheckedArgument::Expression {
                        parameter, value, ..
                    } => {
                        if super::constructors::is_forwarded_super_argument(self.ir, *value)
                            || self.passes_reordered_operand_in_place(*value)
                        {
                            continue;
                        }
                        let ty = *parameter_types.get(*parameter as usize).ok_or(
                            FirLoweringFailure::MissingExternalParameter {
                                parameter: *parameter,
                            },
                        )?;
                        *value = self.spill_reordered_operand(*value, ty, &mut prelude);
                    }
                    IrCheckedArgument::Vararg {
                        array_type,
                        elements,
                        parameter,
                        ..
                    } => {
                        let element_type = array_type.array_read_elem().ok_or(
                            FirLoweringFailure::MissingExternalParameter {
                                parameter: *parameter,
                            },
                        )?;
                        for (value, spread) in elements {
                            let ty = if *spread { *array_type } else { element_type };
                            *value = self.spill_call_operand(*value, ty, &mut prelude);
                        }
                    }
                    IrCheckedArgument::Default { .. } => {}
                }
            }
        }
        let outer_receiver = self.receiver(call.outer_receiver)?;
        let delegation = self.ir.add_expr(IrExpr::Checked(Box::new(
            IrCheckedOperation::ConstructorDelegation {
                target,
                outer_parameter: call.outer_parameter.map(crate::fir::ResolvedTy::get),
                outer_receiver,
                capture_arguments,
                arguments,
                substitutions: lower_substitutions(&call.substitutions),
            },
        )));
        Ok(if prelude.is_empty() {
            delegation
        } else {
            self.ir.add_expr(IrExpr::Block {
                stmts: prelude,
                value: Some(delegation),
            })
        })
    }

    fn constructor_target_and_arguments(
        &mut self,
        call: &FirConstructorCall,
    ) -> Result<
        (
            IrCheckedConstructorTarget,
            Vec<crate::types::Ty>,
            Vec<IrCheckedArgument>,
        ),
        FirLoweringFailure,
    > {
        match &call.target {
            FirConstructorTarget::Module {
                declaration: target,
                ..
            } => {
                let target = super::expect_realization::realized_callable(self.index, *target);
                self.index
                    .callable(target)
                    .ok_or(FirLoweringFailure::MissingCallable(target))?;
                let parameter_types = call
                    .parameter_types
                    .iter()
                    .map(|parameter| parameter.get())
                    .collect::<Vec<_>>();
                let arguments = self.arguments(target, &call.arguments, &parameter_types)?;
                Ok((
                    IrCheckedConstructorTarget::Module(target),
                    parameter_types,
                    arguments,
                ))
            }
            FirConstructorTarget::External {
                declaration,
                classifier,
                parameters,
                declared_parameters,
                ..
            } => {
                let arguments = self.external_arguments(&call.arguments, parameters)?;
                let parameter_types = parameters
                    .iter()
                    .map(|parameter| parameter.get())
                    .collect::<Vec<_>>();
                Ok((
                    IrCheckedConstructorTarget::External {
                        declaration: *declaration,
                        classifier: *classifier,
                        parameters: parameter_types.clone(),
                        declared_parameters: declared_parameters
                            .iter()
                            .map(|parameter| parameter.get())
                            .collect(),
                    },
                    parameter_types,
                    arguments,
                ))
            }
        }
    }

    pub(super) fn record_inline_property_splice(
        &mut self,
        expression: ExprId,
        splice: &Option<Box<crate::fir::FirInlineAccessorSplice>>,
    ) {
        let Some(splice) = splice else {
            return;
        };
        self.ir.inline_property_access.splices.insert(
            expression,
            crate::ir::IrInlinePropertySplice {
                accessor: splice.accessor,
                substitutions: splice
                    .substitutions
                    .iter()
                    .map(|substitution| crate::ir::IrInlineTypeSubstitution {
                        name: substitution.name.to_string(),
                        reified: substitution.reified,
                        value: substitution.value.get(),
                    })
                    .collect(),
            },
        );
    }

    pub(super) fn checked_property_read(
        &mut self,
        target: &FirPropertyTarget,
        receivers: CheckedPropertyReceivers<'_>,
        substitutions: &[FirTypeSubstitution],
        delegated_forwarder: Option<crate::fir::ResolvedDelegatedMemberId>,
    ) -> Result<ExprId, FirLoweringFailure> {
        if let Some(forwarder_id) = delegated_forwarder {
            if let Some(site) = super::delegated_calls::SuperSite::of_property(target) {
                return self.delegated_super_property(
                    forwarder_id,
                    site,
                    receivers.dispatch_receiver,
                    None,
                );
            }
            return self.checked_delegated_property_access(
                forwarder_id,
                receivers,
                None,
                substitutions,
            );
        }
        let CheckedPropertyReceivers {
            dispatch_receiver,
            extension_receiver,
            context_arguments,
        } = receivers;
        match target {
            FirPropertyTarget::Module {
                property: target,
                inline_splice,
            } => {
                let target = &super::expect_realization::realized_property(self.index, *target);
                let (dispatch_receiver, dispatch_class) =
                    self.module_property_receiver(*target, dispatch_receiver)?;
                let operation = IrCheckedOperation::PropertyRead {
                    target: *target,
                    dispatch_receiver,
                    extension_receiver: self.receiver(extension_receiver)?,
                    context_arguments: context_arguments
                        .iter()
                        .copied()
                        .map(|receiver| {
                            self.expression_with_conversion(receiver.value, receiver.conversion)
                        })
                        .collect::<Result<Vec<_>, _>>()?,
                    substitutions: lower_substitutions(substitutions),
                };
                let expression = self.ir.add_expr(IrExpr::Checked(Box::new(operation)));
                self.record_inline_property_splice(expression, inline_splice);
                self.record_dispatch_class(expression, dispatch_class);
                Ok(expression)
            }
            FirPropertyTarget::External {
                dispatch_type,
                property,
                receiver,
                parameters,
                result,
                extension_receiver_parameter,
                dispatch,
                metadata_constant_read: _,
                semantic_role: _,
            } => {
                let arguments = context_arguments
                    .iter()
                    .enumerate()
                    .map(|(parameter, receiver)| FirCallArgument::Expression {
                        parameter: parameter as u32,
                        value: receiver.value,
                        conversion: receiver.conversion,
                    })
                    .collect::<Vec<_>>();
                let arguments = self.external_arguments(&arguments, parameters)?;
                let dispatch_class = self.dispatch_class(dispatch_receiver);
                let dispatch_receiver = self.receiver(dispatch_receiver)?;
                let extension_receiver = self.receiver(extension_receiver)?;
                self.external_property_access(super::source_calls::ExternalPropertyRequest {
                    target: *property,
                    dispatch: dispatch.clone(),
                    receiver_ty: *receiver,
                    dispatch_type: *dispatch_type,
                    parameters,
                    result: *result,
                    extension_receiver_parameter: *extension_receiver_parameter,
                    dispatch_receiver: super::source_calls::DispatchOperand {
                        receiver: dispatch_receiver,
                        class: dispatch_class,
                    },
                    extension_receiver,
                    arguments: &arguments,
                    substitutions,
                    write: false,
                })
                .ok_or(FirLoweringFailure::UnsupportedExternalProperty(*property))
            }
        }
    }

    pub(super) fn checked_property_write(
        &mut self,
        target: &FirPropertyTarget,
        receivers: CheckedPropertyReceivers<'_>,
        value: crate::fir::FirExprId,
        conversion: Option<crate::fir::FirConversion>,
        substitutions: &[FirTypeSubstitution],
        delegated_forwarder: Option<crate::fir::ResolvedDelegatedMemberId>,
    ) -> Result<ExprId, FirLoweringFailure> {
        if let Some(forwarder_id) = delegated_forwarder {
            if let Some(site) = super::delegated_calls::SuperSite::of_property(target) {
                return self.delegated_super_property(
                    forwarder_id,
                    site,
                    receivers.dispatch_receiver,
                    Some((value, conversion)),
                );
            }
            return self.checked_delegated_property_access(
                forwarder_id,
                receivers,
                Some((value, conversion)),
                substitutions,
            );
        }
        let CheckedPropertyReceivers {
            dispatch_receiver,
            extension_receiver,
            context_arguments,
        } = receivers;
        match target {
            FirPropertyTarget::Module {
                property: target,
                inline_splice,
            } => {
                let target = &super::expect_realization::realized_property(self.index, *target);
                let (dispatch_receiver, dispatch_class) =
                    self.module_property_receiver(*target, dispatch_receiver)?;
                let operation = IrCheckedOperation::PropertyWrite {
                    target: *target,
                    dispatch_receiver,
                    extension_receiver: self.receiver(extension_receiver)?,
                    context_arguments: context_arguments
                        .iter()
                        .copied()
                        .map(|receiver| {
                            self.expression_with_conversion(receiver.value, receiver.conversion)
                        })
                        .collect::<Result<Vec<_>, _>>()?,
                    value: self.expression_with_conversion(value, conversion)?,
                    substitutions: lower_substitutions(substitutions),
                };
                let expression = self.ir.add_expr(IrExpr::Checked(Box::new(operation)));
                self.record_inline_property_splice(expression, inline_splice);
                self.record_dispatch_class(expression, dispatch_class);
                Ok(expression)
            }
            FirPropertyTarget::External {
                dispatch_type,
                property,
                receiver,
                parameters,
                result,
                extension_receiver_parameter,
                dispatch,
                metadata_constant_read: _,
                semantic_role: _,
            } => {
                let parameter = u32::try_from(
                    parameters
                        .len()
                        .checked_sub(1)
                        .ok_or(FirLoweringFailure::MissingExternalParameter { parameter: 0 })?,
                )
                .map_err(|_| FirLoweringFailure::MissingExternalParameter {
                    parameter: u32::MAX,
                })?;
                let arguments = context_arguments
                    .iter()
                    .enumerate()
                    .map(|(parameter, receiver)| FirCallArgument::Expression {
                        parameter: parameter as u32,
                        value: receiver.value,
                        conversion: receiver.conversion,
                    })
                    .chain(std::iter::once(FirCallArgument::Expression {
                        parameter,
                        value,
                        conversion,
                    }))
                    .collect::<Vec<_>>();
                let arguments = self.external_arguments(&arguments, parameters)?;
                let dispatch_class = self.dispatch_class(dispatch_receiver);
                let dispatch_receiver = self.receiver(dispatch_receiver)?;
                let extension_receiver = self.receiver(extension_receiver)?;
                self.external_property_access(super::source_calls::ExternalPropertyRequest {
                    dispatch_type: *dispatch_type,
                    target: *property,
                    dispatch: dispatch.clone(),
                    receiver_ty: *receiver,
                    parameters,
                    result: *result,
                    extension_receiver_parameter: *extension_receiver_parameter,
                    dispatch_receiver: super::source_calls::DispatchOperand {
                        receiver: dispatch_receiver,
                        class: dispatch_class,
                    },
                    extension_receiver,
                    arguments: &arguments,
                    substitutions,
                    write: true,
                })
                .ok_or(FirLoweringFailure::UnsupportedExternalProperty(*property))
            }
        }
    }

    pub(super) fn receiver(
        &mut self,
        receiver: Option<FirReceiver>,
    ) -> Result<Option<ExprId>, FirLoweringFailure> {
        receiver
            .map(|receiver| self.expression_with_conversion(receiver.value, receiver.conversion))
            .transpose()
    }

    pub(super) fn arguments(
        &mut self,
        target: CallableId,
        arguments: &[FirCallArgument],
        parameter_types: &[crate::types::Ty],
    ) -> Result<Vec<IrCheckedArgument>, FirLoweringFailure> {
        self.lower_arguments(arguments, |parameter| {
            parameter_types
                .get(parameter as usize)
                .copied()
                .ok_or(FirLoweringFailure::MissingParameter { target, parameter })
        })
    }

    pub(super) fn module_substitution_bindings(
        &self,
        substitutions: &[FirTypeSubstitution],
    ) -> crate::fx_hash::HashMap<String, crate::types::Ty> {
        substitutions
            .iter()
            .filter_map(|substitution| match substitution.parameter {
                FirTypeParameterRef::Module(parameter) => self
                    .index
                    .type_parameter_semantic_name(parameter)
                    .map(|name| (name.to_owned(), substitution.value.get())),
                FirTypeParameterRef::External { .. } => None,
            })
            .collect()
    }

    pub(super) fn external_arguments(
        &mut self,
        arguments: &[FirCallArgument],
        parameters: &[crate::fir::ResolvedTy],
    ) -> Result<Vec<IrCheckedArgument>, FirLoweringFailure> {
        self.lower_arguments(arguments, |parameter| {
            parameters
                .get(parameter as usize)
                .map(|parameter| parameter.get())
                .ok_or(FirLoweringFailure::MissingExternalParameter { parameter })
        })
    }

    pub(super) fn lower_arguments(
        &mut self,
        arguments: &[FirCallArgument],
        parameter_type: impl Fn(u32) -> Result<crate::types::Ty, FirLoweringFailure>,
    ) -> Result<Vec<IrCheckedArgument>, FirLoweringFailure> {
        let lowered = arguments
            .iter()
            .map(|argument| match argument {
                FirCallArgument::Expression {
                    parameter,
                    value,
                    conversion,
                } => {
                    let lowered = self.expression_with_conversion(*value, *conversion)?;
                    let context = if self.body.is_implicit_context_argument(*value) {
                        crate::ir::IrContextArgumentRole::Implicit
                    } else if self.body.is_receiver_ordered_context_argument(*value) {
                        crate::ir::IrContextArgumentRole::AfterReceiver
                    } else {
                        crate::ir::IrContextArgumentRole::Ordinary
                    };
                    Ok(IrCheckedArgument::Expression {
                        parameter: *parameter,
                        value: lowered,
                        context,
                    })
                }
                FirCallArgument::Default { parameter, .. } => Ok(IrCheckedArgument::Default {
                    parameter: *parameter,
                }),
                FirCallArgument::Vararg {
                    parameter,
                    elements,
                    ..
                } => Ok(IrCheckedArgument::Vararg {
                    parameter: *parameter,
                    array_type: parameter_type(*parameter)?,
                    elements: elements
                        .iter()
                        .map(|element| {
                            Ok((
                                self.expression_with_conversion(element.value, element.conversion)?,
                                element.spread,
                            ))
                        })
                        .collect::<Result<Vec<_>, FirLoweringFailure>>()?,
                    // kotlinc's `IrVararg` begins where its first element's text begins, not at the
                    // line of that element's selector.
                    source_line: elements.first().map_or(0, |element| {
                        let lines = self.body.expression_debug_lines(element.value);
                        if lines.start != 0 {
                            lines.start
                        } else {
                            lines.source
                        }
                    }),
                }),
            })
            .collect::<Result<Vec<_>, FirLoweringFailure>>()?;
        // A lambda converted to a fun interface is numbered where it is written, as its adapter is.
        let mut lambdas = arguments
            .iter()
            .zip(&lowered)
            .filter_map(|(source, argument)| match (source, argument) {
                (
                    FirCallArgument::Expression {
                        conversion: None, ..
                    },
                    IrCheckedArgument::Expression {
                        parameter, value, ..
                    },
                ) => match self.ir.expr(*value) {
                    IrExpr::Lambda { impl_fn, .. } => Some((*parameter, *impl_fn)),
                    _ => None,
                },
                _ => None,
            })
            .collect::<Vec<_>>();
        lambdas.sort_by_key(|(parameter, _)| *parameter);
        let lambdas = lambdas
            .into_iter()
            .map(|(_, lambda)| lambda)
            .collect::<Vec<_>>();
        self.ir.number_lambdas_in_parameter_order(&lambdas);
        Ok(lowered)
    }
}

pub(super) fn lower_substitutions(values: &[FirTypeSubstitution]) -> Vec<IrCheckedSubstitution> {
    IrCheckedSubstitution::lower(values)
}

pub(super) fn lower_fir_intrinsic(operation: &crate::fir::FirIntrinsic) -> crate::ir::IrIntrinsic {
    match operation {
        crate::fir::FirIntrinsic::Assert { mode } => crate::ir::IrIntrinsic::Assert { mode: *mode },
        crate::fir::FirIntrinsic::ArrayGet => crate::ir::IrIntrinsic::array_get(),
        crate::fir::FirIntrinsic::ArraySet => crate::ir::IrIntrinsic::ArraySet,
        crate::fir::FirIntrinsic::StringGet => crate::ir::IrIntrinsic::StringGet,
        crate::fir::FirIntrinsic::StringPlus { .. } => {
            unreachable!("a String.plus call is a concatenation, lowered with its flattened parts")
        }
        crate::fir::FirIntrinsic::NullableAnyToString { inline_dependency } => {
            crate::ir::IrIntrinsic::NullableAnyToString {
                inline_dependency: *inline_dependency,
            }
        }
        crate::fir::FirIntrinsic::PrimitiveCompare { operand, .. } => {
            crate::ir::IrIntrinsic::PrimitiveCompare {
                operand: operand.get(),
                relational_operator: false,
            }
        }
        crate::fir::FirIntrinsic::CoroutineContext => crate::ir::IrIntrinsic::CoroutineContext,
        crate::fir::FirIntrinsic::SuspendCoroutineUninterceptedOrReturn { .. } => {
            unreachable!("suspend coroutine blocks are structurally lowered before this mapping")
        }
        crate::fir::FirIntrinsic::UnsignedToString { source } => {
            crate::ir::IrIntrinsic::UnsignedToString {
                source: source.get(),
            }
        }
        crate::fir::FirIntrinsic::PrimitiveArrayNew { element } => {
            crate::ir::IrIntrinsic::PrimitiveArrayNew {
                element: element.get(),
            }
        }
        crate::fir::FirIntrinsic::EnumValueOf { classifier } => {
            crate::ir::IrIntrinsic::EnumValueOf {
                classifier: classifier.get(),
            }
        }
        crate::fir::FirIntrinsic::EnumValues { classifier } => crate::ir::IrIntrinsic::EnumValues {
            classifier: classifier.get(),
        },
        crate::fir::FirIntrinsic::EnumEntries { classifier } => {
            crate::ir::IrIntrinsic::EnumEntries {
                classifier: classifier.get(),
            }
        }
    }
}
