//! Lowering of checked anonymous-object construction and its synthetic constructor inputs.

use crate::fx_hash::HashMap;

use super::{BodyLowering, FirLoweringFailure};
use crate::fir::{FirAnonymousObject, FirExprId, FirExprKind, ResolvedInterfaceDelegateSource};
use crate::ir::{ExprId, IrCapturedReceiver, IrConstructorCapture, IrCtorArg, IrExpr};
use crate::types::ContextParameterKind;

impl BodyLowering<'_> {
    pub(super) fn anonymous_object(
        &mut self,
        object: &FirAnonymousObject,
    ) -> Result<ExprId, FirLoweringFailure> {
        let (classifier, mut arguments) =
            self.prepare_captured_class(object.declaration, &object.captures)?;
        self.record_capture_order(
            object.declaration,
            object.captures.len(),
            &object.capture_order,
        )?;
        let header = self
            .index
            .classifier_header(object.declaration)
            .ok_or(FirLoweringFailure::MissingLocalClass(object.declaration))?;
        let mut delegates = Vec::with_capacity(object.delegate_arguments.len());
        for argument in &object.delegate_arguments {
            let resolved = header
                .interface_delegations
                .get(argument.delegation as usize)
                .ok_or(FirLoweringFailure::MissingLocalClass(object.declaration))?;
            let expected_parameter = arguments
                .len()
                .checked_add(delegates.len())
                .and_then(|parameter| u32::try_from(parameter).ok())
                .ok_or(FirLoweringFailure::ValueIdentityOverflow)?;
            if resolved.source
                != ResolvedInterfaceDelegateSource::SyntheticConstructorParameter(
                    expected_parameter,
                )
            {
                return Err(FirLoweringFailure::MissingLocalClass(object.declaration));
            }
            let ty = self
                .body
                .expr(argument.value)
                .ok_or(FirLoweringFailure::MissingExpression(argument.value))?
                .ty
                .get();
            delegates.push((self.expression(argument.value)?, ty));
        }
        let class = self
            .ir
            .checked_classifier_classes
            .get(&object.declaration)
            .copied()
            .ok_or(FirLoweringFailure::MissingLocalClass(object.declaration))?;
        self.settle_class_name(object.declaration, class);
        self.ir.classes[class as usize]
            .ctor_args
            .extend(delegates.iter().map(|(_, ty)| IrCtorArg {
                name: None,
                context_kind: ContextParameterKind::None,
                ty: *ty,
                declared_ty: None,
                is_field: false,
                field_index: None,
                has_default: false,
                is_vararg: false,
                type_param: None,
                check: None,
                anonymous_super_forward: None,
                capture: None,
                provenance: crate::ir::IrCtorParameterProvenance::Value,
                capture_identity: None,
            }));
        let delegate_count = u32::try_from(delegates.len())
            .map_err(|_| FirLoweringFailure::ValueIdentityOverflow)?;
        let class_decl = &mut self.ir.classes[class as usize];
        class_decl.decl_line = object.decl_line;
        class_decl.decl_start_line = object.decl_start_line;
        class_decl.decl_end_line = object.decl_end_line;
        class_decl.constructor_prefix_count = class_decl
            .constructor_prefix_count
            .checked_add(delegate_count)
            .ok_or(FirLoweringFailure::ValueIdentityOverflow)?;
        arguments.extend(delegates);

        for lines in &object.method_lines {
            let Some(function) = self
                .index
                .callable_for_declaration(lines.declaration)
                .and_then(|callable| {
                    self.ir
                        .checked_callable_functions
                        .get(&callable.id)
                        .copied()
                })
            else {
                continue;
            };
            let position = self.ir.function_position_mut(function);
            position.decl_line.get_or_insert(lines.decl_line);
            position.signature_line.get_or_insert(lines.signature_line);
            if lines.end_line != 0 {
                position.end_line.get_or_insert(lines.end_line);
            }
        }

        let mut forwards = Vec::with_capacity(object.super_arguments.len());
        for argument in &object.super_arguments {
            let ty = self
                .body
                .expr(argument.value)
                .ok_or(FirLoweringFailure::MissingExpression(argument.value))?
                .ty
                .get();
            forwards.push((
                argument.slot,
                argument.type_operator_shells,
                self.expression(argument.value)?,
                ty,
            ));
        }
        // A real expression is evaluated once into an unnamed temporary, then read as
        // `$super_call_param$N`. A bare enclosing `this` is already the dispatch receiver:
        // kotlinc passes that local straight through and names the constructor parameter
        // `$receiver`, with no extra store.
        let mut prelude = Vec::new();
        let mut forwarded_values = HashMap::default();
        let mut receiver_captures = HashMap::default();
        for argument in &object.super_arguments {
            if forwarded_values.contains_key(&argument.slot) {
                continue;
            }
            let Some((_, _, value, ty)) = forwards
                .iter()
                .find(|(slot, _, _, _)| *slot == argument.slot)
            else {
                continue;
            };
            if let Some(capture) = self.enclosing_receiver_forward(argument.value, *value) {
                forwarded_values.insert(argument.slot, *value);
                receiver_captures.insert(argument.slot, capture);
                continue;
            }
            let temporary = self.allocate_temporary();
            prelude.push(self.ir.add_expr(IrExpr::Variable {
                index: temporary,
                ty: *ty,
                init: Some(*value),
                named: false,
            }));
            forwarded_values.insert(argument.slot, self.ir.add_expr(IrExpr::GetValue(temporary)));
        }
        // Keep forwarded parameters in source evaluation order so `$super_call_param$N` and
        // construction-site arguments match kotlinc; `anonymous_super_forwards` maps each
        // superclass slot back to its forwarded constructor parameter index.
        if !forwards.is_empty() {
            let start = u32::try_from(self.ir.classes[class as usize].ctor_args.len())
                .map_err(|_| FirLoweringFailure::ValueIdentityOverflow)?;
            for (offset, (slot, shells, _, ty)) in forwards.iter().enumerate() {
                let offset =
                    u32::try_from(offset).map_err(|_| FirLoweringFailure::ValueIdentityOverflow)?;
                let parameter = start
                    .checked_add(offset)
                    .ok_or(FirLoweringFailure::ValueIdentityOverflow)?;
                let ordinal = offset
                    .checked_add(1)
                    .ok_or(FirLoweringFailure::ValueIdentityOverflow)?;
                self.ir
                    .anonymous_super_forwards
                    .insert((object.declaration, *slot), (parameter, *shells));
                self.ir.classes[class as usize].ctor_args.push(IrCtorArg {
                    name: None,
                    context_kind: ContextParameterKind::None,
                    ty: *ty,
                    declared_ty: None,
                    is_field: false,
                    field_index: None,
                    has_default: false,
                    is_vararg: false,
                    type_param: None,
                    check: None,
                    anonymous_super_forward: Some(ordinal),
                    capture: receiver_captures.remove(slot),
                    provenance: crate::ir::IrCtorParameterProvenance::Value,
                    capture_identity: None,
                });
            }
            let count = u32::try_from(forwards.len())
                .map_err(|_| FirLoweringFailure::ValueIdentityOverflow)?;
            let class_decl = &mut self.ir.classes[class as usize];
            class_decl.constructor_prefix_count = class_decl
                .constructor_prefix_count
                .checked_add(count)
                .ok_or(FirLoweringFailure::ValueIdentityOverflow)?;
        }

        let mut lowered_arguments = Vec::with_capacity(arguments.len() + forwards.len());
        let mut parameter_types = Vec::with_capacity(lowered_arguments.capacity());
        for (value, ty) in arguments {
            lowered_arguments.push(value);
            parameter_types.push(ty);
        }
        for (slot, _, _, ty) in &forwards {
            lowered_arguments.push(forwarded_values[slot]);
            parameter_types.push(*ty);
        }
        let construction = self.ir.add_expr(IrExpr::New {
            internal: classifier,
            args: lowered_arguments,
            ctor_params: Some(parameter_types),
            declared_params: None,
            ctor_desc: None,
            external_target: None,
            defaults: Box::new([]),
            default_prefix_count: 0,
        });
        // An anonymous object declares only its primary constructor. Naming it here keeps a copy
        // of the construction, whose parameter types an inline expansion substitutes, from being
        // matched to the constructor by those types.
        self.ir.construction_targets.insert(
            construction,
            crate::ir::IrConstructorTarget::UNRESTRICTED_PRIMARY,
        );
        Ok(if prelude.is_empty() {
            construction
        } else {
            self.ir.add_expr(IrExpr::Block {
                stmts: prelude,
                value: Some(construction),
            })
        })
    }

    /// A forwarded super argument that is the enclosing dispatch receiver, named `$receiver`.
    ///
    /// The lowered value must already be that receiver local. A lexical read, or a conversion that
    /// still emits a value of its own, keeps the ordinary temporary.
    fn enclosing_receiver_forward(
        &self,
        value: FirExprId,
        lowered: ExprId,
    ) -> Option<IrConstructorCapture> {
        if !matches!(self.ir.expr(lowered), IrExpr::GetValue(_)) {
            return None;
        }
        if self.ir.binding_read_stability.get(&lowered)
            != Some(&crate::ir::IrBindingStability::Stable)
        {
            return None;
        }
        let classifier = implicit_receiver_classifier(self.body, value)?;
        Some(IrConstructorCapture {
            source_name: "this".into(),
            receiver: Some(IrCapturedReceiver::Enclosing {
                classifier,
                owner: None,
            }),
            crossinline_parameter: None,
            inlined: false,
            shared_cell: false,
        })
    }
}

