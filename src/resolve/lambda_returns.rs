use crate::fx_hash::{HashMap, HashSet};

use crate::ast::{Expr, ExprId, File, FunBody, FunDecl, StmtId};
use crate::diag::{names, Span};
use crate::types::{type_name, Ty, TyKind, TyParamName};

use super::{Checker, CheckerScope};

/// The lexical label contributed by call syntax to an unlabelled lambda argument. This is source
/// spelling because Kotlin labels the expression as written; callable identity and shape remain
/// resolver-owned and must not be reconstructed from this label.
pub(super) fn call_implicit_lambda_label(file: &File, call: ExprId) -> Option<&str> {
    let Expr::Call { callee, .. } = file.expr(call) else {
        return None;
    };
    match file.expr(*callee) {
        Expr::Name(name) | Expr::Member { name, .. } => Some(name.as_str()),
        _ => None,
    }
}

/// The declaration a checked return leaves. This is the frontend-owned control-flow identity
/// consumed by checked FIR and common lowering; later phases must not recover it from a label.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ReturnTarget {
    Function,
    Lambda(ExprId),
}

/// Implementation details published by the checker for a source lambda.
#[derive(Clone, Debug)]
pub struct LambdaBodyFacts {
    /// The body's own result before coercion to the selected function type's return.
    pub inferred_result: Ty,
    /// The suspend lambda's extension receiver directly declares `RestrictsSuspension`.
    pub restricted_receiver: bool,
    /// The source attributes (`@ParameterName` of a reflective result) the lambda's checked
    /// function type keeps.
    pub result_spelling: crate::spelling::Spelled,
}

/// Where the lambda's result constraint came from. An open call-inference variable can currently
/// have the same upper-bound type as a source-declared result (`Any`), so the type alone cannot
/// answer whether it is allowed to be fixed by the body.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum LambdaResultConstraint {
    /// No enclosing callable owns completion of this lambda result.
    Open,
    /// A selected callable parameter owns completion of this lambda result. Candidate shaping may
    /// inspect the body before the call commits, but must not finalize a terminal branch call.
    CallOwned,
    Fixed(Ty),
    /// The call's expected type bounds a result variable that nothing else has solved. The body is
    /// checked against it as an inference hint, as kotlinc adds it as an upper constraint, but the
    /// variable stays open: the lambda keeps its own result and no value is committed to the bound
    /// (a platform-typed tail is not asserted non-null here; the call's result is).
    Bounded(Ty),
    /// The call's expected type is only a lower bound of the call (an elvis's left value). It
    /// types what the body leaves open and is never checked against what the body produces.
    Hinted(Ty),
}

impl LambdaResultConstraint {
    fn expected(self) -> Option<Ty> {
        match self {
            Self::Open | Self::CallOwned | Self::Hinted(_) => None,
            Self::Fixed(expected) | Self::Bounded(expected) => Some(expected),
        }
    }

    /// Whether a body under this constraint, for a function type returning `ret`, drops its last
    /// value. A `Unit` that is only a lower bound keeps it.
    pub(super) fn coerces_to_unit(self, ret: Ty) -> bool {
        ret == Ty::Unit && !matches!(self, Self::Hinted(_))
    }

    fn is_open(self) -> bool {
        matches!(self, Self::Open | Self::CallOwned | Self::Hinted(_))
    }
}

/// All mutable return state for the body currently checked. Keeping labels, targets, contributed
/// result types, and expected result types together makes entering a nested body an explicit
/// ownership transfer instead of a collection of parallel `Checker` fields.
pub(super) struct LambdaReturnScopes {
    labels: Vec<(String, ExprId)>,
    function_label: Option<String>,
    inferred_expression_body: bool,
    returned_types: HashMap<ExprId, Ty>,
    /// The join of only the returned values that state a result of their own: an unconstrained
    /// producer (`return@x empty()`) states none, so the other values solve its variable.
    stating_returned_types: HashMap<ExprId, Ty>,
    expected_types: HashMap<ExprId, Ty>,
    bare_target: ReturnTarget,
    active_chain: Vec<ExprId>,
    /// The root body expression paired with each active lambda. Only that block's trailing
    /// expression can become the lambda result; nested blocks remain ordinary expressions.
    active_bodies: Vec<ExprId>,
    active_constraints: Vec<LambdaResultConstraint>,
    /// Literals that an active lambda with a [`LambdaResultConstraint::Bounded`] result returns.
    bounded_literals: HashSet<ExprId>,
    /// Parallel to `active_chain`: whether each active lambda is inlined into the frame around it,
    /// which is kotlinc's `InlineStatus.returnAllowed`. A return may leave only through lambdas
    /// passed to a plain (neither `crossinline` nor `noinline`) parameter of an inline callee.
    active_inlined: Vec<bool>,
    /// The lambda whose individual value returns are being collected, with those returns.
    collected_returns: Option<(ExprId, Vec<Ty>)>,
    /// Valueless and valued exits already bound to each lambda. The key is the lambda expression
    /// the return resolved to, so two literals that share a label do not share an exit set.
    exits: HashMap<ExprId, LambdaExitForms>,
    /// Open lambda results fixed to `Unit` while their owning body was checked once.
    unit_from_exits: HashSet<ExprId>,
    /// The callable reference being selected is the value of a lambda whose result type is still
    /// being inferred. kotlinc converts a reference to a suspend function type only where the
    /// type is known (a declared result, or the reference as the value or argument itself).
    reference_is_inferred_result: bool,
    /// The argument whose nullable tail cannot satisfy an inferred Java SAM result constraint.
    pub(super) contextual_java_sam_constructor: Option<ExprId>,
    /// Lambda bodies whose declared result is a type variable of the call they are passed to.
    pub(super) variable_result_bodies: HashSet<ExprId>,
    /// The last expressions of lambda bodies coerced to `Unit`, which kotlinc checks against it.
    pub(super) unit_coerced_tails: HashSet<ExprId>,
    /// The value positions of bodies whose `Unit` result the lambda's expected type states. A call
    /// there takes `Unit` as an expectation, which an exit-inferred `Unit` does not give it.
    pub(super) declared_unit_values: HashSet<ExprId>,
    /// The operands of labelled returns to lambdas.
    pub(super) returned_values: HashSet<ExprId>,
    /// Returns written `return@name` that resolved to a call argument's implicit label, by the
    /// start of the return, with that lambda. Whether the call is the built-in `suspend` is known
    /// only once it is selected, so [`Checker::report_returns_to_builtin_suspend`] decides.
    implicit_label_returns: HashMap<u32, (ExprId, Span)>,
    /// The valueless `return@label` exits bound to each lambda, by start offset.
    valueless_exit_spans: HashMap<ExprId, HashMap<u32, Span>>,
}

impl Default for LambdaReturnScopes {
    fn default() -> Self {
        Self {
            labels: Vec::new(),
            function_label: None,
            inferred_expression_body: false,
            returned_types: HashMap::default(),
            stating_returned_types: HashMap::default(),
            expected_types: HashMap::default(),
            bare_target: ReturnTarget::Function,
            active_chain: Vec::new(),
            active_bodies: Vec::new(),
            active_constraints: Vec::new(),
            bounded_literals: HashSet::default(),
            active_inlined: Vec::new(),
            collected_returns: None,
            exits: HashMap::default(),
            unit_from_exits: HashSet::default(),
            reference_is_inferred_result: false,
            contextual_java_sam_constructor: None,
            variable_result_bodies: HashSet::default(),
            unit_coerced_tails: HashSet::default(),
            declared_unit_values: HashSet::default(),
            returned_values: HashSet::default(),
            implicit_label_returns: HashMap::default(),
            valueless_exit_spans: HashMap::default(),
        }
    }
}

/// The return state of the body around a named function, restored when the function's body ends.
pub(super) struct FunctionReturnFrame {
    label: Option<String>,
    inferred_expression_body: bool,
    bare_target: ReturnTarget,
    chain: Vec<ExprId>,
    bodies: Vec<ExprId>,
    constraints: Vec<LambdaResultConstraint>,
    inlined: Vec<bool>,
}

pub(super) struct LambdaReturnFrame {
    label_depth: usize,
    chain_depth: usize,
    previous_expected: Option<Ty>,
}

/// Exits bound to one lambda. A valueless exit contributes `Unit`. A valued exit is a real result
/// and is joined with the tail.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
struct LambdaExitForms {
    valueless: bool,
    valued: bool,
}

impl LambdaReturnScopes {
    /// Mark whether the reference being selected is an inferred lambda result, returning the
    /// previous mark for [`Self::restore_reference_position`].
    pub(super) fn enter_reference_position(&mut self, is_inferred_result: bool) -> bool {
        std::mem::replace(&mut self.reference_is_inferred_result, is_inferred_result)
    }

