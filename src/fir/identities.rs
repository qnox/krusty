//! Packed stable and body-local identities shared across FIR lifetime boundaries.

use crate::fx_hash::HashMap;

use crate::diag::Span;

pub type TextRange = Span;

macro_rules! u32_id {
    ($name:ident) => {
        #[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
        pub struct $name(u32);

        u32_id!(@impl $name);
    };
    (unordered $name:ident) => {
        #[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
        pub struct $name(u32);

        u32_id!(@impl $name);
    };
    (@impl $name:ident) => {
        impl $name {
            pub const fn from_raw(raw: u32) -> Self {
                Self(raw)
            }

            pub const fn raw(self) -> u32 {
                self.0
            }
        }
    };
}

u32_id!(SourceFileId);
u32_id!(DeclarationId);
u32_id!(BodyOwnerId);
u32_id!(OriginId);
u32_id!(SigExprId);
u32_id!(SignatureScopeId);
u32_id!(SigNameId);
u32_id!(DeferredCallableSelectionId);
u32_id!(DeferredMemberSelectionId);
u32_id!(DeferredValueSelectionId);
u32_id!(QualifiedCallCoordinateId);
u32_id!(TypeParameterId);
u32_id!(DiagnosticId);

impl DiagnosticId {
    const IN_PROGRESS_TAG: u32 = 1 << 31;

    /// The outcome of demanding a declaration whose signature is still being computed. It is not a
    /// recorded diagnostic and marks nothing as failed: the declaration has no known type yet, which
    /// is a recursive problem only if a selection commits to it (see
    /// [`SignatureSolver`](super::signature::SignatureSolver)). Recorded diagnostics never carry the tag.
    pub fn in_progress(declaration: DeclarationId) -> Self {
        debug_assert!(declaration.raw() < Self::IN_PROGRESS_TAG);
        Self(Self::IN_PROGRESS_TAG | declaration.raw())
    }

    /// A probe's result with the in-progress outcome read as "no candidate": a declaration still
    /// being computed has no type to offer, so a probe that needs the type only to decide
    /// applicability moves on to the next candidate.
    pub fn probe<T>(result: Result<Option<T>, Self>) -> Result<Option<T>, Self> {
        match result {
            Err(failure) if failure.in_progress_declaration().is_some() => Ok(None),
            result => result,
        }
    }

    /// The declaration whose signature was in progress, or `None` for a recorded diagnostic.
    pub fn in_progress_declaration(self) -> Option<DeclarationId> {
        (self.0 & Self::IN_PROGRESS_TAG != 0)
            .then(|| DeclarationId::from_raw(self.0 & !Self::IN_PROGRESS_TAG))
    }
}
u32_id!(LookupNameId);
u32_id!(HeaderTypeId);
u32_id!(HeaderClassifierTypeId);
u32_id!(FirExprId);
u32_id!(FirStatementId);
u32_id!(LocalValueId);
u32_id!(LocalCallableId);
u32_id!(ControlTargetId);
u32_id!(FirSamConversionId);
u32_id!(FirPlatformNarrowingId);
u32_id!(FirCastParameterNamesId);
u32_id!(CallableId);
// Provider-owned identity of a callable outside the current source module. The provider and
// backend share the corresponding realization table; FIR carries only this opaque identity.
u32_id!(unordered ExternalCallableId);
// Provider-owned identity of a Kotlin property outside the current source module. A target backend
// maps this semantic declaration plus the FIR read/write operation to its physical realization.
// It is deliberately distinct from ExternalCallableId: a property is not its getter, setter, or
// backing field.
u32_id!(unordered ExternalPropertyId);
u32_id!(PropertyId);
u32_id!(DeclarationNameId);

pub(super) fn next_id(len: usize, what: &str) -> u32 {
    u32::try_from(len).unwrap_or_else(|_| panic!("too many {what}; packed FIR ids are u32"))
}

/// One value per stable declaration, stored densely by id. Declaration ids are allocated from zero
/// without gaps, so a table indexed by them is a fraction of a hash map keyed by them: no stored
/// key, no hash, no spare buckets. A fork shares the frozen slots and keeps its own writes.
#[derive(Clone, Debug, PartialEq)]
pub struct DeclarationTable<T> {
    slots: super::layered_tables::LayeredVec<Option<T>>,
    len: usize,
}

