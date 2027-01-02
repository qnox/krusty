//! Pass-1 resolution of interface-delegation forwarding declarations.
//!
//! Providers expose direct declarations and direct supertypes. This module applies the delegated
//! interface, closes that hierarchy through the common symbol source, selects one effective
//! declaration per Kotlin override slot, and publishes only pending-free forwarding facts. Common
//! lowering must never repeat this walk.

use crate::fx_hash::HashSet;
use std::collections::VecDeque;

mod delegate_calls;
mod inherited_superclass_members;

use super::body_local_property_selection::BodyLocalProperties;
pub(super) use delegate_calls::delegate_member_calls;

use crate::fir::{
    PlatformMember, ResolvedDelegatedCall, ResolvedDelegatedCallTarget,
    ResolvedDelegatedContextParameter, ResolvedDelegatedFunction,
    ResolvedDelegatedFunctionDeclaration, ResolvedDelegatedMember, ResolvedDelegatedModuleTarget,
    ResolvedDelegatedProperty, ResolvedDelegatedPropertyDeclaration,
    ResolvedDelegatedTypeParameter, ResolvedFunctionOverrideTarget,
    ResolvedInterfaceDelegateSource, ResolvedInterfaceDelegation, ResolvedModuleIndex, ResolvedTy,
    ResolvedTypeParameterBound,
};
use crate::libraries::{FnKind, FunctionInfo, PropKind, PropertyInfo};
use crate::symbol_source::{CompositeSource, SymbolSource};
use crate::types::{Ty, TypeName};

use super::override_plans::realizers::{
    can_realize_interface_property, can_realize_interface_property_setter,
};
use super::SymbolTable;

fn applied_function_parameters(function: &FunctionInfo) -> Vec<Ty> {
    let mut parameters = function.semantic_params().to_vec();
    if function.kind == FnKind::Extension {
        let receiver = function
            .semantic_receiver()
            .expect("a normalized extension declaration has a receiver");
        parameters.insert(function.context_count.min(parameters.len()), receiver);
    }
    parameters
}

fn hierarchy_names(source: &dyn SymbolSource, root: Ty) -> Option<Vec<String>> {
    let mut queue = VecDeque::from([root]);
    let mut seen = HashSet::default();
    let mut names = Vec::new();
    while let Some(current) = queue.pop_front() {
        let classifier = current.kotlin_class_internal()?;
        if !seen.insert(classifier) {
            continue;
        }
        let declaration = source.classifier(classifier)?;
        if declaration
            .declared_callables
            .keys()
            .any(|name| !declaration.declared_callable_order.contains(name))
        {
            return None;
        }
        for name in declaration
            .declared_callable_order
            .iter()
            .filter(|name| declaration.declared_callables.contains_key(name))
            .cloned()
        {
            if !names.contains(&name) {
                names.push(name);
            }
        }
        queue.extend(
            crate::symbol_resolver::direct_supertypes(source, current)
                .into_iter()
                .filter(|supertype| {
                    supertype
                        .kotlin_class_internal()
                        .and_then(|classifier| source.classifier(classifier))
                        .is_some_and(|classifier| classifier.is_interface())
                }),
        );
    }
    Some(names)
}

fn interface_owners(source: &dyn SymbolSource, root: Ty) -> Option<HashSet<TypeName>> {
    let mut owners = HashSet::default();
    for (owner, _, _) in crate::symbol_resolver::applied_hierarchy(source, root) {
        if source.classifier(owner)?.is_interface() {
            owners.insert(owner);
        }
    }
    Some(owners)
}

fn is_delegated_function(function: &FunctionInfo, interface_owners: &HashSet<TypeName>) -> bool {
    crate::symbol_resolver::member_is_inheritable(function.visibility)
        && (function.kind == FnKind::Member
            || function.kind == FnKind::Extension
                && interface_owners.contains(&function.callable.owner))
}

fn effective_function<'a>(
    source: &dyn SymbolSource,
    index: &ResolvedModuleIndex,
    root: Ty,
    candidates: impl IntoIterator<Item = &'a FunctionInfo>,
) -> Option<&'a FunctionInfo> {
    let candidates = candidates
        .into_iter()
        .map(|candidate| {
            Some((
                candidate,
                applied_function_result(source, index, root, candidate)?,
            ))
        })
        .collect::<Option<Vec<_>>>()?;
    let nearest = candidates
        .iter()
        .map(|(candidate, _)| candidate.receiver_rank)
        .min()?;
    let nearest = candidates
        .into_iter()
        .filter(|(candidate, _)| candidate.receiver_rank == nearest)
        .collect::<Vec<_>>();
    // One slot may join a Kotlin declaration with a Java one whose result is flexible (`V` and
    // `V!`); those results are equivalent, so neither is more specific than the other.
    let equivalent = |left, right| super::override_plans::equivalent(source, left, right);
    let mut maximal = nearest
        .iter()
        .copied()
        .filter(|(_, result)| {
            !nearest.iter().copied().any(|(_, other_result)| {
                crate::symbol_resolver::resolution_subtype(source, other_result, *result)
                    && !equivalent(other_result, *result)
            })
        })
        .collect::<Vec<_>>();
    if maximal.is_empty() {
        return None;
    }
    let selected_index = maximal
        .iter()
        .position(|(candidate, _)| !candidate.callable.owner_is_interface)
        .unwrap_or(maximal.len() - 1);
    let (selected, selected_result) = maximal.swap_remove(selected_index);
    maximal
        .iter()
        .all(|(_, result)| equivalent(*result, selected_result))
        .then_some(selected)
}

