//! Lifting a suspension out of an operand position, so the state machine can split there.
//!
//! The flattener can only split a suspend function at a STATEMENT boundary. A suspension buried in
//! an operand — an enum lookup's name, an array's size, a class literal's receiver — has no such
//! boundary, so it is first rewritten to a preceding temp and the operand becomes a read of that
//! temp. Every node kind that evaluates an operand before itself needs an arm here; a node with no
//! arm leaves the suspension where it is and the whole FILE is declined:
//!
//! ```text
//! error: krusty: this suspend-function shape is not yet supported by the IR backend
//! ```
//!
//! Operand order is the contract. Operands are hoisted left to right so each temp is declared in
//! the order the source evaluates it, and each operand is hoisted exactly once.

use crate::fx_hash::{HashMap, HashSet};

use crate::ir::{ExprId, IrExpr, IrFile, IrTypeOp};
use crate::types::Ty;

use super::block_splicing::{
    diverging_value_consumer_statements, preserve_replacement_logical_type,
};
use super::control_flow::expr_contains_owned_loop_jump;
use super::statement_normalization::{
    demote_block_value_to_statement, normalize_statement_try_results,
};
use super::suspension_points::{
    expr_calls_suspend, is_suspension_point, recorded_suspension_result, suspend_call_fid,
    value_class_suspension_result, when_cond_suspends, when_initializer_needs_statement,
};
use super::value_namespace::{is_rematerialized_null, max_value_index, spliced_body_value_types};
use super::value_try::{bind_value_try_to_fresh_local, desugar_value_try, suspending_value_try};
use super::value_when::{bind_value_when_to_fresh_local, normalize_value_when, value_when};
use super::SuspensionTyping;

/// `when` branches: each `(condition, body)` (an `else` branch has `condition = None`).
type Branches = Vec<(Option<ExprId>, ExprId)>;

fn object_ty() -> Ty {
    Ty::nullable(Ty::obj("kotlin/Any"))
}

/// Turn a value `when` with a suspending condition into a result local plus a statement decision tree.
/// A Kotlin `when` does *not* evaluate all conditions eagerly: condition `n + 1` is reached only after
/// condition `n` was false. Consequently a suspending condition cannot simply be hoisted into the
/// surrounding statement prelude. [`hoist_when_statement_branches`] nests the remaining conditions in
/// the preceding arm's `else`, preserving that scope-tower-like evaluation order exactly.
fn hoist_when_cond_suspensions(
    ir: &mut IrFile,
    expression: ExprId,
    expected_ty: Option<Ty>,
    suspend_set: &HashSet<u32>,
    typing: &SuspensionTyping<'_>,
    value_types: &mut HashMap<u32, Ty>,
    out: &mut Vec<ExprId>,
) -> Option<ExprId> {
    let when_expr = value_when(ir, expression)?;
    if !when_cond_suspends(ir, when_expr, suspend_set) {
        return None;
    }
    let ty = expected_ty
        .or_else(|| match ir.exprs[expression as usize] {
            IrExpr::TypeOp { type_operand, .. } => Some(type_operand),
            _ => ir.logical_type(expression),
        })
        .or_else(|| ir.logical_type(when_expr))?;
    let (declaration, conditional, value) =
        bind_value_when_to_fresh_local(ir, typing.representation, expression, &ty, suspend_set)?;
    value_types.insert(
        match ir.exprs[declaration as usize] {
            IrExpr::Variable { index, .. } => index,
            _ => unreachable!("value-when binding must declare its result local"),
        },
        ty,
    );
    out.push(declaration);
    let IrExpr::When { branches, .. } = ir.exprs[conditional as usize].clone() else {
        unreachable!("value-when binding must produce a statement conditional")
    };
    out.extend(hoist_when_statement_branches(
        ir,
        branches,
        suspend_set,
        typing,
        value_types,
    ));
    Some(value)
}

/// Normalize a statement `when` into a left-to-right decision tree. Each condition's hoisted prelude
/// stays immediately before that condition; later conditions live in the previous condition's `else`
/// block and therefore remain unevaluated after a match.
fn hoist_when_statement_branches(
    ir: &mut IrFile,
    branches: Branches,
    suspend_set: &HashSet<u32>,
    typing: &SuspensionTyping<'_>,
    value_types: &mut HashMap<u32, Ty>,
) -> Vec<ExprId> {
    let Some(((condition, body), rest)) = branches.split_first() else {
        return Vec::new();
    };
    let body = normalize_when_statement_body(ir, *body, suspend_set, typing, value_types);
    let Some(condition) = *condition else {
        debug_assert!(rest.is_empty(), "checked when else branch must be last");
        return vec![body];
    };

    let mut out = Vec::new();
    let condition = hoist_expr(ir, condition, suspend_set, typing, value_types, &mut out);
    let remaining =
        hoist_when_statement_branches(ir, rest.to_vec(), suspend_set, typing, value_types);
    let else_body = ir.add_expr(IrExpr::Block {
        stmts: remaining,
        value: None,
    });
    out.push(ir.add_when(vec![(Some(condition), body), (None, else_body)], Ty::Unit));
    out
}

fn normalize_when_statement_body(
    ir: &mut IrFile,
    body: ExprId,
    suspend_set: &HashSet<u32>,
    typing: &SuspensionTyping<'_>,
    value_types: &mut HashMap<u32, Ty>,
) -> ExprId {
    if matches!(ir.exprs[body as usize], IrExpr::Block { .. }) {
        demote_block_value_to_statement(ir, body);
        hoist_suspensions(ir, body, suspend_set, typing, value_types);
        return body;
    }
    let mut statements = Vec::new();
    hoist_stmt(ir, body, suspend_set, typing, value_types, &mut statements);
    if let [only] = statements.as_slice() {
        *only
    } else {
        ir.add_expr(IrExpr::Block {
            stmts: statements,
            value: None,
        })
    }
}

/// Hoist the suspensions inside the bodies of lambdas that will be SPLICED into this frame.
///
/// A suspension leaves the function by returning `COROUTINE_SUSPENDED`, and an operand already
/// evaluated beside it does not survive that — only locals do, in the continuation's spill fields.
/// So a suspension has to stand alone, with its result bound to a local, exactly as this pass
/// arranges for the suspensions the machine can see. `f(one(it) + one(it))` reaches the second call
/// with the first one's result pending; bound to temps, both are ordinary statements.
///
/// The bodies are rewritten in place where they are blocks; a bare expression body becomes one, so
/// the lambda's `inline_body` is repointed at the new block.
///
/// Each body is typed in ITS OWN value numbering. An `inline_body` is a copy of the lambda's body
/// numbered as the impl method is — captures first, then the lambda's parameters, then the locals
/// the body declares — so the enclosing function's parameter/local table says nothing about the
/// `s` in `s = s + one(x)`, and reads its capture 0 as whatever the enclosing parameter 0 is. The
/// snapshot that keeps `s` off the stack across the suspension is typed from the impl method's
/// declared parameters and the body's own declarations instead; what neither names still declines,
/// as it must.
///
/// `ret` is the ENCLOSING function's return type: the only statement in a spliced body it types is
/// a non-local `return`, which leaves that function. The body's own value is typed by the value
/// itself (see [`desugar_spliced_value_try`]).
pub fn hoist_spliced_inline_bodies(
    ir: &mut IrFile,
    body: ExprId,
    suspend_set: &HashSet<u32>,
    typing: &SuspensionTyping<'_>,
    ret: &Ty,
) {
    let mut seen = HashSet::default();
    hoist_spliced_walk(ir, body, suspend_set, typing, ret, &mut seen);
}

fn hoist_spliced_walk(
    ir: &mut IrFile,
    expression: ExprId,
    suspend_set: &HashSet<u32>,
    typing: &SuspensionTyping<'_>,
    ret: &Ty,
    seen: &mut HashSet<ExprId>,
) {
    if !seen.insert(expression) {
        return;
    }
    if let IrExpr::Lambda {
        impl_fn,
        captures,
        inline_body: Some(inner),
        ..
    } = ir.exprs[expression as usize].clone()
    {
        // A nested spliced body runs in this frame too, so normalize the innermost first.
        hoist_spliced_walk(ir, inner, suspend_set, typing, ret, seen);
        let mut value_types = spliced_body_value_types(ir, impl_fn, inner);
        let rewritten = hoist_spliced_body(ir, inner, suspend_set, typing, ret, &mut value_types);
        if rewritten != inner {
            if let IrExpr::Lambda { inline_body, .. } = &mut ir.exprs[expression as usize] {
                *inline_body = Some(rewritten);
            }
            // The rewritten body computes the same value, so it carries the checked result type
            // the backend places the literal by.
            if let Some(result) = ir.logical_type(inner) {
                ir.set_logical_type(rewritten, result);
            }
        }
        for capture in captures {
            hoist_spliced_walk(ir, capture, suspend_set, typing, ret, seen);
        }
        return;
    }
    let mut children = Vec::new();
    crate::ir::for_each_child(&ir.exprs, expression, &mut |child| children.push(child));
    for child in children {
        hoist_spliced_walk(ir, child, suspend_set, typing, ret, seen);
    }
}

