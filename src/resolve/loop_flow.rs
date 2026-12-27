//! Loop checking, flow invalidation, and the nested-write scan shared with capture analysis.

use crate::fx_hash::{HashMap, HashSet};
use std::cell::RefCell;

use crate::ast::{BinOp, ClassDecl, ClassInit, Expr, ExprId, File, FunBody, Stmt, StmtId};

use crate::types::Ty;

use super::catch_flow::TryBodyWrites;
use super::scope::{DeclinedFlowNarrowing, Ns, PathRoot, ScopeKind};
use super::{local_class_capture_expressions, Checker, CheckerScope, NarrowPath};

/// Resolve a loop's writes to the exact bindings visible at its entry. Definite replacements are
/// separate from compound assignments: Kotlin retains saved Boolean implications across both the
/// in-place and replacement compound forms, while ordinary path/local flow still has to account
/// for the compound's back-edge value. The syntax scan runs before body checking, so body
/// declarations are removed at their lexical declaration point.
fn collect_loop_entry_writes(
    file: &File,
    parts: LoopParts<'_>,
    entry: &HashMap<String, LoopEntryBinding>,
) -> LoopEntryWrites {
    let written = RefCell::new(HashSet::default());
    let compound = RefCell::new(HashSet::default());

    fn visit_block(
        file: &File,
        statements: &[StmtId],
        trailing: Option<ExprId>,
        entry: &HashMap<String, LoopEntryBinding>,
        written: &RefCell<HashSet<u32>>,
        compound: &RefCell<HashSet<u32>>,
    ) -> HashMap<String, LoopEntryBinding> {
        let mut visible = entry.clone();
        for &statement in statements {
            visit_statement(file, statement, &mut visible, written, compound);
        }
        if let Some(trailing) = trailing {
            visit_expression(file, trailing, &visible, written, compound);
        }
        visible
    }

    fn visit_expression(
        file: &File,
        expression: ExprId,
        entry: &HashMap<String, LoopEntryBinding>,
        written: &RefCell<HashSet<u32>>,
        compound: &RefCell<HashSet<u32>>,
    ) {
        match file.expr(expression) {
            Expr::Block { stmts, trailing } => {
                visit_block(file, stmts, *trailing, entry, written, compound);
            }
            Expr::Lambda { params, body } => {
                let mut visible = entry.clone();
                if params.is_empty() {
                    if !file.lambda_explicit_arrows.contains(&expression.0) {
                        visible.remove("it");
                    }
                } else {
                    for parameter in params {
                        visible.remove(parameter);
                    }
                }
                visit_expression(file, *body, &visible, written, compound);
            }
            Expr::Try {
                body,
                catches,
                finally,
            } => {
                visit_expression(file, *body, entry, written, compound);
                for catch in catches {
                    let mut visible = entry.clone();
                    visible.remove(&catch.name);
                    visit_expression(file, catch.body, &visible, written, compound);
                }
                if let Some(finally) = finally {
                    visit_expression(file, *finally, entry, written, compound);
                }
            }
            Expr::IncDec { target, .. } => {
                // An increment is an operator write of the variable's own value, as a compound
                // assignment is: kotlinc keeps the variable's smart cast at the loop entry.
                if let Expr::Name(name) = file.expr(*target) {
                    if let Some(binding) = entry.get(name) {
                        compound.borrow_mut().insert(binding.flow_identity);
                    }
                }
                visit_expression(file, *target, entry, written, compound);
            }
            _ => {
                file.any_child_expr(
                    expression,
                    &mut |child| {
                        visit_expression(file, child, entry, written, compound);
                        false
                    },
                    &mut |statement| {
                        let mut visible = entry.clone();
                        visit_statement(file, statement, &mut visible, written, compound);
                        false
                    },
                );
            }
        }
    }

    fn visit_statement(
        file: &File,
        statement: StmtId,
        visible: &mut HashMap<String, LoopEntryBinding>,
        written: &RefCell<HashSet<u32>>,
        compound: &RefCell<HashSet<u32>>,
    ) {
        match file.stmt(statement) {
            Stmt::Assign { name, value } => {
                let is_compound = !file.value_operator_spans.contains_key(&value.0)
                    && matches!(
                        file.expr(*value),
                        Expr::Binary { lhs, .. }
                            if matches!(file.expr(*lhs), Expr::Name(lhs) if lhs == name)
                    );
                if let Some(binding) = visible.get(name) {
                    if is_compound {
                        compound.borrow_mut().insert(binding.flow_identity);
                    } else if !is_compound {
                        written.borrow_mut().insert(binding.flow_identity);
                    }
                }
                visit_expression(file, *value, visible, written, compound);
            }
            Stmt::IncDec { name, .. } => {
                if let Some(binding) = visible.get(name) {
                    compound.borrow_mut().insert(binding.flow_identity);
                }
            }
            Stmt::Local { name, init, .. } => {
                visit_expression(file, *init, visible, written, compound);
                visible.remove(name);
            }
            Stmt::LocalLateinit { name, .. } => {
                visible.remove(name);
            }
            Stmt::LocalDelegate { name, delegate, .. } => {
                visit_expression(file, *delegate, visible, written, compound);
                visible.remove(name);
            }
            Stmt::Destructure { entries, init } => {
                visit_expression(file, *init, visible, written, compound);
                for entry in entries.iter().filter(|entry| !entry.ignored) {
                    visible.remove(&entry.name);
                }
            }
            Stmt::For {
                name, range, body, ..
            } => {
                visit_expression(file, range.start, visible, written, compound);
                visit_expression(file, range.end, visible, written, compound);
                let mut body_visible = visible.clone();
                body_visible.remove(name);
                visit_expression(file, *body, &body_visible, written, compound);
            }
            Stmt::ForEach {
                name,
                iterable,
                body,
                ..
            } => {
                visit_expression(file, *iterable, visible, written, compound);
                let mut body_visible = visible.clone();
                body_visible.remove(name);
                visit_expression(file, *body, &body_visible, written, compound);
            }
            Stmt::DoWhile { body, cond, .. } => {
                if let Expr::Block { stmts, trailing } = file.expr(*body) {
                    let condition_visible =
                        visit_block(file, stmts, *trailing, visible, written, compound);
                    visit_expression(file, *cond, &condition_visible, written, compound);
                } else {
                    visit_expression(file, *body, visible, written, compound);
                    visit_expression(file, *cond, visible, written, compound);
                }
            }
            Stmt::LocalFun(function) => {
                let mut function_visible = visible.clone();
                for parameter in &function.params {
                    if let Some(default) = parameter.default {
                        visit_expression(file, default, &function_visible, written, compound);
                    }
                    function_visible.remove(&parameter.name);
                }
                if let crate::ast::FunBody::Expr(body) | crate::ast::FunBody::Block(body) =
                    &function.body
                {
                    visit_expression(file, *body, &function_visible, written, compound);
                }
            }
            Stmt::LocalClass(class) => {
                let mut member_visible = visible.clone();
                for property in class.props.iter().filter(|property| property.is_property) {
                    member_visible.remove(&property.name);
                }
                for property in &class.body_props {
                    member_visible.remove(&property.name);
                }
                for parameter in &class.context_params {
                    member_visible.remove(&parameter.name);
                }

                let mut scoped_bodies = HashSet::default();
                for method in &class.methods {
                    let mut method_visible = member_visible.clone();
                    for parameter in &method.params {
                        if let Some(default) = parameter.default {
                            scoped_bodies.insert(default);
                            visit_expression(file, default, &method_visible, written, compound);
                        }
                        method_visible.remove(&parameter.name);
                    }
                    if let crate::ast::FunBody::Expr(body) | crate::ast::FunBody::Block(body) =
                        &method.body
                    {
                        scoped_bodies.insert(*body);
                        visit_expression(file, *body, &method_visible, written, compound);
                    }
                }
                for property in &class.body_props {
                    if let Some(
                        crate::ast::FunBody::Expr(body) | crate::ast::FunBody::Block(body),
                    ) = property.getter.as_ref()
                    {
                        scoped_bodies.insert(*body);
                        visit_expression(file, *body, &member_visible, written, compound);
                    }
                    if let Some(setter) = property.setter.as_ref() {
                        if let Some(
                            crate::ast::FunBody::Expr(body) | crate::ast::FunBody::Block(body),
                        ) = setter.body.as_ref()
                        {
                            scoped_bodies.insert(*body);
                            let mut setter_visible = member_visible.clone();
                            setter_visible.remove(setter.param.as_deref().unwrap_or("value"));
                            visit_expression(file, *body, &setter_visible, written, compound);
                        }
                    }
                }

                // A constructor parameter enters scope only after its own default is checked.
                // Preserve an outer same-spelled value for that default, then hide it from every
                // later default. The completed constructor environment below still hides every
                // parameter from base arguments and instance initialization.
                let mut primary_default_visible = visible.clone();
                for parameter in &class.context_params {
                    primary_default_visible.remove(&parameter.name);
                }
                for parameter in &class.props {
                    if let Some(default) = parameter.default {
                        scoped_bodies.insert(default);
                        visit_expression(
                            file,
                            default,
                            &primary_default_visible,
                            written,
                            compound,
                        );
                    }
                    primary_default_visible.remove(&parameter.name);
                }

                for constructor in &class.secondary_ctors {
                    let mut constructor_visible = member_visible.clone();
                    for parameter in &constructor.params {
                        if let Some(default) = parameter.default {
                            scoped_bodies.insert(default);
                            visit_expression(
                                file,
                                default,
                                &constructor_visible,
                                written,
                                compound,
                            );
                        }
                        constructor_visible.remove(&parameter.name);
                    }
                    if let Some(body) = constructor.body {
                        scoped_bodies.insert(body);
                        visit_expression(file, body, &constructor_visible, written, compound);
                    }
                    let delegation_arguments = match &constructor.delegation {
                        crate::ast::CtorDelegation::None => &[][..],
                        crate::ast::CtorDelegation::This(call)
                        | crate::ast::CtorDelegation::Super(call) => call.args.as_slice(),
                    };
                    for &argument in delegation_arguments {
                        scoped_bodies.insert(argument);
                        visit_expression(file, argument, &constructor_visible, written, compound);
                    }
                }

                let mut constructor_visible = member_visible;
                for parameter in &class.props {
                    constructor_visible.remove(&parameter.name);
                }
                for expression in local_class_capture_expressions(class)
                    .into_iter()
                    .filter(|expression| !scoped_bodies.contains(expression))
                {
                    visit_expression(file, expression, &constructor_visible, written, compound);
                }
            }
            Stmt::CompoundAssign { target, value, .. } => {
                // This parser shape has no assignable fallback. It can only become the selected
                // in-place operator call, which reads the target but never replaces its binding.
                visit_expression(file, *target, visible, written, compound);
                visit_expression(file, *value, visible, written, compound);
            }
            _ => {
                file.any_child_stmt(statement, &mut |child| {
                    visit_expression(file, child, visible, written, compound);
                    false
                });
            }
        }
    }

    match parts {
        LoopParts::Independent(parts) => {
            for &part in parts {
                visit_expression(file, part, entry, &written, &compound);
            }
        }
        LoopParts::DoWhile { body, condition } => {
            if let Expr::Block { stmts, trailing } = file.expr(body) {
                let condition_entry =
                    visit_block(file, stmts, *trailing, entry, &written, &compound);
                visit_expression(file, condition, &condition_entry, &written, &compound);
            } else {
                visit_expression(file, body, entry, &written, &compound);
                visit_expression(file, condition, entry, &written, &compound);
            }
        }
    }
    LoopEntryWrites {
        definite: written.into_inner(),
        compound: compound.into_inner(),
    }
}

