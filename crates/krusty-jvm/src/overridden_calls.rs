//! JVM call-site realizations published by selected dependency declarations.
//!
//! Providers attach physical candidates while source declarations and target policy are joined.
//! This pass selects one only through the checked callable identity, then records the exact plan on
//! the expression. Emission consumes that plan without name lookup.

use krusty::backend::CheckedBackendCallables;
use krusty::fir::ResolvedFunctionOverrideTarget;
use krusty::ir::{Callee, IrExpr, IrFile, IrVirtualTarget};
use krusty::jvm::jvm_class_map::type_names_map_to_same_jvm_internal;
use krusty::libraries::{OverriddenCallKind, OverriddenCallRealization};
use krusty::types::TypeName;

use super::member_dispatch::{CheckedDispatchClassifiers, MissingClassifier};
use krusty::jvm::mapped_builtin_declarations::{
    type_safe_override_realization, OverriddenSignature,
};

fn callable_candidates(
    callables: &CheckedBackendCallables,
    target: krusty::fir::ExternalCallableId,
    kind: OverriddenCallKind,
) -> Vec<OverriddenCallRealization> {
    callables
        .callable(target)
        .map(|fact| {
            fact.overridden_call_realizations
                .iter()
                .filter(|candidate| candidate.kind == kind)
                .cloned()
                .collect()
        })
        .unwrap_or_default()
}

fn function_candidates(
    ir: &IrFile,
    callables: &CheckedBackendCallables,
    target: ResolvedFunctionOverrideTarget,
) -> Vec<OverriddenCallRealization> {
    let mut candidates = Vec::new();
    let mut pending = vec![target];
    let mut seen = krusty::fx_hash::HashSet::default();
    while let Some(current) = pending.pop() {
        if !seen.insert(current) {
            continue;
        }
        match current {
            ResolvedFunctionOverrideTarget::External(target) => {
                candidates.extend(callable_candidates(
                    callables,
                    target,
                    OverriddenCallKind::Function,
                ));
                if let Some(fact) = callables.callable(target) {
                    candidates.extend(fact.overridden_declarations.iter().filter_map(
                        |declaration| {
                            type_safe_override_realization(OverriddenSignature {
                                owner: declaration.owner,
                                name: &declaration.name,
                                receiver: declaration.receiver,
                                parameters: &declaration.params,
                                result: declaration.ret,
                            })
                        },
                    ));
                }
            }
            // The module declaration's record lists everything it overrides, through other module
            // overrides, wherever in the module either is declared.
            ResolvedFunctionOverrideTarget::Module(target) => {
                let overridden = ir
                    .referenced_module_callables
                    .get(&target)
                    .map_or(&[][..], |callable| &callable.overridden_declarations);
                for declaration in overridden {
                    if let ResolvedFunctionOverrideTarget::External(_) = declaration.target {
                        pending.push(declaration.target);
                    }
                    // A module record keeps any extension receiver among its parameters, so the
                    // policy signature never matches one.
                    candidates.extend(type_safe_override_realization(OverriddenSignature {
                        owner: declaration.owner,
                        name: &declaration.name,
                        receiver: None,
                        parameters: &declaration.parameters,
                        result: declaration.result,
                    }));
                }
            }
        }
    }
    candidates
}

/// The signature the receiver class gives a member it forwards to an interface delegate. The
/// forwarder is the class's own declaration of the member, with the type arguments its supertype
/// applies (`get(int): String` for `List<String> by delegate`), so kotlinc calls it rather than the
/// erased declaration the call selected.
pub(crate) fn delegated_forwarder_realization(
    ir: &IrFile,
    override_results: &crate::override_results::OverrideResults,
    receiver: TypeName,
    target: ResolvedFunctionOverrideTarget,
) -> Option<OverriddenCallRealization> {
    std::iter::once(receiver)
        .chain(ir.superclass_chain(receiver).iter().copied())
        .find_map(|class| {
            ir.function_overrides.get(&class)?.iter().find(|edge| {
                edge.overridden == target
                    && !edge.suspend
                    // A type-safe collection member's forwarder takes the erased checked parameter,
                    // which its own signature policy realizes.
                    && edge.collection_barrier.is_none()
                    && edge.implementation_function.is_some_and(|function| {
                        !ir.value_class_mangle_suffixes.contains_key(&function)
                    })
            })
        })
        .and_then(|edge| {
            let function = edge.implementation_function?;
            Some(OverriddenCallRealization {
                kind: OverriddenCallKind::DelegatedForwarder,
                declaration_owner: edge.overridden_owner,
                physical_name: edge.name.clone(),
                descriptor: crate::ir_emit::function_descriptor(ir, override_results, function),
            })
        })
}