/// The value-`try` desugar for a spliced body, run before the body is hoisted.
///
/// A suspending arm's value is the call's erased result; a `try` used as a VALUE would store it
/// straight into the result slot the target types by the `try`'s own type, and the frame would
/// describe an `Int` that never was one. The desugar binds each arm's value to a typed local first,
/// where the machine adapts it — the same normalization a function body gets, which stops at every
/// lambda and so never reached a spliced body.
///
/// The desugar over a function body types a value-`try` by the statement consuming it, and a `try`
/// in `return` position by the function's return type. A spliced body has one consumer the function
/// body never has: its own tail VALUE, which the lambda yields. That one is typed by the `try`
/// itself (or the coercion around it) — the enclosing function's return type is the wrong context
/// for it, and is used only for the non-local `return` a spliced body may contain, which does leave
/// that function.
///
/// Returns the body to use: a bare `try` becomes a block binding it.
fn desugar_spliced_value_try(
    ir: &mut IrFile,
    typing: &SuspensionTyping<'_>,
    body: ExprId,
    suspend_set: &HashSet<u32>,
    ret: &Ty,
) -> ExprId {
    let body = sink_result_coercion_into_block(ir, body, suspend_set);
    let (mut stmts, value) = match ir.exprs[body as usize].clone() {
        IrExpr::Block { stmts, value } => (stmts, value),
        _ => (Vec::new(), Some(body)),
    };
    let bound = value.and_then(|value| {
        let ty = spliced_value_try_type(ir, value)?;
        bind_value_try_to_fresh_local(ir, typing.representation, value, &ty, suspend_set)
    });
    let block = match (bound, ir.exprs[body as usize].clone()) {
        (None, IrExpr::Block { .. }) => body,
        (None, _) => return body,
        (Some((declaration, value_try, get)), _) => {
            stmts.push(declaration);
            stmts.push(value_try);
            let block = IrExpr::Block {
                stmts,
                value: Some(get),
            };
            match ir.exprs[body as usize] {
                IrExpr::Block { .. } => {
                    ir.exprs[body as usize] = block;
                    body
                }
                _ => ir.add_expr(block),
            }
        }
    };
    // The statement forms (`val v = try { … }`, `x = try { … }`, `return try { … }`), and every
    // block the body owns short of a nested lambda.
    desugar_value_try(ir, typing.representation, block, suspend_set, ret);
    // A `try` used as a statement of the body may still carry its checked type; only the value the
    // body yields is a consumer here.
    normalize_statement_try_results(ir, block, false);
    block
}

/// A lambda whose declared result is wider than its body (`(T) -> R?` given an `Out` body, as
/// `mapNotNull` passes it) carries the result coercion around its WHOLE body block:
/// `coerce(Block { …; try { … } })`. The coercion converts only the block's value, so it is moved
/// onto that value, where the tail value-`try` is recognized with the coercion applied to each arm,
/// exactly as for an expression body. Left outside, the `try` stayed a value whose arm stored the
/// call's erased result, and the body was declined; the function was then emitted with no
/// continuation to pass (`call arity mismatch`).
///
/// Rewritten only when that value is a suspending `try`, into a NEW block: the original nodes may be
/// shared with the lambda's standalone body.
fn sink_result_coercion_into_block(
    ir: &mut IrFile,
    body: ExprId,
    suspend_set: &HashSet<u32>,
) -> ExprId {
    let operation = ir.exprs[body as usize].clone();
    let IrExpr::TypeOp { arg, .. } = operation else {
        return body;
    };
    let IrExpr::Block {
        stmts,
        value: Some(value),
    } = ir.exprs[arg as usize].clone()
    else {
        return body;
    };
    if !matches!(ir.exprs[value as usize], IrExpr::Try { .. })
        || suspending_value_try(ir, value, suspend_set).is_none()
    {
        return body;
    }
    let coerced = ir.add_expr(operation.with_arg(value));
    ir.add_expr(IrExpr::Block {
        stmts,
        value: Some(coerced),
    })
}

/// The type a spliced body's tail value-`try` binds to, when that value is a suspending `try`
/// (possibly under the result coercion an expression body wraps around it): the coercion's target,
/// else the `try`'s own checked type.
fn spliced_value_try_type(ir: &IrFile, value: ExprId) -> Option<Ty> {
    match &ir.exprs[value as usize] {
        IrExpr::TypeOp {
            arg, type_operand, ..
        } if matches!(ir.exprs[*arg as usize], IrExpr::Try { .. }) => Some(*type_operand),
        IrExpr::Try { result, .. } => Some(*result),
        _ => ir.logical_type(value),
    }
}

/// One spliced body, normalized. Returns the body to use — the same id when it was a block.
fn hoist_spliced_body(
    ir: &mut IrFile,
    body: ExprId,
    suspend_set: &HashSet<u32>,
    typing: &SuspensionTyping<'_>,
    ret: &Ty,
    value_types: &mut HashMap<u32, Ty>,
) -> ExprId {
    let body = desugar_spliced_value_try(ir, typing, body, suspend_set, ret);
    match ir.exprs[body as usize].clone() {
        IrExpr::Block { stmts, value } => {
            let mut out = Vec::with_capacity(stmts.len());
            for stmt in stmts {
                hoist_stmt(ir, stmt, suspend_set, typing, value_types, &mut out);
            }
            let value = value.map(|v| {
                let mut prelude = Vec::new();
                let hoisted = hoist_expr(ir, v, suspend_set, typing, value_types, &mut prelude);
                out.extend(prelude);
                hoisted
            });
            ir.exprs[body as usize] = IrExpr::Block { stmts: out, value };
            body
        }
        _ => {
            let mut prelude = Vec::new();
            let hoisted = hoist_expr(ir, body, suspend_set, typing, value_types, &mut prelude);
            if prelude.is_empty() {
                body
            } else {
                ir.add_expr(IrExpr::Block {
                    stmts: prelude,
                    value: Some(hoisted),
                })
            }
        }
    }
}

pub fn hoist_suspensions(
    ir: &mut IrFile,
    b: ExprId,
    suspend_set: &HashSet<u32>,
    typing: &SuspensionTyping<'_>,
    value_types: &mut HashMap<u32, Ty>,
) {
    let IrExpr::Block { stmts, value } = ir.exprs[b as usize].clone() else {
        return;
    };
    let mut out: Vec<ExprId> = Vec::with_capacity(stmts.len());
    for s in stmts {
        hoist_stmt(ir, s, suspend_set, typing, value_types, &mut out);
    }
    // A block's TAIL VALUE that is an `if`/`when` EXPRESSION (a lambda's tail expression, `runBlocking { …;
    // if (susp()) a else b }`) — hoist a suspension in its CONDITIONS to a preceding temp, exactly as a
    // `return if (susp()) …` statement above, so the flattener never meets a condition-suspending When it
    // can't model.
    let new_value = value.map(|v| {
        hoist_when_cond_suspensions(ir, v, None, suspend_set, typing, value_types, &mut out)
            .unwrap_or(v)
    });
    ir.exprs[b as usize] = IrExpr::Block {
        stmts: out,
        value: new_value,
    };
}

