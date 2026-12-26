//! The parameter types a selected generic call gives its arguments before its postponed
//! arguments are shaped: explicit type arguments first, then the evidence its typed arguments give.
//! Every callee family (top-level, classifier-associated) contextualizes its arguments this way.

use super::selected_call_instantiation::unwrap_bare_formal_bound;
use super::{infer_generic_call_bindings_from_symbols, seeded_gsig_binds, CallArgKind};
use crate::fir::IntegerLiteralBounds;
use crate::integer_constant::IntegerConstant;
use crate::libraries::{FunctionInfo, GenericSig};
use crate::symbol_source::SymbolSource;
use crate::types::{Ty, TyKind, TyParamName};

impl super::SymbolResolver<'_> {
    /// `selected`'s semantic value parameters under its explicit `type_arguments` and the bindings
    /// its typed arguments `kinds` infer, except through an `@NoInfer` parameter; a variable nothing
    /// binds stays open. `None` for a non-generic callable. `beside_callable_reference` is whether
    /// a callable-reference argument sits among them.
    pub(crate) fn contextual_call_parameters(
        &self,
        selected: &FunctionInfo,
        kinds: &[CallArgKind],
        type_arguments: &[Ty],
        beside_callable_reference: bool,
        expected: Option<Ty>,
    ) -> Option<Vec<Ty>> {
        contextual_call_parameters(
            &self.src,
            selected,
            kinds,
            type_arguments,
            beside_callable_reference,
            expected,
        )
    }
}

/// `selected`'s semantic value parameters under its explicit `type_arguments` and the bindings its
/// typed arguments `kinds` infer, except through an `@NoInfer` parameter; a variable nothing binds
/// stays open. `None` for a non-generic callable. `beside_callable_reference` is whether a
/// callable-reference argument sits among them.
pub(crate) fn contextual_call_parameters(
    source: &dyn SymbolSource,
    selected: &FunctionInfo,
    kinds: &[CallArgKind],
    type_arguments: &[Ty],
    beside_callable_reference: bool,
    expected: Option<Ty>,
) -> Option<Vec<Ty>> {
    let generic = selected.generic_sig.as_ref()?;
    let mut bindings = seeded_gsig_binds(generic, type_arguments);
    let inferred = infer_generic_call_bindings_from_symbols(
        source,
        generic,
        typed_argument_evidence(source, kinds, generic, beside_callable_reference).filter(
            |&(parameter, _, _)| {
                selected
                    .call_sig
                    .parameter_contributes_to_inference(parameter)
            },
        ),
        selected.call_sig.vararg_index,
    );
    for (parameter, actual) in inferred {
        bindings.entry(parameter).or_insert(actual);
    }
    // A variable no typed argument binds is fixed by the type the call's result is expected to
    // have (`sortedWith(compareBy { it.id })` gives `compareBy` its `T` from the comparator).
    if let Some(expected) = expected {
        let from_expected = super::infer_generic_return_bindings_from_symbols(
            source,
            generic,
            expected,
            |actual, bound| super::resolution_subtype(source, actual, bound),
        );
        for (parameter, actual) in from_expected.into_iter().flatten() {
            bindings.entry(parameter).or_insert(actual);
        }
    }
    Some(
        selected
            .semantic_params()
            .iter()
            .map(|parameter| {
                // An unbound bare formal (`destination: C` with `C : MutableCollection<in String>`)
                // shapes a nested generic call through its bound, as for a receiver call.
                let shaped =
                    unwrap_bare_formal_bound(*parameter, generic, &bindings).unwrap_or(*parameter);
                super::ty_subst_keep_unbound(shaped, &bindings)
            })
            .collect(),
    )
}

/// The evidence a mapped call's typed arguments give its type variables before its postponed
/// arguments are shaped, as `(parameter, type, spread)`. A callable-reference argument constrains
/// those variables too, so beside one an integer literal stays soft: in `choose(1, Receiver::pick)`
/// the reference may fix `T = Byte`, which the literal `1` then adapts to.
fn typed_argument_evidence<'a>(
    source: &'a dyn SymbolSource,
    kinds: &'a [CallArgKind],
    generic: &'a GenericSig,
    beside_callable_reference: bool,
) -> impl Iterator<Item = (usize, Ty, bool)> + 'a {
    kinds
        .iter()
        .enumerate()
        .filter_map(move |(parameter, argument)| {
            let declared = generic.params.get(parameter).copied().unwrap_or(Ty::Error);
            let soft_literal = beside_callable_reference
                && argument.is_integer_literal()
                && crate::types::ty_mentions_param(declared, &generic.formals);
            (argument.ty() != Ty::Error && !argument.is_omitted_default() && !soft_literal)
                .then_some((
                    parameter,
                    argument.inference_type(source, declared),
                    argument.is_spread(),
                ))
        })
}

