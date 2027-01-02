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

/// Where a callable stands in source order. A callable that lowering or a plugin adds stands
/// after the source callable it follows, without moving any other: a body registered later still
/// takes the place its source position says.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Ord, PartialOrd)]
pub struct LiftingOrder {
    /// One past the source position it stands at or follows; zero ahead of all of them.
    written: u32,
    /// Its place among the callables added after that source position.
    added: u32,
}

impl LiftingOrder {
    /// The order of the source callable the frontend recorded at `position`.
    pub fn of_source(position: u32) -> Self {
        Self {
            written: position + 1,
            added: 0,
        }
    }

    /// The first order after this one.
    pub(crate) fn after(self) -> Self {
        Self {
            added: self.added + 1,
            ..self
        }
    }
}
