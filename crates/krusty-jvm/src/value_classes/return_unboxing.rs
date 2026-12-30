//! Unboxing a value-class result at a function's return. A function declared to return `X`, or an
//! `X?` whose carrier holds null itself, returns the carrier; a tail that yields the box (the `!!`
//! of a safe call, a function value's `invoke` through the `FunctionN` `Object` slot) is unboxed.

use super::{unbox_wrap, unbox_wrap_nullable, ReprInputs};
use krusty::fx_hash::HashSet;
use krusty::ir::{ExprId, IrExpr, IrFile};
use krusty::types::TypeName;

/// Values returned non-locally from an inline lambda into the function that owns `body`.
///
/// The call that receives an inline lambda normally carries the enclosing function's return
/// representation adapter. A non-local `return` exits before that call produces a value, so its
/// own value must cross the same boundary. Checked return depth is the authoritative ownership
/// fact; walking retained `inline_body` edges follows only templates that execute in this frame.
fn non_local_inline_return_values(ir: &IrFile, body: ExprId) -> Vec<ExprId> {
    let mut values = Vec::new();
    let mut seen = HashSet::default();
    let mut pending = vec![(body, false)];
    while let Some((expression, in_inline_body)) = pending.pop() {
        if !seen.insert((expression, in_inline_body)) {
            continue;
        }
        if in_inline_body && ir.checked_return_depths.get(&expression) == Some(&0) {
            if let IrExpr::Return(Some(value)) = ir.expr(expression) {
                values.push(*value);
            }
        }
        match ir.expr(expression) {
            IrExpr::Lambda {
                captures,
                inline_body,
                ..
            } => {
                pending.extend(captures.iter().map(|&capture| (capture, in_inline_body)));
                pending.extend(inline_body.map(|body| (body, true)));
            }
            _ => krusty::ir::for_each_child(&ir.exprs, expression, &mut |child| {
                pending.push((child, in_inline_body))
            }),
        }
    }
    values
}

/// Unbox every value `body` hands back as its function's result: each `return` of this frame, a
/// guard clause as much as the tail, the non-local ones of its inline lambdas, and the tail.
pub(super) fn unbox_returns(
    ir: &mut IrFile,
    body: ExprId,
    x: TypeName,
    inputs: ReprInputs<'_>,
    null_slot: Option<u32>,
) {
    let returned = returned_values(ir, body);
    // A value one `return` handed back is also the tail when that `return` ends the body, and an
    // unboxed `kotlin.Result` still reads as one, so each value is adapted once.
    let mut adapted = HashSet::default();
    for value in returned {
        unbox_tail(ir, value, x, inputs, null_slot, &adapted);
        adapted.insert(value);
    }
    unbox_tail(ir, body, x, inputs, null_slot, &adapted);
}

/// Every value a `return` in `body` hands back from the function that owns it.
pub(super) fn returned_values(ir: &IrFile, body: ExprId) -> Vec<ExprId> {
    let mut returned = non_local_inline_return_values(ir, body);
    super::reference_returns::collect_returned_values(&ir.exprs, body, &mut returned);
    returned
}

