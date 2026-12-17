//! JVM parameter storage for adapters over contravariantly projected SAM methods.
//!
//! Checked FIR and common IR retain the function's logical input type (`String` for
//! `Sink<in String>`). The JVM implementation method selected by `LambdaMetafactory` receives the
//! abstract declaration's erased slot instead (`Object` for `Sink<T>.accept(T)`). This pass commits
//! only those recorded contravariant parameters to that physical representation.

use krusty::ir::{ExprId, IrExpr, IrFile, NullCheck};
use krusty::jvm::physical_type::ir_ty_to_jvm;

pub(super) fn realize(ir: &mut IrFile) {
    let adapters = ir
        .exprs
        .iter()
        .filter_map(|expression| {
            let IrExpr::Lambda {
                impl_fn,
                captures,
                sam: Some(target),
                ..
            } = expression
            else {
                return None;
            };
            target
                .contravariant_parameters
                .iter()
                .any(|parameter| *parameter)
                .then(|| {
                    (
                        *impl_fn,
                        captures.len(),
                        target.contravariant_parameters.clone(),
                        target.declared_parameters.clone(),
                    )
                })
        })
        .collect::<Vec<_>>();

    for (implementation, captures, contravariant, declared) in adapters {
        let function = ir
            .functions
            .get_mut(implementation as usize)
            .expect("a SAM adapter names its implementation function");
        assert_eq!(
            contravariant.len(),
            declared.len(),
            "a SAM capture flag is recorded for every declared parameter"
        );
        assert_eq!(
            function.params.len(),
            captures + declared.len(),
            "a SAM adapter implementation contains its captures and method parameters"
        );
        let mut widened = Vec::new();
        for (ordinal, projected) in contravariant.into_iter().enumerate() {
            if projected {
                let slot = captures + ordinal;
                let erased = krusty::jvm::bridge_erasure::bridge_erasure(declared[ordinal]);
                if ir_ty_to_jvm(&function.params[slot]) != ir_ty_to_jvm(&erased) {
                    widened.push((slot as u32, erased));
                }
                function.params[slot] = erased;
            }
        }
        let body = function.body;
        spill_checked_widened_parameters(ir, body, &widened);
    }
}