fn effective_property<'a>(
    source: &dyn SymbolSource,
    declarations: &PropertyDeclarations<'_>,
    root: Ty,
    candidates: impl IntoIterator<Item = &'a PropertyInfo>,
) -> Option<(&'a PropertyInfo, Option<&'a PropertyInfo>)> {
    let candidates = candidates
        .into_iter()
        .map(|candidate| {
            Some((
                candidate,
                applied_property_signature(source, declarations, root, candidate)?.1,
            ))
        })
        .collect::<Option<Vec<_>>>()?;
    let nearest = candidates
        .iter()
        .map(|(candidate, _)| candidate.receiver_rank)
        .min()?;
    let nearest = candidates
        .into_iter()
        .filter(|(candidate, _)| candidate.receiver_rank == nearest)
        .collect::<Vec<_>>();
    let equivalent = |left, right| super::override_plans::equivalent(source, left, right);
    let mut maximal = nearest
        .iter()
        .copied()
        .filter(|(_, candidate_ty)| {
            !nearest.iter().copied().any(|(_, other_ty)| {
                crate::symbol_resolver::resolution_subtype(source, other_ty, *candidate_ty)
                    && !equivalent(other_ty, *candidate_ty)
            })
        })
        .collect::<Vec<_>>();
    if maximal.is_empty() {
        return None;
    }
    let getter_index = maximal
        .iter()
        .position(|(candidate, _)| !candidate.getter.owner_is_interface)
        .unwrap_or(maximal.len() - 1);
    let (getter, getter_ty) = maximal.swap_remove(getter_index);
    if !maximal.iter().all(|(_, ty)| equivalent(*ty, getter_ty)) {
        return None;
    }
    let mut setters = nearest
        .into_iter()
        .filter(|(candidate, ty)| {
            can_realize_interface_property_setter(candidate) && equivalent(*ty, getter_ty)
        })
        .map(|(candidate, _)| candidate);
    let setter = setters
        .clone()
        .find(|candidate| {
            candidate
                .setter
                .as_ref()
                .is_some_and(|setter| !setter.owner_is_interface)
        })
        .or_else(|| setters.next());
    Some((getter, setter))
}

fn resolved_types(types: impl IntoIterator<Item = Ty>) -> Option<Box<[ResolvedTy]>> {
    types
        .into_iter()
        .map(ResolvedTy::new)
        .collect::<Result<Vec<_>, _>>()
        .ok()
        .map(Vec::into_boxed_slice)
}

/// Find the applied occurrence of a declaration owner in the delegated interface hierarchy.
///
/// The module index stores the declaration's finalized signature in terms of its owner formals.
/// Member lookup has already selected an applied declaration from this same hierarchy, so closing
/// the delegation must instantiate that stable signature with the corresponding applied owner edge.
/// This is semantic hierarchy state, not a source-name or provisional-type fallback.
fn applied_owner_type(source: &dyn SymbolSource, root: Ty, owner: TypeName) -> Option<Ty> {
    let mut queue = VecDeque::from([root]);
    let mut seen = HashSet::default();
    while let Some(current) = queue.pop_front() {
        let current_owner = current.kotlin_class_internal()?;
        if current_owner == owner {
            return Some(current);
        }
        if !seen.insert(current_owner) {
            continue;
        }
        source.classifier(current_owner)?;
        queue.extend(crate::symbol_resolver::direct_supertypes(source, current));
    }
    None
}

fn stable_member_signature(
    source: &dyn SymbolSource,
    index: &ResolvedModuleIndex,
    root: Ty,
    owner: TypeName,
    declaration: crate::fir::DeclarationId,
) -> Option<(Vec<Ty>, Ty)> {
    let signature = index.signature(declaration)?;
    applied_signature(source, root, owner, &signature.parameters, signature.result)
}

/// A member's declared types as `root`'s application of its `owner` substitutes them.
fn applied_signature(
    source: &dyn SymbolSource,
    root: Ty,
    owner: TypeName,
    parameters: &[ResolvedTy],
    result: ResolvedTy,
) -> Option<(Vec<Ty>, Ty)> {
    let applied_owner = applied_owner_type(source, root, owner)?;
    let classifier = source.classifier(owner)?;
    let bindings = crate::symbol_resolver::classifier_bindings(&classifier, applied_owner);
    let parameters = parameters
        .iter()
        .map(|parameter| {
            crate::symbol_resolver::specialize_signature_input_type(
                source,
                parameter.get(),
                &bindings,
            )
        })
        .collect();
    let result =
        crate::symbol_resolver::specialize_signature_output_type(source, result.get(), &bindings);
    Some((parameters, result))
}

fn applied_function_result(
    source: &dyn SymbolSource,
    index: &ResolvedModuleIndex,
    root: Ty,
    function: &FunctionInfo,
) -> Option<Ty> {
    match function.stable_declaration {
        Some(declaration) => {
            stable_member_signature(source, index, root, function.callable.owner, declaration)
                .map(|(_, result)| result)
        }
        None => Some(function.ret.apply(function.callable.ret)),
    }
}

/// Where a property's declaration is read.
///
/// A classifier declared in the body being checked publishes its properties into the index only
/// after that body, so a delegation inside the body reads them from the checker's own checked
/// declarations.
pub(super) struct PropertyDeclarations<'a> {
    pub(super) index: &'a ResolvedModuleIndex,
    pub(super) body_local: Option<&'a BodyLocalProperties>,
}

/// A property as declared, before any receiver's type arguments apply.
struct DeclaredProperty {
    identity: crate::fir::PropertyId,
    context_parameters: Box<[ResolvedTy]>,
    extension_receiver: Option<ResolvedTy>,
    ty: ResolvedTy,
}

impl<'a> PropertyDeclarations<'a> {
    fn published(index: &'a ResolvedModuleIndex) -> Self {
        Self {
            index,
            body_local: None,
        }
    }

    /// `property`'s `declaration`.
    fn declared(
        &self,
        property: &PropertyInfo,
        declaration: crate::fir::DeclarationId,
    ) -> Option<DeclaredProperty> {
        if let Some(identity) = self.index.property_for_declaration(declaration) {
            let signature = self.index.signature(declaration)?;
            let header = self.index.property(identity)?;
            let context_parameters = signature
                .parameters
                .get(..header.context_parameter_count as usize)?;
            return Some(DeclaredProperty {
                identity,
                context_parameters: context_parameters.into(),
                extension_receiver: header.extension_receiver,
                ty: signature.result,
            });
        }
        let checked = self
            .body_local?
            .get(&(property.owner, property.name.clone()))
            .filter(|checked| checked.stable_declaration == Some(declaration))?;
        Some(DeclaredProperty {
            // The identity publication gives the declaration.
            identity: crate::fir::PropertyId::from_raw(declaration.raw()),
            context_parameters: resolved_types(checked.context_params.iter().copied())?,
            // The overlay holds no extension properties.
            extension_receiver: None,
            ty: ResolvedTy::new(checked.ty).ok()?,
        })
    }
}

fn applied_property_signature(
    source: &dyn SymbolSource,
    declarations: &PropertyDeclarations<'_>,
    root: Ty,
    property: &PropertyInfo,
) -> Option<(Vec<Ty>, Ty)> {
    match property.stable_declaration {
        Some(declaration) => {
            let declared = declarations.declared(property, declaration)?;
            applied_signature(
                source,
                root,
                property.owner,
                &declared.context_parameters,
                declared.ty,
            )
        }
        None => Some((
            property
                .getter
                .params
                .iter()
                .take(property.context_count)
                .copied()
                .collect(),
            property.ty,
        )),
    }
}

