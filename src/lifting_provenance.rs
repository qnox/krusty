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
