//! Solving and checking a generic signature's DECLARATION BOUND relations.
//!
//! Call-site evidence (arguments, receiver, expected result) is the ordinary inference problem and
//! lives in the parent module. This module owns the separate relation a declaration states about
//! its own formals — `<T : Base<T>>`, `<R, T : R>`, `<T : X, X : Comparable<UInt>>` — which both
//! completes formals no argument reached and rejects bindings the declaration forbids.

use super::{
    formal_variance_in_type, matched_result_shapes, merge_inferred_lower_bounds_from_symbols,
    merge_inferred_ty, ty_subst, ty_subst_keep_unbound, unify_ty_from_symbols,
    ExplicitTypeArgumentFixity, GSigBinds, GenericSig, SourceOracle, SymbolSource,
};
use crate::symbol_resolver::CallArgKind;
use crate::types::{Ty, TyKind};

/// The type an unsolved `formal` stands for before its call-site evidence arrives: its declared
/// `bound` under `bindings`. A recursive bound (`R : Comparable<R>`) names the formal itself; that
/// occurrence is approximated to a star projection (`Comparable<*>`), as kotlinc approximates a
/// variable's self-referential bound, so the stand-in never contains the formal it replaces.
pub(crate) fn unsolved_formal_bound(bound: Ty, formal: &str, bindings: &GSigBinds) -> Ty {
    let mut own = bindings.clone();
    own.insert(
        crate::types::TyParamName::new(formal),
        Ty::star_projection(Ty::nullable(Ty::obj("kotlin/Any"))),
    );
    ty_subst(bound, &own)
}

/// Materialize a type argument that no input can constrain and whose bound another inferred formal
/// has made concrete. In `<T : KFunction<E>, E : Any> f(A<E>)` the argument fixes `E`, and in
/// `<V, V1 : V> Map<String, V>.getValue(..): V1` the receiver fixes `V`; `T` and `V1` occur in no
/// input, so their solution is the now-concrete bound. This is different from an unconstrained
/// `<T : Any> f(): T`: a static bound alone is not call-site evidence and remains unbound.
pub(crate) fn complete_dependency_instantiated_bound_bindings(
    generic_sig: &GenericSig,
    bindings: &mut GSigBinds,
    explicit: impl ExplicitTypeArgumentFixity,
) {
    loop {
        let mut additions = Vec::new();
        for (index, (formal, bounds)) in generic_sig
            .formals
            .iter()
            .zip(&generic_sig.formal_bounds)
            .enumerate()
        {
            if explicit.fixes(index) || bindings.contains_key(formal.as_str()) {
                continue;
            }
            let constrained_by_input = generic_sig.receiver.is_some_and(|receiver| {
                crate::types::ty_mentions_param(receiver, std::slice::from_ref(formal))
            }) || generic_sig.params.iter().any(|parameter| {
                crate::types::ty_mentions_param(*parameter, std::slice::from_ref(formal))
            });
            if constrained_by_input {
                continue;
            }
            let [bound] = bounds.as_slice() else {
                continue;
            };
            let depends_on_inferred_formal = generic_sig.formals.iter().any(|dependency| {
                dependency != formal
                    && bindings.contains_key(dependency.as_str())
                    && crate::types::ty_mentions_param(*bound, std::slice::from_ref(dependency))
            });
            if !depends_on_inferred_formal {
                continue;
            }
            let solution = ty_subst_keep_unbound(*bound, bindings).projection_read_ty();
            if solution != Ty::Error
                && !solution.mentions_pending()
                && !solution.mentions_ty_param()
            {
                additions.push((crate::types::TyParamName::from(formal), solution));
            }
        }
        if additions.is_empty() {
            break;
        }
        bindings.extend(additions);
    }
}

