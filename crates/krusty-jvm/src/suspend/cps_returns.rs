//! The returns of a body that takes the CPS signature: every one yields an `Object`, and the body
//! ends in one.

use super::{object_ty, stmt_diverges};
use krusty::backend::coroutines::expr_calls_suspend;
use krusty::fx_hash::HashSet;
use krusty::ir::{for_each_child, ExprId, IrExpr, IrFile, IrTypeOp};
use krusty::types::Ty;

/// [`return_erased_generic_unit_call`] for every function body: the call need not be a suspension
/// (`fun f(): Any? = run { save() }` returns the erased result as well).
pub(crate) fn return_erased_generic_unit_calls(
    ir: &mut IrFile,
    defaults: &crate::default_call_operands::DefaultCallOperands,
) {
    for function in 0..ir.functions.len() {
        if let Some(body) = ir.functions[function].body {
            return_erased_generic_unit_call(ir, body, defaults);
        }
    }
}

/// kotlinc's result of a body that ends in a call that `returns_erased_generic_unit` describes:
/// the call's erased result is what the function returns, where the lowering left it as a
/// statement ahead of the `Unit` return, or under the `Unit` that widens it.
fn return_erased_generic_unit_call(
    ir: &mut IrFile,
    body: ExprId,
    defaults: &crate::default_call_operands::DefaultCallOperands,
) {
    let IrExpr::Block { stmts, value: None } = ir.exprs[body as usize].clone() else {
        return;
    };
    let [.., tail] = stmts.as_slice() else {
        return;
    };
    let tail = *tail;
    match ir.exprs[tail as usize].clone() {
        IrExpr::Return(None) if ir.implicit_return_end_line(tail).is_some() => {
            let [before @ .., statement, _] = stmts.as_slice() else {
                return;
            };
            let call = through_empty_blocks(ir, *statement);
            if !defaults.returns_erased_generic_unit(ir, call) {
                return;
            }
            ir.exprs[tail as usize] = IrExpr::Return(Some(call));
            ir.exprs[body as usize] = IrExpr::Block {
                stmts: before.iter().copied().chain([tail]).collect(),
                value: None,
            };
        }
        IrExpr::Return(Some(value)) => {
            // The `Unit` coercion of a call is a block that runs it and yields the singleton.
            let mut parent = None;
            let mut current = value;
            loop {
                match ir.exprs[current as usize] {
                    IrExpr::TypeOp { arg, .. } => {
                        parent = Some(current);
                        current = arg;
                    }
                    IrExpr::Block {
                        ref stmts,
                        value: Some(inner),
                    } if stmts.is_empty() => {
                        parent = Some(current);
                        current = inner;
                    }
                    _ => break,
                }
            }
            let IrExpr::Block {
                stmts,
                value: Some(unit),
            } = ir.exprs[current as usize].clone()
            else {
                return;
            };
            let [call] = stmts.as_slice() else {
                return;
            };
            let call = through_empty_blocks(ir, *call);
            if !matches!(ir.exprs[unit as usize], IrExpr::UnitInstance)
                || !defaults.returns_erased_generic_unit(ir, call)
            {
                return;
            }
            match parent.map(|parent| &mut ir.exprs[parent as usize]) {
                Some(IrExpr::TypeOp { arg, .. }) => *arg = call,
                Some(IrExpr::Block { value, .. }) => *value = Some(call),
                _ => ir.exprs[tail as usize] = IrExpr::Return(Some(call)),
            }
        }
        _ => {}
    }
}

/// `expression` without the statement-less blocks that only group it.
fn through_empty_blocks(ir: &IrFile, mut expression: ExprId) -> ExprId {
    while let IrExpr::Block {
        stmts,
        value: Some(inner),
    } = &ir.exprs[expression as usize]
    {
        if !stmts.is_empty() {
            break;
        }
        expression = *inner;
    }
    expression
}

