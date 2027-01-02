use crate::fx_hash::HashMap;

#[cfg(test)]
mod constructor_capture_tests;

use crate::fir::{
    FirBody, FirCapture, FirImplicitReceiverCapture, FirLocalCallableRef, FirStatementId,
    FirStatementKind, LocalCallableId,
};
use crate::ir::{Callee, ExprId, IrCallableReference, IrExpr, IrFunction};
use crate::types::{Ty, TyKind};

use super::tailrec::{finish_tailrec_body, Frame as TailrecFrame};

use super::checked_arguments::{
    materialize_checked_arguments, CheckedArgumentSlot, CheckedArgumentValue,
};
use super::{
    finish_callable_body, BodyLowering, CaptureSlot, CapturedDeclaration, FirLoweringFailure,
    LocalCallableRealization,
};

impl BodyLowering<'_> {
    pub(super) fn prepare_local_functions(&mut self) -> Result<(), FirLoweringFailure> {
        for raw in 0..self.body.statement_count() {
            let statement_id = FirStatementId::from_raw(
                u32::try_from(raw).expect("too many FIR statements for a stable id"),
            );
            let statement = self
                .body
                .statement(statement_id)
                .ok_or(FirLoweringFailure::MissingStatement(statement_id))?;
            let FirStatementKind::LocalFunction {
                declaration,
                callable,
                suspend,
                operator,
                // Read where it is used, once the borrow of `self.body` has ended: lowering the
                // nested body needs `&mut self`, so the statement is matched a second time below.
                tailrec: _,
                body,
            } = &statement.kind
            else {
                continue;
            };
            let (function, owner) = self.predeclare_local_function(body, *callable, false)?;
            if *suspend && !self.ir.suspend_funs.contains(&function) {
                self.ir.suspend_funs.push(function);
            }
            if *operator {
                self.ir.operator_fns.insert(function);
            }
            // Lifted, a local function is signed as a declared one is: its context parameters,
            // then its extension receiver, ahead of everything else.
            if body.receiver_type().is_some() {
                self.ir.extension_receiver_fns.insert(function);
            }
            if !body.context_receiver_types().is_empty() {
                self.ir.declared_parameters_mut(function).context_count =
                    body.context_receiver_types().len();
            }
            let captured_type_parameters = self.local_captured_type_parameters(body);
            self.attach_local_type_parameters(function, body, &captured_type_parameters);
            let realization = LocalCallableRealization {
                function,
                suspend: *suspend,
                owner,
                source_name: body.debug_name().unwrap_or("<anonymous>").into(),
                captures: body.captures().to_vec(),
                implicit_receiver_captures: body.implicit_receiver_captures().to_vec(),
                capture_parameters: body.capture_parameters(),
                capture_start: body.capture_parameter_start(),
                context_parameter_count: body.context_receiver_types().len() as u32,
                has_extension_receiver: body.receiver_type().is_some(),
                captured_type_parameters,
            };
            let previous = self
                .local_callable_scopes
                .last_mut()
                .expect("a body always has a local callable scope")
                .insert(*callable, realization.clone());
            assert!(previous.is_none(), "a FIR local callable is declared once");
            let previous = self
                .published_local_callables
                .insert(*declaration, realization);
            assert!(
                previous.is_none(),
                "a body-local declaration has one common-IR realization"
            );
        }
        Ok(())
    }

    pub(super) fn realize_local_functions(&mut self) -> Result<(), FirLoweringFailure> {
        let declarations = (0..self.body.statement_count())
            .filter_map(|raw| {
                let statement = FirStatementId::from_raw(u32::try_from(raw).ok()?);
                let FirStatementKind::LocalFunction { callable, .. } =
                    &self.body.statement(statement)?.kind
                else {
                    return None;
                };
                Some((statement, *callable))
            })
            .collect::<Vec<_>>();
        for (statement, callable) in declarations {
            let function = self
                .local_callable_scopes
                .last()
                .and_then(|scope| scope.get(&callable))
                .map(|realization| realization.function)
                .ok_or(FirLoweringFailure::MissingLocalCallable(
                    FirLocalCallableRef {
                        body_depth: 0,
                        callable,
                        declaration: None,
                        external_capture_arguments: None,
                    },
                ))?;
            let FirStatementKind::LocalFunction { body, tailrec, .. } = &self
                .body
                .statement(statement)
                .ok_or(FirLoweringFailure::MissingStatement(statement))?
                .kind
            else {
                unreachable!("local function declaration changed during FIR lowering")
            };
            let tailrec = *tailrec;
            // A local function is the scope of what it declares.
            let enclosure = Some(crate::ir::IrEnclosure::Function(function));
            let form = NestedCallableForm {
                unit_as_value: false,
                retain_inline_template: false,
                tailrec,
                direct_inlined: false,
            };
            let lowered = self.lower_nested_function(body, function, enclosure, enclosure, form)?;
            self.ir.functions[function as usize].body = Some(lowered.callable);
        }
        Ok(())
    }

    pub(super) fn captured_value(
        &mut self,
        enclosing_depth: u32,
        source: crate::fir::LocalValueId,
    ) -> Result<ExprId, FirLoweringFailure> {
        let capture = self
            .capture_slots
            .get(&(enclosing_depth, crate::fir::FirCaptureSource::Value(source)))
            .cloned()
            .ok_or(FirLoweringFailure::MissingCapture {
                enclosing_depth,
                source: crate::fir::FirCaptureSource::Value(source),
            })?;
        let holder = self.ir.add_expr(IrExpr::GetValue(capture.slot));
        self.record_crossinline_read(holder, capture.crossinline_parameter);
        if capture.shared_cell {
            Ok(self.ir.add_expr(IrExpr::RefGet {
                elem: capture.ty.get(),
                holder,
            }))
        } else {
            // A captured binding no code can reassign is read like the local it copies: kotlinc
            // re-reads it (a loop bound, a `when` subject) instead of snapshotting it.
            if capture.stable {
                self.ir
                    .binding_read_stability
                    .insert(holder, crate::ir::IrBindingStability::Stable);
            } else if capture.direct_mutable {
                self.ir
                    .binding_read_stability
                    .insert(holder, crate::ir::IrBindingStability::Mutable);
            }
            Ok(holder)
        }
    }

    /// Whether a captured value's declaration is a binding no code can reassign.
    pub(super) fn captured_value_is_stable(
        &self,
        enclosing_depth: u32,
        source: crate::fir::LocalValueId,
    ) -> bool {
        self.capture_slots
            .get(&(enclosing_depth, crate::fir::FirCaptureSource::Value(source)))
            .is_some_and(|capture| capture.stable && !capture.shared_cell)
    }

    pub(super) fn captured_value_holder(
        &mut self,
        enclosing_depth: u32,
        source: crate::fir::LocalValueId,
    ) -> Result<ExprId, FirLoweringFailure> {
        let capture = self
            .capture_slots
            .get(&(enclosing_depth, crate::fir::FirCaptureSource::Value(source)))
            .cloned()
            .ok_or(FirLoweringFailure::MissingCapture {
                enclosing_depth,
                source: crate::fir::FirCaptureSource::Value(source),
            })?;
        if !capture.shared_cell {
            return Err(FirLoweringFailure::MissingCapture {
                enclosing_depth,
                source: crate::fir::FirCaptureSource::Value(source),
            });
        }
        Ok(self.ir.add_expr(IrExpr::GetValue(capture.slot)))
    }

    pub(super) fn captured_value_write(
        &mut self,
        enclosing_depth: u32,
        source: crate::fir::LocalValueId,
        value: ExprId,
        origin: crate::fir::OriginId,
    ) -> Result<ExprId, FirLoweringFailure> {
        let capture = self
            .capture_slots
            .get(&(enclosing_depth, crate::fir::FirCaptureSource::Value(source)))
            .cloned()
            .ok_or(FirLoweringFailure::MissingCapture {
                enclosing_depth,
                source: crate::fir::FirCaptureSource::Value(source),
            })?;
        if capture.shared_cell {
            Ok(self.shared_cell_write(capture.slot, capture.ty, value))
        } else if capture.direct_mutable {
            Ok(self.ir.add_expr(IrExpr::SetValue {
                var: capture.slot,
                value,
            }))
        } else {
            Err(FirLoweringFailure::UnsharedCaptureWrite {
                origin,
                enclosing_depth,
                source,
            })
        }
    }

    pub(super) fn checked_local_call(
        &mut self,
        target: FirLocalCallableRef,
        extension_receiver: Option<crate::fir::FirReceiver>,
        arguments: &[crate::fir::FirCallArgument],
        parameter_types: &[crate::fir::ResolvedTy],
        type_arguments: &[crate::fir::ResolvedTy],
    ) -> Result<(ExprId, Ty), FirLoweringFailure> {
        let (realization, external) = self.local_function(&target)?;
        let captures = if external {
            target
                .external_capture_arguments
                .as_deref()
                .ok_or_else(|| FirLoweringFailure::MissingLocalCallable(target.clone()))?
                .iter()
                .copied()
                .map(|argument| self.expression(argument))
                .collect::<Result<Vec<_>, _>>()
                .map(|arguments| realization.in_capture_order(arguments))?
        } else {
            self.bound_all_captures(target.body_depth, &realization)?
        };
        let mut logical_parameter_types = realization
            .logical_parameters(&self.ir.functions[realization.function as usize].params);
        let extension_receiver = extension_receiver
            .map(|receiver| {
                let declared = logical_parameter_types
                    .get(realization.context_parameter_count as usize)
                    .copied()
                    .ok_or_else(|| FirLoweringFailure::MissingLocalCallable(target.clone()))?;
                let value = self.expression_with_conversion(receiver.value, receiver.conversion)?;
                let source = self.converted_type(receiver.value, receiver.conversion)?;
                Ok(self.coerce_to_declared(value, source, declared))
            })
            .transpose()?;
        if realization.has_extension_receiver {
            logical_parameter_types.remove(realization.context_parameter_count as usize);
        }
        if parameter_types.len() != logical_parameter_types.len() {
            return Err(FirLoweringFailure::MalformedLocalCallParameters {
                target,
                checked: parameter_types.len(),
                declared: logical_parameter_types.len(),
            });
        }
        // Packing belongs to the checker-applied signature, not the lifted declaration's erased
        // carrier. The declaration types below still own the local function's ABI coercions.
        let mut lowered = self.lower_arguments(arguments, |parameter| {
            parameter_types
                .get(parameter as usize)
                .map(|ty| ty.get())
                .ok_or(FirLoweringFailure::MissingExternalParameter { parameter })
        })?;
        // A local function is not specialized per call: its parameters keep their declared types,
        // so an argument whose checked type differs crosses into the declared one here.
        for (argument, lowered) in arguments.iter().zip(&mut lowered) {
            let (
                crate::fir::FirCallArgument::Expression {
                    value: source,
                    conversion,
                    ..
                },
                crate::ir::IrCheckedArgument::Expression {
                    parameter, value, ..
                },
            ) = (argument, lowered)
            else {
                continue;
            };
            let declared = logical_parameter_types
                .get(*parameter as usize)
                .copied()
                .ok_or(FirLoweringFailure::MissingExternalParameter {
                    parameter: *parameter,
                })?;
            let source = self.converted_type(*source, *conversion)?;
            *value = self.coerce_to_declared(*value, source, declared);
        }
        let type_arguments = type_arguments.iter().map(|ty| ty.get()).collect::<Vec<_>>();
        let call = self.materialize_local_call(
            &target,
            &realization,
            captures,
            extension_receiver,
            &lowered,
            &type_arguments,
        )?;
        let declared = self.ir.functions[realization.function as usize].ret;
        Ok((call, declared))
    }

    fn materialize_local_call(
        &mut self,
        target: &FirLocalCallableRef,
        realization: &LocalCallableRealization,
        captures: Vec<ExprId>,
        extension_receiver: Option<ExprId>,
        arguments: &[crate::ir::IrCheckedArgument],
        type_arguments: &[Ty],
    ) -> Result<ExprId, FirLoweringFailure> {
        let expected_type_arguments = self
            .ir
            .signatures
            .get(&realization.function)
            .map_or(0, |signature| signature.declared_type_parameters().count());
        if type_arguments.len() != expected_type_arguments {
            return Err(FirLoweringFailure::MissingLocalTypeArguments {
                function: realization.function,
                expected: expected_type_arguments,
                actual: type_arguments.len(),
            });
        }
        let type_arguments = type_arguments.to_vec().into_boxed_slice();
        let logical_count = self.ir.functions[realization.function as usize]
            .params
            .len()
            .checked_sub(realization.capture_count())
            .ok_or_else(|| FirLoweringFailure::MissingLocalCallable(target.clone()))?;
        let mut slots = materialize_checked_arguments(
            arguments,
            logical_count,
            |parameter| {
                let parameter = parameter as usize;
                Some(parameter + declaration_parameter_slot_offset(realization, parameter))
            },
            |_, argument| match argument {
                CheckedArgumentValue::Expression(value)
                | CheckedArgumentValue::VarargElement { value, .. } => Some(value),
            },
        )
        .ok_or_else(|| FirLoweringFailure::MissingLocalCallable(target.clone()))?;
        if realization.has_extension_receiver {
            let position = realization.context_parameter_count as usize;
            let slot = slots
                .get_mut(position)
                .ok_or_else(|| FirLoweringFailure::MissingLocalCallable(target.clone()))?;
            if !matches!(slot, CheckedArgumentSlot::Missing) {
                return Err(FirLoweringFailure::MissingLocalCallable(target.clone()));
            }
            *slot = CheckedArgumentSlot::Expression(
                extension_receiver
                    .ok_or_else(|| FirLoweringFailure::MissingLocalCallable(target.clone()))?,
            );
        } else if extension_receiver.is_some() {
            return Err(FirLoweringFailure::MissingLocalCallable(target.clone()));
        }
        let slots = slots
            .into_iter()
            .map(|slot| match slot {
                CheckedArgumentSlot::Expression(value) => Some(value),
                CheckedArgumentSlot::Vararg {
                    array_type,
                    elements,
                    spreads,
                    source_line,
                } => Some(super::checked_arguments::vararg_value(
                    self.ir,
                    array_type,
                    elements,
                    spreads,
                    source_line,
                )),
                CheckedArgumentSlot::Default(_) | CheckedArgumentSlot::Missing => None,
            })
            .collect::<Vec<_>>();
        let omitted = slots.iter().any(Option::is_none);
        let physical =
            realization.physical_arguments(captures.into_iter().map(Some).collect(), slots);
        let (callee, args) = if omitted {
            let defaults = self.ir.param_defaults(realization.function).ok_or(
                FirLoweringFailure::MissingLocalDefault {
                    function: realization.function,
                    parameter: 0,
                },
            )?;
            for (parameter, slot) in physical.iter().enumerate() {
                if slot.is_none()
                    && defaults
                        .get(parameter)
                        .is_none_or(|default| default.is_none())
                {
                    return Err(FirLoweringFailure::MissingLocalDefault {
                        function: realization.function,
                        parameter: u32::try_from(parameter)
                            .expect("too many lifted local parameters"),
                    });
                }
            }
            let default_arguments = physical
                .iter()
                .enumerate()
                .filter_map(|(parameter, argument)| {
                    argument
                        .is_none()
                        .then(|| u32::try_from(parameter).ok())
                        .flatten()
                })
                .collect::<Vec<_>>()
                .into_boxed_slice();
            let args = physical.into_iter().flatten().collect();
            (
                realization.owner.map_or(
                    Callee::LocalWithDefaults {
                        function: realization.function,
                        defaults: default_arguments.clone(),
                        type_arguments: type_arguments.clone(),
                    },
                    |owner| Callee::ClassStaticWithDefaults {
                        owner,
                        function: realization.function,
                        defaults: default_arguments,
                    },
                ),
                args,
            )
        } else {
            (
                realization.owner.map_or(
                    Callee::Local {
                        function: realization.function,
                        type_arguments,
                    },
                    |owner| Callee::ClassStatic {
                        owner,
                        function: realization.function,
                    },
                ),
                physical
                    .into_iter()
                    .collect::<Option<Vec<_>>>()
                    .ok_or_else(|| FirLoweringFailure::MissingLocalCallable(target.clone()))?,
            )
        };
        let call = self.ir.add_expr(IrExpr::Call {
            callee: Box::new(callee),
            dispatch_receiver: None,
            args,
        });
        // Ordinary calls and callable-reference adapters share this materializer. Both retain
        // the lifted declaration's result before a checked use applies its own conversion.
        let declared = self.ir.functions[realization.function as usize].ret;
        self.ir.call_declared_ret.insert(call, declared);
        Ok(call)
    }

    pub(super) fn checked_lambda(
        &mut self,
        callable: LocalCallableId,
        body: &FirBody,
        suspend: bool,
        // Whether the lambda implements a functional interface method that returns `Unit`.
        unit_method: bool,
        direct_inlined: bool,
    ) -> Result<ExprId, FirLoweringFailure> {
        let (function, owner) = self.predeclare_local_function(body, callable, direct_inlined)?;
        if let Some(inferred) = body.inferred_result_type() {
            self.ir
                .lambda_inferred_results
                .insert(function, inferred.get());
        }
        let unit_as_value = !unit_method
            && body
                .result_type()
                .is_some_and(|result| result.get() == Ty::Unit);
        if unit_as_value {
            self.ir.functions[function as usize].ret = Ty::obj("kotlin/Unit");
        }
        let captured_type_parameters = self.local_captured_type_parameters(body);
        // A lambda literal's method is signed without generics; an anonymous function's is not.
        if body
            .source_lambda()
            .is_some_and(|lambda| lambda.form() == crate::fir::FirLambdaForm::AnonymousFunction)
        {
            self.attach_local_type_parameters(function, body, &captured_type_parameters);
        }
        let realization = LocalCallableRealization {
            function,
            suspend,
            owner,
            source_name: body.debug_name().unwrap_or("<anonymous>").into(),
            captures: body.captures().to_vec(),
            implicit_receiver_captures: body.implicit_receiver_captures().to_vec(),
            capture_parameters: body.capture_parameters(),
            capture_start: body.capture_parameter_start(),
            context_parameter_count: body.context_receiver_types().len() as u32,
            has_extension_receiver: body.receiver_type().is_some(),
            captured_type_parameters,
        };
        let previous = self
            .local_callable_scopes
            .last_mut()
            .expect("a body always has a local callable scope")
            .insert(callable, realization.clone());
        assert!(previous.is_none(), "a FIR lambda callable is declared once");
        // A lambda carries no `tailrec`: the modifier is a function declaration's. Every lambda is
        // nevertheless the semantic caller of an inline expansion in its body. A plain lambda is
        // not a declaration scope, so declarations it contains still belong to the enclosing scope;
        // a suspend lambda may be one, and the backend that realizes it decides.
        if let Some(outer) = self.enclosure {
            self.ir.facts_mut(function).written_in = Some(outer);
        }
        let declaration_enclosure = if suspend {
            Some(crate::ir::IrEnclosure::Lambda(function))
        } else {
            self.enclosure
        };
        // A lambda's body may be spliced into the body it is written in, so it runs in that body's
        // suspend context too unless it is a suspend lambda of its own.
        let form = NestedCallableForm {
            unit_as_value,
            retain_inline_template: true,
            tailrec: false,
            direct_inlined,
        };
        let lowered = self.lower_nested_function(
            body,
            function,
            declaration_enclosure,
            Some(crate::ir::IrEnclosure::Lambda(function)),
            form,
        )?;
        if crate::inline_expansion::reachable_checked_returns(self.ir, lowered.callable)
            .iter()
            .any(|(_, depth)| *depth > 0)
        {
            // A return through an enclosing callable is meaningful only after this lambda's inline
            // template is spliced across that lexical boundary. Its standalone implementation has
            // the lambda's own return descriptor and therefore cannot represent the checked target.
            self.ir.inline_only_fns.insert(function);
        }
        self.ir.functions[function as usize].body = Some(lowered.callable);
        let captures = self.bound_all_captures(0, &realization)?;
        let own_parameters_from = u32::try_from(realization.capture_count()).map_err(|_| {
            FirLoweringFailure::MissingLocalCallable(FirLocalCallableRef {
                body_depth: 0,
                callable,
                declaration: None,
                external_capture_arguments: None,
            })
        })?;
        let source_arity = self.ir.functions[function as usize]
            .params
            .len()
            .checked_sub(realization.capture_count())
            .ok_or(FirLoweringFailure::MissingLocalCallable(
                FirLocalCallableRef {
                    body_depth: 0,
                    callable,
                    declaration: None,
                    external_capture_arguments: None,
                },
            ))?;
        if suspend {
            self.ir.suspend_funs.push(function);
        }
        let arity = source_arity
            .checked_add(usize::from(suspend))
            .and_then(|arity| u8::try_from(arity).ok())
            .ok_or(FirLoweringFailure::MissingLocalCallable(
                FirLocalCallableRef {
                    body_depth: 0,
                    callable,
                    declaration: None,
                    external_capture_arguments: None,
                },
            ))?;
        let inline_body = lowered
            .inline
            .expect("source-lambda lowering retains an inline template");
        Ok(create_lambda_expression(
            self.ir,
            LambdaExprSpec {
                function,
                arity,
                captures,
                inline_body,
                own_parameters_from,
                inferred_result: None,
            },
        ))
    }

    pub(super) fn checked_local_callable_reference(
        &mut self,
        target: FirLocalCallableRef,
        bindings: LocalReferenceBindings<'_>,
        adaptation: Option<&crate::fir::FirReferenceAdaptation>,
        reference_ty: Ty,
    ) -> Result<ExprId, FirLoweringFailure> {
        let LocalReferenceBindings {
            extension_receiver,
            context_arguments,
            type_arguments,
        } = bindings;
        let (realization, external) = self.local_function(&target)?;
        let captures = if external {
            target
                .external_capture_arguments
                .as_deref()
                .ok_or_else(|| FirLoweringFailure::MissingLocalCallable(target.clone()))?
                .iter()
                .copied()
                .map(|argument| self.expression(argument))
                .collect::<Result<Vec<_>, _>>()
                .map(|arguments| realization.in_capture_order(arguments))?
        } else {
            self.bound_all_captures(target.body_depth, &realization)?
        };
        let extension_receiver = extension_receiver
            .map(|receiver| self.expression_with_conversion(receiver.value, receiver.conversion))
            .transpose()?;
        // The reference site's context arguments are evaluated once, when the reference is
        // created, and bound ahead of the local function's own captures.
        let contexts = context_arguments
            .iter()
            .map(|argument| self.expression_with_conversion(argument.value, argument.conversion))
            .collect::<Result<Vec<_>, _>>()?;
        if let Some(reference) = self.materialize_local_reference(
            &target,
            &realization,
            LocalReferenceValues {
                contexts: &contexts,
                captures: &captures,
                extension_receiver,
                type_arguments,
            },
            adaptation,
            reference_ty,
        )? {
            return Ok(reference);
        }
        Err(FirLoweringFailure::UnsupportedLocalCallableReference(
            target,
        ))
    }

    fn materialize_local_reference(
        &mut self,
        target: &FirLocalCallableRef,
        realization: &LocalCallableRealization,
        bound: LocalReferenceValues<'_>,
        adaptation: Option<&crate::fir::FirReferenceAdaptation>,
        reference_ty: Ty,
    ) -> Result<Option<ExprId>, FirLoweringFailure> {
        let LocalReferenceValues {
            contexts: bound_contexts,
            captures: bound_captures,
            extension_receiver: bound_extension_receiver,
            type_arguments,
        } = bound;
        // The adapter takes the bound context arguments first, then the local function's
        // captures, then a bound extension receiver, then its own parameters.
        let context_count = bound_contexts.len();
        let TyKind::Fun(reference) = reference_ty.non_null().kind() else {
            return Ok(None);
        };
        let reference_suspend = realization.suspend
            || adaptation.is_some_and(|adaptation| adaptation.suspend_conversion);
        if !realization.has_extension_receiver && bound_extension_receiver.is_some() {
            return Ok(None);
        }
        let capture_count = realization.capture_count();
        let logical_count = self.ir.functions[realization.function as usize]
            .params
            .len()
            .checked_sub(capture_count)
            .ok_or_else(|| FirLoweringFailure::MissingLocalCallable(target.clone()))?;
        let declaration_parameter_count = logical_count
            .checked_sub(usize::from(realization.has_extension_receiver))
            .ok_or_else(|| FirLoweringFailure::MissingLocalCallable(target.clone()))?;
        let bound_receiver_count = usize::from(bound_extension_receiver.is_some());
        let unbound_receiver_count =
            usize::from(realization.has_extension_receiver && bound_extension_receiver.is_none());
        if adaptation
            .is_some_and(|adaptation| adaptation.arguments.len() != declaration_parameter_count)
            || adaptation.is_none()
                && reference.params.len() != declaration_parameter_count + unbound_receiver_count
        {
            return Ok(None);
        }
        if unbound_receiver_count != 0 && reference.params.is_empty() {
            return Ok(None);
        }
        let own_start = u32::try_from(context_count + capture_count + bound_receiver_count)
            .map_err(|_| FirLoweringFailure::MissingLocalCallable(target.clone()))?;
        let mut adapter_input_types = reference.params.clone();
        if unbound_receiver_count != 0 {
            let receiver = realization.context_parameter_count as usize;
            let Some(input) = adapter_input_types.get_mut(receiver.saturating_sub(context_count))
            else {
                return Ok(None);
            };
            IrCallableReference::apply_adapter_target_type(
                input,
                self.ir.functions[realization.function as usize].params
                    [realization.physical_parameter(receiver)],
            );
        }
        let identity_arguments;
        let adapted_arguments = if let Some(adaptation) = adaptation {
            adaptation.arguments.as_ref()
        } else {
            identity_arguments = (0..declaration_parameter_count)
                .map(|source| {
                    crate::fir::FirAdaptedReferenceArgument::Value(
                        u32::try_from(
                            source
                                + usize::from(
                                    unbound_receiver_count != 0
                                        && source >= realization.context_parameter_count as usize,
                                ),
                        )
                        .expect("too many local reference parameters"),
                    )
                })
                .collect::<Vec<_>>();
            &identity_arguments
        };
        let vararg_parameter = self
            .ir
            .declared_parameters(realization.function)
            .vararg
            .map(|vararg| u32::try_from(vararg.index).expect("too many local parameters"));
        // The reference's substitution of the local function's own type parameters.
        let substitution = self
            .ir
            .signatures
            .get(&realization.function)
            .map(|signature| {
                signature
                    .declared_type_parameters()
                    .zip(type_arguments)
                    .map(|(parameter, argument)| (parameter.semantic_name.clone(), argument.get()))
                    .collect::<crate::fx_hash::HashMap<_, _>>()
            })
            .unwrap_or_default();
        let mut arguments = Vec::with_capacity(adapted_arguments.len());
        for (parameter, argument) in adapted_arguments.iter().enumerate() {
            let parameter = u32::try_from(parameter).expect("too many local parameters");
            arguments.push(match argument {
                crate::fir::FirAdaptedReferenceArgument::Value(source) => {
                    let Some(actual) = reference.params.get(*source as usize).copied() else {
                        return Ok(None);
                    };
                    // The adapter parameter has the reference's substituted type. The local
                    // function is compiled once against its declared parameter, so a primitive
                    // substituted for a type parameter is coerced here. The backend boxes it.
                    let declaration = parameter as usize;
                    let physical = realization.physical_parameter(
                        declaration + declaration_parameter_slot_offset(realization, declaration),
                    );
                    let Some(declared) = self.ir.functions[realization.function as usize]
                        .params
                        .get(physical)
                        .copied()
                    else {
                        return Ok(None);
                    };
                    // A whole `vararg` array is already an array of the declared one, so it
                    // is passed as the reference substituted it.
                    let whole_vararg = vararg_parameter == Some(parameter);
                    let declared = if whole_vararg {
                        crate::types::ty_subst_keep_unbound(declared, &substitution)
                    } else {
                        declared
                    };
                    IrCallableReference::apply_vararg_adapter_target_type(
                        &mut adapter_input_types[*source as usize],
                        adaptation
                            .and_then(|adaptation| adaptation.parameter_types.get(declaration))
                            .map_or(declared, |parameter| parameter.get()),
                        whole_vararg,
                    );
                    let value = self.ir.add_expr(IrExpr::GetValue(
                        own_start
                            .checked_add(*source)
                            .expect("adapted reference parameter overflow"),
                    ));
                    let value = self.coerce_to_declared(value, actual, declared);
                    super::checked_arguments::reference_argument(
                        self.ir,
                        parameter,
                        value,
                        actual,
                        vararg_parameter,
                    )
                }
                crate::fir::FirAdaptedReferenceArgument::Context => {
                    if parameter as usize >= context_count {
                        return Ok(None);
                    }
                    crate::ir::IrCheckedArgument::Expression {
                        parameter,
                        value: self.ir.add_expr(IrExpr::GetValue(parameter)),
                        context: Default::default(),
                    }
                }
                crate::fir::FirAdaptedReferenceArgument::Default => {
                    crate::ir::IrCheckedArgument::Default { parameter }
                }
                crate::fir::FirAdaptedReferenceArgument::Vararg {
                    values,
                    whole_array,
                    array_type,
                    ..
                } => {
                    // The array is built as the reference specialized the vararg (`Array<out
                    // Array<String>>` for `vararg xs: E`), not as the lifted function's erased
                    // parameter; the call converts it to that parameter like any other argument.
                    let array_type = array_type.get();
                    let declared = if *whole_array {
                        array_type
                    } else {
                        let Some(element) = array_type.array_read_elem() else {
                            return Ok(None);
                        };
                        element
                    };
                    let mut elements = Vec::with_capacity(values.len());
                    for source in values.iter().copied() {
                        let Some(actual) = reference.params.get(source as usize).copied() else {
                            return Ok(None);
                        };
                        IrCallableReference::apply_vararg_adapter_target_type(
                            &mut adapter_input_types[source as usize],
                            declared,
                            *whole_array,
                        );
                        let value = self.ir.add_expr(IrExpr::GetValue(
                            own_start
                                .checked_add(source)
                                .expect("adapted reference parameter overflow"),
                        ));
                        elements.push((
                            self.coerce_to_declared(value, actual, declared),
                            *whole_array,
                        ));
                    }
                    crate::ir::IrCheckedArgument::Vararg {
                        parameter,
                        array_type,
                        elements,
                        source_line: 0,
                    }
                }
            });
        }
        let wrapper_captures = (context_count..context_count + capture_count)
            .map(|slot| {
                self.ir.add_expr(IrExpr::GetValue(
                    u32::try_from(slot).expect("too many local captures"),
                ))
            })
            .collect::<Vec<_>>();
        let wrapper_extension_receiver = if realization.has_extension_receiver {
            // A bound receiver follows the captures; an unbound one follows the context
            // parameters the reference still takes as its own inputs.
            let receiver = context_count
                + capture_count
                + if bound_extension_receiver.is_some() {
                    0
                } else {
                    (realization.context_parameter_count as usize).saturating_sub(context_count)
                };
            Some(self.ir.add_expr(IrExpr::GetValue(
                u32::try_from(receiver).expect("too many local reference parameters"),
            )))
        } else {
            None
        };
        let type_arguments = type_arguments.iter().map(|ty| ty.get()).collect::<Vec<_>>();
        let call = self.materialize_local_call(
            target,
            realization,
            wrapper_captures,
            wrapper_extension_receiver,
            &arguments,
            &type_arguments,
        )?;
        let selected_result = self.ir.functions[realization.function as usize].ret;
        let body = self
            .ir
            .callable_reference_adapter_body(call, selected_result, reference.ret);
        let mut parameters = (0..context_count)
            .map(|context| {
                self.ir.functions[realization.function as usize].params
                    [realization.physical_parameter(context)]
            })
            .collect::<Vec<_>>();
        parameters.extend(
            realization.in_capture_order(
                realization
                    .captures
                    .iter()
                    .map(|capture| capture.ty.get())
                    .chain(
                        realization
                            .implicit_receiver_captures
                            .iter()
                            .map(|capture| capture.ty.get()),
                    )
                    .collect(),
            ),
        );
        if bound_extension_receiver.is_some() {
            parameters.push(
                self.ir.functions[realization.function as usize].params
                    [realization.physical_parameter(realization.context_parameter_count as usize)],
            );
        }
        let wrapper = self
            .add_callable_reference_adapter(
                super::callable_reference_adapters::CallableReferenceAdapterSpec {
                    prefix: "$fir_local_ref",
                    captures: parameters,
                    params: &reference.params,
                    ret: reference.ret,
                    suspend: reference_suspend,
                    body,
                },
            )
            .function;
        let adapter_parameter_count = self.ir.functions[wrapper as usize].params.len();
        self.ir.functions[wrapper as usize].param_checks = vec![None; adapter_parameter_count];
        let positions = realization.in_capture_order((0..realization.capture_count()).collect());
        for (capture, captured) in realization.captures.iter().enumerate() {
            if captured.shared_cell {
                let position = positions
                    .iter()
                    .position(|&identity| identity == capture)
                    .expect("every capture has a position");
                self.ir.shared_capture_parameters.insert(
                    (
                        wrapper,
                        u32::try_from(context_count + position)
                            .expect("too many local reference captures"),
                    ),
                    captured.ty.get(),
                );
            }
        }
        self.attach_generated_static_to_lexical_class(wrapper);
        self.ir.lambda_own_params_from.insert(
            wrapper,
            u32::try_from(adapter_parameter_count)
                .expect("too many local reference adapter parameters"),
        );
        Ok(Some(
            self.ir.add_expr(IrExpr::CallableReference(Box::new(
                crate::ir::IrCallableReference {
                    lifting: None,
                    target: crate::ir::IrCallableReferenceTarget::Local {
                        owner: realization.owner,
                        name: realization.source_name.clone(),
                        function: realization.function,
                    },
                    adapter: wrapper,
                    captures: bound_contexts
                        .iter()
                        .chain(bound_captures)
                        .copied()
                        .collect(),
                    bound_receiver: bound_extension_receiver,
                    bound_contexts: u32::try_from(context_count)
                        .expect("too many bound context arguments"),
                    function_type: reference_ty,
                    declaration_parameters: reference.params.clone().into_boxed_slice(),
                    declaration_result: selected_result,
                    declaration_suspend: realization.suspend,
                    adaptation: adaptation.cloned().map(Box::new),
                    adapter_input_types: adapter_input_types.into_boxed_slice(),
                    reflection_owner: None,
                    reflective_classifiers: None,
                },
            ))),
        ))
    }

    pub(super) fn local_function(
        &self,
        target: &FirLocalCallableRef,
    ) -> Result<(LocalCallableRealization, bool), FirLoweringFailure> {
        let depth = usize::try_from(target.body_depth).expect("local callable depth fits usize");
        let scope = self
            .local_callable_scopes
            .len()
            .checked_sub(depth + 1)
            .and_then(|index| self.local_callable_scopes.get(index));
        if let Some(realization) = scope.and_then(|scope| scope.get(&target.callable)).cloned() {
            return Ok((realization, false));
        }
        target
            .declaration
            .and_then(|declaration| self.published_local_callables.get(&declaration))
            .cloned()
            .map(|realization| (realization, true))
            .ok_or_else(|| FirLoweringFailure::MissingLocalCallable(target.clone()))
    }

    pub(super) fn bound_captures(
        &mut self,
        callable_depth: u32,
        captures: &[FirCapture],
    ) -> Result<Vec<ExprId>, FirLoweringFailure> {
        captures
            .iter()
            .map(|capture| {
                let depth = callable_depth
                    .checked_add(capture.enclosing_depth)
                    .expect("capture depth overflow");
                // A constructor-prefix capture never names a value slot: at depth 0 it is the
                // enclosing constructor's own prefix parameter, and deeper it is this callable's
                // captured copy of it, found by the same key as any other capture.
                if depth == 0 {
                    if let crate::fir::FirCaptureSource::ConstructorPrefix { owner, field } =
                        capture.source
                    {
                        // Depth 0 is this body, and a body supplying a constructor-prefix capture
                        // at depth 0 IS the constructor: the arithmetic above has already decided
                        // the coordinate, so it is stated rather than rediscovered.
                        return self.constructor_capture_parameter(
                            owner,
                            field,
                            crate::fir::FirConstructorCaptureSite::Parameter,
                        );
                    }
                }
                // A class-storage capture at depth 0 is supplied by the member body reading its
                // own instance's field; deeper it is a callable's captured copy of that value.
                if depth == 0 {
                    if let crate::fir::FirCaptureSource::ClassStorage { owner, field } =
                        capture.source
                    {
                        return self.class_storage_read(owner, field);
                    }
                }
                let (slot, stability) = if depth == 0 {
                    let value =
                        capture
                            .source
                            .value()
                            .ok_or(FirLoweringFailure::MissingCapture {
                                enclosing_depth: depth,
                                source: capture.source,
                            })?;
                    (
                        self.value_slot(value),
                        self.binding_stability.get(&value).copied(),
                    )
                } else {
                    let copy = self.capture_slots.get(&(depth - 1, capture.source)).ok_or(
                        FirLoweringFailure::MissingCapture {
                            enclosing_depth: depth - 1,
                            source: capture.source,
                        },
                    )?;
                    (
                        copy.slot,
                        (copy.stable && !copy.shared_cell)
                            .then_some(crate::ir::IrBindingStability::Stable),
                    )
                };
                // The lambda's captured value says whether its binding can change, which the
                // Compose pass reads to tell a captured `val` from a `var`.
                let read = self.ir.add_expr(IrExpr::GetValue(slot));
                if let Some(stability) = stability {
                    self.ir.binding_read_stability.insert(read, stability);
                }
                Ok(read)
            })
            .collect()
    }

    fn bound_implicit_receiver_captures(
        &mut self,
        callable_depth: u32,
        captures: &[FirImplicitReceiverCapture],
    ) -> Result<Vec<ExprId>, FirLoweringFailure> {
        captures
            .iter()
            .map(|capture| {
                let depth = callable_depth
                    .checked_add(capture.enclosing_depth)
                    .expect("implicit receiver capture depth overflow");
                if depth == 0 && !capture.path.is_empty() {
                    return self.enclosing_receiver(&capture.path, capture.origin);
                }
                let slot = if depth == 0 {
                    self.implicit_receiver_slot(capture.current, capture.depth)
                } else {
                    self.implicit_receiver_capture_slot(
                        depth - 1,
                        capture.current,
                        capture.depth,
                        &capture.path,
                    )
                }
                .ok_or(FirLoweringFailure::MissingImplicitReceiver {
                    origin: capture.origin,
                })?;
                Ok(self.ir.add_expr(IrExpr::GetValue(slot)))
            })
            .collect()
    }

    fn bound_all_captures(
        &mut self,
        callable_depth: u32,
        realization: &LocalCallableRealization,
    ) -> Result<Vec<ExprId>, FirLoweringFailure> {
        let mut captures = self.bound_captures(callable_depth, &realization.captures)?;
        captures.extend(self.bound_implicit_receiver_captures(
            callable_depth,
            &realization.implicit_receiver_captures,
        )?);
        Ok(realization.in_capture_order(captures))
    }

    /// Whether `body` belongs to an inline function another file declares, lowered here only as
    /// a template to splice.
    fn owned_by_foreign_inline_template(&self, body: &FirBody) -> bool {
        let declaration = crate::fir::DeclarationId::from_raw(body.owner().raw());
        self.index
            .callable_for_declaration(declaration)
            .and_then(|callable| {
                self.ir
                    .checked_callable_functions
                    .get(&callable.id)
                    .copied()
            })
            .is_some_and(|function| self.ir.foreign_inline_templates.contains(&function))
    }

    fn capture_uses_shared_cell(&self, capture: &FirCapture, direct_inlined: bool) -> bool {
        if !capture.shared_cell {
            return false;
        }
        if !direct_inlined {
            return true;
        }
        if capture.enclosing_depth == 0 {
            match capture.source {
                crate::fir::FirCaptureSource::Value(source) => {
                    self.shared_local_type(source).is_some()
                }
                _ => true,
            }
        } else {
            self.capture_slots
                .get(&(capture.enclosing_depth - 1, capture.source))
                .is_some_and(|enclosing| enclosing.shared_cell)
        }
    }

    fn predeclare_local_function(
        &mut self,
        body: &FirBody,
        callable: LocalCallableId,
        direct_inlined: bool,
    ) -> Result<(crate::ir::FunId, Option<crate::types::TypeName>), FirLoweringFailure> {
        let result = body
            .result_type()
            .ok_or(FirLoweringFailure::MissingBodyResult {
                origin: body_origin(body),
            })?
            .get();
        let params = local_function_parameters(body);
        let param_checks = local_function_parameter_checks(body, params.len());
        let receiver_parameter = body.receiver_type().map(|_| {
            u32::try_from(super::lifted_physical_parameter(
                body.capture_parameter_start() as usize,
                body.captures().len() + body.implicit_receiver_captures().len(),
                body.context_receiver_types().len(),
            ))
            .expect("too many lambda receiver parameters")
        });
        let source_name = body.debug_name().unwrap_or("$fir_lambda");
        let name = format!(
            "{source_name}$fir_{}_{}_{}",
            body.owner().raw(),
            callable.raw(),
            self.ir.functions.len()
        );
        let function = self.ir.add_fun(IrFunction {
            name,
            param_checks,
            params,
            ret: result,
            body: None,
            is_static: true,
            dispatch_receiver: None,
        });
        self.ir.facts_mut(function).source_name = Some(source_name.to_owned());
        self.ir
            .set_method_visibility(function, crate::types::Visibility::Private);
        if let Some(vararg) = body.vararg_parameter() {
            self.ir.declared_parameters_mut(function).vararg = Some(crate::ir::IrVarargParameter {
                index: vararg.index as usize,
                is_last: vararg.is_last,
            });
        }
        self.attach_local_function_annotations(body, function);
        if let Some((sequence, site)) = lifting_sequence(body, self.index).zip(body.lifting_site())
        {
            self.ir
                .lifted_functions
                .insert(function, (sequence, site.clone()));
        }
        // A foreign inline template's local functions are declared in another file; that file
        // reports their clashes.
        if let Some(span) = body
            .declaration_span()
            .filter(|_| !self.owned_by_foreign_inline_template(body))
        {
            self.ir.local_function_spans.insert(function, span);
        }
        let owner = if let Some(owner) = body.lexical_class_owner() {
            let class = self
                .ir
                .checked_classifier_classes
                .get(&owner)
                .or_else(|| self.ir.checked_enum_entry_classes.get(&owner))
                .copied();
            if let Some(class) = class {
                self.ir.classes[class as usize].methods.push(function);
                self.ir.note_class_method(class, function);
                let owner = self.ir.classes[class as usize].fq_name_id();
                self.ir.class_static_local_functions.insert(function, owner);
                Some(owner)
            } else {
                if !self.owned_by_foreign_inline_template(body) {
                    return Err(FirLoweringFailure::MissingLocalClass(owner));
                }
                // The lexical class belongs to a different source file and is intentionally not
                // emitted in this IR file. This implementation exists only inside an inline
                // template; after splicing, the backend's ordinary lambda-reparenting pass assigns
                // it to the class that actually emits the call site.
                None
            }
        } else {
            None
        };
        for (ordinal, capture) in body.captures().iter().enumerate() {
            if self.capture_uses_shared_cell(capture, direct_inlined) {
                self.ir.shared_capture_parameters.insert(
                    (function, body.value_capture_position(ordinal)),
                    capture.ty.get(),
                );
            }
        }
        let crossinline = body
            .captures()
            .iter()
            .map(|capture| self.captured_crossinline_parameter(capture))
            .collect::<Result<Vec<_>, _>>()?;
        let parameter_identities = local_function_parameter_identities(
            self.body,
            &self.capture_slots,
            self.ir,
            body,
            &crossinline,
        )?;
        let captured_receivers = body
            .implicit_receiver_captures()
            .iter()
            .map(|capture| super::lower_captured_receiver(&capture.receiver))
            .collect();
        self.ir
            .facts_mut(function)
            .params
            .get_or_insert_with(|| crate::ir::FnParamInfo::identities(parameter_identities))
            .captured_receivers = captured_receivers;
        if let Some(line) = local_function_debug_line(body) {
            self.ir.function_position_mut(function).decl_line = Some(line);
        }
        // A default stub maps to the declaration's own line, not to an expression body's.
        if body.header_line() != 0 {
            self.ir.function_position_mut(function).signature_line = Some(body.header_line());
        }
        // A block-bodied local function falls off its closing brace, where kotlinc marks the
        // implicit `return` as it does for a declared one.
        if !body.has_implicit_return() && body.close_line() != 0 {
            self.ir.function_position_mut(function).close_line = Some(body.close_line());
        }
        if let Some(source_lambda) = body.source_lambda() {
            // An empty enclosing segment is the semantic class-initialization context. Do not put
            // the diagnostic placeholder `<anonymous>` into common IR: angle-bracket names are
            // illegal JVM methods, and other targets own their own physical spelling.
            let enclosing_name = body.debug_name().unwrap_or_default().to_owned();
            // A local binding contributes to the lambda CLASS name, not to its implementation
            // method. Inside `init { val x = { ... } }`, for example, the class is `C$x$1` while
            // the method remains in the class-initializer sequence.
            let implementation_name = body.debug_name().unwrap_or_default().to_owned();
            record_lambda_origin(
                self.ir,
                function,
                LambdaOriginSpec {
                    lexical_owner: owner,
                    enclosing_name,
                    binding_name: source_lambda.binding_name().map(str::to_owned),
                    implementation_name,
                    receiver_parameter,
                    label: source_lambda.label().map(str::to_owned),
                    form: match source_lambda.form() {
                        crate::fir::FirLambdaForm::Literal => crate::ir::IrLambdaForm::Literal,
                        crate::fir::FirLambdaForm::AnonymousFunction => {
                            crate::ir::IrLambdaForm::AnonymousFunction
                        }
                    },
                    explicit_suspend: source_lambda.explicit_suspend(),
                    restricted_receiver: source_lambda.restricted_receiver(),
                    result_spelling: source_lambda.result_spelling().clone(),
                },
            );
        }
        Ok((function, owner))
    }

    fn attach_local_function_annotations(&mut self, body: &FirBody, function: crate::ir::FunId) {
        let Some(annotations) = body.local_annotations() else {
            return;
        };
        if annotations.function.declares_annotations() {
            self.ir
                .function_annotations
                .insert(function, annotations.function.clone());
        }
        if !annotations.function.source_applications().is_empty() {
            self.ir.function_source_annotations.insert(
                function,
                annotations.function.source_applications().to_vec(),
            );
        }
        if !annotations.parameters.is_empty() {
            let context_count = body.context_receiver_types().len();
            let mut logical = annotations.parameters[..context_count].to_vec();
            if body.receiver_type().is_some() {
                logical.push(crate::ir::DeclarationAnnotations::default());
            }
            logical.extend_from_slice(&annotations.parameters[context_count..]);
            let capture_count = body.captures().len() + body.implicit_receiver_captures().len();
            let physical = super::with_lifted_captures(
                body.capture_parameter_start() as usize,
                vec![crate::ir::DeclarationAnnotations::default(); capture_count],
                logical,
            );
            debug_assert_eq!(
                physical.len(),
                self.ir.functions[function as usize].params.len()
            );
            self.ir.declared_parameters_mut(function).annotations = physical;
        }
    }

    /// Whether the value `capture` reads from this body is a binding no code can reassign: one of
    /// this body's stable bindings, or a stable value this body captured in turn.
    /// The value slots holding this body's immutable captures of a suspend function type: the
    /// values and the implicit receivers.
    fn captured_suspend_function_slots(&self) -> crate::fx_hash::HashSet<u32> {
        let suspends = |ty: crate::fir::ResolvedTy| {
            matches!(
                ty.get().kind(),
                crate::types::TyKind::Fun(signature) if signature.suspend
            )
        };
        let values = self
            .capture_slots
            .values()
            .filter(|capture| capture.stable && suspends(capture.ty))
            .map(|capture| capture.slot);
        let receivers = self
            .body
            .implicit_receiver_captures()
            .iter()
            .enumerate()
            .filter(|(_, capture)| suspends(capture.ty))
            .map(|(ordinal, _)| self.body.receiver_capture_position(ordinal));
        values.chain(receivers).collect()
    }

    fn capture_source_is_stable(&self, capture: &crate::fir::FirCapture) -> bool {
        match capture.enclosing_depth.checked_sub(1) {
            None => match capture.source {
                crate::fir::FirCaptureSource::Value(value) => {
                    self.binding_stability.get(&value)
                        == Some(&crate::ir::IrBindingStability::Stable)
                }
                _ => false,
            },
            Some(depth) => self
                .capture_slots
                .get(&(depth, capture.source))
                .is_some_and(|slot| slot.stable),
        }
    }

    /// The `crossinline` parameter `capture` holds, by its slot in the inline function that
    /// declares it: this body's own, a local class's capture of one, or one an enclosing callable
    /// captured.
    fn captured_crossinline_parameter(
        &self,
        capture: &crate::fir::FirCapture,
    ) -> Result<Option<u32>, FirLoweringFailure> {
        match (capture.enclosing_depth.checked_sub(1), capture.source) {
            (None, crate::fir::FirCaptureSource::Value(value)) => {
                Ok(self.crossinline_parameter_slot(value))
            }
            (
                None,
                crate::fir::FirCaptureSource::ConstructorPrefix { owner, field }
                | crate::fir::FirCaptureSource::ClassStorage { owner, field },
            ) => self.class_capture_crossinline_parameter(owner, field),
            (Some(depth), source) => self
                .capture_slots
                .get(&(depth, source))
                .map(|slot| slot.crossinline_parameter)
                .ok_or(FirLoweringFailure::MissingCapture {
                    enclosing_depth: depth,
                    source,
                }),
        }
    }

    /// The slot of `value` when it is a `crossinline` parameter of this body.
    pub(super) fn crossinline_parameter_slot(
        &self,
        value: crate::fir::LocalValueId,
    ) -> Option<u32> {
        self.body
            .is_crossinline_parameter(value)
            .then(|| self.value_slot(value))
    }

    /// Record that `read` yields `parameter`, a `crossinline` parameter by its slot in the inline
    /// function declaring it.
    pub(super) fn record_crossinline_read(&mut self, read: ExprId, parameter: Option<u32>) {
        if let Some(parameter) = parameter {
            self.crossinline_reads.insert(read, parameter);
        }
    }

    /// The `crossinline` parameter an argument expression of this body reads, as recorded where
    /// the read was produced.
    pub(super) fn crossinline_read(&self, argument: ExprId) -> Option<u32> {
        self.crossinline_reads.get(&argument).copied()
    }

    fn lower_nested_function(
        &mut self,
        body: &FirBody,
        function: crate::ir::FunId,
        declaration_enclosure: Option<crate::ir::IrEnclosure>,
        expansion_enclosure: Option<crate::ir::IrEnclosure>,
        form: NestedCallableForm,
    ) -> Result<NestedCallableBodies, FirLoweringFailure> {
        let NestedCallableForm {
            unit_as_value,
            retain_inline_template,
            tailrec,
            direct_inlined,
        } = form;
        #[cfg(feature = "trace")]
        super::body_trace::trace_checked_body(body, self.index);
        let identities = self
            .ir
            .facts(function)
            .params
            .as_ref()
            .map(|parameters| parameters.identities.as_slice())
            .expect("a lifted callable publishes its parameter identities before its body lowers");
        let capture_slots = body
            .captures()
            .iter()
            .enumerate()
            .map(|(slot, capture)| {
                let declared = match identities
                    .get(body.value_capture_position(slot) as usize)
                    .map(|identity| (identity, identity.role))
                {
                    Some((identity, crate::ir::IrParameterRole::CapturedValue { capture, .. })) => {
                        CapturedDeclaration {
                            name: identity.source_name.clone(),
                            declaration: capture.declaration,
                        }
                    }
                    _ => unreachable!(
                        "a lifted callable publishes one captured-value identity per capture"
                    ),
                };
                let shared_cell = self.capture_uses_shared_cell(capture, direct_inlined);
                Ok((
                    (capture.enclosing_depth, capture.source),
                    CaptureSlot {
                        slot: body.value_capture_position(slot),
                        ty: capture.ty,
                        shared_cell,
                        direct_mutable: direct_inlined && capture.shared_cell && !shared_cell,
                        stable: self.capture_source_is_stable(capture),
                        crossinline_parameter: self.captured_crossinline_parameter(capture)?,
                        declared,
                    },
                ))
            })
            .collect::<Result<HashMap<_, _>, FirLoweringFailure>>()?;
        let inline_parameter_values = self.inline_parameter_values.nested(body);
        let mut scopes = self.local_callable_scopes.clone();
        scopes.push(HashMap::default());
        let mut nested = BodyLowering::new(
            body,
            self.index,
            self.ir,
            false,
            super::BodyScopes {
                capture_slots,
                local_callable_scopes: scopes,
                published_local_callables: self.published_local_callables.clone(),
            },
            self.dependency_templates,
        );
        nested.enclosure = declaration_enclosure;
        nested.expansion_enclosure = expansion_enclosure;
        nested.allows_empty_inline_caller_name =
            self.allows_empty_inline_caller_name && body.source_lambda().is_some();
        nested.inline_declaration = self.inline_declaration;
        nested.inline_parameter_values = inline_parameter_values;
        nested.declaration_lambda = if body.source_lambda().is_some() {
            Some(function)
        } else {
            self.declaration_lambda
        };
        nested.control_path = self.control_path.clone();
        nested.control_path.push(
            body.local_callable()
                .ok_or(FirLoweringFailure::MissingBodyLocalCallable(body.owner()))?,
        );
        nested.prepare_local_delegate_plans()?;
        nested.prepare_local_functions()?;
        nested.realize_local_functions()?;
        let mut defaults = vec![None; local_function_parameters(body).len()];
        nested.in_default_argument = true;
        if !body.default_values().is_empty() {
            nested.enclosure = super::default_enclosure(declaration_enclosure);
        }
        for default in body.default_values() {
            let mut logical = default.parameter as usize;
            if body.receiver_type().is_some()
                && default.parameter >= body.context_receiver_types().len() as u32
            {
                logical += 1;
            }
            let position = super::lifted_physical_parameter(
                body.capture_parameter_start() as usize,
                body.captures().len() + body.implicit_receiver_captures().len(),
                logical,
            );
            let Some(slot) = defaults.get_mut(position) else {
                return Err(FirLoweringFailure::MissingLocalDefault {
                    function,
                    parameter: default.parameter,
                });
            };
            *slot = Some(nested.expression(default.value)?);
        }
        nested.enclosure = declaration_enclosure;
        nested.in_default_argument = false;
        if defaults.iter().any(Option::is_some) {
            let parameters = nested
                .ir
                .facts_mut(function)
                .params
                .as_mut()
                .expect("a lifted local function publishes its parameter identities first");
            assert_eq!(
                parameters.identities.len(),
                defaults.len(),
                "local default arguments exactly match the lifted parameter contract"
            );
            parameters.defaults = Some(defaults);
        }
        let roots = body
            .roots()
            .iter()
            .copied()
            .map(|root| nested.statement(root))
            .collect::<Result<Vec<_>, _>>()?;
        let result = body
            .result_type()
            .ok_or(FirLoweringFailure::MissingBodyResult {
                origin: body_origin(body),
            })?
            .get();
        // Inside an inline function kotlinc marks such an invocation once.
        if body.source_lambda().is_some() && nested.inline_declaration.is_none() {
            let captured = nested.captured_suspend_function_slots();
            super::captured_invocations::mark(nested.ir, &roots, captured);
        }
        let inline = if retain_inline_template {
            Some(build_inline_lambda_template(
                nested.ir,
                &roots,
                result,
                body.has_implicit_return(),
                body_origin(body),
                &mut nested.next_temporary,
            )?)
        } else {
            None
        };
        // A `tailrec` LOCAL gets the same loop transform a declared one gets in `sink.rs`. It was
        // never applied here, so `tailrec fun` inside a function kept its self-call and overflowed
        // the stack at the depth the modifier exists to make safe.
        // After the inline template is copied: a spliced copy is scoped by its call site.
        nested.ir.callable_scopes.extend(nested.lowered_root_block);
        let frame = tailrec
            .then(|| local_tailrec_frame(nested.ir, function, body))
            .transpose()?;
        let callable = if let Some(frame) = frame {
            finish_tailrec_body(
                nested.ir,
                roots,
                frame,
                body.has_implicit_return(),
                body_origin(body),
            )?
        } else {
            finish_callable_body(
                nested.ir,
                roots,
                result,
                body.has_implicit_return(),
                super::CallableBodyShape {
                    unit_as_value,
                    lambda_body: retain_inline_template,
                },
                unit_return_line(body),
                body_origin(body),
            )?
        };
        nested.settle_body_positions();
        let published_local_callables = std::mem::take(&mut nested.published_local_callables);
        drop(nested);
        self.published_local_callables = published_local_callables;
        Ok(NestedCallableBodies { callable, inline })
    }
}