fn property_getter_candidates(
    ir: &IrFile,
    callables: &CheckedBackendCallables,
    target: krusty::fir::ResolvedPropertyOverrideTarget,
) -> Vec<OverriddenCallRealization> {
    let mut candidates = Vec::new();
    let mut pending = vec![target];
    let mut seen = krusty::fx_hash::HashSet::default();
    while let Some(current) = pending.pop() {
        if !seen.insert(current) {
            continue;
        }
        match current {
            krusty::fir::ResolvedPropertyOverrideTarget::External(getter) => {
                candidates.extend(callable_candidates(
                    callables,
                    getter,
                    OverriddenCallKind::PropertyGetter,
                ));
            }
            krusty::fir::ResolvedPropertyOverrideTarget::Module(_) => {
                pending.extend(
                    ir.property_overrides
                        .values()
                        .flatten()
                        .filter(|edge| edge.implementation == current)
                        .map(|edge| edge.overridden),
                );
            }
        }
    }
    candidates
}

fn select(
    classifiers: &CheckedDispatchClassifiers<'_>,
    owner: TypeName,
    candidates: Vec<OverriddenCallRealization>,
) -> Result<Option<OverriddenCallRealization>, MissingClassifier> {
    for candidate in candidates {
        if type_names_map_to_same_jvm_internal(owner, candidate.declaration_owner)
            || super::member_dispatch::inherits(classifiers, owner, candidate.declaration_owner)?
        {
            return Ok(Some(candidate));
        }
    }
    Ok(None)
}

fn function_is_value_class_mangled(
    ir: &IrFile,
    callables: &CheckedBackendCallables,
    target: ResolvedFunctionOverrideTarget,
) -> bool {
    match target {
        ResolvedFunctionOverrideTarget::Module(callable) => {
            ir.checked_callable_functions.get(&callable).map_or_else(
                || {
                    ir.referenced_module_callables
                        .get(&callable)
                        .is_some_and(|declaration| {
                            crate::value_classes::member_signature_is_mangled(
                                ir,
                                declaration.parameters.iter(),
                                &declaration.result,
                            )
                        })
                },
                |function| ir.value_class_mangle_suffixes.contains_key(function),
            )
        }
        ResolvedFunctionOverrideTarget::External(external) => {
            callables.callable(external).is_some_and(|fact| {
                fact.visibility != krusty::types::Visibility::Internal
                    && crate::value_classes::member_signature_is_mangled(
                        ir,
                        fact.source_receiver.iter().chain(&fact.params),
                        &fact.ret,
                    )
            })
        }
    }
}

