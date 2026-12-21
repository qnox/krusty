//! Call-site type-variable constraint collection, propagation, and solving.

use super::*;
use crate::types::TyKind;

pub(crate) fn infer_generic_call_constraints_from_symbols(
    source: &dyn SymbolSource,
    generic_sig: &GenericSig,
    actuals: impl IntoIterator<Item = (usize, Ty, bool)>,
    vararg_index: Option<usize>,
) -> InferredCallBindings {
    infer_generic_call_constraints_with_receiver_and_argument_ordinals(
        source,
        generic_sig,
        None,
        actuals
            .into_iter()
            .enumerate()
            .map(|(argument, (parameter, actual, whole_array))| {
                (argument, parameter, actual, whole_array)
            }),
        vararg_index,
    )
}

/// Whether an integer literal argument adds no constraint of its own because every formal it
/// touches is already fixed by the other arguments to a type the literal adapts to (`13` against
/// `S = Byte` fixed by a `Column<Byte>`). Kotlin integer literals are adaptable lower bounds, not
/// fixed `Int`s, so a literal that fits what the rest of the call fixed must not widen it.
pub(crate) fn integer_literal_adapts_to_existing_bindings(
    source: &dyn SymbolSource,
    signature: &GenericSig,
    literal: (usize, Ty, bool),
    vararg_index: Option<usize>,
    preliminary: &GSigBinds,
    adapts_to: impl Fn(Ty) -> bool,
) -> bool {
    let constrained =
        infer_generic_call_constraints_from_symbols(source, signature, [literal], vararg_index);
    !constrained.bindings.is_empty()
        && constrained.bindings.keys().all(|formal| {
            preliminary
                .get(formal)
                .is_some_and(|&target| adapts_to(target))
        })
}

/// Infer value-argument constraints together with the callable's semantic extension receiver.
/// Receiver evidence participates in the same declaration-bound graph but has no source-argument
/// ordinal, so it cannot be misreported as an argument mismatch.
pub(crate) fn infer_generic_call_constraints_with_receiver_from_symbols(
    source: &dyn SymbolSource,
    generic_sig: &GenericSig,
    actual_receiver: Option<Ty>,
    actuals: impl IntoIterator<Item = (usize, Ty, bool)>,
    vararg_index: Option<usize>,
) -> InferredCallBindings {
    infer_generic_call_constraints_with_receiver_and_argument_ordinals(
        source,
        generic_sig,
        actual_receiver,
        actuals
            .into_iter()
            .enumerate()
            .map(|(argument, (parameter, actual, whole_array))| {
                (argument, parameter, actual, whole_array)
            }),
        vararg_index,
    )
}

/// The same constraint operation with an explicit source-argument ordinal. A non-denotable
/// conditional contributes each branch type as a lower constraint while every constituent still
/// belongs to the one source argument for diagnostics.
pub(crate) fn infer_generic_call_constraints_with_argument_ordinals(
    source: &dyn SymbolSource,
    generic_sig: &GenericSig,
    actuals: impl IntoIterator<Item = (usize, usize, Ty, bool)>,
    vararg_index: Option<usize>,
) -> InferredCallBindings {
    infer_generic_call_constraints_with_receiver_and_argument_ordinals(
        source,
        generic_sig,
        None,
        actuals,
        vararg_index,
    )
}

fn infer_generic_call_constraints_with_receiver_and_argument_ordinals(
    source: &dyn SymbolSource,
    generic_sig: &GenericSig,
    actual_receiver: Option<Ty>,
    actuals: impl IntoIterator<Item = (usize, usize, Ty, bool)>,
    vararg_index: Option<usize>,
) -> InferredCallBindings {
    let mut constraints = CallInferenceConstraints::default();
    // A nullable value at a Java `T!` parameter fixes `T` only when no other argument supplies a
    // declaration-shaped constraint for that same formal. With `write(Slot<Boolean>, null)`, the
    // invariant `Slot<T>` owns the selected binding and the root flexible slot merely admits null;
    // with `singletonList(nullable)`, the flexible slot is the sole evidence and still fixes `T`
    // to the nullable type. Defer those root-only constraints until all structural inputs exist.
    let mut deferred_flexible_roots = Vec::new();
    let mut invariantly_fixed = crate::fx_hash::HashSet::default();
    if let (Some(shape), Some(actual)) = (generic_sig.receiver, actual_receiver) {
        collect_call_inference_constraints(
            source,
            shape,
            actual,
            ConstraintPosition::Lower,
            ConstraintOrigin::Receiver,
            &mut constraints,
        );
    }
    for (argument, parameter, actual, whole_array) in actuals {
        let Some(mut shape) = generic_sig.params.get(parameter).copied() else {
            continue;
        };
        if vararg_index == Some(parameter)
            && (!whole_array || actual.non_null().array_elem().is_none())
        {
            let Some(element) = shape.array_elem() else {
                continue;
            };
            shape = element;
        }
        // Callable references and function values constrain a functional-interface parameter
        // through its single abstract method, not through their nominal `KFunctionN`/`FunctionN`
        // carrier. This belongs at the constraint seam: callers that need the full upper/lower
        // relation and callers that need only solved bindings must observe the same inference.
        if actual.non_null().is_fun() {
            if let Some(sam) = semantic_sam_signature(source, shape) {
                shape = Ty::fun_with_shape(
                    sam.params,
                    sam.ret,
                    sam.context_count,
                    sam.has_receiver,
                    sam.suspend,
                );
            }
        }
        if let Some((variable, actual)) = flexible_variable_argument(shape, actual) {
            deferred_flexible_roots.push((argument, variable, actual));
            continue;
        }
        collect_call_inference_constraints(
            source,
            shape,
            actual,
            ConstraintPosition::Lower,
            ConstraintOrigin::Argument(argument),
            &mut constraints,
        );
        for (index, formal) in generic_sig.formals.iter().enumerate() {
            if constraints.lower.contains_key(formal.as_str())
                && formal_variance_in_type(source, shape, formal)
                    == Some(crate::types::TypeVariance::Invariant)
            {
                invariantly_fixed.insert(*formal);
                let nullable_formal = generic_sig.formal_bounds.get(index).is_none_or(|bounds| {
                    bounds.iter().all(|bound| bound.upper_bound_admits_null())
                });
                if formal_fixed_exactly_by(source, shape, formal, nullable_formal) {
                    constraints
                        .invariant_arguments
                        .entry(formal.to_string())
                        .or_default()
                        .push(argument);
                }
            }
        }
    }
    for (argument, variable, actual) in deferred_flexible_roots {
        let (TyKind::TyParam(formal, _) | TyKind::Var(formal, _)) = variable.kind() else {
            unreachable!("deferred flexible root is a declaration variable")
        };
        if invariantly_fixed.contains(formal.as_str()) {
            continue;
        }
        // A bare `null` has no type of its own. It still contributes `Nothing?`, but it does not
        // freeze the variable: `completedFuture(null)` expected as `Future<String>` fixes `U` to
        // `String`, and the platform parameter accepts the null. A nullable value (`String?`)
        // does freeze it, so a non-null expectation cannot widen that value back.
        let null_only = actual == Ty::Null
            || matches!(actual.kind(), TyKind::Nullable(inner) if inner == Ty::Nothing);
        if !null_only {
            constraints
                .nullable_flexible_roots
                .insert(formal.to_string());
        }
        // The root was `actual <: T!`. The variable extracted above keeps its declared bound,
        // which for a Java parameter is the upper face (`Any?`), not another platform wrapper.
        let actual = if source.precise_flexible_lower_constraint() {
            precise_nullable_lower(actual)
        } else {
            actual
        };
        collect_call_inference_constraints(
            source,
            variable,
            actual,
            ConstraintPosition::Lower,
            ConstraintOrigin::Argument(argument),
            &mut constraints,
        );
    }
    constraints.solve(source, generic_sig)
}