/// kotlinc checks an implicit not-null cast over a read of a stable binding in place only while
/// the binding holds the checked type. A parameter the SAM declaration widened to its erased slot
/// (`Object` for `Comparator<in T>.compare(T, T)`) is copied to a temporary of that slot first:
/// `aload; astore; aload; checkNotNull; aload`, and only the yielded read narrows it. Common
/// lowering reuses the stable read because the widening is this backend's representation choice.
fn spill_checked_widened_parameters(
    ir: &mut IrFile,
    body: Option<ExprId>,
    widened: &[(u32, krusty::types::Ty)],
) {
    let Some(root) = body.filter(|_| !widened.is_empty()) else {
        return;
    };
    let mut blocks = Vec::new();
    let mut free = widened.iter().map(|(slot, _)| slot + 1).max().unwrap_or(0);
    let mut pending = vec![root];
    let mut seen = std::collections::HashSet::new();
    while let Some(expression) = pending.pop() {
        if !seen.insert(expression) {
            continue;
        }
        match &ir.exprs[expression as usize] {
            IrExpr::GetValue(index)
            | IrExpr::SetValue { var: index, .. }
            | IrExpr::Variable { index, .. } => free = free.max(index + 1),
            IrExpr::Block {
                stmts,
                value: Some(result),
            } => {
                if let [assertion] = stmts.as_slice() {
                    blocks.push((expression, *assertion, *result));
                }
            }
            _ => {}
        }
        krusty::ir::for_each_child(&ir.exprs, expression, &mut |child| pending.push(child));
    }
    for (block, assertion, result) in blocks {
        let IrExpr::NotNullAssert {
            operand: checked,
            check: check @ NullCheck::Unnamed { .. },
        } = ir.exprs[assertion as usize].clone()
        else {
            continue;
        };
        let IrExpr::GetValue(slot) = ir.exprs[checked as usize] else {
            continue;
        };
        let (yielded, coercion) = match ir.exprs[result as usize] {
            IrExpr::GetValue(yielded) => (yielded, None),
            IrExpr::TypeOp { arg, .. } => match ir.exprs[arg as usize] {
                IrExpr::GetValue(yielded) => (yielded, Some(arg)),
                _ => continue,
            },
            _ => continue,
        };
        let Some((_, erased)) = widened.iter().find(|(parameter, _)| *parameter == slot) else {
            continue;
        };
        if yielded != slot {
            continue;
        }
        let temporary = free;
        free += 1;
        let source = ir.add_expr(IrExpr::GetValue(slot));
        let declaration = ir.add_expr(IrExpr::Variable {
            index: temporary,
            ty: *erased,
            init: Some(source),
            named: false,
        });
        ir.exprs[checked as usize] = IrExpr::GetValue(temporary);
        ir.exprs[assertion as usize] = IrExpr::NotNullAssert {
            operand: checked,
            check,
        };
        let read = coercion.unwrap_or(result);
        ir.exprs[read as usize] = IrExpr::GetValue(temporary);
        ir.binding_read_stability.remove(&checked);
        ir.binding_read_stability.remove(&read);
        let IrExpr::Block { stmts, .. } = &mut ir.exprs[block as usize] else {
            unreachable!("a collected check is owned by a block");
        };
        stmts.insert(0, declaration);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use krusty::ir::{IrFunction, IrSamMethod, IrSamTarget};
    use krusty::types::Ty;

    #[test]
    fn only_a_contravariant_parameter_takes_the_declarations_erased_slot() {
        let mut ir = IrFile::default();
        let implementation = ir.add_fun(IrFunction {
            name: "adapter".to_string(),
            params: vec![Ty::fun(vec![Ty::String], Ty::Unit), Ty::String, Ty::Int],
            ret: Ty::Unit,
            body: None,
            is_static: true,
            dispatch_receiver: None,
            param_checks: Vec::new(),
        });
        ir.add_expr(IrExpr::Lambda {
            impl_fn: implementation,
            arity: 2,
            captures: vec![0],
            sam: Some(Box::new(IrSamTarget {
                classifier: krusty::types::type_name("neutral/Sink"),
                method: "accept".to_string(),
                method_target: IrSamMethod::FunctionTypeInvoke,
                parameters: vec![Ty::String, Ty::Int],
                contravariant_parameters: vec![true, false],
                result: Ty::Unit,
                declared_parameters: vec![Ty::ty_param("T", Ty::obj("kotlin/Any")), Ty::Int],
                declared_result: Ty::Unit,
                interface_parameters: vec![Ty::String, Ty::Int],
                interface_result: Ty::Unit,
                context_count: 0,
                has_receiver: false,
                suspend: false,
                source_suspend: false,
                requires_object_dispatch: false,
                class_realization: false,
                overridden_results: Vec::new(),
                dispatch_methods: Vec::new(),
                default_methods: Vec::new(),
                function_adapter: false,
                wraps_function_value: true,
                nullable: false,
                kotlin_interface: false,
                parameter_identities: Vec::new(),
                type_parameters: Vec::new(),
                placement: krusty::ir::IrSamPlacement::ThisFile,
            })),
            inline_body: None,
        });

        realize(&mut ir);

        assert_eq!(
            ir.functions[implementation as usize].params,
            vec![
                Ty::fun(vec![Ty::String], Ty::Unit),
                Ty::obj("kotlin/Any"),
                Ty::Int,
            ]
        );
    }

    #[test]
    fn a_widened_parameters_unnamed_check_reads_a_temporary_of_the_erased_slot() {
        let mut ir = IrFile::default();
        let checked = ir.add_expr(IrExpr::GetValue(0));
        let assertion = ir.add_expr(IrExpr::NotNullAssert {
            operand: checked,
            check: NullCheck::Unnamed {
                site: krusty::ir::NullCheckSite::Value,
            },
        });
        let yielded = ir.add_expr(IrExpr::GetValue(0));
        let block = ir.add_expr(IrExpr::Block {
            stmts: vec![assertion],
            value: Some(yielded),
        });
        let erased = Ty::obj("kotlin/Any");

        spill_checked_widened_parameters(&mut ir, Some(block), &[(0, erased)]);

        let IrExpr::Block { stmts, value } = ir.expr(block).clone() else {
            panic!("the check stays a block");
        };
        assert_eq!(stmts.len(), 2);
        assert!(matches!(
            ir.expr(stmts[0]),
            IrExpr::Variable { index: 1, ty, init: Some(init), named: false }
                if *ty == erased && matches!(ir.expr(*init), IrExpr::GetValue(0))
        ));
        assert_eq!(stmts[1], assertion);
        assert!(matches!(ir.expr(checked), IrExpr::GetValue(1)));
        assert_eq!(value, Some(yielded));
        assert!(matches!(ir.expr(yielded), IrExpr::GetValue(1)));
    }
}