/// Append `stmt` (with unconditional nested suspensions hoisted) plus its hoist temps to `out`.
fn hoist_stmt(
    ir: &mut IrFile,
    stmt: ExprId,
    suspend_set: &HashSet<u32>,
    typing: &SuspensionTyping<'_>,
    value_types: &mut HashMap<u32, Ty>,
    out: &mut Vec<ExprId>,
) {
    // A statement's value is discarded, so the coercion that would adapt it never runs: the
    // statement is its operand. The splitter reads it the same way, so a suspension nested in the
    // operand has to be hoisted from there.
    if let IrExpr::TypeOp {
        op: IrTypeOp::ImplicitCoercion,
        arg,
        ..
    } = ir.exprs[stmt as usize]
    {
        hoist_stmt(ir, arg, suspend_set, typing, value_types, out);
        return;
    }
    // A discarded bottom value runs its producer and nothing else, as in the splitter.
    if let IrExpr::BottomValue { producer, .. } = ir.exprs[stmt as usize] {
        hoist_stmt(ir, producer, suspend_set, typing, value_types, out);
        return;
    }
    if let Some(statements) = diverging_value_consumer_statements(ir, &ir.exprs[stmt as usize]) {
        for statement in statements {
            hoist_stmt(ir, statement, suspend_set, typing, value_types, out);
        }
        return;
    }
    if let IrExpr::Variable {
        index,
        ty,
        init: Some(init),
        named,
    } = ir.exprs[stmt as usize].clone()
    {
        if let IrExpr::Block {
            stmts,
            value: Some(value),
        } = ir.exprs[init as usize].clone()
        {
            if !ir.intrinsic_suspension_points.contains_key(&init)
                && (expr_calls_suspend(ir, init, suspend_set)
                    || expr_contains_owned_loop_jump(ir, init))
            {
                for statement in stmts {
                    hoist_stmt(ir, statement, suspend_set, typing, value_types, out);
                }
                let rebound = ir.add_expr(IrExpr::Variable {
                    index,
                    ty,
                    init: Some(value),
                    named,
                });
                hoist_stmt(ir, rebound, suspend_set, typing, value_types, out);
                return;
            }
        }
    }
    // A bare registered suspension point is atomic even when its physical node is an inlined
    // value-bearing `Block`. Its value is the CPS result that must be compared with
    // `COROUTINE_SUSPENDED`; treating it as an ordinary statement block would discard that value
    // before `emit_suspension` can bind it. Callable points take the same path, so operand hoisting
    // remains uniform and selected-call agnostic.
    if is_suspension_point(ir, stmt, suspend_set) {
        hoist_call_operands_in_order(ir, stmt, suspend_set, typing, value_types, out);
        out.push(stmt);
        return;
    }
    // Statements the flattener handles directly keep their suspension in place.
    match &ir.exprs[stmt as usize] {
        // A statement `when` with suspending conditions becomes a nested decision tree. Keeping the
        // remaining conditions inside the preceding `else` is essential: Kotlin stops testing after
        // the first match. A `while` keeps its suspension in its repeatedly evaluated header.
        IrExpr::When { branches, origin } => {
            let origin = *origin;
            let branches = branches.clone();
            let cond_suspends = branches
                .iter()
                .any(|(c, _)| c.is_some_and(|c| expr_calls_suspend(ir, c, suspend_set)));
            if !cond_suspends {
                // Normalizing an arm block demotes its trailing value to a statement, so that arm
                // no longer yields the `when`'s checked result. A statement `when` keeps a joined
                // value only while every arm still produces it; once one does not, the `when` is
                // a statement whose result is `Unit`, as a statement `try` becomes in
                // `normalize_statement_try_results`.
                let demotes_arm_value = branches.iter().any(|&(_, body)| {
                    matches!(
                        ir.exprs[body as usize],
                        IrExpr::Block { value: Some(_), .. }
                    )
                });
                if demotes_arm_value {
                    if let Some(result) = ir.whens.exhaustive.get_mut(&stmt) {
                        *result = Ty::Unit;
                    }
                }
                let branches = branches
                    .into_iter()
                    .map(|(condition, body)| {
                        (
                            condition,
                            normalize_when_statement_body(
                                ir,
                                body,
                                suspend_set,
                                typing,
                                value_types,
                            ),
                        )
                    })
                    .collect();
                ir.exprs[stmt as usize] = IrExpr::When { branches, origin };
                out.push(stmt);
                return;
            }
            out.extend(hoist_when_statement_branches(
                ir,
                branches,
                suspend_set,
                typing,
                value_types,
            ));
            return;
        }
        // A `return if (susp()) a else b` / `return when (susp()) { … }` — the tail `if`/`when` EXPRESSION's
        // CONDITIONS evaluate unconditionally (before any branch), so a suspension there is hoisted to a
        // preceding bound temp, then the `return` re-wraps the When with the hoisted condition. Without this
        // the flattener meets a `Return(When{cond suspends})` it can't model and bails. (Only the condition
        // is hoisted; a branch VALUE that suspends stays for the flattener / a later skip.)
        IrExpr::Return(Some(v)) if when_cond_suspends(ir, *v, suspend_set) => {
            let nw =
                hoist_when_cond_suspensions(ir, *v, None, suspend_set, typing, value_types, out)
                    .expect("guard ensured a condition suspends");
            let nr = ir.add_expr(IrExpr::Return(Some(nw)));
            out.push(nr);
            return;
        }
        IrExpr::While {
            cond,
            body,
            update,
            post_test,
            label,
            inline_return_frame,
        } => {
            // The loop CONDITION/update stay for the flattener; but a statement in the loop BODY with a
            // suspension buried in a call argument (`list.addAll(repo.get())` in a `for`) must be hoisted
            // to `val tmp = repo.get(); list.addAll(tmp)` — the flattener models a bound-local suspension,
            // not one in an argument. Recurse into the body block (in place); nested loops recurse too.
            let (cond, body, update, post_test, label, inline_return_frame) = (
                *cond,
                *body,
                *update,
                *post_test,
                label.clone(),
                *inline_return_frame,
            );
            if matches!(ir.exprs[body as usize], IrExpr::Block { .. }) {
                // A loop body is always a statement region. Inline expansion can leave its final
                // expression in the block's `value` slot (for example `run { captured += await() }`).
                // Feed that value through the ordinary statement hoister as well; otherwise a
                // suspension in the inline body's last assignment remains hidden until `Flat`
                // appends the block value to the state and has no bound suspension to resume into.
                demote_block_value_to_statement(ir, body);
                hoist_suspensions(ir, body, suspend_set, typing, value_types);
            }
            // A loop condition is conditional with respect to entering the loop, but every time the
            // HEADER is reached its operands evaluate unconditionally. Keep its hoisted suspension
            // temporaries inside a value-bearing block on the condition itself so they run on EVERY
            // test (and, for a post-test loop, only after the first body iteration). The state flattener
            // turns that block into the header's state sequence below.
            let (cond, body) = if expr_calls_suspend(ir, cond, suspend_set) {
                let mut prelude = Vec::new();
                let value = hoist_expr(ir, cond, suspend_set, typing, value_types, &mut prelude);
                if post_test {
                    let cond = ir.add_expr(IrExpr::Block {
                        stmts: prelude,
                        value: Some(value),
                    });
                    (cond, body)
                } else {
                    // A pre-test loop whose condition suspends tests at the top of its body, as
                    // kotlinc's coroutine lowering does: `while (c()) body` is
                    // `while (true) { val t = c(); if (!t) break; body }`. The suspension is then
                    // a statement of the body, which a resumed activation can re-enter, and a
                    // `continue` reaches the test again through the loop's top.
                    let proceed = ir.add_expr(IrExpr::Block {
                        stmts: Vec::new(),
                        value: None,
                    });
                    let leave = ir.add_expr(IrExpr::Break {
                        label: label.clone(),
                        inline_return: false,
                    });
                    let test = ir.add_expr(IrExpr::When {
                        branches: vec![(Some(value), proceed), (None, leave)],
                        origin: crate::ir::IrWhenOrigin::Synthesized,
                    });
                    ir.set_logical_type(test, Ty::Unit);
                    prelude.extend([test, body]);
                    let body = ir.add_expr(IrExpr::Block {
                        stmts: prelude,
                        value: None,
                    });
                    let always = ir.add_expr(IrExpr::Const(crate::ir::IrConst::Boolean(true)));
                    (always, body)
                }
            } else {
                (cond, body)
            };
            ir.exprs[stmt as usize] = IrExpr::While {
                cond,
                body,
                update,
                post_test,
                label,
                inline_return_frame,
            };
            out.push(stmt);
            return;
        }
        // A `Block` STATEMENT — a `for` loop lowers to `{ val it = xs.iterator(); while(…){…} }`, a spliced
        // scope block, etc. Recurse so a suspension buried in a call argument inside it (or its nested
        // loops) is hoisted to a preceding bound temp before the flattener sees it.
        IrExpr::Block { value: None, .. } => {
            hoist_suspensions(ir, stmt, suspend_set, typing, value_types);
            out.push(stmt);
            return;
        }
        // A VALUE-bearing `Block` in STATEMENT position (`recv?.let { susp(...) }` with the result
        // discarded): the value runs for effect only — demote it to a trailing statement so the
        // flattener sees a plain value-less block.
        IrExpr::Block {
            stmts: bstmts,
            value: Some(v),
        } => {
            let mut ns = bstmts.clone();
            ns.push(*v);
            ir.exprs[stmt as usize] = IrExpr::Block {
                stmts: ns,
                value: None,
            };
            hoist_suspensions(ir, stmt, suspend_set, typing, value_types);
            out.push(stmt);
            return;
        }
        // Hoist inside each protected region; moving calls outside would change exception handling.
        IrExpr::Try {
            body,
            catches,
            finally,
            result,
        } => {
            let value_region = *result != Ty::Unit;
            let mut regions: Vec<(ExprId, bool)> = std::iter::once((*body, value_region))
                .chain(catches.iter().map(|catch| (catch.body, value_region)))
                .collect();
            regions.extend(finally.iter().map(|finally| (*finally, false)));
            for (region, produces_value) in regions {
                hoist_protected_region(
                    ir,
                    region,
                    produces_value,
                    suspend_set,
                    typing,
                    value_types,
                );
            }
            out.push(stmt);
            return;
        }
        // `val r = <suspend call>` — the flattener binds this shape directly, but the CALL's own
        // receiver/arguments still evaluate before it: hoist a suspension there (and snapshot the
        // effectful operands preceding it) into `out`, keeping the direct init. On an untypeable
        // snapshot the operands stay in place and the emit declines the residual nested suspension.
        IrExpr::Variable { init: Some(i), .. } if is_suspension_point(ir, *i, suspend_set) => {
            let i = *i;
            hoist_call_operands_in_order(ir, i, suspend_set, typing, value_types, out);
            out.push(stmt);
            return;
        }
        IrExpr::Variable {
            init: Some(i),
            index,
            ty,
            named,
        } if value_when(ir, *i).is_some() => {
            let (i, index, ty, named) = (*i, *index, *ty, *named);
            let i = normalize_value_when(ir, i).expect("guard selected a value conditional");
            // `val a = if (susp()) x else y` — hoist the CONDITION suspension to a preceding temp, then
            // re-bind `a` to the conditional with the hoisted condition. The JVM can split a
            // direct suspending branch in the initializer; label re-entry needs a statement.
            let i =
                hoist_when_cond_suspensions(ir, i, Some(ty), suspend_set, typing, value_types, out)
                    .unwrap_or(i);
            let keeps_direct = typing.representation.keeps_direct_suspending_initializer();
            if when_initializer_needs_statement(ir, i, suspend_set, keeps_direct)
                || expr_contains_owned_loop_jump(ir, i)
            {
                let (declaration, conditional, value) =
                    bind_value_when_to_fresh_local(ir, typing.representation, i, &ty, suspend_set)
                        .expect(
                            "suspending or loop-exiting branch must bind as a value conditional",
                        );
                out.push(declaration);
                if keeps_direct {
                    out.push(conditional);
                } else {
                    if let IrExpr::Variable { index, .. } = ir.exprs[declaration as usize] {
                        value_types.insert(index, ty);
                    }
                    hoist_stmt(ir, conditional, suspend_set, typing, value_types, out);
                }
                out.push(ir.add_expr(IrExpr::Variable {
                    index,
                    ty,
                    init: Some(value),
                    named,
                }));
            } else {
                ir.exprs[stmt as usize] = IrExpr::Variable {
                    index,
                    ty,
                    init: Some(i),
                    named,
                };
                out.push(stmt);
            }
            return;
        }
        // A captured-variable write whose RHS is a value conditional (`captured = if (check())
        // await() else fallback`). The holder is an already-evaluated lexical capture, so it has no
        // source-visible effect to reorder. Hoist suspending CONDITIONS first, then bind suspending
        // BRANCH values through the same typed normalization used by `return when` above. This
        // leaves the flattener a statement-position conditional followed by one ordinary holder
        // write instead of teaching it a storage-specific conditional grammar.
        IrExpr::RefSet {
            holder,
            elem,
            value,
        } if matches!(ir.exprs[*holder as usize], IrExpr::GetValue(_))
            && value_when(ir, *value).is_some()
            && expr_calls_suspend(ir, *value, suspend_set) =>
        {
            let (holder, elem, mut value) = (*holder, *elem, *value);
            if let Some(conditional) = hoist_when_cond_suspensions(
                ir,
                value,
                Some(elem),
                suspend_set,
                typing,
                value_types,
                out,
            ) {
                value = conditional;
            }
            if let Some((declaration, conditional, value)) =
                bind_value_when_to_fresh_local(ir, typing.representation, value, &elem, suspend_set)
            {
                out.push(declaration);
                out.push(conditional);
                out.push(ir.add_expr(IrExpr::RefSet {
                    holder,
                    elem,
                    value,
                }));
            } else {
                out.push(ir.add_expr(IrExpr::RefSet {
                    holder,
                    elem,
                    value,
                }));
            }
            return;
        }
        _ => {}
    }
    // Hoist suspensions in the statement's unconditional sub-expressions.
    let new_stmt = hoist_expr(ir, stmt, suspend_set, typing, value_types, out);
    out.push(new_stmt);
}

