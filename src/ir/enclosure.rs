//! Executable enclosure, compilation-unit class ownership, and installed interface overrides.

use super::{ClassId, FunId};

/// The executable scope a local, anonymous or generated class is declared in. A backend realizes it
/// as its own enclosure record (the JVM's `EnclosingMethod`).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum IrEnclosure {
    /// A function body, or a local function's own function.
    Function(FunId),
    /// A function's default-argument stub (`$default`).
    DefaultFunction(FunId),
    /// The body of an `@IntroducedAt` overload of an inline function: its own method, named like
    /// the function and taking the parameters the overload keeps. `wrapper` indexes the function's
    /// [`super::FunctionFacts::version_wrappers`].
    VersionWrapper { function: FunId, wrapper: u32 },
    /// A suspend lambda's body. Whether the lambda is a scope of its own is the backend's: one it
    /// realizes as a class of its own encloses what the body declares, and otherwise the body's
    /// declarations belong to the scope the lambda is written in (see
    /// [`super::FunctionFacts::written_in`]).
    Lambda(FunId),
    /// A source property accessor. The common IR keeps the property identity and accessor role;
    /// each backend resolves that pair through its finalized property realization.
    PropertyAccessor {
        property: crate::fir::PropertyId,
        setter: bool,
    },
    /// A source constructor. `ordinal == 0` is the primary declaration and later ordinals are
    /// secondary declarations in source order. Its physical descriptor remains backend-owned.
    Constructor { class: ClassId, ordinal: u32 },
    /// A constructor's default-argument synthetic overload (`ordinal == 0` primary, `> 0`
    /// secondary). Its physical descriptor remains backend-owned.
    DefaultConstructor { class: ClassId, ordinal: u32 },
    /// A top-level property initializer: the file itself.
    File,
    /// A classifier's property initializer or `init` block.
    ClassInitializer(ClassId),
    /// A classifier as a whole rather than any of its code: a class a backend generates for the
    /// classifier's own use, such as an annotation implementation shared by all its instantiations.
    Classifier(ClassId),
}

/// Which compilation unit emits a class's storage, constructors, and dispatch tables.
///
/// A library class has exactly one owner among the dependency support units of a program, though
/// a later unit may still need a final member of it, which no dispatch table reaches. That unit
/// carries the class as [`ClassOwnership::EarlierUnit`]: the declaration facts its members read
/// (fields, type parameters, supertypes) and the final member functions it adds, with the layout,
/// constructors, and every dispatched member left to the unit that owns the class.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ClassOwnership {
    /// This unit emits the class.
    #[default]
    ThisUnit,
    /// An earlier unit emitted the class; this unit contributes only final member functions.
    EarlierUnit,
    /// No unit emits the class: it is declared only in code the backend dropped.
    Unwritten,
}

/// A method of a class overriding a member of an interface or a superclass a KLIB lowering unit
/// installed in the same file ([`super::IrClass::installed_interface_overrides`]).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct IrInstalledOverride {
    pub implementation: FunId,
    pub overridden: FunId,
}
