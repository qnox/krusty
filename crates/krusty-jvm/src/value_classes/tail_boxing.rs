//! Boxing a value-class value at each tail of a value-producing position: a return, a `when`
//! branch or a block's value, including a suspending function's tails that must stay boxed.

use super::*;

/// Whether the expr at `id` is an UNBOXED value-class value of class `x` (a `constructor-impl`
/// result, or an identity block over one).
fn is_unboxed_vc(exprs: &[IrExpr], id: ExprId, x: TypeName) -> bool {
    match &exprs[id as usize] {
        IrExpr::Call {
            callee: call_callee,
            ..
        } if let Callee::Static { owner, name, .. } = &**call_callee
            && *owner == x
            && name == "constructor-impl" =>
        {
            true
        }
        IrExpr::Block { value: Some(v), .. } => is_unboxed_vc(exprs, *v, x),
        _ => false,
    }
}

/// At a value-producing (return) position, box an unboxed `X` with `box-impl`, recursing through
/// `when`/block tails so each branch is boxed (a `null` branch is left alone).
pub(super) fn box_tail(ir: &mut IrFile, id: ExprId, x: TypeName) {
    match &ir.exprs[id as usize] {
        IrExpr::When { branches, .. } => {
            let rs: Vec<ExprId> = branches.iter().map(|(_, r)| *r).collect();
            for r in rs {
                box_tail(ir, r, x);
            }
        }
        IrExpr::Try { .. } => {
            let branches: Vec<ExprId> =
                krusty::ir::selected_values(&ir.exprs[id as usize]).collect();
            for branch in branches {
                box_tail(ir, branch, x);
            }
        }
        IrExpr::Block { value: Some(v), .. } => {
            let v = *v;
            box_tail(ir, v, x);
        }
        // A statement-only block (`{ … ; return x }`) tails on its last statement.
        IrExpr::Block { value: None, stmts } => {
            if let Some(&last) = stmts.last() {
                box_tail(ir, last, x);
            }
        }
        IrExpr::Return(Some(v)) => {
            let v = *v;
            box_tail(ir, v, x);
        }
        _ => {
            if is_unboxed_vc(&ir.exprs, id, x) {
                box_wrap(ir, id, x);
            }
        }
    }
}

/// In a suspend function whose CPS result is the box of its value class, return a tail that unboxes
/// a suspend call with that same boxed result (`= delegate.parcel()`) as the box it already is,
/// before [`box_ref_tail`] would box it again: kotlinc returns the callee's `Object` untouched, so
/// the call stays a tail call. `unboxes` holds the exact `unbox-impl` nodes realized over such calls.
pub(super) fn restore_boxed_suspension_tails(
    ir: &mut IrFile,
    id: ExprId,
    unboxes: &HashSet<ExprId>,
) {
    match &ir.exprs[id as usize] {
        IrExpr::When { branches, .. } => {
            let tails: Vec<ExprId> = branches.iter().map(|(_, tail)| *tail).collect();
            for tail in tails {
                restore_boxed_suspension_tails(ir, tail, unboxes);
            }
        }
        IrExpr::Block {
            value: Some(tail), ..
        }
        | IrExpr::Return(Some(tail)) => {
            let tail = *tail;
            restore_boxed_suspension_tails(ir, tail, unboxes);
        }
        IrExpr::Block { value: None, stmts } => {
            if let Some(&last) = stmts.last() {
                restore_boxed_suspension_tails(ir, last, unboxes);
            }
        }
        // The checked coercion to the value class, realized as its carrier over the unbox.
        IrExpr::TypeOp {
            op: krusty::ir::IrTypeOp::ImplicitCoercion,
            arg,
            ..
        } if unboxes.contains(arg) => {
            let IrExpr::Call {
                dispatch_receiver: Some(boxed),
                ..
            } = ir.exprs[*arg as usize]
            else {
                return;
            };
            // The CPS result is already the box, so it needs no cast to it either. The call keeps
            // its own identity, which its suspension and representation facts are keyed by.
            let value = match ir.exprs[boxed as usize] {
                IrExpr::TypeOp {
                    op: krusty::ir::IrTypeOp::Cast,
                    arg,
                    ..
                } => arg,
                _ => boxed,
            };
            ir.exprs[id as usize] = IrExpr::Block {
                stmts: Vec::new(),
                value: Some(value),
            };
        }
        _ => {}
    }
}