/// How a nested callable's body is lowered, beyond the scopes that enclose it.
#[derive(Clone, Copy)]
struct NestedCallableForm {
    /// The body's `Unit` result is a value the callable returns.
    unit_as_value: bool,
    /// The body is also kept as the template its inline call sites splice (a lambda's).
    retain_inline_template: bool,
    tailrec: bool,
    /// Whether this lambda is spliced directly at its sole invocation/array-init site without
    /// introducing a surviving closure or frame.
    direct_inlined: bool,
}

#[derive(Clone, Copy)]
struct NestedCallableBodies {
    callable: ExprId,
    inline: Option<ExprId>,
}

/// Build the value-producing form consumed by declaration-defined inline expansion. Unlike a
/// callable method body, this form has no synthetic return: source returns remain control-flow
/// nodes, while an implicit result remains the block value at the call site. The form carries its
/// checked value type like every lowered expression, so a backend placing it never reconstructs the
/// type from the callable's physical result.
fn inline_callable_body(
    ir: &mut crate::ir::IrFile,
    roots: &[ExprId],
    result: Ty,
    implicit_return: bool,
) -> ExprId {
    if !implicit_return || result == Ty::Unit {
        // A single body block is the template root. Wrapping it, or copying its statements into
        // a new block, nests the locals or leaves a second block that declares them beside the
        // callable and the inlined copy (`repeat(n) { val byte = it; … }`).
        if implicit_return {
            if let Some(block) = unit_body_block(ir, roots) {
                return block;
            }
        }
        let value = implicit_return.then(|| ir.add_expr(IrExpr::UnitInstance));
        let block = ir.add_expr(IrExpr::Block {
            stmts: roots.to_vec(),
            value,
        });
        ir.set_logical_type(block, Ty::Unit);
        return block;
    }
    let mut statements = roots.to_vec();
    let value = statements
        .pop()
        .expect("checked implicit non-Unit body has a result expression");
    if statements.is_empty() {
        return value;
    }
    let block = ir.add_expr(IrExpr::Block {
        stmts: statements,
        value: Some(value),
    });
    if let Some(ty) = ir.logical_type(value) {
        ir.set_logical_type(block, ty);
    }
    block
}