/// Lower bounds that integer-literal arguments impose on `selected`'s open formal type parameters.
///
/// Only parameter positions that contribute to generic inference participate, and multiple integer
/// literals mapped to the same formal accumulate together so a callable-reference candidate is
/// admitted only when it accepts every constant magnitude.
pub(crate) fn integer_literal_lower_bounds_beside(
    selected: &FunctionInfo,
    kinds: &[CallArgKind],
    beside_reference: bool,
) -> IntegerLiteralBounds {
    if beside_reference {
        integer_literal_lower_bounds(selected, kinds)
    } else {
        IntegerLiteralBounds::EMPTY
    }
}

fn integer_literal_lower_bounds(
    selected: &FunctionInfo,
    kinds: &[CallArgKind],
) -> IntegerLiteralBounds {
    let Some(generic) = selected.generic_sig.as_ref() else {
        return IntegerLiteralBounds::EMPTY;
    };
    let mut bounds: Vec<(TyParamName, Vec<IntegerConstant>)> = Vec::new();
    for (parameter, argument) in kinds.iter().enumerate() {
        let CallArgKind::IntegerLiteral { constant, .. } = *argument else {
            continue;
        };
        let slot = match selected.call_sig.vararg_index {
            Some(vararg) if parameter >= vararg => vararg,
            _ => parameter,
        };
        if !selected.call_sig.parameter_contributes_to_inference(slot) {
            continue;
        }
        let Some(mut declared) = generic.params.get(slot).copied() else {
            continue;
        };
        if selected.call_sig.vararg_index == Some(slot) {
            declared = declared.array_elem().unwrap_or(declared);
        }
        let TyKind::TyParam(formal, _) = declared.non_null().kind() else {
            continue;
        };
        if !generic.formals.contains(&formal) {
            continue;
        }
        if let Some((_, existing)) = bounds.iter_mut().find(|(name, _)| *name == formal) {
            existing.push(constant);
        } else {
            bounds.push((formal, vec![constant]));
        }
    }
    if bounds.is_empty() {
        IntegerLiteralBounds::EMPTY
    } else {
        IntegerLiteralBounds::new(bounds)
    }
}

