//! Lexical name-use analysis for closure and local-declaration capture planning.

use crate::fx_hash::HashSet;

use super::capture_storage::ConstructorArgumentUses;
use super::scope::{DeclinedFlowNarrowing, NarrowPath, PathRoot};
use super::{Checker, CheckerScope, ExprLowering, LambdaCapture, ReceiverFnValueOrigin, Ty};
use crate::ast::{
    ClassDecl, ClassInit, CtorDelegation, Decl, DeclId, Expr, ExprId, File, FunBody, Stmt, StmtId,
};
use crate::diag::Span;

/// One closure-captured write and the execution in which its assignment runs.
///
/// A local function remains a distinct execution even when it contains no materialized lambda.
/// Keeping that declaration identity beside the lambda chain prevents the enclosing function and
/// the local function from being mistaken for the same execution during smart-cast stability
/// checks.
pub(super) struct ClosureWrite {
    name: String,
    local_function: Option<StmtId>,
    lambdas: Vec<ExprId>,
    /// Assigned value for an assignment; `None` for inc/dec.
    value: Option<ExprId>,
}

/// Collect captured writes and the lambda chain that controls when each write can execute.
pub(super) fn collect_closure_reassigned(
    file: &File,
    expression: ExprId,
    out: &mut Vec<ClosureWrite>,
) {
    // The child walk takes two closures at once, so the accumulators go through `RefCell`s; the
    // lambda stack keeps its push/pop discipline because every borrow ends inside the recursive
    // call that took it.
    let writes = std::cell::RefCell::new(std::mem::take(out));
    let lambdas = std::cell::RefCell::new(Vec::new());
    let local_functions = std::cell::RefCell::new(Vec::new());

    fn visit_expression(
        file: &File,
        expression: ExprId,
        lambdas: &std::cell::RefCell<Vec<ExprId>>,
        local_functions: &std::cell::RefCell<Vec<StmtId>>,
        writes: &std::cell::RefCell<Vec<ClosureWrite>>,
    ) {
        let is_lambda = matches!(file.expr(expression), Expr::Lambda { .. });
        if is_lambda {
            lambdas.borrow_mut().push(expression);
        }
        if !lambdas.borrow().is_empty() || !local_functions.borrow().is_empty() {
            if let Expr::IncDec { target, .. } = file.expr(expression) {
                if let Expr::Name(name) = file.expr(*target) {
                    writes.borrow_mut().push(ClosureWrite {
                        name: name.clone(),
                        local_function: local_functions.borrow().last().copied(),
                        lambdas: lambdas.borrow().clone(),
                        value: None,
                    });
                }
            }
        }
        file.any_child_expr(
            expression,
            &mut |child| {
                visit_expression(file, child, lambdas, local_functions, writes);
                false
            },
            &mut |statement| {
                visit_statement(file, statement, lambdas, local_functions, writes);
                false
            },
        );
        if is_lambda {
            lambdas.borrow_mut().pop();
        }
    }

    fn visit_statement(
        file: &File,
        statement: StmtId,
        lambdas: &std::cell::RefCell<Vec<ExprId>>,
        local_functions: &std::cell::RefCell<Vec<StmtId>>,
        writes: &std::cell::RefCell<Vec<ClosureWrite>>,
    ) {
        match file.stmt(statement) {
            Stmt::LocalFun(function) => {
                local_functions.borrow_mut().push(statement);
                for default in function
                    .params
                    .iter()
                    .filter_map(|parameter| parameter.default)
                {
                    visit_expression(file, default, lambdas, local_functions, writes);
                }
                if let FunBody::Expr(body) | FunBody::Block(body) = &function.body {
                    visit_expression(file, *body, lambdas, local_functions, writes);
                }
                local_functions.borrow_mut().pop();
                return;
            }
            Stmt::Assign { name, value }
                if !lambdas.borrow().is_empty() || !local_functions.borrow().is_empty() =>
            {
                writes.borrow_mut().push(ClosureWrite {
                    name: name.clone(),
                    local_function: local_functions.borrow().last().copied(),
                    lambdas: lambdas.borrow().clone(),
                    value: Some(*value),
                });
            }
            Stmt::IncDec { name, .. }
                if !lambdas.borrow().is_empty() || !local_functions.borrow().is_empty() =>
            {
                writes.borrow_mut().push(ClosureWrite {
                    name: name.clone(),
                    local_function: local_functions.borrow().last().copied(),
                    lambdas: lambdas.borrow().clone(),
                    value: None,
                });
            }
            _ => {}
        }
        file.any_child_stmt(statement, &mut |child| {
            visit_expression(file, child, lambdas, local_functions, writes);
            false
        });
    }

    visit_expression(file, expression, &lambdas, &local_functions, &writes);
    *out = writes.into_inner();
}