/// The block whose statements are a `Unit` inline body's outermost scope.
///
/// A lambda body lowers to that block. A coercion whose value is `UnitInstance` and whose only
/// statement is another block is not a scope: the template uses the inner block. A block nested
/// inside the body's own statements stays nested.
fn unit_body_block(ir: &crate::ir::IrFile, roots: &[ExprId]) -> Option<ExprId> {
    let &[mut block] = roots else {
        return None;
    };
    loop {
        let IrExpr::Block { stmts, value } = ir.expr(block) else {
            return None;
        };
        let unit_value = value.is_some_and(|value| matches!(ir.expr(value), IrExpr::UnitInstance));
        if unit_value {
            if let &[inner] = stmts.as_slice() {
                if matches!(ir.expr(inner), IrExpr::Block { .. }) {
                    block = inner;
                    continue;
                }
            }
        }
        return Some(block);
    }
}

/// Make a cloned `Unit` inline block the template's outermost scope.
///
/// The callable method still owns the block this clone came from. A non-`Unit` block value
/// becomes a statement, and the template's value is `UnitInstance`, so the locals cover the void
/// return the bytecode inliner turns into the brace `nop`. The clone is that scope; a second
/// block repeating the same statements would be an extra non-scope beside the callable.
fn reshape_cloned_unit_inline_block(ir: &mut crate::ir::IrFile, block: ExprId) {
    let IrExpr::Block { stmts, value } = ir.expr(block).clone() else {
        return;
    };
    let unit_value = value.is_some_and(|value| matches!(ir.expr(value), IrExpr::UnitInstance));
    let mut stmts = stmts;
    let unit = if let Some(value) = value {
        if unit_value {
            value
        } else {
            stmts.push(value);
            ir.add_expr(IrExpr::UnitInstance)
        }
    } else {
        ir.add_expr(IrExpr::UnitInstance)
    };
    ir.exprs[block as usize] = IrExpr::Block {
        stmts,
        value: Some(unit),
    };
    ir.set_logical_type(block, Ty::Unit);
}