/// The expressions a `when` in tail position can complete with: the values it merges, and the
/// `return`s that leave from a branch without reaching the merge.
fn branch_tails(ir: &IrFile, id: ExprId, values: &mut Vec<ExprId>, returns: &mut Vec<ExprId>) {
    match &ir.exprs[id as usize] {
        IrExpr::When { branches, .. } => {
            for (_, branch) in branches {
                branch_tails(ir, *branch, values, returns);
            }
        }
        IrExpr::Block {
            value: Some(tail), ..
        } => branch_tails(ir, *tail, values, returns),
        IrExpr::Block { value: None, stmts } => {
            if let Some(&last) = stmts.last() {
                branch_tails(ir, last, values, returns);
            }
        }
        IrExpr::Return(_) => returns.push(id),
        IrExpr::Throw { .. } => {}
        _ => values.push(id),
    }
}

/// Box a `when` in reference tail position. When every branch hands over the carrier, kotlinc
/// merges the carriers and boxes the result once. A branch that already holds the box keeps it,
/// and the others are boxed one by one.
fn box_ref_branches(ir: &mut IrFile, id: ExprId, x: TypeName, inputs: ReprInputs<'_>) {
    let (mut values, mut returns) = (Vec::new(), Vec::new());
    branch_tails(ir, id, &mut values, &mut returns);
    let carriers_only = !values.is_empty()
        && values
            .iter()
            .all(|&value| !inputs.over(ir).is_boxed_vc(value, x));
    if let Some(carrier) = inputs.under.get(&x).filter(|_| carriers_only) {
        let carrier = erase(carrier, inputs.under);
        for leave in returns {
            box_ref_tail(ir, leave, x, inputs);
        }
        ir.set_physical_type(id, carrier);
        box_wrap(ir, id, x);
        return;
    }
    let when = match ir.exprs[id as usize] {
        IrExpr::Block {
            value: Some(value), ..
        } => value,
        _ => id,
    };
    let IrExpr::When { branches, .. } = &ir.exprs[when as usize] else {
        return;
    };
    let results: Vec<ExprId> = branches.iter().map(|(_, result)| *result).collect();
    for result in results {
        box_ref_tail(ir, result, x, inputs);
    }
    // The branches now hand over boxes. A result typed as the carrier, recorded or inferred,
    // would make the emitter unbox each of them again.
    ir.set_physical_type(when, Ty::obj_name(x));
}

/// Box the tail of `id` to value class `X` for a REFERENCE-slot return (a lambda's `Object`-returning
/// `invoke`): recurse `when`/block/`return` tails, and box any tail value that is not ALREADY a boxed `X`.
/// Unlike [`box_tail`] (which only boxes the syntactic `constructor-impl`/`unbox-impl` forms), this boxes
/// EVERY unboxed tail — `this`, a captured field, a library call returning the unboxed underlying — since
/// the declared value-class return `X` fixes what the box must be. Uniform across all value classes.
pub(super) fn box_ref_tail(ir: &mut IrFile, id: ExprId, x: TypeName, inputs: ReprInputs<'_>) {
    // A structural intrinsic point may contain an inlined user block whose own tail has a different
    // type (`suspendCoroutineUninterceptedOrReturn<T> { ... }` may end in a `Unit` block). Its exact physical result belongs
    // to the point as a whole; never recurse through that semantic boundary and reinterpret the block
    // tail as the enclosing function's value-class result.
    if ir.physical_type(id).is_some_and(|ty| {
        ty.non_null()
            .obj_internal()
            .is_some_and(|classifier| classifier == x)
    }) {
        return;
    }
    match &ir.exprs[id as usize] {
        IrExpr::When { .. } => box_ref_branches(ir, id, x, inputs),
        // `subject ?: fallback` is a temporary and the `when` over it, which stay one expression.
        IrExpr::Block { value: Some(v), .. }
            if matches!(ir.exprs[*v as usize], IrExpr::When { .. }) =>
        {
            box_ref_branches(ir, id, x, inputs)
        }
        IrExpr::Block { value: Some(v), .. } => {
            let v = *v;
            box_ref_tail(ir, v, x, inputs);
        }
        IrExpr::Block { value: None, stmts } => {
            if let Some(&last) = stmts.last() {
                box_ref_tail(ir, last, x, inputs);
            }
        }
        IrExpr::Return(Some(v)) => {
            let v = *v;
            box_ref_tail(ir, v, x, inputs);
        }
        _ => {
            // Already a boxed `X` (a `box-impl` result, a call/slot typed `X`, a `?.`-`when` box) → leave it;
            // otherwise the tail is the unboxed underlying and must be boxed to `X`.
            if !inputs.over(ir).is_boxed_vc(id, x) {
                box_wrap(ir, id, x);
            }
        }
    }
}

