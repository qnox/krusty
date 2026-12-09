//! The normalized records a provider builds over one classpath composition.
//!
//! Everything here is derived from the composition's entries and from the compilation view, never
//! from a source file, so the set is owned apart from the per-instance class and index caches.

use super::external_identities::{
    DeclaredJavaMemberNames, ExternalCallableKey, ExternalPropertyKey,
};
use super::versioned_records::{ClassView, ResolvedTypeCache, SymbolsMemo};
use super::EntryKey;
use super::{ExternalCallableRealization, ExternalPropertyRealization};
use crate::fx_hash::HashMap;
use crate::symbol_source::SymbolNamespace;
use std::cell::RefCell;
use std::rc::Rc;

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

/// Compositions kept per thread. A composition is an archive set plus stamps, so an edited jar
/// mints a new key and the stale one ages out here.
const SHARED_COMPOSITIONS_CAP: usize = 16;

type Registry = Vec<(Vec<EntryKey>, Rc<LibraryRecords>)>;

thread_local! {
    static SHARED: RefCell<Registry> = const { RefCell::new(Vec::new()) };
}

/// The records of an archive-only composition, built once per thread and reused by every
/// `Classpath` over the same entries and stamps. The records are `Rc`-based, so the registry is
/// per thread, like the classpath it serves.
pub(super) fn shared(key: &[EntryKey]) -> Rc<LibraryRecords> {
    SHARED.with(|registry| {
        let mut registry = registry.borrow_mut();
        if let Some(position) = registry.iter().position(|(k, _)| k == key) {
            let hit = registry.remove(position);
            let records = hit.1.clone();
            registry.push(hit);
            return records;
        }
        if registry.len() >= SHARED_COMPOSITIONS_CAP {
            registry.remove(0);
        }
        let records = Rc::new(LibraryRecords::default());
        registry.push((key.to_vec(), records.clone()));
        records
    })
}

impl super::Classpath {
    pub(super) fn records(&self) -> Rc<LibraryRecords> {
        self.records.borrow().clone()
    }

    /// Give this instance records of its own. A stub overlay shadows library declarations for one
    /// request, so records built under it must never reach another compilation. Records only this
    /// instance holds keep their warm entries; the overlay invalidates what it shadows.
    pub(super) fn detach_records(&self) {
        let mut records = self.records.borrow_mut();
        if Rc::strong_count(&records) > 1 {
            *records = Rc::default();
        }
    }
}