impl<T> Default for DeclarationTable<T> {
    fn default() -> Self {
        Self {
            slots: Default::default(),
            len: 0,
        }
    }
}

impl<T> DeclarationTable<T> {
    pub fn get(&self, declaration: DeclarationId) -> Option<&T> {
        self.slots.get(declaration.raw() as usize)?.as_ref()
    }

    pub fn contains_key(&self, declaration: DeclarationId) -> bool {
        self.get(declaration).is_some()
    }

    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Present entries in declaration-id order.
    pub fn iter(&self) -> impl Iterator<Item = (DeclarationId, &T)> {
        self.slots.iter().enumerate().filter_map(|(index, slot)| {
            let id = DeclarationId::from_raw(next_id(index, "declarations"));
            slot.as_ref().map(|value| (id, value))
        })
    }

    /// Bytes of slot storage, present or not.
    pub fn storage_payload_bytes(&self) -> usize {
        self.slots.len() * std::mem::size_of::<Option<T>>()
    }

    /// A table sharing this frozen table's slots, with no writes of its own.
    pub(crate) fn fork(&self) -> Self {
        Self {
            slots: self.slots.fork(),
            len: self.len,
        }
    }
}

impl<T: Clone> DeclarationTable<T> {
    pub fn get_mut(&mut self, declaration: DeclarationId) -> Option<&mut T> {
        self.slots.get_mut(declaration.raw() as usize)?.as_mut()
    }

    pub fn insert(&mut self, declaration: DeclarationId, value: T) -> Option<T> {
        let index = declaration.raw() as usize;
        while self.slots.len() <= index {
            self.slots.push(None);
        }
        let previous = self
            .slots
            .get_mut(index)
            .expect("the slot was just allocated")
            .replace(value);
        if previous.is_none() {
            self.len += 1;
        }
        previous
    }

    /// Move the slots behind a shared handle, so this table can fork.
    pub(crate) fn freeze(&mut self) {
        self.slots.freeze();
    }
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum DeclarationKind {
    Function,
    Property,
    Classifier,
    EnumEntry,
    TypeAlias,
    Constructor,
    Accessor,
    Initializer,
}

impl DeclarationKind {
    /// What a diagnostic calls a declaration of this kind.
    pub fn description(self) -> &'static str {
        match self {
            Self::Function => "function",
            Self::Property => "property",
            Self::Classifier => "class",
            Self::EnumEntry => "enum entry",
            Self::TypeAlias => "typealias",
            Self::Constructor => "constructor",
            Self::Accessor => "accessor",
            Self::Initializer => "initializer",
        }
    }
}

/// A declaration identity allocated while Pass-1 syntax is live. The range exists only in the
/// temporary interning key; [`StableDeclarationAnchor`] is the coordinate-free form retained by
/// finalized headers.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct DeclarationAnchor {
    pub source: SourceFileId,
    pub range: TextRange,
    pub owner: Option<DeclarationId>,
    pub kind: DeclarationKind,
    /// Distinguishes synthetic declarations sharing an owner and source range. This is an
    /// owner-local structural ordinal, never a parser arena id.
    pub sibling: u32,
}

impl DeclarationAnchor {
    /// The sibling ordinal of the storage property for an anonymous object's capture at
    /// `capture` in its checked capture list. Counting down from `u32::MAX` keeps it apart from
    /// the ordinals of the class's own declarations.
    pub(crate) fn capture_storage_sibling(capture: usize) -> u32 {
        u32::try_from(capture)
            .ok()
            .and_then(|capture| u32::MAX.checked_sub(capture))
            .expect("too many anonymous-object captures")
    }
}

/// Stable structural declaration coordinate. Source order is stored separately in the resolved
/// module index; no text position is needed to rebind Pass-2 parser units.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct StableDeclarationAnchor {
    pub source: SourceFileId,
    pub owner: Option<DeclarationId>,
    pub kind: DeclarationKind,
    pub sibling: u32,
}

