//! Source availability of decoded JVM declarations.
//!
//! Binary-compatibility declarations remain in declaration-facing records, while ordinary lookup
//! withholds `@Deprecated(HIDDEN)` and declarations newer than the selected Kotlin API version.

use super::{
    classifier_facts, mapped_builtin_member_status, JvmLibraries, MappedBuiltinMemberStatus,
};
use crate::language_version::LanguageVersion;
use crate::libraries::{CallSig, LibraryMember};
use crate::types::{Ty, TypeName};

impl JvmLibraries {
    /// Select which `@SinceKotlin` declarations this compilation may call.
    /// The `-Xjsr305` settings Java declarations are read with.
    pub fn with_jsr305(mut self, settings: crate::jvm::jsr305::Jsr305Settings) -> Self {
        self.jsr305 = settings;
        self
    }

    pub fn with_api_version(mut self, api_version: LanguageVersion) -> Self {
        self.api_version = api_version;
        self.memos = Default::default();
        self
    }

    /// Whether `ConcurrentHashMap` and `ConcurrentSkipListMap` purely implement `ConcurrentMap`, as
    /// the language feature `ConcurrentMapPurelyImplemented` decides for this compilation.
    pub fn with_concurrent_map_purely_implemented(mut self, enabled: bool) -> Self {
        self.concurrent_map_purely_implemented = enabled;
        self.memos = Default::default();
        self
    }

    /// The settings that partition the shared classpath's normalized record caches.
    pub(super) fn class_view(&self) -> crate::jvm::classpath::versioned_records::ClassView {
        crate::jvm::classpath::versioned_records::ClassView {
            api_version: self.api_version,
            concurrent_map_purely_implemented: self.concurrent_map_purely_implemented,
        }
    }

    /// Both forms are absent from overload resolution. Kotlinc reports the missing callable as an
    /// unresolved reference and omits the receiver type when it was the applicable declaration.
    pub(super) fn hides_callable(
        &self,
        deprecated_hidden: bool,
        hidden_since: Option<LanguageVersion>,
        since_kotlin: Option<LanguageVersion>,
    ) -> bool {
        self.api_version
            .withholds_declaration(deprecated_hidden, hidden_since, since_kotlin)
    }

    pub(super) fn hides_function(&self, function: &crate::jvm::metadata::MetaFn) -> bool {
        self.function_hidden_at_api(function) || self.since_kotlin_withheld(function.since_kotlin())
    }

    pub(super) fn function_hidden_at_api(&self, function: &crate::jvm::metadata::MetaFn) -> bool {
        self.deprecated_hidden_at_api(function.deprecated_hidden(), function.hidden_since())
    }

    pub(in crate::jvm) fn property_hidden_at_api(
        &self,
        property: &crate::jvm::metadata::MetaProp,
    ) -> bool {
        self.hides_callable(
            property.deprecated_hidden,
            property.hidden_since,
            property.since_kotlin,
        )
    }

    pub(super) fn constructor_hidden_at_api(
        &self,
        constructor: &crate::jvm::metadata::MetaConstructor,
    ) -> bool {
        self.deprecated_hidden_at_api(constructor.deprecated_hidden, constructor.hidden_since)
    }

    pub(super) fn visible_constructor_params(
        &self,
        constructors: &[crate::jvm::metadata::MetaConstructor],
    ) -> Vec<crate::libraries::ParamList> {
        constructors
            .iter()
            .filter(|constructor| !self.constructor_hidden_at_api(constructor))
            .map(|constructor| constructor.params.clone())
            .collect()
    }

    pub(super) fn deprecated_hidden_at_api(
        &self,
        deprecated_hidden: bool,
        hidden_since: Option<LanguageVersion>,
    ) -> bool {
        deprecated_hidden || hidden_since.is_some_and(|since| since <= self.api_version)
    }

    /// Remove hidden properties while retaining the declaration name for import resolution.
    pub(super) fn withhold_hidden_declarations(
        &self,
        package: Option<TypeName>,
        name: &str,
        properties: &mut Vec<crate::libraries::PropertyInfo>,
    ) -> bool {
        let hidden_property = properties.iter().any(|property| property.deprecated_hidden);
        properties.retain(|property| !property.deprecated_hidden);
        let hidden_function = package.is_some_and(|package| {
            self.cp
                .package_facades_name(package)
                .into_iter()
                .any(|facade| {
                    self.cp.facade_declares_function(facade, name)
                        && self.cp.meta_functions_name(facade).iter().any(|function| {
                            function.kotlin_name == name
                                && self.function_hidden_at_api(function)
                                && !self.since_kotlin_withheld(function.since_kotlin())
                        })
                })
        });
        hidden_property || hidden_function
    }

