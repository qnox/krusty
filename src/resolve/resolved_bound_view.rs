//! The type-parameter view of a declaration built from its resolved bounds: each parameter's
//! primary bound, with a bound that names another parameter followed through to that parameter's
//! own bound, and the bounds it inherits through such a chain.

use crate::types::{Ty, TyKind};

use super::TParams;

/// Declared bounds resolved while every parameter of their declaration was still unbounded, with
/// each parameter reference then carrying that parameter's own first bound. A recursive bound such
/// as `T : Comparable<T>` is so unfolded exactly once, the same wherever the declaration is bound.
pub(super) fn unfold_declared_bounds(identities: &[&str], bounds: &[Vec<Ty>]) -> Vec<Vec<Ty>> {
    let implicit = Ty::nullable(Ty::obj_name(crate::types::wk::any()));
    let primary = identities
        .iter()
        .zip(bounds)
        .map(|(&identity, bounds)| {
            (
                crate::types::TyParamName::from(identity),
                bounds.first().copied().unwrap_or(implicit),
            )
        })
        .collect::<crate::types::TyParamBindings>();
    bounds
        .iter()
        .map(|bounds| {
            bounds
                .iter()
                .map(|&bound| crate::types::ty_with_transitive_param_bounds(bound, &primary))
                .collect()
        })
        .collect()
}

/// `provisional`'s parameters with no bound of their own, the view written bounds resolve in.
pub(super) fn unbounded_parameters(declared_names: &[String], provisional: &TParams) -> TParams {
    let any = Ty::nullable(Ty::obj_name(crate::types::wk::any()));
    let mut unbounded = provisional.clone();
    for name in declared_names {
        if let Some(identity) = provisional.bound(name).ty_param_name() {
            unbounded.insert_binding(name, Ty::ty_param(identity, any), Vec::new());
        }
    }
    unbounded
}

/// `resolved_bounds`, each written for the parameter it names, unfolded once. A `cyclic` bound
/// stands for no bound.
pub(super) fn unfold_resolved_bounds(
    declared_names: &[String],
    identities: &[&str],
    resolved_bounds: Vec<(String, Ty)>,
    cyclic: impl IntoIterator<Item = bool>,
) -> Vec<(String, Ty)> {
    let implicit = Ty::nullable(Ty::obj_name(crate::types::wk::any()));
    let mut declared = vec![Vec::new(); identities.len()];
    let mut ordinals = Vec::with_capacity(resolved_bounds.len());
    let mut kept = Vec::with_capacity(resolved_bounds.len());
    for ((owner, bound), cyclic) in resolved_bounds.into_iter().zip(cyclic) {
        let bound = if cyclic { implicit } else { bound };
        let parameter = declared_names.iter().position(|name| *name == owner);
        ordinals.push(parameter.map(|parameter| (parameter, declared[parameter].len())));
        if let Some(parameter) = parameter {
            declared[parameter].push(bound);
        }
        kept.push((owner, bound));
    }
    let unfolded = unfold_declared_bounds(identities, &declared);
    for ((_, bound), ordinal) in kept.iter_mut().zip(ordinals) {
        if let Some((parameter, ordinal)) = ordinal {
            *bound = unfolded[parameter][ordinal];
        }
    }
    kept
}

