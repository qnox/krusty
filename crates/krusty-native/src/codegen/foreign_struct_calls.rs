//! A C call that passes or returns a struct by value (`CValue<S>`).
//!
//! The call stays an ordinary dependency call through checking. A target that asks for this
//! ([`krusty::backend::CommonIrPreparation::target_calls`]) rewrites each emitted call of a direct
//! C function with a `CValue` parameter or result into [`IrCheckedOperation::ForeignStructCall`].
//! The struct bytes cross the C ABI through scratch memory the lowering allocates: an argument is
//! written there by the stdlib's own `CValue.write(location)` and a result is read back by
//! `CPointed.readValue(size, align)`. Both are ordinary calls built here, so the dependency
//! inventory roots them like any other call, and the lowering only moves the bytes between that
//! memory and the registers or the stack the C ABI names.

use krusty::backend::target_calls::TargetCallFacts;
use krusty::ir::{Callee, ExprId, IrCheckedOperation, IrConst, IrExpr, IrFile, IrRuntimeFunction};
use krusty::types::Ty;

fn c_value_class(ty: Ty) -> Option<krusty::types::TypeName> {
    ty.non_null()
        .nominal_classifier()
        .filter(|class| class.matches("kotlinx/cinterop/CValue"))
}

pub(super) fn is_c_value(ty: Ty) -> bool {
    c_value_class(ty).is_some()
}

/// The struct class `S` of a `CValue<S>`.
fn struct_class(ty: Ty) -> Option<krusty::types::TypeName> {
    c_value_class(ty)?;
    ty.non_null()
        .type_args()
        .first()?
        .non_null()
        .nominal_classifier()
}

fn external_call(
    ir: &mut IrFile,
    function: &IrRuntimeFunction,
    receiver: ExprId,
    receiver_ty: Ty,
    args: Vec<ExprId>,
    result: Ty,
    struct_type: Ty,
) -> ExprId {
    let expression = ir.add_expr(IrExpr::Call {
        callee: Box::new(Callee::External {
            delegated_forwarder: None,
            target: function.function,
            default_provider: None,
            params: function.parameters[1..].to_vec(),
            ret: result,
            substitutions: vec![krusty::ir::IrCheckedSubstitution::dependency_argument(
                function.function,
                0,
                struct_type,
            )],
            defaults: Vec::new(),
            extension_receiver_parameter: None,
            operator: None,
        }),
        dispatch_receiver: Some(receiver),
        args,
    });
    ir.set_logical_type(expression, result);
    ir.ext_call_source_receiver.insert(expression, receiver_ty);
    expression
}

/// A call that passes or returns a `CValue`: the expression to rewrite, what it calls, the address
/// of the C function when it goes through a pointer, and its checked signature.
pub(super) struct StructCall {
    pub expression: ExprId,
    pub target: krusty::fir::ExternalCallableId,
    pub pointer: Option<ExprId>,
    pub params: Vec<Ty>,
    pub ret: Ty,
    pub args: Vec<ExprId>,
}

pub fn realize(ir: &mut IrFile, facts: &TargetCallFacts<'_>) -> Result<(), String> {
    let Some(bridge) = facts.struct_bridge else {
        return Ok(());
    };
    realize_static_entries(ir, facts, bridge)?;
    let mut roots = krusty::ir::emitted_body_roots(ir);
    roots.extend(krusty::backend::enums::emitted_use_roots(ir));
    let mut seen = krusty::fx_hash::HashSet::default();
    let mut calls = Vec::new();
    for root in roots {
        for expression in krusty::ir::value_namespace_expressions(ir, root) {
            if !seen.insert(expression) {
                continue;
            }
            let IrExpr::Call {
                callee,
                dispatch_receiver: None,
                args,
            } = ir.expr(expression)
            else {
                continue;
            };
            let Callee::External {
                target,
                params,
                ret,
                defaults,
                ..
            } = &**callee
            else {
                continue;
            };
            if defaults.is_empty() && facts.foreign_struct_targets.contains(target) {
                calls.push((expression, *target, params.clone(), *ret, args.clone()));
            }
        }
    }
    for (expression, target, params, ret, args) in calls {
        let call = StructCall {
            expression,
            target,
            pointer: None,
            params,
            ret,
            args,
        };
        rewrite_struct_call(ir, facts, bridge, call)?;
    }
    Ok(())
}

