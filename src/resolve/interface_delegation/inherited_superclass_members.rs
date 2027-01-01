//! The members a source class inherits from a dependency superclass as the implementation of an
//! interface member, frozen in Pass 1 ([`crate::fir::ResolvedInheritedSuperclassMember`]).
//!
//! `kotlin.Enum.compareTo` is such a member of every enum: a final member of the superclass that
//! implements `Comparable.compareTo`, which the class itself does not declare. The selection reads
//! the same override slots as every other override edge.

use crate::fir::{
    ResolvedDelegatedFunction, ResolvedInheritedSuperclassMember, ResolvedModuleIndex,
};
use crate::fx_hash::HashSet;
use crate::libraries::{FnKind, FunctionInfo};
use crate::symbol_source::{CompositeSource, SymbolSource};
use crate::types::{Ty, TypeName};

use super::{
    delegated_forwarder_parameter_identities, delegated_function_declaration,
    delegated_type_parameters, function_call,
};
use crate::resolve::SymbolTable;

pub(super) fn resolve_inherited_superclass_members(
    table: &SymbolTable,
    index: &ResolvedModuleIndex,
    source_file: u32,
    classifier: TypeName,
) -> Option<Vec<ResolvedInheritedSuperclassMember>> {
    let module = crate::module_symbols::ModuleSymbols::for_file(table, source_file);
    let symbols = CompositeSource::new(vec![
        &module as &dyn SymbolSource,
        table.libraries.as_ref() as &dyn SymbolSource,
    ]);
    inherited_superclass_members(&symbols, index, classifier)
}

fn inherited_superclass_members(
    source: &dyn SymbolSource,
    index: &ResolvedModuleIndex,
    classifier: TypeName,
) -> Option<Vec<ResolvedInheritedSuperclassMember>> {
    let own = Ty::obj_name(classifier);
    // The dependency classes among the class's ancestors, other than `kotlin.Any`.
    let mut superclasses = HashSet::default();
    let mut interfaces = Vec::new();
    let mut names = Vec::new();
    for (owner, applied, depth) in crate::symbol_resolver::applied_hierarchy(source, own) {
        if depth == 0 || owner == crate::types::wk::any() {
            continue;
        }
        // An ancestor no provider declares is the frontend's unresolved-supertype error, not a
        // member to forward.
        let Some(declaration) = source.classifier(owner) else {
            continue;
        };
        if declaration.is_interface() {
            interfaces.push(applied);
            continue;
        }
        if index.classifier_declaration(owner).is_some() {
            continue;
        }
        for name in declaration.declared_callable_order.iter() {
            if !names.contains(name) {
                names.push(name.clone());
            }
        }
        superclasses.insert(owner);
    }
    let mut members = Vec::new();
    for name in names {
        let declared = crate::symbol_resolver::member_declarations_in_hierarchy(source, own, &name);
        let functions = declared.functions();
        for implementation in functions.iter().filter(|function| {
            function.kind == FnKind::Member
                && superclasses.contains(&function.callable.owner)
                && function.flags.is_final
                && !function.flags.is_abstract
                && function.callable.external_identity.is_some()
        }) {
            let declared_by_interfaces = interfaces
                .iter()
                .flat_map(|interface| {
                    crate::resolve::override_plans::overridable_declared_functions(
                        source, *interface, &name,
                    )
                })
                .collect::<Vec<_>>();
            let obligations = declared_by_interfaces
                .iter()
                .filter(|obligation| {
                    crate::symbol_resolver::function_override_input_slots_match(
                        source,
                        obligation,
                        implementation,
                    )
                })
                .collect::<Vec<_>>();
            if obligations.is_empty() {
                continue;
            }
            members.push(ResolvedInheritedSuperclassMember {
                superclass: implementation.callable.owner,
                forwarder: forwarder(source, index, own, implementation, &obligations)?,
            });
        }
    }
    Some(members)
}

fn forwarder(
    source: &dyn SymbolSource,
    index: &ResolvedModuleIndex,
    own: Ty,
    implementation: &FunctionInfo,
    obligations: &[&FunctionInfo],
) -> Option<ResolvedDelegatedFunction> {
    let call = function_call(source, index, own, implementation)?;
    let mut overridden = Vec::new();
    for obligation in obligations {
        let declaration = delegated_function_declaration(source, index, own, obligation)?;
        if !overridden
            .iter()
            .any(|known: &crate::fir::ResolvedDelegatedFunctionDeclaration| {
                known.target == declaration.target
            })
        {
            overridden.push(declaration);
        }
    }
    let primary = overridden.first()?;
    let parameter_identities =
        delegated_forwarder_parameter_identities(&primary.parameter_identities);
    let parameter_count = call.parameters.len();
    Some(ResolvedDelegatedFunction {
        name: implementation.callable.name.to_string().into_boxed_str(),
        parameter_identities,
        type_parameters: delegated_type_parameters(source, implementation.generic_sig.as_ref())?,
        overridden: overridden.into_boxed_slice(),
        parameter_enhancements: vec![crate::libraries::TypeEnhancement::NONE; parameter_count]
            .into_boxed_slice(),
        call,
        hidden: false,
    })
}