/// A suspend producer's checked logical result still names the value class after lowering.
/// Its recorded transport decides what the tail holds, including a coercion to that carrier.
fn reference_tail_carrier(ir: &IrFile, id: ExprId, target: TypeName) -> Option<Ty> {
    let (producer, coercion) = match ir.exprs[id as usize] {
        IrExpr::TypeOp {
            op: krusty::ir::IrTypeOp::ImplicitCoercion,
            arg,
            type_operand,
            ..
        } => (arg, Some(type_operand)),
        _ => (id, None),
    };
    let result = ir.value_class_suspend_calls.get(&producer).copied();
    let (classifier, carrier) = crate::suspend::unboxed_carrier(result)?;
    (classifier == target
        && coercion.is_none_or(|ty| {
            ty.non_null().canonical_semantic() == carrier.non_null().canonical_semantic()
        }))
    .then_some(carrier)
}

/// Return the callable scope of a lambda's body from under the empty block that eliding the body's
/// conversion leaves around it. Closing that block would end the body's locals ahead of the lambda's
/// return, which they cover.
fn restore_body_scope(ir: &mut IrFile, body: ExprId) {
    let returned = match &ir.exprs[body as usize] {
        IrExpr::Block { stmts, value: None } => match stmts[..] {
            [only] => only,
            _ => return,
        },
        IrExpr::Return(Some(_)) => body,
        _ => return,
    };
    let IrExpr::Return(Some(result)) = ir.exprs[returned as usize] else {
        return;
    };
    if let IrExpr::Block {
        stmts,
        value: Some(scope),
    } = &ir.exprs[result as usize]
    {
        if stmts.is_empty() && ir.callable_scopes.contains(scope) {
            ir.exprs[returned as usize] = IrExpr::Return(Some(*scope));
        }
    }
}

pub(super) fn box_lambda_tail(
    ir: &mut IrFile,
    impl_fn: u32,
    body: ExprId,
    inputs: ReprInputs<'_>,
    fresh: &mut u32,
) {
    restore_body_scope(ir, body);
    let orig_ret = inputs.rets[impl_fn as usize];
    if let Some(x) = orig_ret
        .non_null()
        .obj_internal()
        .filter(|fq| inputs.under.contains_key(fq))
    {
        let boxed = boxed_value_ty(x);
        if orig_ret.is_nullable() {
            ir.functions[impl_fn as usize].ret = Ty::nullable(boxed);
            box_nullable_vc_tail(ir, body, x, inputs, fresh, true);
        } else {
            ir.functions[impl_fn as usize].ret = boxed;
            box_ref_tail(ir, body, x, inputs);
        }
    } else {
        super::result_tail_boxing::box_vc_tail(ir, body, inputs.under, inputs.rets, false);
    }
}

/// Whether every branch that completes yields `x`'s carrier under a coercion to the carrier type, a
/// construction or an unbox of `x`, so the merged value is that carrier. A branch that is itself
/// such a `when` (a chained elvis) merges the same way.
fn carrier_join(
    ir: &IrFile,
    inputs: ReprInputs<'_>,
    branches: &[(Option<ExprId>, ExprId)],
    x: TypeName,
) -> bool {
    carrier_join_coercions(ir, inputs, branches, x).is_some_and(|coerced| coerced)
}