    pub(super) fn restore_reference_position(&mut self, previous: bool) {
        self.reference_is_inferred_result = previous;
    }

    pub(super) fn reference_is_inferred_result(&self) -> bool {
        self.reference_is_inferred_result
    }

    /// Whether `expression` is a value some lambda produces: the body of the one being checked,
    /// or the operand of a labelled return to one.
    pub(super) fn is_result_value(&self, expression: ExprId) -> bool {
        self.active_bodies.last() == Some(&expression) || self.returned_values.contains(&expression)
    }

    /// The active lambda, its root body, and selected result contract.
    ///
    /// A conditional at this body's value edge may be owned by an enclosing postponed inference
    /// frame or selected callable. Callers decide from the recorded contract; nested conditionals
    /// are not lambda completion roots.
    pub(super) fn active_result(&self) -> Option<(ExprId, ExprId, LambdaResultConstraint)> {
        self.active_chain
            .last()
            .copied()
            .zip(self.active_bodies.last().copied())
            .zip(self.active_constraints.last().copied())
            .map(|((lambda, body), constraint)| (lambda, body, constraint))
    }

    /// Whether the call around the active `lambda` only bounds its result.
    pub(super) fn result_is_bounded(&self, lambda: ExprId) -> bool {
        self.active_chain
            .iter()
            .zip(&self.active_constraints)
            .rev()
            .find(|(active, _)| **active == lambda)
            .is_some_and(|(_, constraint)| matches!(constraint, LambdaResultConstraint::Bounded(_)))
    }

    /// The lower bound the body of the active `lambda` is typed under, if that is its constraint.
    pub(super) fn hint(&self, lambda: ExprId) -> Option<Ty> {
        let position = self
            .active_chain
            .iter()
            .rposition(|active| *active == lambda)?;
        match self.active_constraints.get(position) {
            // `Unit` types nothing a value leaves open, and expecting it would discard the value.
            Some(LambdaResultConstraint::Hinted(hint)) if *hint != Ty::Unit => Some(*hint),
            _ => None,
        }
    }

    pub(super) fn target(&self, label: Option<&str>) -> Option<ReturnTarget> {
        match label {
            Some(label) => self
                .labels
                .iter()
                .rev()
                .find_map(|(candidate, lambda)| {
                    (candidate == label).then_some(ReturnTarget::Lambda(*lambda))
                })
                .or_else(|| {
                    (self.function_label.as_deref() == Some(label))
                        .then_some(ReturnTarget::Function)
                }),
            None => Some(self.bare_target),
        }
    }

    pub(super) fn active_labels(&self) -> &[(String, ExprId)] {
        &self.labels
    }

    /// Open the body of a named function (`label`) nested in the current body. Its returns target
    /// the function itself, and no lambda around it is on their way: a return that names one of
    /// those lambdas crosses the function and is prohibited.
    pub(super) fn enter_function(&mut self, function: &FunDecl) -> FunctionReturnFrame {
        FunctionReturnFrame {
            label: self.function_label.replace(function.name.clone()),
            inferred_expression_body: std::mem::replace(
                &mut self.inferred_expression_body,
                function.ret.is_none() && matches!(function.body, FunBody::Expr(_)),
            ),
            bare_target: std::mem::replace(&mut self.bare_target, ReturnTarget::Function),
            chain: std::mem::take(&mut self.active_chain),
            bodies: std::mem::take(&mut self.active_bodies),
            constraints: std::mem::take(&mut self.active_constraints),
            inlined: std::mem::take(&mut self.active_inlined),
        }
    }

    pub(super) fn leave_function(&mut self, frame: FunctionReturnFrame) {
        self.function_label = frame.label;
        self.inferred_expression_body = frame.inferred_expression_body;
        self.bare_target = frame.bare_target;
        self.active_chain = frame.chain;
        self.active_bodies = frame.bodies;
        self.active_constraints = frame.constraints;
        self.active_inlined = frame.inlined;
    }

    pub(super) fn replace_bare_target(&mut self, target: ReturnTarget) -> ReturnTarget {
        std::mem::replace(&mut self.bare_target, target)
    }

    pub(super) fn enter_lambda(
        &mut self,
        lambda: ExprId,
        body: ExprId,
        label: Option<String>,
        constraint: LambdaResultConstraint,
        inlined: bool,
    ) -> LambdaReturnFrame {
        let frame = LambdaReturnFrame {
            label_depth: self.labels.len(),
            chain_depth: self.active_chain.len(),
            previous_expected: match constraint.expected() {
                Some(expected) => self.expected_types.insert(lambda, expected),
                None => self.expected_types.remove(&lambda),
            },
        };
        self.exits.remove(&lambda);
        self.unit_from_exits.remove(&lambda);
        if let Some(label) = label {
            self.labels.push((label, lambda));
        }
        self.active_chain.push(lambda);
        self.active_bodies.push(body);
        self.active_constraints.push(constraint);
        self.active_inlined.push(inlined);
        self.returned_types.remove(&lambda);
        self.stating_returned_types.remove(&lambda);
        frame
    }

    pub(super) fn leave_lambda(&mut self, lambda: ExprId, frame: LambdaReturnFrame) {
        match frame.previous_expected {
            Some(expected) => self.expected_types.insert(lambda, expected),
            None => self.expected_types.remove(&lambda),
        };
        self.labels.truncate(frame.label_depth);
        self.active_chain.truncate(frame.chain_depth);
        self.active_bodies.truncate(frame.chain_depth);
        self.active_constraints.truncate(frame.chain_depth);
        self.active_inlined.truncate(frame.chain_depth);
        self.exits.remove(&lambda);
        self.unit_from_exits.remove(&lambda);
    }

    /// Record one resolved exit of `lambda`. `valueless` is a bare `return@label`.
    pub(super) fn record_lambda_exit(&mut self, lambda: ExprId, valueless: bool) {
        let forms = self.exits.entry(lambda).or_default();
        if valueless {
            forms.valueless = true;
        } else {
            forms.valued = true;
        }
    }

    /// Whether `body` is the owning body of the active lambda and semantic return binding has
    /// established that its still-open result has only valueless exits.
    fn open_body_has_only_valueless_exits(&self, body: ExprId) -> Option<ExprId> {
        let lambda = *self.active_chain.last()?;
        if self.active_bodies.last() != Some(&body)
            || !self
                .active_constraints
                .last()
                .is_some_and(|constraint| constraint.is_open())
        {
            return None;
        }
        self.exits
            .get(&lambda)
            .is_some_and(|forms| forms.valueless && !forms.valued)
            .then_some(lambda)
    }

    fn mark_unit_from_exits(&mut self, lambda: ExprId) {
        self.unit_from_exits.insert(lambda);
    }

    fn take_unit_from_exits(&mut self, lambda: ExprId) -> bool {
        self.unit_from_exits.remove(&lambda)
    }

    /// Whether a return to `target` leaves a frame it may not: a lambda that is not inlined into
    /// the frame around it, or the named function whose body is being checked. kotlinc reports
    /// such a return as `'return' is prohibited here.`: the lambda's body runs in its own frame (a
    /// `noinline` or non-inline argument, or a lambda that is no argument at all) or inside an
    /// object's method (`crossinline`), where the enclosing declaration's frame is gone.
    pub(super) fn leaves_its_frame(&self, target: ReturnTarget) -> bool {
        for (&lambda, &inlined) in self.active_chain.iter().zip(&self.active_inlined).rev() {
            if target == ReturnTarget::Lambda(lambda) {
                return false;
            }
            if !inlined {
                return true;
            }
        }
        // Every lambda of this function's body is behind us, so a lambda target lies outside it.
        matches!(target, ReturnTarget::Lambda(_))
    }

    pub(super) fn expected_type(&self, lambda: ExprId) -> Option<Ty> {
        self.expected_types.get(&lambda).copied()
    }

    fn returned_type(&self, lambda: ExprId) -> Option<Ty> {
        self.returned_types.get(&lambda).copied()
    }

    fn record_returned_type(&mut self, lambda: ExprId, returned: Ty) {
        self.returned_types.insert(lambda, returned);
    }

    /// Whether the lambda returns values and every one is an unconstrained producer.
    pub(super) fn returns_only_open_producers(&self, lambda: ExprId) -> bool {
        self.returned_types.contains_key(&lambda)
            && !self.stating_returned_types.contains_key(&lambda)
    }

    /// The join of the lambda's returned values, preferring those that state a result of their own
    /// over an unconstrained producer's provisional completion when there are any.
    pub(super) fn take_returned_type(&mut self, lambda: ExprId) -> Option<Ty> {
        let joined = self.returned_types.remove(&lambda);
        self.stating_returned_types.remove(&lambda).or(joined)
    }

