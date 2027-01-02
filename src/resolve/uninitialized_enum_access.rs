//! Enum entries and an enum's companion object read before they are initialized.
//!
//! An enum class initializes its entries one after another, so code that runs while an entry is
//! being constructed can reach an entry or the companion object that does not exist yet. kotlinc
//! reports two diagnostics for it:
//! - `UNINITIALIZED_ENUM_ENTRY` on a reference to an entry of the enum that runs while that entry
//!   is not initialized: from an entry's arguments and body, an entry at or after the one under
//!   construction; from the enum class's own instance initialization and constructors, any entry;
//! - `UNINITIALIZED_ENUM_COMPANION` on a use of the enum's companion object (written as the enum's
//!   or the companion's name, or implied by a companion member or extension) from the entries'
//!   arguments and bodies and the enum class's own property initializers and `init` blocks.
//!   Constructors are not part of that init section, so a companion use there is not reported.
//!   As in `FirEnumCompanionInEnumConstructorCallChecker`, a use is a call, property read or
//!   operator applied to the companion object. Naming it as a value or before `::`, calling a
//!   static member or a property's value through it, and assigning a property are not reported.
//!
//! The code that runs during initialization is the code evaluated in place: expressions, the bodies
//! of anonymous objects (their property initializers and `init` blocks) and lambdas whose callee
//! declares `callsInPlace` for them. A function, getter or local class body runs later, and a lambda
//! that is not called in place may run later, so none of them is part of it.

use std::collections::BTreeSet;

use super::expression_qualifiers::QualifierBinding;
use super::{
    Checker, CheckerScope, ExprLowering, ImplicitPropertyWriteTarget, ResolvedCall, StmtLowering,
};
use crate::ast::{
    BinOp, ClassDecl, ClassInit, CtorDelegation, Decl, DeclId, Expr, ExprId, PropDecl, Stmt, StmtId,
};
use crate::contracts::Effect;
use crate::diag::Span;
use crate::types::TypeName;

/// Where in the enum class the walked code runs, which decides what is not initialized yet.
#[derive(Clone, Copy)]
enum InitContext {
    /// An argument of entry `index`, run before that entry exists.
    EntryArguments(usize),
    /// The property initializers and `init` blocks of entry `index`'s body.
    EntryBody(usize),
    /// The enum class's own property initializers and `init` blocks, run for every entry.
    Instance,
    /// A secondary constructor's delegation call and body, run for every entry.
    Constructor,
}

impl InitContext {
    fn leaves_entry_uninitialized(self, ordinal: usize) -> bool {
        match self {
            Self::EntryArguments(entry) | Self::EntryBody(entry) => ordinal >= entry,
            Self::Instance | Self::Constructor => true,
        }
    }

    fn is_init_section(self) -> bool {
        !matches!(self, Self::Constructor)
    }
}

enum Access {
    Entry(String),
    Companion,
}

struct Found {
    span: Span,
    access: Access,
}

/// Whether `op` applies no function to its left operand: kotlinc reports no companion read there.
fn compares_identity_or_joins(op: BinOp) -> bool {
    matches!(
        op,
        BinOp::Eq | BinOp::Ne | BinOp::RefEq | BinOp::RefNe | BinOp::And | BinOp::Or
    )
}

struct Walk<'c, 'a> {
    checker: &'c Checker<'a>,
    enum_class: TypeName,
    companion: Option<TypeName>,
    context: InitContext,
    /// Whether the companion object is read through the code being walked. A local class's
    /// initializers belong to the init section for entries only: it is built where it is
    /// instantiated, not where it is declared.
    companion_in_section: bool,
    /// Callees whose call has already decided what they read.
    callees: crate::fx_hash::HashSet<ExprId>,
    found: Vec<Found>,
    seen: BTreeSet<(u32, u32)>,
}

