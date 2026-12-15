//! Argument mapping for a call whose postponed arguments the signature pass must shape.
//!
//! A postponed lambda or callable reference is probed by its declared shape only, after the
//! source arguments are mapped onto each candidate's parameters.
//!
//! The ordinary selector takes one parameter-ordered argument list, so candidates that map the
//! same source arguments onto different parameters (a trailing lambda filling `block` directly, or
//! filling it after a defaulted `n` or an empty vararg) are grouped by slot mapping and evaluated
//! in [`SymbolResolver::mapped_top_level_expectation`].

use super::*;
use crate::fir::SigCallArgumentProbe;
use crate::libraries::FunctionInfo;
use crate::symbol_resolver::{
    CallArgKind, MappedTopLevelFamily, MappedTopLevelSelection, SymbolResolver,
};

pub(super) enum CallExpectationMatch {
    Absent,
    Matched(Result<Box<[Option<crate::fir::CallArgumentExpectation>]>, crate::fir::DiagnosticId>),
}

impl ProductionSignatureSemantics<'_> {
    /// The name each probed source argument carries, in source order.
    pub(super) fn probe_argument_names(
        arguments: &[SigCallArgumentProbe<'_>],
    ) -> Vec<Option<String>> {
        arguments
            .iter()
            .map(|argument| match argument {
                SigCallArgumentProbe::Typed(argument) => argument.name.map(str::to_owned),
                SigCallArgumentProbe::PostponedLambda { name, .. }
                | SigCallArgumentProbe::PostponedCallableReference { name, .. } => {
                    name.map(str::to_owned)
                }
            })
            .collect()
    }

    pub(super) fn probe_call_arguments(
        candidates: &[FunctionInfo],
        arguments: &[SigCallArgumentProbe<'_>],
        trailing_lambda: bool,
    ) -> Option<(Vec<CallArgKind>, Vec<Option<usize>>)> {
        if arguments.iter().any(|argument| {
            matches!(
                argument,
                SigCallArgumentProbe::PostponedLambda { spread: true, .. }
                    | SigCallArgumentProbe::PostponedCallableReference { spread: true, .. }
            )
        }) {
            return None;
        }
        let names = Self::probe_argument_names(arguments);
        let has_omitted_default = candidates.iter().any(|candidate| {
            candidate.semantic_params().len() > arguments.len()
                && candidate.call_sig.param_defaults.contains(&true)
        });
        let requires_mapping =
            trailing_lambda || names.iter().any(Option::is_some) || has_omitted_default;
        let extra_admitted = |first: usize, extra: usize| {
            Self::same_vararg_element_probe(&arguments[first], &arguments[extra])
        };
        let slots = if requires_mapping {
            Self::mapped_call_slots(
                candidates,
                &names,
                arguments.len(),
                trailing_lambda,
                &extra_admitted,
            )?
        } else {
            (0..arguments.len()).map(Some).collect()
        };
        let kinds = slots
            .iter()
            .map(|source| {
                source
                    .and_then(|source| arguments.get(source))
                    .map(Self::probe_argument_kind)
                    .unwrap_or(CallArgKind::OmittedDefault)
            })
            .collect();
        Some((kinds, slots))
    }

    pub(super) fn mapped_top_level_expectation(
        resolver: &SymbolResolver<'_>,
        spelling: &str,
        candidates: &[FunctionInfo],
        arguments: &[SigCallArgumentProbe<'_>],
        trailing_lambda: bool,
        type_arguments: &[Ty],
    ) -> Option<MappedTopLevelSelection> {
        let families = Self::mapping_families(candidates, arguments, trailing_lambda)?;
        let source_arguments = arguments
            .iter()
            .map(Self::probe_argument_kind)
            .collect::<Vec<_>>();
        resolver.mapped_top_level_expectation(
            spelling,
            &families,
            &source_arguments,
            type_arguments,
        )
    }

    /// Candidates grouped by the parameter each source argument maps to. A call whose
    /// declarations all agree on that mapping is one family.
    fn mapping_families(
        candidates: &[FunctionInfo],
        arguments: &[SigCallArgumentProbe<'_>],
        trailing_lambda: bool,
    ) -> Option<Vec<MappedTopLevelFamily>> {
        if let Some((kinds, slots)) =
            Self::probe_call_arguments(candidates, arguments, trailing_lambda)
        {
            return Some(vec![MappedTopLevelFamily {
                candidates: candidates.to_vec(),
                kinds,
                slots,
            }]);
        }
        let mut families = Vec::<MappedTopLevelFamily>::new();
        for candidate in candidates {
            let candidate = std::slice::from_ref(candidate);
            let Some((kinds, slots)) =
                Self::probe_call_arguments(candidate, arguments, trailing_lambda)
            else {
                continue;
            };
            match families.iter_mut().find(|family| family.slots == slots) {
                Some(family) => family.candidates.extend_from_slice(candidate),
                None => families.push(MappedTopLevelFamily {
                    candidates: candidate.to_vec(),
                    kinds,
                    slots,
                }),
            }
        }
        (!families.is_empty()).then_some(families)
    }
}
