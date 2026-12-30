//! The box or unbox a value crossing into a parameter, a default or an array element needs, so
//! every path reaching the boundary arrives in the representation the destination takes.

use super::{erase, is_ref, target, BoxOp, Repr, ReprCtx, Target, Under};
use krusty::ir::{selected_values, value_tails, Callee, ExprId, IrExpr, IrFile, IrWhenOrigin};
use krusty::types::{Ty, TypeName};

/// The receiver of a property access `id` crosses into its selected accessor. A value-class
/// property accessor is a static `-impl` over the unboxed carrier, regardless of whether this
/// compilation or a dependency declared it: the sole stored property was already rewritten to
/// identity, and every remaining read keeps the carrier its accessor expects. Any other owner's
/// accessor — an interface property a value class inherits, read or written through the value
/// class — dispatches on the box.
///
/// The receiver of a bound class literal (`value::class`) asks for the runtime class of that
/// value, which for a value class is its box: an unboxed carrier is boxed first.
pub(super) fn record_receiver_boundary(
    ops: &mut Vec<(ExprId, BoxOp)>,
    exprs: &[IrExpr],
    repr_ctx: &ReprCtx<'_>,
    id: ExprId,
    under: &Under,
) {
    if let IrExpr::KClassLiteral {
        value: Some(value), ..
    } = &exprs[id as usize]
    {
        if let Repr::Unboxed(value_class) = repr_ctx.repr(*value) {
            ops.push((*value, repr_ctx.box_op(*value, value_class)));
        }
        return;
    }
    let (receiver, owner, read) = match &exprs[id as usize] {
        IrExpr::PropertyRead {
            receiver: Some(receiver),
            owner,
            ..
        } => (*receiver, owner, true),
        IrExpr::PropertyWrite {
            receiver: Some(receiver),
            owner,
            ..
        } => (*receiver, owner, false),
        _ => return,
    };
    match repr_ctx.repr(receiver) {
        Repr::Boxed(value_class) if read && under.contains_key(owner) => {
            ops.push((receiver, BoxOp::Unbox(value_class)));
        }
        Repr::Unboxed(value_class) if !under.contains_key(owner) => {
            ops.push((receiver, repr_ctx.box_op(receiver, value_class)));
        }
        _ => {}
    }
}

/// The boundary of an operand a value-class member or extension takes as its carrier: a boxed one
/// is unboxed where [`record_value_boundary`] would, so the two name the same value and apply once.
pub(super) fn record_carried_operand(
    ops: &mut Vec<(ExprId, BoxOp)>,
    exprs: &[IrExpr],
    repr_ctx: &ReprCtx<'_>,
    operand: ExprId,
    under: &Under,
) {
    if let Repr::Boxed(value_class) = repr_ctx.repr(operand) {
        let carried = Ty::obj_name(value_class);
        record_value_boundary(ops, exprs, repr_ctx, operand, carried, under);
    }
}

pub(super) fn record_value_boundary(
    ops: &mut Vec<(ExprId, BoxOp)>,
    exprs: &[IrExpr],
    repr_ctx: &ReprCtx<'_>,
    value: ExprId,
    parameter: Ty,
    under: &Under,
) {
    let target = target(&parameter, under);
    let representation = repr_ctx.repr(value);
    krusty::trace_compiler!(
        "value_classes",
        "boundary expr {value} {:?} -> param {parameter:?} repr={} target={}",
        &exprs[value as usize],
        match representation {
            Repr::Unboxed(_) => "Unboxed",
            Repr::Boxed(_) => "Boxed",
            Repr::NotVc => "NotVc",
        },
        match target {
            Target::UnboxedX(_) => "UnboxedX",
            Target::Boxed => "Boxed",
            Target::Other => "Other",
        }
    );
    let supertype_box = matches!(target, Target::Boxed)
        || (matches!(target, Target::Other)
            && is_ref(&parameter)
            && match representation {
                Repr::Unboxed(value_class) | Repr::Boxed(value_class) => {
                    parameter.non_null().obj_internal() != Some(value_class)
                }
                Repr::NotVc => false,
            });
    match representation {
        // A boxed branch result may still contain an unboxed value-class tail. Box that tail so
        // every path entering the merge has the same representation.
        Repr::Unboxed(value_class) | Repr::Boxed(value_class) if supertype_box => {
            if let Some(op) = carrier_join_box(exprs, repr_ctx, value, value_class, under) {
                ops.push((value, op));
                return;
            }
            box_unboxed_tails(ops, exprs, repr_ctx, value);
        }
        // Branches of different kinds: the merge is described by the first one, but each value
        // class among them is widened as its own.
        Repr::NotVc if matches!(target, Target::Boxed) => {
            box_unboxed_tails(ops, exprs, repr_ctx, value);
        }
        // An unboxed branch result may still contain a boxed value-class tail. Unbox that tail so
        // every path entering the merge has the same representation.
        Repr::Unboxed(value_class) | Repr::Boxed(value_class) if matches!(target, Target::UnboxedX(target_class) if target_class == value_class) => {
            for tail in every_tail(exprs, value) {
                if matches!(repr_ctx.repr(tail), Repr::Boxed(tail_class) if tail_class == value_class)
                {
                    ops.push((tail, BoxOp::unbox(value_class, parameter.is_nullable())));
                }
            }
        }
        Repr::NotVc => {
            if let Target::UnboxedX(value_class) = target {
                if matches!(
                    &exprs[value as usize],
                    IrExpr::Call {
                        callee: call_callee,
                        ..
                    } if matches!(&**call_callee, Callee::Intrinsic { .. })
                ) || (parameter.is_nullable()
                    && matches!(
                        &exprs[value as usize],
                        IrExpr::GetValue(slot)
                            if repr_ctx
                                .slots
                                .get(slot)
                                .is_some_and(|t| t.non_null() == Ty::Nothing)
                    ))
                {
                    ops.push((value, BoxOp::unbox(value_class, parameter.is_nullable())));
                }
            }
        }
        _ => {}
    }
}

