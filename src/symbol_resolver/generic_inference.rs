//! Generic call and constructor constraint collection, solving, and substitution.

use super::*;
use crate::types::TyKind;

mod nullable_actual;
use nullable_actual::{flexible_variable_argument, nullable_generic_actual};
mod bound_relations;
mod call_constraints;
mod empty_intersection;
pub(crate) use empty_intersection::{inferred_empty_intersections, EmptyIntersectionKind};
mod call_site_variables;
mod classifier_application_join;
pub(crate) use classifier_application_join::join_classifier_applications;
mod common_supertype;
pub(crate) use common_supertype::{
    common_super_types, published_declaration_type, reified_runtime_type, ReifiedDeclarations,
};
mod conditional_result;
mod declaration_comparison;
pub(crate) use declaration_comparison::generic_declaration_accepts_parameters_of;
mod intersection_fixation;
pub(crate) use intersection_fixation::with_intersection_upper_types;
mod constructor_result_seed;
mod postponed_result;
mod receiver_constraints;
pub(crate) use receiver_constraints::unify_receiver_from_symbols;

use bound_relations::complete_dependent_bound_bindings;
pub(crate) use bound_relations::{
    complete_dependency_instantiated_bound_bindings,
    complete_return_only_captured_receiver_bindings, enclosing_bound_is_satisfiable,
    generic_binding_bound_violation, generic_bindings_admit_expected_return_intersection,
    generic_bindings_satisfy_bounds, generic_bound_failures_wait_on,
    resolve_bound_violating_bindings, unsolved_formal_bound,
};
pub(crate) use call_constraints::{
    collect_assignability_constraints_from_symbols, infer_generic_call_constraints_from_symbols,
    infer_generic_call_constraints_with_argument_ordinals,
    infer_generic_call_constraints_with_receiver_from_symbols,
    integer_literal_adapts_to_existing_bindings, integer_literal_upper_bound_target,
    publish_denotable_upper_bindings, seed_denotable_upper_placeholders,
    update_preliminary_argument_bindings, AssignabilityConstraints, GenericBoundViolation,
};
pub(crate) use call_site_variables::{CallSiteVariableMap, CallSiteVariables};
pub(crate) use conditional_result::{
    generic_return_expectation_from_sibling, has_result_only_formal,
};
pub(crate) use constructor_result_seed::seed_unbound_constructor_result_from_symbols;
pub(crate) use postponed_result::{
    completed_constructor_result_arguments, instantiate_unconstrained_result,
    nested_result_from_concrete_parameter, solved_constructor_type_arguments,
    unconstrained_result_bindings,
};

/// Whether `left` is the same callable parameter shape as `right` with a strict superset of
/// declaration constraints. Kotlin uses this after ordinary call-site applicability: for overloads
/// `<T : Comparable<T>> f(T)` and `<T : Comparable<T>, T : Number> f(T)`, an `Int` argument selects
/// the latter. Type-parameter identities are declaration-owned, so compare alpha-canonical shapes;
/// erase only their inline bounds while comparing parameter positions, then compare the complete
/// canonical bound sets by ordinal.
pub(crate) fn generic_signature_strictly_more_constrained(
    source: &dyn SymbolSource,
    left: &GenericSig,
    right: &GenericSig,
) -> bool {
    // Only a formal some receiver or value parameter mentions takes part in specificity, and its
    // slot is the first such position rather than its declaration ordinal, so
    // `<L : Any, R> f(a: L)` and `<L : Any, R> f(b: R)` compare the formal each passes through
    // its parameter. A formal only the result mentions is inferred, never compared.
    let (left, right) = (
        &parameter_formals_in_mention_order(left),
        &parameter_formals_in_mention_order(right),
    );
    if left.formals.len() != right.formals.len() {
        return false;
    }
    let neutral = Ty::nullable(Ty::obj("kotlin/Any"));
    let left_neutral = left
        .formals
        .iter()
        .map(crate::types::TyParamName::from)
        .map(|formal| (formal, neutral))
        .collect::<GSigBinds>();
    let right_neutral = right
        .formals
        .iter()
        .map(crate::types::TyParamName::from)
        .map(|formal| (formal, neutral))
        .collect::<GSigBinds>();
    let shape = |signature: &GenericSig, neutral: &GSigBinds| {
        (
            signature.receiver.map(|receiver| {
                crate::types::ty_canonicalize_params(
                    crate::types::ty_with_param_bounds(receiver, neutral),
                    &signature.formals,
                )
            }),
            signature
                .params
                .iter()
                .map(|parameter| {
                    crate::types::ty_canonicalize_params(
                        crate::types::ty_with_param_bounds(*parameter, neutral),
                        &signature.formals,
                    )
                })
                .collect::<Vec<_>>(),
        )
    };
    if shape(left, &left_neutral) != shape(right, &right_neutral) {
        return false;
    }

    let canonical_bounds = |signature: &GenericSig, ordinal: usize| {
        signature
            .formal_bounds
            .get(ordinal)
            .into_iter()
            .flatten()
            .map(|bound| crate::types::ty_canonicalize_params(*bound, &signature.formals))
            .collect::<Vec<_>>()
    };
    let mut strict = false;
    for ordinal in 0..left.formals.len() {
        let left_bounds = canonical_bounds(left, ordinal);
        let right_bounds = canonical_bounds(right, ordinal);
        let implies = |specific: Ty, general: Ty| {
            specific == general || resolution_subtype(source, specific, general)
        };
        if !right_bounds
            .iter()
            .all(|&bound| left_bounds.iter().any(|&left| implies(left, bound)))
        {
            return false;
        }
        // A nominally narrower bound is a stricter constraint even when it replaces rather than
        // literally supplements the wider bound (`<T : B>` is stricter than `<T : A>` for B : A).
        // An additional independent bound is strict when the right-hand set does not already imply
        // it. Alpha-canonicalized dependent bounds follow the same relation.
        strict |= left_bounds.iter().any(|&left| {
            !right_bounds.iter().any(|&right| implies(right, left))
                || right_bounds
                    .iter()
                    .any(|&right| implies(left, right) && !implies(right, left))
        });
    }
    strict
}

/// `signature` restricted to the formals its receiver or value parameters mention, ordered by the
/// first parameter position that mentions each (ties by declaration order), followed by the formals
/// those formals' bounds reach in turn. A bound's formal keeps a slot, so the same `C<U>` bound on
/// two overloads canonicalizes to the same shape; a formal only the result mentions has none.
fn parameter_formals_in_mention_order(signature: &GenericSig) -> GenericSig {
    let positions = signature
        .receiver
        .iter()
        .chain(&signature.params)
        .copied()
        .collect::<Vec<_>>();
    let mut direct = (0..signature.formals.len())
        .filter_map(|ordinal| {
            positions
                .iter()
                .position(|ty| crate::types::ty_mentions_param(*ty, &[signature.formals[ordinal]]))
                .map(|first| (first, ordinal))
        })
        .collect::<Vec<_>>();
    direct.sort_unstable();
    let mut slots = direct
        .into_iter()
        .map(|(_, ordinal)| ordinal)
        .collect::<Vec<_>>();
    let mut next = 0;
    while let Some(&ordinal) = slots.get(next) {
        next += 1;
        for bound in signature.formal_bounds.get(ordinal).into_iter().flatten() {
            for (reached, formal) in signature.formals.iter().enumerate() {
                if !slots.contains(&reached)
                    && crate::types::ty_mentions_param(*bound, std::slice::from_ref(formal))
                {
                    slots.push(reached);
                }
            }
        }
    }
    GenericSig {
        formals: slots.iter().map(|&i| signature.formals[i]).collect(),
        formal_bounds: slots
            .iter()
            .map(|&i| signature.formal_bounds.get(i).cloned().unwrap_or_default())
            .collect(),
        ..signature.clone()
    }
}

/// Which declaration type-parameter positions were fixed by written call-site arguments.
///
/// Most internal inference entry points have no holes and can pass a prefix length. Source calls
/// with partially specified arguments pass their resolved argument slice instead: `Ty::Error` is
/// the parser/checker placeholder for `_` while overload selection is active, and therefore does
/// not fix that position. The placeholder never leaves resolution or enters checked FIR.
pub(crate) trait ExplicitTypeArgumentFixity: Copy {
    fn fixes(self, index: usize) -> bool;

    fn inferred_hole(self, _index: usize) -> bool {
        false
    }
}

impl ExplicitTypeArgumentFixity for usize {
    fn fixes(self, index: usize) -> bool {
        index < self
    }
}

impl ExplicitTypeArgumentFixity for &[Ty] {
    fn fixes(self, index: usize) -> bool {
        self.get(index)
            .is_some_and(|argument| *argument != Ty::Error)
    }

    fn inferred_hole(self, index: usize) -> bool {
        self.get(index) == Some(&Ty::Error)
    }
}

/// Seed a declaration's formals from explicit call-site type arguments. All inference channels use
/// this operation before receiver/argument unification so written arguments remain authoritative and
/// member, extension, static, and lambda-shape probes cannot drift into different binding rules.
pub(crate) fn seeded_gsig_binds(gsig: &GenericSig, type_args: &[Ty]) -> GSigBinds {
    gsig.formals
        .iter()
        .map(crate::types::TyParamName::from)
        .zip(type_args.iter().copied())
        .filter(|(_, argument)| *argument != Ty::Error)
        .collect()
}

/// The type arguments of a constructed generic type INFERRED from a construction's argument types
/// (`Pair(1, 2)` → `[Int, Int]`, so `Pair(1, 2)` types as `Pair<Int, Int>`). Each of the type's formal
/// parameters (`ty.type_params`) is bound by unifying the matching-arity constructor's parsed generic
/// parameter signatures against `arg_tys`; an unbound formal defaults to `Any`. `None` when the type is
/// non-generic or no constructor carries a generic signature to unify.
pub(crate) fn infer_constructor_type_args(
    source: &dyn SymbolSource,
    owner: TypeName,
    ty: &crate::libraries::LibraryType,
    arg_tys: &[Ty],
    expected: Option<Ty>,
) -> Option<Vec<Ty>> {
    infer_constructor_type_args_for_formals(source, owner, ty, &ty.type_params, arg_tys, expected)
}

/// Constructor inference for the classifier's own declared formals. Provider-normalized source
/// inner classifiers may additionally expose captured enclosing formals on [`LibraryType`], because
/// receiver/member substitution needs the complete applied shape. Those captures are not constructor
/// type arguments; callers that own the source classifier boundary pass only its declared prefix.
pub(crate) fn infer_constructor_type_args_for_formals(
    source: &dyn SymbolSource,
    owner: TypeName,
    ty: &crate::libraries::LibraryType,
    type_params: &[String],
    arg_tys: &[Ty],
    expected: Option<Ty>,
) -> Option<Vec<Ty>> {
    if type_params.is_empty() {
        return None;
    }
    let mut binds = GSigBinds::default();
    for ctor in &ty.constructors {
        let Some(gsig) = &ctor.generic_sig else {
            continue;
        };
        if gsig.params.len() != arg_tys.len() {
            continue;
        }
        for (p, a) in gsig.params.iter().zip(arg_tys) {
            // Keep this unification source-free. Passing the hierarchy in here would pin a
            // constructor variable to the argument's own element (`ArrayList(listOf(s))` ->
            // `E = String`) and block the expected-result widening (`ArrayList<CharSequence>`)
            // that runs afterwards. Only the platform collection face is rewritten, so a Java
            // `Map` parameter published as `MutableMap!` still matches a Kotlin `Map` by owner.
            unify_inferred_ty(platform_argument_shape(source, *p, *a), *a, &mut binds);
        }
        break;
    }
    constrain_constructor_result(owner, type_params, expected, &mut binds);
    seed_unbound_constructor_result_from_symbols(
        source,
        owner,
        type_params,
        ty.type_param_bounds(),
        expected,
        &mut binds,
    );
    if binds.is_empty() {
        return None;
    }
    Some(
        type_params
            .iter()
            .map(|f| {
                binds
                    .get(f.as_str())
                    .copied()
                    .unwrap_or_else(|| Ty::obj("kotlin/Any"))
            })
            .collect(),
    )
}

/// Add the constructed value's expected type to the same inference bindings populated from
/// constructor arguments. Materialization happens only after both constraint directions have run.
pub(crate) fn constrain_constructor_result<F: crate::types::TyParamKey>(
    owner: TypeName,
    type_params: &[F],
    expected: Option<Ty>,
    binds: &mut GSigBinds,
) {
    let Some(TyKind::Obj(expected_owner, expected_args)) = expected.map(|ty| ty.non_null().kind())
    else {
        return;
    };
    // Source inner/local classifiers append captured enclosing arguments after their own declared
    // arguments. Constructor inference owns only `type_params`, so constrain that prefix and leave
    // the captured suffix to the classifier-application boundary. Ordinary classifiers have no
    // suffix and therefore continue to use the exact same path.
    if expected_owner != owner || expected_args.len() < type_params.len() {
        return;
    }
    for (formal, actual) in type_params.iter().zip(expected_args.iter().copied()) {
        let formal: &str = formal.borrow();
        // A star projection contributes only an existential read approximation. It is not an
        // equality constraint on the constructed classifier's argument: in
        // `consume(LoadConstant(0, SInt32))` where `consume` takes `LoadConstant<*, *>`, the value
        // arguments infer `Int` and `SInt32`; merging the stars' upper bounds would erase both to
        // `Any?`/`Any`. The applied result is checked against the projection after inference.
        if actual.is_star_projection() {
            continue;
        }
        // An enclosing generic call can provide a still-symbolic expectation (`A<OuterT>`). It is
        // useful when the constructor arguments provide no evidence, but it must not widen a
        // concrete argument constraint already collected for this classifier (`A(0)` is `A<Int>`,
        // even while the outer callable's `T` is unresolved). The outer solver subsequently binds
        // its own variable from this concrete constructor result.
        if binds.contains_key(formal) && actual.mentions_ty_param() {
            continue;
        }
        if matches!(actual.non_null().kind(), TyKind::TyParam(actual_formal, _) | TyKind::Var(actual_formal, _) if actual_formal == formal)
        {
            binds.insert(
                crate::types::TyParamName::new(formal),
                actual.projection_inner().unwrap_or(actual),
            );
            continue;
        }
        unify_inferred_ty(
            Ty::ty_param(formal, Ty::nullable(Ty::obj("kotlin/Any"))),
            actual.projection_inner().unwrap_or(actual),
            binds,
        );
    }
}