/// The classifier of a bare implicit receiver, through a conversion that lowered away.
fn implicit_receiver_classifier(
    body: &crate::fir::FirBody,
    value: FirExprId,
) -> Option<crate::types::TypeName> {
    let expression = body.expr(value)?;
    match &expression.kind {
        FirExprKind::ImplicitReceiver { .. } => expression.ty.get().non_null().obj_internal(),
        FirExprKind::ImplicitConversion { value, .. } => implicit_receiver_classifier(body, *value),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use crate::fir_lower::single_source_lowering::lower_source_from_set;
    use crate::ir::IrExpr;
    use crate::types::Ty;

    #[test]
    fn forwarded_super_arguments_stay_in_source_evaluation_order() {
        let ir = lower_source_from_set(
            &[(
                r#"
                fun makeLabel(): String = "OK"
                fun makeCount(): Int = 1
                open class Base(val count: Int, val label: String)
                fun make(): Base = object : Base(label = makeLabel(), count = makeCount()) {}
                "#,
                "Test",
            )],
            0,
        );
        let anonymous = ir
            .classes
            .iter()
            .find(|class| class.is_anonymous_object)
            .expect("anonymous class lowered");
        assert_eq!(
            anonymous
                .ctor_args
                .iter()
                .map(|arg| (arg.ty, arg.anonymous_super_forward))
                .collect::<Vec<_>>(),
            vec![(Ty::String, Some(1)), (Ty::Int, Some(2))],
        );
        assert_eq!(
            anonymous
                .super_args
                .iter()
                .map(|expr| match ir.expr(*expr) {
                    IrExpr::GetValue(index) => *index,
                    other => panic!("expected GetValue, got {other:?}"),
                })
                .collect::<Vec<_>>(),
            // Local 0 is `this`; `count` reads ctor parameter 1 (local 2) and `label` reads parameter 0 (local 1).
            vec![2, 1],
        );
    }
}
