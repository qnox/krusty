//! The constraints a postponed call's lambdas contribute to its type variables while they are
//! analyzed before the call is solved (kotlinc's PCLA).

use super::*;
use crate::types::TyKind;

/// The declared types of a function literal passed to a postponed call: its parameters, the
/// expected function type, the fixed expected type the selected candidate gives its parameter, and
/// its receiver. Entering the call instantiates each with the call's variables.
pub(super) struct PostponedLambdaTypes {
    pub(super) parameters: Vec<Ty>,
    pub(super) expected: Option<Ty>,
    pub(super) fixed: Option<Ty>,
    pub(super) receiver: Option<Ty>,
}

/// The generic formals of a selected callable and the parameters its arguments bind.
/// A member missing from a receiver that a postponed call's variables still spell.
#[derive(Clone, PartialEq)]
pub(super) struct DeferredMemberError {
    pub(super) expression: ExprId,
    pub(super) span: Span,
    pub(super) name: String,
    /// The variable's source name when the receiver is that bare variable and nothing checked so
    /// far constrains it. kotlinc cannot fix such a variable to answer a member lookup, so the
    /// lookup fails there however the call is solved later.
    pub(super) unconstrained: Option<String>,
}

#[derive(Clone, Copy)]
pub(super) struct DeclaredLambdaParameters<'a> {
    pub(super) formals: &'a [crate::types::TyParamName],
    pub(super) parameters: &'a [Ty],
}

pub(super) struct PostponedRefinementSite<'a, 'scope> {
    pub(super) scope: &'a CheckerScope<'scope>,
    pub(super) call_name: &'a str,
    pub(super) call_label: Option<&'a str>,
    pub(super) arguments: &'a [ExprId],
    pub(super) selected_shape: Option<&'a crate::symbol_resolver::LambdaCallShape>,
    pub(super) known_signature: Option<&'a Signature>,
    pub(super) parameter_by_argument: Option<&'a [usize]>,
}

/// One function argument of a postponed call, entered for analysis before the call is solved: the
/// call's expression in the checked file, and the argument's source span, which identifies the same
/// function literal to Pass-1 signature inference.
#[derive(Clone, Copy)]
pub(super) struct PostponedCallSite {
    pub(super) compilation: u64,
    pub(super) file: u32,
    pub(super) call: ExprId,
    pub(super) argument: Span,
}

/// Declaration formals of `site` named by `ty`. A builder lambda's call-site type is
/// `MutableSet<E(call)>.() -> Unit`; the formal behind `E(call)` is what a reopened frame collects.
fn collect_site_formals(
    ty: Ty,
    site: crate::types::CallSiteIdentity,
    formals: &mut Vec<crate::types::TyParamName>,
) {
    match ty.kind() {
        TyKind::Var(name, bound) => {
            if let Some(variable) = crate::types::call_site_variable(name) {
                if variable.site == site {
                    let formal = crate::types::TyParamName::new(variable.formal);
                    if !formals.contains(&formal) {
                        formals.push(formal);
                    }
                }
            }
            collect_site_formals(bound, site, formals);
        }
        TyKind::TyParam(_, bound)
        | TyKind::DefinitelyNotNull(bound)
        | TyKind::Nullable(bound)
        | TyKind::PlatformNullable(bound)
        | TyKind::MutabilityFlexible(bound)
        | TyKind::InProjection(bound)
        | TyKind::OutProjection(bound)
        | TyKind::StarProjection(bound)
        | TyKind::RawProjection(bound) => collect_site_formals(bound, site, formals),
        TyKind::Obj(_, arguments) => {
            for argument in arguments {
                collect_site_formals(*argument, site, formals);
            }
        }
        TyKind::Fun(signature) => {
            for parameter in &signature.params {
                collect_site_formals(*parameter, site, formals);
            }
            collect_site_formals(signature.ret, site, formals);
        }
        TyKind::Intersection(parts) => {
            for part in parts {
                collect_site_formals(*part, site, formals);
            }
        }
        _ => {}
    }
}

/// Remove every top-most frame whose variables belong to `site`, leaving an enclosing lambda's
/// frame where it was. A nested call closes only its own frame.
fn pop_frames_belonging_to(
    frames: &mut Vec<PostponedCallConstraints>,
    site: crate::types::CallSiteIdentity,
) -> Vec<PostponedCallConstraints> {
    let mut popped = Vec::new();
    while frames
        .last()
        .is_some_and(|frame| frame_belongs_to_call(frame, site))
    {
        popped.push(frames.pop().expect("open call frame"));
    }
    popped
}

fn frame_belongs_to_call(
    frame: &PostponedCallConstraints,
    site: crate::types::CallSiteIdentity,
) -> bool {
    frame.formals.iter().any(|formal| {
        crate::types::call_site_variable(*formal).is_some_and(|variable| variable.site == site)
    })
}

/// The upper type a lambda's discarded tail takes from the `Unit` its result is coerced to.
///
/// kotlinc still relates a tail that is itself a postponed call's variable to that `Unit`, so
/// `build { get() }` constrains the builder variable although the value is discarded; any other
/// discarded tail constrains nothing. Signature inference and body checking both take the
/// constraint from here and commit it through their own postponed-call system.
pub(super) fn unit_coerced_tail_bound(
    tail: Ty,
    is_postponed_variable: impl FnOnce(Ty) -> bool,
) -> Option<Ty> {
    (tail.ty_param_name().is_some() && is_postponed_variable(tail)).then_some(Ty::Unit)
}

#[derive(Clone, Default)]
pub(super) struct PostponedCallConstraints {
    pub(super) formals: Vec<crate::types::TyParamName>,
    pub(super) lower: crate::symbol_resolver::GSigBinds,
    lower_inputs: HashMap<crate::types::TyParamName, Vec<Ty>>,
    pub(super) upper: HashMap<crate::types::TyParamName, Vec<Ty>>,
    upper_inputs: HashMap<crate::types::TyParamName, Vec<Ty>>,
    /// Result constraints belong to the postponed function argument that produced them. Refinement
    /// rechecks replace that argument's provisional contribution without weakening independent
    /// constraints from the call or another argument.
    function_result_lower: HashMap<ExprId, crate::symbol_resolver::GSigBinds>,
    function_result_upper: HashMap<ExprId, HashMap<crate::types::TyParamName, Vec<Ty>>>,
    variables: crate::symbol_resolver::CallSiteVariableMap,
    /// Diagnostics whose validity depends on the call solution. A lambda parameter still expressed
    /// as the callee's type variable cannot answer member lookup yet; the finalized recheck either
    /// resolves the expression or emits the error from its concrete receiver.
    pub(super) deferred_member_errors: Vec<DeferredMemberError>,
    /// Formals an earlier lambda was analyzed with as still-open inputs (kotlinc's PCLA). What
    /// that body constrains them to stays postponed with the call rather than fixing the inputs
    /// of the lambdas after it.
    builder_inputs: crate::fx_hash::HashSet<crate::types::TyParamName>,
    /// Formals that are the whole type of a lambda input. kotlinc fixes such a variable before it
    /// analyzes the lambda, so a lookup on it is not one on a still-open variable.
    bare_inputs: crate::fx_hash::HashSet<crate::types::TyParamName>,
}

/// Each declared bound of a solved callee formal, read through `bindings`, with the value solved
/// for that formal. A bound that still names an unsolved formal of the callee waits for it.
fn solved_declaration_bounds<'a>(
    signature: &'a crate::libraries::GenericSig,
    bindings: &'a crate::symbol_resolver::GSigBinds,
) -> impl Iterator<Item = (Ty, Ty)> + 'a {
    let awaits_callee = |bound: Ty| {
        signature.formals.iter().any(|open| {
            !bindings.contains_key(open.as_str())
                && ty_mentions_param(bound, std::slice::from_ref(open))
        })
    };
    signature
        .formals
        .iter()
        .zip(&signature.formal_bounds)
        .filter_map(|(formal, bounds)| Some((*bindings.get(formal.as_str())?, bounds)))
        .flat_map(|(actual, bounds)| bounds.iter().map(move |&bound| (bound, actual)))
        .map(|(bound, actual)| {
            let bound = crate::symbol_resolver::ty_subst_keep_unbound(bound, bindings);
            (bound, actual)
        })
        .filter(move |&(bound, _)| !awaits_callee(bound))
}