/// Bind type variables by unifying a signature `Ty` (whose type variables are [`Ty::TyParam`]) against
/// an actual argument `Ty`.
fn unify_ty_impl(source: Option<&dyn SymbolSource>, sig: Ty, actual: Ty, binds: &mut GSigBinds) {
    // A failed/provisional subexpression contributes no inference constraint. Keep this guard at
    // every recursive entry so a function shell can still bind its valid receiver/parameter parts
    // while an unresolved result is ignored instead of becoming `R = Error`.
    if actual == Ty::Error {
        return;
    }
    match sig.kind() {
        // Projections change how a constraint is combined, not whether the nested declaration
        // shape participates in inference. In particular, `MutableCollection<in T>` must carry
        // the receiver's element type into overload selection; dropping it lets a later collection
        // argument rebind the element overload's `T` to `List<Int>`.
        // A star in an `in` position is the bottom type. The readable upper bound of
        // `*` is not evidence for a contravariant variable: `MutableCollection<*>`
        // satisfies `MutableCollection<in R>` only for `R = Nothing`. An `out`
        // projection still contributes its type argument, so `Context<out T>` passed
        // where `Context<in R>` is expected binds `R` to `T`.
        TyKind::InProjection(inner) => {
            let contributed = match actual.kind() {
                TyKind::StarProjection(_) | TyKind::Captured(..) => {
                    actual.contributed_to_in_projection()
                }
                _ => actual.projection_inner().unwrap_or(actual),
            };
            unify_ty_impl(source, inner, contributed, binds);
        }
        TyKind::OutProjection(inner) => {
            unify_ty_impl(source, inner, actual.contributed_to_out_projection(), binds)
        }
        // The bound carried by a star is a read approximation, not a written generic argument
        // from which call type parameters may be inferred.
        TyKind::StarProjection(_) => {}
        TyKind::TyParam(n, _) | TyKind::Var(n, _) => {
            if actual.mentions_error() {
                return;
            }
            // A partially specialized candidate legitimately keeps an unconstrained formal in
            // place (`Mapper<Message, R>`). That is absence of evidence, not the binding `R = R`;
            // recording it would block the lambda result from later binding `R = String`.
            if matches!(actual.kind(), TyKind::TyParam(actual, _) | TyKind::Var(actual, _) if actual == n)
            {
                return;
            }
            // A variable bound to a type that holds a capture (`T` of `b.checkType {}` for a
            // `MutableList<Cap>` receiver) is that type read through its projections: only a
            // capture that is the whole argument is a type of its own for the call to relate. A
            // capture nested below an argument stays: projecting it would not admit the value.
            let actual = if actual.mentions_capture()
                && !actual.non_null().is_captured()
                && !actual.mentions_nested_capture()
            {
                actual.approximate_captures()
            } else {
                actual
            };
            match binds.entry(n) {
                std::collections::hash_map::Entry::Vacant(entry) => {
                    entry.insert(actual);
                }
                std::collections::hash_map::Entry::Occupied(mut entry)
                    if *entry.get() == Ty::Nothing && actual != Ty::Nothing =>
                {
                    // `Nothing` is the bottom constraint produced by a diverging expression. It
                    // cannot freeze a type variable before another receiver/argument supplies a
                    // realizable type (`() -> Nothing` and `() -> String` jointly infer `String`).
                    entry.insert(actual);
                }
                std::collections::hash_map::Entry::Occupied(_) => {}
            }
        }
        TyKind::Fun(fsig) => {
            // A function parameter (`Function1<T, R>`) unifies against a lambda argument (`Ty::Fun`)
            // or nominal function classifier (`kotlin/Function1<T, R>`): the parameter nodes bind
            // the lambda's parameters and the return node binds its return, so `map`'s `R` binds
            // from the lambda body's type (`{ it * 2 }` → `Int`).
            if let TyKind::Fun(afsig) = normalized_function_actual(source, actual).kind() {
                // A SUSPEND SAM parameter (`suspend CoroutineScope.() -> T`) erases to
                // `Function2<CoroutineScope, Continuation<T>, Object>` — the RESULT type parameter `T`
                // lives inside the trailing `Continuation<T>`, and the JVM return node is `Object`. The
                // lambda argument, however, ERASES its own `Continuation` type argument (to `Any`) and
                // carries its real result in `afsig.ret`. Binding `T` from the erased `Continuation<Any>`
                // would fix it to `Any` (`runBlocking { … } : Any`, losing the block's type); bind it from
                // `afsig.ret` instead, and skip the `Continuation` param so it isn't double-unified.
                let value_params: &[Ty] =
                    match (fsig.suspend, fsig.params.last().map(|ty| ty.kind())) {
                        (true, Some(TyKind::Obj(n, cargs)))
                            if crate::types::same(n, crate::types::wk::continuation())
                                && !cargs.is_empty() =>
                        {
                            unify_ty_impl(source, cargs[0], afsig.ret, binds);
                            &fsig.params[..fsig.params.len() - 1]
                        }
                        _ => &fsig.params,
                    };
                for (a, p) in value_params.iter().zip(afsig.params.iter()) {
                    unify_ty_impl(source, *a, *p, binds);
                }
                if let TyKind::Nullable(inner) = fsig.ret.kind() {
                    unify_ty_impl(source, inner, afsig.ret.non_null(), binds);
                } else {
                    unify_ty_impl(source, fsig.ret, afsig.ret, binds);
                }
            }
        }
        TyKind::Obj(name, args) => {
            if let (Some(source), TyKind::Fun(actual_function)) = (source, actual.non_null().kind())
            {
                let target = Ty::obj_args_name(name, args.as_slice());
                if let Some(sam) = semantic_sam_signature(source, target) {
                    for (&parameter, &actual) in sam.params.iter().zip(&actual_function.params) {
                        unify_ty_impl(Some(source), parameter, actual, binds);
                    }
                    unify_ty_impl(Some(source), sam.ret, actual_function.ret, binds);
                    return;
                }
            }
            // Unify the type arguments positionally against the actual's carried arguments, if any.
            // The outer classifiers must denote the same type: matching `Array<T>` against
            // `Wrapper<Int>` by argument position invents `T = Int`. Vararg calls unwrap their array
            // declaration explicitly in `infer_generic_call_bindings`; ordinary unification never does.
            let actual = actual.projection_inner().unwrap_or(actual);
            let flexible_upper = platform_flexible_upper_bound(source, actual).map(Ty::non_null);
            let mut actual = actual.non_null();
            // A caller's variable stands for its bound here, and `V & Any` for the non-null bound
            // of `V`: binding `E` from `V` through a nullable formal `E?` must still read `T` from
            // `V : EntityID<String>?` in `E : EntityID<T>`.
            while source.is_some() {
                actual = match actual.kind() {
                    TyKind::TyParam(_, bound) | TyKind::Var(_, bound) => {
                        bound.projection_inner().unwrap_or(bound).non_null()
                    }
                    TyKind::DefinitelyNotNull(inner) => inner.non_null(),
                    _ => break,
                };
            }
            let projected = match actual.kind() {
                TyKind::Obj(actual_name, _) if name == actual_name => Some(actual),
                TyKind::Fun(_) => {
                    source.and_then(|source| supertype_with_classifier(source, actual, name))
                }
                TyKind::Obj(_, _) => flexible_upper
                    .filter(|upper| {
                        upper
                            .obj_internal()
                            .is_some_and(|actual_name| name == actual_name)
                    })
                    .or_else(|| {
                        source.and_then(|source| {
                            receiver_hierarchy(source, actual)
                                .into_iter()
                                .map(|(ty, _)| ty)
                                .find(|ty| {
                                    ty.obj_internal()
                                        .is_some_and(|actual_name| name == actual_name)
                                })
                        })
                    }),
                _ => None,
            };
            if let Some(TyKind::Obj(_, targs)) = projected.map(Ty::kind) {
                let targs = star_bounded_arguments(source, name, &targs[..]);
                for (a, t) in args.iter().zip(targs.iter()) {
                    unify_ty_impl(source, *a, *t, binds);
                }
            }
        }
        // Nullability wraps the same generic shape; it does not hide type variables inside that
        // shape. Java signatures routinely expose this as `Class<A>!` and `A!`.
        TyKind::Nullable(inner) => {
            // A null-only value is the bottom inhabitant of `T?`, so it materializes the wrapped
            // inference variable as non-null `Nothing`. Other nullable values constrain the same
            // wrapped variable from their non-null component (`String?` -> `T = String`).
            unify_ty_impl(source, inner, nullable_generic_actual(actual), binds);
        }
        TyKind::PlatformNullable(inner) => {
            let actual = nullable_generic_actual(actual);
            let inner = source
                .map(|source| choose_platform_lower_face(source, inner, actual))
                .unwrap_or(inner);
            unify_ty_impl(source, inner, actual, binds);
        }
        TyKind::MutabilityFlexible(inner) => {
            let inner = source
                .map(|source| choose_platform_lower_face(source, inner, actual))
                .unwrap_or(inner);
            unify_ty_impl(source, inner, actual, binds);
        }
        _ => {}
    }
}

/// The arguments of an actual application of `classifier`, each decoder-placeholder star read as
/// the star of its declared bound, as members and supertypes read it: Java's `Class<?>` is a
/// `Class<*>` of `Class`'s own `T`, whose bound is `Any!`, not the placeholder `Any?`.
fn star_bounded_arguments(
    source: Option<&dyn SymbolSource>,
    classifier: TypeName,
    arguments: &[Ty],
) -> Vec<Ty> {
    if !crate::libraries::has_placeholder_star(arguments) {
        return arguments.to_vec();
    }
    match source.and_then(|source| source.classifier(classifier)) {
        Some(declaration) => crate::libraries::application_arguments_with_star_bounds(
            &declaration.type_parameters,
            arguments,
        ),
        None => arguments.to_vec(),
    }
}

pub(crate) fn unify_ty(sig: Ty, actual: Ty, binds: &mut GSigBinds) {
    let (sig, actual) = flexible_variable_argument(sig, actual).unwrap_or((sig, actual));
    unify_ty_impl(None, sig, actual, binds);
}

/// Unify a declaration shape against an actual source type, projecting the actual through its applied
/// supertype graph when the outer classifiers differ. This is how `KSerializer<Foo>` constrains the
/// `T` in `DeserializationStrategy<T>`; providers publish only direct metadata and core owns the walk.
pub(crate) fn unify_ty_from_symbols(
    source: &dyn SymbolSource,
    sig: Ty,
    actual: Ty,
    binds: &mut GSigBinds,
) {
    let sig = if actual.non_null().is_fun() {
        super::declared_function_type(source, sig).unwrap_or(sig)
    } else {
        sig
    };
    let (sig, actual) = flexible_variable_argument(sig, actual).unwrap_or((sig, actual));
    unify_ty_impl(Some(source), sig, actual, binds);
}

pub(crate) fn inference_actual(actual: Ty) -> Ty {
    if actual == Ty::Null {
        Ty::nullable(Ty::Nothing)
    } else {
        actual
    }
}

fn null_only(actual: Ty) -> bool {
    actual == Ty::Null || matches!(actual.kind(), TyKind::Nullable(inner) if inner == Ty::Nothing)
}

pub(crate) fn merge_inferred_ty(current: Option<Ty>, actual: Ty) -> Ty {
    let actual = inference_actual(actual);
    let Some(current) = current.map(inference_actual) else {
        return actual;
    };
    if actual == Ty::Nothing {
        current
    } else if current == Ty::Nothing {
        actual
    } else if current == actual {
        current
    } else if matches!(actual.kind(), TyKind::Nullable(inner) if inner == Ty::Nothing) {
        Ty::nullable(current)
    } else if matches!(current.kind(), TyKind::Nullable(inner) if inner == Ty::Nothing) {
        Ty::nullable(actual)
    } else if current.non_null() == actual.non_null() {
        Ty::nullable(current)
    } else {
        let any = Ty::obj("kotlin/Any");
        if current.is_nullable() || actual.is_nullable() {
            Ty::nullable(any)
        } else {
            any
        }
    }
}

/// Merge another constraint set into one callable's bindings. Written type arguments are fixed;
/// inferred receiver/argument/result evidence joins through the same bottom/nullability rules.
pub(crate) fn merge_generic_bindings(
    signature: &GenericSig,
    explicit_type_arguments: impl ExplicitTypeArgumentFixity,
    bindings: &mut GSigBinds,
    inferred: GSigBinds,
) {
    merge_generic_bindings_from(None, signature, explicit_type_arguments, bindings, inferred);
}

/// Bindings safe to apply before selecting a postponed callable-reference argument.
///
/// Contravariant input variables are already useful expectations for selecting the referenced
/// callable. Covariant result variables remain inference outputs until that target contributes its
/// result constraint; fixing them from an earlier ordinary argument would reject a valid reference
/// instead of joining both lower bounds. Explicit type arguments are fixed in every position.
pub(crate) fn callable_reference_expected_bindings(
    source: &dyn SymbolSource,
    signature: &GenericSig,
    parameter: usize,
    explicit_type_arguments: impl ExplicitTypeArgumentFixity,
    bindings: &GSigBinds,
    selected_by_prior_callable_references: &crate::fx_hash::HashSet<crate::types::TyParamName>,
) -> GSigBinds {
    let Some(shape) = signature
        .params
        .get(parameter)
        .copied()
        .map(Ty::non_null)
        .filter(|shape| shape.is_fun())
    else {
        return bindings.clone();
    };
    let mut expected = bindings.clone();
    for (index, formal) in signature.formals.iter().enumerate() {
        if !explicit_type_arguments.fixes(index)
            && !selected_by_prior_callable_references.contains(formal)
            && formal_variance_in_type(source, shape, formal)
                == Some(crate::types::TypeVariance::Out)
        {
            expected.remove(formal.as_str());
        }
    }
    expected
}

/// Commit the equality `formal = fixed` that an expected result imposes, replacing whatever
/// argument evidence bound `formal` before. The equality is accepted only when the complete
/// substitution still satisfies every declared bound (`bound_admits`) and every argument the
/// caller checks (`arguments_admit`, given the substitution): argument evidence is a bound on the
/// variable, not its value, but a value the arguments cannot take is no solution. Ordinary calls
/// and constructors share this commitment; each supplies only how its own arguments are admitted.
pub(crate) fn commit_expected_result_equality(
    signature: &GenericSig,
    bindings: &mut GSigBinds,
    formal: crate::types::TyParamName,
    fixed: Ty,
    bound_admits: impl FnMut(Ty, Ty) -> bool,
    arguments_admit: impl FnOnce(&GSigBinds) -> bool,
) -> bool {
    let mut trial = bindings.clone();
    trial.insert(formal, fixed);
    if !generic_bindings_satisfy_bounds(signature, &trial, bound_admits) || !arguments_admit(&trial)
    {
        return false;
    }
    *bindings = trial;
    true
}

