use super::*;

impl SymbolSource for JvmLibraries {
    fn builtin_implementation_memo(
        &self,
    ) -> Option<&crate::symbol_source::BuiltinImplementationMemo> {
        Some(
            &self
                .function_kinds
                .memos(&self.memos)
                .builtin_implementations,
        )
    }

    fn hierarchy_member_memo(&self) -> Option<&crate::symbol_source::HierarchyMemberMemo> {
        Some(&self.function_kinds.memos(&self.memos).hierarchy_members)
    }

    fn classifier_declaration_name(
        &self,
        declaration: crate::libraries::ClassifierDeclarationKey,
    ) -> Option<Option<crate::types::ClassifierDeclarationName>> {
        use crate::libraries::ClassifierDeclarationKey as Key;
        match declaration {
            Key::TypeAlias(identity) => self
                .cp
                .type_alias_expansion(identity)
                .map(|alias| alias.declaration_name.as_deref().cloned()),
            Key::Ordinary(identity) => {
                let canonical = self
                    .cp
                    .builtin_classifier_name(identity)
                    .unwrap_or(identity);
                self.builtins_customizer
                    .customize(canonical, self.build_library_type(canonical))
                    .map(|record| record.declaration_name)
                    .or_else(|| {
                        self.optional_annotations
                            .classifier(identity)
                            .map(|record| record.declaration_name.clone())
                    })
            }
        }
    }

    /// Both answered by the classpath, which is where this provider interned them.
    fn external_callable(
        &self,
        identity: crate::fir::ExternalCallableId,
    ) -> Option<crate::libraries::ExternalCallableRealization> {
        self.cp.external_callable(identity)
    }

    fn republished_default_holder(
        &self,
        dispatch_interface: TypeName,
        identity: crate::fir::ExternalCallableId,
    ) -> Option<crate::libraries::NonvirtualCallRealization> {
        let declaration = self.cp.external_callable(identity)?;
        super::interface_holders::republished_holder_method(
            &self.cp,
            dispatch_interface,
            declaration.callable.physical_name(),
            &declaration.callable.descriptor,
        )
        .map(|holder| *holder)
    }

    fn external_property(
        &self,
        identity: crate::fir::ExternalPropertyId,
    ) -> Option<crate::libraries::ExternalPropertyRealization> {
        self.cp.external_property(identity)
    }

    fn package_exists(&self, parent: TypeName, name: &str) -> bool {
        JvmLibraries::package_exists(self, parent, name)
    }

    fn symbols(
        &self,
        namespace: SymbolNamespace,
        name: &str,
    ) -> std::sync::Arc<crate::libraries::ResolvedSymbols> {
        self.function_kinds.symbols(namespace, name, || {
            JvmLibraries::symbols(self, namespace, name)
        })
    }

    fn classifier_symbols(
        &self,
        namespace: SymbolNamespace,
        name: &str,
    ) -> std::sync::Arc<crate::libraries::ClassifierFacet> {
        self.function_kinds.facet(namespace, name, || {
            self.classifier_facet_record(namespace, name)
        })
    }

    fn declared_classifier(&self, internal: TypeName) -> Option<std::sync::Arc<LibraryType>> {
        self.function_kinds
            .classifier(internal, || self.declared_classifier_record(internal))
    }

    fn api_withheld_callable(&self, owner: TypeName, name: &str) -> bool {
        self.api_withheld
            .borrow()
            .get(&owner)
            .is_some_and(|names| names.contains(name))
    }
    /// Kotlin/JVM compiles a subclass's use of a protected companion member through the
    /// superclass, so only a member that is also a static member of it is supported: one
    /// declared `@JvmStatic`, `@JvmField` or `const` in this compilation, or one the compiled
    /// superclass carries as a static field or method.
    fn companion_protected_member_exposure(
        &self,
        member: crate::symbol_source::CompanionMember<'_>,
    ) -> Option<bool> {
        use crate::libraries::ExternalCallableKind;
        use crate::symbol_source::CompanionMemberDeclaration;
        let exposed = match member.declaration {
            CompanionMemberDeclaration::Source {
                annotations,
                is_const,
            } => {
                (member.fields_exposed && is_const)
                    || annotations.iter().any(|annotation| {
                        annotation.matches("kotlin/jvm/JvmStatic")
                            || (member.fields_exposed && annotation.matches("kotlin/jvm/JvmField"))
                    })
            }
            CompanionMemberDeclaration::Dependency(identity) => {
                let realization = self.cp.external_callable(identity)?;
                match realization.kind {
                    ExternalCallableKind::StaticFieldRead
                    | ExternalCallableKind::StaticFieldWrite => {
                        member.fields_exposed && realization.callable.owner == member.outer
                    }
                    _ => self
                        .cp
                        .has_static_companion_bridge(member.outer, &realization.callable),
                }
            }
        };
        Some(exposed)
    }

    fn platform_flexible_upper_bound(&self, lower: Ty) -> Ty {
        crate::jvm::jvm_class_map::platform_flexible_upper_bound(lower)
    }

    fn generated_serializer_singleton(&self, classifier: TypeName) -> Option<TypeName> {
        classifier_facts::generated_serializer_singleton(self, classifier)
    }

    fn serializable_class_elements(
        &self,
        classifier: TypeName,
    ) -> Option<crate::types::SerializableClassElements> {
        classifier_facts::serializable_class_elements(self, classifier)
    }

    fn enum_entries(&self, classifier: TypeName) -> Option<Vec<crate::types::EnumEntryFacts>> {
        classifier_facts::enum_entries(self, classifier)
    }
}

#[cfg(test)]
mod tests;

/// The worker threads of one compilation query one provider.
const _: fn() = || {
    fn shared_between_threads<T: Send + Sync>() {}
    shared_between_threads::<JvmLibraries>();
};

impl JvmLibraries {
    /// [`SymbolSource::classifier_symbols`] as the shared record caches hold it.
    pub(super) fn classifier_facet_record(
        &self,
        namespace: SymbolNamespace,
        name: &str,
    ) -> std::sync::Arc<crate::libraries::ClassifierFacet> {
        if let Some(cached) = self
            .cp
            .cached_classifier_facet(self.class_view(), namespace, name)
        {
            return cached;
        }
        // A full record already composed for this key carries the same facet.
        if let Some(record) = self.cp.cached_symbols(self.class_view(), namespace, name) {
            return std::sync::Arc::new(record.classifier_facet());
        }
        let facet = self.classifier_facet(namespace, name);
        self.cp
            .memoize_classifier_facet(self.class_view(), namespace, name, facet)
    }

    /// [`SymbolSource::declared_classifier`] as the shared record caches hold it.
    fn declared_classifier_record(
        &self,
        internal: TypeName,
    ) -> Option<std::sync::Arc<LibraryType>> {
        if let Some(cached) = self
            .cp
            .cached_declared_classifier(self.class_view(), internal)
        {
            return cached;
        }
        let (namespace, name) = SymbolNamespace::classifier_key(internal);
        // What the shared cache keeps is the record, not this compilation's view of it.
        let facet = self.classifier_facet_record(namespace, name);
        let declared = facet.declared_at(internal);
        self.cp
            .memoize_declared_classifier(self.class_view(), internal, declared.clone());
        declared
    }
}
