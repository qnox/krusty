//! Lowering of frontend-selected function-value conversions.

use crate::fir::{FirExprId, FirExprKind, OriginId, ResolvedTy};
use crate::ir::{ExprId, IrCallableReference, IrCallableReferenceTarget, IrExpr};
use crate::types::{Ty, TyKind};

use super::callable_reference_adapters::CallableReferenceAdapterSpec;
use super::{BodyLowering, FirLoweringFailure};

/// A converted function value: the value the conversion yields, and the callable reference to its
/// adapter, which compiles to the class the checker named.
pub(super) struct ConvertedFunctionValue {
    pub(super) value: ExprId,
    pub(super) reference: ExprId,
}

impl BodyLowering<'_> {
    /// Realize the conversion of an already-materialized function value to the suspend and/or
    /// `Unit`-returning function type `to` as a callable reference bound to that value. Its adapter
    /// takes the value, then the target's parameters, invokes the value (suspending when the value
    /// is itself `suspend`) and coerces the result to the target's. `from` and `to` are complete
    /// checked callable shapes and `ordinal` the conversion's checked place in its callable; this
    /// routine selects nothing. The adapter keeps the value at `held` and reads it as `from` only
    /// to invoke it: a SAM wrapper's operand keeps its own checked type, a plain conversion `from`.
    pub(super) fn function_value_conversion(
        &mut self,
        from: ResolvedTy,
        to: ResolvedTy,
        ordinal: u32,
        keeps_null: bool,
        value: ExprId,
        held: Ty,
    ) -> Option<ConvertedFunctionValue> {
        let (from, to) = (from.get(), to.get());
        let (TyKind::Fun(source), TyKind::Fun(target)) =
            (from.non_null().kind(), to.non_null().kind())
        else {
            return None;
        };
        // Kind conversion only adds suspension; the frontend never selects the reverse.
        if (source.suspend && !target.suspend) || source.params.len() != target.params.len() {
            return None;
        }
        if !keeps_null {
            let reference = self.function_value_adapter(held, from, to, ordinal, value);
            return Some(ConvertedFunctionValue {
                value: reference,
                reference,
            });
        }
        // A `null` value stays `null`; only a present one is converted:
        // `if (value != null) adapter(value) else null`. A read of a stable binding is its own
        // snapshot; any other value is held in a temporary.
        let stable = self.stable_value_read(value);
        let (stored, slot) = match stable {
            Some(slot) => (None, slot),
            None => {
                let (stored, temporary) = self.value_temporary(value, held);
                (Some(stored), temporary)
            }
        };
        let tested = match stable {
            Some(_) => value,
            None => self.checked_value_read(slot, false),
        };
        let read = self.checked_value_read(slot, stable.is_some());
        let present = self.ir.add_expr(IrExpr::type_op(
            crate::ir::IrTypeOp::ImplicitCoercion,
            read,
            held.non_null(),
        ));
        let reference = self.function_value_adapter(
            held.non_null(),
            from.non_null(),
            to.non_null(),
            ordinal,
            present,
        );
        let null = self.ir.add_expr(IrExpr::Const(crate::ir::IrConst::Null));
        let condition = self.ir.add_expr(IrExpr::primitive_bin_op(
            crate::ir::IrBinOp::Ne,
            tested,
            null,
        ));
        let absent = self.ir.add_expr(IrExpr::Const(crate::ir::IrConst::Null));
        let guarded = self.ir.add_expr(IrExpr::When {
            branches: vec![(Some(condition), reference), (None, absent)],
            origin: crate::ir::IrWhenOrigin::Synthesized,
        });
        self.ir.whens.exhaustive.insert(guarded, to);
        self.ir.set_logical_type(guarded, to);
        let value = match stored {
            Some(stored) => self.ir.add_expr(IrExpr::Block {
                stmts: vec![stored],
                value: Some(guarded),
            }),
            None => guarded,
        };
        Some(ConvertedFunctionValue { value, reference })
    }

    /// The callable reference to a generated adapter that converts `value`, of function type
    /// `from`, to the function type `to` that has the same parameters.
    fn function_value_adapter(
        &mut self,
        held: Ty,
        from: Ty,
        to: Ty,
        ordinal: u32,
        value: ExprId,
    ) -> ExprId {
        let (TyKind::Fun(source), TyKind::Fun(target)) =
            (from.non_null().kind(), to.non_null().kind())
        else {
            unreachable!("a function-value conversion converts between function types");
        };

        // A nullable value is invoked through a safe call on it, so a `null` value converts to an
        // adapter that yields `null` (`Unit` for a `Unit` target) instead of invoking it. Only a
        // conversion that does not keep `null` converts a nullable value.
        let enclosing_temporary = self.next_temporary;
        let guard = from.is_nullable().then(|| {
            self.next_temporary = u32::try_from(target.params.len() + 1)
                .expect("too many converted-function parameters");
            let value = self.ir.add_expr(IrExpr::GetValue(0));
            self.value_temporary(value, held)
        });
        let callee = match guard {
            Some((_, temporary)) => {
                let read = self.ir.add_expr(IrExpr::GetValue(temporary));
                self.ir.add_expr(IrExpr::type_op(
                    crate::ir::IrTypeOp::ImplicitCoercion,
                    read,
                    from.non_null(),
                ))
            }
            None => {
                let read = self.ir.add_expr(IrExpr::GetValue(0));
                if held == from {
                    read
                } else {
                    self.ir.add_expr(IrExpr::type_op(
                        crate::ir::IrTypeOp::ImplicitCoercion,
                        read,
                        from,
                    ))
                }
            }
        };
        let arguments = (1..=target.params.len())
            .map(|parameter| {
                self.ir.add_expr(IrExpr::GetValue(
                    u32::try_from(parameter).expect("too many converted-function parameters"),
                ))
            })
            .collect::<Vec<_>>();
        // The adapter only discards the value's result or hands it on as a suspend function's
        // erased result, so it reads the `FunctionN.invoke` result as the object it returns.
        let erased_result = Ty::nullable(Ty::obj("kotlin/Any"));
        let invoke = self.ir.add_expr(IrExpr::InvokeFunction {
            func: callee,
            args: arguments,
            params: source.params.clone(),
            ret: erased_result,
            owner: None,

            stray_argument_end: false,
        });
        // An already-suspend value is invoked as a suspension point of the suspend adapter, which
        // hands it the adapter's continuation.
        if source.suspend {
            self.ir.suspend_calls.insert(invoke, source.ret);
        }
        let invoke = match guard {
            Some((variable, temporary)) => {
                self.next_temporary = enclosing_temporary;
                // The safe call yields the value's own result, or `null`. A `Unit` adapter
                // discards it, so it reads no particular type.
                let (invoke, result) = if target.ret == Ty::Unit {
                    (invoke, erased_result)
                } else {
                    let result = Ty::nullable(source.ret);
                    let read = self.ir.add_expr(IrExpr::type_op(
                        crate::ir::IrTypeOp::ImplicitCoercion,
                        invoke,
                        result,
                    ));
                    (read, result)
                };
                self.null_guarded_invoke(variable, temporary, invoke, result)
            }
            None => invoke,
        };
        let adapter_result = if target.ret == Ty::Unit {
            Ty::Unit
        } else {
            erased_result
        };
        let body = self
            .ir
            .callable_reference_adapter_body(invoke, erased_result, adapter_result);
        let adapter = self
            .add_callable_reference_adapter(CallableReferenceAdapterSpec::from_signature(
                "$fir_function_value_conversion",
                vec![held],
                target,
                body,
            ))
            .function;
        // The converted value is the adapter's bound receiver, ahead of its own parameters.
        self.ir.lambda_own_params_from.insert(adapter, 1);
        self.attach_generated_static_to_lexical_class(adapter);
        self.ir
            .add_expr(IrExpr::CallableReference(Box::new(IrCallableReference {
                lifting: None,
                target: IrCallableReferenceTarget::FunctionValueConversion { ordinal },
                adapter,
                captures: Vec::new(),
                bound_receiver: Some(value),
                bound_contexts: 0,
                function_type: to,
                // Reflection describes the conversion over the function type it converts.
                declaration_parameters: std::iter::once(from)
                    .chain(target.params.iter().copied())
                    .collect(),
                declaration_result: target.ret,
                declaration_suspend: target.suspend,
                adaptation: None,
                adapter_input_types: Box::default(),
                reflection_owner: None,
                reflective_classifiers: None,
            })))
    }

    /// `value?.invoke(...)` over the temporary `variable` declares, yielding `result`: `null` when
    /// the value is `null`, else the invocation's result.
    fn null_guarded_invoke(
        &mut self,
        variable: ExprId,
        temporary: u32,
        invoke: ExprId,
        result: Ty,
    ) -> ExprId {
        let read = self.ir.add_expr(IrExpr::GetValue(temporary));
        let null = self.ir.add_expr(IrExpr::Const(crate::ir::IrConst::Null));
        let condition =
            self.ir
                .add_expr(IrExpr::primitive_bin_op(crate::ir::IrBinOp::Eq, read, null));
        let null_result = self.ir.add_expr(IrExpr::Const(crate::ir::IrConst::Null));
        let guarded = self.ir.add_expr(IrExpr::When {
            branches: vec![(Some(condition), null_result), (None, invoke)],
            origin: crate::ir::IrWhenOrigin::Synthesized,
        });
        self.ir.whens.exhaustive.insert(guarded, result);
        self.ir.set_logical_type(guarded, result);
        self.ir.add_expr(IrExpr::Block {
            stmts: vec![variable],
            value: Some(guarded),
        })
    }

    pub(super) fn lower_function_invoke(
        &mut self,
        expression_id: FirExprId,
        origin: OriginId,
    ) -> Result<(ExprId, bool), FirLoweringFailure> {
        let body = self.body;
        let expression = body
            .expr(expression_id)
            .ok_or(FirLoweringFailure::MissingExpression(expression_id))?;
        let FirExprKind::FunctionInvoke {
            callee,
            context_arguments,
            arguments,
            parameter_types,
            result,
            suspend,
            owner,
        } = &expression.kind
        else {
            return Err(FirLoweringFailure::MissingExpression(expression_id));
        };
        // `receiver.(callable)(arguments)` invokes the extension function value with the
        // receiver as its leading operand, as kotlinc does; the bound wrapper exists only
        // where the binding itself is a value.
        let binding = match body.expr(*callee).map(|callee| &callee.kind) {
            Some(FirExprKind::ExtensionFunctionBinding {
                receiver,
                callable,
                target_parameters,
                receiver_parameter,
                ..
            }) => Some((
                *receiver,
                *callable,
                target_parameters.clone(),
                *receiver_parameter,
            )),
            _ => None,
        };
        let direct = match &binding {
            Some((_, callable, ..)) => *callable,
            None => *callee,
        };
        let callee = self.expression(direct)?;
        let bound_receiver = match &binding {
            Some((receiver, ..)) => {
                Some(self.expression_with_conversion(receiver.value, receiver.conversion)?)
            }
            None => None,
        };
        let mut values = context_arguments
            .iter()
            .map(|receiver| self.expression_with_conversion(receiver.value, receiver.conversion))
            .collect::<Result<Vec<_>, _>>()?;
        values.extend(self.call_argument_values(arguments)?);
        let mut parameters = parameter_types
            .iter()
            .map(|parameter| parameter.get())
            .collect::<Vec<_>>();
        if let (Some(receiver), Some((_, _, target, position))) = (bound_receiver, &binding) {
            let position = usize::try_from(*position)
                .map_err(|_| FirLoweringFailure::MissingExpression(direct))?;
            if position > values.len() {
                return Err(FirLoweringFailure::MissingExpression(direct));
            }
            values.insert(position, receiver);
            parameters = target.iter().map(|parameter| parameter.get()).collect();
        }
        let invoke = self.ir.add_expr(IrExpr::InvokeFunction {
            func: callee,
            args: values,
            params: parameters,
            ret: expression.ty.get(),
            owner: *owner,
            stray_argument_end: false,
        });
        if *suspend {
            self.ir.suspend_calls.insert(invoke, result.get());
        }
        let direct_lambda = super::shared_cells::direct_inlined_lambda_of(body, expression_id);
        let immediate_splice = super::inlining::splice_immediate_lambda(
            self,
            invoke,
            origin,
            direct_lambda.is_some(),
        )?;
        Ok((invoke, immediate_splice))
    }
}
