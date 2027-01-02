//! JVM call-site realizations published by selected dependency declarations.
//!
//! Providers attach physical candidates while source declarations and target policy are joined.
//! This pass selects one only through the checked callable identity, then records the exact plan on
//! the expression. Emission consumes that plan without name lookup.

use krusty::backend::CheckedBackendCallables;
use krusty::fir::ResolvedFunctionOverrideTarget;
use krusty::ir::{Callee, IrExpr, IrFile, IrVirtualTarget};
use krusty::jvm::jvm_class_map::type_names_map_to_same_jvm_internal;
use krusty::jvm::method_descriptors::{jvm_declared_ty, jvm_tys};
use krusty::libraries::{OverriddenCallKind, OverriddenCallRealization};
use krusty::types::TypeName;

use super::member_dispatch::{CheckedDispatchClassifiers, MissingClassifier};
use krusty::jvm::mapped_builtin_declarations::{
    mapped_property_override_realization, type_safe_override_realization, OverriddenSignature,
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

fn property_getter_candidates(
    ir: &IrFile,
    callables: &CheckedBackendCallables,
    receiver: TypeName,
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
            krusty::fir::ResolvedPropertyOverrideTarget::Module(property) => {
                if let Some(record) = ir.referenced_module_properties.get(&property) {
                    for declaration in &record.overridden_declarations {
                        pending.push(declaration.target);
                        candidates.extend(mapped_property_override_realization(
                            declaration.owner,
                            &declaration.name,
                            declaration.receiver,
                            declaration.context_count,
                            declaration.ty,
                        ));
                    }
                }
            }
        }
        for class in std::iter::once(receiver).chain(ir.superclass_chain(receiver).iter().copied())
        {
            let Some(edges) = ir.property_overrides.get(&class) else {
                continue;
            };
            for edge in edges {
                if edge.implementation_owner != class {
                    continue;
                }
                let Some(getter) = edge.implementation_getter else {
                    continue;
                };
                if edge.implementation.checked() != Some(current) && edge.overridden != current {
                    continue;
                }
                for sibling in edges {
                    if (sibling.implementation_owner == class
                        && sibling.implementation_getter == Some(getter))
                        || sibling.implementation.checked() == Some(current)
                    {
                        pending.push(sibling.overridden);
                    }
                }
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
        ResolvedFunctionOverrideTarget::External(external) => callables
            .callable_declaration(external)
            .is_some_and(|fact| {
                fact.visibility != krusty::types::Visibility::Internal
                    && crate::value_classes::member_signature_is_mangled(
                        ir,
                        fact.source_receiver.iter().chain(&fact.params),
                        &fact.ret,
                    )
            }),
    }
}

fn preorder_rank(preorder: &[TypeName], owner: TypeName) -> Option<usize> {
    preorder
        .iter()
        .position(|&supertype| type_names_map_to_same_jvm_internal(supertype, owner))
}

fn external_declared_owner(
    callables: &CheckedBackendCallables,
    external: krusty::fir::ExternalCallableId,
) -> Option<TypeName> {
    let fact = callables.callable_declaration(external)?;
    match fact.declaration_owner {
        Some(krusty::types::SemanticCallableOwner::Classifier(owner)) => Some(owner),
        _ => Some(fact.physical_owner),
    }
}

fn virtual_target_declared_owner(
    ir: &IrFile,
    callables: &CheckedBackendCallables,
    target: &IrVirtualTarget,
) -> Option<TypeName> {
    match target {
        IrVirtualTarget::Function(ResolvedFunctionOverrideTarget::External(ext))
        | IrVirtualTarget::PropertyGetter(krusty::fir::ResolvedPropertyOverrideTarget::External(
            ext,
        ))
        | IrVirtualTarget::PropertySetter(krusty::fir::ResolvedPropertyOverrideTarget::External(
            ext,
        )) => external_declared_owner(callables, *ext),
        IrVirtualTarget::Function(ResolvedFunctionOverrideTarget::Module(callable)) => ir
            .referenced_module_callables
            .get(callable)
            .and_then(|decl| decl.owner),
        IrVirtualTarget::PropertyGetter(krusty::fir::ResolvedPropertyOverrideTarget::Module(
            property,
        ))
        | IrVirtualTarget::PropertySetter(krusty::fir::ResolvedPropertyOverrideTarget::Module(
            property,
        )) => ir
            .referenced_module_properties
            .get(property)
            .and_then(|decl| decl.owner),
        IrVirtualTarget::DelegatedFunction { .. }
        | IrVirtualTarget::DelegatedPropertyGetter { .. }
        | IrVirtualTarget::DelegatedPropertySetter { .. } => None,
    }
}

#[derive(Clone, Copy)]
enum TargetOverrideKind {
    Function(ResolvedFunctionOverrideTarget),
    PropertyGetter(krusty::fir::ResolvedPropertyOverrideTarget),
    PropertySetter(krusty::fir::ResolvedPropertyOverrideTarget),
}

fn function_jvm_signature(
    ir: &IrFile,
    callables: &CheckedBackendCallables,
    override_results: &crate::override_results::OverrideResults,
    target: ResolvedFunctionOverrideTarget,
) -> Option<(String, String)> {
    match target {
        ResolvedFunctionOverrideTarget::External(ext) => {
            if let Some(fact) = callables.callable_declaration(ext) {
                if fact.descriptor.is_empty()
                    || function_is_value_class_mangled(ir, callables, target)
                {
                    return None;
                }
                let physical_name = fact.physical_name.as_deref().unwrap_or(&fact.name);
                return Some((
                    krusty::jvm::names::mapped_builtin_virtual_name(
                        fact.physical_owner,
                        physical_name,
                        &fact.descriptor,
                    )
                    .to_owned(),
                    fact.descriptor.clone(),
                ));
            }
            let header = callables.member_header(ext)?;
            if header.descriptor.is_empty() {
                return None;
            }
            Some((
                krusty::jvm::names::mapped_builtin_virtual_name(
                    header.physical_owner,
                    header.physical_name(),
                    &header.descriptor,
                )
                .to_owned(),
                header.descriptor,
            ))
        }
        ResolvedFunctionOverrideTarget::Module(callable) => {
            if let Some(&fid) = ir.checked_callable_functions.get(&callable) {
                if ir.value_class_mangle_suffixes.contains_key(&fid) {
                    return None;
                }
                return Some((
                    ir.functions[fid as usize].name.clone(),
                    crate::ir_emit::function_descriptor(ir, override_results, fid),
                ));
            }
            let declaration = ir.referenced_module_callables.get(&callable)?;
            if crate::internal_names::module_callable_is_mangled(declaration) {
                return None;
            }
            let name = crate::module_calls::header_jvm_name(&declaration.annotations)
                .ok()?
                .map_or_else(|| declaration.name.to_string(), str::to_owned);
            if crate::value_classes::module_member_jvm_name(
                ir,
                &name,
                &declaration.parameters,
                &declaration.result,
                declaration.is_suspend(),
            ) != name
            {
                return None;
            }
            let mut parameters = declaration
                .parameters
                .iter()
                .map(|&ty| krusty::jvm::bridge_erasure::bridge_erasure(ty))
                .collect::<Vec<_>>();
            let ret = if declaration.is_suspend() {
                parameters.push(krusty::types::Ty::obj("kotlin/coroutines/Continuation"));
                krusty::types::Ty::nullable(krusty::types::Ty::obj("kotlin/Any"))
            } else if let Some(primitive) = override_results.boxed_callable_result(ir, callable) {
                jvm_declared_ty(&krusty::types::Ty::nullable(primitive))
            } else {
                jvm_declared_ty(&krusty::jvm::bridge_erasure::bridge_erasure(
                    declaration.result,
                ))
            };
            Some((
                name,
                krusty::jvm::names::method_descriptor(&jvm_tys(&parameters), ret),
            ))
        }
    }
}

#[derive(Clone, Copy)]
struct FakeOverrideContext<'a> {
    ir: &'a IrFile,
    classifiers: &'a CheckedDispatchClassifiers<'a>,
    callables: &'a CheckedBackendCallables,
    override_results: &'a crate::override_results::OverrideResults,
}