#[derive(Clone, Copy)]
enum ConstraintPosition {
    Lower,
    Upper,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ConstraintOrigin {
    Receiver,
    Argument(usize),
}

impl ConstraintPosition {
    fn through(self, variance: crate::types::TypeVariance) -> Self {
        match variance {
            crate::types::TypeVariance::In => match self {
                Self::Lower => Self::Upper,
                Self::Upper => Self::Lower,
            },
            crate::types::TypeVariance::Invariant | crate::types::TypeVariance::Out => self,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct LowerConstraintInput {
    actual: Ty,
    origin: ConstraintOrigin,
    synthesized_dnn: bool,
}

#[derive(Default)]
struct CallInferenceConstraints {
    lower: GSigBinds,
    lower_inputs: crate::fx_hash::HashMap<String, Vec<LowerConstraintInput>>,
    upper: crate::fx_hash::HashMap<String, Vec<Ty>>,
    /// Arguments whose parameter mentions the formal only at invariant positions. Their inputs fix
    /// the formal exactly, so a later argument's input must fit inside them.
    invariant_arguments: crate::fx_hash::HashMap<String, Vec<usize>>,
    /// Java root-flexible variables fixed by a nullable value argument. Both interval faces become
    /// that nullable type, so a later invariant expected result must not widen the variable back to
    /// a non-null type whose flexible parameter would merely accept the original argument.
    nullable_flexible_roots: crate::fx_hash::HashSet<String>,
}

/// Type-variable constraints implied by one semantic assignability relation (`actual <: expected`).
/// Unlike call inference, either side may contain variables owned by an enclosing postponed call.
/// Keeping this relation source-aware is essential for applied supertypes: `Set<String>` flowing to
/// `Collection<E>` constrains `E`, and `MutableSet<E>` flowing to
/// `MutableCollection<in String>` constrains that same enclosing `E` in the opposite position.
pub(crate) struct AssignabilityConstraints {
    pub lower: GSigBinds,
    pub upper: crate::fx_hash::HashMap<String, Vec<Ty>>,
}

pub(crate) fn collect_assignability_constraints_from_symbols(
    source: &dyn SymbolSource,
    expected: Ty,
    actual: Ty,
) -> AssignabilityConstraints {
    fn actual_side(
        source: &dyn SymbolSource,
        expected: Ty,
        actual: Ty,
        position: ConstraintPosition,
        constraints: &mut CallInferenceConstraints,
    ) {
        let actual = actual.projection_inner().unwrap_or(actual);
        match actual.kind() {
            TyKind::TyParam(name, _) | TyKind::Var(name, _) => {
                let expected = expected.projection_inner().unwrap_or(expected);
                constraints.insert(
                    source,
                    name.as_str(),
                    expected,
                    position,
                    ConstraintOrigin::Receiver,
                    false,
                );
            }
            TyKind::DefinitelyNotNull(inner) => {
                let expected = match position {
                    ConstraintPosition::Upper => Ty::nullable(expected),
                    ConstraintPosition::Lower => expected,
                };
                actual_side(source, expected, inner, position, constraints)
            }
            TyKind::Nullable(inner) | TyKind::PlatformNullable(inner) => {
                actual_side(source, expected.non_null(), inner, position, constraints)
            }
            TyKind::MutabilityFlexible(inner) => {
                actual_side(source, expected, inner, position, constraints)
            }
            TyKind::Fun(actual) => {
                let TyKind::Fun(expected) = expected.non_null().kind() else {
                    return;
                };
                for (&expected, &actual) in expected.params.iter().zip(&actual.params) {
                    actual_side(
                        source,
                        expected,
                        actual,
                        ConstraintPosition::Lower,
                        constraints,
                    );
                }
                actual_side(
                    source,
                    expected.ret,
                    actual.ret,
                    ConstraintPosition::Upper,
                    constraints,
                );
            }
            TyKind::Obj(actual_owner, _) => {
                let Some(expected_owner) = expected.non_null().obj_internal() else {
                    return;
                };
                let applied = if actual_owner == expected_owner {
                    actual
                } else {
                    receiver_hierarchy(source, actual)
                        .into_iter()
                        .map(|(ty, _)| ty)
                        .find(|ty| ty.obj_internal() == Some(expected_owner))
                        .unwrap_or(actual)
                };
                let (TyKind::Obj(owner, actual_arguments), TyKind::Obj(_, expected_arguments)) =
                    (applied.non_null().kind(), expected.non_null().kind())
                else {
                    return;
                };
                if owner != expected_owner {
                    return;
                }
                let variances = source
                    .classifier(owner)
                    .map(|classifier| classifier.type_param_variances.clone())
                    .unwrap_or_default();
                for (index, (&expected, &actual)) in
                    expected_arguments.iter().zip(actual_arguments).enumerate()
                {
                    let (expected, position) = match expected.kind() {
                        TyKind::InProjection(inner) => (inner, ConstraintPosition::Lower),
                        TyKind::OutProjection(inner) => (inner, ConstraintPosition::Upper),
                        TyKind::StarProjection(_) => continue,
                        _ => {
                            let position = match variances
                                .get(index)
                                .copied()
                                .unwrap_or(crate::types::TypeVariance::Invariant)
                            {
                                crate::types::TypeVariance::In => ConstraintPosition::Lower,
                                crate::types::TypeVariance::Out => ConstraintPosition::Upper,
                                // Equality supplies a usable lower solution; ordinary
                                // applicability still enforces the invariant relation.
                                crate::types::TypeVariance::Invariant => ConstraintPosition::Lower,
                            };
                            (expected, position)
                        }
                    };
                    actual_side(source, expected, actual, position, constraints);
                }
            }
            _ => {}
        }
    }

    let mut constraints = CallInferenceConstraints::default();
    collect_call_inference_constraints(
        source,
        expected,
        actual,
        ConstraintPosition::Lower,
        ConstraintOrigin::Receiver,
        &mut constraints,
    );
    actual_side(
        source,
        expected,
        actual,
        ConstraintPosition::Upper,
        &mut constraints,
    );
    AssignabilityConstraints {
        lower: constraints.lower,
        upper: constraints.upper,
    }
}

pub(crate) struct InferredCallBindings {
    pub bindings: GSigBinds,
    /// Every lower constraint before it is approximated to one denotable binding. Callers that
    /// model Kotlin's non-denotable intersection result consume these only after candidate
    /// selection; ordinary applicability continues to use `bindings`.
    pub lower_inputs: crate::fx_hash::HashMap<String, Vec<Ty>>,
    pub upper_only: crate::fx_hash::HashSet<String>,
    pub upper_bounds: crate::fx_hash::HashMap<String, Vec<Ty>>,
    /// Variables whose flexible root parameter was collapsed to a nullable argument.
    pub nullable_flexible_roots: crate::fx_hash::HashSet<String>,
    /// A definite violation from argument evidence. Bounds still containing this call's open
    /// formals are checked after explicit and expected-result bindings are complete.
    pub bound_violation: Option<GenericBoundViolation>,
    /// Every argument the constraint system rejects, in argument order; `bound_violation` is the
    /// first of them.
    pub bound_violations: Vec<GenericBoundViolation>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct GenericBoundViolation {
    /// Ordinal in the mapped actual-argument stream supplied to constraint collection.
    pub argument: usize,
    pub expected: Ty,
    pub actual: Ty,
    /// Index of the violated formal in the signature's formals.
    pub formal: usize,
    /// Whether the rejected argument was the formal's only evidence. kotlinc then also reports
    /// that the formal cannot be inferred: rejecting the contradicting constraint leaves none.
    pub uninferred: bool,
}

impl InferredCallBindings {
    /// Concrete solutions supplied solely by contravariant/input positions. A solution is
    /// publishable only when one observed upper is below every other observed upper; otherwise the
    /// constraint remains open and its caller may apply the language's bottom/default policy.
    pub(crate) fn tightest_upper_bindings(&self, source: &dyn SymbolSource) -> GSigBinds {
        self.upper_only
            .iter()
            .filter_map(|formal| {
                let upper_bounds = self.upper_bounds.get(formal)?;
                let selected = upper_bounds.iter().copied().find(|candidate| {
                    upper_bounds
                        .iter()
                        .all(|upper| resolution_subtype(source, *candidate, *upper))
                })?;
                Some((crate::types::TyParamName::from(formal), selected))
            })
            .collect()
    }

    /// The type published for a variable that has only upper bounds. One bound that sits under
    /// every other bound is that bound (`Context<Any>()` fixes `T` to `Any`). Otherwise the
    /// bounds are an intersection (`In<Int>()` and `In<String>()` fix `E` to `Int & String`),
    /// not `Nothing`: the call still returns a value.
    pub(crate) fn denotable_upper_binding(&self, source: &dyn SymbolSource, formal: &str) -> Ty {
        let Some(upper_bounds) = self.upper_bounds.get(formal) else {
            return Ty::Nothing;
        };
        let concrete = upper_bounds
            .iter()
            .copied()
            .filter(|bound| *bound != Ty::Error)
            .collect::<Vec<_>>();
        if let Some(selected) = concrete.iter().copied().find(|candidate| {
            concrete
                .iter()
                .all(|upper| resolution_subtype(source, *candidate, *upper))
        }) {
            return selected;
        }
        Ty::intersection(&concrete)
    }

    pub(crate) fn denotable_upper_bindings(&self, source: &dyn SymbolSource) -> Vec<(String, Ty)> {
        self.upper_only
            .iter()
            .map(|formal| (formal.clone(), self.denotable_upper_binding(source, formal)))
            .collect()
    }
}

/// The projected-return hazard records `Nothing` until an expected result replaces it.
pub(crate) fn seed_denotable_upper_placeholders(
    bindings: &mut GSigBinds,
    denotable: &[(String, Ty)],
) {
    for (formal, _) in denotable {
        bindings
            .entry(crate::types::TyParamName::new(formal))
            .or_insert(Ty::Nothing);
    }
}

/// Publish an upper-only solution when the call has not already fixed that formal.
///
/// An absent binding takes the denotable upper (`Int & String`, or the one bound that sits
/// under the others). The hazard placeholder `Nothing` is replaced by that upper when no
/// expected result chose `Nothing`. An expected result that the denotable upper already
/// satisfies (`intersect(In<Int>(), In<String>()): Any`) keeps the upper: the expectation
/// constrains the produced value and does not replace the input bounds. An expected type
/// that is more specific than the upper (`(): Nothing`) stays that type.
pub(crate) fn publish_denotable_upper_bindings(
    bindings: &mut GSigBinds,
    denotable: Vec<(String, Ty)>,
    expected_fixed: Option<&GSigBinds>,
    mut subtype: impl FnMut(Ty, Ty) -> bool,
) {
    for (formal, binding) in denotable {
        let expected_fixed = expected_fixed.and_then(|fixed| fixed.get(formal.as_str()).copied());
        match bindings.get(formal.as_str()).copied() {
            None => {
                bindings.insert(crate::types::TyParamName::new(&formal), binding);
            }
            Some(Ty::Nothing) if binding != Ty::Nothing && expected_fixed.is_none() => {
                bindings.insert(crate::types::TyParamName::new(&formal), binding);
            }
            Some(current)
                if expected_fixed.is_some_and(|expected| expected == current)
                    && binding != current
                    && subtype(binding, current) =>
            {
                bindings.insert(crate::types::TyParamName::new(&formal), binding);
            }
            _ => {}
        }
    }
}

/// Update preliminary call bindings from one checked argument through the shared constraint
/// system. Lower constraints merge into `bindings`; upper-only constraints (such as contravariant
/// function-parameter inputs) populate only formals that do not already have a lower binding,
/// keeping explicit type arguments fixed. Returns the formals constrained by this argument.
pub(crate) fn update_preliminary_argument_bindings(
    source: &dyn SymbolSource,
    signature: &GenericSig,
    explicit_type_arguments: impl ExplicitTypeArgumentFixity,
    argument: (usize, Ty, bool),
    vararg_index: Option<usize>,
    bindings: &mut GSigBinds,
) -> Vec<crate::types::TyParamName> {
    let inferred = infer_generic_call_constraints_from_symbols(
        source,
        signature,
        std::iter::once(argument),
        vararg_index,
    );
    let mut constrained = inferred.bindings.keys().copied().collect::<Vec<_>>();
    let denotable = inferred
        .denotable_upper_bindings(source)
        .into_iter()
        .filter(|(formal, _)| {
            !signature
                .formals
                .iter()
                .position(|candidate| candidate == formal)
                .is_some_and(|index| explicit_type_arguments.fixes(index))
        })
        .collect::<Vec<_>>();
    merge_generic_bindings(
        signature,
        explicit_type_arguments,
        bindings,
        inferred.bindings,
    );
    for (formal, binding) in &denotable {
        let publishes = match bindings.get(formal.as_str()).copied() {
            None => true,
            Some(Ty::Nothing) => *binding != Ty::Nothing,
            Some(_) => false,
        };
        if publishes {
            constrained.push(crate::types::TyParamName::new(formal));
        }
    }
    publish_denotable_upper_bindings(bindings, denotable, None, |left, right| {
        resolution_subtype(source, left, right)
    });
    constrained
}

impl CallInferenceConstraints {
    /// Record `actual` as a bound of `name`. Returns whether the system gained a constraint it did
    /// not already hold: an erroneous or self-referential input is dropped, and an input is stored
    /// in its normalized form, so a caller cannot compare the raw input against the stored set.
    fn insert(
        &mut self,
        source: &dyn SymbolSource,
        name: &str,
        actual: Ty,
        position: ConstraintPosition,
        origin: ConstraintOrigin,
        synthesized_dnn: bool,
    ) -> bool {
        if actual.mentions_error() {
            return false;
        }
        let actual = inference_actual(actual);
        if matches!(actual.kind(), TyKind::TyParam(actual_name, _) | TyKind::Var(actual_name, _) if actual_name == name)
        {
            return false;
        }
        // A capture is evidence only as a whole argument; one nested in a type is read through
        // the projection it was made from, so the value that contributes it and the projection
        // it was written as are one lower bound.
        let actual = if matches!(position, ConstraintPosition::Lower)
            && actual.mentions_capture()
            && !actual.non_null().is_captured()
        {
            let oracle = crate::symbol_resolver::SourceOracle(source);
            actual.approximate_published_captures(&|classifier, index| {
                crate::assignable::TypeOracle::type_param_variance(&oracle, classifier, index)
            })
        } else {
            actual
        };
        match position {
            ConstraintPosition::Lower => {
                let inputs = self.lower_inputs.entry(name.to_string()).or_default();
                if let Some(existing) = inputs
                    .iter_mut()
                    .find(|input| input.actual == actual && input.origin == origin)
                {
                    if existing.synthesized_dnn && !synthesized_dnn {
                        existing.synthesized_dnn = false;
                        return true;
                    }
                    return false;
                }
                inputs.push(LowerConstraintInput {
                    actual,
                    origin,
                    synthesized_dnn,
                });
                // A formal's FIRST lower constraint keeps a use-site projection intact (`B<*>`
                // against `B<T>` binds `T := out Any?` — the stand-in for kotlinc's captured type):
                // the parameter then substitutes back to the argument's own type, so the call stays
                // applicable, while the VALUE read out of it is approximated where it is recorded.
                // A second, concrete constraint merges as before, which strips the projection and
                // widens — an invariant occurrence then rejects the write, exactly as kotlinc does.
                // One type contributed twice (by two origins) is one lower bound, not a join.
                let mut distinct = Vec::with_capacity(inputs.len());
                for input in inputs.iter() {
                    if !distinct.contains(&input.actual) {
                        distinct.push(input.actual);
                    }
                }
                let merged = merge_inferred_lower_bounds_from_symbols(source, &distinct);
                self.lower
                    .insert(crate::types::TyParamName::new(name), merged);
            }
            ConstraintPosition::Upper => {
                let bounds = self.upper.entry(name.to_string()).or_default();
                if bounds.contains(&actual) {
                    return false;
                }
                bounds.push(actual);
            }
        }
        true
    }

    /// Propagate the declaration's direct variable bounds as constraints before collapsing them to
    /// one denotable solution. For `T : R` (`T <: R`), every lower bound of `T` is a lower bound of
    /// `R`, while every upper bound of `R` is an upper bound of `T`. A nullable bound `T : R?`
    /// admits null itself, so a lower bound `X` of `T` says only `X & Any <: R`.
    ///
    /// A classifier bound is incorporated the same way: each lower bound of `E` must reach
    /// `E : EntityID<T>?`, so its applied `EntityID` supertype constrains `T` at the argument's
    /// position (`E := EntityID<X>` contributes `X` to `T`). A bound that mentions its own formal
    /// (`T : Comparable<T>`) relates the variable to itself and is left to bound checking.
    fn propagate_declaration_bounds(&mut self, source: &dyn SymbolSource, signature: &GenericSig) {
        // kotlinc incorporates a derived constraint only while its type is at most one level
        // deeper than the deepest constraint the call itself supplied. Mutually recursive bounds
        // over an expanding hierarchy (`A : Link<B>, B : Link<A>` with `Nest<T> :
        // Link<Nest<List<T>>>`) otherwise derive an ever deeper input on every pass.
        let depth_limit = self
            .lower_inputs
            .values()
            .flatten()
            .map(|input| input.actual)
            .chain(self.upper.values().flatten().copied())
            .map(type_depth)
            .max()
            .unwrap_or(0)
            + 1;
        loop {
            let mut changed = false;
            let lower = self.lower_inputs.clone();
            let upper = self.upper.clone();
            for (formal, bounds) in signature.formals.iter().zip(&signature.formal_bounds) {
                for bound in bounds {
                    if matches!(bound.non_null().kind(), TyKind::Obj(..))
                        && crate::types::ty_mentions_param(*bound, &signature.formals)
                        && !crate::types::ty_mentions_param(*bound, std::slice::from_ref(formal))
                    {
                        for &input in lower
                            .get(formal.as_str())
                            .map(Vec::as_slice)
                            .unwrap_or_default()
                        {
                            let mut incorporated = CallInferenceConstraints::default();
                            collect_call_inference_constraints(
                                source,
                                *bound,
                                input.actual,
                                ConstraintPosition::Lower,
                                input.origin,
                                &mut incorporated,
                            );
                            for (bound_formal, inputs) in incorporated.lower_inputs {
                                for bound_input in inputs {
                                    if type_depth(bound_input.actual) > depth_limit {
                                        continue;
                                    }
                                    changed |= self.insert(
                                        source,
                                        bound_formal.as_str(),
                                        bound_input.actual,
                                        ConstraintPosition::Lower,
                                        bound_input.origin,
                                        bound_input.synthesized_dnn,
                                    );
                                }
                            }
                            for (bound_formal, inputs) in incorporated.upper {
                                for input in inputs {
                                    if type_depth(input) > depth_limit {
                                        continue;
                                    }
                                    changed |= self.insert(
                                        source,
                                        bound_formal.as_str(),
                                        input,
                                        ConstraintPosition::Upper,
                                        ConstraintOrigin::Receiver,
                                        false,
                                    );
                                }
                            }
                        }
                        continue;
                    }
                    let (TyKind::TyParam(bound_formal, _) | TyKind::Var(bound_formal, _)) =
                        bound.non_null().kind()
                    else {
                        continue;
                    };
                    if !signature.formals.contains(&bound_formal) {
                        continue;
                    }
                    for &input in lower
                        .get(formal.as_str())
                        .map(Vec::as_slice)
                        .unwrap_or_default()
                    {
                        let propagated = if bound.is_nullable() {
                            input.actual.contributed_through_nullable_formal()
                        } else {
                            input.actual
                        };
                        let synthesized_dnn = input.synthesized_dnn
                            || (bound.is_nullable()
                                && matches!(propagated.kind(), TyKind::DefinitelyNotNull(_))
                                && !matches!(input.actual.kind(), TyKind::DefinitelyNotNull(_)));
                        changed |= self.insert(
                            source,
                            bound_formal.as_str(),
                            propagated,
                            ConstraintPosition::Lower,
                            input.origin,
                            synthesized_dnn,
                        );
                    }
                    for &actual in upper
                        .get(bound_formal.as_str())
                        .map(Vec::as_slice)
                        .unwrap_or_default()
                    {
                        changed |= self.insert(
                            source,
                            formal,
                            actual,
                            ConstraintPosition::Upper,
                            ConstraintOrigin::Receiver,
                            false,
                        );
                    }
                }
            }
            if !changed {
                break;
            }
        }
    }

    /// The arguments kotlinc's constraint system rejects for `formal`, adding their inputs in
    /// argument order. An argument is rejected when one of its inputs leaves a declared bound
    /// (`bounds`, empty when the bounds admit every input) or contradicts an earlier accepted
    /// invariant fixation: `same(mutableListOf<Square>(), shape)` fixes `T` to `Square` and then
    /// rejects `shape`, rather than joining both inputs to `Shape` and rejecting the list. A
    /// rejected argument contributes nothing, so it neither fixes the formal nor widens the solution
    /// a later argument is checked against. When every argument is rejected, the formal is left
    /// with no evidence: each violation is then `uninferred`.
    fn rejected_arguments(
        &self,
        source: &dyn SymbolSource,
        formal: &str,
        index: usize,
        bounds: &[Ty],
    ) -> Vec<GenericBoundViolation> {
        let fixing = self
            .invariant_arguments
            .get(formal)
            .map(Vec::as_slice)
            .unwrap_or_default();
        let lowers = self
            .lower_inputs
            .get(formal)
            .map(Vec::as_slice)
            .unwrap_or_default();
        let mut prior: Option<Ty> = None;
        let mut fixed: Option<Ty> = None;
        let mut accepted = false;
        let mut rejected = Vec::new();
        // One argument may contribute several inputs (each branch of a conditional); they are
        // accepted or rejected together.
        for group in lowers.chunk_by(|left, right| left.origin == right.origin) {
            let ConstraintOrigin::Argument(argument) = group[0].origin else {
                for &input in group {
                    prior = Some(
                        prior
                            .map(|known| {
                                merge_inferred_ty_from_symbols(Some(source), known, input.actual)
                            })
                            .unwrap_or(input.actual),
                    );
                }
                accepted = true;
                continue;
            };
            let invariant = fixing.contains(&argument);
            let mut trial = prior;
            let mut contradiction = None;
            for &input in group {
                let actual = input.actual;
                if let Some(expected) = fixed {
                    if !resolution_subtype(source, actual, expected)
                        || (invariant && !resolution_subtype(source, expected, actual))
                    {
                        contradiction = Some((expected, actual));
                        break;
                    }
                }
                let merged = trial
                    .map(|known| merge_inferred_ty_from_symbols(Some(source), known, actual))
                    .unwrap_or(actual);
                let mut trial_bindings = self.lower.clone();
                trial_bindings.insert(crate::types::TyParamName::new(formal), merged);
                if !bounds.iter().all(|bound| {
                    resolution_subtype(
                        source,
                        actual,
                        ty_subst_keep_unbound(*bound, &trial_bindings),
                    )
                }) {
                    let expected = trial.unwrap_or_else(|| {
                        bounds
                            .first()
                            .map(|bound| ty_subst_keep_unbound(*bound, &trial_bindings))
                            .unwrap_or(actual)
                    });
                    contradiction = Some((expected, actual));
                    break;
                }
                trial = Some(merged);
            }
            match contradiction {
                Some((expected, actual)) => rejected.push(GenericBoundViolation {
                    argument,
                    expected,
                    actual,
                    formal: index,
                    uninferred: false,
                }),
                None => {
                    prior = trial;
                    accepted = true;
                    if invariant && fixed.is_none() {
                        fixed = Some(group[0].actual);
                    }
                }
            }
        }
        if !accepted {
            for violation in &mut rejected {
                violation.uninferred = true;
            }
        }
        rejected
    }

    fn solve(mut self, source: &dyn SymbolSource, signature: &GenericSig) -> InferredCallBindings {
        self.propagate_declaration_bounds(source, signature);
        let mut bound_violations = Vec::new();
        // Lower bounds and the declaration's upper bounds are one constraint system. A raw join may
        // be wider than the declared bound (`Int` + `Double` joins to `Any` in the nominal fallback,
        // while `<T : Number>` has the valid and more precise solution `Number`). Retain every lower
        // input until this point and select a declared bound only when it admits them all and the
        // complete declared-bound graph accepts that substitution.
        for (index, formal) in signature.formals.iter().enumerate() {
            let Some(mut current) = self.lower.get(formal.as_str()).copied() else {
                continue;
            };
            let declared_bounds = signature
                .formal_bounds
                .get(index)
                .map(Vec::as_slice)
                .unwrap_or_default();
            // An applied bound may depend on a formal that has no argument evidence yet.
            // Rejecting `B : Marker<A>` against `Marker<Int>` before the call supplies A is
            // premature. Keep concrete and caller-owned bounds here; completed-binding admission
            // checks every declared bound after explicit/result context has been applied.
            let bounds = declared_bounds
                .iter()
                .copied()
                .filter(|bound| {
                    !crate::types::ty_mentions_param(
                        ty_subst_keep_unbound(*bound, &self.lower),
                        &signature.formals,
                    )
                })
                .collect::<Vec<_>>();
            // A nullable position initially contributes `T & Any` so a genuinely non-null formal
            // bound can accept a caller parameter whose own bound admits null. Do not publish that
            // extra intersection when the formal's declaration already accepts the original `T`:
            // an unconstrained/default-nullable constructor variable must remain the caller's exact
            // parameter in its invariant result. Direct `T & Any` arguments are never stripped back
            // to `T`: only inputs synthesized by nullable-formal absorption may relax.
            if let TyKind::DefinitelyNotNull(original) = current.kind() {
                let lowers = self
                    .lower_inputs
                    .get(formal.as_str())
                    .map(Vec::as_slice)
                    .unwrap_or_default();
                let only_synthesized_dnn = lowers
                    .iter()
                    .any(|input| input.actual == current && input.synthesized_dnn)
                    && lowers
                        .iter()
                        .all(|input| input.actual != current || input.synthesized_dnn);
                let original_fits = only_synthesized_dnn
                    && bounds.len() == declared_bounds.len()
                    && bounds.iter().all(|bound| {
                        resolution_subtype(
                            source,
                            original,
                            ty_subst_keep_unbound(*bound, &self.lower),
                        )
                    });
                if original_fits {
                    self.lower
                        .insert(crate::types::TyParamName::new(formal), original);
                    current = original;
                }
            }
            let lowers = self
                .lower_inputs
                .get(formal.as_str())
                .map(Vec::as_slice)
                .unwrap_or_default();
            // `lower_inputs` are the contributions collected after nullable-formal absorption, not
            // the types written at the call. A merged `Any` can fit `R : Any` while a bare `T : Any?`
            // input does not; keep that input on the violation path. A star read through `T?` is
            // already stored as non-null `Any`, so this does not re-impose the pre-normalization type.
            let contributed_fits = |candidate: Ty| {
                bounds.iter().all(|bound| {
                    resolution_subtype(
                        source,
                        candidate,
                        ty_subst_keep_unbound(*bound, &self.lower),
                    )
                })
            };
            let fixed_invariantly = self.invariant_arguments.contains_key(formal.as_str());
            if bounds.is_empty()
                || (contributed_fits(current)
                    && lowers.iter().all(|input| contributed_fits(input.actual)))
            {
                if fixed_invariantly {
                    bound_violations.extend(self.rejected_arguments(source, formal, index, &[]));
                }
                continue;
            }
            let mut candidates = bounds
                .iter()
                .map(|bound| ty_subst_keep_unbound(*bound, &self.lower))
                .filter(|candidate| !candidate.mentions_ty_param())
                .filter(|candidate| {
                    lowers
                        .iter()
                        .all(|input| resolution_subtype(source, input.actual, *candidate))
                })
                .filter(|candidate| {
                    let mut trial = self.lower.clone();
                    trial.insert(crate::types::TyParamName::new(formal), *candidate);
                    bounds.iter().all(|bound| {
                        resolution_subtype(
                            source,
                            *candidate,
                            ty_subst_keep_unbound(*bound, &trial),
                        )
                    })
                })
                .collect::<Vec<_>>();
            candidates.dedup();
            if let [candidate] = candidates.as_slice() {
                let candidate = *candidate;
                if fixed_invariantly {
                    let rejected = self.rejected_arguments(source, formal, index, &[]);
                    if !rejected.is_empty() {
                        bound_violations.extend(rejected);
                        continue;
                    }
                }
                self.lower
                    .insert(crate::types::TyParamName::new(formal), candidate);
                continue;
            }
            bound_violations.extend(self.rejected_arguments(source, formal, index, &bounds));
        }
        // One argument can reject several formals; each keeps its own evidence, in argument order.
        bound_violations.sort_by_key(|violation: &GenericBoundViolation| {
            (violation.argument, violation.formal)
        });
        bound_violations.dedup_by_key(|violation| (violation.argument, violation.formal));
        let upper_only = self
            .upper
            .iter()
            .filter_map(|(formal, upper)| {
                (!self.lower.contains_key(formal.as_str())
                    && upper.iter().any(|constraint| *constraint != Ty::Error))
                .then_some(formal.clone())
            })
            .collect();
        InferredCallBindings {
            bindings: self.lower,
            lower_inputs: self
                .lower_inputs
                .into_iter()
                .map(|(formal, inputs)| {
                    (
                        formal,
                        inputs.into_iter().map(|input| input.actual).collect(),
                    )
                })
                .collect(),
            upper_only,
            upper_bounds: self.upper,
            nullable_flexible_roots: self.nullable_flexible_roots,
            bound_violation: bound_violations.first().copied(),
            bound_violations,
        }
    }
}

/// The nesting depth of a type's arguments, as kotlinc measures it for incorporation: a type with
/// no arguments is 1, and each level of type arguments, function parameters or result adds one.
/// Nullability, flexibility, projections and definite non-nullness do not add a level.
fn type_depth(ty: Ty) -> usize {
    match ty.kind() {
        TyKind::Obj(_, arguments) => {
            1 + arguments.iter().copied().map(type_depth).max().unwrap_or(0)
        }
        TyKind::Fun(function) => {
            1 + function
                .params
                .iter()
                .copied()
                .chain(std::iter::once(function.ret))
                .map(type_depth)
                .max()
                .unwrap_or(0)
        }
        TyKind::Intersection(parts) => parts.iter().copied().map(type_depth).max().unwrap_or(1),
        TyKind::Nullable(inner)
        | TyKind::PlatformNullable(inner)
        | TyKind::MutabilityFlexible(inner)
        | TyKind::InProjection(inner)
        | TyKind::OutProjection(inner)
        | TyKind::StarProjection(inner)
        | TyKind::RawProjection(inner)
        | TyKind::DefinitelyNotNull(inner) => type_depth(inner),
        _ => 1,
    }
}

/// kotlinc's `simplifyLowerConstraint`: `Foo <: T!` constrains `T` from below by the flexible
/// `Foo!`, so a variable reached through a Java type argument infers a platform type. The provider
/// records that occurrence's flexibility on the variable's bound, so `LinkedHashMap(map)` with
/// `map: Map<String, Int>` is a `LinkedHashMap<String!, Int!>`. A nullable or null-only actual
/// keeps its own nullability (`Foo? <: T!` is `Foo? <: T`), and a projection is not a type.
/// An already flexible actual stays as it is. A type variable stays rigid: its flexibility is
/// recorded on its bound, not by a platform wrapper, and wrapping it reads as `X & Any!`.
/// `+PreciseSimplificationToFlexibleLowerConstraint` reads `Foo? <: T!` as `(Foo .. Foo?)`.
fn precise_nullable_lower(actual: Ty) -> Ty {
    if actual == Ty::Null
        || matches!(
            actual.kind(),
            TyKind::TyParam(..) | TyKind::Var(..) | TyKind::DefinitelyNotNull(_)
        )
        || actual.projection_inner().is_some()
        || !actual.admits_null()
    {
        return actual;
    }
    let face = actual.non_null();
    if face == Ty::Error {
        actual
    } else {
        Ty::platform_nullable(face)
    }
}

fn flexible_lower_bound(precise: bool, bound: Ty, actual: Ty, position: ConstraintPosition) -> Ty {
    let reaches_flexibly = matches!(position, ConstraintPosition::Lower)
        && bound.is_platform_nullable()
        && !actual.admits_null()
        && !matches!(actual, Ty::Nothing | Ty::Error)
        && !matches!(
            actual.kind(),
            TyKind::TyParam(..) | TyKind::Var(..) | TyKind::DefinitelyNotNull(_)
        )
        && actual.projection_inner().is_none();
    if reaches_flexibly {
        return Ty::platform_nullable(actual);
    }
    // `+PreciseSimplificationToFlexibleLowerConstraint`: `Foo? <: T!` contributes
    // `(Foo .. Foo?)`, so a non-null expectation can still fix `T`. Without it the
    // nullable actual fixes `T` to `Foo?`.
    if precise
        && matches!(position, ConstraintPosition::Lower)
        && bound.is_platform_nullable()
        && actual.admits_null()
        && actual != Ty::Null
        && !matches!(
            actual.kind(),
            TyKind::TyParam(..) | TyKind::Var(..) | TyKind::DefinitelyNotNull(_)
        )
        && actual.projection_inner().is_none()
    {
        let face = actual.non_null();
        if face != Ty::Error {
            return Ty::platform_nullable(face);
        }
    }
    actual
}

fn collect_call_inference_constraints(
    source: &dyn SymbolSource,
    shape: Ty,
    actual: Ty,
    position: ConstraintPosition,
    origin: ConstraintOrigin,
    constraints: &mut CallInferenceConstraints,
) {
    collect_call_inference_constraints_with_provenance(
        source,
        shape,
        actual,
        position,
        origin,
        false,
        constraints,
    );
}

fn collect_call_inference_constraints_with_provenance(
    source: &dyn SymbolSource,
    shape: Ty,
    actual: Ty,
    position: ConstraintPosition,
    origin: ConstraintOrigin,
    synthesized_dnn: bool,
    constraints: &mut CallInferenceConstraints,
) {
    match shape.kind() {
        TyKind::TyParam(name, bound) | TyKind::Var(name, bound) => {
            let actual = flexible_lower_bound(
                source.precise_flexible_lower_constraint(),
                bound,
                actual,
                position,
            );
            constraints.insert(
                source,
                name.as_str(),
                actual,
                position,
                origin,
                synthesized_dnn,
            );
        }
        TyKind::DefinitelyNotNull(inner) => {
            if matches!(position, ConstraintPosition::Lower)
                && (actual.is_nullable()
                    || actual == Ty::Null
                    || (matches!(actual.kind(), TyKind::TyParam(..))
                        && !resolution_subtype(source, actual, Ty::obj("kotlin/Any"))))
            {
                return;
            }
            match inner.kind() {
                TyKind::TyParam(name, _) | TyKind::Var(name, _) => {
                    constraints.insert(source, name.as_str(), actual, position, origin, false);
                }
                _ => collect_call_inference_constraints_with_provenance(
                    source,
                    inner,
                    actual,
                    position,
                    origin,
                    false,
                    constraints,
                ),
            }
        }
        TyKind::Nullable(inner) => {
            let absorbed = nullable_generic_actual(actual);
            let synthesized_dnn = matches!(absorbed.kind(), TyKind::DefinitelyNotNull(_))
                && !matches!(actual.kind(), TyKind::DefinitelyNotNull(_));
            collect_call_inference_constraints_with_provenance(
                source,
                inner,
                absorbed,
                position,
                origin,
                synthesized_dnn,
                constraints,
            );
        }
        TyKind::PlatformNullable(inner) => {
            let absorbed = nullable_generic_actual(actual);
            let synthesized_dnn = matches!(absorbed.kind(), TyKind::DefinitelyNotNull(_))
                && !matches!(actual.kind(), TyKind::DefinitelyNotNull(_));
            // A Java `List<T>!` is published as `MutableList<T>!`. `listOf("x")` reaches `List`,
            // not `MutableList`, so the element variable has to be read from the provider's
            // read-only face. A value that already reaches the mutable face keeps that face.
            let inner = super::choose_platform_lower_face(source, inner, absorbed);
            collect_call_inference_constraints_with_provenance(
                source,
                inner,
                absorbed,
                position,
                origin,
                synthesized_dnn,
                constraints,
            );
        }
        TyKind::MutabilityFlexible(inner) => {
            // `(Mutable)List<T>` reads its variables from whichever face the value reaches.
            let inner = super::choose_platform_lower_face(source, inner, actual);
            collect_call_inference_constraints_with_provenance(
                source,
                inner,
                actual,
                position,
                origin,
                synthesized_dnn,
                constraints,
            );
        }
        TyKind::InProjection(inner) => collect_call_inference_constraints_with_provenance(
            source,
            inner,
            actual.contributed_to_in_projection(),
            position.through(crate::types::TypeVariance::In),
            origin,
            false,
            constraints,
        ),
        TyKind::OutProjection(inner) => collect_call_inference_constraints_with_provenance(
            source,
            inner,
            actual.contributed_to_out_projection(),
            position,
            origin,
            false,
            constraints,
        ),
        TyKind::StarProjection(_) => {}
        TyKind::Fun(function) => {
            // A nominal callable (`KFunction1<K, String>`, a class implementing `(A) -> R`) reaches
            // a function-typed formal through the callable supertype view of the formal's own
            // shape, as extension-receiver applicability reads it. A class that implements several
            // function supertypes contributes only the view with the formal's arity and
            // suspension; views of another shape say nothing about this formal.
            let actual = match actual.non_null().kind() {
                TyKind::Fun(_) => actual.non_null(),
                _ => {
                    let mut views = crate::symbol_resolver::classifier_callable_signatures(
                        source,
                        actual.non_null(),
                    )
                    .into_iter()
                    .filter(|view| {
                        matches!(
                            view.kind(),
                            TyKind::Fun(view)
                                if view.params.len() == function.params.len()
                                    && view.suspend == function.suspend
                        )
                    });
                    match (views.next(), views.next()) {
                        (Some(view), None) => view,
                        _ => return,
                    }
                }
            };
            let TyKind::Fun(actual) = actual.kind() else {
                return;
            };
            for (&parameter, &actual) in function.params.iter().zip(&actual.params) {
                collect_call_inference_constraints_with_provenance(
                    source,
                    parameter,
                    actual,
                    position.through(crate::types::TypeVariance::In),
                    origin,
                    false,
                    constraints,
                );
            }
            collect_call_inference_constraints_with_provenance(
                source,
                function.ret,
                actual.ret,
                position,
                origin,
                false,
                constraints,
            );
        }
        TyKind::Obj(owner, arguments) => {
            let mut actual = actual.projection_inner().unwrap_or(actual).non_null();
            // A caller-owned type parameter contributes the applied shape of its upper bound to a
            // classifier-shaped constraint. Treating the variable itself as the callee's element
            // argument makes `T : Iterable<*>` bind `Iterable<E>.withIndex` as `E = T`; project
            // through the bound so it correctly binds `E` to the star's readable upper type. A
            // definitely-non-null `E & Any` read through a nullable formal reaches the same bound.
            loop {
                actual = match actual.kind() {
                    TyKind::TyParam(_, bound) | TyKind::Var(_, bound) => {
                        bound.projection_inner().unwrap_or(bound).non_null()
                    }
                    TyKind::DefinitelyNotNull(inner) => inner,
                    _ => break,
                };
            }
            let projected = supertype_with_classifier(source, actual, owner);
            let Some(TyKind::Obj(_, actual_arguments)) = projected.map(Ty::kind) else {
                return;
            };
            let classifier = source.classifier(owner);
            let variances = classifier
                .as_ref()
                .map(|classifier| classifier.type_param_variances.clone())
                .unwrap_or_default();
            // A star the decoder read without a nested type reads as the star of its declared bound
            // (`KClass<*>` of `KClass<T : Any>` reads `Any`, not the placeholder `Any?`), exactly as
            // members and supertypes read it.
            let actual_arguments = match &classifier {
                Some(classifier) => crate::libraries::application_arguments_with_star_bounds(
                    &classifier.type_parameters,
                    actual_arguments.as_slice(),
                ),
                None => actual_arguments.to_vec(),
            };
            for (index, (&argument, &actual)) in
                arguments.iter().zip(actual_arguments.iter()).enumerate()
            {
                let declared_variance = variances
                    .get(index)
                    .copied()
                    .unwrap_or(crate::types::TypeVariance::Invariant);
                // A matching use-site projection is redundant on a variant declaration. `A<*>`
                // for `A<out T : Any>` exposes the readable upper `Any`; retaining the star as a
                // call-formal binding would later instantiate `A<E>` in input position as
                // `A<Nothing>` and reject the very argument that supplied the capture. Invariant
                // classifiers must keep the projection because their write side really is closed.
                let actual = match (declared_variance, actual.kind()) {
                    (crate::types::TypeVariance::Out, TyKind::OutProjection(inner))
                    | (crate::types::TypeVariance::Out, TyKind::StarProjection(inner))
                    | (crate::types::TypeVariance::In, TyKind::InProjection(inner)) => inner,
                    _ => actual,
                };
                let actual = if matches!(argument.kind(), TyKind::OutProjection(_))
                    && matches!(actual.kind(), TyKind::InProjection(_))
                {
                    let upper = classifier
                        .as_ref()
                        .and_then(|classifier| classifier.type_param_bounds.get(index))
                        .and_then(|bounds| bounds.first())
                        .copied()
                        .unwrap_or_else(|| Ty::nullable(Ty::obj("kotlin/Any")));
                    crate::trace_compiler!(
                        "resolve",
                        "projected inference owner={owner:?} index={index} shape={argument:?} actual={actual:?} readable={upper:?}"
                    );
                    upper
                } else {
                    actual
                };
                // An invariant classifier argument is an equality constraint even when the
                // classifier itself occurs contravariantly. For `(Box<T>) -> Unit` matched against
                // `(Box<Value>) -> Unit`, `T` is `Value`, not an upper-only variable defaulting to
                // `Nothing`. Use-site projections still carry their own direction in `argument`.
                let argument_position = match declared_variance {
                    crate::types::TypeVariance::Invariant => ConstraintPosition::Lower,
                    variance => position.through(variance),
                };
                // The declared variance already set the direction, so a matching use-site
                // projection on the formal side is redundant and must not turn it a second time.
                // Java's `R<? super A>` reaches a Kotlin `R<in O>` as `R<in A>`: `R<Any>` bounds
                // `A` above by `Any`, as `R<A>` would.
                let argument = match (declared_variance, argument.kind()) {
                    (crate::types::TypeVariance::In, TyKind::InProjection(inner))
                    | (crate::types::TypeVariance::Out, TyKind::OutProjection(inner)) => inner,
                    _ => argument,
                };
                // An unprojected invariant variable is an equality, `Slot<Boolean> <: Slot<T!>`:
                // its upper half `T <: Boolean` keeps the variable rigid, so the value reaches it
                // as it is rather than as the flexible lower constraint alone would read it.
                if let (
                    crate::types::TypeVariance::Invariant,
                    TyKind::TyParam(name, _) | TyKind::Var(name, _),
                ) = (declared_variance, argument.kind())
                {
                    constraints.insert(
                        source,
                        name.as_str(),
                        actual,
                        argument_position,
                        origin,
                        false,
                    );
                    continue;
                }
                collect_call_inference_constraints_with_provenance(
                    source,
                    argument,
                    actual,
                    argument_position,
                    origin,
                    false,
                    constraints,
                );
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_java_type_argument_occurrence_reads_its_lower_constraint_flexibly() {
        let java_occurrence = Ty::platform_nullable(Ty::obj("java/lang/Object"));
        let kotlin_occurrence = Ty::nullable(Ty::obj("kotlin/Any"));
        let lower = ConstraintPosition::Lower;

        assert_eq!(
            flexible_lower_bound(false, java_occurrence, Ty::String, lower),
            Ty::platform_nullable(Ty::String)
        );
        assert_eq!(
            flexible_lower_bound(false, java_occurrence, Ty::Int, lower),
            Ty::platform_nullable(Ty::Int)
        );
        assert_eq!(
            flexible_lower_bound(false, java_occurrence, Ty::nullable(Ty::String), lower),
            Ty::nullable(Ty::String),
            "`Foo? <: T!` is `Foo? <: T`"
        );
        assert_eq!(
            flexible_lower_bound(
                false,
                java_occurrence,
                Ty::String,
                ConstraintPosition::Upper
            ),
            Ty::String
        );
        assert_eq!(
            flexible_lower_bound(false, kotlin_occurrence, Ty::String, lower),
            Ty::String
        );
        let variable = Ty::ty_param("X", kotlin_occurrence);
        assert_eq!(
            flexible_lower_bound(false, java_occurrence, variable, lower),
            variable,
            "a caller's type variable stays rigid"
        );
        assert_eq!(
            flexible_lower_bound(true, java_occurrence, Ty::nullable(Ty::String), lower),
            Ty::platform_nullable(Ty::String),
            "`Foo? <: T!` is `(Foo .. Foo?) <: T` when the precise simplification is enabled"
        );
        assert_eq!(
            flexible_lower_bound(true, java_occurrence, Ty::nullable(Ty::Nothing), lower),
            Ty::platform_nullable(Ty::Nothing),
            "a null literal's `Nothing? <: T!` becomes the flexible non-null face"
        );
        assert_eq!(
            precise_nullable_lower(Ty::nullable(Ty::Nothing)),
            Ty::platform_nullable(Ty::Nothing)
        );
        assert_eq!(
            precise_nullable_lower(Ty::nullable(Ty::String)),
            Ty::platform_nullable(Ty::String)
        );
    }

    #[test]
    fn preliminary_argument_update_keeps_existing_lower_binding_under_contravariant_upper_constraint(
    ) {
        let source = crate::libraries::EmptySymbolSource;
        let t_param = Ty::ty_param("T", Ty::nullable(Ty::obj("kotlin/Any")));
        let r_param = Ty::ty_param("R", Ty::nullable(Ty::obj("kotlin/Any")));
        let char_sequence = Ty::obj("java/lang/CharSequence");
        let signature = GenericSig {
            formals: vec!["T".into(), "R".into()],
            formal_bounds: vec![vec![], vec![]],
            receiver: None,
            params: vec![t_param, Ty::fun(vec![t_param], r_param)],
            ret: r_param,
            return_policy: crate::libraries::GenericReturnPolicy::Exact,
        };
        let predicate = Ty::fun(vec![char_sequence], Ty::Boolean);

        // An existing lower binding `T = String` must not be widened to `CharSequence`.
        let mut with_lower = GSigBinds::default();
        with_lower.insert("T".into(), Ty::String);
        let constrained = update_preliminary_argument_bindings(
            &source,
            &signature,
            &[][..],
            (1, predicate, true),
            None,
            &mut with_lower,
        );
        assert_eq!(with_lower.get("T").copied(), Some(Ty::String));
        assert_eq!(with_lower.get("R").copied(), Some(Ty::Boolean));
        assert_eq!(constrained, vec![crate::types::TyParamName::new("R")]);

        // Without an existing lower binding, the contravariant upper constraint seeds `T`.
        let mut without_lower = GSigBinds::default();
        let constrained = update_preliminary_argument_bindings(
            &source,
            &signature,
            &[][..],
            (1, predicate, true),
            None,
            &mut without_lower,
        );
        assert_eq!(without_lower.get("T").copied(), Some(char_sequence));
        assert_eq!(without_lower.get("R").copied(), Some(Ty::Boolean));
        assert_eq!(
            constrained,
            vec![
                crate::types::TyParamName::new("R"),
                crate::types::TyParamName::new("T"),
            ]
        );
    }

    #[test]
    fn direct_definitely_non_null_argument_is_not_stripped_to_nullable_parameter() {
        let source = crate::libraries::EmptySymbolSource;
        let nullable_any = Ty::nullable(Ty::obj("kotlin/Any"));
        let caller_t = Ty::ty_param("caller:T", nullable_any);
        let formal_r = Ty::ty_param("callee:R", nullable_any);
        let signature = GenericSig {
            formals: vec![crate::types::TyParamName::new("callee:R")],
            formal_bounds: vec![vec![nullable_any]],
            receiver: None,
            params: vec![formal_r],
            ret: formal_r,
            return_policy: crate::libraries::GenericReturnPolicy::Exact,
        };

        let caller_dnn = caller_t.definitely_non_null();
        let inferred = infer_generic_call_constraints_from_symbols(
            &source,
            &signature,
            [(0, caller_dnn, false)],
            None,
        );

        assert_eq!(inferred.bindings.get("callee:R"), Some(&caller_dnn));
        assert!(inferred.bound_violation.is_none());
    }

    #[test]
    fn definitely_non_null_formal_shape_constrains_underlying_variable() {
        let source = crate::libraries::EmptySymbolSource;
        let nullable_any = Ty::nullable(Ty::obj("kotlin/Any"));
        let formal_t = Ty::ty_param("callee:T", nullable_any);
        let param_class = Ty::obj_args("Param", &[formal_t.definitely_non_null()]);
        let signature = GenericSig {
            formals: vec![crate::types::TyParamName::new("callee:T")],
            formal_bounds: vec![vec![nullable_any]],
            receiver: None,
            params: vec![param_class],
            ret: formal_t,
            return_policy: crate::libraries::GenericReturnPolicy::Exact,
        };

        let inferred = infer_generic_call_constraints_from_symbols(
            &source,
            &signature,
            [(0, Ty::obj_args("Param", &[Ty::Int]), false)],
            None,
        );

        assert_eq!(inferred.bindings.get("callee:T"), Some(&Ty::Int));
        assert!(inferred.bound_violation.is_none());
    }

    #[test]
    fn definitely_non_null_parameter_rejects_nullable_actual_constraint() {
        let source = crate::libraries::EmptySymbolSource;
        let nullable_any = Ty::nullable(Ty::obj("kotlin/Any"));
        let formal_t = Ty::ty_param("callee:T", nullable_any);
        let signature = GenericSig {
            formals: vec![crate::types::TyParamName::new("callee:T")],
            formal_bounds: vec![vec![nullable_any]],
            receiver: None,
            params: vec![formal_t.definitely_non_null()],
            ret: Ty::obj_args("java/util/Optional", &[formal_t]),
            return_policy: crate::libraries::GenericReturnPolicy::Exact,
        };

        let nullable_inferred = infer_generic_call_constraints_from_symbols(
            &source,
            &signature,
            [(0, Ty::nullable(Ty::String), false)],
            None,
        );
        assert_eq!(nullable_inferred.bindings.get("callee:T"), None);

        let non_null_inferred = infer_generic_call_constraints_from_symbols(
            &source,
            &signature,
            [(0, Ty::String, false)],
            None,
        );
        assert_eq!(
            non_null_inferred.bindings.get("callee:T"),
            Some(&Ty::String)
        );
    }
}