/// Rewrites the call `expression` of `target` (a direct C function, or `invoke` through the
/// address `pointer` holds) that passes or returns a `CValue`.
pub(super) fn rewrite_struct_call(
    ir: &mut IrFile,
    facts: &TargetCallFacts<'_>,
    bridge: &krusty::backend::target_calls::StructBridge,
    call: StructCall,
) -> Result<(), String> {
    let StructCall {
        expression,
        target,
        pointer,
        params,
        ret,
        args,
    } = call;
    let native_pointer = bridge.write.parameters[1];
    let slot = ir.next_value_slot();
    let mut result_slot = None;
    let mut argument_writes = Vec::with_capacity(args.len());
    for (argument, parameter) in args.iter().zip(&params) {
        if c_value_class(*parameter).is_none() {
            argument_writes.push(None);
            continue;
        }
        let location = ir.add_expr(IrExpr::GetValue(slot));
        ir.set_logical_type(location, native_pointer);
        argument_writes.push(Some(external_call(
            ir,
            &bridge.write,
            *argument,
            *parameter,
            vec![location],
            Ty::Unit,
            parameter.non_null().type_args()[0],
        )));
    }
    let result_read = match struct_class(ret) {
        None => None,
        Some(class) => {
            let layout = facts
                .classifiers
                .c_struct_layout(class)
                .ok_or_else(|| format!("`{}` has no C struct layout", class.render()))?;
            // The scratch memory is the struct itself: an interop struct class is its address,
            // which `readValue` reads through the `CPointed` it is.
            let struct_type = ret.non_null().type_args()[0];
            let read_slot = slot + 1;
            result_slot = Some(read_slot);
            let location = ir.add_expr(IrExpr::GetValue(read_slot));
            ir.set_logical_type(location, struct_type);
            let size = ir.add_expr(IrExpr::Const(IrConst::Long(i64::from(layout.size))));
            ir.set_logical_type(size, Ty::Long);
            let align = ir.add_expr(IrExpr::Const(IrConst::Int(layout.align as i32)));
            ir.set_logical_type(align, Ty::Int);
            Some(external_call(
                ir,
                &bridge.read_value,
                location,
                struct_type,
                vec![size, align],
                ret,
                ret.non_null().type_args()[0],
            ))
        }
    };
    ir.exprs[expression as usize] =
        IrExpr::Checked(Box::new(IrCheckedOperation::ForeignStructCall {
            target,
            pointer,
            arguments: args,
            parameters: params,
            result: ret,
            slot,
            result_slot,
            argument_writes,
            result_read,
        }));
    ir.set_logical_type(expression, ret);
    Ok(())
}

/// Each `staticCFunction` over a function that takes or returns a `CValue` becomes a
/// `StaticCStructEntry`: the entry receives the struct's bytes from C, so the calls that build the
/// `CValue` from them and write the returned one back are made here, over locals the lowering sets.
fn realize_static_entries(
    ir: &mut IrFile,
    facts: &TargetCallFacts<'_>,
    bridge: &krusty::backend::target_calls::StructBridge,
) -> Result<(), String> {
    let mut roots = krusty::ir::emitted_body_roots(ir);
    roots.extend(krusty::backend::enums::emitted_use_roots(ir));
    let mut seen = krusty::fx_hash::HashSet::default();
    let mut calls = Vec::new();
    for root in roots {
        for expression in krusty::ir::value_namespace_expressions(ir, root) {
            if !seen.insert(expression) {
                continue;
            }
            let IrExpr::Call {
                callee,
                dispatch_receiver: None,
                args,
            } = ir.expr(expression)
            else {
                continue;
            };
            let Callee::External { target, ret, .. } = &**callee else {
                continue;
            };
            let [function] = args.as_slice() else {
                continue;
            };
            if !facts.static_c_function_targets.contains(target) {
                continue;
            }
            let Some(krusty::types::TyKind::Fun(signature)) =
                ir.checked_type(*function).map(|ty| ty.non_null().kind())
            else {
                continue;
            };
            if signature
                .params
                .iter()
                .chain([&signature.ret])
                .any(|ty| c_value_class(*ty).is_some())
            {
                calls.push((
                    expression,
                    *target,
                    *ret,
                    *function,
                    signature.params.clone(),
                    signature.ret,
                ));
            }
        }
    }
    let native_pointer = bridge.write.parameters[1];
    for (expression, target, result, function, parameters, function_result) in calls {
        let mut next = ir.next_value_slot();
        let mut reads = Vec::with_capacity(parameters.len());
        for parameter in &parameters {
            let Some(class) = struct_class(*parameter) else {
                reads.push(None);
                continue;
            };
            let layout = facts
                .classifiers
                .c_struct_layout(class)
                .ok_or_else(|| format!("`{}` has no C struct layout", class.render()))?;
            let struct_type = parameter.non_null().type_args()[0];
            let local = next;
            next += 1;
            let location = ir.add_expr(IrExpr::GetValue(local));
            ir.set_logical_type(location, struct_type);
            let size = ir.add_expr(IrExpr::Const(IrConst::Long(i64::from(layout.size))));
            ir.set_logical_type(size, Ty::Long);
            let align = ir.add_expr(IrExpr::Const(IrConst::Int(layout.align as i32)));
            ir.set_logical_type(align, Ty::Int);
            let read = external_call(
                ir,
                &bridge.read_value,
                location,
                struct_type,
                vec![size, align],
                *parameter,
                struct_type,
            );
            reads.push(Some(krusty::ir::IrStructReceive { local, read }));
        }
        let returned = if c_value_class(function_result).is_some() {
            let struct_type = function_result.non_null().type_args()[0];
            let (object_local, pointer_local) = (next, next + 1);
            let object = ir.add_expr(IrExpr::GetValue(object_local));
            ir.set_logical_type(object, function_result);
            let pointer = ir.add_expr(IrExpr::GetValue(pointer_local));
            ir.set_logical_type(pointer, native_pointer);
            let write = external_call(
                ir,
                &bridge.write,
                object,
                function_result,
                vec![pointer],
                Ty::Unit,
                struct_type,
            );
            Some(krusty::ir::IrStructReturn {
                object_local,
                pointer_local,
                write,
            })
        } else {
            None
        };
        ir.exprs[expression as usize] =
            IrExpr::Checked(Box::new(IrCheckedOperation::StaticCStructEntry {
                target,
                function,
                result,
                parameters,
                function_result,
                reads,
                returned,
            }));
        ir.set_logical_type(expression, result);
    }
    Ok(())
}