    pub(super) fn active_chain(&self) -> &[ExprId] {
        &self.active_chain
    }

    /// The lambda whose root body is `body`, when that lambda is active in this body.
    pub(super) fn active_lambda_of_body(&self, body: ExprId) -> Option<ExprId> {
        let position = self
            .active_bodies
            .iter()
            .position(|active| *active == body)?;
        self.active_chain.get(position).copied()
    }

    /// Start collecting the type of each value `lambda` returns through a labelled `return`,
    /// individually rather than joined.
    pub(super) fn collect_returns(&mut self, lambda: ExprId) {
        self.collected_returns = Some((lambda, Vec::new()));
    }

    /// The returns collected since [`Self::collect_returns`], ending the collection.
    pub(super) fn take_collected_returns(&mut self) -> Vec<Ty> {
        self.collected_returns
            .take()
            .map(|(_, returns)| returns)
            .unwrap_or_default()
    }
}

/// An enhanced Java SAM parameter and the platform type a lambda checked for that argument are
/// one input. The enhancement spells the flexible type; it is not a different value.
fn same_enhanced_sam_input(checked: Ty, expected: Ty) -> bool {
    checked == expected
        || (checked.is_platform_nullable()
            && expected.is_platform_nullable()
            && checked.platform_lower_bound() == expected.platform_lower_bound()
            && (checked.spells_enhanced_flexible() || expected.spells_enhanced_flexible()))
}