pub(super) fn applied_property_receiver(
    source: &dyn SymbolSource,
    index: &ResolvedModuleIndex,
    root: Ty,
    property: &PropertyInfo,
) -> Option<Ty> {
    if property.kind != PropKind::MemberExtension {
        return None;
    }
    match property.stable_declaration {
        Some(declaration) => {
            let property_id = index.property_for_declaration(declaration)?;
            let receiver = index.property(property_id)?.extension_receiver?.get();
            let applied_owner = applied_owner_type(source, root, property.owner)?;
            let classifier = source.classifier(property.owner)?;
            let bindings = crate::symbol_resolver::classifier_bindings(&classifier, applied_owner);
            Some(crate::symbol_resolver::specialize_signature_receiver_type(
                source, receiver, &bindings,
            ))
        }
        None => property.receiver,
    }
}

pub(super) fn function_call(
    source: &dyn SymbolSource,
    index: &ResolvedModuleIndex,
    receiver: Ty,
    function: &FunctionInfo,
) -> Option<ResolvedDelegatedCall> {
    let (parameters, result, target, declared_result) = if let Some(declaration) =
        function.stable_declaration
    {
        let callable = index.callable_for_declaration(declaration)?;
        let signature = index.signature(declaration)?;
        let (mut parameters, result) = stable_member_signature(
            source,
            index,
            receiver,
            function.callable.owner,
            declaration,
        )?;
        if let Some(extension_receiver) = callable.shape.extension_receiver {
            let applied_owner = applied_owner_type(source, receiver, function.callable.owner)?;
            let classifier = source.classifier(function.callable.owner)?;
            let bindings = crate::symbol_resolver::classifier_bindings(&classifier, applied_owner);
            let extension_receiver = crate::symbol_resolver::specialize_signature_receiver_type(
                source,
                extension_receiver.get(),
                &bindings,
            );
            parameters.insert(
                callable
                    .shape
                    .context_parameter_count
                    .min(parameters.len() as u32) as usize,
                extension_receiver,
            );
        }
        let mut declared_parameters = signature.parameters.to_vec();
        if let Some(extension_receiver) = callable.shape.extension_receiver {
            declared_parameters.insert(
                callable
                    .shape
                    .context_parameter_count
                    .min(declared_parameters.len() as u32) as usize,
                extension_receiver,
            );
        }
        let target = ResolvedDelegatedCallTarget::Module {
            target: ResolvedDelegatedModuleTarget::Function(callable.id),
            owner: function.callable.owner,
            name: function.callable.name.as_str().into(),
            parameters: declared_parameters.into_boxed_slice(),
            result: signature.result,
            interface: function.callable.owner_is_interface,
        };
        (parameters, result, target, None)
    } else {
        let parameters = applied_function_parameters(function);
        let result = function.ret.apply(function.callable.ret);
        let target = ResolvedDelegatedCallTarget::External(function.callable.external_identity?);
        let declared_result = function
            .callable
            .declared_ret
            .map(ResolvedTy::new)
            .transpose()
            .ok()?;
        (parameters, result, target, declared_result)
    };
    Some(ResolvedDelegatedCall {
        target,
        receiver: ResolvedTy::new(receiver).ok()?,
        parameters: resolved_types(parameters)?,
        result: ResolvedTy::new(result).ok()?,
        declared_result,
        suspend: function.flags.suspend,
        extension_receiver_parameter: (function.kind == FnKind::Extension)
            .then(|| u32::try_from(function.context_count).ok())
            .flatten(),
    })
}

/// How a provider's declaration is realized on its platform: the recorded target name, or its own
/// name where the two agree, with the erased signature.
fn platform_member(callable: &crate::libraries::LibraryCallable) -> PlatformMember {
    PlatformMember {
        name: callable
            .physical_name
            .as_deref()
            .unwrap_or(&callable.name)
            .into(),
        parameters: callable.physical_params.as_slice().into(),
        result: callable.physical_ret,
    }
}

/// The classifier a provider records as declaring a member; a package-level owner declares none.
fn classifier_owner(owner: Option<crate::types::SemanticCallableOwner>) -> Option<TypeName> {
    match owner? {
        crate::types::SemanticCallableOwner::Classifier(name) => Some(name),
        crate::types::SemanticCallableOwner::Package(_) => None,
    }
}

