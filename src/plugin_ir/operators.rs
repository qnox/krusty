//! Built-in arithmetic, unary, bitwise, logical, comparison, and `String.plus` operators as
//! kotlinc's IR spells them.

use krusty_plugin_api::ir::{
    BranchIr, CallIr, CallOrigin, CallableIdentity, CallableKind, Callee, ClassName, Classifier,
    Constant, ExpressionIr, ExpressionKind, TypeIdentity, WhenIr, WhenOrigin,
};

use crate::diag::Span;
use crate::fir::{
    ExternalCallableId, FirBinaryOperation, FirCall, FirCallArgument, FirCallTarget, FirConversion,
    FirConversionKind, FirExprId, FirExprKind, FirIntrinsic, FirRangeOperation, FirUnaryOperation,
};
use crate::types::{EqualityMode, Ty};

use super::function::{arguments_reordered, plugin_span, BodyEncoder};
use super::Refusal;

impl BodyEncoder<'_, '_> {
    pub(super) fn unary_operator(
        &mut self,
        operation: FirUnaryOperation,
        operand: FirExprId,
        result_ty: Ty,
        span: Span,
    ) -> Result<ExpressionIr, Refusal> {
        if operation == FirUnaryOperation::BooleanNot && self.calls.is_negated_membership(span) {
            if let Some(FirExprKind::ContainmentCall {
                call,
                negated: false,
            }) = self.observed.body.expr(operand).map(|expr| &expr.kind)
            {
                return self.containment(call, true, span);
            }
        }
        let fn_name = match operation {
            FirUnaryOperation::BooleanNot => "not",
            FirUnaryOperation::Negate => "unaryMinus",
            FirUnaryOperation::Identity => "unaryPlus",
            FirUnaryOperation::BitwiseNot => "inv",
            FirUnaryOperation::Increment | FirUnaryOperation::Decrement => {
                return Err(self.refuse(span, format!("the unary operation {operation:?}")));
            }
        };
        let raw_operand = self.unwrap_numeric_widening(operand);
        let operand_ty = self
            .observed
            .body
            .expr(raw_operand)
            .map(|expr| self.actualized_scalar_ty(expr.ty.get()))
            .ok_or_else(|| self.refuse(span, "missing unary operand"))?;
        if !is_scalar_primitive(operand_ty) {
            return Err(self.refuse(span, "a unary operation on a non-primitive operand"));
        }
        let TypeIdentity {
            classifier: Classifier::Class { class, .. },
            ..
        } = self.ty(operand_ty, span)?
        else {
            return Err(self.refuse(span, "a unary operation on a non-class operand"));
        };
        let operand_ir = self.expression(raw_operand)?;
        let ir_span = plugin_span(
            self.offsets,
            self.calls
                .get(span)
                .unwrap_or_else(|| self.calls.expanded_span(span)),
        );
        Ok(ExpressionIr {
            span: ir_span,
            kind: ExpressionKind::Call(Box::new(CallIr {
                callee: Callee::External(Box::new(CallableIdentity {
                    kind: CallableKind::Function {
                        name: fn_name.into(),
                    },
                    package: class.package,
                    classes: class.classes,
                    type_parameters: 0,
                    context_parameters: Vec::new(),
                    extension_receiver: None,
                    value_parameters: Vec::new(),
                })),
                origin: CallOrigin::None,
                ty: self.ty(result_ty, span)?,
                type_arguments: Vec::new(),
                arguments: vec![Some(operand_ir)],
            })),
        })
    }

    /// `x in c` is `c.contains(x)`, and `x !in c` is `not` over that call.
    pub(super) fn containment(
        &mut self,
        call: &FirCall,
        negated: bool,
        span: Span,
    ) -> Result<ExpressionIr, Refusal> {
        if arguments_reordered(&self.written_arguments(&call.arguments)) {
            return Err(self.refuse(span, "an `in` check whose operands are reordered"));
        }
        let ir_span = plugin_span(self.offsets, self.calls.expanded_span(span));
        let origin = if negated {
            CallOrigin::NotIn
        } else {
            CallOrigin::In
        };
        let mut contains = self.call(call, Ty::Boolean, span)?;
        contains.origin = origin;
        let contains = ExpressionIr {
            span: ir_span,
            kind: ExpressionKind::Call(Box::new(contains)),
        };
        Ok(if negated {
            ExpressionIr {
                span: ir_span,
                kind: ExpressionKind::Call(Box::new(boolean_not_call(contains, origin))),
            }
        } else {
            contains
        })
    }

