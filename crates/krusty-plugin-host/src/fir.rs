//! What krusty resolved about its source classes, as the plugin host's FIR phases read it: each class
//! by identity, kind, declared modality, annotation classes, direct supertypes and declared members.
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
pub enum MemberKind {
    Function,
    Property,
}

/// A declared member: what a status transformer reads of it, and what it may change.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MemberHeader {
    pub kind: MemberKind,
    pub name: String,
    pub modality: Option<Modality>,
    /// Whether the declaration is written `override`.
    pub is_override: bool,
    pub annotations: Vec<ClassName>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClassHeader {
    pub name: ClassName,
    pub kind: ClassKind,
    pub modality: Option<Modality>,
    pub annotations: Vec<ClassName>,
    pub supertypes: Vec<ClassName>,
    pub members: Vec<MemberHeader>,
}

/// What each class and its members ended with after the plugins' FIR status transformers, in the
/// order the headers were sent.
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
