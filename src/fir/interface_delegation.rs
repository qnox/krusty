//! Stable checked contract for `Interface by value` forwarding.
//!
//! Resolution owns this plan. Common lowering materializes it, and backends consume its exact
//! callable identities and applied signatures without reopening a scope or provider hierarchy.

use crate::types::TypeName;

use super::{
    CallableId, DeclarationId, ExternalCallableId, PropertyId, ResolvedFunctionOverrideTarget,
    ResolvedParameterIdentity, ResolvedPropertyOverrideTarget, ResolvedTy,
    ResolvedTypeParameterBound,
};

/// Exact checked runtime source for the value stored in one interface-delegate field.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ResolvedInterfaceDelegateSource {
    /// Declared primary-constructor parameter ordinal. Common lowering adds the already-materialized
    /// compiler prefix before reading the physical constructor value.
    ConstructorParameter(u32),
    /// Declared primary-constructor parameter ordinal whose read-only property's backing field is
    /// the delegate, as kotlinc realizes it: no separate delegate field is synthesized.
    ConstructorProperty(u32),
    /// The checked primary-constructor FIR contains an initializer statement at this delegation's
    /// stable ordinal. Lowering records the resulting field coordinate while consuming that body.
    ConstructorBodyInitializer,
}

/// One interface-delegation edge after semantic resolution.
#[derive(Clone, Debug, PartialEq)]
pub struct ResolvedInterfaceDelegation {
    pub interface: ResolvedTy,
    pub source: ResolvedInterfaceDelegateSource,
    /// 1-based source line of the delegate expression after `by`. The delegate field's store is
    /// positioned there, as kotlinc positions it at the delegate expression.
    pub delegate_line: Option<u32>,
    /// The compiled fragment whose actual interface surface generated these forwarders.
    pub(crate) actual_surface_source: Option<u32>,
    /// Exact forwarding declaration order selected in Pass 1. Function/property interleaving is a
    /// declaration fact and cannot be reconstructed from separate lowering loops.
    pub members: Box<[ResolvedDelegatedMember]>,
    /// Members this delegation implements whose signatures mention an error type. No forwarder is
    /// published for them: a [`ResolvedTy`] cannot carry an error. Abstract-obligation checking
    /// still treats each declaration as implemented. The unresolved type is already reported on
    /// the member, so a concrete subclass is not also told that it fails to implement it.
    pub error_signature_declarations: Box<[DeclarationId]>,
}

/// Stable identity of one generated interface-delegation forwarder on a classifier.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub struct ResolvedDelegatedMemberId {
    pub classifier: DeclarationId,
    pub delegation: u32,
    pub member: u32,
}

/// Stable property lookup key across source-module and external dependency properties.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DelegatedPropertyLookup {
    Module(PropertyId),
    External(super::ExternalPropertyId),
}

impl DelegatedPropertyLookup {
    /// Whether a declaration with these recorded identities is the property this one looks up.
    pub(super) fn names(
        self,
        target: ResolvedPropertyOverrideTarget,
        external: Option<super::ExternalPropertyId>,
    ) -> bool {
        match self {
            Self::Module(property) => target == ResolvedPropertyOverrideTarget::Module(property),
            Self::External(property) => external == Some(property),
        }
    }
}

/// Stable identity of one already-selected delegated accessor/function invocation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ResolvedDelegatedModuleTarget {
    Function(CallableId),
    PropertyGetter(PropertyId),
    PropertySetter(PropertyId),
}

/// Provider-neutral realization of an already-selected delegated call.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ResolvedDelegatedCallTarget {
    Module {
        target: ResolvedDelegatedModuleTarget,
        owner: TypeName,
        name: Box<str>,
        parameters: Box<[ResolvedTy]>,
        result: ResolvedTy,
        interface: bool,
    },
    External(ExternalCallableId),
}

