//! Decoding of plugin-produced local lambda expressions (`FunctionExpressionIr`).

use krusty_plugin_api::ir::{
    BodyIr, ExpressionIr, ExpressionKind, FunctionExpressionIr, StatementIr,
};

use crate::fir_lower::{
    captured_value_parameter_identity, create_lambda_expression, finalize_lambda_bodies,
    next_local_class_name_ordinal, record_lambda_origin, record_lambda_provenance, LambdaBodySpec,
    LambdaExprSpec, LambdaOriginSpec,
};
use crate::ir::{
    EnclosingDeclaration, ExprId, FnParamInfo, IrCapturedDeclaration, IrCapturingCallable, IrExpr,
    IrFunction, IrLambdaForm, IrLocalClassNameProvenance, IrLocalClassNameRoot,
    IrParameterIdentity,
};
use crate::plugin_ir::ty_from_identity;
use crate::types::{Ty, TyKind, Visibility};

use super::{BodyDecoder, ScopedLocal};

impl BodyDecoder<'_, '_> {
    pub(super) fn function_expression(
        &mut self,
        lambda: &FunctionExpressionIr,
    ) -> Result<(ExprId, Ty), String> {
        let fn_ty = ty_from_identity(&lambda.ty, self.platform)?;
        let ret_ty = ty_from_identity(&lambda.return_type, self.platform)?;
        let TyKind::Fun(signature) = fn_ty.kind() else {
            return Err("plugin IR produced a function expression without a function type".into());
        };
        if signature.suspend || signature.has_receiver || signature.context_count != 0 {
            return Err("plugin IR produced a suspend or receiver function expression".into());
        }
        if signature.params.len() != lambda.parameters.len() {
            return Err(format!(
                "plugin IR lambda has {} parameters for `{}` parameters in its type",
                lambda.parameters.len(),
                signature.params.len()
            ));
        }

        let mut own_param_tys = Vec::with_capacity(lambda.parameters.len());
        let mut own_identities = Vec::with_capacity(lambda.parameters.len());
        for (idx, param) in lambda.parameters.iter().enumerate() {
            let param_ty = ty_from_identity(&param.ty, self.platform)?;
            self.require_assignable(
                signature.params[idx],
                param_ty,
                &format!("typed lambda parameter `{}`", param.name),
            )?;
            own_param_tys.push(param_ty);
            own_identities.push(IrParameterIdentity::source(param.name.as_str()));
        }
        self.require_assignable(ret_ty, signature.ret, "typed lambda return type")?;

        let outer_len = self.values.len();
        let captured_wire_slots = collect_outer_captures(&lambda.body, outer_len)?;
        let mut captured_locals = Vec::with_capacity(captured_wire_slots.len());
        let mut child_values: Vec<Option<ScopedLocal>> = vec![None; outer_len];
        let mut impl_params = Vec::with_capacity(captured_wire_slots.len() + own_param_tys.len());
        let mut param_identities =
            Vec::with_capacity(captured_wire_slots.len() + own_identities.len());

        for (capture_ordinal, &wire_slot) in captured_wire_slots.iter().enumerate() {
            let outer_local = self
                .values
                .get(wire_slot as usize)
                .and_then(|local| local.as_ref())
                .ok_or_else(|| format!("plugin IR lambda captured unknown slot {wire_slot}"))?
                .clone();
            if outer_local.mutable {
                return Err(format!(
                    "plugin IR lambda captured mutable outer local `{}`",
                    outer_local.name
                ));
            }
            let capture_slot = capture_ordinal as u32;
            impl_params.push(outer_local.ty);
            param_identities.push(captured_value_parameter_identity(
                Some(outer_local.name.clone()),
                capture_slot,
                if outer_local.is_parameter {
                    IrCapturedDeclaration::Parameter
                } else {
                    IrCapturedDeclaration::Variable
                },
                IrCapturingCallable::Lambda,
                None,
            ));
            child_values[wire_slot as usize] = Some(ScopedLocal {
                ir_slot: capture_slot,
                ty: outer_local.ty,
                mutable: false,
                is_parameter: true,
                name: outer_local.name.clone(),
            });
            captured_locals.push(outer_local);
        }

        for (param_idx, (param, param_ty)) in
            lambda.parameters.iter().zip(own_param_tys).enumerate()
        {
            let ir_slot = (captured_wire_slots.len() + param_idx) as u32;
            impl_params.push(param_ty);
            child_values.push(Some(ScopedLocal {
                ir_slot,
                ty: param_ty,
                mutable: false,
                is_parameter: true,
                name: param.name.clone(),
            }));
        }
        param_identities.extend(own_identities);

        let unit_as_value = ret_ty == Ty::Unit;
        let impl_ret = if unit_as_value {
            Ty::obj("kotlin/Unit")
        } else {
            ret_ty
        };
        let impl_name = format!(
            "plugin_lambda_{}_{}",
            self.owner.raw(),
            self.ir.functions.len()
        );
        let param_count = impl_params.len();
        let impl_fn = self.ir.add_fun(IrFunction {
            name: impl_name,
            params: impl_params,
            ret: impl_ret,
            body: None,
            is_static: true,
            dispatch_receiver: None,
            param_checks: vec![None; param_count],
        });
        self.ir.set_method_visibility(impl_fn, Visibility::Private);
        self.ir.facts_mut(impl_fn).params = Some(FnParamInfo::identities(param_identities));

        record_lambda_origin(
            self.ir,
            impl_fn,
            LambdaOriginSpec {
                lexical_owner: None,
                enclosing_name: self.enclosing_name.clone(),
                binding_name: None,
                implementation_name: self.enclosing_name.clone(),
                receiver_parameter: None,
                label: None,
                form: IrLambdaForm::Literal,
                explicit_suspend: false,
                restricted_receiver: false,
                result_spelling: Default::default(),
            },
        );
        let segments = vec![self.enclosing_name.clone()];
        let class_ordinal = next_local_class_name_ordinal(
            self.ir,
            IrLocalClassNameRoot::Source(self.source),
            None,
            &segments,
        );
        let mut parents = Vec::with_capacity(1 + self.parent_lambdas);
        parents.push(EnclosingDeclaration::Function(self.enclosing_name.clone()));
        parents.extend(std::iter::repeat_n(
            EnclosingDeclaration::Lambda,
            self.parent_lambdas,
        ));
        let class_provenance = Some(IrLocalClassNameProvenance {
            source: IrLocalClassNameRoot::Source(self.source),
            lexical_owner: None,
            segments: segments.into_boxed_slice(),
            ordinal: Some(class_ordinal),
            parents: parents.into_boxed_slice(),
        });
        record_lambda_provenance(self.ir, impl_fn, class_provenance, Vec::new(), Vec::new());

        let mut child_decoder = BodyDecoder {
            ir: self.ir,
            callables: self.callables,
            file_idx: self.file_idx,
            source: self.source,
            owner: self.owner,
            enclosing_name: self.enclosing_name.clone(),
            parent_lambdas: self.parent_lambdas + 1,
            return_type: ret_ty,
            platform: self.platform,
            index: self.index,
            templates: self.templates.clone(),
            encoded: self.encoded,
            line_starts: self.line_starts.clone(),
            values: child_values,
            next_ir_slot: param_count as u32,
        };
        let roots = child_decoder.statements(&lambda.body)?;
        let ends_with_return = lambda.body.statements.last().is_some_and(|statement| {
            matches!(
                statement,
                StatementIr::Expression(ExpressionIr {
                    kind: ExpressionKind::Return(_),
                    ..
                })
            )
        });
        let inline_body = finalize_lambda_bodies(
            self.ir,
            LambdaBodySpec {
                function: impl_fn,
                roots,
                result: ret_ty,
                implicit_return: ret_ty == Ty::Unit && !ends_with_return,
                unit_as_value,
                origin: crate::fir::OriginId::from_raw(self.owner.raw()),
            },
        )
        .map_err(|failure| format!("failed to finalize plugin lambda body: {failure:?}"))?;

        let captures = captured_locals
            .into_iter()
            .map(|local| {
                let expr = self.ir.add_expr(IrExpr::GetValue(local.ir_slot));
                self.ir.set_logical_type(expr, local.ty);
                expr
            })
            .collect();

        let arity = u8::try_from(lambda.parameters.len())
            .map_err(|_| "plugin IR lambda has too many parameters".to_string())?;
        let expr = create_lambda_expression(
            self.ir,
            LambdaExprSpec {
                function: impl_fn,
                arity,
                captures,
                inline_body,
                own_parameters_from: captured_wire_slots.len() as u32,
                inferred_result: Some(ret_ty),
            },
        );
        self.ir.set_logical_type(expr, fn_ty);
        Ok((expr, fn_ty))
    }
}