/// Box each tail of `value` that leaves a carrier, as the value class that tail is: branches of
/// one merge may hold different value classes.
fn box_unboxed_tails(
    ops: &mut Vec<(ExprId, BoxOp)>,
    exprs: &[IrExpr],
    repr_ctx: &ReprCtx<'_>,
    value: ExprId,
) {
    box_branch(ops, exprs, repr_ctx, value, false);
}

/// Box what the branch `node` brings to the merge, and say whether anything was boxed. A nested
/// conditional, or a `try`, of one value class merges on its carrier and is boxed as a whole, as
/// kotlinc does. One of several classes boxes inside, and then merges boxes.
fn box_branch(
    ops: &mut Vec<(ExprId, BoxOp)>,
    exprs: &[IrExpr],
    repr_ctx: &ReprCtx<'_>,
    node: ExprId,
    nested: bool,
) -> bool {
    match &exprs[node as usize] {
        IrExpr::Block {
            value: Some(value), ..
        } => return box_branch(ops, exprs, repr_ctx, *value, nested),
        IrExpr::Block { value: None, stmts } => {
            return stmts
                .last()
                .is_some_and(|&last| box_branch(ops, exprs, repr_ctx, last, nested));
        }
        IrExpr::When { .. } | IrExpr::Try { .. } => {}
        _ => {
            let Repr::Unboxed(value_class) = repr_ctx.repr(node) else {
                return false;
            };
            ops.push((node, repr_ctx.box_op(node, value_class)));
            return true;
        }
    }
    let mut tails = Vec::new();
    for branch in selected_values(&exprs[node as usize]) {
        merge_tails(exprs, repr_ctx, branch, &mut tails);
    }
    let one_class = one_value_class(repr_ctx, &tails);
    // The class of the first value here that has one.
    let class = tails
        .iter()
        .filter(|&&tail| !repr_ctx.types.never_completes(tail))
        .filter(|&&tail| !repr_ctx.operand_null_only(tail))
        .find_map(|&tail| match repr_ctx.repr(tail) {
            Repr::Unboxed(value_class) | Repr::Boxed(value_class) => Some(value_class),
            Repr::NotVc => None,
        });
    if one_class && (nested || matches!(exprs[node as usize], IrExpr::Try { .. })) {
        let Some(value_class) = class else {
            return false;
        };
        // The merged value is `null` only where one of the values it merges is.
        let nonnull = tails
            .iter()
            .filter(|&&tail| !repr_ctx.types.never_completes(tail))
            .all(|&tail| !repr_ctx.operand_null_only(tail) && repr_ctx.operand_nonnull(tail));
        ops.push((
            node,
            if nonnull {
                BoxOp::Box(value_class)
            } else {
                repr_ctx.box_op(node, value_class)
            },
        ));
        return true;
    }
    let mut boxed = false;
    for branch in selected_values(&exprs[node as usize]) {
        boxed |= box_branch(ops, exprs, repr_ctx, branch, true);
    }
    // A conditional whose values are boxed here merges boxes. One that already joins on a
    // supertype's reference keeps that join.
    let merge = repr_ctx
        .physical
        .physical(node)
        .or_else(|| repr_ctx.types.join_result(node))
        .or_else(|| repr_ctx.physical.logical(node));
    let joins_a_supertype = !nested
        && merge.is_some_and(|join| {
            is_ref(&join)
                && join
                    .non_null()
                    .obj_internal()
                    .is_some_and(|name| !repr_ctx.under.contains_key(&name))
        });
    if boxed && !joins_a_supertype {
        ops.push((node, BoxOp::Rejoin(class.filter(|_| one_class))));
    }
    boxed
}

