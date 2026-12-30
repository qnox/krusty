//! Frozen facts about the dependency callables one checked file's IR selected.
//!
//! Checked IR names a dependency callable or property only by the opaque identity its provider
//! assigned. This table copies, once per file at the frontend/backend boundary, what that provider
//! normalized for exactly the identities the file's IR holds, so a backend can read a dependency
//! callable's or property's facts without asking the provider about it while it emits. It covers
//! callables and properties only; dependency classifiers still reach a backend through
//! `CheckedBackendClassifiers`, which asks the provider. It answers only for an identity the IR
//! already holds or its immutable inherited class headers selected. Header-only identities remain
//! separate from executable body roots. There is no lookup by name, owner, or signature.

mod first_seen_set;
mod references;
mod source_function;

#[cfg(test)]
mod declaration_identity_tests;

#[cfg(any(test, feature = "test-support"))]
pub use references::referenced_dependencies;

use crate::fx_hash::{HashMap, HashSet};
use std::borrow::Cow;
use std::collections::hash_map::Entry;

pub use crate::fir::BuiltinImplementation;
use crate::fir::{CharSequenceProtocol, ExternalCallableId, ExternalPropertyId};
pub use crate::libraries::CompilerIntrinsic as BackendCompilerIntrinsic;
pub use crate::libraries::DependencyCallableSignature;
pub use crate::libraries::DependencyGetterSignature;
/// A dependency classifier a target may represent itself
/// ([`super::Backend::represents_dependency_classifier`]).
pub type DependencyClassifier = crate::types::TypeName;
use crate::libraries::{
    DefaultCallRealization, DirectCFunction, ExternalCallableKind, ExternalDeclarationOrder,
    GenericSig, InlineKind, KlibBodyCompanionReceiver, KlibDeclarationSignature,
    KlibDependencyCallable, MemberRealization, NonvirtualCallRealization, SingletonDispatch,
};
use crate::symbol_source::SymbolSource;
pub use crate::types::SemanticCallRole as BackendSemanticCallRole;
use crate::types::{InlineParameterModifier, SemanticCallableOwner, Ty, TypeName};

/// What the provider normalized for one selected dependency callable, copied without
/// reinterpretation. None of it is recovered from a spelling.
#[derive(Clone, Debug)]
pub struct BackendCallableFact {
    /// Kotlin declaration spelling, target realization spelling, and optional callable-reflection
    /// spelling published for this exact identity. None is lookup input at this boundary.
    pub name: String,
    pub physical_name: Option<String>,
    pub reflection_name: Option<String>,
    /// Target owner selected by the provider. This is a physical realization fact (a facade or a
    /// mapped platform class), not the declaration's semantic Kotlin owner.
    pub physical_owner: TypeName,
    /// The public multifile facade `physical_owner`'s own metadata names, when it is a part.
    pub multifile_facade: Option<TypeName>,
    /// Declaration visibility. A protected member stays callable from a subclass, and a nested
    /// class of that subclass reaches it through an accessor rather than a public invoke.
    pub visibility: crate::types::Visibility,
    /// Exact semantic declaration namespace, independent of the physical realization kind.
    pub declaration_owner: Option<SemanticCallableOwner>,
    /// Exact singleton value checked call selection chose as this callable's implicit dispatch
    /// receiver. This is distinct from `declaration_owner`: a companion member may be named through
    /// its enclosing classifier while dispatching on the companion object. The backend handoff
    /// freezes this from FIR because the provider's base declaration record predates selection.
    pub singleton_dispatch: Option<SingletonDispatch>,
    pub kind: ExternalCallableKind,
    pub owner_is_interface: bool,
    pub compiler_intrinsic: Option<BackendCompilerIntrinsic>,
    pub semantic_role: Option<BackendSemanticCallRole>,
    /// Exact declarations this declaration overrides, as checked FIR froze them from the member
    /// hierarchy. A target keys a specially implemented language declaration on them.
    pub overridden_declarations: Box<[crate::types::OverriddenDeclaration]>,
    /// The type-safe collection role the provider read for this declaration.
    pub collection_barrier: Option<crate::libraries::CollectionBarrier>,
    /// The slot identities of the interface members a serialized class member overrides, from the
    /// serialized declaration. A final class member that implements an interface member is
    /// reached through that member's stub by any receiver of the class, including an object a
    /// unit or module this one cannot see made.
    pub overridden_interface_slots: Box<[Vec<u8>]>,
    /// For a member of a supertype of builtin classes (`CharSequence.length`, `Number.toLong`,
    /// `Comparable.compareTo`), or a property's getter of one, what each such class runs when a
    /// value of it is the receiver, as the member hierarchy proves. A target carrying the builtin
    /// value in a representation of its own (a string, a box) dispatches the call to these; every
    /// other callable has none.
    pub builtin_implementations: Box<[BuiltinImplementation]>,
    pub member_realization: MemberRealization,
    pub params: Vec<Ty>,
    pub physical_params: Vec<Ty>,
    /// Exact identities parallel to the callable's semantic source parameters, published by the
    /// selected declaration's provider. `physical_parameter_plan` joins them to ABI-only slots.
    /// A backend may format the resulting identities but must not invent them from arity.
    pub parameter_identities: Box<[crate::fir::ResolvedParameterIdentity]>,
    /// Exact physical slot roles published by the provider while it aligned metadata with the
    /// classfile declaration. Backends consume this frozen plan; they do not reconstruct roles
    /// from arity or descriptor spelling.
    pub physical_parameter_plan: Option<Box<[crate::libraries::PhysicalParameterSlot]>>,
    /// Exact semantic declaration result before target representation. A call site may expose a
    /// substituted or erased carrier, while intrinsic realization still needs the declaration's
    /// value-class identity.
    pub ret: Ty,
    pub physical_ret: Ty,
    pub descriptor: String,
    pub inline: InlineKind,
    pub source_receiver: Option<Ty>,
    pub context_count: usize,
    pub declared_params: Option<Box<[Ty]>>,
    pub declared_ret: Option<Ty>,
    pub inline_modifiers: Box<[InlineParameterModifier]>,
    pub default_realization: Option<Box<DefaultCallRealization>>,
    pub nonvirtual_realization: Option<Box<NonvirtualCallRealization>>,
    pub overridden_call_realizations: Box<[crate::libraries::OverriddenCallRealization]>,
    pub generic_sig: Option<Box<GenericSig>>,
    pub reified_type_parameter_ordinals: Box<[u32]>,
    /// Exact serialized-IR identity the provider published for this declaration, if any.
    pub declaration_signature: Option<KlibDeclarationSignature>,
    /// Exact KLIB module and declaration identity for target linkage, if this declaration came
    /// from a KLIB provider.
    pub dependency_callable: Option<KlibDependencyCallable>,
    /// Exact Native C entry the selected interop declaration's provider authenticated.
    pub direct_c_function: Option<DirectCFunction>,
    /// The interop struct member the selected accessor reads or writes in place, authenticated
    /// by the provider.
    pub struct_member: Option<crate::libraries::CStructMember>,
    /// Frozen KLIB-only receiver contract for an associated companion extension body.
    pub klib_body_companion_receiver: Option<KlibBodyCompanionReceiver>,
    pub klib_body_type_parameters: Box<[Ty]>,
    pub klib_body_declaration_modifiers: Option<crate::libraries::KlibBodyDeclarationModifiers>,
    pub klib_body_class_contract: Option<crate::libraries::KlibBodyClassContract>,
    pub klib_body_accessor: Option<crate::libraries::KlibBodyAccessor>,
    pub klib_body_vararg_index: Option<usize>,
    pub klib_body_parameter_defaults: Option<crate::libraries::ParamFlags>,
    /// Whether a source parameter declares a default value, as the provider's declaration says.
    pub declares_parameter_defaults: bool,
    /// Per logical parameter, whether it declares a default value, as the provider's declaration says.
    pub default_parameters: crate::libraries::ParamFlags,
    /// Per logical parameter, whether its declared type is a function type annotated `@Composable`.
    pub composable_parameters: crate::libraries::ParamFlags,
    /// The parameters the compiled entry takes after its source parameters, as the provider
    /// published them; see [`ExternalCallableRealization::synthetic_parameters`].
    pub synthetic_parameters: Box<[Ty]>,
    /// Whether the declaration is a companion extension (`companion fun C.name`), as its provider
    /// published it.
    pub companion_extension: bool,
    /// Provider proof of the serialized parameters of a compiled KLIB function.
    pub klib_compiled_function_parameters:
        Option<std::sync::Arc<crate::libraries::KlibCompiledFunctionParameters>>,
    /// The applier scheme the compiled declaration records; see
    /// [`ExternalCallableRealization::target_scheme`].
    pub target_scheme: Option<Box<str>>,
    /// Qualified identities of the annotations the provider recorded on this declaration. A
    /// compiler plugin keys its own calling convention on them (Compose's `@Composable`).
    pub annotations: Box<[TypeName]>,
    /// The JVM resolves a call to this declaration against the call site's descriptor
    /// (`MethodHandle.invoke`), as the provider recorded from the declaration.
    pub signature_polymorphic: bool,
    /// The declaration's contract, as its provider decoded it.
    pub contract: Option<std::sync::Arc<crate::libraries::Contract>>,
}

/// What a dispatch of an interface member takes and answers, as its declaration writes them.
#[derive(Debug)]
pub struct InterfaceFrame {
    pub params: Box<[Ty]>,
    pub result: Ty,
}

impl BackendCallableFact {
    /// This declaration's position among external declarations: the same for every program that
    /// reaches it, unlike the number the provider assigned `identity`.
    pub fn declaration_order(&self, identity: ExternalCallableId) -> ExternalDeclarationOrder {
        ExternalDeclarationOrder::of(
            identity,
            self.dependency_callable.as_ref(),
            self.semantic_role,
            self.declaration_owner,
            self.declaration_signature.is_some(),
        )
    }

    /// The selected declaration's virtual slot identity, including its authenticated accessor
    /// role when a serialized property accessor is represented as an ordinary IR call.
    pub fn member_slot_identity(&self) -> Option<Vec<u8>> {
        let identity = self.dependency_callable.as_ref()?;
        match self.klib_body_accessor.as_ref() {
            Some(accessor) => super::interface_identity::property_member_identity(
                identity,
                accessor.role == crate::libraries::KlibAccessorRole::Setter,
            ),
            None => Some(super::interface_identity::member_identity(identity)),
        }
    }

