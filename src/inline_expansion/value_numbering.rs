//! Value numbering across an inline boundary: the value indices an expression names, and their
//! rebasing from the inline function's numbering into its caller's.

use crate::fx_hash::HashSet;

use crate::ir::{ExprId, IrCheckedOperation, IrExpr, IrFile, IrWhenOrigin};

/// The value indices `expression` declares, reads or writes.
pub(crate) fn value_indices(expression: &IrExpr) -> Vec<u32> {
    match expression {
        IrExpr::GetValue(index)
        | IrExpr::SetValue { var: index, .. }
        | IrExpr::Variable { index, .. } => vec![*index],
        IrExpr::Try { catches, .. } => catches.iter().map(|catch| catch.var).collect(),
        IrExpr::Checked(checked_op)
            if let IrCheckedOperation::RangeLoop { variable, .. } = &**checked_op =>
        {
            vec![*variable]
        }
        IrExpr::When {
            origin: IrWhenOrigin::SafeCallGuard { guarded_local, .. },
            ..
        } => vec![*guarded_local],
        _ => Vec::new(),
    }
}

/// Add `root` and every expression below it to `marked`.
pub(crate) fn mark_subtree(ir: &crate::ir::IrFile, root: ExprId, marked: &mut HashSet<ExprId>) {
    let mut pending = vec![root];
    while let Some(expression) = pending.pop() {
        if !marked.insert(expression) {
            continue;
        }
        crate::ir::for_each_child(&ir.exprs, expression, &mut |child| pending.push(child));
    }
}

fn rebase_index(
    index: &mut u32,
    parameter_count: u32,
    operands: &[Option<u32>],
    local_slot: &dyn Fn(u32) -> Option<u32>,
) -> Option<()> {
    *index = if *index < parameter_count {
        // A parameter with no slot is one an inline lambda supplies. Every reference to it was
        // replaced by that lambda before rebasing, so reaching one here is a reference the
        // replacement did not see and the expansion cannot be completed.
        operands.get(*index as usize).copied().flatten()?
    } else {
        local_slot(*index)?
    };
    Some(())
}

/// Renumber the values `expression` names from the inline function's numbering into its
/// caller's: parameter `i` to `operands[i]`, and each local after the parameters to the slot
/// `local_slot` assigns it.
pub(crate) fn rebase_values(
    expression: &mut IrExpr,
    parameter_count: u32,
    operands: &[Option<u32>],
    local_slot: &dyn Fn(u32) -> Option<u32>,
) -> Option<()> {
    match expression {
        IrExpr::GetValue(index)
        | IrExpr::SetValue { var: index, .. }
        | IrExpr::Variable { index, .. } => {
            rebase_index(index, parameter_count, operands, local_slot)?
        }
        IrExpr::Try { catches, .. } => {
            for catch in catches {
                rebase_index(&mut catch.var, parameter_count, operands, local_slot)?;
            }
        }
        IrExpr::Checked(checked_op) => {
            if let IrCheckedOperation::RangeLoop { variable, .. } = &mut **checked_op {
                rebase_index(variable, parameter_count, operands, local_slot)?;
            }
        }
        IrExpr::When {
            origin: IrWhenOrigin::SafeCallGuard { guarded_local, .. },
            ..
        } => {
            rebase_index(guarded_local, parameter_count, operands, local_slot)?;
        }
        _ => {}
    }
    Some(())
}

