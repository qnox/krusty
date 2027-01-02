//! Conditional-result joining and branch-value discovery.

use super::{Checker, CheckerScope, Wanted};
pub(super) use crate::ast::terminal_value_expressions;
use crate::ast::{Expr, ExprId, File, Stmt};
use crate::diag::Span;
use crate::fx_hash::HashMap;
use crate::integer_constant::IntegerConstant;
use crate::libraries::GenericSig;
use crate::symbol_resolver::CallArgKind;
use crate::types::{Ty, TyKind};

/// Return an outer expectation only when it is a fixed type in this lexical scope.
///
/// A pending variable owned by the surrounding call cannot constrain a branch. A caller-owned
/// type parameter can: it is a stable semantic identity at this call site.
pub(super) fn usable_expected(scope: &CheckerScope<'_>, expected: Option<Ty>) -> Option<Ty> {
    expected
        .filter(|ty| *ty != Ty::Error && !ty.mentions_pending())
        .filter(|ty| Checker::type_is_lexically_fixed(scope, *ty))
}

/// Retype integer-constant branches to the non-null primitive of the other branches.
///
/// A conditional with no expected type still adapts a constant that fits: `0` beside a `Long` is
/// `Long`, `0` beside a `Byte` is `Byte`, and `0u` beside a `ULong` is `ULong`. Branches that are
/// all integer constants stay constants, so `if (c) 1 else 2` remains `Int`. A constant that does
/// not fit, or a non-constant of another primitive, is left unchanged.
pub(super) fn integer_constant_branch_types(
    checker: &Checker<'_>,
    branches: &[(ExprId, Ty)],
) -> Vec<Ty> {
    let constants = branches
        .iter()
        .map(|(expression, _)| checker.integer_constant_provenance(*expression))
        .collect::<Vec<_>>();
    let types = branches.iter().map(|(_, ty)| *ty).collect::<Vec<_>>();
    let Some(target) = integer_constant_sibling_primitive(checker, &types, &constants) else {
        return types;
    };
    types
        .into_iter()
        .zip(constants)
        .map(|(ty, constant)| if constant.is_some() { target } else { ty })
        .collect()
}

/// [`integer_constant_branch_types`] for the branches of `conditional`, which keep their own types
/// where kotlinc fixes them against a declared expectation that is no number primitive.
///
/// `val n: Number = if (c) 1 else 2L` types its `1` as `Int`: the declared upper bound closes the
/// conditional's type variable before a sibling's `Long` can pull the literal along. A declared
/// `Long` or `Long?` still does, and so does a conditional with no declaration (`if (c) 1 else 2L`
/// is `Long`; so is the same conditional as a call argument).
pub(super) fn adapted_branch_types(
    checker: &Checker<'_>,
    scope: &CheckerScope<'_>,
    (conditional, expected): (ExprId, Option<Ty>),
    branches: &[(ExprId, Ty)],
) -> Vec<Ty> {
    if declared_expectation_keeps_literals(checker, scope, conditional, expected) {
        return branches.iter().map(|(_, ty)| *ty).collect();
    }
    integer_constant_branch_types(checker, branches)
}

fn declared_expectation_keeps_literals(
    checker: &Checker<'_>,
    scope: &CheckerScope<'_>,
    conditional: ExprId,
    expected: Option<Ty>,
) -> bool {
    // The conditional's own expectation is a declaration that closes its result against the
    // bound, unless a call still owns the variable the bound constrains.
    let declared = checker
        .conditional_flow
        .expectation_frames
        .last()
        .is_some_and(|frame| {
            frame.expression == conditional
                && (frame.declared
                    // A conditional handed the declaration keeps its arms' types; an elvis
                    // handed it types its fallback against its left operand as a call does.
                    || (frame.inherited
                        && !matches!(checker.file.expr(conditional), Expr::Elvis { .. })))
                && !frame.open_bound
        });
    let Some(expected) = usable_expected(scope, expected).filter(|_| declared) else {
        return false;
    };
    let target = expected.non_null();
    !(target.is_numeric_or_char() || target == Ty::Boolean || target.is_unsigned())
}

/// The primitive every integer-constant branch fits, taken from the non-constant branches.
fn integer_constant_sibling_primitive(
    checker: &Checker<'_>,
    types: &[Ty],
    constants: &[Option<IntegerConstant>],
) -> Option<Ty> {
    let mut concrete = None;
    for (ty, constant) in types.iter().zip(constants) {
        if constant.is_some() {
            continue;
        }
        concrete = Some(match concrete {
            None => *ty,
            Some(so_far) => checker.semantic_common_supertype(so_far, *ty)?,
        });
    }
    let target = concrete?.non_null();
    let fits = constants.iter().all(|constant| {
        let Some(constant) = constant else {
            return true;
        };
        let natural = match constant {
            IntegerConstant::Signed(_)
            | IntegerConstant::DivisionByZero
            | IntegerConstant::ExplicitCall => Ty::Int,
            IntegerConstant::Unsigned(_) => Ty::UInt,
        };
        CallArgKind::integer_constant(natural, *constant).adapts_integer_literal_to(target)
    });
    let has_constant = constants.iter().any(Option::is_some);
    (fits && has_constant).then_some(target)
}

/// One conditional branch's value expression and the type it produced.
pub(super) struct BranchValue {
    pub(super) expression: ExprId,
    pub(super) ty: Ty,
}

/// Adapt integer-constant branches, then join the pair the way `if` and elvis do.
pub(super) fn join_adapted_branches(
    checker: &mut Checker<'_>,
    scope: &CheckerScope<'_>,
    expected: Option<Ty>,
    left: BranchValue,
    right: BranchValue,
    expression: ExprId,
) -> Ty {
    let facets = checker.branch_join_facets(
        scope,
        &[(left.expression, left.ty), (right.expression, right.ty)],
    );
    let adapted = adapted_branch_types(
        checker,
        scope,
        (expression, expected),
        &[(left.expression, facets[0]), (right.expression, facets[1])],
    );
    // A constant conditional that took its sibling's primitive adapts its own leaves.
    for (branch, adapted) in [(left, adapted[0]), (right, adapted[1])] {
        if adapted != branch.ty && adapted.is_numeric() {
            checker.adapt_constant_conditional_leaves(scope, branch.expression, adapted);
        }
    }
    join_types(checker, scope, expected, adapted[0], adapted[1], expression)
}

