//! Why a source classifier's constructor call failed: the argument-mapping reason every candidate
//! agrees on, and the too-many-arguments report every constructor origin shares.

use super::argument_mapping_site::ArgumentMappingSite;
use super::*;

/// The value-parameter list a constructor-arity diagnostic is written against.
#[derive(Clone, Copy)]
pub(super) struct ConstructorValueParameters<'a> {
    pub(super) types: &'a [Ty],
    pub(super) names: &'a [String],
    pub(super) defaults: &'a [bool],
    pub(super) vararg: Option<usize>,
}

impl Checker<'_> {
    /// Report WHY no source constructor accepted the call, when every candidate agrees on the reason.
    ///
    /// `select_source_constructor` answers only yes/no, so the reason was dropped and the caller fell back
    /// to the generic "none of the following candidates is applicable:" list — `Point()` on
    /// `class Point(val x: Int)` said that instead of "no value passed for parameter 'x'.", which is what
    /// every other callable origin reports for the same mistake. Re-run the argument mapping over the
    /// candidates to recover it. Returns whether a canonical error was reported.
    pub(super) fn report_source_constructor_mapping_error(
        &mut self,
        site: &ArgumentMappingSite,
        args: &[ExprId],
        arguments: &CtorDelegationCall,
        candidates: &[CtorDelegationCandidate],
        class_name: &str,
        trailing_lambda: bool,
    ) -> bool {
        let names: Option<&[Option<String>]> = arguments
            .names
            .iter()
            .any(Option::is_some)
            .then_some(&arguments.names);
        let mut failures = Vec::new();
        for (index, candidate) in candidates.iter().enumerate() {
            let params = crate::libraries::ParamList {
                visibility: Visibility::Public,
                names: candidate.param_names.clone(),
                defaults: candidate.defaults.as_slice().into(),
                types: candidate.target.params().to_vec(),
                recv_fun: candidate.lambda_receivers.as_slice().into(),
                vararg: candidate.vararg,
                annotation: None,
            };
            if let Err(failure) = map_param_list_args(args, names, &params, trailing_lambda) {
                failures.push((failure, index));
            }
        }
        match take_unanimous_mapping_error(&mut failures) {
            Some((failure, index)) => {
                if let Some(candidate) = candidates.get(index) {
                    if self.report_constructor_too_many_arguments(
                        site,
                        args,
                        &failure,
                        class_name,
                        ConstructorValueParameters {
                            types: candidate.target.params(),
                            names: &candidate.param_names,
                            defaults: &candidate.defaults,
                            vararg: candidate.vararg,
                        },
                    ) {
                        return true;
                    }
                }
                let declaration = candidates.get(index).and_then(|candidate| {
                    constructor_declaration_display(
                        class_name,
                        &ConstructorValueParameters {
                            types: candidate.target.params(),
                            names: &candidate.param_names,
                            defaults: &candidate.defaults,
                            vararg: candidate.vararg,
                        },
                    )
                });
                self.report_argument_mapping_errors(site, args, failure, |error| {
                    error.finding(declaration.as_deref())
                });
                true
            }
            None => false,
        }
    }

    pub(super) fn report_constructor_too_many_arguments(
        &mut self,
        site: &ArgumentMappingSite,
        args: &[ExprId],
        failure: &CallArgMappingFailure,
        class_name: &str,
        parameters: ConstructorValueParameters<'_>,
    ) -> bool {
        let ConstructorValueParameters {
            types: params,
            names,
            defaults,
            vararg,
        } = parameters;
        if !matches!(
            failure.errors.as_slice(),
            [CallArgMappingError::TooManyArguments { .. }]
        ) || names.len() != params.len()
        {
            return false;
        }
        let Some(declaration) = constructor_declaration_display(
            class_name,
            &ConstructorValueParameters {
                types: params,
                names,
                defaults,
                vararg,
            },
        ) else {
            return false;
        };
        let span = self.arity_error_span(site, args, names.len());
        self.diags.report_error(
            span,
            crate::diagnostic_wording::too_many_arguments(&declaration),
        );
        true
    }
}

/// The declaration kotlinc quotes for a constructor, `constructor(a: Int, b: String = ...): C`;
/// `None` when the parameter names do not cover the parameter types.
pub(super) fn constructor_declaration_display(
    class_name: &str,
    parameters: &ConstructorValueParameters<'_>,
) -> Option<String> {
    let ConstructorValueParameters {
        types: params,
        names,
        defaults,
        vararg,
    } = *parameters;
    if names.len() != params.len() {
        return None;
    }
    let rendered = names
        .iter()
        .zip(params)
        .enumerate()
        .map(|(index, (name, ty))| {
            let default = if defaults.get(index).copied().unwrap_or(false) {
                " = ..."
            } else {
                ""
            };
            let vararg = if vararg == Some(index) { "vararg " } else { "" };
            format!("{vararg}{name}: {}{default}", ty.source_name())
        })
        .collect::<Vec<_>>()
        .join(", ");
    Some(format!("constructor({rendered}): {class_name}"))
}