/// At a function's return tail (recursing `return`/block tails), `unbox-impl` a BOXED `x` so it
/// matches the erased carrier return: `fun f(): Z = a?.foo()!!` returns the box. `null_slot` is set
/// for an `X?` return, whose box may be null: it is unboxed through that temporary behind a null
/// check, as kotlinc's safe `unbox-impl` call (`dup; ifnull`) after temporary elimination.
fn unbox_tail(
    ir: &mut IrFile,
    id: ExprId,
    x: TypeName,
    inputs: ReprInputs<'_>,
    null_slot: Option<u32>,
    adapted: &HashSet<ExprId>,
) {
    if adapted.contains(&id) {
        return;
    }
    let boxed = ir.physical_type(id).is_some_and(|ty| {
        ty.non_null()
            .obj_internal()
            .is_some_and(|classifier| classifier == x)
    });
    if !boxed {
        match &ir.exprs[id as usize] {
            IrExpr::Return(Some(v)) | IrExpr::Block { value: Some(v), .. } => {
                let v = *v;
                return unbox_tail(ir, v, x, inputs, null_slot, adapted);
            }
            IrExpr::Block { value: None, stmts } => {
                if let Some(&last) = stmts.last() {
                    unbox_tail(ir, last, x, inputs, null_slot, adapted);
                }
                return;
            }
            IrExpr::When { .. }
                if null_slot.is_some()
                    && (ir.null_guards.contains(&id)
                        || super::unboxing_rewrites::is_safe_cast_when(ir, id, x)) =>
            {
                if !inputs.over(ir).is_boxed_vc(id, x) {
                    return;
                }
            }
            IrExpr::When { branches, .. } => {
                let targets: Vec<_> = branches.iter().map(|(_, branch)| *branch).collect();
                for branch in targets {
                    unbox_tail(ir, branch, x, inputs, null_slot, adapted);
                }
                return;
            }
            _ if !inputs.over(ir).is_boxed_vc(id, x) => return,
            _ => {}
        }
    }
    match null_slot {
        Some(slot) => unbox_wrap_nullable(ir, id, x, inputs.under, slot),
        None => unbox_wrap(ir, id, x, inputs.under),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::value_classes::FieldGetters;
    use krusty::fx_hash::HashMap;
    use krusty::ir::{IrConst, IrTypeOp, IrWhenOrigin};
    use krusty::types::{type_name, Ty};

    #[test]
    fn mixed_when_unboxes_only_its_boxed_branch() {
        let vc = type_name("V");
        let mut ir = IrFile::default();
        let mut under = HashMap::default();
        under.insert(vc, Ty::Int);

        let ctor = ir.add_expr(IrExpr::Const(IrConst::Int(0)));
        ir.set_physical_type(ctor, Ty::Int);
        let unboxed_branch = ir.add_expr(IrExpr::Block {
            stmts: vec![],
            value: Some(ctor),
        });
        let raw_param = ir.add_expr(IrExpr::GetValue(0));
        let checked = ir.add_expr(IrExpr::NotNullAssert {
            operand: raw_param,
            check: krusty::ir::NullCheck::Source,
        });
        let boxed_branch = ir.add_expr(IrExpr::type_op(
            IrTypeOp::Cast,
            checked,
            Ty::nullable(Ty::obj_name(vc)),
        ));
        let cond = ir.add_expr(IrExpr::Const(IrConst::Boolean(true)));
        let when = ir.add_expr(IrExpr::When {
            branches: vec![(Some(cond), unboxed_branch), (None, boxed_branch)],
            origin: IrWhenOrigin::If,
        });
        let ret = ir.add_expr(IrExpr::Return(Some(when)));

        let mut slots = HashMap::default();
        slots.insert(0, Ty::nullable(Ty::obj_name(vc)));
        let field_getters = FieldGetters::default();
        let carrier_unboxes = HashMap::default();
        let inputs = ReprInputs {
            rets: &[Ty::obj_name(vc)],
            fields: &[],
            slots: &slots,
            under: &under,
            field_getters: &field_getters,
            carrier_unboxes: &carrier_unboxes,
        };

        unbox_returns(&mut ir, ret, vc, inputs, None);

        assert!(matches!(ir.expr(when), IrExpr::When { .. }));
        assert!(matches!(ir.expr(unboxed_branch), IrExpr::Block { .. }));
        assert!(matches!(
            ir.expr(boxed_branch),
            IrExpr::Call {
                callee,
                ..
            } if matches!(
                callee.as_ref(),
                krusty::ir::Callee::ValueClassAdapter {
                    adapter: krusty::ir::ValueClassAdapter::Unbox,
                    owner,
                } if *owner == vc
            )
        ));
    }

    #[test]
    fn unboxed_null_guard_when_is_not_rewritten_for_nullable_return() {
        let vc = type_name("Id");
        let string_ty = Ty::obj("java/lang/String");
        let nullable_string = Ty::nullable(string_ty);
        let mut ir = IrFile::default();
        let mut under = HashMap::default();
        under.insert(vc, string_ty);

        let null_branch = ir.add_expr(IrExpr::Const(IrConst::Null));
        let some_branch = ir.add_expr(IrExpr::GetValue(0));
        let cond = ir.add_expr(IrExpr::Const(IrConst::Boolean(true)));
        let when = ir.add_expr(IrExpr::When {
            branches: vec![(Some(cond), null_branch), (None, some_branch)],
            origin: IrWhenOrigin::If,
        });
        ir.null_guards.insert(when);
        ir.set_physical_type(null_branch, nullable_string);
        ir.set_physical_type(some_branch, string_ty);
        ir.set_physical_type(when, nullable_string);
        let ret = ir.add_expr(IrExpr::Return(Some(when)));

        let mut slots = HashMap::default();
        slots.insert(0, string_ty);
        let field_getters = FieldGetters::default();
        let carrier_unboxes = HashMap::default();
        let inputs = ReprInputs {
            rets: &[Ty::nullable(Ty::obj_name(vc))],
            fields: &[],
            slots: &slots,
            under: &under,
            field_getters: &field_getters,
            carrier_unboxes: &carrier_unboxes,
        };

        unbox_returns(&mut ir, ret, vc, inputs, Some(0));

        assert!(matches!(ir.expr(when), IrExpr::When { .. }));
        assert_eq!(ir.physical_type(when), Some(nullable_string));
    }
}
