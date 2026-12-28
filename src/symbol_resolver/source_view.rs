//! The resolver's declaration federation, with memoization represented as a complete state.

use super::{FunctionImportScope, FunctionScopeRef, SymbolResolver};
use crate::libraries::{ResolvedSymbols, SemanticPlatform};
use crate::symbol_source::{
    CachedCompositeSource, CompositeSource, SymbolNamespace, SymbolQueryCache, SymbolSource,
};
use crate::types::{Ty, TypeName};

/// A resolver either reads its federation directly or through a caller-owned memo. Keeping the two
/// states explicit means a `CachedCompositeSource` can never exist without the cache its name and
/// invariants promise.
pub(super) enum ResolverSource<'a> {
    Direct(CompositeSource<'a>),
    Memoized(CachedCompositeSource<'a>),
}

impl<'a> ResolverSource<'a> {
    pub(super) fn direct(children: Vec<&'a dyn SymbolSource>) -> Self {
        Self::Direct(CompositeSource::new(children))
    }

    pub(super) fn with_numeric_classes(self, enabled: bool) -> Self {
        match self {
            Self::Direct(source) => Self::Direct(source.with_numeric_classes(enabled)),
            Self::Memoized(source) => Self::Memoized(source.with_numeric_classes(enabled)),
        }
    }

    pub(super) fn memoize_in(self, cache: &'a SymbolQueryCache) -> Self {
        match self {
            Self::Direct(source) => {
                Self::Memoized(CachedCompositeSource::from_composite(source, cache))
            }
            Self::Memoized(_) => panic!("a resolver symbol source may be memoized only once"),
        }
    }
}

impl<'a> SymbolResolver<'a> {
    pub fn new(lib: &'a dyn SemanticPlatform) -> Self {
        Self {
            lib,
            src: ResolverSource::direct(vec![lib as &dyn SymbolSource]),
            module: None,
            fn_scope: None,
            lexical_classes: Vec::new(),
            access_package: None,
            access_file: None,
            visibility_suppressed: false,
            inherits_protected_companion_block_access: false,
            type_variables: &[],
            eager_lambda_results: false,
            companion_extensions: false,
            callable_access: None,
        }
    }

    /// A resolver whose top-level function resolution is restricted to `fn_scope`'s packages.
    pub fn new_scoped(lib: &'a dyn SemanticPlatform, fn_scope: &'a [TypeName]) -> Self {
        Self {
            lib,
            src: ResolverSource::direct(vec![lib as &dyn SymbolSource]),
            module: None,
            fn_scope: Some(FunctionScopeRef::Flat(fn_scope)),
            lexical_classes: Vec::new(),
            access_package: None,
            access_file: None,
            visibility_suppressed: false,
            inherits_protected_companion_block_access: false,
            type_variables: &[],
            eager_lambda_results: false,
            companion_extensions: false,
            callable_access: None,
        }
    }

    /// The primary resolver: symbol resolution federates the current `module` over the classpath `lib`.
    pub fn new_scoped_with_module(
        lib: &'a dyn SemanticPlatform,
        module: &'a dyn SymbolSource,
        fn_scope: &'a [TypeName],
    ) -> Self {
        Self {
            lib,
            src: ResolverSource::direct(vec![module, lib as &dyn SymbolSource]),
            module: Some(module),
            fn_scope: Some(FunctionScopeRef::Flat(fn_scope)),
            lexical_classes: Vec::new(),
            access_package: None,
            access_file: None,
            visibility_suppressed: false,
            inherits_protected_companion_block_access: false,
            type_variables: &[],
            eager_lambda_results: false,
            companion_extensions: false,
            callable_access: None,
        }
    }

    pub(crate) fn new_import_scoped_with_module(
        lib: &'a dyn SemanticPlatform,
        module: &'a dyn SymbolSource,
        fn_scope: &'a FunctionImportScope,
    ) -> Self {
        Self {
            lib,
            src: ResolverSource::direct(vec![module, lib as &dyn SymbolSource]),
            module: Some(module),
            fn_scope: Some(FunctionScopeRef::Imports(fn_scope)),
            lexical_classes: Vec::new(),
            access_package: None,
            access_file: None,
            visibility_suppressed: false,
            inherits_protected_companion_block_access: false,
            type_variables: &[],
            eager_lambda_results: false,
            companion_extensions: false,
            callable_access: None,
        }
    }

    /// Report `@kotlin.NumericClass` classes to receiver matching.
    pub(crate) fn with_numeric_classes(mut self, enabled: bool) -> Self {
        self.src = self.src.with_numeric_classes(enabled);
        self
    }

    /// Read declaration records through `cache`: a caller-owned memo of this resolver's own
    /// federation (the module over the platform) for one bounded source unit, during which neither
    /// changes. A checker resolves every call, receiver and supertype walk of its unit against the
    /// same few records; this is the composite provider cache every such query shares.
    pub(crate) fn with_symbol_query_cache(mut self, cache: &'a SymbolQueryCache) -> Self {
        self.src = self.src.memoize_in(cache);
        self
    }
}

impl SymbolSource for ResolverSource<'_> {
    fn numeric_class_actualizations(&self, internal: TypeName) -> Option<Vec<Ty>> {
        match self {
            Self::Direct(source) => source.numeric_class_actualizations(internal),
            Self::Memoized(source) => source.numeric_class_actualizations(internal),
        }
    }

    fn classifier_declaration_name(
        &self,
        declaration: crate::libraries::ClassifierDeclarationKey,
    ) -> Option<Option<crate::types::ClassifierDeclarationName>> {
        match self {
            Self::Direct(source) => source.classifier_declaration_name(declaration),
            Self::Memoized(source) => source.classifier_declaration_name(declaration),
        }
    }

    fn project_nominal_supertypes(&self, ty: Ty) -> Option<Vec<Ty>> {
        match self {
            Self::Direct(source) => source.project_nominal_supertypes(ty),
            Self::Memoized(source) => source.project_nominal_supertypes(ty),
        }
    }

    fn actualized_expect(&self, internal: TypeName) -> Option<TypeName> {
        match self {
            Self::Direct(source) => source.actualized_expect(internal),
            Self::Memoized(source) => source.actualized_expect(internal),
        }
    }

    fn classifier_for_hierarchy(
        &self,
        internal: TypeName,
    ) -> Option<std::sync::Arc<crate::libraries::LibraryType>> {
        match self {
            Self::Direct(source) => source.classifier_for_hierarchy(internal),
            Self::Memoized(source) => source.classifier_for_hierarchy(internal),
        }
    }

    fn declared_classifier(
        &self,
        internal: TypeName,
    ) -> Option<std::sync::Arc<crate::libraries::LibraryType>> {
        match self {
            Self::Direct(source) => source.declared_classifier(internal),
            Self::Memoized(source) => source.declared_classifier(internal),
        }
    }

    fn classifier_symbols(
        &self,
        namespace: crate::symbol_source::SymbolNamespace,
        name: &str,
    ) -> std::sync::Arc<crate::libraries::ClassifierFacet> {
        match self {
            Self::Direct(source) => source.classifier_symbols(namespace, name),
            Self::Memoized(source) => source.classifier_symbols(namespace, name),
        }
    }

    fn sees_function(&self, function: &crate::libraries::FunctionInfo) -> bool {
        match self {
            Self::Direct(source) => source.sees_function(function),
            Self::Memoized(source) => source.sees_function(function),
        }
    }

    fn sees_property(&self, property: &crate::libraries::PropertyInfo) -> bool {
        match self {
            Self::Direct(source) => source.sees_property(property),
            Self::Memoized(source) => source.sees_property(property),
        }
    }

    fn package_exists(&self, parent: TypeName, name: &str) -> bool {
        match self {
            Self::Direct(source) => source.package_exists(parent, name),
            Self::Memoized(source) => source.package_exists(parent, name),
        }
    }

    fn api_withheld_callable(&self, owner: TypeName, name: &str) -> bool {
        match self {
            Self::Direct(source) => source.api_withheld_callable(owner, name),
            Self::Memoized(source) => source.api_withheld_callable(owner, name),
        }
    }

    fn erases_collection_argument(
        &self,
        declaration: &crate::types::OverriddenDeclaration,
    ) -> bool {
        match self {
            Self::Direct(source) => source.erases_collection_argument(declaration),
            Self::Memoized(source) => source.erases_collection_argument(declaration),
        }
    }

    fn companion_protected_member_exposure(
        &self,
        member: crate::symbol_source::CompanionMember<'_>,
    ) -> Option<bool> {
        match self {
            Self::Direct(source) => source.companion_protected_member_exposure(member),
            Self::Memoized(source) => source.companion_protected_member_exposure(member),
        }
    }

    fn symbols(&self, namespace: SymbolNamespace, name: &str) -> std::sync::Arc<ResolvedSymbols> {
        match self {
            Self::Direct(source) => source.symbols(namespace, name),
            Self::Memoized(source) => source.symbols(namespace, name),
        }
    }

    fn platform_flexible_upper_bound(&self, lower: Ty) -> Ty {
        match self {
            Self::Direct(source) => source.platform_flexible_upper_bound(lower),
            Self::Memoized(source) => source.platform_flexible_upper_bound(lower),
        }
    }

    fn type_variable_bounds(&self, name: &str) -> Option<Vec<Ty>> {
        match self {
            Self::Direct(source) => source.type_variable_bounds(name),
            Self::Memoized(source) => source.type_variable_bounds(name),
        }
    }

    fn generated_serializer_singleton(&self, classifier: TypeName) -> Option<TypeName> {
        match self {
            Self::Direct(source) => source.generated_serializer_singleton(classifier),
            Self::Memoized(source) => source.generated_serializer_singleton(classifier),
        }
    }

    fn serializable_class_elements(
        &self,
        classifier: TypeName,
    ) -> Option<crate::types::SerializableClassElements> {
        match self {
            Self::Direct(source) => source.serializable_class_elements(classifier),
            Self::Memoized(source) => source.serializable_class_elements(classifier),
        }
    }

    fn enum_entries(&self, classifier: TypeName) -> Option<Vec<crate::types::EnumEntryFacts>> {
        match self {
            Self::Direct(source) => source.enum_entries(classifier),
            Self::Memoized(source) => source.enum_entries(classifier),
        }
    }

    fn annotation_conventions(&self) -> &crate::symbol_source::AnnotationConventions {
        match self {
            Self::Direct(source) => source.annotation_conventions(),
            Self::Memoized(source) => source.annotation_conventions(),
        }
    }

    fn hierarchy_member_memo(&self) -> Option<&crate::symbol_source::HierarchyMemberMemo> {
        match self {
            Self::Direct(_) => None,
            Self::Memoized(source) => source.hierarchy_member_memo(),
        }
    }

    fn ground_subtype_memo(&self) -> Option<&crate::symbol_source::GroundSubtypeMemo> {
        match self {
            Self::Direct(_) => None,
            Self::Memoized(source) => source.ground_subtype_memo(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    struct CountingEmptySource {
        queries: Cell<usize>,
    }

    impl SymbolSource for CountingEmptySource {
        fn symbols(
            &self,
            _namespace: SymbolNamespace,
            _name: &str,
        ) -> std::sync::Arc<ResolvedSymbols> {
            self.queries.set(self.queries.get() + 1);
            std::sync::Arc::new(ResolvedSymbols::default())
        }
    }

    #[test]
    fn resolver_views_for_one_stable_source_unit_share_their_federated_record() {
        let source = CountingEmptySource {
            queries: Cell::new(0),
        };
        let cache = SymbolQueryCache::default();
        let namespace = SymbolNamespace::Package(TypeName::ROOT);
        let first = ResolverSource::direct(vec![&source]).memoize_in(&cache);
        let second = ResolverSource::direct(vec![&source]).memoize_in(&cache);

        let first_record = first.symbols(namespace, "missing");
        let second_record = second.symbols(namespace, "missing");

        assert!(std::sync::Arc::ptr_eq(&first_record, &second_record));
        assert_eq!(source.queries.get(), 1);
    }
}