/// What the declared bounds of the solved callee formals require of a builder's `open` variables:
/// `<R : T> resume(value: R)` makes whatever solves `R` evidence for `T`. A bound that names no
/// open variable only limits the value from above and says nothing about what `T` must admit.
pub(super) fn declared_bound_constraints(
    source: &dyn SymbolSource,
    signature: &crate::libraries::GenericSig,
    bindings: &crate::symbol_resolver::GSigBinds,
    open: &crate::fx_hash::HashSet<&str>,
) -> Vec<crate::symbol_resolver::AssignabilityConstraints> {
    solved_declaration_bounds(signature, bindings)
        .filter(|(bound, _)| bound.mentions_open_ty_param(&|name| !open.contains(name)))
        .map(|(bound, actual)| {
            crate::symbol_resolver::collect_assignability_constraints_from_symbols(
                source, bound, actual,
            )
        })
        .collect()
}

impl PostponedCallConstraints {
    pub(super) fn for_call(site: PostponedCallSite, formals: &[crate::types::TyParamName]) -> Self {
        let variables = crate::symbol_resolver::CallSiteVariableMap::for_postponed_call(
            formals,
            crate::types::CallSiteIdentity {
                compilation: site.compilation,
                file: site.file,
                call: site.call.0,
            },
            site.argument,
        );
        Self {
            formals: formals
                .iter()
                .map(|formal| variables.instantiate_formal(formal))
                .collect(),
            variables,
            ..Self::default()
        }
    }

    #[cfg(test)]
    fn for_formals(formals: &[crate::types::TyParamName]) -> Self {
        let variables = crate::symbol_resolver::CallSiteVariableMap::for_call(
            formals,
            crate::types::CallSiteIdentity {
                compilation: 0,
                file: 0,
                call: 0,
            },
        );
        Self {
            formals: formals
                .iter()
                .map(|formal| variables.instantiate_formal(formal))
                .collect(),
            variables,
            ..Self::default()
        }
    }

    pub(super) fn instantiate_type(&self, ty: Ty) -> Ty {
        self.variables.instantiate_type(ty)
    }

    fn declared_type(&self, ty: Ty) -> Ty {
        self.variables.declared_type(ty)
    }

    pub(super) fn enter_for_type(
        site: PostponedCallSite,
        frames: &mut Vec<Self>,
        formals: &[crate::types::TyParamName],
        ty: Ty,
    ) -> (Ty, bool) {
        let mut constraints = Self::for_call(site, formals);
        let ty = constraints.instantiate_type(ty);
        let entered = ty.non_null().is_fun() && constraints.mentions_formal(ty);
        if let TyKind::Fun(function) = ty.non_null().kind() {
            constraints.note_bare_inputs(function.params.iter().copied());
        }
        if entered {
            frames.push(constraints);
        }
        (ty, entered)
    }

    /// A variable that another input also nests (`Buildee<V>.(V)`) cannot be fixed before the
    /// lambda is analyzed, so it is not noted.
    fn note_bare_inputs(&mut self, inputs: impl Iterator<Item = Ty>) {
        let (bare, nested): (Vec<Ty>, Vec<Ty>) =
            inputs.partition(|input| input.non_null().ty_param_name().is_some());
        self.bare_inputs.extend(
            bare.iter()
                .filter_map(|input| input.non_null().ty_param_name())
                .map(crate::types::TyParamName::new)
                .filter(|formal| {
                    !nested
                        .iter()
                        .any(|input| ty_mentions_param(*input, std::slice::from_ref(formal)))
                }),
        );
    }

    pub(super) fn instantiate_optional(&self, ty: Option<Ty>) -> Option<Ty> {
        ty.map(|ty| self.instantiate_type(ty))
    }

    pub(super) fn instantiate_types(&self, types: Vec<Ty>) -> Vec<Ty> {
        types
            .into_iter()
            .map(|ty| self.instantiate_type(ty))
            .collect()
    }

    pub(super) fn enter_for_function(
        site: PostponedCallSite,
        frames: &mut Vec<Self>,
        formals: &[crate::types::TyParamName],
        function: &'static crate::types::FnSig,
    ) -> (&'static crate::types::FnSig, bool) {
        let (entered_type, entered) =
            Self::enter_for_type(site, frames, formals, Ty::from(TyKind::Fun(function)));
        let TyKind::Fun(function) = entered_type.kind() else {
            unreachable!("a function type remains a function type")
        };
        (function, entered)
    }

    fn entered_types(&self, declared: &PostponedLambdaTypes) -> PostponedLambdaTypes {
        PostponedLambdaTypes {
            parameters: self.instantiate_types(declared.parameters.clone()),
            expected: self.instantiate_optional(declared.expected),
            fixed: self.instantiate_optional(declared.fixed),
            receiver: self.instantiate_optional(declared.receiver),
        }
    }

    /// Whether an entered lambda constrains this call's variables.
    ///
    /// The receiver and the parameters belong to the same decision as the expected function type.
    /// `buildSet`'s action is `MutableSet<E>.() -> Unit`: the function type itself is `() -> Unit`
    /// and does not name `E`, while `this` does. Collecting only from the expected type leaves
    /// that builder variable outside the frame.
    fn collects(&self, entered: &PostponedLambdaTypes) -> bool {
        entered
            .expected
            .is_some_and(|expected| self.mentions_formal(expected))
            || entered
                .receiver
                .is_some_and(|receiver| self.mentions_formal(receiver))
            || entered
                .parameters
                .iter()
                .any(|parameter| self.mentions_formal(*parameter))
    }

    /// Whether the lambda `declared` constrains the open `formals` of the call at `site` once the
    /// call's variables are instantiated, as [`Self::enter_lambda`] would find.
    pub(super) fn lambda_collects(
        site: PostponedCallSite,
        formals: &[crate::types::TyParamName],
        declared: &PostponedLambdaTypes,
    ) -> bool {
        let constraints = Self::for_call(site, formals);
        let entered = constraints.entered_types(declared);
        constraints.collects(&entered)
    }

    pub(super) fn enter_lambda(
        site: PostponedCallSite,
        frames: &mut Vec<Self>,
        formals: &[crate::types::TyParamName],
        declared: PostponedLambdaTypes,
    ) -> (PostponedLambdaTypes, bool) {
        let mut constraints = Self::for_call(site, formals);
        let entered = constraints.entered_types(&declared);
        let collects = constraints.collects(&entered);
        constraints.note_bare_inputs(entered.parameters.iter().chain(&entered.receiver).copied());
        if collects {
            frames.push(constraints);
        }
        (entered, collects)
    }

    /// Whether `bound` is `formal`'s own variable in a position that always holds: `V` or `V & Any`
    /// below `V`, `V` or `V?` above it. Such a constraint carries no information about the variable
    /// (kotlinc's subtyping answers it without recording one), but recording it would join the
    /// variable into its own solution. A nested lambda whose result is a builder member's `V?`
    /// relates `() -> V?` to the same type once its callee's result variable has been replaced by
    /// `V?`; that must not turn `V`'s concrete `Int` evidence into `V & Any`.
    fn is_trivial_self_bound(&self, formal: &str, bound: Ty, lower: bool) -> bool {
        let variable = match (bound.kind(), lower) {
            (TyKind::DefinitelyNotNull(inner), true) | (TyKind::Nullable(inner), false) => inner,
            (_, _) => bound,
        };
        matches!(variable.kind(), TyKind::TyParam(name, _) | TyKind::Var(name, _) if name == formal)
    }

    pub(super) fn mentions_formal(&self, ty: Ty) -> bool {
        ty_mentions_param(ty, &self.formals)
    }

    /// Join a new lower bound into `formal`'s current one. Sibling subtypes join to their nearest
    /// common supertype through the class hierarchy (kotlinc's common-supertype calculation for a
    /// type variable's lower constraints), not to `Any`: `put("a", Dot()); put("b", Line())` in a
    /// builder fixes `V` to their sealed parent.
    fn join_lower(
        &mut self,
        source: &dyn SymbolSource,
        formal: crate::types::TyParamName,
        actual: Ty,
    ) {
        if self.is_trivial_self_bound(&formal, actual, true) {
            return;
        }
        self.record_lower(source, formal, actual);
    }

    /// Record evidence already validated in its call-owned namespace. Translating a recursive
    /// call's `T(call) := T(enclosing)` back to the declaration boundary makes both identities
    /// spell alike; re-running the self-bound filter after that translation would discard the real
    /// enclosing-type evidence the distinct call-owned identity preserved.
    fn record_lower(
        &mut self,
        source: &dyn SymbolSource,
        formal: crate::types::TyParamName,
        actual: Ty,
    ) {
        let inputs = self.lower_inputs.entry(formal).or_default();
        let actual = crate::symbol_resolver::inference_actual(actual);
        if !inputs.contains(&actual) {
            inputs.push(actual);
        }
        self.rebuild_bounds(source);
    }

