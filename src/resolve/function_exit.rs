//! Whether a checked expression leaves the enclosing function.
//!
//! The missing-return check reads this. A `do`/`while` runs its body before the condition, so a body
//! that leaves the function on every path leaves the function too. A `break` or `continue` does that
//! only when a `finally` returns or throws over it; a transfer that reaches the loop exits the loop
//! instead.

use super::lambda_returns::ReturnTarget;
use super::{Checker, CheckerScope, PlatformNarrowing};
use crate::ast::{Expr, ExprId, FunBody, FunDecl, Stmt, StmtId};
use crate::diag::Span;
use crate::fx_hash::HashMap;
use crate::types::Ty;
use std::cell::RefCell;

impl Checker<'_> {
    pub(super) fn check_fun_body(
        &mut self,
        scope: &CheckerScope<'_>,
        function: &FunDecl,
        declaration: Option<crate::fir::DeclarationId>,
    ) {
        match &function.body {
            FunBody::Expr(expression) => {
                let checked = if function.ret.is_some() {
                    self.expr_declared(scope, *expression, self.ret_ty)
                } else {
                    let expected = super::expected_expression::declaration_body_type(
                        self.resolved_index,
                        declaration,
                        self.ret_ty,
                    );
                    self.expected_provenance.inferred_body = true;
                    self.expr_expected(scope, *expression, expected)
                };
                if self.selects_contract_intrinsic(*expression) {
                    self.check_contract_expression_body(*expression);
                }
                let actual = self.recorded_expression_type_for_expected(
                    scope,
                    *expression,
                    checked,
                    self.ret_ty,
                );
                self.narrow_platform_value(
                    self.ret_ty,
                    *expression,
                    PlatformNarrowing::Declaration,
                );
                self.expect_assignable(
                    self.ret_ty,
                    actual,
                    self.span(*expression),
                    "function body",
                );
            }
            FunBody::Block(body) => {
                self.check_block_body(scope, *body, self.ret_ty, function.ret.is_some());
            }
            FunBody::None => {}
        }
        if let (FunBody::Expr(body) | FunBody::Block(body), false) =
            (&function.body, self.signature_defaults_only)
        {
            self.finish_executable_root(*body);
        }
    }

    /// Checks a function's block body, then reports a block that can reach its end where `result`
    /// needs a value.
    pub(super) fn check_block_body(
        &mut self,
        scope: &CheckerScope<'_>,
        body: ExprId,
        result: Ty,
        written: bool,
    ) {
        let _ = self.expr_statement(scope, body);
        self.report_missing_return(result, written, body);
    }

    /// A block body that can reach its end where `result` needs a value: kotlinc reports it at the
    /// body's closing brace. A result that is `Error` needs a value only when it is the type the
    /// declaration wrote and could not resolve: kotlinc still requires the `return`. An inherited or
    /// inferred `Error` result is a cascade of an earlier report.
    pub(super) fn report_missing_return(&mut self, result: Ty, written: bool, body: ExprId) {
        let needs_no_value = match result {
            Ty::Unit | Ty::Nothing => true,
            Ty::Error => !written,
            _ => false,
        };
        if needs_no_value || self.body_terminates(body) {
            return;
        }
        let end = self.span(body).hi;
        self.diags.report_error(
            Span::new(end.saturating_sub(1), end),
            crate::diagnostic_wording::no_return_in_function_with_block_body(),
        );
    }

    pub(super) fn report_inferred_nothing_return(
        &mut self,
        function: &FunDecl,
        inferred_return: Ty,
        inherits_override: bool,
    ) {
        if function.ret.is_some() || inherits_override || inferred_return != Ty::Nothing {
            return;
        }
        // Ordinary bodies are released after signature inference. The result is already
        // `Nothing`; only a body that is still in the arena can show that it is a `throw`.
        let FunBody::Expr(expression) = function.body else {
            return;
        };
        if self
            .file
            .expr_arena
            .get(expression.0 as usize)
            .is_some_and(|body| matches!(body, Expr::Throw { .. }))
        {
            return;
        }
        self.diags.error(
            function.name_span,
            "return type 'Nothing' needs to be specified explicitly.".to_string(),
        );
    }

    /// True if evaluating `e` always transfers control away (a `return`, or a block/if whose every
    /// exit does). Used to detect early-return guards for smart-casting the rest of a block.
    pub(super) fn expr_diverges(&self, e: ExprId) -> bool {
        match self.file.expr(e) {
            Expr::Throw { .. }
            | Expr::Return { .. }
            | Expr::Break { .. }
            | Expr::Continue { .. } => true,
            Expr::Block { stmts, trailing } => {
                if let Some(te) = trailing {
                    self.expr_diverges(*te)
                } else if let Some(&last) = stmts.last() {
                    matches!(
                        self.file.stmt(last),
                        Stmt::Return(..) | Stmt::Break(_) | Stmt::Continue(_)
                    )
                } else {
                    false
                }
            }
            Expr::If {
                then_branch,
                else_branch: Some(eb),
                ..
            } => self.expr_diverges(*then_branch) && self.expr_diverges(*eb),
            Expr::Call { callee, args } => {
                self.expr_diverges(*callee)
                    || args.iter().any(|argument| self.expr_diverges(*argument))
            }
            // A member is read on its receiver, so a receiver that never completes means the
            // member never runs (`x!!.trim()` with a `Nothing` assertion).
            Expr::Member { receiver, .. } => self.expr_diverges(*receiver),
            // `operand!!` of a value known to be null is a `Nothing` assertion that always throws.
            Expr::NotNull { .. } => self.expr_types.get(e.0 as usize).copied() == Some(Ty::Nothing),
            _ => false,
        }
    }

    /// Whether statement `s` always transfers control (so subsequent statements in its block are dead).
    pub fn stmt_diverges(&self, s: StmtId) -> bool {
        match self.file.stmt(s) {
            Stmt::Return(..) | Stmt::Break(_) | Stmt::Continue(_) => true,
            Stmt::Expr(e) => self.expr_diverges(*e),
            _ => false,
        }
    }

    /// A `try` statement never continues when its result is `Nothing`, or when its `finally` is.
    ///
    /// The body's value stays the `try`'s type even if `finally` aborts, so the result alone misses
    /// `try { x = "OK" } finally { throw … }`. Either way the next statement does not run, and
    /// recording its write would replace the value a later `finally` actually reads. The statement
    /// stays in the lowering: a `try` the backend emits as a jump (`null as Nothing` before a
    /// `catch`) lands on that following code, and deleting it aims the jump past the last
    /// instruction.
    pub(super) fn try_never_completes(&self, e: ExprId) -> bool {
        let Expr::Try { finally, .. } = self.file.expr(e) else {
            return false;
        };
        self.expr_types[e.0 as usize] == Ty::Nothing
            || finally.is_some_and(|finally| self.expr_types[finally.0 as usize] == Ty::Nothing)
    }

    fn exit_analysis(&self) -> ExitAnalysis<'_, '_> {
        ExitAnalysis {
            checker: self,
            loops: RefCell::default(),
        }
    }

    fn body_terminates(&self, e: ExprId) -> bool {
        self.exit_analysis().body_terminates(e)
    }

    pub(super) fn stmt_terminates(&self, s: StmtId) -> bool {
        self.exit_analysis().stmt_terminates(s)
    }

    pub(super) fn expression_terminates_function(&self, expression: ExprId) -> bool {
        self.exit_analysis()
            .expression_terminates_function(expression)
    }
}