impl Checker<'_> {
    /// Check the entry constructor calls of enum `class`, then report the entries and the companion
    /// object that the initialization code `class` declares reads before they exist. `class` is an
    /// enum class or an entry's body; a body is a class of its own, so its initializers are walked
    /// where they are checked.
    pub(super) fn check_enum_entry_initialization(
        &mut self,
        scope: &CheckerScope<'_>,
        class: &ClassDecl,
        declaration: DeclId,
        owner: Option<TypeName>,
        default_owned_class: bool,
    ) {
        self.check_enum_entry_constructors(scope, class, declaration, owner, default_owned_class);
        self.check_uninitialized_enum_accesses(class, declaration, owner);
    }

    fn check_uninitialized_enum_accesses(
        &mut self,
        class: &ClassDecl,
        declaration: DeclId,
        owner: Option<TypeName>,
    ) {
        // A fragment that released its neighbours' syntax keeps no bodies to walk, and an
        // inference-only pass checks no initialization code.
        if self.fragment.has_released_syntax() || self.inference_only {
            return;
        }
        let Some(owner) = owner else {
            return;
        };
        let file = self.file;
        let entry_body = if class.is_enum() {
            None
        } else if file.enum_entry_classes.contains(&declaration) {
            Some(file.enum_entry_of_body(declaration))
        } else {
            return;
        };
        let (enum_name, owner) = match entry_body {
            Some((enum_class, _)) => (
                &enum_class.name,
                owner
                    .nested_owner()
                    .expect("an entry's body is nested in its enum"),
            ),
            None => (&class.name, owner),
        };
        let companion = self
            .resolver()
            .classifier(owner)
            .and_then(|classifier| classifier.companion_object.as_ref().map(|found| found.1));
        let mut walk = Walk {
            checker: self,
            enum_class: owner,
            companion,
            context: InitContext::Instance,
            companion_in_section: true,
            callees: Default::default(),
            found: Vec::new(),
            seen: BTreeSet::new(),
        };
        if let Some((_, index)) = entry_body {
            walk.context = InitContext::EntryBody(index);
            walk.initializers(&class.init_order, &class.body_props);
        } else {
            walk.enum_class_initialization(class);
        }
        let mut found = walk.found;
        found.sort_by_key(|found| found.span.lo);
        for Found { span, access } in found {
            match access {
                Access::Entry(name) => self.diags.error_named(
                    span,
                    crate::diag::names::UNINITIALIZED_ENUM_ENTRY,
                    format!("Enum entry '{name}' is uninitialized here."),
                ),
                Access::Companion => self.diags.error_named(
                    span,
                    crate::diag::names::UNINITIALIZED_ENUM_COMPANION,
                    format!(
                        "Companion object of enum class '{}' is uninitialized here.",
                        enum_name
                    ),
                ),
            }
        }
    }
}

impl Walk<'_, '_> {
    /// The entries' arguments, then the code the enum class runs for every entry.
    fn enum_class_initialization(&mut self, class: &ClassDecl) {
        for (index, entry) in class.enum_entries.iter().enumerate() {
            self.context = InitContext::EntryArguments(index);
            for &argument in &entry.args {
                self.expression(argument);
            }
        }
        self.context = InitContext::Instance;
        self.initializers(&class.init_order, &class.body_props);
        self.context = InitContext::Constructor;
        for constructor in &class.secondary_ctors {
            if let CtorDelegation::This(call) | CtorDelegation::Super(call) =
                &constructor.delegation
            {
                for &argument in &call.args {
                    self.expression(argument);
                }
            }
            if let Some(body) = constructor.body {
                self.expression(body);
            }
        }
    }

    fn initializers(&mut self, order: &[ClassInit], properties: &[PropDecl]) {
        for step in order {
            match step {
                ClassInit::PropInit(index) => {
                    if let Some(property) = properties.get(*index) {
                        for expression in property.init.into_iter().chain(property.delegate) {
                            self.expression(expression);
                        }
                    }
                }
                ClassInit::Block(block) => self.expression(*block),
            }
        }
    }