    /// The name of the property whose getter this serialized accessor is, as its provider
    /// decoded it.
    pub fn getter_of(&self) -> Option<&str> {
        self.klib_body_accessor
            .as_ref()
            .filter(|accessor| accessor.role == crate::libraries::KlibAccessorRole::Getter)
            .map(|accessor| &*accessor.name)
    }

    /// The declared signature a target recognizes its own runtime's declarations by: the
    /// provider's normalized owner, name, kind, parameters and result.
    pub fn declared_signature(&self) -> Option<DependencyCallableSignature<'_>> {
        Some(DependencyCallableSignature {
            owner: self.declaration_owner?,
            name: &self.name,
            kind: self.kind,
            parameters: &self.params,
            result: self.ret,
            declaration: self.declaration_signature.as_ref(),
        })
    }

    /// The selected operation shared by declaration and member realization views.
    pub fn compiler_operation(&self) -> Option<crate::libraries::CompilerIntrinsic> {
        self.compiler_intrinsic
            .or(self.member_realization.compiler_intrinsic())
    }
    pub fn physical_name(&self) -> &str {
        self.physical_name.as_deref().unwrap_or(&self.name)
    }

    /// Whether this selected callable is a top-level declaration or extension.
    ///
    /// This is copied from the provider's declaration kind at the handoff. Backends use the
    /// normalized shape and never need to depend on the provider-owned kind enum itself.
    pub fn is_top_level(&self) -> bool {
        matches!(
            self.kind,
            ExternalCallableKind::TopLevel | ExternalCallableKind::Extension
        )
    }

    /// Whether this selected callable is a receiver-less top-level or associated declaration.
    ///
    /// The provider's kind remains behind the checked handoff; a backend asks only for the exact
    /// declaration shape it can emit.
    pub fn is_top_level_function(&self) -> bool {
        self.kind == ExternalCallableKind::TopLevel
    }

    /// Whether this selected callable has a source extension receiver parameter.
    pub fn is_extension(&self) -> bool {
        self.kind == ExternalCallableKind::Extension
    }

    /// The declaration's own extension receiver, value parameters and result, as written and not
    /// as a call applies them. The receiver is not among the parameters.
    pub fn declared_shape(&self) -> (Option<Ty>, Cow<'_, [Ty]>, Ty) {
        let generic = self.generic_sig.as_deref();
        let receiver = generic
            .and_then(|signature| signature.receiver)
            .or(self.source_receiver);
        let params = match generic {
            Some(signature) => Cow::Borrowed(signature.params.as_slice()),
            None => {
                let params = self.declared_params.as_deref().unwrap_or(&self.params);
                if self.is_extension() && params.len() > self.context_count {
                    let mut params = params.to_vec();
                    params.remove(self.context_count);
                    Cow::Owned(params)
                } else {
                    Cow::Borrowed(params)
                }
            }
        };
        let result = generic
            .map(|signature| signature.ret)
            .or(self.declared_ret)
            .unwrap_or(self.ret);
        (receiver, params, result)
    }

    /// The operands a dispatch of this declaration takes after its dispatch receiver, and what it
    /// answers.
    fn interface_frame(&self, suspend: bool) -> InterfaceFrame {
        let (receiver, params, result) = self.declared_shape();
        let mut params = params.into_owned();
        if let Some(receiver) = receiver {
            params.insert(self.context_count.min(params.len()), receiver);
        }
        // A suspend member takes its continuation last and answers what a suspension may.
        let result = if suspend {
            let (continuation, completed) = crate::types::continuation_passing(result);
            params.push(continuation);
            completed
        } else {
            result
        };
        InterfaceFrame {
            params: params.into_boxed_slice(),
            result,
        }
    }

    /// Whether this exact dependency declaration initializes its declaring class.
    pub fn is_constructor(&self) -> bool {
        self.kind == ExternalCallableKind::Constructor
    }

    /// Whether this exact dependency declaration is an instance member.
    pub fn is_member_function(&self) -> bool {
        self.kind == ExternalCallableKind::Member
    }

    /// Whether this instance-dispatched declaration also has a source extension receiver in its
    /// parameter list. KLIB normalizes this as a member because dispatch ownership is primary;
    /// the receiver side fact distinguishes it from an ordinary member without changing the
    /// provider-wide callable-kind model.
    pub fn is_member_extension(&self) -> bool {
        self.is_member_function() && self.source_receiver.is_some()
    }

    /// The serialized receiver coordinate retained by an associated companion extension body.
    /// Source calls have no receiver operand; a target may insert an inert reference only when
    /// this exact provider contract and the lowered body's receiver effect are both present.
    pub fn klib_body_companion_receiver_position(&self) -> Option<usize> {
        self.klib_body_companion_receiver
            .as_ref()
            .map(|_| self.context_count)
    }

    /// [`Self::klib_body_companion_receiver_position`] for a call that links to `export`. A
    /// dependency module compiled from source exports the receiver-less declaration: its export
    /// takes exactly the call's operands and carries no unread-receiver effect, so the serialized
    /// receiver coordinate names no slot of it.
    pub fn exported_companion_receiver_position(
        &self,
        export_has_unread_receiver: bool,
        exported_operands: usize,
        call_operands: usize,
    ) -> Option<usize> {
        self.klib_body_companion_receiver_position()
            .filter(|_| export_has_unread_receiver || exported_operands != call_operands)
    }

    /// Authenticate a serialized associated-extension call whose dependency body already carries
    /// the retained companion receiver in `call_params`. This is a provider-owned callable-shape
    /// check, so target registries do not need to import the compiler type model to repeat it.
    pub fn serialized_companion_receiver_position(
        &self,
        call_params: &[Ty],
        extension_receiver_parameter: Option<u32>,
        has_dispatch_receiver: bool,
        emitted_receiver_ty: Option<Ty>,
    ) -> Option<usize> {
        if has_dispatch_receiver || !self.is_top_level_function() {
            return None;
        }
        let position = usize::try_from(extension_receiver_parameter?).ok()?;
        if self.klib_body_companion_receiver_position() != Some(position)
            || position > self.params.len()
            || call_params.len() != self.params.len() + 1
            || call_params[..position] != self.params[..position]
            || call_params.get(position).copied() != emitted_receiver_ty
            || call_params[position + 1..] != self.params[position..]
        {
            return None;
        }
        Some(position)
    }

    /// Whether `classifier` is the exact singleton declaration owner of this selected member.
    /// This authenticates an already-lowered dependency support call; it does not discover a
    /// callable or infer singleton semantics from a name.
    pub fn is_singleton_member_of(&self, classifier: TypeName) -> bool {
        self.is_member_function()
            && self
                .singleton_dispatch
                .is_some_and(|dispatch| dispatch.classifier == classifier)
    }

    /// Whether one checked call supplies exactly the source/serialized receiver shape of this
    /// dependency declaration's emitted KLIB body.
    ///
    /// Source extension calls carry their receiver separately. Calls lowered from serialized KLIB
    /// bodies already carry it at the provider-recorded context coordinate. Keeping that semantic
    /// comparison on the frozen fact prevents a backend from depending on the compiler type model.
    pub fn matches_dependency_body_call(
        &self,
        call_params: &[Ty],
        extension_receiver_parameter: Option<u32>,
        has_dispatch_receiver: bool,
    ) -> bool {
        match (
            self.is_top_level_function(),
            self.is_extension(),
            extension_receiver_parameter,
            has_dispatch_receiver,
        ) {
            (true, false, None, false) => true,
            (false, true, None, true) => true,
            (false, false, None, true) if self.is_member_function() => true,
            (false, true, Some(position), false) => {
                usize::try_from(position).ok().is_some_and(|position| {
                    position == self.context_count
                        && self.params == call_params
                        && self.source_receiver.is_some()
                        && call_params.get(position) == self.source_receiver.as_ref()
                })
            }
            (false, false, Some(position), true) if self.is_member_extension() => {
                usize::try_from(position).ok().is_some_and(|position| {
                    position == self.context_count
                        && self.params == call_params
                        && call_params.get(position) == self.source_receiver.as_ref()
                })
            }
            _ => false,
        }
    }

    /// The target-free declaration view used when a selected KLIB body is lowered to common IR.
    pub fn klib_body_callable(&self) -> Option<crate::libraries::KlibBodyCallable<'_>> {
        self.klib_body_callable_with_singleton(self.singleton_dispatch, None)
    }

    fn klib_body_callable_with_singleton<'a>(
        &'a self,
        singleton_dispatch: Option<SingletonDispatch>,
        class_contract: Option<&'a crate::libraries::KlibBodyClassContract>,
    ) -> Option<crate::libraries::KlibBodyCallable<'a>> {
        let class_contract = self.edge_class_contract(class_contract);
        crate::libraries::KlibBodyCallable::new(
            crate::libraries::KlibBodyCallableShape {
                name: &self.name,
                kind: self.kind,
                visibility: self.visibility,
                semantic_role: self.semantic_role,
                params: &self.params,
                ret: self.ret,
                parameter_identities: &self.parameter_identities,
                context_count: self.context_count,
                vararg_index: self.klib_body_vararg_index,
                parameter_defaults: self.klib_body_parameter_defaults,
                generic_signature: self.generic_sig.as_deref(),
                type_parameters: &self.klib_body_type_parameters,
                reified_type_parameter_ordinals: &self.reified_type_parameter_ordinals,
                inline_modifiers: &self.inline_modifiers,
                compiler_intrinsic: self.compiler_operation(),
                range_construction: self.member_realization.range_construction(),
                declaration_modifiers: self.klib_body_declaration_modifiers,
                compiled_parameters: self.klib_compiled_function_parameters.as_deref(),
                class_contract,
                accessor: self.klib_body_accessor.as_ref(),
                contract: self.contract.as_deref(),
            },
            singleton_dispatch,
            self.klib_body_companion_receiver.as_ref(),
            self.declaration_owner,
            self.dependency_callable.as_ref(),
        )
    }

    /// The class a singleton edge authenticates through: the class the provider recorded for
    /// that singleton when it has one, otherwise the class of the member itself.
    fn edge_class_contract<'a>(
        &'a self,
        provided: Option<&'a crate::libraries::KlibBodyClassContract>,
    ) -> Option<&'a crate::libraries::KlibBodyClassContract> {
        provided.or(self.klib_body_class_contract.as_ref())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn extension_fact() -> BackendCallableFact {
        let params = vec![Ty::String, Ty::Float, Ty::Int];
        BackendCallableFact {
            name: "sample".to_string(),
            physical_name: None,
            reflection_name: None,
            multifile_facade: None,
            physical_owner: TypeName::ROOT,
            visibility: crate::types::Visibility::Public,
            collection_barrier: None,
            declaration_owner: None,
            singleton_dispatch: None,
            kind: ExternalCallableKind::Extension,
            owner_is_interface: false,
            compiler_intrinsic: None,
            semantic_role: None,
            overridden_declarations: Box::new([]),
            overridden_interface_slots: Box::new([]),
            builtin_implementations: Box::new([]),
            member_realization: MemberRealization::Dispatch,
            params: params.clone(),
            physical_params: params,
            parameter_identities: Box::new([]),
            physical_parameter_plan: None,
            ret: Ty::Unit,
            physical_ret: Ty::Unit,
            descriptor: String::new(),
            inline: InlineKind::None,
            source_receiver: Some(Ty::Float),
            context_count: 1,
            declared_params: None,
            declared_ret: None,
            inline_modifiers: Box::new([]),
            default_realization: None,
            nonvirtual_realization: None,
            overridden_call_realizations: Box::new([]),
            generic_sig: None,
            reified_type_parameter_ordinals: Box::new([]),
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
            companion_extension: false,
            klib_compiled_function_parameters: None,
            target_scheme: None,
            annotations: Box::new([]),
            signature_polymorphic: false,
            contract: None,
        }
    }

    #[test]
    fn the_callables_an_owner_declares_follow_their_signatures_not_their_numbers() {
        use crate::metadata::id_signature::KlibPublicIdSignature;
        let owner = crate::types::type_name("sample/Owner");
        let klib = |name: &str| KlibDependencyCallable {
            module: "producer".into(),
            declaration: KlibDeclarationSignature::Public(KlibPublicIdSignature::classifier(
                crate::types::type_name(name),
            )),
        };
        // The number a provider assigned runs against the signature order: whichever program
        // touched `sample/Owner.b` first numbered it lower.
        let mut facts = CheckedBackendCallables::default();
        for (raw, name) in [
            (1, "sample/Owner.b"),
            (2, "sample/Owner.a"),
            (3, "sample/Owner.c"),
        ] {
            let mut fact = extension_fact();
            fact.declaration_owner = Some(SemanticCallableOwner::Classifier(owner));
            fact.dependency_callable = Some(klib(name));
            facts
                .callables
                .insert(ExternalCallableId::from_raw(raw), fact);
        }
        let declared: Vec<_> = facts
            .declared_by(owner)
            .map(|(identity, _)| identity.raw())
            .collect();
        assert_eq!(declared, vec![2, 1, 3]);
    }

    #[test]
    fn dependency_accessor_calls_keep_their_property_slot_identity() {
        use crate::backend::interface_identity::property_member_identity;
        use crate::libraries::{KlibAccessorRole, KlibBodyAccessor};
        use crate::metadata::id_signature::{KlibAccessorIdSignature, KlibPublicIdSignature};
        let mut fact = extension_fact();
        let identity = KlibDependencyCallable {
            module: "producer".into(),
            declaration: KlibDeclarationSignature::Accessor(KlibAccessorIdSignature::new(
                KlibPublicIdSignature::classifier(crate::types::type_name("sample/Owner.value")),
                "physicalAccessor".into(),
                11,
                0,
            )),
        };
        fact.dependency_callable = Some(identity.clone());
        let mut slot_identities = Vec::new();
        for (role, setter) in [
            (KlibAccessorRole::Getter, false),
            (KlibAccessorRole::Setter, true),
        ] {
            fact.klib_body_accessor = Some(KlibBodyAccessor {
                property: ExternalPropertyId::from_raw(3),
                role,
                name: "value".into(),
            });
            assert_eq!(
                fact.member_slot_identity(),
                property_member_identity(&identity, setter)
            );
            assert_ne!(
                fact.member_slot_identity(),
                Some(super::super::interface_identity::member_identity(&identity))
            );
            slot_identities.push(fact.member_slot_identity());
        }
        assert_ne!(slot_identities[0], slot_identities[1]);
        fact.klib_body_accessor = None;
        assert_eq!(
            fact.member_slot_identity(),
            Some(super::super::interface_identity::member_identity(&identity))
        );
    }

    #[test]
    fn dependency_extensions_keep_their_provider_receiver_coordinate() {
        let mut fact = extension_fact();
        let params = fact.params.clone();
        assert!(fact.matches_dependency_body_call(&params, Some(1), false));
        assert!(!fact.matches_dependency_body_call(&params, Some(0), false));
        assert!(!fact.matches_dependency_body_call(&params, Some(1), true));

        fact.kind = ExternalCallableKind::Member;
        assert!(fact.is_member_extension());
        assert!(fact.matches_dependency_body_call(&params, Some(1), true));
        assert!(!fact.matches_dependency_body_call(&params, Some(0), true));
        assert!(!fact.matches_dependency_body_call(&params, Some(1), false));
    }

    #[test]
    fn checked_builtin_implementations_are_copied_by_external_identity() {
        let identity = ExternalCallableId::from_raw(1);
        let expected = vec![BuiltinImplementation {
            receiver: Ty::obj("kotlin/String"),
            declaration: None,
        }]
        .into_boxed_slice();
        let mut callables = accessor_facts();
        let fact = callables.callables.get_mut(&identity).unwrap();
        fact.kind = ExternalCallableKind::Member;
        fact.declaration_owner = Some(SemanticCallableOwner::Classifier(crate::types::type_name(
            "kotlin/CharSequence",
        )));
        let mut implementations = HashMap::default();
        implementations.insert(identity, expected.clone());

        callables
            .record_checked_builtin_implementations(&implementations)
            .unwrap();

        assert_eq!(
            callables.callables[&identity].builtin_implementations,
            expected
        );
    }

    #[test]
    fn graph_builtin_facts_compare_only_after_selected_evidence_is_recorded() {
        let identity = ExternalCallableId::from_raw(1);
        let expected = vec![BuiltinImplementation {
            receiver: Ty::obj("kotlin/String"),
            declaration: None,
        }]
        .into_boxed_slice();
        let mut callables = accessor_facts();
        let fact = callables.callables.get_mut(&identity).unwrap();
        fact.kind = ExternalCallableKind::Member;
        fact.declaration_owner = Some(SemanticCallableOwner::Classifier(crate::types::type_name(
            "kotlin/CharSequence",
        )));
        assert!(fact.builtin_implementations.is_empty());
        let mut graph_implementations = HashMap::default();
        graph_implementations.insert(identity, expected.clone());
        let graph = crate::ir::CheckedKlibDependencyFacts::new(
            graph_implementations,
            HashMap::default(),
            None,
        );
        callables
            .record_klib_dependency_facts(graph)
            .expect("an uninitialized frozen slot is not contradictory evidence");
        let mut selected = HashMap::default();
        selected.insert(identity, expected.clone());
        callables
            .record_checked_builtin_implementations(&selected)
            .unwrap();
        assert_eq!(
            callables.callables[&identity].builtin_implementations,
            expected
        );
        // Both proofs are nonempty; retaining one real proof must never hide a conflicting one.
        selected.insert(
            identity,
            vec![BuiltinImplementation {
                receiver: Ty::obj("kotlin/Int"),
                declaration: None,
            }]
            .into_boxed_slice(),
        );
        assert_eq!(
            callables.record_checked_builtin_implementations(&selected),
            Err(identity)
        );
        assert_eq!(
            callables.callables[&identity].builtin_implementations,
            expected
        );
        let conflicting_graph =
            crate::ir::CheckedKlibDependencyFacts::new(selected, HashMap::default(), None);
        assert_eq!(
            callables.record_klib_dependency_facts(conflicting_graph),
            Err(identity)
        );
    }

    #[test]
    fn checked_builtin_implementation_handoff_rejects_missing_identity() {
        let identity = ExternalCallableId::from_raw(1);
        let mut callables = accessor_facts();
        let fact = callables.callables.get_mut(&identity).unwrap();
        fact.kind = ExternalCallableKind::Member;
        fact.declaration_owner = Some(SemanticCallableOwner::Classifier(crate::types::type_name(
            "kotlin/CharSequence",
        )));

        assert_eq!(
            callables.record_checked_builtin_implementations(&HashMap::default()),
            Err(identity)
        );
    }

    fn accessor_facts() -> CheckedBackendCallables {
        let mut facts = CheckedBackendCallables::default();
        let mut getter = extension_fact();
        getter.params.pop();
        getter.ret = Ty::Long;
        facts
            .callables
            .insert(ExternalCallableId::from_raw(1), getter);
        facts
            .callables
            .insert(ExternalCallableId::from_raw(2), extension_fact());
        facts.properties.insert(
            ExternalPropertyId::from_raw(0),
            BackendPropertyFact {
                name: "selected".into(),
                getter: ExternalCallableId::from_raw(1),
                setter: Some(ExternalCallableId::from_raw(2)),
                owner: TypeName::ROOT,
                result: Ty::Long,
                declares_value_class_storage: false,
                compile_time_constant: None,
            },
        );
        facts
    }

    fn property_read(receiver: Option<u32>) -> crate::ir::IrCheckedOperation {
        crate::ir::IrCheckedOperation::ExternalPropertyRead {
            target: ExternalPropertyId::from_raw(0),
            dispatch: crate::ir::IrPropertyDispatch::Ordinary,
            receiver,
            arguments: if receiver.is_some() {
                vec![20]
            } else {
                vec![20, 10]
            },
            parameters: if receiver.is_some() {
                vec![Ty::String]
            } else {
                vec![Ty::String, Ty::Float]
            },
            result: Ty::Long,
            substitutions: Vec::new(),
            source_receiver: None,
        }
    }

    #[test]
    fn dependency_accessors_retain_exact_targets_and_receiver_coordinates() {
        let facts = accessor_facts();
        for (receiver, expected_position) in [(Some(10), None), (None, Some(1))] {
            let operation = property_read(receiver);
            let access = facts.dependency_accessor(&operation).unwrap();
            assert_eq!(access.target, ExternalCallableId::from_raw(1));
            assert_eq!(access.receiver, receiver);
            let crate::ir::Callee::External {
                target,
                params,
                ret,
                substitutions,
                defaults,
                extension_receiver_parameter,
                default_provider,
                ..
            } = access.callee().unwrap()
            else {
                panic!("an exact external getter")
            };
            assert_eq!(target, ExternalCallableId::from_raw(1));
            assert_eq!(
                params,
                if receiver.is_some() {
                    vec![Ty::String]
                } else {
                    vec![Ty::String, Ty::Float]
                }
            );
            assert_eq!(ret, Ty::Long);
            assert!(substitutions.is_empty());
            assert!(defaults.is_empty());
            assert_eq!(default_provider, None);
            assert_eq!(extension_receiver_parameter, expected_position);
        }
        let operation = crate::ir::IrCheckedOperation::ExternalPropertyWrite {
            target: ExternalPropertyId::from_raw(0),
            dispatch: crate::ir::IrPropertyDispatch::Ordinary,
            receiver: Some(10),
            arguments: vec![20, 30],
            parameters: vec![Ty::String, Ty::Int],
            result: Ty::Unit,
            substitutions: Vec::new(),
            source_receiver: None,
        };
        let access = facts.dependency_accessor(&operation).unwrap();
        assert_eq!(access.target, ExternalCallableId::from_raw(2));
        assert_eq!(access.arguments, [20, 30]);
        assert!(
            matches!(access.callee().unwrap(), crate::ir::Callee::External {
            target, ret: Ty::Unit, extension_receiver_parameter: None, ..
        } if target == ExternalCallableId::from_raw(2))
        );
    }

    #[test]
    fn dependency_accessors_require_exact_generic_substitutions() {
        let mut facts = accessor_facts();
        let mut operation = property_read(Some(10));
        if let crate::ir::IrCheckedOperation::ExternalPropertyRead { dispatch, .. } = &mut operation
        {
            *dispatch = crate::ir::IrPropertyDispatch::Super {
                owner: TypeName::ROOT,
                interface: false,
            };
        }
        assert_eq!(
            facts
                .dependency_accessor(&operation)
                .unwrap()
                .callee()
                .unwrap_err(),
            "a dependency accessor export called through super"
        );
        facts
            .callables
            .get_mut(&ExternalCallableId::from_raw(1))
            .unwrap()
            .generic_sig = Some(Box::new(GenericSig {
            formals: vec![crate::types::TyParamName::new("owned-T")],
            formal_bounds: vec![Vec::new()],
            receiver: None,
            params: Vec::new(),
            ret: Ty::Long,
            return_policy: Default::default(),
        }));
        let mut operation = property_read(Some(10));
        let crate::ir::IrCheckedOperation::ExternalPropertyRead { substitutions, .. } =
            &mut operation
        else {
            unreachable!()
        };
        *substitutions = vec![crate::ir::IrCheckedSubstitution {
            parameter: crate::fir::FirTypeParameterRef::External {
                callable: ExternalCallableId::from_raw(1),
                ordinal: 0,
            },
            reified: false,
            value: Ty::Int,
            reified_runtime: Ty::Int,
            additional_bounds: Vec::new(),
        }];
        assert!(matches!(
            facts
                .dependency_accessor(&operation)
                .unwrap()
                .callee()
                .unwrap(),
            crate::ir::Callee::External { substitutions, .. } if substitutions.len() == 1
        ));
        let crate::ir::IrCheckedOperation::ExternalPropertyRead { substitutions, .. } =
            &mut operation
        else {
            unreachable!()
        };
        substitutions[0].parameter = crate::fir::FirTypeParameterRef::External {
            callable: ExternalCallableId::from_raw(2),
            ordinal: 0,
        };
        assert!(facts
            .dependency_accessor(&operation)
            .unwrap()
            .callee()
            .is_err());

        // A write is authenticated against the selected setter, not the property's getter. The
        // two accessors can each own ordinal zero, but those are different declaration formals.
        facts
            .callables
            .get_mut(&ExternalCallableId::from_raw(2))
            .unwrap()
            .generic_sig = Some(Box::new(GenericSig {
            formals: vec![crate::types::TyParamName::new("setter-T")],
            formal_bounds: vec![Vec::new()],
            receiver: None,
            params: vec![Ty::Int],
            ret: Ty::Unit,
            return_policy: Default::default(),
        }));
        let mut operation = crate::ir::IrCheckedOperation::ExternalPropertyWrite {
            target: ExternalPropertyId::from_raw(0),
            dispatch: crate::ir::IrPropertyDispatch::Ordinary,
            receiver: Some(10),
            arguments: vec![20, 30],
            parameters: vec![Ty::String, Ty::Int],
            result: Ty::Unit,
            substitutions: vec![crate::ir::IrCheckedSubstitution {
                parameter: crate::fir::FirTypeParameterRef::External {
                    callable: ExternalCallableId::from_raw(2),
                    ordinal: 0,
                },
                reified: false,
                value: Ty::String,
                reified_runtime: Ty::String,
                additional_bounds: Vec::new(),
            }],
            source_receiver: None,
        };
        assert!(matches!(
            facts
                .dependency_accessor(&operation)
                .unwrap()
                .callee()
                .unwrap(),
            crate::ir::Callee::External { target, substitutions, .. }
                if target == ExternalCallableId::from_raw(2) && substitutions.len() == 1
        ));
        let crate::ir::IrCheckedOperation::ExternalPropertyWrite { substitutions, .. } =
            &mut operation
        else {
            unreachable!()
        };
        substitutions[0].parameter = crate::fir::FirTypeParameterRef::External {
            callable: ExternalCallableId::from_raw(1),
            ordinal: 0,
        };
        assert!(facts
            .dependency_accessor(&operation)
            .unwrap()
            .callee()
            .is_err());

        facts
            .properties
            .get_mut(&ExternalPropertyId::from_raw(0))
            .unwrap()
            .setter = None;
        let operation = crate::ir::IrCheckedOperation::ExternalPropertyWrite {
            target: ExternalPropertyId::from_raw(0),
            dispatch: crate::ir::IrPropertyDispatch::Ordinary,
            receiver: Some(10),
            arguments: vec![20, 30],
            parameters: vec![Ty::String, Ty::Int],
            result: Ty::Unit,
            substitutions: Vec::new(),
            source_receiver: None,
        };
        assert!(facts.dependency_accessor(&operation).is_none());
    }

    #[test]
    fn a_member_shape_requires_its_exact_provider_selected_singleton() {
        let owner = crate::types::type_name("kotlin/Float$Companion");
        let mut fact = BackendCallableFact {
            name: "fromBits".to_string(),
            physical_name: None,
            reflection_name: None,
            multifile_facade: None,
            physical_owner: owner,
            visibility: crate::types::Visibility::Public,
            collection_barrier: None,
            declaration_owner: Some(SemanticCallableOwner::Classifier(crate::types::type_name(
                "kotlin/Float",
            ))),
            singleton_dispatch: Some(SingletonDispatch { classifier: owner }),
            kind: ExternalCallableKind::Member,
            owner_is_interface: false,
            compiler_intrinsic: None,
            semantic_role: None,
            overridden_declarations: Box::new([]),
            overridden_interface_slots: Box::new([]),
            builtin_implementations: Box::new([]),
            member_realization: MemberRealization::Dispatch,
            params: vec![Ty::Int],
            physical_params: vec![Ty::Int],
            parameter_identities: Box::new([]),
            physical_parameter_plan: None,
            ret: Ty::Float,
            physical_ret: Ty::Float,
            descriptor: String::new(),
            inline: InlineKind::None,
            source_receiver: None,
            context_count: 0,
            declared_params: None,
            declared_ret: None,
            inline_modifiers: Box::new([]),
            default_realization: None,
            nonvirtual_realization: None,
            overridden_call_realizations: Box::new([]),
            generic_sig: None,
            reified_type_parameter_ordinals: Box::new([]),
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
            companion_extension: false,
            klib_compiled_function_parameters: None,
            target_scheme: None,
            annotations: Box::new([]),
            signature_polymorphic: false,
            contract: None,
        };
        assert!(fact.matches_dependency_body_call(&[Ty::Int], None, true));
        assert!(!fact.matches_dependency_body_call(&[Ty::Int], None, false));
        assert!(fact.is_singleton_member_of(owner));
        fact.singleton_dispatch = Some(SingletonDispatch {
            classifier: crate::types::type_name("kotlin/Double$Companion"),
        });
        assert!(!fact.is_singleton_member_of(owner));
    }
}

