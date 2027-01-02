//! The outcome of selecting a top-level call spelling: a callable, a value, a classifier's
//! `invoke`, or a construction together with the typealias that named the constructed classifier.

pub(super) enum SelectedTopLevelCall {
    /// The declarations left tied, in family order.
    Ambiguous(Vec<crate::libraries::FunctionInfo>),
    Callable {
        callable: Box<crate::libraries::LibraryCallable>,
        source: Option<(u32, u32)>,
        declaration: Option<crate::fir::DeclarationId>,
        parameter_by_argument: Box<[Option<u32>]>,
        /// The selected signature in selection's coordinates; `parameter_by_argument` indexes it.
        selection: Box<crate::resolve::selected_result_publication::SelectedSignature>,
    },
    Value(Box<crate::libraries::PropertyInfo>),
    /// A classifier whose constructors do not apply: its associated `operator fun invoke`, then the
    /// `invoke` convention on the value it denotes (an object singleton or companion), if any.
    ClassifierInvoke(crate::types::TypeName, Option<crate::types::Ty>),
    Constructor {
        declaration: Box<crate::symbol_resolver::SelectedConstructorDeclaration>,
        alias: SelectedAlias,
        /// Exact source-argument to declaration-parameter mapping retained by the winning
        /// constructor candidate. Publication must not try to map the call again.
        parameter_by_argument: Box<[Option<u32>]>,
    },
    /// A fun-interface name applied to one function value (`I { … }`): no constructor, the result
    /// is the interface. Both constructions carry the alias the winning scope rung named, if any.
    SamConstructor(crate::types::TypeName, SelectedAlias),
}

pub(super) struct SelectedCallableArguments<'a> {
    pub(super) separate_types: Option<Vec<Vec<crate::types::Ty>>>,
    pub(super) candidates: &'a [crate::libraries::FunctionInfo],
    pub(super) fallback_types: &'a [crate::types::Ty],
    pub(super) arguments: &'a [crate::fir::ResolvedSigCallArgument<'a>],
    pub(super) trailing_lambda: bool,
}

impl SelectedTopLevelCall {
    pub(super) fn from_selected_callable(
        selected: crate::libraries::FunctionInfo,
        callable: crate::libraries::LibraryCallable,
        captures: Option<&crate::resolve::receiver_capture::projection_capture::CallCaptures<'_>>,
        inputs: SelectedCallableArguments<'_>,
    ) -> (Self, Vec<crate::types::Ty>) {
        let callable =
            crate::resolve::receiver_capture::projection_capture::publish_captured_callable(
                captures, callable,
            );
        let (parameter_by_argument, selected_types) =
            crate::resolve::selected_literal_arguments::separate_with_slots(
                super::ProductionSignatureSemantics::selected_argument_parameters(
                    &selected,
                    inputs.arguments,
                    inputs.trailing_lambda,
                ),
                inputs.separate_types,
                inputs.candidates,
                selected.stable_declaration,
                inputs.fallback_types,
                inputs.arguments,
                &callable.params,
            );
        (
            Self::Callable {
                parameter_by_argument,
                source: selected.source_key,
                declaration: selected.stable_declaration,
                selection: Box::new(
                    crate::resolve::selected_result_publication::SelectedSignature::of_call(
                        &selected, &callable,
                    ),
                ),
                callable: Box::new(callable),
            },
            selected_types,
        )
    }
}

pub(super) type SelectedAlias = Option<Box<crate::libraries::AliasExpansion>>;