fn external_overridden_signature(
    context: FakeOverrideContext<'_>,
    fact: &krusty::backend::BackendCallableFact,
    decl: &krusty::types::OverriddenDeclaration,
    expected_name: &str,
    jvm_name: String,
    is_property_getter: bool,
) -> Option<(String, String)> {
    let FakeOverrideContext {
        ir, classifiers, ..
    } = context;
    if fact.context_count > 0
        || fact.physical_name.is_some()
        || fact.visibility == krusty::types::Visibility::Internal
        || fact.name != expected_name
    {
        return None;
    }
    if crate::value_classes::member_signature_is_mangled(
        ir,
        decl.receiver.iter().chain(&decl.params),
        &decl.ret,
    ) {
        return None;
    }
    let is_suspend = !is_property_getter
        && fact
            .descriptor
            .ends_with("Lkotlin/coroutines/Continuation;)Ljava/lang/Object;");
    let mut parameters = decl
        .receiver
        .into_iter()
        .chain(decl.params.iter().copied())
        .map(krusty::jvm::bridge_erasure::bridge_erasure)
        .collect::<Vec<_>>();
    let ret = if is_suspend {
        parameters.push(krusty::types::Ty::obj("kotlin/coroutines/Continuation"));
        krusty::types::Ty::nullable(krusty::types::Ty::obj("kotlin/Any"))
    } else if decl.ret.is_jvm_scalar()
        && !decl.ret.is_unsigned()
        && fact.overridden_declarations.iter().any(|other| {
            other.owner != decl.owner
                && other.ret != decl.ret
                && !other.ret.is_jvm_scalar()
                && super::member_dispatch::inherits(classifiers, decl.owner, other.owner)
                    .unwrap_or(false)
        })
    {
        jvm_declared_ty(&krusty::types::Ty::nullable(decl.ret))
    } else {
        jvm_declared_ty(&krusty::jvm::bridge_erasure::bridge_erasure(decl.ret))
    };
    Some((
        jvm_name,
        krusty::jvm::names::method_descriptor(&jvm_tys(&parameters), ret),
    ))
}

fn consider_candidate(
    rank: Option<usize>,
    owner: TypeName,
    sig: Option<(String, String)>,
    best: &mut Option<(usize, TypeName, (String, String))>,
    limit_rank: usize,
) {
    let Some(rank) = rank else {
        return;
    };
    let best_rank = best.as_ref().map_or(limit_rank, |(r, _, _)| *r);
    if rank >= best_rank {
        return;
    }
    if let Some(sig) = sig {
        *best = Some((rank, owner, sig));
    }
}