pub(super) fn symbolic_from_resolved_bounds(
    declared_names: &[String],
    provisional: &TParams,
    resolved_bounds: &[(String, Ty)],
) -> TParams {
    let implicit = Ty::nullable(Ty::obj_name(crate::types::wk::any()));
    let direct = resolved_bounds.iter().fold(
        crate::fx_hash::HashMap::<&str, Vec<Ty>>::default(),
        |mut direct, (owner, bound)| {
            direct.entry(owner).or_default().push(*bound);
            direct
        },
    );
    let source_by_semantic = declared_names
        .iter()
        .filter_map(|source| {
            provisional
                .bound(source)
                .ty_param_name()
                .map(|semantic| (semantic, source.as_str()))
        })
        .collect::<crate::fx_hash::HashMap<_, _>>();

    fn parameter_reference(
        semantic: &'static str,
        resolved_upper_bound: Ty,
        direct: &crate::fx_hash::HashMap<&str, Vec<Ty>>,
        source_by_semantic: &crate::fx_hash::HashMap<&'static str, &str>,
        visiting: &mut crate::fx_hash::HashSet<&'static str>,
        implicit: Ty,
    ) -> Ty {
        let Some(source) = source_by_semantic.get(semantic) else {
            return Ty::ty_param(semantic, resolved_upper_bound);
        };
        if !visiting.insert(semantic) {
            return Ty::ty_param(semantic, implicit);
        }
        let bound = direct
            .get(source)
            .and_then(|bounds| bounds.first())
            .copied()
            .map(|bound| match bound.kind() {
                TyKind::TyParam(next, upper_bound) | TyKind::Var(next, upper_bound) => {
                    parameter_reference(
                        next.as_str(),
                        upper_bound,
                        direct,
                        source_by_semantic,
                        visiting,
                        implicit,
                    )
                }
                _ => bound,
            })
            .unwrap_or(resolved_upper_bound);
        let bound = if !resolved_upper_bound.upper_bound_admits_null() {
            bound.definitely_non_null()
        } else {
            bound
        };
        visiting.remove(semantic);
        Ty::ty_param(semantic, bound)
    }

    fn inherited_bounds(
        source: &str,
        direct: &crate::fx_hash::HashMap<&str, Vec<Ty>>,
        source_by_semantic: &crate::fx_hash::HashMap<&'static str, &str>,
        visiting: &mut crate::fx_hash::HashSet<String>,
        tighten_non_null: bool,
        inherited: &mut Vec<Ty>,
    ) {
        if !visiting.insert(source.to_owned()) {
            return;
        }
        for bound in direct.get(source).into_iter().flatten() {
            let bound_non_null = tighten_non_null || !bound.upper_bound_admits_null();
            if let TyKind::TyParam(semantic, _) | TyKind::Var(semantic, _) = bound.kind() {
                if let Some(source) = source_by_semantic.get(semantic.as_str()) {
                    inherited_bounds(
                        source,
                        direct,
                        source_by_semantic,
                        visiting,
                        bound_non_null,
                        inherited,
                    );
                    continue;
                }
            }
            let bound = if bound_non_null {
                bound.definitely_non_null()
            } else {
                *bound
            };
            if !inherited.contains(&bound) {
                inherited.push(bound);
            }
        }
        visiting.remove(source);
    }

    let mut symbolic = TParams::default();
    for name in declared_names {
        let semantic = provisional
            .bound(name)
            .ty_param_name()
            .expect("provisional declaration type parameter must retain its semantic identity");
        let declared = direct.get(name.as_str()).map(Vec::as_slice).unwrap_or(&[]);
        let primary = declared.first().copied().unwrap_or(implicit);
        let primary = match primary.kind() {
            TyKind::TyParam(parameter, upper_bound) | TyKind::Var(parameter, upper_bound) => {
                parameter_reference(
                    parameter.as_str(),
                    upper_bound,
                    &direct,
                    &source_by_semantic,
                    &mut crate::fx_hash::HashSet::default(),
                    implicit,
                )
            }
            _ => primary,
        };
        let mut extra = declared.iter().copied().skip(1).collect::<Vec<_>>();
        for bound in declared {
            let (TyKind::TyParam(parameter, _) | TyKind::Var(parameter, _)) = bound.kind() else {
                continue;
            };
            let Some(source) = source_by_semantic.get(parameter.as_str()) else {
                continue;
            };
            let mut inherited = Vec::new();
            inherited_bounds(
                source,
                &direct,
                &source_by_semantic,
                &mut crate::fx_hash::HashSet::default(),
                !bound.upper_bound_admits_null(),
                &mut inherited,
            );
            for bound in inherited {
                if bound != primary && !extra.contains(&bound) {
                    extra.push(bound);
                }
            }
        }
        symbolic.insert_binding(name, Ty::ty_param(semantic, primary), extra);
    }
    symbolic
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolved_bare_parameter_bound_keeps_the_inherited_intersection() {
        let implicit = Ty::nullable(Ty::obj_name(crate::types::wk::any()));
        let t = crate::types::intern("test.T");
        let x = crate::types::intern("test.X");
        let a = Ty::obj("test/A");
        let b = Ty::obj("test/B");
        let mut provisional = super::super::TParams::default();
        provisional.insert_binding("T", Ty::ty_param(t, implicit), Vec::new());
        provisional.insert_binding("X", Ty::ty_param(x, implicit), Vec::new());
        let resolved = vec![
            ("T".to_string(), Ty::ty_param(x, implicit)),
            ("X".to_string(), a),
            ("X".to_string(), b),
        ];

        let symbolic = symbolic_from_resolved_bounds(
            &["T".to_string(), "X".to_string()],
            &provisional,
            &resolved,
        );

        assert_eq!(symbolic.bound("T"), Ty::ty_param(t, Ty::ty_param(x, a)));
        assert_eq!(symbolic.extra_bounds_of("T"), vec![a, b]);
        assert_eq!(symbolic.extra_bounds_of("X"), vec![b]);
    }

    #[test]
    fn resolved_enclosing_parameter_bound_keeps_its_resolved_upper_bound() {
        let implicit = Ty::nullable(Ty::obj_name(crate::types::wk::any()));
        let own = crate::types::intern("test.S");
        let outer = crate::types::intern("test.OuterT");
        let outer_bound = Ty::obj("test/OuterBound");
        let mut provisional = super::super::TParams::default();
        provisional.insert_binding("S", Ty::ty_param(own, implicit), Vec::new());

        let symbolic = symbolic_from_resolved_bounds(
            &["S".to_string()],
            &provisional,
            &[("S".to_string(), Ty::ty_param(outer, outer_bound))],
        );

        assert_eq!(
            symbolic.bound("S"),
            Ty::ty_param(own, Ty::ty_param(outer, outer_bound))
        );
        assert!(symbolic.extra_bounds_of("S").is_empty());
    }

    #[test]
    fn resolved_dnn_and_chained_parameter_bounds_stay_non_null() {
        let implicit = Ty::nullable(Ty::obj_name(crate::types::wk::any()));
        let t = crate::types::intern("test.T");
        let u = crate::types::intern("test.U");
        let v = crate::types::intern("test.V");
        let char_seq = Ty::nullable(Ty::obj("kotlin/CharSequence"));
        let runnable = Ty::nullable(Ty::obj("java/lang/Runnable"));
        let mut provisional = super::super::TParams::default();
        provisional.insert_binding("T", Ty::ty_param(t, implicit), Vec::new());
        provisional.insert_binding("U", Ty::ty_param(u, implicit), Vec::new());
        provisional.insert_binding("V", Ty::ty_param(v, implicit), Vec::new());
        let resolved = vec![
            ("T".to_string(), char_seq),
            ("T".to_string(), runnable),
            (
                "U".to_string(),
                Ty::ty_param(t, char_seq).definitely_non_null(),
            ),
            ("V".to_string(), Ty::ty_param(u, implicit)),
        ];

        let symbolic = symbolic_from_resolved_bounds(
            &["T".to_string(), "U".to_string(), "V".to_string()],
            &provisional,
            &resolved,
        );

        assert!(symbolic.bound("T").upper_bound_admits_null());
        assert!(!symbolic.bound("U").upper_bound_admits_null());
        assert!(!symbolic.bound("V").upper_bound_admits_null());
        assert_eq!(
            symbolic.extra_bounds_of("U"),
            vec![
                char_seq.definitely_non_null(),
                runnable.definitely_non_null()
            ]
        );
        assert_eq!(
            symbolic.extra_bounds_of("V"),
            vec![
                char_seq.definitely_non_null(),
                runnable.definitely_non_null()
            ]
        );
    }
}