struct LoopEntryWrites {
    /// Writes that replace the binding regardless of later overload selection.
    definite: HashSet<u32>,
    /// Compound-assignment and increment targets that invalidate ordinary path/local flow on the
    /// loop back edge while leaving the variable's smart-cast proof and saved Boolean implications
    /// intact.
    compound: HashSet<u32>,
}

#[derive(Clone, Copy)]
enum LoopParts<'a> {
    Independent(&'a [ExprId]),
    /// A do-while body and condition share a lexical scope, unlike the two roots of other loops.
    DoWhile {
        body: ExprId,
        condition: ExprId,
    },
}

#[derive(Clone, Copy)]
struct LoopEntryBinding {
    flow_identity: u32,
    /// The binding's identity in a checked region's write set, when it has one.
    capture_identity: Option<u32>,
}

/// The writes a checked loop performed and what each variable read as at its entry.
pub(super) struct CheckedLoop {
    writes: TryBodyWrites,
    entry_reads: HashMap<u32, Ty>,
}

/// What a checked loop leaves behind: the writes it performed, and what each variable visible at
/// its entry read as there, by flow identity.
struct LoopExit<'a> {
    writes: &'a TryBodyWrites,
    entry_reads: &'a HashMap<u32, Ty>,
}

/// Collect every name reassigned (`=`, compound assignment, or inc/dec) anywhere in an expression,
/// including nested lambdas, local functions, and parser-hoisted local-class member bodies.
pub(super) fn collect_all_reassigned(file: &File, expression: ExprId, out: &mut HashSet<String>) {
    let cell = RefCell::new(std::mem::take(out));
    fn visit_expression(file: &File, expression: ExprId, cell: &RefCell<HashSet<String>>) {
        if let Expr::IncDec { target, .. } = file.expr(expression) {
            if let Expr::Name(name) = file.expr(*target) {
                cell.borrow_mut().insert(name.clone());
            }
        }
        file.any_child_expr(
            expression,
            &mut |child| {
                visit_expression(file, child, cell);
                false
            },
            &mut |statement| {
                visit_statement(file, statement, cell);
                false
            },
        );
    }
    fn visit_statement(file: &File, statement: StmtId, cell: &RefCell<HashSet<String>>) {
        if let Stmt::Assign { name, .. } | Stmt::IncDec { name, .. } = file.stmt(statement) {
            cell.borrow_mut().insert(name.clone());
        }
        if let Stmt::LocalClass(class) = file.stmt(statement) {
            for expression in local_class_capture_expressions(class) {
                visit_expression(file, expression, cell);
            }
        }
        file.any_child_stmt(statement, &mut |child| {
            visit_expression(file, child, cell);
            false
        });
    }
    visit_expression(file, expression, &cell);
    *out = cell.into_inner();
}

