//! Declaration-owned member-extension inputs at one dispatch receiver rung.

use super::{Checker, MemberExtFunSig};
use crate::fx_hash::HashMap;
use crate::libraries::{FnKind, FunctionInfo, LibraryMember, ReceiverInputBounds};
use crate::symbol_resolver::GSigBinds;
use crate::symbol_source::SymbolSource;
use crate::types::{Ty, TypeName};

/// The callables of the body-local classifiers being checked, by owner and name. One whose result
/// is still being inferred has no classifier record yet, so this is where its declaration is found.
pub(super) type BodyLocalCallables = HashMap<TypeName, HashMap<String, Vec<FunctionInfo>>>;

#[derive(Default)]
pub(super) struct MemberExtensionDeclarations {
    pub(super) functions: Vec<(LibraryMember, MemberExtFunSig)>,
    pub(super) bindings: GSigBinds,
    pub(super) input_bounds: ReceiverInputBounds,
}

/// Signature solving and body checking consume the same provider-normalized declaration frame.
pub(super) fn at_receiver(
    source: &dyn SymbolSource,
    body_local: Option<&BodyLocalCallables>,
    receiver: Ty,
    name: &str,
) -> MemberExtensionDeclarations {
    let Some(owner) = receiver.obj_internal() else {
        return MemberExtensionDeclarations::default();
    };
    let Some(declaration) = source.classifier(owner) else {
        return MemberExtensionDeclarations::default();
    };
    let mut members = declaration
        .members
        .iter()
        .filter(|member| member.name == name && member.is_member_extension())
        .cloned()
        .collect::<Vec<_>>();
    for candidate in body_local
        .and_then(|owners| owners.get(&owner))
        .and_then(|callables| callables.get(name))
        .into_iter()
        .flatten()
        .filter(|candidate| candidate.kind == FnKind::Extension)
    {
        let record = crate::libraries::member_record(candidate);
        if !members
            .iter()
            .any(|member| member.stable_declaration == record.stable_declaration)
        {
            members.push(record);
        }
    }
    MemberExtensionDeclarations {
        functions: members
            .into_iter()
            .filter_map(|member| {
                Checker::semantic_member_ext_fun(&member).map(|signature| (member, signature))
            })
            .collect(),
        bindings: declaration
            .type_params()
            .iter()
            .map(crate::types::TyParamName::from)
            .zip(receiver.type_args().iter().copied())
            .collect(),
        input_bounds: ReceiverInputBounds::from_parameters(&declaration.type_parameters),
    }
}