/// Type variables fixed by an expected-result equality.
///
/// An invariant return constructor imposes the ordinary equality. A provider-flexible variable at
/// a nested covariant result position also takes the fixed expected face: `Box<T!>` expected as
/// `Box<String>` fixes `T` to `String`. A contravariant occurrence remains a lower bound, while a
/// root `T!` is deliberately excluded; nullable value arguments own that root collapse and must
/// remain rejected by a non-null expected result.
pub(crate) fn expected_result_equality_formals(
    source: &dyn SymbolSource,
    signature: &GenericSig,
    expected: Ty,
    expected_bindings: &GSigBinds,
) -> crate::fx_hash::HashSet<crate::types::TyParamName> {
    let Some((declared, expected)) = matched_result_shapes(source, signature.ret, expected) else {
        return crate::fx_hash::HashSet::default();
    };
    signature
        .formals
        .iter()
        .filter(|formal| {
            expected_bindings.get((*formal).as_str()).is_some()
                && formal_has_unprojected_expected_occurrence(declared, expected, formal)
                && match formal_variance_in_type(source, declared, formal) {
                    Some(crate::types::TypeVariance::Invariant) => true,
                    Some(crate::types::TypeVariance::Out) => {
                        formal_has_nested_flexible_expected_occurrence(declared, expected, formal)
                    }
                    Some(crate::types::TypeVariance::In) | None => false,
                }
        })
        .cloned()
        .collect()
}

/// Type variables whose only evidence is a lambda argument's result, and that the expected result
/// bounds only from above (a covariant position of the result).
///
/// The expected type is an upper constraint there, not the variable's value: the lambda's own
/// result is the lower constraint that solves it (`Res.Available { Sub() }` expected as
/// `Res<Base>` is `Res<Sub>`). A variable a lambda reads as an input, or that another parameter
/// mentions, still takes the expected type, which nothing else can supply first.
pub(crate) fn lambda_result_formals_bounded_above(
    source: &dyn SymbolSource,
    signature: &GenericSig,
    expected: Ty,
) -> crate::fx_hash::HashSet<crate::types::TyParamName> {
    lambda_result_formals_of(
        source,
        LambdaResultShape {
            formals: &signature.formals,
            receiver: signature.receiver,
            params: &signature.params,
            ret: signature.ret,
        },
        expected,
    )
}

/// The parts of a callable or constructor that decide which of its variables only a lambda's
/// result evidences.
pub(crate) struct LambdaResultShape<'a> {
    pub(crate) formals: &'a [crate::types::TyParamName],
    pub(crate) receiver: Option<Ty>,
    pub(crate) params: &'a [Ty],
    pub(crate) ret: Ty,
}

pub(crate) fn lambda_result_formals_of(
    source: &dyn SymbolSource,
    shape: LambdaResultShape<'_>,
    expected: Ty,
) -> crate::fx_hash::HashSet<crate::types::TyParamName> {
    // The expectation constrains the result at the expected owner: a constructed `Available<T>`
    // is invariant in `T`, but its supertype `Res<out T>` is what the context asks for.
    let Some((declared, _)) = matched_result_shapes(source, shape.ret, expected.written_face())
    else {
        return crate::fx_hash::HashSet::default();
    };
    shape
        .formals
        .iter()
        .filter(|formal| {
            let formal = formal.as_str();
            let names = [formal.to_string()];
            formal_variance_in_type(source, declared, formal)
                == Some(crate::types::TypeVariance::Out)
                && shape
                    .receiver
                    .is_none_or(|receiver| !crate::types::ty_mentions_param(receiver, &names))
                && shape
                    .params
                    .iter()
                    .all(|parameter| match parameter.non_null().kind() {
                        TyKind::Fun(function) => !function
                            .params
                            .iter()
                            .any(|input| crate::types::ty_mentions_param(*input, &names)),
                        _ => !crate::types::ty_mentions_param(*parameter, &names),
                    }) && shape.params.iter().any(|parameter| {
                matches!(
                    parameter.non_null().kind(),
                    TyKind::Fun(function) if crate::types::ty_mentions_param(function.ret, &names)
                )
            })
        })
        .cloned()
        .collect()
}

/// Whether `formal` occurs under a provider-flexible wrapper below the result root and the paired
/// expected occurrence rejects null. Outer nullability wrappers do not make an occurrence nested;
/// only entering an object/function component does.
fn formal_has_nested_flexible_expected_occurrence(
    declared: Ty,
    expected: Ty,
    formal: &str,
) -> bool {
    fn visit(declared: Ty, expected: Ty, formal: &str, nested: bool) -> bool {
        match declared.kind() {
            TyKind::PlatformNullable(inner) => {
                if nested
                    && matches!(inner.kind(), TyKind::TyParam(name, _) | TyKind::Var(name, _) if name == formal)
                    && !expected.admits_null()
                {
                    return true;
                }
                visit(inner, expected.non_null(), formal, nested)
            }
            TyKind::Nullable(inner)
            | TyKind::DefinitelyNotNull(inner)
            | TyKind::MutabilityFlexible(inner) => {
                visit(inner, expected.non_null(), formal, nested)
            }
            TyKind::InProjection(inner) | TyKind::OutProjection(inner) => visit(
                inner,
                expected.projection_inner().unwrap_or(expected),
                formal,
                nested,
            ),
            TyKind::StarProjection(_) => false,
            TyKind::Obj(declared_owner, declared_arguments) => {
                let TyKind::Obj(expected_owner, expected_arguments) = expected.non_null().kind()
                else {
                    return false;
                };
                declared_owner == expected_owner
                    && declared_arguments.len() == expected_arguments.len()
                    && declared_arguments
                        .iter()
                        .copied()
                        .zip(expected_arguments.iter().copied())
                        .any(|(declared, expected)| visit(declared, expected, formal, true))
            }
            TyKind::Fun(declared) => {
                let TyKind::Fun(expected) = expected.non_null().kind() else {
                    return false;
                };
                declared.params.len() == expected.params.len()
                    && declared.context_count == expected.context_count
                    && declared.has_receiver == expected.has_receiver
                    && declared.suspend == expected.suspend
                    && (declared
                        .params
                        .iter()
                        .copied()
                        .zip(expected.params.iter().copied())
                        .any(|(declared, expected)| visit(declared, expected, formal, true))
                        || visit(declared.ret, expected.ret, formal, true))
            }
            _ => false,
        }
    }

    visit(declared, expected, formal, false)
}

/// Result formals whose matching expected occurrence is not a use-site projection. These may be
/// used to contextualize a postponed nested producer before its argument constraint is materialized;
/// a star/`in`/`out` expectation remains only an upper/lower bound and must not become an equality.
pub(crate) fn unprojected_expected_result_formals(
    source: &dyn SymbolSource,
    signature: &GenericSig,
    expected: Ty,
    expected_bindings: &GSigBinds,
) -> crate::fx_hash::HashSet<crate::types::TyParamName> {
    let Some((declared, expected)) = matched_result_shapes(source, signature.ret, expected) else {
        return crate::fx_hash::HashSet::default();
    };
    signature
        .formals
        .iter()
        .filter(|formal| {
            expected_bindings.get((*formal).as_str()).is_some()
                && formal_has_unprojected_expected_occurrence(declared, expected, formal)
        })
        .cloned()
        .collect()
}

/// Whether at least one occurrence of `formal` in the declared result is paired with an
/// unprojected expected type. Inference bindings have already stripped use-site projections, so
/// inspecting the bound value cannot distinguish invariant `Box<Any?>` from `Box<out Any?>`.
fn formal_has_unprojected_expected_occurrence(declared: Ty, expected: Ty, formal: &str) -> bool {
    // An occurrence under a projection is only bounded by it (`List<T>` against `out List<String>`
    // is `T <: String`), never equal to the expected argument.
    formal_has_expected_occurrence(declared, expected, formal, false, &|expected| {
        expected.projection_inner().is_none()
    })
}

/// Result formals the expected type constrains: at least one occurrence in the declared result is
/// paired with something other than a star projection. A star states only the formal's own
/// declared bound, so a formal it alone meets has no constraint from the expected result and
/// stays open (`val s: Set<*> = mutableSetOf()` cannot infer the element type).
pub(crate) fn expected_constrained_result_formals(
    source: &dyn SymbolSource,
    signature: &GenericSig,
    expected: Ty,
) -> crate::fx_hash::HashSet<crate::types::TyParamName> {
    let Some((declared, expected)) = matched_result_shapes(source, signature.ret, expected) else {
        return crate::fx_hash::HashSet::default();
    };
    signature
        .formals
        .iter()
        .filter(|formal| {
            formal_has_expected_occurrence(declared, expected, formal, true, &|expected| {
                !expected.is_star_projection()
            })
        })
        .cloned()
        .collect()
}

/// The expected type a nested declared shape is compared against: a use-site `in`/`out` projection
/// only bounds the argument, so the shape inside it (`out List<String>` for `List<T>`) still
/// constrains the formals it mentions. A star states nothing about the shape and stays as is.
fn nested_expected(expected: Ty, inside_projections: bool) -> Ty {
    let expected = expected.non_null();
    match expected.kind() {
        TyKind::InProjection(inner) | TyKind::OutProjection(inner) if inside_projections => {
            inner.non_null()
        }
        _ => expected,
    }
}

/// Whether at least one occurrence of `formal` in the declared result is paired with an expected
/// type that `accepts`. `inside_projections` is whether the shape inside an `in`/`out` projection
/// is compared too, which a caller wanting equalities leaves off.
fn formal_has_expected_occurrence(
    declared: Ty,
    expected: Ty,
    formal: &str,
    inside_projections: bool,
    accepts: &dyn Fn(Ty) -> bool,
) -> bool {
    match declared.kind() {
        TyKind::TyParam(name, _) | TyKind::Var(name, _) if name == formal => accepts(expected),
        TyKind::Obj(declared_name, declared_args) => {
            match nested_expected(expected, inside_projections).kind() {
                TyKind::Obj(expected_name, expected_args)
                    if declared_name == expected_name
                        && declared_args.len() == expected_args.len() =>
                {
                    declared_args
                        .iter()
                        .zip(expected_args)
                        .any(|(&declared, &expected)| {
                            formal_has_expected_occurrence(
                                declared,
                                expected,
                                formal,
                                inside_projections,
                                accepts,
                            )
                        })
                }
                _ => false,
            }
        }
        TyKind::Fun(declared) => {
            match nested_expected(expected, inside_projections).kind() {
                TyKind::Fun(expected)
                    if declared.params.len() == expected.params.len()
                        && declared.context_count == expected.context_count
                        && declared.has_receiver == expected.has_receiver
                        && declared.suspend == expected.suspend =>
                {
                    declared.params.iter().zip(expected.params.iter()).any(
                        |(&declared, &expected)| {
                            formal_has_expected_occurrence(
                                declared,
                                expected,
                                formal,
                                inside_projections,
                                accepts,
                            )
                        },
                    ) || formal_has_expected_occurrence(
                        declared.ret,
                        expected.ret,
                        formal,
                        inside_projections,
                        accepts,
                    )
                }
                _ => false,
            }
        }
        TyKind::Nullable(declared)
        | TyKind::PlatformNullable(declared)
        | TyKind::MutabilityFlexible(declared)
        | TyKind::DefinitelyNotNull(declared) => formal_has_expected_occurrence(
            declared,
            expected.non_null(),
            formal,
            inside_projections,
            accepts,
        ),
        TyKind::InProjection(declared) | TyKind::OutProjection(declared) => {
            expected.projection_inner().is_some_and(|expected| {
                formal_has_expected_occurrence(
                    declared,
                    expected,
                    formal,
                    inside_projections,
                    accepts,
                )
            })
        }
        _ => false,
    }
}

/// [`merge_generic_bindings`] with the symbol source its completion steps need. Re-solving a
/// binding against a recursive bound is a hierarchy question, so a caller that has a source passes
/// it; one that does not gets exactly the previous behaviour.
pub(crate) fn merge_generic_bindings_from(
    source: Option<&dyn SymbolSource>,
    signature: &GenericSig,
    explicit_type_arguments: impl ExplicitTypeArgumentFixity,
    bindings: &mut GSigBinds,
    inferred: GSigBinds,
) {
    bindings.retain(|_, actual| !actual.mentions_error());
    let open = inferred.clone();
    for (formal, actual) in inferred {
        if actual.mentions_error() {
            continue;
        }
        let Some(formal_index) = signature
            .formals
            .iter()
            .position(|declared| declared == formal)
        else {
            // A member signature can mention variables owned by its receiver class. They are
            // already substituted from the applied receiver and are constraints on an enclosing
            // call, not inference variables declared by this callable. In particular, checking
            // `Buildee<T>.yield(Local())` inside a postponed builder lambda must leave the receiver's
            // symbolic `T` intact so the checker can propagate `T = Local` to `build`.
            continue;
        };
        if explicit_type_arguments.fixes(formal_index) {
            continue;
        }
        let merged = bindings.get(&formal).copied().map_or_else(
            || merge_inferred_ty(None, actual),
            |current| merge_inferred_ty_from_symbols(source, current, actual),
        );
        if open.is_open(formal.as_str()) {
            bindings.mark_open(formal);
        }
        bindings.insert(formal, merged);
    }
    // Join bottom bindings against `where`-clause subtype constraints (`ifBlank { null }` binds
    // `R := Nothing?` under `C : R`; the solution is `R = C?`). Here, at the common merge funnel,
    // so every selection, realization, and lambda-expectation path sees the same completed map.
    complete_bottom_constraint_bindings(signature, bindings, explicit_type_arguments);
    // An applied supertype fixes a formal exactly (`C : Poly<T>` with `C = TaskContainer` makes
    // `T = Task`); a bare formal bound (`U : T`) only offers its own actual as a stand-in, so the
    // exact relation runs first.
    resolve_bound_violating_bindings(source, signature, bindings, explicit_type_arguments);
    complete_dependent_bound_bindings(signature, bindings, explicit_type_arguments);
}

/// Merge constraints contributed by an expected call result. These are upper bounds: they can fill
/// an otherwise unbound formal, but cannot overwrite a lower bound already established by a receiver
/// or value argument. An incompatible pair makes the specialized result inapplicable later.
pub(crate) fn merge_generic_upper_bindings(
    signature: &GenericSig,
    explicit_type_arguments: impl ExplicitTypeArgumentFixity,
    bindings: &mut GSigBinds,
    inferred: GSigBinds,
    _admits: impl FnMut(Ty, Ty) -> bool,
) {
    for (formal, upper) in inferred {
        let Some(formal_index) = signature
            .formals
            .iter()
            .position(|declared| declared == formal)
        else {
            continue;
        };
        if explicit_type_arguments.fixes(formal_index) {
            continue;
        }
        let selected = bindings.get(&formal).copied().unwrap_or(upper);
        bindings.insert(formal, selected);
    }
}

