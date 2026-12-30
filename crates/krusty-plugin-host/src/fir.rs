//! The declaration headers the host's FIR phases read; the contract is the plugin API's, framed
//! for the wire in `protocol/fir.rs`.

pub use krusty_plugin_api::fir::{
    AnnotationHeader, AnnotationValue, CapturedTypeParameter, ClassHeader, ClassKind, ClassStatus,
    GeneratedCallable, GeneratedClass, GeneratedDeclarations, GeneratedMember, GeneratedTopLevel,
    MemberHeader, MemberKind, MemberStatus, Modality, Modifiers, ModuleHeaders, ModuleStatuses,
    ParameterHeader, TopLevelHeader, TypeParameterHeader, Variance, Visibility,
};