impl<'a> Checker<'a> {
    /// Whether a captured write that exists by `site` can mutate `name` outside the execution
    /// currently being checked. Writes in the same local-function/materialized-lambda execution
    /// are ordinary straight-line writes: the assignment itself replaces the flow fact, and a
    /// later read may use that exact assigned type. A sibling or nested escaping callable can run
    /// between proof and use and therefore still makes the variable unstable. Inline-spliced
    /// lambdas do not add an execution boundary on either side of the comparison.
    pub(super) fn closure_reassigned_before(&self, name: &str, site: Span) -> bool {
        self.fn_closure_reassigned.iter().any(|write| {
            self.capturing_closure_write_exists_before(write, name, site)
                && !self.same_materialized_execution(write)
        })
    }

    /// Whether a materialized capturing closure containing a write exists by `site`, irrespective
    /// of which closure body the checker is currently visiting. This is the enclosing scope's
    /// invalidation question; [`Self::closure_reassigned_before`] is the current-execution stability
    /// question.
    pub(super) fn capturing_closure_reassigned_before(&self, name: &str, site: Span) -> bool {
        self.fn_closure_reassigned
            .iter()
            .any(|write| self.capturing_closure_write_exists_before(write, name, site))
    }

    fn capturing_closure_write_exists_before(
        &self,
        write: &ClosureWrite,
        name: &str,
        site: Span,
    ) -> bool {
        write.name == name
            && match write.local_function {
                Some(function) => self.file.stmt_spans[function.0 as usize].lo <= site.lo,
                None => write.lambdas.iter().any(|&lambda| {
                    self.span(lambda).lo <= site.lo && !self.lambda_is_inline_spliced(lambda)
                }),
            }
    }

    fn same_materialized_execution(&self, write: &ClosureWrite) -> bool {
        write.local_function == self.local_function_execution
            && write
                .lambdas
                .iter()
                .copied()
                .filter(|&lambda| !self.lambda_is_inline_spliced(lambda))
                .eq(self
                    .lambda_returns
                    .active_chain()
                    .iter()
                    .copied()
                    .filter(|&lambda| !self.lambda_is_inline_spliced(lambda)))
    }

    /// kotlinc's concurrent-assignment rule: a smart cast of `name` to `target` stays stable at
    /// `site` when every closure write that can interleave with it stores a value already of type
    /// `target`, so no such write can break the proof. A write whose value has no checked type
    /// yet, and an increment or decrement, keep the variable unstable.
    pub(super) fn closure_writes_conform(&self, name: &str, site: Span, target: Ty) -> bool {
        let context = crate::assignable::TyCtx::new();
        self.fn_closure_reassigned
            .iter()
            .filter(|write| {
                self.capturing_closure_write_exists_before(write, name, site)
                    && !self.same_materialized_execution(write)
            })
            .all(|write| {
                write.value.is_some_and(|value| {
                    let written = self.expr_types[value.0 as usize];
                    written != Ty::Error
                        && crate::assignable::is_subtype(&context, self, written, target)
                })
            })
    }