/// Whether the applied receiver still fits its declared shape once `formal` is `widened`. Evidence
/// from arguments and from an expected result may replace what the receiver bound only then.
fn applied_receiver_fits(
    source: &dyn SymbolSource,
    signature: &GenericSig,
    receiver_bindings: &GSigBinds,
    formal: crate::types::TyParamName,
    widened: Ty,
) -> bool {
    let Some(shape) = signature.receiver else {
        return true;
    };
    let mut trial = receiver_bindings.clone();
    trial.insert(formal, widened);
    crate::assignable::is_assignable(
        &crate::assignable::TyCtx::new(),
        &SourceOracle(source),
        ty_subst_keep_unbound(shape, receiver_bindings),
        ty_subst_keep_unbound(shape, &trial),
    )
}

/// Merge value-argument constraints with receiver evidence. A widened binding is retained only when
/// the already-applied receiver remains assignable to the receiver shape under that binding. This
/// preserves invariant receiver equality while allowing covariant receiver occurrences to contribute
/// a lower bound (`Producer<String>` plus `Any` may infer `T = Any`).
pub(crate) fn merge_call_argument_bindings(
    source: &dyn SymbolSource,
    signature: &GenericSig,
    explicit_type_arguments: impl ExplicitTypeArgumentFixity,
    receiver_bindings: &GSigBinds,
    bindings: &mut GSigBinds,
    inferred: GSigBinds,
) {
    let open = inferred.clone();
    for (formal, actual) in inferred {
        let Some(formal_index) = signature
            .formals
            .iter()
            .position(|declared| declared == formal)
        else {
            continue;
        };
        if explicit_type_arguments.fixes(formal_index) {
            continue;
        }
        let receiver = receiver_bindings.get(&formal).copied();
        let merged = match receiver {
            Some(receiver)
                if receiver != Ty::Nothing
                    && !matches!(receiver.kind(), TyKind::Nullable(inner) if inner == Ty::Nothing) =>
            {
                let variance = signature
                    .receiver
                    .and_then(|receiver_shape| {
                        formal_variance_in_type(source, receiver_shape, &formal)
                    })
                    .unwrap_or(crate::types::TypeVariance::Invariant);
                let candidate = match variance {
                    crate::types::TypeVariance::Out => {
                        merge_inferred_ty_from_symbols(Some(source), receiver, actual)
                    }
                    crate::types::TypeVariance::In => actual,
                    crate::types::TypeVariance::Invariant => receiver,
                };
                if variance == crate::types::TypeVariance::Out
                    || applied_receiver_fits(
                        source,
                        signature,
                        receiver_bindings,
                        formal,
                        candidate,
                    )
                {
                    candidate
                } else {
                    receiver
                }
            }
            _ => bindings.get(&formal).copied().map_or_else(
                || merge_inferred_ty(None, actual),
                |current| merge_inferred_ty_from_symbols(Some(source), current, actual),
            ),
        };
        if open.is_open(formal.as_str()) {
            bindings.mark_open(formal);
        }
        bindings.insert(formal, merged);
    }
    // Direct declaration dependencies are stronger than an upper bound's erased/applied
    // classifier. With `<T : X, X : Comparable<UInt>> where X : UInt`, an argument `T = UInt`
    // entails `X = UInt`; leaving X open until applied-supertype solving instead binds it to
    // `Comparable<UInt>`, which satisfies only one side of the intersection and rejects the call.
    complete_dependent_bound_bindings(signature, bindings, explicit_type_arguments);
    resolve_bound_violating_bindings(Some(source), signature, bindings, explicit_type_arguments);
}

pub(crate) fn formal_variance_in_type(
    source: &dyn SymbolSource,
    shape: Ty,
    formal: &str,
) -> Option<crate::types::TypeVariance> {
    use crate::types::TypeVariance;

    fn compose(outer: TypeVariance, inner: TypeVariance) -> TypeVariance {
        match (outer, inner) {
            (TypeVariance::Invariant, _) | (_, TypeVariance::Invariant) => TypeVariance::Invariant,
            (TypeVariance::Out, variance) => variance,
            (TypeVariance::In, TypeVariance::Out) => TypeVariance::In,
            (TypeVariance::In, TypeVariance::In) => TypeVariance::Out,
        }
    }

    fn merge(left: Option<TypeVariance>, right: Option<TypeVariance>) -> Option<TypeVariance> {
        match (left, right) {
            (None, variance) | (variance, None) => variance,
            (Some(left), Some(right)) if left == right => Some(left),
            (Some(_), Some(_)) => Some(TypeVariance::Invariant),
        }
    }

    // Nullability is orthogonal to variance: `R?` and `R & Any` have the same occurrence
    // variance as `R`. Inspect the normalized shape here as well as in the recursive
    // object/function branches.
    if let TyKind::DefinitelyNotNull(inner) = shape.kind() {
        return formal_variance_in_type(source, inner, formal);
    }
    if matches!(shape.non_null().kind(), TyKind::TyParam(name, _) | TyKind::Var(name, _) if name == formal)
    {
        return Some(TypeVariance::Out);
    }
    match shape.non_null().kind() {
        TyKind::InProjection(inner) => formal_variance_in_type(source, inner, formal)
            .map(|nested| compose(TypeVariance::In, nested)),
        TyKind::OutProjection(inner) => formal_variance_in_type(source, inner, formal)
            .map(|nested| compose(TypeVariance::Out, nested)),
        TyKind::StarProjection(_) => None,
        TyKind::Obj(owner, arguments) => {
            let classifier = source.classifier(owner);
            arguments
                .iter()
                .enumerate()
                .fold(None, |found, (index, argument)| {
                    let nested = formal_variance_in_type(source, *argument, formal).map(|nested| {
                        // A use-site projection supplies the effective variance of this argument
                        // even when the classifier is invariant or its declaration metadata is not
                        // available. For an unprojected argument, compose with declaration-site
                        // variance as usual.
                        if matches!(
                            argument.kind(),
                            TyKind::InProjection(_) | TyKind::OutProjection(_)
                        ) {
                            nested
                        } else {
                            compose(
                                classifier
                                    .as_ref()
                                    .and_then(|classifier| {
                                        classifier.type_param_variances.get(index).copied()
                                    })
                                    .unwrap_or(TypeVariance::Invariant),
                                nested,
                            )
                        }
                    });
                    merge(found, nested)
                })
        }
        TyKind::Fun(function) => {
            let parameters = function.params.iter().fold(None, |found, parameter| {
                let nested = formal_variance_in_type(source, *parameter, formal)
                    .map(|variance| compose(TypeVariance::In, variance));
                merge(found, nested)
            });
            merge(
                parameters,
                formal_variance_in_type(source, function.ret, formal),
            )
        }
        _ => None,
    }
}