/// Where a declaration parameter sits among the logical parameters.
///
/// Context receivers stay in declaration order. The extension receiver is inserted at
/// `context_parameter_count`, so every later declaration parameter moves one slot right.
fn declaration_parameter_slot_offset(
    realization: &LocalCallableRealization,
    declaration_parameter: usize,
) -> usize {
    usize::from(
        realization.has_extension_receiver
            && declaration_parameter >= realization.context_parameter_count as usize,
    )
}

/// The entry guards a local function's parameters carry from the checked body: a value that is a
/// non-null Java value held as a box (`EnhancedNullability`) is guarded although its type is the
/// flexible `T!` of the Java declaration. `physical` is the lifted parameter count.
fn local_function_parameter_checks(
    body: &FirBody,
    physical: usize,
) -> Vec<Option<crate::ir::IrParameterCheck>> {
    let mut checks = vec![None; physical];
    let values = body
        .parameters()
        .iter()
        .skip(body.context_value_count() as usize);
    let before = body.context_receiver_types().len() + usize::from(body.receiver_type().is_some());
    let captures = physical.saturating_sub(before + values.len());
    let start = body.capture_parameter_start() as usize;
    for (ordinal, parameter) in values.enumerate() {
        let own = before + ordinal;
        let index = if own >= start { own + captures } else { own };
        if parameter.enhanced {
            if let Some(check) = checks.get_mut(index) {
                *check = Some(crate::ir::IrParameterCheck::NonNull);
            }
        }
    }
    checks
}