fn hoist_protected_region(
    ir: &mut IrFile,
    region: ExprId,
    produces_value: bool,
    suspend_set: &HashSet<u32>,
    typing: &SuspensionTyping<'_>,
    value_types: &mut HashMap<u32, Ty>,
) {
    if matches!(ir.exprs[region as usize], IrExpr::Block { .. }) {
        if !produces_value {
            demote_block_value_to_statement(ir, region);
        }
        hoist_suspensions(ir, region, suspend_set, typing, value_types);
        if produces_value {
            // The region's value is evaluated last, inside the protected region: a suspension
            // nested in it (an inlined body's result) comes out as a statement before it.
            if let IrExpr::Block {
                mut stmts,
                value: Some(value),
            } = ir.exprs[region as usize].clone()
            {
                let value = hoist_expr(ir, value, suspend_set, typing, value_types, &mut stmts);
                ir.exprs[region as usize] = IrExpr::Block {
                    stmts,
                    value: Some(value),
                };
            }
        }
        return;
    }
    let original = ir.add_expr(ir.exprs[region as usize].clone());
    if produces_value {
        let mut stmts = Vec::new();
        let value = hoist_expr(ir, original, suspend_set, typing, value_types, &mut stmts);
        ir.exprs[region as usize] = IrExpr::Block {
            stmts,
            value: Some(value),
        };
    } else {
        let mut stmts = Vec::new();
        hoist_stmt(ir, original, suspend_set, typing, value_types, &mut stmts);
        ir.exprs[region as usize] = IrExpr::Block { stmts, value: None };
    }
}

