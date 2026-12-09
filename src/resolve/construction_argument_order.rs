//! The order in which a constructor call's arguments are typed.

use super::*;

/// The order a construction's arguments are typed in: every CONTEXTUAL (lambda) argument after the
/// arguments that can bind the type parameters ITS OWN parameters mention.
///
/// `Store(toRoot = { list -> … }, toDomain = { dto -> … }, …)` writes the two lambdas in the order
/// that does not work: `toRoot: (DOMAIN) -> ROOT` can only be checked once `DOMAIN` is known, and
/// `DOMAIN` appears nowhere but the RESULT of `toDomain`. Source order would type `list` as the
/// erased bound and lose the body. Lambdas whose inputs never become known keep source order, so
/// this only ever moves an argument that had something to gain.
pub(super) fn construction_argument_typing_order(
    is_lambda: &[bool],
    symbolic: &[Option<Ty>],
) -> Vec<usize> {
    let names_of = |slot: usize, inputs_only: bool| {
        let mut names = Vec::new();
        if let Some(shape) = symbolic.get(slot).copied().flatten() {
            match shape.kind() {
                TyKind::Fun(signature) if inputs_only => {
                    for &parameter in &signature.params {
                        ty_param_names_into(parameter, &mut names);
                    }
                }
                _ => ty_param_names_into(shape, &mut names),
            }
        }
        names
    };
    let mut ordered: Vec<usize> = (0..is_lambda.len()).filter(|&i| !is_lambda[i]).collect();
    let mut covered: crate::fx_hash::HashSet<&'static str> = ordered
        .iter()
        .flat_map(|&slot| names_of(slot, false))
        .collect();
    let mut remaining: Vec<usize> = (0..is_lambda.len()).filter(|&i| is_lambda[i]).collect();
    while let Some(position) = remaining.iter().position(|&slot| {
        names_of(slot, true)
            .iter()
            .all(|name| covered.contains(name))
    }) {
        let slot = remaining.remove(position);
        covered.extend(names_of(slot, false));
        ordered.push(slot);
    }
    ordered.extend(remaining);
    ordered
}