pub(super) fn delegated_function_declaration(
    source: &dyn SymbolSource,
    index: &ResolvedModuleIndex,
    root: Ty,
    function: &FunctionInfo,
) -> Option<ResolvedDelegatedFunctionDeclaration> {
    let (target, parameters, result, applied_parameters, applied_result, parameter_identities) =
        if let Some(declaration) = function.stable_declaration {
            let callable = index.callable_for_declaration(declaration)?;
            let signature = index.signature(declaration)?;
            let mut parameters = signature
                .parameters
                .iter()
                .map(|parameter| parameter.get())
                .collect::<Vec<_>>();
            if let Some(receiver) = callable.shape.extension_receiver {
                parameters.insert(
                    callable
                        .shape
                        .context_parameter_count
                        .min(parameters.len() as u32) as usize,
                    receiver.get(),
                );
            }
            // The module declaration's own typed identities: a context parameter is a context
            // value, never an ordinary parameter a provider's call shape spells by its name.
            let parameter_identities =
                index.callable_parameter_identities(callable.id, parameters.len())?;
            let (mut applied_parameters, applied_result) =
                stable_member_signature(source, index, root, function.callable.owner, declaration)?;
            if let Some(receiver) = callable.shape.extension_receiver {
                let applied_owner = applied_owner_type(source, root, function.callable.owner)?;
                let classifier = source.classifier(function.callable.owner)?;
                let bindings =
                    crate::symbol_resolver::classifier_bindings(&classifier, applied_owner);
                let receiver = crate::symbol_resolver::specialize_signature_receiver_type(
                    source,
                    receiver.get(),
                    &bindings,
                );
                applied_parameters.insert(
                    callable
                        .shape
                        .context_parameter_count
                        .min(applied_parameters.len() as u32) as usize,
                    receiver,
                );
            }
            (
                ResolvedFunctionOverrideTarget::Module(callable.id),
                parameters.into_boxed_slice(),
                signature.result.get(),
                applied_parameters,
                applied_result,
                parameter_identities,
            )
        } else {
            let identity = function.callable.external_identity?;
            // The member was found through the applied interface; the declaration it overrides is
            // spelled as its provider normalized it.
            let (parameters, result) =
                super::override_plans::dependency_declaration_signature(source, identity);
            let extension_position = (function.kind == FnKind::Extension
                && parameters.len() == function.call_sig.parameter_identities.len() + 1)
                .then_some(function.context_count);
            let parameter_identities = function.call_sig.physical_parameter_identities(
                parameters.len(),
                function.context_count,
                extension_position,
            )?;
            (
                ResolvedFunctionOverrideTarget::External(identity),
                parameters,
                result,
                applied_function_parameters(function),
                function.ret.apply(function.callable.ret),
                parameter_identities,
            )
        };
    Some(ResolvedDelegatedFunctionDeclaration {
        target,
        owner: function.callable.owner,
        semantic_role: function.callable.semantic_role,
        collection_barrier: function
            .callable
            .collection_barrier
            .filter(|barrier| !barrier.inherited),
        parameter_identities,
        context_count: function.context_count,
        parameters: resolved_types(parameters.iter().copied())?,
        result: ResolvedTy::new(result).ok()?,
        applied_parameters: resolved_types(applied_parameters)?,
        applied_result: ResolvedTy::new(applied_result).ok()?,
        interface: function.callable.owner_is_interface,
        has_kotlin_superclass_override: false,
        // A module declaration's status is published after this plan is resolved, so only a
        // provider's own record is carried; the forwarder's status is derived from the published
        // edges by `ResolvedModuleIndex::delegated_function_status`.
        return_value_status: match target {
            ResolvedFunctionOverrideTarget::Module(_) => None,
            ResolvedFunctionOverrideTarget::External(_) => function.flags.return_value_status,
        },
        operator: matches!(target, ResolvedFunctionOverrideTarget::External(_))
            && function.flags.operator,
        infix: matches!(target, ResolvedFunctionOverrideTarget::External(_))
            && function.flags.infix,
        declaration_owner: classifier_owner(function.callable.declaration_owner),
        platform: platform_member(&function.callable),
        // A compile-only annotation on a dependency declaration whose class is absent from the
        // consumer's symbol source is omitted from the forwarder, matching kotlinc. When the
        // annotation class is present, an unknown retention policy still leaves the plan
        // unresolved rather than dropping it silently.
        annotations: match target {
            ResolvedFunctionOverrideTarget::Module(_) => Box::new([]),
            ResolvedFunctionOverrideTarget::External(_) => function
                .callable
                .annotation_applications
                .iter()
                .filter_map(|application| {
                    let classifier = source.classifier(application.annotation)?;
                    Some(
                        super::annotation_applications::annotation_retention(None, &classifier)
                            .map(|retention| (application.clone(), retention)),
                    )
                })
                .collect::<Option<Vec<_>>>()?
                .into(),
        },
    })
}

pub(super) fn delegated_forwarder_parameter_identities(
    overridden: &[crate::fir::ResolvedParameterIdentity],
) -> Box<[crate::fir::ResolvedParameterIdentity]> {
    overridden
        .iter()
        .map(|identity| match identity {
            crate::fir::ResolvedParameterIdentity::Unnamed { ordinal } => {
                crate::fir::ResolvedParameterIdentity::InterfaceDelegationValue {
                    ordinal: *ordinal,
                }
            }
            identity => identity.clone(),
        })
        .collect()
}

/// The applied shape of one delegated accessor: its context parameters, the member-extension
/// receiver when there is one, then the value a setter takes.
#[derive(Clone, Copy)]
struct PropertyCallShape<'a> {
    setter: bool,
    context_parameters: &'a [Ty],
    extension_receiver: Option<Ty>,
    property_type: Ty,
}

fn property_call(
    declarations: &PropertyDeclarations<'_>,
    receiver: Ty,
    property: &PropertyInfo,
    shape: PropertyCallShape<'_>,
) -> Option<ResolvedDelegatedCall> {
    let PropertyCallShape {
        setter,
        context_parameters,
        extension_receiver,
        property_type,
    } = shape;
    let mut parameters = context_parameters.to_vec();
    parameters.extend(extension_receiver);
    if setter {
        parameters.push(property_type);
    }
    let result = if setter { Ty::Unit } else { property_type };
    let callable = if setter {
        property.setter.as_ref()?
    } else {
        &property.getter
    };
    let (target, declared_result) = if let Some(declaration) = property.stable_declaration {
        let declared = declarations.declared(property, declaration)?;
        let property_id = declared.identity;
        let mut declared_parameters = declared.context_parameters.into_vec();
        declared_parameters.extend(declared.extension_receiver);
        if setter {
            declared_parameters.push(declared.ty);
        }
        (
            ResolvedDelegatedCallTarget::Module {
                target: if setter {
                    ResolvedDelegatedModuleTarget::PropertySetter(property_id)
                } else {
                    ResolvedDelegatedModuleTarget::PropertyGetter(property_id)
                },
                owner: property.owner,
                name: if setter {
                    crate::names::property_setter_name(&property.name).into_boxed_str()
                } else {
                    crate::names::property_getter_name(&property.name).into_boxed_str()
                },
                parameters: declared_parameters.into_boxed_slice(),
                result: if setter {
                    ResolvedTy::new(Ty::Unit).ok()?
                } else {
                    declared.ty
                },
                interface: callable.owner_is_interface,
            },
            None,
        )
    } else {
        (
            ResolvedDelegatedCallTarget::External(callable.external_identity?),
            callable
                .declared_ret
                .map(ResolvedTy::new)
                .transpose()
                .ok()?,
        )
    };
    Some(ResolvedDelegatedCall {
        target,
        receiver: ResolvedTy::new(receiver).ok()?,
        parameters: resolved_types(parameters)?,
        result: ResolvedTy::new(result).ok()?,
        declared_result,
        suspend: false,
        extension_receiver_parameter: extension_receiver
            .and_then(|_| u32::try_from(context_parameters.len()).ok()),
    })
}

/// A delegated property obligation: an ordinary member, or a member extension on one applied
/// receiver type. Two member extensions of one name on different receivers are distinct accessors.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum PropertySlot {
    Member,
    MemberExtension(Ty),
}

fn property_slot(property: &PropertyInfo) -> Option<PropertySlot> {
    match property.kind {
        PropKind::Member => Some(PropertySlot::Member),
        PropKind::MemberExtension => property.receiver.map(PropertySlot::MemberExtension),
        PropKind::Extension | PropKind::TopLevel => None,
    }
}

/// The provider's recorded status of a delegated property's overridden declaration: `None` for a
/// Java declaration, and for a module declaration, whose inherited status is published later and
/// read through `ResolvedModuleIndex::delegated_property_return_value_status`.
fn property_return_value_status(
    target: crate::fir::ResolvedPropertyOverrideTarget,
    declaration: &PropertyInfo,
) -> Option<crate::types::ReturnValueStatus> {
    match target {
        crate::fir::ResolvedPropertyOverrideTarget::Module(_) => None,
        crate::fir::ResolvedPropertyOverrideTarget::External(_) => declaration.return_value_status,
    }
}