    fn record_upper(&mut self, formal: crate::types::TyParamName, actual: Ty) {
        self.upper_inputs.entry(formal).or_default().push(actual);
        self.upper.entry(formal).or_default().push(actual);
    }

    fn rebuild_bounds(&mut self, source: &dyn SymbolSource) {
        let mut lower = self.lower_inputs.clone();
        for contribution in self.function_result_lower.values() {
            for (formal, actual) in contribution {
                let inputs = lower.entry(*formal).or_default();
                if !inputs.contains(actual) {
                    inputs.push(*actual);
                }
            }
        }
        self.lower = lower
            .into_iter()
            .map(|(formal, inputs)| {
                let merged = crate::symbol_resolver::merge_inferred_lower_bounds_from_symbols(
                    source, &inputs,
                );
                (formal, merged)
            })
            .collect();

        self.upper = self.upper_inputs.clone();
        for contribution in self.function_result_upper.values() {
            for (formal, inputs) in contribution {
                self.upper.entry(*formal).or_default().extend(inputs);
            }
        }
    }

    pub(super) fn constrain_assignable(
        &mut self,
        source: &dyn SymbolSource,
        expected: Ty,
        actual: Ty,
        inferred: &crate::symbol_resolver::AssignabilityConstraints,
        shadowed_formals: &crate::fx_hash::HashSet<crate::types::TyParamName>,
    ) {
        crate::trace_compiler!(
            "lambda_apply",
            "postponed constrain expected={expected:?} actual={actual:?}"
        );
        for (formal, actual) in inferred.lower.iter() {
            if self.formals.contains(formal) && !shadowed_formals.contains(formal) {
                self.join_lower(source, *formal, *actual);
            }
        }

        for (formal, upper) in &inferred.upper {
            let formal = crate::types::TyParamName::new(formal);
            if !self.formals.contains(&formal) || shadowed_formals.contains(&formal) {
                continue;
            }
            for &bound in upper {
                if !self.is_trivial_self_bound(&formal, bound, false) {
                    self.record_upper(formal, bound);
                }
            }
        }
    }

    /// Record the result subtype relation a checked lambda contributes to the call's open
    /// `formals`. `selector = { it }` against `(String) -> R` gives `String <: R`; a produced
    /// `(Number) -> Unit` against `(R) -> Unit` gives `R <: Number` through parameter
    /// contravariance. Both sides use resolved identities and the common assignability collector.
    pub(super) fn constrain_function_result(
        &mut self,
        source: &dyn SymbolSource,
        argument: ExprId,
        formals: &[crate::types::TyParamName],
        declared: Ty,
        checked: Ty,
    ) {
        let (TyKind::Fun(declared), TyKind::Fun(checked)) =
            (declared.non_null().kind(), checked.non_null().kind())
        else {
            return;
        };
        let inferred = crate::symbol_resolver::collect_assignability_constraints_from_symbols(
            source,
            declared.ret,
            checked.ret,
        );
        self.record_function_argument_constraints(source, argument, formals, inferred);
    }

    /// A callable reference is selected from its complete expected function type. Unlike a lambda,
    /// its resolved input types are also declaration evidence: specializing `R = String` can select
    /// `convert(Int): String` and thereby constrain the still-open input formal to `Int`.
    pub(super) fn constrain_callable_reference(
        &mut self,
        source: &dyn SymbolSource,
        argument: ExprId,
        formals: &[crate::types::TyParamName],
        declared: Ty,
        checked: Ty,
    ) {
        let inferred = crate::symbol_resolver::collect_assignability_constraints_from_symbols(
            source, declared, checked,
        );
        self.record_function_argument_constraints(source, argument, formals, inferred);
    }

    fn record_function_argument_constraints(
        &mut self,
        source: &dyn SymbolSource,
        argument: ExprId,
        formals: &[crate::types::TyParamName],
        inferred: crate::symbol_resolver::AssignabilityConstraints,
    ) {
        // A call's owned variables are the only writable identities here. Any enclosing variables
        // present in the function shape are fixed expectations, not constraints on this call.
        let excluded = self
            .formals
            .iter()
            .filter(|formal| !formals.contains(formal))
            .copied()
            .collect::<crate::fx_hash::HashSet<_>>();
        let lower: crate::types::TyParamBindings = inferred
            .lower
            .into_iter()
            .filter(|(formal, actual)| {
                self.formals.contains(formal)
                    && !excluded.contains(formal)
                    && !self.is_trivial_self_bound(formal, *actual, true)
            })
            .map(|(formal, actual)| (formal, crate::symbol_resolver::inference_actual(actual)))
            .collect();
        let upper: HashMap<crate::types::TyParamName, Vec<Ty>> = inferred
            .upper
            .into_iter()
            .map(|(formal, inputs)| (crate::types::TyParamName::new(&formal), inputs))
            .filter(|(formal, _)| self.formals.contains(formal) && !excluded.contains(formal))
            .map(|(formal, inputs)| {
                let inputs = inputs
                    .into_iter()
                    .filter(|bound| !self.is_trivial_self_bound(&formal, *bound, false))
                    .collect();
                (formal, inputs)
            })
            .collect();
        self.function_result_lower.insert(argument, lower);
        self.function_result_upper.insert(argument, upper);
        self.rebuild_bounds(source);
    }

    fn discard_deferred_member_errors_within(&mut self, span: Span) {
        self.deferred_member_errors.retain(|error| {
            error.unconstrained.is_some() || error.span.lo < span.lo || error.span.hi > span.hi
        });
    }

    /// Specialize a lambda expectation for a fixed-point recheck. Its inputs consume every
    /// solution known so far, but a result owned by this postponed call remains open so the
    /// rechecked body can refine an earlier provisional solution. Bindings outside this call stay
    /// fixed in the result; explicit type arguments and enclosing declaration variables must not
    /// be reopened as inference targets.
    pub(super) fn refinement_lambda_expectation(
        &self,
        declared: Ty,
        bindings: &crate::symbol_resolver::GSigBinds,
    ) -> Ty {
        let TyKind::Fun(function) = declared.non_null().kind() else {
            return crate::symbol_resolver::ty_subst_keep_unbound(declared, bindings);
        };
        let fixed_result_bindings = bindings
            .iter()
            .filter(|(formal, _)| !self.formals.iter().any(|allowed| allowed == *formal))
            .map(|(formal, actual)| (*formal, *actual))
            .collect();
        let expectation = function.with_components(
            function
                .params
                .iter()
                .map(|parameter| {
                    crate::symbol_resolver::ty_subst_keep_unbound(*parameter, bindings)
                })
                .collect(),
            crate::symbol_resolver::ty_subst_keep_unbound(function.ret, &fixed_result_bindings),
        );
        declared.rewrap_nullability(expectation)
    }

    fn constrains(&self, declared: &str) -> bool {
        let formal = self.variables.instantiate_formal(declared);
        let formal = crate::types::TyParamName::new(&formal);
        self.lower.contains_key(formal.as_str()) || self.upper.contains_key(&formal)
    }

    pub(super) fn constrain_equal(&mut self, source: &dyn SymbolSource, formal: &str, actual: Ty) {
        let formal = self.variables.instantiate_formal(formal);
        if !self.formals.contains(&formal) {
            return;
        }
        self.join_lower(source, formal, actual);
        if !self.is_trivial_self_bound(&formal, actual, false) {
            self.record_upper(formal, actual);
        }
    }