/// The values that reach the merge at `value`: its tails, looking through a `try` whose body and
/// handlers yield different kinds of value. A `try` of one value class merges on the carrier and
/// stays whole.
fn merge_tails(exprs: &[IrExpr], repr_ctx: &ReprCtx<'_>, value: ExprId, out: &mut Vec<ExprId>) {
    let mut tails = Vec::new();
    value_tails(exprs, value, &mut tails);
    for tail in tails {
        if !matches!(exprs[tail as usize], IrExpr::Try { .. }) {
            out.push(tail);
            continue;
        }
        let mut branches = Vec::new();
        for branch in krusty::ir::selected_values(&exprs[tail as usize]) {
            merge_tails(exprs, repr_ctx, branch, &mut branches);
        }
        if one_value_class(repr_ctx, &branches) {
            out.push(tail);
        } else {
            out.append(&mut branches);
        }
    }
}

/// How a `when`/safe-call or a `try` holds the value it selects (`s?.foo()` → `when { s!=null ->
/// foo(s); else -> null }`): as the FIRST value-class branch does, so a boxed result out of a `?.`
/// is recognized and a diverging `try` body is skipped, unless the merge holds the carrier whatever
/// the branches hand over.
pub(super) fn merged_repr(repr_ctx: &ReprCtx<'_>, merge: ExprId) -> Repr {
    merge_carrier(repr_ctx, merge).map_or_else(
        || {
            selected_values(&repr_ctx.exprs[merge as usize])
                .map(|value| repr_ctx.repr(value))
                .find(|held| !matches!(held, Repr::NotVc))
                .unwrap_or(Repr::NotVc)
        },
        Repr::Unboxed,
    )
}

/// The value class a merge holds as its carrier although what a branch hands over says
/// otherwise. A `try` of one value class always does. A conditional does when a branch is a suspend
/// call handing over the box and its own result, where it records one, is that carrier; any other
/// conditional is described by the branches themselves.
pub(super) fn merge_carrier(repr_ctx: &ReprCtx<'_>, merge: ExprId) -> Option<TypeName> {
    // A source conditional only: an elvis keeps the box its subject may already be.
    let is_try = match repr_ctx.exprs[merge as usize] {
        IrExpr::Try { .. } => true,
        IrExpr::When {
            origin: IrWhenOrigin::If | IrWhenOrigin::When,
            ..
        } => false,
        _ => return None,
    };
    let tails = merged_tails(repr_ctx, merge);
    if !one_value_class(repr_ctx, &tails) {
        return None;
    }
    let class = tails
        .iter()
        .find_map(|&tail| carried_class(repr_ctx, tail))?;
    if !is_try {
        if !tails
            .iter()
            .any(|&tail| repr_ctx.types.hands_over_box(tail))
        {
            return None;
        }
        let carrier = erase(repr_ctx.under.get(&class)?, repr_ctx.under);
        // A conditional checked as a supertype merges boxes: a branch keeps the one it has.
        let results = [
            repr_ctx.types.join_result(merge),
            repr_ctx.physical.logical(merge),
        ];
        if results.into_iter().flatten().any(|result| {
            result.non_null() != carrier.non_null()
                && result.non_null().obj_internal() != Some(class)
        }) {
            return None;
        }
    }
    Some(class)
}

/// Whether `merge` is a `when` or `try` holding `value_class`'s carrier: it takes the carrier
/// whatever a branch hands over, or every branch that reaches it already brings the carrier.
pub(super) fn merges_carriers(
    repr_ctx: &ReprCtx<'_>,
    merge: ExprId,
    value_class: TypeName,
) -> bool {
    matches!(
        repr_ctx.exprs[merge as usize],
        IrExpr::When { .. } | IrExpr::Try { .. }
    ) && (merge_carrier(repr_ctx, merge) == Some(value_class)
        || merged_tails(repr_ctx, merge)
            .into_iter()
            .filter(|&tail| !repr_ctx.types.never_completes(tail))
            .all(|tail| matches!(repr_ctx.repr(tail), Repr::Unboxed(held) if held == value_class)))
}