/// What the provider normalized for one selected dependency property.
#[derive(Clone, Debug, PartialEq)]
pub struct BackendPropertyFact {
    /// The property's Kotlin name, decoded by its provider.
    pub name: Box<str>,
    pub getter: ExternalCallableId,
    pub setter: Option<ExternalCallableId>,
    /// The declaring owner the provider published for its getter.
    pub owner: TypeName,
    /// The exact result type of the provider's getter declaration, before any use-site
    /// substitution: the property's type as its declaration states it.
    pub result: Ty,
    /// The provider normalized this property as its value class's underlying storage property.
    pub declares_value_class_storage: bool,
    /// Provider-normalized compile-time payload. Common IR owns the semantic value; a target may
    /// choose a physical constant representation but never asks the provider for it again.
    pub compile_time_constant: Option<crate::ir::IrConst>,
}

/// A checked file referenced a dependency identity its provider cannot answer for. Checked IR only
/// holds identities a provider assigned, so this is an internal error, never a user diagnostic.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DependencyFactError {
    UnknownCallable(ExternalCallableId),
    UnknownProperty(ExternalPropertyId),
    InvalidPropertyConstant(ExternalPropertyId),
    InvalidSingletonDispatch(crate::ir::ExprId),
    /// Two plugin selections of one runtime declaration append different parameters to it.
    PluginRuntimeAbi(ExternalCallableId),
}