    /// `a..b` and `a..<b` over a range class the compiler builds itself: kotlinc's IR keeps the
    /// call of the declaration the operator selected.
    pub(super) fn range(
        &mut self,
        operation: FirRangeOperation,
        operands: [FirExprId; 2],
        declaration: Option<ExternalCallableId>,
        ty: Ty,
        span: Span,
    ) -> Result<ExpressionIr, Refusal> {
        let origin = match operation {
            FirRangeOperation::Through => CallOrigin::Range,
            FirRangeOperation::OpenEnd => CallOrigin::RangeUntil,
            other => return Err(self.refuse(span, format!("the range operation {other:?}"))),
        };
        let Some(declaration) = declaration else {
            return Err(self.refuse(span, "a range built by no declaration"));
        };
        // A written `a.rangeTo(b)` is an ordinary call, from the name on. The range of
        // `x in a..b` is built at the membership's own origin.
        let (written, origin) = match self.calls.get(span) {
            Some(called) => (called, CallOrigin::None),
            None => {
                let written = self
                    .calls
                    .membership_range(span)
                    .unwrap_or_else(|| self.calls.expanded_span(span));
                (written, origin)
            }
        };
        let ir_span = plugin_span(self.offsets, written);
        let receiver = self.receiver_class(operands[0], span)?;
        let (callee, layout) = self.external_callee(declaration, Some(receiver), span)?;
        if layout.values != 1 || layout.type_parameters != 0 {
            return Err(self.refuse(span, "a range built by a generic declaration"));
        }
        let arguments = operands
            .iter()
            .map(|&operand| self.expression(operand).map(Some))
            .collect::<Result<Vec<_>, _>>()?;
        Ok(ExpressionIr {
            span: ir_span,
            kind: ExpressionKind::Call(Box::new(CallIr {
                callee,
                origin,
                ty: self.ty(ty, span)?,
                type_arguments: Vec::new(),
                arguments,
            })),
        })
    }

    pub(super) fn equality_operator(
        &mut self,
        operation: FirBinaryOperation,
        mode: EqualityMode,
        lhs: FirExprId,
        rhs: FirExprId,
        span: Span,
    ) -> Result<ExpressionIr, Refusal> {
        let (origin, wrap_not) = match operation {
            FirBinaryOperation::Equal => (CallOrigin::Eqeq, false),
            FirBinaryOperation::NotEqual => (CallOrigin::Excleq, true),
            other => return Err(self.refuse(span, format!("the equality operation {other:?}"))),
        };
        let operand = |expr: FirExprId| -> Result<Ty, Refusal> {
            self.observed
                .body
                .expr(expr)
                .map(|node| node.ty.get())
                .ok_or_else(|| self.refuse(span, "missing equality operand"))
        };
        let operands = (operand(lhs)?, operand(rhs)?);
        let lhs_ir = self.expression(lhs)?;
        let rhs_ir = self.expression(rhs)?;
        let ir_span = plugin_span(self.offsets, self.calls.expanded_span(span));
        let eq_call =
            self.equality_call(mode, operands, origin, (lhs_ir, rhs_ir), ir_span, span)?;
        Ok(if wrap_not {
            ExpressionIr {
                span: ir_span,
                kind: ExpressionKind::Call(Box::new(boolean_not_call(eq_call, origin))),
            }
        } else {
            eq_call
        })
    }