/// Whether every occurrence of `formal` in `shape` sits on an invariant path, so an argument at
/// this parameter fixes the formal exactly. [`formal_variance_in_type`] also answers `Invariant`
/// for mixed occurrences such as `(T) -> T`, which keep independent lower and upper bounds.
///
/// An occurrence that writes its own nullability (`T?` or `T & Any`) of a formal whose declared
/// bound admits null fixes the formal only up to nullability: `Inv<T & Any>` against
/// `Inv<String>` admits both `String` and `String?`, so it does not fix `T` exactly.
pub(crate) fn formal_fixed_exactly_by(
    source: &dyn SymbolSource,
    shape: Ty,
    formal: &str,
    nullable_formal: bool,
) -> bool {
    use crate::types::TypeVariance;

    fn occurrences(
        source: &dyn SymbolSource,
        shape: Ty,
        formal: &str,
        nullable_formal: bool,
        invariant_path: bool,
        found: &mut Vec<bool>,
    ) {
        let (occurrence, written_nullability) = match shape.kind() {
            TyKind::Nullable(inner) | TyKind::DefinitelyNotNull(inner) => (inner, true),
            _ => (shape.non_null(), false),
        };
        if let TyKind::TyParam(name, bound) | TyKind::Var(name, bound) = occurrence.kind() {
            if name == formal {
                // A compact `T & Any` carries a non-null occurrence bound.
                let pinned_nullability =
                    nullable_formal && (written_nullability || !bound.upper_bound_admits_null());
                found.push(invariant_path && !pinned_nullability);
                return;
            }
        }
        match shape.non_null().kind() {
            TyKind::InProjection(inner) | TyKind::OutProjection(inner) => occurrences(
                source,
                inner,
                formal,
                nullable_formal,
                invariant_path,
                found,
            ),
            TyKind::Obj(owner, arguments) => {
                let classifier = source.classifier(owner);
                for (index, argument) in arguments.iter().enumerate() {
                    let invariant = !matches!(
                        argument.kind(),
                        TyKind::InProjection(_)
                            | TyKind::OutProjection(_)
                            | TyKind::StarProjection(_)
                    ) && classifier
                        .as_ref()
                        .and_then(|classifier| classifier.type_param_variances.get(index).copied())
                        .unwrap_or(TypeVariance::Invariant)
                        == TypeVariance::Invariant;
                    occurrences(
                        source,
                        *argument,
                        formal,
                        nullable_formal,
                        invariant_path || invariant,
                        found,
                    );
                }
            }
            TyKind::Fun(function) => {
                for parameter in &function.params {
                    occurrences(
                        source,
                        *parameter,
                        formal,
                        nullable_formal,
                        invariant_path,
                        found,
                    );
                }
                occurrences(
                    source,
                    function.ret,
                    formal,
                    nullable_formal,
                    invariant_path,
                    found,
                );
            }
            _ => {}
        }
    }

    let mut found = Vec::new();
    occurrences(source, shape, formal, nullable_formal, false, &mut found);
    !found.is_empty() && found.iter().all(|invariant| *invariant)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SameNameTypeParamPolicy {
    SkipIdentity,
    BindCallerTypeParam,
}

pub(super) fn unify_inferred_ty_impl(
    source: Option<&dyn SymbolSource>,
    sig: Ty,
    actual: Ty,
    binds: &mut GSigBinds,
) {
    unify_inferred_ty_with_policy(
        source,
        sig,
        actual,
        SameNameTypeParamPolicy::SkipIdentity,
        binds,
    );
}

fn unify_inferred_ty_with_policy(
    source: Option<&dyn SymbolSource>,
    sig: Ty,
    actual: Ty,
    policy: SameNameTypeParamPolicy,
    binds: &mut GSigBinds,
) {
    if actual == Ty::Error {
        return;
    }
    match sig.kind() {
        TyKind::InProjection(inner) => {
            let contributed = match actual.kind() {
                TyKind::StarProjection(_) => Ty::Nothing,
                _ => actual.projection_inner().unwrap_or(actual),
            };
            unify_inferred_ty_with_policy(source, inner, contributed, policy, binds);
        }
        TyKind::OutProjection(inner) => unify_inferred_ty_with_policy(
            source,
            inner,
            actual.projection_inner().unwrap_or(actual),
            policy,
            binds,
        ),
        TyKind::StarProjection(_) => {}
        TyKind::TyParam(name, _) | TyKind::Var(name, _) => {
            if actual.mentions_error() {
                return;
            }
            // A postponed expression may already carry the very variable we are collecting
            // constraints for (`FT` against `FT`). That is an identity, not evidence. Recording it
            // makes the later useful constraint (`FT` against `UserKlass`) join with a symbolic
            // self-reference and collapse to `Any`.
            // The variable's definitely-non-null face is the same identity: shaping `T!` against
            // `T!` reaches this collector as `T` against `T & Any`. Binding `T` to that face turns
            // the flexible identity into a new constraint and can later widen the result to `Any`.
            // Expected return-type inference compares the callee's signature against the caller's
            // rigid `TyParam` namespace, where a same-named `TyParam` (`val v: T by reg` inside
            // `<reified T>`) IS valid return evidence; only an open `Var` remains a self-identity.
            let identity = match actual.kind() {
                TyKind::DefinitelyNotNull(inner) => inner,
                _ => actual,
            };
            let is_same_name_identity = match policy {
                SameNameTypeParamPolicy::SkipIdentity => matches!(
                    identity.kind(),
                    TyKind::TyParam(actual_name, _) | TyKind::Var(actual_name, _)
                        if actual_name == name
                ),
                SameNameTypeParamPolicy::BindCallerTypeParam => matches!(
                    identity.kind(),
                    TyKind::Var(actual_name, _) if actual_name == name
                ),
            };
            if is_same_name_identity {
                return;
            }
            match binds.entry(name) {
                std::collections::hash_map::Entry::Vacant(entry) => {
                    entry.insert(inference_actual(
                        actual.projection_inner().unwrap_or(actual),
                    ));
                }
                std::collections::hash_map::Entry::Occupied(mut entry) => {
                    let actual = actual.projection_inner().unwrap_or(actual);
                    // An open variable of an enclosing call is no type yet: it adds nothing to a
                    // type the formal already has, and a type adds everything to it. Joining
                    // them would widen `T` of `Plugins<T> : CP<T, T>` to `Any` against
                    // `CP<Int, O>` instead of leaving `O` to be solved from `T = Int`.
                    let is_open_variable = |ty: Ty| matches!(ty.kind(), TyKind::Var(..));
                    let merged = if is_open_variable(actual) {
                        *entry.get()
                    } else if is_open_variable(*entry.get()) {
                        actual
                    } else {
                        merge_inferred_ty_from_symbols(source, *entry.get(), actual)
                    };
                    entry.insert(merged);
                }
            }
        }
        TyKind::Fun(signature) => {
            if let TyKind::Fun(actual) = normalized_function_actual(source, actual).kind() {
                for (parameter, actual) in signature.params.iter().zip(actual.params.iter()) {
                    unify_inferred_ty_with_policy(source, *parameter, *actual, policy, binds);
                }
                unify_inferred_ty_with_policy(source, signature.ret, actual.ret, policy, binds);
            }
        }
        TyKind::Obj(name, arguments) => {
            let actual = actual.projection_inner().unwrap_or(actual);
            let flexible_upper = platform_flexible_upper_bound(source, actual).map(Ty::non_null);
            let actual = actual.non_null();
            let projected = match actual.kind() {
                TyKind::Obj(actual_name, _) if name == actual_name => Some(actual),
                TyKind::Fun(_) => {
                    source.and_then(|source| supertype_with_classifier(source, actual, name))
                }
                TyKind::Obj(_, _) => flexible_upper
                    .filter(|upper| {
                        upper
                            .obj_internal()
                            .is_some_and(|actual_name| name == actual_name)
                    })
                    .or_else(|| {
                        source.and_then(|source| {
                            receiver_hierarchy(source, actual)
                                .into_iter()
                                .map(|(ty, _)| ty)
                                .find(|ty| {
                                    ty.obj_internal()
                                        .is_some_and(|actual_name| name == actual_name)
                                })
                        })
                    }),
                _ => None,
            };
            if let Some(TyKind::Obj(_, actual_arguments)) = projected.map(Ty::kind) {
                let actual_arguments = star_bounded_arguments(source, name, &actual_arguments[..]);
                for (argument, actual) in arguments.iter().zip(actual_arguments.iter()) {
                    unify_inferred_ty_with_policy(source, *argument, *actual, policy, binds);
                }
            }
        }
        TyKind::Nullable(inner) => {
            unify_inferred_ty_with_policy(
                source,
                inner,
                nullable_generic_actual(actual),
                policy,
                binds,
            );
        }
        TyKind::PlatformNullable(inner) => {
            let actual = nullable_generic_actual(actual);
            let inner = source
                .map(|source| choose_platform_lower_face(source, inner, actual))
                .unwrap_or(inner);
            unify_inferred_ty_with_policy(source, inner, actual, policy, binds);
        }
        TyKind::MutabilityFlexible(inner) => {
            let inner = source
                .map(|source| choose_platform_lower_face(source, inner, actual))
                .unwrap_or(inner);
            unify_inferred_ty_with_policy(source, inner, actual, policy, binds);
        }
        // `Optional<T & Any>` expected as `Optional<String>` fixes `T` to `String`. The
        // intersection does not hide the variable from the expected result.
        TyKind::DefinitelyNotNull(inner) => {
            unify_inferred_ty_with_policy(source, inner, actual.non_null(), policy, binds);
        }
        _ => {}
    }
}

fn normalized_function_actual(source: Option<&dyn SymbolSource>, actual: Ty) -> Ty {
    let actual = actual.non_null();
    if actual.is_fun() {
        return actual;
    }
    source
        .and_then(|source| super::declared_function_type(source, actual))
        .unwrap_or(actual)
}

pub(crate) fn merge_inferred_ty_from_symbols(
    source: Option<&dyn SymbolSource>,
    current: Ty,
    actual: Ty,
) -> Ty {
    let current = current.projection_inner().unwrap_or(current);
    let actual = actual.projection_inner().unwrap_or(actual);
    if current == actual {
        return current;
    }
    // Nullable-formal inference carries the caller's original nullable bound in
    // `DefinitelyNotNull`, while an ordinary/source `T & Any` uses the established compact
    // `TyParam(T, tightened_bound)` representation. They are the same DNN occurrence only when the
    // parameter identity and tightened bound agree. Keep the provenance-bearing form at that join
    // so substituting the inferred result through `R?` can reopen the original caller `T?`.
    let same_parameter_dnn = |provenance: Ty, compact: Ty| match provenance.kind() {
        TyKind::DefinitelyNotNull(inner) => match inner.kind() {
            TyKind::TyParam(_, bound) | TyKind::Var(_, bound) => {
                compact == inner.with_symbol_bound(bound.definitely_non_null())
            }
            _ => false,
        },
        _ => false,
    };
    if same_parameter_dnn(current, actual) {
        return current;
    }
    if same_parameter_dnn(actual, current) {
        return actual;
    }
    // `T & Any` is a subtype of `T` (and of `T?`), so the join of a parameter with its own
    // definitely-non-null face is that parameter, in either representation of the face.
    let own_dnn_face = |face: Ty, plain: Ty| {
        let parameter = plain.non_null();
        matches!(parameter.kind(), TyKind::TyParam(..))
            && face != parameter
            && (face == parameter.definitely_non_null()
                || face == parameter.contributed_through_nullable_formal())
    };
    if own_dnn_face(actual, current) {
        return current;
    }
    if own_dnn_face(current, actual) {
        return actual;
    }
    if current.non_null() == actual.non_null() {
        let base = current.non_null();
        return if current.is_nullable() || actual.is_nullable() {
            Ty::nullable(base)
        } else if current.is_platform_nullable() || actual.is_platform_nullable() {
            Ty::platform_nullable(base)
        } else {
            base
        };
    }
    // Function values with the same input shape have a function-shaped common supertype: inputs
    // stay fixed (function parameters are contravariant) and results contribute lower bounds
    // covariantly. Erasing the whole pair to `Any` makes the selected result non-callable before
    // checked FIR (`choose({ First() }, { Second() })` must remain `() -> Result`). When the input
    // shapes differ, leave the join to the nominal fallback rather than inventing a parameter meet.
    if let (TyKind::Fun(current_function), TyKind::Fun(actual_function)) =
        (current.non_null().kind(), actual.non_null().kind())
    {
        if current_function.params == actual_function.params
            && current_function.context_count == actual_function.context_count
            && current_function.has_receiver == actual_function.has_receiver
            && current_function.suspend == actual_function.suspend
        {
            let result =
                merge_inferred_ty_from_symbols(source, current_function.ret, actual_function.ret);
            let function =
                current_function.with_components(current_function.params.clone(), result);
            return if current.is_nullable() || actual.is_nullable() {
                Ty::nullable(function)
            } else if current.is_platform_nullable() || actual.is_platform_nullable() {
                Ty::platform_nullable(function)
            } else {
                function
            };
        }
    }
    if let Some(source) = source {
        let oracle = SourceOracle(source);
        let context = crate::assignable::TyCtx::new();
        let current_to_actual =
            crate::assignable::is_assignable(&context, &oracle, current, actual);
        let actual_to_current =
            crate::assignable::is_assignable(&context, &oracle, actual, current);
        if current_to_actual && !actual_to_current {
            return actual;
        }
        if actual_to_current && !current_to_actual {
            return current;
        }
    }
    let merged = merge_inferred_ty(Some(current), actual);
    let Some(source) = source else { return merged };
    if !merged.is_erased_top() {
        return merged;
    }
    // Two lower bounds join at their common supertype, as kotlinc's does: every
    // most-specific classifier both hierarchies share, however far up each one sits, with type
    // arguments joined by declaration variance (`Inv<A>` and `Inv<B>` join at `Inv<out C>`, `C` the
    // common supertype of `A` and `B`), and an intersection when several incomparable classifiers
    // remain (`A : Base(), I` and `B : Base(), J`, `J : I`, join at `Base & I`). The one
    // common-supertype relation owns that algebra for every lower-bound join; it also reads a type
    // parameter through its bounds and keeps a nullable bound's nullability. A missing or invalid
    // classifier declaration is `Ty::Error`, which propagates rather than becoming `Any`.
    common_supertype::common_super_types(
        source,
        &[inference_actual(current), inference_actual(actual)],
    )
}

/// Collapse a complete set of lower constraints in one operation. Keeping the original bounds is
/// significant: a common type synthesized from the first pair is not itself a source constraint
/// and must not make the answer depend on the order in which arguments were visited.
pub(crate) fn merge_inferred_lower_bounds_from_symbols(
    source: &dyn SymbolSource,
    bounds: &[Ty],
) -> Ty {
    let bounds = bounds
        .iter()
        .map(|bound| inference_actual(*bound))
        .collect::<Vec<_>>();
    // Evidence that still mentions an unfixed call variable (`R :> Box<T1>` from `::Box` before
    // `T1` is known) is not a proper constraint: like kotlinc, the variable is fixed from the
    // proper evidence alone and the rest is checked against that solution. Joining them would
    // erase the open variable to its bound (`Box<out Any?>`).
    let proper = bounds
        .iter()
        .copied()
        .filter(|bound| bound.is_ty_param() || !bound.mentions_open_ty_param(&|_| true))
        .collect::<Vec<_>>();
    let bounds = if proper.is_empty() { bounds } else { proper };
    let Some((&first, rest)) = bounds.split_first() else {
        return Ty::Error;
    };
    // A one-element constraint set is not a common-type problem. In particular, preserve a Java
    // flexible wrapper verbatim: normalizing `Map<K, V>!` through the structural solver would turn
    // it into ordinary `Map<K, V>?` and lose the mutable/read-only expectation bridge.
    if rest.is_empty() {
        return first;
    }
    let same_generic_classifier = bounds
        .iter()
        .copied()
        .map(Ty::non_null)
        .try_fold(None, |known, bound| {
            let TyKind::Obj(owner, arguments) = bound.kind() else {
                return Err(());
            };
            if arguments.is_empty() {
                return Err(());
            }
            match known {
                None => Ok(Some((owner, arguments.len()))),
                Some((known_owner, known_arity))
                    if known_owner == owner && known_arity == arguments.len() =>
                {
                    Ok(known)
                }
                _ => Err(()),
            }
        })
        .is_ok();
    if same_generic_classifier {
        return common_supertype::common_super_types(source, &bounds);
    }
    rest.iter().copied().fold(first, |known, actual| {
        merge_inferred_ty_from_symbols(Some(source), known, actual)
    })
}

pub(crate) fn unify_inferred_ty(sig: Ty, actual: Ty, binds: &mut GSigBinds) {
    unify_inferred_root(None, sig, actual, binds);
}

pub(crate) fn unify_inferred_ty_with_source(
    source: &dyn SymbolSource,
    sig: Ty,
    actual: Ty,
    binds: &mut GSigBinds,
) {
    unify_inferred_root(Some(source), sig, actual, binds);
}

/// Unify one complete receiver or value-parameter position. A root flexible variable has a
/// distinct nullable-argument rule; recursive structural positions keep ordinary flexible
/// constraint collection.
fn unify_inferred_root(
    source: Option<&dyn SymbolSource>,
    sig: Ty,
    actual: Ty,
    binds: &mut GSigBinds,
) {
    let (sig, actual) = flexible_variable_argument(sig, actual).unwrap_or((sig, actual));
    unify_inferred_ty_impl(source, sig, actual, binds);
}

pub(crate) fn infer_generic_bindings(
    generic_sig: &GenericSig,
    actuals: impl IntoIterator<Item = (usize, Ty)>,
) -> GSigBinds {
    let mut binds = GSigBinds::default();
    for (parameter, actual) in actuals {
        if let Some(&shape) = generic_sig.params.get(parameter) {
            unify_inferred_ty(shape, actual, &mut binds);
        }
    }
    binds
}

/// Infer a callable's type parameters from source arguments already mapped to declaration slots.
/// A plain argument at a vararg slot constrains the ARRAY ELEMENT; a spread/whole-array argument
/// constrains the array declaration itself. This is the only legal place to unwrap a vararg array —
/// structural type unification deliberately requires matching outer classifiers.
pub(crate) fn infer_generic_call_bindings(
    generic_sig: &GenericSig,
    actuals: impl IntoIterator<Item = (usize, Ty, bool)>,
    vararg_index: Option<usize>,
) -> GSigBinds {
    let mut binds = GSigBinds::default();
    for (parameter, actual, whole_array) in actuals {
        let Some(mut shape) = generic_sig.params.get(parameter).copied() else {
            continue;
        };
        if vararg_index == Some(parameter) && !whole_array {
            let Some(element) = shape.array_elem() else {
                continue;
            };
            shape = element;
        }
        unify_inferred_ty(shape, actual, &mut binds);
    }
    binds
}

pub(crate) fn infer_generic_call_bindings_from_symbols(
    source: &dyn SymbolSource,
    generic_sig: &GenericSig,
    actuals: impl IntoIterator<Item = (usize, Ty, bool)>,
    vararg_index: Option<usize>,
) -> GSigBinds {
    infer_generic_call_bindings_with_receiver_from_symbols(
        source,
        generic_sig,
        None,
        actuals,
        vararg_index,
    )
}

/// The same solve with an extension RECEIVER contributing to it.
///
/// The receiver belongs in the constraint set, not in a second pass over the result. Each value
/// argument contributes constraints according to the variance of its parameter position; an
/// extension receiver adds the requirement that the actual receiver be assignable to the formal
/// receiver's instantiation. Unifying the receiver after the arguments have already bound a formal
/// cannot express their combined evidence — it either overwrites an argument binding or is
/// discarded by it, depending on which ran last. Solving both together lets the ordinary constraint
/// solver apply the declared variance and bounds to all evidence at once.
pub(crate) fn infer_generic_call_bindings_with_receiver_from_symbols(
    source: &dyn SymbolSource,
    generic_sig: &GenericSig,
    actual_receiver: Option<Ty>,
    actuals: impl IntoIterator<Item = (usize, Ty, bool)>,
    vararg_index: Option<usize>,
) -> GSigBinds {
    let mut inferred = infer_generic_call_constraints_with_receiver_from_symbols(
        source,
        generic_sig,
        actual_receiver,
        actuals,
        vararg_index,
    );
    let formals = inferred.upper_only.iter().cloned().collect::<Vec<_>>();
    for formal in formals {
        let binding = inferred.denotable_upper_binding(source, &formal);
        let formal = crate::types::TyParamName::new(&formal);
        inferred.bindings.entry(formal).or_insert(binding);
        inferred.bindings.mark_open(formal);
    }
    inferred.bindings
}

/// Specialize a fully typed call against one semantic declaration signature.
///
/// Signature-graph evaluation reaches this operation after postponed arguments have acquired their
/// semantic types. It must use the same constraint solver and source hierarchy as ordinary overload
/// selection: comparing an argument directly with a `TyParam` only checks its erased inline bound,
/// loses the inferred substitution, and can reject a source subtype such as `Token : Marker`.
pub(crate) fn specialize_typed_call_signature(
    source: &dyn SymbolSource,
    signature: &GenericSig,
    arguments: &[Ty],
    type_arguments: &[Ty],
    expected: Option<Ty>,
) -> Option<(Vec<Ty>, Ty)> {
    if arguments.len() != signature.params.len() || type_arguments.len() > signature.formals.len() {
        return None;
    }

    let mut bindings = seeded_gsig_binds(signature, type_arguments);
    let inferred = infer_generic_call_bindings_from_symbols(
        source,
        signature,
        arguments
            .iter()
            .copied()
            .enumerate()
            .map(|(parameter, actual)| (parameter, actual, true)),
        None,
    );
    merge_call_argument_bindings(
        source,
        signature,
        type_arguments,
        &GSigBinds::default(),
        &mut bindings,
        inferred,
    );
    if let Some(expected) = expected {
        if let Some(inferred) = infer_generic_return_bindings_from_symbols(
            source,
            signature,
            expected,
            |actual, bound| resolution_subtype(source, actual, bound),
        ) {
            for (formal, actual) in inferred {
                bindings.entry(formal).or_insert(actual);
            }
        }
    }
    if !generic_bindings_satisfy_bounds(signature, &bindings, |actual, bound| {
        resolution_subtype(source, actual, bound)
    }) {
        return None;
    }

    let parameters = signature
        .params
        .iter()
        .map(|parameter| {
            super::instantiate_slot(
                source,
                Some(signature),
                *parameter,
                &bindings,
                super::TypePosition::In,
                super::UnboundSpecialization::Preserve,
            )
        })
        .collect::<Vec<_>>();
    if !parameters
        .iter()
        .zip(arguments)
        .all(|(parameter, actual)| resolution_subtype(source, *actual, *parameter))
    {
        return None;
    }
    Some((
        parameters,
        super::instantiate_slot(
            source,
            Some(signature),
            signature.ret,
            &bindings,
            super::TypePosition::Out,
            super::UnboundSpecialization::Preserve,
        ),
    ))
}

/// One call's `@OnlyInputTypes` evidence: the declaration signature, its receiver, each mapped
/// value argument, and the expected result. These occurrences travel together into the search that
/// keeps a solution only when every input admits it.
#[derive(Clone, Copy)]
pub(crate) struct OnlyInputCall<'a> {
    pub(crate) source: &'a dyn SymbolSource,
    pub(crate) signature: &'a GenericSig,
    pub(crate) receiver: Option<Ty>,
    pub(crate) arguments: &'a [(usize, CallArgKind, bool)],
    pub(crate) vararg_index: Option<usize>,
    pub(crate) expected_result: Option<Ty>,
}

