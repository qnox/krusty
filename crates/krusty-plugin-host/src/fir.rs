//! What krusty resolved about its source declarations, as the plugin host's FIR phases read it: each class
//! each class by identity, kind, declared visibility and modality, annotation classes, direct
//! supertypes and declared members and constructors, and each top-level callable.
//! The host builds kotlinc FIR declarations from these alone, so a plugin's FIR extensions see the
//! declarations krusty's frontend resolved and no source text.

use krusty_plugin_api::ir::ClassName;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClassKind {
    Class,
    Interface,
    Object,
    Enum,
    Annotation,
}

/// A declaration's modality. `None` where a declaration states none and kotlinc's default applies.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Modality {
    Final,
    Open,
    Abstract,
    Sealed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Visibility {
    Public,
    Internal,
    Protected,
    Private,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MemberKind {
    Function,
    Val,
    Var,
    /// A constructor's `name` is not read.
    PrimaryConstructor,
    SecondaryConstructor,
}

/// A declared callable: what a status transformer reads of it, and what it may change.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MemberHeader {
    pub kind: MemberKind,
    pub name: String,
    pub visibility: Visibility,
    pub modality: Option<Modality>,
    /// Whether the declaration is written `override`.
    pub is_override: bool,
    pub annotations: Vec<ClassName>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClassHeader {
    pub name: ClassName,
    pub kind: ClassKind,
    pub visibility: Visibility,
    pub modality: Option<Modality>,
    pub annotations: Vec<ClassName>,
    pub supertypes: Vec<ClassName>,
    pub members: Vec<MemberHeader>,
}

/// A function or property declared directly in a file of `package` (dot-separated).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TopLevelHeader {
    pub package: String,
    pub callable: MemberHeader,
}

/// Every declaration of a module that a status transformer is asked about.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ModuleHeaders {
    pub classes: Vec<ClassHeader>,
    pub callables: Vec<TopLevelHeader>,
}

/// What the [`ModuleHeaders`] ended with after the plugins' FIR status transformers, each list in
/// the order it was sent. A transformer's change to anything else is refused by the host.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModuleStatuses {
    pub classes: Vec<ClassStatus>,
    pub callables: Vec<MemberStatus>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClassStatus {
    pub modality: Option<Modality>,
    pub members: Vec<MemberStatus>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MemberStatus {
    pub modality: Option<Modality>,
    pub is_override: bool,
}
