//! Choosing a module member from the arguments typed before its lambdas are.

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
            let Some(score) = call_applicability::score(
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
        let indices = visible
            .into_iter()
            .map(|parameter| contextual.parameter_indices[parameter])
            .collect::<Vec<_>>();
        let bindings = self.partial_argument_evidence(
            generic,
            (&indices, arguments.partial_arg_tys),
            member.call_sig.vararg_index,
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
                        crate::symbol_resolver::ty_subst_keep_unbound(declared, &bindings)
                    })
                    .filter(|specialized| !specialized.mentions_ty_param())
                    .unwrap_or(erased)
            })
            .collect()
    }

    /// What the arguments typed so far bind a member's formals to. They constrain the formals as
    /// every call's arguments do, so one typed as a subtype of its parameter binds them through
    /// its supertypes.
    pub(super) fn typed_member_argument_bindings(
        &self,
        member: &crate::libraries::LibraryMember,
        generic: &GenericMethod,
        typed: &[Option<Ty>],
        argument_names: Option<&[Option<String>]>,
    ) -> crate::symbol_resolver::GSigBinds {
        let evidence = typed
            .iter()
            .enumerate()
            .filter_map(|(source_index, actual)| {
                let actual = (*actual)?;
                let parameter_index = argument_names
                    .and_then(|names| names.get(source_index))
                    .and_then(|name| name.as_ref())
                    .and_then(|name| {
                        generic
                            .param_names
                            .iter()
                            .position(|parameter| parameter == name)
                    })
                    .unwrap_or(member.context_count + source_index);
                Some((parameter_index, actual, false))
            })
            .collect::<Vec<_>>();
        crate::symbol_resolver::infer_generic_call_bindings_from_symbols(
            &self.fed_source(),
            &generic.signature,
            evidence,
            member.call_sig.vararg_index,
        )
    }
}
