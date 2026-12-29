//! A `catch` or `finally` that suspends, rewritten into statements the re-entry split can resume
//! inside.
//!
//! A resumed activation runs the body from its start with the label of the suspension it resumes
//! at, so it can enter a protected region again but cannot enter a handler: the exception that
//! selected the handler is gone, and a `finally` has no way to know how its region was left. Both
//! are made ordinary statements here, before the split:
//!
//! * the protected region catches every `Throwable` into a frame local, and each `catch` becomes a
//!   branch on that local's type that binds the exception to the clause's own value and runs its
//!   body, an unmatched exception being thrown again;
//! * a `finally` that suspends follows a one-shot loop around the region. The region catches every
//!   `Throwable` into a frame local, a `return` inside it stores its value, flags the exit and
//!   leaves the loop, and the `finally` statements run next, followed by the rethrow of the
//!   recorded exception or the recorded return.

use crate::fx_hash::HashSet;
use crate::ir::{for_each_child, ExprId, IrCatch, IrConst, IrExpr, IrFile, IrTypeOp};
use crate::types::{wk, Ty};

use super::suspension_points::expr_calls_suspend;
use super::value_namespace::{max_value_index, temporary_initializer};
use super::CoroutineRepresentation;

/// Rewrite every statement `try` of `body` whose `catch` or `finally` suspends. `function_result`
/// is the function's declared result, the type of a `return` a `finally` has to carry out.
pub fn desugar_suspending_handlers(
    ir: &mut IrFile,
    representation: &dyn CoroutineRepresentation,
    body: ExprId,
    suspend_set: &HashSet<u32>,
    function_result: &Ty,
) {
    let mut rewriter = Rewriter {
        representation,
        suspend_set,
        function_result,
        seen: HashSet::default(),
    };
    rewriter.visit(ir, body);
}

struct Rewriter<'a> {
    representation: &'a dyn CoroutineRepresentation,
    suspend_set: &'a HashSet<u32>,
    function_result: &'a Ty,
    seen: HashSet<ExprId>,
}

