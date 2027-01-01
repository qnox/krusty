//! Provider identities of published declarations, interned by their exact `IdSignature`.

use crate::fx_hash::HashMap;

use super::declaration_signatures::{LoadedFunction, LoadedProperty};
use crate::fir::{ExternalCallableId, ExternalPropertyId, ResolvedParameterIdentity};
use crate::language_version::LanguageVersion;
use crate::libraries::{
    ExternalCallableKind, ExternalCallableRealization, ExternalPropertyRealization, FnKind,
    FunctionInfo, KlibBodyCompanionReceiver, KlibBodyDeclarationModifiers,
    KlibDeclarationSignature, KlibDependencyCallable, LibraryCallable, LibraryMember, PropertyInfo,
};
use crate::metadata::id_signature::KlibPublicIdSignature;
use crate::types::{SemanticCallableOwner, Ty, TypeName};
use crate::worker_cells::SharedCell;

#[derive(Default)]
struct BodyContract {
    vararg_index: Option<usize>,
    parameter_defaults: Option<crate::libraries::ParamFlags>,
    companion_receiver: Option<KlibBodyCompanionReceiver>,
    type_parameters: Box<[crate::types::Ty]>,
    declaration_modifiers: Option<KlibBodyDeclarationModifiers>,
    compiled_parameters: Option<std::sync::Arc<crate::libraries::KlibCompiledFunctionParameters>>,
}

/// The declaration recorded the first time a signature is published.
struct PublishedDeclaration<'a> {
    signature: KlibDeclarationSignature,
    kind: ExternalCallableKind,
    parameters: &'a [ResolvedParameterIdentity],
    internal_friend: bool,
    module: Option<&'a str>,
    body: BodyContract,
    direct_c_function: Option<crate::libraries::DirectCFunction>,
    /// The parameters the declaration's compiled entry takes after its source parameters.
    synthetic_parameters: Box<[Ty]>,
    /// The applier scheme the plugin recorded on the compiled declaration.
    target_scheme: Option<Box<str>>,
    /// Per logical parameter, whether its declared type is a `@Composable` function type.
    composable_parameters: crate::libraries::ParamFlags,
    struct_member: Option<crate::libraries::CStructMember>,
}

/// One identity per exact declaration signature. The signature, not a spelling or a parameter
/// tuple, decides whether two candidates are the same declaration.
#[derive(Default)]
pub(super) struct ExternalIdentities {
    /// API level of the compilation these identities are published for. It withholds a property
    /// whose `@SinceKotlin` is newer, the same gate a function uses.
    api_version: LanguageVersion,
    realizations: SharedCell<Vec<ExternalCallableRealization>>,
    /// Parallel to `realizations`: the declaring KLIB is a friend of this compilation.
    internal_friends: SharedCell<Vec<bool>>,
    by_signature:
        SharedCell<HashMap<(Option<String>, KlibDeclarationSignature), ExternalCallableId>>,
    /// Opaque identities for compiler-owned language declarations that have no serialized KLIB
    /// declaration, keyed by the exact language classifier which owns them.
    language_invokes: SharedCell<HashMap<TypeName, ExternalCallableId>>,
    properties: SharedCell<Vec<ExternalPropertyRealization>>,
    properties_by_signature:
        SharedCell<HashMap<(Option<String>, KlibPublicIdSignature), ExternalPropertyId>>,
}

impl ExternalIdentities {
    pub(super) fn api_version(&self) -> LanguageVersion {
        self.api_version
    }

    pub(super) fn set_api_version(&mut self, api_version: LanguageVersion) {
        self.api_version = api_version;
    }