fn local_function_parameters(body: &FirBody) -> Vec<Ty> {
    let captures = body
        .captures()
        .iter()
        .map(|capture| capture.ty.get())
        .chain(
            body.implicit_receiver_captures()
                .iter()
                .map(|capture| capture.ty.get()),
        )
        .collect();
    let captures =
        super::in_capture_order(&body.capture_parameters(), captures, body.captures().len());
    let own = body
        .context_receiver_types()
        .iter()
        .map(|receiver| receiver.get())
        .chain(body.receiver_type().map(|receiver| receiver.get()))
        .chain(
            body.parameters()
                .iter()
                .skip(body.context_value_count() as usize)
                .map(|parameter| parameter.ty.get()),
        )
        .collect();
    super::with_lifted_captures(body.capture_parameter_start() as usize, captures, own)
}

/// What `body` captures, as the scope that declares each value names and classifies it. A value
/// declared in `enclosing` is a parameter there or a variable; one declared further out reaches
/// `body` through `enclosing`'s own capture slot, which already carries both facts.
fn captured_declaration(
    ir: &crate::ir::IrFile,
    enclosing: &FirBody,
    enclosing_slots: &HashMap<(u32, crate::fir::FirCaptureSource), CaptureSlot>,
    capture: &crate::fir::FirCapture,
) -> Result<CapturedDeclaration, FirLoweringFailure> {
    if let Some(depth) = capture.enclosing_depth.checked_sub(1) {
        return enclosing_slots
            .get(&(depth, capture.source))
            .map(|slot| slot.declared.clone())
            .ok_or(FirLoweringFailure::MissingCapture {
                enclosing_depth: depth,
                source: capture.source,
            });
    }
    Ok(match capture.source {
        crate::fir::FirCaptureSource::Value(value) => {
            match enclosing
                .parameters()
                .iter()
                .find(|parameter| parameter.value == value)
                .map(|parameter| parameter.name)
            {
                Some(crate::fir::FirValueParameterName::ScriptReceiver { ordinal }) => {
                    CapturedDeclaration {
                        name: None,
                        declaration: crate::ir::IrCapturedDeclaration::ScriptReceiver { ordinal },
                    }
                }
                Some(_) => CapturedDeclaration {
                    name: enclosing.debug_value_name(value).map(str::to_owned),
                    declaration: crate::ir::IrCapturedDeclaration::Parameter,
                },
                None => CapturedDeclaration {
                    name: enclosing.debug_value_name(value).map(str::to_owned),
                    declaration: crate::ir::IrCapturedDeclaration::Variable,
                },
            }
        }
        crate::fir::FirCaptureSource::ConstructorPrefix { owner, field }
        | crate::fir::FirCaptureSource::ClassStorage { owner, field } => {
            let class = ir
                .checked_classifier_classes
                .get(&owner)
                .or_else(|| ir.checked_enum_entry_classes.get(&owner))
                .copied()
                .ok_or(FirLoweringFailure::MissingLocalClass(owner))?;
            let class = &ir.classes[class as usize];
            let argument = class
                .ctor_args
                .get(field as usize)
                .filter(|_| field < class.constructor_prefix_count)
                .ok_or(FirLoweringFailure::InvalidConstructorCapture { owner, field })?;
            let capture = argument
                .capture
                .as_ref()
                .filter(|_| argument.provenance == crate::ir::IrCtorParameterProvenance::Capture);
            match capture {
                Some(capture) if capture.receiver.is_some() => CapturedDeclaration {
                    name: None,
                    declaration: crate::ir::IrCapturedDeclaration::ConstructorReceiver {
                        owner,
                        parameter: field,
                    },
                },
                capture => CapturedDeclaration {
                    name: capture.map(|value| value.source_name.to_string()),
                    declaration: crate::ir::IrCapturedDeclaration::Parameter,
                },
            }
        }
    })
}

