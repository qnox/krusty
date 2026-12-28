//! The declaration headers the host's FIR phases read; the contract is the plugin API's, framed
//! for the wire in `protocol/fir.rs`.

pub use krusty_plugin_api::fir::{
    CapturedTypeParameter, ClassHeader, ClassKind, ClassStatus, MemberHeader, MemberKind,
    MemberStatus, Modality, ModuleHeaders, ModuleStatuses, ParameterHeader, TopLevelHeader,
    TypeParameterHeader, Variance, Visibility,
};
