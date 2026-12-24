//! The settings one compilation carries through every phase.

use super::{LangFeatures, ReferenceProfile};
use std::num::NonZeroUsize;

/// One compilation's immutable settings: the language its sources compile under and the module
/// it builds. Every phase of the compilation reads them from here rather than taking each setting
/// as a parameter of its own, so a setting a phase newly needs is already in reach.
#[derive(Clone, Debug)]
pub struct Session {
    features: LangFeatures,
    module_name: Box<str>,
    worker_threads: NonZeroUsize,
    actualizes_past_frontend_errors: bool,
}

impl Session {
    /// kotlinc's default `-module-name`, and what a diagnostic naming the module says when the
    /// caller states none.
    pub const DEFAULT_MODULE_NAME: &'static str = "main";

    pub fn new(features: LangFeatures, module_name: &str) -> Self {
        Self {
            features,
            module_name: module_name.into(),
            worker_threads: std::thread::available_parallelism().unwrap_or(NonZeroUsize::MIN),
            actualizes_past_frontend_errors: false,
        }
    }

    /// This compilation with `threads` threads for its independent work, in place of one per
    /// core the process may use.
    pub fn with_worker_threads(mut self, threads: NonZeroUsize) -> Self {
        self.worker_threads = threads;
        self
    }

    /// This compilation with its IR actualization reported past frontend errors, as kotlinc's own
    /// diagnostic test pipeline (`RUN_PIPELINE_TILL: FIR2IR`) does. kotlinc's command line stops
    /// at a frontend error and never reaches IR actualization, so only a test harness sets this.
    pub fn with_actualization_past_frontend_errors(mut self, enabled: bool) -> Self {
        self.actualizes_past_frontend_errors = enabled;
        self
    }

    /// Whether the diagnostics of IR actualization are reported although the frontend reported
    /// errors.
    pub fn actualizes_past_frontend_errors(&self) -> bool {
        self.actualizes_past_frontend_errors
    }

    /// How many threads the compilation spends on work that is independent, such as the files
    /// of one module once their signatures are final. What it produces is the same for any
    /// number.
    pub fn worker_threads(&self) -> NonZeroUsize {
        self.worker_threads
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

/// The default module compiling under `features`.
impl From<LangFeatures> for Session {
    fn from(features: LangFeatures) -> Self {
        Self::new(features, Self::DEFAULT_MODULE_NAME)
    }
}

/// The default module compiling under the default features.
impl Default for Session {
    fn default() -> Self {
        LangFeatures::default().into()
    }
}