/// Complete a method type parameter whose only call-site information is the readable upper bound
/// of a star-captured receiver parameter.
///
/// `Entity<*>.value<T : S>(): T` is not the same as an unconstrained `value<T>(): T`: selecting the
/// member has already supplied the capture for the owner's `S`. Kotlin reads that capture through
/// its upper bound and approximates the recursive, non-denotable part back to a star before the
/// result enters a join or checked FIR. A source star retains that identity while carrying its
/// readable bound, so recursively approximating `S` produces a denotable `Entity<*>` rather than
/// inventing an explicit `out Any?` projection.
///
/// This deliberately applies only to a return-only method formal with one direct owner-formal bound.
/// Ordinary `<T : Any> value(): T`, input-constrained formals, and multi-bound intersections remain
/// unbound until the normal constraint system supplies evidence.
pub(crate) fn complete_return_only_captured_receiver_bindings(
    generic_sig: &GenericSig,
    receiver_bindings: &GSigBinds,
    bindings: &mut GSigBinds,
    explicit: impl ExplicitTypeArgumentFixity,
) {
    for (index, (formal, bounds)) in generic_sig
        .formals
        .iter()
        .zip(&generic_sig.formal_bounds)
        .enumerate()
    {
        // A formal bounded by a capture takes it even where the expected result bound the formal
        // first: the capture is not denotable, so the expectation can only relate to it.
        let bounded_by_capture = bounds.iter().any(|bound| bound.non_null().is_captured());
        if explicit.fixes(index)
            || (bindings.contains_key(formal.as_str()) && !bounded_by_capture)
            || !crate::types::ty_mentions_param(generic_sig.ret, std::slice::from_ref(formal))
            || generic_sig.params.iter().any(|parameter| {
                crate::types::ty_mentions_param(*parameter, std::slice::from_ref(formal))
            })
        {
            continue;
        }
        let [bound] = bounds.as_slice() else {
            continue;
        };
        let star = Ty::star_projection(Ty::nullable(Ty::obj("kotlin/Any")));
        let mut recursive_approximation = GSigBinds::default();
        for (receiver_formal, captured) in receiver_bindings {
            if (captured.projection_inner().is_some() || captured.is_captured())
                && crate::types::ty_mentions_param(*bound, &[receiver_formal.to_string()])
            {
                recursive_approximation.insert(
                    *receiver_formal,
                    if captured.is_captured() {
                        *captured
                    } else {
                        star
                    },
                );
            }
        }
        let captured_upper = match bound.non_null().kind() {
            TyKind::TyParam(receiver_formal, _) | TyKind::Var(receiver_formal, _) => {
                receiver_bindings
                    .get(receiver_formal.as_str())
                    .copied()
                    .filter(|captured| {
                        captured.projection_inner().is_some() || captured.is_captured()
                    })
                    .map(Ty::projection_read_ty)
            }
            TyKind::InProjection(_) | TyKind::OutProjection(_) | TyKind::StarProjection(_) => {
                Some(bound.non_null().projection_read_ty())
            }
            // The bound is already the receiver's capture (the signature reads it through the
            // receiver): the formal is that capture.
            TyKind::Captured(..) => Some(bound.non_null()),
            _ if !recursive_approximation.is_empty() => Some(*bound),
            _ => None,
        };
        let Some(captured_upper) = captured_upper else {
            continue;
        };
        let solution =
            ty_subst_keep_unbound(captured_upper, &recursive_approximation).projection_read_ty();
        let retains_method_formal = generic_sig
            .formals
            .iter()
            .any(|formal| crate::types::ty_mentions_param(solution, std::slice::from_ref(formal)));
        // A class or caller type parameter is a denotable part of the selected result and may cross
        // into checked FIR (`Entity<U, *>`). Only a still-unresolved formal owned by this method
        // would make the completion circular. The old blanket `mentions_ty_param` test rejected the
        // valid caller-owned `U` together with the captured recursive `S` that was already
        // approximated above.
        if solution != Ty::Error && !solution.mentions_pending() && !retains_method_formal {
            bindings.insert(crate::types::TyParamName::new(formal), solution);
        }
    }
}

/// Materialize type arguments implied solely by a bound between declaration formals. Applicability
/// has always used this relation (`<T1 : C, T2 : T1>` plus `T2 = C` entails `T1 = C`); completing
/// the caller-owned map here ensures the selected call publishes the same solution to FIR.
pub(super) fn complete_dependent_bound_bindings(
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
                let Some(bound_index) = generic_sig
                    .formals
                    .iter()
                    .position(|candidate| candidate == bound_formal)
                else {
                    continue;
                };
                if !explicit.fixes(bound_index) && !bindings.contains_key(bound_formal.as_str()) {
                    bindings.insert(crate::types::TyParamName::new(&bound_formal), actual);
                    changed = true;
                }
            }
        }
        if !changed {
            break;
        }
    }
}

/// Read a formal that no argument constrains and that declares no bound as the top type when it
/// occurs inside another formal's bound. Such a formal is still open (`V` of
/// `<V, A : BaseP<V, A>>` is fixed later by the postponed arguments), so a bound that mentions it
/// holds for every instantiation the arguments can still choose; erasing it to the non-null
/// reading of its bound would instead reject an actual whose `V` is nullable (`PN<W>` for
/// `W : Any?`).
fn complete_unconstrained_bindings(generic_sig: &GenericSig, bindings: &mut GSigBinds) {
    for (formal, bounds) in generic_sig.formals.iter().zip(&generic_sig.formal_bounds) {
        if bounds.is_empty() && !bindings.contains_key(formal.as_str()) {
            bindings.insert(
                crate::types::TyParamName::new(formal.as_str()),
                Ty::nullable(Ty::obj_name(crate::types::wk::any())),
            );
        }
    }
}

/// Complete a written underscore from its one concrete upper bound after stronger constraints have
/// run. An omitted type-argument list is deliberately unaffected.
fn complete_explicit_hole_bound_bindings(
    generic_sig: &GenericSig,
    bindings: &mut GSigBinds,
    explicit: impl ExplicitTypeArgumentFixity,
) {
    loop {
        let mut additions = Vec::new();
        for (index, (formal, bounds)) in generic_sig
            .formals
            .iter()
            .zip(&generic_sig.formal_bounds)
            .enumerate()
        {
            if !explicit.inferred_hole(index) || bindings.contains_key(formal.as_str()) {
                continue;
            }
            let [bound] = bounds.as_slice() else {
                continue;
            };
            let solution = ty_subst_keep_unbound(*bound, bindings);
            if solution != Ty::Error && !solution.mentions_ty_param() {
                additions.push((crate::types::TyParamName::from(formal), solution));
            }
        }
        if additions.is_empty() {
            break;
        }
        bindings.extend(additions);
    }
}

/// A caller-owned type parameter is a denotable solution (`R = T` for
/// `C : MutableCollection<in R>` and `C = MutableCollection<T>`). A formal of this
/// signature that is still open is not: binding it would record the variable as its
/// own answer.
fn solution_mentions_open_formal(
    generic_sig: &GenericSig,
    bindings: &GSigBinds,
    solution: Ty,
) -> bool {
    generic_sig.formals.iter().any(|formal| {
        !bindings.contains_key(formal.as_str())
            && crate::types::ty_mentions_param(solution, std::slice::from_ref(formal))
    })
}