/// Select dependency call-site realizations after JVM transforms have finalized call owners.
pub(super) fn realize(
    ir: &mut IrFile,
    classifiers: &dyn krusty::backend::BackendClassifierSource,
    callables: &CheckedBackendCallables,
    property_realizations: &crate::property_realizations::PropertyRealizations,
    override_results: &crate::override_results::OverrideResults,
) -> Result<(), MissingClassifier> {
    let dispatch = CheckedDispatchClassifiers::new(ir, classifiers);
    let source_callables = ir
        .checked_callable_functions
        .iter()
        .map(|(&callable, &function)| (function, callable))
        .collect::<krusty::fx_hash::HashMap<_, _>>();
    let mut plans = Vec::new();
    for (raw, expression) in ir.exprs.iter().enumerate() {
        let id = u32::try_from(raw).expect("too many common IR expressions");
        let (plan_expression, owner, candidates) = match expression {
            IrExpr::Call {
                callee: call_callee,
                ..
            } if let Callee::Virtual { owner, target, .. } = &**call_callee => {
                let candidates = match target {
                    Some(IrVirtualTarget::Function(target))
                        if !function_is_value_class_mangled(ir, callables, *target) =>
                    {
                        function_candidates(ir, callables, *target)
                    }
                    Some(IrVirtualTarget::Function(_)) => Vec::new(),
                    Some(IrVirtualTarget::PropertyGetter(target)) => {
                        property_getter_candidates(ir, callables, *target)
                    }
                    // Every JVM special property is read-only; an overriding source setter has no
                    // overridden declaration whose getter policy could apply to it.
                    Some(IrVirtualTarget::PropertySetter(_)) | None => Vec::new(),
                };
                (id, *owner, candidates)
            }
            IrExpr::MethodCall { class, index, .. } => {
                let Some(declaration) = ir.classes.get(*class as usize) else {
                    continue;
                };
                let Some(function) = declaration.methods.get(*index as usize) else {
                    continue;
                };
                if ir.value_class_mangle_suffixes.contains_key(function) {
                    continue;
                }
                let Some(target) = source_callables.get(function) else {
                    continue;
                };
                let owner = super::member_dispatch::call_owner(
                    &dispatch,
                    declaration.fq_name_id(),
                    declaration.is_interface || declaration.is_annotation,
                    ir.dispatch_classes.get(&id).copied(),
                )?
                .0;
                let mut candidates = function_candidates(
                    ir,
                    callables,
                    ResolvedFunctionOverrideTarget::Module(*target),
                );
                candidates.extend(delegated_forwarder_realization(
                    ir,
                    override_results,
                    owner,
                    ResolvedFunctionOverrideTarget::Module(*target),
                ));
                (id, owner, candidates)
            }
            IrExpr::PropertyRead {
                owner,
                interface,
                operation: Some(operation),
                ..
            } => {
                let Some(crate::property_realizations::PropertyRealization::Local(target)) =
                    property_realizations.get(*operation)
                else {
                    continue;
                };
                let owner = super::member_dispatch::call_owner(
                    &dispatch,
                    *owner,
                    *interface,
                    ir.dispatch_classes.get(&id).copied(),
                )?
                .0;
                (
                    *operation,
                    owner,
                    property_getter_candidates(
                        ir,
                        callables,
                        krusty::fir::ResolvedPropertyOverrideTarget::Module(*target),
                    ),
                )
            }
            _ => continue,
        };
        if candidates.is_empty() {
            continue;
        }
        if let Some(realization) = select(&dispatch, owner, candidates)? {
            plans.push((plan_expression, realization));
        }
    }
    ir.jvm_overridden_call_realizations.extend(plans);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use krusty::backend::{BackendClassifierFact, BackendClassifierSource};
    use krusty::fx_hash::HashMap;
    use krusty::libraries::ClassifierAccess;
    use std::sync::Arc;

    #[derive(Default)]
    struct Facts(HashMap<TypeName, Arc<BackendClassifierFact>>);

    impl BackendClassifierSource for Facts {
        fn classifier(&self, classifier: TypeName) -> Option<Arc<BackendClassifierFact>> {
            self.0.get(&classifier).cloned()
        }
    }

    fn class(supertypes: &[TypeName]) -> Arc<BackendClassifierFact> {
        Arc::new(BackendClassifierFact {
            c_struct_var_type: None,
            klib_identity: None,
            runtime_exception: None,
            declaration_name: None,
            access: ClassifierAccess::Public,
            is_kotlin: true,
            mapped_builtin: false,
            source: true,
            outer_instance: None,
            kind: krusty::libraries::TypeKind::Class,
            is_abstract: false,
            is_extensible: true,
            supertypes: supertypes.into(),
            annotations: Box::new([]),
            own_type_parameter_count: 0,
            type_param_variances: Box::new([]),
            value_underlying: None,
            value_declaration: None,
            role: None,
            companion: None,
            enum_entries_accessor: None,
            creator_field_type: None,
            annotation_constructor: None,
        })
    }

    fn realization(owner: TypeName) -> OverriddenCallRealization {
        OverriddenCallRealization {
            kind: OverriddenCallKind::Function,
            declaration_owner: owner,
            physical_name: "physicalOperation".to_string(),
            descriptor: "()Ljava/lang/Object;".to_string(),
        }
    }

    #[test]
    fn selects_a_provider_plan_through_an_opaque_non_stdlib_hierarchy() {
        let base = krusty::types::type_name("review/DeclarationBase");
        let middle = krusty::types::type_name("review/DeclarationMiddle");
        let leaf = krusty::types::type_name("review/DeclarationLeaf");
        let mut facts = Facts::default();
        facts.0.insert(base, class(&[]));
        facts.0.insert(middle, class(&[base]));
        facts.0.insert(leaf, class(&[middle]));
        let ir = IrFile::default();
        let classifiers = CheckedDispatchClassifiers::new(&ir, &facts);
        let expected = realization(base);

        assert_eq!(
            select(&classifiers, leaf, vec![expected.clone()]),
            Ok(Some(expected))
        );
    }

    #[test]
    fn exact_declaration_identity_needs_no_classifier_fallback() {
        let owner = krusty::types::type_name("review/ExactDeclaration");
        let ir = IrFile::default();
        let facts = Facts::default();
        let classifiers = CheckedDispatchClassifiers::new(&ir, &facts);
        let expected = realization(owner);

        assert_eq!(
            select(&classifiers, owner, vec![expected.clone()]),
            Ok(Some(expected))
        );
    }
}