/// The suspend calls of a carrier merge that still hand over the box there: each is unboxed where
/// it joins, whatever consumes the merge.
pub(super) fn record_merged_boxes(
    ops: &mut Vec<(ExprId, BoxOp)>,
    repr_ctx: &ReprCtx<'_>,
    merge: ExprId,
) {
    let Some(value_class) = merge_carrier(repr_ctx, merge) else {
        return;
    };
    for tail in merged_tails(repr_ctx, merge) {
        if repr_ctx.types.hands_over_box(tail)
            && matches!(repr_ctx.repr(tail), Repr::Boxed(class) if class == value_class)
        {
            ops.push((tail, BoxOp::unbox(value_class, false)));
        }
    }
}

fn merged_tails(repr_ctx: &ReprCtx<'_>, merge: ExprId) -> Vec<ExprId> {
    let mut tails = Vec::new();
    for branch in selected_values(&repr_ctx.exprs[merge as usize]) {
        merge_tails(repr_ctx.exprs, repr_ctx, branch, &mut tails);
    }
    tails
}

/// The value class whose carrier `tail` brings to a merge. A suspend call hands the class over as
/// its box, which kotlinc unboxes where the merge holds the carrier. A nullable result may be `null`
/// instead of a box, so it stays a box of its own.
pub(super) fn carried_class(repr_ctx: &ReprCtx<'_>, tail: ExprId) -> Option<TypeName> {
    match repr_ctx.repr(tail) {
        Repr::Unboxed(value_class) => Some(value_class),
        Repr::Boxed(value_class)
            if repr_ctx.types.hands_over_box(tail) && repr_ctx.operand_nonnull(tail) =>
        {
            Some(value_class)
        }
        _ => None,
    }
}

/// Whether `tails` merge on one value class's carrier: every one that completes with a value other
/// than `null` is an unboxed value of the same class, and a `null` among them fits that carrier.
fn one_value_class(repr_ctx: &ReprCtx<'_>, tails: &[ExprId]) -> bool {
    let completing = tails
        .iter()
        .copied()
        .filter(|&tail| !repr_ctx.types.never_completes(tail))
        .collect::<Vec<_>>();
    let mut classes = completing
        .iter()
        .filter(|&&tail| !repr_ctx.operand_null_only(tail))
        .map(|&tail| carried_class(repr_ctx, tail));
    let Some(first) = classes.next() else {
        return true;
    };
    let null_needs_box = completing
        .iter()
        .any(|&tail| repr_ctx.operand_null_only(tail))
        && first.is_some_and(|value_class| super::nullable_is_boxed(value_class, repr_ctx.under));
    first.is_some() && !null_needs_box && classes.all(|class| class == first)
}

/// The box a value whose `when` joins on the carrier of `value_class` takes as a whole. When every
/// branch (a safe call `x?.id` included) yields that carrier or `null`, the merge holds the carrier,
/// so boxing a branch tail would only be unboxed again there. Like kotlinc, box the joined value
/// once; a nullable `X?` keeps its `null` (`dup; ifnull`), a non-null `X` takes plain `box-impl`.
/// A branch that never completes brings no value to the merge.
/// A join realized on the box itself (`X?` over a primitive carrier), or one with any other branch,
/// returns `None`: its branches are boxed individually.
pub(super) fn carrier_join_box(
    exprs: &[IrExpr],
    repr_ctx: &ReprCtx<'_>,
    value: ExprId,
    value_class: TypeName,
    under: &Under,
) -> Option<BoxOp> {
    let mut join = value;
    while let IrExpr::Block {
        value: Some(inner), ..
    } = &exprs[join as usize]
    {
        join = *inner;
    }
    if !matches!(exprs[join as usize], IrExpr::When { .. }) {
        return None;
    }
    let mut tails = Vec::new();
    merge_tails(exprs, repr_ctx, join, &mut tails);
    let mut nullable = false;
    for tail in tails {
        // A branch that never completes brings no value to the merge.
        if repr_ctx.types.never_completes(tail) {
            continue;
        }
        if repr_ctx.operand_null_only(tail) {
            nullable = true;
        } else if carried_class(repr_ctx, tail) == Some(value_class) {
            nullable |= !repr_ctx.operand_nonnull(tail);
        } else {
            return None;
        }
    }
    match repr_ctx.types.join_result(join) {
        // An exhaustive `when` (a safe call's guard included) merges on its checked result, erased.
        // That result is `X?` only when its erasure is a nullable form of a non-null carrier: over
        // a nullable carrier (`V(val value: String?)`) `V?` is the box, so a carrier merge there is
        // a non-null `V` whose carrier may itself be `null` (`V(null)` is still boxed).
        Some(merge) => {
            let carrier = erase(under.get(&value_class)?, under);
            if merge.non_null() != carrier.non_null() {
                return None;
            }
            nullable = merge.is_nullable() && !carrier.is_nullable();
        }
        // An `if` merges on the representation its branches share, which holds a `null` only
        // when the carrier can.
        None if nullable && super::nullable_is_boxed(value_class, under) => return None,
        None => {}
    }
    Some(if nullable {
        BoxOp::BoxNull(value_class)
    } else {
        BoxOp::Box(value_class)
    })
}