/// Ensure a leaf suspend fn's body ends with a `return` (its CPS method returns `Object`; without this a
/// fall-through body verifies as "control flow falls through code end"). Idempotent: a body already
/// ending in `return`/`throw` is left alone. A trailing VALUE becomes `return box(value)`; a statement
/// body / a `Unit` fn runs the body for effect and returns `Unit.INSTANCE`, which it returns.
///
/// Returns every synthesized `Unit.INSTANCE` so the caller can give each physical return the
/// function's closing source line.
/// Synthesize a trailing return when `body` falls through, and mark any synthesized
/// `Unit.INSTANCE` returns with `fid`'s closing line as fallthrough returns.
pub(super) fn ensure_fallthrough_return(
    ir: &mut IrFile,
    fid: u32,
    body: ExprId,
    unit_ret: bool,
    suspend_set: &HashSet<u32>,
) {
    let returns = ensure_tail_return(ir, body, unit_ret, suspend_set);
    if let Some(close) = ir.function_position(fid).close_line {
        for returned in returns {
            ir.mark_fallthrough_return_line(returned, close);
        }
    }
}

/// Returns the `ExprId`s of any synthesized `Unit.INSTANCE` returns so callers can mark their
/// fallthrough closing line.
pub(super) fn ensure_tail_return(
    ir: &mut IrFile,
    body: ExprId,
    unit_ret: bool,
    suspend_set: &HashSet<u32>,
) -> Vec<ExprId> {
    let IrExpr::Block { stmts, value } = ir.exprs[body as usize].clone() else {
        return Vec::new();
    };
    let mut stmts = stmts;
    let mut added_returns = Vec::new();
    match value {
        Some(v) if !unit_ret => {
            let boxed = ir.add_expr(IrExpr::type_op(IrTypeOp::ImplicitCoercion, v, object_ty()));
            stmts.push(ir.add_expr(IrExpr::Return(Some(boxed))));
        }
        Some(v) => {
            // A terminal safe call keeps its selected arm through the physical return. kotlinc
            // writes one `Unit.INSTANCE; areturn` after the selector and another after the null
            // arm instead of joining them ahead of a shared return.
            if let Some(returns) = return_unit_from_safe_call_arms(ir, v, suspend_set) {
                stmts.push(v);
                added_returns.extend(returns);
                ir.exprs[body as usize] = IrExpr::Block { stmts, value: None };
                return added_returns;
            }
            // Every other `Unit` tail runs for effect, then returns the singleton once.
            stmts.push(v);
            let unit = ir.add_expr(IrExpr::UnitInstance);
            let returned = ir.add_expr(IrExpr::Return(Some(unit)));
            stmts.push(returned);
            added_returns.push(returned);
        }
        None => {
            // A block-bodied `Unit` function records its final safe call as the last statement,
            // rather than as the block value handled above. It has the same terminal-arm layout.
            if let Some(returns) = stmts
                .last()
                .copied()
                .and_then(|tail| return_unit_from_safe_call_arms(ir, tail, suspend_set))
            {
                added_returns.extend(returns);
                ir.exprs[body as usize] = IrExpr::Block { stmts, value: None };
                return added_returns;
            }
            // Statement body. If it doesn't already terminate, return `Unit.INSTANCE` (a leaf suspend fn
            // with a `Unit`/no-value body).
            let terminates = stmts.last().is_some_and(|&s| stmt_diverges(ir, s));
            if !terminates {
                let unit = ir.add_expr(IrExpr::UnitInstance);
                let returned = ir.add_expr(IrExpr::Return(Some(unit)));
                stmts.push(returned);
                added_returns.push(returned);
            }
        }
    }
    ir.exprs[body as usize] = IrExpr::Block { stmts, value: None };
    added_returns
}

