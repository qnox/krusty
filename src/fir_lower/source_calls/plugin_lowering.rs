//! Entry points that lower plugin-introduced calls and operations through the ordinary
//! same-file and external call paths.

use super::*;

/// Lowers one plugin-introduced module call through [`BodyLowering::same_file_call`], publishing
/// cross-file callable headers and preserving argument boundaries, inline routes, suspend markers,
/// and receiver facts.
pub(crate) fn lower_plugin_module_call(
    index: &crate::fir::ResolvedModuleIndex,
    templates: &mut crate::fir_lower::dependency_templates::DependencyTemplateCache,
    ir: &mut crate::ir::IrFile,
    owner: crate::fir::DeclarationId,
    request: ModuleCallRequest<'_>,
) -> Option<Result<ExprId, FirLoweringFailure>> {
    if !ir.checked_callable_functions.contains_key(&request.target) {
        crate::fir_lower::module_declarations::publish_callable(index, ir, request.target).ok()?;
    }
    with_plugin_lowering(index, templates, ir, owner, |lowering| {
        lowering.same_file_call(SameFileCall {
            target: request.target,
            dispatch: request.dispatch,
            extension_receiver: request.extension_receiver,
            arguments: request.arguments,
            specialized_parameters: request.specialized_parameters,
            substitutions: request.substitutions,
            fake_override_siblings: &[],
            source_line: request.source_line,
        })
    })
}

/// Lowers one plugin-introduced external call through [`BodyLowering::external_call`], preserving
/// inline expansion, argument boundaries, override edges, default ordinals, and receiver facts.
pub(crate) fn lower_plugin_external_call(
    index: &crate::fir::ResolvedModuleIndex,
    templates: &mut crate::fir_lower::dependency_templates::DependencyTemplateCache,
    ir: &mut crate::ir::IrFile,
    owner: crate::fir::DeclarationId,
    request: ExternalCallRequest<'_>,
) -> Option<ExprId> {
    with_plugin_lowering(index, templates, ir, owner, |lowering| {
        lowering.external_call(request)
    })
}

/// Lowers a plugin-introduced unary builtin (`Boolean.not`, unary +/-, `inv`) through
/// [`BodyLowering::lower_unary_op`] and records its `IrBuiltinCall` provenance.
pub(crate) fn lower_plugin_unary(
    index: &crate::fir::ResolvedModuleIndex,
    templates: &mut crate::fir_lower::dependency_templates::DependencyTemplateCache,
    ir: &mut crate::ir::IrFile,
    owner: crate::fir::DeclarationId,
    operation: crate::fir::FirUnaryOperation,
    operand: (ExprId, Ty),
    result: Ty,
) -> ExprId {
    with_plugin_lowering(index, templates, ir, owner, |lowering| {
        if let Some(constant) = crate::fir_lower::constant_evaluation::fold_ir_unary(
            lowering.ir,
            operation,
            operand,
            result,
        ) {
            let expr = lowering.ir.add_expr(IrExpr::Const(constant));
            lowering.ir.set_logical_type(expr, result);
            return expr;
        }
        let (operand_id, operand_ty) = operand;
        let (operand_id, effective_ty) = if matches!(
            operation,
            crate::fir::FirUnaryOperation::Identity | crate::fir::FirUnaryOperation::Negate
        ) && operand_ty != result
        {
            let widened = lowering.lower_numeric_conversion(operand_id, result);
            lowering.ir.set_logical_type(widened, result);
            (widened, result)
        } else {
            (operand_id, operand_ty)
        };
        let expr = lowering.lower_unary_op(operation, operand_id, result);
        lowering.ir.set_logical_type(expr, result);
        lowering.ir.builtin_calls.insert(
            expr,
            crate::ir::IrBuiltinCall {
                kind: crate::ir::IrBuiltinCallKind::Unary(operation),
                result,
                operands: vec![effective_ty],
            },
        );
        expr
    })
}

/// Checked operands and operation metadata for a plugin-introduced primitive binary operator.
pub(crate) struct PluginBinaryRequest {
    pub(crate) operation: crate::fir::FirBinaryOperation,
    pub(crate) zero_divisor: Option<crate::ir::ZeroDivisorCheck>,
    pub(crate) lhs: (ExprId, Ty, Ty),
    pub(crate) rhs: (ExprId, Ty, Ty),
    pub(crate) result: Ty,
}