    /// Publish the synthetic `invoke` declaration of an exact language-owned `FunctionN` or
    /// `SuspendFunctionN` classifier. These declarations have an FIR identity for override edges,
    /// but no KLIB signature or dependency body.
    pub(super) fn assign_language_invoke(&self, owner: TypeName, function: &mut FunctionInfo) {
        assert_eq!(function.callable.name, "invoke");
        assert_eq!(
            function.callable.semantic_role,
            Some(crate::types::SemanticCallRole::KotlinFunctionInvoke)
        );
        function.callable.declaration_owner = Some(SemanticCallableOwner::Classifier(owner));
        // The realization table is held across the lookup, so two threads that publish one
        // declaration agree on its identity.
        let mut realizations = self.realizations.borrow_mut();
        if let Some(identity) = self.language_invokes.borrow().get(&owner).copied() {
            function.callable.external_identity = Some(identity);
            return;
        }
        let identity = ExternalCallableId::from_raw(
            u32::try_from(realizations.len())
                .expect("too many external callable declarations for packed FIR identity"),
        );
        function.callable.external_identity = Some(identity);
        self.internal_friends.borrow_mut().push(false);
        realizations.push(ExternalCallableRealization {
            callable: function.callable.clone(),
            kind: ExternalCallableKind::Member,
            declaration_owner: Some(SemanticCallableOwner::Classifier(owner)),
            parameter_identities: function.call_sig.parameter_identities.as_slice().into(),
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
            companion_extension: false,
        });
        self.language_invokes.borrow_mut().insert(owner, identity);
    }

    /// Give a normalized function the identity of its declaration, publishing the declaration's
    /// realization, of shape `kind`, the first time its signature is seen.
    pub(super) fn assign_function(
        &self,
        loaded: &LoadedFunction,
        kind: ExternalCallableKind,
        enclosing: &crate::libraries::EnclosingBounds,
        function: &mut FunctionInfo,
    ) {
        let companion_receiver = function
            .associated_classifier
            .filter(|_| loaded.declaration.receiver.is_some())
            .map(KlibBodyCompanionReceiver::new);
        self.assign_callable(
            PublishedDeclaration {
                signature: match loaded.file_local {
                    Some((file, slot)) => KlibDeclarationSignature::FileLocal { file, slot },
                    None => KlibDeclarationSignature::Public(loaded.signature.clone()),
                },
                kind,
                parameters: &loaded.parameters.physical,
                internal_friend: loaded.internal_friend,
                module: loaded.module.as_deref(),
                body: BodyContract {
                    compiled_parameters: loaded.compiled_parameters.clone(),
                    vararg_index: function.call_sig.vararg_index.map(|index| {
                        index
                            + usize::from(
                                function.callable.source_receiver.is_some()
                                    && index >= function.callable.context_count,
                            )
                    }),
                    companion_receiver,
                    parameter_defaults: Some(function.call_sig.param_defaults),
                    declaration_modifiers: Some(KlibBodyDeclarationModifiers::function(
                        &loaded.declaration,
                    )),
                    type_parameters: crate::libraries::declared_formal_types(
                        &loaded.declaration.formals,
                        enclosing,
                        &loaded.type_parameters,
                    ),
                },
                direct_c_function: loaded.direct_c_function.clone(),
                synthetic_parameters: loaded.synthetic_parameters.clone(),
                target_scheme: loaded.target_scheme.clone(),
                composable_parameters: function.call_sig.composable_params,
                struct_member: None,
            },
            &mut function.callable,
        );
    }

