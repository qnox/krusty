//! Choosing a module member from the arguments typed before its lambdas are.

use super::callable_candidate_selection::shaped_declared_parameters;
use super::*;

impl<'a> Checker<'a> {
    /// The most specific of `members` applicable to the arguments typed so far.
    pub(super) fn best_module_member_candidate<'m>(
        &self,
        scope: &CheckerScope<'_>,
        members: &'m [crate::libraries::LibraryMember],
        args: &[ExprId],
        partial_arg_tys: &[Option<Ty>],
        arg_names: Option<&[Option<String>]>,
        trailing_lambda: bool,
    ) -> Option<&'m crate::libraries::LibraryMember> {
        let mut best: Option<(CallCandidateScore, &crate::libraries::LibraryMember)> = None;
        let mut tied = false;
        for member in members {
            let Some(contextual) = self.contextual_call_shape(
                scope,
                &member.params,
                &member.call_sig,
                member.context_count,
                arg_names,
            ) else {
                continue;
            };
            let params = self.member_params_under_arguments(
                member,
                &contextual,
                ArgSlots {
                    args,
                    partial_arg_tys,
                    arg_names,
                    trailing_lambda,
                },
            );
            // Specificity compares declarations: a parameter inferred from the argument is not
            // an exact fit that outranks another overload's declared one.
            let declared = member.generic_sig.as_ref().and_then(|generic| {
                Some((generic, shaped_declared_parameters(generic, &contextual)?))
            });
            let Some(score) = call_applicability::score_with_declaration(
                self,
                scope,
                &params,
                &contextual.call_sig,
                ArgSlots {
                    args,
                    partial_arg_tys,
                    arg_names,
                    trailing_lambda,
                },
                None,
                declared
                    .as_ref()
                    .map(|(generic, params)| call_applicability::DeclaredParameters {
                        params,
                        formals: &generic.formals,
                    }),
            ) else {
                continue;
            };
            match &best {
                Some((current, _)) if score.rank < current.rank => {}
                Some((current, selected)) if score.rank == current.rank => {
                    tied |= selected.params != member.params;
                }
                _ => {
                    best = Some((score, member));
                    tied = false;
                }
            }
        }
        (!tied).then(|| best.map(|(_, member)| member)).flatten()
    }

    /// The parameters a generic member offers this call: each the arguments typed so far fix
    /// through the member's formals reads as fixed, so an argument typed as a subtype of its
    /// parameter is judged against what it binds the formals to rather than their bounds.
    fn member_params_under_arguments(
        &self,
        member: &crate::libraries::LibraryMember,
        contextual: &ContextualCallShape,
        arguments: ArgSlots<'_>,
    ) -> Vec<Ty> {
        let Some(generic) = member.generic_sig.as_ref() else {
            return contextual.params.clone();
        };
        let Some(visible) = call_argument_parameter_indices(
            arguments.args.len(),
            contextual.params.len(),
            arguments.arg_names,
            arguments.trailing_lambda,
            &contextual.call_sig,
        ) else {
            return contextual.params.clone();
        };
        let typed = visible
            .into_iter()
            .zip(arguments.partial_arg_tys)
            .enumerate()
            .filter_map(|(source, (parameter, actual))| {
                Some((source, contextual.parameter_indices[parameter], (*actual)?))
            });
        let bindings = self.member_argument_bindings(
            generic,
            member.call_sig.vararg_index,
            (arguments.args, arguments.arg_names),
            typed,
        );
        contextual
            .params
            .iter()
            .zip(&contextual.parameter_indices)
            .map(|(&erased, &parameter)| {
                generic
                    .params
                    .get(parameter)
                    .map(|&declared| {
                        crate::symbol_resolver::specialize_signature_input_type(
                            &self.fed_source(),
                            declared,
                            &bindings,
                        )
                    })
                    .filter(|specialized| !specialized.mentions_ty_param())
                    .unwrap_or(erased)
            })
            .collect()
    }

    /// What the arguments typed so far bind a member's formals to, each named by its source
    /// position and the parameter it fills. They constrain the formals as every call's arguments
    /// do, so one typed as a subtype of its parameter binds them through its supertypes.
    fn member_argument_bindings(
        &self,
        signature: &crate::libraries::GenericSig,
        vararg_index: Option<usize>,
        (args, names): (&[ExprId], Option<&[Option<String>]>),
        typed: impl Iterator<Item = (usize, usize, Ty)>,
    ) -> crate::symbol_resolver::GSigBinds {
        let evidence = typed
            .map(|(source, parameter, actual)| {
                // A spread or named argument of a vararg parameter is the whole array.
                let whole_array = args
                    .get(source)
                    .is_some_and(|&a| self.file.is_spread_arg(a))
                    || names
                        .and_then(|names| names.get(source))
                        .is_some_and(Option::is_some);
                (parameter, actual, whole_array)
            })
            .collect::<Vec<_>>();
        crate::symbol_resolver::infer_generic_call_bindings_from_symbols(
            &self.fed_source(),
            signature,
            evidence,
            vararg_index,
        )
    }

    /// [`Self::member_argument_bindings`] for the arguments of a selected member, which fill
    /// its parameters by name or in order after the context parameters.
    pub(super) fn typed_member_argument_bindings(
        &self,
        member: &crate::libraries::LibraryMember,
        generic: &GenericMethod,
        args: &[ExprId],
        typed: &[Option<Ty>],
        argument_names: Option<&[Option<String>]>,
    ) -> crate::symbol_resolver::GSigBinds {
        let positions = typed.iter().enumerate().filter_map(|(source, actual)| {
            let actual = (*actual)?;
            let parameter = argument_names
                .and_then(|names| names.get(source))
                .and_then(|name| name.as_ref())
                .and_then(|name| {
                    generic
                        .param_names
                        .iter()
                        .position(|parameter| parameter == name)
                })
                .unwrap_or(member.context_count + source);
            Some((source, parameter, actual))
        });
        self.member_argument_bindings(
            &generic.signature,
            member.call_sig.vararg_index,
            (args, argument_names),
            positions,
        )
    }
}
