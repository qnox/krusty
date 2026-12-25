//! A call through a C function pointer: `kotlinx.cinterop.invoke` of a `CPointer<CFunction<…>>`.
//!
//! kotlinc's interop lowering reads the C signature from the type arguments the call binds the
//! function type's parameters and result to, and calls through the pointer's address. The call
//! stays an ordinary dependency call through checking and inline specialization, which binds those
//! type arguments like any other call's. A target that asks for this
//! ([`krusty::backend::CommonIrPreparation::target_calls`]) rewrites each emitted call of that
//! exact declaration into [`IrCheckedOperation::IndirectCCall`]. A use whose type arguments are
//! still reified parameters of an inline template stays for its call site's specialization.

use krusty::backend::target_calls::TargetCallFacts;
use krusty::ir::{Callee, IrCheckedOperation, IrExpr, IrFile};
use krusty::types::Ty;

pub fn realize(ir: &mut IrFile, facts: &TargetCallFacts<'_>) -> Result<(), String> {
    if facts.c_function_invoke_targets.is_empty() {
        return Ok(());
    }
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
                dispatch_receiver: Some(pointer),
                args,
            } = ir.expr(expression)
            else {
                continue;
            };
            let Callee::External {
                target,
                substitutions,
                ..
            } = &**callee
            else {
                continue;
            };
            if !facts.c_function_invoke_targets.contains(target) {
                continue;
            }
            // The function type's parameters, then its result, by the ordinal of the type
            // parameter each substitution binds.
            let mut types: Vec<Option<Ty>> = vec![None; args.len() + 1];
            for substitution in substitutions {
                if let krusty::fir::FirTypeParameterRef::External { ordinal, .. } =
                    substitution.parameter
                {
                    if let Some(slot) = types.get_mut(ordinal as usize) {
                        *slot = Some(substitution.value);
                    }
                }
            }
            let Some(types) = types.into_iter().collect::<Option<Vec<_>>>() else {
                continue;
            };
            // A reified parameter of an inline template waits for its call site.
            if types.iter().any(|ty| ty.non_null().is_ty_param()) {
                continue;
            }
            let (result, parameters) = types
                .split_last()
                .expect("one type per argument and a result");
            calls.push((
                expression,
                *target,
                *pointer,
                args.clone(),
                parameters.to_vec(),
                *result,
            ));
        }
    }
    for (expression, target, pointer, arguments, parameters, result) in calls {
        // A struct crossing the call goes through the same scratch-memory bridge a direct C call
        // uses.
        let crosses_struct = parameters
            .iter()
            .chain([&result])
            .any(|ty| super::foreign_struct_calls::is_c_value(*ty));
        if let (true, Some(bridge)) = (crosses_struct, facts.struct_bridge) {
            let call = super::foreign_struct_calls::StructCall {
                expression,
                target,
                pointer: Some(pointer),
                params: parameters,
                ret: result,
                args: arguments,
            };
            super::foreign_struct_calls::rewrite_struct_call(ir, facts, bridge, call)?;
            continue;
        }
        ir.exprs[expression as usize] =
            IrExpr::Checked(Box::new(IrCheckedOperation::IndirectCCall {
                target,
                pointer,
                arguments,
                parameters,
                result,
            }));
        ir.set_logical_type(expression, result);
    }
    Ok(())
}