/// Whether every input of the call is admitted by its formals read at `bindings`.
fn only_input_inputs_admit(call: OnlyInputCall<'_>, bindings: &GSigBinds) -> bool {
    let OnlyInputCall {
        source,
        signature,
        receiver,
        arguments,
        vararg_index,
        ..
    } = call;
    if let (Some(declared), Some(actual)) = (signature.receiver, receiver) {
        let declared = ty_subst_keep_unbound(declared, bindings);
        if !resolution_subtype(source, actual, declared) {
            return false;
        }
    }
    arguments.iter().all(|(parameter, argument, whole_array)| {
        let parameter = *parameter;
        let Some(mut declared) = signature.params.get(parameter).copied() else {
            return false;
        };
        if vararg_index == Some(parameter) && !*whole_array {
            declared = declared.array_read_elem().unwrap_or(declared);
        }
        let declared = ty_subst_keep_unbound(declared, bindings);
        let actual = argument.ty();
        // An integer literal is an input of a nullable solution too: `assertEquals(2001,
        // jobId)` with `jobId: Long?` solves `T := Long?`, and the literal becomes a `Long`.
        actual.mentions_error()
            || argument.adapts_integer_literal_to(declared.non_null())
            || argument.binds_unconstrained_result_to(source, declared)
            || resolution_subtype(source, actual, declared)
    })
}

/// Enforce Kotlin's `@OnlyInputTypes` inference policy for selected declaration formals.
///
/// Ordinary lower-bound solving may synthesize a common supertype which was never present in the
/// call (`Int` from the receiver plus `String?` from an argument becomes `Any?`). For an
/// `@OnlyInputTypes` formal that is forbidden: its solution must be a proper type extracted from one
/// individual input occurrence. We therefore enumerate the receiver, each mapped value argument,
/// and the expected result independently, then retain the first complete substitution which admits
/// every input. This is provider- and callable-name-neutral; metadata merely supplies the formal
/// names carrying the policy.
pub(crate) fn apply_only_input_type_bindings<F: crate::types::TyParamKey>(
    call: OnlyInputCall<'_>,
    only_input_formals: &[F],
    explicit_type_arguments: impl ExplicitTypeArgumentFixity,
    bindings: &mut GSigBinds,
) -> bool {
    let OnlyInputCall {
        source,
        signature,
        receiver: actual_receiver,
        arguments: actual_arguments,
        vararg_index,
        expected_result,
    } = call;
    if only_input_formals.is_empty() {
        return true;
    }

    // A bare null cannot provide a proper witness. Another input can still contribute its
    // nullable type, provided it has a readable non-null component.
    let proper_witness =
        |ty: Ty| !ty.mentions_error() && !ty.mentions_pending() && !null_only(ty) && ty != Ty::Null;
    let mut constrained = Vec::<(&str, Vec<Ty>)>::new();
    for formal in only_input_formals {
        let formal: &str = formal.borrow();
        let Some(formal_index) = signature
            .formals
            .iter()
            .position(|declared| declared.as_str() == formal)
        else {
            continue;
        };
        if explicit_type_arguments.fixes(formal_index) {
            continue;
        }

        let mut candidates = Vec::new();
        let mut readable_captures = Vec::new();
        let mut collect = |shape: Ty, actual: Ty, value_argument: bool| {
            let mut one_input = GSigBinds::default();
            unify_ty_from_symbols(source, shape, actual, &mut one_input);
            let Some(candidate) = one_input.get(formal).copied() else {
                return;
            };
            // A star argument witnesses the type it reads as: `Set<*>` beside a
            // `Collection<String>` receiver lets the element variable be `Any?`.
            let candidate = match candidate.kind() {
                TyKind::StarProjection(_) => candidate.contributed_to_out_projection(),
                _ => candidate,
            };
            if !proper_witness(candidate) {
                return;
            }
            if !candidates.contains(&candidate) {
                candidates.push(candidate);
            }
            // A whole captured value used as a value argument already has a readable upper
            // bound. Its receiver and nested arguments still carry the original capture.
            if value_argument
                && shape.non_null().ty_param_name() == Some(formal)
                && candidate.non_null().is_captured()
            {
                let readable = candidate.approximate_captures();
                if readable != candidate
                    && proper_witness(readable)
                    && !readable_captures.contains(&readable)
                {
                    readable_captures.push(readable);
                }
            }
        };
        if let (Some(shape), Some(actual)) = (signature.receiver, actual_receiver) {
            collect(shape, actual, false);
        }
        for (parameter, argument, whole_array) in actual_arguments {
            let parameter = *parameter;
            let Some(mut shape) = signature.params.get(parameter).copied() else {
                continue;
            };
            if vararg_index == Some(parameter) && !*whole_array {
                shape = shape.array_read_elem().unwrap_or(shape);
            }
            collect(shape, argument.ty(), true);
            // A result-only producer (`emptyList()`) has no input type of its own until the call
            // completes it: its input occurrence is the solution it is completed to.
            if let Some(&solved) = bindings.get(formal) {
                let completed = ty_subst_keep_unbound(
                    shape,
                    &GSigBinds::from_iter([(crate::types::TyParamName::new(formal), solved)]),
                );
                if argument.binds_unconstrained_result_to(source, completed) {
                    collect(shape, completed, false);
                }
            }
        }
        if let Some(expected) = expected_result {
            collect(signature.ret, expected, false);
        }
        for readable in readable_captures {
            if !candidates.contains(&readable) {
                candidates.push(readable);
            }
        }
        if candidates.is_empty() {
            return false;
        }
        constrained.push((formal, candidates));
    }

    fn choose(
        call: OnlyInputCall<'_>,
        constrained: &[(&str, Vec<Ty>)],
        index: usize,
        trial: &mut GSigBinds,
    ) -> bool {
        if index == constrained.len() {
            return only_input_inputs_admit(call, trial)
                && generic_bindings_satisfy_bounds(call.signature, trial, |actual, bound| {
                    resolution_subtype(call.source, actual, bound)
                });
        }
        let (formal, candidates) = &constrained[index];
        let previous = trial.remove(*formal);
        for &candidate in candidates {
            trial.insert(crate::types::TyParamName::new(formal), candidate);
            if choose(call, constrained, index + 1, trial) {
                return true;
            }
        }
        trial.remove(*formal);
        if let Some(previous) = previous {
            trial.insert(crate::types::TyParamName::new(formal), previous);
        }
        false
    }

    let mut trial = bindings.clone();
    if !choose(call, &constrained, 0, &mut trial) {
        return false;
    }
    *bindings = trial;
    true
}

/// The `@OnlyInputTypes` formal whose solution `bindings` leave outside every input of the call:
/// kotlinc's `TYPE_INFERENCE_ONLY_INPUT_TYPES_ERROR`. The call is otherwise applicable (its inputs
/// and bounds admit `bindings`); only the policy rejects it, so a call a mismatched argument
/// already rejects is not this error.
pub(crate) fn only_input_types_violation<F: crate::types::TyParamKey>(
    call: OnlyInputCall<'_>,
    only_input_formals: &[F],
    explicit_type_arguments: impl ExplicitTypeArgumentFixity,
    bindings: &GSigBinds,
) -> Option<crate::types::TyParamName> {
    if only_input_formals.is_empty()
        || !only_input_inputs_admit(call, bindings)
        || !generic_bindings_satisfy_bounds(call.signature, bindings, |actual, bound| {
            resolution_subtype(call.source, actual, bound)
        })
        || apply_only_input_type_bindings(
            call,
            only_input_formals,
            explicit_type_arguments,
            &mut bindings.clone(),
        )
    {
        return None;
    }
    // The violated formal is the first one whose own policy the call fails.
    only_input_formals.iter().find_map(|formal| {
        let index = call
            .signature
            .formals
            .iter()
            .position(|declared| declared.as_str() == formal.borrow())?;
        (!explicit_type_arguments.fixes(index)
            && !apply_only_input_type_bindings(
                call,
                std::slice::from_ref(formal),
                explicit_type_arguments,
                &mut bindings.clone(),
            ))
        .then(|| call.signature.formals[index])
    })
}

/// Complete a call's INFERRED bindings against `where`-clause subtype constraints, in place. When
/// a formal's bound names another formal (`C : R`) whose inferred binding is a BOTTOM
/// (`ifBlank { null }` binds `R := Nothing?`, `{ error(..) }` binds `R := Nothing`) while the
/// constraining side is not, the binding becomes their JOIN — the constraining binding, made
/// nullable when the bottom admitted null (`R = String?` / `R = String`), which is kotlinc's
/// inference. Runs on the caller's REAL bindings — the return type substitutes from them, so a
/// check-local completion would admit the candidate while leaving the bottom to poison the
/// signature. The leading `explicit` formals were WRITTEN at the call site and are never rewritten
/// (kotlinc rejects an explicit `<String, Nothing?>` against `C : R`, and so does the unchanged
/// bounds check).
pub(crate) fn complete_bottom_constraint_bindings(
    generic_sig: &GenericSig,
    bindings: &mut GSigBinds,
    explicit: impl ExplicitTypeArgumentFixity,
) {
    loop {
        let mut changed = false;
        for (formal, bounds) in generic_sig.formals.iter().zip(&generic_sig.formal_bounds) {
            let Some(actual) = bindings.get(formal.as_str()).copied() else {
                continue;
            };
            for bound in bounds {
                let (TyKind::TyParam(bound_formal, _) | TyKind::Var(bound_formal, _)) =
                    bound.non_null().kind()
                else {
                    continue;
                };
                let Some(position) = generic_sig
                    .formals
                    .iter()
                    .position(|candidate| candidate == bound_formal)
                else {
                    continue;
                };
                if explicit.fixes(position) {
                    continue;
                }
                let is_bottom = |ty: Ty| ty == Ty::Null || ty.non_null() == Ty::Nothing;
                match bindings.get(bound_formal.as_str()).copied() {
                    Some(bottom) if is_bottom(bottom) && !is_bottom(actual) => {
                        // `Null` (the raw literal type) and `Nothing?` both admitted null.
                        let joined = if bottom == Ty::Null || bottom.is_nullable() {
                            Ty::nullable(actual)
                        } else {
                            actual
                        };
                        if joined != bottom {
                            bindings.insert(crate::types::TyParamName::new(&bound_formal), joined);
                            changed = true;
                        }
                    }
                    _ => {}
                }
            }
        }
        if !changed {
            break;
        }
    }
}

/// Infer method type arguments from an expected result and validate their declared bounds.
/// Expected types are upper constraints on the produced value: when `T : Any` flows into `String?`,
/// `T = String` is the valid solution (`String` is assignable to `String?`), while binding the nullable
/// destination verbatim would incorrectly violate the non-null bound.
pub(crate) fn infer_generic_return_bindings(
    generic_sig: &GenericSig,
    expected: Ty,
    admits: impl FnMut(Ty, Ty) -> bool,
) -> Option<GSigBinds> {
    infer_generic_return_bindings_impl(None, generic_sig, expected.written_face(), admits)
}

/// `expected` with every star- or `out`-projected argument made unknown.
fn without_projected_arguments(expected: Ty) -> Ty {
    let projected = |argument: &Ty| {
        matches!(
            argument.kind(),
            TyKind::StarProjection(_) | TyKind::OutProjection(_)
        )
    };
    match expected.kind() {
        TyKind::Nullable(inner) => Ty::nullable(without_projected_arguments(inner)),
        TyKind::Obj(owner, arguments) if arguments.iter().any(projected) => {
            let unknown = arguments
                .iter()
                .map(|argument| {
                    if projected(argument) {
                        Ty::Error
                    } else {
                        *argument
                    }
                })
                .collect::<Vec<_>>();
            Ty::obj_args_name(owner, &unknown)
        }
        _ => expected,
    }
}

/// Whether a function-typed value parameter returns something mentioning `formal` and none takes
/// it as a parameter: its evidence arrives only once the lambda body is analyzed, and nothing in
/// the lambda needs it beforehand.
fn formal_is_lambda_result(signature: &GenericSig, formal: &str) -> bool {
    let formal = [crate::types::TyParamName::new(formal)];
    let functions = || {
        signature
            .params
            .iter()
            .filter_map(|ty| match ty.non_null().kind() {
                TyKind::Fun(function) => Some(function),
                _ => None,
            })
    };
    functions().any(|function| crate::types::ty_mentions_param(function.ret, &formal))
        && !functions().any(|function| {
            function
                .params
                .iter()
                .any(|ty| crate::types::ty_mentions_param(*ty, &formal))
        })
}

/// [`formal_is_lambda_result`] for a variable no value argument bounds before a lambda body is
/// analyzed: `pass(value: T, action: () -> T?)` takes `T` from `value` as well, so the
/// expectation's non-null half stays its solution there. Every function-typed parameter is lambda
/// evidence, whatever else mentions the variable: its result is a lower bound that arrives with the
/// body, beside the expectation's upper bound (`pick(first: () -> T, second: () -> T?)` is pinned
/// against kotlinc in the shared program).
fn formal_has_only_lambda_evidence(signature: &GenericSig, formal: &str) -> bool {
    let formals = [crate::types::TyParamName::new(formal)];
    formal_is_lambda_result(signature, formal)
        && !signature.params.iter().any(|ty| {
            !matches!(ty.non_null().kind(), TyKind::Fun(_))
                && crate::types::ty_mentions_param(*ty, &formals)
        })
}

/// `X?` expected as `A?` bounds `X` by `A?` from above (`X <: A?`), not `X = A`. Wherever the
/// declared result and the expectation meet at a nullable lambda-result variable, in the result
/// itself or in a type argument (`Pair<X?, Int>`), the variable keeps the expectation's null half
/// so a lambda that returns `A?` is its evidence instead of being rejected against `A`.
fn keep_expected_null_halves(
    signature: &GenericSig,
    declared: Ty,
    expected: Ty,
    bindings: &mut GSigBinds,
) {
    match (declared.kind(), expected.kind()) {
        (TyKind::Nullable(declared_inner), TyKind::Nullable(expected_inner)) => {
            if let TyKind::TyParam(name, _) | TyKind::Var(name, _) = declared_inner.kind() {
                if formal_has_only_lambda_evidence(signature, name.as_str())
                    && bindings.get(name.as_str()).copied() == Some(expected.non_null())
                {
                    bindings.insert(name, expected);
                }
            } else {
                keep_expected_null_halves(signature, declared_inner, expected_inner, bindings);
            }
        }
        (TyKind::Obj(declared_owner, declared_arguments), TyKind::Obj(owner, arguments))
            if declared_owner == owner =>
        {
            for (&declared, &expected) in declared_arguments.iter().zip(arguments) {
                keep_expected_null_halves(signature, declared, expected, bindings);
            }
        }
        (TyKind::OutProjection(declared), TyKind::OutProjection(expected))
        | (TyKind::InProjection(declared), TyKind::InProjection(expected)) => {
            keep_expected_null_halves(signature, declared, expected, bindings);
        }
        _ => {}
    }
}