impl StableDeclarationAnchor {
    /// The checked capture ordinal a capture-storage property's anchor addresses (see
    /// [`DeclarationAnchor::capture_storage_sibling`]): the position of its capture in the class's
    /// constructor capture prefix.
    pub(crate) fn capture_storage_ordinal(&self) -> usize {
        (u32::MAX - self.sibling) as usize
    }
}

impl From<DeclarationAnchor> for StableDeclarationAnchor {
    fn from(anchor: DeclarationAnchor) -> Self {
        Self {
            source: anchor.source,
            owner: anchor.owner,
            kind: anchor.kind,
            sibling: anchor.sibling,
        }
    }
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct DeclarationIds {
    by_anchor: HashMap<DeclarationAnchor, DeclarationId>,
    anchors: Vec<StableDeclarationAnchor>,
    /// Same-pass coordinates parallel to `anchors`. Finalization clears this vector and the
    /// coordinate-keyed map before constructing the production Pass-2 state.
    ranges: Vec<TextRange>,
    /// Declarations anchored under each owner, in declaration-id order. Owner-scoped lookups
    /// (a class's constructors by sibling ordinal) read this instead of scanning the inventory:
    /// a scan is linear in the MODULE, and it is asked once per class, so it was quadratic.
    owned: HashMap<DeclarationId, Vec<DeclarationId>>,
    /// Declarations anchored in each source, in declaration-id order. A per-file pass that
    /// scanned the whole module to find its own declarations was quadratic in the module.
    by_source: HashMap<SourceFileId, Vec<DeclarationId>>,
}

impl DeclarationIds {
    pub fn get(&self, anchor: DeclarationAnchor) -> Option<DeclarationId> {
        self.by_anchor.get(&anchor).copied()
    }

    pub fn intern(&mut self, anchor: DeclarationAnchor) -> DeclarationId {
        if let Some(id) = self.by_anchor.get(&anchor) {
            return *id;
        }
        let id = DeclarationId::from_raw(next_id(self.anchors.len(), "declarations"));
        self.anchors.push(anchor.into());
        self.ranges.push(anchor.range);
        self.by_anchor.insert(anchor, id);
        if let Some(owner) = anchor.owner {
            // Ids are allocated in increasing order, so pushing keeps each list id-ordered.
            self.owned.entry(owner).or_default().push(id);
        }
        self.by_source.entry(anchor.source).or_default().push(id);
        id
    }

    /// Every source that anchors a declaration, in source order.
    pub fn sources(&self) -> Vec<SourceFileId> {
        let mut sources: Vec<_> = self.by_source.keys().copied().collect();
        sources.sort_unstable();
        sources
    }

    /// Every declaration whose anchor names `source`, in declaration-id order.
    pub fn in_source(&self, source: SourceFileId) -> &[DeclarationId] {
        self.by_source
            .get(&source)
            .map(Vec::as_slice)
            .unwrap_or_default()
    }

    /// Every declaration whose anchor names `owner`, in declaration-id order.
    pub fn owned(&self, owner: DeclarationId) -> &[DeclarationId] {
        self.owned
            .get(&owner)
            .map(Vec::as_slice)
            .unwrap_or_default()
    }

    /// The nearest enclosing classifier of `id` (outward through its owners) that `accept` selects.
    pub fn enclosing_classifier<T>(
        &self,
        id: DeclarationId,
        mut accept: impl FnMut(DeclarationId) -> Option<T>,
    ) -> Option<(DeclarationId, T)> {
        let mut owner = self.anchor(id)?.owner;
        while let Some(declaration) = owner {
            let anchor = self.anchor(declaration)?;
            if anchor.kind == DeclarationKind::Classifier {
                if let Some(selected) = accept(declaration) {
                    return Some((declaration, selected));
                }
            }
            owner = anchor.owner;
        }
        None
    }

    /// The scope `id` opens for the types and calls written inside it.
    pub fn scope(&self, id: DeclarationId) -> Option<super::SignatureScope> {
        self.anchor(id).map(|anchor| super::SignatureScope {
            owner: id,
            source: anchor.source,
        })
    }