/// Solve a formal from the declaration's own bound relation: one that no argument reached, and one
/// whose argument-derived binding its OWN bound forbids.
///
/// An argument can pin a type variable to something its declared bound rules out. For
/// `fun <T : Base<T>, C : T> f(self: C, subs: Iterable<T>)` called as `f(Auth(), listOf(Login()))`,
/// the element type pins `T = Login` — but `Login` is a `Base<Cmd>`, not a `Base<Login>`, so that
/// binding cannot be what the call means. Kotlin solves `T` from the same recursive bound: the
/// application of `Base` in `Login`'s hierarchy is `Base<Cmd>`, so `T = Cmd`. Keeping the violating
/// binding instead makes the parameter `Iterable<Login>` and the call is reported inapplicable.
///
/// A concrete binding may also expose another formal through an applied generic supertype:
/// `<P, C : Component<P, *>>` with `C = MyComponent<X>` entails `P = MyProps<X>` when that is the
/// `Component` supertype of `MyComponent<X>`. Only unbound, non-explicit formals are filled through
/// this relation. A caller with no symbol source — or a bound the walk cannot reach — leaves every
/// binding alone.
pub(crate) fn resolve_bound_violating_bindings(
    source: Option<&dyn SymbolSource>,
    generic_sig: &GenericSig,
    bindings: &mut GSigBinds,
    explicit: impl ExplicitTypeArgumentFixity,
) {
    let Some(source) = source else {
        complete_explicit_hole_bound_bindings(generic_sig, bindings, explicit);
        return;
    };
    let oracle = SourceOracle(source);
    // Apply each concrete formal binding to its declaration bounds, then unify the actual applied
    // supertype with the still-symbolic bound. This is ordinary constraint propagation through the
    // class graph, not subtype guessing: the provider supplies the exact applied supertype and the
    // normal unifier extracts only declaration-owned variables from matching positions.
    loop {
        let mut additions = GSigBinds::default();
        let mut widening_inputs = crate::fx_hash::HashMap::<String, Vec<Ty>>::default();
        for (formal, bounds) in generic_sig.formals.iter().zip(&generic_sig.formal_bounds) {
            let Some(actual) = bindings.get(formal.as_str()).copied() else {
                continue;
            };
            for bound in bounds {
                // A bare formal bound (`U : T`) names no class whose applied supertype could be
                // read; its erasure (`Any`) would bind `T` before the receiver's own bound
                // (`C : Poly<T>`) has spoken.
                let function_bound = bound.non_null().is_fun();
                if !function_bound && !matches!(bound.non_null().kind(), TyKind::Obj(..)) {
                    continue;
                }
                // A function-type bound (`T : (A) -> R`) has no class to read an applied
                // supertype of: the solution of `T` is matched against it directly.
                let applied = if function_bound {
                    Some(actual)
                } else {
                    bound.kotlin_class_internal().and_then(|target| {
                        crate::assignable::applied_supertype(&oracle, actual, Ty::obj_name(target))
                    })
                };
                let Some(applied) = applied else {
                    continue;
                };
                let mut inferred = GSigBinds::default();
                unify_ty_from_symbols(source, *bound, applied, &mut inferred);
                for (candidate, solution) in inferred {
                    let Some(index) = generic_sig
                        .formals
                        .iter()
                        .position(|declared| declared == candidate)
                    else {
                        continue;
                    };
                    if candidate == *formal
                        || explicit.fixes(index)
                        || solution == Ty::Error
                        || solution.mentions_pending()
                        || solution_mentions_open_formal(generic_sig, bindings, solution)
                    {
                        continue;
                    }
                    if let Some(known) = bindings.get(&candidate).copied() {
                        // A covariant occurrence in the bound is one more LOWER bound on an
                        // already-inferred formal: `<T, C : Collection<T>> C.has(t: T)` on a
                        // `List<Base>` receiver with a `Sub` argument has `Sub <: T` and
                        // `Base <: T`, so `T = Base`. Keep every input: two bounded parameters may
                        // contribute sibling types whose common supertype is the answer, and a
                        // traversal-order overwrite would be unstable. A bare type-parameter bound
                        // (`C : T`) carries no class position to read.
                        if known != solution
                            && matches!(bound.non_null().kind(), TyKind::Obj(..))
                            && formal_variance_in_type(source, *bound, &candidate)
                                == Some(crate::types::TypeVariance::Out)
                        {
                            let inputs = widening_inputs
                                .entry(candidate.to_string())
                                .or_insert_with(|| vec![known]);
                            if !inputs.contains(&solution) {
                                inputs.push(solution);
                            }
                        }
                        continue;
                    }
                    additions
                        .entry(candidate)
                        .and_modify(|known| {
                            *known = merge_inferred_ty(Some(*known), solution);
                        })
                        .or_insert(solution);
                }
            }
        }
        let widened = widening_inputs
            .into_iter()
            .filter_map(|(formal, inputs)| {
                let solution = merge_inferred_lower_bounds_from_symbols(source, &inputs);
                (bindings.get(formal.as_str()).copied() != Some(solution))
                    .then_some((crate::types::TyParamName::from(formal), solution))
            })
            .collect::<GSigBinds>();
        if additions.is_empty() && widened.is_empty() {
            break;
        }
        bindings.extend(additions);
        bindings.extend(widened);
    }
    // A written `_` is an explicit request to infer this position. After argument and applied-bound
    // propagation have had priority, a single concrete declared upper bound is the remaining
    // solution Kotlin publishes (`<P, C : Component<P, *>>` with explicit `P` and `C = _`). Do not
    // apply this to an omitted type-argument list: a wholly unconstrained ordinary call still
    // receives its normal not-enough-information treatment.
    complete_explicit_hole_bound_bindings(generic_sig, bindings, explicit);
    // A formal can be reachable ONLY through another's bound: `<T : Base<T>, C : T>` mentions `T` in
    // no parameter position of `f(self: C, subs: Array<out T>)` once the argument is a vararg
    // element. `C`'s value answers it through the same recursive bound.
    for (index, bounds) in generic_sig.formal_bounds.iter().enumerate() {
        if explicit.fixes(index) {
            continue;
        }
        let Some(actual) = generic_sig
            .formals
            .get(index)
            .and_then(|formal| bindings.get(formal.as_str()))
            .copied()
        else {
            continue;
        };
        for bound in bounds {
            let (TyKind::TyParam(open, _) | TyKind::Var(open, _)) = bound.non_null().kind() else {
                continue;
            };
            let Some(open_index) = generic_sig
                .formals
                .iter()
                .position(|candidate| candidate == open)
            else {
                continue;
            };
            if explicit.fixes(open_index) || bindings.contains_key(open.as_str()) {
                continue;
            }
            let Some(open_bounds) = generic_sig.formal_bounds.get(open_index) else {
                continue;
            };
            for open_bound in open_bounds {
                let Some(position) = open_bound.type_args().iter().position(
                    |argument| matches!(argument.non_null().kind(), TyKind::TyParam(name, _) | TyKind::Var(name, _) if name == open),
                ) else {
                    continue;
                };
                let Some(target) = open_bound.kotlin_class_internal() else {
                    continue;
                };
                let Some(applied) =
                    crate::assignable::applied_supertype(&oracle, actual, Ty::obj_name(target))
                else {
                    continue;
                };
                let Some(&solution) = applied.type_args().get(position) else {
                    continue;
                };
                if solution != Ty::Error
                    && !solution.mentions_pending()
                    && !solution_mentions_open_formal(generic_sig, bindings, solution)
                {
                    bindings.insert(crate::types::TyParamName::new(&open), solution);
                    break;
                }
            }
        }
    }
    for (index, (formal, bounds)) in generic_sig
        .formals
        .iter()
        .zip(&generic_sig.formal_bounds)
        .enumerate()
    {
        if explicit.fixes(index) {
            continue;
        }
        let Some(actual) = bindings.get(formal.as_str()).copied() else {
            continue;
        };
        for bound in bounds {
            // Only a bound that mentions the formal ITSELF can be re-solved this way: it is what
            // ties the variable to a position in its own hierarchy.
            let Some(position) = bound.type_args().iter().position(
                |argument| matches!(argument.non_null().kind(), TyKind::TyParam(name, _) | TyKind::Var(name, _) if name == formal),
            ) else {
                continue;
            };
            let applied_bound = ty_subst_keep_unbound(*bound, bindings);
            if crate::assignable::is_assignable(
                &crate::assignable::TyCtx::new(),
                &oracle,
                actual,
                applied_bound,
            ) {
                continue;
            }
            let Some(target) = bound.kotlin_class_internal() else {
                continue;
            };
            let Some(applied) =
                crate::assignable::applied_supertype(&oracle, actual, Ty::obj_name(target))
            else {
                continue;
            };
            let Some(&solution) = applied.type_args().get(position) else {
                continue;
            };
            if solution != Ty::Error
                && !solution.mentions_pending()
                && !solution_mentions_open_formal(generic_sig, bindings, solution)
                && solution != actual
            {
                bindings.insert(crate::types::TyParamName::new(formal), solution);
                break;
            }
        }
    }
    meet_upper_constrained_bindings(source, generic_sig, bindings, explicit);
}