/// `crossinline` holds, for each of `body`'s captures, the `crossinline` parameter it holds.
fn local_function_parameter_identities(
    enclosing: &FirBody,
    enclosing_slots: &HashMap<(u32, crate::fir::FirCaptureSource), CaptureSlot>,
    ir: &crate::ir::IrFile,
    body: &FirBody,
    crossinline: &[Option<u32>],
) -> Result<Vec<crate::ir::IrParameterIdentity>, FirLoweringFailure> {
    let capturer = match body.source_lambda().map(crate::fir::FirSourceLambda::form) {
        None => crate::ir::IrCapturingCallable::LocalFunction,
        Some(crate::fir::FirLambdaForm::AnonymousFunction) => {
            crate::ir::IrCapturingCallable::AnonymousFunction
        }
        Some(crate::fir::FirLambdaForm::Literal) => crate::ir::IrCapturingCallable::Lambda,
    };
    let mut identities = body
        .captures()
        .iter()
        .enumerate()
        .map(|(ordinal, capture)| {
            let declared = captured_declaration(ir, enclosing, enclosing_slots, capture)?;
            Ok(captured_value_parameter_identity(
                declared.name,
                u32::try_from(ordinal).expect("too many captured parameters"),
                declared.declaration,
                capturer,
                crossinline[ordinal],
            ))
        })
        .collect::<Result<Vec<_>, FirLoweringFailure>>()?;
    identities.extend(
        body.implicit_receiver_captures()
            .iter()
            .enumerate()
            .map(|(ordinal, _)| {
                crate::ir::IrParameterIdentity::captured_receiver(
                    u32::try_from(ordinal).expect("too many captured receiver parameters"),
                )
            }),
    );
    let captures = super::in_capture_order(
        &body.capture_parameters(),
        identities,
        body.captures().len(),
    );
    let mut identities = Vec::new();
    let context_value_count = body.context_value_count() as usize;
    for ordinal in 0..body.context_receiver_types().len() {
        let semantic_ordinal = u32::try_from(ordinal).expect("too many context parameters");
        identities.push(match body.context_parameter_kinds()[ordinal] {
            crate::types::ContextParameterKind::Named => {
                let value_index = body.context_parameter_kinds()[..ordinal]
                    .iter()
                    .filter(|kind| **kind == crate::types::ContextParameterKind::Named)
                    .count();
                let name = body
                    .parameters()
                    .get(value_index)
                    .and_then(|parameter| body.debug_value_name(parameter.value))
                    .expect("a named context parameter carries its source identity");
                crate::ir::IrParameterIdentity::context_value(name)
            }
            crate::types::ContextParameterKind::Anonymous => {
                crate::ir::IrParameterIdentity::anonymous_context_parameter(semantic_ordinal)
            }
            crate::types::ContextParameterKind::LegacyReceiver => {
                crate::ir::IrParameterIdentity::context_receiver(semantic_ordinal)
            }
            crate::types::ContextParameterKind::None => {
                panic!("a context parameter must have a semantic kind")
            }
        });
    }
    if body.receiver_type().is_some() {
        identities.push(crate::ir::IrParameterIdentity::extension_receiver());
    }
    identities.extend(
        body.parameters()
            .iter()
            .skip(context_value_count)
            .map(|parameter| match parameter.name {
                crate::fir::FirValueParameterName::Bound => body
                    .debug_value_name(parameter.value)
                    .map(crate::ir::IrParameterIdentity::source)
                    .unwrap_or(crate::ir::IrParameterIdentity {
                        source_name: None,
                        role: crate::ir::IrParameterRole::Value,
                        provenance: crate::ir::IrParameterProvenance::SourceDeclared,
                    }),
                crate::fir::FirValueParameterName::Unused => crate::ir::IrParameterIdentity {
                    source_name: None,
                    role: crate::ir::IrParameterRole::UnusedValue,
                    provenance: crate::ir::IrParameterProvenance::SourceDeclared,
                },
                crate::fir::FirValueParameterName::Destructured => crate::ir::IrParameterIdentity {
                    source_name: None,
                    role: crate::ir::IrParameterRole::DestructuredValue,
                    provenance: crate::ir::IrParameterProvenance::SourceDeclared,
                },
                crate::fir::FirValueParameterName::ScriptReceiver { ordinal } => {
                    crate::ir::IrParameterIdentity::generated(
                        crate::ir::IrGeneratedParameterRole::ScriptReceiver { ordinal },
                        None,
                    )
                }
            }),
    );
    Ok(super::with_lifted_captures(
        body.capture_parameter_start() as usize,
        captures,
        identities,
    ))
}