fn infer_generic_return_bindings_impl(
    source: Option<&dyn SymbolSource>,
    generic_sig: &GenericSig,
    expected: Ty,
    mut admits: impl FnMut(Ty, Ty) -> bool,
) -> Option<GSigBinds> {
    let mut bindings = GSigBinds::default();
    unify_inferred_ty_with_policy(
        source,
        generic_sig.ret,
        expected,
        SameNameTypeParamPolicy::BindCallerTypeParam,
        &mut bindings,
    );
    // A star or `out` in the expected result bounds a variable from above only. A variable a
    // lambda returns (`() -> FC<T>` given `FC<*>`) is left to that evidence; any other variable
    // keeps the projection's bound as its solution.
    let mut known = GSigBinds::default();
    unify_inferred_ty_with_policy(
        source,
        generic_sig.ret,
        without_projected_arguments(expected),
        SameNameTypeParamPolicy::BindCallerTypeParam,
        &mut known,
    );
    bindings.retain(|formal, _| {
        known.contains_key(formal) || !formal_is_lambda_result(generic_sig, formal)
    });
    keep_expected_null_halves(generic_sig, generic_sig.ret, expected, &mut bindings);
    if bindings.is_empty() {
        return None;
    }
    for (formal, bounds) in generic_sig.formals.iter().zip(&generic_sig.formal_bounds) {
        let Some(actual) = bindings.get(formal.as_str()).copied() else {
            continue;
        };
        if !actual.is_nullable() || bounds.is_empty() {
            continue;
        }
        let narrowed = actual.non_null();
        let actual_satisfies = bounds
            .iter()
            .all(|bound| admits(actual, ty_subst(*bound, &bindings)));
        // A self-referential bound reads the candidate it checks: `T : Comparable<T>` narrowed
        // from `String?` to `String` asks for `Comparable<String>`, not `Comparable<String?>`.
        let mut narrowed_bindings = bindings.clone();
        narrowed_bindings.insert(crate::types::TyParamName::new(formal), narrowed);
        let narrowed_satisfies = bounds
            .iter()
            .all(|bound| admits(narrowed, ty_subst(*bound, &narrowed_bindings)));
        if !actual_satisfies && narrowed_satisfies {
            bindings = narrowed_bindings;
        }
    }
    // An expected result is an upper constraint on a produced value. If a return-only variable's
    // declared bound is already a subtype of that expectation, their conceptual intersection is
    // exactly the bound (`<T : I2> make(): T` used where `I` is expected, with `I2 : I`, produces
    // `I2`). Keeping the broader expected type as an equality both violates T's bound and discards
    // the precise flow type needed by the consumer. Incomparable reference constituents remain on
    // the non-denotable intersection path below.
    for (formal, bounds) in generic_sig.formals.iter().zip(&generic_sig.formal_bounds) {
        let Some(mut actual) = bindings.get(formal.as_str()).copied() else {
            continue;
        };
        let formal_slice = std::slice::from_ref(formal);
        if !crate::types::ty_mentions_param(generic_sig.ret, formal_slice)
            || generic_sig
                .receiver
                .is_some_and(|receiver| crate::types::ty_mentions_param(receiver, formal_slice))
            || generic_sig
                .params
                .iter()
                .any(|parameter| crate::types::ty_mentions_param(*parameter, formal_slice))
        {
            continue;
        }
        for bound in bounds {
            let bound = ty_subst_keep_unbound(*bound, &bindings);
            if admits(bound, actual) {
                actual = bound;
            }
        }
        bindings.insert(crate::types::TyParamName::new(formal), actual);
    }
    if generic_bindings_satisfy_bounds(generic_sig, &bindings, |actual, bound| {
        admits(actual, bound)
    }) {
        return Some(bindings);
    }

    // An expected result may constrain a declaration-owned variable to an intersection with its
    // upper bound: `<T : FinalClass> make(): T?` used as `SomeInterface?` has the conceptual result
    // `(FinalClass & SomeInterface)?`. Kotlin admits the call (and reports an empty-intersection
    // warning when the constituents provably cannot meet). `Ty` intentionally carries denotable
    // use-site types, so retain the expected constituent as the checked result projection. This is
    // valid only for a RETURN-ONLY formal: a receiver or value argument would be concrete input
    // evidence and its declared bounds remain mandatory applicability constraints.
    let mut has_intersection = false;
    for (formal, bounds) in generic_sig.formals.iter().zip(&generic_sig.formal_bounds) {
        let Some(mut actual) = bindings.get(formal.as_str()).copied() else {
            continue;
        };
        let formal_slice = std::slice::from_ref(formal);
        if !crate::types::ty_mentions_param(generic_sig.ret, formal_slice)
            || generic_sig
                .receiver
                .is_some_and(|receiver| crate::types::ty_mentions_param(receiver, formal_slice))
            || generic_sig
                .params
                .iter()
                .any(|parameter| crate::types::ty_mentions_param(*parameter, formal_slice))
        {
            return None;
        }
        if actual.is_nullable() && bounds.iter().all(|bound| !bound.admits_null()) {
            actual = actual.non_null();
            bindings.insert(crate::types::TyParamName::new(formal), actual);
        }
        if !actual.is_reference() {
            return None;
        }
        for bound in bounds {
            // A self-referential bound is an incorporated constraint on the inferred result, not
            // an independent upper constituent. Kotlin rejects `Unrelated` for
            // `<T : Comparable<T>> make(): T?` instead of approximating it to the hypothetical
            // intersection `Unrelated & Comparable<Unrelated>`. Non-recursive upper bounds retain
            // the ordinary expected-result intersection behavior below.
            if crate::types::ty_mentions_param(*bound, formal_slice) {
                return None;
            }
            let bound = ty_subst(*bound, &bindings);
            if !bound.is_reference() {
                return None;
            }
            has_intersection |= !admits(actual, bound);
        }
    }
    has_intersection.then_some(bindings)
}

/// Infer a generic result against an expected supertype. Generic return inference normally compares
/// equal constructors directly; a nested call also needs the ordinary applied-supertype relation
/// (`MutableSet<T>` used where `MutableCollection<in R>` is expected). Providers publish only direct
/// templates, so core performs the same structural hierarchy walk used by assignability.
pub(crate) fn infer_generic_return_bindings_from_symbols(
    source: &dyn SymbolSource,
    generic_sig: &GenericSig,
    expected: Ty,
    admits: impl FnMut(Ty, Ty) -> bool,
) -> Option<GSigBinds> {
    // A value fits a capture exactly when it fits the capture's lower bound, so that bound is what
    // the expectation asks of the produced value.
    let expected = expected.written_face();
    // A Java collection expectation is mutability-flexible (`(Mutable)Map<K!, V!>!`): a declared
    // read-only result (`emptyMap(): Map<K, V>`) relates through the read-only face.
    let (declared, expected) = matched_result_shapes(source, generic_sig.ret, expected)?;
    if declared == generic_sig.ret {
        return infer_generic_return_bindings_impl(Some(source), generic_sig, expected, admits);
    }
    let mut projected = generic_sig.clone();
    projected.ret = declared;
    infer_generic_return_bindings_impl(Some(source), &projected, expected, admits)
}

/// Bindings for a nested producer whose result cannot reach `lower`, the type an outer call
/// variable already has from another argument's lower-bound evidence.
///
/// Kotlin keeps both as lower bounds of the outer variable and fixes it to their common supertype
/// (`eq(mutable, emptyList())` gives `List<String>`), so the producer is typed against `lower`'s
/// supertype of its own result classifier: `MutableList<String>` is read as `List<String>`.
pub(crate) fn infer_generic_return_bindings_from_lower_face(
    source: &dyn SymbolSource,
    generic_sig: &GenericSig,
    lower: Ty,
    admits: impl FnMut(Ty, Ty) -> bool,
) -> Option<GSigBinds> {
    let TyKind::Obj(owner, _) = generic_sig.ret.non_null().kind() else {
        return None;
    };
    let face = supertype_with_classifier(source, lower.non_null(), owner)?;
    let face = if lower.is_nullable() {
        Ty::nullable(face)
    } else {
        face
    };
    infer_generic_return_bindings_from_symbols(source, generic_sig, face, admits)
}

/// The denotable face of a platform lower bound that `actual` inhabits.
///
/// A Java collection parameter is published as its mutable lower bound (`List<T>` becomes
/// `MutableList<T>!`). A Kotlin `List` does not reach `MutableList`, but it does reach the
/// provider's read-only upper face, and that is the face whose type arguments constrain the
/// call. A value that already reaches the mutable face — a `MutableList`, or an `ArrayList` —
/// keeps it. A non-collection platform type has no distinct upper face and is unchanged. A
/// Kotlin `MutableList` parameter is not platform-wrapped, so it never reaches this function.
pub(super) fn choose_platform_lower_face(source: &dyn SymbolSource, lower: Ty, actual: Ty) -> Ty {
    let TyKind::Obj(owner, _) = lower.kind() else {
        return lower;
    };
    let actual = actual.projection_inner().unwrap_or(actual).non_null();
    if supertype_with_classifier(source, actual, owner).is_some() {
        return lower;
    }
    let upper = crate::assignable::TypeOracle::platform_flexible_upper_bound(
        &crate::symbol_resolver::SourceOracle(source),
        lower,
    );
    let TyKind::Obj(upper_owner, _) = upper.kind() else {
        return lower;
    };
    if upper_owner != owner && supertype_with_classifier(source, actual, upper_owner).is_some() {
        upper
    } else {
        lower
    }
}

/// `shape` with a platform collection lower bound replaced by the face `actual` reaches.
///
/// The platform marker stays: nullability is a separate constraint from which collection face
/// contributes type arguments. Constructor inference then unifies without a hierarchy walk, so
/// an expected `ArrayList<CharSequence>` can still widen an argument-inferred `String`.
fn platform_argument_shape(source: &dyn SymbolSource, shape: Ty, actual: Ty) -> Ty {
    match shape.kind() {
        TyKind::PlatformNullable(inner) => {
            Ty::platform_nullable(choose_platform_lower_face(source, inner, actual))
        }
        TyKind::MutabilityFlexible(inner) => {
            Ty::mutability_flexible(choose_platform_lower_face(source, inner, actual))
        }
        _ => shape,
    }
}

/// The provider-declared upper face, preserving the type's original nullability and flexibility.
fn platform_flexible_upper_bound(source: Option<&dyn SymbolSource>, ty: Ty) -> Option<Ty> {
    let (lower, wrap): (Ty, fn(Ty) -> Ty) = match ty.kind() {
        TyKind::Nullable(inner) => {
            return platform_flexible_upper_bound(source, inner).map(Ty::nullable);
        }
        TyKind::PlatformNullable(lower) => (lower, Ty::platform_nullable),
        TyKind::MutabilityFlexible(lower) => (lower, Ty::mutability_flexible),
        _ => return None,
    };
    let upper = crate::assignable::TypeOracle::platform_flexible_upper_bound(
        &crate::symbol_resolver::SourceOracle(source?),
        lower,
    );
    (upper != lower).then(|| wrap(upper))
}

/// Pair the declared result with the face of the expectation it reaches. Binding and occurrence
/// classification use the same pair so a real constraint from a Java collection's read-only
/// face does not disappear when the selected call commits its result.
fn matched_result_shapes(
    source: &dyn SymbolSource,
    declared: Ty,
    expected: Ty,
) -> Option<(Ty, Ty)> {
    if let Some(declared) = return_shape_at_expected_owner(source, declared, expected) {
        return Some((declared, expected));
    }
    let upper = platform_flexible_upper_bound(Some(source), expected)?;
    Some((
        return_shape_at_expected_owner(source, declared, upper)?,
        upper,
    ))
}

/// The declared return restated at the expected type's own constructor. `MutableReply<T>` used where
/// `Reply<Any>` is expected relates through the applied supertype `Reply<T>`; equal constructors are
/// already comparable, and an unrelated constructor has no relation to report.
fn return_shape_at_expected_owner(
    source: &dyn SymbolSource,
    declared: Ty,
    expected: Ty,
) -> Option<Ty> {
    match (declared.non_null().kind(), expected.non_null().kind()) {
        (TyKind::Obj(declared_owner, _), TyKind::Obj(expected_owner, _))
            if declared_owner != expected_owner =>
        {
            receiver_hierarchy(source, declared.non_null())
                .into_iter()
                .map(|(ty, _)| ty)
                .find(|ty| {
                    ty.obj_internal()
                        .is_some_and(|owner| owner == expected_owner)
                })
        }
        // A functional interface produced where its function type is expected (a signature-stage
        // expectation for a SAM parameter) relates through its single abstract method's shape:
        // `Comparator<T>` against `(J, J) -> Int` binds `T`.
        (TyKind::Obj(..), TyKind::Fun(_)) => Some(
            super::sam::semantic_sam_signature(source, declared.non_null())
                .map_or(declared, |signature| signature.function_shape()),
        ),
        _ => Some(declared),
    }
}

/// Whether the declared result `declared` is, or is a subtype of, the classifier `expected` names.
/// A result or expectation that is not a plain classifier (a type variable, a function type) is
/// not decided here and reaches.
pub(crate) fn result_classifier_reaches(
    source: &dyn SymbolSource,
    declared: Ty,
    expected: Ty,
) -> bool {
    return_shape_at_expected_owner(source, declared, expected).is_some()
}

/// What a call's expected result asks of its formals: the bindings the expected type spells for
/// them, and that type.
pub(crate) struct ExpectedResult<'a> {
    bindings: &'a GSigBinds,
    ty: Ty,
}

impl<'a> ExpectedResult<'a> {
    pub(crate) fn new(bindings: &'a GSigBinds, ty: Ty) -> Self {
        Self { bindings, ty }
    }
}