impl super::ProductionSignatureSemantics<'_> {
    pub(super) fn constructor_argument_mapping(
        candidate: &crate::libraries::LibraryMember,
        source_indices: &[usize],
        names: &[Option<String>],
        trailing_lambda: bool,
    ) -> Option<(Vec<Option<usize>>, Vec<usize>)> {
        let slots = crate::libraries::map_call_sig_args(
            source_indices,
            Some(names),
            candidate.params.len(),
            &candidate.call_sig,
            trailing_lambda,
        )
        .ok()?;
        let parameter_by_argument = source_indices
            .iter()
            .map(|source| {
                slots
                    .iter()
                    .position(|slot| slot == &Some(*source))
                    .or(candidate.call_sig.vararg_index)
            })
            .collect::<Option<Vec<_>>>()?;
        Some((slots, parameter_by_argument))
    }

    /// Select a constructor from source-ordered positional arguments, then retain the argument map
    /// of that exact declaration. Named/default/trailing calls first use their common unambiguous
    /// mapping; positional vararg overloads remain candidate-specific until overload selection.
    pub(super) fn selected_constructor_arguments(
        resolver: &crate::symbol_resolver::SymbolResolver<'_>,
        classifier: crate::types::TypeName,
        arguments: &[crate::fir::ResolvedSigCallArgument<'_>],
        trailing_lambda: bool,
        type_arguments: &[crate::types::Ty],
    ) -> Option<(
        crate::symbol_resolver::SelectedConstructorDeclaration,
        MappedConstructorArguments,
    )> {
        let positional =
            !trailing_lambda && arguments.iter().all(|argument| argument.name.is_none());
        let selection_arguments = if positional {
            MappedConstructorArguments::mapped(
                arguments.iter().map(Self::call_argument_kind).collect(),
                arguments.iter().map(|argument| argument.ty.get()).collect(),
                (0..arguments.len())
                    .map(|parameter| {
                        Some(
                            u32::try_from(parameter)
                                .expect("a constructor parameter ordinal must fit u32"),
                        )
                    })
                    .collect(),
            )
        } else {
            Self::mapped_constructor_arguments(resolver, classifier, arguments, trailing_lambda)?
        };
        let selected = crate::resolve::receiver_capture::projection_capture::constructor_declaration_with_captured_arguments(
            resolver,
            classifier,
            &selection_arguments.kinds,
            type_arguments,
        )?;
        let source_indices = (0..arguments.len()).collect::<Vec<_>>();
        let names = arguments
            .iter()
            .map(|argument| argument.name.map(str::to_owned))
            .collect::<Vec<_>>();
        let (_, parameter_by_argument) = Self::constructor_argument_mapping(
            &selected.declaration,
            &source_indices,
            &names,
            trailing_lambda,
        )?;
        let parameter_by_argument = parameter_by_argument
            .into_iter()
            .map(|parameter| {
                Some(
                    u32::try_from(parameter).expect("a constructor parameter ordinal must fit u32"),
                )
            })
            .collect();
        Some((
            selected,
            MappedConstructorArguments::mapped(
                selection_arguments.kinds,
                selection_arguments.types,
                parameter_by_argument,
            ),
        ))
    }
}

impl super::ProductionSignatureSemantics<'_> {
    /// Each declaration's own mapping of the source arguments, with the argument types in its
    /// parameter order, when the family has no single mapping: its declarations name or omit
    /// different parameters. `None` when every declaration maps the arguments alike, or one cannot
    /// map them at all.
    pub(super) fn separately_mapped_candidates(
        candidates: &[crate::libraries::FunctionInfo],
        arguments: &[crate::fir::ResolvedSigCallArgument<'_>],
        trailing_lambda: bool,
    ) -> Option<Vec<(crate::symbol_resolver::CandidateCall, Vec<crate::types::Ty>)>> {
        let names = arguments
            .iter()
            .map(|argument| argument.name.map(str::to_owned))
            .collect::<Vec<_>>();
        let extra_admitted = |first: usize, extra: usize| {
            Self::same_vararg_element(&arguments[first], &arguments[extra])
        };
        if candidates.len() < 2
            || Self::mapped_call_slots(
                candidates,
                &names,
                arguments.len(),
                trailing_lambda,
                &extra_admitted,
            )
            .is_some()
        {
            return None;
        }
        candidates
            .iter()
            .map(|candidate| {
                let (args, types) = Self::mapped_call_arguments(
                    std::slice::from_ref(candidate),
                    arguments,
                    trailing_lambda,
                )?;
                Self::candidate_call_slots(
                    candidate,
                    &names,
                    arguments.len(),
                    trailing_lambda,
                    &extra_admitted,
                )?;
                let parameter_by_argument =
                    Self::selected_argument_parameters(candidate, arguments, trailing_lambda);
                Some((
                    crate::symbol_resolver::CandidateCall {
                        args,
                        parameter_by_argument,
                    },
                    types,
                ))
            })
            .collect()
    }
}

