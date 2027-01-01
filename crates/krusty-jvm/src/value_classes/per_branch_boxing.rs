//! A conditional coerced to the value class's own box (`X?`). kotlinc types such an `if`, `when`
//! or `try` as that box, so each branch boxes its value and the merge holds the box.

use super::boxing_rewrites::box_wrap;
use super::{Repr, ReprCtx};
use krusty::fx_hash::HashSet;
use krusty::ir::{
    selected_values, value_tails, Callee, ExprId, IrExpr, IrFile, IrTypeOp,
    IrValueClassSuspendResult, IrWhenOrigin, ValueClassAdapter,
};
use krusty::types::{Ty, TypeName};

/// `value`, looking through the blocks around it.
fn through_blocks(exprs: &[IrExpr], mut value: ExprId) -> ExprId {
    while let IrExpr::Block {
        value: Some(inner), ..
    } = &exprs[value as usize]
    {
        value = *inner;
    }
    value
}

/// The source `if`, `when` or `try` that `value` is.
fn conditional(exprs: &[IrExpr], value: ExprId) -> Option<ExprId> {
    let value = through_blocks(exprs, value);
    matches!(
        exprs[value as usize],
        IrExpr::When {
            origin: IrWhenOrigin::If | IrWhenOrigin::When,
            ..
        } | IrExpr::Try { .. }
    )
    .then_some(value)
}

/// The values whose declared type reaches the conditional they are: what a `return` hands back and
/// what a local is declared or assigned with. kotlinc types an argument's conditional as the value
/// class itself and boxes the joined value.
pub(super) fn declared_values(exprs: &[IrExpr]) -> HashSet<ExprId> {
    exprs
        .iter()
        .filter_map(|expression| match expression {
            IrExpr::Return(value) => *value,
            IrExpr::Variable { init, .. } => *init,
            IrExpr::SetValue { value, .. } => Some(*value),
            _ => None,
        })
        .flat_map(|value| {
            // The value itself and, under a widening coercion, what it widens.
            let value = through_blocks(exprs, value);
            let widened = match &exprs[value as usize] {
                IrExpr::TypeOp {
                    op: IrTypeOp::ImplicitCoercion,
                    arg,
                    ..
                } => Some(through_blocks(exprs, *arg)),
                _ => None,
            };
            std::iter::once(value).chain(widened)
        })
        .collect()
}

/// The values to box one by one, when `value` is a conditional whose every completing branch
/// yields `value_class`'s carrier. A nested conditional is one such value, boxed where it has
/// merged, as kotlinc does. Empty otherwise: the joined value is boxed as a whole.
pub(super) fn tails(repr_ctx: &ReprCtx<'_>, value: ExprId, value_class: TypeName) -> Vec<ExprId> {
    let Some(conditional) = conditional(repr_ctx.exprs, value) else {
        return Vec::new();
    };
    let branches = selected_values(&repr_ctx.exprs[conditional as usize])
        .filter(|&branch| !repr_ctx.types.never_completes(branch))
        .map(|branch| through_blocks(repr_ctx.exprs, branch))
        .collect::<Vec<_>>();
    let mut merged = Vec::new();
    for &branch in &branches {
        value_tails(repr_ctx.exprs, branch, &mut merged);
    }
    let carriers = merged.iter().all(|&tail| {
        repr_ctx.types.never_completes(tail)
            || (!repr_ctx.operand_null_only(tail)
                && matches!(repr_ctx.repr(tail), Repr::Unboxed(found) if found == value_class))
    });
    if carriers {
        branches
    } else {
        Vec::new()
    }
}

/// kotlinc's inline-class lowering builds its `box-impl` calls without source offsets: a dispatch
/// on line 0 marks no line, not even the one an inlined operand left forgotten.
fn mark_unpositioned(ir: &mut IrFile, id: ExprId) {
    ir.mark_dispatch_line(id, 0);
}

fn box_call(value: ExprId, value_class: TypeName) -> IrExpr {
    IrExpr::Call {
        callee: Box::new(Callee::ValueClassAdapter {
            adapter: ValueClassAdapter::Box,
            owner: value_class,
        }),
        dispatch_receiver: None,
        args: vec![value],
    }
}

/// Realize the coercion at `id` of `value` to `value_class`'s box.
pub(super) fn boxed(
    ir: &mut IrFile,
    id: ExprId,
    value: ExprId,
    value_class: TypeName,
    tails: &[ExprId],
) -> IrExpr {
    let boxed = Ty::obj_name(value_class);
    ir.set_physical_type(id, boxed);
    let Some(conditional) = conditional(&ir.exprs, value).filter(|_| !tails.is_empty()) else {
        mark_unpositioned(ir, id);
        return box_call(value, value_class);
    };
    box_each_arm(ir, conditional, value_class, tails);
    IrExpr::Block {
        stmts: Vec::new(),
        value: Some(value),
    }
}