    /// The `EQEQ` or `ieee754equals` intrinsic call comparing `operands` of the types `types`.
    pub(super) fn equality_call(
        &mut self,
        mode: EqualityMode,
        types: (Ty, Ty),
        origin: CallOrigin,
        operands: (ExpressionIr, ExpressionIr),
        ir_span: krusty_plugin_api::ir::Span,
        span: Span,
    ) -> Result<ExpressionIr, Refusal> {
        let (fn_name, value_parameters) = match mode {
            EqualityMode::Ieee754 => {
                let scalar = |ty: Ty| -> Result<Ty, Refusal> {
                    let ty = self
                        .actualized_scalar_ty(ty)
                        .scalar_value_repr()
                        .ok_or_else(|| self.refuse(span, "missing floating equality operand"))?;
                    if !matches!(ty, Ty::Float | Ty::Double) {
                        return Err(self.refuse(
                            span,
                            format!("IEEE-754 equality on non-floating operand {ty:?}"),
                        ));
                    }
                    Ok(ty)
                };
                let lhs_scalar = scalar(types.0)?;
                let rhs_scalar = scalar(types.1)?;
                if lhs_scalar != rhs_scalar {
                    return Err(
                        self.refuse(span, "IEEE-754 equality between differing operand types")
                    );
                }
                let mut param_ty = self.ty(lhs_scalar, span)?;
                param_ty.nullable = true;
                ("ieee754equals", vec![param_ty.clone(), param_ty])
            }
            EqualityMode::Structural | EqualityMode::Primitive => {
                ("EQEQ", vec![any_nullable_type(), any_nullable_type()])
            }
        };
        Ok(ExpressionIr {
            span: ir_span,
            kind: ExpressionKind::Call(Box::new(CallIr {
                callee: Callee::External(Box::new(CallableIdentity {
                    kind: CallableKind::Function {
                        name: fn_name.into(),
                    },
                    package: "kotlin.internal.ir".into(),
                    classes: Vec::new(),
                    type_parameters: 0,
                    context_parameters: Vec::new(),
                    extension_receiver: None,
                    value_parameters,
                })),
                origin,
                ty: bool_type(),
                type_arguments: Vec::new(),
                arguments: vec![Some(operands.0), Some(operands.1)],
            })),
        })
    }