/// `Some(whether a coercion to the carrier was seen)` when the branches merge on `x`'s carrier.
fn carrier_join_coercions(
    ir: &IrFile,
    inputs: ReprInputs<'_>,
    branches: &[(Option<ExprId>, ExprId)],
    x: TypeName,
) -> Option<bool> {
    let types = inputs.over(ir).types;
    let mut coerced = false;
    for &(_, branch) in branches {
        if types.never_completes(branch) {
            continue;
        }
        let mut value = branch;
        loop {
            match &ir.exprs[value as usize] {
                IrExpr::Block {
                    value: Some(inner), ..
                } => value = *inner,
                IrExpr::TypeOp {
                    op: krusty::ir::IrTypeOp::ImplicitCoercion,
                    arg,
                    ..
                } => {
                    coerced = true;
                    value = *arg;
                }
                _ => break,
            }
        }
        if let IrExpr::When { branches, .. } = &ir.exprs[value as usize] {
            coerced |= carrier_join_coercions(ir, inputs, branches, x)?;
            continue;
        }
        let carried = is_unboxed_vc(&ir.exprs, value, x)
            || matches!(
                &ir.exprs[value as usize],
                IrExpr::Call { callee, .. }
                    if matches!(
                        &**callee,
                        Callee::ValueClassAdapter { adapter: ValueClassAdapter::Unbox, owner } if *owner == x
                    )
            );
        if !carried {
            return None;
        }
    }
    Some(coerced)
}

/// The `if` or `when` that `branch` yields, when every completing value of it is `x`'s carrier.
fn merged_on_carrier(
    ir: &IrFile,
    branch: ExprId,
    x: TypeName,
    inputs: ReprInputs,
) -> Option<ExprId> {
    let mut value = branch;
    while let IrExpr::Block {
        value: Some(inner), ..
    } = &ir.exprs[value as usize]
    {
        value = *inner;
    }
    if !matches!(ir.exprs[value as usize], IrExpr::When { .. }) {
        return None;
    }
    let ctx = inputs.over(ir);
    let mut tails = Vec::new();
    krusty::ir::value_tails(&ir.exprs, value, &mut tails);
    tails
        .into_iter()
        .all(|tail| {
            ctx.types.never_completes(tail)
                || (!ctx.operand_null_only(tail)
                    && matches!(ctx.repr(tail), Repr::Unboxed(found) if found == x))
        })
        .then_some(value)
}

