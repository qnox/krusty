//! Capture conversion over resolved classifier arguments and their declared bounds.

use std::sync::Arc;

use crate::libraries::LibraryType;
use crate::symbol_resolver::{CallArgKind, CandidateCall};
use crate::types::{CaptureId, CaptureOrigin, Ty, TyKind, TypeName, TypeVariance};

/// Captures used while applying one selected compact call. They have no lifetime beyond that
/// call's solution. The operand types themselves remain denotable in the signature graph.
pub(in crate::resolve) struct CallCaptures<'a> {
    source: &'a dyn crate::symbol_source::SymbolSource,
    next: std::cell::Cell<u32>,
}

impl<'a> CallCaptures<'a> {
    pub(in crate::resolve) fn over(
        source: Option<&'a impl crate::symbol_source::SymbolSource>,
    ) -> Option<Self> {
        source.map(|source| Self::new(source))
    }

    pub(in crate::resolve) fn new(source: &'a dyn crate::symbol_source::SymbolSource) -> Self {
        Self {
            source,
            next: std::cell::Cell::new(0),
        }
    }

    /// The type of an argument compared with `expected`: captured when `expected` already carries
    /// captures and the argument's own type has projections, with identities numbered after those
    /// `expected` mentions so the two differ by identity as kotlinc reports them.
    pub(in crate::resolve) fn operand_beside(&self, expected: Ty, actual: Ty) -> Ty {
        if !expected.mentions_capture() || actual.mentions_capture() {
            return actual;
        }
        let mut known = Vec::new();
        expected.captures_in_order(&mut known);
        let highest = known.iter().map(|(id, _)| id.0).max().unwrap_or(0);
        self.next.set(self.next.get().max(highest));
        self.operand(actual)
    }

    pub(in crate::resolve) fn published_result(&self, ty: Ty) -> Ty {
        if self.next.get() == 0 {
            return ty;
        }
        let oracle = crate::symbol_resolver::SourceOracle(self.source);
        ty.approximate_published_captures(&|classifier, index| {
            crate::assignable::TypeOracle::type_param_variance(&oracle, classifier, index)
        })
    }

    pub(in crate::resolve) fn operands(&self, tys: &[Ty]) -> Vec<Ty> {
        tys.iter().map(|ty| self.operand(*ty)).collect()
    }

    pub(in crate::resolve) fn operand(&self, ty: Ty) -> Ty {
        capture_projected_arguments(
            ty,
            &|classifier| self.source.classifier(classifier),
            &|classifier, index| {
                crate::assignable::TypeOracle::type_param_variance(
                    &crate::symbol_resolver::SourceOracle(self.source),
                    classifier,
                    index,
                )
            },
            &|_, _, _| {
                let next = self.next.get() + 1;
                self.next.set(next);
                CaptureId(next)
            },
            &|sub, sup| {
                crate::assignable::is_subtype(
                    &crate::assignable::TyCtx::new(),
                    &crate::symbol_resolver::SourceOracle(self.source),
                    sub,
                    sup,
                )
            },
        )
    }
}

/// Remove solver-local captures from the selected call's retained value types.
pub(in crate::resolve) fn publish_captured_callable(
    captures: Option<&CallCaptures<'_>>,
    mut callable: crate::libraries::LibraryCallable,
) -> crate::libraries::LibraryCallable {
    if let Some(captures) = captures {
        callable.ret = captures.published_result(callable.ret);
        for parameter in &mut callable.params {
            *parameter = parameter.approximate_lambda_captures();
        }
    }
    callable
}

/// Select a constructor declaration while capturing projected arguments for the duration of the
/// call, then approximate solver-local captures out of the returned declaration so no capture
/// leaks past the call.
pub(in crate::resolve) fn constructor_declaration_with_captured_arguments(
    resolver: &crate::symbol_resolver::SymbolResolver<'_>,
    classifier: TypeName,
    arguments: &[CallArgKind],
    type_arguments: &[Ty],
) -> Option<crate::symbol_resolver::SelectedConstructorDeclaration> {
    if !arguments.iter().any(|argument| is_projected(argument.ty())) {
        return resolver.select_constructor_declaration_with_type_arguments(
            classifier,
            arguments,
            type_arguments,
        );
    }
    let captures = CallCaptures::new(resolver.source());
    let captured = captured_kinds(Some(&captures), arguments.to_vec());
    let mut selected = resolver.select_constructor_declaration_with_type_arguments(
        classifier,
        &captured,
        type_arguments,
    )?;
    selected.declaration.ret = captures.published_result(selected.declaration.ret);
    for parameter in &mut selected.declaration.params {
        *parameter = parameter.approximate_lambda_captures();
    }
    Some(selected)
}