/// Complete checked call shape used by one generated delegation forwarder.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ResolvedDelegatedCall {
    pub target: ResolvedDelegatedCallTarget,
    pub receiver: ResolvedTy,
    pub parameters: Box<[ResolvedTy]>,
    pub result: ResolvedTy,
    pub declared_result: Option<ResolvedTy>,
    pub suspend: bool,
    /// Semantic parameter occupied by a member-extension receiver. It is already part of
    /// `parameters`; the target backend only needs to distinguish it from a value parameter.
    pub extension_receiver_parameter: Option<u32>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ResolvedDelegatedFunction {
    pub name: Box<str>,
    /// Parameter identities owned by the generated forwarding declaration.
    pub parameter_identities: Box<[ResolvedParameterIdentity]>,
    /// Function-owned generic parameters of the selected interface declaration.
    pub type_parameters: Box<[ResolvedDelegatedTypeParameter]>,
    /// Every exact interface or superclass declaration the one generated body implements.
    pub overridden: Box<[ResolvedDelegatedFunctionDeclaration]>,
    /// Per forwarder parameter, the positions a Java parameter takes rigid from a Kotlin
    /// declaration the forwarder also overrides; metadata marks them `EnhancedNullability`.
    pub parameter_enhancements: Box<[crate::libraries::TypeEnhancement]>,
    pub call: ResolvedDelegatedCall,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ResolvedDelegatedTypeParameter {
    pub name: Box<str>,
    pub semantic_name: Box<str>,
    pub bounds: Box<[ResolvedTypeParameterBound]>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ResolvedDelegatedFunctionDeclaration {
    pub target: ResolvedFunctionOverrideTarget,
    pub owner: TypeName,
    pub semantic_role: Option<crate::types::SemanticCallRole>,
    pub collection_barrier: Option<crate::libraries::CollectionBarrier>,
    pub parameter_identities: Box<[ResolvedParameterIdentity]>,
    /// Number of leading semantic parameters owned by the declaration's context clause.
    /// This boundary is part of the callable's source shape even when its flattened parameter
    /// types are otherwise identical to an ordinary function's parameters.
    pub context_count: usize,
    /// The declaration's own unapplied semantic signature.
    pub parameters: Box<[ResolvedTy]>,
    pub result: ResolvedTy,
    /// The declaration as viewed through the delegating classifier's applied hierarchy.
    pub applied_parameters: Box<[ResolvedTy]>,
    pub applied_result: ResolvedTy,
    pub interface: bool,
    pub has_kotlin_superclass_override: bool,
    /// A provider's recorded return-value status of the overridden declaration; `None` for a Java
    /// declaration, which records none, and for a module declaration, whose inherited status is
    /// published after this plan. The forwarder's status comes from
    /// `ResolvedModuleIndex::delegated_function_status`, never from selecting among these.
    pub return_value_status: Option<crate::types::ReturnValueStatus>,
    /// Whether a provider's overridden declaration is `operator` / `infix` (unset for a module
    /// declaration, as above).
    pub operator: bool,
    pub infix: bool,
    /// The Kotlin classifier that declares the overridden member, as a provider records it; a
    /// member the delegated interface inherits names the supertype that declares it.
    pub declaration_owner: Option<TypeName>,
    /// How the overridden member is realized on its platform.
    pub platform: PlatformMember,
    /// The declaration's annotations as typed applications. A delegation forwarder carries the
    /// annotations of the declaration it forwards.
    pub annotations: Box<
        [(
            crate::types::ResolvedAnnotation,
            crate::types::AnnotationRetention,
        )],
    >,
}

/// The platform realization of a provider's declaration: its target name and its erased signature,
/// the identity under which a platform's own class describes the same member.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PlatformMember {
    pub name: Box<str>,
    pub parameters: Box<[crate::types::Ty]>,
    pub result: crate::types::Ty,
}

#[derive(Clone, Debug, PartialEq)]
pub enum ResolvedDelegatedMember {
    Function(ResolvedDelegatedFunction),
    Property(ResolvedDelegatedProperty),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ResolvedDelegatedProperty {
    pub name: Box<str>,
    /// A member-extension property's own type parameters (`val <T> T.id: T`).
    pub type_parameters: Box<[ResolvedDelegatedTypeParameter]>,
    pub ty: ResolvedTy,
    pub context_parameters: Box<[ResolvedDelegatedContextParameter]>,
    pub getter: ResolvedDelegatedCall,
    pub setter: Option<ResolvedDelegatedCall>,
    /// Exact declarations the generated accessors override. The delegated interface declaration
    /// comes first; a concrete inherited class property follows when Kotlin delegation replaces
    /// that superclass slot (KT-70417).
    pub overridden: Box<[ResolvedDelegatedPropertyDeclaration]>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ResolvedDelegatedPropertyDeclaration {
    pub target: ResolvedPropertyOverrideTarget,
    pub external_property: Option<super::ExternalPropertyId>,
    pub owner: TypeName,
    /// Unsubstituted declared type, the one the overridden accessors are erased from.
    pub ty: ResolvedTy,
    /// The declaration as viewed through the delegating classifier's applied hierarchy.
    pub applied_ty: ResolvedTy,
    /// Unsubstituted declared receiver of a member-extension property, erased likewise.
    pub receiver: Option<ResolvedTy>,
    /// The overridden setter's value parameter, or `None` when the declaration is a `val`.
    pub setter_value: Option<crate::fir::ResolvedParameterIdentity>,
    pub interface: bool,
    pub depth: u32,
    /// As on [`ResolvedDelegatedFunctionDeclaration::return_value_status`].
    pub return_value_status: Option<crate::types::ReturnValueStatus>,
    /// The overridden getter has a body (an interface default accessor): kotlinc's forwarder then
    /// records its own getter as non-default. A provider-normalized declaration fact.
    pub getter_has_body: bool,
    /// As [`Self::getter_has_body`], for the overridden setter of a `var`.
    pub setter_has_body: bool,
    /// As [`ResolvedDelegatedFunctionDeclaration::declaration_owner`].
    pub declaration_owner: Option<TypeName>,
    /// As [`ResolvedDelegatedFunctionDeclaration::platform`], for each accessor.
    pub getter_platform: PlatformMember,
    pub setter_platform: Option<PlatformMember>,
}

/// The call one generated forwarder makes on the delegate value's own static type.
///
/// kotlinc's forwarder calls the member of the delegate's type that overrides the delegated
/// declaration (`ArrayList<String>.get` for `List<String> by ArrayList<String>()`), not the
/// interface declaration. When that member's result is flexible or enhanced to not-null and the
/// forwarder's result rejects `null`, kotlinc's implicit not-null cast checks it before returning,
/// naming the call as a source call to that member would be named.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ResolvedDelegateCall {
    pub call: ResolvedDelegatedCall,
    pub result_check: Option<Box<str>>,
}

/// The delegate-side calls of one forwarding member, aligned with
/// [`ResolvedInterfaceDelegation::members`].
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ResolvedDelegateMemberCalls {
    Function(ResolvedDelegateCall),
    Property {
        getter: ResolvedDelegateCall,
        setter: Option<ResolvedDelegateCall>,
    },
}

/// The delegate-side calls of one interface delegation, selected once the checker knows the
/// delegate value's type. The constructor body that evaluates the delegate carries them to
/// lowering, which materializes the forwarders from them.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FirInterfaceDelegateCalls {
    pub classifier: DeclarationId,
    pub delegation: u32,
    pub members: Box<[ResolvedDelegateMemberCalls]>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ResolvedDelegatedContextParameter {
    pub name: Box<str>,
    pub kind: crate::types::ContextParameterKind,
    pub ty: ResolvedTy,
}

impl ResolvedDelegatedCall {
    fn storage_payload_bytes(&self) -> usize {
        self.parameters.len() * std::mem::size_of::<ResolvedTy>()
            + match &self.target {
                ResolvedDelegatedCallTarget::Module {
                    name, parameters, ..
                } => name.len() + parameters.len() * std::mem::size_of::<ResolvedTy>(),
                ResolvedDelegatedCallTarget::External(_) => 0,
            }
    }
}

fn type_parameters_payload_bytes(parameters: &[ResolvedDelegatedTypeParameter]) -> usize {
    std::mem::size_of_val(parameters)
        + parameters
            .iter()
            .map(|parameter| {
                parameter.name.len()
                    + parameter.semantic_name.len()
                    + parameter.bounds.len() * std::mem::size_of::<ResolvedTypeParameterBound>()
            })
            .sum::<usize>()
}

impl ResolvedInterfaceDelegation {
    pub(super) fn storage_payload_bytes(&self) -> usize {
        self.error_signature_declarations.len() * std::mem::size_of::<DeclarationId>()
            + self.members.len() * std::mem::size_of::<ResolvedDelegatedMember>()
            + self
                .members
                .iter()
                .map(|member| match member {
                    ResolvedDelegatedMember::Function(function) => {
                        function.name.len()
                            + type_parameters_payload_bytes(&function.type_parameters)
                            + function
                                .overridden
                                .iter()
                                .map(|declaration| {
                                    std::mem::size_of::<ResolvedDelegatedFunctionDeclaration>()
                                        + (declaration.parameters.len()
                                            + declaration.applied_parameters.len())
                                            * std::mem::size_of::<ResolvedTy>()
                                })
                                .sum::<usize>()
                            + function.call.storage_payload_bytes()
                    }
                    ResolvedDelegatedMember::Property(property) => {
                        property.name.len()
                            + type_parameters_payload_bytes(&property.type_parameters)
                            + property.overridden.len()
                                * std::mem::size_of::<ResolvedDelegatedPropertyDeclaration>()
                            + property.context_parameters.len()
                                * std::mem::size_of::<ResolvedDelegatedContextParameter>()
                            + property
                                .context_parameters
                                .iter()
                                .map(|parameter| parameter.name.len())
                                .sum::<usize>()
                            + property.getter.storage_payload_bytes()
                            + property
                                .setter
                                .as_ref()
                                .map(ResolvedDelegatedCall::storage_payload_bytes)
                                .unwrap_or_default()
                    }
                })
                .sum::<usize>()
    }
}

impl ResolvedDelegatedFunction {
    /// Metadata spellings of this generated forwarder.
    ///
    /// The first overridden declaration is the one the forwarder's call targets. A module
    /// declaration's written aliases are already published on the index. An external declaration
    /// is a dependency member and has no source spelling in this module, so only a parameter
    /// enhancement mark is recorded for it.
    pub(crate) fn forwarder_spellings(
        &self,
        index: &super::ResolvedModuleIndex,
    ) -> Option<crate::spelling::DeclaredSpellings> {
        let declared = self.overridden.first().and_then(|overridden| {
            let super::ResolvedFunctionOverrideTarget::Module(callable) = overridden.target else {
                return None;
            };
            let declaration = index.callable(callable)?.declaration;
            index.declaration_spellings(declaration).cloned()
        });
        let mut spellings = declared.unwrap_or_default();
        if self
            .parameter_enhancements
            .iter()
            .any(|enhancement| !enhancement.is_none())
        {
            if spellings.params.len() < self.parameter_enhancements.len() {
                spellings
                    .params
                    .resize_with(self.parameter_enhancements.len(), Default::default);
            }
            for (spelling, enhancement) in spellings
                .params
                .iter_mut()
                .zip(self.parameter_enhancements.iter())
            {
                spelling.mark_enhanced(enhancement);
            }
        }
        (spellings != crate::spelling::DeclaredSpellings::default()).then_some(spellings)
    }
}

impl super::FirBody {
    pub(crate) fn add_interface_delegate_calls(&mut self, calls: FirInterfaceDelegateCalls) {
        self.interface_delegate_calls.push(calls);
    }

    pub(crate) fn interface_delegate_calls(&self) -> &[FirInterfaceDelegateCalls] {
        &self.interface_delegate_calls
    }
}

impl super::ResolvedModuleIndex {
    pub fn delegated_function(
        &self,
        id: ResolvedDelegatedMemberId,
    ) -> Option<&ResolvedDelegatedFunction> {
        let member = self
            .classifier_header(id.classifier)?
            .interface_delegations
            .get(id.delegation as usize)?
            .members
            .get(id.member as usize)?;
        match member {
            ResolvedDelegatedMember::Function(function) => Some(function),
            ResolvedDelegatedMember::Property(_) => None,
        }
    }

    pub fn delegated_property(
        &self,
        id: ResolvedDelegatedMemberId,
    ) -> Option<&ResolvedDelegatedProperty> {
        let member = self
            .classifier_header(id.classifier)?
            .interface_delegations
            .get(id.delegation as usize)?
            .members
            .get(id.member as usize)?;
        match member {
            ResolvedDelegatedMember::Property(property) => Some(property),
            ResolvedDelegatedMember::Function(_) => None,
        }
    }

    /// Select the concrete interface-delegation function forwarder on `receiver` or its module
    /// superclasses that implements `target`, stopping if a closer override is present or the
    /// forwarder uses a type-safe collection barrier / renamed Java builtin slot.
    pub fn delegated_function_for_receiver(
        &self,
        receiver: TypeName,
        target: ResolvedFunctionOverrideTarget,
    ) -> Option<ResolvedDelegatedMemberId> {
        let forwarder = self.function_forwarder(receiver, target)?;
        let function = self.delegated_function(forwarder)?;
        let special = function
            .overridden
            .iter()
            .any(|edge| edge.collection_barrier.is_some())
            || function
                .overridden
                .first()
                .is_some_and(|edge| edge.platform.name.as_ref() != function.name.as_ref());
        (!special).then_some(forwarder)
    }

    /// The interface-delegation forwarder that answers `target` on `receiver`: one the receiver or
    /// a module superclass generates, unless a closer declaration overrides `target`.
    pub(crate) fn function_forwarder(
        &self,
        receiver: TypeName,
        target: ResolvedFunctionOverrideTarget,
    ) -> Option<ResolvedDelegatedMemberId> {
        self.nearest_forwarder(receiver, |classifier, header| {
            if self
                .function_overrides(classifier)
                .iter()
                .any(|edge| edge.overridden == target)
            {
                return Some(None);
            }
            if let Some(inherited) = self
                .inherited_forwarders(classifier)
                .iter()
                .find(|inherited| inherited.implements_function(target))
            {
                return Some(Some(inherited.forwarder));
            }
            forwarder_of(classifier, header, |member| match member {
                ResolvedDelegatedMember::Function(function) => {
                    function.overridden.iter().any(|edge| edge.target == target)
                }
                ResolvedDelegatedMember::Property(_) => false,
            })
            .map(Some)
        })
    }

    /// The answer `at` gives for the nearest of `receiver` and its module superclasses that has
    /// one: a forwarder, or `None` where that class implements the member another way.
    fn nearest_forwarder(
        &self,
        receiver: TypeName,
        at: impl Fn(
            DeclarationId,
            &super::ResolvedClassifierHeader,
        ) -> Option<Option<ResolvedDelegatedMemberId>>,
    ) -> Option<ResolvedDelegatedMemberId> {
        let start = self.classifier_declaration(receiver)?;
        for class in std::iter::once(receiver)
            .chain(self.superclass_chain(start).into_iter().flatten().copied())
        {
            let declaration = self.classifier_declaration(class)?;
            if let Some(answer) = at(declaration, self.classifier_header(declaration)?) {
                return answer;
            }
        }
        None
    }

    /// Select the concrete interface-delegation property forwarder on `receiver` or its module
    /// superclasses that implements `target`, stopping if a closer override is present or the
    /// forwarder uses a renamed Java builtin accessor slot.
    pub fn delegated_property_for_receiver(
        &self,
        receiver: TypeName,
        target: DelegatedPropertyLookup,
        write: bool,
    ) -> Option<ResolvedDelegatedMemberId> {
        let forwarder = self.property_forwarder(receiver, target)?;
        let property = self.delegated_property(forwarder)?;
        if write && property.setter.is_none() {
            return None;
        }
        let renamed = property.overridden.first().is_some_and(|overridden| {
            if write {
                overridden.setter_platform.as_ref().is_some_and(|platform| {
                    platform.name.as_ref() != crate::names::property_setter_name(&property.name)
                })
            } else {
                overridden.getter_platform.name.as_ref()
                    != crate::names::property_getter_name(&property.name)
            }
        });
        (!renamed).then_some(forwarder)
    }

    /// As [`Self::function_forwarder`], for a property's accessors.
    pub(crate) fn property_forwarder(
        &self,
        receiver: TypeName,
        target: DelegatedPropertyLookup,
    ) -> Option<ResolvedDelegatedMemberId> {
        self.nearest_forwarder(receiver, |classifier, header| {
            if self
                .property_overrides(classifier)
                .iter()
                .any(|edge| target.names(edge.overridden, edge.overridden_external_property))
            {
                return Some(None);
            }
            if let Some(inherited) = self
                .inherited_forwarders(classifier)
                .iter()
                .find(|inherited| inherited.implements_property(target))
            {
                return Some(Some(inherited.forwarder));
            }
            forwarder_of(classifier, header, |member| match member {
                ResolvedDelegatedMember::Property(property) => property
                    .overridden
                    .iter()
                    .any(|edge| target.names(edge.target, edge.external_property)),
                ResolvedDelegatedMember::Function(_) => false,
            })
            .map(Some)
        })
    }
}

/// The first forwarder the delegations of `classifier` generate that `selected` accepts.
fn forwarder_of(
    classifier: DeclarationId,
    header: &super::ResolvedClassifierHeader,
    selected: impl Fn(&ResolvedDelegatedMember) -> bool,
) -> Option<ResolvedDelegatedMemberId> {
    header
        .interface_delegations
        .iter()
        .enumerate()
        .find_map(|(delegation, resolved)| {
            let member = resolved.members.iter().position(&selected)?;
            Some(ResolvedDelegatedMemberId {
                classifier,
                delegation: u32::try_from(delegation).ok()?,
                member: u32::try_from(member).ok()?,
            })
        })
}