    fn expression(&mut self, expression: ExprId) {
        let file = self.checker.file;
        // A lambda is entered only from the call that runs it in place.
        if matches!(file.expr(expression), Expr::Lambda { .. }) {
            return;
        }
        self.inspect(expression);
        if let Some(&object) = file.anonymous_object_classes.get(&expression) {
            if let Decl::Class(class) = file.decl(object) {
                // kotlinc reports an enum entry read in the super-constructor arguments and
                // delegates but not the companion object there.
                let section = std::mem::replace(&mut self.companion_in_section, false);
                for &argument in &class.base_args {
                    self.expression(argument);
                }
                for delegation in &class.interface_delegations {
                    self.expression(delegation.value);
                }
                self.companion_in_section = section;
                self.initializers(&class.init_order, &class.body_props);
            }
        }
        let mut children = Vec::new();
        let mut statements = Vec::new();
        file.any_child_expr(
            expression,
            &mut |child| {
                children.push(child);
                false
            },
            &mut |statement| {
                statements.push(statement);
                false
            },
        );
        for child in children {
            if let Expr::Lambda { body, .. } = file.expr(child) {
                if self.runs_in_place(expression, child) {
                    self.expression(*body);
                }
            } else {
                self.expression(child);
            }
        }
        for statement in statements {
            self.statement(statement);
        }
    }

    fn statement(&mut self, statement: StmtId) {
        let file = self.checker.file;

        match file.stmt(statement) {
            Stmt::LocalFun(_) => return,
            Stmt::LocalClass(class) => {
                let section = std::mem::replace(&mut self.companion_in_section, false);
                self.initializers(&class.init_order, &class.body_props);
                self.companion_in_section = section;
                return;
            }
            _ => {}
        }
        match file.stmt(statement) {
            Stmt::AssignIndex { array, .. } => self.receiver(*array),
            Stmt::CompoundAssign { target, .. } => self.receiver(*target),
            Stmt::ForEach { iterable, .. } => self.receiver(*iterable),
            // `name++` reads the property it writes without an expression for the read.
            Stmt::IncDec { .. } => self.implicit_increment(statement),
            _ => {}
        }
        let mut children = Vec::new();
        file.any_child_stmt(statement, &mut |child| {
            children.push(child);
            false
        });
        for child in children {
            self.expression(child);
        }
    }

    /// Whether `call` runs its lambda argument `lambda` where it is written: the callee's contract
    /// declares `callsInPlace` for it.
    fn runs_in_place(&self, call: ExprId, lambda: ExprId) -> bool {
        self.checker
            .contract_for_call(call)
            .is_some_and(|contract| {
                contract.effects.iter().any(|effect| {
                    matches!(effect, Effect::CallsInPlace { param, .. }
                        if self.checker.contract_arg_expr(call, *param) == Some(lambda))
                })
            })
    }

    fn inspect(&mut self, expression: ExprId) {
        let checker = self.checker;
        if let Some(entry) = checker.resolved_enum_entries.get(&expression) {
            if entry.classifier == self.enum_class
                && self
                    .context
                    .leaves_entry_uninitialized(entry.ordinal as usize)
            {
                self.record(
                    self.access_span(expression),
                    Access::Entry(entry.name.clone()),
                );
            }
        }
        match checker.file.expr(expression) {
            // `::member` names the companion without reading it.
            Expr::CallableRef { .. } => return,
            // A callee is the receiver of its call, which decides for both.
            Expr::Member { receiver, .. } if !self.callees.contains(&expression) => {
                self.member_read(expression, *receiver)
            }
            Expr::Call { callee, .. } => self.call(expression, *callee),
            Expr::ExtensionAccess { receiver, .. } => self.receiver(*receiver),
            Expr::Binary { op, lhs, .. } if !compares_identity_or_joins(*op) => self.receiver(*lhs),
            Expr::Unary { operand, .. } => self.receiver(*operand),
            Expr::Index { array, .. } => self.receiver(*array),
            Expr::RangeTo { lo, .. } => self.receiver(*lo),
            Expr::InRange { start, .. } => self.receiver(*start),
            _ => {}
        }
        if self.reads_companion_here()
            && !self.callees.contains(&expression)
            && checker
                .implicit_receiver_selections
                .get(&expression)
                .and_then(|selection| selection.singleton.as_ref())
                .is_some_and(|singleton| Some(singleton.classifier) == self.companion)
        {
            self.record(self.access_span(expression), Access::Companion);
        }
    }