/// Whether `body` contains a `break` that leaves the loop labeled `label` (or the unlabeled loop,
/// when `label` is absent).
///
/// An unlabeled `break` inside a nested loop leaves that loop. A `while` or `for` condition is
/// still outside the loop it heads, so a `break` there leaves the enclosing one; a `do`/`while`
/// condition is inside its loop. A `continue` or `return` does not leave to the code after the
/// loop. The break counts even when it is not reachable and even from a lambda or local declaration:
/// kotlinc does not smart-cast past it.
/// The facts a loop's condition proves where the loop is left, and how it was left.
struct LoopConditionExit<'a> {
    narrowings: (&'a [(NarrowPath, Ty)], &'a [DeclinedFlowNarrowing]),
    left_by_break: bool,
    /// Whether Kotlin/Native's unchecked `as?` defect applies to a breaking exit of this loop kind.
    native_break_publishes: bool,
}

fn body_breaks_this_loop(file: &File, body: ExprId, label: Option<&str>) -> bool {
    expression_breaks_loop(file, body, label, 0)
}

fn function_body(body: &FunBody) -> Option<ExprId> {
    match body {
        FunBody::Expr(body) | FunBody::Block(body) => Some(*body),
        FunBody::None => None,
    }
}

fn break_leaves_this_loop(break_label: Option<&str>, label: Option<&str>, nested: u32) -> bool {
    match break_label {
        Some(target) => label == Some(target),
        None => nested == 0,
    }
}

