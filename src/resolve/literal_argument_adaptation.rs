//! Integer-literal adaptation of a call's inference evidence, shared by every callable family.

use super::*;
use crate::symbol_resolver::InferredCallBindings;

/// The inference evidence of one call after its literal arguments are adapted: the actuals the
/// solver consumes, the evidence of the non-literal arguments alone, and the type variables the
/// expected result fixes.
pub(super) struct AdaptedInferenceActuals {
    pub(super) actuals: Vec<(usize, Ty, bool)>,
    pub(super) preliminary: InferredCallBindings,
    pub(super) expected_literal_targets: Option<crate::symbol_resolver::GSigBinds>,
}

impl Checker<'_> {
    /// `inference_actuals` are `(argument, declaration parameter, inference type, whole array)`
    /// and `argument_kinds` the argument kinds by argument index.
    pub(super) fn adapt_literal_inference_actuals(
        &self,
        signature: &crate::libraries::GenericSig,
        inference_receiver: Option<Ty>,
        vararg_index: Option<usize>,
        expected: Option<Ty>,
        inference_actuals: &[(usize, usize, Ty, bool)],
        argument_kinds: &[CallArgKind],
    ) -> AdaptedInferenceActuals {
        let source = self.fed_source();
        // Kotlin integer literals are adaptable constraints, not fixed primitive types. Let
        // non-literal arguments solve first; when they already fix every formal touched by a
        // literal to a representable type, the literal adds no competing lower bound. Thus the
        // `0` in `foldl(0) { _, acc: Long -> ... }` conforms to `A = Long` instead of widening
        // the lambda's independent `A = Long` constraint with a premature `A = Int` to `Any`.
        // With no other evidence the literal remains in the ordinary solver and still infers
        // `Int` for calls such as `identity(0)`.
        let preliminary =
            crate::symbol_resolver::infer_generic_call_constraints_with_receiver_from_symbols(
                &source,
                signature,
                inference_receiver,
                inference_actuals.iter().filter_map(
                    |&(argument, parameter, actual, whole_array)| {
                        (!matches!(
                            argument_kinds[argument],
                            CallArgKind::IntegerLiteral { .. }
                                | CallArgKind::CollectionLiteral { .. }
                        ))
                        .then_some((parameter, actual, whole_array))
                    },
                ),
                vararg_index,
            );
        let expected_literal_targets = expected.and_then(|expected| {
            crate::symbol_resolver::infer_generic_return_bindings_from_symbols(
                &source,
                signature,
                expected,
                |actual, bound| self.receiver_is_assignable(actual, bound),
            )
        });
        let adapted_inference_actuals = inference_actuals
            .iter()
            .filter_map(|&(argument, parameter, actual, whole_array)| {
                let mut actual = (parameter, actual, whole_array);
                let kind = match argument_kinds[argument].clone() {
                    CallArgKind::IntegerLiteral { ty, constant } => CallArgKind::integer_constant(
                        self.integer_literal_semantic_type(ty),
                        constant,
                    ),
                    kind => kind,
                };
                if matches!(kind, CallArgKind::CollectionLiteral { .. }) {
                    // A collection literal is built from the type its parameter ends up with,
                    // so its expectation-free `List<T>` reading is evidence only for a formal
                    // nothing else constrains: `select(mutableSetOf<Int>(), [1])` is a
                    // `MutableSet<Int>`, not the `Collection<Int>` joined with that reading.
                    let literal =
                        crate::symbol_resolver::infer_generic_call_constraints_from_symbols(
                            &source,
                            signature,
                            [actual],
                            vararg_index,
                        );
                    let constrained_elsewhere = !literal.bindings.is_empty()
                        && literal
                            .bindings
                            .keys()
                            .all(|formal| preliminary.bindings.contains_key(formal));
                    return (!constrained_elsewhere).then_some(actual);
                }
                if !matches!(kind, CallArgKind::IntegerLiteral { .. }) {
                    return Some(actual);
                }
                let literal = crate::symbol_resolver::infer_generic_call_constraints_from_symbols(
                    &source,
                    signature,
                    [actual],
                    vararg_index,
                );
                let adapts_to = |target: Ty| {
                    kind.adapts_integer_literal_to(self.integer_literal_semantic_type(target))
                };
                if crate::symbol_resolver::integer_literal_adapts_to_existing_bindings(
                    &source,
                    signature,
                    actual,
                    vararg_index,
                    &preliminary.bindings,
                    adapts_to,
                ) {
                    return None;
                }
                // The literal is an adaptable lower bound, not a fixed `Int`/`UInt`: when the
                // result expectation bounds its formal by a type the literal adapts to
                // (`List<UShort?>`, `Array<Short?>`), it constrains the formal as that type,
                // joining the other evidence (`null`) under the same expected upper bound.
                let expected_target = literal.bindings.keys().find_map(|formal| {
                    expected_literal_targets
                        .as_ref()
                        .and_then(|targets| targets.get(formal))
                        .copied()
                        .filter(|&target| adapts_to(target.non_null()))
                });
                let contextual_target = expected_target
                    .filter(|_| literal.bindings.len() == 1)
                    .or_else(|| {
                        crate::symbol_resolver::integer_literal_upper_bound_target(
                            &source,
                            signature,
                            actual,
                            vararg_index,
                            &preliminary,
                            adapts_to,
                        )
                    });
                if let Some(target) = contextual_target {
                    actual.1 = self.integer_literal_semantic_type(target.non_null());
                    return Some(actual);
                }
                // When a literal is the only evidence for a directly declared type
                // parameter, its scalar upper bound is its contextual type. This keeps
                // `f(1u)` at `T = UByte` for `<T : UByte>` while an unbounded
                // `identity(1u)` still takes the ordinary `T = UInt` path. Library
                // signatures may expose the bound as its reference classifier, so ask the
                // semantic platform for the equivalent value form before testing the
                // literal range and feeding the constraint solver.
                let mut declared = signature.params[actual.0];
                if vararg_index == Some(actual.0) && !actual.2 {
                    declared = declared.array_read_elem().unwrap_or(declared);
                }
                let mut bounded = declared.non_null();
                while let TyKind::TyParam(_, bound) | TyKind::Var(_, bound) = bounded.kind() {
                    let value_bound = self.integer_literal_semantic_type(bound);
                    if kind.adapts_integer_literal_to(value_bound) {
                        actual.1 = value_bound;
                        break;
                    }
                    bounded = bound.non_null();
                }
                Some(actual)
            })
            .collect::<Vec<_>>();
        AdaptedInferenceActuals {
            actuals: adapted_inference_actuals,
            preliminary,
            expected_literal_targets,
        }
    }
}