/// How a declaration relates to the slot it is retained for.
struct PropertySlotRole {
    setter_value: Option<crate::fir::ResolvedParameterIdentity>,
    interface: bool,
    depth: u32,
}

/// The one construction of a retained property declaration: the nearest declaration, every other
/// compatible interface declaration and an inherited class declaration all go through it.
fn delegated_property_declaration(
    declared: &super::override_plans::DeclaredProperty,
    property: &PropertyInfo,
    applied_ty: Ty,
    role: PropertySlotRole,
) -> Option<ResolvedDelegatedPropertyDeclaration> {
    Some(ResolvedDelegatedPropertyDeclaration {
        target: declared.target,
        external_property: property.getter.external_property_identity,
        owner: property.owner,
        ty: ResolvedTy::new(declared.ty).ok()?,
        applied_ty: ResolvedTy::new(applied_ty).ok()?,
        receiver: declared.receiver.map(ResolvedTy::new).transpose().ok()?,
        setter_value: role.setter_value,
        interface: role.interface,
        depth: role.depth,
        return_value_status: property_return_value_status(declared.target, property),
        getter_has_body: !property.getter.is_abstract,
        setter_has_body: property
            .setter
            .as_ref()
            .is_some_and(|setter| !setter.is_abstract),
        declaration_owner: classifier_owner(property.getter.declaration_owner),
        getter_platform: platform_member(&property.getter),
        setter_platform: property
            .setter
            .as_ref()
            .map(|setter| platform_member(setter)),
    })
}

fn delegated_property(
    source: &dyn SymbolSource,
    index: &ResolvedModuleIndex,
    delegating_classifier: Ty,
    interface: Ty,
    slot: PropertySlot,
    candidates: Vec<&PropertyInfo>,
    inherited_class_candidates: Vec<&PropertyInfo>,
) -> Option<ResolvedDelegatedProperty> {
    let declarations = PropertyDeclarations::published(index);
    let (getter, setter) =
        effective_property(source, &declarations, interface, candidates.iter().copied())?;
    let (context_parameters, property_type) =
        applied_property_signature(source, &declarations, interface, getter)?;
    if getter.context_param_names.len() != context_parameters.len()
        || getter.context_parameter_identities.len() != context_parameters.len()
    {
        return None;
    }
    let extension_receiver = match slot {
        PropertySlot::Member => None,
        PropertySlot::MemberExtension(receiver) => Some(receiver),
    };
    let declaration = setter.unwrap_or(getter);
    let declared = super::override_plans::property_declaration(index, declaration)?;
    let mut overridden = vec![delegated_property_declaration(
        &declared,
        declaration,
        property_type,
        PropertySlotRole {
            setter_value: setter.and_then(super::override_plans::setter_value),
            interface: declaration.getter.owner_is_interface,
            depth: 0,
        },
    )?];
    // The nearest declaration is not the only one the slot replaces: every interface declaration
    // of the same slot that the forwarder's type is compatible with is overridden too, as an
    // override view coalesces them (`List.size` and `Collection.size`).
    for candidate in candidates {
        let Some((_, applied_ty)) =
            applied_property_signature(source, &declarations, interface, candidate)
        else {
            continue;
        };
        let Some(declared) = super::override_plans::property_declaration(index, candidate) else {
            continue;
        };
        if overridden
            .iter()
            .any(|known| known.target == declared.target)
            || !crate::symbol_resolver::resolution_subtype(source, property_type, applied_ty)
        {
            continue;
        }
        overridden.push(delegated_property_declaration(
            &declared,
            candidate,
            applied_ty,
            PropertySlotRole {
                setter_value: super::override_plans::setter_value(candidate),
                interface: candidate.getter.owner_is_interface,
                depth: candidate.receiver_rank,
            },
        )?);
    }
    let inherited_class = inherited_class_candidates
        .into_iter()
        .filter_map(|candidate| {
            let (_, applied_ty) = applied_property_signature(
                source,
                &declarations,
                delegating_classifier,
                candidate,
            )?;
            let compatible = if candidate.setter.is_some() {
                applied_ty.canonical_semantic() == property_type.canonical_semantic()
            } else {
                crate::symbol_resolver::resolution_subtype(source, property_type, applied_ty)
            };
            compatible.then_some((candidate, applied_ty))
        })
        .min_by_key(|(candidate, _)| candidate.receiver_rank);
    if let Some((inherited, applied_ty)) = inherited_class {
        let declared = super::override_plans::property_declaration(index, inherited)?;
        if !overridden
            .iter()
            .any(|known| known.target == declared.target)
        {
            overridden.push(delegated_property_declaration(
                &declared,
                inherited,
                applied_ty,
                PropertySlotRole {
                    setter_value: super::override_plans::setter_value(inherited),
                    interface: false,
                    depth: inherited.receiver_rank,
                },
            )?);
        }
    }
    let accessor_call = |property: &PropertyInfo, setter: bool| {
        property_call(
            &declarations,
            interface,
            property,
            PropertyCallShape {
                setter,
                context_parameters: &context_parameters,
                extension_receiver,
                property_type,
            },
        )
    };
    Some(ResolvedDelegatedProperty {
        overridden: overridden.into_boxed_slice(),
        name: getter.name.clone().into_boxed_str(),
        type_parameters: match declared.target {
            crate::fir::ResolvedPropertyOverrideTarget::Module(_) => {
                module_type_parameters(index, declaration.stable_declaration?)?
            }
            crate::fir::ResolvedPropertyOverrideTarget::External(_) => {
                delegated_type_parameters(source, getter.getter.generic_sig.as_deref())?
            }
        },
        ty: ResolvedTy::new(property_type).ok()?,
        context_parameters: getter
            .context_param_names
            .iter()
            .zip(getter.context_parameter_identities.iter())
            .zip(&context_parameters)
            .map(|((name, identity), ty)| {
                let kind = match identity {
                    crate::fir::ResolvedParameterIdentity::ContextValue { .. } => {
                        crate::types::ContextParameterKind::Named
                    }
                    crate::fir::ResolvedParameterIdentity::AnonymousContextParameter { .. } => {
                        crate::types::ContextParameterKind::Anonymous
                    }
                    crate::fir::ResolvedParameterIdentity::LegacyContextReceiver { .. } => {
                        crate::types::ContextParameterKind::LegacyReceiver
                    }
                    _ => return None,
                };
                Some(ResolvedDelegatedContextParameter {
                    name: name.clone().into_boxed_str(),
                    kind,
                    ty: ResolvedTy::new(*ty).ok()?,
                })
            })
            .collect::<Option<Vec<_>>>()?
            .into_boxed_slice(),
        getter: accessor_call(getter, false)?,
        setter: match setter {
            Some(property) => Some(accessor_call(property, true)?),
            None => None,
        },
    })
}

