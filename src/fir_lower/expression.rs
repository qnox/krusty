use crate::fir::{
    FirBinaryOperation, FirConstant, FirConversion, FirConversionKind, FirExprId, FirExprKind,
    FirJumpKind, FirReceiver, FirUnaryOperation, ResolvedTy,
};
use crate::ir::{Callee, ExprId, IrBinOp, IrCatch, IrConst, IrExpr, IrIntrinsic, IrTypeOp};
use crate::types::Ty;

use super::{BodyLowering, CheckedWhen, ElvisChainLink, FirLoweringFailure, LoweringState};

/// The unoptimized lowering dispatcher reserves frames of the same order as the checker's. Check
/// before the first frame and then every 64 nested frames: that keeps the largest unchecked run
/// well below one grown segment without paying `stacker`'s probe for every ordinary node.
const EXPRESSION_STACK_CHECK_INTERVAL: u32 = 64;

#[derive(Clone, Copy)]
pub(super) enum BottomAssertionCoercion {
    Boundary(Ty),
    Direct(Ty),
}

impl BottomAssertionCoercion {
    pub(super) fn target(self) -> Ty {
        match self {
            Self::Boundary(target) | Self::Direct(target) => target,
        }
    }
}

impl BodyLowering<'_> {
    pub(super) fn expression(
        &mut self,
        expression_id: FirExprId,
    ) -> Result<ExprId, FirLoweringFailure> {
        self.lower_expression(expression_id, None)
    }

    pub(super) fn lower_expression(
        &mut self,
        expression_id: FirExprId,
        bottom_assertion: Option<BottomAssertionCoercion>,
    ) -> Result<ExprId, FirLoweringFailure> {
        self.expression_depth = self
            .expression_depth
            .checked_add(1)
            .expect("expression nesting exceeds u32");
        let check_stack = self.expression_depth == 1
            || self
                .expression_depth
                .is_multiple_of(EXPRESSION_STACK_CHECK_INTERVAL);
        let result = if check_stack {
            crate::wide_stack::on_wide_stack(|| {
                self.expression_inner(expression_id, bottom_assertion)
            })
        } else {
            self.expression_inner(expression_id, bottom_assertion)
        };
        self.expression_depth -= 1;
        result
    }

    /// Lower the operands a plugin planned for the markers in the compiled body `call` inlines, and
    /// publish them under the callee's names for its reified type parameters.
    fn lower_reified_plugin_markers(
        &mut self,
        expression_id: FirExprId,
        call: ExprId,
    ) -> Result<(), FirLoweringFailure> {
        let body = self.body;
        let planned = body.reified_plugin_markers(expression_id);
        if planned.is_empty() {
            return Ok(());
        }
        // A callee whose body this file holds names its parameters here; a dependency's are named
        // where the backend binds the call's type arguments to the declaration's metadata.
        let names = self
            .ir
            .compiled_inline_call(call)
            .and_then(|function| self.ir.signatures.get(&function))
            .map(|signature| {
                signature
                    .type_params
                    .iter()
                    .map(|formal| formal.name.clone())
                    .collect::<Vec<_>>()
            });
        let mut lowered = Vec::with_capacity(planned.len());
        for marker in planned {
            let parameter = names
                .as_ref()
                .and_then(|names| names.get(marker.type_parameter))
                .cloned()
                .unwrap_or_default();
            lowered.push(crate::ir::IrReifiedPluginMarker {
                type_parameter: marker.type_parameter,
                argument: marker.argument,
                parameter,
                stubs: marker.stubs,
                operand: self.lower_expression(marker.operand, None)?,
            });
        }
        self.ir.reified_plugin_markers.insert(call, lowered);
        super::reified_marker_placeholders::replace(self.ir, call);
        Ok(())
    }

    fn expression_inner(
        &mut self,
        expression_id: FirExprId,
        bottom_assertion: Option<BottomAssertionCoercion>,
    ) -> Result<ExprId, FirLoweringFailure> {
        match self.expression_state(expression_id) {
            Some(LoweringState::Lowered(expression)) => return Ok(expression),
            Some(LoweringState::Computing) => {
                return Err(FirLoweringFailure::RecursiveExpression(expression_id));
            }
            Some(LoweringState::Uncomputed) => {}
            None => return Err(FirLoweringFailure::MissingExpression(expression_id)),
        }
        self.set_expression_state(expression_id, LoweringState::Computing);
        let expression = self
            .body
            .expr(expression_id)
            .ok_or(FirLoweringFailure::MissingExpression(expression_id))?;
        if let FirExprKind::ValueRead(value) = expression.kind {
            if let Some(&folded) = self.folded_constant_temporaries.get(&value) {
                self.set_expression_state(expression_id, LoweringState::Lowered(folded));
                return Ok(folded);
            }
        }
        let origin = expression.origin;
        let first_generated = self.ir.exprs.len();
        // kotlinc folds an intrinsic-const operation over constants before any other lowering, so
        // the whole operation becomes its value.
        let folded = self.constants.fold(self.body, expression_id);
        // Preserve the selected inline call's origin even when the operation folds to a literal.
        let ends_inlined_call = match &expression.kind {
            FirExprKind::ImplicitConversion { conversion, .. } => {
                self.body.is_inlined_call_conversion(conversion.origin)
            }
            FirExprKind::Range {
                ends_inlined_call, ..
            } => *ends_inlined_call,
            _ => false,
        };
        // kotlinc then flattens nested concatenations into one, merging each run of constant
        // arguments into one `String` constant.
        let concatenation = folded
            .is_none()
            .then(|| super::string_concatenation::flattened_concatenation(self.body, expression_id))
            .flatten();
        let builtin_call = (folded.is_none() && concatenation.is_none())
            .then(|| super::builtin_calls::builtin_call(self.body, expression))
            .flatten();
        let mut immediate_splice = false;
        let lowered = match &expression.kind {
            _ if concatenation.is_some() => {
                let parts = concatenation.expect("guarded by the arm");
                let runs = self.constants.template_runs(self.body, &parts);
                let form = self.concatenation_form(expression_id, &runs, origin)?;
                let parts = runs
                    .iter()
                    .map(|run| match run {
                        super::constant_evaluation::TemplateRun::Constant { value, source } => {
                            let text = lower_constant(value, Ty::String, origin)?;
                            let lowered = self.ir.add_expr(IrExpr::Const(text));
                            // The folded literal is marked where its first constant was written.
                            // A later constant absorbed into the same run does not open a line.
                            let debug = self.body.expression_debug_lines(*source);
                            if debug.positionless {
                                self.ir.mark_positionless(lowered);
                            }
                            if debug.source != 0 {
                                self.ir.set_source_line(lowered, debug.source);
                            }
                            if debug.end != 0 {
                                self.ir.set_end_line(lowered, debug.end);
                            }
                            Ok(lowered)
                        }
                        super::constant_evaluation::TemplateRun::Part(part) => {
                            let lowered =
                                self.expression_with_conversion(part.value, part.conversion)?;
                            // A direct part can still be a checked conversion wrapper. Coroutine
                            // hoisting snapshots every effectful part before a later suspension and
                            // consumes this producer-owned type rather than rediscovering it.
                            let ty = self.converted_type(part.value, part.conversion)?;
                            self.ir.set_logical_type(lowered, ty);
                            Ok(lowered)
                        }
                    })
                    .collect::<Result<Vec<_>, FirLoweringFailure>>()?;
                // Like a call's operands, a concatenation's parts stay direct when one of them
                // suspends: kotlinc builds the `StringBuilder` and appends the earlier parts first,
                // and the coroutine transformer saves the builder across the suspension.
                self.ir.add_expr(IrExpr::StringConcat(parts, form))
            }
            _ if folded.is_some() => {
                let folded = folded.expect("guarded by the arm");
                let constant = lower_constant(&folded.value, expression.ty.get(), origin)?;
                self.ir.add_expr(IrExpr::Const(constant))
            }
            FirExprKind::Constant(constant) => {
                let constant = lower_constant(constant, expression.ty.get(), origin)?;
                self.ir.add_expr(IrExpr::Const(constant))
            }
            FirExprKind::ForwardedSuperArgument { slot } => self
                .ir
                .add_expr(IrExpr::ForwardedSuperArgument { slot: *slot }),
            FirExprKind::ArrayLiteral {
                array_type,
                elements,
                ..
            } => self.array_literal(*array_type, elements)?,
            FirExprKind::ArrayConstruction {
                array_type,
                element_type,
                size,
                size_conversion,
                initializer,
            } => self.array_construction(
                *array_type,
                *element_type,
                *size,
                *size_conversion,
                *initializer,
            )?,
            FirExprKind::ImplicitReceiver { current, depth } => {
                let slot = self
                    .implicit_receiver_slot(*current, *depth)
                    .ok_or(FirLoweringFailure::MissingImplicitReceiver { origin })?;
                let read = self.ir.add_expr(IrExpr::GetValue(slot));
                self.ir
                    .binding_read_stability
                    .insert(read, crate::ir::IrBindingStability::Stable);
                read
            }
            FirExprKind::EnclosingReceiver { path } => self.enclosing_receiver(path, origin)?,
            FirExprKind::CapturedImplicitReceiver {
                enclosing_depth,
                current,
                depth,
                path,
            } => {
                let slot = self
                    .implicit_receiver_capture_slot(*enclosing_depth, *current, *depth, path)
                    .ok_or(FirLoweringFailure::MissingImplicitReceiver { origin })?;
                let read = self.ir.add_expr(IrExpr::GetValue(slot));
                self.ir
                    .binding_read_stability
                    .insert(read, crate::ir::IrBindingStability::Stable);
                read
            }
            FirExprKind::SingletonValue { classifier } => self.checked_singleton(*classifier),
            FirExprKind::EnumEntry {
                classifier,
                ordinal: _,
                name,
                self_receiver,
            } => {
                let receiver = self_receiver
                    .map(|receiver| self.expression(receiver))
                    .transpose()?;
                self.ir.add_expr(IrExpr::EnumEntry {
                    classifier: *classifier,
                    name: name.clone(),
                    self_receiver: receiver,
                })
            }
            FirExprKind::ClassifierPropertyRead { owner, property } => match property {
                crate::fir::FirClassifierProperty::EnumEntries => {
                    self.ir.add_expr(IrExpr::EnumEntries { classifier: *owner })
                }
            },
            FirExprKind::ValueRead(value) => {
                if let Some(element) = self.shared_local_type(*value) {
                    self.shared_cell_read(self.value_slot(*value), element)
                } else {
                    let read = self.ir.add_expr(IrExpr::GetValue(self.value_slot(*value)));
                    if let Some(stability) = self.binding_stability.get(value).copied() {
                        self.ir.binding_read_stability.insert(read, stability);
                    }
                    self.record_crossinline_read(read, self.crossinline_parameter_slot(*value));
                    if self.body.is_smart_cast_read(expression_id) {
                        self.ir.smart_cast_reads.insert(read);
                    }
                    read
                }
            }
            FirExprKind::LateinitRead { value, name } => {
                let operand = self.expression(*value)?;
                self.ir.add_expr(IrExpr::LateinitCheck {
                    operand,
                    name: name.to_string(),
                })
            }
            FirExprKind::ValueWrite {
                target,
                value,
                conversion,
            } => {
                let value = self.expression_with_conversion(*value, *conversion)?;
                if let Some(element) = self.shared_local_type(*target) {
                    self.shared_cell_write(self.value_slot(*target), element, value)
                } else {
                    self.ir.add_expr(IrExpr::SetValue {
                        var: self.value_slot(*target),
                        value,
                    })
                }
            }
            FirExprKind::PropertyRead {
                target,
                dispatch_receiver,
                extension_receiver,
                context_arguments,
                substitutions,
                delegated_forwarder,
            } => {
                let source_line = self.body.expression_debug_lines(expression_id).source;
                let lowered = self.checked_property_read(
                    target,
                    super::checked::CheckedPropertyReceivers {
                        dispatch_receiver: *dispatch_receiver,
                        extension_receiver: *extension_receiver,
                        context_arguments,
                    },
                    substitutions,
                    *delegated_forwarder,
                )?;
                let declared = if let Some(forwarder_id) = *delegated_forwarder {
                    self.index
                        .delegated_property(forwarder_id)
                        .map(|property| property.ty.get())
                } else {
                    match target {
                        crate::fir::FirPropertyTarget::Module { property, .. } => self
                            .index
                            .property_declaration(super::expect_realization::realized_property(
                                self.index, *property,
                            ))
                            .and_then(|declaration| self.index.signature(declaration))
                            .map(|signature| signature.result.get()),
                        crate::fir::FirPropertyTarget::External { result, .. } => {
                            Some(result.get())
                        }
                    }
                };
                self.declaration_result(lowered, declared, expression.ty.get(), source_line)
            }
            FirExprKind::PropertyWrite {
                target,
                dispatch_receiver,
                extension_receiver,
                context_arguments,
                value,
                conversion,
                substitutions,
                delegated_forwarder,
            } => self.checked_property_write(
                target,
                super::checked::CheckedPropertyReceivers {
                    dispatch_receiver: *dispatch_receiver,
                    extension_receiver: *extension_receiver,
                    context_arguments,
                },
                *value,
                *conversion,
                substitutions,
                *delegated_forwarder,
            )?,
            FirExprKind::LateinitFieldRead {
                target,
                dispatch_receiver,
            } => {
                let (dispatch_receiver, _) =
                    self.module_property_receiver(*target, *dispatch_receiver)?;
                self.ir.add_expr(IrExpr::Checked(Box::new(
                    crate::ir::IrCheckedOperation::LateinitFieldRead {
                        target: *target,
                        dispatch_receiver,
                    },
                )))
            }
            FirExprKind::BackingFieldRead {
                target,
                dispatch_receiver,
            } => {
                let (dispatch_receiver, _) =
                    self.module_property_receiver(*target, *dispatch_receiver)?;
                self.ir.add_expr(IrExpr::Checked(Box::new(
                    crate::ir::IrCheckedOperation::BackingFieldRead {
                        target: *target,
                        dispatch_receiver,
                    },
                )))
            }
            FirExprKind::BackingFieldWrite {
                target,
                dispatch_receiver,
                value,
                conversion,
            } => {
                let (dispatch_receiver, _) =
                    self.module_property_receiver(*target, *dispatch_receiver)?;
                let value = self.expression_with_conversion(*value, *conversion)?;
                self.ir.add_expr(IrExpr::Checked(Box::new(
                    crate::ir::IrCheckedOperation::BackingFieldWrite {
                        target: *target,
                        dispatch_receiver,
                        value,
                    },
                )))
            }
            FirExprKind::PluginExpression {
                plugin,
                operation,
                data,
                types,
                operands,
            } => {
                let operands = operands
                    .iter()
                    .map(|operand| {
                        self.expression_with_conversion(operand.value, operand.conversion)
                    })
                    .collect::<Result<Vec<_>, FirLoweringFailure>>()?;
                self.ir.add_expr(IrExpr::PluginPlaceholder {
                    plugin,
                    kind: operation,
                    exprs: operands,
                    data: data.to_vec(),
                    types: types.iter().map(|ty| ty.get()).collect(),
                })
            }
            FirExprKind::Call(call) => {
                let source_line = self.body.expression_debug_lines(expression_id).source;
                let lowered = self.checked_call(call, source_line)?;
                self.lower_reified_plugin_markers(expression_id, lowered)?;
                // The checker's `EnhancedNullability` rides on the call's node, as kotlinc keeps it
                // on the value's type.
                if self.body.is_enhanced_result(expression_id) {
                    self.ir.mark_enhanced_value(lowered);
                }
                let declared_result = if let Some(forwarder_id) = call.delegated_forwarder {
                    self.index
                        .delegated_function(forwarder_id)
                        .map(|function| function.call.result.get())
                } else {
                    match call.target {
                        crate::fir::FirCallTarget::Module(target) => self
                            .index
                            .callable(super::expect_realization::realized_callable(
                                self.index, target,
                            ))
                            .and_then(|callable| self.index.signature(callable.declaration))
                            .map(|signature| signature.result.get()),
                        // Only a declaration that returns a bare type parameter hands the call an
                        // erased reference to read at the substituted type. An expanded inline body
                        // leaves its result at the call-site type: no erased slot remains.
                        crate::fir::FirCallTarget::External {
                            result,
                            declared_result,
                            inline,
                            ..
                        } => Some(
                            declared_result
                                .filter(|declared| {
                                    !inline.can_inline() && declared.get().non_null().is_ty_param()
                                })
                                .unwrap_or(result)
                                .get(),
                        ),
                        crate::fir::FirCallTarget::Intrinsic { result, .. }
                        | crate::fir::FirCallTarget::Classifier { result, .. } => {
                            Some(result.get())
                        }
                        // The PHYSICAL result is what the emitted call leaves on the stack; a generic
                        // supertype declaration returns its erasure, so the coercion to the logical
                        // result has to be an explicit IR node.
                        crate::fir::FirCallTarget::Super {
                            ref physical_result,
                            ..
                        } => Some(physical_result.get()),
                    }
                };
                let result = self.declaration_result(
                    lowered,
                    declared_result,
                    expression.ty.get(),
                    source_line,
                );
                self.record_intersection_read(result, call, expression.ty.get());
                result
            }
            FirExprKind::ConstructorCall(call) => {
                self.checked_constructor_call(call, expression.ty.get())?
            }
            FirExprKind::AnonymousObject(object) => self.anonymous_object(object)?,
            FirExprKind::ComparisonCall { operation, call } => {
                let direct_relational = matches!(
                    call.target,
                    crate::fir::FirCallTarget::Intrinsic {
                        operation: crate::fir::FirIntrinsic::PrimitiveCompare {
                            direct_relational: true,
                            ..
                        },
                        ..
                    }
                );
                let call = self
                    .checked_call(call, self.body.expression_debug_lines(expression_id).source)?;
                // `ComparisonCall` is the checker's selected `compareTo` convention call. Its
                // result is the `Int` that the relational operator compares with zero; the outer
                // FIR expression records only the final Boolean, so keep the nested operand's
                // checked type explicitly too.
                self.ir.set_logical_type(call, Ty::Int);
                if let IrExpr::Call {
                    callee: call_callee,
                    ..
                } = &mut self.ir.exprs[call as usize]
                {
                    match &mut **call_callee {
                        Callee::Intrinsic {
                            operation:
                                IrIntrinsic::PrimitiveCompare {
                                    relational_operator,
                                    ..
                                },
                            ..
                        } => *relational_operator = direct_relational,
                        Callee::External { operator, .. } => {
                            *operator = Some(crate::ir::IrCallOperator::Relational);
                        }
                        _ => {}
                    }
                }
                let zero = self.ir.add_expr(IrExpr::Const(IrConst::Int(0)));
                self.ir.add_expr(IrExpr::primitive_bin_op(
                    lower_binary_operation(*operation),
                    call,
                    zero,
                ))
            }
            FirExprKind::ContainmentCall { call, negated } => {
                let call = self
                    .checked_call(call, self.body.expression_debug_lines(expression_id).source)?;
                // The selected `contains` convention call is the Boolean operand of a synthesized
                // negation for `!in`. The outer FIR expression records the negation's type, not
                // this nested call's, so preserve the checker-owned result before building it.
                self.ir.set_logical_type(call, Ty::Boolean);
                // kotlinc's `RangeContainsLowering` folds only the `contains` call an `in` wrote,
                // never an explicit call of the same declaration.
                if let IrExpr::Call { callee, .. } = &mut self.ir.exprs[call as usize] {
                    if let Callee::External { operator, .. } = &mut **callee {
                        *operator = Some(crate::ir::IrCallOperator::In);
                    }
                }
                if *negated {
                    self.ir.add_negation(call)
                } else {
                    call
                }
            }
            FirExprKind::ClassLiteral { classifier, value } => {
                self.checked_class_literal(*classifier, *value)?
            }
            FirExprKind::CallableReference {
                target,
                function_type,
                reflective,
                binding,
                dispatch_receiver,
                extension_receiver,
                context_arguments,
                substitutions,
                adaptation,
                reflection_owner,
            } => self.checked_callable_reference(super::checked::CheckedCallableReference {
                target: target.clone(),
                binding: *binding,
                dispatch_receiver: *dispatch_receiver,
                extension_receiver: *extension_receiver,
                context_arguments,
                substitutions,
                adaptation: adaptation.as_deref(),
                reference_ty: function_type.get(),
                reflective: *reflective,
                reflection_owner: *reflection_owner,
            })?,
            FirExprKind::LocalCallableReference {
                target,
                function_type,
                reflective: _,
                extension_receiver,
                context_arguments,
                adaptation,
                type_arguments,
            } => self.checked_local_callable_reference(
                target.clone(),
                super::local_callables::LocalReferenceBindings {
                    extension_receiver: *extension_receiver,
                    context_arguments,
                    type_arguments,
                },
                adaptation.as_deref(),
                function_type.get(),
            )?,
            FirExprKind::LocalPropertyReference {
                name,
                property_type,
                declaration,
                mutable,
                ordinal,
            } => {
                let reference = self.local_property_reference(
                    *declaration,
                    (name, property_type.get()),
                    (*mutable, *ordinal),
                )?;
                self.ir.add_expr(IrExpr::LocalPropertyReference(reference))
            }
            FirExprKind::LocalDelegateAccess {
                plan,
                delegate,
                dispatch_receiver,
                value,
            } => {
                let plan = self.ir.local_delegate_plan_ids.get(plan).copied().ok_or(
                    FirLoweringFailure::InvalidLocalDelegatePlan(self.body.owner()),
                )?;
                let delegate = self.expression(*delegate)?;
                let dispatch_receiver = self.receiver(*dispatch_receiver)?;
                let value = value.map(|value| self.expression(value)).transpose()?;
                self.ir.add_expr(IrExpr::LocalDelegateAccess(
                    crate::ir::IrLocalDelegateAccess {
                        plan,
                        delegate,
                        dispatch_receiver,
                        value,
                    },
                ))
            }
            FirExprKind::PropertyReference {
                target,
                function_type,
                reflective,
                binding,
                dispatch_receiver,
                extension_receiver,
                context_arguments,
                mutable,
                substitutions,
                adaptation,
            } => self.checked_property_reference(
                super::property_references::CheckedPropertyReference {
                    target,
                    binding: *binding,
                    mutable: *mutable,
                    substitutions,
                    adaptation: adaptation.as_deref(),
                    reference_ty: function_type.get(),
                    origin,
                },
                super::checked::CheckedPropertyReceivers {
                    dispatch_receiver: *dispatch_receiver,
                    extension_receiver: *extension_receiver,
                    context_arguments,
                },
                *reflective,
            )?,
            FirExprKind::TypeOperation {
                operation: crate::fir::FirTypeOperation::NotNullAssertion,
                operand,
                target,
            } => {
                // A `!!` that is itself a bottom-typed expression adopts the non-null expected
                // type its enclosing coercion carries.
                let effective_target = bottom_assertion
                    .map(BottomAssertionCoercion::target)
                    .filter(|_| expression.ty.get() == Ty::Nothing)
                    .unwrap_or(target.get());
                self.not_null_assertion_expression(*operand, effective_target, origin)?
            }
            FirExprKind::TypeOperation {
                operation,
                operand,
                target,
            } => self.type_operation_expression(expression, *operation, *operand, target.get())?,
            FirExprKind::ImplicitConversion { value, conversion } => {
                self.expression_with_conversion(*value, Some(*conversion))?
            }
            FirExprKind::Unary { operation, operand } => {
                let operand = self.expression(*operand)?;
                self.lower_unary_op(*operation, operand, expression.ty.get())
            }
            FirExprKind::Equality {
                operation,
                mode,
                lhs,
                rhs,
            } => {
                let lhs = self.expression(*lhs)?;
                let rhs = self.expression(*rhs)?;
                self.ir.add_expr(IrExpr::Equality {
                    op: lower_binary_operation(*operation),
                    mode: *mode,
                    lhs,
                    rhs,
                })
            }
            FirExprKind::Binary {
                operation,
                lhs,
                rhs,
                zero_divisor,
                source_operator,
            } => {
                let lhs = self.expression(*lhs)?;
                match operation {
                    FirBinaryOperation::BooleanAnd => {
                        let rhs = self.expression(*rhs)?;
                        self.short_circuit_and(lhs, rhs)
                    }
                    FirBinaryOperation::BooleanOr => {
                        let rhs = self.expression(*rhs)?;
                        self.short_circuit_or(lhs, rhs)
                    }
                    FirBinaryOperation::Add
                    | FirBinaryOperation::Subtract
                    | FirBinaryOperation::Multiply
                    | FirBinaryOperation::Divide
                    | FirBinaryOperation::Remainder
                    | FirBinaryOperation::Equal
                    | FirBinaryOperation::NotEqual
                    | FirBinaryOperation::Less
                    | FirBinaryOperation::LessOrEqual
                    | FirBinaryOperation::Greater
                    | FirBinaryOperation::GreaterOrEqual
                    | FirBinaryOperation::ReferentialEqual
                    | FirBinaryOperation::ReferentialNotEqual
                    | FirBinaryOperation::BitwiseAnd
                    | FirBinaryOperation::BitwiseOr
                    | FirBinaryOperation::BitwiseXor
                    | FirBinaryOperation::ShiftLeft
                    | FirBinaryOperation::ShiftRight
                    | FirBinaryOperation::UnsignedShiftRight => {
                        let rhs = self.expression(*rhs)?;
                        self.lower_binary_op(
                            *operation,
                            lhs,
                            rhs,
                            expression.ty.get(),
                            *zero_divisor,
                            *source_operator,
                        )
                    }
                }
            }
            FirExprKind::NullablePrimitiveComparison {
                operation,
                nullable,
                primitive,
                primitive_ty,
                nullable_first,
            } if super::floating_equality::is_floating(primitive_ty.get()) => self
                .nullable_primitive_floating_equality(
                    expression_id,
                    *operation,
                    *nullable,
                    *primitive,
                    primitive_ty.get(),
                    *nullable_first,
                )?,
            FirExprKind::NullableNumericComparison {
                operation,
                lhs,
                rhs,
                lhs_primitive,
                rhs_primitive,
                comparison,
            } if super::floating_equality::is_floating(comparison.get()) => self
                .nullable_numeric_floating_equality(
                    expression_id,
                    *operation,
                    (*lhs, lhs_primitive.get()),
                    (*rhs, rhs_primitive.get()),
                    comparison.get(),
                )?,
            FirExprKind::NullableNumericComparison {
                operation,
                lhs,
                rhs,
                lhs_primitive,
                rhs_primitive,
                comparison,
            } if lhs_primitive.get() == rhs_primitive.get() => {
                let operand = lhs_primitive.get();
                let promoted = (comparison.get() != operand).then_some(comparison.get());
                self.lower_promoted_structural_equality(
                    *operation,
                    operand,
                    promoted,
                    [(*lhs, true), (*rhs, true)],
                )?
            }
            FirExprKind::NullablePrimitiveComparison {
                operation,
                nullable,
                primitive,
                primitive_ty,
                nullable_first,
            } => {
                // Structural equality in source order, as kotlinc's `EQEQ` keeps it. How a primitive
                // meets its nullable box is the target's representation choice. kotlinc compares a
                // `Byte`/`Short` pair at the promoted `Int`, converting the nullable operand with a
                // safe call (`e?.toInt()`).
                let operand = primitive_ty.get();
                let promoted =
                    Ty::promote(operand, operand).filter(|promoted| *promoted != operand);
                let sides = if *nullable_first {
                    [(*nullable, true), (*primitive, false)]
                } else {
                    [(*primitive, false), (*nullable, true)]
                };
                self.lower_promoted_structural_equality(*operation, operand, promoted, sides)?
            }
            FirExprKind::NullableNumericComparison {
                operation,
                lhs,
                rhs,
                lhs_primitive,
                rhs_primitive,
                comparison,
            } => {
                let lhs_value = self.expression(*lhs)?;
                let rhs_value = self.expression(*rhs)?;
                let lhs_temporary = self.allocate_temporary();
                let rhs_temporary = self.allocate_temporary();
                let lhs_ty = self
                    .body
                    .expr(*lhs)
                    .ok_or(FirLoweringFailure::MissingExpression(*lhs))?
                    .ty
                    .get();
                let rhs_ty = self
                    .body
                    .expr(*rhs)
                    .ok_or(FirLoweringFailure::MissingExpression(*rhs))?
                    .ty
                    .get();
                let lhs_variable = self.ir.add_expr(IrExpr::Variable {
                    index: lhs_temporary,
                    ty: lhs_ty,
                    init: Some(lhs_value),
                    named: false,
                });
                let rhs_variable = self.ir.add_expr(IrExpr::Variable {
                    index: rhs_temporary,
                    ty: rhs_ty,
                    init: Some(rhs_value),
                    named: false,
                });
                let null_test = |lowering: &mut Self, temporary| {
                    let value = lowering.ir.add_expr(IrExpr::GetValue(temporary));
                    let null = lowering.ir.add_expr(IrExpr::Const(IrConst::Null));
                    lowering
                        .ir
                        .add_expr(IrExpr::primitive_bin_op(IrBinOp::RefEq, value, null))
                };
                let converted = |lowering: &mut Self, temporary, primitive: ResolvedTy| {
                    let value = lowering.ir.add_expr(IrExpr::GetValue(temporary));
                    let unboxed = lowering.ir.add_expr(IrExpr::type_op(
                        IrTypeOp::ImplicitCoercion,
                        value,
                        primitive.get(),
                    ));
                    if primitive == *comparison {
                        unboxed
                    } else {
                        lowering.ir.add_expr(IrExpr::type_op(
                            IrTypeOp::ImplicitCoercion,
                            unboxed,
                            comparison.get(),
                        ))
                    }
                };
                let lhs_present = converted(self, lhs_temporary, *lhs_primitive);
                let rhs_present = converted(self, rhs_temporary, *rhs_primitive);
                let present_comparison = self.ir.add_expr(IrExpr::primitive_bin_op(
                    lower_binary_operation(*operation),
                    lhs_present,
                    rhs_present,
                ));
                let rhs_is_null = null_test(self, rhs_temporary);
                let rhs_null_result = self.ir.add_expr(IrExpr::Const(IrConst::Boolean(
                    *operation == FirBinaryOperation::NotEqual,
                )));
                let lhs_present_result = self.ir.add_expr(IrExpr::When {
                    branches: vec![
                        (Some(rhs_is_null), rhs_null_result),
                        (None, present_comparison),
                    ],
                    origin: crate::ir::IrWhenOrigin::Synthesized,
                });
                self.ir.set_logical_type(lhs_present_result, Ty::Boolean);
                let lhs_is_null = null_test(self, lhs_temporary);
                let rhs_null_comparison = null_test(self, rhs_temporary);
                let lhs_null_result = if *operation == FirBinaryOperation::Equal {
                    rhs_null_comparison
                } else {
                    self.ir.add_negation(rhs_null_comparison)
                };
                let result = self.ir.add_expr(IrExpr::When {
                    branches: vec![
                        (Some(lhs_is_null), lhs_null_result),
                        (None, lhs_present_result),
                    ],
                    origin: crate::ir::IrWhenOrigin::Synthesized,
                });
                self.ir.set_logical_type(result, Ty::Boolean);
                self.ir.add_expr(IrExpr::Block {
                    stmts: vec![lhs_variable, rhs_variable],
                    value: Some(result),
                })
            }
            FirExprKind::Range {
                operation,
                start,
                start_type,
                end,
                end_type,
                declaration,
                ends_inlined_call,
            } => {
                let start = self.expression(*start)?;
                let end = self.expression(*end)?;
                if let Some(expanded) = self.library_range_expansion(
                    (*ends_inlined_call, *declaration),
                    [start, end],
                    [start_type.get(), end_type.get()],
                    expression.ty.get(),
                )? {
                    expanded
                } else {
                    let construction = self.ir.add_expr(IrExpr::Checked(Box::new(
                        crate::ir::IrCheckedOperation::RangeConstruction {
                            operation: *operation,
                            start,
                            start_type: start_type.get(),
                            end,
                            end_type: end_type.get(),
                            result: expression.ty.get(),
                            declaration: *declaration,
                        },
                    )));
                    // The selected `rangeTo` is an inline declaration (`UInt.rangeTo`) the
                    // target realizes in place, with the operands as the body reads them.
                    if *ends_inlined_call {
                        self.ir.external_inline_expansions.insert(construction);
                    }
                    construction
                }
            }
            FirExprKind::StringTemplate(_) => {
                unreachable!("a string template folds to a constant or is a concatenation")
            }
            FirExprKind::AnnotationArray(values) => {
                let elements = values
                    .iter()
                    .copied()
                    .map(|value| self.expression(value))
                    .collect::<Result<Vec<_>, _>>()?;
                self.ir.add_expr(IrExpr::Vararg {
                    array_type: expression.ty.get(),
                    spreads: vec![false; elements.len()],
                    elements,
                    spreads_read_when_filled: Default::default(),
                })
            }
            FirExprKind::FunctionInvoke {
                callee,
                context_arguments,
                arguments,
                parameter_types,
                result,
                suspend,
                owner,
            } => {
                // `receiver.(callable)(arguments)` invokes the extension function value with the
                // receiver as its leading operand, as kotlinc does; the bound wrapper exists only
                // where the binding itself is a value.
                let binding = match self.body.expr(*callee).map(|callee| &callee.kind) {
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
                    .map(|receiver| {
                        self.expression_with_conversion(receiver.value, receiver.conversion)
                    })
                    .collect::<Result<Vec<_>, _>>()?;
                values.extend(self.call_argument_values(arguments)?);
                let mut parameters = parameter_types
                    .iter()
                    .map(|parameter| parameter.get())
                    .collect::<Vec<_>>();
                if let (Some(receiver), Some((_, _, target, position))) = (bound_receiver, &binding)
                {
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
                let direct_lambda =
                    super::shared_cells::direct_inlined_lambda_of(self.body, expression_id);
                immediate_splice = super::inlining::splice_immediate_lambda(
                    self,
                    invoke,
                    origin,
                    direct_lambda.is_some(),
                )?;
                invoke
            }
            FirExprKind::ExtensionFunctionBinding {
                receiver,
                callable,
                target_parameters,
                receiver_parameter,
                target_result,
                suspend,
            } => self.checked_extension_function_binding(
                *receiver,
                *callable,
                target_parameters,
                *receiver_parameter,
                *target_result,
                *suspend,
            )?,
            FirExprKind::FunctionInvokeReference {
                callee,
                target_parameters,
                target_result,
                target_suspend,
                reference_parameters,
                reference_result,
                suspend,
                reflective,
            } => {
                let lowered = self.checked_function_invoke_reference(
                    super::function_references::CheckedFunctionInvokeReference {
                        callee: *callee,
                        target_parameters,
                        target_result: *target_result,
                        target_suspend: *target_suspend,
                        reference_parameters,
                        reference_result: *reference_result,
                        suspend: *suspend,
                        reflective: *reflective,
                    },
                )?;
                if *reflective {
                    // The carrier class takes the source reference's name. The forwarding adapter
                    // belongs to this reference node; realization replaces that node.
                    self.record_generated_class_provenance(expression_id, lowered as usize);
                }
                lowered
            }
            FirExprKind::SafeCall { receiver, selector } => {
                self.safe_call_expression(expression_id, receiver, *selector, expression.ty.get())?
            }
            FirExprKind::Elvis { lhs, rhs } => {
                let discarded = self.discarded_expression == Some(expression_id);
                // Set only while this elvis is the next link of an enclosing chain.
                let chain_link = self.elvis_chain_start.take();
                let chain_start = chain_link.map(|link| link.start);
                let lhs_expression = *lhs;
                let first_link_node = self.ir.exprs.len();
                let lhs_value = self.expression(*lhs)?;
                let lhs_is_safe_call = matches!(
                    self.ir.expr(lhs_value),
                    IrExpr::Block { value: Some(guard), .. } if self.ir.null_guards.contains(guard)
                );
                let inlined = lhs_is_safe_call
                    && match chain_link {
                        Some(link) => {
                            link.follows_safe_call_head
                                && self.safe_call_selects_non_null_reference(lhs_expression)
                        }
                        None => {
                            !discarded
                                && self.safe_call_selects_non_null_scalar(lhs_expression)
                                && !self.safe_call_selects_inline_call(lhs_value)
                        }
                    };
                if inlined {
                    self.safe_call_inlined_into_chain(
                        (lhs_value, *rhs),
                        chain_link.map_or(0, |link| link.start),
                        expression.ty.get(),
                        bottom_assertion,
                    )?
                } else {
                    let temporary = self.allocate_temporary();
                    let variable = self.ir.add_expr(IrExpr::Variable {
                        index: temporary,
                        ty: self
                            .body
                            .expr(*lhs)
                            .ok_or(FirLoweringFailure::MissingExpression(*lhs))?
                            .ty
                            .get(),
                        init: Some(lhs_value),
                        named: false,
                    });
                    // The temporary is a variable declaration: kotlinc restores its line before
                    // the store, so an inlined call's result adaptation belongs to it, as to a
                    // source initializer.
                    self.ir.mark_early_safe_call_result_adaptation(lhs_value);
                    // fir2ir declares the temporary where the elvis starts: for a later link of a
                    // chain, where the chain starts. Its store marks that line, after a multi-line left
                    // side has marked its own.
                    let start = chain_start
                        .unwrap_or_else(|| self.body.expression_debug_lines(expression_id).start);
                    if start != 0 {
                        self.ir.elvis_temporaries.insert(variable, start);
                        self.ir.set_start_line_if_absent(variable, start);
                        self.ir.set_source_line(variable, start);
                    }
                    let condition_lhs = self.ir.add_expr(IrExpr::GetValue(temporary));
                    let null = self.ir.add_expr(IrExpr::Const(IrConst::Null));
                    let condition = self.ir.add_expr(IrExpr::primitive_bin_op(
                        IrBinOp::Eq,
                        condition_lhs,
                        null,
                    ));
                    let next_link = match self.body.expr(*rhs).map(|rhs| &rhs.kind) {
                        Some(FirExprKind::Elvis { lhs: next, .. }) => Some(*next),
                        _ => None,
                    };
                    let chained = next_link.is_some();
                    if chained && start != 0 {
                        self.elvis_chain_start = Some(ElvisChainLink {
                            start,
                            follows_safe_call_head: chain_link.is_none() && lhs_is_safe_call,
                        });
                    }
                    let elvis_ty = bottom_assertion
                        .filter(|_| expression.ty.get() == Ty::Nothing)
                        .map(BottomAssertionCoercion::target)
                        .unwrap_or_else(|| expression.ty.get());
                    let rhs = self.lower_expression(
                        *rhs,
                        bottom_assertion.map(|c| BottomAssertionCoercion::Direct(c.target())),
                    );
                    self.elvis_chain_start = None;
                    let rhs = rhs?;
                    let rhs = self.coerce_result(rhs, elvis_ty);
                    let lhs = self.ir.add_expr(IrExpr::GetValue(temporary));
                    let lhs = self.coerce_result(lhs, elvis_ty);
                    let result = self.ir.add_expr(IrExpr::When {
                        branches: vec![(Some(condition), rhs), (None, lhs)],
                        origin: crate::ir::IrWhenOrigin::Synthesized,
                    });
                    self.ir.set_logical_type(result, elvis_ty);
                    // The fold's right-side condition marks the elvis's line. Where the right side is
                    // the chain's next link, kotlinc's chain marks that link's operand line there
                    // instead, and the last link marks the line the chain started on.
                    let line = match (next_link, chain_start) {
                        (Some(next), _) => self.body.expression_debug_lines(next).start,
                        (None, Some(chain_start)) => chain_start,
                        (None, None) => self.body.expression_debug_lines(expression_id).source,
                    };
                    self.ir.whens.elvises.insert(result, line);
                    if let Some(chain_start) = chain_start {
                        // fir2ir builds a chain left-nested, `(a ?: b) ?: c`, so every link after the
                        // first is an elvis starting where the chain starts; folding the chain leaves
                        // that link's temporary and null test at that position, in the chain's block.
                        self.ir.whens.elvis_chain_links.insert(result);
                        let position = crate::ir::IrNodePosition {
                            start_line: Some(chain_start),
                            source_line: Some(chain_start),
                            end_line: Some(self.body.expression_debug_lines(expression_id).end)
                                .filter(|&end| end != 0),
                            ..crate::ir::IrNodePosition::default()
                        };
                        self.ir
                            .settle_positions(first_link_node..self.ir.exprs.len(), position);
                    }
                    // An elvis over a safe call is one more guard of that call's chain: its left
                    // value's null check joins the chain's, and every `null` reaches the right side.
                    // In a chain only the head and the safe call right after a safe-call head do
                    // (`a?.f() ?: b?.g() ?: c`, when `g` returns a value that is not nullable); a later
                    // link's left operand is a value the folded chain tests.
                    let over_safe_call = lhs_is_safe_call
                        && match chain_link {
                            None => true,
                            Some(link) => {
                                link.follows_safe_call_head
                                    && self.safe_call_selects_non_null(lhs_expression)
                            }
                        };
                    if over_safe_call {
                        self.ir.null_guards.insert(result);
                        self.ir.elvis_safe_call_guards.insert(result);
                    }
                    self.ir.add_expr(IrExpr::Block {
                        stmts: vec![variable],
                        value: Some(result),
                    })
                }
            }
            FirExprKind::Throw(value) => {
                let operand = self.expression(*value)?;
                self.ir.add_expr(IrExpr::Throw { operand })
            }
            FirExprKind::Jump {
                kind,
                target,
                value,
            } => {
                let value = value.map(|value| self.expression(value)).transpose()?;
                match kind {
                    FirJumpKind::Return { target_depth } => {
                        let returned = self.ir.add_expr(IrExpr::Return(value));
                        self.ir
                            .checked_return_depths
                            .insert(returned, *target_depth);
                        returned
                    }
                    FirJumpKind::Break { target_depth } => self.ir.add_expr(IrExpr::Break {
                        label: Some(self.control_label(*target_depth, *target)?),
                        inline_return: false,
                    }),
                    FirJumpKind::Continue { target_depth } => self.ir.add_expr(IrExpr::Continue {
                        label: Some(self.control_label(*target_depth, *target)?),
                    }),
                }
            }
            FirExprKind::Conditional { .. } => {
                self.conditional_expression(expression_id, expression.ty.get())?
            }
            FirExprKind::Try {
                body,
                catches,
                finally,
            } => {
                let body = self.expression(*body)?;
                let catches = catches
                    .iter()
                    .map(|catch| {
                        let parameter_ty = catch.parameter_ty.get();
                        if parameter_ty.non_null().obj_internal().is_none() {
                            return Err(FirLoweringFailure::InvalidCatchType {
                                origin: catch.origin,
                            });
                        }
                        Ok(IrCatch {
                            var: self.value_slot(catch.parameter),
                            binding: if catch.unused {
                                Some(crate::ir::IrCatchBinding::unused())
                            } else {
                                self.body
                                    .debug_value_name(catch.parameter)
                                    .map(|name| crate::ir::IrCatchBinding::source(name.to_owned()))
                            },
                            ty: parameter_ty,
                            body: self.expression(catch.body)?,
                            line: (catch.debug_line != 0).then_some(catch.debug_line),
                        })
                    })
                    .collect::<Result<Vec<_>, FirLoweringFailure>>()?;
                let finally = finally
                    .map(|finally| self.discarded_expression(finally))
                    .transpose()?;
                self.ir.add_expr(IrExpr::Try {
                    body,
                    catches,
                    finally,
                    result: expression.ty.get(),
                })
            }
            FirExprKind::When {
                subject,
                subject_variable,
                branches,
                deeply_exhaustive,
                subject_failure,
            } => self.when_expression(CheckedWhen {
                origin,
                subject: *subject,
                subject_variable: *subject_variable,
                branches,
                result_ty: expression.ty.get(),
                deeply_exhaustive: *deeply_exhaustive,
                subject_failure: subject_failure.as_ref(),
                lines: self.body.expression_debug_lines(expression_id),
            })?,
            FirExprKind::Block { statements, result } => {
                let trailing_coercion = match bottom_assertion {
                    Some(BottomAssertionCoercion::Boundary(target)) => {
                        Some(BottomAssertionCoercion::Direct(target))
                    }
                    _ => None,
                };
                let (block, unwrapped) =
                    self.block_expression(expression_id, statements, *result, trailing_coercion)?;
                if unwrapped {
                    self.set_expression_state(expression_id, LoweringState::Lowered(block));
                    return Ok(block);
                }
                block
            }
            FirExprKind::CapturedValueRead {
                enclosing_depth,
                source,
            } => self.captured_value(*enclosing_depth, *source)?,
            FirExprKind::ClassStorageRead { owner, field } => {
                let read = self.class_storage_read(*owner, *field)?;
                self.capture_read_at_narrowed_type(read, expression.ty.get())
            }
            FirExprKind::ConstructorCaptureRead {
                owner,
                field,
                shared_cell,
                site,
            } => {
                let holder = self.constructor_capture_parameter(*owner, *field, *site)?;
                if *shared_cell {
                    self.ir.add_expr(IrExpr::RefGet {
                        elem: expression.ty.get(),
                        holder,
                    })
                } else {
                    holder
                }
            }
            FirExprKind::ClassStorageCaptureRead {
                owner,
                field,
                shared_cell,
                enclosing_depth,
            } => {
                let holder = self.class_storage_captured_value(*owner, *field, *enclosing_depth)?;
                if *shared_cell {
                    self.ir.add_expr(IrExpr::RefGet {
                        elem: expression.ty.get(),
                        holder,
                    })
                } else {
                    holder
                }
            }
            FirExprKind::ConstructorContextRead { owner, parameter } => {
                self.constructor_context_parameter(*owner, *parameter)?
            }
            FirExprKind::ClassStorageSharedRead { owner, field } => {
                let holder = self.class_storage_read(*owner, *field)?;
                self.ir.add_expr(IrExpr::RefGet {
                    elem: expression.ty.get(),
                    holder,
                })
            }
            FirExprKind::ClassStorageSharedWrite {
                owner,
                enclosing_depth,
                field,
                element,
                value,
                conversion,
            } => {
                let holder = self.enclosing_class_storage_read(*owner, *enclosing_depth, *field)?;
                let value = self.expression_with_conversion(*value, *conversion)?;
                self.ir.add_expr(IrExpr::RefSet {
                    elem: element.get(),
                    holder,
                    value,
                })
            }
            FirExprKind::ClassStorageCaptureSharedWrite {
                owner,
                field,
                element,
                value,
                conversion,
                enclosing_depth,
            } => {
                let holder = self.class_storage_captured_value(*owner, *field, *enclosing_depth)?;
                let value = self.expression_with_conversion(*value, *conversion)?;
                self.ir.add_expr(IrExpr::RefSet {
                    elem: element.get(),
                    holder,
                    value,
                })
            }
            FirExprKind::ConstructorCaptureSharedWrite {
                owner,
                field,
                element,
                value,
                conversion,
                site,
            } => {
                // `site` says WHICH captured cell — the coordinate this change carries — and
                // `element` says what the cell holds, which the checker settled when it made the
                // node. Neither stands in for the other: recovering the element from the value
                // being written would read the RHS's type where the CELL's is meant, and the two
                // differ the moment a subtype is assigned into it.
                let holder = self.constructor_capture_parameter(*owner, *field, *site)?;
                let value = self.expression_with_conversion(*value, *conversion)?;
                self.ir.add_expr(IrExpr::RefSet {
                    elem: element.get(),
                    holder,
                    value,
                })
            }
            FirExprKind::EnclosingClassStorageRead {
                owner,
                enclosing_depth,
                field,
                shared_cell,
            } => {
                let holder = self.enclosing_class_storage_read(*owner, *enclosing_depth, *field)?;
                if *shared_cell {
                    self.ir.add_expr(IrExpr::RefGet {
                        elem: expression.ty.get(),
                        holder,
                    })
                } else {
                    holder
                }
            }
            FirExprKind::CapturedClassStorageRead {
                owner,
                receiver,
                path,
                field,
                shared_cell,
            } => {
                let holder = self.captured_class_storage_holder(*owner, *receiver, path, *field)?;
                if *shared_cell {
                    self.ir.add_expr(IrExpr::RefGet {
                        elem: expression.ty.get(),
                        holder,
                    })
                } else {
                    holder
                }
            }
            FirExprKind::CapturedClassStorageSharedWrite {
                owner,
                receiver,
                path,
                field,
                element,
                value,
                conversion,
            } => {
                let holder = self.captured_class_storage_holder(*owner, *receiver, path, *field)?;
                let value = self.expression_with_conversion(*value, *conversion)?;
                self.ir.add_expr(IrExpr::RefSet {
                    elem: element.get(),
                    holder,
                    value,
                })
            }
            FirExprKind::CapturedValueWrite {
                enclosing_depth,
                source,
                value,
                conversion,
            } => {
                let value = self.expression_with_conversion(*value, *conversion)?;
                self.captured_value_write(*enclosing_depth, *source, value, origin)?
            }
            FirExprKind::LocalCall {
                target,
                extension_receiver,
                arguments,
                parameter_types,
                type_arguments,
            } => {
                let source_line = self.body.expression_debug_lines(expression_id).source;
                let (call, declared) = self.checked_local_call(
                    target.clone(),
                    *extension_receiver,
                    arguments,
                    parameter_types,
                    type_arguments,
                )?;
                self.declaration_result(call, Some(declared), expression.ty.get(), source_line)
            }
            FirExprKind::Lambda {
                callable,
                type_parameters,
                body,
            } => {
                let suspend = matches!(
                    expression.ty.get().non_null().kind(),
                    crate::types::TyKind::Fun(signature) if signature.suspend
                );
                let unit_method = self.unit_method_lambda.take() == Some(expression_id);
                let direct_inlined = self.direct_inlined_lambdas.contains(&expression_id);
                let lambda =
                    self.checked_lambda(*callable, body, suspend, unit_method, direct_inlined)?;
                self.record_generated_class_provenance(expression_id, lambda as usize);
                // A lambda written in a parameter default is declared by the function that owns
                // the default, though the default fragment itself has no enclosure for the
                // classes it declares.
                if self.enclosure.is_none() && self.in_default_argument {
                    if let Some(owner) = super::default_enclosure(self.expansion_enclosure) {
                        self.ir.callable_reference_enclosures.insert(lambda, owner);
                    }
                }
                // Every lambda keeps its place in the naming walk, whether or not a target writes
                // a class for it: a spliced lambda's inline-depth marker is spelled after it.
                if let IrExpr::Lambda { impl_fn, .. } = self.ir.exprs[lambda as usize] {
                    let provenance = self.generated_class_name_provenance(expression_id);
                    // The checker published the declarations. Lowering does not look them up by name.
                    // Class-strategy `toString()` reads them from the lambda class's metadata,
                    // including a non-suspend lambda. A suspend lambda's class reads the same record.
                    let recorded =
                        super::generics::type_parameters_by_identity(self.index, type_parameters);
                    let closure = self.lambda_closure_type_parameters(body);
                    super::local_callables::record_lambda_provenance(
                        self.ir, impl_fn, provenance, recorded, closure,
                    );
                }
                lambda
            }
        };
        let effective_ty = bottom_assertion
            .filter(|_| expression.ty.get() == Ty::Nothing)
            .map(BottomAssertionCoercion::target)
            .unwrap_or_else(|| expression.ty.get());
        self.ir.set_logical_type(lowered, effective_ty);
        let lowered = crate::ir::complete_bottom_value(self.ir, lowered, effective_ty);
        self.ir.set_logical_type(lowered, effective_ty);
        // A lambda's own provenance went to its node above; the references in its body carry
        // theirs.
        if !matches!(expression.kind, FirExprKind::Lambda { .. }) {
            self.record_callable_reference_provenance(expression_id, first_generated);
        }
        let call_line = self.body.expression_debug_lines(expression_id).source;
        let debug = self.expression_position(expression_id, &expression.kind);
        // The array instructions take the first element's line. The factory call's own line stays
        // on the vararg: the JVM lambda-offset pass still moves a lambda argument onto that call,
        // which ran while the factory was a call. An empty factory (`arrayOf()`) keeps its own
        // position too, and the line says its array is a factory's vararg, which `emptyArray()`'s
        // is not.
        let factory_line = match &expression.kind {
            FirExprKind::ArrayLiteral {
                vararg_factory: true,
                ..
            } if call_line != 0 => Some(call_line),
            _ => None,
        };
        // The builtin call this node realizes, when lowering made a node of its own for it.
        if debug.source != 0 {
            if let Some(call) = builtin_call.filter(|_| lowered as usize >= first_generated) {
                self.ir.builtin_calls.insert(lowered, call);
            }
        }
        if immediate_splice {
            let empty_unit_block = self.ir.is_unit_only_scaffolding(lowered);
            self.ir.clear_position(lowered);
            if empty_unit_block && debug.source != 0 {
                self.ir.set_source_line(lowered, debug.source);
            }
            if debug.end != 0 {
                self.ir.set_end_line(lowered, debug.end);
            }
            self.settle_inline_expansion_positions(first_generated);
        } else {
            self.stamp_expression(debug, lowered, first_generated);
        }
        if let Some(line) = factory_line {
            self.ir.set_factory_line(lowered, line);
        }
        self.record_expression_origins(first_generated, lowered, origin);
        if immediate_splice {
            self.ir.fir_origins.insert(
                lowered,
                crate::ir::IrNodeOrigin::Synthetic {
                    cause: origin,
                    kind: crate::fir::SyntheticOriginKind::DirectInvokeBlock,
                },
            );
        } else if ends_inlined_call {
            self.ir.fir_origins.insert(
                lowered,
                crate::ir::IrNodeOrigin::Synthetic {
                    cause: origin,
                    kind: crate::fir::SyntheticOriginKind::InlinedCall,
                },
            );
        }
        self.set_expression_state(expression_id, LoweringState::Lowered(lowered));
        Ok(lowered)
    }

    /// Attach the naming provenance of a source callable reference to the one reference node its
    /// lowering produced. A reference whose owner has no common-IR class keeps no provenance.
    fn record_callable_reference_provenance(
        &mut self,
        expression_id: crate::fir::FirExprId,
        first_generated: usize,
    ) {
        // A receiver that is itself a reference (`create2(create("D")::test)::test`) is lowered
        // first and already owns its node. This expression owns the reference that is still unnamed.
        let mut references = (first_generated..self.ir.exprs.len()).filter(|&raw| {
            let unnamed = !self
                .ir
                .callable_reference_provenance
                .contains_key(&(raw as u32));
            unnamed
                && (matches!(
                    self.ir.exprs[raw],
                    crate::ir::IrExpr::CallableReference(_)
                ) || matches!(
                    &self.ir.exprs[raw],
                    crate::ir::IrExpr::Checked(checked_op)
                        if matches!(&**checked_op, crate::ir::IrCheckedOperation::PropertyReference { .. })
                ))
        });
        let (Some(reference), None) = (references.next(), references.next()) else {
            return;
        };
        self.record_generated_class_provenance(expression_id, reference);
    }

    /// Attach the naming provenance and enclosure of a node a target may realize as a class of its
    /// own (a callable reference, a suspend lambda) to the IR node `node` lowered from it.
    fn record_generated_class_provenance(
        &mut self,
        expression_id: crate::fir::FirExprId,
        node: usize,
    ) {
        if let Some(enclosure) = self.enclosure {
            self.ir
                .callable_reference_enclosures
                .insert(node as u32, enclosure);
        }
        if let Some(provenance) = self.generated_class_name_provenance(expression_id) {
            self.ir
                .callable_reference_provenance
                .insert(node as u32, provenance);
        }
    }

    /// The naming walk's position for the class the source node `expression_id` compiles to, in
    /// common-IR terms. `None` when the walk gave it none, or its owner has no identity here.
    fn generated_class_name_provenance(
        &self,
        expression_id: crate::fir::FirExprId,
    ) -> Option<crate::ir::IrLocalClassNameProvenance> {
        self.ir_class_name_provenance(self.body.generated_class_provenance(expression_id)?)
    }

    /// Name local or anonymous class `declaration`, realized as `class`, from the provenance this
    /// body settled for it, which replaces the one published with its declaration.
    pub(super) fn settle_class_name(
        &mut self,
        declaration: crate::fir::DeclarationId,
        class: crate::ir::ClassId,
    ) {
        let Some(provenance) = self
            .body
            .settled_class_name(declaration)
            .and_then(|provenance| self.ir_class_name_provenance(provenance))
        else {
            return;
        };
        self.ir
            .local_class_name_provenance
            .insert(class, provenance);
    }

    fn ir_class_name_provenance(
        &self,
        provenance: &crate::fir::FirGeneratedClassProvenance,
    ) -> Option<crate::ir::IrLocalClassNameProvenance> {
        let lexical_owner = match provenance.lexical_owner {
            Some(owner) => match self.ir.checked_classifier_classes.get(&owner) {
                Some(&class) => Some(crate::ir::IrLocalClassOwner::Class(class)),
                None => {
                    let header = self
                        .index
                        .classifier_header(owner)
                        .filter(|_| self.index.local_class_name_provenance(owner).is_none())?;
                    Some(crate::ir::IrLocalClassOwner::External(header.classifier))
                }
            },
            None => None,
        };
        let source = self
            .index
            .declaration_anchor(crate::fir::DeclarationId::from_raw(self.body.owner().raw()))?
            .source;
        let package = self.index.source_package(source)?;
        Some(crate::ir::IrLocalClassNameProvenance {
            source: crate::ir::IrLocalClassNameRoot::Source(crate::ir::IrModuleSource {
                source,
                package,
            }),
            lexical_owner,
            segments: provenance.segments.clone(),
            ordinal: provenance.ordinal,
            parents: provenance.parents.clone(),
        })
    }

    pub(super) fn expression_with_conversion(
        &mut self,
        expression: FirExprId,
        conversion: Option<FirConversion>,
    ) -> Result<ExprId, FirLoweringFailure> {
        let checked = self
            .body
            .expr(expression)
            .ok_or(FirLoweringFailure::MissingExpression(expression))?;
        let source_type = checked.ty.get();
        let origin = checked.origin;
        let value = expression;
        if let Some(FirConversionKind::BottomNotNullAssertion { to }) =
            conversion.map(|conversion| conversion.kind)
        {
            return self.lower_expression(value, Some(BottomAssertionCoercion::Boundary(to.get())));
        }
        if let Some(FirConversionKind::Sam(sam)) = conversion.map(|conversion| conversion.kind) {
            let recorded = self.body.sam_conversion(sam);
            let direct_unit_method = recorded.is_some_and(|conversion| {
                !conversion.suspend
                    && conversion.declared_result.get() == Ty::Unit
                    && self.ir.sam_uses_direct_lambda(conversion)
            });
            let literal = self
                .body
                .expr(value)
                .is_some_and(|operand| matches!(operand.kind, FirExprKind::Lambda { .. }));
            // A direct SAM literal implements the method itself and uses its result convention.
            if direct_unit_method && literal {
                self.unit_method_lambda = Some(value);
            }
        }
        if let Some(folded) = conversion
            .and_then(|conversion| self.constants.fold_conversion(self.body, value, conversion))
        {
            let first_generated = self.ir.exprs.len();
            let constant = lower_constant(&folded.value, folded.ty, origin)?;
            let lowered = self.ir.add_expr(IrExpr::Const(constant));
            self.ir.set_logical_type(lowered, folded.ty);
            let debug = self.body.expression_debug_lines(value);
            if debug.positionless {
                self.ir.mark_positionless(lowered);
            }
            if debug.source != 0 {
                self.ir.set_source_line(lowered, debug.source);
            }
            if debug.end != 0 {
                self.ir.set_end_line(lowered, debug.end);
            }
            self.record_expression_origins(first_generated, lowered, origin);
            return Ok(lowered);
        }
        let expression = if matches!(
            conversion.map(|conversion| conversion.kind),
            Some(FirConversionKind::CoerceToUnit)
        ) {
            self.discarded_expression(value)?
        } else {
            self.expression(value)?
        };
        let first_conversion = self.ir.exprs.len();
        let (converted, generated_class) =
            self.converted_operand(expression, source_type, conversion)?;
        if let Some(class) = generated_class {
            // The checker named the class a function-value conversion compiles to on its value.
            // fir2ir builds the adapter at the converted expression's source position before
            // direct-invoke optimization clears the inner block's offsets.
            if let Some(line) = self.ir.source_line(expression) {
                self.ir
                    .settle_positions_of(first_conversion..self.ir.exprs.len(), expression);
                self.ir.set_source_line(converted, line);
                self.ir.set_source_line(class, line);
            } else {
                let debug = self.body.expression_debug_lines(value);
                let line = (debug.source != 0).then_some(debug.source);
                self.ir.settle_positions(
                    first_conversion..self.ir.exprs.len(),
                    crate::ir::IrNodePosition {
                        start_line: (debug.start != 0).then_some(debug.start),
                        source_line: line,
                        end_line: (debug.end != 0).then_some(debug.end),
                        ..crate::ir::IrNodePosition::default()
                    },
                );
                if let Some(line) = line {
                    self.ir.set_source_line(converted, line);
                    self.ir.set_source_line(class, line);
                }
            }
            self.record_generated_class_provenance(value, class as usize);
        } else {
            // fir2ir builds an implicit conversion at the offsets of the value it converts.
            self.ir
                .settle_positions_of(first_conversion..self.ir.exprs.len(), expression);
        }
        Ok(converted)
    }

    /// Apply a checked conversion to an operand already lowered from a value of `source_type`.
    pub(super) fn lowered_with_conversion(
        &mut self,
        expression: ExprId,
        source_type: crate::types::Ty,
        conversion: Option<FirConversion>,
    ) -> Result<ExprId, FirLoweringFailure> {
        self.converted_operand(expression, source_type, conversion)
            .map(|(converted, _)| converted)
    }

    /// [`Self::lowered_with_conversion`], with the node of the class a function-value conversion
    /// compiles to, which the checker named on the converted value.
    fn converted_operand(
        &mut self,
        expression: ExprId,
        source_type: crate::types::Ty,
        conversion: Option<FirConversion>,
    ) -> Result<(ExprId, Option<ExprId>), FirLoweringFailure> {
        let Some(conversion) = conversion else {
            return Ok((expression, None));
        };
        let conversion_origin = conversion.origin;
        if let FirConversionKind::FunctionValue {
            from,
            to,
            ordinal,
            keeps_null,
        } = conversion.kind
        {
            let converted = self
                .function_value_conversion(from, to, ordinal, keeps_null, expression)
                .ok_or(FirLoweringFailure::UnsupportedConversion {
                    origin: conversion_origin,
                })?;
            return Ok((converted.value, Some(converted.reference)));
        }
        let converted = match conversion.kind {
            FirConversionKind::NumericWidening { to }
            | FirConversionKind::NumericConversion { to }
            | FirConversionKind::NumericClassConversion { to } => {
                self.lower_numeric_conversion(expression, to.get())
            }
            FirConversionKind::NullabilityWidening { .. }
                if source_type == crate::types::Ty::Unit
                    && !matches!(
                        self.ir.expr(expression),
                        IrExpr::GetValue(_)
                            | IrExpr::GetField { .. }
                            | IrExpr::GetStatic(_)
                            | IrExpr::PropertyRead { .. }
                            | IrExpr::UnitInstance
                    ) =>
            {
                // A Unit computation may have no result carrier. Storage reads and the singleton
                // already produce a value, which widens like any other reference.
                self.unit_value_after_effect(expression, false, conversion_origin)
            }
            FirConversionKind::NullabilityWidening { to } => {
                // The reference widened to `P?` keeps a `null` that a read as `P` would reject, so
                // the declaration-result coercion beneath it is no `Number` read.
                if self.ir.declaration_result_coercions.contains(&expression) {
                    if let IrExpr::TypeOp {
                        leaves_number_read, ..
                    } = &mut self.ir.exprs[expression as usize]
                    {
                        *leaves_number_read = true;
                    }
                }
                self.ir.add_expr(IrExpr::type_op(
                    IrTypeOp::ImplicitCoercion,
                    expression,
                    to.get(),
                ))
            }
            // The bound a member was selected through names the call's dispatch class; the value
            // itself is not converted.
            FirConversionKind::BoundView { .. } => expression,
            FirConversionKind::SmartCast {
                to,
                same_erased_upper_bound,
                upcast,
            } => self.ir.add_expr(
                IrExpr::type_op(
                    // A flow-selected view of a reified type parameter is an implicit cast: only
                    // an explicit `as T` carries `reifiedOperationMarker`.
                    if self.is_reified_type_parameter(to.get()) {
                        IrTypeOp::ImplicitCoercion
                    } else {
                        IrTypeOp::smart_cast(to.get())
                    },
                    expression,
                    to.get(),
                )
                .with_same_erased_upper_bound(same_erased_upper_bound)
                .with_upcast(upcast)
                .with_flow_proven(true),
            ),
            FirConversionKind::PlatformNarrowing { narrowing, to } => {
                let check = self
                    .body
                    .platform_narrowing(narrowing)
                    .ok_or(FirLoweringFailure::UnsupportedConversion {
                        origin: conversion_origin,
                    })
                    .map(platform_null_check)?;
                if let crate::ir::NullCheck::Unnamed { site } = check {
                    // A call that composes its arguments returns the callee's erased value, which
                    // kotlinc keeps in the temporary, checks, and casts where it is read back.
                    if let IrExpr::TypeOp {
                        op: IrTypeOp::ImplicitCoercion,
                        arg,
                        ..
                    } = self.ir.expr(expression)
                    {
                        let arg = *arg;
                        if matches!(self.ir.expr(arg), IrExpr::Call { .. }) {
                            let erased = Ty::nullable(Ty::obj("kotlin/Any"));
                            return Ok((
                                self.unnamed_null_check(arg, erased, to.get(), site),
                                None,
                            ));
                        }
                    }
                    return Ok((
                        self.unnamed_null_check(expression, source_type, to.get(), site),
                        None,
                    ));
                }
                // A generic external call can already carry its checked result cast. Kotlin checks
                // the value produced by the call and then casts that checked value; keep the
                // frontend-selected assertion underneath that mechanical carrier conversion.
                let cast_operand = match self.ir.exprs.get(expression as usize) {
                    Some(IrExpr::TypeOp {
                        op: IrTypeOp::Cast,
                        arg,
                        ..
                    }) => Some(*arg),
                    _ => None,
                };
                if let Some(operand) = cast_operand {
                    let cast_target = match self.ir.exprs.get(expression as usize) {
                        Some(IrExpr::TypeOp { type_operand, .. }) => *type_operand,
                        _ => unreachable!("the operand was just matched as a cast"),
                    };
                    let asserted = self.ir.add_expr(IrExpr::NotNullAssert { operand, check });
                    // A smart cast to the platform box of this narrowing's scalar (`Int!` under
                    // a use as `Int`) does not change the value. The check leaves the box, and
                    // the coercion unboxes it. Returning the reference cast would hand the box
                    // to a primitive operator.
                    if platform_box_of_scalar(cast_target, to.get()) {
                        self.ir.add_expr(IrExpr::type_op(
                            IrTypeOp::ImplicitCoercion,
                            asserted,
                            to.get(),
                        ))
                    } else {
                        if let IrExpr::TypeOp { arg, .. } = &mut self.ir.exprs[expression as usize]
                        {
                            *arg = asserted;
                        }
                        expression
                    }
                } else {
                    let asserted = self.ir.add_expr(IrExpr::NotNullAssert {
                        operand: expression,
                        check,
                    });
                    if source_type != to.get() {
                        self.ir.set_logical_type(asserted, source_type.non_null());
                        self.ir.add_expr(IrExpr::type_op(
                            IrTypeOp::ImplicitCoercion,
                            asserted,
                            to.get(),
                        ))
                    } else {
                        // What the check leaves is the value's non-null face, whatever flexible
                        // type the consumer commits it to.
                        self.ir
                            .set_logical_type_if_absent(asserted, source_type.non_null());
                        asserted
                    }
                }
            }
            FirConversionKind::Sam(sam) => {
                let conversion = self
                    .body
                    .sam_conversion(sam)
                    .ok_or(FirLoweringFailure::UnsupportedConversion {
                        origin: conversion.origin,
                    })?
                    .clone();
                let project_adapter = conversion
                    .contravariant_parameters
                    .iter()
                    .any(|parameter| *parameter);
                if !project_adapter {
                    self.fold_sam_converted_reference(&conversion, expression);
                }
                if self.ir.sam_uses_direct_lambda(&conversion)
                    && matches!(
                        self.ir.exprs.get(expression as usize),
                        Some(IrExpr::Lambda { .. })
                    )
                {
                    let class_realization = conversion.intersection_argument
                        || self.ir.sam_projection_is_class(&conversion);
                    let IrExpr::Lambda { impl_fn, sam, .. } =
                        &mut self.ir.exprs[expression as usize]
                    else {
                        unreachable!("the operand was just matched as a lambda");
                    };
                    let target = crate::ir::IrSamTarget {
                        classifier: conversion.classifier,
                        method: conversion.method.into(),
                        method_target: super::sam_conversions::ir_sam_method(
                            conversion.method_target,
                        ),
                        parameters: conversion.parameters.iter().map(|ty| ty.get()).collect(),
                        contravariant_parameters: conversion.contravariant_parameters.to_vec(),
                        result: conversion.result.get(),
                        declared_parameters: conversion
                            .declared_parameters
                            .iter()
                            .map(|ty| ty.get())
                            .collect(),
                        declared_result: conversion.declared_result.get(),
                        interface_parameters: conversion
                            .interface_parameters
                            .iter()
                            .map(|ty| ty.get())
                            .collect(),
                        interface_result: conversion.interface_result.get(),
                        context_count: conversion.context_count,
                        has_receiver: conversion.has_receiver,
                        suspend: conversion.suspend,
                        source_suspend: conversion.source_suspend,
                        requires_object_dispatch: conversion.requires_object_dispatch,
                        class_realization,
                        overridden_results: conversion
                            .overridden_results
                            .iter()
                            .map(|ty| ty.get())
                            .collect(),
                        dispatch_methods: super::sam_conversions::ir_sam_frames(
                            &conversion.dispatch_methods,
                        ),
                        default_methods: super::sam_conversions::ir_sam_frames(
                            &conversion.default_methods,
                        ),
                        function_adapter: false,
                        wraps_function_value: false,
                        // The lambda object is created here. A null check applies to a captured
                        // function value, not to this literal.
                        nullable: false,
                        kotlin_interface: conversion.kotlin_interface,
                        parameter_identities: conversion.parameter_identities.to_vec(),
                        type_parameters: conversion
                            .type_parameters
                            .iter()
                            .map(crate::ir::IrSamTypeParameter::lowered)
                            .collect(),
                        placement: crate::ir::IrSamPlacement::ThisFile,
                    };
                    let (impl_id, result, declared) =
                        (*impl_fn, target.result, target.declared_result);
                    Self::give_lambda_flexible_sam_result(
                        &mut self.ir.functions,
                        impl_id,
                        result,
                        declared,
                        target.suspend,
                    );
                    self.ir.lambda_sam_signature.insert(
                        *impl_fn,
                        (target.declared_parameters.clone(), target.declared_result),
                    );
                    // A lambda literal checked directly against a suspend functional interface
                    // owns the interface method's suspend shape even when its source body contains
                    // no suspension point. Its pre-conversion expression type may be an ordinary
                    // function type, so `checked_lambda` cannot infer this from the child node. The
                    // selected SAM conversion is the authoritative semantic fact; publish the
                    // implementation to the backend suspend pass before attaching the target.
                    if target.suspend && !self.ir.suspend_funs.contains(impl_fn) {
                        self.ir.suspend_funs.push(*impl_fn);
                    }
                    assert!(
                        sam.replace(Box::new(target)).is_none(),
                        "a lambda has one SAM target"
                    );
                    expression
                } else {
                    self.sam_function_value_adapter(&conversion, expression)
                        .ok_or(FirLoweringFailure::UnsupportedConversion {
                            origin: conversion_origin,
                        })?
                }
            }
            FirConversionKind::FunctionValue { .. } => unreachable!("converted above"),
            FirConversionKind::BottomNotNullAssertion { .. } => {
                return Err(FirLoweringFailure::UnsupportedConversion {
                    origin: conversion_origin,
                });
            }
            FirConversionKind::CoerceToUnit => {
                let positioned = source_type.canonical_semantic() != crate::types::Ty::Unit;
                self.unit_value_after_effect(expression, positioned, conversion_origin)
            }
        };
        Ok((converted, None))
    }

    /// kotlinc's implicit not-null cast over a value it cannot name keeps the value in a temporary,
    /// checks the temporary, and yields it (`astore; aload; checkNotNull; aload`). A read of a
    /// stable binding is its own snapshot: `irLetS` checks and yields the binding itself.
    fn unnamed_null_check(
        &mut self,
        value: ExprId,
        source_type: Ty,
        target: Ty,
        site: crate::ir::NullCheckSite,
    ) -> ExprId {
        let reused = self.stable_value_read(value);
        let (stored, temporary) = match reused {
            Some(slot) => (None, slot),
            None => {
                let temporary = self.allocate_temporary();
                // A generic external call's result is stored as the call returned it, and the
                // read that follows the check narrows it.
                let stored_type = if self.leaves_erased_call_result(value) {
                    Ty::nullable(Ty::obj("java/lang/Object"))
                } else {
                    source_type
                };
                let stored = self.ir.add_expr(IrExpr::Variable {
                    index: temporary,
                    ty: stored_type,
                    init: Some(value),
                    named: false,
                });
                (Some(stored), temporary)
            }
        };
        let checked = if reused.is_some() {
            value
        } else {
            self.checked_value_read(temporary, false)
        };
        let check = self.ir.add_expr(IrExpr::NotNullAssert {
            operand: checked,
            check: crate::ir::NullCheck::Unnamed { site },
        });
        let mut result = self.checked_value_read(temporary, reused.is_some());
        if source_type != target {
            result = self
                .ir
                .add_expr(IrExpr::type_op(IrTypeOp::ImplicitCoercion, result, target));
        }
        self.ir.add_expr(IrExpr::Block {
            stmts: stored.into_iter().chain([check]).collect(),
            value: Some(result),
        })
    }

    /// `value` is a block whose result is a call to an external generic callable that substitutes
    /// its type parameters, so the call returns the erased type until a consumer narrows it.
    fn leaves_erased_call_result(&self, value: ExprId) -> bool {
        let mut current = value;
        while let Some(IrExpr::Block {
            value: Some(next), ..
        }) = self.ir.exprs.get(current as usize)
        {
            current = *next;
        }
        match self.ir.exprs.get(current as usize) {
            Some(IrExpr::Call { callee, .. }) => matches!(
                &**callee,
                crate::ir::Callee::External { substitutions, .. } if !substitutions.is_empty()
            ),
            _ => false,
        }
    }

    /// A fresh read of `slot`: a stable binding the checked value already read (`stable`), or the
    /// temporary holding that value.
    pub(super) fn checked_value_read(&mut self, slot: u32, stable: bool) -> ExprId {
        let read = self.ir.add_expr(IrExpr::GetValue(slot));
        if stable {
            self.ir
                .binding_read_stability
                .insert(read, crate::ir::IrBindingStability::Stable);
        }
        read
    }

    pub(super) fn short_circuit_and(&mut self, lhs: ExprId, rhs: ExprId) -> ExprId {
        let false_value = self.ir.add_expr(IrExpr::Const(IrConst::Boolean(false)));
        let when = self.ir.add_expr(IrExpr::When {
            branches: vec![(Some(lhs), rhs), (None, false_value)],
            origin: crate::ir::IrWhenOrigin::Synthesized,
        });
        self.ir
            .short_circuits
            .insert(when, crate::ir::IrShortCircuitKind::And);
        self.ir.set_logical_type(when, Ty::Boolean);
        when
    }

    pub(super) fn short_circuit_or(&mut self, lhs: ExprId, rhs: ExprId) -> ExprId {
        let true_value = self.ir.add_expr(IrExpr::Const(IrConst::Boolean(true)));
        let when = self.ir.add_expr(IrExpr::When {
            branches: vec![(Some(lhs), true_value), (None, rhs)],
            origin: crate::ir::IrWhenOrigin::Synthesized,
        });
        self.ir
            .short_circuits
            .insert(when, crate::ir::IrShortCircuitKind::Or);
        self.ir.set_logical_type(when, Ty::Boolean);
        when
    }

    /// Realize a checked boundary at which semantic `Unit` becomes a first-class value. Common IR
    /// retains the source effect and names the language-level singleton; target backends decide how
    /// that singleton and a statement-like Unit result are represented physically.
    ///
    /// `positioned` is whether the `Unit` comes from coercing a non-`Unit` expression to `Unit`,
    /// which kotlinc builds at the expression's offsets. Materializing `Unit` after a `Unit`-valued
    /// effect (whether for a `Unit` consumer or widening to a supertype) has no source position,
    /// so it marks no line.
    ///
    /// The `Unit` is the compiler's own, never a source `Unit` expression: it is recorded as such
    /// on the node (`cause` is the checked boundary that made it), so a consumer that drops a
    /// coercion's value reads that fact instead of inferring provenance from the node's shape.
    pub(super) fn unit_value_after_effect(
        &mut self,
        effect: ExprId,
        positioned: bool,
        cause: crate::fir::OriginId,
    ) -> ExprId {
        let unit = self.ir.add_expr(IrExpr::UnitInstance);
        self.ir.fir_origins.insert(
            unit,
            crate::ir::IrNodeOrigin::Synthetic {
                cause,
                kind: crate::fir::SyntheticOriginKind::UnitCoercion,
            },
        );
        if !positioned {
            let unit_index = unit as usize;
            self.ir.settle_positions(
                unit_index..unit_index + 1,
                crate::ir::IrNodePosition::default(),
            );
        }
        let block = self.ir.add_expr(IrExpr::Block {
            stmts: vec![effect],
            value: Some(unit),
        });
        if !positioned {
            let inner_when = match self.ir.expr(effect) {
                IrExpr::When { .. } => Some(effect),
                IrExpr::Block {
                    value: Some(when), ..
                } if matches!(self.ir.expr(*when), IrExpr::When { .. }) => Some(*when),
                _ => None,
            };
            if inner_when.is_some_and(|when| self.ir.whens.exhaustive.get(&when) == Some(&Ty::Unit))
            {
                self.ir.whens.unit_value_wrappers.insert(block);
            }
        }
        self.ir.set_logical_type(block, Ty::Unit);
        block
    }

    fn call_argument_values(
        &mut self,
        arguments: &[crate::fir::FirCallArgument],
    ) -> Result<Vec<ExprId>, FirLoweringFailure> {
        let mut values = Vec::new();
        for argument in arguments {
            match argument {
                crate::fir::FirCallArgument::Expression {
                    value, conversion, ..
                } => values.push(self.expression_with_conversion(*value, *conversion)?),
                crate::fir::FirCallArgument::Default { origin, .. }
                | crate::fir::FirCallArgument::Vararg { origin, .. } => {
                    return Err(FirLoweringFailure::UnsupportedConversion { origin: *origin });
                }
            }
        }
        Ok(values)
    }

    pub(super) fn coerce_result(&mut self, expression: ExprId, target: crate::types::Ty) -> ExprId {
        if target == crate::types::Ty::Unit {
            let unit = self.ir.add_expr(IrExpr::UnitInstance);
            return self.ir.add_expr(IrExpr::Block {
                stmts: vec![expression],
                value: Some(unit),
            });
        }
        self.ir.add_expr(IrExpr::type_op(
            IrTypeOp::ImplicitCoercion,
            expression,
            target,
        ))
    }

    /// Lower structural equality over two operands whose `Byte`/`Short` values are promoted to
    /// `Int` (`is_nullable = true` via safe call, `false` via direct primitive widening).
    fn lower_promoted_structural_equality(
        &mut self,
        operation: FirBinaryOperation,
        operand: Ty,
        promoted: Option<Ty>,
        sides: [(FirExprId, bool); 2],
    ) -> Result<ExprId, FirLoweringFailure> {
        let mut operands = Vec::with_capacity(2);
        for (source, is_nullable) in sides {
            let value = self.expression(source)?;
            operands.push(match promoted {
                None => value,
                Some(promoted) if is_nullable => {
                    self.safe_numeric_conversion(source, value, operand, promoted)?
                }
                Some(promoted) => {
                    self.ir
                        .add_expr(IrExpr::type_op(IrTypeOp::ImplicitCoercion, value, promoted))
                }
            });
        }
        Ok(self.ir.add_expr(IrExpr::Equality {
            op: lower_binary_operation(operation),
            mode: crate::types::EqualityMode::Structural,
            lhs: operands[0],
            rhs: operands[1],
        }))
    }

    /// kotlinc's safe conversion of a nullable numeric operand to its comparison type:
    /// `{ val tmp = value; when { tmp == null -> null; else -> tmp.toInt() } }`.
    pub(super) fn safe_numeric_conversion(
        &mut self,
        source: FirExprId,
        value: ExprId,
        operand: Ty,
        promoted: Ty,
    ) -> Result<ExprId, FirLoweringFailure> {
        let nullable_ty = self
            .body
            .expr(source)
            .ok_or(FirLoweringFailure::MissingExpression(source))?
            .ty
            .get();
        let temporary = self.allocate_temporary();
        let variable = self.ir.add_expr(IrExpr::Variable {
            index: temporary,
            ty: nullable_ty,
            init: Some(value),
            named: false,
        });
        let condition_read = self.ir.add_expr(IrExpr::GetValue(temporary));
        let null = self.ir.add_expr(IrExpr::Const(IrConst::Null));
        let condition =
            self.ir
                .add_expr(IrExpr::primitive_bin_op(IrBinOp::Eq, condition_read, null));
        let read = self.ir.add_expr(IrExpr::GetValue(temporary));
        let present = self
            .ir
            .add_expr(IrExpr::type_op(IrTypeOp::ImplicitCoercion, read, operand));
        let converted = self.ir.add_expr(IrExpr::type_op(
            IrTypeOp::ImplicitCoercion,
            present,
            promoted,
        ));
        let result_type = Ty::nullable(promoted);
        let selector = self.coerce_result(converted, result_type);
        let null_result = self.ir.add_expr(IrExpr::Const(IrConst::Null));
        let guarded = self.ir.add_expr(IrExpr::When {
            branches: vec![(Some(condition), null_result), (None, selector)],
            origin: crate::ir::IrWhenOrigin::Synthesized,
        });
        self.ir.whens.exhaustive.insert(guarded, result_type);
        self.ir.set_logical_type(guarded, result_type);
        self.ir.null_guards.insert(guarded);
        let block = self.ir.add_expr(IrExpr::Block {
            stmts: vec![variable],
            value: Some(guarded),
        });
        self.ir.set_logical_type(block, result_type);
        Ok(block)
    }

    fn safe_call_expression(
        &mut self,
        safe_call: FirExprId,
        receiver: &FirReceiver,
        selector: FirExprId,
        result_type: Ty,
    ) -> Result<ExprId, FirLoweringFailure> {
        let receiver_value =
            self.expression_with_conversion(receiver.value, receiver.conversion)?;
        let receiver_type = self
            .body
            .expr(receiver.value)
            .ok_or(FirLoweringFailure::MissingExpression(receiver.value))?
            .ty
            .get();
        let (variable, temporary) = self.value_temporary(receiver_value, receiver_type);
        // The receiver temporary is a variable declaration: its initializer's inlined result is
        // adapted after the line comes back, as for the elvis temporary.
        self.ir
            .mark_early_safe_call_result_adaptation(receiver_value);
        // The selector executes only on the non-null branch. Publish that data-flow fact as an
        // explicit conversion so nullable primitive receivers are unboxed before their selected
        // operation; a raw nullable-slot read would put a wrapper into a primitive local.
        let selector_read = self.ir.add_expr(IrExpr::GetValue(temporary));
        // fir2ir reads the temporary as the selector's receiver at the receiver's own position,
        // and tests it for `null` at the safe call's (its `?.` selector's).
        let safe_call_line = self.body.expression_debug_lines(safe_call).source;
        let receiver_line = self.body.expression_debug_lines(receiver.value).start;
        if receiver_line != 0 {
            self.ir
                .set_start_line_if_absent(selector_read, receiver_line);
            self.ir.set_source_line(selector_read, receiver_line);
        }
        let selector_receiver_type = receiver_type.non_null().canonical_semantic();
        let selector_read = self.ir.add_expr(IrExpr::type_op(
            IrTypeOp::ImplicitCoercion,
            selector_read,
            selector_receiver_type,
        ));
        // The selector's receiver is the non-null read of the temporary; a reordered selector call
        // spills it at this type.
        self.ir
            .set_logical_type(selector_read, selector_receiver_type);
        self.set_expression_state(receiver.value, LoweringState::Lowered(selector_read));
        // The selector reads the temporary, not the receiver expression: a constant receiver does
        // not make the selected operation intrinsic-const.
        self.constants.bind_temporary(receiver.value);
        let null = self.ir.add_expr(IrExpr::Const(IrConst::Null));
        let condition_read = self.ir.add_expr(IrExpr::GetValue(temporary));
        let condition =
            self.ir
                .add_expr(IrExpr::primitive_bin_op(IrBinOp::Eq, condition_read, null));
        if safe_call_line != 0 {
            for read in [condition_read, condition] {
                self.ir.set_source_line(read, safe_call_line);
            }
        }
        let selector = self.expression(selector)?;
        let selector = self.coerce_result(selector, result_type);
        let null_result = if result_type == Ty::Unit {
            self.ir.add_expr(IrExpr::UnitInstance)
        } else {
            // kotlinc's `null` result sits at the safe call's own position.
            let null = self.ir.add_expr(IrExpr::Const(IrConst::Null));
            let line = self.body.expression_debug_lines(safe_call).source;
            if line != 0 {
                self.ir.set_source_line(null, line);
            }
            null
        };
        let guarded = self.ir.add_expr(IrExpr::When {
            branches: vec![(Some(condition), null_result), (None, selector)],
            origin: crate::ir::IrWhenOrigin::SafeCallGuard {
                guarded_local: temporary,
                chain_line: 0,
            },
        });
        // The checker already selected the safe-call result. Record that semantic join on the
        // common-IR `when`; a backend may choose its physical representation but must not
        // reconstruct `Nothing`, nullability, or another result from the branch instructions.
        self.ir.whens.exhaustive.insert(guarded, result_type);
        self.ir.set_logical_type(guarded, result_type);
        self.ir.null_guards.insert(guarded);
        let block = self.ir.add_expr(IrExpr::Block {
            stmts: vec![variable],
            value: Some(guarded),
        });
        self.ir.safe_calls.insert(block);
        Ok(block)
    }

    fn storage_class(
        &self,
        owner: crate::fir::DeclarationId,
    ) -> Result<crate::ir::ClassId, FirLoweringFailure> {
        let class = self
            .ir
            .checked_classifier_classes
            .get(&owner)
            .or_else(|| self.ir.checked_enum_entry_classes.get(&owner))
            .copied();
        if class.is_none() {
            crate::trace_compiler!(
                "lower",
                "missing storage class body={:?} owner={owner:?}",
                self.body.owner(),
            );
        }
        class.ok_or(FirLoweringFailure::MissingLocalClass(owner))
    }

    pub(super) fn class_storage_read(
        &mut self,
        owner: crate::fir::DeclarationId,
        field: u32,
    ) -> Result<ExprId, FirLoweringFailure> {
        let class = self.storage_class(owner)?;
        let receiver = self
            .dispatch_receiver_slot()
            .map(|slot| self.ir.add_expr(IrExpr::GetValue(slot)))
            .ok_or(FirLoweringFailure::MissingLocalClass(owner))?;
        self.capture_field_read(receiver, class, field)
    }

    /// Read capture `field` (its identity) of `class` from `receiver`, keeping the capture's
    /// `crossinline` provenance on the read.
    fn capture_field_read(
        &mut self,
        receiver: ExprId,
        class: crate::ir::ClassId,
        field: u32,
    ) -> Result<ExprId, FirLoweringFailure> {
        let index = self.capture_field_index(class, field)?;
        let read = self.ir.add_expr(IrExpr::GetField {
            receiver,
            class,
            index,
        });
        self.record_crossinline_read(read, self.class_field_crossinline_parameter(class, field));
        Ok(read)
    }

    /// The field-table position of capture `field` (its identity) of `class`. A local class stores
    /// only the captures code that runs after construction reads, so its capture fields can be
    /// fewer than its constructor prefix. Reading the storage of a capture that has none is an
    /// internal error: the checker selected the constructor parameter for every read of it.
    fn capture_field_index(
        &self,
        class: crate::ir::ClassId,
        field: u32,
    ) -> Result<u32, FirLoweringFailure> {
        let declaration = &self.ir.classes[class as usize];
        match declaration.ctor_args.get(field as usize) {
            Some(argument)
                if field < declaration.constructor_prefix_count
                    && argument.provenance == crate::ir::IrCtorParameterProvenance::Capture =>
            {
                argument
                    .field_index
                    .ok_or(FirLoweringFailure::UnstoredCaptureRead { class, field })
            }
            _ => Ok(field),
        }
    }

    /// The `crossinline` parameter capture `field` (its identity) of local class `owner` holds, as
    /// recorded when the class's captures were prepared.
    pub(super) fn class_capture_crossinline_parameter(
        &self,
        owner: crate::fir::DeclarationId,
        field: u32,
    ) -> Result<Option<u32>, FirLoweringFailure> {
        Ok(self.class_field_crossinline_parameter(self.storage_class(owner)?, field))
    }

    fn class_field_crossinline_parameter(
        &self,
        class: crate::ir::ClassId,
        field: u32,
    ) -> Option<u32> {
        let declaration = &self.ir.classes[class as usize];
        declaration
            .ctor_args
            .get(field as usize)
            .filter(|_| field < declaration.constructor_prefix_count)
            .and_then(|argument| argument.capture.as_ref())
            .and_then(|capture| capture.crossinline_parameter)
    }

    pub(super) fn constructor_capture_parameter(
        &mut self,
        owner: crate::fir::DeclarationId,
        field: u32,
        site: crate::fir::FirConstructorCaptureSite,
    ) -> Result<ExprId, FirLoweringFailure> {
        // WHICH of the two this is, is the checker's answer and travels on the node. There is no
        // search and no fallback here on purpose: a body can hold several captures of the same
        // owner's fields, so a search keyed on anything less than the exact coordinate binds
        // whichever the map yielded first, and "try the capture, else read the parameter"
        // rediscovers a binding the checker already made.
        let source = crate::fir::FirCaptureSource::ConstructorPrefix { owner, field };
        let enclosing_depth = match site {
            crate::fir::FirConstructorCaptureSite::Captured { enclosing_depth } => enclosing_depth,
            crate::fir::FirConstructorCaptureSite::Parameter => {
                let declaration = crate::fir::DeclarationId::from_raw(self.body.owner().raw());
                let valid_owner = self
                    .index
                    .declaration_anchor(declaration)
                    .filter(|anchor| {
                        matches!(
                            anchor.kind,
                            crate::fir::DeclarationKind::Constructor
                                | crate::fir::DeclarationKind::Initializer
                                | crate::fir::DeclarationKind::Property
                        )
                    })
                    .and_then(|anchor| anchor.owner)
                    == Some(owner);
                if !valid_owner || field >= self.class_constructor_capture_count {
                    return Err(FirLoweringFailure::InvalidConstructorCapture { owner, field });
                }
                let read = self.constructor_capture_read(field + 1);
                let parameter = self.class_capture_crossinline_parameter(owner, field)?;
                self.record_crossinline_read(read, parameter);
                return Ok(read);
            }
        };
        let capture = self
            .capture_slots
            .get(&(enclosing_depth, source))
            .cloned()
            .ok_or(FirLoweringFailure::MissingCapture {
                enclosing_depth,
                source,
            })?;
        let read = self.constructor_capture_read(capture.slot);
        self.record_crossinline_read(read, capture.crossinline_parameter);
        Ok(read)
    }

    /// A read of the constructor capture held in `slot`. A constructor never reassigns what it
    /// captured (a captured `var` that changes is held in a cell), so the read is stable.
    fn constructor_capture_read(&mut self, slot: u32) -> ExprId {
        let read = self.ir.add_expr(IrExpr::GetValue(slot));
        self.ir
            .binding_read_stability
            .insert(read, crate::ir::IrBindingStability::Stable);
        read
    }

    /// This body's captured copy of the class field `field` of `owner`, held in the capture table
    /// of the body at `enclosing_depth`.
    fn class_storage_captured_value(
        &mut self,
        owner: crate::fir::DeclarationId,
        field: u32,
        enclosing_depth: u32,
    ) -> Result<ExprId, FirLoweringFailure> {
        let source = crate::fir::FirCaptureSource::ClassStorage { owner, field };
        let capture = self
            .capture_slots
            .get(&(enclosing_depth, source))
            .cloned()
            .ok_or(FirLoweringFailure::MissingCapture {
                enclosing_depth,
                source,
            })?;
        let read = self.ir.add_expr(IrExpr::GetValue(capture.slot));
        self.record_crossinline_read(read, capture.crossinline_parameter);
        Ok(read)
    }

    fn constructor_context_parameter(
        &mut self,
        owner: crate::fir::DeclarationId,
        parameter: u32,
    ) -> Result<ExprId, FirLoweringFailure> {
        let declaration = crate::fir::DeclarationId::from_raw(self.body.owner().raw());
        let valid_owner = self
            .index
            .declaration_anchor(declaration)
            .filter(|anchor| anchor.kind == crate::fir::DeclarationKind::Constructor)
            .and_then(|anchor| anchor.owner)
            == Some(owner);
        if !valid_owner || parameter >= self.class_constructor_context_count {
            return Err(FirLoweringFailure::InvalidConstructorCapture {
                owner,
                field: parameter,
            });
        }
        let slot = 1u32
            .checked_add(self.class_constructor_capture_count)
            .and_then(|slot| slot.checked_add(parameter))
            .ok_or(FirLoweringFailure::ValueIdentityOverflow)?;
        Ok(self.ir.add_expr(IrExpr::GetValue(slot)))
    }

    pub(super) fn captured_class_storage_holder(
        &mut self,
        owner: crate::fir::DeclarationId,
        receiver: FirExprId,
        path: &[crate::fir::DeclarationId],
        field: u32,
    ) -> Result<ExprId, FirLoweringFailure> {
        let mut receiver = self.expression(receiver)?;
        for declaration in path {
            let class = self
                .ir
                .checked_classifier_classes
                .get(declaration)
                .copied()
                .ok_or(FirLoweringFailure::MissingLocalClass(*declaration))?;
            receiver = self.ir.add_expr(IrExpr::GetField {
                receiver,
                class,
                index: 0,
            });
        }
        let class = self.storage_class(owner)?;
        if self.ir.checked_enum_entry_classes.contains_key(&owner) {
            receiver = self.apply_enum_entry_receiver(owner, receiver)?.0;
        }
        self.capture_field_read(receiver, class, field)
    }

    pub(super) fn enclosing_class_storage_read(
        &mut self,
        owner: crate::fir::DeclarationId,
        enclosing_depth: u32,
        field: u32,
    ) -> Result<ExprId, FirLoweringFailure> {
        if enclosing_depth == 0 {
            return self.class_storage_read(owner, field);
        }
        let declaration = crate::fir::DeclarationId::from_raw(self.body.owner().raw());
        let mut classifier = self
            .index
            .enclosing_classifier(declaration)
            .map(|header| header.declaration)
            .ok_or(FirLoweringFailure::MissingLocalClass(declaration))?;
        let mut receiver = self
            .dispatch_receiver_slot()
            .map(|slot| self.ir.add_expr(IrExpr::GetValue(slot)))
            .ok_or(FirLoweringFailure::MissingLocalClass(classifier))?;
        for _ in 0..enclosing_depth {
            let class = self
                .ir
                .checked_classifier_classes
                .get(&classifier)
                .copied()
                .ok_or(FirLoweringFailure::MissingLocalClass(classifier))?;
            receiver = self.ir.add_expr(IrExpr::GetField {
                receiver,
                class,
                index: 0,
            });
            classifier = self
                .index
                .declaration_anchor(classifier)
                .and_then(|anchor| anchor.owner)
                .filter(|owner| self.index.classifier_header(*owner).is_some())
                .ok_or(FirLoweringFailure::MissingLocalClass(classifier))?;
        }
        if classifier != owner {
            return Err(FirLoweringFailure::MissingLocalClass(owner));
        }
        let class = self.storage_class(owner)?;
        self.capture_field_read(receiver, class, field)
    }

    /// Realize the checker-published semantic enclosing-instance path in the current common class
    /// layout. The path already fixes every classifier edge; this performs no receiver lookup or
    /// type-based recovery. The eventual extraction of inner-instance storage from common IR into
    /// target backends can consume the same path without changing checked FIR.
    pub(super) fn enclosing_receiver(
        &mut self,
        path: &[crate::fir::DeclarationId],
        origin: crate::fir::OriginId,
    ) -> Result<ExprId, FirLoweringFailure> {
        let owner = crate::fir::DeclarationId::from_raw(self.body.owner().raw());
        let constructor_owner = (!self.in_interface_delegation_initializer)
            .then(|| {
                self.index
                    .declaration_anchor(owner)
                    .filter(|anchor| anchor.kind == crate::fir::DeclarationKind::Constructor)
                    .and_then(|anchor| anchor.owner)
            })
            .flatten();
        let direct_constructor_outer = constructor_owner
            .filter(|classifier| path.first() == Some(classifier))
            .and_then(|classifier| self.ir.checked_classifier_classes.get(&classifier).copied())
            .and_then(|class| {
                self.ir.classes[class as usize]
                    .pre_super_param_fields
                    .iter()
                    .find_map(|(parameter, field)| (*field == 0).then_some(*parameter))
            });
        let (mut receiver, remaining) = if let Some(parameter) = direct_constructor_outer {
            // Before a constructor has delegated, the current `this` is uninitialized and cannot
            // legally be used for `getfield`. The checked path's first edge is the same enclosing
            // instance already present in the compiler-supplied constructor prefix. Realize that
            // exact common-layout coordinate directly; later edges, if any, read initialized outers.
            let slot = self
                .capture_count
                .checked_add(1)
                .and_then(|slot| slot.checked_add(parameter))
                .ok_or(FirLoweringFailure::MissingImplicitReceiver { origin })?;
            (self.ir.add_expr(IrExpr::GetValue(slot)), &path[1..])
        } else {
            let receiver = self
                .dispatch_receiver_slot()
                .map(|slot| self.ir.add_expr(IrExpr::GetValue(slot)))
                .ok_or(FirLoweringFailure::MissingImplicitReceiver { origin })?;
            (receiver, path)
        };
        for declaration in remaining {
            let inner = self
                .index
                .classifier_header(*declaration)
                .ok_or(FirLoweringFailure::MissingLocalClass(*declaration))?
                .classifier;
            let outer_declaration = self
                .index
                .declaration_anchor(*declaration)
                .and_then(|anchor| anchor.owner)
                .ok_or(FirLoweringFailure::MissingLocalClass(*declaration))?;
            let outer = if let Some(outer) = self.index.classifier_header(outer_declaration) {
                outer.classifier
            } else if let Some(outer) = self
                .ir
                .checked_enum_entry_classes
                .get(&outer_declaration)
                .copied()
            {
                self.ir.classes[outer as usize].fq_name_id()
            } else {
                return Err(FirLoweringFailure::MissingLocalClass(outer_declaration));
            };
            receiver = self.ir.add_expr(IrExpr::EnclosingInstance {
                receiver,
                inner,
                outer,
            });
        }
        Ok(receiver)
    }

    pub(super) fn lower_unary_op(
        &mut self,
        operation: FirUnaryOperation,
        operand: ExprId,
        result: Ty,
    ) -> ExprId {
        match operation {
            FirUnaryOperation::Negate => self.ir.add_expr(IrExpr::PrimitiveNeg {
                operand,
                ty: result,
            }),
            FirUnaryOperation::Identity => operand,
            FirUnaryOperation::BooleanNot => self.ir.add_negation(operand),
            FirUnaryOperation::Increment | FirUnaryOperation::Decrement => {
                // kotlinc's `inc`/`dec` intrinsic adds a signed delta: `dec` is `+ -1`.
                let delta: i8 = match operation {
                    FirUnaryOperation::Increment => 1,
                    _ => -1,
                };
                let delta = self.ir.add_expr(IrExpr::Const(match result.non_null() {
                    crate::types::Ty::Long | crate::types::Ty::ULong => IrConst::Long(delta.into()),
                    crate::types::Ty::Float => IrConst::Float(delta.into()),
                    crate::types::Ty::Double => IrConst::Double(delta.into()),
                    _ => IrConst::Int(delta.into()),
                }));
                // The addition is the signed one Kotlin promotes the operand to, at the carrier
                // the delta above was built for; the coercion below narrows it back to the
                // operator's own result (`Char.inc(): Char`).
                let sum = match result.non_null() {
                    Ty::Long | Ty::ULong => Ty::Long,
                    sum @ (Ty::Float | Ty::Double) => sum,
                    _ => Ty::Int,
                };
                let updated = self.ir.add_arithmetic(IrBinOp::Add, operand, delta, sum);
                self.ir
                    .add_expr(IrExpr::type_op(IrTypeOp::ImplicitCoercion, updated, result))
            }
            FirUnaryOperation::BitwiseNot => {
                // `inv` xors with every bit set in the carrier. `ULong` is that `long` carrier, the
                // same width `Long.inv` already uses. The mask is code of the member's body, not of
                // the source: it has no position.
                let carrier = result.canonical_semantic().non_null();
                let all_bits = self.ir.add_expr(IrExpr::Const(
                    if matches!(carrier, crate::types::Ty::Long | crate::types::Ty::ULong) {
                        IrConst::Long(-1)
                    } else {
                        IrConst::Int(-1)
                    },
                ));
                let mask = all_bits as usize;
                self.ir
                    .settle_positions(mask..mask + 1, crate::ir::IrNodePosition::default());
                self.ir
                    .add_arithmetic(IrBinOp::BitXor, operand, all_bits, result)
            }
        }
    }

    pub(super) fn lower_binary_op(
        &mut self,
        operation: FirBinaryOperation,
        lhs: ExprId,
        rhs: ExprId,
        result: Ty,
        zero_divisor: Option<crate::ir::ZeroDivisorCheck>,
        source_operator: bool,
    ) -> ExprId {
        let op = lower_binary_operation(operation);
        if op.yields_boolean() {
            self.ir.add_expr(IrExpr::primitive_bin_op(op, lhs, rhs))
        } else {
            self.ir
                .add_checked_arithmetic(op, lhs, rhs, result, zero_divisor, source_operator)
        }
    }

    pub(super) fn lower_numeric_conversion(&mut self, operand: ExprId, to: Ty) -> ExprId {
        self.ir
            .add_expr(IrExpr::type_op(IrTypeOp::ImplicitCoercion, operand, to))
    }
}

/// An IR constant for a checked FIR one, carrying the value and the checked identity.
///
/// The constant's TYPE is part of what the frontend checked, so common IR records it: `FirConstant`
/// has no signed integral case narrower than `Int` and no `UByte`/`UShort` case, so the checked type
/// is the only thing carrying those widths. What primitive ends up holding an unsigned value is not
/// decided here — see [`IrConst::UByte`].
pub(super) fn lower_constant(
    constant: &FirConstant,
    ty: Ty,
    origin: crate::fir::OriginId,
) -> Result<IrConst, FirLoweringFailure> {
    let ty = ty.canonical_semantic();
    Ok(match constant {
        FirConstant::Int(value) => {
            let value = i32::try_from(*value)
                .map_err(|_| FirLoweringFailure::InvalidIntegerConstant { origin })?;
            // The checked type says WHICH integral type this constant is, exactly as it does for
            // the unsigned ones below — `FirConstant` has no narrower integral case, so the type
            // is the only thing that carries the width.
            //
            // Recording a `Byte`-typed constant as an `Int` loses it, and a backend that boxes by
            // the constant's SHAPE then boxes that value as an `Int`: the JVM backend did, so an
            // `is Byte` test answered false.
            match ty.non_null() {
                Ty::Byte => IrConst::Byte(
                    i8::try_from(value)
                        .map_err(|_| FirLoweringFailure::InvalidIntegerConstant { origin })?,
                ),
                Ty::Short => IrConst::Short(
                    i16::try_from(value)
                        .map_err(|_| FirLoweringFailure::InvalidIntegerConstant { origin })?,
                ),
                _ => IrConst::Int(value),
            }
        }
        FirConstant::UInt(value) => {
            let value = u32::try_from(*value)
                .map_err(|_| FirLoweringFailure::InvalidIntegerConstant { origin })?;
            // The checked type says WHICH unsigned type this constant is, and that identity is
            // recorded rather than resolved into a width. `UByte` and `UShort` are value classes,
            // so which primitive ends up holding the value is a representation decision and
            // belongs to a backend; folding them into `Int` here took that decision away, because
            // a backend reading the constant then sees only a number.
            //
            // The VALUE is what is carried: 200u is 200. A backend that wants the byte -56 derives
            // it, and one that wants something else derives that instead.
            match ty.non_null() {
                Ty::UByte => IrConst::UByte(value as u8),
                Ty::UShort => IrConst::UShort(value as u16),
                Ty::UInt => IrConst::UInt(value),
                _ => return Err(FirLoweringFailure::InvalidIntegerConstant { origin }),
            }
        }
        FirConstant::Long(value) => IrConst::Long(*value),
        FirConstant::ULong(value) => IrConst::ULong(*value as u64),
        FirConstant::Double(value) => IrConst::Double(*value),
        FirConstant::Float(value) => IrConst::Float(*value),
        FirConstant::Boolean(value) => IrConst::Boolean(*value),
        FirConstant::String(value) => IrConst::String(value.clone()),
        FirConstant::Char(value) => IrConst::Char(*value),
        FirConstant::Null => IrConst::Null,
    })
}

/// Whether `cast_target` is the platform box of scalar `target` (`Int!` for `Int`).
fn platform_box_of_scalar(cast_target: crate::types::Ty, target: crate::types::Ty) -> bool {
    target.scalar_value_repr().is_some() && cast_target.nullable_primitive() == Some(target)
}

fn lower_binary_operation(operation: FirBinaryOperation) -> IrBinOp {
    match operation {
        FirBinaryOperation::Add => IrBinOp::Add,
        FirBinaryOperation::Subtract => IrBinOp::Sub,
        FirBinaryOperation::Multiply => IrBinOp::Mul,
        FirBinaryOperation::Divide => IrBinOp::Div,
        FirBinaryOperation::Remainder => IrBinOp::Rem,
        FirBinaryOperation::Equal => IrBinOp::Eq,
        FirBinaryOperation::NotEqual => IrBinOp::Ne,
        FirBinaryOperation::Less => IrBinOp::Lt,
        FirBinaryOperation::LessOrEqual => IrBinOp::Le,
        FirBinaryOperation::Greater => IrBinOp::Gt,
        FirBinaryOperation::GreaterOrEqual => IrBinOp::Ge,
        FirBinaryOperation::BooleanAnd => IrBinOp::And,
        FirBinaryOperation::BooleanOr => IrBinOp::Or,
        FirBinaryOperation::ReferentialEqual => IrBinOp::RefEq,
        FirBinaryOperation::ReferentialNotEqual => IrBinOp::RefNe,
        FirBinaryOperation::BitwiseAnd => IrBinOp::BitAnd,
        FirBinaryOperation::BitwiseOr => IrBinOp::BitOr,
        FirBinaryOperation::BitwiseXor => IrBinOp::BitXor,
        FirBinaryOperation::ShiftLeft => IrBinOp::Shl,
        FirBinaryOperation::ShiftRight => IrBinOp::Shr,
        FirBinaryOperation::UnsignedShiftRight => IrBinOp::Ushr,
    }
}

/// The not-null check a checked platform narrowing lowers to.
pub(super) fn platform_null_check(
    narrowing: &crate::fir::FirPlatformNarrowing,
) -> crate::ir::NullCheck {
    let site = match narrowing.site {
        crate::fir::FirPlatformNarrowingSite::Value => crate::ir::NullCheckSite::Value,
        crate::fir::FirPlatformNarrowingSite::ExtensionReceiver => {
            crate::ir::NullCheckSite::ExtensionReceiver
        }
    };
    match &narrowing.message {
        Some(message) => crate::ir::NullCheck::Named {
            message: message.to_string(),
            kotlin_property: narrowing.kotlin_property.as_deref().map(str::to_owned),
            site,
        },
        None => crate::ir::NullCheck::Unnamed { site },
    }
}