/// One checked singleton receiver of a declaration, with the class that singleton is.
#[derive(Debug)]
struct SingletonEdge {
    dispatch: SingletonDispatch,
    class_contract: Option<crate::libraries::KlibBodyClassContract>,
}

/// The holder a class's forwarder of an inherited dependency default calls, decided once when the
/// dependency facts are frozen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InheritedDefaultHolder {
    /// The dependency interface the class inherits the default through republishes it on a holder
    /// of its own.
    Republished(crate::libraries::NonvirtualCallRealization),
    /// The declaring interface's own holder is the only body: the class inherits the default
    /// through the declaring interface itself, or through a dependency interface that does not
    /// republish it.
    Declaring,
    /// The class inherits the default through an interface of this module. kotlinc forwards to that
    /// interface's own holder, which is not written for a dependency default.
    SourceIntermediate,
}

/// The physical method header of a dependency member, as its provider realized it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DependencyMemberHeader {
    pub physical_owner: TypeName,
    pub name: String,
    pub physical_name: Option<String>,
    pub descriptor: String,
}

impl DependencyMemberHeader {
    pub fn physical_name(&self) -> &str {
        self.physical_name.as_deref().unwrap_or(&self.name)
    }
}

/// The frozen dependency facts of one checked file. It holds a fact for every dependency callable
/// and property identity the file's IR references, including the accessors of each property.
#[derive(Debug, Default)]
pub struct CheckedBackendCallables {
    callables: HashMap<ExternalCallableId, BackendCallableFact>,
    /// The frame of each interface member a serialized class member overrides, by the member's
    /// slot identity (see [`BackendCallableFact::overridden_interface_slots`]).
    interface_frames: HashMap<Vec<u8>, InterfaceFrame>,
    /// SAM slot headers never grant executable dependency or export obligations.
    sam_declarations: HashMap<ExternalCallableId, BackendCallableFact>,
    /// Declaration headers of external overrides on sibling-file source superclasses:
    /// used only to plan superclass bridge signatures, never executable dependency roots.
    superclass_override_declarations: HashMap<ExternalCallableId, BackendCallableFact>,
    /// Header-only declaration identities never participate in executable dependency closure.
    member_declarations: HashMap<ExternalCallableId, KlibDependencyCallable>,
    /// The method headers of dependency members a target compares by signature only (a member
    /// slot's declarations): never called, so never an executable dependency or a dispatch.
    member_headers: HashMap<ExternalCallableId, DependencyMemberHeader>,
    properties: HashMap<ExternalPropertyId, BackendPropertyFact>,
    /// The checker-owned immutable snapshot of this file's reached KLIB declarations.
    klib_dependency_facts: crate::ir::CheckedKlibDependencyFacts,
    singleton_dispatches: HashMap<crate::ir::ExprId, SingletonDispatch>,
    singleton_selections: HashMap<ExternalCallableId, Vec<SingletonEdge>>,
    /// The runtime declarations native plugins selected at the handoff for their generated code,
    /// with the parameters a plugin's transform appended to each.
    plugin_runtime: HashMap<ExternalCallableId, Box<[Ty]>>,
    /// Where each dependency holder default a class inherits is called, keyed by the default and
    /// the direct superinterface the class inherits it through.
    inherited_default_holders: HashMap<(ExternalCallableId, TypeName), InheritedDefaultHolder>,
    /// Holder decisions for dependency holder defaults inherited by sibling-file source classes
    /// (superclasses/superinterfaces for bridge planning, or value classes for inherited-default
    /// static calls). Kept apart from `inherited_default_holders` so
    /// `first_source_intermediate_default` declines only the file whose own classes inherit a
    /// default through a source intermediate interface.
    sibling_inherited_default_holders:
        HashMap<(ExternalCallableId, TypeName), InheritedDefaultHolder>,
    char_sequence_protocol: Option<CharSequenceProtocol>,
}