/// Replace a `try` result when an integer constant was adapted to a sibling primitive.
///
/// The provisional result is the per-catch join. Adaptation re-joins only when a constant branch
/// changed, and that second join uses [`try_branch_join`] so a non-constant primitive disagreement
/// keeps the lenient result.
pub(super) fn adapted_try_result(
    checker: &Checker<'_>,
    value_required: bool,
    branches: &[(ExprId, Ty)],
    provisional: Ty,
) -> Ty {
    let adapted = integer_constant_branch_types(checker, branches);
    let changed = adapted
        .iter()
        .zip(branches.iter())
        .any(|(adapted_ty, (_, original))| *adapted_ty != *original);
    if !changed {
        return provisional;
    }
    adapted
        .into_iter()
        .reduce(|left, right| try_branch_join(checker, value_required, left, right))
        .unwrap_or(provisional)
}

/// The single common-supertype join for two values that reach one program point: conditional
/// branch results and the alternatives of a smart cast (`is A, is B`) both use it.
pub(super) fn common_value_supertype(checker: &Checker<'_>, left: Ty, right: Ty) -> Option<Ty> {
    checker.semantic_common_supertype(left, right)
}

/// The type of a conditional whose primitive value a declaration expects as that primitive's
/// nullable form: kotlinc types the whole `if`, `when` or `try` as the declared `Int?`, so each
/// branch produces a boxed value. A wider or an inferred expectation leaves the branches' type,
/// and so does a lambda's result, which the lambda's return converts. An elvis keeps the type of
/// its operands.
fn nullable_primitive_result(declared: Option<Ty>, result: Ty) -> Ty {
    match declared {
        Some(declared)
            if !result.is_reference()
                && declared.is_nullable()
                && declared.non_null() == result =>
        {
            declared
        }
        _ => result,
    }
}

/// Join the values produced by two conditional branches.
///
/// A fixed outer expectation is a representable upper bound when both branches satisfy it. This
/// matters when their exact Kotlin common type is an intersection that [`Ty`] deliberately does
/// not synthesize. `if`, `when`, elvis and `try` all share this rule.
pub(super) fn join_types(
    checker: &mut Checker<'_>,
    scope: &CheckerScope<'_>,
    expected: Option<Ty>,
    left: Ty,
    right: Ty,
    expression: ExprId,
) -> Ty {
    let span = checker.span(expression);
    let semantic_join = common_value_supertype(checker, left, right);
    if left != Ty::Nothing && right != Ty::Nothing {
        if let Some(expected) = usable_expected(scope, expected) {
            if semantic_join.is_some_and(|joined| checker.receiver_is_assignable(joined, expected))
            {
                return semantic_join.expect("checked semantic join");
            }
            if checker.receiver_is_assignable(left, expected)
                && checker.receiver_is_assignable(right, expected)
            {
                return expected;
            }
        }
    }
    semantic_join.unwrap_or_else(|| checker.join(left, right, span))
}

/// Fold conditional results in source order behind the conditional-typing boundary. A declared
/// expectation stands in for an intersection [`Ty`] does not synthesize, as it does for `if`.
///
/// `resolve.rs` owns expression dispatch; the common-supertype policy and its declared-expectation
/// handling belong here with the other conditional result rules.
pub(super) fn join_results(
    checker: &mut Checker<'_>,
    scope: &CheckerScope<'_>,
    (conditional, expected): (ExprId, Option<Ty>),
    results: impl IntoIterator<Item = (Ty, ExprId)>,
) -> Option<Ty> {
    let results = results.into_iter().collect::<Vec<_>>();
    let facets = checker.branch_join_facets(
        scope,
        &results
            .iter()
            .map(|(ty, expression)| (*expression, *ty))
            .collect::<Vec<_>>(),
    );
    let results = facets
        .into_iter()
        .zip(results)
        .map(|(facet, (_, expression))| (facet, expression))
        .collect::<Vec<_>>();
    let adapted = adapted_branch_types(
        checker,
        scope,
        (conditional, expected),
        &results
            .iter()
            .map(|(ty, expression)| (*expression, *ty))
            .collect::<Vec<_>>(),
    );
    results
        .into_iter()
        .zip(adapted)
        .fold(None, |result, ((_, expression), ty)| {
            Some(match result {
                Some(current) => join_types(checker, scope, expected, current, ty, expression),
                None => ty,
            })
        })
}

