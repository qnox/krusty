//! Stable dependency identities for the core provider's declarations.
//!
//! The core provider ([`super::EmptySymbolSource`]) publishes real declarations: `Any`'s members,
//! `String.length`, `Array.size`, `Enum.name`, and the few callables beside them. Checked FIR
//! carries every selected dependency declaration as an opaque [`ExternalCallableId`], so this
//! provider assigns one to each declaration it publishes, exactly as a classpath or KLIB provider
//! does, and answers for it at the backend boundary. Without an identity a selection of one of
//! these declarations could only travel as a special operation, which is what FIR must not hold.
//!
//! The provider itself is stateless and rebuilds a declaration on every query, so its registry is
//! shared by the process: the same declaration key always receives the same identity, and an
//! identity is only ever answered by this provider.

use std::sync::{LazyLock, Mutex};

use crate::fir::{ExternalCallableId, ExternalPropertyId};
use crate::fx_hash::HashMap;
use crate::types::{SemanticCallableOwner, Ty, TypeName};

use super::{
    Callables, ExternalCallableKind, ExternalCallableRealization, ExternalPropertyRealization,
    FnKind, LibraryCallable, LibraryType, PropKind, PropertyInfo,
};

/// The exact declaration a core identity names: its owner, physical shape, kind, and the
/// semantic namespace that declares it.
#[derive(Clone, Debug, Eq, Hash, PartialEq)]
struct CoreCallableKey {
    owner: TypeName,
    name: String,
    physical_params: Vec<Ty>,
    physical_ret: Ty,
    kind: ExternalCallableKind,
    declaration_owner: Option<SemanticCallableOwner>,
}

#[derive(Default)]
struct CoreRegistry {
    callables: Vec<ExternalCallableRealization>,
    callable_ids: HashMap<CoreCallableKey, ExternalCallableId>,
    properties: Vec<ExternalPropertyRealization>,
    property_ids: HashMap<(ExternalCallableId, Option<ExternalCallableId>), ExternalPropertyId>,
}

static REGISTRY: LazyLock<Mutex<CoreRegistry>> = LazyLock::new(Mutex::default);

fn registry() -> std::sync::MutexGuard<'static, CoreRegistry> {
    REGISTRY
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

impl CoreRegistry {
    fn callable(
        &mut self,
        callable: &LibraryCallable,
        kind: ExternalCallableKind,
        declaration_owner: Option<SemanticCallableOwner>,
        parameter_identities: Box<[crate::fir::ResolvedParameterIdentity]>,
        declares_parameter_defaults: bool,
    ) -> ExternalCallableId {
        let key = CoreCallableKey {
            owner: callable.owner,
            name: callable.physical_name().to_string(),
            physical_params: callable.physical_params.to_vec(),
            physical_ret: callable.physical_ret,
            kind,
            declaration_owner,
        };
        if let Some(identity) = self.callable_ids.get(&key) {
            return *identity;
        }
        let identity = ExternalCallableId::from_raw(
            u32::try_from(self.callables.len())
                .expect("the core provider declares fewer than u32::MAX callables"),
        );
        let mut stored = callable.clone();
        stored.external_identity = Some(identity);
        stored.declaration_owner = declaration_owner;
        self.callables.push(ExternalCallableRealization {
            callable: stored,
            kind,
            declaration_owner,
            parameter_identities,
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
            declares_parameter_defaults,
            default_parameters: Default::default(),
            composable_parameters: Default::default(),
            synthetic_parameters: Default::default(),
            klib_compiled_function_parameters: None,
            target_scheme: None,
            companion_extension: false,
        });
        self.callable_ids.insert(key, identity);
        identity
    }

    fn property(
        &mut self,
        name: &str,
        getter: ExternalCallableId,
        setter: Option<ExternalCallableId>,
        compile_time_constant: Option<super::LibraryConst>,
    ) -> ExternalPropertyId {
        if let Some(identity) = self.property_ids.get(&(getter, setter)) {
            return *identity;
        }
        let identity = ExternalPropertyId::from_raw(
            u32::try_from(self.properties.len())
                .expect("the core provider declares fewer than u32::MAX properties"),
        );
        self.properties.push(ExternalPropertyRealization {
            name: name.to_string(),
            getter,
            setter,
            declares_value_class_storage: false,
            compile_time_constant,
        });
        // The accessors' own realizations name the property they belong to, as the accessors
        // the provider publishes do.
        for accessor in std::iter::once(getter).chain(setter) {
            self.callables[accessor.raw() as usize]
                .callable
                .external_property_identity = Some(identity);
        }
        self.property_ids.insert((getter, setter), identity);
        identity
    }
}

fn callable_kind(kind: FnKind) -> ExternalCallableKind {
    match kind {
        FnKind::TopLevel => ExternalCallableKind::TopLevel,
        FnKind::Extension => ExternalCallableKind::Extension,
        FnKind::Member => ExternalCallableKind::Member,
    }
}

fn property_kind(kind: PropKind) -> ExternalCallableKind {
    match kind {
        PropKind::TopLevel => ExternalCallableKind::TopLevel,
        PropKind::Extension => ExternalCallableKind::Extension,
        PropKind::Member | PropKind::MemberExtension => ExternalCallableKind::Member,
    }
}