fn expression_breaks_loop(
    file: &File,
    expression: ExprId,
    label: Option<&str>,
    nested: u32,
) -> bool {
    if let Expr::Break { label: break_label } = file.expr(expression) {
        return break_leaves_this_loop(break_label.as_deref(), label, nested);
    }
    file.any_child_expr(
        expression,
        &mut |child| expression_breaks_loop(file, child, label, nested),
        &mut |statement| statement_breaks_loop(file, statement, label, nested),
    )
}

fn statement_breaks_loop(file: &File, statement: StmtId, label: Option<&str>, nested: u32) -> bool {
    match file.stmt(statement) {
        Stmt::Break(break_label) => break_leaves_this_loop(break_label.as_deref(), label, nested),
        Stmt::While { cond, body, .. } => {
            let (cond, body) = (*cond, *body);
            expression_breaks_loop(file, cond, label, nested)
                || expression_breaks_loop(file, body, label, nested.saturating_add(1))
        }
        Stmt::DoWhile { body, cond, .. } => {
            let (body, cond) = (*body, *cond);
            let nested = nested.saturating_add(1);
            expression_breaks_loop(file, body, label, nested)
                || expression_breaks_loop(file, cond, label, nested)
        }
        Stmt::For { range, body, .. } => {
            let (start, end, body) = (range.start, range.end, *body);
            expression_breaks_loop(file, start, label, nested)
                || expression_breaks_loop(file, end, label, nested)
                || expression_breaks_loop(file, body, label, nested.saturating_add(1))
        }
        Stmt::ForEach { iterable, body, .. } => {
            let (iterable, body) = (*iterable, *body);
            expression_breaks_loop(file, iterable, label, nested)
                || expression_breaks_loop(file, body, label, nested.saturating_add(1))
        }
        Stmt::LocalFun(function) => function_body(&function.body)
            .is_some_and(|body| expression_breaks_loop(file, body, label, nested)),
        Stmt::LocalClass(class) => class_member_breaks_loop(file, class, label, nested),
        _ => {
            let mut exits = false;
            file.any_child_stmt(statement, &mut |child| {
                exits |= expression_breaks_loop(file, child, label, nested);
                false
            });
            exits
        }
    }
}