/// Replace each unconditional suspension call in `e` with a fresh `tmp`, appending `val tmp = <call>` to
/// `prelude`. Recurses through value nodes that always evaluate their children; stops at conditional
/// nodes (an inner `if`/`when`/elvis), leaving suspensions there for the flattener (or a later skip).
fn hoist_expr(
    ir: &mut IrFile,
    e: ExprId,
    suspend_set: &HashSet<u32>,
    typing: &SuspensionTyping<'_>,
    value_types: &mut HashMap<u32, Ty>,
    prelude: &mut Vec<ExprId>,
) -> ExprId {
    if is_suspension_point(ir, e, suspend_set) {
        // Hoist nested suspensions in the receiver/arguments first (they evaluate before the call),
        // preserving left-to-right operand order. On an untypeable snapshot, leave the whole call
        // unhoisted — the flattener declines the residual nested suspension (skip, not miscompile).
        if !hoist_call_operands_in_order(ir, e, suspend_set, typing, value_types, prelude) {
            return e;
        }
        // Logical return type of the suspension: from common lowering for a cross-unit call or intrinsic
        // point, else the callee's `typing` entry (a same-file callee), else `Any?`.
        let ty = value_class_suspension_result(ir, e, suspend_set)
            .map(crate::ir::IrValueClassSuspendResult::boundary_ty)
            .or_else(|| recorded_suspension_result(ir, e))
            .or_else(|| {
                suspend_call_fid(ir, e, suspend_set)
                    .and_then(|fid| typing.orig_rets.get(fid as usize).cloned())
            })
            .unwrap_or_else(object_ty);
        // A callee's own type parameters are not the caller's, whether the callee is this file's or
        // another unit's; the target decides what the caller's temporary holds for them.
        let callee_formals = suspend_call_fid(ir, e, suspend_set)
            .and_then(|fid| ir.signatures.get(&fid))
            .map_or(&[][..], |signature| signature.type_params.as_slice());
        let ty = typing.representation.suspension_result(ty, callee_formals);
        let tmp = max_value_index(ir) + 1;
        let var = ir.add_expr(IrExpr::Variable {
            index: tmp,
            ty,
            init: Some(e),
            named: false,
        });
        value_types.insert(tmp, ty);
        prelude.push(var);
        crate::trace_compiler!(
            "suspend",
            "hoist suspension expression={e} into local={tmp} type={ty:?}"
        );
        return ir.add_expr(IrExpr::GetValue(tmp));
    }

    // A value conditional nested in an otherwise-unconditional expression position must become a
    // statement conditional before its branch suspension can be state-split. This is the same typed
    // transformation used for a top-level variable/return value: declare one result local, assign it
    // in every selected branch (binding a direct suspension there), then let the enclosing expression
    // consume the local. The enclosing ordered-operand planner has already snapshotted every earlier
    // operand, so lifting these statements into `prelude` preserves Kotlin evaluation order.
    if let Some(when_expr) = value_when(ir, e) {
        if expr_calls_suspend(ir, e, suspend_set) && when_cond_suspends(ir, when_expr, suspend_set)
        {
            if let Some(value) =
                hoist_when_cond_suspensions(ir, e, None, suspend_set, typing, value_types, prelude)
            {
                return value;
            }
        }
        if !expr_calls_suspend(ir, e, suspend_set) {
            return e;
        }
        let semantic_ty = match ir.exprs[e as usize] {
            IrExpr::TypeOp { type_operand, .. } => Some(type_operand),
            _ => ir.logical_type(e),
        };
        if let Some(ty) = semantic_ty {
            if let Some((declaration, conditional, value)) =
                bind_value_when_to_fresh_local(ir, typing.representation, e, &ty, suspend_set)
            {
                if let IrExpr::Variable { index, .. } = ir.exprs[declaration as usize] {
                    value_types.insert(index, ty);
                }
                // The branch binder exposes the conditional at statement level, but a branch value
                // can still wrap its suspension in checked coercions and a value block (notably a
                // nullable `Unit` safe call). Normalize each selected branch in its own block so its
                // effects remain conditional while the direct suspension becomes visible to `Flat`.
                if let IrExpr::When { branches, .. } = ir.exprs[conditional as usize].clone() {
                    for (_, branch) in branches {
                        if matches!(ir.exprs[branch as usize], IrExpr::Block { .. }) {
                            hoist_suspensions(ir, branch, suspend_set, typing, value_types);
                        }
                    }
                }
                prelude.push(declaration);
                prelude.push(conditional);
                return value;
            }
        }
    }
    // A suspending value `try` (under its result coercions) in an operand position, such as the
    // receiver of `runCatching { suspend() }.isSuccess`, becomes a statement `try` assigning one
    // fresh local, which the enclosing expression then reads. The ordered-operand planner has
    // already snapshotted every earlier operand, so lifting it into `prelude` keeps Kotlin's
    // evaluation order, exactly as for a value conditional above.
    if suspending_value_try(ir, e, suspend_set).is_some() {
        if let Some(ty) = spliced_value_try_type(ir, e) {
            if let Some((declaration, value_try, value)) =
                bind_value_try_to_fresh_local(ir, typing.representation, e, &ty, suspend_set)
            {
                if let IrExpr::Variable { index, .. } = ir.exprs[declaration as usize] {
                    value_types.insert(index, ty);
                }
                prelude.push(declaration);
                // The statement `try` owns the operand's suspensions now: hoist them inside its
                // regions, where they stay conditional on the protected body.
                hoist_stmt(ir, value_try, suspend_set, typing, value_types, prelude);
                return value;
            }
        }
    }
    match ir.exprs[e as usize].clone() {
        // Unconditional value nodes: recurse, rewriting children.
        IrExpr::PrimitiveBinOp { lhs, rhs, .. } => {
            // Primitive operations have the same unconditional left-to-right operand contract as
            // calls, constructors, templates, and varargs. The shared planner can sequence any
            // number of direct suspension points (`await() + await()`) and snapshots an effectful
            // left subtree only when a later suspension would otherwise move ahead of it.
            let operands = [Some(lhs), Some(rhs)];
            let Some(new_operands) =
                hoist_operands_in_order(ir, &operands, suspend_set, typing, value_types, prelude)
            else {
                return e;
            };
            let nl = new_operands[0].expect("binary operands have no default-argument holes");
            let nr = new_operands[1].expect("binary operands have no default-argument holes");
            ir.exprs[e as usize] = ir.exprs[e as usize].clone().with_operands(nl, nr);
            e
        }
        IrExpr::Equality { op, mode, lhs, rhs } => {
            let operands = [Some(lhs), Some(rhs)];
            let Some(new_operands) =
                hoist_operands_in_order(ir, &operands, suspend_set, typing, value_types, prelude)
            else {
                return e;
            };
            let nl = new_operands[0].expect("equality operands have no default-argument holes");
            let nr = new_operands[1].expect("equality operands have no default-argument holes");
            ir.exprs[e as usize] = IrExpr::Equality {
                op,
                mode,
                lhs: nl,
                rhs: nr,
            };
            e
        }
        IrExpr::ReifiedTypeOp {
            op,
            arg,
            name,
            erased,
        } => {
            let arg = hoist_expr(ir, arg, suspend_set, typing, value_types, prelude);
            ir.exprs[e as usize] = IrExpr::ReifiedTypeOp {
                op,
                arg,
                name,
                erased,
            };
            e
        }
        IrExpr::BottomValue {
            producer,
            completion,
        } => {
            let producer = hoist_expr(ir, producer, suspend_set, typing, value_types, prelude);
            ir.exprs[e as usize] = IrExpr::BottomValue {
                producer,
                completion,
            };
            e
        }
        // `throw classify(status, body())` — the thrown expression evaluates unconditionally and to
        // completion before control leaves, so a suspension inside it hoists to a preceding temp
        // exactly like the single-operand statements beside this arm. Without it the suspension
        // stayed buried in the operand, where the state-machine flattener cannot split it, and the
        // whole function was declined.
        IrExpr::Throw { operand } => {
            let operand = hoist_expr(ir, operand, suspend_set, typing, value_types, prelude);
            ir.exprs[e as usize] = IrExpr::Throw { operand };
            e
        }
        // `enumValueOf<Level>(pickName())` — the looked-up name evaluates unconditionally before the
        // lookup, so a suspension in it hoists like any other single operand.
        IrExpr::EnumValueOf {
            classifier,
            arg,
            declaration,
        } => {
            let arg = hoist_expr(ir, arg, suspend_set, typing, value_types, prelude);
            ir.exprs[e as usize] = IrExpr::EnumValueOf {
                classifier,
                arg,
                declaration,
            };
            e
        }
        // `var total = count()` where a closure captures `total`: the capture boxes the local into a
        // `Ref` holder, and the suspension ends up in the HOLDER'S construction rather than in an
        // ordinary variable initializer. The boxed value is computed before the holder exists, so it
        // hoists to a preceding temp. Assigning the same local from a suspension later needs nothing
        // here — that is a `RefSet`, which already has its own arm.
        IrExpr::RefNew { elem, init } => {
            let init =
                init.map(|init| hoist_expr(ir, init, suspend_set, typing, value_types, prelude));
            ir.exprs[e as usize] = IrExpr::RefNew { elem, init };
            e
        }
        IrExpr::RefGet { holder, elem } => {
            let holder = hoist_expr(ir, holder, suspend_set, typing, value_types, prelude);
            ir.exprs[e as usize] = IrExpr::RefGet { holder, elem };
            e
        }
        // `arrayOfNulls<String>(count())` — the size evaluates before the array exists, so a
        // suspension in it hoists like any other single operand.
        IrExpr::NewArray { array_type, size } => {
            let size = hoist_expr(ir, size, suspend_set, typing, value_types, prelude);
            ir.exprs[e as usize] = IrExpr::NewArray { array_type, size };
            e
        }
        // A BOUND class literal `make()::class`: the receiver is evaluated for its runtime class, so
        // a suspension in it hoists. An UNBOUND `String::class` carries no operand and cannot
        // suspend, which is why the operand is optional here.
        IrExpr::KClassLiteral {
            classifier,
            value: Some(value),
            type_argument,
        } => {
            let value = hoist_expr(ir, value, suspend_set, typing, value_types, prelude);
            ir.exprs[e as usize] = IrExpr::KClassLiteral {
                classifier,
                value: Some(value),
                type_argument,
            };
            e
        }
        IrExpr::NotNullAssert { operand, check } => {
            let operand = hoist_expr(ir, operand, suspend_set, typing, value_types, prelude);
            ir.exprs[e as usize] = IrExpr::NotNullAssert { operand, check };
            e
        }
        IrExpr::LateinitCheck { operand, name } => {
            let operand = hoist_expr(ir, operand, suspend_set, typing, value_types, prelude);
            ir.exprs[e as usize] = IrExpr::LateinitCheck { operand, name };
            e
        }
        IrExpr::PrimitiveNeg { operand, ty } => {
            let operand = hoist_expr(ir, operand, suspend_set, typing, value_types, prelude);
            ir.exprs[e as usize] = IrExpr::PrimitiveNeg { operand, ty };
            e
        }
        // A string template / `+=` concat: parts evaluate unconditionally left-to-right, so a
        // suspension inside one (`"a ${susp()} b"`, `result += susp()`) hoists to a preceding temp,
        // and every effectful part BEFORE it snapshots first to keep the source order.
        IrExpr::StringConcat(parts, form) => {
            let operands: Vec<Option<ExprId>> = parts.iter().map(|&p| Some(p)).collect();
            let Some(no) =
                hoist_operands_in_order(ir, &operands, suspend_set, typing, value_types, prelude)
            else {
                return e;
            };
            let np: Vec<ExprId> = no.into_iter().map(|p| p.unwrap()).collect();
            ir.exprs[e as usize] = IrExpr::StringConcat(np, form);
            e
        }
        IrExpr::TypeOp { arg, .. } => {
            let na = hoist_expr(ir, arg, suspend_set, typing, value_types, prelude);
            ir.exprs[e as usize] = ir.exprs[e as usize].clone().with_arg(na);
            e
        }
        IrExpr::Variable {
            index,
            ty,
            init,
            named,
        } => {
            if let Some(i) = init {
                let ni = hoist_expr(ir, i, suspend_set, typing, value_types, prelude);
                ir.exprs[e as usize] = IrExpr::Variable {
                    index,
                    ty,
                    init: Some(ni),
                    named,
                };
            }
            e
        }
        IrExpr::SetValue { var, value } => {
            let nv = hoist_expr(ir, value, suspend_set, typing, value_types, prelude);
            ir.exprs[e as usize] = IrExpr::SetValue { var, value: nv };
            e
        }
        // A top-level-property write evaluates its right-hand side unconditionally just like a local
        // write. Hoist a suspend function-value invocation before the store so the state machine binds
        // and resumes the call, then performs the write exactly once with the resumed value.
        IrExpr::SetStatic { index, value } => {
            let value = hoist_expr(ir, value, suspend_set, typing, value_types, prelude);
            ir.exprs[e as usize] = IrExpr::SetStatic { index, value };
            e
        }
        // A write to a captured `var` (a `Ref`-cell field) or any object field whose right-hand side
        // suspends (`result = await(…)`): hoist the receiver then the value so the suspension becomes a
        // preceding bound temp (`val tmp = await(…); ref.element = tmp`), which the flattener handles.
        IrExpr::SetField {
            receiver,
            class,
            index,
            value,
        } => {
            let nr = hoist_expr(ir, receiver, suspend_set, typing, value_types, prelude);
            let nv = hoist_expr(ir, value, suspend_set, typing, value_types, prelude);
            ir.exprs[e as usize] = IrExpr::SetField {
                receiver: nr,
                class,
                index,
                value: nv,
            };
            e
        }
        IrExpr::Return(Some(v)) => {
            let nv = hoist_expr(ir, v, suspend_set, typing, value_types, prelude);
            ir.exprs[e as usize] = IrExpr::Return(Some(nv));
            e
        }
        // A write to a captured `var` (a `Ref`-cell holder) whose right-hand side suspends
        // (`result = await(…)` for a captured `result`): hoist the holder then the value, so the
        // suspension becomes a preceding bound temp (`val tmp = await(…); ref.element = tmp`).
        IrExpr::RefSet {
            holder,
            elem,
            value,
        } => {
            crate::trace_compiler!(
                "suspend",
                "hoist captured write expression={e} holder={holder} value={value} suspends={}",
                expr_calls_suspend(ir, value, suspend_set)
            );
            let nh = hoist_expr(ir, holder, suspend_set, typing, value_types, prelude);
            let nv = hoist_expr(ir, value, suspend_set, typing, value_types, prelude);
            ir.exprs[e as usize] = IrExpr::RefSet {
                holder: nh,
                elem,
                value: nv,
            };
            e
        }
        // A call, member call, or function-value invocation whose receiver/callee or arguments
        // suspend evaluates left-to-right before the invocation itself: hoist each suspension and
        // snapshot any preceding effectful operand via `hoist_call_operands_in_order`. Direct
        // suspension points enter the same helper from `hoist_stmt` / `hoist_expr`.
        IrExpr::Call { .. } | IrExpr::MethodCall { .. } | IrExpr::InvokeFunction { .. } => {
            hoist_call_operands_in_order(ir, e, suspend_set, typing, value_types, prelude);
            e
        }
        // Constructors obey the same ordered-operand contract as calls and string concatenation.
        // Reuse the shared planner so an effectful argument before a later suspension is snapshotted
        // in source order (`New(effect(), suspend())`), while an operand whose temporary the target
        // cannot type still declines safely. A constructor-only purity list would duplicate the
        // planner and reject shapes it already handles generically.
        IrExpr::New { args, .. } => {
            let operands: Vec<Option<ExprId>> = args.iter().map(|&arg| Some(arg)).collect();
            let Some(new_operands) =
                hoist_operands_in_order(ir, &operands, suspend_set, typing, value_types, prelude)
            else {
                return e;
            };
            let new_args = new_operands
                .into_iter()
                .map(|arg| arg.expect("constructor operands have no default-argument holes"))
                .collect();
            if let IrExpr::New { args, .. } = &mut ir.exprs[e as usize] {
                *args = new_args;
            }
            e
        }
        // A vararg literal evaluates every listed/spread element unconditionally and in source
        // order before the receiving call. Treat it as the same ordered operand container as a
        // constructor or string template: each suspension becomes a bound temp, and any earlier
        // effectful element is snapshotted before that suspension. `spreads` describes packing only;
        // it does not alter element evaluation order and therefore survives unchanged.
        IrExpr::Vararg {
            array_type,
            spreads,
            elements,
            spreads_read_when_filled,
        } => {
            let operands: Vec<Option<ExprId>> =
                elements.iter().map(|&element| Some(element)).collect();
            let Some(new_operands) =
                hoist_operands_in_order(ir, &operands, suspend_set, typing, value_types, prelude)
            else {
                return e;
            };
            let new_elements = new_operands
                .into_iter()
                .map(|element| element.expect("vararg operands have no default-argument holes"))
                .collect();
            ir.exprs[e as usize] = IrExpr::Vararg {
                array_type,
                spreads,
                elements: new_elements,
                spreads_read_when_filled,
            };
            e
        }
        IrExpr::GetField {
            receiver,
            class,
            index,
        } => {
            let nr = hoist_expr(ir, receiver, suspend_set, typing, value_types, prelude);
            ir.exprs[e as usize] = IrExpr::GetField {
                receiver: nr,
                class,
                index,
            };
            e
        }
        IrExpr::EnclosingInstance {
            receiver,
            inner,
            outer,
        } => {
            let receiver = hoist_expr(ir, receiver, suspend_set, typing, value_types, prelude);
            ir.exprs[e as usize] = IrExpr::EnclosingInstance {
                receiver,
                inner,
                outer,
            };
            e
        }
        IrExpr::LateinitInitialized {
            receiver,
            class,
            index,
        } => {
            let receiver = hoist_expr(ir, receiver, suspend_set, typing, value_types, prelude);
            ir.exprs[e as usize] = IrExpr::LateinitInitialized {
                receiver,
                class,
                index,
            };
            e
        }
        IrExpr::PropertyRead {
            receiver,
            owner,
            name,
            ty,
            interface,
            operation,
            declaration,
        } => {
            let nr = receiver.map(|receiver| {
                hoist_expr(ir, receiver, suspend_set, typing, value_types, prelude)
            });
            ir.exprs[e as usize] = IrExpr::PropertyRead {
                receiver: nr,
                owner,
                name,
                ty,
                interface,
                operation,
                declaration,
            };
            e
        }
        IrExpr::PropertyWrite {
            receiver,
            owner,
            name,
            value,
            ty,
            interface,
            operation,
        } => {
            let nr = receiver.map(|receiver| {
                hoist_expr(ir, receiver, suspend_set, typing, value_types, prelude)
            });
            let nv = hoist_expr(ir, value, suspend_set, typing, value_types, prelude);
            ir.exprs[e as usize] = IrExpr::PropertyWrite {
                receiver: nr,
                owner,
                name,
                value: nv,
                ty,
                interface,
                operation,
            };
            e
        }
        // A value `Block` reached here is in an unconditional expression position. Normalize its
        // statements at that exact operand position, then its value. The enclosing ordered-operand
        // planner has already arranged snapshots for earlier operands, so lifting the block prelude
        // cannot move it ahead of an earlier effect. This also handles nested lowering blocks such as
        // `{ val a = susp(); a + susp() } + tail`, which otherwise leave the second call hidden after
        // the flattener splices only the first declaration.
        IrExpr::Block {
            stmts,
            value: Some(v),
        } => {
            for statement in stmts {
                hoist_stmt(ir, statement, suspend_set, typing, value_types, prelude);
            }
            preserve_replacement_logical_type(ir, e, v);
            hoist_expr(ir, v, suspend_set, typing, value_types, prelude)
        }
        // A checked property access evaluates each receiver and argument before the access,
        // regardless of whether the declaration is defined in this module or a dependency.
        IrExpr::Checked(operation)
            if matches!(
                *operation,
                crate::ir::IrCheckedOperation::PropertyRead { .. }
                    | crate::ir::IrCheckedOperation::PropertyWrite { .. }
                    | crate::ir::IrCheckedOperation::ExternalPropertyRead { .. }
                    | crate::ir::IrCheckedOperation::ExternalPropertyWrite { .. }
                    | crate::ir::IrCheckedOperation::BackingFieldRead { .. }
                    | crate::ir::IrCheckedOperation::BackingFieldWrite { .. }
                    | crate::ir::IrCheckedOperation::LateinitFieldRead { .. }
            ) =>
        {
            let mut operands = Vec::new();
            crate::ir::for_each_child(&ir.exprs, e, &mut |child| operands.push(Some(child)));
            let Some(hoisted) =
                hoist_operands_in_order(ir, &operands, suspend_set, typing, value_types, prelude)
            else {
                return e;
            };
            let mut rewritten = IrExpr::Checked(operation);
            let mut hoisted = hoisted.into_iter().flatten();
            crate::ir::remap_direct_children(&mut rewritten, |_| {
                hoisted
                    .next()
                    .expect("each checked operand has a replacement")
            });
            debug_assert!(hoisted.next().is_none());
            ir.exprs[e as usize] = rewritten;
            e
        }
        // A leaf or a conditional/unhandled node: leave it (any suspension inside surfaces to the
        // flattener, which restructures it or skips the file).
        _ => e,
    }
}