    pub(super) fn binary_operator(
        &mut self,
        operation: FirBinaryOperation,
        lhs: FirExprId,
        rhs: FirExprId,
        result_ty: Ty,
        span: Span,
    ) -> Result<ExpressionIr, Refusal> {
        let ir_span = plugin_span(self.offsets, self.calls.expanded_span(span));
        match operation {
            FirBinaryOperation::ReferentialEqual | FirBinaryOperation::ReferentialNotEqual => {
                let lhs_ir = self.expression(lhs)?;
                let rhs_ir = self.expression(rhs)?;
                let (origin, wrap_not) = match operation {
                    FirBinaryOperation::ReferentialEqual => (CallOrigin::Eqeqeq, false),
                    FirBinaryOperation::ReferentialNotEqual => (CallOrigin::Excleqeq, true),
                    _ => unreachable!(),
                };
                let eq_call = ExpressionIr {
                    span: ir_span,
                    kind: ExpressionKind::Call(Box::new(CallIr {
                        callee: Callee::External(Box::new(CallableIdentity {
                            kind: CallableKind::Function {
                                name: "EQEQEQ".into(),
                            },
                            package: "kotlin.internal.ir".into(),
                            classes: Vec::new(),
                            type_parameters: 0,
                            context_parameters: Vec::new(),
                            extension_receiver: None,
                            value_parameters: vec![any_nullable_type(), any_nullable_type()],
                        })),
                        origin,
                        ty: bool_type(),
                        type_arguments: Vec::new(),
                        arguments: vec![Some(lhs_ir), Some(rhs_ir)],
                    })),
                };
                Ok(if wrap_not {
                    ExpressionIr {
                        span: ir_span,
                        kind: ExpressionKind::Call(Box::new(boolean_not_call(eq_call, origin))),
                    }
                } else {
                    eq_call
                })
            }
            FirBinaryOperation::Equal | FirBinaryOperation::NotEqual => {
                Err(self.refuse(span, "structural equality without a checked equality mode"))
            }
            FirBinaryOperation::Less
            | FirBinaryOperation::LessOrEqual
            | FirBinaryOperation::Greater
            | FirBinaryOperation::GreaterOrEqual => {
                let lhs_ty = self
                    .observed
                    .body
                    .expr(lhs)
                    .map(|expr| expr.ty.get())
                    .ok_or_else(|| self.refuse(span, "missing comparison operand"))?;
                let rhs_ty = self
                    .observed
                    .body
                    .expr(rhs)
                    .map(|expr| expr.ty.get())
                    .ok_or_else(|| self.refuse(span, "missing comparison operand"))?;
                if lhs_ty != rhs_ty {
                    return Err(self.refuse(span, "a comparison between differing operand types"));
                }
                let param_ty = self.ty(lhs_ty, span)?;
                let lhs_ir = self.expression(lhs)?;
                let rhs_ir = self.expression(rhs)?;
                self.relational_ir_call(operation, param_ty, lhs_ir, rhs_ir, span)
            }
            FirBinaryOperation::BooleanAnd => {
                let lhs_ir = self.expression(lhs)?;
                let rhs_ir = self.expression(rhs)?;
                Ok(and_when(ir_span, lhs_ir, rhs_ir))
            }
            FirBinaryOperation::BooleanOr => {
                let lhs_ir = self.expression(lhs)?;
                let rhs_ir = self.expression(rhs)?;
                Ok(or_when(ir_span, lhs_ir, rhs_ir))
            }
            FirBinaryOperation::Add
            | FirBinaryOperation::Subtract
            | FirBinaryOperation::Multiply
            | FirBinaryOperation::Divide
            | FirBinaryOperation::Remainder
            | FirBinaryOperation::BitwiseAnd
            | FirBinaryOperation::BitwiseOr
            | FirBinaryOperation::BitwiseXor
            | FirBinaryOperation::ShiftLeft
            | FirBinaryOperation::ShiftRight
            | FirBinaryOperation::UnsignedShiftRight => {
                let (fn_name, op_origin) = match operation {
                    FirBinaryOperation::Add => ("plus", Some(CallOrigin::Plus)),
                    FirBinaryOperation::Subtract => ("minus", Some(CallOrigin::Minus)),
                    FirBinaryOperation::Multiply => ("times", Some(CallOrigin::Mul)),
                    FirBinaryOperation::Divide => ("div", Some(CallOrigin::Div)),
                    FirBinaryOperation::Remainder => ("rem", Some(CallOrigin::Perc)),
                    FirBinaryOperation::BitwiseAnd => ("and", None),
                    FirBinaryOperation::BitwiseOr => ("or", None),
                    FirBinaryOperation::BitwiseXor => ("xor", None),
                    FirBinaryOperation::ShiftLeft => ("shl", None),
                    FirBinaryOperation::ShiftRight => ("shr", None),
                    FirBinaryOperation::UnsignedShiftRight => ("ushr", None),
                    _ => unreachable!(),
                };
                let lhs_raw = self.unwrap_numeric_widening(lhs);
                let rhs_raw = self.unwrap_numeric_widening(rhs);
                let lhs_ty = self
                    .observed
                    .body
                    .expr(lhs_raw)
                    .map(|expr| self.actualized_scalar_ty(expr.ty.get()))
                    .ok_or_else(|| self.refuse(span, "missing binary lhs operand"))?;
                let rhs_ty = self
                    .observed
                    .body
                    .expr(rhs_raw)
                    .map(|expr| self.actualized_scalar_ty(expr.ty.get()))
                    .ok_or_else(|| self.refuse(span, "missing binary rhs operand"))?;
                if !is_scalar_primitive(lhs_ty) || !is_scalar_primitive(rhs_ty) {
                    return Err(self.refuse(span, "a binary operation on a non-primitive operand"));
                }
                let TypeIdentity {
                    classifier:
                        Classifier::Class {
                            class: lhs_class, ..
                        },
                    ..
                } = self.ty(lhs_ty, span)?
                else {
                    return Err(self.refuse(span, "a binary operation on a non-class operand"));
                };
                let rhs_param = self.ty(rhs_ty, span)?;
                let lhs_ir = self.expression(lhs_raw)?;
                let rhs_ir = self.expression(rhs_raw)?;
                let (call_span, origin) = if let Some(written) = self.calls.get(span) {
                    (plugin_span(self.offsets, written), CallOrigin::None)
                } else {
                    (ir_span, op_origin.unwrap_or(CallOrigin::None))
                };
                Ok(ExpressionIr {
                    span: call_span,
                    kind: ExpressionKind::Call(Box::new(CallIr {
                        callee: Callee::External(Box::new(CallableIdentity {
                            kind: CallableKind::Function {
                                name: fn_name.into(),
                            },
                            package: lhs_class.package,
                            classes: lhs_class.classes,
                            type_parameters: 0,
                            context_parameters: Vec::new(),
                            extension_receiver: None,
                            value_parameters: vec![rhs_param],
                        })),
                        origin,
                        ty: self.ty(result_ty, span)?,
                        type_arguments: Vec::new(),
                        arguments: vec![Some(lhs_ir), Some(rhs_ir)],
                    })),
                })
            }
        }
    }

