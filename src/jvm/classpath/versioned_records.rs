//! Compilation-view-partitioned semantic record caches.
//!
//! Parsed class bytes are view-independent, but normalized records are not: `@SinceKotlin`
//! filtering and language-feature-gated Java enhancement happen while a provider builds them.
//! Keeping this ownership boundary beside the `Classpath` prevents one compilation's view from
//! poisoning the next compilation.

use crate::language_version::LanguageVersion;
use crate::symbol_source::SymbolNamespace;
use crate::types::TypeName;

/// The compilation settings that change how a provider normalizes a declaration: the API version
/// that withholds newer `@SinceKotlin` callables, and the language features that change Java
/// enhancement.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct ClassView {
    pub api_version: LanguageVersion,
    /// `ConcurrentMapPurelyImplemented`: `ConcurrentHashMap` and `ConcurrentSkipListMap` purely
    /// implement `ConcurrentMap`.
    pub concurrent_map_purely_implemented: bool,
}

impl From<LanguageVersion> for ClassView {
    fn from(api_version: LanguageVersion) -> Self {
        Self {
            api_version,
            concurrent_map_purely_implemented: false,
        }
    }
}

const RESOLVED_TYPES_CAP: usize = 65536;
const SYMBOLS_CAP: usize = 65536;

pub(super) type ResolvedTypeCache =
    crate::lru::LruCache<TypeName, Option<std::sync::Arc<crate::libraries::LibraryType>>>;
pub(super) type SymbolsMemo =
    crate::lru::LruCache<String, std::rc::Rc<crate::libraries::ResolvedSymbols>>;
pub(super) type ClassifierFacetsMemo =
    crate::lru::LruCache<String, std::rc::Rc<crate::libraries::ClassifierFacet>>;
pub(super) type DeclaredClassifiersMemo =
    crate::lru::LruCache<TypeName, Option<std::sync::Arc<crate::libraries::LibraryType>>>;

impl super::Classpath {
    /// Memoized `resolve_type` result for `internal` under one compilation view. The outer `Option`
    /// distinguishes a cold entry from a cached absence.
    pub fn cached_library_type_name(
        &self,
        view: ClassView,
        internal: TypeName,
    ) -> Option<Option<std::sync::Arc<crate::libraries::LibraryType>>> {
        if !self.catalog_complete() {
            cache_stat!(resolved_types, false);
            return None;
        }
        // Deliberately per instance: a LibraryType embeds facts from the whole classpath
        // composition, so no entry-keyed process-global layer can serve it safely.
        let hit = self
            .resolved_types
            .borrow_mut()
            .get_mut(&view)
            .and_then(|types| types.get(&internal))
            .cloned();
        cache_stat!(resolved_types, hit.is_some());
        hit
    }

    pub fn cache_library_type_name(
        &self,
        view: ClassView,
        internal: TypeName,
        ty: Option<std::sync::Arc<crate::libraries::LibraryType>>,
    ) {
        if !self.catalog_complete() {
            return;
        }
        self.resolved_types
            .borrow_mut()
            .entry(view)
            .or_insert_with(|| crate::lru::LruCache::new(RESOLVED_TYPES_CAP))
            .insert(internal, ty);
    }

    /// Read the already-composed namespace record for a declaration key under one compilation view.
    pub fn cached_symbols(
        &self,
        view: ClassView,
        namespace: SymbolNamespace,
        name: &str,
    ) -> Option<std::rc::Rc<crate::libraries::ResolvedSymbols>> {
        if !self.catalog_complete() {
            cache_stat!(symbols_memo, false);
            return None;
        }
        let hit = self
            .symbols_memo
            .borrow_mut()
            .get_mut(&(view, namespace))
            .and_then(|symbols| symbols.get(name))
            .cloned();
        cache_stat!(symbols_memo, hit.is_some());
        hit
    }

    /// Store one composed namespace record and return the shared value handed to the caller.
    pub fn memoize_symbols(
        &self,
        view: ClassView,
        namespace: SymbolNamespace,
        name: &str,
        symbols: crate::libraries::ResolvedSymbols,
    ) -> std::rc::Rc<crate::libraries::ResolvedSymbols> {
        let symbols = std::rc::Rc::new(symbols);
        if self.catalog_complete() {
            self.symbols_memo
                .borrow_mut()
                .entry((view, namespace))
                .or_insert_with(|| crate::lru::LruCache::new(SYMBOLS_CAP))
                .insert(name.to_string(), symbols.clone());
        }
        symbols
    }

    /// Read the already-composed classifier half for a declaration key under one compilation view.
    pub fn cached_classifier_facet(
        &self,
        view: ClassView,
        namespace: SymbolNamespace,
        name: &str,
    ) -> Option<std::rc::Rc<crate::libraries::ClassifierFacet>> {
        if !self.catalog_complete() {
            return None;
        }
        self.classifier_facets_memo
            .borrow_mut()
            .get_mut(&(view, namespace))
            .and_then(|facets| facets.get(name))
            .cloned()
    }

    /// Store one classifier half and return the shared value handed to the caller.
    pub fn memoize_classifier_facet(
        &self,
        view: ClassView,
        namespace: SymbolNamespace,
        name: &str,
        facet: crate::libraries::ClassifierFacet,
    ) -> std::rc::Rc<crate::libraries::ClassifierFacet> {
        let facet = std::rc::Rc::new(facet);
        if self.catalog_complete() {
            self.classifier_facets_memo
                .borrow_mut()
                .entry((view, namespace))
                .or_insert_with(|| crate::lru::LruCache::new(SYMBOLS_CAP))
                .insert(name.to_string(), facet.clone());
        }
        facet
    }

    /// The memoized classifier declared at `internal`; the outer `Option` distinguishes a cold
    /// entry from a cached absence.
    pub fn cached_declared_classifier(
        &self,
        view: ClassView,
        internal: TypeName,
    ) -> Option<Option<std::sync::Arc<crate::libraries::LibraryType>>> {
        if !self.catalog_complete() {
            return None;
        }
        self.declared_classifiers_memo
            .borrow_mut()
            .get_mut(&view)
            .and_then(|declared| declared.get(&internal))
            .cloned()
    }

    pub fn memoize_declared_classifier(
        &self,
        view: ClassView,
        internal: TypeName,
        declared: Option<std::sync::Arc<crate::libraries::LibraryType>>,
    ) {
        if self.catalog_complete() {
            self.declared_classifiers_memo
                .borrow_mut()
                .entry(view)
                .or_insert_with(|| crate::lru::LruCache::new(RESOLVED_TYPES_CAP))
                .insert(internal, declared);
        }
    }
}
