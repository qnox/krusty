//! Checked intersection facts retained across generic-call commitment.
//!
//! Ordinary expression types keep a denotable runtime view. Generic inference can additionally
//! prove that the same value inhabits several unrelated classifier views; reified diagnostics and
//! a surrounding postponed call need that complete checked fact without reconstructing it from
//! source spelling or provider origin.

use super::*;
use crate::types::TyKind;

pub(in crate::resolve) mod reduction;
mod sam_arguments;
pub(in crate::resolve) use sam_arguments::completed;

pub(super) fn record_direct_lower_input(
    signature: Option<&crate::libraries::GenericSig>,
    declared: Ty,
    actual: Ty,
    inputs: &mut HashMap<String, Vec<Ty>>,
) {
    let Some(formal) = declared.non_null().ty_param_name() else {
        return;
    };
    if signature.is_some_and(|signature| signature.formals.iter().any(|name| name == formal)) {
        inputs.entry(formal.to_string()).or_default().push(actual);
    }
}

#[derive(Clone, Debug)]
pub(super) struct InferredIntersection {
    /// The exact committed expression type to which this fact belongs.
    pub(super) selected_result: Ty,
    /// Complete, ordered semantic constituents. The first is the inference primary; FIR stores the
    /// remainder as additional bounds.
    pub(super) parts: Vec<Ty>,
    /// Whether the fact crossed a flexible platform-type boundary.
    pub(super) through_flexible: bool,
}

/// Complete generic facts committed with one selected call.
///
/// This record is replaced as a unit whenever overload selection commits a target. Keeping the
/// substitutions, non-denotable bounds, and reified declaration identities together prevents an
/// expected-type recheck from combining facts from two different winners.
#[derive(Clone, Debug, Default)]
pub struct SelectedGenericCall {
    arguments: Vec<Option<Ty>>,
    argument_provenance: Vec<ReifiedArgumentProvenance>,
    additional_bounds: Vec<Vec<Ty>>,
    pub(super) reified_parameters: Vec<(usize, crate::types::TyParamName)>,
    pub(super) intersections: HashMap<usize, InferredIntersection>,
    /// The runtime classifier of each reified slot inferred as an intersection: kotlinc reifies
    /// the whole intersection to its common supertype. Only reification reads it; the semantic
    /// argument and its additional bounds stay the checked intersection.
    reified_runtimes: HashMap<usize, Ty>,
    /// The approximation of each slot inferred as an intersection (see
    /// [`Checker::approximated_intersection_arguments`]). The substitution stays the intersection;
    /// a parameter type checked FIR publishes carries the approximation in its place.
    published_intersections: HashMap<usize, Ty>,
    /// The call's arguments converted to a functional interface whose converted type applies an
    /// intersection type (see `sam_intersection_arguments`).
    pub(super) intersection_sam_arguments: Vec<ExprId>,
}

impl SelectedGenericCall {
    pub(super) fn arguments(&self) -> &[Option<Ty>] {
        &self.arguments
    }

    /// A semantic call result may consume substitutions only after every declaration slot is
    /// solved. Partial evidence remains available to the checker and crosses into checked FIR as
    /// explicit `(ordinal, type)` entries; it is not a complete specialization of the call.
    fn committed_arguments(&self) -> Option<&[Option<Ty>]> {
        self.arguments
            .iter()
            .all(Option::is_some)
            .then_some(&self.arguments)
    }

    /// Approximate the solver-local captures a substitution still mentions, by the rule the call's
    /// own result follows (see `Checker::approximate_selected_call_results`): kotlinc records the
    /// approximated type as the call's type argument, so the argument and the result agree.
    pub(super) fn approximate_captures(&mut self, approximate: &dyn Fn(Ty) -> Ty) {
        for argument in self.arguments.iter_mut().flatten() {
            if argument.mentions_capture() {
                *argument = approximate(*argument);
            }
        }
    }

    pub(crate) fn materialized_arguments(&self) -> impl Iterator<Item = (usize, Ty)> + '_ {
        self.arguments
            .iter()
            .copied()
            .enumerate()
            .filter_map(|(ordinal, argument)| argument.map(|argument| (ordinal, argument)))
    }

    pub(crate) fn additional_bounds(&self, ordinal: usize) -> &[Ty] {
        self.additional_bounds
            .get(ordinal)
            .map(Vec::as_slice)
            .unwrap_or_default()
    }

    pub(crate) fn reified_runtime(&self, ordinal: usize) -> Option<Ty> {
        self.reified_runtimes.get(&ordinal).copied()
    }

    pub(crate) fn published_approximation(&self, ordinal: usize) -> Option<Ty> {
        self.published_intersections.get(&ordinal).copied()
    }

    pub(super) fn argument_provenance(&self, ordinal: usize) -> Option<&ReifiedArgumentProvenance> {
        self.argument_provenance.get(ordinal)
    }

    /// Return this winner's complete evidence with only newly proven substitutions applied.
    /// Bounds, intersections, and reified declaration facts belong to the current recheck and are
    /// intentionally carried through unchanged.
    fn with_completed_arguments(
        mut self,
        signature: &crate::libraries::GenericSig,
        completion_bindings: &crate::symbol_resolver::GSigBinds,
    ) -> Self {
        if self.arguments.len() < signature.formals.len() {
            self.arguments.resize(signature.formals.len(), None);
        }
        for (ordinal, formal) in signature.formals.iter().enumerate() {
            if let Some(&completion) = completion_bindings.get(formal.as_str()) {
                self.arguments[ordinal] = Some(completion);
            }
        }
        self
    }
}

/// Occurrence-level provenance needed only by inferred reified-argument diagnostics.
///
/// Generic inference deliberately normalizes a definitely-non-null or flexible input to the
/// selected denotable type. This parallel tree remembers which input boundary each occurrence
/// crossed without making source spelling or provider representation part of type identity.
#[derive(Clone, Debug, Default)]
pub(super) struct ReifiedArgumentProvenance {
    through_definitely_non_null: bool,
    through_flexible: bool,
    arguments: Vec<Self>,
}

impl ReifiedArgumentProvenance {
    pub(super) const NONE: &'static Self = &Self {
        through_definitely_non_null: false,
        through_flexible: false,
        arguments: Vec::new(),
    };

    pub(super) fn is_indirect(&self) -> bool {
        self.through_definitely_non_null || self.through_flexible
    }

    pub(super) fn crossed_flexible_boundary(&self) -> bool {
        self.through_flexible
    }

    /// Facts shared by every occurrence contributing to one inferred type argument. A direct
    /// occurrence must keep an indirect DNN/flexible occurrence from weakening the diagnostic;
    /// nested generic shapes follow the same positional rule.
    pub(super) fn meet(&self, other: &Self) -> Self {
        let arguments = self
            .arguments
            .iter()
            .zip(&other.arguments)
            .map(|(left, right)| left.meet(right))
            .collect();
        Self {
            through_definitely_non_null: self.through_definitely_non_null
                && other.through_definitely_non_null,
            through_flexible: self.through_flexible && other.through_flexible,
            arguments,
        }
    }

    pub(super) fn argument(&self, ordinal: usize) -> Option<&Self> {
        self.arguments.get(ordinal)
    }
}