    /// Give a normalized property and each of its accessors the identity of its declaration. Each
    /// accessor realizes its own accessor signature, as a function of shape `kind`; the property
    /// realization joins the two accessor identities.
    pub(super) fn assign_property(
        &self,
        loaded: &LoadedProperty,
        kind: ExternalCallableKind,
        enclosing: &crate::libraries::EnclosingBounds,
        property: &mut PropertyInfo,
    ) {
        let companion_receiver = property
            .associated_classifier
            .filter(|_| loaded.declaration.receiver.is_some())
            .map(KlibBodyCompanionReceiver::new);
        self.assign_callable(
            PublishedDeclaration {
                signature: KlibDeclarationSignature::Accessor(loaded.getter.clone()),
                kind,
                parameters: &loaded.parameters.getter,
                internal_friend: loaded.internal_friend,
                module: loaded.module.as_deref(),
                body: BodyContract {
                    vararg_index: None,
                    compiled_parameters: loaded.compiled_getter.clone(),
                    companion_receiver: companion_receiver.clone(),
                    parameter_defaults: None,
                    declaration_modifiers: Some(KlibBodyDeclarationModifiers::accessor(
                        &loaded.declaration,
                        &loaded.declaration.getter_modifiers,
                    )),
                    type_parameters: crate::libraries::declared_formal_types(
                        &loaded.declaration.formals,
                        enclosing,
                        &loaded.type_parameters,
                    ),
                },
                direct_c_function: loaded.getter_dereference.clone(),
                synthetic_parameters: Box::default(),
                target_scheme: None,
                composable_parameters: Default::default(),
                struct_member: loaded.getter_member,
            },
            &mut property.getter,
        );
        if let Some(setter) = &mut property.setter {
            let signature = loaded
                .setter
                .clone()
                .expect("a normalized setter is a loaded `var` setter");
            let parameters = loaded
                .parameters
                .setter
                .as_deref()
                .expect("a loaded `var` has setter parameter identities");
            self.assign_callable(
                PublishedDeclaration {
                    signature: KlibDeclarationSignature::Accessor(signature),
                    kind,
                    parameters,
                    internal_friend: loaded.internal_friend,
                    module: loaded.module.as_deref(),
                    body: BodyContract {
                        vararg_index: None,
                        compiled_parameters: loaded.compiled_setter.clone(),
                        companion_receiver,
                        parameter_defaults: None,
                        declaration_modifiers: Some(KlibBodyDeclarationModifiers::accessor(
                            &loaded.declaration,
                            &loaded.declaration.setter_modifiers,
                        )),
                        type_parameters: crate::libraries::declared_formal_types(
                            &loaded.declaration.formals,
                            enclosing,
                            &loaded.type_parameters,
                        ),
                    },
                    direct_c_function: None,
                    synthetic_parameters: Box::default(),
                    target_scheme: None,
                    composable_parameters: Default::default(),
                    struct_member: loaded.setter_member,
                },
                setter,
            );
        }
        let identity = self.intern_property(loaded, property);
        // Each accessor's realization names its property, as the published accessor does.
        let mut realizations = self.realizations.borrow_mut();
        for (accessor, role) in std::iter::once((
            &mut property.getter,
            crate::libraries::KlibAccessorRole::Getter,
        ))
        .chain(
            property
                .setter
                .as_deref_mut()
                .map(|setter| (setter, crate::libraries::KlibAccessorRole::Setter)),
        ) {
            accessor.external_property_identity = Some(identity);
            if let Some(realization) = accessor
                .external_identity
                .and_then(|accessor| realizations.get_mut(accessor.raw() as usize))
            {
                realization.callable.external_property_identity = Some(identity);
                realization.klib_body_accessor = Some(crate::libraries::KlibBodyAccessor {
                    property: identity,
                    role,
                    name: property.name.clone().into_boxed_str(),
                });
            }
        }
    }

    /// Give a normalized constructor of `owner` the identity of its declaration.
    pub(super) fn assign_constructor(
        &self,
        signature: &KlibPublicIdSignature,
        parameters: &[ResolvedParameterIdentity],
        owner: TypeName,
        internal_friend: bool,
        module: Option<&str>,
        constructor: &mut LibraryMember,
    ) {
        let mut callable = LibraryCallable::constructor(owner, constructor);
        callable.declaration_owner = Some(SemanticCallableOwner::Classifier(owner));
        self.assign_callable(
            PublishedDeclaration {
                signature: KlibDeclarationSignature::Public(signature.clone()),
                kind: ExternalCallableKind::Constructor,
                parameters,
                internal_friend,
                module,
                body: BodyContract {
                    vararg_index: constructor.call_sig.vararg_index,
                    parameter_defaults: Some(if constructor.call_sig.param_defaults.is_empty() {
                        crate::libraries::ParamFlags::repeat(false, constructor.params.len())
                    } else {
                        constructor.call_sig.param_defaults
                    }),
                    ..Default::default()
                },
                direct_c_function: None,
                synthetic_parameters: Box::default(),
                target_scheme: None,
                composable_parameters: Default::default(),
                struct_member: None,
            },
            &mut callable,
        );
        constructor.external_identity = callable.external_identity;
    }

    /// Give a member `owner` declares implicitly, and that is named through `owner` with no value
    /// operand (an enum class's `values`, `valueOf`, or `entries` getter), the identity of its
    /// declaration.
    pub(super) fn assign_classifier_member(
        &self,
        signature: KlibDeclarationSignature,
        parameters: &[ResolvedParameterIdentity],
        owner: TypeName,
        internal_friend: bool,
        module: Option<&str>,
        member: &mut LibraryMember,
    ) {
        let mut callable =
            FunctionInfo::classifier_member(FnKind::TopLevel, owner, member.clone()).callable;
        callable.declaration_owner = Some(SemanticCallableOwner::Classifier(owner));
        self.assign_callable(
            PublishedDeclaration {
                signature,
                kind: ExternalCallableKind::TopLevel,
                parameters,
                internal_friend,
                module,
                body: BodyContract::default(),
                direct_c_function: None,
                synthetic_parameters: Box::default(),
                target_scheme: None,
                composable_parameters: Default::default(),
                struct_member: None,
            },
            &mut callable,
        );
        member.external_identity = callable.external_identity;
        member.declaration_owner = callable.declaration_owner;
    }