/// A formal that occurs only contravariantly in the extension receiver receives only upper
/// constraints from the call: `ExprCol<T>` against `ExprCol<in S>` says `S <: T`, not `S = T`. Its
/// declared bound is one more upper constraint, so when the call's binding violates that bound the
/// solution is their intersection (`T & S'?` for `<T, S : T?>`), as kotlinc solves it. A formal
/// that a value parameter or the result also mentions keeps its binding: an argument such as a
/// callable reference is resolved against the formal's fixed value, not intersected with it.
fn meet_upper_constrained_bindings(
    source: &dyn SymbolSource,
    generic_sig: &GenericSig,
    bindings: &mut GSigBinds,
    explicit: impl ExplicitTypeArgumentFixity,
) {
    let oracle = SourceOracle(source);
    let Some(receiver) = generic_sig.receiver else {
        return;
    };
    for (index, (formal, bounds)) in generic_sig
        .formals
        .iter()
        .zip(&generic_sig.formal_bounds)
        .enumerate()
    {
        let mentioned_elsewhere = std::iter::once(generic_sig.ret)
            .chain(generic_sig.params.iter().copied())
            .any(|shape| crate::types::ty_mentions_param(shape, std::slice::from_ref(formal)));
        if explicit.fixes(index)
            || mentioned_elsewhere
            || formal_variance_in_type(source, receiver, formal)
                != Some(crate::types::TypeVariance::In)
        {
            continue;
        }
        let Some(actual) = bindings.get(formal.as_str()).copied() else {
            continue;
        };
        let applied_bounds = bounds
            .iter()
            .map(|bound| ty_subst_keep_unbound(*bound, bindings))
            .collect::<Vec<_>>();
        if applied_bounds.iter().any(|&bound| {
            bound == Ty::Error
                || bound.mentions_pending()
                || solution_mentions_open_formal(generic_sig, bindings, bound)
        }) {
            continue;
        }
        let mut parts = vec![actual];
        parts.extend(applied_bounds.into_iter().filter(|&bound| {
            !crate::assignable::is_assignable(
                &crate::assignable::TyCtx::new(),
                &oracle,
                actual,
                bound,
            )
        }));
        if parts.len() > 1 {
            bindings.insert(
                crate::types::TyParamName::new(formal),
                Ty::intersection(&parts),
            );
        }
    }
}