#[cfg(test)]
fn reified_provenance_of_ty(ty: Ty) -> ReifiedArgumentProvenance {
    reified_provenance_of_ty_with_declaration(ty, &|_| None)
}

fn reified_provenance_of_ty_with_declaration(
    ty: Ty,
    declaration: &impl Fn(&str) -> Option<Ty>,
) -> ReifiedArgumentProvenance {
    match ty.kind() {
        TyKind::DefinitelyNotNull(inner) => {
            let mut provenance = reified_provenance_of_ty_with_declaration(inner, declaration);
            provenance.through_definitely_non_null = true;
            provenance
        }
        TyKind::PlatformNullable(inner) => {
            let mut provenance = reified_provenance_of_ty_with_declaration(inner, declaration);
            provenance.through_flexible = true;
            provenance
        }
        TyKind::Nullable(inner)
        | TyKind::InProjection(inner)
        | TyKind::OutProjection(inner)
        | TyKind::StarProjection(inner) => {
            reified_provenance_of_ty_with_declaration(inner, declaration)
        }
        TyKind::TyParam(identity, occurrence_bound) | TyKind::Var(identity, occurrence_bound) => {
            ReifiedArgumentProvenance {
                through_definitely_non_null: declaration(identity.as_str())
                    .and_then(|declared| match declared.non_null().kind() {
                        TyKind::TyParam(declared_identity, declared_bound)
                        | TyKind::Var(declared_identity, declared_bound)
                            if declared_identity == identity =>
                        {
                            Some(declared_bound)
                        }
                        _ => None,
                    })
                    .is_some_and(|declared_bound| {
                        declared_bound.upper_bound_admits_null()
                            && !occurrence_bound.upper_bound_admits_null()
                    }),
                ..Default::default()
            }
        }
        TyKind::Obj(_, arguments) => ReifiedArgumentProvenance {
            arguments: arguments
                .iter()
                .copied()
                .map(|argument| reified_provenance_of_ty_with_declaration(argument, declaration))
                .collect(),
            ..Default::default()
        },
        TyKind::Fun(signature) => ReifiedArgumentProvenance {
            arguments: signature
                .params
                .iter()
                .copied()
                .chain(std::iter::once(signature.ret))
                .map(|argument| reified_provenance_of_ty_with_declaration(argument, declaration))
                .collect(),
            ..Default::default()
        },
        _ => Default::default(),
    }
}

fn constrain_reified_argument_provenance(
    formals: &[crate::types::TyParamName],
    declared: Ty,
    actual: Ty,
    provenance: &ReifiedArgumentProvenance,
    facts: &mut HashMap<String, Vec<ReifiedArgumentProvenance>>,
) {
    if let TyKind::TyParam(formal, _) | TyKind::Var(formal, _) = declared.non_null().kind() {
        if formals.contains(&formal) {
            facts
                .entry(formal.to_string())
                .or_default()
                .push(provenance.clone());
        }
        return;
    }
    match (declared.non_null().kind(), actual.non_null().kind()) {
        (TyKind::Obj(declared_owner, declared_args), TyKind::Obj(actual_owner, actual_args))
            if declared_owner == actual_owner && declared_args.len() == actual_args.len() =>
        {
            for (index, (&declared, &actual)) in declared_args.iter().zip(actual_args).enumerate() {
                let nested = provenance.argument(index).cloned().unwrap_or_default();
                constrain_reified_argument_provenance(formals, declared, actual, &nested, facts);
            }
        }
        (TyKind::Fun(declared), TyKind::Fun(actual))
            if declared.suspend == actual.suspend
                && declared.context_count == actual.context_count
                && declared.has_receiver == actual.has_receiver
                && declared.params.len() == actual.params.len() =>
        {
            for (index, (&declared, &actual)) in declared
                .params
                .iter()
                .chain(std::iter::once(&declared.ret))
                .zip(actual.params.iter().chain(std::iter::once(&actual.ret)))
                .enumerate()
            {
                let nested = provenance.argument(index).cloned().unwrap_or_default();
                constrain_reified_argument_provenance(formals, declared, actual, &nested, facts);
            }
        }
        _ => {}
    }
}

impl TypeInfo {
    /// Fully committed selected-call type arguments in declaration order.
    pub fn resolved_call_type_arguments(&self, expression: ExprId) -> Option<&[Option<Ty>]> {
        self.selected_generic_calls
            .get(&expression)
            .and_then(SelectedGenericCall::committed_arguments)
    }
    /// Materialized substitutions with their declaration ordinals. Unsolved slots remain checker
    /// evidence only and never cross into checked FIR as a value.
    pub(crate) fn materialized_call_type_arguments(
        &self,
        expression: ExprId,
    ) -> impl Iterator<Item = (usize, Ty)> + '_ {
        self.selected_generic_calls
            .get(&expression)
            .into_iter()
            .flat_map(|call| call.materialized_arguments())
    }

    #[cfg(test)]
    pub(crate) fn selected_call_type_arguments_for_test(
        &self,
        expression: ExprId,
    ) -> Option<&[Option<Ty>]> {
        self.selected_generic_calls
            .get(&expression)
            .map(SelectedGenericCall::arguments)
    }

    #[cfg(test)]
    pub(crate) fn replace_selected_call_type_arguments_for_test(
        &mut self,
        expression: ExprId,
        arguments: Vec<Option<Ty>>,
    ) {
        let selected = self
            .selected_generic_calls
            .get_mut(&expression)
            .expect("test expression has a selected generic call");
        assert_eq!(
            selected.arguments.len(),
            arguments.len(),
            "test replacement must retain the declaration's generic arity",
        );
        selected.arguments = arguments;
    }

    /// The runtime classifier of reified slot `ordinal` of `expression`, when inference selected
    /// an intersection for it.
    pub(crate) fn resolved_call_type_argument_reified_runtime(
        &self,
        expression: ExprId,
        ordinal: usize,
    ) -> Option<Ty> {
        self.selected_generic_calls
            .get(&expression)
            .and_then(|call| call.reified_runtimes.get(&ordinal).copied())
    }

    /// The approximation of slot `ordinal` when it was inferred to an intersection. A parameter
    /// type the resolver specialized with that slot reaches checked FIR with the approximation in
    /// its place, the type kotlinc's IR gives that parameter.
    pub(crate) fn published_call_type_argument_approximation(
        &self,
        expression: ExprId,
        ordinal: usize,
    ) -> Option<Ty> {
        self.selected_generic_calls
            .get(&expression)?
            .published_approximation(ordinal)
    }

    pub(crate) fn resolved_call_type_argument_bounds(
        &self,
        expression: ExprId,
        ordinal: usize,
    ) -> &[Ty] {
        self.selected_generic_calls
            .get(&expression)
            .map(|call| call.additional_bounds(ordinal))
            .unwrap_or_default()
    }
}

/// The selected generic call intersection commitment reads: its signature, the call's explicit
/// type arguments, the source-to-declaration parameter map, and the call convention.
#[derive(Clone, Copy)]
pub(super) struct GenericCallCommitment<'a> {
    pub(super) signature: &'a crate::libraries::GenericSig,
    pub(super) explicit_type_args: &'a [Ty],
    pub(super) parameter_indices: &'a [usize],
    pub(super) call_sig: &'a CallSig,
}

