//! The settings one compilation carries through every phase.

use super::{LangFeatures, ReferenceProfile};

/// One compilation's immutable settings: the language its sources compile under and the module
/// it builds. Every phase of the compilation reads them from here rather than taking each setting
/// as a parameter of its own, so a setting a phase newly needs is already in reach.
#[derive(Clone, Debug)]
pub struct Session {
    features: LangFeatures,
    module_name: Box<str>,
}

impl Session {
    pub fn new(features: LangFeatures, module_name: &str) -> Self {
        Self {
            features,
            module_name: module_name.into(),
        }
    }

    /// The module's language features, before any source's own directives.
    pub fn features(&self) -> &LangFeatures {
        &self.features
    }

    /// What the compilation reproduces of kotlinc: its reference release and the quirks it fixes.
    pub fn reference(&self) -> ReferenceProfile {
        self.features.reference()
    }

    /// The `-module-name` the compilation builds. It reaches only diagnostics that spell it, never
    /// resolution.
    pub fn module_name(&self) -> &str {
        &self.module_name
    }
}
