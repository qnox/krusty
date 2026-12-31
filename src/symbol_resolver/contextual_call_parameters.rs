//! The parameter types a selected generic call gives its arguments before its postponed
//! arguments are shaped: explicit type arguments first, then the evidence its typed arguments give.
//! Every callee family (top-level, classifier-associated) contextualizes its arguments this way.

use super::selected_call_instantiation::unwrap_bare_formal_bound;
use super::{infer_generic_call_bindings_from_symbols, seeded_gsig_binds, CallArgKind};
use crate::libraries::{FunctionInfo, GenericSig};
use crate::symbol_source::SymbolSource;
use crate::types::Ty;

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