fn collect_outer_captures(body: &BodyIr, outer_len: usize) -> Result<Vec<u32>, String> {
    let mut captures = Vec::new();
    for statement in &body.statements {
        collect_in_statement(statement, outer_len, &mut captures)?;
    }
    Ok(captures)
}

fn collect_in_statement(
    statement: &StatementIr,
    outer_len: usize,
    captures: &mut Vec<u32>,
) -> Result<(), String> {
    match statement {
        StatementIr::Variable(variable) => {
            if let Some(init) = &variable.initializer {
                collect_in_expr(init, outer_len, captures)?;
            }
            Ok(())
        }
        StatementIr::Expression(expression) => collect_in_expr(expression, outer_len, captures),
    }
}

fn collect_in_expr(
    expression: &ExpressionIr,
    outer_len: usize,
    captures: &mut Vec<u32>,
) -> Result<(), String> {
    match &expression.kind {
        ExpressionKind::Constant(_) | ExpressionKind::GetObject(_) => Ok(()),
        ExpressionKind::GetValue(slot) | ExpressionKind::GetImplicitArgument(slot) => {
            if (slot.0 as usize) < outer_len && !captures.contains(&slot.0) {
                captures.push(slot.0);
            }
            Ok(())
        }
        ExpressionKind::SetValue { value, to } => {
            if (value.0 as usize) < outer_len {
                return Err(format!(
                    "plugin IR lambda mutated captured outer local slot {}",
                    value.0
                ));
            }
            collect_in_expr(to, outer_len, captures)
        }
        ExpressionKind::Return(inner) | ExpressionKind::Throw(inner) => {
            collect_in_expr(inner, outer_len, captures)
        }
        ExpressionKind::Call(call) => {
            for arg in call.arguments.iter().flatten() {
                collect_in_expr(arg, outer_len, captures)?;
            }
            Ok(())
        }
        ExpressionKind::Block(block) => {
            for stmt in &block.statements {
                collect_in_statement(stmt, outer_len, captures)?;
            }
            Ok(())
        }
        ExpressionKind::StringConcatenation(parts) => {
            for part in parts {
                collect_in_expr(part, outer_len, captures)?;
            }
            Ok(())
        }
        ExpressionKind::FunctionExpression(nested) => {
            for stmt in &nested.body.statements {
                collect_in_statement(stmt, outer_len, captures)?;
            }
            Ok(())
        }
        ExpressionKind::When(when) => {
            for branch in &when.branches {
                collect_in_expr(&branch.condition, outer_len, captures)?;
                collect_in_expr(&branch.result, outer_len, captures)?;
            }
            Ok(())
        }
        ExpressionKind::Try(try_expr) => {
            collect_in_expr(&try_expr.try_result, outer_len, captures)?;
            for catch in &try_expr.catches {
                if let Some(init) = &catch.parameter.initializer {
                    collect_in_expr(init, outer_len, captures)?;
                }
                collect_in_expr(&catch.result, outer_len, captures)?;
            }
            if let Some(finally) = &try_expr.finally {
                collect_in_expr(finally, outer_len, captures)?;
            }
            Ok(())
        }
    }
}