/// One question about how control leaves an expression or statement.
///
/// Both the walk for a loop's exits and the walk for unreachable code read nested loops, so each
/// loop's answer is kept for the length of the question. Recorded types cannot change meanwhile.
struct ExitAnalysis<'c, 'a> {
    checker: &'c Checker<'a>,
    loops: RefCell<HashMap<StmtId, bool>>,
}

impl ExitAnalysis<'_, '_> {
    /// Whether the block-body expression `e` transfers control out of the function on every path — a
    /// `return`/`throw`, a `Nothing`-typed call (`error(…)`/`TODO()`/any `Nothing`-returning fn), an
    /// `if` whose both branches do, a `when` whose every arm does, a `try` whose paths all do, or an
    /// infinite `while (true)`. Drives the block-body missing-return check.
    ///
    /// Deliberately conservative TOWARD `true`: a spurious `true` only fails to flag a genuine
    /// missing return (harmless), whereas a spurious `false` would reject a function that DOES return
    /// (a false error). So a subject-exhaustive `when` needs no explicit `else` here, and a
    /// `while (true)` is treated as non-terminating-fallthrough regardless of an inner `break`.
    fn body_terminates(&self, e: ExprId) -> bool {
        // A `Nothing`-typed expression never completes normally (the checker already resolved the
        // result type — no hardcoded intrinsic name list).
        if self.checker.expr_types[e.0 as usize] == Ty::Nothing {
            return true;
        }
        match self.checker.file.expr(e) {
            Expr::Return { .. } | Expr::Throw { .. } => true,
            Expr::Block { stmts, trailing } => {
                if stmts.iter().any(|s| self.stmt_terminates(*s)) {
                    return true;
                }
                trailing.is_some_and(|t| self.body_terminates(t))
            }
            Expr::If {
                then_branch,
                else_branch: Some(eb),
                ..
            } => self.body_terminates(*then_branch) && self.body_terminates(*eb),
            Expr::When { arms, .. } => {
                !arms.is_empty() && arms.iter().all(|a| self.body_terminates(a.body))
            }
            Expr::Try {
                body,
                catches,
                finally,
            } => {
                if finally.is_some_and(|f| self.body_terminates(f)) {
                    return true;
                }
                self.body_terminates(*body) && catches.iter().all(|c| self.body_terminates(c.body))
            }
            Expr::Call { callee, args } => {
                self.expression_terminates_function(*callee)
                    || args
                        .iter()
                        .any(|argument| self.expression_terminates_function(*argument))
                    || self.call_contract_terminates_function(e)
            }
            _ => false,
        }
    }