fn fake_override_function_realization(
    context: FakeOverrideContext<'_>,
    owner: TypeName,
    declared_owner: TypeName,
    target: ResolvedFunctionOverrideTarget,
) -> Result<Option<OverriddenCallRealization>, MissingClassifier> {
    let FakeOverrideContext {
        ir,
        classifiers,
        callables,
        override_results,
    } = context;
    if type_names_map_to_same_jvm_internal(owner, declared_owner) {
        return Ok(None);
    }
    let preorder = super::member_dispatch::supertype_preorder(classifiers, owner)?;
    let Some(target_rank) = preorder_rank(&preorder, declared_owner) else {
        return Ok(None);
    };
    let Some(target_sig) = function_jvm_signature(ir, callables, override_results, target) else {
        return Ok(None);
    };
    let mut best: Option<(usize, TypeName, (String, String))> = None;
    let mut pending = vec![target];
    let mut seen = krusty::fx_hash::HashSet::default();
    if let Some(families) = ir.function_slot_families.get(&owner) {
        for slot in families
            .iter()
            .flat_map(|family| family.slots.iter())
            .filter(|slot| {
                !slot
                    .first()
                    .is_some_and(|member| member.declared_by_classifier)
                    && slot.iter().any(|member| member.target == target)
            })
        {
            for member in slot.iter() {
                if member.target == target {
                    continue;
                }
                pending.push(member.target);
                consider_candidate(
                    preorder_rank(&preorder, member.owner),
                    member.owner,
                    function_jvm_signature(ir, callables, override_results, member.target),
                    &mut best,
                    target_rank,
                );
            }
        }
    }
    while let Some(current) = pending.pop() {
        if !seen.insert(current) {
            continue;
        }
        match current {
            ResolvedFunctionOverrideTarget::Module(callable) => {
                for edge in ir
                    .function_overrides
                    .values()
                    .flatten()
                    .filter(|edge| edge.implementation == current)
                {
                    pending.push(edge.overridden);
                    consider_candidate(
                        preorder_rank(&preorder, edge.overridden_owner),
                        edge.overridden_owner,
                        function_jvm_signature(ir, callables, override_results, edge.overridden),
                        &mut best,
                        target_rank,
                    );
                }
                if let Some(record) = ir.referenced_module_callables.get(&callable) {
                    for decl in &record.overridden_declarations {
                        pending.push(decl.target);
                        let sig =
                            function_jvm_signature(ir, callables, override_results, decl.target);
                        consider_candidate(
                            preorder_rank(&preorder, decl.owner),
                            decl.owner,
                            sig,
                            &mut best,
                            target_rank,
                        );
                    }
                }
            }
            ResolvedFunctionOverrideTarget::External(ext) => {
                let Some(fact) = callables.callable_declaration(ext) else {
                    continue;
                };
                for decl in &fact.overridden_declarations {
                    let sig = external_overridden_signature(
                        context,
                        fact,
                        decl,
                        decl.name.as_ref(),
                        decl.name.to_string(),
                        false,
                    );
                    consider_candidate(
                        preorder_rank(&preorder, decl.owner),
                        decl.owner,
                        sig,
                        &mut best,
                        target_rank,
                    );
                }
            }
        }
    }
    let Some((_, best_owner, best_sig)) = best else {
        return Ok(None);
    };
    if best_sig == target_sig {
        return Ok(None);
    }
    Ok(Some(OverriddenCallRealization {
        kind: OverriddenCallKind::Function,
        declaration_owner: best_owner,
        physical_name: best_sig.0,
        descriptor: best_sig.1,
    }))
}

fn property_jvm_signature(
    ir: &IrFile,
    callables: &CheckedBackendCallables,
    override_results: &crate::override_results::OverrideResults,
    target: krusty::fir::ResolvedPropertyOverrideTarget,
    setter: bool,
) -> Option<(String, String)> {
    match target {
        krusty::fir::ResolvedPropertyOverrideTarget::External(ext) => {
            if setter {
                None
            } else {
                function_jvm_signature(
                    ir,
                    callables,
                    override_results,
                    ResolvedFunctionOverrideTarget::External(ext),
                )
            }
        }
        krusty::fir::ResolvedPropertyOverrideTarget::Module(property) => {
            if let Some(layout) = ir.local_property_layouts.get(&property) {
                match layout {
                    krusty::ir::IrLocalPropertyLayout::MemberExtension {
                        getter,
                        setter: set_fn,
                        ..
                    } => {
                        let fid = if setter { (*set_fn)? } else { *getter };
                        if ir.value_class_mangle_suffixes.contains_key(&fid) {
                            return None;
                        }
                        return Some((
                            ir.functions[fid as usize].name.clone(),
                            crate::ir_emit::function_descriptor(ir, override_results, fid),
                        ));
                    }
                    krusty::ir::IrLocalPropertyLayout::Member {
                        owner,
                        getter,
                        setter: set_fn,
                        name,
                        ty,
                        mutable,
                        context_parameters,
                        property: prop_idx,
                        ..
                    } => {
                        if setter && !*mutable {
                            return None;
                        }
                        let fid = if setter { *set_fn } else { *getter };
                        if let Some(fid) = fid {
                            if ir.value_class_mangle_suffixes.contains_key(&fid) {
                                return None;
                            }
                            return Some((
                                ir.functions[fid as usize].name.clone(),
                                crate::ir_emit::function_descriptor(ir, override_results, fid),
                            ));
                        }
                        if crate::value_classes::member_signature_is_mangled(
                            ir,
                            context_parameters.iter(),
                            ty,
                        ) {
                            return None;
                        }
                        let side = if setter {
                            krusty::ir::JvmAccessorSide::Setter
                        } else {
                            krusty::ir::JvmAccessorSide::Getter
                        };
                        let accessor_name = ir
                            .jvm_property_accessor_name(*owner, *prop_idx, side)
                            .map(str::to_owned)
                            .unwrap_or_else(|| {
                                if setter {
                                    krusty::names::property_setter_name(name)
                                } else {
                                    krusty::names::property_getter_name(name)
                                }
                            });
                        let mut params = context_parameters
                            .iter()
                            .map(|&t| krusty::jvm::bridge_erasure::bridge_erasure(t))
                            .collect::<Vec<_>>();
                        let ret = if setter {
                            params.push(krusty::jvm::bridge_erasure::bridge_erasure(*ty));
                            krusty::types::Ty::Unit
                        } else if let Some(primitive) =
                            override_results.boxed_property_result(ir, property)
                        {
                            jvm_declared_ty(&krusty::types::Ty::nullable(primitive))
                        } else {
                            jvm_declared_ty(&krusty::jvm::bridge_erasure::bridge_erasure(*ty))
                        };
                        return Some((
                            accessor_name,
                            krusty::jvm::names::method_descriptor(&jvm_tys(&params), ret),
                        ));
                    }
                    krusty::ir::IrLocalPropertyLayout::TopLevelStorage { .. }
                    | krusty::ir::IrLocalPropertyLayout::TopLevelAccessor { .. } => return None,
                }
            }
            let declaration = ir.referenced_module_properties.get(&property)?;
            if setter && !declaration.mutable {
                return None;
            }
            if (!setter && crate::internal_names::module_getter_is_mangled(declaration))
                || (setter && crate::internal_names::module_setter_is_mangled(declaration))
            {
                return None;
            }
            let accessor_name =
                crate::module_calls::module_property_accessor_name(declaration, setter).ok()?;
            let mut value_params = declaration.context_parameters.clone();
            if let Some(receiver) = declaration.extension_receiver {
                value_params.push(receiver);
            }
            let (check_params, check_ret) = if setter {
                value_params.push(declaration.ty);
                (value_params.as_slice(), krusty::types::Ty::Unit)
            } else {
                (value_params.as_slice(), declaration.ty)
            };
            if crate::value_classes::module_member_jvm_name(
                ir,
                &accessor_name,
                check_params,
                &check_ret,
                false,
            ) != accessor_name
            {
                return None;
            }
            let params = check_params
                .iter()
                .map(|&ty| krusty::jvm::bridge_erasure::bridge_erasure(ty))
                .collect::<Vec<_>>();
            let ret = if setter {
                krusty::types::Ty::Unit
            } else if let Some(primitive) = override_results.boxed_property_result(ir, property) {
                jvm_declared_ty(&krusty::types::Ty::nullable(primitive))
            } else {
                jvm_declared_ty(&krusty::jvm::bridge_erasure::bridge_erasure(declaration.ty))
            };
            Some((
                accessor_name,
                krusty::jvm::names::method_descriptor(&jvm_tys(&params), ret),
            ))
        }
    }
}