/// Put a `Unit` return into each live arm of a terminal safe call whose other arm returns.
///
/// The frontend's null-guard identity is the semantic distinction from an arbitrary conditional;
/// wrapper blocks and checked coercions merely carry that identity to the function tail.
fn return_unit_from_safe_call_arms(
    ir: &mut IrFile,
    mut expression: ExprId,
    suspend_set: &HashSet<u32>,
) -> Option<Vec<ExprId>> {
    loop {
        match ir.exprs[expression as usize] {
            IrExpr::TypeOp { arg, .. } => expression = arg,
            IrExpr::Block {
                value: Some(value), ..
            } => expression = value,
            _ => break,
        }
    }
    if !ir.null_guards.contains(&expression) || ir.elvis_safe_call_guards.contains(&expression) {
        return None;
    }
    let IrExpr::When { branches, origin } = ir.exprs[expression as usize].clone() else {
        return None;
    };
    // Only a selected arm that already returns, the tail suspension call kotlinc's tail-call
    // lowering returns, makes the other arm return on its own. A safe call without one joins its
    // arms ahead of a shared return.
    if !branches.iter().any(|(_, branch)| {
        stmt_diverges(ir, *branch) || expr_calls_suspend(ir, *branch, suspend_set)
    }) {
        return None;
    }
    let mut returns = Vec::with_capacity(branches.len());
    let branches = branches
        .into_iter()
        .map(|(condition, branch)| {
            if stmt_diverges(ir, branch) {
                return (condition, branch);
            }
            let unit = ir.add_expr(IrExpr::UnitInstance);
            let returned = ir.add_expr(IrExpr::Return(Some(unit)));
            returns.push(returned);
            let branch = match ir.exprs[branch as usize].clone() {
                IrExpr::Block { mut stmts, value } => {
                    stmts.extend(value);
                    stmts.push(returned);
                    ir.add_expr(IrExpr::Block { stmts, value: None })
                }
                _ => ir.add_expr(IrExpr::Block {
                    stmts: vec![branch, returned],
                    value: None,
                }),
            };
            (condition, branch)
        })
        .collect();
    ir.exprs[expression as usize] = IrExpr::When { branches, origin };
    Some(returns)
}

/// Wrap the value of every `Return` reachable from `e` in an `ImplicitCoercion` to `Object`.
pub(super) fn box_returns(ir: &mut IrFile, e: ExprId) -> bool {
    match ir.exprs[e as usize].clone() {
        IrExpr::Return(None) => {
            // The CPS method returns `Object`, so a BARE `return` — a `Unit`-returning suspend fn's early
            // exit (`x ?: return`, `if (…) return`) — must `areturn Unit.INSTANCE`, not a void `return`
            // (which fails verification: "Method expects a return value"). Every other return in the
            // assembled state machine already yields a value.
            let unit = ir.add_expr(IrExpr::UnitInstance);
            ir.exprs[e as usize] = IrExpr::Return(Some(unit));
            true
        }
        IrExpr::Return(Some(v)) => {
            // Already an Object-yielding suspension return (COROUTINE_SUSPENDED) needs no box; but a
            // double coercion to Object is harmless (identity on a reference), so box uniformly.
            let boxed = ir.add_expr(IrExpr::type_op(IrTypeOp::ImplicitCoercion, v, object_ty()));
            ir.exprs[e as usize] = IrExpr::Return(Some(boxed));
            box_returns(ir, v)
        }
        // A lambda argument (`m.map { it.value }`) is a VALUE whose impl function is a separate body,
        // but the canonical child walk exposes only what this function owns: its captures, which are
        // evaluated in this frame, and its retained `inline_body`. A `Return` that survives in an
        // inline body is a NON-LOCAL return by construction — the template preparation already turned
        // every local `return@label` into a labelled exit — and the classpath-inline splice realizes
        // it as a return from THIS method. It must box exactly like a return written in the body
        // proper: `twice(1) { x -> if (x == 2) return 100; x }` in a CPS body otherwise leaves
        // `bipush 100; areturn` (VerifyError: "Bad type on operand stack"), and a bare `return` a void
        // `return` where the `Object` result is expected. So a lambda is NOT a leaf here.
        //
        // The invariant covers returns that leave the template being spliced. A `return@outer` in a
        // lambda nested inside another emit-time-spliced lambda is prepared only by the INNER
        // template (`reachable_checked_returns` stops at a nested lambda), survives as a raw `Return`,
        // and the emitter realizes it as this method's — a pre-existing gap; boxing it here keeps
        // that shape at least loadable and is not what makes it wrong.
        //
        // Return boxing is a tree rewrite, not an IR-shape validator. Use the canonical child relation
        // so adding an unrelated expression kind cannot make an otherwise valid suspend function
        // unsupported. Unsupported coroutine control-flow is rejected by the state-machine flattener,
        // where that decision belongs.
        _ => {
            let mut children = Vec::new();
            for_each_child(&ir.exprs, e, &mut |child| children.push(child));
            children.into_iter().all(|child| box_returns(ir, child))
        }
    }
}