    pub(super) fn string_plus_call(
        &mut self,
        call: &FirCall,
        operator: bool,
        result_ty: Ty,
        span: Span,
    ) -> Result<ExpressionIr, Refusal> {
        let [FirCallArgument::Expression {
            parameter: 0,
            value: rhs,
            conversion: rhs_conv,
        }] = call.arguments.as_ref()
        else {
            return Err(self.refuse(span, "unsupported `String.plus` arguments"));
        };
        let rhs_ir = self.converted(*rhs, *rhs_conv, span)?;
        let (recv_ir, callee) = match (&call.dispatch_receiver, &call.extension_receiver) {
            (Some(recv), None) => (
                self.converted(recv.value, recv.conversion, span)?,
                CallableIdentity {
                    kind: CallableKind::Function {
                        name: "plus".into(),
                    },
                    package: "kotlin".into(),
                    classes: vec!["String".into()],
                    type_parameters: 0,
                    context_parameters: Vec::new(),
                    extension_receiver: None,
                    value_parameters: vec![any_nullable_type()],
                },
            ),
            (None, Some(recv)) => (
                self.converted(recv.value, recv.conversion, span)?,
                CallableIdentity {
                    kind: CallableKind::Function {
                        name: "plus".into(),
                    },
                    package: "kotlin".into(),
                    classes: Vec::new(),
                    type_parameters: 0,
                    context_parameters: Vec::new(),
                    extension_receiver: Some(kotlin_simple_type("String", true)),
                    value_parameters: vec![any_nullable_type()],
                },
            ),
            _ => return Err(self.refuse(span, "unsupported `String.plus` receiver")),
        };
        let (ir_span, origin) = if operator {
            (
                plugin_span(self.offsets, self.calls.expanded_span(span)),
                CallOrigin::Plus,
            )
        } else {
            let Some(written) = self.calls.get(span) else {
                return Err(self.refuse(span, "a call not written as a call"));
            };
            (plugin_span(self.offsets, written), CallOrigin::None)
        };
        Ok(ExpressionIr {
            span: ir_span,
            kind: ExpressionKind::Call(Box::new(CallIr {
                callee: Callee::External(Box::new(callee)),
                origin,
                ty: self.ty(result_ty, span)?,
                type_arguments: Vec::new(),
                arguments: vec![Some(recv_ir), Some(rhs_ir)],
            })),
        })
    }

    pub(super) fn comparison_call(
        &mut self,
        operation: FirBinaryOperation,
        call: &FirCall,
        span: Span,
    ) -> Result<ExpressionIr, Refusal> {
        let expanded = self.calls.expanded_span(span);
        let ir_span = plugin_span(self.offsets, expanded);
        let (_, origin) = self.relational_spec(operation, span)?;
        let compare_call = if let FirCallTarget::Intrinsic {
            operation:
                FirIntrinsic::PrimitiveCompare {
                    operand,
                    direct_relational,
                },
            ..
        } = &call.target
        {
            let (lhs, rhs, rhs_conv, lhs_ty, rhs_ty) =
                self.primitive_compare_operands(call, span)?;
            if *direct_relational
                && operand.get().is_numeric()
                && lhs_ty != Ty::Char
                && rhs_ty != Ty::Char
            {
                let param_ty = self.ty(operand.get(), span)?;
                let lhs_ir = self.converted(lhs.value, lhs.conversion, span)?;
                let rhs_ir = self.converted(rhs, rhs_conv, span)?;
                return self.relational_ir_call(operation, param_ty, lhs_ir, rhs_ir, span);
            }
            self.primitive_compare_to_call(operand.get(), call, origin, span)?
        } else {
            let mut compare_call = self.call(call, Ty::Int, span)?;
            compare_call.origin = origin;
            compare_call
        };

        let cmp_ir = ExpressionIr {
            span: ir_span,
            kind: ExpressionKind::Call(Box::new(compare_call)),
        };
        let zero = ExpressionIr {
            span: ir_span,
            kind: ExpressionKind::Constant(Constant::Int(0)),
        };
        self.relational_ir_call(operation, int_type(), cmp_ir, zero, span)
    }