/// Whether each value that fixes a self-referential bound's variable meets the bound at the
/// solution. `T : Comparable<T>` solved from `Int` and `String` by their join `S` holds the bound
/// at `S` for the join itself, but `Int` is a `Comparable<Int>`, and `Comparable<Int>` is no
/// `Comparable<S>` (its parameter is contravariant), which is the incorporation kotlinc performs
/// and the reason `1..""` has no `rangeTo`. `witnesses` pair each declared parameter (or the
/// receiver) with the type of its argument and, for an argument, the argument itself: an integer
/// literal takes the type of the solution when it fits (`two(1, 2L)`), so it is no witness.
pub(crate) fn generic_witnesses_satisfy_bounds<'a>(
    generic_sig: &GenericSig,
    bindings: &GSigBinds,
    witnesses: impl IntoIterator<Item = (Ty, Ty, Option<&'a CallArgKind>)>,
    mut admits: impl FnMut(Ty, Ty) -> bool,
) -> bool {
    let mut bindings = bindings.clone();
    complete_dependent_bound_bindings(generic_sig, &mut bindings, 0);
    witnesses.into_iter().all(|(declared, actual, argument)| {
        let (TyKind::TyParam(name, _) | TyKind::Var(name, _)) = declared.non_null().kind() else {
            return true;
        };
        let Some(position) = generic_sig
            .formals
            .iter()
            .position(|formal| formal.as_str() == name.as_str())
        else {
            return true;
        };
        let Some(solution) = bindings.get(name.as_str()).copied() else {
            return true;
        };
        // A bottom witness bounds nothing, and a witness that is the solution is already held to
        // the bound by the solution check itself.
        if bindings.is_open(name.as_str())
            || actual == Ty::Null
            || actual.non_null() == Ty::Nothing
            || actual.non_null() == solution.non_null()
            || argument.is_some_and(|argument| argument.adapts_integer_literal_to(solution))
        {
            return true;
        }
        generic_sig.formal_bounds[position]
            .iter()
            .filter(|bound| crate::types::ty_mentions_param(**bound, &[name]))
            .all(|bound| {
                let bound = crate::types::ty_subst_formals(*bound, &generic_sig.formals, &bindings);
                admits(actual.non_null(), bound)
            })
    })
}

pub(crate) fn generic_bindings_satisfy_bounds(
    generic_sig: &GenericSig,
    bindings: &GSigBinds,
    admits: impl FnMut(Ty, Ty) -> bool,
) -> bool {
    generic_binding_bound_violation(generic_sig, bindings, admits).is_none()
}

/// Whether every failed declaration bound is waiting on `enclosing`, not a finished type.
///
/// `mapNotNullTo`'s `C : MutableCollection<in R>` with `C = MutableSet<E>` asks whether
/// `MutableSet<E>` is a `MutableCollection<in R>`. That relation holds for `E = String`, so
/// while `E` is still a postponed builder variable the candidate stays applicable. Mentioning
/// `E` is not enough: `MutableSet<E> : Number` fails for every instantiation of `E`, and so
/// does a nullable actual against a non-null bound. Those stay rejections. A concrete actual,
/// or a variable that is not one of `enclosing`, is a definite violation. An empty `enclosing`
/// list never defers.
pub(crate) fn generic_bound_failures_wait_on(
    generic_sig: &GenericSig,
    bindings: &GSigBinds,
    enclosing: &[crate::types::TyParamName],
    mut admits: impl FnMut(Ty, Ty) -> bool,
) -> bool {
    if enclosing.is_empty() {
        return false;
    }
    let mut bindings = bindings.clone();
    complete_dependent_bound_bindings(generic_sig, &mut bindings, 0);
    let mut deferred = false;
    for (formal, bounds) in generic_sig.formals.iter().zip(&generic_sig.formal_bounds) {
        let Some(actual) = bindings.get(formal.as_str()).copied() else {
            continue;
        };
        let actual = actual.projection_inner().unwrap_or(actual);
        for bound in bounds {
            let bound = crate::types::ty_subst_formals(*bound, &generic_sig.formals, &bindings);
            if admits(actual, bound) {
                continue;
            }
            if !enclosing_bound_is_satisfiable(actual, bound, enclosing, &mut admits) {
                return false;
            }
            deferred = true;
        }
    }
    deferred
}

/// Whether some instantiation of `enclosing` makes `actual <: bound` hold.
///
/// Selection and commitment both ask this. A nullable actual against a bound that cannot
/// accept null is a failure no instantiation repairs: the `?` is outside the variable. A
/// classifier mismatch is the same when every candidate instantiation, including the
/// variable's upper bound and the type the bound's arguments demand, still fails `admits`.
pub(crate) fn enclosing_bound_is_satisfiable(
    actual: Ty,
    bound: Ty,
    enclosing: &[crate::types::TyParamName],
    admits: &mut impl FnMut(Ty, Ty) -> bool,
) -> bool {
    if !crate::types::ty_mentions_param(actual, enclosing)
        && !crate::types::ty_mentions_param(bound, enclosing)
    {
        return false;
    }
    if matches!(actual.kind(), TyKind::Nullable(_))
        && !bound.admits_null()
        && !bound.upper_bound_admits_null()
    {
        return false;
    }
    candidate_instantiations(actual, bound, enclosing, admits)
        .into_iter()
        .any(|substitution| {
            let actual = crate::types::ty_subst_formals(actual, enclosing, &substitution);
            let bound = crate::types::ty_subst_formals(bound, enclosing, &substitution);
            admits(actual, bound)
        })
}

