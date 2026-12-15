//! Outcome evaluation and selection across mapped top-level callable families.
//!
//! When source arguments can map onto different parameter slots across overloads of a top-level
//! name (for example a trailing lambda filling `block` directly, after a defaulted parameter, or
//! after an empty vararg), each candidate group sharing a slot mapping forms one
//! [`MappedTopLevelFamily`]. Evaluating each family distinguishes genuine non-applicability
//! (ruled out by its non-postponed typed arguments alone) from an undecided family (ambiguous or
//! dependent on a postponed argument) and from internal bridge/parameter mismatches. Only
//! inapplicable families are skipped; any undecided or internally mismatched family keeps the
//! overall call shape undecided.

use super::scope_level_callables::same_callable_declaration;
use super::top_level_selection::TopLevelSelectionError;
use super::*;

/// One top-level candidate family grouped by a shared parameter-slot mapping.
pub(crate) struct MappedTopLevelFamily {
    pub(crate) candidates: Vec<FunctionInfo>,
    pub(crate) kinds: Vec<CallArgKind>,
    pub(crate) slots: Vec<Option<usize>>,
}

/// The selected declaration and its specialized value-parameter types for one mapped family.
pub(crate) struct MappedTopLevelSelection {
    pub(crate) selected: FunctionInfo,
    pub(crate) value_parameters: Vec<Ty>,
    pub(crate) kinds: Vec<CallArgKind>,
    pub(crate) slots: Vec<Option<usize>>,
}

impl MappedTopLevelSelection {
    /// The parameter type each source argument is passed to. Candidates that agree on these are
    /// equally specific, so only the default-argument tie-break can separate them.
    fn argument_parameters(&self, argument_count: usize) -> Vec<Option<Ty>> {
        (0..argument_count)
            .map(|source| {
                let parameter = self.slots.iter().position(|slot| *slot == Some(source))?;
                self.value_parameters.get(parameter).copied()
            })
            .collect()
    }
}

/// The outcome of evaluating one mapped top-level family under a call's source arguments.
pub(crate) enum MappedFamilyOutcome {
    Selected(Box<MappedTopLevelSelection>),
    Inapplicable,
    Undecided,
    InternalMismatch,
}