    pub fn anchor(&self, id: DeclarationId) -> Option<DeclarationAnchor> {
        let index = id.raw() as usize;
        let anchor = *self.anchors.get(index)?;
        let range = *self.ranges.get(index)?;
        Some(DeclarationAnchor {
            source: anchor.source,
            range,
            owner: anchor.owner,
            kind: anchor.kind,
            sibling: anchor.sibling,
        })
    }

    pub fn stable_anchor(&self, id: DeclarationId) -> Option<StableDeclarationAnchor> {
        self.anchors.get(id.raw() as usize).copied()
    }

    pub fn range(&self, id: DeclarationId) -> Option<TextRange> {
        self.ranges.get(id.raw() as usize).copied()
    }

    /// Destroy every source coordinate after retained Pass-1 fragments have been checked. Stable
    /// identities, ownership, declaration kind, sibling ordinals, and source ordering remain.
    pub(crate) fn release_source_coordinates(&mut self) {
        self.by_anchor.clear();
        self.by_anchor.shrink_to_fit();
        self.ranges.clear();
        self.ranges.shrink_to_fit();
    }

    pub(crate) fn retains_source_coordinates(&self) -> bool {
        !self.by_anchor.is_empty() || !self.ranges.is_empty()
    }

    pub fn len(&self) -> usize {
        self.anchors.len()
    }

    pub fn is_empty(&self) -> bool {
        self.anchors.is_empty()
    }

    pub(crate) fn storage_payload_bytes(&self) -> usize {
        self.anchors.len() * std::mem::size_of::<StableDeclarationAnchor>()
            + self.ranges.len() * std::mem::size_of::<TextRange>()
            + self.by_anchor.len()
                * (std::mem::size_of::<DeclarationAnchor>() + std::mem::size_of::<DeclarationId>())
            + self.owned.len()
                * (std::mem::size_of::<DeclarationId>() + std::mem::size_of::<Vec<DeclarationId>>())
            + self
                .owned
                .values()
                .map(|owned| owned.len() * std::mem::size_of::<DeclarationId>())
                .sum::<usize>()
            + self.by_source.len()
                * (std::mem::size_of::<SourceFileId>() + std::mem::size_of::<Vec<DeclarationId>>())
            + self
                .by_source
                .values()
                .map(|declarations| declarations.len() * std::mem::size_of::<DeclarationId>())
                .sum::<usize>()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn anchor(source: u32, sibling: u32) -> DeclarationAnchor {
        DeclarationAnchor {
            source: SourceFileId::from_raw(source),
            range: Span::new(sibling, sibling + 1),
            owner: None,
            kind: DeclarationKind::Classifier,
            sibling,
        }
    }

    #[test]
    fn declarations_in_a_source_stay_in_id_order_and_exclude_other_sources() {
        let mut ids = DeclarationIds::default();
        let first = ids.intern(anchor(0, 0));
        let other = ids.intern(anchor(1, 0));
        let second = ids.intern(anchor(0, 1));
        assert_eq!(ids.in_source(SourceFileId::from_raw(0)), &[first, second]);
        assert_eq!(ids.in_source(SourceFileId::from_raw(1)), &[other]);
        assert!(ids.in_source(SourceFileId::from_raw(2)).is_empty());
    }

    #[test]
    fn declaration_table_keeps_sparse_entries_in_id_order() {
        let mut table = DeclarationTable::default();
        assert!(table.is_empty());
        assert_eq!(table.insert(DeclarationId::from_raw(3), "d"), None);
        assert_eq!(table.insert(DeclarationId::from_raw(1), "b"), None);
        assert_eq!(table.insert(DeclarationId::from_raw(3), "D"), Some("d"));
        assert_eq!(table.len(), 2);
        assert_eq!(table.get(DeclarationId::from_raw(1)), Some(&"b"));
        assert_eq!(table.get(DeclarationId::from_raw(2)), None);
        assert_eq!(table.get(DeclarationId::from_raw(9)), None);
        assert!(!table.contains_key(DeclarationId::from_raw(0)));
        *table.get_mut(DeclarationId::from_raw(1)).unwrap() = "B";
        assert_eq!(
            table.iter().collect::<Vec<_>>(),
            vec![
                (DeclarationId::from_raw(1), &"B"),
                (DeclarationId::from_raw(3), &"D"),
            ]
        );
    }
}