/// Move a lambda's independently numbered value-producing body into its enclosing callable.
/// Captures and lambda parameters map to already-evaluated outer slots; lambda-local slots are
/// packed above the enclosing body's current temporary high-water mark. Nested lambda bodies retain
/// their own numbering, while their capture operands are remapped with the surrounding expression.
pub(crate) fn rehome_inline_body_values(
    ir: &mut IrFile,
    root: ExprId,
    formal_slots: &[u32],
    local_base: u32,
) -> Option<u32> {
    fn mapped(index: u32, formal_slots: &[u32], local_base: u32) -> Option<(u32, u32)> {
        if let Some(slot) = formal_slots.get(index as usize) {
            return Some((*slot, 0));
        }
        let local = index.checked_sub(formal_slots.len() as u32)?;
        Some((local_base.checked_add(local)?, local.checked_add(1)?))
    }

    fn visit(
        ir: &mut IrFile,
        expression: ExprId,
        formal_slots: &[u32],
        local_base: u32,
        local_count: &mut u32,
        visited: &mut crate::fx_hash::HashSet<ExprId>,
    ) -> Option<()> {
        if !visited.insert(expression) {
            return Some(());
        }
        match &mut ir.exprs[expression as usize] {
            IrExpr::GetValue(index) => {
                let (mapped, count) = mapped(*index, formal_slots, local_base)?;
                *index = mapped;
                *local_count = (*local_count).max(count);
            }
            IrExpr::SetValue { var, .. } | IrExpr::Variable { index: var, .. } => {
                let (mapped, count) = mapped(*var, formal_slots, local_base)?;
                *var = mapped;
                *local_count = (*local_count).max(count);
            }
            IrExpr::Try { catches, .. } => {
                for catch in catches {
                    let (mapped, count) = mapped(catch.var, formal_slots, local_base)?;
                    catch.var = mapped;
                    *local_count = (*local_count).max(count);
                }
            }
            IrExpr::Checked(checked_op) => {
                if let crate::ir::IrCheckedOperation::RangeLoop { variable, .. } = &mut **checked_op
                {
                    let (mapped, count) = mapped(*variable, formal_slots, local_base)?;
                    *variable = mapped;
                    *local_count = (*local_count).max(count);
                }
            }
            IrExpr::When {
                origin: IrWhenOrigin::SafeCallGuard { guarded_local, .. },
                ..
            } => {
                let (mapped, count) = mapped(*guarded_local, formal_slots, local_base)?;
                *guarded_local = mapped;
                *local_count = (*local_count).max(count);
            }
            _ => {}
        }
        if let IrExpr::Lambda { captures, .. } = &ir.exprs[expression as usize] {
            let captures = captures.clone();
            for capture in captures {
                visit(ir, capture, formal_slots, local_base, local_count, visited)?;
            }
            return Some(());
        }
        let mut children = Vec::new();
        crate::ir::for_each_child(&ir.exprs, expression, &mut |child| children.push(child));
        for child in children {
            visit(ir, child, formal_slots, local_base, local_count, visited)?;
        }
        Some(())
    }

    let mut local_count = 0;
    visit(
        ir,
        root,
        formal_slots,
        local_base,
        &mut local_count,
        &mut crate::fx_hash::HashSet::default(),
    )?;
    Some(local_count)
}

#[cfg(test)]
mod value_rebasing_tests {
    use super::{rebase_values, value_indices};
    use crate::fir::FirRangeOperation;
    use crate::ir::{IrCheckedOperation, IrExpr};
    use crate::types::Ty;

    #[test]
    fn a_checked_range_loop_reserves_and_rebases_its_declared_value() {
        let mut expression = IrExpr::Checked(Box::new(IrCheckedOperation::RangeLoop {
            variable: 4,
            variable_name: Some("element".into()),
            destructuring_container: false,
            variable_ty: Ty::Int,
            counter: Ty::Int,
            source: crate::ir::IrProgressionSource::Literal {
                operation: FirRangeOperation::Until,
                start: 0,
                end: 1,
            },
            unsigned_compare: None,
            body: 2,
            label: "loop".to_string(),
            with_index: None,
        }));

        assert_eq!(value_indices(&expression), vec![4]);
        assert_eq!(
            rebase_values(&mut expression, 2, &[], &|index| Some(index + 18)),
            Some(())
        );
        assert_eq!(value_indices(&expression), vec![22]);
    }
}