    fn primitive_compare_operands<'c>(
        &self,
        call: &'c FirCall,
        span: Span,
    ) -> Result<
        (
            &'c crate::fir::FirReceiver,
            FirExprId,
            Option<FirConversion>,
            Ty,
            Ty,
        ),
        Refusal,
    > {
        let Some(lhs) = &call.dispatch_receiver else {
            return Err(self.refuse(span, "missing primitive comparison receiver"));
        };
        let [FirCallArgument::Expression {
            parameter: 0,
            value: rhs,
            conversion: rhs_conv,
        }] = call.arguments.as_ref()
        else {
            return Err(self.refuse(span, "unsupported primitive comparison arguments"));
        };
        let lhs_ty = self
            .observed
            .body
            .expr(lhs.value)
            .map(|expr| self.actualized_scalar_ty(expr.ty.get()))
            .ok_or_else(|| self.refuse(span, "missing primitive comparison receiver"))?;
        let rhs_ty = self
            .observed
            .body
            .expr(*rhs)
            .map(|expr| self.actualized_scalar_ty(expr.ty.get()))
            .ok_or_else(|| self.refuse(span, "missing primitive comparison argument"))?;
        Ok((lhs, *rhs, *rhs_conv, lhs_ty, rhs_ty))
    }

    pub(super) fn primitive_compare_to_call(
        &mut self,
        operand: Ty,
        call: &FirCall,
        origin: CallOrigin,
        span: Span,
    ) -> Result<CallIr, Refusal> {
        let (lhs, rhs, rhs_conv, lhs_ty, rhs_ty) = self.primitive_compare_operands(call, span)?;
        let (owner_ty, param_ty, lhs_ir, rhs_ir) =
            if is_scalar_primitive(lhs_ty) && is_scalar_primitive(rhs_ty) {
                (
                    lhs_ty,
                    rhs_ty,
                    self.expression(lhs.value)?,
                    self.expression(rhs)?,
                )
            } else {
                (
                    operand,
                    operand,
                    self.converted(lhs.value, lhs.conversion, span)?,
                    self.converted(rhs, rhs_conv, span)?,
                )
            };
        let TypeIdentity {
            classifier: Classifier::Class { class, .. },
            ..
        } = self.ty(owner_ty, span)?
        else {
            return Err(self.refuse(span, "non-class primitive compareTo receiver"));
        };
        let param_identity = self.ty(param_ty, span)?;
        Ok(CallIr {
            callee: Callee::External(Box::new(CallableIdentity {
                kind: CallableKind::Function {
                    name: "compareTo".into(),
                },
                package: class.package,
                classes: class.classes,
                type_parameters: 0,
                context_parameters: Vec::new(),
                extension_receiver: None,
                value_parameters: vec![param_identity],
            })),
            origin,
            ty: int_type(),
            type_arguments: Vec::new(),
            arguments: vec![Some(lhs_ir), Some(rhs_ir)],
        })
    }

    fn relational_spec(
        &self,
        operation: FirBinaryOperation,
        span: Span,
    ) -> Result<(&'static str, CallOrigin), Refusal> {
        Ok(match operation {
            FirBinaryOperation::Less => ("less", CallOrigin::Lt),
            FirBinaryOperation::LessOrEqual => ("lessOrEqual", CallOrigin::Lteq),
            FirBinaryOperation::Greater => ("greater", CallOrigin::Gt),
            FirBinaryOperation::GreaterOrEqual => ("greaterOrEqual", CallOrigin::Gteq),
            other => return Err(self.refuse(span, format!("the comparison operation {other:?}"))),
        })
    }

    fn relational_ir_call(
        &self,
        operation: FirBinaryOperation,
        param_ty: TypeIdentity,
        lhs_ir: ExpressionIr,
        rhs_ir: ExpressionIr,
        span: Span,
    ) -> Result<ExpressionIr, Refusal> {
        let ir_span = plugin_span(self.offsets, self.calls.expanded_span(span));
        let (fn_name, origin) = self.relational_spec(operation, span)?;
        Ok(ExpressionIr {
            span: ir_span,
            kind: ExpressionKind::Call(Box::new(CallIr {
                callee: Callee::External(Box::new(CallableIdentity {
                    kind: CallableKind::Function {
                        name: fn_name.into(),
                    },
                    package: "kotlin.internal.ir".into(),
                    classes: Vec::new(),
                    type_parameters: 0,
                    context_parameters: Vec::new(),
                    extension_receiver: None,
                    value_parameters: vec![param_ty.clone(), param_ty],
                })),
                origin,
                ty: bool_type(),
                type_arguments: Vec::new(),
                arguments: vec![Some(lhs_ir), Some(rhs_ir)],
            })),
        })
    }

    fn unwrap_numeric_widening(&self, mut id: FirExprId) -> FirExprId {
        while let Some(FirExprKind::ImplicitConversion {
            value,
            conversion:
                FirConversion {
                    kind: FirConversionKind::NumericWidening { .. },
                    ..
                },
        }) = self.observed.body.expr(id).map(|expr| &expr.kind)
        {
            id = *value;
        }
        id
    }
}