/// Widen argument-derived bindings that an expected result fixes invariantly. Value arguments only
/// contribute lower bounds — `reply("s")` infers `T = String` — but an invariant occurrence of the
/// formal in the declared return admits exactly one solution, so `Reply<Any>` in return position
/// forces `T = Any` the way kotlinc's constraint solver does. Covariant occurrences keep the narrower
/// argument solution (`listOf("x")` stays `List<String>` where `List<Any>` is expected), a projected
/// expectation (`Reply<out Any>`) is a bound rather than an equality, and a widening the argument
/// itself cannot satisfy, that the applied receiver no longer fits, or that breaks a declared bound
/// is left alone so the call is still reported against its real type.
pub(crate) fn widen_invariant_expected_bindings(
    source: &dyn SymbolSource,
    signature: &GenericSig,
    explicit_type_arguments: impl ExplicitTypeArgumentFixity,
    receiver_bindings: &GSigBinds,
    bindings: &mut GSigBinds,
    expected: ExpectedResult<'_>,
    mut admits: impl FnMut(Ty, Ty) -> bool,
) {
    let Some((declared, shape)) = matched_result_shapes(source, signature.ret, expected.ty) else {
        return;
    };
    // Declaration order, not map order: a widening is accepted against the bindings the earlier
    // formals already settled, so the outcome must not depend on iteration order.
    for (index, formal) in signature.formals.iter().enumerate() {
        if explicit_type_arguments.fixes(index) {
            continue;
        }
        let Some((&expected_argument, &inferred)) = expected
            .bindings
            .get(formal.as_str())
            .zip(bindings.get(formal.as_str()))
        else {
            continue;
        };
        if !formal_has_unprojected_expected_occurrence(declared, shape, formal) {
            continue;
        }
        if inferred == expected_argument
            || formal_variance_in_type(source, declared, formal)
                != Some(crate::types::TypeVariance::Invariant)
            || !admits(inferred, expected_argument)
        {
            continue;
        }
        let formal_name = crate::types::TyParamName::new(formal);
        if receiver_bindings.contains_key(formal.as_str())
            && !applied_receiver_fits(
                source,
                signature,
                receiver_bindings,
                formal_name,
                expected_argument,
            )
        {
            continue;
        }
        let mut trial = bindings.clone();
        trial.insert(crate::types::TyParamName::new(formal), expected_argument);
        if generic_bindings_satisfy_bounds(signature, &trial, &mut admits) {
            *bindings = trial;
        }
    }
}

/// Symbolic constraints contributed by an expected return type. `constrained_formals` also contains
/// formals whose occurrences disagreed, so ordinary inference cannot replace a real conflict with a
/// last-write-wins binding.
pub(crate) struct SymbolicReturnConstraints {
    pub bindings: GSigBinds,
    pub constrained_formals: crate::fx_hash::HashSet<String>,
    pub conflicting_formals: crate::fx_hash::HashSet<String>,
}

/// Relate callee-owned return variables to caller-owned symbolic expected types. The two scopes are
/// deliberately independent: `<T> build(): List<T>` used from `<U> outer(): List<U>` constrains the
/// callee's `T` to the caller's `U`; equal source spelling is neither required nor treated as identity.
/// Only matching type constructors are traversed, and repeated occurrences in invariant positions
/// must agree exactly. An occurrence in an `in` or `out` position relates the variable to the
/// expected type by a bound, not an equation, so two different expected types there are not a
/// conflict (`Fn<T, T>` as `Fn<in R, out Any?>`: `R <: T <: Any?`); the variable is then left to
/// ordinary inference, which solves it from those bounds.
pub(crate) fn infer_generic_symbolic_return_constraints(
    source: &dyn SymbolSource,
    declared: Ty,
    expected: Ty,
    formals: &[crate::types::TyParamName],
) -> SymbolicReturnConstraints {
    fn symbolic_parameter(ty: Ty) -> bool {
        match ty.kind() {
            TyKind::TyParam(..) | TyKind::Var(..) => true,
            TyKind::Nullable(inner)
            | TyKind::PlatformNullable(inner)
            | TyKind::MutabilityFlexible(inner) => symbolic_parameter(inner),
            _ => false,
        }
    }

    /// A use-site `in`/`out` on an expected argument is the enclosing parameter's variance, not a
    /// second type for the variable that fills it. `Box<T, *, List<T>>` against
    /// `Box<in String, *, List<String>>` is one equation `T = String`. A star is not that inner
    /// type and stays a distinct candidate.
    fn expected_argument(ty: Ty) -> Ty {
        match ty.kind() {
            TyKind::InProjection(inner) | TyKind::OutProjection(inner) => inner,
            _ => ty,
        }
    }

    /// What the occurrences of one formal so far say about it.
    #[derive(Default)]
    struct Occurrences {
        /// The one type every invariant occurrence agrees on, `None` once two disagree.
        equation: Option<(Option<Ty>, bool)>,
        /// The same for occurrences under an `in` or `out` position.
        bound: Option<(Option<Ty>, bool)>,
    }

    fn record(slot: &mut Option<(Option<Ty>, bool)>, expected_ty: Ty, symbolic: bool) {
        match slot {
            None => *slot = Some((Some(expected_ty), symbolic)),
            Some((current, all_symbolic)) => {
                *all_symbolic &= symbolic;
                if current.is_some_and(|current| current != expected_ty) {
                    *current = None;
                }
            }
        }
    }

    fn collect(
        source: &dyn SymbolSource,
        declared: Ty,
        expected: Ty,
        variant: bool,
        formals: &[crate::types::TyParamName],
        candidates: &mut crate::fx_hash::HashMap<String, Occurrences>,
        constrained_formals: &mut crate::fx_hash::HashSet<String>,
    ) {
        match (declared.kind(), expected.kind()) {
            (TyKind::TyParam(declared, _) | TyKind::Var(declared, _), _)
                if formals.iter().any(|formal| formal.as_str() == declared) =>
            {
                let expected_ty = expected_argument(expected);
                let symbolic = symbolic_parameter(expected_ty);
                if symbolic {
                    constrained_formals.insert(declared.to_string());
                }
                let occurrences = candidates.entry(declared.to_string()).or_default();
                let slot = if variant {
                    &mut occurrences.bound
                } else {
                    &mut occurrences.equation
                };
                record(slot, expected_ty, symbolic);
            }
            (
                TyKind::Obj(declared_name, declared_args),
                TyKind::Obj(expected_name, expected_args),
            ) if declared_name == expected_name && declared_args.len() == expected_args.len() => {
                let variances = source
                    .classifier(declared_name)
                    .map(|classifier| classifier.type_param_variances.clone())
                    .unwrap_or_default();
                for (index, (&declared, &expected)) in
                    declared_args.iter().zip(expected_args.iter()).enumerate()
                {
                    let invariant = variances
                        .get(index)
                        .is_none_or(|variance| *variance == crate::types::TypeVariance::Invariant);
                    collect(
                        source,
                        declared,
                        expected,
                        variant || !invariant,
                        formals,
                        candidates,
                        constrained_formals,
                    );
                }
            }
            (TyKind::Fun(declared), TyKind::Fun(expected))
                if declared.params.len() == expected.params.len()
                    && declared.context_count == expected.context_count
                    && declared.has_receiver == expected.has_receiver
                    && declared.suspend == expected.suspend =>
            {
                for (&declared, &expected) in declared.params.iter().zip(expected.params.iter()) {
                    collect(
                        source,
                        declared,
                        expected,
                        true,
                        formals,
                        candidates,
                        constrained_formals,
                    );
                }
                collect(
                    source,
                    declared.ret,
                    expected.ret,
                    true,
                    formals,
                    candidates,
                    constrained_formals,
                );
            }
            (TyKind::Nullable(declared), TyKind::Nullable(expected))
            | (TyKind::PlatformNullable(declared), TyKind::PlatformNullable(expected))
            | (TyKind::MutabilityFlexible(declared), TyKind::MutabilityFlexible(expected))
            | (TyKind::InProjection(declared), TyKind::InProjection(expected))
            | (TyKind::OutProjection(declared), TyKind::OutProjection(expected)) => {
                collect(
                    source,
                    declared,
                    expected,
                    variant,
                    formals,
                    candidates,
                    constrained_formals,
                );
            }
            (TyKind::StarProjection(_), TyKind::StarProjection(_)) => {}
            _ => {}
        }
    }

    let mut candidates = crate::fx_hash::HashMap::default();
    let mut constrained_formals = crate::fx_hash::HashSet::default();
    collect(
        source,
        declared,
        expected,
        false,
        formals,
        &mut candidates,
        &mut constrained_formals,
    );
    let mut bindings = GSigBinds::default();
    let mut conflicting_formals = crate::fx_hash::HashSet::default();
    for (formal, occurrences) in candidates {
        match (occurrences.equation, occurrences.bound) {
            // An equation decides the variable; a bound beside it is checked by ordinary
            // applicability, not by agreement.
            (Some((actual, all_symbolic)), _) => {
                if let Some(actual) = actual.filter(|_| all_symbolic) {
                    bindings.insert(crate::types::TyParamName::new(&formal), actual);
                } else if actual.is_none() {
                    conflicting_formals.insert(formal);
                }
            }
            (None, Some((Some(actual), true))) => {
                bindings.insert(crate::types::TyParamName::new(&formal), actual);
            }
            // Bounds that name different types constrain the variable from both sides. They are
            // not a conflict and not a binding: ordinary inference solves the variable from them.
            (None, Some((None, _))) => {
                constrained_formals.remove(&formal);
            }
            (None, _) => {}
        }
    }
    SymbolicReturnConstraints {
        bindings,
        constrained_formals,
        conflicting_formals,
    }
}

/// A JVM method signature may reference owner type parameters without declaring them. Recover those
/// bindings from the provider's receiver-specialized return; method-owned formals still bind from args.
pub(super) fn seed_undeclared_return_bindings(
    sig: Ty,
    actual: Ty,
    declared_formals: &[crate::types::TyParamName],
    binds: &mut GSigBinds,
) {
    match sig.kind() {
        TyKind::TyParam(n, _) | TyKind::Var(n, _)
            if !declared_formals.contains(&n) && actual != Ty::Error =>
        {
            binds.entry(n).or_insert(actual);
        }
        TyKind::Fun(fsig) => {
            if let TyKind::Fun(afsig) = actual.kind() {
                for (s, a) in fsig.params.iter().zip(afsig.params.iter()) {
                    seed_undeclared_return_bindings(*s, *a, declared_formals, binds);
                }
                seed_undeclared_return_bindings(fsig.ret, afsig.ret, declared_formals, binds);
            }
        }
        TyKind::Nullable(inner) => {
            if let TyKind::Nullable(actual_inner) = actual.kind() {
                seed_undeclared_return_bindings(inner, actual_inner, declared_formals, binds);
            } else {
                seed_undeclared_return_bindings(inner, actual, declared_formals, binds);
            }
        }
        // A Java member returns a flexible type (`V!`): the variable sits under the platform
        // wrapper exactly as a Kotlin `V?` sits under `Nullable`. Leaving it unseeded let the
        // unbound-formal specialization erase a caller's still-symbolic `V` to its `Any?` bound, so
        // `map[key]` on a Java `HashMap<K, V>` typed as `Any!` instead of `V!`.
        TyKind::PlatformNullable(inner) => {
            if let TyKind::PlatformNullable(actual_inner) = actual.kind() {
                seed_undeclared_return_bindings(inner, actual_inner, declared_formals, binds);
            } else {
                seed_undeclared_return_bindings(inner, actual, declared_formals, binds);
            }
        }
        TyKind::MutabilityFlexible(inner) => {
            seed_undeclared_return_bindings(inner, actual.non_null(), declared_formals, binds);
        }
        TyKind::Obj(_, args) => {
            if let TyKind::Obj(_, actual_args) = actual.kind() {
                for (s, a) in args.iter().zip(actual_args.iter()) {
                    seed_undeclared_return_bindings(*s, *a, declared_formals, binds);
                }
            }
        }
        _ => {}
    }
}

pub(super) fn merge_specialized_return(provider: Ty, inferred: Ty) -> Ty {
    if provider == Ty::Error {
        return inferred;
    }
    // A provider return can still contain the declaration's unbound formal while call inference has
    // already specialized the same position. The inferred concrete type is authoritative here:
    // merging `List<R>` with `List<Int>` must produce `List<Int>`, not restore `R` and discard the
    // callable argument's return constraint.
    if provider.non_null().is_ty_param() && !inferred.mentions_ty_param() {
        return inferred;
    }
    if inferred == Ty::Error || (inferred.is_erased_top() && !inferred.non_null().is_ty_param()) {
        return provider;
    }
    if provider.is_erased_top() {
        return inferred;
    }
    match (provider.kind(), inferred.kind()) {
        (TyKind::PlatformNullable(provider), TyKind::PlatformNullable(inferred)) => {
            Ty::platform_nullable(merge_specialized_return(provider, inferred))
        }
        (TyKind::PlatformNullable(provider), _) => {
            Ty::platform_nullable(merge_specialized_return(provider, inferred.non_null()))
        }
        (_, TyKind::PlatformNullable(inferred)) => {
            Ty::platform_nullable(merge_specialized_return(provider.non_null(), inferred))
        }
        (TyKind::MutabilityFlexible(provider), _) => {
            Ty::mutability_flexible(merge_specialized_return(provider, inferred.non_null()))
        }
        (_, TyKind::MutabilityFlexible(inferred)) => {
            Ty::mutability_flexible(merge_specialized_return(provider.non_null(), inferred))
        }
        (TyKind::Nullable(provider), TyKind::Nullable(inferred)) => {
            Ty::nullable(merge_specialized_return(provider, inferred))
        }
        (TyKind::Nullable(provider), _) => {
            Ty::nullable(merge_specialized_return(provider, inferred))
        }
        (_, TyKind::Nullable(inferred)) => {
            Ty::nullable(merge_specialized_return(provider, inferred))
        }
        (TyKind::InProjection(provider), TyKind::InProjection(inferred)) => {
            Ty::in_projection(merge_specialized_return(provider, inferred))
        }
        (TyKind::OutProjection(provider), TyKind::OutProjection(inferred)) => {
            Ty::out_projection(merge_specialized_return(provider, inferred))
        }
        (TyKind::StarProjection(provider), TyKind::StarProjection(inferred)) => {
            Ty::star_projection(merge_specialized_return(provider, inferred))
        }
        (TyKind::Obj(provider_name, provider_args), TyKind::Obj(inferred_name, inferred_args))
            if provider_name == inferred_name =>
        {
            if provider_args.is_empty() {
                return Ty::obj_args_name(provider_name, inferred_args.as_slice());
            }
            if inferred_args.is_empty() || provider_args.len() != inferred_args.len() {
                return Ty::obj_args_name(provider_name, provider_args.as_slice());
            }
            let args = provider_args
                .iter()
                .zip(inferred_args)
                .map(|(&provider, &inferred)| merge_specialized_return(provider, inferred))
                .collect::<Vec<_>>();
            Ty::obj_args_name(provider_name, &args)
        }
        // The declaration's formal specialized to a caller variable (`A := X` for `X : Number?`)
        // names that variable; restoring the declaration formal would leak it out of the call.
        (TyKind::TyParam(..), TyKind::TyParam(..)) | (TyKind::Var(..), TyKind::Var(..)) => inferred,
        _ => provider,
    }
}

#[cfg(test)]
mod tests;
