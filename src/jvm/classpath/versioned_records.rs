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
    crate::lru::LruCache<String, std::sync::Arc<crate::libraries::ResolvedSymbols>>;
pub(super) type ClassifierFacetsMemo =
    crate::lru::LruCache<String, std::sync::Arc<crate::libraries::ClassifierFacet>>;
pub(super) type DeclaredClassifiersMemo =
    crate::lru::LruCache<TypeName, Option<std::sync::Arc<crate::libraries::LibraryType>>>;

/// The classpath `SymbolSource` memos of one snapshot. Their entries are kept and dropped together,
/// so a classifier cannot be answered differently by the record, its facet, or its identity.
#[derive(Default)]
pub(super) struct SymbolMemos {
    /// Composed namespace records. Namespace identity is the first key so a package and a
    /// same-named classifier cannot collide; the nested LRU accepts `&str` leaves without
    /// allocating on cache hits. The API version is part of that first key for the same reason as
    /// the resolved-type cache.
    records: crate::fx_hash::HashMap<(ClassView, SymbolNamespace), SymbolsMemo>,
    /// The classifier half of each record, for queries that never read callables.
    facets: crate::fx_hash::HashMap<(ClassView, SymbolNamespace), ClassifierFacetsMemo>,
    /// The classifier declared at an identity, derived from the facets: answers an identity query
    /// without decomposing it back into a namespace and a string key.
    declared: crate::fx_hash::HashMap<ClassView, DeclaredClassifiersMemo>,
}

impl SymbolMemos {
    /// Drop every entry a changed classifier set can have affected.
    pub(super) fn forget_namespaces(&mut self, unaffected: impl Fn(&SymbolNamespace) -> bool) {
        self.declared.clear();
        self.records
            .retain(|(_, namespace), _| unaffected(namespace));
        self.facets
            .retain(|(_, namespace), _| unaffected(namespace));
    }
}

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
        // A LibraryType embeds facts from the whole classpath composition, so these records are
        // shared only between classpaths over the identical composition (see `library_records`).
        let hit = self
            .records()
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
        self.records()
            .resolved_types
            .borrow_mut()
            .entry(view)
            .or_insert_with(|| crate::lru::LruCache::new(RESOLVED_TYPES_CAP))
            .insert(internal, ty);
    }

    /// Publishing values for stub fields can change an associated property selected through
    /// either its declaring classifier or an inheriting classifier.
    pub(in crate::jvm) fn invalidate_source_constant_symbols(
        &self,
        fields: &crate::fx_hash::HashSet<String>,
    ) {
        for symbols in self
            .records()
            .symbol_memos
            .borrow_mut()
            .records
            .values_mut()
        {
            for field in fields {
                symbols.remove(field.as_str());
            }
        }
    }

    /// Read the already-composed namespace record for a declaration key under one compilation view.
    pub fn cached_symbols(
        &self,
        view: ClassView,
        namespace: SymbolNamespace,
        name: &str,
    ) -> Option<std::sync::Arc<crate::libraries::ResolvedSymbols>> {
        if !self.catalog_complete() {
            cache_stat!(symbols_memo, false);
            return None;
        }
        let hit = self
            .records()
            .symbol_memos
            .borrow_mut()
            .records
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
    ) -> std::sync::Arc<crate::libraries::ResolvedSymbols> {
        let symbols = std::sync::Arc::new(symbols);
        if self.catalog_complete() {
            self.records()
                .symbol_memos
                .borrow_mut()
                .records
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
    ) -> Option<std::sync::Arc<crate::libraries::ClassifierFacet>> {
        if !self.catalog_complete() {
            return None;
        }
        self.records()
            .symbol_memos
            .borrow_mut()
            .facets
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
    ) -> std::sync::Arc<crate::libraries::ClassifierFacet> {
        let facet = std::sync::Arc::new(facet);
        if self.catalog_complete() {
            self.records()
                .symbol_memos
                .borrow_mut()
                .facets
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
        self.records()
            .symbol_memos
            .borrow_mut()
            .declared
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
            self.records()
                .symbol_memos
                .borrow_mut()
                .declared
                .entry(view)
                .or_insert_with(|| crate::lru::LruCache::new(RESOLVED_TYPES_CAP))
                .insert(internal, declared);
        }
    }
}