    /// Whether a selected call necessarily invokes a lambda that necessarily exits the enclosing
    /// function. Both facts are semantic: invocation comes from the selected callable's contract,
    /// and the return owner comes from the checker's recorded return target.
    fn call_contract_terminates_function(&self, call: ExprId) -> bool {
        let Some(contract) = self.checker.contract_for_call(call) else {
            return false;
        };
        contract.effects.iter().any(|effect| {
            let crate::contracts::Effect::CallsInPlace { param, kind } = effect else {
                return false;
            };
            if !matches!(
                kind,
                crate::contracts::InvocationKind::ExactlyOnce
                    | crate::contracts::InvocationKind::AtLeastOnce
            ) {
                return false;
            }
            self.checker
                .contract_arg_expr(call, *param)
                .is_some_and(|argument| self.lambda_terminates_function(argument))
        })
    }

    fn lambda_terminates_function(&self, lambda: ExprId) -> bool {
        let Expr::Lambda { body, .. } = self.checker.file.expr(lambda) else {
            return false;
        };
        self.expression_terminates_function(*body)
    }

    fn expression_terminates_function(&self, expression: ExprId) -> bool {
        match self.checker.file.expr(expression) {
            Expr::Return { .. } => {
                self.checker.expr_return_targets.get(&expression) == Some(&ReturnTarget::Function)
            }
            Expr::Throw { .. } => true,
            Expr::Break { .. } | Expr::Continue { .. } => false,
            Expr::Block { stmts, trailing } => {
                stmts
                    .iter()
                    .any(|statement| self.statement_terminates_function(*statement))
                    || trailing
                        .is_some_and(|trailing| self.expression_terminates_function(trailing))
            }
            Expr::If {
                then_branch,
                else_branch: Some(else_branch),
                ..
            } => {
                self.expression_terminates_function(*then_branch)
                    && self.expression_terminates_function(*else_branch)
            }
            Expr::When { arms, .. } => {
                !arms.is_empty()
                    && arms
                        .iter()
                        .all(|arm| self.expression_terminates_function(arm.body))
            }
            Expr::Try {
                body,
                catches,
                finally,
            } => {
                finally.is_some_and(|finally| self.expression_terminates_function(finally))
                    || (self.expression_terminates_function(*body)
                        && catches
                            .iter()
                            .all(|catch| self.expression_terminates_function(catch.body)))
            }
            Expr::Call { callee, args } => {
                self.expression_terminates_function(*callee)
                    || args
                        .iter()
                        .any(|argument| self.expression_terminates_function(*argument))
                    || self.call_contract_terminates_function(expression)
            }
            _ => self.checker.expr_types[expression.0 as usize] == Ty::Nothing,
        }
    }