impl Checker<'_> {
    /// Whether a return to `target` (`None` when its label names no enclosing lambda) is reported
    /// as `'return' is prohibited here.`. A declaration that allows no return (an `init` block, a
    /// property initializer) prohibits one that would leave it, but a labelled return to an
    /// enclosing lambda leaves only that lambda, and kotlinc accepts it there too.
    fn return_is_prohibited(&self, target: Option<ReturnTarget>) -> bool {
        match target {
            Some(target @ ReturnTarget::Lambda(_)) => self.lambda_returns.leaves_its_frame(target),
            Some(target) => !self.return_allowed || self.lambda_returns.leaves_its_frame(target),
            None => !self.return_allowed,
        }
    }

    /// A `throw`: its operand is checked against `Throwable`, as kotlinc does, so a generic call in
    /// it (`throw a()`) infers its type argument from that expectation. The expression is `Nothing`.
    pub(super) fn check_throw_operand(&mut self, scope: &CheckerScope<'_>, operand: ExprId) -> Ty {
        self.expr_expected(scope, operand, Ty::obj("kotlin/Throwable"));
        Ty::Nothing
    }

    pub(super) fn check_return_target(
        &mut self,
        target: Option<ReturnTarget>,
        span: Span,
        label_span: Option<Span>,
    ) {
        if let (Some(ReturnTarget::Lambda(lambda)), Some(label_span)) = (target, label_span) {
            if !self.file.lambda_labels.contains_key(&lambda.0)
                && self.file.lambda_call_labels.contains_key(&lambda.0)
            {
                self.lambda_returns
                    .implicit_label_returns
                    .insert(span.lo, (lambda, Span::new(span.lo, label_span.hi)));
            }
        }
        if self.return_is_prohibited(target) {
            self.diags
                .report_error(span, crate::diagnostic_wording::return_not_allowed());
        } else if target == Some(ReturnTarget::Function)
            && self.lambda_returns.inferred_expression_body
        {
            let keyword = Span::new(
                span.lo,
                label_span.map_or(span.lo + "return".len() as u32, |label| label.hi),
            );
            if self.lambda_returns.active_chain.is_empty()
                || self
                    .file
                    .language
                    .forbid_return_in_inferred_expression_body_edge_cases
            {
                self.diags.error_named(
                    keyword,
                    names::RETURN_IN_FUNCTION_WITH_EXPRESSION_BODY_AND_IMPLICIT_TYPE,
                    "Returns are prohibited in functions with expression body and without explicit return type. Use block body '{...}' or add an explicit return type.",
                );
            } else {
                self.diags.warning_named(
                    keyword,
                    names::RETURN_IN_FUNCTION_WITH_EXPRESSION_BODY_WARNING,
                    "Return in function with expression body and without explicit return type. Use block body '{...}' or add an explicit return type. This will become an error in language version 2.5. See https://youtrack.jetbrains.com/issue/KTLC-288.",
                );
            }
        }
    }

    /// Join every value-return exit through the semantic source as it is recorded. Waiting until the
    /// tail is known is too late: two related labelled returns would already have collapsed to `Any`.
    pub(super) fn record_lambda_returned_type(
        &mut self,
        lambda: ExprId,
        returned: Ty,
        states_result: bool,
    ) {
        let states_result = states_result || !self.lambda_shares_constraint_system(lambda);
        if let Some((collected, returns)) = &mut self.lambda_returns.collected_returns {
            if *collected == lambda {
                returns.push(returned);
            }
        }
        let merged = self.join_returned_type(self.lambda_returns.returned_type(lambda), returned);
        self.lambda_returns.record_returned_type(lambda, merged);
        if states_result {
            let stating = self.join_returned_type(
                self.lambda_returns
                    .stating_returned_types
                    .get(&lambda)
                    .copied(),
                returned,
            );
            self.lambda_returns
                .stating_returned_types
                .insert(lambda, stating);
        }
    }

    /// The join of the returned values recorded so far with the next one.
    fn join_returned_type(&self, current: Option<Ty>, returned: Ty) -> Ty {
        match current {
            None => returned,
            Some(_) if returned == Ty::Error => Ty::Error,
            Some(Ty::Error) => Ty::Error,
            Some(current) => {
                let source = self.fed_source();
                crate::symbol_resolver::merge_inferred_ty_from_symbols(
                    Some(&source),
                    current,
                    returned,
                )
            }
        }
    }

    /// Record the value, if any, a `return@lambda` yields. A producer that leaves its own result
    /// formal open states no result; a lambda whose returns do not share a constraint system
    /// completes it on its own, where nothing can still infer that formal.
    pub(super) fn record_lambda_return(
        &mut self,
        scope: &CheckerScope<'_>,
        lambda: ExprId,
        value: Option<ExprId>,
        returned: Ty,
    ) {
        let open_producer = value.is_some_and(|value| self.returns_open_producer(value));
        let reported = value
            .filter(|_| open_producer && !self.lambda_shares_constraint_system(lambda))
            .is_some_and(|value| self.report_unbound_call_result_type_parameter(scope, value));
        let returned = if reported { Ty::Error } else { returned };
        self.record_lambda_returned_type(lambda, returned, !open_producer);
    }

    /// Whether the returns of `lambda` share one constraint system: a call argument's always do,
    /// and a lambda that is no argument's only with
    /// `+ResolveTopLevelLambdasAsSyntheticCallArgument`.
    pub(super) fn lambda_shares_constraint_system(&self, lambda: ExprId) -> bool {
        self.file
            .language
            .resolve_top_level_lambdas_as_synthetic_call_argument
            || self.is_call_argument(lambda)
    }

    /// Whether `value` is an unconstrained producer: it states no result of its own.
    pub(super) fn returns_open_producer(&self, value: ExprId) -> bool {
        self.unbound_call_result_signature(value).is_some()
    }

    /// The RETURN of the function type a lambda expression carries. An anonymous function's declared
    /// return type (`fun (…): T`) wins over the body type: a block body ending in `return` types as
    /// `Nothing`, which would otherwise erase the result (and make the lowered closure emit a void
    /// `return` where its caller expects a value). Falls back to the body type when undeclared.
    pub(super) fn lambda_ret_ty(
        &mut self,
        scope: &CheckerScope<'_>,
        lambda: ExprId,
        body: ExprId,
        tail: Ty,
        coerce_return_to_unit: bool,
    ) -> Ty {
        let only_open_returns = self.lambda_returns.returns_only_open_producers(lambda);
        match self.file.anon_fun_ret.get(&lambda.0).cloned() {
            Some(declared) => self.type_ref_ty(scope, &declared),
            None if coerce_return_to_unit => Ty::Unit,
            // The body is a `return` that was already reported as prohibited. Its result is not a
            // returned value of the function, so the function keeps the body's own type however
            // many times the literal is typed.
            None if self.returns_in_implicit_expression_body(lambda, body) => {
                self.lambda_returns.take_returned_type(lambda);
                tail
            }
            None => match self.lambda_returns.take_returned_type(lambda) {
                None => tail,
                Some(returned) if tail == Ty::Nothing => returned,
                // Every returned value is an unconstrained producer: the tail states the result
                // they take (`if (c) return@x empty(); listOf("a")`).
                Some(_)
                    if only_open_returns && self.open_producer_formals(body, tail).is_none() =>
                {
                    self.solve_open_returns_from_tail(lambda, body, tail)
                }
                Some(_) if tail == Ty::Error => Ty::Error,
                Some(Ty::Error) => Ty::Error,
                // An unconstrained producer as the tail states no result of its own: its variable
                // takes the result the returned values solve (`return@map listOf(it)` then
                // `listOf()`). The producer keeps its own classifier: `none(): List<T>` beside a
                // returned `MutableList<Int>` makes `List<Int>`.
                Some(returned) => match self.open_producer_formals(body, tail) {
                    Some(formals) => self.open_producer_result(returned, tail, &formals),
                    None => {
                        let source = self.fed_source();
                        crate::symbol_resolver::merge_inferred_ty_from_symbols(
                            Some(&source),
                            returned,
                            tail,
                        )
                    }
                },
            },
        }
    }

    /// The lambda result when `tail` is an unconstrained producer's result: the producer's declared
    /// result with its variables bound by the returned value seen as that classifier.
    pub(super) fn open_producer_result(
        &self,
        returned: Ty,
        tail: Ty,
        formals: &[TyParamName],
    ) -> Ty {
        let source = self.fed_source();
        let producer = crate::libraries::GenericSig {
            formal_bounds: vec![Vec::new(); formals.len()],
            formals: formals.to_vec(),
            receiver: None,
            params: vec![tail],
            ret: tail,
            return_policy: Default::default(),
        };
        let binds = crate::symbol_resolver::infer_generic_call_bindings_from_symbols(
            &source,
            &producer,
            [(0, returned, false)],
            None,
        );
        let joined = crate::types::ty_subst_keep_unbound_closed(tail, &binds);
        if crate::types::ty_mentions_param(joined, formals) {
            returned
        } else {
            joined
        }
    }

    /// The result of a lambda whose returned values are all unconstrained producers and whose
    /// tail states the result: each producer keeps its own classifier with its variables bound by
    /// the tail seen as that classifier (`none(): List<T>` beside `mutableListOf("a")` is
    /// `List<String>`), and the results join with the tail.
    fn solve_open_returns_from_tail(&self, lambda: ExprId, body: ExprId, tail: Ty) -> Ty {
        let mut values = Vec::new();
        self.lambda_return_values(lambda, body, &mut values);
        values
            .into_iter()
            .filter_map(|value| {
                self.unbound_call_result_signature(value)
                    .map(|producer| (producer.ret, producer.formals.clone()))
            })
            .fold(tail, |result, (ret, formals)| {
                let producer = self.open_producer_result(tail, ret, &formals);
                self.join_returned_type(Some(result), producer)
            })
    }

    /// The variables of the unconstrained producer that ends the lambda body, when `tail` is its
    /// result and so still mentions them.
    fn open_producer_formals(&self, body: ExprId, tail: Ty) -> Option<Vec<TyParamName>> {
        let result = super::conditional_branch::branch_value_expression(self.file, body);
        let signature = self.unbound_contextual_result_signature(result)?;
        crate::types::ty_mentions_param(tail, &signature.formals).then_some(signature.formals)
    }

    /// Check an anonymous function's expression body against its declared return type
    /// (`fun(): T = e`). A block body states its results with `return`, which is checked there.
    pub(super) fn expect_anonymous_expression_body(
        &mut self,
        scope: &CheckerScope<'_>,
        lambda: ExprId,
        body: ExprId,
        tail: Ty,
    ) {
        if !self.file.anon_fun_expression_bodies.contains(&lambda.0) {
            return;
        }
        if let Some(reference) = self.file.anon_fun_ret.get(&lambda.0).cloned() {
            let declared = self.type_ref_ty(scope, &reference);
            self.expect_lambda_result(body, declared, tail);
        }
    }

    /// kotlinc forbids `return` as the whole body of an anonymous function that has an expression
    /// body and no declared return type.
    fn returns_in_implicit_expression_body(&self, lambda: ExprId, body: ExprId) -> bool {
        self.file.anon_fun_expression_bodies.contains(&lambda.0)
            && !self.file.anon_fun_ret.contains_key(&lambda.0)
            && matches!(
                self.file
                    .expr(super::conditional_branch::branch_value_expression(
                        self.file, body
                    )),
                Expr::Return { .. }
            )
    }

    fn report_return_in_implicit_expression_body(&mut self, lambda: ExprId, body: ExprId) {
        if self.returns_in_implicit_expression_body(lambda, body) {
            let result = super::conditional_branch::branch_value_expression(self.file, body);
            self.diags.error(
                self.span(result),
                "returns are prohibited in functions with expression body and without explicit return type. Use block body '{...}' or add an explicit return type.".to_string(),
            );
        }
    }

    /// Type the lambda body once. Labelled exits are resolved and recorded by that ordinary
    /// checker traversal; the owning block uses those records immediately before checking its
    /// trailing expression.
    pub(super) fn type_lambda_body(
        &mut self,
        scope: &CheckerScope<'_>,
        lambda: ExprId,
        body: ExprId,
        coerce_return_to_unit: bool,
        result_constraint: LambdaResultConstraint,
    ) -> (Ty, bool) {
        self.report_return_in_implicit_expression_body(lambda, body);
        let checked = self.check_lambda_body(scope, body, coerce_return_to_unit, result_constraint);
        let unit_from_exits = self.lambda_returns.take_unit_from_exits(lambda);
        let enhanced_head = self.record_lambda_result_enhancement(
            lambda,
            body,
            coerce_return_to_unit || unit_from_exits,
        );
        // An enhanced Java result is not-null where it is produced, but the lambda's result is a
        // type for the enclosing call's variable to take, which carries no such attribute: it is
        // the flexible type, as kotlinc infers it (`every { Optional.of("K") }` is a
        // `Scope<Optional<String!>!>`).
        let checked = if !coerce_return_to_unit
            && !unit_from_exits
            && !matches!(result_constraint, LambdaResultConstraint::Fixed(_))
            && !checked.admits_null()
            && !matches!(checked, Ty::Unit | Ty::Nothing | Ty::Error)
            && enhanced_head
        {
            Ty::platform_nullable(checked)
        } else {
            checked
        };
        (checked, unit_from_exits)
    }

    /// [`Self::record_labelled_lambda_exit`] for the `return` statement `statement`.
    pub(super) fn record_labelled_statement_exit(
        &mut self,
        target: ReturnTarget,
        statement: StmtId,
        valueless: bool,
    ) {
        let span = self.file.stmt_spans[statement.0 as usize];
        self.record_labelled_lambda_exit(target, true, valueless, span);
    }

    /// [`Self::record_labelled_lambda_exit`] for the `return` expression `expression`.
    pub(super) fn record_labelled_expression_exit(
        &mut self,
        target: ReturnTarget,
        labelled: bool,
        valueless: bool,
        expression: ExprId,
    ) {
        let span = self.span(expression);
        self.record_labelled_lambda_exit(target, labelled, valueless, span);
    }

    /// [`Self::lambda_ret_ty`] once the valueless exits written inside a tail literal are checked
    /// against that literal's type.
    pub(super) fn lambda_ret_ty_checked(
        &mut self,
        scope: &CheckerScope<'_>,
        lambda: ExprId,
        body: ExprId,
        tail: Ty,
        coerce_return_to_unit: bool,
    ) -> Ty {
        self.report_valueless_exits_in_tail_literal(lambda, body, tail);
        self.lambda_ret_ty(scope, lambda, body, tail, coerce_return_to_unit)
    }

    fn record_labelled_lambda_exit(
        &mut self,
        target: ReturnTarget,
        labelled: bool,
        valueless: bool,
        span: Span,
    ) {
        if labelled {
            if let ReturnTarget::Lambda(lambda) = target {
                self.lambda_returns.record_lambda_exit(lambda, valueless);
                if valueless {
                    self.lambda_returns
                        .valueless_exit_spans
                        .entry(lambda)
                        .or_default()
                        .insert(span.lo, span);
                }
            }
        }
    }

    /// A lambda whose last statement is itself a lambda literal takes that literal's type as its
    /// result before its other exits are checked, so a valueless `return@label` written inside the
    /// literal (which yields `Unit`) is a `RETURN_TYPE_MISMATCH` against it.
    pub(super) fn report_valueless_exits_in_tail_literal(
        &mut self,
        lambda: ExprId,
        body: ExprId,
        tail: Ty,
    ) {
        let literal = super::conditional_branch::branch_value_expression(self.file, body);
        if !matches!(self.file.expr(literal), Expr::Lambda { .. }) {
            return;
        }
        let literal_span = self.span(literal);
        let mut exits: Vec<Span> = self
            .lambda_returns
            .valueless_exit_spans
            .get(&lambda)
            .into_iter()
            .flat_map(|exits| exits.values().copied())
            .filter(|exit| literal_span.lo <= exit.lo && exit.hi <= literal_span.hi)
            .collect();
        exits.sort_by_key(|exit| exit.lo);
        for exit in exits {
            self.expect_assignable(tail, Ty::Unit, exit, "return");
        }
    }

    /// Check the trailing expression of an open lambda as a `Unit` statement once semantic return
    /// binding has established that all exits from this exact lambda are valueless.
    pub(super) fn type_open_lambda_unit_tail(
        &mut self,
        scope: &CheckerScope<'_>,
        body: ExprId,
        expression: ExprId,
    ) -> Option<Ty> {
        let lambda = self
            .lambda_returns
            .open_body_has_only_valueless_exits(body)?;
        self.lambda_returns.mark_unit_from_exits(lambda);
        // The exits make the result `Unit`, so the tail is discarded. That `Unit` is not an
        // expectation of the tail: kotlinc still infers a tail call from its own arguments.
        let inserted = self.lambda_returns.unit_coerced_tails.insert(expression);
        let tail = self.expr_statement(scope, expression);
        if inserted {
            self.lambda_returns.unit_coerced_tails.remove(&expression);
        }
        Some(match tail {
            Ty::Nothing => Ty::Nothing,
            Ty::Error => Ty::Error,
            _ => Ty::Unit,
        })
    }

    /// Record the receiver's declaration property while checking the source lambda.
    pub(super) fn record_lambda_receiver(&mut self, lambda: ExprId, receiver: Option<Ty>) {
        let restricted = receiver.is_some_and(|ty| {
            let TyKind::Obj(classifier, _) = ty.non_null().kind() else {
                return false;
            };
            let marker = type_name("kotlin/coroutines/RestrictsSuspension");
            self.applied_annotations
                .classifier_has_annotation(classifier, marker)
                || self.with_classifier_applied_annotations(classifier, |annotations| {
                    annotations
                        .iter()
                        .any(|annotation| annotation.annotation == marker)
                })
        });
        self.lambda_body_facts
            .get_mut(&lambda)
            .expect("checked lambda body has an inferred result")
            .restricted_receiver = restricted;
    }

    /// The lambda's result after its body has been typed. A `Unit` result from valueless exits is
    /// already fixed; completing an expectation-free generic tail as `Nothing` would drop it.
    pub(super) fn lambda_result_type(
        &mut self,
        scope: &CheckerScope<'_>,
        lambda: ExprId,
        body: ExprId,
        tail: Ty,
        coerce_to_unit: bool,
        result_constraint: LambdaResultConstraint,
    ) -> Ty {
        let has_value_returns = self.lambda_returns.returned_type(lambda).is_some();
        let inferred = self.lambda_ret_ty(scope, lambda, body, tail, coerce_to_unit);
        let inferred = if !coerce_to_unit
            && !has_value_returns
            && result_constraint.is_open()
            && !self.file.anon_fun_ret.contains_key(&lambda.0)
        {
            let result = super::conditional_branch::branch_value_expression(self.file, body);
            self.unbound_contextual_result_signature(result)
                .map(|signature| {
                    crate::symbol_resolver::instantiate_unconstrained_result(&signature, inferred)
                })
                .unwrap_or(inferred)
        } else {
            inferred
        };
        // The body's own inferred result, before coercion to the selected function type's return.
        // A backend that specializes the implementation method's signature (kotlinc's indy
        // metafactory adaptation) reads this, not the caller-facing boundary type.
        self.lambda_body_facts.insert(
            lambda,
            LambdaBodyFacts {
                inferred_result: inferred,
                restricted_receiver: false,
                result_spelling: Default::default(),
            },
        );
        match result_constraint {
            LambdaResultConstraint::Bounded(expected) => {
                let result = super::conditional_branch::branch_value_expression(self.file, body);
                self.expect_lambda_value(lambda, result, expected, inferred);
                if inferred == Ty::Error || !self.receiver_is_assignable(inferred, expected) {
                    expected
                } else {
                    inferred
                }
            }
            LambdaResultConstraint::Fixed(expected) => {
                // An undeclared anonymous function's expression body is its value; a declared
                // return type is the result, already checked against that body.
                let produced = if self.file.anon_fun_expression_bodies.contains(&lambda.0)
                    && !self.file.anon_fun_ret.contains_key(&lambda.0)
                {
                    tail
                } else {
                    inferred
                };
                let result = super::conditional_branch::branch_value_expression(self.file, body);
                self.expect_lambda_value(lambda, result, expected, produced);
                // The tail is committed to the result position as a labelled `return` is.
                // A result the call infers from the body is the body's own type, which accepts
                // what the body produces, a Java value enhanced to not-null included.
                if !self.lambda_result_is_inferred(lambda)
                    && !self.lambda_result_is_java_variable(lambda)
                {
                    self.narrow_platform_value(
                        expected,
                        body,
                        super::PlatformNarrowing::Declaration,
                    );
                }
                // A lambda whose every result is `Unit` (a statement tail such as an assignment or
                // a declaration, an `else`-less `if`, a `Unit` call) returns `Unit` itself, a
                // subtype of the expected function type, as kotlinc infers it. Likewise, an
                // anonymous function with an explicit return type (`fun(): T`) keeps its declared
                // `T` when assignable to `expected` rather than widening it to `expected`.
                if inferred == Ty::Unit
                    || (self.file.anon_fun_ret.contains_key(&lambda.0)
                        && inferred != Ty::Error
                        && self.receiver_is_assignable(inferred, expected))
                {
                    inferred
                } else {
                    expected
                }
            }
            LambdaResultConstraint::Open | LambdaResultConstraint::CallOwned => {
                self.report_valueless_exits_in_tail_literal(lambda, body, tail);
                self.semantic_lambda_result(body, inferred, has_value_returns)
            }
            LambdaResultConstraint::Hinted(hint) => {
                self.report_valueless_exits_in_tail_literal(lambda, body, tail);
                let result = self.semantic_lambda_result(body, inferred, has_value_returns);
                // The hint is the result of the function type this lambda joins with, and the
                // lambda returns what that join returns: the common supertype of the two, which
                // is the hint itself for a value that fits it. A lambda without a value returns
                // `Unit` itself.
                if matches!(result, Ty::Unit | Ty::Nothing | Ty::Error) {
                    result
                } else if self.receiver_is_assignable(result, hint) {
                    hint
                } else {
                    // Where the two only share an intersection (`Int` and `String`), the lambda
                    // keeps its own result, as kotlinc does.
                    super::conditional_branch::common_value_supertype(self, hint, result)
                        .filter(|join| !matches!(join.non_null().kind(), TyKind::Intersection(_)))
                        .unwrap_or(result)
                }
            }
        }
    }

    /// The result a lambda contributes to generic inference. With no value-bearing `return`, the
    /// result is its tail value, and when that expression proves an intersection which is the
    /// same value as the denotable `inferred` view, the intersection is the lower bound the
    /// solver sees. Returns join through their denotable types only, so they keep the view.
    fn semantic_lambda_result(&self, body: ExprId, inferred: Ty, has_value_returns: bool) -> Ty {
        let tail = super::conditional_branch::branch_value_expression(self.file, body);
        match self.inferred_expression_intersection_fact(tail) {
            Some(fact)
                if !has_value_returns
                    && fact.parts.len() > 1
                    && fact.selected_result == inferred =>
            {
                Ty::intersection(&fact.parts)
            }
            _ => inferred,
        }
    }

    /// Apply a selected lambda's result constraint to a tail expression or labelled exit.
    pub(super) fn expect_lambda_value(
        &mut self,
        lambda: ExprId,
        value: ExprId,
        expected: Ty,
        actual: Ty,
    ) {
        let produced = if actual == Ty::Null {
            Ty::nullable(Ty::Nothing)
        } else {
            actual
        };
        if self.lambda_returns.contextual_java_sam_constructor == Some(lambda)
            && produced.is_nullable()
            && !expected.admits_null()
            && self.receiver_is_assignable(produced.non_null(), expected)
        {
            if let Some(report) = self.argument_mismatch_message(expected, produced) {
                self.diags.report_error(self.span(value), report);
            }
        } else {
            self.expect_assignable(expected, actual, self.span(value), "return");
        }
    }

    /// Check a lambda result at the terminal expression that semantically owns it.
    pub(super) fn expect_lambda_result(&mut self, body: ExprId, expected: Ty, actual: Ty) {
        let result = super::conditional_branch::branch_value_expression(self.file, body);
        self.expect_assignable(expected, actual, self.span(result), "return");
    }

    /// Move a selected SAM's open-result mismatch from the whole argument to the lambda result
    /// expression that semantically owns it. Inputs must already be the selected SAM shape; the
    /// result stays open so a terminal generic producer retains its independent inference error.
    pub(super) fn report_open_sam_lambda_result_mismatch(
        &mut self,
        scope: &CheckerScope<'_>,
        argument: ExprId,
        function: Ty,
        sam: &crate::symbol_resolver::SamSignature,
    ) -> bool {
        if Self::type_is_lexically_fixed(scope, sam.ret) {
            return false;
        }
        let TyKind::Fun(signature) = function.kind() else {
            return false;
        };
        if signature.params.len() != sam.params.len()
            || signature
                .params
                .iter()
                .zip(sam.argument_parameters())
                .any(|(&checked, expected)| !same_enhanced_sam_input(checked, expected))
            || signature.context_count != sam.context_count
            || signature.has_receiver != sam.has_receiver
            || signature.suspend != sam.suspend
        {
            return false;
        }
        let Expr::Lambda { body, .. } = self.file.expr(argument) else {
            return false;
        };
        let open_formals = self.publish_open_result_formals(scope, sam.ret);
        self.expect_lambda_result(*body, sam.ret, signature.ret);
        self.restore_type_parameter_owners(open_formals);
        true
    }

    /// Whether the lambda being checked is written where a call's argument goes.
    fn lambda_is_call_argument(&self) -> bool {
        // The lambda's own frame, when it has one, sits above the expression it is written in.
        let mut frames = self
            .conditional_flow
            .expectation_frames
            .iter()
            .rev()
            .peekable();
        if frames
            .peek()
            .is_some_and(|frame| matches!(self.file.expr(frame.expression()), Expr::Lambda { .. }))
        {
            frames.next();
        }
        frames.next().is_some_and(|parent| {
            matches!(
                self.file.expr(parent.expression()),
                Expr::Call { .. } | Expr::SafeCall { .. }
            )
        })
    }

    fn check_lambda_body(
        &mut self,
        scope: &CheckerScope<'_>,
        body: ExprId,
        coerce_return_to_unit: bool,
        result_constraint: LambdaResultConstraint,
    ) -> Ty {
        if coerce_return_to_unit {
            let result = super::conditional_branch::branch_value_expression(self.file, body);
            let inserted = self.lambda_returns.unit_coerced_tails.insert(result);
            let mut values = Vec::new();
            super::conditional_branch::unit_expected_values(self.file, result, &mut values);
            values.retain(|&value| self.lambda_returns.declared_unit_values.insert(value));
            let tail = self.expr_statement(scope, body);
            for value in values {
                self.lambda_returns.declared_unit_values.remove(&value);
            }
            if inserted {
                self.lambda_returns.unit_coerced_tails.remove(&result);
            }
            let bound = super::postponed_constraints::unit_coerced_tail_bound(tail, |tail| {
                self.postponed_call_mentions(tail)
            });
            if let Some(bound) = bound {
                self.expect_assignable(bound, tail, self.span(result), "return");
            }
            return match tail {
                Ty::Nothing => Ty::Nothing,
                Ty::Error => Ty::Error,
                _ => Ty::Unit,
            };
        }
        match result_constraint {
            LambdaResultConstraint::Fixed(expected) => {
                if self.lambda_returns.variable_result_bodies.contains(&body) {
                    self.expected_provenance.upper_bound = true;
                    self.expr_expected(scope, body, expected)
                } else if self.lambda_is_call_argument() {
                    // A lambda handed to a call leaves its result to that call's inference, as
                    // kotlinc checks the body against a variable it has not closed: a literal arm
                    // still adapts to its sibling. Only a lambda checked against a declared
                    // function type closes it.
                    self.expr_declared_open_bound(scope, body, expected)
                } else {
                    self.expr_declared(scope, body, expected)
                }
            }
            LambdaResultConstraint::Bounded(expected) => {
                self.with_bounded_literals(body, |checker| {
                    if checker
                        .lambda_returns
                        .variable_result_bodies
                        .contains(&body)
                    {
                        checker.expected_provenance.upper_bound = true;
                        checker.expr_expected(scope, body, expected)
                    } else {
                        checker.expr_declared_open_bound(scope, body, expected)
                    }
                })
            }
            // The hint is only the other function type's result, which a literal does not adopt:
            // the lambda returns `Int` and the two function types join.
            LambdaResultConstraint::Hinted(_)
                if matches!(
                    self.file
                        .expr(super::conditional_branch::branch_value_expression(
                            self.file, body
                        )),
                    Expr::IntLit(_)
                ) =>
            {
                self.expr(scope, body)
            }
            LambdaResultConstraint::Hinted(hint) if hint != Ty::Unit => {
                self.expected_provenance.lower_bound = true;
                self.expr_expected(scope, body, hint)
            }
            LambdaResultConstraint::Open
            | LambdaResultConstraint::CallOwned
            | LambdaResultConstraint::Hinted(_) => self.expr(scope, body),
        }
    }

    /// Install the exact return scope for one lambda while checking its body. The explicit literal
    /// label wins over the call-site's implicit label. Anonymous functions also own bare returns;
    /// ordinary lambdas leave bare returns targeted at the enclosing function.
    pub(super) fn with_lambda_return_scope<R>(
        &mut self,
        scope: &CheckerScope<'_>,
        e: ExprId,
        body: ExprId,
        implicit_label: Option<&str>,
        mut result_constraint: LambdaResultConstraint,
        check: impl FnOnce(&mut Self, LambdaResultConstraint) -> R,
    ) -> R {
        let label = self
            .file
            .lambda_labels
            .get(&e.0)
            .map(String::as_str)
            .or(implicit_label)
            .map(str::to_string);
        // Only a lambda whose selected parameter inlines it runs in the caller's frame. Any other
        // lambda (no call argument, or one no selected inline parameter took) has kotlinc's
        // `InlineStatus.Unknown`, which does not allow a return to leave through it.
        let inlined_argument = self.argument_lambda_inlining.get(&e) == Some(&true);
        if let Some(reference) = self.file.anon_fun_ret.get(&e.0).cloned() {
            result_constraint = LambdaResultConstraint::Fixed(self.type_ref_ty(scope, &reference));
        }
        let frame = self.lambda_returns.enter_lambda(
            e,
            body,
            label.clone(),
            result_constraint,
            inlined_argument,
        );
        crate::trace_compiler!(
            "resolve",
            "lambda return scope enter expression={e:?} label={label:?}"
        );
        let anonymous = self.file.anon_fun_lambdas.contains(&e.0);
        // A lambda is a control-flow boundary — EXCEPT an inlined one. Since Kotlin 2.2
        // (`BreakContinueInInlineLambdas`, default-on at the 2.4 language level krusty targets) a
        // `break`/`continue` inside an inline lambda targets the enclosing loop, because the body is
        // spliced into it. `allow_lambda_mutation` is set from the callee's `is_inline` and brackets
        // this body check, and it means exactly "this body is inlined into the caller's frame" — the
        // same property that makes the jump legal.
        let inlined = self.allow_lambda_mutation;
        let outer_loop_labels = if inlined {
            self.loop_labels.clone()
        } else {
            std::mem::take(&mut self.loop_labels)
        };
        let outer_loop_depth = if inlined {
            self.loop_depth
        } else {
            std::mem::replace(&mut self.loop_depth, 0)
        };
        let saved = anonymous.then(|| {
            let declared = self.file.anon_fun_ret.get(&e.0).cloned();
            let ret = match declared {
                Some(reference) => self.type_ref_ty(scope, &reference),
                None => Ty::Unit,
            };
            let state = (
                self.ret_ty,
                self.return_allowed,
                self.lambda_returns
                    .replace_bare_target(ReturnTarget::Lambda(e)),
            );
            self.ret_ty = ret;
            self.return_allowed = true;
            state
        });
        // Suppressing receiver accounting is scoped to the immediate expression evaluated at an
        // anonymous object's construction site. A non-inline lambda is a later execution/capture
        // boundary: receiver selections in its body must be retained by that closure (and by any
        // parser-hoisted anonymous constructor that carries the closure). An inline lambda remains
        // part of the surrounding expression and therefore keeps the suppression.
        let previous_capture_accounting = (!inlined)
            .then(|| std::mem::replace(&mut self.suppress_receiver_capture_accounting, false));
        let out = check(self, result_constraint);
        if let Some(previous) = previous_capture_accounting {
            self.suppress_receiver_capture_accounting = previous;
        }
        if let Some((ret_ty, return_allowed, bare_return_target)) = saved {
            self.ret_ty = ret_ty;
            self.return_allowed = return_allowed;
            self.lambda_returns.replace_bare_target(bare_return_target);
        }
        self.loop_labels = outer_loop_labels;
        self.loop_depth = outer_loop_depth;
        self.lambda_returns.leave_lambda(e, frame);
        crate::trace_compiler!(
            "resolve",
            "lambda return scope exit expression={e:?} label={label:?}"
        );
        out
    }
}