impl Rewriter<'_> {
    /// Inner regions first: an outer rewrite then sees their final statements.
    fn visit(&mut self, ir: &mut IrFile, expression: ExprId) {
        if matches!(ir.exprs[expression as usize], IrExpr::Lambda { .. })
            || !self.seen.insert(expression)
        {
            return;
        }
        let mut children = Vec::new();
        for_each_child(&ir.exprs, expression, &mut |child| children.push(child));
        for child in children {
            self.visit(ir, child);
        }
        if matches!(ir.exprs[expression as usize], IrExpr::Try { .. }) {
            self.rewrite(ir, expression);
        }
    }

    fn suspends(&self, ir: &IrFile, expression: ExprId) -> bool {
        expr_calls_suspend(ir, expression, self.suspend_set)
    }

    fn rewrite(&mut self, ir: &mut IrFile, expression: ExprId) {
        let IrExpr::Try {
            body,
            catches,
            finally,
            result: Ty::Unit,
        } = ir.exprs[expression as usize].clone()
        else {
            return;
        };
        let catches_suspend = catches.iter().any(|catch| self.suspends(ir, catch.body));
        let finally_suspends = finally.is_some_and(|finally| self.suspends(ir, finally));
        if !catches_suspend && !finally_suspends {
            return;
        }
        let region = if catches_suspend {
            catch_into_local(ir, body, catches)
        } else if catches.is_empty() {
            body
        } else {
            statement_try(ir, body, catches, None)
        };
        let statements = match (finally, finally_suspends) {
            (Some(finally), true) => {
                match self.finally_after(ir, region, finally) {
                    Some(statements) => statements,
                    // A region that leaves by a jump the one-shot loop cannot carry stays as it
                    // is, and the split declines it.
                    None => return,
                }
            }
            (Some(finally), false) => vec![statement_try(ir, region, Vec::new(), Some(finally))],
            (None, _) => vec![region],
        };
        ir.exprs[expression as usize] = IrExpr::Block {
            stmts: statements,
            value: None,
        };
    }

    /// `region` followed by `finally`, as statements that complete like the `try` did.
    fn finally_after(
        &mut self,
        ir: &mut IrFile,
        region: ExprId,
        finally: ExprId,
    ) -> Option<Vec<ExprId>> {
        if jumps_out_of(ir, region, &mut Vec::new()) {
            return None;
        }
        let returns = statement_returns(ir, region);
        let with_value = returns
            .iter()
            .filter(|&&node| matches!(ir.exprs[node as usize], IrExpr::Return(Some(_))))
            .count();
        if returns.len() != all_returns(ir, region)
            || (with_value != 0 && with_value != returns.len())
        {
            return None;
        }
        let throwable = Ty::obj_name(wk::kotlin_throwable());
        let null = ir.add_expr(IrExpr::Const(IrConst::Null));
        let (pending, declare_pending) = declare(ir, Ty::nullable(throwable), Some(null));
        let mut statements = vec![declare_pending];
        let label = format!("$suspendingFinally{pending}");
        let mut exit = None;
        if !returns.is_empty() {
            let zero = ir.add_expr(IrExpr::Const(IrConst::Int(0)));
            let (flag, declare_flag) = declare(ir, Ty::Int, Some(zero));
            statements.push(declare_flag);
            let value = if with_value == 0 {
                None
            } else {
                let init = temporary_initializer(ir, self.representation, self.function_result);
                let (value, declare_value) = declare(ir, *self.function_result, init);
                statements.push(declare_value);
                Some(value)
            };
            for node in returns {
                let mut leaving = Vec::new();
                if let (IrExpr::Return(Some(returned)), Some(value)) =
                    (ir.exprs[node as usize].clone(), value)
                {
                    leaving.push(ir.add_expr(IrExpr::SetValue {
                        var: value,
                        value: returned,
                    }));
                }
                let one = ir.add_expr(IrExpr::Const(IrConst::Int(1)));
                leaving.push(ir.add_expr(IrExpr::SetValue {
                    var: flag,
                    value: one,
                }));
                leaving.push(ir.add_expr(IrExpr::Break {
                    label: Some(label.clone()),
                    inline_return: false,
                }));
                ir.exprs[node as usize] = IrExpr::Block {
                    stmts: leaving,
                    value: None,
                };
            }
            // A handler that runs inside the region means an exception cancelled the transfer in
            // flight (a nested `finally` threw), so the recorded return no longer stands.
            for attempt in tries_in(ir, region) {
                let IrExpr::Try { mut catches, .. } = ir.exprs[attempt as usize].clone() else {
                    continue;
                };
                for catch in &mut catches {
                    let zero = ir.add_expr(IrExpr::Const(IrConst::Int(0)));
                    let cancel = ir.add_expr(IrExpr::SetValue {
                        var: flag,
                        value: zero,
                    });
                    catch.body = ir.add_expr(IrExpr::Block {
                        stmts: vec![cancel, catch.body],
                        value: None,
                    });
                }
                if let IrExpr::Try {
                    catches: stored, ..
                } = &mut ir.exprs[attempt as usize]
                {
                    *stored = catches;
                }
            }
            exit = Some((flag, value));
        }
        let recorded = record_throwable(ir, region, pending);
        let once = ir.add_expr(IrExpr::Block {
            stmts: vec![recorded],
            value: None,
        });
        let never = ir.add_expr(IrExpr::Const(IrConst::Boolean(false)));
        statements.push(ir.add_expr(IrExpr::While {
            cond: never,
            body: once,
            update: None,
            post_test: true,
            label: Some(label),
            inline_return_frame: false,
        }));
        statements.push(finally);
        statements.push(rethrow(ir, pending));
        if let Some((flag, value)) = exit {
            let read = ir.add_expr(IrExpr::GetValue(flag));
            let one = ir.add_expr(IrExpr::Const(IrConst::Int(1)));
            let exiting = ir.add_expr(IrExpr::primitive_bin_op(crate::ir::IrBinOp::Eq, read, one));
            let returned = value.map(|value| {
                let read = ir.add_expr(IrExpr::GetValue(value));
                ir.set_logical_type(read, *self.function_result);
                read
            });
            let leave = ir.add_expr(IrExpr::Return(returned));
            statements.push(ir.add_when(vec![(Some(exiting), leave)], Ty::Unit));
        }
        Some(statements)
    }
}

/// A fresh frame local, declared by the returned statement.
fn declare(ir: &mut IrFile, ty: Ty, init: Option<ExprId>) -> (u32, ExprId) {
    let index = max_value_index(ir) + 1;
    let declaration = ir.add_expr(IrExpr::Variable {
        index,
        ty,
        init,
        named: false,
    });
    (index, declaration)
}

fn statement_try(
    ir: &mut IrFile,
    body: ExprId,
    catches: Vec<IrCatch>,
    finally: Option<ExprId>,
) -> ExprId {
    let attempt = ir.add_expr(IrExpr::Try {
        body,
        catches,
        finally,
        result: Ty::Unit,
    });
    ir.set_logical_type(attempt, Ty::Unit);
    attempt
}

/// `try { region } catch (t: Throwable) { local = t }`, `local` being a fresh frame local.
fn record_throwable(ir: &mut IrFile, region: ExprId, local: u32) -> ExprId {
    let handler = max_value_index(ir) + 1;
    let caught = ir.add_expr(IrExpr::GetValue(handler));
    let store = ir.add_expr(IrExpr::SetValue {
        var: local,
        value: caught,
    });
    let body = ir.add_expr(IrExpr::Block {
        stmts: vec![store],
        value: None,
    });
    statement_try(
        ir,
        region,
        vec![IrCatch::generated(handler, wk::kotlin_throwable(), body)],
        None,
    )
}

/// `if (local is Throwable) throw local`.
fn rethrow(ir: &mut IrFile, local: u32) -> ExprId {
    let throwable = Ty::obj_name(wk::kotlin_throwable());
    let read = ir.add_expr(IrExpr::GetValue(local));
    let recorded = instance_of(ir, read, throwable);
    let read = ir.add_expr(IrExpr::GetValue(local));
    let thrown = ir.add_expr(IrExpr::type_op(IrTypeOp::CastNonNull, read, throwable));
    ir.set_logical_type(thrown, throwable);
    let throw = ir.add_expr(IrExpr::Throw { operand: thrown });
    ir.add_when(vec![(Some(recorded), throw)], Ty::Unit)
}