pub(in crate::resolve) fn is_projected(ty: Ty) -> bool {
    match ty.non_null().kind() {
        TyKind::Obj(_, arguments) => arguments.iter().any(|&argument| is_use_site(argument)),
        // A function value's result is captured where it constrains a call variable.
        TyKind::Fun(signature) => is_projected(signature.ret),
        _ => false,
    }
}

pub(in crate::resolve) fn capture_projected_arguments(
    ty: Ty,
    classifier: &impl Fn(TypeName) -> Option<Arc<LibraryType>>,
    variance: &impl Fn(TypeName, usize) -> TypeVariance,
    capture_id: &impl Fn(TypeName, usize, Ty) -> CaptureId,
    subtype: &impl Fn(Ty, Ty) -> bool,
) -> Ty {
    match ty.kind() {
        // A value typed by a capture selects its members through the bound the capture reads.
        TyKind::Captured(_, bounds) => bounds.upper,
        // A wrapper around a value nothing was captured in stays as written.
        TyKind::Nullable(inner)
        | TyKind::PlatformNullable(inner)
        | TyKind::MutabilityFlexible(inner) => {
            let captured =
                capture_projected_arguments(inner, classifier, variance, capture_id, subtype);
            if captured == inner {
                return ty;
            }
            match ty.kind() {
                TyKind::MutabilityFlexible(_) => Ty::mutability_flexible(captured),
                _ => ty.rewrap_nullability(captured),
            }
        }
        // A function value's result is an expression of its own: its projected arguments are
        // captured where that result constrains a call variable (`run { res() }` with
        // `res(): Box<*>` relates `Box<Cap>` to `Box<T>`).
        TyKind::Fun(signature) => {
            let result = capture_projected_arguments(
                signature.ret,
                classifier,
                variance,
                capture_id,
                subtype,
            );
            if result == signature.ret {
                return ty;
            }
            signature.with_components(signature.params.clone(), result)
        }
        TyKind::Obj(owner, arguments)
            if arguments.iter().any(|argument| is_use_site(*argument)) =>
        {
            let Some(classifier) = classifier(owner) else {
                return ty;
            };
            let mut captured = arguments.to_vec();
            // A formal whose bound names another projected formal reads that formal's own
            // capture (`B : Data<C>` on `<*, *>` bounds the capture of `B` by `Data<Cap C>`),
            // so build the captures a bound mentions first. A formal that names itself, or
            // formals that name each other, read the projection instead: a capture cannot be
            // named inside its own bound.
            let mut pending = arguments
                .iter()
                .zip(classifier.type_params())
                .enumerate()
                .filter_map(|(index, (&argument, _))| is_use_site(argument).then_some(index))
                .collect::<Vec<_>>();
            while !pending.is_empty() {
                let names = pending
                    .iter()
                    .map(|&index| classifier.type_params()[index].to_string())
                    .collect::<Vec<_>>();
                let ready = pending
                    .iter()
                    .copied()
                    .filter(|&index| {
                        !classifier
                            .type_param_bounds()
                            .get(index)
                            .and_then(|bounds| bounds.first())
                            .is_some_and(|bound| {
                                bound.mentions_open_ty_param(&|name| {
                                    !pending
                                        .iter()
                                        .zip(&names)
                                        .any(|(&other, spelled)| other != index && spelled == name)
                                })
                            })
                    })
                    .collect::<Vec<_>>();
                let ready = if ready.is_empty() {
                    pending.clone()
                } else {
                    ready
                };
                let bounds = ready
                    .iter()
                    .map(|&index| {
                        formal_bound(&classifier, arguments.as_slice(), &captured, index, subtype)
                    })
                    .collect::<Vec<_>>();
                for (&index, bound) in ready.iter().zip(bounds) {
                    let argument = arguments[index];
                    // A projection that says what the formal's declared variance already
                    // says is no projection: `*` stays a star (an extension lookup still
                    // sees the projection) that reads as the formal's bound, `out X` on an
                    // `out` formal reads as `X`, and `in X` on an `in` formal as `X`. Nothing
                    // is unknown that a capture would have to stand for.
                    let declared = variance(owner, index);
                    captured[index] = match (argument.kind(), declared) {
                        (TyKind::StarProjection(_), TypeVariance::Out) => {
                            Ty::star_projection(bound)
                        }
                        (TyKind::OutProjection(inner), TypeVariance::Out)
                        | (TyKind::InProjection(inner), TypeVariance::In) => inner,
                        _ => {
                            let id = capture_id(owner, index, argument);
                            let origin = CaptureOrigin {
                                classifier: owner,
                                argument: u32::try_from(index)
                                    .expect("classifier argument fits in u32"),
                            };
                            // A bound that names its own formal (`T : A<T>`) names the
                            // capture inside itself. The capture is not a finite tree, so it
                            // unrolls once: inside its bound it stands as a capture bounded by
                            // the projection read, which approximates back to `A<*>`.
                            captured[index] = Ty::captured_argument(id, argument, bound, origin);
                            let unrolled = formal_bound(
                                &classifier,
                                arguments.as_slice(),
                                &captured,
                                index,
                                subtype,
                            );
                            Ty::captured_argument(id, argument, unrolled, origin)
                        }
                    };
                }
                pending.retain(|index| !ready.contains(index));
            }
            Ty::obj_args_name(owner, &captured)
        }
        _ => ty,
    }
}