/// Whether a callable-reference candidate parameter `target` satisfies the integer-literal lower
/// bounds recorded on the enclosing call's formal `formal` (`expected`).
pub(crate) fn integer_literal_bound_fits(
    expected: Ty,
    formal: TyParamName,
    target: Ty,
    bounds: &IntegerLiteralBounds,
    mut is_subtype: impl FnMut(Ty, Ty) -> bool,
) -> bool {
    let Some(constants) = bounds.constants_for(&formal) else {
        return true;
    };
    if expected.is_nullable() && !target.is_nullable() {
        return false;
    }
    let target_non_null = target.non_null();
    if target_non_null == expected.non_null() {
        return true;
    }
    constants
        .iter()
        .all(|constant| constant.fits(target_non_null) || is_subtype(constant.natural_ty(), target))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::libraries::{CallSig, FnKind, GenericReturnPolicy, GenericSig, LibraryCallable};

    fn generic_callee(
        formals: Vec<TyParamName>,
        params: Vec<Ty>,
        vararg_index: Option<usize>,
    ) -> FunctionInfo {
        let mut info = FunctionInfo::plain(
            FnKind::TopLevel,
            None,
            LibraryCallable::library(
                "fixture/TestKt",
                "choose",
                params.clone(),
                Ty::String,
                Ty::String,
                "(Ljava/lang/Object;Lkotlin/jvm/functions/Function1;)Ljava/lang/String;",
            ),
        );
        info.call_sig = CallSig {
            required: params.len(),
            vararg: vararg_index.is_some(),
            vararg_index,
            ..Default::default()
        };
        let formal_bounds = vec![Vec::new(); formals.len()];
        info.generic_sig = Some(GenericSig {
            formals,
            formal_bounds,
            receiver: None,
            params,
            ret: Ty::String,
            return_policy: GenericReturnPolicy::Exact,
        });
        info
    }

    fn number_like_subtype(sub: Ty, sup: Ty) -> bool {
        sub == sup
            || (sup.is_nullable() && sub == sup.non_null())
            || (matches!(sub, Ty::Int | Ty::Byte | Ty::Short | Ty::Long)
                && sup.non_null() == Ty::obj("kotlin/Number"))
            || sup.non_null() == Ty::obj("kotlin/Any")
    }

    #[test]
    fn signed_and_unsigned_literal_bounds_gate_candidate_parameter_types() {
        let t_name = TyParamName::from("T");
        let t_ty = Ty::ty_param("T", Ty::nullable(Ty::obj("kotlin/Any")));
        let callee = generic_callee(
            vec![t_name],
            vec![t_ty, Ty::fun(vec![t_ty], Ty::String)],
            None,
        );

        let small_signed = integer_literal_lower_bounds(
            &callee,
            &[CallArgKind::IntegerLiteral {
                ty: Ty::Int,
                constant: IntegerConstant::Signed(1),
            }],
        );
        assert!(integer_literal_bound_fits(
            t_ty,
            t_name,
            Ty::Byte,
            &small_signed,
            number_like_subtype
        ));
        assert!(integer_literal_bound_fits(
            t_ty,
            t_name,
            Ty::obj("kotlin/Number"),
            &small_signed,
            number_like_subtype
        ));
        assert!(!integer_literal_bound_fits(
            t_ty,
            t_name,
            Ty::String,
            &small_signed,
            number_like_subtype
        ));
        assert!(!integer_literal_bound_fits(
            t_ty,
            t_name,
            Ty::UByte,
            &small_signed,
            number_like_subtype
        ));

        let large_signed = integer_literal_lower_bounds(
            &callee,
            &[CallArgKind::IntegerLiteral {
                ty: Ty::Int,
                constant: IntegerConstant::Signed(200),
            }],
        );
        assert!(!integer_literal_bound_fits(
            t_ty,
            t_name,
            Ty::Byte,
            &large_signed,
            number_like_subtype
        ));
        assert!(integer_literal_bound_fits(
            t_ty,
            t_name,
            Ty::Short,
            &large_signed,
            number_like_subtype
        ));

        let unsigned_small = integer_literal_lower_bounds(
            &callee,
            &[CallArgKind::IntegerLiteral {
                ty: Ty::UInt,
                constant: IntegerConstant::Unsigned(1),
            }],
        );
        assert!(integer_literal_bound_fits(
            t_ty,
            t_name,
            Ty::UByte,
            &unsigned_small,
            number_like_subtype
        ));
        assert!(!integer_literal_bound_fits(
            t_ty,
            t_name,
            Ty::Byte,
            &unsigned_small,
            number_like_subtype
        ));
    }

    #[test]
    fn non_literal_constant_variants_and_multiple_literals_and_nullability_behave_accurately() {
        let t_name = TyParamName::from("T");
        let t_ty = Ty::ty_param("T", Ty::nullable(Ty::obj("kotlin/Any")));
        let callee = generic_callee(
            vec![t_name],
            vec![Ty::array(t_ty), Ty::fun(vec![t_ty], Ty::String)],
            Some(0),
        );

        let multi = integer_literal_lower_bounds(
            &callee,
            &[
                CallArgKind::IntegerLiteral {
                    ty: Ty::Int,
                    constant: IntegerConstant::Signed(1),
                },
                CallArgKind::IntegerLiteral {
                    ty: Ty::Int,
                    constant: IntegerConstant::Signed(200),
                },
            ],
        );
        assert!(!integer_literal_bound_fits(
            t_ty,
            t_name,
            Ty::Byte,
            &multi,
            number_like_subtype
        ));
        assert!(integer_literal_bound_fits(
            t_ty,
            t_name,
            Ty::Short,
            &multi,
            number_like_subtype
        ));

        for variant in [
            IntegerConstant::DivisionByZero,
            IntegerConstant::ExplicitCall,
        ] {
            let bounds = integer_literal_lower_bounds(
                &callee,
                &[CallArgKind::IntegerLiteral {
                    ty: Ty::Int,
                    constant: variant,
                }],
            );
            assert!(!integer_literal_bound_fits(
                t_ty,
                t_name,
                Ty::Byte,
                &bounds,
                number_like_subtype
            ));
            assert!(!integer_literal_bound_fits(
                t_ty,
                t_name,
                Ty::Short,
                &bounds,
                number_like_subtype
            ));
            assert!(integer_literal_bound_fits(
                t_ty,
                t_name,
                Ty::Int,
                &bounds,
                number_like_subtype
            ));
            assert!(integer_literal_bound_fits(
                t_ty,
                t_name,
                Ty::Long,
                &bounds,
                number_like_subtype
            ));
            assert!(integer_literal_bound_fits(
                t_ty,
                t_name,
                Ty::obj("kotlin/Number"),
                &bounds,
                number_like_subtype
            ));
        }

        let bounds = integer_literal_lower_bounds(
            &callee,
            &[CallArgKind::IntegerLiteral {
                ty: Ty::Int,
                constant: IntegerConstant::Signed(1),
            }],
        );
        assert!(!integer_literal_bound_fits(
            Ty::nullable(t_ty),
            t_name,
            Ty::Byte,
            &bounds,
            number_like_subtype
        ));
        assert!(integer_literal_bound_fits(
            Ty::nullable(t_ty),
            t_name,
            Ty::nullable(Ty::Byte),
            &bounds,
            number_like_subtype
        ));
    }
}
