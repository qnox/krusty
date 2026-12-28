//! Selection of the indexed-access conventions: the operands written in subscript syntax
//! (`receiver[i]`, `receiver[i] = value`) map onto a `get` or `set` declaration's parameters,
//! including a vararg index that ordinary positional calls cannot bind before a final value.

use super::member_specialization::bind_function_member_return_tracking;
use super::overload_selection::{
    select_receiver_overload_from_functions_tracking, IndexedConvention, OverloadCall,
};
use super::*;

/// A selected indexed-access function with its parameter types, result and bindings.
pub(crate) type SelectedIndexedFunction = (FunctionInfo, Vec<Ty>, Ty, GSigBinds);

/// The outcome of selecting an indexed-access convention. A tie keeps its candidates, which
/// kotlinc lists in the ambiguity it reports.
pub(crate) enum IndexedSelection {
    None,
    Selected(Box<SelectedIndexedFunction>),
    Ambiguous(Vec<FunctionInfo>),
}

impl SymbolResolver<'_> {
    pub(crate) fn select_receiver_indexed_get_function_with_params(
        &self,
        receiver: Ty,
        args: &[CallArgKind],
        type_args: &[Ty],
        callables: &Callables,
        expected: Option<Ty>,
    ) -> IndexedSelection {
        let selected = match select_receiver_overload_from_functions_tracking(
            self.lib,
            OverloadCall {
                recv: receiver,
                name: "get",
                args,
                type_args,
                indexed: IndexedConvention::Get,
            },
            self.ext_ctx(),
            callables.functions(),
        ) {
            CandidateSelectionWithTies::Selected(selected) => selected,
            CandidateSelectionWithTies::Ambiguous(tied) => {
                return IndexedSelection::Ambiguous(tied)
            }
            CandidateSelectionWithTies::None => return IndexedSelection::None,
        };
        let binding_receiver = selected
            .semantic_receiver()
            .and_then(|declared| {
                self.receiver_mro(receiver)
                    .binding_receiver(&self.src, declared)
            })
            .unwrap_or(receiver);
        let (params, ret, bindings) = if selected.call_sig.vararg_index.is_none() {
            let params =
                logical_call_params(&self.src, &selected, binding_receiver, args, type_args);
            // The bindings are published with the call; the receiver binds `V` of `Map.get`.
            let (resolved, bindings) = if selected.generic_sig.is_some() && selected.is_extension()
            {
                let arg_tys = args.iter().map(CallArgKind::ty).collect::<Vec<_>>();
                let semantic = selected.semantic_signature();
                let (ret, bindings) = bind_ext_ret_tracking(
                    &self.src,
                    &semantic,
                    binding_receiver,
                    &arg_tys,
                    type_args,
                );
                (
                    specialized_extension_return(self.lib, &selected, ret),
                    bindings,
                )
            } else if selected.is_extension() {
                (
                    selected.ret.apply(selected.callable.ret),
                    GSigBinds::default(),
                )
            } else {
                let (member, bindings) = resolved_member_from_info_tracking(
                    self.lib,
                    &self.src,
                    receiver,
                    args,
                    type_args,
                    selected.clone(),
                );
                (member.ret, bindings)
            };
            (params, resolved, bindings)
        } else if let Some(shape) = indexed_call_shape(
            self.lib,
            &self.src,
            &selected,
            binding_receiver,
            args,
            type_args,
            false,
        ) {
            shape
        } else {
            return IndexedSelection::None;
        };
        let (ret, bindings) = match expected {
            Some(expected) => {
                self.indexed_get_result_for_expected(&selected, ret, bindings, expected)
            }
            None => (ret, bindings),
        };
        IndexedSelection::Selected(Box::new((selected, params, ret, bindings)))
    }

    /// The result of a selected `get` once the type a subscript is expected to yield binds the type
    /// parameters its receiver and indices left open (`val n: Int = row["n"]` for
    /// `operator fun <T> Row.get(name: String): T`). An argument's binding is never replaced.
    fn indexed_get_result_for_expected(
        &self,
        selected: &FunctionInfo,
        ret: Ty,
        mut bindings: GSigBinds,
        expected: Ty,
    ) -> (Ty, GSigBinds) {
        let semantic = selected.semantic_signature();
        if semantic
            .formals
            .iter()
            .all(|formal| bindings.contains_key(formal))
        {
            return (ret, bindings);
        }
        unify_ty(semantic.ret, expected, &mut bindings);
        let ret = specialize_final_signature_output_type(&self.src, semantic.ret, &bindings);
        (ret, bindings)
    }

    /// Select the `set` convention used by indexed assignment. The assignment RHS binds the final
    /// value parameter even when the preceding index parameter is a vararg; ordinary positional
    /// calls deliberately do not permit that mapping.
    pub(crate) fn select_receiver_indexed_set_function(
        &self,
        receiver: Ty,
        name: &str,
        args: &[CallArgKind],
        type_args: &[Ty],
        callables: &Callables,
    ) -> CandidateSelectionWithTies<FunctionInfo> {
        select_receiver_overload_from_functions_tracking(
            self.lib,
            OverloadCall {
                recv: receiver,
                name,
                args,
                type_args,
                indexed: IndexedConvention::Set,
            },
            self.ext_ctx(),
            callables.functions(),
        )
    }

    pub(crate) fn select_receiver_indexed_set_function_with_params(
        &self,
        receiver: Ty,
        name: &str,
        args: &[CallArgKind],
        type_args: &[Ty],
        callables: &Callables,
    ) -> IndexedSelection {
        let selected = match self
            .select_receiver_indexed_set_function(receiver, name, args, type_args, callables)
        {
            CandidateSelectionWithTies::Selected(selected) => selected,
            CandidateSelectionWithTies::Ambiguous(tied) => {
                return IndexedSelection::Ambiguous(tied)
            }
            CandidateSelectionWithTies::None => return IndexedSelection::None,
        };
        let binding_receiver = selected
            .semantic_receiver()
            .and_then(|declared| {
                self.receiver_mro(receiver)
                    .binding_receiver(&self.src, declared)
            })
            .unwrap_or(receiver);
        if selected.call_sig.vararg_index.is_none() {
            let (params, bindings) =
                super::overload_selection::logical_call_parameters_and_bindings(
                    &self.src,
                    &selected,
                    binding_receiver,
                    args,
                    type_args,
                );
            let inferred_ret = if selected.is_extension() {
                let arg_tys = args.iter().map(CallArgKind::ty).collect::<Vec<_>>();
                selected
                    .generic_sig
                    .as_ref()
                    .map_or(selected.callable.ret, |sig| {
                        bind_ext_ret(&self.src, sig, binding_receiver, &arg_tys, type_args)
                    })
            } else {
                bind_function_member_return_tracking(
                    &self.src,
                    &selected,
                    binding_receiver,
                    args,
                    type_args,
                )
                .0
            };
            let ret = selected.ret.apply(inferred_ret);
            return IndexedSelection::Selected(Box::new((selected, params, ret, bindings)));
        }
        let Some((params, ret, bindings)) = indexed_call_shape(
            self.lib,
            &self.src,
            &selected,
            binding_receiver,
            args,
            type_args,
            true,
        ) else {
            return IndexedSelection::None;
        };
        IndexedSelection::Selected(Box::new((selected, params, ret, bindings)))
    }
}