fn candidate_instantiations(
    actual: Ty,
    bound: Ty,
    enclosing: &[crate::types::TyParamName],
    admits: &mut impl FnMut(Ty, Ty) -> bool,
) -> Vec<GSigBinds> {
    let mut ground = Vec::new();
    collect_ground_types(actual, enclosing, &mut ground);
    collect_ground_types(bound, enclosing, &mut ground);
    let mut substitutions = Vec::new();
    let mut record = |substitution: GSigBinds| {
        if !substitutions.contains(&substitution) {
            substitutions.push(substitution);
        }
    };
    if let Some(uppers) = upper_bound_instantiation(actual, bound, enclosing) {
        record(uppers);
    }
    for candidate in ground {
        if crate::types::ty_mentions_param(candidate, enclosing) {
            continue;
        }
        if let Some(substitution) =
            uniform_instantiation(actual, bound, enclosing, candidate, admits)
        {
            record(substitution);
        }
    }
    if let Some(aligned) = aligned_instantiation(actual, bound, enclosing, admits) {
        record(aligned);
    }
    substitutions
}

fn upper_bound_instantiation(
    actual: Ty,
    bound: Ty,
    enclosing: &[crate::types::TyParamName],
) -> Option<GSigBinds> {
    let mut substitution = GSigBinds::default();
    for formal in enclosing {
        let upper = variable_upper_bound(actual, bound, formal)?;
        if crate::types::ty_mentions_param(upper, enclosing) {
            return None;
        }
        substitution.insert(*formal, upper);
    }
    Some(substitution)
}

fn uniform_instantiation(
    actual: Ty,
    bound: Ty,
    enclosing: &[crate::types::TyParamName],
    candidate: Ty,
    admits: &mut impl FnMut(Ty, Ty) -> bool,
) -> Option<GSigBinds> {
    let mut substitution = GSigBinds::default();
    for formal in enclosing {
        let upper = variable_upper_bound(actual, bound, formal)?;
        if !replacement_within_upper(candidate, upper, admits) {
            return None;
        }
        substitution.insert(*formal, candidate);
    }
    Some(substitution)
}

fn aligned_instantiation(
    actual: Ty,
    bound: Ty,
    enclosing: &[crate::types::TyParamName],
    admits: &mut impl FnMut(Ty, Ty) -> bool,
) -> Option<GSigBinds> {
    let mut substitution = GSigBinds::default();
    align_types(actual, bound, enclosing, &mut substitution);
    if substitution.is_empty() {
        return None;
    }
    for formal in enclosing {
        let upper = variable_upper_bound(actual, bound, formal)?;
        match substitution.get(formal).copied() {
            Some(replacement) => {
                if !replacement_within_upper(replacement, upper, admits) {
                    return None;
                }
            }
            None if !crate::types::ty_mentions_param(upper, enclosing) => {
                substitution.insert(*formal, upper);
            }
            None => return None,
        }
    }
    Some(substitution)
}

fn variable_upper_bound(actual: Ty, bound: Ty, formal: &crate::types::TyParamName) -> Option<Ty> {
    actual
        .type_parameter_occurrence_bound(formal.as_str())
        .or_else(|| bound.type_parameter_occurrence_bound(formal.as_str()))
        .or_else(|| Some(Ty::nullable(Ty::obj("kotlin/Any"))))
}

fn replacement_within_upper(
    replacement: Ty,
    upper: Ty,
    admits: &mut impl FnMut(Ty, Ty) -> bool,
) -> bool {
    (upper.is_semantic_top() && (upper.admits_null() || !replacement.admits_null()))
        || admits(replacement, upper)
}

fn collect_ground_types(ty: Ty, enclosing: &[crate::types::TyParamName], out: &mut Vec<Ty>) {
    if !crate::types::ty_mentions_param(ty, enclosing) {
        if !out.contains(&ty) {
            out.push(ty);
        }
        return;
    }
    match ty.kind() {
        TyKind::Nullable(inner)
        | TyKind::PlatformNullable(inner)
        | TyKind::DefinitelyNotNull(inner)
        | TyKind::MutabilityFlexible(inner)
        | TyKind::InProjection(inner)
        | TyKind::OutProjection(inner)
        | TyKind::StarProjection(inner)
        | TyKind::RawProjection(inner)
        | TyKind::TyParam(_, inner)
        | TyKind::Var(_, inner) => collect_ground_types(inner, enclosing, out),
        TyKind::Obj(_, arguments) => {
            for argument in arguments {
                collect_ground_types(*argument, enclosing, out);
            }
        }
        TyKind::Fun(signature) => {
            for parameter in &signature.params {
                collect_ground_types(*parameter, enclosing, out);
            }
            collect_ground_types(signature.ret, enclosing, out);
        }
        TyKind::Intersection(parts) => {
            for part in parts {
                collect_ground_types(*part, enclosing, out);
            }
        }
        _ => {}
    }
}

fn align_types(
    actual: Ty,
    expected: Ty,
    enclosing: &[crate::types::TyParamName],
    substitution: &mut GSigBinds,
) {
    let actual = actual.non_null();
    let expected = expected.non_null();
    if let Some(name) = enclosing_variable(actual, enclosing) {
        if !crate::types::ty_mentions_param(expected, enclosing) {
            substitution.entry(name).or_insert(expected);
        }
        return;
    }
    if let Some(name) = enclosing_variable(expected, enclosing) {
        if !crate::types::ty_mentions_param(actual, enclosing) {
            substitution.entry(name).or_insert(actual);
        }
        return;
    }
    match (actual.kind(), expected.kind()) {
        (TyKind::Obj(_, left), TyKind::Obj(_, right)) => {
            for (&left, &right) in left.iter().zip(right.iter()) {
                align_types(left, right, enclosing, substitution);
            }
        }
        (TyKind::Fun(left), TyKind::Fun(right)) => {
            for (&left, &right) in left.params.iter().zip(right.params.iter()) {
                align_types(left, right, enclosing, substitution);
            }
            align_types(left.ret, right.ret, enclosing, substitution);
        }
        (TyKind::InProjection(inner) | TyKind::OutProjection(inner), _) => {
            align_types(inner, expected, enclosing, substitution);
        }
        (_, TyKind::InProjection(inner) | TyKind::OutProjection(inner)) => {
            align_types(actual, inner, enclosing, substitution);
        }
        _ => {}
    }
}