fn boolean_not_call(receiver: ExpressionIr, origin: CallOrigin) -> CallIr {
    CallIr {
        callee: Callee::External(Box::new(CallableIdentity {
            kind: CallableKind::Function { name: "not".into() },
            package: "kotlin".into(),
            classes: vec!["Boolean".into()],
            type_parameters: 0,
            context_parameters: Vec::new(),
            extension_receiver: None,
            value_parameters: Vec::new(),
        })),
        origin,
        ty: bool_type(),
        type_arguments: Vec::new(),
        arguments: vec![Some(receiver)],
    }
}

pub(super) fn is_scalar_primitive(ty: Ty) -> bool {
    ty.is_numeric() || ty == Ty::Char || ty == Ty::Boolean
}

pub(super) fn kotlin_simple_type(name: &str, nullable: bool) -> TypeIdentity {
    TypeIdentity {
        classifier: Classifier::Class {
            class: ClassName {
                package: "kotlin".into(),
                classes: vec![name.into()],
            },
            arguments: Vec::new(),
        },
        nullable,
        annotations: Vec::new(),
    }
}

pub(super) fn bool_type() -> TypeIdentity {
    kotlin_simple_type("Boolean", false)
}

pub(super) fn int_type() -> TypeIdentity {
    kotlin_simple_type("Int", false)
}

pub(super) fn any_nullable_type() -> TypeIdentity {
    kotlin_simple_type("Any", true)
}

pub(super) fn bool_const(span: krusty_plugin_api::ir::Span, value: bool) -> ExpressionIr {
    ExpressionIr {
        span,
        kind: ExpressionKind::Constant(Constant::Boolean(value)),
    }
}

/// `lhs && rhs` as kotlinc's IR writes it.
pub(super) fn and_when(
    span: krusty_plugin_api::ir::Span,
    lhs: ExpressionIr,
    rhs: ExpressionIr,
) -> ExpressionIr {
    let rhs_span = rhs.span;
    // A guard's `&&` is at the condition it guards, and its first branch reaches the guard.
    let reaches = krusty_plugin_api::ir::Span {
        start: span.start,
        end: span.end.max(rhs_span.end),
    };
    ExpressionIr {
        span,
        kind: ExpressionKind::When(Box::new(WhenIr {
            ty: bool_type(),
            origin: WhenOrigin::AndAnd,
            branches: vec![
                BranchIr {
                    span: reaches,
                    condition: lhs,
                    result: rhs,
                },
                BranchIr {
                    span: rhs_span,
                    condition: bool_const(rhs_span, true),
                    result: bool_const(rhs_span, false),
                },
            ],
        })),
    }
}

/// `lhs || rhs` as kotlinc's IR writes it.
pub(super) fn or_when(
    span: krusty_plugin_api::ir::Span,
    lhs: ExpressionIr,
    rhs: ExpressionIr,
) -> ExpressionIr {
    let lhs_span = lhs.span;
    let rhs_span = rhs.span;
    ExpressionIr {
        span,
        kind: ExpressionKind::When(Box::new(WhenIr {
            ty: bool_type(),
            origin: WhenOrigin::OrOr,
            branches: vec![
                BranchIr {
                    span: lhs_span,
                    condition: lhs,
                    result: bool_const(lhs_span, true),
                },
                BranchIr {
                    span: rhs_span,
                    condition: bool_const(rhs_span, true),
                    result: rhs,
                },
            ],
        })),
    }
}