fn local_function_debug_line(body: &FirBody) -> Option<u32> {
    let root = *body.roots().first()?;
    let statement_line = body.statement_debug_line(root);
    if statement_line != 0 {
        return Some(statement_line);
    }
    let crate::fir::FirStatementKind::Expression(mut expression) = body.statement(root)?.kind
    else {
        return None;
    };
    // The conversion of the body's result to the callable's result type stands where the value
    // it converts is yielded; the callable opens on the line of the body it converts.
    while let Some(crate::fir::FirExprKind::ImplicitConversion { value, .. }) =
        body.expr(expression).map(|expression| &expression.kind)
    {
        expression = *value;
    }
    let source_line = body.expression_debug_lines(expression).source;
    (source_line != 0).then_some(source_line)
}

/// Where a local callable's implicit `Unit` return takes its line: a lambda's closing `}`, or the
/// end of an expression-bodied local function's expression.
fn unit_return_line(body: &FirBody) -> Option<super::UnitReturnLine> {
    if body.source_lambda().is_none() {
        return Some(super::UnitReturnLine::ExpressionEnd);
    }
    (body.close_line() != 0).then(|| super::UnitReturnLine::ClosingBrace(body.close_line()))
}

fn body_origin(body: &FirBody) -> crate::fir::OriginId {
    body.roots()
        .first()
        .and_then(|root| body.statement(*root))
        .map_or(crate::fir::OriginId::from_raw(0), |statement| {
            statement.origin
        })
}

/// The tail-call frame of a LOCAL function: its own context parameters and extension receiver,
/// its captures, then its value parameters.
///
/// The captures are values the lifting added, which the declaration never wrote; a recursive call
/// passes them back unchanged, so the loop step must reassign every other parameter and touch no
/// capture. Their positions come from the body's own lifted layout
/// ([`FirBody::capture_parameter_start`]), not from counting either side of the list.
/// A list shorter than the captures' end is an invalid checked shape, so this FAILS rather than
/// reading it as a function with no logical parameters: saturating there would silently give the
/// loop a frame that reassigns nothing.
fn local_tailrec_frame(
    ir: &crate::ir::IrFile,
    function: crate::ir::FunId,
    body: &FirBody,
) -> Result<TailrecFrame, FirLoweringFailure> {
    let parameters = ir.functions[function as usize].params.len();
    let start = body.capture_parameter_start() as usize;
    let captures = start..start + body.captures().len() + body.implicit_receiver_captures().len();
    if parameters < captures.end {
        return Err(FirLoweringFailure::MalformedLocalFrame {
            function,
            parameters,
            captures_end: captures.end,
        });
    }
    Ok(TailrecFrame::of_local_body(function, parameters, captures))
}

/// The sequence `body`'s own lifting site belongs to, in the source file that declares it.
fn lifting_sequence(
    body: &FirBody,
    index: &crate::fir::ResolvedModuleIndex,
) -> Option<crate::ir::IrLiftingSequence> {
    let site = body.lifting_site()?;
    let declaration = crate::fir::DeclarationId::from_raw(body.owner().raw());
    let _ = index.source_order(declaration)?;
    Some(crate::ir::IrLiftingSequence {
        source: index.declaration_anchor(declaration)?.source,
        owner: site.owner.clone(),
        container: site.container.clone(),
    })
}