fn enclosing_variable(
    ty: Ty,
    enclosing: &[crate::types::TyParamName],
) -> Option<crate::types::TyParamName> {
    match ty.kind() {
        TyKind::TyParam(name, _) | TyKind::Var(name, _) if enclosing.contains(&name) => Some(name),
        _ => None,
    }
}

/// Return the first declaration-bound relation rejected by the completed call-site bindings.
///
/// Classifier type arguments are concrete instantiations, so constructor selection uses this
/// operation after incorporating its expected result. Ordinary generic call selection may instead
/// use [`generic_bindings_admit_expected_return_intersection`] when Kotlin permits a non-denotable
/// intersection for a return-only method variable.
pub(crate) fn generic_binding_bound_violation(
    generic_sig: &GenericSig,
    bindings: &GSigBinds,
    mut admits: impl FnMut(Ty, Ty) -> bool,
) -> Option<(Ty, Ty)> {
    // A bound may also name a caller-owned parameter. Only this declaration's formals may
    // erase to their bounds; an enclosing parameter remains the exact call-site type.
    // A bound can constrain another formal: `<T : X, X : Comparable<UInt>>`. When an argument binds
    // `T` but no argument mentions `X`, Kotlin infers the most specific `X` from that subtype
    // constraint. Complete those relationships before substituting/checking the bound graph; leaving
    // `X` open erases it to its first bound and incorrectly asks whether `UInt` is the raw
    // `Comparable` parameter type at the call site.
    let mut bindings = bindings.clone();
    complete_dependent_bound_bindings(generic_sig, &mut bindings, 0);
    complete_unconstrained_bindings(generic_sig, &mut bindings);
    generic_sig
        .formals
        .iter()
        .zip(&generic_sig.formal_bounds)
        .find_map(|(formal, bounds)| {
            // A formal whose binding rests only on upper constraints is the tightest upper bound
            // seen so far, not a fixed type: its declared bounds intersect with it instead of
            // being violated by it (`C : Collecting<A>` with `C <: Plant` only says the eventual
            // `C` is a `Collecting<A>` that is also a `Plant`).
            if bindings.is_open(formal.as_str()) {
                return None;
            }
            let actual = bindings.get(formal.as_str()).copied()?;
            let actual = actual.projection_inner().unwrap_or(actual);
            bounds
                .iter()
                .map(|bound| {
                    crate::types::ty_subst_formals(*bound, &generic_sig.formals, &bindings)
                })
                .find_map(|bound| (!admits(actual, bound)).then_some((bound, actual)))
        })
}

/// Whether an expected result and a declared upper bound may meet as an intersection: both name
/// values of a classifier. Source primitives are classifiers like any other, however they are
/// represented (`<T : CharSequence> make(): T` used as `Int` is `CharSequence & Int`).
fn has_expected_intersection(ty: Ty) -> bool {
    ty.is_reference() || ty.scalar_value_repr().is_some()
}

/// `declared` with the expected type's use-site projections on the matching arguments: `View<T>`
/// expected as `View<out B>` only bounds `T`, as `View<out T>` would.
fn under_expected_projections(declared: Ty, expected: Ty) -> Ty {
    let (TyKind::Obj(owner, declared_arguments), TyKind::Obj(expected_owner, arguments)) =
        (declared.non_null().kind(), expected.non_null().kind())
    else {
        return declared;
    };
    if owner != expected_owner || declared_arguments.len() != arguments.len() {
        return declared;
    }
    let projected = declared_arguments
        .iter()
        .zip(arguments)
        .map(|(&declared, &expected)| match expected.kind() {
            TyKind::OutProjection(inner) => {
                Ty::out_projection(under_expected_projections(declared, inner))
            }
            TyKind::InProjection(inner) => {
                Ty::in_projection(under_expected_projections(declared, inner))
            }
            _ => under_expected_projections(declared, expected),
        })
        .collect::<Vec<_>>();
    Ty::obj_args_name(owner, &projected)
}