/// A module declaration's own type parameters, from its published type-parameter identities.
fn module_type_parameters(
    index: &ResolvedModuleIndex,
    declaration: crate::fir::DeclarationId,
) -> Option<Box<[ResolvedDelegatedTypeParameter]>> {
    (0..)
        .map_while(|ordinal| index.type_parameter(declaration, ordinal))
        .map(|parameter| {
            Some(ResolvedDelegatedTypeParameter {
                name: index.type_parameter_name(parameter)?.into(),
                semantic_name: index.type_parameter_semantic_name(parameter)?.into(),
                bounds: index.type_parameter_header(parameter)?.bounds.clone(),
            })
        })
        .collect()
}

/// A delegated declaration's own type parameters, as its forwarder redeclares them.
pub(super) fn delegated_type_parameters(
    source: &dyn SymbolSource,
    signature: Option<&crate::libraries::GenericSig>,
) -> Option<Box<[ResolvedDelegatedTypeParameter]>> {
    let Some(signature) = signature else {
        return Some(Box::default());
    };
    if signature.formals.len() != signature.formal_bounds.len() {
        return None;
    }
    signature
        .formals
        .iter()
        .zip(&signature.formal_bounds)
        .map(|(semantic_name, bounds)| {
            Some(ResolvedDelegatedTypeParameter {
                name: crate::types::type_parameter_source_name(semantic_name).into(),
                semantic_name: semantic_name.as_str().into(),
                bounds: bounds
                    .iter()
                    .map(|&bound| {
                        Some(ResolvedTypeParameterBound {
                            ty: ResolvedTy::new(bound).ok()?,
                            is_interface: ResolvedTypeParameterBound::is_interface_type(
                                bound,
                                |owner| {
                                    source
                                        .classifier(owner)
                                        .is_some_and(|shape| shape.is_interface())
                                },
                            ),
                        })
                    })
                    .collect::<Option<Vec<_>>>()?
                    .into_boxed_slice(),
            })
        })
        .collect::<Option<Vec<_>>>()
        .map(Vec::into_boxed_slice)
}

/// A delegated member plan: publishable forwarders, plus declarations whose declarations mention an
/// error type. Those declarations are still implemented by the delegation, but no forwarder is
/// published because [`ResolvedTy`] rejects an error type.
struct DelegationMemberPlan {
    members: Box<[ResolvedDelegatedMember]>,
    error_signature_declarations: Box<[crate::fir::DeclarationId]>,
}

fn function_signature_mentions_error(function: &FunctionInfo) -> bool {
    function.ret.apply(function.callable.ret).mentions_error()
        || function
            .semantic_params()
            .iter()
            .copied()
            .any(Ty::mentions_error)
        || function.semantic_receiver().is_some_and(Ty::mentions_error)
        || function.generic_sig.as_ref().is_some_and(|signature| {
            signature.ret.mentions_error()
                || signature
                    .formal_bounds
                    .iter()
                    .flatten()
                    .copied()
                    .any(Ty::mentions_error)
        })
}

fn property_signature_mentions_error(property: &PropertyInfo) -> bool {
    property.ty.mentions_error()
        || property.receiver.is_some_and(Ty::mentions_error)
        || property
            .getter
            .params
            .iter()
            .copied()
            .any(Ty::mentions_error)
        || property
            .getter
            .generic_sig
            .as_ref()
            .is_some_and(|signature| {
                signature.ret.mentions_error()
                    || signature.params.iter().copied().any(Ty::mentions_error)
                    || signature
                        .formal_bounds
                        .iter()
                        .flatten()
                        .copied()
                        .any(Ty::mentions_error)
            })
}

/// Record declarations in an override slot that cannot publish a forwarder because every signature
/// mentions an error type. Returns whether the slot is accounted for, so the caller does not fail
/// the whole delegation. A slot that mentions an error but has no stable declaration still fails
/// closed: there is no identity an abstract-obligation check can treat as implemented.
fn retain_unpublishable_functions(
    candidates: &[&FunctionInfo],
    retained: &mut Vec<crate::fir::DeclarationId>,
) -> bool {
    if !candidates
        .iter()
        .all(|candidate| function_signature_mentions_error(candidate))
    {
        return false;
    }
    let mut accounted = false;
    for candidate in candidates {
        if candidate.flags.inherited_by_delegation {
            accounted = true;
            continue;
        }
        let Some(declaration) = candidate.stable_declaration else {
            continue;
        };
        if !retained.contains(&declaration) {
            retained.push(declaration);
        }
        accounted = true;
    }
    accounted
}

fn retain_unpublishable_properties(
    candidates: &[&PropertyInfo],
    retained: &mut Vec<crate::fir::DeclarationId>,
) -> bool {
    if !candidates
        .iter()
        .all(|candidate| property_signature_mentions_error(candidate))
    {
        return false;
    }
    let mut accounted = false;
    for property in candidates {
        let Some(declaration) = property.stable_declaration else {
            continue;
        };
        if !retained.contains(&declaration) {
            retained.push(declaration);
        }
        accounted = true;
    }
    accounted
}

