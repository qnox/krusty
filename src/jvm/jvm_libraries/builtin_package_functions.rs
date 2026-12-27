//! Normalizes compiler-builtin package functions into common [`FunctionInfo`] candidates.

use super::provider_normalization::normalize_tail;
use crate::jvm::classpath::Classpath;
use crate::jvm::common_metadata::CommonExpectationIndex;
use crate::libraries::{CallSig, FnFlags, FnKind, FunctionInfo, InlineKind, LibraryCallable};
use crate::symbol_source::SymbolNamespace;
use crate::types::{SemanticCallableOwner, TypeName};

/// Appends any builtin package-level overloads for `(pkg, name)` not already covered by
/// bytecode-backed declarations in `overloads`.
pub(super) fn append(
    cp: &Classpath,
    common: &CommonExpectationIndex,
    pkg: TypeName,
    namespace: SymbolNamespace,
    name: &str,
    overloads: &mut Vec<FunctionInfo>,
) {
    for builtin in cp.builtin_package_functions(pkg, name) {
        if overloads.iter().any(|candidate| {
            candidate.generic_sig.as_ref().is_some_and(|signature| {
                signature.receiver == builtin.generic_sig.receiver
                    && signature.params == builtin.generic_sig.params
                    && signature.ret == builtin.generic_sig.ret
            })
        }) {
            continue;
        }
        let inline = InlineKind::from_flags(builtin.is_inline, builtin.is_inline);
        let mut callable = LibraryCallable::library(
            pkg,
            name.to_string(),
            builtin.params.clone(),
            builtin.ret,
            builtin.ret,
            String::new(),
        );
        callable.declaration_owner = Some(SemanticCallableOwner::Package(pkg));
        callable.inline = inline;
        callable.suspend = builtin.is_suspend;
        callable.source_receiver = builtin.generic_sig.receiver;
        callable.generic_sig = Some(crate::shared::Shared::from(builtin.generic_sig.clone()));
        callable.declared_params = Some(
            builtin
                .generic_sig
                .parameters_with_receiver(builtin.context_count),
        );
        callable.return_value_status = Some(builtin.return_value_status);
        callable.reified_type_parameter_ordinals = builtin
            .reified_type_parameter_ordinals
            .clone()
            .into_boxed_slice();
        let kind = if builtin.generic_sig.receiver.is_some() {
            FnKind::Extension
        } else {
            FnKind::TopLevel
        };
        let mut function = FunctionInfo::plain(kind, builtin.generic_sig.receiver, callable);
        function.generic_sig = Some(builtin.generic_sig);
        function.call_sig = CallSig::metadata_member(
            function
                .generic_sig
                .as_ref()
                .map_or(0, |signature| signature.params.len()),
            builtin.param_names,
            builtin.param_defaults,
            builtin.vararg,
        );
        for (ordinal, identity) in function.call_sig.parameter_identities[..builtin.context_count]
            .iter_mut()
            .enumerate()
        {
            *identity = crate::fir::ResolvedParameterIdentity::LegacyContextReceiver {
                ordinal: ordinal as u32,
            };
        }
        function.call_sig.only_input_type_formals = builtin.only_input_type_formals;
        function.call_sig.reified_type_parameter_ordinals = builtin.reified_type_parameter_ordinals;
        function.context_count = builtin.context_count;
        function.callable.context_count = builtin.context_count;
        function.visibility = builtin.visibility;
        function.flags = FnFlags {
            inline,
            reified: builtin.has_reified_type_params,
            suspend: builtin.is_suspend,
            operator: builtin.is_operator,
            infix: builtin.is_infix,
            is_abstract: false,
            is_final: true,
            deprecated_hidden: false,
            inherited_by_delegation: false,
            signature_polymorphic: false,
            return_value_status: Some(builtin.return_value_status),
            hidden_renamed: false,
            realizes_kotlin_property: false,
        };
        function.callable.annotations = builtin.annotations.into();
        let authority = builtin.compiler_builtin_owner;
        overloads.push(function);
        normalize_tail(cp, common, namespace, name, authority, overloads);
    }
}