/// Whether the expected result of the return-only formal at `ordinal` meets its declared bounds:
/// `None` when it contradicts them, otherwise whether they meet only as an intersection.
pub(super) fn expected_result_meets_bounds(
    source: Option<&dyn SymbolSource>,
    generic_sig: &GenericSig,
    expected: Ty,
    ordinal: usize,
    bindings: &GSigBinds,
    admits: &mut dyn FnMut(Ty, Ty) -> bool,
) -> Option<bool> {
    let formal = &generic_sig.formals[ordinal];
    let formal_slice = std::slice::from_ref(formal);
    let actual = bindings.get(formal.as_str()).copied()?;
    if !has_expected_intersection(actual) {
        return None;
    }
    // Only an expected type that bounds the variable from above can meet its bound. One that
    // fixes it, or bounds it from below, contradicts a bound it is not under, unless it is itself
    // a variable that is still to be solved or a declaration's parameter.
    let written = match actual.non_null().kind() {
        TyKind::DefinitelyNotNull(inner) => inner,
        _ => actual.non_null(),
    };
    let bounded_above_only = written.ty_param_name().is_some()
        || generic_sig.ret.non_null().ty_param_name() == Some(formal.as_str())
        || source.is_some_and(|source| {
            let result = matched_result_shapes(source, generic_sig.ret, expected)
                .map_or(generic_sig.ret, |(declared, expected)| {
                    under_expected_projections(declared, expected)
                });
            formal_variance_in_type(source, result, formal) == Some(crate::types::TypeVariance::Out)
        });
    let mut meets_only_as_intersection = false;
    for bound in &generic_sig.formal_bounds[ordinal] {
        // A self-referential bound is an incorporated constraint on the inferred result, not an
        // independent upper constituent. Kotlin rejects `Unrelated` for
        // `<T : Comparable<T>> make(): T?` instead of approximating it to the hypothetical
        // intersection `Unrelated & Comparable<Unrelated>`. Non-recursive upper bounds retain the
        // ordinary expected-result intersection behavior below.
        if crate::types::ty_mentions_param(*bound, formal_slice) {
            return None;
        }
        // An enclosing declaration's parameter stays itself, as in the bounds check above:
        // erasing `S` to its own bound would admit any expected type as a subtype of it.
        let bound = crate::types::ty_subst_formals(*bound, &generic_sig.formals, bindings);
        if !has_expected_intersection(bound) {
            return None;
        }
        if !admits(actual, bound) {
            if !bounded_above_only {
                return None;
            }
            meets_only_as_intersection = true;
        }
    }
    Some(meets_only_as_intersection)
}

/// The return-only formals, by ordinal, whose declared bounds the expected result contradicts:
/// kotlinc cannot infer such a formal.
pub(crate) fn formals_contradicted_by_expected_result(
    source: &dyn SymbolSource,
    generic_sig: &GenericSig,
    expected: Ty,
    mut admits: impl FnMut(Ty, Ty) -> bool,
) -> Vec<usize> {
    let mut bindings = GSigBinds::default();
    super::unify_inferred_ty_with_policy(
        Some(source),
        generic_sig.ret,
        expected,
        super::SameNameTypeParamPolicy::BindCallerTypeParam,
        &mut bindings,
    );
    (0..generic_sig.formals.len())
        .filter(|&ordinal| {
            let formal_slice = std::slice::from_ref(&generic_sig.formals[ordinal]);
            let inputs = generic_sig.receiver.iter().chain(&generic_sig.params);
            if inputs
                .into_iter()
                .any(|input| crate::types::ty_mentions_param(*input, formal_slice))
            {
                return false;
            }
            // A self-referential bound is not an independent upper constituent, and the expected
            // type is not reported as contradicting it.
            if generic_sig.formal_bounds[ordinal]
                .iter()
                .any(|bound| crate::types::ty_mentions_param(*bound, formal_slice))
            {
                return false;
            }
            let Some(actual) = bindings.get(generic_sig.formals[ordinal].as_str()).copied() else {
                return false;
            };
            let mut bindings = bindings.clone();
            bindings.insert(generic_sig.formals[ordinal], actual.non_null());
            expected_result_meets_bounds(
                Some(source),
                generic_sig,
                expected,
                ordinal,
                &bindings,
                &mut admits,
            )
            .is_none()
        })
        .collect()
}

/// Validate final call bindings while preserving Kotlin's expected-result intersection rule.
/// Every ordinary bound must hold. The sole exception is a conflicting binding contributed by the
/// expected result for a return-only formal; that binding denotes `expected & declared bounds`, not
/// an unconstrained replacement of the declared bound.
pub(crate) fn generic_bindings_admit_expected_return_intersection(
    generic_sig: &GenericSig,
    bindings: &GSigBinds,
    expected_bindings: Option<&GSigBinds>,
    mut admits: impl FnMut(Ty, Ty) -> bool,
) -> bool {
    generic_sig
        .formals
        .iter()
        .zip(&generic_sig.formal_bounds)
        .all(|(formal, bounds)| {
            let Some(actual) = bindings.get(formal.as_str()).copied() else {
                return true;
            };
            let actual = actual.projection_inner().unwrap_or(actual);
            bounds.iter().all(|bound| {
                let declared_bound = *bound;
                let bound =
                    crate::types::ty_subst_formals(declared_bound, &generic_sig.formals, bindings);
                if admits(actual, bound) {
                    return true;
                }
                // A binding expressed through a formal still open before the postponed lambda
                // (`C := HashSet<R>` for `C : MutableCollection<in R>`) relates that same variable
                // on both sides; erasing it to its bound in only the declared bound would compare
                // two different types.
                let open_formals = generic_sig
                    .formals
                    .iter()
                    .filter(|formal| !bindings.contains_key(formal.as_str()))
                    .cloned()
                    .collect::<Vec<_>>();
                if crate::types::ty_mentions_param(actual, &open_formals)
                    && admits(
                        actual,
                        crate::types::ty_subst_keep_unbound(declared_bound, bindings),
                    )
                {
                    return true;
                }
                let formal_slice = std::slice::from_ref(formal);
                expected_bindings
                    .and_then(|expected| expected.get(formal.as_str()))
                    .is_some_and(|expected| expected.non_null() == actual.non_null())
                    && !crate::types::ty_mentions_param(declared_bound, formal_slice)
                    && crate::types::ty_mentions_param(generic_sig.ret, formal_slice)
                    && generic_sig.receiver.is_none_or(|receiver| {
                        !crate::types::ty_mentions_param(receiver, formal_slice)
                    })
                    && generic_sig
                        .params
                        .iter()
                        .all(|parameter| !crate::types::ty_mentions_param(*parameter, formal_slice))
                    && has_expected_intersection(actual)
                    && has_expected_intersection(bound)
            })
        })
}

#[cfg(test)]
mod tests;