/// Lowers a plugin-introduced primitive binary builtin (arithmetic, bitwise, or shift) through
/// [`BodyLowering::lower_binary_op`] with operand widening and records `IrBuiltinCall` provenance.
pub(crate) fn lower_plugin_binary(
    index: &crate::fir::ResolvedModuleIndex,
    templates: &mut crate::fir_lower::dependency_templates::DependencyTemplateCache,
    ir: &mut crate::ir::IrFile,
    owner: crate::fir::DeclarationId,
    request: PluginBinaryRequest,
) -> ExprId {
    with_plugin_lowering(index, templates, ir, owner, |lowering| {
        if let Some(constant) = crate::fir_lower::constant_evaluation::fold_ir_binary(
            lowering.ir,
            request.operation,
            request.lhs,
            request.rhs,
            request.result,
        ) {
            let expr = lowering.ir.add_expr(IrExpr::Const(constant));
            lowering.ir.set_logical_type(expr, request.result);
            return expr;
        }
        let widen = |lowering: &mut BodyLowering<'_>, (id, actual, target): (ExprId, Ty, Ty)| {
            if actual == target {
                return id;
            }
            let converted = lowering.lower_numeric_conversion(id, target);
            lowering.ir.set_logical_type(converted, target);
            converted
        };
        let (_, _, lhs_target) = request.lhs;
        let (_, _, rhs_target) = request.rhs;
        let lhs_id = widen(lowering, request.lhs);
        let rhs_id = widen(lowering, request.rhs);
        let expr = lowering.lower_binary_op(
            request.operation,
            lhs_id,
            rhs_id,
            request.result,
            request.zero_divisor,
            false,
        );
        lowering.ir.set_logical_type(expr, request.result);
        lowering.ir.builtin_calls.insert(
            expr,
            crate::ir::IrBuiltinCall {
                kind: crate::ir::IrBuiltinCallKind::Binary(request.operation),
                result: request.result,
                operands: vec![lhs_target, rhs_target],
            },
        );
        expr
    })
}

/// Lowers a plugin-introduced `String.plus` / `String?.plus` call as a checked
/// [`IrExpr::StringConcat`] template node without inserting a `builtin_calls` provenance entry.
pub(crate) fn lower_plugin_string_plus(
    index: &crate::fir::ResolvedModuleIndex,
    templates: &mut crate::fir_lower::dependency_templates::DependencyTemplateCache,
    ir: &mut crate::ir::IrFile,
    owner: crate::fir::DeclarationId,
    lhs: (ExprId, Ty),
    rhs: (ExprId, Ty),
) -> ExprId {
    with_plugin_lowering(index, templates, ir, owner, |lowering| {
        if let Some(constant) = crate::fir_lower::constant_evaluation::fold_ir_binary(
            lowering.ir,
            crate::fir::FirBinaryOperation::Add,
            (lhs.0, lhs.1, lhs.1),
            (rhs.0, rhs.1, rhs.1),
            Ty::String,
        ) {
            let expr = lowering.ir.add_expr(IrExpr::Const(constant));
            lowering.ir.set_logical_type(expr, Ty::String);
            return expr;
        }
        let (lhs_id, lhs_ty) = lhs;
        let (rhs_id, rhs_ty) = rhs;
        lowering.ir.set_logical_type(lhs_id, lhs_ty);
        lowering.ir.set_logical_type(rhs_id, rhs_ty);
        let expr = lowering.ir.add_expr(IrExpr::StringConcat(
            vec![lhs_id, rhs_id],
            crate::ir::IrConcatForm::Template,
        ));
        lowering.ir.set_logical_type(expr, Ty::String);
        expr
    })
}

/// Lowers a plugin-introduced numeric conversion (`toInt`, `toLong`, etc.) through
/// [`BodyLowering::lower_numeric_conversion`] and records its `IrBuiltinCall` provenance.
pub(crate) fn lower_plugin_numeric_conversion(
    index: &crate::fir::ResolvedModuleIndex,
    templates: &mut crate::fir_lower::dependency_templates::DependencyTemplateCache,
    ir: &mut crate::ir::IrFile,
    owner: crate::fir::DeclarationId,
    operand: (ExprId, Ty),
    to: Ty,
) -> ExprId {
    with_plugin_lowering(index, templates, ir, owner, |lowering| {
        let (operand_id, operand_ty) = operand;
        let expr = lowering.lower_numeric_conversion(operand_id, to);
        lowering.ir.set_logical_type(expr, to);
        lowering.ir.builtin_calls.insert(
            expr,
            crate::ir::IrBuiltinCall {
                kind: crate::ir::IrBuiltinCallKind::NumericConversion,
                result: to,
                operands: vec![operand_ty],
            },
        );
        expr
    })
}