/// Hoist any call's receiver/argument operands IN PLACE, preserving their shared left-to-right
/// evaluation contract. Both a direct suspension point and an ordinary call containing a nested
/// suspension use this one reconstruction path, rather than maintaining shape-specific copies.
/// Returns `false` — leaving `e` untouched — when a required operand snapshot cannot be typed; the
/// caller keeps the expression unhoisted so the flattener declines the shape. A non-call intrinsic
/// suspension point has no operands and therefore returns `true`.
fn hoist_call_operands_in_order(
    ir: &mut IrFile,
    e: ExprId,
    suspend_set: &HashSet<u32>,
    typing: &SuspensionTyping<'_>,
    value_types: &mut HashMap<u32, Ty>,
    prelude: &mut Vec<ExprId>,
) -> bool {
    match ir.exprs[e as usize].clone() {
        IrExpr::Call {
            dispatch_receiver,
            args,
            ..
        } => {
            let mut operands: Vec<Option<ExprId>> = vec![dispatch_receiver];
            operands.extend(args.iter().map(|&a| Some(a)));
            let Some(mut no) =
                hoist_operands_in_order(ir, &operands, suspend_set, typing, value_types, prelude)
            else {
                return false;
            };
            let nr = no.remove(0);
            let na: Vec<ExprId> = no.into_iter().map(|a| a.unwrap()).collect();
            crate::trace_compiler!(
                "suspend",
                "hoist call operands expression={e} receiver={dispatch_receiver:?}->{nr:?} args={args:?}->{na:?}"
            );
            crate::ir::rebind_declaration_argument_boundaries(ir, e, &args, &na);
            if let IrExpr::Call {
                dispatch_receiver: r,
                args,
                ..
            } = &mut ir.exprs[e as usize]
            {
                *r = nr;
                *args = na;
            }
            true
        }
        IrExpr::MethodCall { receiver, args, .. } => {
            let mut operands: Vec<Option<ExprId>> = vec![Some(receiver)];
            operands.extend(args.iter().copied());
            let Some(mut no) =
                hoist_operands_in_order(ir, &operands, suspend_set, typing, value_types, prelude)
            else {
                return false;
            };
            let nr = no.remove(0).unwrap();
            let previous: Vec<ExprId> = args.iter().copied().flatten().collect();
            let replaced: Vec<ExprId> = no.iter().copied().flatten().collect();
            crate::ir::rebind_declaration_argument_boundaries(ir, e, &previous, &replaced);
            if let IrExpr::MethodCall {
                receiver: r,
                args: a,
                ..
            } = &mut ir.exprs[e as usize]
            {
                *r = nr;
                *a = no;
            }
            true
        }
        IrExpr::InvokeFunction { func, args, .. } => {
            let mut operands: Vec<Option<ExprId>> = vec![Some(func)];
            operands.extend(args.iter().map(|&arg| Some(arg)));
            let Some(mut reordered) =
                hoist_operands_in_order(ir, &operands, suspend_set, typing, value_types, prelude)
            else {
                return false;
            };
            let new_func = reordered
                .remove(0)
                .expect("function invocation always has a function operand");
            let new_args: Vec<ExprId> = reordered
                .into_iter()
                .map(|arg| arg.expect("function invocation arguments have no holes"))
                .collect();
            crate::trace_compiler!(
                "suspend",
                "hoist invoke operands expression={e} func={func}->{new_func} args={args:?}->{new_args:?}"
            );
            crate::ir::rebind_declaration_argument_boundaries(ir, e, &args, &new_args);
            if let IrExpr::InvokeFunction {
                func: target_func,
                args: target_args,
                ..
            } = &mut ir.exprs[e as usize]
            {
                *target_func = new_func;
                *target_args = new_args;
            }
            true
        }
        _ => true,
    }
}

/// The type of an already-evaluated operand that hoisting binds to a temporary, read from what was
/// recorded for it: a value carries its type in the function's value namespace, and any other
/// expression carries the type checked lowering recorded. Where a target made the node physical and
/// recorded the representation it evaluates to (`IrFile::physical_types`), that is the value the
/// temporary holds. `None` means nothing was recorded, and the operand list stays unhoisted.
fn recorded_operand_type(
    ir: &IrFile,
    expression: ExprId,
    value_types: &HashMap<u32, Ty>,
) -> Option<Ty> {
    match ir.exprs[expression as usize] {
        IrExpr::GetValue(index) => value_types.get(&index).copied(),
        _ => ir
            .physical_type(expression)
            .or_else(|| ir.logical_type(expression)),
    }
}