/// Join a `try`'s body and catch types where [`join_types`] does not apply: the `try` is a
/// statement, or a value-position one has a primitive branch.
///
/// A diverging (`Nothing`) branch drops out. Two values of the SAME class with differing type
/// arguments (`List<Backup>` from the body vs `List<Nothing>` from a bare `emptyList()` catch) merge
/// to that class with erased arguments (`List<*>`), assignable to a declared `List<Backup>` return.
/// Branches that otherwise disagree give their common supertype where the value is discarded, as
/// kotlinc's FIR types every `try` (`try { sb.append(x) } catch (e: E) { println(e) }` is `Any`);
/// the JVM backend decides from that type whether the `try` holds a result temporary. A statement
/// `try` is not otherwise constrained. Integer-constant branches are adapted to a sibling primitive
/// before this function runs, so `try { longValue } catch (e: Exception) { 0 }` arrives as `Long`
/// on every branch and the backend widens the stored value. A value-position disagreement that is
/// not that adaptation keeps the lenient `Unit`: an `Int` expression beside a `Long` has no single
/// primitive the backend can widen both branches to.
pub(super) fn try_branch_join(
    checker: &Checker<'_>,
    value_required: bool,
    left: Ty,
    right: Ty,
) -> Ty {
    match (left.kind(), right.kind()) {
        _ if left == right => left,
        (TyKind::Nothing, _) => right,
        (_, TyKind::Nothing) => left,
        (TyKind::Obj(a, _), TyKind::Obj(b, _)) if a == b => Ty::obj_name(a),
        _ if value_required => Ty::Unit,
        _ => common_value_supertype(checker, left, right).unwrap_or(Ty::Unit),
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum ConditionalAssignmentFlow {
    PreserveJoined,
    DeclaredOnly,
}

/// Resolve a standalone conditional's (`if`, `when`, `try`, elvis) result type when a declared
/// expectation fixes its branches (see [`Checker::expectation_fixes_branches`]).
///
/// In kotlinc K2, a standalone conditional checked under a declared non-`Any`/`Any?`
/// expectation `E` (`val x: E = …`, `x = …`, `return …`, lambda body with fixed result `E`)
/// completes at `E` when its joined branch type is assignable to `E`, while assignment
/// dataflow still narrows the target from the branches' own joined type when
/// `assignment_flow` is [`ConditionalAssignmentFlow::PreserveJoined`].
pub(super) fn declared_conditional_result(
    checker: &mut Checker<'_>,
    expression: ExprId,
    fixed_expected: Option<Ty>,
    joined: Ty,
    assignment_flow: ConditionalAssignmentFlow,
) -> Ty {
    let Some(expected) = fixed_expected else {
        return joined;
    };
    if checker.is_inferred_lambda_result(expression) {
        return joined;
    }
    if matches!(joined, Ty::Nothing | Ty::Error)
        || matches!(expected, Ty::Unit | Ty::Nothing | Ty::Error)
        || joined == expected
        || (joined.is_platform_nullable() && joined.non_null() == expected)
        || (matches!(joined.kind(), TyKind::MutabilityFlexible(_)) && joined.non_null() == expected)
    {
        return joined;
    }
    if !checker.receiver_is_assignable(joined, expected) {
        return joined;
    }
    if assignment_flow == ConditionalAssignmentFlow::PreserveJoined {
        checker
            .conditional_flow
            .joined_types
            .insert(expression, joined);
    }
    if joined.is_platform_nullable() && !expected.admits_null() {
        Ty::platform_nullable(expected)
    } else {
        expected
    }
}

/// Return the expression whose value a conditional branch produces.
///
/// A branch written as a block (`if (c) { … } else { … }`) yields its trailing expression, and it
/// is that expression's call—not the block—that carries the generic signature a sibling branch can
/// rebind. Nested blocks are transparent; a block with no trailing expression produces no value and
/// remains the returned expression.
pub(super) fn branch_value_expression(file: &File, expression: ExprId) -> ExprId {
    let mut current = expression;
    loop {
        let Expr::Block { trailing, .. } = file.expr(current) else {
            return current;
        };
        match trailing {
            Some(trailing) => current = *trailing,
            None => return current,
        }
    }
}

/// The expressions that take the `Unit` expected of `expression`: kotlinc hands it through a
/// block's trailing value, the branches of an `if` or a `when`, and the right side of an elvis. A
/// `try` and the left side of an elvis keep their own types.
pub(super) fn unit_expected_values(file: &File, expression: ExprId, out: &mut Vec<ExprId>) {
    match file.expr(expression) {
        Expr::Block {
            trailing: Some(trailing),
            ..
        } => unit_expected_values(file, *trailing, out),
        Expr::If {
            then_branch,
            else_branch,
            ..
        } => {
            unit_expected_values(file, *then_branch, out);
            if let Some(else_branch) = else_branch {
                unit_expected_values(file, *else_branch, out);
            }
        }
        Expr::When { arms, .. } => {
            for arm in arms {
                unit_expected_values(file, arm.body, out);
            }
        }
        Expr::Elvis { rhs, .. } => unit_expected_values(file, *rhs, out),
        _ => out.push(expression),
    }
}
/// The branch value expressions of a conditional used as a call argument, or `None` when
/// `argument` is not an `if` with an `else`. Each branch is its own lower bound on the formal, as
/// kotlinc's constraint system sees it: `mk(if (c) 1L else 2)` against `<T : Number>` solves `T`
/// from `Long` and `Int` rather than from the branches' approximated join `Any`. Nested
/// conditionals flatten in source order into the same source-argument ordinal, so a later bound
/// failure is still reported on that argument.
pub(super) fn conditional_argument_branches(file: &File, argument: ExprId) -> Option<Vec<ExprId>> {
    let Expr::If {
        then_branch,
        else_branch: Some(else_branch),
        ..
    } = file.expr(argument)
    else {
        return None;
    };
    Some(
        [*then_branch, *else_branch]
            .into_iter()
            .flat_map(|branch| {
                let value = branch_value_expression(file, branch);
                conditional_argument_branches(file, value).unwrap_or_else(|| vec![value])
            })
            .collect(),
    )
}

impl Checker<'_> {
    /// Nominal branch types of a conditional, flattened like [`conditional_argument_branches`];
    /// any other expression contributes its own type. Expected-type admission reads these, while
    /// call inference normalizes each branch through its own argument view.
    pub(super) fn conditional_inference_inputs(&self, expression: ExprId) -> Vec<Ty> {
        conditional_argument_branches(self.file, expression)
            .unwrap_or_else(|| vec![expression])
            .into_iter()
            .filter_map(|branch| self.expr_types.get(branch.0 as usize).copied())
            .collect()
    }

    pub(super) fn conditional_branches_admit_expected(
        &self,
        expression: ExprId,
        expected: Ty,
    ) -> bool {
        matches!(
            self.file.expr(expression),
            Expr::If {
                else_branch: Some(_),
                ..
            }
        ) && self
            .conditional_inference_inputs(expression)
            .into_iter()
            .all(|branch| {
                branch == Ty::Nothing
                    || (branch != Ty::Error && self.receiver_is_assignable(branch, expected))
            })
    }

    /// Which expression owns completion of a conditional's still-open branch calls.
    ///
    /// A branch call owns an otherwise open result only while the conditional itself remains a
    /// viable value for its context. A selected callable also owns the terminal result of a lambda
    /// it is still shaping: its argument commitment reports any final mismatch or inference failure.
    /// Adding a branch-local diagnostic during that earlier probe would report the same failed
    /// completion twice.
    fn conditional_completion_owner(
        &self,
        scope: &CheckerScope<'_>,
        conditional: ExprId,
        expected: Option<Ty>,
        result: Ty,
    ) -> ConditionalCompletionOwner {
        if let Some((lambda, body, constraint)) = self.lambda_returns.active_result() {
            let is_lambda_result = branch_value_expression(self.file, body) == conditional;
            let owner = match constraint {
                super::lambda_returns::LambdaResultConstraint::CallOwned => {
                    ConditionalCompletionOwner::SelectedCall(lambda)
                }
                super::lambda_returns::LambdaResultConstraint::Open => {
                    if self.postponed_call_constraints.is_empty() {
                        ConditionalCompletionOwner::BranchResults
                    } else {
                        ConditionalCompletionOwner::EnclosingExpression
                    }
                }
                super::lambda_returns::LambdaResultConstraint::Fixed(_)
                | super::lambda_returns::LambdaResultConstraint::Bounded(_)
                | super::lambda_returns::LambdaResultConstraint::Hinted(_) => {
                    ConditionalCompletionOwner::BranchResults
                }
            };
            if is_lambda_result && owner != ConditionalCompletionOwner::BranchResults {
                return owner;
            }
        }
        match usable_expected(scope, expected) {
            Some(expected)
                if result == Ty::Error || !self.receiver_is_assignable(result, expected) =>
            {
                ConditionalCompletionOwner::EnclosingExpression
            }
            _ => ConditionalCompletionOwner::BranchResults,
        }
    }

    fn conditional_call_result_signature(
        &self,
        expression: ExprId,
    ) -> Option<std::borrow::Cow<'_, GenericSig>> {
        let expression = branch_value_expression(self.file, expression);
        if let Some(signature) = self.unbound_call_result_signature(expression) {
            return Some(signature);
        }
        if let Some(signature) = self.lambda_completed_result_signature(expression) {
            return Some(signature);
        }
        if self
            .file
            .call_type_args
            .get(&expression.0)
            .is_some_and(|arguments| !arguments.is_empty())
        {
            return None;
        }
        let signature = self.selected_generic_call_signature(expression)?;
        (crate::symbol_resolver::has_result_only_formal(signature)
            || self.result_formals_fixed_only_by_integer_literals(expression, signature))
        .then_some(std::borrow::Cow::Borrowed(signature))
    }

    /// Whether every formal the result mentions is constrained only by arguments whose own result
    /// is still open to an integer literal (`same(0)`, `same(same(0))`, `same(x = 0)`). Such an
    /// argument has no type of its own until its use fixes one, so the call is still open to a
    /// sibling branch exactly like a result-only formal: `if (c) n else same(0)` with `n: Long?`
    /// completes `same` against `Long?`. The arguments come from the call's recorded mapping, so
    /// named, defaulted and nested forms read the same way as positional ones.
    fn result_formals_fixed_only_by_integer_literals(
        &self,
        expression: ExprId,
        signature: &GenericSig,
    ) -> bool {
        let Some(commitment) = self.resolved_call_arg_slots.get(&expression) else {
            return false;
        };
        if signature.receiver.is_some() {
            return false;
        }
        let mut result_formals = signature
            .formals
            .iter()
            .filter(|formal| {
                crate::types::ty_mentions_param(signature.ret, std::slice::from_ref(*formal))
            })
            .peekable();
        result_formals.peek().is_some()
            && result_formals.all(|formal| {
                let formal = std::slice::from_ref(formal);
                let mut mentions = commitment
                    .argument_bindings
                    .iter()
                    .filter(|binding| {
                        signature
                            .params
                            .get(binding.parameter)
                            .is_some_and(|parameter| {
                                crate::types::ty_mentions_param(*parameter, formal)
                            })
                    })
                    .peekable();
                mentions.peek().is_some()
                    && mentions
                        .all(|binding| self.argument_is_open_to_integer_literal(binding.argument))
            })
    }

    /// An integer-literal argument, or a call whose own result is open in the same way.
    fn argument_is_open_to_integer_literal(&self, argument: ExprId) -> bool {
        super::integer_constants::folded_integer_literal(self.file, argument).is_some()
            || self.conditional_call_result_signature(argument).is_some()
    }

    /// The signature of the unconstrained producer a call's lambda returns as the call's whole
    /// result (`run { make() }`, whose result variable only the lambda speaks about). The call
    /// recorded that variable's provisional completion, which is no evidence: a sibling branch
    /// constrains the producer, and the call's result is whatever the producer then returns.
    fn lambda_result_producer_signature(&self, branch: ExprId) -> Option<GenericSig> {
        let call = branch_value_expression(self.file, branch);
        let Expr::Call { args, .. } = self.file.expr(call) else {
            return None;
        };
        let signature = self.selected_result_signature(call)?;
        let formal = signature.ret.non_null().ty_param_name()?;
        let index = signature
            .formals
            .iter()
            .position(|candidate| candidate.as_str() == formal)?;
        let solution = self
            .selected_call_type_arguments(call)?
            .get(index)
            .copied()
            .flatten()?;
        self.lambda_result_open_producer(args, solution)
    }

    /// Whether the call selected at `call` recorded no solution for its `formal` at `index`. A
    /// record that is the formal itself, as a receiver lambda leaves it, is no solution either:
    /// that commitment keeps the formal as a type parameter, not as the call's inference variable,
    /// so the record carries no other identity to compare.
    fn recorded_solution_is_absent(
        &self,
        call: ExprId,
        index: usize,
        formal: &crate::types::TyParamName,
    ) -> bool {
        self.selected_call_type_arguments(call)
            .and_then(|arguments| arguments.get(index))
            .is_some_and(|argument| {
                argument.is_none_or(|argument| argument.ty_param_name() == Some(formal.as_str()))
            })
    }

    /// Whether a conditional branch's selected call still has a result formal without a recorded
    /// solution. Its checked result is only a provisional completion (`D<Any?>` for an
    /// unconstrained `D(1)`, or a symbolic `C<Comparable<T>>`), not a constraint supplied by source.
    pub(super) fn branch_result_is_open(&self, branch: ExprId) -> bool {
        let call = branch_value_expression(self.file, branch);
        self.lambda_completed_result_signature(call).is_some()
            || self
                .unbound_call_result_signature(call)
                .is_some_and(|signature| {
                    signature.formals.iter().enumerate().any(|(index, formal)| {
                        crate::types::ty_mentions_param(signature.ret, std::slice::from_ref(formal))
                            && self.recorded_solution_is_absent(call, index, formal)
                    })
                })
    }

    /// The type each branch brings to a join. A smart cast to an unrelated type leaves the value
    /// both that type and its declared one, and kotlinc joins the whole intersections: a branch
    /// whose cast type is related to nothing some sibling is takes a constituent that is, and a
    /// read of the declared type then needs no cast.
    pub(super) fn branch_join_facets(
        &mut self,
        scope: &CheckerScope<'_>,
        branches: &[(ExprId, Ty)],
    ) -> Vec<Ty> {
        let constituents = branches
            .iter()
            .map(|&(branch, ty)| {
                let value = branch_value_expression(self.file, branch);
                let flow = self.smart_cast_intersection(scope, value);
                // The value was tested non-null where its branch type is (an elvis left side).
                let flow = flow.into_iter().map(|constituent| {
                    if ty.is_nullable() {
                        Ty::nullable(constituent.non_null())
                    } else {
                        constituent.non_null()
                    }
                });
                std::iter::once(ty).chain(flow).collect::<Vec<_>>()
            })
            .collect::<Vec<_>>();
        let related = |checker: &Self, index: usize, candidate: Ty| {
            constituents.iter().enumerate().all(|(other, sibling)| {
                other == index
                    || matches!(sibling[0].non_null(), Ty::Nothing | Ty::Error)
                    || sibling[0] == Ty::Null
                    || sibling.iter().any(|sibling| {
                        checker.receiver_is_assignable(candidate.non_null(), sibling.non_null())
                            || checker
                                .receiver_is_assignable(sibling.non_null(), candidate.non_null())
                    })
            })
        };
        let facets = constituents
            .iter()
            .enumerate()
            .map(|(index, own)| {
                own.iter()
                    .copied()
                    .find(|&candidate| related(self, index, candidate))
                    .unwrap_or(own[0])
            })
            .collect::<Vec<_>>();
        for (&(branch, ty), &facet) in branches.iter().zip(&facets) {
            if facet != ty {
                let value = branch_value_expression(self.file, branch);
                self.record_unnarrowed_argument(scope, value, ty, facet);
            }
        }
        facets
    }

    /// A branch's type as evidence for its siblings. An open branch offers no type to rebind a
    /// sibling against (see [`Self::branch_result_is_open`]).
    pub(super) fn branch_sibling_type(&self, branch: ExprId, ty: Ty) -> Ty {
        if self.branch_result_is_open(branch) {
            Ty::Error
        } else {
            ty
        }
    }

    /// The evidence the other branches give the branch at `index`: the common supertype of every
    /// sibling that offers a type (see [`Self::branch_sibling_type`]).
    pub(super) fn conditional_sibling_evidence(
        &self,
        branches: &[(ExprId, Ty)],
        index: usize,
    ) -> Option<Ty> {
        branches
            .iter()
            .enumerate()
            .filter(|(sibling, _)| *sibling != index)
            .map(|(_, (branch, ty))| self.branch_sibling_type(*branch, *ty))
            .filter(|ty| *ty != Ty::Error && !ty.mentions_pending())
            .fold(None, |joined, ty| {
                Some(match joined {
                    Some(joined) => self.semantic_common_supertype(joined, ty).unwrap_or(joined),
                    None => ty,
                })
            })
    }

    /// Check one branch of an `if` with an `else` or a `when` with an `else` arm. kotlinc completes
    /// such a conditional as one synthetic call even in statement position, so a sibling branch can
    /// fix a type parameter this branch leaves open (`when (s) { "a" -> build { set(T()) }; else ->
    /// Buildee() }`). An open branch stays open until every branch has been checked; a sibling
    /// rebinds it and the conditional's completion reports anything still open.
    pub(super) fn joined_branch_result(
        &mut self,
        scope: &CheckerScope<'_>,
        branch: ExprId,
        wanted: Wanted,
        joined: bool,
    ) -> Ty {
        if !joined || wanted.expected.is_some() || wanted.value_required {
            return self.expr_result(scope, branch, wanted.expected, wanted.value_required);
        }
        self.discarded_exprs.insert(branch);
        // A block branch's trailing value is checked as the block's statement; the conditional,
        // not that statement, owns completion of its open result.
        let result = branch_value_expression(self.file, branch);
        self.joined_branch_values.insert(result);
        let ty = self.expr_with_context(scope, branch, false);
        if let Some(unit) = self.check_declared_unit_value(scope, branch, result) {
            return unit;
        }
        if !self.branch_result_is_open(branch)
            && self.report_unbound_call_result_type_parameter(scope, result)
        {
            Ty::Error
        } else {
            ty
        }
    }

    /// The type a checked conditional branch contributes against `expected`. It must run while
    /// the branch's lexical flow frame is alive: a branch read may expose one projection of a
    /// proven intersection even though the conditional's context asks for another. `v: T` in the
    /// false branch of `v !is A` reads as `A`, but the same value is still `T`; projecting it here
    /// keeps the enclosing join from widening `T & A` to `Any?`.
    pub(super) fn branch_result_for_expected(
        &mut self,
        scope: &CheckerScope<'_>,
        branch: ExprId,
        actual: Ty,
        expected: Option<Ty>,
    ) -> Ty {
        let Some(expected) = expected else {
            return actual;
        };
        // A smart-cast stable value is read at its declared type under a declared expectation
        // that accepts it.
        let projected = match self.declared_branch_read(scope, branch, actual, expected) {
            Some(declared) => {
                if declared != actual {
                    self.record_branch_flow_type(branch, actual);
                }
                declared
            }
            None => self.recorded_branch_type_for_expected(scope, branch, actual, expected),
        };
        if projected == actual {
            return actual;
        }
        // The numeric conversion already records the adaptation. The arithmetic expression keeps
        // its operand width, so `2147483647 + 1` wraps as `Int` before that conversion becomes
        // `Long`. Rewriting the expression type would fold the same addition in 64 bits.
        let keeps_operand_width = self
            .selected_numeric_conversions
            .get(&branch)
            .is_some_and(|target| *target == expected)
            && self.integer_constant_provenance(branch).is_some();
        if keeps_operand_width {
            projected
        } else {
            self.set(branch, projected)
        }
    }

    /// Complete all selected result calls owned by one conditional expression.
    ///
    /// Siblings have already rebound each other's open calls. The completion boundary is shared by
    /// value and statement positions; an enclosing postponed argument keeps ownership because
    /// [`Self::report_unbound_conditional_branch`] declines while that argument is still probed.
    pub(super) fn complete_conditional_branches(
        &mut self,
        scope: &CheckerScope<'_>,
        conditional: ExprId,
        expected: Option<Ty>,
        result: Ty,
        branches: impl IntoIterator<Item = (ExprId, Ty)>,
    ) -> Ty {
        let owner = self.conditional_completion_owner(scope, conditional, expected, result);
        for (branch, _) in branches {
            self.complete_conditional_branch(scope, branch, owner);
        }
        let declared = self
            .expectation_fixes_branches(scope, conditional, expected)
            .filter(|_| {
                !self.is_inferred_lambda_result(conditional) && !self.is_assigned(conditional)
            });
        nullable_primitive_result(declared, result)
    }

    /// Whether `conditional` is the value an assignment writes. The write narrows its target to
    /// this type, which kotlinc leaves the branches' own.
    fn is_assigned(&self, conditional: ExprId) -> bool {
        let Some(parent) = self.conditional_flow.expectation_frames.iter().rev().nth(1) else {
            return false;
        };
        let Expr::Block { stmts, .. } = self.file.expr(parent.expression) else {
            return false;
        };
        stmts.iter().any(|&statement| {
            matches!(self.file.stmt(statement), Stmt::Assign { value, .. } if *value == conditional)
        })
    }

    /// Whether `conditional` is the value an inferred (non-fixed) lambda produces: its body, or
    /// the operand of a labelled return. A lambda with a fixed functional result type forwards its
    /// declared expectation to its body's conditional result.
    pub(super) fn is_inferred_lambda_result(&self, conditional: ExprId) -> bool {
        let mut value = conditional;
        for frame in self
            .conditional_flow
            .expectation_frames
            .iter()
            .rev()
            .skip(1)
        {
            let parent = frame.expression;
            if !matches!(self.file.expr(parent), Expr::Block { trailing, .. } if *trailing == Some(value))
            {
                break;
            }
            value = parent;
        }
        self.lambda_returns.is_inferred_result_value(value)
    }

    fn complete_conditional_branch(
        &mut self,
        scope: &CheckerScope<'_>,
        branch: ExprId,
        owner: ConditionalCompletionOwner,
    ) {
        if self.postponed_argument_depth != 0 {
            return;
        }
        match owner {
            ConditionalCompletionOwner::BranchResults => {
                self.report_unbound_conditional_branch(scope, branch);
            }
            ConditionalCompletionOwner::EnclosingExpression => {}
            ConditionalCompletionOwner::SelectedCall(lambda) => {
                let branches = self
                    .call_owned_conditional_branches
                    .entry(lambda)
                    .or_default();
                if !branches.contains(&branch) {
                    branches.push(branch);
                }
            }
        }
    }

    /// Commit branch-call completion retained while a selected callable shaped `lambda`.
    ///
    /// A fixed selected result owns any final mismatch, so its conditional branches must not add a
    /// second inference diagnostic. When the selected result itself is still a call-owned variable,
    /// however, kotlinc reports each terminal branch call that remains open. This is the first point
    /// at which those cases are distinguishable: candidate probing deliberately records both as
    /// [`LambdaResultConstraint::CallOwned`](super::lambda_returns::LambdaResultConstraint::CallOwned).
    pub(super) fn commit_call_owned_conditional_branches(
        &mut self,
        scope: &CheckerScope<'_>,
        lambda: ExprId,
        selected_parameter: Ty,
    ) {
        // A conditional argument with call branches was probed without its parameter and its
        // diagnostics captured; the selected parameter completes it as one call, so the probe's
        // verdict is replaced by the recheck that follows.
        if self.conditional_has_call_value(lambda) {
            self.postponed_diagnostics.discard(lambda);
        }
        let Some(branches) = self.call_owned_conditional_branches.remove(&lambda) else {
            return;
        };
        let selected_shape = self.functional_parameter_shape(selected_parameter);
        let Some(TyKind::Fun(selected_shape)) = selected_shape.map(|ty| ty.non_null().kind())
        else {
            debug_assert!(
                false,
                "call-owned lambda completion requires a selected functional parameter"
            );
            for branch in branches {
                self.report_unbound_conditional_branch(scope, branch);
            }
            return;
        };
        if !Self::type_is_lexically_fixed(scope, selected_shape.ret) {
            for branch in branches {
                self.report_unbound_conditional_branch(scope, branch);
            }
        }
    }

    /// Report a conditional branch whose selected call remains open after sibling rebinding: its
    /// result is still symbolic, or a result formal has no recorded solution (`D(1)` completed to
    /// `D<Any?>` only provisionally).
    pub(super) fn report_unbound_conditional_branch(
        &mut self,
        scope: &CheckerScope<'_>,
        branch: ExprId,
    ) {
        if self.postponed_argument_depth != 0 {
            return;
        }
        let branch = branch_value_expression(self.file, branch);
        let result_formal = self
            .unbound_call_result_signature(branch)
            .and_then(|signature| {
                let actual = self.expr_types[branch.0 as usize];
                let symbolic = !Self::type_is_lexically_fixed(scope, actual);
                signature
                    .formals
                    .iter()
                    .copied()
                    .enumerate()
                    .find(|(index, formal)| {
                        let formal = std::slice::from_ref(formal);
                        if crate::types::ty_mentions_param(actual, formal) {
                            symbolic
                        } else {
                            crate::types::ty_mentions_param(signature.ret, formal)
                                && self.recorded_solution_is_absent(branch, *index, &formal[0])
                        }
                    })
            });
        self.report_ordered_open_call_formals(branch, result_formal, true);
    }

    /// The outer expectation that fixes each branch's own generic result, so a sibling branch
    /// does not rebind it.
    ///
    /// kotlinc gives a declared expectation to every branch of an `if`, `when` or elvis:
    /// `val i: I = if (c) materialize() else B()` fixes `materialize`'s `T` to `I`, not to the
    /// sibling's `B`. A declared expectation is a declaration's, an assignment target's, a return's
    /// or a lambda body's type (see [`Checker::expr_declared`]), given to the conditional itself or
    /// through a block's result. A conditional nested in another's branch is part of the outer
    /// one's inference, as a call argument is, so kotlinc lets its sibling decide, as it does under
    /// a call argument's expectation (`sink(if (c) materialize() else B())` binds `T` to `B`) or
    /// none. An expectation of `Any` or `Any?` constrains nothing and leaves the sibling to decide
    /// too.
    pub(super) fn expectation_fixes_branches(
        &self,
        scope: &CheckerScope<'_>,
        conditional: ExprId,
        expected: Option<Ty>,
    ) -> Option<Ty> {
        let declared = self
            .conditional_flow
            .expectation_frames
            .last()
            .is_some_and(|frame| frame.expression == conditional && frame.declared)
            && self.lambda_returns.inferred_expression_body_expr() != Some(conditional);
        usable_expected(scope, expected).filter(|ty| {
            declared
                && !matches!(ty.non_null().kind(), TyKind::Obj(name, _)
                    if crate::types::same(name, crate::types::wk::any()))
        })
    }

    /// Whether an elvis expression checked under a declared expectation forwards that provenance to
    /// its right-hand fallback branch (excluding inferred expression-body roots and unfixed lambda
    /// results).
    pub(super) fn elvis_forwards_declared_expectation(&self, elvis: ExprId) -> bool {
        self.conditional_flow
            .expectation_frames
            .last()
            .is_some_and(|frame| frame.expression == elvis && frame.declared)
            && self.lambda_returns.inferred_expression_body_expr() != Some(elvis)
            && !self.is_inferred_lambda_result(elvis)
    }

    /// Check `e` against a declared expectation: a declaration's type, an assignment target's, or
    /// a return's.
    pub(super) fn expr_declared(
        &mut self,
        scope: &CheckerScope<'_>,
        e: ExprId,
        expected: Ty,
    ) -> Ty {
        self.expected_provenance.declared = true;
        let checked = self.expr_expected(scope, e, expected);
        // A lambda converted to a SAM type is checked without consuming the mark.
        self.expected_provenance.declared = false;
        checked
    }

    /// [`Self::expr_declared`] for a lambda result that bounds a variable the enclosing call still
    /// owns: kotlinc adds the expectation as an upper constraint without closing the value.
    pub(super) fn expr_declared_open_bound(
        &mut self,
        scope: &CheckerScope<'_>,
        e: ExprId,
        expected: Ty,
    ) -> Ty {
        self.expected_provenance.open_bound = true;
        let checked = self.expr_declared(scope, e, expected);
        self.expected_provenance.open_bound = false;
        checked
    }

    /// Whether the expectation `call` is checked against comes from a declaration: its own, or one
    /// inherited unchanged through the arguments of the generic calls enclosing it.
    pub(super) fn result_expectation_is_declared(&self, call: ExprId) -> bool {
        let mut frames = self
            .conditional_flow
            .expectation_frames
            .iter()
            .rev()
            .skip_while(|frame| frame.expression() != call);
        frames
            .find_map(|frame| {
                if frame.is_declared() {
                    Some(true)
                } else if matches!(self.file.expr(frame.expression()), Expr::Call { .. }) {
                    None
                } else {
                    Some(false)
                }
            })
            .unwrap_or(false)
    }

    /// Whether the expression being checked has only a lower bound as its expectation.
    pub(super) fn checking_under_lower_bound(&self) -> bool {
        self.conditional_flow
            .expectation_frames
            .last()
            .is_some_and(ExpectationFrame::is_lower_bound)
    }

    /// What the propagated expectation of the expression about to be checked inherits from the
    /// expression being checked. A block's result, a conditional's branches and an elvis's
    /// operands are closed against the same declaration, so a conditional there keeps its literal
    /// arms' own types as it would written directly under the declaration; a lower bound is
    /// forwarded to the branches of a branching form, each as open as the whole. A condition or a
    /// subject carries its own expectation and is unaffected.
    pub(super) fn forward_expectation_provenance(&mut self) {
        let Some(frame) = self.conditional_flow.expectation_frames.last() else {
            return;
        };
        let expression = self.file.expr(frame.expression);
        let branching = matches!(
            expression,
            Expr::If { .. }
                | Expr::When { .. }
                | Expr::Try { .. }
                | Expr::Block { .. }
                | Expr::Elvis { .. }
        );
        let lower_bound = frame.is_lower_bound() && branching;
        // An elvis that was itself handed the declaration closes its own operands like any
        // expression; it forwards only a declaration written on it.
        let forwarded = match expression {
            Expr::Block { .. } => frame.declared || frame.inherited,
            Expr::If { .. } | Expr::When { .. } => frame.declared || frame.inherited,
            Expr::Elvis { .. } => frame.declared,
            _ => false,
        };
        let open_bound = frame.open_bound;
        let block_result = matches!(expression, Expr::Block { .. }) && frame.declared;
        let provenance = &mut self.expected_provenance;
        provenance.declared |= block_result;
        provenance.inherited |= forwarded && !block_result;
        provenance.open_bound |= forwarded && open_bound;
        provenance.lower_bound |= lower_bound;
    }

    /// Recheck a branch whose selected generic call has an unbound result formal, using a sibling's
    /// result as its expectation. An outer expectation that fixes the branch (see
    /// [`expectation_fixes_branches`]) keeps it while the sibling conforms to that expectation; a
    /// sibling that does not (`val s: String = if (c) from(t) else 0`) still decides, so kotlinc's
    /// mismatch names the sibling's `Int`.
    pub(super) fn rebind_conditional_branch(
        &mut self,
        branch: ExprId,
        sibling: Ty,
        current: Ty,
        fixing_expectation: Option<Ty>,
        recheck: impl FnOnce(&mut Self, Ty) -> Ty,
    ) -> Ty {
        if fixing_expectation.is_some_and(|expected| self.receiver_is_assignable(sibling, expected))
            || current == Ty::Error
            || matches!(sibling, Ty::Error | Ty::Nothing | Ty::Null)
            || sibling.mentions_pending()
        {
            return current;
        }
        // The call's own result is open, or only the lambda's returned producer is: then the
        // sibling constrains the producer and the call's result is what the producer returns.
        let expectation = match self
            .conditional_call_result_signature(branch)
            .map(std::borrow::Cow::into_owned)
        {
            Some(signature) => {
                // Equal constructors, a subtype result (`linkedSetOf()` beside `hashSetOf<T>()`),
                // a more specific sibling (`emptyList()` beside `mutableListOf("a")`), or a shared
                // generic supertype (`linkedSetOf()` beside `arrayListOf<T>()`). The expectation is
                // a face of the sibling, not a collection-specific approximation.
                let source = self.fed_source();
                let Some(expectation) =
                    crate::symbol_resolver::generic_return_expectation_from_sibling(
                        &source,
                        &signature,
                        sibling,
                        |actual, bound| self.receiver_is_assignable(actual, bound),
                    )
                else {
                    return current;
                };
                expectation
            }
            None => {
                let Some(producer) = self.lambda_result_producer_signature(branch) else {
                    return current;
                };
                self.open_producer_result(sibling, producer.ret, &producer.formals)
            }
        };
        crate::trace_compiler!(
            "expected_call",
            "conditional branch {branch:?} rebinds against sibling {sibling:?} as {expectation:?}"
        );
        recheck(self, expectation)
    }

    /// The branch-joined semantic type for assignment smart-cast flow when `expression` is a
    /// standalone conditional whose own checked result was fixed to the target's declared type.
    pub(super) fn conditional_assignment_flow_type(&self, expression: ExprId, fallback: Ty) -> Ty {
        let value = branch_value_expression(self.file, expression);
        self.conditional_flow
            .joined_types
            .get(&value)
            .copied()
            .unwrap_or(fallback)
    }

    pub(super) fn assignment_narrowing_for_value(
        &self,
        name: &str,
        declared: Ty,
        value: ExprId,
        value_ty: Ty,
        span: Span,
    ) -> Option<Ty> {
        let flow_ty = self.conditional_assignment_flow_type(value, value_ty);
        self.assignment_narrowing(name, declared, flow_ty, span)
    }
}

