//! Pure application of normalized classifier parameters, bounds and use-site projections.

use crate::types::{Ty, TyKind};

/// Whether an application carries a decoder-placeholder star whose bound only its declaration knows.
pub(crate) fn has_placeholder_star(arguments: &[Ty]) -> bool {
    arguments.iter().copied().any(is_placeholder_star)
}

fn is_placeholder_star(argument: Ty) -> bool {
    matches!(argument.kind(), TyKind::StarProjection(inner) if inner == metadata_star_bound())
}

/// The nested type a decoder gives a star it read without one.
fn metadata_star_bound() -> Ty {
    Ty::nullable(Ty::obj("kotlin/Any"))
}

/// The arguments of an application of `classifier`, with every decoder-placeholder star replaced by
/// the star of its declared bound.
///
/// Kotlin metadata and JVM signatures record STAR without a nested type. Its readable type comes
/// from the corresponding declaration bound, specialized by the complete application. Reconstruct
/// it where declaration and application meet, for the members and for the supertypes alike, so a
/// supertype never sees the placeholder and rebuilds it from its own, wider bound. This also
/// handles dependent/F-bounds: `Rec<R, out T : Rec<R, T>>` applied as `Rec<*, *>` gives the second
/// star the readable bound `Rec<*, *>`, rather than the decoder placeholder `Any?`.
pub(crate) fn application_arguments_with_star_bounds(
    formals: &crate::types::TypeParameters<Vec<Vec<Ty>>>,
    arguments: &[Ty],
) -> Vec<Ty> {
    if !has_placeholder_star(arguments) {
        return arguments.to_vec();
    }
    let names = formals.type_params();
    let mut bindings = names
        .iter()
        .cloned()
        .zip(arguments.iter().copied())
        .collect::<crate::fx_hash::HashMap<_, _>>();
    // A bound names the formals it depends on at the application's arguments. A star already
    // reconstructed stands for its readable bound there, so `AbstractCoroutineContextKey<*, *>`
    // reads its second bound `B` as the first star's bound rather than the placeholder.
    let mut reconstructed = Vec::with_capacity(arguments.len());
    for (index, argument) in arguments.iter().copied().enumerate() {
        if !is_placeholder_star(argument) {
            reconstructed.push(argument);
            continue;
        }
        let upper_bound = formals
            .type_param_bounds()
            .get(index)
            .and_then(|bounds| bounds.first())
            .copied()
            .map(|bound| crate::types::ty_subst_keep_unbound(bound, &bindings))
            .unwrap_or_else(metadata_star_bound);
        // A bound that is itself an earlier star is that star: a star of a star adds nothing.
        let star = if matches!(upper_bound.kind(), TyKind::StarProjection(_)) {
            upper_bound
        } else {
            Ty::star_projection(upper_bound)
        };
        if let Some(name) = names.get(index) {
            bindings.insert(name.clone(), star);
        }
        reconstructed.push(star);
    }
    reconstructed
}

pub(crate) fn classifier_bindings(
    classifier: &crate::libraries::LibraryType,
    receiver: Ty,
) -> crate::types::TyParamBindings {
    let arguments =
        application_arguments_with_star_bounds(&classifier.type_parameters, receiver.type_args());
    let mut bindings: crate::types::TyParamBindings = classifier
        .type_params
        .iter()
        .map(crate::types::TyParamName::from)
        .zip(
            arguments
                .iter()
                .copied()
                .enumerate()
                .map(|(index, argument)| {
                    // Declaration-site variance makes the MATCHING use-site projection redundant:
                    // `interface List<out E>` means `List<out X>` — and so `List<*>` — simply is
                    // `List<X>`, so members see the plain argument and `List<*>.indexOf` takes
                    // `Any?`. An invariant classifier keeps the projection, which is what makes
                    // `MutableList<*>.add` collapse to `Nothing` and stay prohibited.
                    match (
                        classifier.type_param_variances.get(index).copied(),
                        argument.kind(),
                    ) {
                        (
                            Some(crate::types::TypeVariance::Out),
                            TyKind::OutProjection(inner) | TyKind::StarProjection(inner),
                        ) => inner,
                        (Some(crate::types::TypeVariance::In), TyKind::InProjection(inner)) => {
                            inner
                        }
                        _ => argument,
                    }
                }),
        )
        .collect();
    for (index, formal) in classifier.type_params.iter().enumerate() {
        let declared_non_null = classifier
            .type_param_bounds()
            .get(index)
            .and_then(|bounds| bounds.first())
            .is_some_and(|bound| !bound.upper_bound_admits_null());
        if declared_non_null {
            bindings.mark_declared_non_null(crate::types::TyParamName::from(formal));
        }
    }
    bindings
}

/// The declared upper bound carried by each classifier type-parameter occurrence.
///
/// JVM `Signature` parsing discovers a class's formal declarations separately from a member's type
/// uses. Until those two records are joined, a `TT;` use carries only the parser's temporary `Any`
/// placeholder. Substitution must consume the declaration bound instead: in particular, an unqualified
/// Java `T extends Object` is platform-nullable, while Kotlin `T & Any` intentionally carries a
/// non-null occurrence bound.
pub(crate) fn classifier_type_parameter_bounds(
    classifier: &crate::libraries::LibraryType,
) -> crate::types::TyParamBindings {
    classifier
        .type_params
        .iter()
        .enumerate()
        .map(|(index, formal)| {
            let bound = classifier
                .type_param_bounds()
                .get(index)
                .and_then(|bounds| bounds.first())
                .copied()
                .unwrap_or_else(|| Ty::nullable(Ty::obj("kotlin/Any")));
            (crate::types::TyParamName::from(formal), bound)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::TypeParameters;

    /// `class Key<B : Number, E : B>` applied as `Key<*, *>`: the second star reads its bound `B`
    /// at the first star's readable bound, not at the decoder placeholder.
    #[test]
    fn a_star_reads_a_bound_that_names_an_earlier_star_at_its_readable_bound() {
        let number = Ty::obj("kotlin/Number");
        let first = Ty::ty_param("B", number);
        let formals = TypeParameters::invariant(
            vec!["B".to_owned(), "E".to_owned()],
            vec![vec![number], vec![first]],
        );
        let placeholder = Ty::star_projection(metadata_star_bound());
        assert_eq!(
            application_arguments_with_star_bounds(&formals, &[placeholder, placeholder]),
            vec![Ty::star_projection(number), Ty::star_projection(number)]
        );
    }
}
