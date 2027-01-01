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
    /// A `::` reference. It takes a place only where a target inlines it as a literal argument,
    /// which kotlinc does by first making it a local function named after the referenced
    /// declaration (unnamed for a constructor).
    CallableReference,
}

/// The sequence-owner prefix of a local class: its members lift their callables with the body that
/// declares it, so they share one numbering.
pub const LOCAL_CLASS_OWNER_PREFIX: &str = "local@";
/// The sequence-owner prefix of an anonymous object, numbered like a local class.
pub const ANONYMOUS_OBJECT_OWNER_PREFIX: &str = "anonymous@";

/// Whether `owner` names the sequences of a local class or an anonymous object, whose members all
/// number their lambdas in one sequence in source order, whatever the members are called.
pub fn is_local_class_owner(owner: &str) -> bool {
    owner.starts_with(LOCAL_CLASS_OWNER_PREFIX) || owner.starts_with(ANONYMOUS_OBJECT_OWNER_PREFIX)
}