/// The values `value` can complete with: its tails, and those of any `try` among them, which
/// still selects from its own.
fn every_tail(exprs: &[IrExpr], value: ExprId) -> Vec<ExprId> {
    let mut tails = Vec::new();
    let mut pending = vec![value];
    while let Some(value) = pending.pop() {
        let mut found = Vec::new();
        value_tails(exprs, value, &mut found);
        for tail in found {
            match exprs[tail as usize] {
                IrExpr::Try { .. } => pending.extend(selected_values(&exprs[tail as usize])),
                _ => tails.push(tail),
            }
        }
    }
    tails
}

/// An inlined lambda's value goes to `invoke`'s `Object` with no `return` to carry it there. The
/// splice adapts one value class's carrier by its type, so only a value that merges anything else
/// is a boundary into `Any` here.
pub(super) fn record_inlined_result(
    ops: &mut Vec<(ExprId, BoxOp)>,
    exprs: &[IrExpr],
    repr_ctx: &ReprCtx<'_>,
    body: ExprId,
    under: &Under,
) {
    if !one_value_class(repr_ctx, &every_tail(exprs, body)) {
        let slot = Ty::obj("kotlin/Any");
        record_value_boundary(ops, exprs, repr_ctx, body, slot, under);
    }
}

/// A Kotlin `Array<T>` is a JVM reference array even when `T` is a non-null value class. Its semantic
/// element type stays `T`; only this platform boundary requires the boxed `T` object for `aastore`.
pub(super) fn record_reference_array_element_boundary(
    ops: &mut Vec<(ExprId, BoxOp)>,
    exprs: &[IrExpr],
    repr_ctx: &ReprCtx<'_>,
    value: ExprId,
    element: Ty,
    under: &Under,
) {
    if element
        .non_null()
        .obj_internal()
        .is_some_and(|name| repr_ctx.under.contains_key(&name))
    {
        // The slot holds the box: to the value it is a supertype.
        let slot = Ty::obj("kotlin/Any");
        record_value_boundary(ops, exprs, repr_ctx, value, slot, under);
    }
}

/// A value `when` materializes every branch at its checked result, as kotlinc does even when the
/// `when` is discarded. Where that result is a reference supertype of a value class (a sealed
/// interface over value-class cases), each branch is a boundary into it, so a value-class branch
/// is boxed rather than merged as its carrier.
pub(super) fn when_merge_pairs(
    ir: &IrFile,
    id: ExprId,
    under: &Under,
) -> Option<Vec<(ExprId, Ty)>> {
    let IrExpr::When { branches, .. } = ir.expr(id) else {
        return None;
    };
    if !branches.iter().any(|(condition, _)| condition.is_none()) {
        return None;
    }
    let result = ir.logical_type(id)?;
    if !is_ref(&result) || !matches!(target(&result, under), Target::Other) {
        return None;
    }
    Some(branches.iter().map(|&(_, value)| (value, result)).collect())
}

/// The declared type of each property write into a supertype slot, read before erasure retypes the
/// write: the assigned value is adapted to it, so a value class stored as `Any` or an interface is
/// boxed. A write of a value-class property passes the carrier to its mangled setter.
pub(super) fn supertype_property_writes(
    ir: &IrFile,
    under: &Under,
) -> krusty::fx_hash::HashMap<ExprId, Ty> {
    ir.exprs
        .iter()
        .enumerate()
        .filter_map(|(id, expression)| match expression {
            IrExpr::PropertyWrite { ty, .. }
                if !ty
                    .non_null()
                    .obj_internal()
                    .is_some_and(|name| under.contains_key(&name)) =>
            {
                Some((id as ExprId, *ty))
            }
            _ => None,
        })
        .collect()
}