/// The arguments a receiver family is selected under: one mapping shared by every declaration, or
/// each declaration's own when they name or omit different parameters.
pub(super) struct MappedFamilyArguments {
    /// The shared mapping in parameter order, or the source arguments in source order.
    pub(super) kinds: Vec<crate::symbol_resolver::CallArgKind>,
    shared_types: Vec<crate::types::Ty>,
    separate: Option<SeparateMappings>,
}

struct SeparateMappings {
    family: Vec<crate::libraries::FunctionInfo>,
    calls: Vec<crate::symbol_resolver::CandidateCall>,
    types: Vec<Vec<crate::types::Ty>>,
}

impl MappedFamilyArguments {
    /// The family's arguments for selection; `source` stands in for [`Self::kinds`] (a projected
    /// copy of them).
    pub(super) fn family<'a>(
        &'a self,
        source: &'a [crate::symbol_resolver::CallArgKind],
    ) -> crate::symbol_resolver::FamilyArguments<'a> {
        match &self.separate {
            Some(separate) => crate::symbol_resolver::FamilyArguments::PerCandidate {
                calls: &separate.calls,
                source,
            },
            None => crate::symbol_resolver::FamilyArguments::Shared(source),
        }
    }

    /// The argument types, in its parameter order, of `selected` (one of the mapped declarations).
    pub(super) fn selected_types(
        &self,
        selected: &crate::libraries::FunctionInfo,
    ) -> Vec<crate::types::Ty> {
        let Some(separate) = &self.separate else {
            return self.shared_types.clone();
        };
        separate
            .family
            .iter()
            .zip(&separate.types)
            .find(|(candidate, _)| {
                super::receiver_member_level::same_candidate_declaration(candidate, selected)
            })
            .map(|(_, types)| types.clone())
            .expect("a separately mapped selection selects a declaration of its own family")
    }
}

impl super::ProductionSignatureSemantics<'_> {
    /// Map a receiver family's arguments: separately per declaration when the family has no single
    /// mapping, otherwise once for all of them.
    pub(super) fn family_arguments(
        callables: &crate::libraries::Callables,
        arguments: &[crate::fir::ResolvedSigCallArgument<'_>],
        trailing_lambda: bool,
    ) -> Option<MappedFamilyArguments> {
        let candidates = callables.functions();
        if let Some(separate) =
            Self::separately_mapped_candidates(candidates, arguments, trailing_lambda)
        {
            let (calls, types) = separate.into_iter().unzip();
            return Some(MappedFamilyArguments {
                kinds: arguments.iter().map(Self::call_argument_kind).collect(),
                shared_types: Vec::new(),
                separate: Some(SeparateMappings {
                    family: candidates.to_vec(),
                    calls,
                    types,
                }),
            });
        }
        let (kinds, shared_types) =
            Self::mapped_call_arguments(candidates, arguments, trailing_lambda)?;
        Some(MappedFamilyArguments {
            kinds,
            shared_types,
            separate: None,
        })
    }
}

/// Constructor arguments in the exact parameter order supplied to overload selection, together
/// with the source-slot mapping that produced that order. Publication consumes this retained map;
/// it never reruns argument mapping against the selected declaration.
pub(super) struct MappedConstructorArguments {
    pub(super) kinds: Vec<crate::symbol_resolver::CallArgKind>,
    pub(super) types: Vec<crate::types::Ty>,
    parameter_by_argument: Box<[Option<u32>]>,
}

impl MappedConstructorArguments {
    pub(super) fn mapped(
        kinds: Vec<crate::symbol_resolver::CallArgKind>,
        types: Vec<crate::types::Ty>,
        parameter_by_argument: Box<[Option<u32>]>,
    ) -> Self {
        Self {
            kinds,
            types,
            parameter_by_argument,
        }
    }

    pub(super) fn parameter_by_argument(&self) -> Box<[Option<u32>]> {
        self.parameter_by_argument.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::Ty;

    #[test]
    fn selected_constructor_consumes_its_retained_argument_mapping() {
        let mapped = MappedConstructorArguments::mapped(
            vec![
                crate::symbol_resolver::CallArgKind::Typed(Ty::String),
                crate::symbol_resolver::CallArgKind::Typed(Ty::Int),
            ],
            vec![Ty::String, Ty::Int],
            vec![Some(1), Some(0)].into_boxed_slice(),
        );

        assert_eq!(
            mapped.parameter_by_argument(),
            vec![Some(1), Some(0)].into_boxed_slice(),
        );
    }
}