/// Hoist suspensions inside an ordered operand list (a call's receiver + arguments, a template's
/// parts) while preserving Kotlin's strict left-to-right evaluation order: any effectful operand
/// that precedes a later suspending operand is bound to a prelude temp (kotlinc spills every
/// operand of such a call), so `f(g(), susp())` runs `g()` before the suspension. `None` slots
/// (default-argument holes) pass through untouched.
///
/// Returns `None` — with `ir` and `prelude` unmodified — when a required snapshot has no recorded
/// type; the caller leaves the whole expression unhoisted so the flattener declines the
/// shape (skip, never miscompile). The snapshot plan is decided and typed on the ORIGINAL operands
/// before any rewrite: bailing mid-hoist would strand already-bound prelude temps next to a
/// returned original expression, double-evaluating their effects. Typing the original is valid for
/// the residual: a direct suspension point (residual `GetValue`) is skipped outright, a value block
/// has the type of its final value, and all other rewrites replace children in place while preserving
/// the head node and its recovered type.
fn hoist_operands_in_order(
    ir: &mut IrFile,
    operands: &[Option<ExprId>],
    suspend_set: &HashSet<u32>,
    typing: &SuspensionTyping<'_>,
    value_types: &mut HashMap<u32, Ty>,
    prelude: &mut Vec<ExprId>,
) -> Option<Vec<Option<ExprId>>> {
    let suspends: Vec<bool> = operands
        .iter()
        .map(|o| o.is_some_and(|x| expr_calls_suspend(ir, x, suspend_set)))
        .collect();
    // Plan phase: type every operand that must be snapshot. A direct suspension point never needs
    // one (its residual is a pure `GetValue`); an operand merely CONTAINING a suspension snapshots
    // conservatively (its residual can still be effectful — `h(susp())` hoists to `h(tmp)`).
    let mut snapshot_ty: Vec<Option<Ty>> = vec![None; operands.len()];
    if let Some(last) = suspends.iter().rposition(|&s| s) {
        for (i, o) in operands.iter().enumerate().take(last) {
            let Some(x) = *o else { continue };
            if is_suspension_point(ir, x, suspend_set) {
                continue;
            }
            if suspends[i] || operand_needs_snapshot(ir, x, value_types) {
                let Some(ty) = recorded_operand_type(ir, x, value_types) else {
                    crate::trace_compiler!(
                        "suspend",
                        "hoist_operands_in_order BAIL: operand {i} untypeable: {:?} logical={:?}",
                        ir.exprs[x as usize],
                        ir.logical_type(x)
                    );
                    return None;
                };
                crate::trace_compiler!(
                    "suspend",
                    "hoist_operands_in_order: snapshot operand {i} ({:?}) as {ty:?}",
                    ir.exprs[x as usize]
                );
                snapshot_ty[i] = Some(ty);
            }
        }
    }
    // Rewrite phase: hoist each operand's suspensions, then materialize the planned snapshots so
    // every effect lands in the prelude in source order.
    let mut out = Vec::with_capacity(operands.len());
    for (i, o) in operands.iter().enumerate() {
        let Some(x) = *o else {
            out.push(None);
            continue;
        };
        let mut nx = hoist_expr(ir, x, suspend_set, typing, value_types, prelude);
        if let Some(ty) = snapshot_ty[i] {
            let tmp = max_value_index(ir) + 1;
            let bound = ir.add_expr(IrExpr::Variable {
                index: tmp,
                ty,
                init: Some(nx),
                named: false,
            });
            value_types.insert(tmp, ty);
            prelude.push(bound);
            nx = ir.add_expr(IrExpr::GetValue(tmp));
        }
        out.push(Some(nx));
    }
    Some(out)
}