    fn call(&mut self, call: ExprId, callee: ExprId) {
        // A static member (`values()`, `valueOf`) dispatches on no object.
        if matches!(
            self.checker.resolved_calls.get(&call),
            Some(ResolvedCall::Companion(member)) if member.singleton_dispatch.is_none()
        ) {
            self.callees.insert(callee);
            return;
        }
        // Calling a property's value, as `companion.property()` does, is no companion read in
        // kotlinc.
        if matches!(
            self.checker.expr_lowers.get(&callee),
            Some(
                ExprLowering::MemberPropertyRead { .. }
                    | ExprLowering::AssociatedPropertyRead { .. }
                    | ExprLowering::ClassifierPropertyRead { .. }
            )
        ) {
            self.callees.insert(callee);
            return;
        }
        let Expr::Member { receiver, .. } = self.checker.file.expr(callee) else {
            self.receiver(callee);
            return;
        };
        self.callees.insert(callee);
        self.receiver(*receiver);
    }

    /// `receiver.name` read as a value. A constant or property selected through the enum's or the
    /// companion's name never types that name as a value, so the recorded qualifier decides.
    fn member_read(&mut self, read: ExprId, receiver: ExprId) {
        let through_companion_property = matches!(
            self.checker.expr_lowers.get(&read),
            Some(
                ExprLowering::AssociatedPropertyRead { owner, .. }
                    | ExprLowering::ClassifierPropertyRead { owner, .. }
            ) if Some(*owner) == self.companion
        );
        let constant = self.checker.resolved_constants.contains_key(&read)
            && self
                .checker
                .bound_qualifier_segment(receiver)
                .is_some_and(|segment| {
                    matches!(segment.binding, QualifierBinding::Classifier(named)
                        if named == self.enum_class || Some(named) == self.companion)
                });
        if through_companion_property || constant {
            if self.reads_companion_here() {
                self.record(self.access_span(receiver), Access::Companion);
            }
        } else {
            self.receiver(receiver);
        }
    }

    fn implicit_increment(&mut self, statement: StmtId) {
        let Some(StmtLowering::ImplicitPropertyWrite(target)) =
            self.checker.stmt_lowers.get(&statement)
        else {
            return;
        };
        // A member extension writes through two implicit receivers, and either may be the companion.
        let (receiver, dispatch) = match target.as_ref() {
            ImplicitPropertyWriteTarget::Member { receiver, .. }
            | ImplicitPropertyWriteTarget::Extension { receiver, .. } => (receiver, None),
            ImplicitPropertyWriteTarget::MemberExtension { receiver, property } => {
                (receiver, Some(&property.dispatch_receiver))
            }
        };
        let reads_companion = std::iter::once(receiver).chain(dispatch).any(|receiver| {
            receiver
                .singleton
                .as_ref()
                .is_some_and(|singleton| Some(singleton.classifier) == self.companion)
        });
        if self.reads_companion_here() && reads_companion {
            self.record(
                self.checker.file.stmt_spans[statement.0 as usize],
                Access::Companion,
            );
        }
    }

    fn reads_companion_here(&self) -> bool {
        self.context.is_init_section() && self.companion_in_section
    }

    /// `expression` is what a call, property read or operator is applied to. Naming the companion
    /// object there reads it; naming it as a value, such as an argument, is not reported.
    fn receiver(&mut self, expression: ExprId) {
        if !self.reads_companion_here() {
            return;
        }
        let denotes_companion = matches!(
            self.checker.expr_lowers.get(&expression),
            Some(ExprLowering::SingletonValue(singleton))
                if Some(singleton.classifier) == self.companion
        );
        if denotes_companion {
            self.record(self.access_span(expression), Access::Companion);
        }
    }

    /// The name an access is reported on: a call's callee, a member access's selected name.
    fn access_span(&self, expression: ExprId) -> Span {
        let checker = self.checker;
        // The read `target op= value` makes is reported on the written target.
        if let Some(&span) = checker
            .file
            .compound_assignment_read_spans
            .get(&expression.0)
        {
            return span;
        }
        match checker.file.expr(expression) {
            Expr::Call { callee, .. } => checker.callee_name_span(*callee),
            _ => checker.callee_name_span(expression),
        }
    }

    fn record(&mut self, span: Span, access: Access) {
        if self.seen.insert((span.lo, span.hi)) {
            self.found.push(Found { span, access });
        }
    }
}