/// Conditional expectation frames and branch-joined types kept for assignment smart-cast flow.
#[derive(Default)]
pub(super) struct ConditionalFlowState {
    pub(super) expectation_frames: Vec<ExpectationFrame>,
    pub(super) joined_types: HashMap<ExprId, Ty>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ConditionalCompletionOwner {
    BranchResults,
    EnclosingExpression,
    SelectedCall(ExprId),
}

/// One expression being checked, and whether its expectation is declared.
pub(super) struct ExpectationFrame {
    expression: ExprId,
    declared: bool,
    /// The expectation is a declared one that an enclosing conditional or elvis forwarded to this
    /// value position. It closes literal arms like a declaration, but it completes nothing: the
    /// enclosing conditional completes at the declared type, not each branch.
    inherited: bool,
    /// The declared expectation bounds a result variable a call still owns (a lambda argument's
    /// result), so the value is not closed against it: a literal arm still adapts to its sibling.
    open_bound: bool,
    lower_bound: bool,
}

/// Where a propagated expectation comes from. A declared one is a declaration's, an assignment
/// target's or a return's. An inherited one is a declared one a conditional, block or elvis
/// forwarded to a value position. An open bound is a declared one that bounds a variable a call
/// still owns. A lower bound types what the expression leaves open and never rejects what it
/// produces (the left value of an elvis, for its fallback).
#[derive(Clone, Copy, Default)]
pub(super) struct ExpectationProvenance {
    pub(super) declared: bool,
    pub(super) inherited: bool,
    pub(super) open_bound: bool,
    pub(super) lower_bound: bool,
}

impl ExpectationProvenance {
    /// The provenance of an expression that is checked with `has_expectation`.
    pub(super) fn when(self, has_expectation: bool) -> Self {
        if has_expectation {
            self
        } else {
            Self::default()
        }
    }
}

impl ExpectationFrame {
    pub(super) fn expression(&self) -> ExprId {
        self.expression
    }

    pub(super) fn is_declared(&self) -> bool {
        self.declared
    }

    pub(super) fn is_lower_bound(&self) -> bool {
        self.lower_bound
    }

    pub(super) fn new(expression: ExprId, provenance: ExpectationProvenance) -> Self {
        Self {
            expression,
            declared: provenance.declared,
            inherited: provenance.inherited,
            open_bound: provenance.open_bound && (provenance.declared || provenance.inherited),
            lower_bound: provenance.lower_bound,
        }
    }
}