    /// The checker's recorded capture decision for a lambda expression (set when the enclosing
    /// call is checked against an inline callee).
    pub(super) fn lambda_is_inline_spliced(&self, expression: ExprId) -> bool {
        matches!(
            self.expr_lowers.get(&expression),
            Some(ExprLowering::Lambda(info)) if info.capture == LambdaCapture::InlineSplice
        )
    }

    /// Whether an assignment inside a capturing closure, storing a value of type `value`,
    /// invalidates the enclosing scope's proof `proven` for `name`: it does once the closure
    /// exists, unless the stored value is already a `proven`.
    pub(super) fn closure_assignment_breaks_proof(
        &self,
        name: &str,
        site: Span,
        value: Ty,
        proven: Ty,
    ) -> bool {
        let context = crate::assignable::TyCtx::new();
        self.capturing_closure_reassigned_before(name, site)
            && (value == Ty::Error || !crate::assignable::is_subtype(&context, self, value, proven))
    }

    /// The one stability failure kotlinc reports as SMARTCAST_IMPOSSIBLE: the path's root is a
    /// local `var` a capturing closure mutates. Returns the variable's name and its DECLARED type
    /// (the proof's starting point) so the declined cast can be recorded next to the narrowings
    /// and named at the use that needed it.
    pub(super) fn closure_mutated_decline(
        &self,
        scope: &CheckerScope<'_>,
        path: &NarrowPath,
        site: Span,
    ) -> Option<(String, Ty)> {
        let (PathRoot::Value(identity), true) = (&path.root, path.segments.is_empty()) else {
            return None;
        };
        let (name, local) = self.visible_flow_value(scope, *identity)?;
        if local.is_var
            && matches!(local.origin, ReceiverFnValueOrigin::Local)
            && self.closure_reassigned_before(&name, site)
        {
            Some((name, local.write_ty.unwrap_or(local.ty)))
        } else {
            None
        }
    }

    /// The stability gate for an `is T` proof, shared by the condition and contract shapes: a
    /// stable path narrows; a path declined only because a capturing closure mutates its root
    /// records the cast (with its target) so the use that needed it reports kotlinc's
    /// SMARTCAST_IMPOSSIBLE.
    pub(super) fn is_proof_stable_or_decline(
        &self,
        scope: &CheckerScope<'_>,
        path: &NarrowPath,
        target: Ty,
        declined: &mut Vec<DeclinedFlowNarrowing>,
        site: Span,
    ) -> bool {
        if self.stable_path_ty(scope, path, site).is_some() {
            return true;
        }
        if let Some((name, _)) = self.closure_mutated_decline(scope, path, site) {
            if self.closure_writes_conform(&name, site, target) {
                return true;
            }
            declined.push(DeclinedFlowNarrowing::CapturedLocal { name, target });
        }
        false
    }

    /// The NULL branch of a null check: the operand is proven null, so a stable nullable path
    /// narrows to `Nothing?` (kotlinc's exact receiver wording there). A root-only local made
    /// unstable only by closure writes still narrows when every such write stores null — the
    /// proven null joined with the writes kotlinc can interleave stays `Nothing?`. A SAFE-CALL
    /// chain proves nothing here: a null result means SOME link failed, not which one. A stable
    /// value also proves what its recorded implications say about a null value.
    pub(super) fn null_branch_narrowings(
        &self,
        scope: &CheckerScope<'_>,
        operand: ExprId,
        out: &mut Vec<(NarrowPath, Ty)>,
        declined: &mut Vec<DeclinedFlowNarrowing>,
    ) {
        if matches!(self.file.expr(operand), Expr::SafeCall { .. }) {
            return;
        }
        let Some(path) = self.expr_access_path(operand) else {
            // A call's null result proves its contract's `returns(null) implies …`.
            self.contract_result_narrowings(
                scope,
                operand,
                crate::contracts::ReturnsValue::Null,
                out,
                declined,
            );
            return;
        };
        let site = self.span(operand);
        self.implied_null_narrowings(scope, &path, out, declined, site);
        if matches!(self.stable_path_ty(scope, &path, site), Some(ty) if ty.is_nullable()) {
            out.push((path, Ty::nullable(Ty::Nothing)));
            return;
        }
        if let Some((name, _)) = self
            .closure_mutated_decline(scope, &path, site)
            .filter(|(_, ty)| ty.is_nullable())
        {
            let proven = Ty::nullable(Ty::Nothing);
            if self.closure_writes_conform(&name, site, proven) {
                out.push((path, proven));
            }
        }
    }
}

