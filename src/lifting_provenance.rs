//! Semantic roles of source-local callables carried from syntax inventory through target naming.

/// What one step of a lifted callable's lexical path denotes.
///
/// A source spelling is optional data, not the callable's identity: lambdas and generated local
/// delegated-property accessors are both unnamed but have different nesting semantics.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum LiftingCallableKind {
    Lambda,
    /// The named implementation of a callable reference lowered directly to a SAM method.
    SamReference,
    LocalFunction,
    LocalDelegatedPropertyAccessor,
}

/// The position of a callable of a local classifier: the source offset it is numbered at, which
/// compares between the classifier's sequences. `slot` orders callables written at one offset.
pub(crate) fn source_position(offset: u32, slot: u32) -> u32 {
    debug_assert!(slot < SLOTS_PER_OFFSET);
    offset * SLOTS_PER_OFFSET + slot
}

/// A converted value's adapter, and the two accessors of a local delegated property.
const SLOTS_PER_OFFSET: u32 = 4;
