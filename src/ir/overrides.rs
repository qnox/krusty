//! Exact override edges selected by the frontend, as common IR carries them to the backends.
//!
//! Each edge joins an implementation to the declaration it overrides by stable identity, with the
//! declaration-side and implementation-side types a target erases for its bridges. A backend
//! consumes these edges; it never re-derives an override by matching names.

use super::{FunId, IrFile, Ty, TypeName};
use crate::types::stored_value_ty;

/// The property that implements an override, in the phase that owns its declaration.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum IrPropertyImplementation {
    Checked(crate::fir::ResolvedPropertyOverrideTarget),
    Lexical { owner: TypeName, property: u32 },
}

impl IrPropertyImplementation {
    pub fn checked(self) -> Option<crate::fir::ResolvedPropertyOverrideTarget> {
        match self {
            Self::Checked(target) => Some(target),
            Self::Lexical { .. } => None,
        }
    }
}

impl From<crate::fir::ResolvedPropertyOverrideTarget> for IrPropertyImplementation {
    fn from(target: crate::fir::ResolvedPropertyOverrideTarget) -> Self {
        Self::Checked(target)
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct IrPropertyOverride {
    pub implementation: IrPropertyImplementation,
    /// Common-IR accessors of a compiler-generated implementation (see `IrFunctionOverride`).
    pub implementation_getter: Option<FunId>,
    pub implementation_setter: Option<FunId>,
    /// As on [`IrFunctionOverride::implementation_forwarder`].
    pub implementation_forwarder: Option<crate::fir::ResolvedDelegatedMemberId>,
    pub implementation_owner: TypeName,
    pub overridden: crate::fir::ResolvedPropertyOverrideTarget,
    pub overridden_owner: TypeName,
    pub overridden_is_interface: bool,
    pub name: String,
    /// The property's types as its accessors carry them: a property typed `Unit` answers the
    /// singleton, so these name its class and never the absence of a result.
    pub declared_type: Ty,
    pub applied_type: Ty,
    pub implementation_type: Ty,
    /// Member-extension receivers, as on `ResolvedPropertyOverride`.
    pub declared_receiver: Option<Ty>,
    pub implementation_receiver: Option<Ty>,
    /// Context parameters on each side, as on `ResolvedPropertyOverride`.
    pub declared_contexts: Vec<Ty>,
    pub implementation_contexts: Vec<Ty>,
    /// How the overridden property spells its context parameters, as on `ResolvedPropertyOverride`.
    pub declared_context_identities: Vec<crate::fir::ResolvedParameterIdentity>,
    /// As on `ResolvedPropertyOverride`: `None` when the overridden property is a `val`.
    pub overridden_setter_value: Option<crate::fir::ResolvedParameterIdentity>,
    pub implementation_mutable: bool,
    pub has_kotlin_superclass_override: bool,
    pub depth: u32,
}

impl IrPropertyOverride {
    /// Lower a checked Pass-1 property override edge into common-IR form.
    pub fn from_resolved(edge: &crate::fir::ResolvedPropertyOverride) -> Self {
        Self {
            implementation: edge.implementation.into(),
            implementation_getter: None,
            implementation_setter: None,
            implementation_forwarder: None,
            implementation_owner: edge.implementation_owner,
            overridden: edge.overridden,
            overridden_owner: edge.overridden_owner,
            overridden_is_interface: edge.overridden_is_interface,
            name: edge.name.to_string(),
            declared_type: stored_value_ty(edge.declared_type.get()),
            applied_type: stored_value_ty(edge.applied_type.get()),
            implementation_type: stored_value_ty(edge.implementation_type.get()),
            declared_receiver: edge.declared_receiver.map(crate::fir::ResolvedTy::get),
            implementation_receiver: edge
                .implementation_receiver
                .map(crate::fir::ResolvedTy::get),
            declared_contexts: edge.declared_contexts.iter().map(|ty| ty.get()).collect(),
            implementation_contexts: edge
                .implementation_contexts
                .iter()
                .map(|ty| ty.get())
                .collect(),
            declared_context_identities: edge.declared_context_identities.clone(),
            overridden_setter_value: edge.overridden_setter_value.clone(),
            implementation_mutable: edge.implementation_mutable,
            has_kotlin_superclass_override: edge.has_kotlin_superclass_override,
            depth: edge.depth,
        }
    }

    /// Build the common-IR override edges for a delegated interface property forwarder.
    pub fn from_delegated_property(
        implementation_owner: TypeName,
        property: &crate::fir::ResolvedDelegatedProperty,
        implementation_getter: Option<FunId>,
        implementation_setter: Option<FunId>,
    ) -> Vec<Self> {
        Self::from_forwarder(
            implementation_owner,
            property,
            &property.overridden,
            (implementation_getter, implementation_setter),
            None,
        )
    }

    /// The edges of a class that inherits `property`'s forwarder from `implementation_owner` as
    /// the implementation of `overridden`.
    pub fn from_inherited_property(
        inherited: &crate::fir::ResolvedInheritedForwarder,
        property: &crate::fir::ResolvedDelegatedProperty,
        overridden: &[crate::fir::ResolvedDelegatedPropertyDeclaration],
        accessors: (Option<FunId>, Option<FunId>),
    ) -> Vec<Self> {
        Self::from_forwarder(
            inherited.owner,
            property,
            overridden,
            accessors,
            Some(inherited.forwarder),
        )
    }

    fn from_forwarder(
        implementation_owner: TypeName,
        property: &crate::fir::ResolvedDelegatedProperty,
        overridden: &[crate::fir::ResolvedDelegatedPropertyDeclaration],
        (implementation_getter, implementation_setter): (Option<FunId>, Option<FunId>),
        implementation_forwarder: Option<crate::fir::ResolvedDelegatedMemberId>,
    ) -> Vec<Self> {
        let Some(first) = property.overridden.first() else {
            return Vec::new();
        };
        let implementation = first.target;
        let ty = stored_value_ty(property.ty.get());
        let extension_receiver = property
            .getter
            .extension_receiver_parameter
            .and_then(|position| property.getter.parameters.get(position as usize))
            .map(|receiver| receiver.get());
        let name = property.name.to_string();
        let implementation_mutable = property.setter.is_some();
        overridden
            .iter()
            .map(|overridden| Self {
                // As for a delegated function, the forwarders realize this exact interface
                // declaration; `implementation_getter` names their generated body. One generated
                // property can also replace a concrete superclass declaration.
                implementation: implementation.into(),
                implementation_getter,
                implementation_setter,
                implementation_forwarder,
                implementation_owner,
                overridden: overridden.target,
                overridden_owner: overridden.owner,
                overridden_is_interface: overridden.interface,
                name: name.clone(),
                declared_type: stored_value_ty(overridden.ty.get()),
                applied_type: stored_value_ty(overridden.applied_ty.get()),
                implementation_type: ty,
                declared_receiver: overridden.receiver.map(crate::fir::ResolvedTy::get),
                implementation_receiver: extension_receiver,
                declared_contexts: Vec::new(),
                implementation_contexts: Vec::new(),
                declared_context_identities: Vec::new(),
                overridden_setter_value: overridden.setter_value.clone(),
                implementation_mutable,
                has_kotlin_superclass_override: false,
                depth: overridden.depth,
            })
            .collect()
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct IrFunctionOverride {
    pub implementation: crate::fir::ResolvedFunctionOverrideTarget,
    /// Exact common-IR implementation for a compiler-generated declaration such as an interface
    /// delegation forwarder. Source overrides use their stable callable identity and leave this
    /// empty; backends consume either edge without matching a method by name.
    pub implementation_function: Option<FunId>,
    /// The interface-delegation forwarder of a superclass that implements the overridden member,
    /// where the class owning this edge inherits it. `implementation_function` names it too when
    /// the superclass stands in this file.
    pub implementation_forwarder: Option<crate::fir::ResolvedDelegatedMemberId>,
    pub implementation_owner: TypeName,
    pub overridden: crate::fir::ResolvedFunctionOverrideTarget,
    pub overridden_owner: TypeName,
    pub overridden_semantic_role: Option<crate::types::SemanticCallRole>,
    pub collection_barrier: Option<crate::libraries::CollectionBarrier>,
    pub overridden_is_interface: bool,
    pub name: String,
    /// The overridden declaration's own parameters and result, before the implementing class's
    /// type arguments are applied, as the frontend recorded them or an exact compiled KLIB entry
    /// serializes them. A backend erases this shape for the supertype side of a bridge.
    pub declared_parameters: Vec<Ty>,
    pub declared_result: Ty,
    pub applied_parameters: Vec<Ty>,
    pub applied_result: Ty,
    pub implementation_parameters: Vec<Ty>,
    pub implementation_parameter_identities: Vec<crate::fir::ResolvedParameterIdentity>,
    /// Parameter identities of the overridden declaration, parallel to `declared_parameters`.
    pub overridden_parameter_identities: Vec<crate::fir::ResolvedParameterIdentity>,
    pub implementation_result: Ty,
    pub suspend: bool,
    pub has_kotlin_superclass_override: bool,
    pub depth: u32,
}

impl IrFunctionOverride {
    /// Lower a checked Pass-1 function override edge into common-IR form.
    pub fn from_resolved(edge: &crate::fir::ResolvedFunctionOverride) -> Self {
        Self {
            implementation: edge.implementation,
            implementation_function: None,
            implementation_forwarder: None,
            implementation_owner: edge.implementation_owner,
            overridden: edge.overridden,
            overridden_owner: edge.overridden_owner,
            overridden_semantic_role: edge.overridden_semantic_role,
            collection_barrier: edge.collection_barrier,
            overridden_is_interface: edge.overridden_is_interface,
            name: edge.name.to_string(),
            declared_parameters: edge.declared_parameters.iter().map(|ty| ty.get()).collect(),
            declared_result: edge.declared_result.get(),
            applied_parameters: edge.applied_parameters.iter().map(|ty| ty.get()).collect(),
            applied_result: edge.applied_result.get(),
            implementation_parameters: edge
                .implementation_parameters
                .iter()
                .map(|ty| ty.get())
                .collect(),
            implementation_parameter_identities: edge.implementation_parameter_identities.to_vec(),
            overridden_parameter_identities: edge.overridden_parameter_identities.to_vec(),
            implementation_result: edge.implementation_result.get(),
            suspend: edge.suspend,
            has_kotlin_superclass_override: edge.has_kotlin_superclass_override,
            depth: edge.depth,
        }
    }

    /// Build the common-IR override edges for a delegated interface function forwarder.
    pub fn from_delegated_function(
        implementation_owner: TypeName,
        member: &crate::fir::ResolvedDelegatedFunction,
        implementation_function: Option<FunId>,
    ) -> Vec<Self> {
        Self::from_forwarder(
            implementation_owner,
            member,
            &member.overridden,
            implementation_function,
            None,
        )
    }

    /// The edges of a class that inherits `member`'s forwarder from a superclass as the
    /// implementation of `overridden`.
    pub fn from_inherited_function(
        inherited: &crate::fir::ResolvedInheritedForwarder,
        member: &crate::fir::ResolvedDelegatedFunction,
        overridden: &[crate::fir::ResolvedDelegatedFunctionDeclaration],
        implementation_function: Option<FunId>,
    ) -> Vec<Self> {
        Self::from_forwarder(
            inherited.owner,
            member,
            overridden,
            implementation_function,
            Some(inherited.forwarder),
        )
    }

    fn from_forwarder(
        implementation_owner: TypeName,
        member: &crate::fir::ResolvedDelegatedFunction,
        overridden: &[crate::fir::ResolvedDelegatedFunctionDeclaration],
        implementation_function: Option<FunId>,
        implementation_forwarder: Option<crate::fir::ResolvedDelegatedMemberId>,
    ) -> Vec<Self> {
        let Some(first) = member.overridden.first() else {
            return Vec::new();
        };
        let implementation = first.target;
        let name = member.name.to_string();
        let implementation_parameters: Vec<Ty> = member
            .call
            .parameters
            .iter()
            .map(|parameter| parameter.get())
            .collect();
        let implementation_result = member.call.result.get();
        let implementation_parameter_identities = member.parameter_identities.to_vec();
        let suspend = member.call.suspend;
        overridden
            .iter()
            .map(|overridden| Self {
                // The forwarder semantically realizes this exact interface declaration;
                // `implementation_function` names its generated common-IR body.
                implementation,
                implementation_function,
                implementation_forwarder,
                implementation_owner,
                overridden: overridden.target,
                overridden_owner: overridden.owner,
                overridden_semantic_role: overridden.semantic_role,
                collection_barrier: overridden.collection_barrier,
                overridden_is_interface: overridden.interface,
                name: name.clone(),
                declared_parameters: overridden
                    .parameters
                    .iter()
                    .map(|parameter| parameter.get())
                    .collect(),
                declared_result: overridden.result.get(),
                applied_parameters: overridden
                    .applied_parameters
                    .iter()
                    .map(|parameter| parameter.get())
                    .collect(),
                applied_result: overridden.applied_result.get(),
                implementation_parameters: implementation_parameters.clone(),
                implementation_parameter_identities: implementation_parameter_identities.clone(),
                overridden_parameter_identities: overridden.parameter_identities.to_vec(),
                implementation_result,
                suspend,
                has_kotlin_superclass_override: overridden.has_kotlin_superclass_override,
                depth: 0,
            })
            .collect()
    }
}

impl IrFile {
    /// Whether `function` is the common-IR body of an `interface by` forwarder.
    ///
    /// Source overrides leave [`IrFunctionOverride::implementation_function`] empty and keep their
    /// callable identity. Only a delegation forwarder fills it, and that edge is what class
    /// metadata publishes as a `Function` with member kind DELEGATION. Property forwarders use
    /// [`super::IrPropertyOverride`] and stay property records.
    pub(crate) fn is_interface_delegation_function(&self, function: FunId) -> bool {
        self.function_overrides
            .values()
            .flatten()
            .any(|edge| edge.implementation_function == Some(function))
    }

    /// Whether `edge` names `function` as its implementation: exactly, as a delegation forwarder
    /// does, or by the callable identity a source override keeps.
    pub(crate) fn edge_implements(&self, edge: &IrFunctionOverride, function: FunId) -> bool {
        edge.implementation_function == Some(function)
            || match edge.implementation {
                crate::fir::ResolvedFunctionOverrideTarget::Module(callable) => {
                    self.checked_callable_functions.get(&callable) == Some(&function)
                }
                crate::fir::ResolvedFunctionOverrideTarget::External(_) => false,
            }
    }

    /// The source member functions of `owner` that override one of `Any`'s
    /// `equals`/`hashCode`/`toString`, each with the `Any` member it overrides, by the frontend's
    /// override edges. The structural trio common lowering generates is not one of them: a value
    /// class generates exactly the `Any` members its source does not override.
    pub fn superclass_chain(&self, class: TypeName) -> &[TypeName] {
        self.superclass_chains
            .get(&class)
            .map_or(&[], Vec::as_slice)
    }

    pub fn any_member_overrides(
        &self,
        owner: TypeName,
    ) -> crate::fx_hash::HashMap<FunId, super::IrValueClassAnyMember> {
        use crate::types::SemanticCallRole;
        self.function_overrides
            .get(&owner)
            .into_iter()
            .flatten()
            .filter_map(|edge| {
                let member = match edge.overridden_semantic_role? {
                    SemanticCallRole::KotlinAnyEquals => super::IrValueClassAnyMember::Equals,
                    SemanticCallRole::KotlinAnyHashCode => super::IrValueClassAnyMember::HashCode,
                    SemanticCallRole::KotlinAnyToString => super::IrValueClassAnyMember::ToString,
                    _ => return None,
                };
                let crate::fir::ResolvedFunctionOverrideTarget::Module(declaration) =
                    edge.implementation
                else {
                    return None;
                };
                self.checked_callable_functions
                    .get(&declaration)
                    .filter(|&&function| !self.is_data_class_member(owner, function))
                    .map(|&function| (function, member))
            })
            .collect()
    }
}
