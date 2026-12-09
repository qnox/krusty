//! The normalized records a provider builds over one classpath composition.
//!
//! Everything here is derived from the composition's entries and from the compilation view, never
//! from a source file, so the set is owned apart from the per-instance class and index caches.

use super::external_identities::{
    DeclaredJavaMemberNames, ExternalCallableKey, ExternalPropertyKey,
};
use super::versioned_records::{ClassView, ResolvedTypeCache, SymbolsMemo};
use super::{ExternalCallableRealization, ExternalPropertyRealization};
use crate::fx_hash::HashMap;
use crate::symbol_source::SymbolNamespace;
use std::cell::RefCell;

#[derive(Default)]
pub(super) struct LibraryRecords {
    /// Resolved `LibraryType`s by internal name. One LRU per compilation view: a record withholds
    /// `@SinceKotlin` members newer than the API version it was built for, so one compile's view
    /// never serves another's.
    pub(super) resolved_types: RefCell<HashMap<ClassView, ResolvedTypeCache>>,
    /// The `SymbolSource` result memo. Namespace identity is part of the key so a package and a
    /// same-named classifier cannot collide.
    pub(super) symbols_memo: RefCell<HashMap<(ClassView, SymbolNamespace), SymbolsMemo>>,
    /// JVM realizations behind checked identities, shared by the symbol provider and backend.
    pub(super) external_callables: RefCell<Vec<ExternalCallableRealization>>,
    pub(super) external_callable_ids:
        RefCell<HashMap<ExternalCallableKey, crate::fir::ExternalCallableId>>,
    pub(super) declared_java_member_names: RefCell<DeclaredJavaMemberNames>,
    /// Physical property realizations keyed by the semantic identity published to common FIR.
    pub(super) external_properties: RefCell<Vec<ExternalPropertyRealization>>,
    pub(super) external_property_ids:
        RefCell<HashMap<ExternalPropertyKey, crate::fir::ExternalPropertyId>>,
}