fn register_property(
    registry: &mut CoreRegistry,
    property: &mut PropertyInfo,
    declaration_owner: SemanticCallableOwner,
) {
    let kind = property_kind(property.kind);
    let owner = Some(declaration_owner);
    let getter_identities = property.physical_getter_parameter_identities();
    let setter_identities = property.physical_setter_parameter_identities();
    let getter = registry.callable(&property.getter, kind, owner, getter_identities, false);
    property.getter.external_identity = Some(getter);
    property.getter.declaration_owner = owner;
    let setter = property.setter.as_mut().map(|setter| {
        let identity = registry.callable(
            setter,
            kind,
            owner,
            setter_identities.unwrap_or_default(),
            false,
        );
        setter.external_identity = Some(identity);
        setter.declaration_owner = owner;
        identity
    });
    let identity = registry.property(
        &property.name,
        getter,
        setter,
        property.compile_time_constant.clone(),
    );
    property.getter.external_property_identity = Some(identity);
    if let Some(setter) = &mut property.setter {
        setter.external_property_identity = Some(identity);
    }
}

fn register_callables(
    registry: &mut CoreRegistry,
    callables: Callables,
    declaration_owner: SemanticCallableOwner,
) -> Callables {
    let (mut functions, mut properties) = callables.into_parts();
    for function in &mut functions.overloads {
        let owner = Some(declaration_owner);
        let identity = registry.callable(
            &function.callable,
            callable_kind(function.kind),
            owner,
            function.physical_parameter_identities().unwrap_or_default(),
            function.call_sig.param_defaults.contains(&true),
        );
        function.callable.external_identity = Some(identity);
        function.callable.declaration_owner = owner;
    }
    for property in &mut properties.overloads {
        register_property(registry, property, declaration_owner);
    }
    Callables::from_parts(functions, properties)
}

/// Assign identities to the callables a core package declares.
pub(super) fn register_package_callables(package: TypeName, callables: Callables) -> Callables {
    register_callables(
        &mut registry(),
        callables,
        SemanticCallableOwner::Package(package),
    )
}

/// Assign identities to every callable a core classifier declares.
pub(super) fn register_classifier(classifier: &mut LibraryType, internal: TypeName) {
    let mut registry = registry();
    let owner = SemanticCallableOwner::Classifier(internal);
    for callables in classifier.declared_callables.values_mut() {
        *callables = register_callables(&mut registry, std::mem::take(callables), owner);
    }
}

/// The realization of a core declaration this provider identified.
pub(super) fn external_callable(
    identity: ExternalCallableId,
) -> Option<ExternalCallableRealization> {
    registry().callables.get(identity.raw() as usize).cloned()
}

/// The property a core identity names.
pub(super) fn external_property(
    identity: ExternalPropertyId,
) -> Option<ExternalPropertyRealization> {
    registry().properties.get(identity.raw() as usize).cloned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn core_callable_realization_retains_its_declarations_parameter_defaults() {
        for (defaults, declares_default) in [
            (vec![false, false], false),
            (vec![true, false], true),
            (vec![false, true], true),
        ] {
            let mut registry = CoreRegistry::default();
            let mut function = super::super::FunctionInfo::plain(
                FnKind::TopLevel,
                None,
                LibraryCallable::library(
                    "example/Library",
                    "value",
                    vec![Ty::Int, Ty::Int],
                    Ty::Int,
                    Ty::Int,
                    "(II)I",
                ),
            );
            function.call_sig.param_defaults = defaults.into();
            let declarations = register_callables(
                &mut registry,
                Callables::Functions(super::super::FunctionSet {
                    overloads: vec![function],
                }),
                SemanticCallableOwner::Package(crate::types::type_name("example")),
            );
            let identity = declarations.functions()[0]
                .callable
                .external_identity
                .unwrap();
            assert_eq!(
                registry.callables[identity.raw() as usize].declares_parameter_defaults,
                declares_default
            );
            assert_eq!(
                &*registry.callables[identity.raw() as usize].parameter_identities,
                &[
                    crate::fir::ResolvedParameterIdentity::Unnamed { ordinal: 0 },
                    crate::fir::ResolvedParameterIdentity::Unnamed { ordinal: 1 },
                ]
            );
        }
    }

    #[test]
    fn core_callable_realization_retains_named_parameter_identities() {
        let mut registry = CoreRegistry::default();
        let mut function = super::super::FunctionInfo::plain(
            FnKind::Member,
            Some(Ty::obj("kotlin/CharSequence")),
            LibraryCallable::library(
                "kotlin/CharSequence",
                "subSequence",
                vec![Ty::Int, Ty::Int],
                Ty::obj("kotlin/CharSequence"),
                Ty::obj("kotlin/CharSequence"),
                "(II)Ljava/lang/CharSequence;",
            ),
        );
        function.call_sig = super::super::CallSig::metadata_member(
            2,
            vec!["startIndex".to_string(), "endIndex".to_string()],
            Vec::new(),
            None,
        );
        let declarations = register_callables(
            &mut registry,
            Callables::Functions(super::super::FunctionSet {
                overloads: vec![function],
            }),
            SemanticCallableOwner::Classifier(crate::types::type_name("kotlin/CharSequence")),
        );
        let identity = declarations.functions()[0]
            .callable
            .external_identity
            .unwrap();
        assert_eq!(
            &*registry.callables[identity.raw() as usize].parameter_identities,
            &[
                crate::fir::ResolvedParameterIdentity::Source("startIndex".into()),
                crate::fir::ResolvedParameterIdentity::Source("endIndex".into()),
            ]
        );
    }
}