/// Hoisted statement-position local classes lexically contained by an expression subtree.
///
/// Class member bodies deliberately are not traversed here: capture discovery has already folded
/// every value needed by a nested/member body into the containing class's exact capture list. The
/// enclosing callable only needs to carry those constructor inputs to the class declaration site.
pub(super) fn local_class_declarations(file: &File, expression: ExprId) -> Vec<DeclId> {
    fn visit_expression(file: &File, expression: ExprId, classes: &mut Vec<DeclId>) {
        let mut expressions = Vec::new();
        let mut statements = Vec::new();
        file.any_child_expr(
            expression,
            &mut |child| {
                expressions.push(child);
                false
            },
            &mut |statement| {
                statements.push(statement);
                false
            },
        );
        for child in expressions {
            visit_expression(file, child, classes);
        }
        for statement in statements {
            visit_statement(file, statement, classes);
        }
    }

    fn visit_statement(file: &File, statement: StmtId, classes: &mut Vec<DeclId>) {
        if matches!(file.stmt(statement), Stmt::LocalClass(_)) {
            if let Some(&declaration) = file.local_class_decls.get(&statement) {
                classes.push(declaration);
            }
            return;
        }
        file.any_child_stmt(statement, &mut |child| {
            visit_expression(file, child, classes);
            false
        });
    }

    let mut classes = Vec::new();
    visit_expression(file, expression, &mut classes);
    classes
}

/// Every name from `outer` read by the expression subtree, in stable spelling order. A name read
/// of a reference bound to one of the `dropped` names does not read it.
pub(super) fn used_names(
    file: &File,
    expression: ExprId,
    outer: &HashSet<String>,
    dropped: &HashSet<String>,
) -> Vec<String> {
    let mut names = outer.iter().collect::<Vec<_>>();
    names.sort();
    names
        .into_iter()
        .filter(|name| {
            let one = std::iter::once((*name).clone()).collect();
            local_fun_body_uses_any(file, expression, &one, dropped.contains(*name))
        })
        .cloned()
        .collect()
}

/// Every name from `outer` the members and constructors of `class` read, in stable spelling
/// order. A parameter or local of the class's own hides the enclosing value of that spelling.
pub(super) fn class_used_names(
    file: &File,
    class: &ClassDecl,
    outer: &HashSet<String>,
    dropped: &HashSet<String>,
) -> Vec<String> {
    let mut names = outer.iter().collect::<Vec<_>>();
    names.sort();
    names
        .into_iter()
        .filter(|name| {
            lexical_uses_any(
                file,
                CaptureUseRoot::Class {
                    class,
                    base_arguments: &class.base_args,
                },
                &std::iter::once((*name).clone()).collect(),
                false,
                None,
                dropped.contains(*name),
            )
        })
        .cloned()
        .collect()
}

/// Whether a property initializer or delegate reads an enclosing value with the property's own
/// spelling. Kotlin keeps the declaration being initialized out of that value lookup: in
/// `fun f(x: Int) = object { val x: Int = x }`, the right-hand `x` is the lexical parameter.
/// A function local stays visible through a same-named accessor too; capture selection keeps
/// that local beside the member. `this.x` is the property.
pub(super) fn own_property_initializer_uses_outer_name(
    file: &File,
    declaration: DeclId,
    name: &str,
) -> bool {
    let Decl::Class(class) = file.decl(declaration) else {
        return false;
    };
    class.body_props.iter().any(|property| {
        property.name == name
            && property
                .init
                .into_iter()
                .chain(property.delegate)
                .any(|expression| file.expr_uses_name_deep(expression, name))
    })
}