fn delegation_members(
    source: &dyn SymbolSource,
    index: &ResolvedModuleIndex,
    delegating_classifier: TypeName,
    interface: Ty,
) -> Option<DelegationMemberPlan> {
    let interface_owners = interface_owners(source, interface)?;
    // The class applied to its own type parameters: its supertypes' declarations are read against
    // them, so `class L<T> : MutableList<T> by list` is overridden at `Collection<T>.iterator`
    // and not at a `Collection<Any>` that its `MutableIterator<T>` result is no subtype of.
    let own = source
        .classifier(delegating_classifier)?
        .declared_self_type(delegating_classifier);
    let mut members = Vec::new();
    let mut error_signature_declarations = Vec::new();
    for name in hierarchy_names(source, interface)? {
        let delegated =
            crate::symbol_resolver::member_declarations_in_hierarchy(source, interface, &name);
        let own_callables =
            crate::symbol_resolver::member_declarations_in_hierarchy(source, own, &name);
        let own_functions = own_callables
            .functions()
            .iter()
            .filter(|function| {
                function.receiver_rank == 0
                    && crate::symbol_resolver::member_is_inheritable(function.visibility)
                    && (function.kind == FnKind::Member
                        || function.kind == FnKind::Extension
                            && function.callable.owner == delegating_classifier)
            })
            .collect::<Vec<_>>();
        let own_property_slots = own_callables
            .properties()
            .iter()
            .filter(|property| {
                property.receiver_rank == 0
                    && crate::symbol_resolver::member_is_inheritable(property.visibility)
            })
            .filter_map(property_slot)
            .collect::<Vec<_>>();

        // One override slot per group, under the same shared rule that decides overrides
        // everywhere else; the first declaration seen represents its slot.
        let mut slots: Vec<Vec<&FunctionInfo>> = Vec::new();
        for function in delegated
            .functions()
            .iter()
            .filter(|function| is_delegated_function(function, &interface_owners))
        {
            if let Some(candidates) = slots.iter_mut().find(|candidates| {
                crate::symbol_resolver::function_override_input_slots_match(
                    source,
                    candidates[0],
                    function,
                )
            }) {
                candidates.push(function);
            } else {
                slots.push(vec![function]);
            }
        }
        for candidates in slots {
            let representative = candidates[0];
            // The class's own declaration overrides the delegated one under the shared override
            // rule, which reads a Java `accept(p0: T!)` as overridden by `accept(t: T)`.
            if candidates.iter().any(|candidate| {
                own_functions.iter().any(|own| {
                    crate::symbol_resolver::function_override_input_slots_match(
                        source, candidate, own,
                    )
                })
            }) {
                continue;
            }
            // An unresolved member type is already diagnosed on the declaration. The delegation
            // still implements it; failing the whole plan here is what makes a concrete subclass
            // look like it missed the member.
            if retain_unpublishable_functions(&candidates, &mut error_signature_declarations) {
                continue;
            }
            let function = effective_function(source, index, interface, candidates)?;
            if function.flags.inherited_by_delegation {
                continue;
            }
            let mut call = function_call(source, index, interface, function)?;
            let primary = delegated_function_declaration(source, index, interface, function)?;
            let parameter_identities =
                delegated_forwarder_parameter_identities(&primary.parameter_identities);
            let type_parameters = delegated_type_parameters(source, function.generic_sig.as_ref())?;
            let mut overridden = vec![primary];
            // An override view coalesces slots. Retain every exact direct declaration,
            // including superclass declarations whose existing slots this body replaces.
            for (owner, applied, _) in crate::symbol_resolver::applied_hierarchy(source, own) {
                source.classifier(owner)?;
                if owner == own.kotlin_class_internal()? {
                    continue;
                }
                for obligation in
                    super::override_plans::overridable_declared_functions(source, applied, &name)
                        .iter()
                        .filter(|obligation| {
                            crate::symbol_resolver::function_override_input_slots_match(
                                source,
                                obligation,
                                representative,
                            ) && applied_function_result(source, index, own, obligation)
                                .is_some_and(|result| {
                                    crate::symbol_resolver::resolution_subtype(
                                        source,
                                        call.result.get(),
                                        result,
                                    )
                                })
                        })
                {
                    let obligation =
                        delegated_function_declaration(source, index, own, obligation)?;
                    if !overridden
                        .iter()
                        .any(|known| known.target == obligation.target)
                    {
                        overridden.push(obligation);
                    }
                }
            }
            let covering = super::override_plans::has_kotlin_superclass_override(
                source,
                overridden.iter().map(|edge| (edge.owner, edge.interface)),
            );
            for (edge, covered) in overridden.iter_mut().zip(covering) {
                edge.has_kotlin_superclass_override = covered;
            }
            // The declarations a forwarder overrides agree on each parameter up to flexibility. A
            // Java `T!` that a Kotlin declaration fixes not-null is enhanced to that rigid `T`, as
            // kotlinc's signature enhancement does, so the forwarder checks it for null.
            let mut parameter_enhancements =
                vec![crate::libraries::TypeEnhancement::NONE; call.parameters.len()];
            for declaration in &overridden {
                for (index, ((parameter, enhancement), declared)) in call
                    .parameters
                    .iter_mut()
                    .zip(&mut parameter_enhancements)
                    .zip(declaration.applied_parameters.iter())
                    .enumerate()
                {
                    // A parameter the receiver's member family already enhanced was a flexible
                    // Java one that an overridden declaration fixed not-null: it is read as that
                    // flexible parameter again, so the forwarder marks it as kotlinc does.
                    let java = if function
                        .call_sig
                        .enhanced_params
                        .get(index)
                        .copied()
                        .unwrap_or(false)
                    {
                        Ty::platform_nullable(parameter.get())
                    } else {
                        parameter.get()
                    };
                    let (enhanced, marks) =
                        krusty_core::enhanced_nullability::enhance_from_overridden(
                            java,
                            declared.get(),
                        );
                    if marks.is_none() {
                        continue;
                    }
                    *parameter = ResolvedTy::new(enhanced).ok()?;
                    *enhancement = enhancement.union(&marks);
                }
            }
            members.push(ResolvedDelegatedMember::Function(
                ResolvedDelegatedFunction {
                    name: function.callable.name.as_str().into(),
                    parameter_identities,
                    type_parameters,
                    overridden: overridden.into_boxed_slice(),
                    parameter_enhancements: parameter_enhancements.into_boxed_slice(),
                    call,
                    hidden: representative.flags.deprecated_hidden,
                },
            ));
        }

        let mut property_slots: Vec<(PropertySlot, Vec<&PropertyInfo>)> = Vec::new();
        for property in delegated
            .properties()
            .iter()
            // Java accessor-derived properties are an additional source facet of the same JVM
            // method, not another interface declaration. The function slot already forwards that
            // exact external identity (`CharSequence.isEmpty`/`length`); emitting a Kotlin property
            // accessor as well would duplicate or rename the physical method.
            .filter(|property| {
                !property.accessor_derived()
                    && crate::symbol_resolver::member_is_inheritable(property.visibility)
            })
        {
            let Some(slot) = property_slot(property) else {
                continue;
            };
            if let Some((_, candidates)) = property_slots
                .iter_mut()
                .find(|(candidate, _)| *candidate == slot)
            {
                candidates.push(property);
            } else {
                property_slots.push((slot, vec![property]));
            }
        }
        for (slot, property_candidates) in property_slots {
            if own_property_slots.contains(&slot) {
                continue;
            }
            if retain_unpublishable_properties(
                &property_candidates,
                &mut error_signature_declarations,
            ) {
                continue;
            }
            let inherited_class_candidates = own_callables
                .properties()
                .iter()
                .filter(|property| property.receiver_rank != 0)
                .filter(|property| property_slot(property) == Some(slot))
                .filter(|property| can_realize_interface_property(property))
                .filter(|property| {
                    source
                        .classifier(property.owner)
                        .is_some_and(|classifier| !classifier.is_interface())
                })
                .collect();
            members.push(ResolvedDelegatedMember::Property(delegated_property(
                source,
                index,
                own,
                interface,
                slot,
                property_candidates,
                inherited_class_candidates,
            )?));
        }
    }
    Some(DelegationMemberPlan {
        members: members.into_boxed_slice(),
        error_signature_declarations: error_signature_declarations.into_boxed_slice(),
    })
}