impl Checker<'_> {
    /// Report each `return@suspend` that leaves a lambda only through the implicit label of the
    /// built-in `suspend` call it is passed to (`RETURN_FOR_BUILT_IN_SUSPEND`).
    pub(super) fn report_returns_to_builtin_suspend(&mut self) {
        let mut returns: Vec<(ExprId, Span)> = self
            .lambda_returns
            .implicit_label_returns
            .values()
            .copied()
            .collect();
        returns.sort_by_key(|(_, span)| span.lo);
        for (lambda, span) in returns {
            let passed_to_builtin_suspend = self.resolved_calls.iter().any(|(call, resolved)| {
                matches!(self.file.expr(*call), Expr::Call { args, .. } if args.contains(&lambda))
                    && matches!(resolved, super::ResolvedCall::TopLevel(top_level)
                        if super::suspend_call_forms::is_built_in_suspend(&top_level.callable))
            });
            if passed_to_builtin_suspend {
                self.diags.report_error(
                    span,
                    crate::diagnostic_wording::return_for_built_in_suspend(),
                );
            }
        }
    }

    /// Report a `return@label` whose label denotes no enclosing lambda.
    ///
    /// The reference compiler words this `unresolved label.` and covers the `@label` rather than
    /// the `return` keyword, for an unknown name and for a name whose lambda does not enclose the
    /// return alike. The label's span is the parser's record; without it the only position available
    /// is the whole statement or expression, which underlines the wrong thing.
    pub(super) fn report_unresolved_statement_label(&mut self, statement: StmtId) {
        let span = self
            .file
            .return_label_spans
            .statement(statement)
            .unwrap_or(self.file.stmt_spans[statement.0 as usize]);
        self.diags
            .report_error(span, crate::diagnostic_wording::unresolved_label());
    }

    /// Report a `this@label` that names no enclosing receiver. kotlinc words it `unresolved label.`
    /// and anchors it on the `@label` that follows `this`, like an unresolved `return@label`.
    pub(super) fn report_unresolved_this_label(&mut self, expression: ExprId, label: &str) {
        let written = self.span(expression);
        let at = written.lo + "this".len() as u32;
        let span = Span::new(at, at + 1 + label.len() as u32);
        self.diags
            .report_error(span, crate::diagnostic_wording::unresolved_label());
    }

    /// The same in expression position (`x ?: return@Missing`), which reaches the checker through a
    /// different site and so carries its own span.
    pub(super) fn report_unresolved_expression_label(&mut self, expression: ExprId) {
        let span = self
            .file
            .return_label_spans
            .expression(expression)
            .unwrap_or(self.span(expression));
        self.diags
            .report_error(span, crate::diagnostic_wording::unresolved_label());
    }
}