    pub(super) fn merge(&mut self, source: &dyn SymbolSource, other: Self) {
        let receiving_variables = self.variables.clone();
        let sending_variables = other.variables.clone();
        let receive_formal = |formal: &str| {
            receiving_variables.instantiate_formal(&sending_variables.declared_formal(formal))
        };
        let receive_type =
            |ty: Ty| receiving_variables.instantiate_type(sending_variables.declared_type(ty));
        for formal in other.formals {
            let formal = receive_formal(&formal);
            if !self.formals.contains(&formal) {
                self.formals.push(formal);
            }
        }
        for (formal, inputs) in other.lower_inputs {
            let formal = receive_formal(&formal);
            for actual in inputs {
                self.record_lower(source, formal, receive_type(actual));
            }
        }
        for (formal, upper) in other.upper_inputs {
            let formal = receive_formal(&formal);
            for actual in upper {
                self.record_upper(formal, receive_type(actual));
            }
        }
        for (argument, lower) in other.function_result_lower {
            self.function_result_lower.insert(
                argument,
                lower
                    .into_iter()
                    .map(|(formal, actual)| (receive_formal(&formal), receive_type(actual)))
                    .collect(),
            );
        }
        for (argument, upper) in other.function_result_upper {
            self.function_result_upper.insert(
                argument,
                upper
                    .into_iter()
                    .map(|(formal, inputs)| {
                        (
                            receive_formal(&formal),
                            inputs.into_iter().map(receive_type).collect(),
                        )
                    })
                    .collect(),
            );
        }
        self.rebuild_bounds(source);
        for diagnostic in other.deferred_member_errors {
            if !self.deferred_member_errors.contains(&diagnostic) {
                self.deferred_member_errors.push(diagnostic);
            }
        }
    }
}

/// The callee formals a value-lambda call leaves unsolved after its postponed arguments settle.
#[derive(Default)]
pub(super) struct UnresolvedLambdaFormals {
    /// Formals used as ordinary lambda inputs with no solution, or whose provisional lambda result
    /// solution still depends on another call's open variable.
    pub(super) formals: Vec<crate::types::TyParamName>,
    /// The subset whose lambda result depends on another call's open variable. Its resolved type
    /// argument is a provisional record, not completion evidence.
    pub(super) open_result_formals: Vec<crate::types::TyParamName>,
}