fn class_member_breaks_loop(
    file: &File,
    class: &ClassDecl,
    label: Option<&str>,
    nested: u32,
) -> bool {
    class.methods.iter().any(|method| {
        function_body(&method.body)
            .is_some_and(|body| expression_breaks_loop(file, body, label, nested))
    }) || class.body_props.iter().any(|property| {
        property
            .init
            .is_some_and(|init| expression_breaks_loop(file, init, label, nested))
            || property.getter.as_ref().is_some_and(|getter| {
                function_body(getter)
                    .is_some_and(|body| expression_breaks_loop(file, body, label, nested))
            })
            || property.setter.as_ref().is_some_and(|setter| {
                setter.body.as_ref().is_some_and(|body| {
                    function_body(body)
                        .is_some_and(|body| expression_breaks_loop(file, body, label, nested))
                })
            })
    }) || class.init_order.iter().any(|step| {
        matches!(step, ClassInit::Block(body) if expression_breaks_loop(file, *body, label, nested))
    }) || class.secondary_ctors.iter().any(|constructor| {
        constructor
            .body
            .is_some_and(|body| expression_breaks_loop(file, body, label, nested))
    })
}

impl Checker<'_> {
    pub(super) fn stmt_while(
        &mut self,
        scope: &CheckerScope<'_>,
        cond: ExprId,
        body: ExprId,
        label: Option<String>,
    ) {
        let checked = self.check_loop_keeping_writes(scope, &[cond, body], |checker| {
            let ct = checker.expr(scope, cond);
            checker.expect_assignable(Ty::Boolean, ct, checker.span(cond), "while condition");
            // `while (x != null) …` — the condition holds on body entry, so narrow stable
            // bindings exactly like an `if` then-branch (kotlinc does the same).
            let (casts, declined) = checker.condition_narrowings(scope, cond, true);
            let compound = matches!(checker.file.expr(cond), Expr::Binary { op: BinOp::And, .. });
            {
                let body_scope = scope.child(ScopeKind::Block);
                let scope = &body_scope;
                checker.apply_narrowings(scope, &casts, &declined, compound);
                checker.apply_condition_exclusions(scope, cond, true);
                checker.check_loop_body(scope, body, &label);
            }
        });
        // The code after the loop runs only when the condition is false, on the value that
        // condition just read. A `var` the body assigned still has that fact: exiting
        // `while (e != null && e !is Header)` leaves `e` as `Header?`. The exit clear above
        // drops proofs the assignment invalidated, so this publication follows it.
        // A `break` that targets this loop leaves on the value the body had, so the condition
        // was not false: `while (x !is String) { break }` does not make `x` a `String`.
        // Kotlin/Native still answers `(x as? String)` with that value
        // (`WhileBreakPublishesFalseEdge`) and does not publish the fact, so `x.length` stays
        // unresolved there as it does on the JVM and on Kotlin/Wasm.
        let (casts, declined) = self.condition_narrowings(scope, cond, false);
        let published = self.publish_condition_exit(
            scope,
            cond,
            LoopConditionExit {
                narrowings: (&casts, &declined),
                left_by_break: body_breaks_this_loop(self.file, body, label.as_deref()),
                native_break_publishes: self.while_break_publishes_false_edge(),
            },
        );
        if !published {
            // The body may have replaced the value the condition read. The same exit clear that
            // drops a narrowing of a written root drops this unpublished fact.
            self.clear_loop_exit(scope, LoopParts::Independent(&[cond, body]), &checked);
        }
    }

    /// What the code after a loop may assume from the condition that ends it. A loop is left
    /// through its condition only when the condition is false, on the value it just read, so the
    /// false edge's narrowings hold afterwards (`while (e != null && e !is Header)` leaves `e` a
    /// `Header?`). A `break` leaves on whatever the body had, so nothing is published then:
    /// `while (x !is String) { break }` does not make `x` a `String`.
    ///
    /// Returns whether the false edge was published; a loop that was left by `break` leaves its
    /// exit clear to the caller.
    fn publish_condition_exit(
        &mut self,
        scope: &CheckerScope<'_>,
        cond: ExprId,
        exit: LoopConditionExit<'_>,
    ) -> bool {
        let (casts, declined) = exit.narrowings;
        if exit.left_by_break {
            // Kotlin/Native still answers `(x as? String)` with the value
            // (`WhileBreakPublishesFalseEdge`) and does not publish the fact, so `x.length` stays
            // unresolved there as it does on the JVM and on Kotlin/Wasm.
            if exit.native_break_publishes {
                for (path, ty) in casts {
                    scope.note_defect_cast(path.clone(), *ty);
                }
            }
            return false;
        }
        let compound = matches!(self.file.expr(cond), Expr::Binary { op: BinOp::Or, .. });
        self.apply_narrowings(scope, casts, declined, compound);
        self.apply_condition_exclusions(scope, cond, false);
        true
    }

    /// Record `x as T` / `x as? T` and return the target the expression has. A safe cast whose
    /// target is exactly the type `WhileBreakPublishesFalseEdge` would have proved trusts that
    /// fact and is not checked again.
    pub(super) fn record_runtime_cast(
        &mut self,
        scope: &CheckerScope<'_>,
        expr: ExprId,
        operand: ExprId,
        operand_ty: Ty,
        target: Ty,
        nullable: bool,
    ) -> Ty {
        let target = self.cast_target_with_operand_arguments(operand_ty, target);
        let trusts_smart_cast = self.trusts_while_break_cast(scope, operand, target, nullable);
        self.plan_runtime_cast(scope, expr, operand_ty, target, nullable, trusts_smart_cast);
        target
    }

    /// `as? T` after `while (x !is T) break` on Kotlin/Native. The scope is not narrowed, so the
    /// operand is still its declared type; the cast plan carries the unpublished fact. A value
    /// class keeps its unboxing check. The fact lives in the scope's flow, so a write, a join,
    /// a function boundary, and a capturing closure that can change the value drop it the way a
    /// narrowing does.
    fn trusts_while_break_cast(
        &self,
        scope: &CheckerScope<'_>,
        operand: ExprId,
        target: Ty,
        nullable: bool,
    ) -> bool {
        if !nullable {
            return false;
        }
        let target = target.non_null();
        if !target.is_reference() || target.is_ty_param() || self.ty_is_value_class(target) {
            return false;
        }
        let Some(path) = self.expr_access_path(operand) else {
            return false;
        };
        // The fact was recorded when the loop's value was stable. A capturing write that exists
        // by this read can change it in between, so the use rechecks stability the way a
        // smart-cast read does (`stable_path_ty`, including `closure_reassigned_before`).
        if self
            .stable_path_ty(scope, &path, self.span(operand))
            .is_none()
        {
            return false;
        }
        scope.defect_cast(&path).is_some_and(|proved| {
            proved.non_null().canonical_semantic() == target.canonical_semantic()
        })
    }

    /// Kotlin/Native's `WhileBreakPublishesFalseEdge`: `as?` after a `break` trusts the false
    /// edge until `-Xfix-kotlinc-defects` turns that defect off. The scope does not.
    fn while_break_publishes_false_edge(&self) -> bool {
        self.session
            .reference()
            .has(crate::kotlin_version::Quirk::WhileBreakPublishesFalseEdge)
            && self.libraries.while_break_publishes_false_edge()
    }

    pub(super) fn stmt_do_while(
        &mut self,
        scope: &CheckerScope<'_>,
        body: ExprId,
        cond: ExprId,
        label: Option<String>,
    ) {
        let parts = LoopParts::DoWhile {
            body,
            condition: cond,
        };
        let entry_reads = self.clear_narrowings_for_loop_parts(scope, parts, None);
        // Unlike a while body, a do-while block and its condition share one lexical scope:
        // `do { val x = ... } while (x)` is legal Kotlin. Keep that scope alive through
        // condition checking instead of rebuilding declarations from typed syntax.
        let mut exit_narrowings = None;
        let (_, writes) = self.try_body_written_bindings(|checker| {
            let do_scope = scope.child(ScopeKind::Block);
            let body_shape = checker.file.expr(body).clone();
            if let Some(label) = &label {
                checker.loop_labels.push(label.clone());
            }
            checker.loop_depth += 1;
            match body_shape {
                Expr::Block { stmts, trailing } => {
                    checker.discarded_exprs.insert(body);
                    checker
                        .expr_inner_block_in_scope(&do_scope, body, None, false, stmts, trailing);
                    checker.report_unbound_call_result_type_parameter(&do_scope, body);
                }
                _ => {
                    checker.expr_statement(&do_scope, body);
                }
            }
            let ct = checker.expr(&do_scope, cond);
            checker.expect_assignable(Ty::Boolean, ct, checker.span(cond), "do-while condition");
            // The loop is left only when the condition is false, on the value it just read, so
            // `do { p = next() } while (p == null)` leaves `p` non-null. Read it in the scope the
            // condition was checked in: a do-while body's declarations are visible to it.
            exit_narrowings = Some(checker.condition_narrowings(&do_scope, cond, false));
            checker.loop_depth -= 1;
            if label.is_some() {
                checker.loop_labels.pop();
            }
            Ty::Unit
        });
        self.clear_narrowings_for_loop_parts(
            scope,
            parts,
            Some(LoopExit {
                writes: &writes,
                entry_reads: &entry_reads,
            }),
        );
        if let Some((casts, declined)) = exit_narrowings {
            // A `break` in the body, or inside the condition itself, can leave before the
            // condition has finished reading its operands. Kotlin/Native's
            // `WhileBreakPublishesFalseEdge` reads that value as the condition's false edge for a
            // `do`/`while` as it does for a `while`.
            let breaks = body_breaks_this_loop(self.file, body, label.as_deref())
                || body_breaks_this_loop(self.file, cond, label.as_deref());
            self.publish_condition_exit(
                scope,
                cond,
                LoopConditionExit {
                    narrowings: (&casts, &declined),
                    left_by_break: breaks,
                    native_break_publishes: self.while_break_publishes_false_edge(),
                },
            );
        }
    }

    pub(super) fn check_loop_body(
        &mut self,
        scope: &CheckerScope<'_>,
        body: ExprId,
        label: &Option<String>,
    ) {
        if let Some(label) = label {
            self.loop_labels.push(label.clone());
        }
        self.loop_depth += 1;
        self.expr_statement(scope, body);
        self.loop_depth -= 1;
        if label.is_some() {
            self.loop_labels.pop();
        }
    }

    fn clear_narrowings_for_loop_parts(
        &mut self,
        scope: &CheckerScope<'_>,
        parts: LoopParts<'_>,
        exit: Option<LoopExit<'_>>,
    ) -> HashMap<u32, Ty> {
        let mut entry_reads = HashMap::default();
        let mut entry = HashMap::default();
        let mut shadowed = HashSet::default();
        scope.visit_bindings(Ns::Value, |name, binding| {
            if shadowed.insert(name.to_string()) {
                if let Some(local) = binding.value() {
                    entry_reads.insert(
                        local.flow_identity,
                        scope.local_narrowing(name).unwrap_or(local.ty),
                    );
                    entry.insert(
                        name.to_string(),
                        LoopEntryBinding {
                            flow_identity: local.flow_identity,
                            capture_identity: local.lexical_capture_identity,
                        },
                    );
                }
            }
        });
        let written = collect_loop_entry_writes(self.file, parts, &entry);
        for (name, binding) in entry {
            let definite = written.definite.contains(&binding.flow_identity);
            // Only a plain assignment ends the variable's own smart cast at the loop's entry and
            // exit; an operator write (`i++`, `s += x`) leaves it, as in kotlinc. Proofs about
            // members of the value it may replace are dropped either way.
            if definite || written.compound.contains(&binding.flow_identity) {
                scope.forget_paths_rooted_at(&PathRoot::Value(binding.flow_identity));
                if definite {
                    self.forget_implied_facts(scope, binding.flow_identity);
                    // Past the loop the variable holds its value from the entry or from one of the
                    // loop's writes, so it keeps a type every one of them proves (`kotlinc`
                    // reads `e` as `Any` after `while (c) { e = "x" }` when `e != null` held at
                    // the entry). Without a checked loop, nothing is known.
                    let proved = exit.as_ref().and_then(|exit| {
                        let local = self.lookup(scope, &name)?;
                        let identity = binding.capture_identity?;
                        self.loop_exit_read(
                            local.declared_ty,
                            *exit.entry_reads.get(&binding.flow_identity)?,
                            exit.writes,
                            identity,
                        )
                    });
                    self.record_local_read_fact(scope, &name, proved);
                } else if let Some(exit) = &exit {
                    // The write checked inside the body ended the entry's proof. A pre-tested
                    // loop reads past itself as it did at the entry, as kotlinc does. A
                    // `do`/`while` body has always run, so there the writes count too.
                    let entry_read = exit.entry_reads.get(&binding.flow_identity).copied();
                    let local = self.lookup(scope, &name);
                    let written_after_entry = binding.capture_identity.filter(|&identity| {
                        matches!(parts, LoopParts::DoWhile { .. }) && exit.writes.writes(identity)
                    });
                    let proved = match (written_after_entry, &local, entry_read) {
                        (Some(identity), Some(local), Some(entry_read)) => self.loop_exit_read(
                            local.declared_ty,
                            entry_read,
                            exit.writes,
                            identity,
                        ),
                        _ => entry_read,
                    };
                    let declared = local.map(|local| local.declared_ty);
                    let narrower = proved.filter(|&proved| Some(proved) != declared);
                    self.record_local_read_fact(scope, &name, narrower);
                }
            }
        }
        entry_reads
    }

    /// Account for back-edge writes on entry and clear any proof about those values at the exit.
    pub(super) fn check_loop_with_writes(
        &mut self,
        scope: &CheckerScope<'_>,
        expressions: &[ExprId],
        check: impl FnOnce(&mut Self),
    ) {
        self.check_loop_keeping_writes(scope, expressions, check);
    }

    /// [`Self::check_loop_with_writes`] that also hands back what the loop wrote, for a caller
    /// that clears the loop's exit again.
    fn check_loop_keeping_writes(
        &mut self,
        scope: &CheckerScope<'_>,
        expressions: &[ExprId],
        check: impl FnOnce(&mut Self),
    ) -> CheckedLoop {
        let parts = LoopParts::Independent(expressions);
        let entry_reads = self.clear_narrowings_for_loop_parts(scope, parts, None);
        let (_, writes) = self.try_body_written_bindings(|checker| {
            check(checker);
            Ty::Unit
        });
        let checked = CheckedLoop {
            writes,
            entry_reads,
        };
        self.clear_loop_exit(scope, parts, &checked);
        checked
    }

    /// Clear what a checked loop's writes invalidated at its exit, keeping the type every write and
    /// the entry still prove.
    fn clear_loop_exit(
        &mut self,
        scope: &CheckerScope<'_>,
        parts: LoopParts<'_>,
        checked: &CheckedLoop,
    ) {
        self.clear_narrowings_for_loop_parts(
            scope,
            parts,
            Some(LoopExit {
                writes: &checked.writes,
                entry_reads: &checked.entry_reads,
            }),
        );
    }
}