    fn statement_terminates_function(&self, statement: StmtId) -> bool {
        match self.checker.file.stmt(statement) {
            Stmt::Return(..) => {
                self.checker.stmt_return_targets.get(&statement) == Some(&ReturnTarget::Function)
            }
            Stmt::Expr(expression) => self.expression_terminates_function(*expression),
            Stmt::While { .. } | Stmt::DoWhile { .. } => self.loop_never_completes(statement),
            _ => false,
        }
    }

    /// A loop that control cannot fall out of: its condition leaves the function, or it is `true`
    /// and no reachable `break` targets the loop and no `return` leaves for a lambda around it. A
    /// `do`/`while` also never completes when its body leaves the
    /// function, because the body runs before the condition.
    fn loop_never_completes(&self, statement: StmtId) -> bool {
        if let Some(&known) = self.loops.borrow().get(&statement) {
            return known;
        }
        let never = self.walk_loop(statement);
        self.loops.borrow_mut().insert(statement, never);
        never
    }

    fn walk_loop(&self, statement: StmtId) -> bool {
        let endless = |cond: ExprId, body: ExprId, label: &Option<String>| {
            let exit = self.loop_exit(body, LoopTransfer::BreakOf(label));
            matches!(self.checker.file.expr(cond), Expr::BoolLit(true))
                && !self.expression_escapes_loop(body, &[], exit)
        };
        match self.checker.file.stmt(statement) {
            Stmt::While { cond, body, label } => {
                self.expression_terminates_function(*cond) || endless(*cond, *body, label)
            }
            Stmt::DoWhile { body, cond, label } => {
                self.do_while_body_exits_function(*body)
                    || self.expression_terminates_function(*cond)
                    || endless(*cond, *body, label)
            }
            _ => false,
        }
    }

    /// Whether statement `s` guarantees the function returns/throws (for the missing-return check).
    fn stmt_terminates(&self, s: StmtId) -> bool {
        match self.checker.file.stmt(s) {
            Stmt::Return(..) => true,
            Stmt::Expr(e) => self.body_terminates(*e),
            // Initializers are evaluated as part of the declaration statement. If the selected
            // expression has type `Nothing` (or otherwise exits the function), the declaration
            // cannot complete and the enclosing block cannot fall through. This matters for an
            // inline generic call whose lambda returns non-locally:
            // `val ignored = action { return value }` specializes the call result to `Nothing`.
            Stmt::Local { init, .. } | Stmt::Destructure { init, .. } => {
                self.body_terminates(*init)
            }
            Stmt::LocalDelegate { delegate, .. } => self.body_terminates(*delegate),
            Stmt::Assign { value, .. } => self.body_terminates(*value),
            Stmt::AssignMember {
                receiver, value, ..
            } => self.body_terminates(*receiver) || self.body_terminates(*value),
            Stmt::AssignIndex {
                array,
                indices,
                value,
            } => {
                self.body_terminates(*array)
                    || indices.iter().any(|index| self.body_terminates(*index))
                    || self.body_terminates(*value)
            }
            Stmt::CompoundAssign { target, value, .. } => {
                self.body_terminates(*target) || self.body_terminates(*value)
            }
            Stmt::While { .. } | Stmt::DoWhile { .. } => self.loop_never_completes(s),
            // Loop headers are evaluated before the loop can fall through. A non-local return or
            // throw in a range bound/iterable therefore terminates the enclosing function even
            // when the iteration space itself could be empty. `break`/`continue` are explicitly
            // excluded by `expression_terminates_function`: they target the loop, not the function.
            Stmt::For { range, .. } => {
                self.expression_terminates_function(range.start)
                    || self.expression_terminates_function(range.end)
            }
            Stmt::ForEach { iterable, .. } => self.expression_terminates_function(*iterable),
            _ => false,
        }
    }