impl Checker<'_> {
    pub(super) fn postponed_call_site(&self, call: ExprId, argument: ExprId) -> PostponedCallSite {
        PostponedCallSite {
            compilation: self.compilation_id,
            file: self.file_index,
            call,
            argument: self.span(argument),
        }
    }
    /// The callee formals whose postponed lambda result is still only a dependency on a nested
    /// call's open result. A symbolic type is not sufficient evidence: captured classifier
    /// parameters and enclosing declaration parameters are stable solutions even though they are
    /// represented by [`Ty::TyParam`]. The retained selected-call signature is the ownership fact
    /// that distinguishes an inference variable from either stable kind.
    pub(super) fn unresolved_value_lambda_formals(
        &self,
        scope: &CheckerScope<'_>,
        arguments: &[ExprId],
        generic: DeclaredLambdaParameters<'_>,
        postponed_solutions: &crate::symbol_resolver::GSigBinds,
        known_bindings: &crate::symbol_resolver::GSigBinds,
        constraints: &PostponedCallConstraints,
    ) -> UnresolvedLambdaFormals {
        let mut unresolved = UnresolvedLambdaFormals::default();
        for formal in generic.formals {
            let postponed_solution = postponed_solutions.get(formal.as_str()).copied();
            let depends_on_open_result = postponed_solution.is_some_and(|solution| {
                self.lambda_arguments_have_open_result(arguments, solution)
            });
            let included = constraints.formals.contains(formal)
                    && (postponed_solution.is_none() || depends_on_open_result)
                    && (depends_on_open_result
                        || known_bindings.get(formal.as_str()).is_none_or(|binding| {
                            ty_mentions_param(*binding, std::slice::from_ref(formal))
                        }))
                    && (depends_on_open_result
                        || generic.parameters.iter().any(|parameter| {
                            matches!(parameter.non_null().kind(), TyKind::Fun(function)
                                if function.params.iter().any(|input| {
                                        ty_mentions_param(
                                            *input,
                                            std::slice::from_ref(formal),
                                        )
                                    }))
                        }))
                    // A declaration-owned parameter in the surrounding lexical scope is a fixed
                    // solution even when a retained nested-call signature happens to reuse it.
                    && postponed_solution
                        .is_none_or(|solution| !Self::type_is_lexically_fixed(scope, solution)
                            || !depends_on_open_result);
            if included {
                unresolved.formals.push(*formal);
                if depends_on_open_result {
                    unresolved.open_result_formals.push(*formal);
                }
            }
        }
        unresolved
    }

    /// Whether a type argument recorded for `call` is only another call's open variable, returned
    /// from one of `call`'s lambda arguments (`flatMap { null ?: Mono.empty() }` records `R := T` of
    /// `empty`). Such a record is a dependency, not completion evidence.
    pub(super) fn type_argument_depends_on_open_lambda_result(
        &self,
        call: ExprId,
        argument: Ty,
    ) -> bool {
        let Expr::Call { args, .. } = self.file.expr(call) else {
            return false;
        };
        self.lambda_arguments_have_open_result(args, argument)
    }

    /// Whether `solution`, recorded for a call taking `arguments`, is only the completion of an
    /// unconstrained producer returned from one of its lambdas (`run { m() }` records `R :=
    /// Nothing` for `fun <T> m(): T`). The producer's variable is still open, so the result is a
    /// dependency a discarded tail's `Unit` can still solve, not evidence.
    pub(super) fn lambda_result_completes_unconstrained_producer(
        &self,
        arguments: &[ExprId],
        solution: Ty,
    ) -> bool {
        self.lambda_result_open_producer(arguments, solution)
            .is_some()
    }

    /// Whether a lambda among `arguments` returns an unconstrained producer, as its trailing value
    /// or through a `return@`.
    pub(super) fn lambda_values_include_open_producer(&self, arguments: &[ExprId]) -> bool {
        arguments.iter().any(|&argument| {
            let Expr::Lambda { body, .. } = self.file.expr(argument) else {
                return false;
            };
            let mut values = Vec::new();
            self.lambda_return_values(argument, *body, &mut values);
            values
                .into_iter()
                .any(|value| self.is_result_only_producer(value))
        })
    }

    /// Whether `value` is a call to a generic callable whose result variable no argument
    /// constrains and no written type argument fixes (`make(): T`). Whether a later recheck has
    /// recorded a solution for that variable does not change what the callable declares.
    fn is_result_only_producer(&self, value: ExprId) -> bool {
        let written = self
            .file
            .call_type_args
            .get(&value.0)
            .is_some_and(|arguments| !arguments.is_empty());
        !written
            && self
                .selected_generic_call_signature(value)
                .is_some_and(crate::symbol_resolver::has_result_only_formal)
    }

    /// The unconstrained producer returned from one of `arguments`' lambdas whose completion is
    /// `solution` (see [`Self::lambda_result_completes_unconstrained_producer`]), as its declared
    /// signature.
    pub(super) fn lambda_result_open_producer(
        &self,
        arguments: &[ExprId],
        solution: Ty,
    ) -> Option<GenericSig> {
        self.lambda_terminal_values(arguments)
            .into_iter()
            .find_map(|call| {
                let signature = self.unbound_call_result_signature(call)?;
                (solution
                    == crate::symbol_resolver::instantiate_unconstrained_result(
                        &signature,
                        self.expr_types[call.0 as usize],
                    ))
                .then(|| signature.into_owned())
            })
    }

    /// The values a call's lambda arguments produce: each trailing value and each returned one.
    pub(super) fn lambda_terminal_values(&self, arguments: &[ExprId]) -> Vec<ExprId> {
        let mut values = Vec::new();
        for argument in arguments {
            if let Expr::Lambda { body, .. } = self.file.expr(*argument) {
                self.lambda_return_values(*argument, *body, &mut values);
            }
        }
        values
    }

    fn lambda_arguments_have_open_result(&self, arguments: &[ExprId], solution: Ty) -> bool {
        let values = self.lambda_terminal_values(arguments);
        values.into_iter().any(|call| {
            self.unbound_call_result_signature(call)
                .is_some_and(|signature| {
                    signature
                        .formals
                        .iter()
                        .any(|formal| ty_mentions_param(solution, std::slice::from_ref(formal)))
                })
        })
    }

    pub(super) fn postponed_reference_input_fits(&self, expected: Ty, target: Ty) -> bool {
        let constraints = self
            .active_callable_reference
            .and_then(|expression| self.callable_reference_literal_constraints.get(&expression));
        // A postponed callable-reference check gives the enclosing declaration's type parameters
        // call-owned identities. Literal applicability was recorded before that namespace was
        // entered, so compare through the frame's declared identity.
        let expected = self
            .postponed_call_constraints
            .iter()
            .rev()
            .find(|frame| frame.mentions_formal(expected))
            .map_or(expected, |frame| frame.declared_type(expected));
        let (TyKind::TyParam(formal, _) | TyKind::Var(formal, _)) = expected.non_null().kind()
        else {
            return true;
        };
        // A generic referenced declaration can specialize its input to the still-open formal. Its
        // final call solution chooses the concrete literal type; only a concrete target is useful
        // overload evidence while this call is postponed.
        if target.mentions_ty_param() {
            return true;
        }
        constraints
            .and_then(|constraints| constraints.get(formal.as_str()))
            .is_none_or(|arguments| {
                arguments.iter().all(|argument| {
                    self.receiver_is_assignable(argument.ty(), target)
                        || argument.adapts_integer_literal_to(target)
                })
            })
    }

    /// `solutions` of `call`'s declared formals as solutions of the inference variables the call's
    /// function arguments were checked under. A postponed argument's checked type speaks about the
    /// call's own variables, the same ones its candidate selection solves; the commit substitutes
    /// the solved ones and leaves an unsolved one a variable for selection to solve.
    pub(super) fn postponed_call_variable_solutions(
        &self,
        call: ExprId,
        solutions: &crate::symbol_resolver::GSigBinds,
    ) -> crate::symbol_resolver::GSigBinds {
        let site = self.call_site(call);
        solutions
            .iter()
            .map(|(formal, &solution)| {
                let variable = crate::types::call_site_type_variable(site, formal.as_str());
                (crate::types::TyParamName::new(variable), solution)
            })
            .collect()
    }

    /// Reach the fixed point of the constraints contributed by postponed function arguments.
    /// Rechecks and their diagnostic ownership stay together here; the call-site facade supplies
    /// only the selected parameter shapes and consumes the finalized argument types.
    pub(super) fn refine_postponed_function_arguments(
        &mut self,
        site: PostponedRefinementSite<'_, '_>,
        argument_types: &mut [Ty],
        known_bindings: &mut crate::symbol_resolver::GSigBinds,
        constraints: &mut PostponedCallConstraints,
    ) -> crate::symbol_resolver::GSigBinds {
        let mut prior_solutions = crate::symbol_resolver::GSigBinds::default();
        // PCLA checks each lambda once, then solves the shared callable variables. Rechecking an
        // affected argument can publish another constraint, including for an already-solved
        // formal, so the monotone constraint set is complete only when every solution is stable.
        loop {
            let constrained_formals = constraints
                .lower
                .keys()
                .chain(constraints.upper.keys())
                .copied()
                .collect::<crate::fx_hash::HashSet<_>>();
            let mut changed = Vec::new();
            for formal in constrained_formals {
                let Some(solution) = self.postponed_solution(constraints, &formal) else {
                    continue;
                };
                crate::trace_compiler!(
                    "lambda_apply",
                    "call={} postponed solution formal={formal} solution={solution:?} lower={:?} upper={:?}",
                    site.call_name,
                    constraints.lower.get(formal.as_str()),
                    constraints.upper.get(&formal),
                );
                if prior_solutions.get(formal.as_str()) == Some(&solution) {
                    continue;
                }
                known_bindings.insert(formal, solution);
                prior_solutions.insert(formal, solution);
                changed.push(formal);
            }
            if changed.is_empty() {
                break;
            }
            for (argument_index, &argument) in site.arguments.iter().enumerate() {
                let is_lambda = matches!(self.file.expr(argument), Expr::Lambda { .. });
                let is_callable_reference =
                    matches!(self.file.expr(argument), Expr::CallableRef { .. });
                if !is_lambda && !is_callable_reference {
                    continue;
                }
                let Some((declared, has_receiver, inline, result_formals)) =
                    site.function_parameter(argument_index)
                else {
                    continue;
                };
                // A lambda's own result changing is not new contextual input for its body. Feed
                // back only receiver/context/value-input solutions; a result-only recheck can
                // weaken the stable result it just published. Callable references remain
                // sensitive to their complete function type because the result selects overloads.
                let changed_input = if is_lambda {
                    matches!(declared.non_null().kind(), TyKind::Fun(function) if changed.iter().any(|formal| {
                        function.params.iter().any(|parameter| {
                            ty_mentions_param(*parameter, std::slice::from_ref(formal))
                        })
                    }))
                } else {
                    changed
                        .iter()
                        .any(|formal| ty_mentions_param(declared, std::slice::from_ref(formal)))
                };
                if !changed_input {
                    continue;
                }
                let expected = if is_lambda {
                    constraints.refinement_lambda_expectation(declared, known_bindings)
                } else {
                    // A reference's result participates in overload selection; unlike a lambda,
                    // its complete expected signature selects the referenced overload.
                    crate::symbol_resolver::ty_subst_keep_unbound(declared, known_bindings)
                };
                if !expected.non_null().is_fun() {
                    continue;
                }
                let checked = if is_lambda {
                    self.with_argument_lambda(argument, inline, |checker| {
                        checker.check_argument_expected(
                            site.scope,
                            argument,
                            expected,
                            has_receiver,
                            site.call_label,
                        )
                    })
                } else {
                    self.postponed_diagnostics.discard(argument);
                    let diagnostic_mark = self.diags.diags.len();
                    self.completed_failed_postponed_callable_rechecks
                        .remove(&argument);
                    let previous_recheck = self
                        .active_postponed_callable_reference_recheck
                        .replace(argument);
                    let nominal = self.expr_expected(site.scope, argument, expected);
                    self.active_postponed_callable_reference_recheck = previous_recheck;
                    let checked = self
                        .expression_function_type(site.scope, argument, nominal)
                        .unwrap_or(nominal);
                    self.postponed_diagnostics
                        .capture_since(argument, self.diags, diagnostic_mark);
                    if checked == Ty::Error {
                        self.completed_failed_postponed_callable_rechecks
                            .insert(argument);
                    }
                    checked
                };
                if is_lambda
                    && matches!(expected.non_null().kind(), TyKind::Fun(function)
                        if function.params.iter().all(|input| !constraints.mentions_formal(*input)))
                {
                    // The concrete-input check is now authoritative. Any unresolved member still
                    // present was emitted directly by that check; the symbolic probe's deferred
                    // copy must not survive merely because its selector expression retained an
                    // `Error` slot from the probe.
                    constraints.discard_deferred_member_errors_within(self.span(argument));
                }
                argument_types[argument_index] = checked;
                if is_lambda {
                    constraints.constrain_function_result(
                        &self.fed_source(),
                        argument,
                        result_formals,
                        declared,
                        checked,
                    );
                } else {
                    constraints.constrain_callable_reference(
                        &self.fed_source(),
                        argument,
                        result_formals,
                        declared,
                        checked,
                    );
                }
            }
        }
        self.recheck_lambdas_with_open_results(&site, argument_types, known_bindings, constraints);
        prior_solutions
    }

    /// Close one function argument's call-owned inference namespace. Its collected constraints and
    /// its checked function type cross the call boundary together; allowing only the constraints
    /// through would leave the argument carrying temporary identities into final overload
    /// selection.
    pub(super) fn merge_postponed_function_argument(
        &mut self,
        expression: ExprId,
        checked: Ty,
        aggregate: &mut PostponedCallConstraints,
        frame: PostponedCallConstraints,
    ) -> Ty {
        let mut frame = frame;
        for error in &mut frame.deferred_member_errors {
            // What an earlier argument of the call said about the variable was known to this
            // lookup, though the lambda's own frame does not hold it.
            if error
                .unconstrained
                .as_deref()
                .is_some_and(|declared| aggregate.constrains(declared))
            {
                error.unconstrained = None;
            }
        }
        aggregate.merge(&self.fed_source(), frame);
        self.set(expression, checked);
        checked
    }

    /// The solution `constraints` give `formal`: its lower bound when every upper bound admits
    /// it, otherwise an upper bound that every upper bound admits.
    pub(super) fn postponed_solution(
        &self,
        constraints: &PostponedCallConstraints,
        formal: &str,
    ) -> Option<Ty> {
        let upper = constraints
            .upper
            .get(formal)
            .map(Vec::as_slice)
            .unwrap_or_default();
        constraints
            .lower
            .get(formal)
            .copied()
            .filter(|lower| {
                upper
                    .iter()
                    .all(|bound| self.receiver_is_assignable(*lower, *bound))
            })
            .or_else(|| {
                upper.iter().copied().find(|candidate| {
                    upper
                        .iter()
                        .all(|bound| self.receiver_is_assignable(*candidate, *bound))
                })
            })
    }

    /// Fix, before a lambda is analyzed, each of the call's open `formals` that the lambda's
    /// `inputs` (its receiver and parameter types) mention and that the arguments analyzed so far
    /// already solve. kotlinc fixes a lambda's input type variables before it analyzes the body, so
    /// `selector = { it }` solving `R = String` types `printer: (R, R) -> String` as
    /// `(String, String) -> String`; leaving `R` open would type the body against a variable that
    /// is already known. A solution that still mentions one of the call's own formals is not proper
    /// yet and stays open, and so does a formal an earlier lambda already took as an open input.
    pub(super) fn fix_postponed_lambda_inputs(
        &self,
        formals: &[crate::types::TyParamName],
        inputs: &[Ty],
        constraints: &mut PostponedCallConstraints,
        bindings: &mut crate::symbol_resolver::GSigBinds,
    ) {
        for formal in formals {
            if bindings.contains_key(formal.as_str())
                || !inputs
                    .iter()
                    .any(|input| ty_mentions_param(*input, std::slice::from_ref(formal)))
            {
                continue;
            }
            let Some(solution) = self
                .postponed_solution(constraints, formal)
                .filter(|solution| !ty_mentions_param(*solution, formals))
                .filter(|_| !constraints.builder_inputs.contains(formal))
            else {
                constraints.builder_inputs.insert(*formal);
                continue;
            };
            crate::trace_compiler!(
                "lambda_apply",
                "fixed lambda input formal={formal} solution={solution:?}",
            );
            bindings.insert(crate::types::TyParamName::new(formal), solution);
        }
    }

    /// The parameter a lambda argument's callee declares for it: a packed vararg lambda is typed
    /// by the array's element.
    pub(super) fn declared_lambda_parameter(
        &self,
        signature: &Signature,
        parameter: usize,
        argument: (usize, ExprId),
        names: Option<&[Option<String>]>,
    ) -> Option<Ty> {
        let declared = *signature.generic_sig.as_ref()?.params.get(parameter)?;
        let (position, argument) = argument;
        let packed = is_packed_vararg_argument(
            signature.vararg_index,
            parameter,
            names,
            position,
            self.file.is_spread_arg(argument),
        );
        Some(packed_vararg_element(declared, packed))
    }

    /// [`Self::fix_postponed_lambda_inputs`] for a lambda argument whose callee declares
    /// `declared`: its inputs are that function type's parameters.
    pub(super) fn fix_declared_lambda_inputs(
        &self,
        signature: &Signature,
        argument: ExprId,
        declared: Option<Ty>,
        constraints: &mut PostponedCallConstraints,
        bindings: &mut crate::symbol_resolver::GSigBinds,
    ) {
        let (Some(generic), Expr::Lambda { .. }) =
            (signature.generic_sig.as_ref(), self.file.expr(argument))
        else {
            return;
        };
        if let Some(TyKind::Fun(function)) = declared.map(|ty| ty.non_null().kind()) {
            self.fix_postponed_lambda_inputs(
                &generic.formals,
                &function.params,
                constraints,
                bindings,
            );
        }
    }

    /// Constrain the call's open `formals` by a checked lambda's result against the result its
    /// callee declares, so the lambdas after it see what it solved.
    pub(super) fn constrain_declared_lambda_result(
        &self,
        constraints: &mut PostponedCallConstraints,
        argument: ExprId,
        call_site: crate::types::CallSiteIdentity,
        formals: &[crate::types::TyParamName],
        declared: Option<Ty>,
        checked: Ty,
    ) {
        if let Some(declared) = declared {
            let checked = crate::types::ty_declared_at_call(checked, call_site);
            constraints.constrain_function_result(
                &self.fed_source(),
                argument,
                formals,
                declared,
                checked,
            );
        }
    }

    /// Publish an ordinary argument passed through a bare callable type variable so arguments that
    /// follow it see the same shared call constraint. A structured parameter is left to ordinary
    /// overload inference; only a bare variable gives this argument a complete, non-contextualized
    /// value type at this point.
    pub(super) fn publish_uncontextualized_argument_binding(
        formals: &[crate::types::TyParamName],
        parameter: Option<Ty>,
        actual: Ty,
        bindings: &mut crate::symbol_resolver::GSigBinds,
    ) {
        let Some(TyKind::TyParam(formal, _) | TyKind::Var(formal, _)) =
            parameter.map(|ty| ty.non_null().kind())
        else {
            return;
        };
        if formals.contains(&formal) {
            bindings
                .entry(crate::types::TyParamName::new(&formal))
                .or_insert(actual);
        }
    }

    pub(super) fn postponed_call_mentions(&self, ty: Ty) -> bool {
        self.postponed_call_constraints
            .iter()
            .any(|constraints| constraints.mentions_formal(ty))
    }

    /// A selected extension whose `actual` receiver names a postponed call's type variables adds
    /// the constraint against its `declared` receiver to that call. Only the commit of the
    /// selection records it, so a candidate that loses leaves no evidence.
    pub(super) fn constrain_postponed_receiver(&mut self, declared: Ty, actual: Ty, span: Span) {
        if self.postponed_call_mentions(actual) {
            self.expect_assignable(declared, actual, span, "extension receiver");
        }
    }

    /// Remember `ty` while it still names an enclosing postponed variable. A closed recheck
    /// substitutes the solution, but a relation no instantiation can meet is reported against
    /// this open type.
    pub(super) fn note_open_postponed_type(&mut self, expression: ExprId, ty: Ty) {
        if !self.postponed_call_mentions(ty) {
            return;
        }
        let owners = self.open_postponed_owners(ty);
        self.postponed_diagnostics
            .record_open_type(expression, ty, owners);
    }

    /// The open type of `argument` when `closed` instantiates it and no instantiation meets
    /// `expected`.
    pub(super) fn unsatisfiable_open_type(
        &self,
        argument: ExprId,
        closed: Ty,
        expected: Ty,
    ) -> Option<(Ty, Vec<(&'static str, String)>)> {
        let open = self.postponed_diagnostics.open_type(argument)?;
        if !substitution_matches(open.ty, closed) {
            return None;
        }
        let mut names = Vec::new();
        super::type_parameter_owners::ty_param_names_into(open.ty, &mut names);
        let enclosing = names
            .into_iter()
            .filter(|name| {
                crate::types::call_site_variable(crate::types::TyParamName::new(name)).is_some()
            })
            .map(crate::types::TyParamName::new)
            .collect::<Vec<_>>();
        if enclosing.is_empty()
            || self.enclosing_relation_is_satisfiable(open.ty, expected, &enclosing)
        {
            return None;
        }
        Some((open.ty, open.owners.clone()))
    }

    fn open_postponed_owners(&self, ty: Ty) -> Vec<(&'static str, String)> {
        let mut names = Vec::new();
        super::type_parameter_owners::ty_param_names_into(ty, &mut names);
        let mut owners = Vec::new();
        for name in names {
            if owners.iter().any(|(identity, _)| *identity == name) {
                continue;
            }
            let Some(variable) =
                crate::types::call_site_variable(crate::types::TyParamName::new(name))
            else {
                continue;
            };
            let Some(owner) = self.postponed_call_owner(variable.site, ty) else {
                continue;
            };
            owners.push((name, owner));
        }
        owners
    }

    fn postponed_call_owner(&self, site: crate::types::CallSiteIdentity, ty: Ty) -> Option<String> {
        let name = simple_callee_name(self, ExprId(site.call))?;
        let frame = self.postponed_call_constraints.iter().rev().find(|frame| {
            frame.formals.iter().any(|formal| {
                crate::types::call_site_variable(*formal)
                    .is_some_and(|variable| variable.site == site)
            })
        })?;
        let formals = frame
            .formals
            .iter()
            .filter(|formal| {
                crate::types::call_site_variable(**formal)
                    .is_some_and(|variable| variable.site == site)
            })
            .map(|formal| {
                let source = crate::types::type_parameter_source_name(formal.as_str());
                match variable_bound(ty, formal.as_str()) {
                    Some(bound) if bound != Ty::nullable(Ty::obj("kotlin/Any")) => {
                        format!("{source} : {}", bound.source_name())
                    }
                    _ => source.to_string(),
                }
            })
            .collect::<Vec<_>>()
            .join(", ");
        Some(format!("fun <{formals}> {name}"))
    }

    /// Formals owned by the postponed calls that enclose the expression being checked.
    pub(super) fn postponed_enclosing_formals(&self) -> Vec<crate::types::TyParamName> {
        let mut enclosing = Vec::new();
        for frame in &self.postponed_call_constraints {
            for formal in &frame.formals {
                if !enclosing.contains(formal) {
                    enclosing.push(*formal);
                }
            }
        }
        enclosing
    }

    /// The one satisfiability rule for a declaration bound that names an enclosing postponed
    /// variable. Selection asks it through [`crate::symbol_resolver::generic_bound_failures_wait_on`];
    /// commitment asks it here. An empty enclosing list never defers.
    pub(super) fn postponed_bound_is_satisfiable(&self, actual: Ty, bound: Ty) -> bool {
        self.enclosing_relation_is_satisfiable(actual, bound, &self.postponed_enclosing_formals())
    }

    pub(super) fn enclosing_relation_is_satisfiable(
        &self,
        actual: Ty,
        bound: Ty,
        enclosing: &[crate::types::TyParamName],
    ) -> bool {
        if enclosing.is_empty() {
            return false;
        }
        crate::symbol_resolver::enclosing_bound_is_satisfiable(
            actual,
            bound,
            enclosing,
            &mut |actual, bound| {
                self.receiver_is_assignable(actual, bound)
                    || self.nominal_function_bound_admits(actual, bound)
            },
        )
    }

    /// Re-enter `call`'s postponed frame and return the call-site function type a lambda argument
    /// must be checked against. Selection publishes parameters over the declaration's formals, so
    /// a builder lambda would otherwise be rechecked as `MutableSet<E>.() -> Unit` after its frame
    /// was popped. The call-site type still names `E(call)`, and the frame collects what the body
    /// proves about it.
    pub(super) fn reopen_call_lambda(
        &mut self,
        call: ExprId,
        argument: ExprId,
        call_site_params: Option<&[Ty]>,
        parameter: usize,
    ) -> Option<Ty> {
        let expected = call_site_params?.get(parameter).copied()?;
        let site = self.call_site(call);
        if !crate::types::ty_mentions_call_variable(expected, site) {
            return None;
        }
        let mut formals = Vec::new();
        collect_site_formals(expected, site, &mut formals);
        if formals.is_empty() {
            return None;
        }
        let already = self.postponed_call_constraints.last().is_some_and(|frame| {
            frame.formals.iter().any(|formal| {
                crate::types::call_site_variable(*formal)
                    .is_some_and(|variable| variable.site == site)
            })
        });
        let TyKind::Fun(function) = expected.non_null().kind() else {
            return None;
        };
        if already {
            return Some(expected);
        }
        let (function, entered) = PostponedCallConstraints::enter_for_function(
            self.postponed_call_site(call, argument),
            &mut self.postponed_call_constraints,
            &formals,
            function,
        );
        entered.then(|| expected.rewrap_nullability(Ty::from(TyKind::Fun(function))))
    }

    /// Fold a frame opened by [`Self::reopen_call_lambda`] into `bindings`, under the declaration
    /// formals the call publishes. A solution that still names the call's own variables is not
    /// concrete yet and stays out of `bindings`. The frame is removed either way: a nested call
    /// that left it above the enclosing lambda would make that lambda's `pop` take the wrong
    /// constraints.
    pub(super) fn absorb_open_call_frame(
        &mut self,
        call: ExprId,
        bindings: &mut crate::symbol_resolver::GSigBinds,
    ) -> bool {
        let site = self.call_site(call);
        let mut solved = false;
        for frame in pop_frames_belonging_to(&mut self.postponed_call_constraints, site) {
            for formal in &frame.formals {
                let Some(variable) = crate::types::call_site_variable(*formal) else {
                    continue;
                };
                if variable.site != site {
                    continue;
                }
                let Some(solution) = self.postponed_solution(&frame, formal.as_str()) else {
                    continue;
                };
                if ty_mentions_param(solution, &frame.formals) {
                    continue;
                }
                bindings.insert(crate::types::TyParamName::new(variable.formal), solution);
                solved = true;
            }
        }
        solved
    }

    /// Publish `signature`'s declaration bounds that a selected binding still owes an enclosing
    /// postponed variable. A bound that still names one of `signature`'s own unsolved formals is
    /// not evidence yet: `C : MutableCollection<in R>` with `R` open does not say what the
    /// builder's element is. Once the lambda has fixed `R` to `String`, the same binding
    /// `C = MutableSet<E(call)>` contributes `String <: E(call)`.
    pub(super) fn publish_postponed_declaration_bounds(
        &mut self,
        call: ExprId,
        signature: &crate::libraries::GenericSig,
        bindings: &crate::symbol_resolver::GSigBinds,
    ) {
        for (expected, actual) in solved_declaration_bounds(signature, bindings) {
            if !self.receiver_is_assignable(actual, expected)
                && !self.nominal_function_bound_admits(actual, expected)
                && (self.postponed_call_mentions(actual) || self.postponed_call_mentions(expected))
            {
                self.expect_assignable(
                    expected,
                    actual,
                    self.call_callee_name_span(call),
                    "type argument",
                );
            }
        }
    }

    /// Receiver selection may admit a satisfiable active inference variable without publishing
    /// its solution. Concrete receivers still require ordinary strict assignability.
    pub(super) fn receiver_accepts_inference(&self, actual: Ty, expected: Ty) -> bool {
        self.receiver_is_assignable(actual, expected)
            || self.numeric_class_receiver_converts(actual, expected)
            || self.postponed_assignability_trial(expected, actual)
    }

    /// Test one symbolic assignability relation against cloned postponed-call frames. Selection
    /// may use the answer, but only the ordinary argument-commit path may publish the constraints.
    pub(super) fn postponed_assignability_trial(&self, expected: Ty, actual: Ty) -> bool {
        if !(self.postponed_call_mentions(expected) || self.postponed_call_mentions(actual))
            || !call_constraints::postponed_argument_constraint_is_satisfiable(
                self, expected, actual,
            )
        {
            return false;
        }
        let source = self.fed_source();
        let inferred = crate::symbol_resolver::collect_assignability_constraints_from_symbols(
            &source, expected, actual,
        );
        let mut bindings = crate::symbol_resolver::GSigBinds::default();
        let mut shadowed = crate::fx_hash::HashSet::default();
        for constraints in self.postponed_call_constraints.iter().rev() {
            let mut trial = constraints.clone();
            trial.constrain_assignable(&source, expected, actual, &inferred, &shadowed);
            for formal in &trial.formals {
                if !shadowed.contains(formal) {
                    if let Some(solution) = self.postponed_solution(&trial, formal) {
                        bindings.insert(crate::types::TyParamName::new(formal), solution);
                    }
                }
            }
            shadowed.extend(constraints.formals.iter().cloned());
        }
        let expected = crate::symbol_resolver::ty_subst_keep_unbound(expected, &bindings);
        let actual = crate::symbol_resolver::ty_subst_keep_unbound(actual, &bindings);
        self.receiver_is_assignable(actual, expected)
    }

    /// Defer an unresolved member on a still-symbolic postponed lambda input. The call solution
    /// rechecks the expression with its concrete input and reports an unresolved error at commit.
    pub(super) fn defer_postponed_member_error(
        &mut self,
        receiver: Ty,
        expression: Option<ExprId>,
        span: Span,
        name: &str,
    ) -> bool {
        let Some(expression) = expression else {
            return false;
        };
        let Some(frame) = self
            .postponed_call_constraints
            .iter_mut()
            .rev()
            .find(|constraints| constraints.mentions_formal(receiver))
        else {
            return false;
        };
        let receiver_var = match receiver.non_null().kind() {
            TyKind::DefinitelyNotNull(inner) => inner.ty_param_name(),
            _ => receiver.non_null().ty_param_name(),
        };
        let unconstrained = receiver_var.and_then(|formal| {
            let formal = crate::types::TyParamName::new(formal);
            let open = frame.formals.contains(&formal)
                && !frame.bare_inputs.contains(&formal)
                && !frame.lower.contains_key(formal.as_str())
                && !frame.upper.contains_key(&formal);
            open.then(|| frame.variables.declared_formal(formal.as_str()).to_string())
        });
        let diagnostic = DeferredMemberError {
            expression,
            span,
            name: name.to_string(),
            unconstrained,
        };
        if !frame.deferred_member_errors.contains(&diagnostic) {
            frame.deferred_member_errors.push(diagnostic);
        }
        true
    }

    /// Defer or silence a member-call failure during the constraint-collection visit of a
    /// postponed builder call. The enclosing invocation rechecks the lambda after solving its
    /// variables, while a call on a still-unconstrained bare variable fails even if solved later.
    pub(super) fn defer_postponed_receiver_call_error(
        &mut self,
        receiver: Ty,
        arg_tys: &[Ty],
        call: ExprId,
        name: &str,
        has_rejected_candidates: bool,
    ) -> bool {
        if self.postponed_call_mentions(receiver) {
            if !has_rejected_candidates {
                let span = self.call_callee_name_span(call);
                self.defer_postponed_member_error(receiver, Some(call), span, name);
            }
            return true;
        }
        arg_tys
            .iter()
            .any(|argument| self.postponed_call_mentions(*argument))
    }

    pub(super) fn apply_postponed_call_bindings(&self, ty: Ty) -> Ty {
        self.postponed_call_constraints
            .iter()
            .rev()
            .fold(ty, |ty, constraints| {
                crate::symbol_resolver::ty_subst_keep_unbound(ty, &constraints.lower)
            })
    }

    /// Whether every symbolic slot belongs to the surrounding declaration rather than to the
    /// inference problem currently being solved.
    pub(super) fn type_is_lexically_fixed(scope: &CheckerScope<'_>, ty: Ty) -> bool {
        let lexical_bindings = scope
            .lexical_tparam_identities()
            .into_iter()
            .map(|formal| {
                (
                    crate::types::TyParamName::from(formal),
                    Ty::obj("kotlin/Any"),
                )
            })
            .collect::<crate::symbol_resolver::GSigBinds>();
        !crate::symbol_resolver::ty_subst_keep_unbound(ty, &lexical_bindings).mentions_ty_param()
    }

    /// Whether `actual` certainly cannot be a value of the type parameter `expected` that an
    /// enclosing declaration fixes at `scope`. Only values of that very parameter (or of one bounded
    /// by it) are; its erased `Any?` bound is not a top type. A selected callee's still-open formal,
    /// on either side, is an inference variable instead and is left to the constraint system.
    pub(super) fn lexical_type_parameter_rejects(
        &self,
        scope: &CheckerScope<'_>,
        expected: Ty,
        actual: Ty,
    ) -> bool {
        expected.non_null().is_ty_param()
            && Self::type_is_lexically_fixed(scope, expected)
            && actual != Ty::Error
            && !actual.mentions_pending()
            && !self.postponed_call_mentions(actual)
            && Self::type_is_lexically_fixed(scope, actual)
            && !self.receiver_is_assignable(actual, expected)
    }
}