/// Box each of `tails`, the arms of the `if`, `when` or `try` at `conditional`, so that it merges
/// on the value class's box.
pub(super) fn box_each_arm(
    ir: &mut IrFile,
    conditional: ExprId,
    value_class: TypeName,
    tails: &[ExprId],
) {
    let boxed = Ty::obj_name(value_class);
    for &tail in tails {
        box_wrap(ir, tail, value_class);
        mark_unpositioned(ir, tail);
    }
    if let IrExpr::Try { result, .. } = &mut ir.exprs[conditional as usize] {
        *result = boxed;
    }
    if let Some(join) = ir.whens.exhaustive.get_mut(&conditional) {
        *join = boxed;
    }
    ir.set_physical_type(conditional, boxed);
}

/// The box a value takes at a boundary into a supertype. kotlinc boxes a `declared` elvis there
/// in each branch, and its left side keeps the box it already is: where that side reads a box only to
/// unbox it, hand the box on and box the fallback alone.
pub(super) fn box_value(
    ir: &mut IrFile,
    id: ExprId,
    value_class: TypeName,
    declared: &HashSet<ExprId>,
) {
    let join = through_blocks(&ir.exprs, id);
    let elvis = declared
        .contains(&join)
        .then(|| elvis_over_a_box(ir, join, value_class))
        .flatten();
    let Some((boxed_side, carried, handed_over)) = elvis else {
        box_wrap(ir, id, value_class);
        return;
    };
    for tail in carried {
        box_wrap(ir, tail, value_class);
        mark_unpositioned(ir, tail);
    }
    let (branch, boxed) = boxed_side;
    if let IrExpr::When { branches, .. } = &mut ir.exprs[join as usize] {
        branches[branch].1 = boxed;
    }
    // A box a callee handed over is only known to be an `Object` here, and needs no cast to flow on.
    for &call in &handed_over {
        ir.set_physical_type(through_coercions(ir, call), Ty::obj("kotlin/Any"));
    }
    let ty = if !handed_over.is_empty() {
        Ty::obj("kotlin/Any")
    } else {
        Ty::obj_name(value_class)
    };
    if let Some(result) = ir.whens.exhaustive.get_mut(&join) {
        *result = ty;
    }
    ir.set_physical_type(join, ty);
    ir.set_physical_type(id, ty);
}

/// The branch of an elvis that reads a box, with that box, and what the other branches construct. A
/// branch that is itself a suspend call handing over the box needs none.
type Elvis = ((usize, ExprId), Vec<ExprId>, Vec<ExprId>);

/// For the elvis at `join`: the branch that unboxes a box of `value_class` with the box it reads,
/// and the values the other branches complete with, all of them constructions of that class.
fn elvis_over_a_box(ir: &IrFile, join: ExprId, value_class: TypeName) -> Option<Elvis> {
    ir.whens.elvises.get(&join)?;
    let IrExpr::When { branches, .. } = &ir.exprs[join as usize] else {
        return None;
    };
    let mut boxed_side = None;
    let mut carried = Vec::new();
    for (branch, &(_, value)) in branches.iter().enumerate() {
        if let Some(boxed) = unboxed_from(ir, value) {
            boxed_side
                .replace((branch, boxed))
                .is_none()
                .then_some(())?;
            continue;
        }
        if !ir.expr_diverges_by(value, &|_, _| false) {
            carried.push(through_blocks(&ir.exprs, value));
        }
    }
    let handed_over = |value: ExprId| {
        matches!(
            ir.value_class_suspend_calls.get(&through_coercions(ir, value)),
            Some(IrValueClassSuspendResult::Boxed { classifier, .. }) if *classifier == value_class
        )
    };
    let (kept, carried): (Vec<_>, Vec<_>) =
        carried.into_iter().partition(|&value| handed_over(value));
    let mut merged = Vec::new();
    for &value in &carried {
        value_tails(&ir.exprs, value, &mut merged);
    }
    merged.retain(|&tail| !ir.expr_diverges_by(tail, &|_, _| false));
    let constructed = (!kept.is_empty() || !merged.is_empty())
        && merged.iter().all(|&tail| {
            ir.erased_value_construction(through_coercions(ir, tail)) == Some(value_class)
        });
    boxed_side
        .filter(|_| constructed)
        .map(|side| (side, carried, kept))
}

/// `value`, looking through the coercions to the carrier around it.
fn through_coercions(ir: &IrFile, mut value: ExprId) -> ExprId {
    loop {
        value = match &ir.exprs[value as usize] {
            IrExpr::TypeOp { arg, .. } => *arg,
            IrExpr::Block {
                stmts,
                value: Some(inner),
            } if stmts.is_empty() => *inner,
            _ => return value,
        };
    }
}

/// The box `value` unboxes, looking through the coercion to the carrier.
fn unboxed_from(ir: &IrFile, value: ExprId) -> Option<ExprId> {
    match &ir.exprs[through_coercions(ir, value) as usize] {
        IrExpr::Call {
            callee,
            dispatch_receiver: Some(boxed),
            ..
        } if matches!(
            &**callee,
            Callee::ValueClassAdapter {
                adapter: ValueClassAdapter::Unbox,
                ..
            }
        ) =>
        {
            Some(*boxed)
        }
        _ => None,
    }
}

/// Whether the box at `id` reads an elvis, whose branches must have their own operations first.
pub(super) fn waits_for_branches(ir: &IrFile, id: ExprId) -> bool {
    ir.whens
        .elvises
        .contains_key(&through_blocks(&ir.exprs, id))
}
