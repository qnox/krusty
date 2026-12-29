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

/// The lexical owner whose lifted callables a target names together.
#[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum LiftingOwner {
    File,
    /// A named classifier that is not local, or an entry body of an enum, by its dotted spelling.
    Class(Box<str>),
    /// A local class, by where the file writes it. A declaration id is only unique within its
    /// declaration unit, while the sequences span the whole file.
    LocalClass(u32),
    /// An anonymous object, by where the file writes it.
    AnonymousObject(u32),
}

impl LiftingOwner {
    /// Whether the owner's members share one numbering. kotlinc restarts it at every declaration
    /// of a file or a named class, but counts a local class or anonymous object as a whole, in
    /// source order.
    pub fn numbers_as_a_whole(&self) -> bool {
        matches!(self, Self::LocalClass(_) | Self::AnonymousObject(_))
    }
}