    /// The `do`/`while` body leaves the function when every path does, and no `break`/`continue`
    /// reaches this loop. A transfer inside a `try` whose `finally` itself leaves the function is
    /// covered by that `finally` and does not reach the loop.
    fn do_while_body_exits_function(&self, body: ExprId) -> bool {
        let exit = self.loop_exit(body, LoopTransfer::Any);
        let Expr::Block { stmts, trailing } = self.checker.file.expr(body) else {
            return !self.expression_escapes_loop(body, &[], exit) && self.body_terminates(body);
        };
        for statement in stmts {
            if self.statement_escapes_loop(*statement, &[], exit) {
                return false;
            }
            if self.stmt_terminates(*statement) {
                return true;
            }
        }
        trailing.is_some_and(|trailing| {
            !self.expression_escapes_loop(trailing, &[], exit) && self.body_terminates(trailing)
        })
    }

    fn loop_exit<'a>(&self, body: ExprId, transfer: LoopTransfer<'a>) -> LoopExit<'a> {
        LoopExit {
            transfer,
            body: self.checker.span(body),
        }
    }

    /// Whether a `return` with this target goes to a lambda around the loop: it leaves the loop
    /// without leaving the function.
    fn returns_to_enclosing_lambda(&self, target: Option<&ReturnTarget>, exit: LoopExit) -> bool {
        matches!(target, Some(ReturnTarget::Lambda(lambda))
            if self.checker.span(*lambda).lo < exit.body.lo || self.checker.span(*lambda).hi > exit.body.hi)
    }

    /// Whether control never reaches what follows statement `s` in its block.
    fn statement_never_completes(&self, s: StmtId) -> bool {
        match self.checker.file.stmt(s) {
            Stmt::Break(_) | Stmt::Continue(_) => true,
            Stmt::Expr(expression) => self.expression_never_completes(*expression),
            _ => self.stmt_terminates(s),
        }
    }

    /// Each shape is read once: a block, `if` or `when` here, everything else by
    /// `body_terminates`. Asking both of a nested block would double the work at every level.
    fn expression_never_completes(&self, e: ExprId) -> bool {
        if self.checker.expr_types[e.0 as usize] == Ty::Nothing {
            return true;
        }
        match self.checker.file.expr(e) {
            Expr::Break { .. } | Expr::Continue { .. } => true,
            Expr::Block { stmts, trailing } => {
                stmts.iter().any(|s| self.statement_never_completes(*s))
                    || trailing.is_some_and(|t| self.expression_never_completes(t))
            }
            Expr::If {
                then_branch,
                else_branch: Some(else_branch),
                ..
            } => {
                self.expression_never_completes(*then_branch)
                    && self.expression_never_completes(*else_branch)
            }
            Expr::When { arms, .. } => {
                !arms.is_empty()
                    && arms
                        .iter()
                        .all(|arm| self.expression_never_completes(arm.body))
            }
            _ => self.body_terminates(e),
        }
    }

    /// `nested` lists loops inside the loop being asked about, innermost last. A transfer leaves
    /// that loop when it targets the loop itself or one further out. Unreachable code is not read.
    fn statement_escapes_loop(
        &self,
        statement: StmtId,
        nested: &[Option<String>],
        exit: LoopExit,
    ) -> bool {
        match self.checker.file.stmt(statement) {
            Stmt::Break(label) => exit.matches(label, nested, false),
            Stmt::Continue(label) => exit.matches(label, nested, true),
            Stmt::Return(value, ..) => {
                self.returns_to_enclosing_lambda(
                    self.checker.stmt_return_targets.get(&statement),
                    exit,
                ) || value.is_some_and(|value| self.expression_escapes_loop(value, nested, exit))
            }
            Stmt::While { cond, body, label } => {
                let deeper = push_loop(nested, label);
                // A `while` condition is outside that loop: `while (break)` leaves the enclosing one.
                self.expression_escapes_loop(*cond, nested, exit)
                    || self.expression_escapes_loop(*body, &deeper, exit)
            }
            Stmt::DoWhile { body, cond, label } => {
                let deeper = push_loop(nested, label);
                // A `do`/`while` condition is inside that loop: `do { … } while (break)` leaves it.
                self.expression_escapes_loop(*body, &deeper, exit)
                    || self.expression_escapes_loop(*cond, &deeper, exit)
            }
            Stmt::For {
                range, body, label, ..
            } => {
                let deeper = push_loop(nested, label);
                self.expression_escapes_loop(range.start, nested, exit)
                    || self.expression_escapes_loop(range.end, nested, exit)
                    || self.expression_escapes_loop(*body, &deeper, exit)
            }
            Stmt::ForEach {
                iterable,
                body,
                label,
                ..
            } => {
                let deeper = push_loop(nested, label);
                self.expression_escapes_loop(*iterable, nested, exit)
                    || self.expression_escapes_loop(*body, &deeper, exit)
            }
            // A local function or class is its own break scope.
            Stmt::LocalFun(_) | Stmt::LocalClass(_) | Stmt::LocalTypeAlias(_) => false,
            _ => self.checker.file.any_child_stmt(statement, &mut |child| {
                self.expression_escapes_loop(child, nested, exit)
            }),
        }
    }

    fn expression_escapes_loop(
        &self,
        expression: ExprId,
        nested: &[Option<String>],
        exit: LoopExit,
    ) -> bool {
        match self.checker.file.expr(expression) {
            Expr::Break { label } => exit.matches(label, nested, false),
            Expr::Continue { label } => exit.matches(label, nested, true),
            Expr::Return { value, .. } => {
                self.returns_to_enclosing_lambda(
                    self.checker.expr_return_targets.get(&expression),
                    exit,
                ) || value.is_some_and(|value| self.expression_escapes_loop(value, nested, exit))
            }
            Expr::Block { stmts, trailing } => {
                for statement in stmts {
                    if self.statement_escapes_loop(*statement, nested, exit) {
                        return true;
                    }
                    if self.statement_never_completes(*statement) {
                        return false;
                    }
                }
                trailing.is_some_and(|t| self.expression_escapes_loop(t, nested, exit))
            }
            Expr::Try {
                body,
                catches,
                finally,
            } => {
                if let Some(finally) = *finally {
                    let escapes = self.expression_escapes_loop(finally, nested, exit);
                    if escapes {
                        return true;
                    }
                    if self.body_terminates(finally) {
                        return false;
                    }
                }
                self.expression_escapes_loop(*body, nested, exit)
                    || catches
                        .iter()
                        .any(|catch| self.expression_escapes_loop(catch.body, nested, exit))
            }
            _ => self.checker.file.any_child_expr(
                expression,
                &mut |child| self.expression_escapes_loop(child, nested, exit),
                &mut |child| self.statement_escapes_loop(child, nested, exit),
            ),
        }
    }
}