fn property_edge_overridden_signature(
    ir: &IrFile,
    callables: &CheckedBackendCallables,
    override_results: &crate::override_results::OverrideResults,
    edge: &krusty::ir::IrPropertyOverride,
    setter: bool,
) -> Option<(String, String)> {
    match edge.overridden {
        krusty::fir::ResolvedPropertyOverrideTarget::Module(_) => {
            property_jvm_signature(ir, callables, override_results, edge.overridden, setter)
        }
        krusty::fir::ResolvedPropertyOverrideTarget::External(ext) => {
            if !setter {
                return property_jvm_signature(
                    ir,
                    callables,
                    override_results,
                    edge.overridden,
                    false,
                );
            }
            let fact = callables.callable_declaration(ext)?;
            let getter_name = krusty::names::property_getter_name(&edge.name);
            if fact.visibility == krusty::types::Visibility::Internal
                || fact.physical_name.is_some()
                || fact.name != getter_name
            {
                return None;
            }
            let mut params = edge.declared_contexts.clone();
            if let Some(receiver) = edge.declared_receiver {
                params.push(receiver);
            }
            params.push(edge.declared_type);
            if crate::value_classes::member_signature_is_mangled(
                ir,
                params.iter(),
                &krusty::types::Ty::Unit,
            ) {
                return None;
            }
            let erased = params
                .into_iter()
                .map(krusty::jvm::bridge_erasure::bridge_erasure)
                .collect::<Vec<_>>();
            Some((
                krusty::names::property_setter_name(&edge.name),
                krusty::jvm::names::method_descriptor(&jvm_tys(&erased), krusty::types::Ty::Unit),
            ))
        }
    }
}