/// Box the tail of a NULLABLE value-class return `X?` (boxed descriptor `LX;`). Recurses `when`/block/
/// `return` tails like [`box_ref_tail`], but boxes ONLY a tail whose representation IS an unboxed `X`
/// (a value-class field read, a call returning the unboxed underlying, a `constructor-impl`). A `null`
/// tail, an already-boxed `X`, and any UNRELATED value — e.g. a suspend continuation's `kotlin/Result`
/// resume value, which shares the boxed-`Result` return descriptor but is not itself an unboxed
/// `Result` — are left untouched. The widening counterpart of the checker accepting `X` where `X?` is
/// expected. Works for a classpath value class too (it is in `under`, so `box_wrap` emits its `box-impl`).
pub(super) fn box_nullable_vc_tail(
    ir: &mut IrFile,
    id: ExprId,
    x: TypeName,
    inputs: ReprInputs<'_>,
    fresh: &mut u32,
    is_tail: bool,
) {
    match ir.exprs[id as usize].clone() {
        // Control flow whose branch RESULTS are tails (they inherit `is_tail`); a `when`/`if` CONDITION
        // is a plain sub-expression that may itself contain a `return` to box.
        IrExpr::When { branches, .. } => {
            // Branches that all hand over `x`'s carrier, widened to it where the join erased, merge
            // on the carrier: the join is boxed once, as kotlinc does, not each branch.
            if is_tail && carrier_join(ir, inputs, &branches, x) {
                // An explicit `return` inside the join still hands its own value over boxed: walk
                // the join as a non-tail so only those returns box, then box the join's value.
                box_nullable_vc_tail(ir, id, x, inputs, fresh, false);
                box_wrap(ir, id, x);
                return;
            }
            for (cond, body) in branches {
                if let Some(c) = cond {
                    box_nullable_vc_tail(ir, c, x, inputs, fresh, false);
                }
                box_nullable_vc_tail(ir, body, x, inputs, fresh, is_tail);
            }
        }
        IrExpr::Block { stmts, value } => {
            let n = stmts.len();
            for (i, s) in stmts.iter().enumerate() {
                // With no explicit `value`, the LAST statement is the block's value (an implicit return).
                let stmt_tail = is_tail && value.is_none() && i + 1 == n;
                box_nullable_vc_tail(ir, *s, x, inputs, fresh, stmt_tail);
            }
            if let Some(v) = value {
                box_nullable_vc_tail(ir, v, x, inputs, fresh, is_tail);
            }
        }
        // An explicit `return <v>` (tail OR a guard clause) boxes its returned value uniformly.
        IrExpr::Return(Some(v)) => box_nullable_vc_tail(ir, v, x, inputs, fresh, true),
        IrExpr::Return(None) => {}
        // A loop is never a tail value, but a `return` inside its body still belongs to this function.
        IrExpr::While {
            cond, body, update, ..
        } => {
            box_nullable_vc_tail(ir, cond, x, inputs, fresh, false);
            box_nullable_vc_tail(ir, body, x, inputs, fresh, false);
            if let Some(u) = update {
                box_nullable_vc_tail(ir, u, x, inputs, fresh, false);
            }
        }
        IrExpr::Try {
            body,
            catches,
            finally,
            result,
        } => {
            // A `try` its checker typed as the box boxes its value in each branch, and a nested
            // conditional there where it has merged, as kotlinc does.
            let typed_as_box = is_tail && result.non_null().obj_internal() == Some(x);
            for branch in std::iter::once(body).chain(catches.iter().map(|catch| catch.body)) {
                let merged = typed_as_box
                    .then(|| merged_on_carrier(ir, branch, x, inputs))
                    .flatten();
                box_nullable_vc_tail(ir, branch, x, inputs, fresh, is_tail && merged.is_none());
                if let Some(conditional) = merged {
                    box_wrap(ir, conditional, x);
                }
            }
            if let Some(f) = finally {
                box_nullable_vc_tail(ir, f, x, inputs, fresh, false);
            }
        }
        // A lambda's `return`s are the LAMBDA's, not this function's — do not descend.
        IrExpr::Lambda { .. } => {}
        _ => {
            // First descend into any nested `return` (e.g. one inside a call argument), never a tail.
            let mut kids = Vec::new();
            krusty::ir::for_each_child(&ir.exprs, id, &mut |c| kids.push(c));
            for c in kids {
                box_nullable_vc_tail(ir, c, x, inputs, fresh, false);
            }
            // Then, at a TAIL, box this value if it is a VC-`x` value not already boxed. A tail is a VC-`x`
            // value when its logical (checker) type IS `x` — a member/local call returning `x`, an
            // `x`-typed field read — or its repr is a syntactic unboxed `x` (a `constructor-impl`). A tail
            // whose logical type is NOT `x` (a `null`, or an unrelated value that merely shares the boxed
            // return descriptor — a suspend continuation's `kotlin/Result` resume value) is left untouched.
            if is_tail {
                if let Some(carrier) = reference_tail_carrier(ir, id, x) {
                    ir.set_physical_type(id, carrier);
                    if crate::suspend::box_may_be_null(ir, x, carrier) {
                        let slot = *fresh;
                        *fresh += 1;
                        box_wrap_nullable(ir, id, x, inputs.under, slot);
                    } else {
                        box_wrap(ir, id, x);
                    }
                    return;
                }
                let logical_is_x = ir
                    .logical_type(id)
                    .and_then(|t| t.non_null().obj_internal())
                    .is_some_and(|n| n == x);
                let ctx = inputs.over(ir);
                let repr_unboxed_x = matches!(ctx.repr(id), Repr::Unboxed(c) if c == x);
                let already_boxed = ctx.is_boxed_vc(id, x);
                if (logical_is_x || repr_unboxed_x) && !already_boxed && !ctx.operand_null_only(id)
                {
                    // When `X?` itself is boxed (primitive or nullable-ref underlying such as
                    // `I(Int)` or `N(String?)`), any unboxed `X` is guaranteed non-null (even
                    // `N(null)` is a non-null `N` carrying `null`), so always use `box_wrap`.
                    // Only when `X?` shares the non-null reference carrier (`S(String)`) can an
                    // unboxed tail be a null `S?`, in which case `box_op` chooses `box_wrap` vs
                    // `box_wrap_nullable` from static nullness.
                    if !nullable_is_boxed(x, inputs.under)
                        && matches!(ctx.box_op(id, x), BoxOp::BoxNull(_))
                    {
                        let slot = *fresh;
                        *fresh += 1;
                        box_wrap_nullable(ir, id, x, inputs.under, slot);
                    } else {
                        box_wrap(ir, id, x);
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use krusty::ir::{IrConst, IrFunction};
    use krusty::types::type_name;

    fn make_inputs<'a>(
        rets: &'a [Ty],
        fields: &'a [Vec<Ty>],
        slots: &'a HashMap<u32, Ty>,
        under: &'a Under,
        field_getters: &'a FieldGetters,
        carrier_unboxes: &'a CarrierUnboxes,
    ) -> ReprInputs<'a> {
        ReprInputs {
            rets,
            fields,
            slots,
            under,
            field_getters,
            carrier_unboxes,
        }
    }

    fn ctor_impl(ir: &mut IrFile, x: TypeName, arg: ExprId) -> ExprId {
        ir.add_expr(IrExpr::Call {
            callee: Box::new(Callee::Static {
                owner: x,
                name: "constructor-impl".to_string(),
                descriptor: String::new(),
                inline: krusty::libraries::InlineKind::None,
            }),
            dispatch_receiver: None,
            args: vec![arg],
        })
    }

    fn is_box_adapter(expr: &IrExpr, x: TypeName) -> bool {
        matches!(
            expr,
            IrExpr::Call { callee, .. }
                if matches!(
                    &**callee,
                    Callee::ValueClassAdapter {
                        adapter: ValueClassAdapter::Box,
                        owner,
                    } if *owner == x
                )
        )
    }

    #[test]
    fn boxes_nullable_primitive_value_class_lambda_tails() {
        let mut ir = IrFile::default();
        let i_vc = type_name("test/I");
        let under = HashMap::from_iter([(i_vc, Ty::Int)]);
        let fields = Vec::new();
        let slots = HashMap::default();
        let field_getters = FieldGetters::default();
        let carrier_unboxes = CarrierUnboxes::default();

        let null_tail = ir.add_expr(IrExpr::Const(IrConst::Null));
        ir.set_logical_type(null_tail, Ty::Null);
        let one = ir.add_expr(IrExpr::Const(IrConst::Int(1)));
        let ctor_tail = ctor_impl(&mut ir, i_vc, one);
        ir.set_logical_type(ctor_tail, Ty::obj_name(i_vc));

        let ret_i_null = Ty::nullable(Ty::obj_name(i_vc));
        ir.functions.push(IrFunction {
            name: "f0".to_string(),
            param_checks: Vec::new(),
            params: Vec::new(),
            ret: Ty::obj("java/lang/Object"),
            body: Some(null_tail),
            is_static: false,
            dispatch_receiver: None,
        });
        ir.functions.push(IrFunction {
            name: "f1".to_string(),
            param_checks: Vec::new(),
            params: Vec::new(),
            ret: Ty::obj("java/lang/Object"),
            body: Some(ctor_tail),
            is_static: false,
            dispatch_receiver: None,
        });
        let rets = vec![ret_i_null, ret_i_null];
        let inputs = make_inputs(
            &rets,
            &fields,
            &slots,
            &under,
            &field_getters,
            &carrier_unboxes,
        );
        let mut fresh = 10;

        box_lambda_tail(&mut ir, 0, null_tail, inputs, &mut fresh);
        box_lambda_tail(&mut ir, 1, ctor_tail, inputs, &mut fresh);

        assert_eq!(ir.functions[0].ret, ret_i_null);
        assert_eq!(ir.functions[1].ret, ret_i_null);
        assert!(matches!(ir.expr(null_tail), IrExpr::Const(IrConst::Null)));
        assert!(is_box_adapter(ir.expr(ctor_tail), i_vc));
        assert_eq!(fresh, 10);
    }

    #[test]
    fn boxes_nullable_nullable_ref_value_class_lambda_tails_without_null_guard() {
        let mut ir = IrFile::default();
        let n_vc = type_name("test/N");
        let under = HashMap::from_iter([(n_vc, Ty::nullable(Ty::String))]);
        let fields = Vec::new();
        let slots = HashMap::default();
        let field_getters = FieldGetters::default();
        let carrier_unboxes = CarrierUnboxes::default();

        let null_tail = ir.add_expr(IrExpr::Const(IrConst::Null));
        ir.set_logical_type(null_tail, Ty::Null);
        let null_arg = ir.add_expr(IrExpr::Const(IrConst::Null));
        let wrapped_null = ctor_impl(&mut ir, n_vc, null_arg);
        ir.set_logical_type(wrapped_null, Ty::obj_name(n_vc));

        let ret_n_null = Ty::nullable(Ty::obj_name(n_vc));
        for (idx, body) in [null_tail, wrapped_null].into_iter().enumerate() {
            ir.functions.push(IrFunction {
                name: format!("n{idx}"),
                param_checks: Vec::new(),
                params: Vec::new(),
                ret: Ty::obj("java/lang/Object"),
                body: Some(body),
                is_static: false,
                dispatch_receiver: None,
            });
        }
        let rets = vec![ret_n_null, ret_n_null];
        let inputs = make_inputs(
            &rets,
            &fields,
            &slots,
            &under,
            &field_getters,
            &carrier_unboxes,
        );
        let mut fresh = 10;

        box_lambda_tail(&mut ir, 0, null_tail, inputs, &mut fresh);
        box_lambda_tail(&mut ir, 1, wrapped_null, inputs, &mut fresh);

        assert_eq!(ir.functions[0].ret, ret_n_null);
        assert!(matches!(ir.expr(null_tail), IrExpr::Const(IrConst::Null)));
        assert!(is_box_adapter(ir.expr(wrapped_null), n_vc));
        assert_eq!(fresh, 10);
    }

    #[test]
    fn boxes_nullable_non_null_ref_value_class_lambda_tails_with_null_guard_only_when_nullable() {
        let mut ir = IrFile::default();
        let s_vc = type_name("test/S");
        let under = HashMap::from_iter([(s_vc, Ty::String)]);
        let fields = Vec::new();
        let slots = HashMap::from_iter([
            (0u32, Ty::nullable(Ty::obj_name(s_vc))),
            (1u32, Ty::obj_name(s_vc)),
        ]);
        let field_getters = FieldGetters::default();
        let carrier_unboxes = CarrierUnboxes::default();

        let null_tail = ir.add_expr(IrExpr::Const(IrConst::Null));
        ir.set_logical_type(null_tail, Ty::Null);
        let nullable_slot_tail = ir.add_expr(IrExpr::GetValue(0));
        ir.set_logical_type(nullable_slot_tail, Ty::nullable(Ty::obj_name(s_vc)));
        let non_null_slot_tail = ir.add_expr(IrExpr::GetValue(1));
        ir.set_logical_type(non_null_slot_tail, Ty::obj_name(s_vc));

        let ret_s_null = Ty::nullable(Ty::obj_name(s_vc));
        for (idx, body) in [null_tail, nullable_slot_tail, non_null_slot_tail]
            .into_iter()
            .enumerate()
        {
            ir.functions.push(IrFunction {
                name: format!("s{idx}"),
                param_checks: Vec::new(),
                params: Vec::new(),
                ret: Ty::obj("java/lang/Object"),
                body: Some(body),
                is_static: false,
                dispatch_receiver: None,
            });
        }
        let rets = vec![ret_s_null, ret_s_null, ret_s_null];
        let inputs = make_inputs(
            &rets,
            &fields,
            &slots,
            &under,
            &field_getters,
            &carrier_unboxes,
        );
        let mut fresh = 10;

        box_lambda_tail(&mut ir, 0, null_tail, inputs, &mut fresh);
        box_lambda_tail(&mut ir, 1, nullable_slot_tail, inputs, &mut fresh);
        box_lambda_tail(&mut ir, 2, non_null_slot_tail, inputs, &mut fresh);

        assert!(matches!(ir.expr(null_tail), IrExpr::Const(IrConst::Null)));
        assert!(matches!(
            ir.expr(nullable_slot_tail),
            IrExpr::Block {
                value: Some(when_id),
                ..
            } if ir.null_guards.contains(when_id)
        ));
        assert!(is_box_adapter(ir.expr(non_null_slot_tail), s_vc));
        assert_eq!(fresh, 11);
    }

    #[test]
    fn boxes_nullable_suspend_call_tail_from_recorded_carrier() {
        let mut ir = IrFile::default();
        let s_vc = type_name("test/S");
        ir.insert_external_value_class_name(s_vc, Ty::String);
        let under = HashMap::from_iter([(s_vc, Ty::String)]);
        let fields = Vec::new();
        let slots = HashMap::default();
        let field_getters = FieldGetters::default();
        let carrier_unboxes = CarrierUnboxes::default();

        let suspend_result = krusty::ir::IrValueClassSuspendResult::Carrier {
            classifier: s_vc,
            carrier: Ty::nullable(Ty::String),
        };

        let direct_suspend = ir.add_expr(IrExpr::Call {
            callee: Box::new(Callee::Virtual {
                owner: type_name("test/Resolver"),
                name: "resolve".to_string(),
                descriptor: "()Ljava/lang/String;".to_string(),
                params: None,
                interface: true,
                module_target: None,
                target: None,
            }),
            dispatch_receiver: None,
            args: Vec::new(),
        });
        ir.value_class_suspend_calls
            .insert(direct_suspend, suspend_result);

        let wrapped_producer = ir.add_expr(IrExpr::Call {
            callee: Box::new(Callee::Virtual {
                owner: type_name("test/Resolver"),
                name: "resolve".to_string(),
                descriptor: "()Ljava/lang/String;".to_string(),
                params: None,
                interface: true,
                module_target: None,
                target: None,
            }),
            dispatch_receiver: None,
            args: Vec::new(),
        });
        ir.value_class_suspend_calls
            .insert(wrapped_producer, suspend_result);
        let coerced_suspend = ir.add_expr(IrExpr::type_op(
            krusty::ir::IrTypeOp::ImplicitCoercion,
            wrapped_producer,
            Ty::nullable(Ty::String),
        ));

        let ret_s_null = Ty::nullable(Ty::obj_name(s_vc));
        for (idx, body) in [direct_suspend, coerced_suspend].into_iter().enumerate() {
            ir.functions.push(IrFunction {
                name: format!("susp{idx}"),
                param_checks: Vec::new(),
                params: Vec::new(),
                ret: Ty::obj("java/lang/Object"),
                body: Some(body),
                is_static: false,
                dispatch_receiver: None,
            });
        }
        let rets = vec![ret_s_null, ret_s_null];
        let inputs = make_inputs(
            &rets,
            &fields,
            &slots,
            &under,
            &field_getters,
            &carrier_unboxes,
        );
        let mut fresh = 10;

        box_lambda_tail(&mut ir, 0, direct_suspend, inputs, &mut fresh);
        box_lambda_tail(&mut ir, 1, coerced_suspend, inputs, &mut fresh);

        for tail in [direct_suspend, coerced_suspend] {
            assert!(matches!(
                ir.expr(tail),
                IrExpr::Block {
                    value: Some(when_id),
                    ..
                } if ir.null_guards.contains(when_id)
            ));
        }
        assert_eq!(fresh, 12);
    }
}