/// Whether an expression subtree references any active enclosing value.
///
/// The active set is narrowed at each lexical declaration. Nested local functions are traversed:
/// their direct capture must also be carried transitively by every enclosing callable body.
pub(super) fn local_fun_body_uses_any(
    file: &File,
    expression: ExprId,
    outer: &HashSet<String>,
    drops_name_reads: bool,
) -> bool {
    lexical_uses_any(
        file,
        CaptureUseRoot::Expression(expression),
        outer,
        false,
        None,
        drops_name_reads,
    )
}

/// Read an anonymous body's lexical roots without losing callable parameter scopes. The caller
/// supplies only superclass argument expressions that remain in the anonymous constructor.
pub(super) fn anonymous_class_uses_name(
    file: &File,
    class: &ClassDecl,
    base_arguments: &[ExprId],
    name: &str,
    extension_calls: bool,
    lambda_uses: ConstructorArgumentUses<'_>,
    drops_name_reads: bool,
) -> bool {
    let outer = std::iter::once(name.to_owned()).collect();
    lexical_uses_any(
        file,
        CaptureUseRoot::Class {
            class,
            base_arguments,
        },
        &outer,
        extension_calls,
        Some(lambda_uses),
        drops_name_reads,
    )
}

enum CaptureUseRoot<'a> {
    Expression(ExprId),
    Class {
        class: &'a ClassDecl,
        base_arguments: &'a [ExprId],
    },
}

#[derive(Clone)]
struct ActiveCaptureUses<'a> {
    names: HashSet<String>,
    extension_calls: bool,
    lambda_uses: Option<ConstructorArgumentUses<'a>>,
    /// A name read of a bound reference does not read the value it binds.
    drops_name_reads: bool,
}