fn fake_override_property_realization(
    context: FakeOverrideContext<'_>,
    owner: TypeName,
    declared_owner: TypeName,
    target: krusty::fir::ResolvedPropertyOverrideTarget,
    setter: bool,
) -> Result<Option<OverriddenCallRealization>, MissingClassifier> {
    let FakeOverrideContext {
        ir,
        classifiers,
        callables,
        override_results,
    } = context;
    if type_names_map_to_same_jvm_internal(owner, declared_owner) {
        return Ok(None);
    }
    let preorder = super::member_dispatch::supertype_preorder(classifiers, owner)?;
    let Some(target_rank) = preorder_rank(&preorder, declared_owner) else {
        return Ok(None);
    };
    let Some(target_sig) = property_jvm_signature(ir, callables, override_results, target, setter)
    else {
        return Ok(None);
    };
    let mut best: Option<(usize, TypeName, (String, String))> = None;
    let mut pending = vec![target];
    let mut seen = krusty::fx_hash::HashSet::default();
    while let Some(current) = pending.pop() {
        if !seen.insert(current) {
            continue;
        }
        match current {
            krusty::fir::ResolvedPropertyOverrideTarget::Module(_) => {
                for edge in ir
                    .property_overrides
                    .values()
                    .flatten()
                    .filter(|edge| edge.implementation == current.into())
                {
                    if setter && edge.overridden_setter_value.is_none() {
                        continue;
                    }
                    pending.push(edge.overridden);
                    consider_candidate(
                        preorder_rank(&preorder, edge.overridden_owner),
                        edge.overridden_owner,
                        property_edge_overridden_signature(
                            ir,
                            callables,
                            override_results,
                            edge,
                            setter,
                        ),
                        &mut best,
                        target_rank,
                    );
                }
            }
            krusty::fir::ResolvedPropertyOverrideTarget::External(ext) if !setter => {
                let Some(fact) = callables.callable_declaration(ext) else {
                    continue;
                };
                for decl in &fact.overridden_declarations {
                    let expected_getter = krusty::names::property_getter_name(&decl.name);
                    let sig = external_overridden_signature(
                        context,
                        fact,
                        decl,
                        &expected_getter,
                        expected_getter.clone(),
                        true,
                    );
                    consider_candidate(
                        preorder_rank(&preorder, decl.owner),
                        decl.owner,
                        sig,
                        &mut best,
                        target_rank,
                    );
                }
            }
            krusty::fir::ResolvedPropertyOverrideTarget::External(_) => {}
        }
    }
    let Some((_, best_owner, best_sig)) = best else {
        return Ok(None);
    };
    if best_sig == target_sig {
        return Ok(None);
    }
    Ok(Some(OverriddenCallRealization {
        kind: if setter {
            OverriddenCallKind::Function
        } else {
            OverriddenCallKind::PropertyGetter
        },
        declaration_owner: best_owner,
        physical_name: best_sig.0,
        descriptor: best_sig.1,
    }))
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
        let (plan_expression, owner, declared_owner, candidates, fake_override) = match expression {
            IrExpr::Call {
                callee: call_callee,
                ..
            } if let Callee::Virtual {
                owner,
                interface,
                params,
                target,
                ..
            } = &**call_callee =>
            {
                let (dispatch_owner, declared_owner) = if params.is_some() {
                    let is_iface = *interface
                        || dispatch
                            .classifier(*owner)
                            .is_some_and(|class| class.interface);
                    (
                        super::member_dispatch::call_owner(
                            &dispatch,
                            *owner,
                            is_iface,
                            ir.dispatch_classes.get(&id).copied(),
                        )?
                        .0,
                        Some(*owner),
                    )
                } else {
                    (
                        *owner,
                        target.as_ref().and_then(|target| {
                            virtual_target_declared_owner(ir, callables, target)
                        }),
                    )
                };
                let (candidates, fake_override) = match target {
                    Some(IrVirtualTarget::Function(target))
                        if !function_is_value_class_mangled(ir, callables, *target) =>
                    {
                        (
                            function_candidates(ir, callables, *target),
                            Some(TargetOverrideKind::Function(*target)),
                        )
                    }
                    Some(
                        IrVirtualTarget::Function(_)
                        | IrVirtualTarget::DelegatedFunction { .. }
                        | IrVirtualTarget::DelegatedPropertyGetter { .. }
                        | IrVirtualTarget::DelegatedPropertySetter { .. },
                    ) => (Vec::new(), None),
                    Some(IrVirtualTarget::PropertyGetter(target)) => (
                        property_getter_candidates(ir, callables, dispatch_owner, *target),
                        Some(TargetOverrideKind::PropertyGetter(*target)),
                    ),
                    Some(IrVirtualTarget::PropertySetter(target)) => (
                        Vec::new(),
                        Some(TargetOverrideKind::PropertySetter(*target)),
                    ),
                    None => (Vec::new(), None),
                };
                (
                    id,
                    dispatch_owner,
                    declared_owner,
                    candidates,
                    fake_override,
                )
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
                let declared_owner = declaration.fq_name_id();
                let owner = super::member_dispatch::call_owner(
                    &dispatch,
                    declared_owner,
                    declaration.is_interface || declaration.is_annotation,
                    ir.dispatch_classes.get(&id).copied(),
                )?
                .0;
                if let Some(target) = source_callables.get(function) {
                    let override_target = ResolvedFunctionOverrideTarget::Module(*target);
                    let candidates = function_candidates(ir, callables, override_target);
                    let fake_override = (!ir.method_visibility(*function).is_private())
                        .then_some(TargetOverrideKind::Function(override_target));
                    (id, owner, Some(declared_owner), candidates, fake_override)
                } else if let Some(prop_target) = ir
                    .property_overrides
                    .get(&declared_owner)
                    .and_then(|edges| {
                        edges.iter().find_map(|edge| {
                            (edge.implementation_owner == declared_owner
                                && edge.implementation_getter == Some(*function))
                            .then_some(edge.implementation.checked())
                            .flatten()
                        })
                    })
                {
                    let candidates = property_getter_candidates(ir, callables, owner, prop_target);
                    let fake_override = (!ir.method_visibility(*function).is_private())
                        .then_some(TargetOverrideKind::PropertyGetter(prop_target));
                    (id, owner, Some(declared_owner), candidates, fake_override)
                } else {
                    continue;
                }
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
                let declared_owner = *owner;
                let owner = super::member_dispatch::call_owner(
                    &dispatch,
                    declared_owner,
                    *interface,
                    ir.dispatch_classes
                        .get(operation)
                        .or_else(|| ir.dispatch_classes.get(&id))
                        .copied(),
                )?
                .0;
                let override_target = krusty::fir::ResolvedPropertyOverrideTarget::Module(*target);
                (
                    *operation,
                    owner,
                    Some(declared_owner),
                    property_getter_candidates(ir, callables, owner, override_target),
                    Some(TargetOverrideKind::PropertyGetter(override_target)),
                )
            }
            IrExpr::PropertyWrite {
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
                let declared_owner = *owner;
                let owner = super::member_dispatch::call_owner(
                    &dispatch,
                    declared_owner,
                    *interface,
                    ir.dispatch_classes
                        .get(operation)
                        .or_else(|| ir.dispatch_classes.get(&id))
                        .copied(),
                )?
                .0;
                (
                    *operation,
                    owner,
                    Some(declared_owner),
                    Vec::new(),
                    Some(TargetOverrideKind::PropertySetter(
                        krusty::fir::ResolvedPropertyOverrideTarget::Module(*target),
                    )),
                )
            }
            _ => continue,
        };
        let realization = if let Some(realization) = select(&dispatch, owner, candidates)? {
            Some(realization)
        } else if let (Some(declared_owner), Some(override_kind)) = (declared_owner, fake_override)
        {
            let context = FakeOverrideContext {
                ir,
                classifiers: &dispatch,
                callables,
                override_results,
            };
            match override_kind {
                TargetOverrideKind::Function(target) => {
                    fake_override_function_realization(context, owner, declared_owner, target)?
                }
                TargetOverrideKind::PropertyGetter(target) => fake_override_property_realization(
                    context,
                    owner,
                    declared_owner,
                    target,
                    false,
                )?,
                TargetOverrideKind::PropertySetter(target) => fake_override_property_realization(
                    context,
                    owner,
                    declared_owner,
                    target,
                    true,
                )?,
            }
        } else {
            None
        };
        if let Some(realization) = realization {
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
            own_type_parameter_names: Box::default(),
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

    #[test]
    fn fake_override_selects_earlier_supertype_signature_when_different() {
        let foo = krusty::types::type_name("review/Foo");
        let foo2 = krusty::types::type_name("review/Foo2");
        let foo3 = krusty::types::type_name("review/Foo3");
        let base = krusty::types::type_name("review/Base");

        let mut facts = Facts::default();
        let iface = |supertypes: &[TypeName]| {
            let mut fact = (*class(supertypes)).clone();
            fact.kind = krusty::libraries::TypeKind::Interface;
            Arc::new(fact)
        };
        facts.0.insert(foo, iface(&[]));
        facts.0.insert(foo2, iface(&[foo]));
        facts.0.insert(foo3, iface(&[foo, foo2]));
        facts.0.insert(base, class(&[foo3]));

        let mut ir = IrFile::default();
        let target_callable = krusty::fir::CallableId::from_raw(1);
        let overridden_callable = krusty::fir::CallableId::from_raw(2);
        let module_source = krusty::ir::IrModuleSource {
            source: krusty::fir::SourceFileId::from_raw(0),
            package: krusty::types::type_name("review"),
        };
        let make_callable =
            |owner: TypeName, param: krusty::types::Ty| krusty::ir::IrModuleCallable {
                source: module_source,
                name: Box::from("test"),
                owner: Some(owner),
                owner_kind: Some(krusty::ir::IrClassifierKind::Interface),
                visibility: krusty::types::Visibility::Public,
                flags: krusty::fir::DeclarationFlags::default(),
                parameters: Box::from([param]),
                vararg_parameter: None,
                default_parameters: Box::default(),
                type_parameters: Box::default(),
                owner_type_parameters: Box::default(),
                parameter_identities: Box::default(),
                result: krusty::types::Ty::obj("java/lang/String"),
                annotations: Box::default(),
                placement: krusty::ir::IrStaticPlacement::Package,
                overridden_results: Box::default(),
                overridden_declarations: Box::default(),
            };
        let mut target_record = make_callable(foo2, krusty::types::Ty::obj("java/lang/String"));
        target_record.overridden_declarations = Box::from([krusty::ir::IrOverriddenFunction {
            target: ResolvedFunctionOverrideTarget::Module(overridden_callable),
            owner: foo,
            name: Box::from("test"),
            parameters: Box::from([krusty::types::Ty::ty_param(
                "T",
                krusty::types::Ty::obj("kotlin/Any"),
            )]),
            result: krusty::types::Ty::obj("java/lang/String"),
        }]);
        let overridden_record = make_callable(
            foo,
            krusty::types::Ty::ty_param("T", krusty::types::Ty::obj("kotlin/Any")),
        );
        ir.referenced_module_callables
            .insert(target_callable, target_record);
        ir.referenced_module_callables
            .insert(overridden_callable, overridden_record);

        let classifiers = CheckedDispatchClassifiers::new(&ir, &facts);
        let callables = CheckedBackendCallables::default();
        let override_results = crate::override_results::OverrideResults::default();
        let target = ResolvedFunctionOverrideTarget::Module(target_callable);
        let context = FakeOverrideContext {
            ir: &ir,
            classifiers: &classifiers,
            callables: &callables,
            override_results: &override_results,
        };

        assert_eq!(
            fake_override_function_realization(context, base, foo2, target),
            Ok(Some(OverriddenCallRealization {
                kind: OverriddenCallKind::Function,
                declaration_owner: foo,
                physical_name: "test".to_string(),
                descriptor: "(Ljava/lang/Object;)Ljava/lang/String;".to_string(),
            }))
        );
        assert_eq!(
            fake_override_function_realization(context, foo2, foo2, target),
            Ok(None)
        );

        let reversed = krusty::types::type_name("review/Reversed");
        facts.0.insert(reversed, class(&[foo2, foo]));
        let classifiers = CheckedDispatchClassifiers::new(&ir, &facts);
        let context = FakeOverrideContext {
            ir: &ir,
            classifiers: &classifiers,
            callables: &callables,
            override_results: &override_results,
        };
        assert_eq!(
            fake_override_function_realization(context, reversed, foo2, target),
            Ok(None)
        );
    }

    struct GetterTable(HashMap<krusty::fir::ExternalCallableId, OverriddenCallRealization>);

    impl krusty::symbol_source::SymbolSource for GetterTable {
        fn external_callable(
            &self,
            identity: krusty::fir::ExternalCallableId,
        ) -> Option<krusty::libraries::ExternalCallableRealization> {
            let realization = self.0.get(&identity)?.clone();
            let mut callable = krusty::libraries::LibraryCallable::library(
                realization.declaration_owner,
                &realization.physical_name,
                Vec::new(),
                krusty::types::Ty::Int,
                krusty::types::Ty::Int,
                &realization.descriptor,
            );
            callable.overridden_call_realizations = Box::from([realization]);
            let owner = callable.owner;
            Some(krusty::libraries::ExternalCallableRealization {
                callable,
                kind: krusty::libraries::ExternalCallableKind::Member,
                companion_extension: false,
                declaration_owner: Some(krusty::types::SemanticCallableOwner::Classifier(owner)),
                parameter_identities: Box::new([]),
                declaration_signature: None,
                dependency_callable: None,
                direct_c_function: None,
                struct_member: None,
                klib_body_companion_receiver: None,
                klib_body_type_parameters: Box::new([]),
                klib_body_declaration_modifiers: None,
                klib_body_class_contract: None,
                klib_body_accessor: None,
                klib_body_vararg_index: None,
                klib_body_parameter_defaults: None,
                declares_parameter_defaults: false,
                default_parameters: Default::default(),
                composable_parameters: Default::default(),
                synthetic_parameters: Default::default(),
                klib_compiled_function_parameters: None,
                target_scheme: None,
            })
        }
    }

    fn module_property_with_overridden_declarations(
        owner: TypeName,
        overridden: &[krusty::ir::IrOverriddenProperty],
    ) -> krusty::ir::IrModuleProperty {
        krusty::ir::IrModuleProperty {
            source: krusty::ir::IrModuleSource {
                source: krusty::fir::SourceFileId::from_raw(0),
                package: krusty::types::type_name("review"),
            },
            name: "size".to_owned(),
            ty: krusty::types::Ty::Int,
            context_parameters: Vec::new(),
            extension_receiver: None,
            mutable: false,
            owner: Some(owner),
            owner_kind: Some(krusty::ir::IrClassifierKind::Class),
            companion_associated: false,
            companion_owner: None,
            visibility: krusty::types::Visibility::Public,
            setter_visibility: krusty::types::Visibility::Public,
            setter_parameter: None,
            annotations: Box::new([]),
            property_annotations: Box::new([]),
            getter_annotations: Box::new([]),
            setter_annotations: Box::new([]),
            flags: Default::default(),
            actualized_expect: false,
            placement: krusty::ir::IrStaticPlacement::Package,
            compile_time_constant: None,
            overridden_types: Box::new([]),
            overridden_declarations: overridden.into(),
            type_parameters: Box::new([]),
            owner_type_parameters: Box::new([]),
        }
    }

    fn freeze_getter_realization(
        ir: &IrFile,
        ext_id: krusty::fir::ExternalCallableId,
        collection: TypeName,
    ) -> (CheckedBackendCallables, OverriddenCallRealization) {
        let expected = OverriddenCallRealization {
            kind: OverriddenCallKind::PropertyGetter,
            declaration_owner: collection,
            physical_name: "size".to_string(),
            descriptor: "()I".to_string(),
        };
        let mut table = GetterTable(HashMap::default());
        table.0.insert(ext_id, expected.clone());
        let callables = CheckedBackendCallables::freeze(ir, &table).expect("frozen externals");
        (callables, expected)
    }

    fn property_override_edge(
        implementation: krusty::fir::ResolvedPropertyOverrideTarget,
        implementation_getter: Option<krusty::ir::FunId>,
        implementation_owner: TypeName,
        overridden: krusty::fir::ResolvedPropertyOverrideTarget,
        overridden_owner: TypeName,
    ) -> krusty::ir::IrPropertyOverride {
        krusty::ir::IrPropertyOverride {
            implementation: implementation.into(),
            implementation_getter,
            implementation_setter: None,
            implementation_owner,
            overridden,
            overridden_owner,
            overridden_is_interface: true,
            name: "size".to_owned(),
            declared_type: krusty::types::Ty::Int,
            applied_type: krusty::types::Ty::Int,
            implementation_type: krusty::types::Ty::Int,
            declared_receiver: None,
            implementation_receiver: None,
            declared_contexts: Vec::new(),
            implementation_contexts: Vec::new(),
            declared_context_identities: Vec::new(),
            overridden_setter_value: None,
            implementation_mutable: false,
            has_kotlin_superclass_override: false,
            depth: 1,
        }
    }

    #[test]
    fn inherited_non_collection_property_ignores_subclass_collection_bridge_edge() {
        let a1 = krusty::types::type_name("review/A1");
        let a2 = krusty::types::type_name("review/A2");
        let collection = krusty::types::type_name("kotlin/collections/Collection");
        let a1_size = krusty::fir::ResolvedPropertyOverrideTarget::Module(
            krusty::fir::PropertyId::from_raw(1),
        );
        let ext_size = krusty::fir::ExternalCallableId::from_raw(10);
        let ext_target = krusty::fir::ResolvedPropertyOverrideTarget::External(ext_size);

        let mut ir = IrFile::default();
        ir.referenced_module_properties.insert(
            krusty::fir::PropertyId::from_raw(1),
            module_property_with_overridden_declarations(a1, &[]),
        );
        ir.property_overrides.insert(
            a2,
            vec![property_override_edge(
                a1_size, None, a1, ext_target, collection,
            )],
        );

        let (callables, _) = freeze_getter_realization(&ir, ext_size, collection);
        assert!(property_getter_candidates(&ir, &callables, a2, a1_size).is_empty());
    }

    #[test]
    fn module_property_override_uses_own_overridden_declarations_across_files() {
        let c1 = krusty::types::type_name("review/C1");
        let c2 = krusty::types::type_name("review/C2");
        let collection = krusty::types::type_name("kotlin/collections/Collection");
        let c1_size = krusty::fir::ResolvedPropertyOverrideTarget::Module(
            krusty::fir::PropertyId::from_raw(2),
        );
        let ext_size = krusty::fir::ExternalCallableId::from_raw(11);
        let ext_target = krusty::fir::ResolvedPropertyOverrideTarget::External(ext_size);

        let mut ir = IrFile::default();
        ir.referenced_module_properties.insert(
            krusty::fir::PropertyId::from_raw(2),
            module_property_with_overridden_declarations(
                c1,
                &[krusty::ir::IrOverriddenProperty {
                    target: ext_target,
                    owner: collection,
                    name: Box::from("size"),
                    receiver: None,
                    context_count: 0,
                    ty: krusty::types::Ty::Int,
                }],
            ),
        );

        let expected = OverriddenCallRealization {
            kind: OverriddenCallKind::PropertyGetter,
            declaration_owner: collection,
            physical_name: "size".to_string(),
            descriptor: "()I".to_string(),
        };
        assert_eq!(
            property_getter_candidates(&ir, &CheckedBackendCallables::default(), c2, c1_size),
            vec![expected]
        );
    }

    #[test]
    fn delegated_property_forwarder_bridges_non_collection_interface_and_collection_getter() {
        let i1 = krusty::types::type_name("review/I1");
        let delegated = krusty::types::type_name("review/Delegated");
        let collection = krusty::types::type_name("kotlin/collections/Collection");
        let i1_size = krusty::fir::ResolvedPropertyOverrideTarget::Module(
            krusty::fir::PropertyId::from_raw(3),
        );
        let ext_size = krusty::fir::ExternalCallableId::from_raw(12);
        let ext_target = krusty::fir::ResolvedPropertyOverrideTarget::External(ext_size);

        for edges in [
            vec![
                property_override_edge(i1_size, Some(0), delegated, i1_size, i1),
                property_override_edge(i1_size, Some(0), delegated, ext_target, collection),
            ],
            vec![
                property_override_edge(i1_size, Some(0), delegated, ext_target, collection),
                property_override_edge(i1_size, Some(0), delegated, i1_size, i1),
            ],
            vec![
                property_override_edge(i1_size, Some(0), delegated, i1_size, i1),
                property_override_edge(i1_size, None, i1, ext_target, collection),
            ],
        ] {
            let mut ir = IrFile::default();
            ir.referenced_module_properties.insert(
                krusty::fir::PropertyId::from_raw(3),
                module_property_with_overridden_declarations(i1, &[]),
            );
            ir.property_overrides.insert(delegated, edges);

            let (callables, expected) = freeze_getter_realization(&ir, ext_size, collection);
            assert!(property_getter_candidates(&ir, &callables, i1, i1_size).is_empty());
            assert_eq!(
                property_getter_candidates(&ir, &callables, delegated, i1_size),
                vec![expected]
            );
        }
    }

    #[test]
    fn realize_populates_delegated_forwarder_getter_and_skips_inherited_delegated_base() {
        let i1 = krusty::types::type_name("review/I1");
        let delegated = krusty::types::type_name("review/Delegated");
        let base = krusty::types::type_name("review/Base");
        let sub = krusty::types::type_name("review/Sub");
        let collection = krusty::types::type_name("kotlin/collections/Collection");

        let mut facts = Facts::default();
        facts.0.insert(i1, class(&[]));
        facts.0.insert(collection, class(&[]));
        facts.0.insert(delegated, class(&[i1, collection]));
        facts.0.insert(base, class(&[i1]));
        facts.0.insert(sub, class(&[base, collection]));

        let i1_size = krusty::fir::ResolvedPropertyOverrideTarget::Module(
            krusty::fir::PropertyId::from_raw(4),
        );
        let ext_size = krusty::fir::ExternalCallableId::from_raw(13);
        let ext_target = krusty::fir::ResolvedPropertyOverrideTarget::External(ext_size);

        let mut ir = IrFile::default();
        ir.referenced_module_properties.insert(
            krusty::fir::PropertyId::from_raw(4),
            module_property_with_overridden_declarations(i1, &[]),
        );
        let make_getter = |owner| krusty::ir::IrFunction {
            name: "getSize".to_owned(),
            params: Vec::new(),
            ret: krusty::types::Ty::Int,
            body: None,
            is_static: false,
            dispatch_receiver: Some(owner),
            param_checks: Vec::new(),
        };
        let delegated_getter = ir.add_fun(make_getter(delegated));
        let base_getter = ir.add_fun(make_getter(base));

        let mut delegated_class = krusty::ir::IrClass::synthetic(delegated);
        delegated_class.is_source_declared = true;
        delegated_class.methods.push(delegated_getter);
        let delegated_class_id = ir.add_class(delegated_class);

        let mut base_class = krusty::ir::IrClass::synthetic(base);
        base_class.is_source_declared = true;
        base_class.methods.push(base_getter);
        let base_class_id = ir.add_class(base_class);

        let mut sub_class = krusty::ir::IrClass::synthetic(sub);
        sub_class.is_source_declared = true;
        ir.add_class(sub_class);

        ir.property_overrides.insert(
            delegated,
            vec![
                property_override_edge(i1_size, Some(delegated_getter), delegated, i1_size, i1),
                property_override_edge(
                    i1_size,
                    Some(delegated_getter),
                    delegated,
                    ext_target,
                    collection,
                ),
            ],
        );
        ir.property_overrides.insert(
            base,
            vec![property_override_edge(
                i1_size,
                Some(base_getter),
                base,
                i1_size,
                i1,
            )],
        );
        ir.property_overrides.insert(
            sub,
            vec![
                property_override_edge(i1_size, Some(base_getter), base, i1_size, i1),
                property_override_edge(i1_size, None, base, ext_target, collection),
            ],
        );

        let receiver = ir.add_expr(IrExpr::GetValue(0));
        let delegated_call = ir.add_expr(IrExpr::MethodCall {
            class: delegated_class_id,
            index: 0,
            receiver,
            args: Vec::new(),
            type_arguments: Box::default(),
        });
        let sub_call = ir.add_expr(IrExpr::MethodCall {
            class: base_class_id,
            index: 0,
            receiver,
            args: Vec::new(),
            type_arguments: Box::default(),
        });
        ir.dispatch_classes.insert(sub_call, sub);

        let (callables, expected) = freeze_getter_realization(&ir, ext_size, collection);
        let property_realizations = crate::property_realizations::PropertyRealizations::default();
        let override_results = crate::override_results::OverrideResults::default();
        realize(
            &mut ir,
            &facts,
            &callables,
            &property_realizations,
            &override_results,
        )
        .expect("realize succeeds");

        assert_eq!(
            ir.jvm_overridden_call_realizations.get(&delegated_call),
            Some(&expected)
        );
        assert_eq!(ir.jvm_overridden_call_realizations.get(&sub_call), None);
    }
}