/// Record every lifting site `body` and the callables nested in it declare, so a target can number
/// each sequence whole: a lambda that is spliced at an inline call site still takes its place.
pub(super) fn record_lifting_sites(
    body: &FirBody,
    index: &crate::fir::ResolvedModuleIndex,
    ir: &mut crate::ir::IrFile,
) -> Result<(), super::FirLoweringFailure> {
    let declaration = crate::fir::DeclarationId::from_raw(body.owner().raw());
    let Some(source) = index
        .declaration_anchor(declaration)
        .map(|anchor| anchor.source)
    else {
        return Ok(());
    };
    let Some(source_order) = index.source_order(declaration) else {
        return Ok(());
    };
    let container = super::root_enclosure(index, ir, declaration)?;
    let mut sites = Vec::new();
    body.collect_lifting_sites(&mut sites);
    for site in sites {
        let Some((step, enclosing)) = site.path.split_last() else {
            continue;
        };
        let scope = enclosing
            .iter()
            .rev()
            .find(|step| step.kind == crate::lifting_provenance::LiftingCallableKind::Lambda)
            .map(|step| step.position);
        let sequence = crate::ir::IrLiftingSequence {
            source,
            owner: site.owner.clone(),
            container: site.container.clone(),
        };
        ir.lifting_sequence_source_order
            .entry(sequence.clone())
            .and_modify(|earliest| *earliest = (*earliest).min(source_order))
            .or_insert(source_order);
        ir.lifting_sequences.entry(sequence).or_default().insert(
            step.position,
            crate::ir::IrLiftingEntry {
                kind: step.kind,
                name: step.name.clone(),
                lifted: site.lifted,
                scope,
                container,
                order: step.position,
                added_member: None,
                owner_is_local: site.owner_is_local,
            },
        );
    }
    Ok(())
}

/// Put the place `expression`, a source `::` reference, holds in its lifting sequence on the
/// reference value its lowering built among the nodes from `first_generated`.
pub(super) fn record_reference_lifting(
    body: &FirBody,
    index: &crate::fir::ResolvedModuleIndex,
    ir: &mut crate::ir::IrFile,
    expression: crate::fir::FirExprId,
    first_generated: usize,
) {
    let Some(site) = body.reference_lifting_site(expression) else {
        return;
    };
    let declaration = crate::fir::DeclarationId::from_raw(body.owner().raw());
    let (Some(anchor), Some(step)) = (index.declaration_anchor(declaration), site.path.last())
    else {
        return;
    };
    let reference = ir.exprs[first_generated..]
        .iter_mut()
        .rev()
        .find_map(|node| match node {
            crate::ir::IrExpr::CallableReference(reference) => Some(reference),
            _ => None,
        });
    if let Some(reference) = reference.filter(|reference| reference.lifting.is_none()) {
        reference.lifting = Some(Box::new(crate::ir::IrLiftingRoot {
            sequence: crate::ir::IrLiftingSequence {
                source: anchor.source,
                owner: site.owner.clone(),
                container: site.container.clone(),
            },
            position: step.position,
        }));
    }
}

/// What a checked local callable reference binds at its own site.
pub(super) struct LocalReferenceBindings<'a> {
    pub(super) extension_receiver: Option<crate::fir::FirReceiver>,
    pub(super) context_arguments: &'a [crate::fir::FirReceiver],
    pub(super) type_arguments: &'a [crate::fir::ResolvedTy],
}

/// The lowered values a local callable reference captures: the reference site's context
/// arguments, the local function's own captures, and a bound extension receiver.
struct LocalReferenceValues<'a> {
    contexts: &'a [ExprId],
    captures: &'a [ExprId],
    extension_receiver: Option<ExprId>,
    type_arguments: &'a [crate::fir::ResolvedTy],
}

/// Shared lambda origin specification recorded for both source-checked lambdas and plugin lambdas.
pub(crate) struct LambdaOriginSpec {
    pub lexical_owner: Option<crate::types::TypeName>,
    pub enclosing_name: String,
    pub binding_name: Option<String>,
    pub implementation_name: String,
    pub receiver_parameter: Option<u32>,
    pub label: Option<String>,
    pub form: crate::ir::IrLambdaForm,
    pub explicit_suspend: bool,
    pub restricted_receiver: bool,
    pub result_spelling: crate::ir::Spelled,
}

/// Shared inputs for finalizing one lambda's callable implementation body and inline template.
pub(crate) struct LambdaBodySpec {
    pub function: u32,
    pub roots: Vec<ExprId>,
    pub result: Ty,
    pub implicit_return: bool,
    pub unit_as_value: bool,
    pub origin: crate::fir::OriginId,
}

/// Shared inputs for registering lambda-expression facts and allocating the [`IrExpr::Lambda`] node.
pub(crate) struct LambdaExprSpec {
    pub function: u32,
    pub arity: u8,
    pub captures: Vec<ExprId>,
    pub inline_body: ExprId,
    pub own_parameters_from: u32,
    pub inferred_result: Option<Ty>,
}

/// Records one lambda's semantic origin with shared identity, implementation ordinal, and source
/// ordinal numbering.
pub(crate) fn record_lambda_origin(
    ir: &mut crate::ir::IrFile,
    function: u32,
    spec: LambdaOriginSpec,
) {
    let LambdaOriginSpec {
        lexical_owner,
        enclosing_name,
        binding_name,
        implementation_name,
        receiver_parameter,
        label,
        form,
        explicit_suspend,
        restricted_receiver,
        result_spelling,
    } = spec;
    let lambda_prefix = |enclosing: &str, binding: Option<&str>| {
        [Some(enclosing), binding]
            .into_iter()
            .flatten()
            .filter(|segment| !segment.is_empty())
            .collect::<Vec<_>>()
            .join("$")
    };
    let rendered_prefix = lambda_prefix(&enclosing_name, binding_name.as_deref());
    let next = |select: &dyn Fn(&crate::ir::IrLambdaOrigin) -> Option<u32>| {
        ir.lambda_origins
            .values()
            .filter_map(select)
            .max()
            .map_or(0, |ordinal| ordinal.saturating_add(1))
    };
    let identity = next(&|origin| Some(origin.identity));
    let implementation_ordinal = next(&|origin| {
        (origin.lexical_owner == lexical_owner && origin.implementation_name == implementation_name)
            .then_some(origin.implementation_ordinal)
    });
    let ordinal = next(&|origin| {
        let origin_prefix = lambda_prefix(&origin.enclosing_name, origin.binding_name.as_deref());
        (origin.lexical_owner == lexical_owner && origin_prefix == rendered_prefix)
            .then_some(origin.ordinal)
    });
    let previous = ir.lambda_origins.insert(
        function,
        crate::ir::IrLambdaOrigin {
            identity,
            lexical_owner,
            enclosing_name,
            binding_name,
            ordinal,
            implementation_name,
            implementation_ordinal,
            receiver_parameter,
            label,
            form,
            explicit_suspend,
            restricted_receiver,
            result_spelling,
            class_provenance: None,
            deep_copy: false,
        },
    );
    assert!(previous.is_none(), "one FIR lambda has one semantic origin");
}

/// Builds the [`IrParameterIdentity`] for one lambda value capture.
pub(crate) fn captured_value_parameter_identity(
    name: Option<String>,
    slot: u32,
    declaration: crate::ir::IrCapturedDeclaration,
    capturer: crate::ir::IrCapturingCallable,
    crossinline_parameter: Option<u32>,
) -> crate::ir::IrParameterIdentity {
    crate::ir::IrParameterIdentity::captured_value(
        name,
        slot,
        crate::ir::IrValueCapture {
            declaration,
            capturer,
            crossinline_parameter,
        },
    )
}

/// Builds and prepares one lambda's inline template expression before callable-body finalization.
pub(crate) fn build_inline_lambda_template(
    ir: &mut crate::ir::IrFile,
    roots: &[ExprId],
    result: Ty,
    implicit_return: bool,
    origin: crate::fir::OriginId,
    next_temporary: &mut u32,
) -> Result<ExprId, FirLoweringFailure> {
    let inline = inline_callable_body(ir, roots, result, implicit_return);
    let (inline, _) = crate::ir::clone_expression_dag(ir, inline);
    // The clone is the call site's template. A `Unit` body reuses its source block, so
    // reshape only the clone: the callable method keeps the block lowering built.
    if implicit_return && result == Ty::Unit {
        reshape_cloned_unit_inline_block(ir, inline);
    }
    crate::inline_expansion::prepare_inline_template(ir, inline, result, true, next_temporary)
        .ok_or(FirLoweringFailure::MissingBodyResult { origin })
}

/// Finalizes both the callable implementation body and the prepared inline template for one lambda.
pub(crate) fn finalize_lambda_bodies(
    ir: &mut crate::ir::IrFile,
    spec: LambdaBodySpec,
) -> Result<ExprId, FirLoweringFailure> {
    let LambdaBodySpec {
        function,
        roots,
        result,
        implicit_return,
        unit_as_value,
        origin,
    } = spec;
    let mut next_temporary = crate::inline_expansion::fresh_value_base(ir);
    let inline_body = build_inline_lambda_template(
        ir,
        &roots,
        result,
        implicit_return,
        origin,
        &mut next_temporary,
    )?;
    let callable_body = finish_callable_body(
        ir,
        roots,
        result,
        implicit_return,
        super::CallableBodyShape {
            unit_as_value,
            lambda_body: true,
        },
        None,
        origin,
    )?;
    if crate::inline_expansion::reachable_checked_returns(ir, callable_body)
        .iter()
        .any(|(_, depth)| *depth > 0)
    {
        ir.inline_only_fns.insert(function);
    }
    ir.functions[function as usize].body = Some(callable_body);
    Ok(inline_body)
}

/// Records reflection provenance for a source-backed lambda expression.
pub(crate) fn record_lambda_provenance(
    ir: &mut crate::ir::IrFile,
    impl_fn: u32,
    class_provenance: Option<crate::ir::IrLocalClassNameProvenance>,
    type_parameters: Vec<crate::ir::IrTypeParameter>,
    closure_type_parameters: Vec<crate::ir::IrTypeParameter>,
) {
    if let Some(origin) = ir.lambda_origins.get_mut(&impl_fn) {
        origin.class_provenance = class_provenance;
    }
    ir.record_lambda_type_parameters(impl_fn, type_parameters);
    ir.record_lambda_closure_type_parameters(impl_fn, closure_type_parameters);
    ir.record_lambda_class_provenance(
        impl_fn,
        crate::ir::type_reflection::LambdaClassProvenance::SourceFunction,
    );
}

/// Records common lambda-expression facts and constructs the [`IrExpr::Lambda`] node.
pub(crate) fn create_lambda_expression(ir: &mut crate::ir::IrFile, spec: LambdaExprSpec) -> ExprId {
    let LambdaExprSpec {
        function,
        arity,
        captures,
        inline_body,
        own_parameters_from,
        inferred_result,
    } = spec;
    if let Some(inferred) = inferred_result {
        ir.lambda_inferred_results.insert(function, inferred);
    }
    let previous = ir
        .lambda_own_params_from
        .insert(function, own_parameters_from);
    assert!(
        previous.is_none_or(|previous| previous == own_parameters_from),
        "one FIR lambda has one capture prefix"
    );
    ir.add_expr(IrExpr::Lambda {
        impl_fn: function,
        arity,
        captures,
        sam: None,
        inline_body: Some(inline_body),
    })
}