    pub(super) fn since_kotlin_withheld(&self, since_kotlin: Option<LanguageVersion>) -> bool {
        since_kotlin.is_some_and(|since| since > self.api_version)
    }

    pub(super) fn note_api_withheld(&self, owner: TypeName, name: &str) {
        self.api_withheld
            .borrow_mut()
            .entry(owner)
            .or_default()
            .insert(name.to_string());
    }

    /// Names retained only for override/binary-compatibility matching on this classifier.
    pub(super) fn hidden_deprecated_callables(
        &self,
        internal: TypeName,
        class: &crate::jvm::classreader::ClassInfo,
        functions: &[crate::jvm::metadata::MetaFn],
        members: &[crate::libraries::LibraryMember],
        kotlin_scope_is_authoritative: bool,
    ) -> crate::fx_hash::HashSet<String> {
        let mut hidden = functions
            .iter()
            .filter(|declaration| {
                self.function_hidden_at_api(declaration)
                    && !self.since_kotlin_withheld(declaration.since_kotlin())
            })
            .map(|declaration| declaration.kotlin_name.clone())
            .collect::<crate::fx_hash::HashSet<_>>();
        hidden.extend(
            self.cp
                .class_members(class)
                .class_properties
                .iter()
                .filter(|property| self.property_hidden_at_api(property))
                .map(|property| property.name.clone()),
        );
        if kotlin_scope_is_authoritative {
            hidden.extend(
                members
                    .iter()
                    .filter(|member| {
                        mapped_builtin_member_status(internal, class.this_class, member)
                            == MappedBuiltinMemberStatus::DeprecatedHidden
                    })
                    .map(|member| member.name.clone()),
            );
        }
        hidden
    }

    /// Metadata constructors are semantic callables even when no public `<init>` has their source
    /// shape. That happens for a value class itself and for an ordinary class whose parameter is a
    /// value class: JVM storage replaces/hides the primary constructor and only marker overloads
    /// remain public. Publish every missing declaration here. Its empty opaque emit token says only
    /// "the provider has no direct physical method for this declaration"; the selected application
    /// is paired with the matching physical marker below resolution.
    pub(super) fn publish_metadata_only_constructors(
        &self,
        declarations: &[crate::jvm::metadata::MetaConstructor],
        class_type_parameters: &crate::types::TypeParameters<Vec<Vec<Ty>>>,
        internal_name: TypeName,
        constructors: &mut Vec<LibraryMember>,
    ) {
        for declaration in declarations {
            let signature = &declaration.params;
            let hidden = self.constructor_hidden_at_api(declaration);
            if signature.types.len() != signature.names.len()
                || signature.types.contains(&Ty::Error)
                || constructors.iter().any(|constructor| {
                    constructor.deprecated_hidden() == hidden
                        && constructor.params.len() == signature.types.len()
                        && constructor.call_sig.param_names == signature.names
                })
            {
                continue;
            }
            let mut constructor = LibraryMember::new(
                "<init>".to_string(),
                signature.types.clone(),
                Ty::obj_name(internal_name),
                String::new(),
            );
            constructor.owner = Some(internal_name);
            constructor.generic_sig = classifier_facts::classifier_constructor_generic_sig(
                class_type_parameters,
                internal_name,
                &constructor.params,
            );
            constructor.visibility = signature.visibility;
            constructor.set_deprecated_hidden(hidden);
            constructor.call_sig = CallSig::metadata_member(
                constructor.params.len(),
                signature.names.clone(),
                signature.defaults.to_vec(),
                signature.vararg,
            );
            constructors.insert(0, constructor);
        }
    }
}

/// Divide a classifier's constructors into those ordinary lookup withholds and those it sees.
pub(super) fn split_hidden_constructors(
    constructors: Vec<LibraryMember>,
) -> (Vec<LibraryMember>, Vec<LibraryMember>) {
    constructors
        .into_iter()
        .partition(LibraryMember::deprecated_hidden)
}