/// Whether `argument` is a use-site projection that a capture replaces.
fn is_use_site(argument: Ty) -> bool {
    matches!(
        argument.kind(),
        TyKind::InProjection(_) | TyKind::OutProjection(_) | TyKind::StarProjection(_)
    )
}

/// The declared upper bound of `classifier`'s formal `index`, read through the arguments the
/// application writes (`class Box<A, B : List<A>>` applied to `<String, *>` bounds `B` by
/// `List<String>`). A projected formal already captured in `captured` reads as that capture; one
/// not yet captured reads as its projection.
fn formal_bound(
    classifier: &LibraryType,
    arguments: &[Ty],
    captured: &[Ty],
    index: usize,
    subtype: &impl Fn(Ty, Ty) -> bool,
) -> Ty {
    let mut bindings =
        crate::resolve::source_type_resolution::projected_classifier_argument_bindings(
            classifier.type_params(),
            &arguments.iter().copied().map(Some).collect::<Vec<_>>(),
        );
    for (position, (formal, &argument)) in
        classifier.type_params().iter().zip(arguments).enumerate()
    {
        if !is_use_site(argument) {
            continue;
        }
        let read = if captured[position] != argument {
            captured[position]
        } else if let TyKind::StarProjection(_) = argument.kind() {
            Ty::star_projection(self_bound(classifier, position, position == index))
        } else {
            argument
        };
        bindings.insert(crate::types::TyParamName::new(formal), read);
    }
    let bounds = classifier
        .type_param_bounds()
        .get(index)
        .map(|bounds| {
            bounds
                .iter()
                .map(|&bound| crate::types::ty_subst_keep_unbound_closed(bound, &bindings))
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    match bounds.as_slice() {
        [] => Ty::nullable(Ty::obj("kotlin/Any")),
        [only] => *only,
        _ => reduced_intersection(&bounds, subtype),
    }
}

/// The intersection of a formal's declared bounds. kotlinc reduces it by subtyping where it converts
/// the type to IR (`Iterable<String> & Collection<String>` is `Collection<String>`), so a bound
/// below every other one is the type the intersection approximates to. The declared bounds stay as
/// written for everything that reads them.
fn reduced_intersection(bounds: &[Ty], subtype: &impl Fn(Ty, Ty) -> bool) -> Ty {
    let intersection = Ty::intersection(bounds);
    let mut minimal = bounds.iter().copied().filter(|&bound| {
        !bounds
            .iter()
            .any(|&other| other != bound && subtype(other, bound) && !subtype(bound, other))
    });
    match (minimal.next(), minimal.next()) {
        (Some(only), None) if only.non_null() != Ty::obj("kotlin/Any") => {
            Ty::intersection_approximated_to(bounds, Some(only))
        }
        _ => intersection,
    }
}

/// What an uncaptured `*` reads as inside a formal's bound. The formal that names itself
/// (`T : Rec<R, T>`) reads as its own declared bound with every formal a star, as the bound of a
/// star stands for it; any other formal reads as the top type.
fn self_bound(classifier: &LibraryType, position: usize, names_itself: bool) -> Ty {
    let top = Ty::nullable(Ty::obj("kotlin/Any"));
    if !names_itself {
        return top;
    }
    let stars = classifier
        .type_params()
        .iter()
        .map(|formal| {
            (
                crate::types::TyParamName::new(formal),
                Ty::star_projection(top),
            )
        })
        .collect();
    classifier
        .type_param_bounds()
        .get(position)
        .and_then(|bounds| match bounds.as_slice() {
            [only] => Some(crate::types::ty_subst_keep_unbound_closed(*only, &stars)),
            _ => None,
        })
        .unwrap_or(top)
}

/// The call's operand kinds with their projected arguments captured, when the call captures.
pub(in crate::resolve) fn captured_kinds(
    captures: Option<&CallCaptures<'_>>,
    kinds: Vec<CallArgKind>,
) -> Vec<CallArgKind> {
    match captures {
        Some(captures) => kinds
            .into_iter()
            .map(|kind| kind.map_types(|ty| captures.operand(ty)))
            .collect(),
        None => kinds,
    }
}

/// Each declaration's own mapping of a call, captured the same way.
pub(in crate::resolve) fn captured_candidate_calls(
    captures: Option<&CallCaptures<'_>>,
    calls: Vec<(CandidateCall, Vec<Ty>)>,
) -> Vec<(CandidateCall, Vec<Ty>)> {
    calls
        .into_iter()
        .map(|(mut call, types)| {
            call.args = captured_kinds(captures, call.args);
            (call, types)
        })
        .collect()
}

/// A call operand with its projected arguments captured, when the call captures.
pub(in crate::resolve) fn captured_operand(captures: Option<&CallCaptures<'_>>, ty: Ty) -> Ty {
    captures.map_or(ty, |captures| captures.operand(ty))
}

/// A selected result approximated for publication, when the call captures.
pub(in crate::resolve) fn published_result(captures: Option<&CallCaptures<'_>>, ty: Ty) -> Ty {
    captures.map_or(ty, |captures| captures.published_result(ty))
}

/// Selected parameters that left the call's operand solver, when the call captures.
pub(in crate::resolve) fn published_parameters(
    captures: Option<&CallCaptures<'_>>,
    parameters: Vec<Ty>,
) -> Vec<Ty> {
    match captures {
        Some(_) => parameters
            .into_iter()
            .map(Ty::approximate_lambda_captures)
            .collect(),
        None => parameters,
    }
}

/// A selected publication moved out of the call's operand solver, when the call captures.
pub(in crate::resolve) fn settled(
    captures: Option<&CallCaptures<'_>>,
    mut publication: crate::resolve::selected_result_publication::CompactSelectedResultPublication,
) -> crate::resolve::selected_result_publication::CompactSelectedResultPublication {
    if captures.is_some() {
        publication.remove_solver_local_captures();
    }
    publication
}

/// Whether any call argument's type has a projected classifier argument to capture.
pub(in crate::resolve) fn any_projected(
    arguments: &[crate::fir::ResolvedSigCallArgument<'_>],
) -> bool {
    arguments
        .iter()
        .any(|argument| is_projected(argument.ty.get()))
}

#[cfg(test)]
mod reduced_intersection_tests {
    use super::*;

    fn iterable() -> Ty {
        Ty::obj("kotlin/collections/Iterable")
    }

    fn collection() -> Ty {
        Ty::obj("kotlin/collections/Collection")
    }

    fn collection_below_iterable(sub: Ty, sup: Ty) -> bool {
        sub == sup || (sub == collection() && sup == iterable())
    }

    #[test]
    fn a_bound_below_the_others_is_what_the_intersection_approximates_to() {
        for bounds in [[iterable(), collection()], [collection(), iterable()]] {
            let reduced = reduced_intersection(&bounds, &collection_below_iterable);
            let TyKind::Intersection(parts) = reduced.kind() else {
                panic!("the declared bounds stay an intersection");
            };
            assert_eq!(parts.approximation(), Some(collection()));
        }
    }

    #[test]
    fn unrelated_bounds_keep_the_plain_intersection() {
        let bounds = [Ty::obj("kotlin/CharSequence"), Ty::obj("kotlin/Comparable")];
        let reduced = reduced_intersection(&bounds, &collection_below_iterable);
        assert_eq!(reduced, Ty::intersection(&bounds));
        let TyKind::Intersection(parts) = reduced.kind() else {
            panic!("unrelated bounds stay an intersection");
        };
        assert_eq!(parts.approximation(), None);
    }
}
