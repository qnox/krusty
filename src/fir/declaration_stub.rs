//! Compact declaration and executable-body contracts emitted by Pass-1 inventory.

use crate::types::Visibility;

use super::identities::{
    BodyOwnerId, DeclarationId, DeclarationKind, LookupNameId, SourceFileId, TextRange,
};
use super::signature::InferredSignatureKind;

/// Exact same-parse binding from parser declarations to their stable Pass-1 identities.
pub(crate) type ParserDeclarationIdentities =
    crate::fx_hash::HashMap<crate::ast::DeclId, DeclarationId>;

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum BodyKind {
    Function,
    Getter,
    Setter,
    Delegate,
    EnumEntry,
    Constructor,
    Initializer,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct DeclarationFlags(u64);

impl DeclarationFlags {
    pub const INLINE: u64 = 1 << 0;
    pub const EXTERNAL: u64 = 1 << 1;
    pub const EXPECT: u64 = 1 << 2;
    pub const CONST: u64 = 1 << 3;
    pub const FINAL: u64 = 1 << 4;
    pub const OPEN: u64 = 1 << 5;
    pub const OVERRIDE: u64 = 1 << 6;
    pub const ABSTRACT: u64 = 1 << 7;
    pub const SUSPEND: u64 = 1 << 8;
    pub const TAILREC: u64 = 1 << 9;
    pub const OPERATOR: u64 = 1 << 10;
    pub const INFIX: u64 = 1 << 11;
    pub const MUTABLE: u64 = 1 << 12;
    pub const LATEINIT: u64 = 1 << 13;
    pub const DELEGATED: u64 = 1 << 14;
    pub const EXPLICIT_BACKING_FIELD: u64 = 1 << 15;
    pub const CUSTOM_GETTER: u64 = 1 << 16;
    pub const CUSTOM_SETTER: u64 = 1 << 17;
    pub const INTERFACE: u64 = 1 << 18;
    pub const SINGLETON: u64 = 1 << 19;
    pub const DATA: u64 = 1 << 20;
    pub const VALUE: u64 = 1 << 21;
    pub const ENUM: u64 = 1 << 22;
    pub const FUN_INTERFACE: u64 = 1 << 23;
    pub const SEALED: u64 = 1 << 24;
    pub const ANNOTATION_CLASS: u64 = 1 << 25;
    pub const INNER: u64 = 1 << 26;
    pub const PROPERTY_PARAMETER: u64 = 1 << 27;
    pub const COMPANION: u64 = 1 << 28;
    pub const HAS_INITIALIZER: u64 = 1 << 29;
    pub const LOCAL_CLASS: u64 = 1 << 30;
    /// Declaration synthesized from resolved Kotlin semantics rather than parser syntax. These
    /// declarations still have stable module identities and complete signatures, but never own a
    /// source body or compact header-syntax node.
    pub const COMPILER_GENERATED: u64 = 1 << 31;
    /// Classifier synthesized for one source `object : ... { ... }` expression. The identity is
    /// stable across reparsing; this flag prevents its capture-only constructor parameters from
    /// being mistaken for a second list of source-declared parameters during common lowering.
    pub const ANONYMOUS_OBJECT: u64 = 1 << 32;
    /// A declared getter reads the property's backing-field symbol. This is a stable declaration
    /// shape needed by metadata/storage consumers; they must not inspect the getter body again.
    pub const GETTER_READS_BACKING_FIELD: u64 = 1 << 33;
    /// A setter body was written. This is distinct from `CUSTOM_SETTER`: a visibility-only
    /// declaration such as `private set` has an accessor declaration but still uses default
    /// storage semantics.
    pub const SETTER_HAS_BODY: u64 = 1 << 34;
    /// The property's public type is inferred from its initializer, delegate, or expression
    /// getter. This is stable declaration shape used only for diagnostic recovery when that
    /// signature fails; it retains neither the determining expression nor a source coordinate.
    pub const INFERRED_PROPERTY_TYPE: u64 = 1 << 35;
    /// The declaration WROTE `actual`. It is the mirror of [`Self::EXPECT`] and the only thing that
    /// makes a declaration an implementation of an `expect`: without it a plain declaration of the
    /// same shape in the same package would actualize one, which suppresses the unmatched-`expect`
    /// error, excludes the `expect` subtree and inherits its defaults — all from a coincidence.
    pub const ACTUAL: u64 = 1 << 36;
    /// This classifier is a semantic member of another classifier. Parser-hoisted members retain
    /// this fact even when a local owner makes every descendant a `LOCAL_CLASS`; executable roots
    /// and anonymous objects remain non-members regardless of their lexical naming owner.
    pub const CLASSIFIER_MEMBER: u64 = 1 << 37;
    /// A `COMPANION` declaration written inside its classifier's `companion { … }` block. It
    /// resolves exactly like a written companion extension; a target places it among the
    /// classifier's static members instead of the file's top-level declarations.
    pub const COMPANION_BLOCK_MEMBER: u64 = 1 << 38;
    /// The declaration wrote a visibility modifier. An `override` with none keeps the overridden
    /// member's visibility rather than defaulting to `public`.
    pub const HAS_VISIBILITY_MODIFIER: u64 = 1 << 39;
    /// The source wrote the `value` keyword. This is not the unboxed `@JvmInline` representation:
    /// that is [`Self::VALUE`], decided after the annotation resolves. With `FullValueClasses` and
    /// no `@JvmInline`, the class stays boxed and [`Self::FULL_VALUE`] records the structural
    /// `equals`/`hashCode`/`toString` shape.
    pub const VALUE_KEYWORD: u64 = 1 << 40;
    /// A boxed multi-field `value class` (`+FullValueClasses`, no `@JvmInline`). It is a final
    /// class with structural equality, not an unboxed inline class.
    pub const FULL_VALUE: u64 = 1 << 41;
    /// A compiler-generated structural identity member of a data or value class. This role is
    /// declaration-owned: consumers must not rediscover it from the callable's spelling.
    pub const GENERATED_STRUCTURAL_MEMBER: u64 = 1 << 42;
    /// A classifier or property wrote `final`. A classifier's [`Self::FINAL`] is its effective
    /// modality and a property records no `FINAL`, so this is what tells a written `final` from the
    /// default when a compiler plugin changes the default modality (all-open) and must keep an
    /// explicit one. A function's written `final` is its `FINAL`.
    pub const FINAL_MODIFIER: u64 = 1 << 43;
    /// The property's initializer is a literal (`"a"`, `1`, `+1`, `-1`, `true`). kotlinc names a
    /// non-`const` `val` of this shape `only 'const val' can be used in constant expressions.` when
    /// a constant expression reads it; any other non-constant read is not a compile-time constant.
    pub const LITERAL_INITIALIZER: u64 = 1 << 44;
    /// The synthesized `copy` member of a data class. Its final visibility is resolved from the
    /// class's copy-visibility annotations during signature collection; other generated members
    /// keep the visibility recorded in their inventory stub.
    pub const DATA_CLASS_COPY: u64 = 1 << 45;
    /// The class a Kotlin script compiles to.
    pub const SCRIPT: u64 = 1 << 46;
    /// The `$$result` property of a script class, holding the value of the script's last
    /// expression. kotlinc keeps it in a public field, and keeps no property for a value of type
    /// `Unit` or `Nothing`: the expression is then an ordinary statement.
    pub const SCRIPT_RESULT: u64 = 1 << 47;
    /// Internal storage for a captured value in a retained body. Its stable signature supports
    /// checked field access; it is not a Kotlin property declaration.
    pub const CAPTURE_STORAGE: u64 = 1 << 48;
    /// The classifier that is an enum entry's body. Source cannot name it as a type, and only the
    /// enum constructs it.
    pub const ENUM_ENTRY_CLASS: u64 = 1 << 49;

    pub const fn with(mut self, flag: u64, enabled: bool) -> Self {
        if enabled {
            self.0 |= flag;
        } else {
            self.0 &= !flag;
        }
        self
    }

    pub const fn has(self, flag: u64) -> bool {
        self.0 & flag != 0
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DeclarationStub {
    pub id: DeclarationId,
    pub source: SourceFileId,
    pub range: TextRange,
    /// Temporary source spelling for pass-1 lookup only. Semantic references bind to `id`.
    pub lookup_name: Option<LookupNameId>,
    /// Stable executable-unit classification only. Pass 2 receives the declaration identity and
    /// parser-native stream binding; no source-body locator or parser ID crosses the boundary.
    pub body: Option<BodyKind>,
    pub signature_inference: Option<InferredSignatureKind>,
    /// Exact ordinal in the owning class or enum-entry initialization sequence. This comes from
    /// the parser's semantic `ClassInit` stream while Pass 1 owns the AST; it is not derived from
    /// source coordinates. Only member property declarations and `init` blocks carry a value.
    pub initialization_order: Option<u32>,
    pub kind: DeclarationKind,
    pub visibility: Visibility,
    pub flags: DeclarationFlags,
}

impl DeclarationStub {
    pub const fn body_owner(self) -> BodyOwnerId {
        BodyOwnerId::from_raw(self.id.raw())
    }
}