fn instance_of(ir: &mut IrFile, value: ExprId, ty: Ty) -> ExprId {
    let test = ir.add_expr(IrExpr::type_op(IrTypeOp::InstanceOf, value, ty));
    ir.set_logical_type(test, Ty::Boolean);
    test
}

/// The `try` with its `catch` clauses made statements after it: the region records the exception
/// it ends with, and the clause it matches runs next, bound to the clause's own value. Statements:
/// the declaration, the region, the clause selection.
fn catch_into_local(ir: &mut IrFile, body: ExprId, catches: Vec<IrCatch>) -> ExprId {
    let throwable = Ty::obj_name(wk::kotlin_throwable());
    let null = ir.add_expr(IrExpr::Const(IrConst::Null));
    let (caught, declaration) = declare(ir, Ty::nullable(throwable), Some(null));
    let region = record_throwable(ir, body, caught);
    let mut branches = Vec::with_capacity(catches.len() + 1);
    for catch in catches {
        let read = ir.add_expr(IrExpr::GetValue(caught));
        let matches = instance_of(ir, read, catch.ty);
        let read = ir.add_expr(IrExpr::GetValue(caught));
        let cast = ir.add_expr(IrExpr::type_op(IrTypeOp::Cast, read, catch.ty));
        ir.set_logical_type(cast, catch.ty);
        let binding = ir.add_expr(IrExpr::Variable {
            index: catch.var,
            ty: catch.ty,
            init: Some(cast),
            named: false,
        });
        let handler = ir.add_expr(IrExpr::Block {
            stmts: vec![binding, catch.body],
            value: None,
        });
        branches.push((Some(matches), handler));
    }
    let unmatched = rethrow(ir, caught);
    branches.push((None, unmatched));
    let selection = ir.add_when(branches, Ty::Unit);
    ir.add_expr(IrExpr::Block {
        stmts: vec![declaration, region, selection],
        value: None,
    })
}

/// The `return`s of `expression` that stand as statements: through blocks, branches, loop bodies
/// and protected regions, never into a lambda.
fn statement_returns(ir: &IrFile, expression: ExprId) -> Vec<ExprId> {
    let mut found = Vec::new();
    let mut pending = vec![expression];
    while let Some(node) = pending.pop() {
        match &ir.exprs[node as usize] {
            IrExpr::Return(_) => found.push(node),
            IrExpr::Block { stmts, value } => {
                pending.extend(stmts.iter().copied().chain(*value));
            }
            IrExpr::When { branches, .. } => {
                pending.extend(branches.iter().map(|&(_, body)| body));
            }
            IrExpr::While { body, .. } => pending.push(*body),
            IrExpr::Try {
                body,
                catches,
                finally,
                ..
            } => {
                pending.push(*body);
                pending.extend(catches.iter().map(|catch| catch.body));
                pending.extend(*finally);
            }
            _ => {}
        }
    }
    found
}

/// Every `return` of `expression`, other than a lambda's own.
fn all_returns(ir: &IrFile, expression: ExprId) -> usize {
    match &ir.exprs[expression as usize] {
        IrExpr::Return(_) => 1,
        IrExpr::Lambda { .. } => 0,
        _ => {
            let mut total = 0;
            for_each_child(&ir.exprs, expression, &mut |child| {
                total += all_returns(ir, child);
            });
            total
        }
    }
}

/// Whether `expression` holds a `break` or `continue` whose loop lies outside it. `inside` holds
/// the labels of the loops entered on the way down (`None` for an unlabeled one).
fn jumps_out_of(ir: &IrFile, expression: ExprId, inside: &mut Vec<Option<String>>) -> bool {
    match &ir.exprs[expression as usize] {
        IrExpr::Break { label, .. } | IrExpr::Continue { label } => match label {
            None => inside.is_empty(),
            Some(label) => !inside.iter().any(|entered| entered.as_ref() == Some(label)),
        },
        IrExpr::Lambda { .. } => false,
        node => {
            let entered = if let IrExpr::While { label, .. } = node {
                inside.push(label.clone());
                true
            } else {
                false
            };
            let mut found = false;
            for_each_child(&ir.exprs, expression, &mut |child| {
                found = found || jumps_out_of(ir, child, inside);
            });
            if entered {
                inside.pop();
            }
            found
        }
    }
}

/// Every `try` of `expression`, other than a lambda's own.
fn tries_in(ir: &IrFile, expression: ExprId) -> Vec<ExprId> {
    let mut found = Vec::new();
    let mut pending = vec![expression];
    while let Some(node) = pending.pop() {
        if matches!(ir.exprs[node as usize], IrExpr::Lambda { .. }) {
            continue;
        }
        if matches!(ir.exprs[node as usize], IrExpr::Try { .. }) {
            found.push(node);
        }
        for_each_child(&ir.exprs, node, &mut |child| pending.push(child));
    }
    found
}