    fn intern_property(
        &self,
        loaded: &LoadedProperty,
        property: &PropertyInfo,
    ) -> ExternalPropertyId {
        let mut properties = self.properties.borrow_mut();
        if let Some(identity) = self
            .properties_by_signature
            .borrow()
            .get(&(loaded.module.clone(), loaded.signature.clone()))
            .copied()
        {
            return identity;
        }
        let identity = ExternalPropertyId::from_raw(
            u32::try_from(properties.len())
                .expect("too many external property declarations for packed FIR identity"),
        );
        properties.push(ExternalPropertyRealization {
            name: property.name.clone(),
            getter: property
                .getter
                .external_identity
                .expect("a published property's getter has its identity"),
            setter: property
                .setter
                .as_ref()
                .and_then(|setter| setter.external_identity),
            declares_value_class_storage: false,
            compile_time_constant: property.compile_time_constant.clone(),
        });
        self.properties_by_signature
            .borrow_mut()
            .insert((loaded.module.clone(), loaded.signature.clone()), identity);
        identity
    }

    fn assign_callable(&self, published: PublishedDeclaration<'_>, callable: &mut LibraryCallable) {
        let PublishedDeclaration {
            signature,
            kind,
            parameters,
            internal_friend,
            module,
            body,
            direct_c_function,
            synthetic_parameters,
            target_scheme,
            composable_parameters,
            struct_member,
        } = published;
        let key = (module.map(str::to_owned), signature.clone());
        let mut realizations = self.realizations.borrow_mut();
        if let Some(identity) = self.by_signature.borrow().get(&key).copied() {
            callable.external_identity = Some(identity);
            if internal_friend {
                if let Some(friend) = self
                    .internal_friends
                    .borrow_mut()
                    .get_mut(identity.raw() as usize)
                {
                    *friend = true;
                }
            }
            return;
        }
        let identity = ExternalCallableId::from_raw(
            u32::try_from(realizations.len())
                .expect("too many external callable declarations for packed FIR identity"),
        );
        callable.external_identity = Some(identity);
        self.internal_friends.borrow_mut().push(internal_friend);
        realizations.push(ExternalCallableRealization {
            callable: callable.clone(),
            kind,
            declaration_owner: callable.declaration_owner,
            parameter_identities: parameters.into(),
            declaration_signature: Some(signature.clone()),
            dependency_callable: module.map(|module| KlibDependencyCallable {
                module: module.to_owned(),
                declaration: signature,
            }),
            direct_c_function,
            struct_member,
            klib_body_companion_receiver: body.companion_receiver,
            klib_body_type_parameters: body.type_parameters,
            klib_body_declaration_modifiers: body.declaration_modifiers,
            klib_compiled_function_parameters: body.compiled_parameters,
            klib_body_class_contract: None,
            klib_body_accessor: None,
            klib_body_vararg_index: body.vararg_index,
            klib_body_parameter_defaults: body.parameter_defaults,
            declares_parameter_defaults: body
                .parameter_defaults
                .is_some_and(|defaults| defaults.as_slice().contains(&true)),
            default_parameters: body.parameter_defaults.unwrap_or_default(),
            composable_parameters,
            synthetic_parameters,
            target_scheme,
            companion_extension: false,
        });
        self.by_signature.borrow_mut().insert(key, identity);
    }

    pub(super) fn realization(
        &self,
        identity: ExternalCallableId,
    ) -> Option<ExternalCallableRealization> {
        self.realizations
            .borrow()
            .get(identity.raw() as usize)
            .cloned()
    }

    pub(super) fn property(
        &self,
        identity: ExternalPropertyId,
    ) -> Option<ExternalPropertyRealization> {
        self.properties
            .borrow()
            .get(identity.raw() as usize)
            .cloned()
    }

    pub(super) fn internal_friend(&self, identity: ExternalCallableId) -> bool {
        self.internal_friends
            .borrow()
            .get(identity.raw() as usize)
            .copied()
            .unwrap_or(false)
    }
}