fn lexical_uses_any(
    file: &File,
    root: CaptureUseRoot<'_>,
    outer: &HashSet<String>,
    extension_calls: bool,
    lambda_uses: Option<ConstructorArgumentUses<'_>>,
    drops_name_reads: bool,
) -> bool {
    fn class_uses(
        file: &File,
        class: &ClassDecl,
        active: &ActiveCaptureUses<'_>,
        base_arguments: &[ExprId],
    ) -> bool {
        // A name this class introduces hides an enclosing value only when the enclosing scope
        // does not already have that value. A function local keeps its spelling through a
        // same-named property (`fun f(x: Int) { class C { val x = 2; fun g() = x } }`). Nested
        // local declarations are still traversed below, so a value used only by a local function
        // inside a nested local class is carried through every enclosing capture boundary.
        let mut class_active = active.clone();
        for name in class
            .props
            .iter()
            .map(|property| &property.name)
            .chain(class.body_props.iter().map(|property| &property.name))
            .chain(class.methods.iter().map(|method| &method.name))
        {
            if !active.names.contains(name.as_str()) {
                class_active.names.remove(name);
            }
        }
        // Constructor parameters enter scope only after their own defaults. An outer `x` is still
        // the binding in `class C(x: T = run { use(x) })`, while a later parameter default and the
        // completed class header see the newly declared constructor parameter.
        let mut constructor_active = active.clone();
        for parameter in &class.context_params {
            constructor_active.names.remove(&parameter.name);
        }
        for parameter in &class.props {
            if parameter
                .default
                .is_some_and(|default| expression_uses(file, default, &constructor_active))
            {
                return true;
            }
            constructor_active.names.remove(&parameter.name);
        }
        if base_arguments
            .iter()
            .copied()
            .any(|expression| expression_uses(file, expression, &constructor_active))
        {
            return true;
        }
        // Initializers and `init` blocks also see every primary-constructor parameter, whether or
        // not it declares a property.
        let mut initialization_active = class_active.clone();
        for parameter in class.context_params.iter() {
            initialization_active.names.remove(&parameter.name);
        }
        for parameter in &class.props {
            initialization_active.names.remove(&parameter.name);
        }
        for step in &class.init_order {
            if let ClassInit::Block(body) = step {
                if expression_uses(file, *body, &initialization_active) {
                    return true;
                }
            }
        }
        for property in &class.body_props {
            let mut initializer_active = initialization_active.clone();
            if active.names.contains(&property.name)
                && !class
                    .props
                    .iter()
                    .any(|parameter| parameter.name == property.name)
            {
                initializer_active.names.insert(property.name.clone());
            }
            if property
                .init
                .into_iter()
                .chain(property.delegate)
                .any(|expression| expression_uses(file, expression, &initializer_active))
            {
                return true;
            }
            // An accessor's body sees the property's context values, and a setter's also its
            // parameter, so none of those names reads an enclosing value.
            let mut accessor_active = class_active.clone();
            for parameter in &property.context_params {
                if parameter.name != "_" {
                    accessor_active.names.remove(&parameter.name);
                }
            }
            if let Some(FunBody::Expr(body) | FunBody::Block(body)) = &property.getter {
                if expression_uses(file, *body, &accessor_active) {
                    return true;
                }
            }
            let Some(setter) = &property.setter else {
                continue;
            };
            if let Some(FunBody::Expr(body) | FunBody::Block(body)) = &setter.body {
                accessor_active
                    .names
                    .remove(&crate::ast::setter_param_or_value(setter.param.as_ref()));
                if expression_uses(file, *body, &accessor_active) {
                    return true;
                }
            }
        }
        for method in &class.methods {
            let mut method_active = class_active.clone();
            for parameter in &method.params {
                if parameter
                    .default
                    .is_some_and(|default| expression_uses(file, default, &method_active))
                {
                    return true;
                }
                method_active.names.remove(&parameter.name);
            }
            if let FunBody::Expr(body) | FunBody::Block(body) = method.body {
                if expression_uses(file, body, &method_active) {
                    return true;
                }
            }
        }
        for constructor in &class.secondary_ctors {
            let mut constructor_active = class_active.clone();
            for parameter in &constructor.params {
                if parameter
                    .default
                    .is_some_and(|default| expression_uses(file, default, &constructor_active))
                {
                    return true;
                }
                constructor_active.names.remove(&parameter.name);
            }
            let arguments = match &constructor.delegation {
                CtorDelegation::None => &[][..],
                CtorDelegation::This(call) | CtorDelegation::Super(call) => call.args.as_slice(),
            };
            if constructor
                .body
                .into_iter()
                .chain(arguments.iter().copied())
                .any(|expression| expression_uses(file, expression, &constructor_active))
            {
                return true;
            }
        }
        false
    }

    fn expression_uses(file: &File, expression: ExprId, active: &ActiveCaptureUses<'_>) -> bool {
        match file.expr(expression) {
            Expr::Member { receiver, name }
                if active.drops_name_reads
                    && name == "name"
                    && super::name_read_receivers::plain_read_value(file, *receiver).is_some() =>
            {
                false
            }
            Expr::Name(name) => active.names.contains(name),
            Expr::SafeCall { name, .. }
                if active.extension_calls && active.names.contains(name) =>
            {
                true
            }
            Expr::Call { callee, .. }
                if active.extension_calls
                    && matches!(file.expr(*callee), Expr::Member { name, .. } if active.names.contains(name)) =>
            {
                true
            }
            Expr::Block { stmts, trailing } => {
                let mut active = active.clone();
                for &statement in stmts {
                    if statement_uses(file, statement, &mut active) {
                        return true;
                    }
                }
                trailing.is_some_and(|trailing| expression_uses(file, trailing, &active))
            }
            Expr::Lambda { params, body } => {
                let mut active = active.clone();
                for parameter in params {
                    active.names.remove(parameter);
                }
                if params.is_empty()
                    && active
                        .lambda_uses
                        .is_none_or(|uses| uses.binds_implicit_lambda_parameter(file, expression))
                {
                    active.names.remove("it");
                }
                expression_uses(file, *body, &active)
            }
            Expr::Try {
                body,
                catches,
                finally,
            } => {
                if expression_uses(file, *body, active) {
                    return true;
                }
                for catch in catches {
                    let mut catch_active = active.clone();
                    catch_active.names.remove(&catch.name);
                    if expression_uses(file, catch.body, &catch_active) {
                        return true;
                    }
                }
                finally.is_some_and(|finally| expression_uses(file, finally, active))
            }
            _ => file.any_child_expr(
                expression,
                &mut |child| expression_uses(file, child, active),
                &mut |statement| {
                    let mut active = active.clone();
                    statement_uses(file, statement, &mut active)
                },
            ),
        }
    }

    fn statement_uses(file: &File, statement: StmtId, active: &mut ActiveCaptureUses<'_>) -> bool {
        match file.stmt(statement) {
            Stmt::IncDec { name, .. } => active.names.contains(name),
            // Assignment targets are statement spellings rather than `Expr::Name` children.
            Stmt::Assign { name, value } => {
                active.names.contains(name) || expression_uses(file, *value, active)
            }
            Stmt::Local { name, init, .. } => {
                let used = expression_uses(file, *init, active);
                active.names.remove(name);
                used
            }
            Stmt::LocalDelegate { name, delegate, .. } => {
                let used = expression_uses(file, *delegate, active);
                active.names.remove(name);
                used
            }
            Stmt::Destructure { entries, init } => {
                let used = expression_uses(file, *init, active);
                for entry in entries.iter().filter(|entry| !entry.ignored) {
                    active.names.remove(&entry.name);
                }
                used
            }
            Stmt::For {
                name, range, body, ..
            } => {
                if expression_uses(file, range.start, active)
                    || expression_uses(file, range.end, active)
                {
                    return true;
                }
                let mut body_active = active.clone();
                body_active.names.remove(name);
                expression_uses(file, *body, &body_active)
            }
            Stmt::ForEach {
                name,
                iterable,
                body,
                ..
            } => {
                if expression_uses(file, *iterable, active) {
                    return true;
                }
                let mut body_active = active.clone();
                body_active.names.remove(name);
                expression_uses(file, *body, &body_active)
            }
            Stmt::LocalFun(function) => {
                // Defaults see only preceding parameters.
                let mut defaults_active = active.clone();
                for parameter in &function.params {
                    if parameter
                        .default
                        .is_some_and(|default| expression_uses(file, default, &defaults_active))
                    {
                        return true;
                    }
                    defaults_active.names.remove(&parameter.name);
                }

                let mut body_active = active.clone();
                body_active.names.remove(&function.name);
                for parameter in &function.params {
                    body_active.names.remove(&parameter.name);
                }
                match function.body {
                    FunBody::Expr(body) | FunBody::Block(body) => {
                        expression_uses(file, body, &body_active)
                    }
                    FunBody::None => false,
                }
            }
            Stmt::LocalClass(class) => class_uses(file, class, active, &class.base_args),
            _ => file.any_child_stmt(statement, &mut |child| expression_uses(file, child, active)),
        }
    }

    let active = ActiveCaptureUses {
        names: outer.clone(),
        extension_calls,
        lambda_uses,
        drops_name_reads,
    };
    match root {
        CaptureUseRoot::Expression(expression) => expression_uses(file, expression, &active),
        CaptureUseRoot::Class {
            class,
            base_arguments,
        } => class_uses(file, class, &active, base_arguments),
    }
}

#[cfg(test)]
mod tests;