/// An ordinary module member's generic call, before its selected-call record is built.
pub(super) struct ModuleMemberGenericCall<'a> {
    pub(super) signature: Option<&'a crate::libraries::GenericSig>,
    pub(super) inferred_arguments: Option<Vec<Option<Ty>>>,
    pub(super) explicit_type_args: &'a [Ty],
    pub(super) logical_arg_tys: &'a [Ty],
    pub(super) call_sig: &'a CallSig,
}

/// One selected call's intersection facts, ready to replace any previous record for that call.
struct PublishedCallIntersections<'a> {
    signature: &'a crate::libraries::GenericSig,
    call_sig: &'a CallSig,
    arguments: Vec<Option<Ty>>,
    selected_bindings: &'a crate::symbol_resolver::GSigBinds,
    intersection_bindings: &'a HashMap<String, Vec<Ty>>,
    propagated: &'a HashMap<String, InferredIntersection>,
    argument_provenance: Vec<ReifiedArgumentProvenance>,
    final_result: Ty,
}

fn bounds_other_than_primary(parts: &[Ty], selected_result: Ty) -> Vec<Ty> {
    parts
        .iter()
        .copied()
        .filter(|part| *part != selected_result)
        .collect()
}

impl Checker<'_> {
    /// Build reified provenance only after contextual argument checking has finalized the source
    /// expression's selected-call and flexible-value sidecars. `occurrence` is either a stable
    /// lexical declaration occurrence or the final type committed by that selected recheck.
    pub(super) fn finalized_selected_argument_reified_provenance(
        &self,
        scope: &CheckerScope<'_>,
        expression: ExprId,
        occurrence: Ty,
    ) -> ReifiedArgumentProvenance {
        let mut provenance = reified_provenance_of_ty_with_declaration(occurrence, &|identity| {
            for rung in scope.classifier_rungs() {
                let mut declared = None;
                rung.own_bindings(Ns::Classifier, |_, binding| {
                    if let ScopeBinding::TypeParam { bound, .. } = binding {
                        if bound.non_null().ty_param_name() == Some(identity) {
                            declared = Some(*bound);
                        }
                    }
                });
                if declared.is_some() {
                    return declared;
                }
            }
            None
        });
        if self.checked_value_is_flexible(expression) {
            provenance.through_flexible = true;
        }
        provenance
    }

    fn selected_reified_argument_provenance(
        &self,
        arguments: Option<&SelectedArgumentCommitment>,
        signature: &crate::libraries::GenericSig,
        parameter_indices: &[usize],
    ) -> Vec<ReifiedArgumentProvenance> {
        let mut facts: HashMap<String, Vec<ReifiedArgumentProvenance>> = HashMap::default();
        if let Some(arguments) = arguments {
            for binding in &arguments.argument_bindings {
                let Some(&parameter) = parameter_indices.get(binding.parameter) else {
                    continue;
                };
                let Some(&declared) = signature.params.get(parameter) else {
                    continue;
                };
                let declared = if binding.vararg_element {
                    declared.array_read_elem().unwrap_or(declared)
                } else {
                    declared
                };
                constrain_reified_argument_provenance(
                    &signature.formals,
                    declared,
                    binding.reified_occurrence(self.expr_types[binding.argument.0 as usize]),
                    &binding.source_provenance,
                    &mut facts,
                );
            }
        }
        signature
            .formals
            .iter()
            .map(|formal| {
                let Some(values) = facts.get(formal.as_str()) else {
                    return Default::default();
                };
                values
                    .iter()
                    .skip(1)
                    .fold(values[0].clone(), |known, next| known.meet(next))
            })
            .collect()
    }

    pub(super) fn selected_argument_lower_inputs(
        &self,
        call: ExprId,
        signature: &crate::libraries::GenericSig,
        parameter_indices: &[usize],
    ) -> HashMap<String, Vec<Ty>> {
        let mut inputs = HashMap::default();
        if let Some(commitment) = self.resolved_call_arg_slots.get(&call) {
            for binding in &commitment.argument_bindings {
                let Some(&parameter) = parameter_indices.get(binding.parameter) else {
                    continue;
                };
                let Some(&declared) = signature.params.get(parameter) else {
                    continue;
                };
                record_direct_lower_input(
                    Some(signature),
                    declared,
                    self.expr_types[binding.argument.0 as usize],
                    &mut inputs,
                );
            }
        }
        inputs
    }

    pub(super) fn positional_lower_inputs(
        &self,
        signature: &crate::libraries::GenericSig,
        actuals: &[Ty],
    ) -> HashMap<String, Vec<Ty>> {
        let mut inputs = HashMap::default();
        for (&declared, &actual) in signature.params.iter().zip(actuals) {
            record_direct_lower_input(Some(signature), declared, actual, &mut inputs);
        }
        inputs
    }

    /// A top-level SAM-converted pick as a selected callable. It keeps the intersections the
    /// call's positional arguments infer: `both(1, "s") { }` joins `Int` and `String` to
    /// `Comparable<*> & Serializable`, which the bindings alone can only carry as their denotable
    /// supertype, so the formal is normalized to the intersection's primary part as in FIR.
    pub(super) fn picked_sam_callable(
        &self,
        info: crate::libraries::FunctionInfo,
        mut bindings: crate::symbol_resolver::GSigBinds,
        arg_tys: &[Ty],
    ) -> CallableCandidateSelection {
        let signature = info.semantic_signature();
        let lower_inputs = self.positional_lower_inputs(&signature, arg_tys);
        let intersection_bindings = self.intersection_bindings_from_lower_inputs(&lower_inputs);
        for (formal, parts) in &intersection_bindings {
            if let Some(declared) = signature
                .formals
                .iter()
                .find(|declared| *declared == formal)
            {
                bindings.insert(*declared, parts[0]);
            }
        }
        drop(signature);
        CallableCandidateSelection::Selected(Box::new(SelectedCallable {
            call_site_params: info.callable.params.to_vec(),
            info,
            bindings,
            intersection_bindings,
            candidate_index: None,
            ambiguous_literals: Vec::new(),
            context_sources: Vec::new(),
        }))
    }

    pub(super) fn intersection_bindings_from_lower_inputs(
        &self,
        inputs: &HashMap<String, Vec<Ty>>,
    ) -> HashMap<String, Vec<Ty>> {
        inputs
            .iter()
            .filter_map(|(formal, inputs)| {
                (inputs.len() >= 2)
                    .then(|| self.minimal_common_classifier_views_many(inputs))
                    .filter(|parts| parts.len() > 1)
                    .map(|parts| (formal.clone(), parts))
            })
            .collect()
    }

    pub(super) fn selected_call_type_arguments(&self, call: ExprId) -> Option<&[Option<Ty>]> {
        self.selected_generic_calls
            .get(&call)
            .map(SelectedGenericCall::arguments)
    }

    /// Replace substitutions for a call shape that has no callable declaration carrying reified
    /// formals (constructors, callable references, and compiler-provided adapters).
    pub(super) fn replace_call_type_arguments(&mut self, call: ExprId, arguments: Vec<Option<Ty>>) {
        if arguments.is_empty() {
            self.clear_selected_generic_call(call);
            return;
        }
        self.inferred_expression_intersections.remove(&call);
        let published_intersections = self.approximated_intersection_arguments(None, &arguments);
        self.selected_generic_calls.insert(
            call,
            SelectedGenericCall {
                arguments,
                published_intersections,
                ..Default::default()
            },
        );
    }

    /// The type arguments inferred to an intersection, approximated as kotlinc's FIR approximates a
    /// call's type arguments before IR, by ordinal. An intersection becomes its type parameter's
    /// declared upper bound, which every component satisfies, or the common supertype of its
    /// components when the parameter has only the implicit `Any?` bound. `foo(1, 4.5)` for
    /// `fun <T : Number> foo(vararg values: T)` therefore passes a `Number[]`, the array the
    /// callee declares. Diagnostics and the call's result keep the inferred intersection.
    fn approximated_intersection_arguments(
        &self,
        signature: Option<&crate::libraries::GenericSig>,
        arguments: &[Option<Ty>],
    ) -> HashMap<usize, Ty> {
        let bindings = signature
            .map(|signature| {
                signature
                    .formals
                    .iter()
                    .zip(arguments)
                    .filter_map(|(formal, argument)| Some((*formal, (*argument)?)))
                    .collect::<crate::symbol_resolver::GSigBinds>()
            })
            .unwrap_or_default();
        let formals = signature.map_or(&[][..], |signature| signature.formals.as_slice());
        let implicit_bound = Ty::nullable(Ty::obj("kotlin/Any"));
        arguments
            .iter()
            .enumerate()
            .filter_map(|(ordinal, argument)| {
                let argument = (*argument)?;
                if !matches!(argument.non_null().kind(), TyKind::Intersection(_)) {
                    return None;
                }
                let declared = signature
                    .and_then(|signature| signature.formal_bounds.get(ordinal))
                    .map(Vec::as_slice)
                    .unwrap_or_default()
                    .iter()
                    .filter(|bound| **bound != implicit_bound)
                    .map(|bound| crate::types::ty_subst_formals(*bound, formals, &bindings))
                    .collect::<Vec<_>>();
                let approximated = match declared.as_slice() {
                    [bound] if argument.is_nullable() => Ty::nullable(*bound),
                    [bound] => *bound,
                    _ => self.intersection_runtime_type(argument),
                };
                Some((ordinal, approximated))
            })
            .collect()
    }

    /// The common supertype kotlinc reifies `intersection` to, walking every constituent's
    /// declared hierarchy through the same oracle as assignability, so a dependency classifier's
    /// supertypes count as a source one's do.
    fn reified_intersection_runtime(&self, intersection: &InferredIntersection) -> Ty {
        let parts = intersection
            .parts
            .iter()
            .map(|part| part.non_null())
            .collect::<Vec<_>>();
        let checked = Ty::intersection(&parts);
        let checked = if intersection.selected_result.is_nullable() {
            Ty::nullable(checked)
        } else {
            checked
        };
        self.intersection_runtime_type(checked)
    }

    /// The single classifier type kotlinc approximates an intersection to when nothing narrower
    /// bounds it: the most specific supertype every component shares.
    fn intersection_runtime_type(&self, intersection: Ty) -> Ty {
        crate::symbol_resolver::reified_runtime_type(
            intersection,
            &crate::symbol_resolver::ReifiedDeclarations {
                direct_supertypes: &|name| {
                    Some(
                        crate::assignable::TypeOracle::direct_supertypes(self, Ty::obj_name(name))
                            .into_iter()
                            .filter_map(|supertype| supertype.obj_internal())
                            .collect(),
                    )
                },
                variance_at: &|name, index| {
                    Some(crate::assignable::TypeOracle::type_param_variance(
                        self, name, index,
                    ))
                },
            },
        )
    }

    fn reified_parameters(
        signature: &crate::libraries::GenericSig,
        call_sig: &CallSig,
    ) -> Vec<(usize, crate::types::TyParamName)> {
        call_sig
            .reified_type_parameter_ordinals
            .iter()
            .filter_map(|&ordinal| {
                let ordinal = usize::try_from(ordinal).ok()?;
                Some((ordinal, *signature.formals.get(ordinal)?))
            })
            .collect()
    }

    /// A selected non-generic target replaces every generic fact from an earlier contextual pass.
    pub(super) fn clear_selected_generic_call(&mut self, call: ExprId) {
        self.selected_generic_calls.remove(&call);
        self.inferred_expression_intersections.remove(&call);
    }

    /// Replace a selected call with a generic declaration whose inference has no retained
    /// intersection constituents. This is the common commitment seam for member, extension,
    /// indexed-operator, and other origins that already finalized their substitutions.
    pub(super) fn replace_selected_generic_call(
        &mut self,
        call: ExprId,
        signature: &crate::libraries::GenericSig,
        call_sig: &CallSig,
        arguments: Vec<Option<Ty>>,
    ) {
        self.inferred_expression_intersections.remove(&call);
        let facts = self.selected_generic_call_facts(
            self.resolved_call_arg_slots.get(&call),
            signature,
            call_sig,
            arguments,
        );
        self.selected_generic_calls.insert(call, facts);
    }

    /// Build the same committed facts for an explicit expression and a synthetic convention.
    pub(super) fn selected_generic_call_facts(
        &self,
        arguments_commitment: Option<&SelectedArgumentCommitment>,
        signature: &crate::libraries::GenericSig,
        call_sig: &CallSig,
        arguments: Vec<Option<Ty>>,
    ) -> SelectedGenericCall {
        let parameter_indices = (0..signature.params.len()).collect::<Vec<_>>();
        let argument_provenance = self.selected_reified_argument_provenance(
            arguments_commitment,
            signature,
            &parameter_indices,
        );
        let published_intersections =
            self.approximated_intersection_arguments(Some(signature), &arguments);
        SelectedGenericCall {
            arguments,
            argument_provenance,
            reified_parameters: Self::reified_parameters(signature, call_sig),
            published_intersections,
            ..Default::default()
        }
    }

    /// Apply contextual completion only when the recheck retained the declaration-owned generic
    /// shape that produced it. The complete current winner is cloned after that guard and replaced
    /// atomically; no field from the provisional commitment is carried across the recheck.
    pub(super) fn replace_contextually_completed_generic_call(
        &mut self,
        call: ExprId,
        provisional: &super::call_result_templates::SelectedGenericCallShape,
        selected: &super::call_result_templates::SelectedGenericCallShape,
        completion_bindings: &crate::symbol_resolver::GSigBinds,
    ) {
        if !provisional.can_reapply_completion_to(selected) {
            return;
        }
        let Some(current) = self.selected_generic_calls.get(&call).cloned() else {
            return;
        };
        let mut completed =
            current.with_completed_arguments(selected.signature(), completion_bindings);
        completed.published_intersections = self
            .approximated_intersection_arguments(Some(selected.signature()), &completed.arguments);
        self.selected_generic_calls.insert(call, completed);
    }

    /// Commit inference owned by an ordinary module member after overload selection has chosen the
    /// declaration. Keeping the record construction here gives every member origin the same
    /// replacement boundary instead of scattering selected-call sidecars through the resolver
    /// facade.
    pub(super) fn commit_module_member_generic_call(
        &mut self,
        call: ExprId,
        member: ModuleMemberGenericCall<'_>,
        mut ret: Ty,
    ) -> Ty {
        let ModuleMemberGenericCall {
            signature,
            inferred_arguments,
            explicit_type_args,
            logical_arg_tys,
            call_sig,
        } = member;
        let Some(signature) = signature else {
            self.clear_selected_generic_call(call);
            return ret;
        };
        let arguments = if explicit_type_args.is_empty() {
            inferred_arguments.unwrap_or_else(|| vec![None; signature.formals.len()])
        } else {
            explicit_type_args.iter().copied().map(Some).collect()
        };
        let mut bindings = signature
            .formals
            .iter()
            .zip(&arguments)
            .filter_map(|(formal, argument)| {
                argument.map(|argument| (crate::types::TyParamName::from(formal), argument))
            })
            .collect::<crate::symbol_resolver::GSigBinds>();
        let lower_inputs = self.positional_lower_inputs(signature, logical_arg_tys);
        let mut intersection_bindings = self.intersection_bindings_from_lower_inputs(&lower_inputs);
        let parameter_indices = (0..signature.params.len()).collect::<Vec<_>>();
        ret = self.commit_selected_call_intersections(
            call,
            GenericCallCommitment {
                signature,
                explicit_type_args,
                parameter_indices: &parameter_indices,
                call_sig,
            },
            &mut bindings,
            &mut intersection_bindings,
            Default::default(),
            ret,
        );
        ret
    }

    /// Publish the complete generic commitment of an already selected member. This is bookkeeping
    /// over the winner's normalized declaration, never another lookup or selection pass.
    pub(super) fn commit_resolved_member_generic_call(
        &mut self,
        call: ExprId,
        selected: &mut crate::symbol_resolver::ResolvedMember,
        parameter_indices: &[usize],
        call_sig: &CallSig,
        explicit_type_args: &[Ty],
        mut ret: Ty,
    ) -> Ty {
        let Some(signature) = selected.member.generic_sig.clone() else {
            if explicit_type_args.is_empty() {
                self.clear_selected_generic_call(call);
            } else {
                self.replace_call_type_arguments(
                    call,
                    explicit_type_args
                        .iter()
                        .copied()
                        .map(|argument| (argument != Ty::Error).then_some(argument))
                        .collect(),
                );
            }
            return ret;
        };

        let mut bindings = self.member_receiver_type_bindings(selected.receiver, &selected.member);
        let source = self.fed_source();
        // The declared bounds are constraints of the same system as the parameter types: a formal
        // reachable only through another formal's bound (`E : Id<T>` binds `T` once `E` is
        // `Holder<String>`) is fixed together with it, in one solve.
        // A postponed function-typed argument is rechecked against the selected parameter, so its
        // checked type carries the lambda body's result (`{ it + 1 }` is `(Int) -> Int`) where the
        // declared parameter still names the unsolved result formal (`(T1) -> T2`).
        // A checked type naming the callee's own unsolved formals is not evidence; one naming the
        // caller's type parameters (`{ x }` inside `fun <X> pass(x: X)`) is.
        let checked_function_arguments = self
            .resolved_call_arg_slots
            .get(&call)
            .into_iter()
            .flat_map(|commitment| commitment.argument_bindings.iter())
            .filter_map(|binding| {
                let &parameter = parameter_indices.get(binding.parameter)?;
                let checked = self.expr_types[binding.argument.0 as usize];
                (checked.non_null().is_fun()
                    && !checked.mentions_pending()
                    && !ty_mentions_param(checked, &signature.formals)
                    && checked != Ty::Error)
                    .then_some((parameter, checked, true))
            })
            .collect::<Vec<_>>();
        let inferred = crate::symbol_resolver::infer_generic_call_bindings_from_symbols(
            &source,
            &signature,
            selected
                .member
                .params
                .iter()
                .copied()
                .enumerate()
                .map(|(parameter, actual)| (parameter, actual, true))
                .chain(checked_function_arguments.iter().copied()),
            None,
        );
        for (formal, actual) in inferred {
            // A parameter the selection left over its own formal (`U?`, a Java `U!` given a
            // nullable value) is no evidence about that formal; its argument is, below.
            if !actual.mentions_open_ty_param(&|name| name != formal.as_str()) {
                bindings.entry(formal).or_insert(actual);
            }
        }
        if ret != Ty::Error && !ret.mentions_pending() {
            crate::symbol_resolver::unify_ty_from_symbols(
                &source,
                signature.ret,
                ret,
                &mut bindings,
            );
        }
        // A formal only the parameters mention is fixed by the values passed to them. This reads
        // the arguments before the result below, which overrides it for a formal it decides.
        if let Some(commitment) = self.resolved_call_arg_slots.get(&call) {
            let arguments = commitment.argument_bindings.iter().filter_map(|binding| {
                let parameter = *parameter_indices.get(binding.parameter)?;
                Some((
                    parameter,
                    self.expr_types[binding.argument.0 as usize],
                    true,
                ))
            });
            for (formal, actual) in crate::symbol_resolver::infer_generic_call_bindings_from_symbols(
                &source, &signature, arguments, None,
            ) {
                bindings.entry(formal).or_insert(actual);
            }
        }
        // The selection's own result decides the formals it fixes (`Box<T1>` for a lambda that
        // returns its parameter, `T2 := T1`), read through the bindings the arguments solved
        // (`T1 := X`): an unconstrained formal would otherwise default to its bound.
        // Only a result expressed through the callee's own formals qualifies: an open type
        // variable of some other call (`null ?: Mono.empty()`) stays uninferred.
        if ret != Ty::Error && !ret.mentions_pending() && ty_mentions_param(ret, &signature.formals)
        {
            let mut from_result = crate::symbol_resolver::GSigBinds::default();
            crate::symbol_resolver::unify_ty_from_symbols(
                &source,
                signature.ret,
                ret,
                &mut from_result,
            );
            let solved = bindings.clone();
            for (formal, actual) in from_result.iter() {
                let carried = crate::types::ty_subst_keep_unbound_closed(*actual, &solved);
                if !ty_mentions_param(carried, &[*formal]) {
                    bindings.insert(*formal, carried);
                }
            }
        }
        // The result still names a formal the checked function arguments just solved.
        if ret != Ty::Error && ty_mentions_param(ret, &signature.formals) {
            ret = crate::types::ty_subst_keep_unbound_closed(ret, &bindings);
        }
        // The checked parameters of the selected call carry the same solution, so the emitted
        // dependency callable is instantiated at exactly the types the call was checked with.
        for &(parameter, _, _) in &checked_function_arguments {
            if let Some(declared) = selected.member.params.get_mut(parameter) {
                if ty_mentions_param(*declared, &signature.formals) {
                    *declared = crate::types::ty_subst_keep_unbound_closed(*declared, &bindings);
                }
            }
        }
        let lower_inputs = self.selected_argument_lower_inputs(call, &signature, parameter_indices);
        let mut intersection_bindings = self.intersection_bindings_from_lower_inputs(&lower_inputs);
        ret = self.commit_selected_call_intersections(
            call,
            GenericCallCommitment {
                signature: &signature,
                explicit_type_args,
                parameter_indices,
                call_sig,
            },
            &mut bindings,
            &mut intersection_bindings,
            Default::default(),
            ret,
        );
        // A method type parameter bounded by the classifier's (`<R : T> resume(value: R)`) makes
        // its argument evidence for the receiver's still-open builder variable.
        self.publish_postponed_declaration_bounds(call, &signature, &bindings);
        ret
    }

    pub(super) fn inferred_expression_intersection(&self, expression: ExprId) -> Vec<Ty> {
        self.inferred_expression_intersection_fact(expression)
            .map(|fact| fact.parts)
            .unwrap_or_default()
    }

    pub(super) fn inferred_expression_intersection_fact(
        &self,
        expression: ExprId,
    ) -> Option<InferredIntersection> {
        self.inferred_expression_intersections
            .get(&expression)
            .cloned()
    }

    /// Retain the complete common classifier facets of every normally completing value edge.
    /// Nested conditional facts are edge input, so an inner non-denotable join is not collapsed to
    /// its denotable primary before an outer `if`, `when`, elvis, or `try` joins it again.
    pub(super) fn publish_conditional_intersection(
        &mut self,
        scope: &CheckerScope<'_>,
        expression: ExprId,
        edges: impl IntoIterator<Item = (ExprId, Ty)>,
        selected_result: Ty,
    ) {
        let mut through_flexible = false;
        let edges = edges
            .into_iter()
            .filter(|(_, ty)| !matches!(*ty, Ty::Nothing | Ty::Error))
            .map(|(expression, ty)| {
                let value =
                    super::conditional_branch::branch_value_expression(self.file, expression);
                let fact = self.inferred_expression_intersection_fact(value);
                if let Some(fact) = fact.filter(|fact| {
                    fact.selected_result == ty
                        || (fact.through_flexible
                            && fact.selected_result.non_null() == ty.non_null())
                }) {
                    through_flexible |= fact.through_flexible;
                    fact.parts
                } else {
                    // A smart cast to an unrelated type leaves the value both types.
                    let flow = self.explicit_receiver_intersection(scope, value);
                    if flow.len() > 1 && flow.contains(&ty) {
                        flow
                    } else {
                        vec![ty]
                    }
                }
            })
            .collect::<Vec<_>>();
        let parts = self.minimal_common_classifier_views_for_edges(&edges);
        if parts.len() > 1 {
            self.inferred_expression_intersections.insert(
                expression,
                InferredIntersection {
                    selected_result,
                    parts,
                    through_flexible,
                },
            );
        } else {
            self.inferred_expression_intersections.remove(&expression);
        }
    }

    /// Retain a finalized postponed argument's intersection only when that fact remains the exact
    /// solution of a direct formal and every other direct argument proves every constituent.
    /// Successful propagation normalizes the formal to the first constituent, matching FIR's
    /// primary/additional-bound contract.
    pub(super) fn retain_postponed_argument_intersections(
        &self,
        call: ExprId,
        commitment: GenericCallCommitment<'_>,
        selected_bindings: &mut crate::symbol_resolver::GSigBinds,
        intersection_bindings: &mut HashMap<String, Vec<Ty>>,
    ) -> HashMap<String, InferredIntersection> {
        let GenericCallCommitment {
            signature,
            explicit_type_args,
            parameter_indices,
            call_sig,
        } = commitment;
        let mut propagated = HashMap::default();
        let Some(slots) = self.resolved_call_arg_slots.get(&call) else {
            return propagated;
        };
        for (formal_index, formal) in signature.formals.iter().enumerate() {
            if explicit_type_args
                .get(formal_index)
                .is_some_and(|argument| *argument != Ty::Error)
            {
                continue;
            }
            let Some(&selected_argument) = selected_bindings.get(formal.as_str()) else {
                continue;
            };
            let direct_arguments = slots
                .argument_bindings
                .iter()
                .filter(|binding| {
                    let visible_parameter = binding.parameter;
                    let Some(&parameter) = parameter_indices.get(visible_parameter) else {
                        return false;
                    };
                    call_sig.vararg_index != Some(visible_parameter)
                        && !call_sig
                            .exact_params
                            .get(visible_parameter)
                            .copied()
                            .unwrap_or(false)
                        && signature
                            .params
                            .get(parameter)
                            .copied()
                            .map(Ty::non_null)
                            .and_then(Ty::ty_param_name)
                            == Some(formal.as_str())
                })
                .collect::<Vec<_>>();
            for argument in &direct_arguments {
                let Some(fact) = argument.source_intersection.clone() else {
                    continue;
                };
                // A flexible producer is committed to a non-null generic parameter through its
                // lower bound. That is the same selected value, not a widening: retain the
                // boundary provenance while normalizing the call's denotable type argument.
                let selected_same_value = fact.selected_result == selected_argument
                    || (fact.through_flexible
                        && fact.selected_result.non_null() == selected_argument);
                // A call whose result already is the intersection type binds the formal to that
                // whole type, as kotlinc fixes it: `keep(pick(StringBuilder(), "a"))` returns the
                // intersection, which its bound approximation still governs.
                let whole_intersection = matches!(
                    fact.selected_result.non_null().kind(),
                    TyKind::Intersection(_)
                );
                if fact.parts.len() < 2 || !selected_same_value || whole_intersection {
                    continue;
                }
                let all_arguments_prove_parts = direct_arguments.iter().all(|other| {
                    let actual = self.expr_types[other.argument.0 as usize];
                    fact.parts.iter().all(|&part| {
                        self.receiver_is_assignable(actual, part)
                            || other.source_intersection.as_ref().is_some_and(|other| {
                                other
                                    .parts
                                    .iter()
                                    .copied()
                                    .any(|view| self.receiver_is_assignable(view, part))
                            })
                    })
                });
                if !all_arguments_prove_parts {
                    continue;
                }
                selected_bindings.insert(*formal, fact.parts[0]);
                intersection_bindings.insert(formal.to_string(), fact.parts.clone());
                propagated.insert(formal.to_string(), fact);
                break;
            }
        }
        propagated
    }

    /// Commit the type arguments and intersection provenance of an already-selected generic call.
    /// Every call representation uses this same semantic boundary; whether lowering records the
    /// declaration as top-level, static, or a member must not change inference.
    pub(super) fn commit_selected_call_intersections(
        &mut self,
        call: ExprId,
        commitment: GenericCallCommitment<'_>,
        selected_bindings: &mut crate::symbol_resolver::GSigBinds,
        intersection_bindings: &mut HashMap<String, Vec<Ty>>,
        return_info: crate::libraries::ReturnInfo,
        mut final_result: Ty,
    ) -> Ty {
        let GenericCallCommitment {
            signature,
            explicit_type_args,
            parameter_indices,
            call_sig,
        } = commitment;
        let propagated = self.retain_postponed_argument_intersections(
            call,
            commitment,
            selected_bindings,
            intersection_bindings,
        );
        let argument_provenance = if explicit_type_args.is_empty() {
            self.selected_reified_argument_provenance(
                self.resolved_call_arg_slots.get(&call),
                signature,
                parameter_indices,
            )
        } else {
            vec![Default::default(); signature.formals.len()]
        };
        if !propagated.is_empty() {
            let inferred_return =
                crate::symbol_resolver::ty_subst_keep_unbound(signature.ret, selected_bindings);
            final_result =
                return_info.apply(signature.apply_return_policy(self.libraries, inferred_return));
        }
        let resolved = signature
            .formals
            .iter()
            .enumerate()
            .map(|(index, formal)| {
                explicit_type_args
                    .get(index)
                    .copied()
                    .filter(|argument| *argument != Ty::Error)
                    .or_else(|| selected_bindings.get(formal.as_str()).copied())
            })
            .collect::<Vec<_>>();
        self.publish_selected_call_intersections(
            call,
            PublishedCallIntersections {
                signature,
                call_sig,
                arguments: resolved,
                selected_bindings,
                intersection_bindings,
                propagated: &propagated,
                argument_provenance,
                final_result,
            },
        );
        final_result
    }

    /// The intersection an expected result makes of a return-only formal: a committed call whose
    /// binding is not under a declared bound was accepted as that binding and its bounds together.
    fn expected_result_intersection(
        &self,
        signature: &crate::libraries::GenericSig,
        ordinal: usize,
        bindings: &crate::symbol_resolver::GSigBinds,
    ) -> Option<InferredIntersection> {
        let formal = &signature.formals[ordinal];
        let formal_slice = std::slice::from_ref(formal);
        if signature
            .receiver
            .iter()
            .chain(&signature.params)
            .any(|input| crate::types::ty_mentions_param(*input, formal_slice))
        {
            return None;
        }
        let selected_result = bindings.get(formal.as_str()).copied()?;
        if selected_result == Ty::Error {
            return None;
        }
        let mut parts = signature.formal_bounds[ordinal]
            .iter()
            .map(|&bound| crate::types::ty_subst_formals(bound, &signature.formals, bindings))
            .collect::<Vec<_>>();
        if parts
            .iter()
            .all(|&bound| self.receiver_is_assignable(selected_result, bound))
        {
            return None;
        }
        parts.push(selected_result);
        Some(InferredIntersection {
            selected_result,
            parts,
            through_flexible: false,
        })
    }

    /// Publish one selected call's exact intersection facts after its final result policy and type
    /// arguments have committed. Rechecks replace all prior facts for this call.
    fn publish_selected_call_intersections(
        &mut self,
        call: ExprId,
        published: PublishedCallIntersections<'_>,
    ) {
        let PublishedCallIntersections {
            signature,
            call_sig,
            arguments,
            selected_bindings,
            intersection_bindings,
            propagated,
            argument_provenance,
            final_result,
        } = published;
        self.clear_selected_generic_call(call);
        let mut additional_bounds = vec![Vec::new(); signature.formals.len()];
        let mut intersections = HashMap::default();
        for (ordinal, formal) in signature.formals.iter().enumerate() {
            let Some(parts) = intersection_bindings
                .get(formal.as_str())
                .filter(|parts| parts.len() > 1)
            else {
                continue;
            };
            let selected_result = selected_bindings
                .get(formal.as_str())
                .copied()
                .unwrap_or(parts[0]);
            // The lower inputs' common supertype is an intersection only when it is what the
            // formal was inferred to. Another constraint (an expected `Array<Any>`) can fix the
            // formal to a proper supertype of every part; that type is denotable.
            if !parts
                .iter()
                .any(|part| *part == selected_result || *part == selected_result.non_null())
            {
                continue;
            }
            let through_flexible = propagated
                .get(formal.as_str())
                .is_some_and(|fact| fact.through_flexible);
            intersections.insert(
                ordinal,
                InferredIntersection {
                    selected_result,
                    parts: parts.clone(),
                    through_flexible,
                },
            );
            additional_bounds[ordinal].extend(bounds_other_than_primary(parts, selected_result));
        }
        let reified_parameters = Self::reified_parameters(signature, call_sig);
        for (ordinal, _) in &reified_parameters {
            if intersections.contains_key(ordinal) {
                continue;
            }
            if let Some(intersection) =
                self.expected_result_intersection(signature, *ordinal, selected_bindings)
            {
                additional_bounds[*ordinal].extend(bounds_other_than_primary(
                    &intersection.parts,
                    intersection.selected_result,
                ));
                intersections.insert(*ordinal, intersection);
            }
        }
        let reified_runtimes = reified_parameters
            .iter()
            .filter_map(|(ordinal, _)| {
                if let Some(intersection) = intersections.get(ordinal) {
                    return Some((*ordinal, self.reified_intersection_runtime(intersection)));
                }
                // An intersection nested in the argument (`List<A & B>`) approximates by the
                // declared variance of the classifier holding it, which this oracle reads for
                // every classifier, a dependency's included.
                let argument = (*arguments.get(*ordinal)?)?;
                let runtime = self.intersection_runtime_type(argument);
                (runtime != argument).then_some((*ordinal, runtime))
            })
            .collect();
        let published_intersections =
            self.approximated_intersection_arguments(Some(signature), &arguments);
        self.selected_generic_calls.insert(
            call,
            SelectedGenericCall {
                arguments,
                argument_provenance,
                additional_bounds,
                reified_parameters,
                intersections,
                reified_runtimes,
                published_intersections,
                intersection_sam_arguments: Vec::new(),
            },
        );
        self.record_intersection_sam_arguments(call, signature, call_sig);

        let result_formal = match signature.ret.kind() {
            TyKind::TyParam(formal, _) | TyKind::Var(formal, _) => Some(formal.as_str()),
            TyKind::Nullable(inner)
            | TyKind::PlatformNullable(inner)
            | TyKind::MutabilityFlexible(inner) => inner.ty_param_name(),
            _ => None,
        };
        let Some(formal) = result_formal else {
            return;
        };
        let Some(parts) = intersection_bindings
            .get(formal)
            .filter(|parts| parts.len() > 1)
        else {
            return;
        };
        self.inferred_expression_intersections.insert(
            call,
            InferredIntersection {
                selected_result: final_result,
                parts: parts.clone(),
                through_flexible: final_result.is_platform_nullable()
                    || signature.ret.is_platform_nullable()
                    || propagated
                        .get(formal)
                        .is_some_and(|fact| fact.through_flexible),
            },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn suspend_function_provenance_requires_the_same_callable_shape() {
        let formal_name = "sample:consume:X".to_string();
        let bound = Ty::nullable(Ty::obj("kotlin/Any"));
        let formal = Ty::ty_param(&formal_name, bound);
        let occurrence =
            Ty::ty_param("sample:caller:T", bound).contributed_through_nullable_formal();
        let declared = Ty::fun_suspend(vec![formal], Ty::Unit);
        let actual = Ty::fun_suspend(vec![occurrence], Ty::Unit);
        let provenance = reified_provenance_of_ty(actual);
        let formals = vec![crate::types::TyParamName::new(&formal_name)];
        let mut facts = HashMap::default();

        constrain_reified_argument_provenance(&formals, declared, actual, &provenance, &mut facts);

        let [retained] = facts[&formal_name].as_slice() else {
            panic!("the matching suspend parameter must retain one occurrence")
        };
        assert!(retained.through_definitely_non_null);

        let mut mismatched = HashMap::default();
        constrain_reified_argument_provenance(
            &formals,
            declared,
            Ty::fun(vec![occurrence], Ty::Unit),
            &provenance,
            &mut mismatched,
        );
        assert!(mismatched.is_empty());
    }

    #[test]
    fn source_dnn_provenance_matches_semantic_identity_at_root_and_nested_occurrences() {
        let identity = "sample:caller:T";
        let nullable_bound = Ty::nullable(Ty::obj("kotlin/Any"));
        let declaration = Ty::ty_param(identity, nullable_bound);
        let occurrence = Ty::ty_param(identity, Ty::obj("kotlin/Any"));
        let declared = |candidate: &str| (candidate == identity).then_some(declaration);

        let root = reified_provenance_of_ty_with_declaration(occurrence, &declared);
        assert!(root.is_indirect());

        let nested = reified_provenance_of_ty_with_declaration(
            Ty::fun(vec![occurrence], Ty::Unit),
            &declared,
        );
        assert!(nested
            .argument(0)
            .is_some_and(|argument| argument.is_indirect()));
        assert!(!nested.is_indirect());

        let unrelated = reified_provenance_of_ty_with_declaration(occurrence, &|_| {
            Some(Ty::ty_param("sample:other:T", nullable_bound))
        });
        assert!(!unrelated.is_indirect());
    }

    #[test]
    fn additional_bounds_exclude_the_committed_primary_by_identity() {
        let first = Ty::obj("sample/First");
        let primary = Ty::obj("sample/Primary");
        let last = Ty::obj("sample/Last");
        assert_eq!(
            bounds_other_than_primary(&[first, primary, last], primary),
            vec![first, last]
        );
    }

    #[test]
    fn contextual_completion_preserves_the_current_winners_unrelated_evidence() {
        let formal = crate::types::TyParamName::new("sample:produce:T");
        let retained_bound = Ty::obj("sample/Retained");
        let retained_intersection = InferredIntersection {
            selected_result: Ty::obj("sample/Primary"),
            parts: vec![Ty::obj("sample/Primary"), retained_bound],
            through_flexible: true,
        };
        let mut intersections = HashMap::default();
        intersections.insert(0, retained_intersection);
        let current = SelectedGenericCall {
            arguments: vec![None, Some(Ty::String)],
            argument_provenance: Vec::new(),
            additional_bounds: vec![vec![retained_bound], Vec::new()],
            reified_parameters: vec![(1, crate::types::TyParamName::new("sample:produce:U"))],
            intersections,
            reified_runtimes: HashMap::default(),
            published_intersections: HashMap::default(),
            intersection_sam_arguments: Vec::new(),
        };
        let signature = crate::libraries::GenericSig {
            formals: vec![formal, crate::types::TyParamName::new("sample:produce:U")],
            formal_bounds: vec![Vec::new(), Vec::new()],
            receiver: None,
            params: Vec::new(),
            ret: Ty::ty_param(&formal, Ty::nullable(Ty::obj("kotlin/Any"))),
            return_policy: crate::libraries::GenericReturnPolicy::Exact,
        };
        let mut completion = crate::symbol_resolver::GSigBinds::default();
        completion.insert(formal, Ty::Int);

        let provisional = super::call_result_templates::SelectedGenericCallShape::source_for_test(
            81,
            signature.clone(),
        );
        let selected = super::call_result_templates::SelectedGenericCallShape::source_for_test(
            81,
            signature.clone(),
        );
        assert!(provisional.can_reapply_completion_to(&selected));

        let completed = current.with_completed_arguments(&signature, &completion);

        assert_eq!(completed.arguments, vec![Some(Ty::Int), Some(Ty::String)]);
        assert_eq!(
            completed.additional_bounds,
            vec![vec![retained_bound], Vec::new()]
        );
        assert_eq!(
            completed.reified_parameters,
            vec![(1, crate::types::TyParamName::new("sample:produce:U"))]
        );
        let retained = completed
            .intersections
            .get(&0)
            .expect("retained intersection");
        assert_eq!(
            retained.parts,
            vec![Ty::obj("sample/Primary"), retained_bound]
        );
        assert!(retained.through_flexible);
    }

    #[test]
    fn only_materialized_type_arguments_cross_the_checked_fir_boundary() {
        let partial = SelectedGenericCall {
            arguments: vec![Some(Ty::String), None],
            ..Default::default()
        };
        assert_eq!(partial.arguments(), &[Some(Ty::String), None]);
        assert_eq!(partial.committed_arguments(), None);
        assert_eq!(
            partial.materialized_arguments().collect::<Vec<_>>(),
            [(0, Ty::String)]
        );

        let complete = SelectedGenericCall {
            arguments: vec![Some(Ty::String), Some(Ty::Int)],
            ..Default::default()
        };
        assert_eq!(
            complete.committed_arguments(),
            Some([Some(Ty::String), Some(Ty::Int)].as_slice())
        );
        assert_eq!(
            complete.materialized_arguments().collect::<Vec<_>>(),
            [(0, Ty::String), (1, Ty::Int)]
        );
    }

    #[test]
    fn resolved_member_generic_call_binds_formal_reachable_only_through_a_bound() {
        let source = "\
class Col<T>
class Id<T : Any>
class Holder {
    fun <T : Any> reference(column: Col<T>, onDelete: Int? = null): Col<T> = column
    fun <T : Any, E : Id<T>> reference(column: Col<E>, onDelete: Int? = null): String = \"\"
    fun <T : Any, E : Id<T>> optional(column: Col<E>): String = reference(column, 1)
}
";
        let mut diagnostics = crate::diag::DiagSink::new();
        let (file, _, info) = crate::frontend::analyze_source_standalone(source, &mut diagnostics);
        let info = info.expect("checked TypeInfo");
        assert!(diagnostics.diags.is_empty(), "{:?}", diagnostics.diags);
        let call = file
            .expr_arena
            .iter()
            .enumerate()
            .find_map(|(index, expr)| {
                matches!(
                    expr,
                    crate::ast::Expr::Call { callee, .. }
                        if matches!(file.expr(*callee), crate::ast::Expr::Name(name) if name == "reference")
                )
                .then_some(crate::ast::ExprId(index as u32))
            })
            .expect("reference call");
        // `optional`'s own formals (declaration ordinals 0 and 1, `T` and `E`) are what the selected
        // overload's `T` and `E` bind to: the bound `E : Id<T>` fixes `T` in the same solve as `E`.
        assert_eq!(
            info.selected_generic_calls
                .get(&call)
                .and_then(|selected| selected.committed_arguments())
                .map(|arguments| {
                    arguments
                        .iter()
                        .map(|argument| {
                            argument
                                .and_then(Ty::ty_param_name)
                                .and_then(|name| name.rsplit(':').next())
                                .map(str::to_owned)
                        })
                        .collect::<Vec<_>>()
                }),
            Some(vec![Some("0".to_owned()), Some("1".to_owned())]),
            "both formals of the selected overload must be bound"
        );
    }
}