/// Whether evaluating an operand before a later suspension must be materialized. Literal values and a
/// `Null`-typed local are the only values allowed to commute: the latter's semantic domain is the
/// singleton `null`, and the state machine deliberately rematerializes it rather than treating it as an
/// ordinary spilled local. Every other runtime read or evaluation snapshots at its source position. A
/// plain `GetValue` is not intrinsically stable because an inline-spliced later operand can write that
/// local before the residual call reads it; likewise, a static `val` read can trigger initialization and
/// is still a runtime field access. This semantic rule preserves exceptions and effects without a
/// growing list of special cases for local/module/classpath storage or wrappers.
fn operand_needs_snapshot(ir: &IrFile, expression: ExprId, value_types: &HashMap<u32, Ty>) -> bool {
    match &ir.exprs[expression as usize] {
        IrExpr::Const(_) => false,
        IrExpr::GetValue(local) => value_types
            .get(local)
            .is_none_or(|ty| !is_rematerialized_null(ty)),
        _ => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::coroutines::CoroutineRepresentation;
    use crate::ir::IrConst;
    use crate::ir::IrIntrinsicSuspensionPoint;
    use crate::types::type_name;

    /// A representation that answers from the recorded IR types: these tests exercise only semantic IR.
    struct SemanticOnly;

    impl CoroutineRepresentation for SemanticOnly {
        fn temporary_initializer(&self, _: &Ty) -> Option<IrConst> {
            None
        }
    }

    fn typing() -> SuspensionTyping<'static> {
        SuspensionTyping {
            orig_rets: &[],
            representation: &SemanticOnly,
        }
    }

    #[test]
    fn a_snapshot_uses_the_recorded_physical_type_before_the_logical_type() {
        let mut ir = IrFile::default();
        let expression = ir.add_expr(IrExpr::UnitInstance);
        ir.set_logical_type(expression, Ty::Int);
        ir.set_physical_type(expression, Ty::obj("java/lang/Integer"));

        assert_eq!(
            recorded_operand_type(&ir, expression, &HashMap::default()),
            Some(Ty::obj("java/lang/Integer"))
        );
    }

    #[test]
    fn a_shared_operand_is_hoisted_independently_at_each_use() {
        let mut ir = IrFile::default();
        let suspension = ir.add_expr(IrExpr::UnitInstance);
        ir.intrinsic_suspension_points.insert(
            suspension,
            IrIntrinsicSuspensionPoint {
                result: Ty::String,
                kept_call: None,
            },
        );
        let shared = ir.add_expr(IrExpr::EnumValueOf {
            classifier: type_name("example/Level"),
            arg: suspension,
            declaration: crate::ir::EnumValueOfDeclaration::Member,
        });
        ir.set_logical_type(shared, Ty::obj("example/Level"));
        let concat = ir.add_expr(IrExpr::StringConcat(
            vec![shared, shared],
            crate::ir::IrConcatForm::Template,
        ));
        let returned = ir.add_expr(IrExpr::Return(Some(concat)));
        let body = ir.add_expr(IrExpr::Block {
            stmts: vec![returned],
            value: None,
        });

        crate::ir::make_expression_children_unique(&mut ir, body);
        hoist_suspensions(
            &mut ir,
            body,
            &HashSet::default(),
            &typing(),
            &mut HashMap::default(),
        );

        let IrExpr::Block { stmts, .. } = &ir.exprs[body as usize] else {
            panic!("hoisting must retain the function body block")
        };
        let suspension_bindings = stmts
            .iter()
            .filter(|&&statement| {
                let IrExpr::Variable {
                    init: Some(initializer),
                    ..
                } = ir.exprs[statement as usize]
                else {
                    return false;
                };
                ir.intrinsic_suspension_points.contains_key(&initializer)
            })
            .count();
        assert_eq!(
            suspension_bindings, 2,
            "each reference to a shared expression is a distinct evaluation"
        );
    }

    #[test]
    fn a_discarded_bottom_value_hoists_the_suspensions_of_its_producer() {
        let mut ir = IrFile::default();
        let suspension = ir.add_expr(IrExpr::UnitInstance);
        ir.intrinsic_suspension_points.insert(
            suspension,
            IrIntrinsicSuspensionPoint {
                result: Ty::String,
                kept_call: None,
            },
        );
        let returned = ir.add_expr(IrExpr::Return(Some(suspension)));
        let producer = ir.add_expr(IrExpr::Block {
            stmts: vec![returned],
            value: None,
        });
        let discarded = ir.add_expr(IrExpr::BottomValue {
            producer,
            completion: crate::ir::IrBottomValueCompletion::FallThroughWhenDiscarded,
        });
        let body = ir.add_expr(IrExpr::Block {
            stmts: vec![discarded],
            value: None,
        });

        hoist_suspensions(
            &mut ir,
            body,
            &HashSet::default(),
            &typing(),
            &mut HashMap::default(),
        );

        let IrExpr::Block { stmts, .. } = &ir.exprs[body as usize] else {
            panic!("hoisting must retain the function body block")
        };
        assert!(
            !stmts.contains(&discarded),
            "the producer is a statement of the body, not wrapped in the discarded value"
        );
    }

    #[test]
    fn a_suspension_in_a_checked_property_read_receiver_is_hoisted_ahead_of_the_read() {
        let mut ir = IrFile::default();
        let suspension = ir.add_expr(IrExpr::UnitInstance);
        ir.intrinsic_suspension_points.insert(
            suspension,
            IrIntrinsicSuspensionPoint {
                result: Ty::String,
                kept_call: None,
            },
        );
        let read = ir.add_expr(IrExpr::Checked(Box::new(
            crate::ir::IrCheckedOperation::PropertyRead {
                target: crate::fir::PropertyId::from_raw(0),
                dispatch_receiver: Some(suspension),
                extension_receiver: None,
                context_arguments: Vec::new(),
                substitutions: Vec::new(),
            },
        )));
        let body = ir.add_expr(IrExpr::Block {
            stmts: vec![read],
            value: None,
        });

        crate::ir::make_expression_children_unique(&mut ir, body);
        hoist_suspensions(
            &mut ir,
            body,
            &HashSet::default(),
            &typing(),
            &mut HashMap::default(),
        );

        let IrExpr::Block { stmts, .. } = &ir.exprs[body as usize] else {
            panic!("hoisting must retain the function body block")
        };
        let [bound, read] = stmts.as_slice() else {
            panic!("the suspension binds first and the read follows: {stmts:?}")
        };
        let IrExpr::Variable {
            init: Some(initializer),
            index,
            ..
        } = ir.exprs[*bound as usize]
        else {
            panic!("the suspension is bound to a temporary")
        };
        assert!(ir.intrinsic_suspension_points.contains_key(&initializer));
        let IrExpr::Checked(operation) = &ir.exprs[*read as usize] else {
            panic!("the read stays a checked property read")
        };
        let crate::ir::IrCheckedOperation::PropertyRead {
            dispatch_receiver: Some(receiver),
            ..
        } = **operation
        else {
            panic!("the read keeps its dispatch receiver")
        };
        assert!(
            matches!(ir.exprs[receiver as usize], IrExpr::GetValue(read_index) if read_index == index)
        );
    }

    #[test]
    fn dependency_property_access_hoists_its_receiver_in_operand_order() {
        use crate::ir::{IrCheckedOperation, IrPropertyDispatch};

        let mut ir = IrFile::default();
        let suspension = ir.add_expr(IrExpr::UnitInstance);
        ir.intrinsic_suspension_points.insert(
            suspension,
            IrIntrinsicSuspensionPoint {
                result: Ty::String,
                kept_call: None,
            },
        );
        let argument = ir.add_expr(IrExpr::Const(IrConst::Int(7)));
        let target = crate::fir::ExternalPropertyId::from_raw(0);
        let read = ir.add_expr(IrExpr::Checked(Box::new(
            IrCheckedOperation::ExternalPropertyRead {
                target,
                dispatch: IrPropertyDispatch::Ordinary,
                receiver: Some(suspension),
                arguments: vec![argument],
                parameters: vec![Ty::Int],
                result: Ty::Boolean,
                substitutions: Vec::new(),
                source_receiver: Some(Ty::String),
            },
        )));
        let mut prelude = Vec::new();
        assert_eq!(
            hoist_expr(
                &mut ir,
                read,
                &HashSet::default(),
                &typing(),
                &mut HashMap::default(),
                &mut prelude,
            ),
            read
        );

        let [binding] = prelude.as_slice() else {
            panic!("one suspension binding")
        };
        let IrExpr::Variable {
            init: Some(initializer),
            index,
            ..
        } = *ir.expr(*binding)
        else {
            panic!("the receiver is bound before the read")
        };
        assert_eq!(initializer, suspension);
        let IrExpr::Checked(operation) = ir.expr(read) else {
            panic!("the read keeps its checked operation")
        };
        let IrCheckedOperation::ExternalPropertyRead {
            target: selected,
            receiver: Some(receiver),
            arguments,
            ..
        } = &**operation
        else {
            panic!("the read keeps its resolved external receiver and arguments")
        };
        assert_eq!(*selected, target);
        assert_eq!(arguments, &[argument]);
        assert!(matches!(ir.expr(*receiver), IrExpr::GetValue(value) if *value == index));
    }

    #[test]
    fn a_rewritten_spliced_body_keeps_its_checked_result_type() {
        let mut ir = IrFile::default();
        let impl_fn = ir.add_fun(crate::ir::IrFunction {
            name: "caller$lambda".to_string(),
            params: Vec::new(),
            ret: Ty::String,
            body: None,
            is_static: true,
            dispatch_receiver: None,
            param_checks: Vec::new(),
        });
        let mut level = || {
            let suspension = ir.add_expr(IrExpr::UnitInstance);
            ir.intrinsic_suspension_points.insert(
                suspension,
                IrIntrinsicSuspensionPoint {
                    result: Ty::String,
                    kept_call: None,
                },
            );
            let level = ir.add_expr(IrExpr::EnumValueOf {
                classifier: type_name("example/Level"),
                arg: suspension,
                declaration: crate::ir::EnumValueOfDeclaration::Member,
            });
            ir.set_logical_type(level, Ty::obj("example/Level"));
            level
        };
        let operands = vec![level(), level()];
        let body = ir.add_expr(IrExpr::StringConcat(
            operands,
            crate::ir::IrConcatForm::Template,
        ));
        ir.set_logical_type(body, Ty::String);
        let lambda = ir.add_expr(IrExpr::Lambda {
            impl_fn,
            arity: 0,
            captures: Vec::new(),
            sam: None,
            inline_body: Some(body),
        });

        hoist_spliced_inline_bodies(&mut ir, lambda, &HashSet::default(), &typing(), &Ty::Unit);

        let IrExpr::Lambda {
            inline_body: Some(rewritten),
            ..
        } = ir.exprs[lambda as usize]
        else {
            panic!("hoisting must keep the literal's inline body")
        };
        assert_ne!(
            rewritten, body,
            "the suspension is hoisted out of the operand"
        );
        assert_eq!(ir.logical_type(rewritten), Some(Ty::String));
    }

    #[test]
    fn every_remaining_single_operand_node_recurses() {
        for shape in ["ref-get", "enclosing-instance", "lateinit-initialized"] {
            let mut ir = IrFile::default();
            let suspension = ir.add_expr(IrExpr::UnitInstance);
            ir.intrinsic_suspension_points.insert(
                suspension,
                IrIntrinsicSuspensionPoint {
                    result: Ty::String,
                    kept_call: None,
                },
            );
            let expression = match shape {
                "ref-get" => IrExpr::RefGet {
                    holder: suspension,
                    elem: Ty::String,
                },
                "enclosing-instance" => IrExpr::EnclosingInstance {
                    receiver: suspension,
                    inner: type_name("example/Outer$Inner"),
                    outer: type_name("example/Outer"),
                },
                "lateinit-initialized" => IrExpr::LateinitInitialized {
                    receiver: suspension,
                    class: 0,
                    index: 0,
                },
                _ => unreachable!(),
            };
            let expression = ir.add_expr(expression);
            let returned = ir.add_expr(IrExpr::Return(Some(expression)));
            let body = ir.add_expr(IrExpr::Block {
                stmts: vec![returned],
                value: None,
            });

            crate::ir::make_expression_children_unique(&mut ir, body);
            hoist_suspensions(
                &mut ir,
                body,
                &HashSet::default(),
                &typing(),
                &mut HashMap::default(),
            );

            let IrExpr::Block { stmts, .. } = &ir.exprs[body as usize] else {
                panic!("hoisting must retain the function body block")
            };
            assert_eq!(
                stmts
                    .iter()
                    .filter(|&&statement| {
                        matches!(
                            ir.exprs[statement as usize],
                            IrExpr::Variable { init: Some(initializer), .. }
                                if ir.intrinsic_suspension_points.contains_key(&initializer)
                        )
                    })
                    .count(),
                1,
                "{shape} must expose its unconditional suspending operand"
            );
        }
    }

    #[test]
    fn suspending_invoke_function_hoists_nested_suspensions_and_snapshots_prior_operands() {
        let mut ir = IrFile::default();
        let suspend_fn2 = type_name("kotlin/coroutines/SuspendFunction2");
        let effect_fn = ir.add_fun(crate::ir::IrFunction {
            name: "effect".to_string(),
            params: Vec::new(),
            ret: Ty::Int,
            body: None,
            is_static: true,
            dispatch_receiver: None,
            param_checks: Vec::new(),
        });
        for shape in ["direct-var", "bare-stmt", "nested-return"] {
            let func_expr = ir.add_expr(IrExpr::Const(IrConst::Null));
            ir.set_logical_type(func_expr, Ty::nullable(Ty::obj_name(suspend_fn2)));
            let prior_effect = ir.add_expr(IrExpr::Call {
                callee: Box::new(crate::ir::Callee::Local {
                    function: effect_fn,
                    type_arguments: Box::default(),
                }),
                dispatch_receiver: None,
                args: Vec::new(),
            });
            ir.set_logical_type(prior_effect, Ty::Int);
            let inner_suspension = ir.add_expr(IrExpr::UnitInstance);
            let point = IrIntrinsicSuspensionPoint {
                result: Ty::String,
                kept_call: None,
            };
            ir.intrinsic_suspension_points
                .insert(inner_suspension, point);
            let invoke = ir.add_expr(IrExpr::InvokeFunction {
                func: func_expr,
                args: vec![prior_effect, inner_suspension],
                params: vec![Ty::Int, Ty::String],
                ret: Ty::String,
                owner: Some(suspend_fn2),

                stray_argument_end: false,
            });
            ir.suspend_calls.insert(invoke, Ty::String);
            ir.set_logical_type(invoke, Ty::String);

            let stmt = match shape {
                "direct-var" => ir.add_expr(IrExpr::Variable {
                    index: 0,
                    ty: Ty::String,
                    init: Some(invoke),
                    named: true,
                }),
                "bare-stmt" => invoke,
                "nested-return" => {
                    let coerced = ir.add_expr(IrExpr::type_op(
                        IrTypeOp::ImplicitCoercion,
                        invoke,
                        Ty::String,
                    ));
                    ir.add_expr(IrExpr::Return(Some(coerced)))
                }
                _ => unreachable!(),
            };
            let body = ir.add_expr(IrExpr::Block {
                stmts: vec![stmt],
                value: None,
            });

            crate::ir::make_expression_children_unique(&mut ir, body);
            hoist_suspensions(
                &mut ir,
                body,
                &HashSet::default(),
                &typing(),
                &mut HashMap::default(),
            );

            let IrExpr::Block { stmts, .. } = &ir.exprs[body as usize] else {
                panic!("hoisting must retain the function body block");
            };
            let &tail_stmt = stmts.last().expect("tail statement remains");
            let lowered_invoke = match (shape, &ir.exprs[tail_stmt as usize]) {
                (
                    "direct-var",
                    IrExpr::Variable {
                        init: Some(init), ..
                    },
                ) => *init,
                ("bare-stmt", IrExpr::InvokeFunction { .. }) => tail_stmt,
                ("nested-return", IrExpr::Return(Some(returned))) => {
                    let IrExpr::TypeOp { arg, .. } = ir.exprs[*returned as usize] else {
                        panic!("{shape}: expected type-op return value");
                    };
                    assert!(matches!(ir.exprs[arg as usize], IrExpr::GetValue(_)));
                    let &binding = stmts.get(stmts.len() - 2).expect("hoisted invoke binding");
                    let IrExpr::Variable {
                        init: Some(init), ..
                    } = ir.exprs[binding as usize]
                    else {
                        panic!("{shape}: expected invoke binding before return: {stmts:?}");
                    };
                    init
                }
                (_, other) => panic!("{shape}: unexpected tail statement {other:?}"),
            };
            let IrExpr::InvokeFunction { args, .. } = ir.exprs[lowered_invoke as usize].clone()
            else {
                panic!("invoke node must stay an InvokeFunction");
            };
            assert!(
                args.iter()
                    .all(|&arg| !expr_calls_suspend(&ir, arg, &HashSet::default())),
                "{shape}: suspending InvokeFunction keeps nested suspension in args: {stmts:?}"
            );
            assert!(matches!(ir.exprs[args[0] as usize], IrExpr::GetValue(_)));
            assert!(stmts.iter().any(|&statement| matches!(
                ir.exprs[statement as usize],
                IrExpr::Variable { init: Some(init), .. }
                    if ir.intrinsic_suspension_points.contains_key(&init)
            )));
        }
    }
}