/// Checked resolution input for one `Interface by delegate` edge on a classifier.
#[derive(Clone, Copy, Debug)]
pub(super) struct InterfaceDelegationInput {
    pub interface: Ty,
    pub source: ResolvedInterfaceDelegateSource,
    pub delegate_line: Option<u32>,
}

impl InterfaceDelegationInput {
    pub(super) fn from_header(
        interface: Ty,
        delegation: crate::fir::HeaderInterfaceDelegation,
    ) -> Self {
        let source = match delegation.source {
            crate::fir::HeaderInterfaceDelegateSource::ConstructorParameter(parameter) => {
                ResolvedInterfaceDelegateSource::ConstructorParameter(parameter)
            }
            crate::fir::HeaderInterfaceDelegateSource::ConstructorProperty(parameter) => {
                ResolvedInterfaceDelegateSource::ConstructorProperty(parameter)
            }
            crate::fir::HeaderInterfaceDelegateSource::ConstructorBodyInitializer => {
                ResolvedInterfaceDelegateSource::ConstructorBodyInitializer
            }
        };
        Self {
            interface,
            source,
            delegate_line: delegation.line,
        }
    }
}

/// Close the forwarding surface of one classifier once its callable identities are published: its
/// interface delegations, then the superclass members it inherits as interface implementations.
pub(super) fn publish_forwarding_surface(
    table: &SymbolTable,
    index: &mut ResolvedModuleIndex,
    (declaration, source_file, classifier): (crate::fir::DeclarationId, u32, TypeName),
    delegations: Vec<InterfaceDelegationInput>,
) -> Result<(), &'static str> {
    let delegations = delegations
        .into_iter()
        .map(|delegation| {
            resolve_interface_delegation(table, index, source_file, classifier, delegation)
        })
        .collect::<Option<Vec<_>>>()
        .ok_or("interface-delegation closure did not resolve")?;
    index.publish_interface_delegations(declaration, delegations);
    let inherited = inherited_superclass_members::resolve_inherited_superclass_members(
        table,
        index,
        source_file,
        classifier,
    )
    .ok_or("inherited superclass members did not resolve")?;
    index.publish_inherited_superclass_members(declaration, inherited);
    Ok(())
}

/// The checked interface can name an actual classifier through its expect declaration. Its
/// platform-only members are visible to generated forwarders on the leaf, not to source lookups.
fn actual_interface_surface_source(
    symbols: &dyn SymbolSource,
    fragments: &crate::source::SourceFragments,
    source_file: u32,
    interface: Ty,
) -> Option<u32> {
    let leaf = fragments.compiled_leaf_source()?;
    let source = Some(source_file);
    if fragments.sees(source, Some(leaf), None) {
        return None;
    }
    let uses_actual_surface = crate::symbol_resolver::applied_hierarchy(symbols, interface)
        .into_iter()
        .filter_map(|(classifier, _, _)| symbols.classifier(classifier))
        .any(|classifier| {
            let declared = classifier.source_file;
            fragments.sees(source, declared, classifier.stable_declaration)
                && !fragments.sees(source, declared, None)
        });
    uses_actual_surface.then_some(leaf)
}

pub(super) fn resolve_interface_delegation(
    table: &SymbolTable,
    index: &ResolvedModuleIndex,
    source_file: u32,
    delegating_classifier: TypeName,
    delegation: InterfaceDelegationInput,
) -> Option<ResolvedInterfaceDelegation> {
    resolve_delegation(
        index,
        &table.source_fragments,
        table.libraries.as_ref(),
        source_file,
        delegating_classifier,
        delegation,
        |file| crate::module_symbols::ModuleSymbols::for_file(table, file),
    )
}

pub(super) fn resolve_streamed_interface_delegation(
    platform: &dyn crate::libraries::SemanticPlatform,
    index: &ResolvedModuleIndex,
    source_file: u32,
    delegating_classifier: TypeName,
    delegation: InterfaceDelegationInput,
) -> Option<ResolvedInterfaceDelegation> {
    resolve_delegation(
        index,
        index.source_fragments(),
        platform,
        source_file,
        delegating_classifier,
        delegation,
        |file| crate::fir::StreamedModuleSymbols::for_file(index, file),
    )
}

fn resolve_delegation<Module: SymbolSource>(
    index: &ResolvedModuleIndex,
    fragments: &crate::source::SourceFragments,
    platform: &dyn crate::libraries::SemanticPlatform,
    source_file: u32,
    delegating_classifier: TypeName,
    delegation: InterfaceDelegationInput,
    module_for_file: impl Fn(u32) -> Module,
) -> Option<ResolvedInterfaceDelegation> {
    let source_module = module_for_file(source_file);
    let source_symbols = CompositeSource::new(vec![&source_module, platform]);
    let actual_surface_source = actual_interface_surface_source(
        &source_symbols,
        fragments,
        source_file,
        delegation.interface,
    );
    let actual_module = actual_surface_source.map(module_for_file);
    let actual_symbols = actual_module
        .as_ref()
        .map(|module| CompositeSource::new(vec![module, platform]));
    let plan = delegation_members(
        actual_symbols.as_ref().unwrap_or(&source_symbols),
        index,
        delegating_classifier,
        delegation.interface,
    )?;
    Some(ResolvedInterfaceDelegation {
        interface: ResolvedTy::new(delegation.interface).ok()?,
        source: delegation.source,
        delegate_line: delegation.delegate_line,
        actual_surface_source,
        members: plan.members,
        error_signature_declarations: plan.error_signature_declarations,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generated_forwarder_owns_unnamed_parameter_provenance() {
        let identities = delegated_forwarder_parameter_identities(&[
            crate::fir::ResolvedParameterIdentity::Unnamed { ordinal: 0 },
            crate::fir::ResolvedParameterIdentity::Source("named".into()),
        ]);
        assert_eq!(
            identities.as_ref(),
            [
                crate::fir::ResolvedParameterIdentity::InterfaceDelegationValue { ordinal: 0 },
                crate::fir::ResolvedParameterIdentity::Source("named".into()),
            ]
        );
    }
}