impl CheckedBackendCallables {
    /// The callables this file holds that `owner` declares, in declaration order.
    pub fn declared_by(
        &self,
        owner: TypeName,
    ) -> impl Iterator<Item = (ExternalCallableId, &BackendCallableFact)> + '_ {
        let mut declared: Vec<_> = self
            .callables
            .iter()
            .filter(move |(_, callable)| {
                callable.declaration_owner == Some(SemanticCallableOwner::Classifier(owner))
            })
            .map(|(&identity, callable)| (identity, callable))
            .collect();
        declared.sort_by_cached_key(|&(identity, callable)| callable.declaration_order(identity));
        declared.into_iter()
    }

    /// The classifiers declaring the member callables this file selected: the classes whose
    /// layout a call of one of them dispatches through.
    pub fn declaring_classifiers(&self) -> impl Iterator<Item = TypeName> + '_ {
        self.callables
            .values()
            .filter_map(|callable| match callable.declaration_owner {
                Some(SemanticCallableOwner::Classifier(owner)) if callable.is_member_function() => {
                    Some(owner)
                }
                _ => None,
            })
    }

    /// The runtime declarations native plugins selected, to reapply their ABI annotations after a
    /// common lowering rewrites IR and the checked dependency view is rebuilt.
    pub(crate) fn plugin_runtime_bindings(&self) -> Vec<(ExternalCallableId, Box<[Ty]>)> {
        self.plugin_runtime
            .iter()
            .map(|(&identity, appended)| (identity, appended.clone()))
            .collect()
    }

    /// Store the checked graph before completing the source callable facts. Only another checked
    /// graph is evidence at this stage: freshly frozen callable implementation slots are empty.
    /// Source-vs-graph consistency is checked when actual selected implementations are recorded.
    pub(crate) fn record_klib_dependency_facts(
        &mut self,
        facts: crate::ir::CheckedKlibDependencyFacts,
    ) -> Result<(), ExternalCallableId> {
        for (&identity, implementations) in facts.builtin_implementations() {
            if self
                .klib_dependency_facts
                .builtin_implementations()
                .get(&identity)
                .is_some_and(|previous| previous != implementations)
            {
                return Err(identity);
            }
        }
        self.klib_dependency_facts = facts;
        Ok(())
    }

    pub(crate) fn klib_builtin_implementations(
        &self,
    ) -> &HashMap<ExternalCallableId, Box<[BuiltinImplementation]>> {
        self.klib_dependency_facts.builtin_implementations()
    }

    pub(crate) fn klib_dependency_facts(&self) -> &crate::ir::CheckedKlibDependencyFacts {
        &self.klib_dependency_facts
    }

    pub(crate) fn klib_type_hierarchy(&self) -> Option<&crate::ir::CheckedKlibTypeFacts> {
        self.klib_dependency_facts.type_hierarchy()
    }

    /// Whether native plugins selected `identity` at the handoff for the code they generate.
    pub fn is_plugin_runtime_callable(&self, identity: ExternalCallableId) -> bool {
        self.plugin_runtime.contains_key(&identity)
    }

    /// The parameters a native plugin's transform appended to the runtime declaration `identity`,
    /// which its generated calls pass after the declared ones; empty for any other declaration.
    pub fn plugin_runtime_appended(&self, identity: ExternalCallableId) -> &[Ty] {
        self.plugin_runtime
            .get(&identity)
            .map_or(&[], |appended| appended)
    }

    /// The exact declaration view for one emitted edge, retaining only its checked singleton.
    pub(crate) fn klib_body_callable_at(
        &self,
        expression: crate::ir::ExprId,
        target: ExternalCallableId,
    ) -> Option<crate::libraries::KlibBodyCallable<'_>> {
        let dispatch = self.singleton_dispatch(expression);
        let class_contract = dispatch.and_then(|dispatch| {
            self.singleton_selections.get(&target).and_then(|edges| {
                edges
                    .iter()
                    .find(|edge| edge.dispatch == dispatch)
                    .and_then(|edge| edge.class_contract.as_ref())
            })
        });
        self.callable(target)?
            .klib_body_callable_with_singleton(dispatch, class_contract)
    }

    /// Selected KLIB callables in declaration order. Dependency-body lowering consumes this frozen
    /// semantic view; an order that depends on the declarations alone keeps generated support-unit
    /// symbols stable.
    pub(crate) fn klib_body_callables(&self) -> Vec<crate::libraries::KlibBodyCallable<'_>> {
        let mut callables = self.callables.iter().collect::<Vec<_>>();
        callables.sort_by_cached_key(|&(&identity, callable)| callable.declaration_order(identity));
        let mut selected = Vec::new();
        for (identity, callable) in callables {
            match self.singleton_selections.get(identity) {
                Some(edges) => selected.extend(edges.iter().filter_map(|edge| {
                    callable.klib_body_callable_with_singleton(
                        Some(edge.dispatch),
                        edge.class_contract.as_ref(),
                    )
                })),
                None => selected.extend(callable.klib_body_callable()),
            }
        }
        selected
    }

    /// Exact singleton dispatch chosen for this checked call edge, if it has one.
    pub fn singleton_dispatch(&self, expression: crate::ir::ExprId) -> Option<SingletonDispatch> {
        self.singleton_dispatches.get(&expression).copied()
    }

    /// Give each copy of a checked expression the facts frozen for the expression it copies, so
    /// a lowering that clones a checked body after the handoff keeps its exact selections.
    /// `clones` pairs each original with its copy.
    pub(crate) fn extend_to_clones(&mut self, clones: &[(crate::ir::ExprId, crate::ir::ExprId)]) {
        for &(original, copy) in clones {
            if let Some(&dispatch) = self.singleton_dispatches.get(&original) {
                self.singleton_dispatches.insert(copy, dispatch);
            }
        }
    }

    /// Freeze declarations used to plan inherited slots without making their bodies roots.
    pub(crate) fn freeze_with_class_declarations(
        ir: &crate::ir::IrFile,
        provider: &dyn SymbolSource,
        classifiers: &super::CheckedBackendClassifiers<'_>,
    ) -> Result<Self, DependencyFactError> {
        use super::class_tables::module_classes::ModuleMember;
        use crate::fir::{ResolvedFunctionOverrideTarget, ResolvedPropertyOverrideTarget};
        let mut facts = Self::freeze(ir, provider)?;
        facts.freeze_membership_dependencies(ir, provider, classifiers)?;
        let identities = classifiers
            .module()
            .classes()
            .iter()
            .flat_map(|(_, class)| class.members.iter())
            .filter_map(|member| match member {
                ModuleMember::Function {
                    callable: ResolvedFunctionOverrideTarget::External(identity),
                    ..
                }
                | ModuleMember::Property {
                    property: ResolvedPropertyOverrideTarget::External(identity),
                    ..
                } => Some(*identity),
                _ => None,
            });
        facts.freeze_declaration_identities(identities, |identity| {
            provider
                .external_callable(identity)
                .map(|declaration| declaration.dependency_callable)
                .ok_or(DependencyFactError::UnknownCallable(identity))
        })?;
        facts.freeze_member_headers(ir, provider)?;
        facts.freeze_superclass_override_declarations(ir, provider, classifiers)?;
        Ok(facts)
    }

    fn resolve_inherited_default_holder(
        default: &crate::fir::ResolvedInheritedDefault,
        provider: &dyn SymbolSource,
    ) -> Option<(ExternalCallableId, TypeName, InheritedDefaultHolder)> {
        let crate::fir::InheritedDefaultBody::DependencyHolder(identity) = default.body else {
            return None;
        };
        let holder = if default.dispatch_interface == default.declaring_interface {
            InheritedDefaultHolder::Declaring
        } else if let Some(holder) =
            provider.republished_default_holder(default.dispatch_interface, identity)
        {
            InheritedDefaultHolder::Republished(holder)
        } else if provider.classifier(default.dispatch_interface).is_some() {
            InheritedDefaultHolder::Declaring
        } else {
            InheritedDefaultHolder::SourceIntermediate
        };
        Some((identity, default.dispatch_interface, holder))
    }

    fn record_sibling_inherited_default_holder(
        &mut self,
        default: &crate::fir::ResolvedInheritedDefault,
        provider: &dyn SymbolSource,
    ) {
        if let Some((identity, dispatch_interface, holder)) =
            Self::resolve_inherited_default_holder(default, provider)
        {
            if !self
                .inherited_default_holders
                .contains_key(&(identity, dispatch_interface))
            {
                self.sibling_inherited_default_holders
                    .insert((identity, dispatch_interface), holder);
            }
        }
    }

    /// Freeze the one holder decision of every dependency holder default a class inherits.
    fn freeze_inherited_default_holders(
        &mut self,
        ir: &crate::ir::IrFile,
        provider: &dyn SymbolSource,
    ) {
        for default in ir.inherited_defaults.values().flatten() {
            if let Some((identity, dispatch_interface, holder)) =
                Self::resolve_inherited_default_holder(default, provider)
            {
                self.inherited_default_holders
                    .insert((identity, dispatch_interface), holder);
            }
        }
    }

    fn freeze_superclass_override_declarations(
        &mut self,
        ir: &crate::ir::IrFile,
        provider: &dyn SymbolSource,
        classifiers: &super::CheckedBackendClassifiers<'_>,
    ) -> Result<(), DependencyFactError> {
        use crate::fir::{
            InheritedDefaultBody, ResolvedDelegatedMember, ResolvedFunctionOverrideTarget,
            ResolvedPropertyOverrideTarget,
        };
        let local_class_index: HashMap<TypeName, usize> = ir
            .classes
            .iter()
            .enumerate()
            .map(|(index, class)| (class.fq_name, index))
            .collect();
        let mut seen_classifiers = HashSet::default();
        let mut sibling_classifiers = Vec::new();
        for class in &ir.classes {
            for &superclass in ir.superclass_chain(class.fq_name) {
                if !local_class_index.contains_key(&superclass)
                    && seen_classifiers.insert(superclass)
                {
                    sibling_classifiers.push(superclass);
                }
            }
            if class.is_interface {
                let mut seen_interfaces = HashSet::default();
                let mut work: Vec<TypeName> = class.interfaces.iter().collect();
                while let Some(interface) = work.pop() {
                    if !seen_interfaces.insert(interface) {
                        continue;
                    }
                    if let Some(&cid) = local_class_index.get(&interface) {
                        work.extend(ir.classes[cid].interfaces.iter());
                        continue;
                    }
                    if let Some(fact) = classifiers.module().classifier(interface) {
                        work.extend(fact.supertypes.iter().copied());
                    }
                    if seen_classifiers.insert(interface) {
                        sibling_classifiers.push(interface);
                    }
                }
            }
        }
        let mut identities = Vec::new();
        for classifier in sibling_classifiers {
            let Some(members) = classifiers.module().source_class_members(classifier) else {
                continue;
            };
            for edge in &members.function_overrides {
                for target in [edge.implementation, edge.overridden] {
                    if let ResolvedFunctionOverrideTarget::External(identity) = target {
                        identities.push(identity);
                    }
                }
            }
            for edge in &members.property_overrides {
                for target in [edge.implementation, edge.overridden] {
                    if let ResolvedPropertyOverrideTarget::External(identity) = target {
                        identities.push(identity);
                    }
                }
            }
            for delegation in &members.interface_delegations {
                for member in &delegation.members {
                    match member {
                        ResolvedDelegatedMember::Function(function) => {
                            for overridden in &function.overridden {
                                if let ResolvedFunctionOverrideTarget::External(identity) =
                                    overridden.target
                                {
                                    identities.push(identity);
                                }
                            }
                        }
                        ResolvedDelegatedMember::Property(property) => {
                            for overridden in &property.overridden {
                                if let ResolvedPropertyOverrideTarget::External(identity) =
                                    overridden.target
                                {
                                    identities.push(identity);
                                }
                            }
                        }
                    }
                }
            }
            for default in &members.inherited_defaults {
                if let InheritedDefaultBody::DependencyInterfaceMethod(identity)
                | InheritedDefaultBody::DependencyHolder(identity) = default.body
                {
                    identities.push(identity);
                }
                self.record_sibling_inherited_default_holder(default, provider);
            }
        }
        for &value_class in classifiers.module().source_value_classes().keys() {
            if local_class_index.contains_key(&value_class) || !ir.is_value_class_name(value_class)
            {
                continue;
            }
            let Some(defaults) = classifiers.module().inherited_defaults(value_class) else {
                continue;
            };
            for default in defaults {
                if let InheritedDefaultBody::DependencyInterfaceMethod(identity)
                | InheritedDefaultBody::DependencyHolder(identity) = default.body
                {
                    identities.push(identity);
                }
                self.record_sibling_inherited_default_holder(default, provider);
            }
        }
        let mut seen = std::collections::HashSet::new();
        identities.retain(|&identity| seen.insert(identity));
        let mut callable = |identity| provider.external_callable(identity);
        identities.sort_by_cached_key(|&identity| {
            callable(identity).map_or(
                ExternalDeclarationOrder::ProviderLocal(identity.raw()),
                |realization| realization.declaration_order(identity),
            )
        });
        for identity in identities {
            if self.callables.contains_key(&identity) {
                continue;
            }
            Self::freeze_callable_in(
                &mut self.superclass_override_declarations,
                identity,
                &mut callable,
            )?;
        }
        Ok(())
    }

    /// Freeze the header of every dependency member of the file's member slots that the file does
    /// not otherwise reference. A slot member is declaration evidence only: a target compares its
    /// method header and never calls it.
    fn freeze_member_headers(
        &mut self,
        ir: &crate::ir::IrFile,
        provider: &dyn SymbolSource,
    ) -> Result<(), DependencyFactError> {
        let identities = ir
            .function_slot_families
            .values()
            .flatten()
            .flat_map(|family| family.slots.iter().flatten())
            .filter_map(|function| match function.target {
                crate::fir::ResolvedFunctionOverrideTarget::External(identity) => Some(identity),
                crate::fir::ResolvedFunctionOverrideTarget::Module(_) => None,
            });
        for identity in identities {
            if self.callables.contains_key(&identity) || self.member_headers.contains_key(&identity)
            {
                continue;
            }
            let callable = provider
                .external_callable(identity)
                .ok_or(DependencyFactError::UnknownCallable(identity))?
                .callable;
            self.member_headers.insert(
                identity,
                DependencyMemberHeader {
                    physical_owner: callable.owner,
                    name: callable.name,
                    physical_name: callable.physical_name,
                    descriptor: callable.descriptor,
                },
            );
        }
        Ok(())
    }

    /// The physical header of a dependency member the file references or compares.
    pub fn member_header(&self, identity: ExternalCallableId) -> Option<DependencyMemberHeader> {
        match self.callables.get(&identity) {
            Some(callable) => Some(DependencyMemberHeader {
                physical_owner: callable.physical_owner,
                name: callable.name.clone(),
                physical_name: callable.physical_name.clone(),
                descriptor: callable.descriptor.clone(),
            }),
            None => self.member_headers.get(&identity).cloned(),
        }
    }

    fn freeze_declaration_identities(
        &mut self,
        identities: impl IntoIterator<Item = ExternalCallableId>,
        mut declaration: impl FnMut(
            ExternalCallableId,
        )
            -> Result<Option<KlibDependencyCallable>, DependencyFactError>,
    ) -> Result<(), DependencyFactError> {
        for identity in identities {
            if self.callables.contains_key(&identity)
                || self.member_declarations.contains_key(&identity)
            {
                continue;
            }
            if let Some(key) = declaration(identity)? {
                self.member_declarations.insert(identity, key);
            }
        }
        Ok(())
    }

    /// An authenticated declaration key, independently of whether its body is emitted.
    pub fn declaration_identity(
        &self,
        identity: ExternalCallableId,
    ) -> Option<&KlibDependencyCallable> {
        match self.callables.get(&identity) {
            Some(callable) => callable.dependency_callable.as_ref(),
            None => self
                .sam_declarations
                .get(&identity)
                .and_then(|fact| fact.dependency_callable.as_ref())
                .or_else(|| self.member_declarations.get(&identity)),
        }
    }

    /// Copy the provider's facts for every dependency identity `ir` references.
    pub fn freeze(
        ir: &crate::ir::IrFile,
        provider: &dyn SymbolSource,
    ) -> Result<Self, DependencyFactError> {
        let referenced = references::referenced_dependencies(ir);
        let mut facts = Self::default();
        for property in referenced.properties {
            facts.freeze_property(property, provider)?;
        }
        let mut callable = |identity| provider.external_callable(identity);
        facts.freeze_callables(referenced.callables, &mut callable)?;
        for identity in referenced.sam_declarations {
            if !facts.callables.contains_key(&identity) {
                Self::freeze_callable_in(&mut facts.sam_declarations, identity, &mut callable)?;
            }
        }
        facts.freeze_inherited_default_holders(ir, provider);
        let mut singleton_dispatches = ir
            .external_singleton_dispatches
            .iter()
            .map(|(&expression, &classifier)| (expression, classifier))
            .collect::<Vec<_>>();
        singleton_dispatches.sort_unstable_by_key(|(expression, _)| *expression);
        for (expression, classifier) in singleton_dispatches {
            let crate::ir::IrExpr::Call { callee, .. } = ir.expr(expression) else {
                return Err(DependencyFactError::InvalidSingletonDispatch(expression));
            };
            let crate::ir::Callee::External { target, .. } = &**callee else {
                return Err(DependencyFactError::InvalidSingletonDispatch(expression));
            };
            if !facts.callables.contains_key(target) {
                return Err(DependencyFactError::UnknownCallable(*target));
            }
            let dispatch = SingletonDispatch { classifier };
            facts.singleton_dispatches.insert(expression, dispatch);
            let selections = facts.singleton_selections.entry(*target).or_default();
            if !selections.iter().any(|edge| edge.dispatch == dispatch) {
                selections.push(SingletonEdge {
                    dispatch,
                    class_contract: provider.klib_body_class_contract(classifier),
                });
            }
        }
        for (identity, overridden) in &ir.external_overridden_declarations {
            if let Some(fact) = facts.callables.get_mut(identity) {
                fact.overridden_declarations = overridden.clone();
            }
        }
        let mut overridden_declarations = HashMap::default();
        for fact in facts.callables.values_mut() {
            if fact.owner_is_interface || !fact.is_member_function() {
                continue;
            }
            let Some(callable) = fact.dependency_callable.as_ref() else {
                continue;
            };
            let slots = provider
                .klib_overridden_callables(callable)
                .iter()
                .filter_map(|overridden| provider.external_callable_by_dependency(overridden))
                .filter(|(_, realization)| realization.callable.owner_is_interface)
                .filter_map(|(identity, realization)| {
                    let linked = realization.dependency_callable.as_ref()?;
                    let slot = super::interface_identity::member_identity(linked);
                    overridden_declarations.insert(slot.clone(), (identity, realization));
                    Some(slot)
                })
                .collect::<Vec<_>>();
            fact.overridden_interface_slots = slots.into_boxed_slice();
        }
        // A call through an overridden slot has the interface declaration's frame, whatever the
        // overriding class member narrows it to.
        let mut headers = HashMap::default();
        for (slot, (identity, realization)) in overridden_declarations {
            let suspend = realization.callable.suspend;
            let mut realization = Some(realization);
            let header =
                Self::freeze_callable_in(&mut headers, identity, &mut |_| realization.take())?;
            facts
                .interface_frames
                .insert(slot, header.interface_frame(suspend));
        }
        Ok(facts)
    }

    /// Freeze the unsigned orderings the file's range memberships compare with once counted-loop
    /// realization replaces their `contains` calls, by the recognition that realization runs.
    pub(crate) fn freeze_membership_dependencies(
        &mut self,
        ir: &crate::ir::IrFile,
        provider: &dyn SymbolSource,
        classifiers: &dyn super::BackendClassifierSource,
    ) -> Result<(), DependencyFactError> {
        let dependencies = super::counted_loops::membership_dependencies(ir, self, classifiers);
        self.freeze_callables(dependencies.orderings, |identity| {
            provider.external_callable(identity)
        })?;
        self.freeze_callables(dependencies.conversions, |identity| {
            provider.external_callable(identity)
        })?;
        for property in dependencies.properties {
            self.freeze_property(property, provider)?;
        }
        Ok(())
    }

    /// Freeze the dependency property `property` with its accessors.
    fn freeze_property(
        &mut self,
        property: ExternalPropertyId,
        provider: &dyn SymbolSource,
    ) -> Result<(), DependencyFactError> {
        let mut callable = |identity| provider.external_callable(identity);
        let realization = provider
            .external_property(property)
            .ok_or(DependencyFactError::UnknownProperty(property))?;
        let compile_time_constant = realization
            .compile_time_constant
            .as_ref()
            .map(|constant| {
                crate::ir::IrConst::from_library_constant(constant)
                    .ok_or(DependencyFactError::InvalidPropertyConstant(property))
            })
            .transpose()?;
        let owner = self
            .freeze_callable(realization.getter, &mut callable)?
            .physical_owner;
        let getter = provider
            .external_callable(realization.getter)
            .ok_or(DependencyFactError::UnknownCallable(realization.getter))?
            .callable;
        let result = getter
            .generic_sig
            .as_ref()
            .map(|signature| signature.ret)
            .or(getter.declared_ret)
            .unwrap_or(getter.ret);
        if let Some(setter) = realization.setter {
            self.freeze_callable(setter, &mut callable)?;
        }
        self.properties.insert(
            property,
            BackendPropertyFact {
                name: realization.name.into_boxed_str(),
                getter: realization.getter,
                setter: realization.setter,
                owner,
                result,
                declares_value_class_storage: realization.declares_value_class_storage,
                compile_time_constant,
            },
        );
        Ok(())
    }

    /// Freeze the `CharSequence` members resolution selected for a target whose `StringBuilder`
    /// reads an appended sequence through them
    /// ([`crate::backend::Backend::reads_char_sequence_members`]); no source call need name
    /// them.
    pub(crate) fn freeze_char_sequence_protocol(
        &mut self,
        protocol: CharSequenceProtocol,
        provider: &dyn SymbolSource,
    ) -> Result<(), DependencyFactError> {
        self.freeze_property(protocol.length, provider)?;
        let mut callable = |identity| provider.external_callable(identity);
        self.freeze_callable(protocol.get, &mut callable)?;
        self.char_sequence_protocol = Some(protocol);
        Ok(())
    }

    /// The `CharSequence` members the handoff froze for a target that appends a sequence through
    /// them; `None` for every other target.
    pub fn char_sequence_protocol(&self) -> Option<CharSequenceProtocol> {
        self.char_sequence_protocol
    }

    /// Copy checker-produced builtin implementation facts for every selected external member.
    /// A missing identity is an incomplete frontend handoff and must fail closed.
    pub fn record_checked_builtin_implementations(
        &mut self,
        implementations: &HashMap<ExternalCallableId, Box<[BuiltinImplementation]>>,
    ) -> Result<(), ExternalCallableId> {
        for (&identity, fact) in &mut self.callables {
            if fact.kind != ExternalCallableKind::Member
                || !matches!(
                    fact.declaration_owner,
                    Some(SemanticCallableOwner::Classifier(_))
                )
            {
                continue;
            }
            let Some(selected) = implementations.get(&identity) else {
                return Err(identity);
            };
            if self
                .klib_dependency_facts
                .builtin_implementations()
                .get(&identity)
                .is_some_and(|graph| graph != selected)
            {
                return Err(identity);
            }
            fact.builtin_implementations = selected.clone();
        }
        Ok(())
    }

    /// Freeze dependency identities on `super` calls introduced after the initial handoff.
    ///
    /// Target plugins run inside the backend and may append checked super calls only after the
    /// ordinary file facts were copied. Re-scan that narrow carrier in the now-final IR at this one
    /// boundary; identities already present remain the original frozen records, while each newly
    /// selected identity is copied exactly once before super-call realization consumes it.
    pub fn freeze_plugin_super_callables(
        &mut self,
        ir: &crate::ir::IrFile,
        provider: impl FnMut(
            ExternalCallableId,
        ) -> Option<crate::libraries::ExternalCallableRealization>,
    ) -> Result<(), DependencyFactError> {
        self.freeze_callables(references::external_super_callables(ir), provider)
    }

    /// Freeze the runtime declarations native plugins selected at the handoff for the code they
    /// generate (see [`crate::plugins::runtime_declarations`]), each with the parameters a plugin's
    /// transform appended to it.
    pub(crate) fn freeze_plugin_runtime_callables(
        &mut self,
        selected: Vec<(ExternalCallableId, Box<[Ty]>)>,
        provider: impl FnMut(
            ExternalCallableId,
        ) -> Option<crate::libraries::ExternalCallableRealization>,
    ) -> Result<(), DependencyFactError> {
        let mut identities = Vec::with_capacity(selected.len());
        for (target, appended) in selected {
            match self.plugin_runtime.entry(target) {
                Entry::Occupied(known) if *known.get() != appended => {
                    return Err(DependencyFactError::PluginRuntimeAbi(target));
                }
                Entry::Occupied(_) => {}
                Entry::Vacant(slot) => {
                    slot.insert(appended);
                }
            }
            identities.push(target);
        }
        self.freeze_callables(identities, provider)
    }

    /// Freeze one external callable selected by a module-IR plugin.
    pub(crate) fn freeze_plugin_external_callable(
        &mut self,
        identity: ExternalCallableId,
        provider: &dyn SymbolSource,
    ) -> Result<(), DependencyFactError> {
        if self.callables.contains_key(&identity) {
            return Ok(());
        }
        self.freeze_callable(identity, &mut |id| provider.external_callable(id))?;
        Ok(())
    }

    /// Freeze one external property selected by a module-IR plugin, returning its getter and
    /// optional setter callable identities.
    pub(crate) fn freeze_plugin_external_property(
        &mut self,
        property: ExternalPropertyId,
        provider: &dyn SymbolSource,
    ) -> Result<(ExternalCallableId, Option<ExternalCallableId>), DependencyFactError> {
        if !self.properties.contains_key(&property) {
            self.freeze_property(property, provider)?;
        }
        let fact = self
            .properties
            .get(&property)
            .ok_or(DependencyFactError::UnknownProperty(property))?;
        Ok((fact.getter, fact.setter))
    }

    /// Freeze any newly introduced dependency callables and properties referenced in `ir` (for
    /// example after expanding an inline dependency template during plugin IR decoding), returning
    /// every referenced callable identity (including property accessors).
    pub(crate) fn freeze_plugin_ir_dependencies(
        &mut self,
        ir: &crate::ir::IrFile,
        provider: &dyn SymbolSource,
    ) -> Result<Vec<ExternalCallableId>, DependencyFactError> {
        let referenced = references::referenced_dependencies(ir);
        let mut callables =
            Vec::with_capacity(referenced.callables.len() + referenced.properties.len() * 2);
        for &identity in &referenced.callables {
            callables.push(identity);
        }
        self.freeze_callables(referenced.callables, &mut |id| {
            provider.external_callable(id)
        })?;
        for property in referenced.properties {
            if !self.properties.contains_key(&property) {
                self.freeze_property(property, provider)?;
            }
            if let Some(fact) = self.properties.get(&property) {
                callables.push(fact.getter);
                if let Some(setter) = fact.setter {
                    callables.push(setter);
                }
            }
        }
        Ok(callables)
    }

    fn freeze_callables(
        &mut self,
        identities: impl IntoIterator<Item = ExternalCallableId>,
        mut provider: impl FnMut(
            ExternalCallableId,
        ) -> Option<crate::libraries::ExternalCallableRealization>,
    ) -> Result<(), DependencyFactError> {
        for identity in identities {
            self.freeze_callable(identity, &mut provider)?;
        }
        Ok(())
    }

    fn freeze_callable(
        &mut self,
        identity: ExternalCallableId,
        provider: &mut impl FnMut(
            ExternalCallableId,
        ) -> Option<crate::libraries::ExternalCallableRealization>,
    ) -> Result<&BackendCallableFact, DependencyFactError> {
        Self::freeze_callable_in(&mut self.callables, identity, provider)
    }

    fn freeze_callable_in<'a>(
        declarations: &'a mut HashMap<ExternalCallableId, BackendCallableFact>,
        identity: ExternalCallableId,
        provider: &mut impl FnMut(
            ExternalCallableId,
        ) -> Option<crate::libraries::ExternalCallableRealization>,
    ) -> Result<&'a BackendCallableFact, DependencyFactError> {
        let fact = match declarations.entry(identity) {
            Entry::Occupied(fact) => fact.into_mut(),
            Entry::Vacant(slot) => {
                let realization =
                    provider(identity).ok_or(DependencyFactError::UnknownCallable(identity))?;
                let parameter_identities = realization.parameter_identities;
                let declaration_signature = realization.declaration_signature;
                let dependency_callable = realization.dependency_callable;
                let direct_c_function = realization.direct_c_function;
                let struct_member = realization.struct_member;
                let klib_body_companion_receiver = realization.klib_body_companion_receiver;
                let klib_body_type_parameters = realization.klib_body_type_parameters;
                let klib_body_declaration_modifiers = realization.klib_body_declaration_modifiers;
                let klib_body_class_contract = realization.klib_body_class_contract;
                let klib_body_accessor = realization.klib_body_accessor;
                let klib_body_vararg_index = realization.klib_body_vararg_index;
                let klib_body_parameter_defaults = realization.klib_body_parameter_defaults;
                let declares_parameter_defaults = realization.declares_parameter_defaults;
                let default_parameters = realization.default_parameters;
                let composable_parameters = realization.composable_parameters;
                let synthetic_parameters = realization.synthetic_parameters;
                let companion_extension = realization.companion_extension;
                let target_scheme = realization.target_scheme;
                let callable = realization.callable;
                let signature_polymorphic = callable.signature_polymorphic;
                let contract = callable.contract.clone();
                let annotations = callable.annotations.into_boxed_slice();
                slot.insert(BackendCallableFact {
                    name: callable.name,
                    klib_body_accessor,
                    physical_name: callable.physical_name,
                    reflection_name: callable.reflection_name,
                    physical_owner: callable.owner,
                    multifile_facade: callable.multifile_facade,
                    visibility: callable.visibility,
                    declaration_owner: realization.declaration_owner,
                    singleton_dispatch: None,
                    kind: realization.kind,
                    owner_is_interface: callable.owner_is_interface,
                    compiler_intrinsic: callable.compiler_intrinsic,
                    semantic_role: callable.semantic_role,
                    overridden_declarations: Box::new([]),
                    collection_barrier: callable.collection_barrier,
                    overridden_interface_slots: Box::new([]),
                    builtin_implementations: Box::new([]),
                    member_realization: callable.member_realization,
                    params: callable.params,
                    physical_params: callable.physical_params,
                    parameter_identities,
                    physical_parameter_plan: callable.physical_parameter_plan,
                    ret: callable.ret,
                    physical_ret: callable.physical_ret,
                    descriptor: callable.descriptor,
                    inline: callable.inline,
                    source_receiver: callable.source_receiver,
                    context_count: callable.context_count,
                    declared_params: callable.declared_params,
                    declared_ret: callable.declared_ret,
                    inline_modifiers: callable.inline_modifiers,
                    default_realization: callable.default_realization,
                    nonvirtual_realization: callable.nonvirtual_realization,
                    overridden_call_realizations: callable.overridden_call_realizations,
                    generic_sig: callable.generic_sig,
                    reified_type_parameter_ordinals: callable.reified_type_parameter_ordinals,
                    declaration_signature,
                    dependency_callable,
                    direct_c_function,
                    struct_member,
                    klib_body_companion_receiver,
                    klib_body_type_parameters,
                    klib_body_declaration_modifiers,
                    klib_body_class_contract,
                    klib_body_vararg_index,
                    klib_body_parameter_defaults,
                    declares_parameter_defaults,
                    default_parameters,
                    composable_parameters,
                    synthetic_parameters,
                    companion_extension,
                    klib_compiled_function_parameters: realization
                        .klib_compiled_function_parameters,
                    target_scheme,
                    annotations,
                    signature_polymorphic,
                    contract,
                })
            }
        };
        Ok(fact)
    }

    pub(crate) fn apply_zero_divisor_message(&mut self, message: Option<&'static str>) {
        use BackendCompilerIntrinsic::PrimitiveBinary;
        for fact in self.callables.values_mut() {
            if let Some(PrimitiveBinary(_, Some(check))) = &mut fact.compiler_intrinsic {
                *check = check.with_message(message);
            }
            if let MemberRealization::Intrinsic(PrimitiveBinary(_, Some(check))) =
                &mut fact.member_realization
            {
                *check = check.with_message(message);
            }
        }
    }

    /// The frame of the interface member at `slot`, where a serialized class member of this file's
    /// callables overrides it.
    pub fn overridden_interface_frame(&self, slot: &[u8]) -> Option<&InterfaceFrame> {
        self.interface_frames.get(slot)
    }

    /// The fact for a dependency callable identity this file's IR holds. `None` means the identity
    /// is not one of this file's.
    pub fn callable(&self, identity: ExternalCallableId) -> Option<&BackendCallableFact> {
        self.callables.get(&identity)
    }

    /// The frozen declaration fact for a dependency callable referenced by this file or by a
    /// sibling-file source superclass's override edges.
    pub fn callable_declaration(
        &self,
        identity: ExternalCallableId,
    ) -> Option<&BackendCallableFact> {
        self.callables
            .get(&identity)
            .or_else(|| self.superclass_override_declarations.get(&identity))
    }

    /// The holder decision frozen for the dependency default `identity` a class inherits through
    /// the direct superinterface `dispatch_interface`.
    pub fn inherited_default_holder(
        &self,
        identity: ExternalCallableId,
        dispatch_interface: TypeName,
    ) -> Option<&InheritedDefaultHolder> {
        self.inherited_default_holders
            .get(&(identity, dispatch_interface))
            .or_else(|| {
                self.sibling_inherited_default_holders
                    .get(&(identity, dispatch_interface))
            })
    }

    /// The position among external declarations of the one `identity` names, from whichever of
    /// this file's frozen tables holds it. An identity none holds orders by its provider number,
    /// after every declaration.
    pub fn declaration_order_of(&self, identity: ExternalCallableId) -> ExternalDeclarationOrder {
        self.callables
            .get(&identity)
            .or_else(|| self.superclass_override_declarations.get(&identity))
            .or_else(|| self.sam_declarations.get(&identity))
            .map_or(
                ExternalDeclarationOrder::ProviderLocal(identity.raw()),
                |callable| callable.declaration_order(identity),
            )
    }

    /// The source interface and dependency default of the first (in declaration order) inherited
    /// default no holder decision can serve, for a backend to decline with.
    pub fn first_source_intermediate_default(&self) -> Option<(ExternalCallableId, TypeName)> {
        self.inherited_default_holders
            .iter()
            .filter(|(_, holder)| matches!(holder, InheritedDefaultHolder::SourceIntermediate))
            .map(|(&(identity, interface), _)| (identity, interface))
            .min_by(|&(left, left_interface), &(right, right_interface)| {
                self.declaration_order_of(left)
                    .cmp(&self.declaration_order_of(right))
                    .then_with(|| left_interface.path_cmp(right_interface))
            })
    }

    /// A SAM declaration's frozen header, without selecting an executable dependency body.
    pub fn sam_declaration(&self, identity: ExternalCallableId) -> Option<&BackendCallableFact> {
        self.callables
            .get(&identity)
            .or_else(|| self.sam_declarations.get(&identity))
    }

    /// The dependency properties that store their value class's underlying value, by their
    /// getters' identity, as their providers normalized them.
    pub fn value_class_storage_properties(
        &self,
    ) -> impl Iterator<Item = crate::fir::ResolvedPropertyOverrideTarget> + '_ {
        self.properties
            .values()
            .filter(|property| property.declares_value_class_storage)
            .map(|property| crate::fir::ResolvedPropertyOverrideTarget::External(property.getter))
    }

    /// The fact for a dependency property identity this file's IR holds. `None` means the identity
    /// is not one of this file's.
    pub fn property(&self, identity: ExternalPropertyId) -> Option<&BackendPropertyFact> {
        self.properties.get(&identity)
    }
}