/// Lowers a plugin-introduced primitive `compareTo` call through [`BodyLowering::intrinsic_call`]
/// with operand widening through [`BodyLowering::lower_numeric_conversion`], recording its
/// `IrBuiltinCall` provenance.
pub(crate) fn lower_plugin_primitive_compare(
    index: &crate::fir::ResolvedModuleIndex,
    templates: &mut crate::fir_lower::dependency_templates::DependencyTemplateCache,
    ir: &mut crate::ir::IrFile,
    owner: crate::fir::DeclarationId,
    operand_ty: Ty,
    lhs: (ExprId, Ty),
    rhs: (ExprId, Ty),
) -> Option<ExprId> {
    let resolved_operand = ResolvedTy::new(operand_ty).ok()?;
    let resolved_int = ResolvedTy::new(Ty::Int).ok()?;
    with_plugin_lowering(index, templates, ir, owner, |lowering| {
        let widen = |lowering: &mut BodyLowering<'_>, (value, from): (ExprId, Ty)| {
            if from == operand_ty {
                return value;
            }
            let widened = lowering.lower_numeric_conversion(value, operand_ty);
            lowering.ir.set_logical_type(widened, operand_ty);
            widened
        };
        let lhs = widen(lowering, lhs);
        let rhs = widen(lowering, rhs);
        let fir_intrinsic = crate::fir::FirIntrinsic::PrimitiveCompare {
            operand: resolved_operand,
            direct_relational: false,
        };
        let args = [IrCheckedArgument::Expression {
            parameter: 0,
            value: rhs,
            context: Default::default(),
        }];
        let expr = lowering.intrinsic_call(IntrinsicCall {
            operation: crate::fir_lower::checked::lower_fir_intrinsic(&fir_intrinsic),
            receiver_ty: Some(resolved_operand),
            parameters: &[resolved_operand],
            result: resolved_int,
            dispatch_receiver: Some(lhs),
            extension_receiver: None,
            arguments: &args,
        })?;
        lowering.ir.set_logical_type(expr, Ty::Int);
        lowering.ir.builtin_calls.insert(
            expr,
            crate::ir::IrBuiltinCall {
                kind: crate::ir::IrBuiltinCallKind::Intrinsic,
                result: Ty::Int,
                operands: Vec::new(),
            },
        );
        Some(expr)
    })
}

/// Lowers one plugin-introduced dependency property read or write through
/// [`BodyLowering::external_property_access`].
pub(crate) fn lower_plugin_external_property_access(
    index: &crate::fir::ResolvedModuleIndex,
    templates: &mut crate::fir_lower::dependency_templates::DependencyTemplateCache,
    ir: &mut crate::ir::IrFile,
    owner: crate::fir::DeclarationId,
    request: ExternalPropertyRequest<'_>,
) -> Option<ExprId> {
    with_plugin_lowering(index, templates, ir, owner, |lowering| {
        lowering.external_property_access(request)
    })
}

fn with_plugin_lowering<T>(
    index: &crate::fir::ResolvedModuleIndex,
    templates: &mut crate::fir_lower::dependency_templates::DependencyTemplateCache,
    ir: &mut crate::ir::IrFile,
    owner: crate::fir::DeclarationId,
    lower: impl FnOnce(&mut BodyLowering<'_>) -> T,
) -> T {
    let body = crate::fir::FirBody::new(crate::fir::BodyOwnerId::from_raw(owner.raw()));
    let next_temporary = crate::inline_expansion::fresh_value_base(ir);
    let mut lowering = BodyLowering::new(
        &body,
        index,
        ir,
        false,
        crate::fir_lower::BodyScopes {
            capture_slots: Default::default(),
            local_callable_scopes: vec![Default::default()],
            published_local_callables: Default::default(),
        },
        templates,
    );
    lowering.next_temporary = next_temporary;
    lower(&mut lowering)
}