fn simple_callee_name(checker: &Checker<'_>, call: ExprId) -> Option<String> {
    let Expr::Call { callee, .. } = checker.file.expr(call) else {
        return None;
    };
    match checker.file.expr(*callee) {
        Expr::Name(name) => Some(name.clone()),
        _ => None,
    }
}

fn variable_bound(ty: Ty, identity: &str) -> Option<Ty> {
    match ty.kind() {
        TyKind::Var(name, bound) if name.as_str() == identity => Some(bound),
        TyKind::Nullable(inner)
        | TyKind::PlatformNullable(inner)
        | TyKind::MutabilityFlexible(inner)
        | TyKind::InProjection(inner)
        | TyKind::OutProjection(inner)
        | TyKind::DefinitelyNotNull(inner) => variable_bound(inner, identity),
        TyKind::Obj(_, arguments) => arguments
            .iter()
            .find_map(|argument| variable_bound(*argument, identity)),
        TyKind::Fun(signature) => signature
            .params
            .iter()
            .chain(std::iter::once(&signature.ret))
            .find_map(|part| variable_bound(*part, identity)),
        _ => None,
    }
}

/// Whether `closed` is `open` with each inference variable replaced by a ground type.
fn substitution_matches(open: Ty, closed: Ty) -> bool {
    match (open.kind(), closed.kind()) {
        (TyKind::Var(name, _), TyKind::Var(other, _)) if name == other => true,
        (TyKind::Var(..), _) => closed != Ty::Error && !closed.mentions_ty_param(),
        (TyKind::Obj(left, left_arguments), TyKind::Obj(right, right_arguments)) => {
            left == right
                && left_arguments.len() == right_arguments.len()
                && left_arguments
                    .iter()
                    .zip(right_arguments.iter())
                    .all(|(left, right)| substitution_matches(*left, *right))
        }
        (TyKind::Nullable(left), TyKind::Nullable(right))
        | (TyKind::PlatformNullable(left), TyKind::PlatformNullable(right))
        | (TyKind::MutabilityFlexible(left), TyKind::MutabilityFlexible(right)) => {
            substitution_matches(left, right)
        }
        _ => open == closed,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::libraries::EmptySymbolSource;

    fn formal(name: &str) -> Ty {
        Ty::ty_param(name, Ty::nullable(Ty::obj("kotlin/Any")))
    }

    #[test]
    fn a_call_owned_variables_own_shapes_are_not_constraints() {
        let declared = "example:build:V".to_string();
        let mut constraints =
            PostponedCallConstraints::for_formals(&[crate::types::TyParamName::new(&declared)]);
        let value = constraints.instantiate_type(formal(&declared));
        let name = constraints.formals[0].to_string();

        assert!(constraints.is_trivial_self_bound(&name, value, true));
        assert!(constraints.is_trivial_self_bound(
            &name,
            Ty::from(TyKind::DefinitelyNotNull(value)),
            true
        ));
        assert!(constraints.is_trivial_self_bound(&name, value, false));
        assert!(constraints.is_trivial_self_bound(&name, Ty::nullable(value), false));
        constraints.constrain_equal(&EmptySymbolSource, &name, value);

        assert!(constraints.lower.is_empty());
        assert!(constraints.upper.is_empty());
    }

    #[test]
    fn a_recursive_calls_variable_keeps_the_enclosing_formal_as_evidence() {
        let name = "example:recurse:T".to_string();
        let enclosing = formal(&name);
        let mut call =
            PostponedCallConstraints::for_formals(&[crate::types::TyParamName::new(&name)]);
        let call_owned = call.instantiate_type(enclosing);
        assert_ne!(call_owned, enclosing);

        call.constrain_equal(&EmptySymbolSource, &name, enclosing);
        let call_owned_name = call_owned.ty_param_name().expect("call-owned variable");
        assert_eq!(call.lower[call_owned_name], enclosing);

        let mut declared = PostponedCallConstraints::default();
        declared.merge(&EmptySymbolSource, call);
        assert_eq!(declared.lower[name.as_str()], enclosing);
    }

    #[test]
    fn a_rechecked_lambda_replaces_its_provisional_result_constraint() {
        let name = "example:specialize:R".to_string();
        let mut constraints =
            PostponedCallConstraints::for_formals(&[crate::types::TyParamName::new(&name)]);
        let formals = constraints.formals.clone();
        let result = constraints.instantiate_type(formal(&name));
        let declared = Ty::fun(vec![Ty::obj("example/Base")], result);
        let argument = ExprId(1);

        constraints.constrain_function_result(
            &EmptySymbolSource,
            argument,
            &formals,
            declared,
            Ty::fun(vec![Ty::obj("example/Base")], Ty::obj("kotlin/Any")),
        );
        assert_eq!(
            constraints.lower[formals[0].as_str()],
            Ty::obj("kotlin/Any")
        );

        constraints.constrain_function_result(
            &EmptySymbolSource,
            argument,
            &formals,
            declared,
            Ty::fun(vec![Ty::obj("example/Derived")], Ty::String),
        );
        assert_eq!(constraints.lower[formals[0].as_str()], Ty::String);
    }

    #[test]
    fn closing_a_nested_call_frame_leaves_the_enclosing_lambda_frame() {
        let frame = |call: u32, formal: &str| {
            PostponedCallConstraints::for_call(
                PostponedCallSite {
                    compilation: 2,
                    file: 0,
                    call: ExprId(call),
                    argument: crate::diag::Span::new(0, 0),
                },
                &[crate::types::TyParamName::new(formal)],
            )
        };
        let outer = frame(11, "E");
        let inner = frame(20, "R");
        let inner_site = crate::types::call_site_variable(inner.formals[0])
            .expect("nested frame formal")
            .site;
        let mut frames = vec![outer, inner];
        let closed = pop_frames_belonging_to(&mut frames, inner_site);
        assert_eq!(closed.len(), 1, "the nested call left its frame open");
        assert_eq!(
            frames.len(),
            1,
            "closing the nested call consumed the enclosing lambda frame"
        );
        let again = pop_frames_belonging_to(&mut frames, inner_site);
        assert!(
            again.is_empty(),
            "the nested frame was still open after it was closed"
        );
        assert_eq!(frames.len(), 1);
    }
}