/// Where a tail suspension point stands in its parent, so the `return` built around it can take
/// its place.
#[derive(Clone, Copy)]
enum TailSlot {
    Statement(ExprId, usize),
    Value(ExprId),
    Branch(ExprId, usize),
}

/// kotlinc's `TailCallOptimizationLowering`: a suspension point in tail position that no `return`
/// already takes as its value is returned at the function's end, coerced to `Unit` in a `Unit`
/// function. The return carries the body's closing line, which kotlinc marks once the value is on
/// the stack, at the `areturn`; whatever followed the call becomes unreachable.
///
/// `tail_calls` are the suspension points whose result the function may return: every one in a
/// `Unit` function, otherwise those of the function's own result type. Tail positions are the last
/// statement before the first `return` (or before a bare `return` in a `Unit` function, the
/// statement ahead of it), through blocks, `when` branches and coercions to `Unit`.
pub(super) fn return_tail_calls(
    ir: &mut IrFile,
    body: ExprId,
    tail_calls: &[ExprId],
    unit_ret: bool,
    close_line: Option<u32>,
) {
    let mut found = Vec::new();
    collect_tail_calls(ir, body, None, false, tail_calls, unit_ret, &mut found);
    for (node, slot) in found {
        let value = if unit_ret {
            let unit = ir.add_expr(IrExpr::UnitInstance);
            ir.add_expr(IrExpr::Block {
                stmts: vec![node],
                value: Some(unit),
            })
        } else {
            node
        };
        let returned = ir.add_expr(IrExpr::Return(Some(value)));
        if let Some(line) = close_line {
            ir.set_source_line(returned, line);
        }
        match slot {
            TailSlot::Statement(block, index) => {
                if let IrExpr::Block { stmts, .. } = &mut ir.exprs[block as usize] {
                    stmts[index] = returned;
                }
            }
            TailSlot::Value(block) => {
                if let IrExpr::Block { value, .. } = &mut ir.exprs[block as usize] {
                    *value = Some(returned);
                }
            }
            TailSlot::Branch(when, index) => {
                if let IrExpr::When { branches, .. } = &mut ir.exprs[when as usize] {
                    branches[index].1 = returned;
                }
            }
        }
    }
}

fn collect_tail_calls(
    ir: &IrFile,
    expression: ExprId,
    slot: Option<TailSlot>,
    immediate_return: bool,
    tail_calls: &[ExprId],
    unit_ret: bool,
    found: &mut Vec<(ExprId, TailSlot)>,
) {
    let recurse = |expression, slot, immediate_return, found: &mut Vec<_>| {
        collect_tail_calls(
            ir,
            expression,
            slot,
            immediate_return,
            tail_calls,
            unit_ret,
            found,
        );
    };
    match &ir.exprs[expression as usize] {
        _ if tail_calls.contains(&expression) => {
            if let Some(slot) = slot.filter(|_| !immediate_return) {
                found.push((expression, slot));
            }
        }
        IrExpr::Block { stmts, value } => {
            // A `Unit` coercion block wraps its effect in `Block { stmts, value: Some(Unit) }`.
            // In a `Unit` function, the coercion's `Unit` (recorded as such by lowering) is not
            // a source expression after the tail statement; a source `Unit` stays one.
            let trailing_value =
                value.filter(|&v| !(unit_ret && !stmts.is_empty() && ir.is_unit_coercion_value(v)));
            // kotlinc's block ends in its value as its last statement.
            let statements: Vec<ExprId> = stmts.iter().copied().chain(trailing_value).collect();
            if let Some(index) = tail_statement(ir, &statements, unit_ret) {
                let slot = if index == stmts.len() {
                    TailSlot::Value(expression)
                } else {
                    TailSlot::Statement(expression, index)
                };
                recurse(statements[index], Some(slot), false, found);
            }
        }
        IrExpr::When { branches, .. } => {
            for (index, &(_, result)) in branches.iter().enumerate() {
                recurse(
                    result,
                    Some(TailSlot::Branch(expression, index)),
                    false,
                    found,
                );
            }
        }
        &IrExpr::Return(Some(value)) => recurse(value, slot, true, found),
        &IrExpr::TypeOp {
            op: IrTypeOp::ImplicitCoercion,
            arg,
            type_operand,
            ..
        } if type_operand == Ty::Unit || tail_calls.contains(&arg) => {
            if tail_calls.contains(&arg) {
                if let Some(slot) = slot.filter(|_| !immediate_return) {
                    found.push((expression, slot));
                }
            } else {
                // kotlinc visits the coerced operand: a block or `when` keeps its tail positions.
                recurse(arg, None, false, found);
            }
        }
        // A call's result can cross two checked reads: the declaration's own, then the substituted
        // type's. kotlinc returns the callee's result as it is through every one of them.
        &IrExpr::TypeOp {
            op: IrTypeOp::ImplicitCoercion,
            arg,
            ..
        } if coerces_tail_call(ir, arg, tail_calls) => {
            if let Some(slot) = slot.filter(|_| !immediate_return) {
                found.push((expression, slot));
            }
        }
        _ => {}
    }
}