/// Merge the bindings the call's expected result implies into `bindings`, never replacing one that
/// is already there. Returns the variables that bound alone: no argument solved them, so the
/// expected type is only an upper constraint on what the lambdas producing them return.
pub(super) fn merge_expected_result_bindings(
    bindings: &mut crate::symbol_resolver::GSigBinds,
    argument_inferred: Option<&crate::symbol_resolver::GSigBinds>,
    expected: impl IntoIterator<Item = (crate::types::TyParamName, Ty)>,
) -> Vec<crate::types::TyParamName> {
    let mut expected_only = Vec::new();
    for (formal, actual) in expected {
        if let std::collections::hash_map::Entry::Vacant(entry) = bindings.entry(formal) {
            if !argument_inferred.is_some_and(|inferred| inferred.contains_key(formal.as_str())) {
                expected_only.push(formal);
            }
            entry.insert(actual);
        }
    }
    expected_only
}

impl Checker<'_> {
    pub(super) fn check_lambda_with_open_function_type_labeled(
        &mut self,
        scope: &CheckerScope<'_>,
        e: ExprId,
        signature: &'static crate::types::FnSig,
        has_receiver: bool,
        label: Option<&str>,
    ) -> Ty {
        self.check_lambda_with_function_type_and_params_mode_labeled(
            scope,
            e,
            super::FunctionLambdaShape {
                signature,
                specialized_params: &signature.params,
                has_receiver,
                result_constraint: LambdaResultConstraint::Open,
            },
            label,
        )
    }

    pub(super) fn check_lambda_with_fixed_function_type_and_params_labeled(
        &mut self,
        scope: &CheckerScope<'_>,
        e: ExprId,
        signature: &'static crate::types::FnSig,
        specialized_params: &[Ty],
        has_receiver: bool,
        label: Option<&str>,
    ) -> Ty {
        self.check_lambda_with_function_type_and_params_mode_labeled(
            scope,
            e,
            super::FunctionLambdaShape {
                signature,
                specialized_params,
                has_receiver,
                result_constraint: LambdaResultConstraint::Fixed(signature.ret),
            },
            label,
        )
    }

    /// The function type `expected` gives the parameters of the lambda literal `lambda`, which
    /// writes the names `params`. A lower bound only supplies the parameters a lambda leaves
    /// untyped, so a literal it does not fit is checked on its own.
    pub(super) fn lambda_literal_function_type(
        &self,
        lambda: ExprId,
        params: &[String],
        expected: Option<Ty>,
    ) -> Option<&'static crate::types::FnSig> {
        let expected = self.declared_function_semantic_type(expected?);
        let TyKind::Fun(signature) = expected.non_null().kind() else {
            return None;
        };
        let fits = !self.checking_under_lower_bound()
            || !self.file.lambda_param_types.contains_key(&lambda.0)
                && (params.len() == signature.params.len()
                    || params.is_empty() && signature.params.len() <= 1);
        fits.then_some(signature)
    }

    /// The constraint the result `result` of a lambda literal's expected function type puts on its
    /// body. A result that mentions only the enclosing declarations' own type parameters is as
    /// fixed as a concrete one; only a callee's open formal leaves it to inference.
    pub(super) fn function_result_constraint(
        &self,
        scope: &CheckerScope<'_>,
        result: Ty,
    ) -> LambdaResultConstraint {
        if self.checking_under_lower_bound() {
            LambdaResultConstraint::Hinted(result)
        } else if Self::type_is_lexically_fixed(scope, result) {
            LambdaResultConstraint::Fixed(result)
        } else {
            LambdaResultConstraint::Open
        }
    }

    /// Check a lambda against the result its selected parameter fixes. A result that only the
    /// call's expected type bounded stays a bound: the body is hinted by it, and what it returns
    /// is not asserted against it here.
    pub(super) fn check_lambda_against_expected_result(
        &mut self,
        scope: &CheckerScope<'_>,
        lambda: ExprId,
        (signature, has_receiver, bounded): (&'static crate::types::FnSig, bool, bool),
        label: Option<&str>,
    ) -> Ty {
        self.check_lambda_with_function_type_and_params_mode_labeled(
            scope,
            lambda,
            super::FunctionLambdaShape {
                signature,
                specialized_params: &signature.params,
                has_receiver,
                result_constraint: self.lambda_result_constraint(
                    scope,
                    lambda,
                    signature.ret,
                    bounded,
                ),
            },
            label,
        )
    }

    /// A lambda literal against the complete function type its call's shape fixed, with the inputs
    /// the shape specialized. `bounded` holds, per source argument, which of those results only the
    /// call's expected type fixed: those stay bounds, as in
    /// [`Self::check_lambda_against_expected_result`].
    pub(super) fn check_shaped_lambda_literal(
        &mut self,
        scope: &CheckerScope<'_>,
        lambda: ExprId,
        (signature, specialized_params): (&'static crate::types::FnSig, &[Ty]),
        (shape, argument, call): (
            Option<&crate::symbol_resolver::LambdaCallShape>,
            usize,
            ExprId,
        ),
        label: Option<&str>,
    ) -> Ty {
        // A delegate re-checked under its `getValue` receiver type has that type fix its lambda's
        // result, so no result stays a bound there.
        let bounded = self.delegate_receiver_expectation != Some(call)
            && shape
                .and_then(|shape| shape.bounded_results.as_ref())
                .is_some_and(|bounded| bounded.get(argument) == Some(&true));
        if !bounded {
            return self.check_lambda_with_fixed_function_type_and_params_labeled(
                scope,
                lambda,
                signature,
                specialized_params,
                signature.has_receiver,
                label,
            );
        }
        let result_constraint = self.lambda_result_constraint(scope, lambda, signature.ret, true);
        self.check_lambda_with_function_type_and_params_mode_labeled(
            scope,
            lambda,
            super::FunctionLambdaShape {
                signature,
                specialized_params,
                has_receiver: signature.has_receiver,
                result_constraint,
            },
            label,
        )
    }

    /// Check the lambda argument `lambda` of an extension call against the parameter it was
    /// shaped for. The parameter's function type, when it has the lambda's arity and a settled result, is
    /// the lambda's whole expectation: a lambda its body returns takes its receiver and parameters from the
    /// result. Without such a type only the parameter types shape the lambda.
    pub(super) fn check_lambda_against_selected_parameter(
        &mut self,
        scope: &CheckerScope<'_>,
        (lambda, receiver, parameters, expected): (ExprId, Option<Ty>, &[Ty], Option<Ty>),
        site: (
            Option<&crate::symbol_resolver::LambdaCallShape>,
            usize,
            ExprId,
        ),
        label: &str,
    ) -> Ty {
        match expected.map(|ty| ty.non_null().kind()) {
            Some(TyKind::Fun(signature))
                if signature.params.len() == parameters.len()
                    && signature.has_receiver == receiver.is_some()
                    && !signature.ret.mentions_ty_param()
                    && !signature.ret.mentions_pending()
                    && !signature.ret.mentions_error() =>
            {
                self.check_shaped_lambda_literal(
                    scope,
                    lambda,
                    (signature, parameters),
                    site,
                    Some(label),
                )
            }
            _ => match receiver {
                Some(receiver) => self.check_lambda_with_receiver_labeled(
                    scope,
                    lambda,
                    receiver,
                    parameters.get(1..).unwrap_or_default(),
                    Some(label),
                ),
                None => {
                    self.check_lambda_with_types_labeled(scope, lambda, parameters, Some(label))
                }
            },
        }
    }

    /// Check a lambda literal where a function type is expected of its value. A literal that a
    /// lambda with a bounded result returns has that bound as its own expectation, so its result
    /// is bounded too and stays what its body produces.
    pub(super) fn check_literal_under_expected_type(
        &mut self,
        scope: &CheckerScope<'_>,
        lambda: ExprId,
        signature: &'static crate::types::FnSig,
        label: Option<&str>,
    ) -> Ty {
        if !self.checking_under_lower_bound()
            && self.lambda_returns.bounded_literals.contains(&lambda)
            && Checker::type_is_lexically_fixed(scope, signature.ret)
        {
            return self.check_lambda_against_expected_result(
                scope,
                lambda,
                (signature, signature.has_receiver, true),
                label,
            );
        }
        self.check_lambda_with_function_type_labeled(scope, lambda, signature, false, label)
    }

    /// Check `value`, a value a lambda with a bounded result returns: every literal it can produce
    /// is bounded by that result.
    pub(super) fn with_bounded_literals<R>(
        &mut self,
        value: ExprId,
        check: impl FnOnce(&mut Self) -> R,
    ) -> R {
        let mut values = Vec::new();
        crate::ast::terminal_value_expressions(self.file, value, &|_| true, &mut values);
        values.retain(|value| {
            matches!(self.file.expr(*value), Expr::Lambda { .. })
                && self.lambda_returns.bounded_literals.insert(*value)
        });
        let checked = check(self);
        for value in values {
            self.lambda_returns.bounded_literals.remove(&value);
        }
        checked
    }

    /// The constraint a lambda's result takes under `result`. A result that only the call's
    /// expected type bounded stays a bound, as kotlinc 2.5 has it. Through 2.4 kotlinc commits
    /// the body's result to that bound only when the result is a bare name that the expected
    /// type itself resolves; every other bounded result keeps the lambda's own type there too.
    pub(super) fn lambda_result_constraint(
        &self,
        scope: &CheckerScope<'_>,
        lambda: ExprId,
        result: Ty,
        bounded: bool,
    ) -> LambdaResultConstraint {
        let commits = self
            .file
            .language
            .reference
            .has(crate::kotlin_version::Quirk::LambdaResultCommitsToExpectedBound)
            && self.lambda_result_is_resolved_from(scope, lambda, result);
        if bounded && self.checking_under_lower_bound() {
            LambdaResultConstraint::Hinted(result)
        } else if bounded && !commits {
            LambdaResultConstraint::Bounded(result)
        } else {
            LambdaResultConstraint::Fixed(result)
        }
    }

    /// Whether the lambda's result expression is a bare name that only `expected` resolves.
    fn lambda_result_is_resolved_from(
        &self,
        scope: &CheckerScope<'_>,
        lambda: ExprId,
        expected: Ty,
    ) -> bool {
        let Expr::Lambda { body, .. } = self.file.expr(lambda) else {
            return false;
        };
        let result = super::conditional_branch::branch_value_expression(self.file, *body);
        match self.file.expr(result) {
            Expr::Name(name) => self.context_sensitive_name_matches(scope, name, expected),
            _ => false,
        }
    }
}

/// The formals only the call's expected type solved: its own and the selected lambda shape's.
pub(super) fn expected_only_formals_of(
    own: &[crate::types::TyParamName],
    shape: Option<&crate::symbol_resolver::LambdaCallShape>,
) -> Vec<crate::types::TyParamName> {
    own.iter()
        .copied()
        .chain(
            shape
                .into_iter()
                .flat_map(|shape| shape.expected_only_formals.iter().copied()),
        )
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nested_lambda_scope_restores_targets_and_expectations() {
        let outer = ExprId(1);
        let inner = ExprId(2);
        let mut scopes = LambdaReturnScopes::default();
        let outer_frame = scopes.enter_lambda(
            outer,
            ExprId(11),
            Some("scope".into()),
            LambdaResultConstraint::Fixed(Ty::String),
            true,
        );
        assert_eq!(
            scopes.target(Some("scope")),
            Some(ReturnTarget::Lambda(outer))
        );
        assert_eq!(scopes.expected_type(outer), Some(Ty::String));

        let inner_frame = scopes.enter_lambda(
            inner,
            ExprId(12),
            Some("scope".into()),
            LambdaResultConstraint::Fixed(Ty::Int),
            true,
        );
        assert_eq!(
            scopes.target(Some("scope")),
            Some(ReturnTarget::Lambda(inner))
        );
        scopes.leave_lambda(inner, inner_frame);

        assert_eq!(
            scopes.target(Some("scope")),
            Some(ReturnTarget::Lambda(outer))
        );
        assert_eq!(scopes.expected_type(inner), None);
        scopes.leave_lambda(outer, outer_frame);
        assert_eq!(scopes.target(Some("scope")), None);
        assert_eq!(scopes.expected_type(outer), None);
    }

    #[test]
    fn a_return_may_leave_only_through_inlined_lambdas() {
        let inlined = ExprId(1);
        let stored = ExprId(2);
        let mut scopes = LambdaReturnScopes::default();
        let inlined_frame = scopes.enter_lambda(
            inlined,
            ExprId(11),
            Some("plain".into()),
            LambdaResultConstraint::Open,
            true,
        );
        assert!(!scopes.leaves_its_frame(ReturnTarget::Function));

        let stored_frame = scopes.enter_lambda(
            stored,
            ExprId(12),
            Some("kept".into()),
            LambdaResultConstraint::Open,
            false,
        );
        assert!(scopes.leaves_its_frame(ReturnTarget::Function));
        assert!(scopes.leaves_its_frame(ReturnTarget::Lambda(inlined)));
        assert!(!scopes.leaves_its_frame(ReturnTarget::Lambda(stored)));
        scopes.leave_lambda(stored, stored_frame);

        assert!(!scopes.leaves_its_frame(ReturnTarget::Function));
        scopes.leave_lambda(inlined, inlined_frame);
    }

    #[test]
    fn same_label_exits_follow_the_resolved_lambda_and_do_not_leak() {
        let outer = ExprId(1);
        let inner = ExprId(2);
        let outer_body = ExprId(11);
        let inner_body = ExprId(12);
        let mut scopes = LambdaReturnScopes::default();
        let outer_frame = scopes.enter_lambda(
            outer,
            outer_body,
            Some("label".into()),
            LambdaResultConstraint::Open,
            true,
        );

        let inner_frame = scopes.enter_lambda(
            inner,
            inner_body,
            Some("label".into()),
            LambdaResultConstraint::Open,
            true,
        );
        let ReturnTarget::Lambda(resolved) = scopes.target(Some("label")).unwrap() else {
            panic!("the inner label resolves to a lambda");
        };
        assert_eq!(resolved, inner);
        scopes.record_lambda_exit(resolved, true);
        assert_eq!(
            scopes.open_body_has_only_valueless_exits(inner_body),
            Some(inner)
        );
        assert_eq!(scopes.open_body_has_only_valueless_exits(outer_body), None);
        scopes.record_lambda_exit(outer, false);

        scopes.leave_lambda(inner, inner_frame);
        assert_eq!(scopes.open_body_has_only_valueless_exits(outer_body), None);
        scopes.leave_lambda(outer, outer_frame);
        assert_eq!(scopes.open_body_has_only_valueless_exits(outer_body), None);
    }
}