/// What a walk over the loop under analysis looks for.
#[derive(Clone, Copy)]
struct LoopExit<'a> {
    transfer: LoopTransfer<'a>,
    /// The loop body: a lambda inside it is left without leaving the loop.
    body: Span,
}

#[derive(Clone, Copy)]
enum LoopTransfer<'a> {
    /// A `break` or `continue` that targets the loop or one further out.
    Any,
    /// A `break` that targets the loop with this label, so control continues after it.
    BreakOf(&'a Option<String>),
}

impl LoopExit<'_> {
    /// `nested` lists loops inside the loop under analysis, innermost last. An unlabeled transfer
    /// targets the innermost loop. A label that names one of `nested` stays inside it.
    fn matches(self, label: &Option<String>, nested: &[Option<String>], continues: bool) -> bool {
        let Some(name) = label else {
            return nested.is_empty()
                && !(continues && matches!(self.transfer, LoopTransfer::BreakOf(_)));
        };
        if nested
            .iter()
            .any(|inner| inner.as_deref() == Some(name.as_str()))
        {
            return false;
        }
        match self.transfer {
            LoopTransfer::Any => true,
            LoopTransfer::BreakOf(own) => !continues && own.as_deref() == Some(name.as_str()),
        }
    }
}

fn push_loop(nested: &[Option<String>], label: &Option<String>) -> Vec<Option<String>> {
    let mut deeper = Vec::with_capacity(nested.len() + 1);
    deeper.extend_from_slice(nested);
    deeper.push(label.clone());
    deeper
}