/// Whether `expression` is a tail call under one or more implicit coercions.
fn coerces_tail_call(ir: &IrFile, expression: ExprId, tail_calls: &[ExprId]) -> bool {
    let produced = crate::call_result_boundaries::through_implicit_coercions(ir, expression);
    produced != expression && tail_calls.contains(&produced)
}

/// kotlinc's `findTailCall` over one block's statements: the first `return`, unless it is a `Unit`
/// function's bare `return`, whose tail is the statement ahead of it; with no `return`, the last
/// statement.
fn tail_statement(ir: &IrFile, stmts: &[ExprId], unit_ret: bool) -> Option<usize> {
    let Some(index) = stmts
        .iter()
        .position(|&statement| matches!(ir.exprs[statement as usize], IrExpr::Return(_)))
    else {
        return stmts.len().checked_sub(1);
    };
    let bare_unit_return = unit_ret
        && match ir.exprs[stmts[index] as usize] {
            IrExpr::Return(None) => true,
            IrExpr::Return(Some(value)) => matches!(ir.exprs[value as usize], IrExpr::UnitInstance),
            _ => false,
        };
    if bare_unit_return {
        tail_statement(ir, &stmts[..index], unit_ret)
    } else {
        Some(index)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use krusty::ir::{Callee, IrConst, IrWhenOrigin};

    fn dummy_call(ir: &mut IrFile, ret: Ty) -> ExprId {
        ir.add_expr(IrExpr::Call {
            callee: Box::new(Callee::Static {
                owner: krusty::types::type_name("demo/Host"),
                name: "await".to_owned(),
                descriptor: "()Ljava/lang/Object;".to_owned(),
                inline: krusty::libraries::InlineKind::None,
            }),
            dispatch_receiver: None,
            args: Vec::new(),
        })
        .tap(|&expr| ir.set_logical_type(expr, ret))
    }

    trait ExprTap: Sized {
        fn tap(self, f: impl FnOnce(&Self)) -> Self {
            f(&self);
            self
        }
    }
    impl ExprTap for ExprId {}

    #[test]
    fn return_unit_from_safe_call_arms_skips_elvis_guards() {
        let mut ir = IrFile::with_package(None);
        let cond_plain = ir.add_expr(IrExpr::Const(IrConst::Boolean(true)));
        let selected_unit = ir.add_expr(IrExpr::UnitInstance);
        let arm_plain = ir.add_expr(IrExpr::Return(Some(selected_unit)));
        let fallback_plain = ir.add_expr(IrExpr::UnitInstance);
        let plain_when = ir.add_expr(IrExpr::When {
            branches: vec![(Some(cond_plain), arm_plain), (None, fallback_plain)],
            origin: IrWhenOrigin::Synthesized,
        });
        ir.null_guards.insert(plain_when);

        let joined_arm = ir.add_expr(IrExpr::UnitInstance);
        let joined_fallback = ir.add_expr(IrExpr::UnitInstance);
        let joined_when = ir.add_expr(IrExpr::When {
            branches: vec![(Some(cond_plain), joined_arm), (None, joined_fallback)],
            origin: IrWhenOrigin::Synthesized,
        });
        ir.null_guards.insert(joined_when);
        assert!(
            return_unit_from_safe_call_arms(&mut ir, joined_when, &HashSet::default()).is_none(),
            "arms that neither return join ahead of one shared return"
        );

        let cond_elvis = ir.add_expr(IrExpr::Const(IrConst::Boolean(false)));
        let arm_elvis = ir.add_expr(IrExpr::UnitInstance);
        let fallback_elvis = ir.add_expr(IrExpr::UnitInstance);
        let elvis_when = ir.add_expr(IrExpr::When {
            branches: vec![(Some(cond_elvis), arm_elvis), (None, fallback_elvis)],
            origin: IrWhenOrigin::Synthesized,
        });
        ir.null_guards.insert(elvis_when);
        ir.elvis_safe_call_guards.insert(elvis_when);

        assert!(
            return_unit_from_safe_call_arms(&mut ir, elvis_when, &HashSet::default()).is_none()
        );
        let plain_returns =
            return_unit_from_safe_call_arms(&mut ir, plain_when, &HashSet::default())
                .expect("plain safe call guard adds terminal returns");
        assert_eq!(
            plain_returns.len(),
            1,
            "the arm that does not return gets one"
        );
    }

    #[test]
    fn a_tail_call_under_two_coercions_is_returned_from_its_branch() {
        let mut ir = IrFile::with_package(None);
        let cond = ir.add_expr(IrExpr::Const(IrConst::Boolean(true)));
        let call = dummy_call(&mut ir, Ty::obj("demo/Value"));
        let declared = ir.add_expr(IrExpr::type_op(
            IrTypeOp::ImplicitCoercion,
            call,
            Ty::obj("demo/Value"),
        ));
        let substituted = ir.add_expr(IrExpr::type_op(
            IrTypeOp::ImplicitCoercion,
            declared,
            Ty::obj("demo/Value"),
        ));
        let other = ir.add_expr(IrExpr::Const(IrConst::Null));
        let branch = ir.add_expr(IrExpr::Block {
            stmts: Vec::new(),
            value: Some(substituted),
        });
        let when_expr = ir.add_expr(IrExpr::When {
            branches: vec![(Some(cond), branch), (None, other)],
            origin: IrWhenOrigin::If,
        });
        let ret = ir.add_expr(IrExpr::Return(Some(when_expr)));
        let body = ir.add_expr(IrExpr::Block {
            stmts: vec![ret],
            value: None,
        });

        return_tail_calls(&mut ir, body, &[call], false, None);
        let IrExpr::When { branches, .. } = ir.expr(when_expr) else {
            panic!("expected when");
        };
        let IrExpr::Block {
            value: Some(returned),
            ..
        } = ir.expr(branches[0].1)
        else {
            panic!("expected a block ending in a return");
        };
        assert!(matches!(ir.expr(*returned), IrExpr::Return(Some(value)) if *value == substituted));
    }

    #[test]
    fn a_tail_call_under_two_coercions_is_returned_from_its_branch() {
        let mut ir = IrFile::with_package(None);
        let cond = ir.add_expr(IrExpr::Const(IrConst::Boolean(true)));
        let call = dummy_call(&mut ir, Ty::obj("demo/Value"));
        let declared = ir.add_expr(IrExpr::type_op(
            IrTypeOp::ImplicitCoercion,
            call,
            Ty::obj("demo/Value"),
        ));
        let substituted = ir.add_expr(IrExpr::type_op(
            IrTypeOp::ImplicitCoercion,
            declared,
            Ty::obj("demo/Value"),
        ));
        let other = ir.add_expr(IrExpr::Const(IrConst::Null));
        let branch = ir.add_expr(IrExpr::Block {
            stmts: Vec::new(),
            value: Some(substituted),
        });
        let when_expr = ir.add_expr(IrExpr::When {
            branches: vec![(Some(cond), branch), (None, other)],
            origin: IrWhenOrigin::If,
        });
        let ret = ir.add_expr(IrExpr::Return(Some(when_expr)));
        let body = ir.add_expr(IrExpr::Block {
            stmts: vec![ret],
            value: None,
        });

        return_tail_calls(&mut ir, body, &[call], false, None);
        let IrExpr::When { branches, .. } = ir.expr(when_expr) else {
            panic!("expected when");
        };
        let IrExpr::Block {
            value: Some(returned),
            ..
        } = ir.expr(branches[0].1)
        else {
            panic!("expected a block ending in a return");
        };
        assert!(matches!(ir.expr(*returned), IrExpr::Return(Some(value)) if *value == substituted));
    }

    #[test]
    fn return_tail_calls_descends_into_coerced_unit_blocks_and_preserves_explicit_unit() {
        let mut ir = IrFile::with_package(None);
        let cond = ir.add_expr(IrExpr::Const(IrConst::Boolean(true)));
        let call = dummy_call(&mut ir, Ty::Unit);
        let synth_unit = ir.add_expr(IrExpr::UnitInstance);
        ir.fir_origins.insert(
            synth_unit,
            krusty::ir::IrNodeOrigin::Synthetic {
                cause: krusty::fir::OriginId::from_raw(0),
                kind: krusty::fir::SyntheticOriginKind::UnitCoercion,
            },
        );
        let coerced_branch = ir.add_expr(IrExpr::Block {
            stmts: vec![call],
            value: Some(synth_unit),
        });
        let else_empty = ir.add_expr(IrExpr::Block {
            stmts: Vec::new(),
            value: None,
        });
        let when_expr = ir.add_expr(IrExpr::When {
            branches: vec![(Some(cond), coerced_branch), (None, else_empty)],
            origin: IrWhenOrigin::If,
        });
        let body = ir.add_expr(IrExpr::Block {
            stmts: vec![when_expr],
            value: None,
        });

        return_tail_calls(&mut ir, body, &[call], true, Some(42));
        let IrExpr::Block { stmts, .. } = ir.expr(coerced_branch) else {
            panic!("expected block");
        };
        assert_eq!(ir.source_line(stmts[0]), Some(42));
        assert!(matches!(ir.expr(stmts[0]), IrExpr::Return(Some(_))));

        // A source `Unit` after the suspension, which no coercion recorded, prevents tail-call
        // return: it is the block's value, not a coercion's.
        let mut explicit_ir = IrFile::with_package(None);
        let cond2 = explicit_ir.add_expr(IrExpr::Const(IrConst::Boolean(true)));
        let call2 = dummy_call(&mut explicit_ir, Ty::Unit);
        let explicit_unit = explicit_ir.add_expr(IrExpr::UnitInstance);
        let explicit_branch = explicit_ir.add_expr(IrExpr::Block {
            stmts: vec![call2],
            value: Some(explicit_unit),
        });
        let when2 = explicit_ir.add_expr(IrExpr::When {
            branches: vec![(Some(cond2), explicit_branch)],
            origin: IrWhenOrigin::If,
        });
        let body2 = explicit_ir.add_expr(IrExpr::Block {
            stmts: vec![when2],
            value: None,
        });
        return_tail_calls(&mut explicit_ir, body2, &[call2], true, None);
        let IrExpr::When { branches, .. } = explicit_ir.expr(when2) else {
            panic!("expected when");
        };
        assert_eq!(branches[0].1, explicit_branch);
    }

    #[test]
    fn return_tail_calls_handles_optional_close_line_in_expression_bodies() {
        let mut ir = IrFile::with_package(None);
        let cond = ir.add_expr(IrExpr::Const(IrConst::Boolean(true)));
        let call = dummy_call(&mut ir, Ty::Int);
        let fallback = ir.add_expr(IrExpr::Const(IrConst::Int(2)));
        let when_expr = ir.add_expr(IrExpr::When {
            branches: vec![(Some(cond), call), (None, fallback)],
            origin: IrWhenOrigin::If,
        });
        let ret = ir.add_expr(IrExpr::Return(Some(when_expr)));
        let body = ir.add_expr(IrExpr::Block {
            stmts: vec![ret],
            value: None,
        });

        return_tail_calls(&mut ir, body, &[call], false, None);
        let IrExpr::When { branches, .. } = ir.expr(when_expr) else {
            panic!("expected when");
        };
        assert!(matches!(ir.expr(branches[0].1), IrExpr::Return(Some(c)) if *c == call));
        assert_eq!(ir.source_line(branches[0].1), None);
    }
}