impl SymbolResolver<'_> {
    /// Evaluate one mapped top-level family, separating typed-argument non-applicability from
    /// postponed-argument uncertainty, ambiguity, and internal realization mismatches.
    pub(crate) fn evaluate_mapped_family(
        &self,
        spelling: &str,
        family: &MappedTopLevelFamily,
        type_arguments: &[Ty],
    ) -> MappedFamilyOutcome {
        let (selected, value_parameters) = match self.resolve_top_level_candidates_checked(
            spelling,
            family.candidates.clone(),
            FamilyArguments::Shared(&family.kinds),
            type_arguments,
            None,
            false,
        ) {
            Ok(TopLevelSelection::Selected((selected, _))) => {
                let parameters =
                    specialized_function_params(&selected, &family.kinds, type_arguments);
                let Some(value_parameters) = parameters.get(selected.context_count..) else {
                    return MappedFamilyOutcome::InternalMismatch;
                };
                (selected, value_parameters.to_vec())
            }
            Ok(TopLevelSelection::None) => {
                return if self.family_admits_typed_arguments(
                    spelling,
                    &family.candidates,
                    &family.kinds,
                    type_arguments,
                ) {
                    MappedFamilyOutcome::Undecided
                } else {
                    MappedFamilyOutcome::Inapplicable
                };
            }
            Ok(TopLevelSelection::Ambiguous(tied)) => {
                let Some((selected, value_parameters)) =
                    super::postponed_lambda_selection::provisional_lambda_result_refinement(
                        &tied,
                        &family.kinds,
                        type_arguments,
                    )
                else {
                    return MappedFamilyOutcome::Undecided;
                };
                (selected, value_parameters)
            }
            Err(TopLevelSelectionError::UnpairedDefaultBridge) => {
                return MappedFamilyOutcome::InternalMismatch;
            }
        };
        MappedFamilyOutcome::Selected(Box::new(MappedTopLevelSelection {
            selected,
            value_parameters,
            kinds: family.kinds.clone(),
            slots: family.slots.clone(),
        }))
    }

    /// Select the provisional signature expectation across all mapped top-level families.
    ///
    /// Inapplicable families are skipped uniformly across single-family and multi-family calls,
    /// whereas any undecided or internally mismatched family keeps the call shape undecided.
    pub(crate) fn mapped_top_level_expectation(
        &self,
        spelling: &str,
        families: &[MappedTopLevelFamily],
        source_arguments: &[CallArgKind],
        type_arguments: &[Ty],
    ) -> Option<MappedTopLevelSelection> {
        let mut selections = Vec::new();
        for family in families {
            match self.evaluate_mapped_family(spelling, family, type_arguments) {
                MappedFamilyOutcome::Selected(selection) => selections.push(*selection),
                MappedFamilyOutcome::Inapplicable => {}
                MappedFamilyOutcome::Undecided | MappedFamilyOutcome::InternalMismatch => {
                    return None;
                }
            }
        }
        if selections.len() <= 1 {
            return selections.pop();
        }
        self.retain_preferred_mapped(&mut selections, |selection| {
            (
                selection.selected.call_sig.vararg_index.is_none(),
                selection
                    .kinds
                    .iter()
                    .filter(|kind| kind.is_omitted_default())
                    .count(),
                selection
                    .argument_parameters(source_arguments.len())
                    .into_iter()
                    .collect(),
            )
        });
        if selections.len() > 1 {
            let mappings = selections
                .iter()
                .map(|selection| {
                    MappedDeclaration::new(&selection.selected, &selection.kinds, &selection.slots)
                })
                .collect::<Vec<_>>();
            let chosen =
                self.choose_among_mappings(spelling, &mappings, source_arguments, type_arguments)?;
            return selections
                .into_iter()
                .find(|selection| same_callable_declaration(&selection.selected, &chosen));
        }
        selections.pop()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct EmptySource;
    impl crate::libraries::SemanticPlatform for EmptySource {}
    impl SymbolSource for EmptySource {}

    fn top_level_fn(name: &str, params: Vec<Ty>, ret: Ty, desc: &str) -> FunctionInfo {
        FunctionInfo::plain(
            FnKind::TopLevel,
            None,
            LibraryCallable::library("test/Kt", name, params, ret, ret, desc),
        )
    }

    #[test]
    fn evaluate_mapped_family_covers_all_outcomes() {
        let source = EmptySource;
        let resolver = SymbolResolver::new(&source);
        let fn_a = Ty::fun(vec![Ty::Int], Ty::Unit);
        let fn_b = Ty::fun(vec![Ty::String], Ty::Unit);

        let selected_family = MappedTopLevelFamily {
            candidates: vec![top_level_fn(
                "over",
                vec![Ty::Int, fn_a],
                Ty::Unit,
                "(ILkotlin/jvm/functions/Function1;)V",
            )],
            kinds: vec![
                CallArgKind::Typed(Ty::Int),
                CallArgKind::LambdaLiteral(fn_a),
            ],
            slots: vec![Some(0), Some(1)],
        };
        assert!(matches!(
            resolver.evaluate_mapped_family("over", &selected_family, &[]),
            MappedFamilyOutcome::Selected(_)
        ));

        let inapplicable_family = MappedTopLevelFamily {
            candidates: vec![top_level_fn(
                "over",
                vec![Ty::String, fn_a],
                Ty::Unit,
                "(Ljava/lang/String;Lkotlin/jvm/functions/Function1;)V",
            )],
            kinds: vec![
                CallArgKind::Typed(Ty::Int),
                CallArgKind::LambdaLiteral(fn_a),
            ],
            slots: vec![Some(0), Some(1)],
        };
        assert!(matches!(
            resolver.evaluate_mapped_family("over", &inapplicable_family, &[]),
            MappedFamilyOutcome::Inapplicable
        ));

        let undecided_ambiguity = MappedTopLevelFamily {
            candidates: vec![
                top_level_fn(
                    "over",
                    vec![Ty::Int, Ty::String, fn_a],
                    Ty::Unit,
                    "(ILjava/lang/String;Lkotlin/jvm/functions/Function1;)V",
                ),
                top_level_fn(
                    "over",
                    vec![Ty::Int, Ty::Int, fn_b],
                    Ty::Unit,
                    "(IILkotlin/jvm/functions/Function1;)V",
                ),
            ],
            kinds: vec![
                CallArgKind::Typed(Ty::Int),
                CallArgKind::OmittedDefault,
                CallArgKind::LambdaLiteral(Ty::Error),
            ],
            slots: vec![Some(0), None, Some(1)],
        };
        assert!(matches!(
            resolver.evaluate_mapped_family("over", &undecided_ambiguity, &[]),
            MappedFamilyOutcome::Undecided
        ));

        let undecided_postponed = MappedTopLevelFamily {
            candidates: vec![top_level_fn(
                "over",
                vec![Ty::Int, fn_a],
                Ty::Unit,
                "(ILkotlin/jvm/functions/Function1;)V",
            )],
            kinds: vec![
                CallArgKind::Typed(Ty::Int),
                CallArgKind::LambdaLiteral(Ty::fun(vec![Ty::Error, Ty::Error], Ty::Error)),
            ],
            slots: vec![Some(0), Some(1)],
        };
        assert!(matches!(
            resolver.evaluate_mapped_family("over", &undecided_postponed, &[]),
            MappedFamilyOutcome::Undecided
        ));

        let mut bad_context = top_level_fn("over", vec![], Ty::Unit, "()V");
        bad_context.context_count = 1;
        let internal_mismatch = MappedTopLevelFamily {
            candidates: vec![bad_context],
            kinds: vec![],
            slots: vec![],
        };
        assert!(matches!(
            resolver.evaluate_mapped_family("over", &internal_mismatch, &[]),
            MappedFamilyOutcome::InternalMismatch
        ));
    }

    #[test]
    fn mapped_top_level_expectation_skips_only_inapplicable_families() {
        let source = EmptySource;
        let resolver = SymbolResolver::new(&source);
        let fn_unit = Ty::fun(vec![], Ty::Unit);
        let make_applicable = || MappedTopLevelFamily {
            candidates: vec![top_level_fn(
                "over",
                vec![Ty::Int, fn_unit],
                Ty::Unit,
                "(ILkotlin/jvm/functions/Function0;)V",
            )],
            kinds: vec![
                CallArgKind::Typed(Ty::Int),
                CallArgKind::LambdaLiteral(fn_unit),
            ],
            slots: vec![Some(0), Some(1)],
        };
        let inapplicable = MappedTopLevelFamily {
            candidates: vec![top_level_fn(
                "over",
                vec![Ty::String, fn_unit],
                Ty::Unit,
                "(Ljava/lang/String;Lkotlin/jvm/functions/Function0;)V",
            )],
            kinds: vec![
                CallArgKind::Typed(Ty::Int),
                CallArgKind::LambdaLiteral(fn_unit),
            ],
            slots: vec![Some(0), Some(1)],
        };
        let undecided_postponed = MappedTopLevelFamily {
            candidates: vec![top_level_fn(
                "over",
                vec![Ty::Int, fn_unit],
                Ty::Unit,
                "(ILkotlin/jvm/functions/Function0;)V",
            )],
            kinds: vec![
                CallArgKind::Typed(Ty::Int),
                CallArgKind::LambdaLiteral(Ty::fun(vec![Ty::Error], Ty::Error)),
            ],
            slots: vec![Some(0), Some(1)],
        };
        let mut bad_context = top_level_fn("over", vec![], Ty::Unit, "()V");
        bad_context.context_count = 1;
        let internal_mismatch = MappedTopLevelFamily {
            candidates: vec![bad_context],
            kinds: vec![],
            slots: vec![],
        };
        let source_args = [
            CallArgKind::Typed(Ty::Int),
            CallArgKind::LambdaLiteral(fn_unit),
        ];

        assert!(resolver
            .mapped_top_level_expectation(
                "over",
                &[inapplicable, make_applicable()],
                &source_args,
                &[],
            )
            .is_some());

        assert!(resolver
            .mapped_top_level_expectation(
                "over",
                &[make_applicable(), undecided_postponed],
                &source_args,
                &[],
            )
            .is_none());

        assert!(resolver
            .mapped_top_level_expectation(
                "over",
                &[make_applicable(), internal_mismatch],
                &source_args,
                &[],
            )
            .is_none());
    }

    #[test]
    fn single_and_multi_family_handle_inapplicable_undecided_and_receiver_lambda_uniformly() {
        let source = EmptySource;
        let resolver = SymbolResolver::new(&source);
        let fn_unit = Ty::fun(vec![Ty::String], Ty::Unit);
        let fn_other = Ty::fun(vec![Ty::Int], Ty::Unit);
        let source_args = [
            CallArgKind::Typed(Ty::Int),
            CallArgKind::LambdaLiteral(Ty::Error),
        ];

        let single_inapplicable = [MappedTopLevelFamily {
            candidates: vec![top_level_fn(
                "over",
                vec![Ty::String, fn_unit],
                Ty::Unit,
                "(Ljava/lang/String;Lkotlin/jvm/functions/Function1;)V",
            )],
            kinds: source_args.to_vec(),
            slots: vec![Some(0), Some(1)],
        }];
        assert!(resolver
            .mapped_top_level_expectation("over", &single_inapplicable, &source_args, &[])
            .is_none());

        let overloaded_undecided = [MappedTopLevelFamily {
            candidates: vec![
                top_level_fn(
                    "over",
                    vec![Ty::Int, fn_unit],
                    Ty::Unit,
                    "(ILkotlin/jvm/functions/Function1;)V",
                ),
                top_level_fn(
                    "over",
                    vec![Ty::Int, fn_other],
                    Ty::Unit,
                    "(ILkotlin/jvm/functions/Function1;)V",
                ),
            ],
            kinds: source_args.to_vec(),
            slots: vec![Some(0), Some(1)],
        }];
        assert!(resolver
            .mapped_top_level_expectation("over", &overloaded_undecided, &source_args, &[])
            .is_none());

        let mut bad_context = top_level_fn("over", vec![], Ty::Unit, "()V");
        bad_context.context_count = 1;
        let internal_mismatch = [MappedTopLevelFamily {
            candidates: vec![bad_context],
            kinds: vec![],
            slots: vec![],
        }];
        assert!(resolver
            .mapped_top_level_expectation("over", &internal_mismatch, &[], &[])
            .is_none());

        let receiver_lambda_family = MappedTopLevelFamily {
            candidates: vec![top_level_fn(
                "takeReceiver",
                vec![Ty::fun_with_shape(
                    vec![Ty::obj("store/UserKlass"), Ty::String],
                    Ty::Unit,
                    0,
                    true,
                    false,
                )],
                Ty::Unit,
                "(Lkotlin/jvm/functions/Function2;)V",
            )],
            kinds: vec![CallArgKind::LambdaLiteral(Ty::fun(
                vec![Ty::Error],
                Ty::Error,
            ))],
            slots: vec![Some(0)],
        };
        assert!(matches!(
            resolver.evaluate_mapped_family("takeReceiver", &receiver_lambda_family, &[]),
            MappedFamilyOutcome::Selected(_)
        ));
    }
}
