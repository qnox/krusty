//! Target-dependent constant folding in checked bodies.

use super::IrFile;
use crate::compilation_target::CompilationTarget;
use crate::kotlin_version::Quirk;

impl IrFile {
    /// Whether this release folds operations with a NaN input or result in ordinary bodies.
    pub(crate) fn folds_nan_operations_in_bodies(&self) -> bool {
        self.reference
            .has(Quirk::FloatingPointNaNOperationsAreFolded)
    }

    /// Record the target's folding rules before lowering any bodies of this file.
    pub(crate) fn record_body_constant_folding(&mut self, target: CompilationTarget) {
        self.record_floating_point_text(target);
        self.fold_string_length_in_bodies =
            matches!(
                target,
                CompilationTarget::Jvm | CompilationTarget::Js | CompilationTarget::WasmWasi
            ) && self.reference.has(Quirk::StringLengthIsFoldedInBodies);
    }

    /// Record whether this target converts floating-point constants to text at run time.
    pub fn record_floating_point_text(&mut self, target: CompilationTarget) {
        self.floating_point_text_at_run_time = matches!(
            target,
            CompilationTarget::WasmJs | CompilationTarget::WasmWasi
        ) && self
            .reference
            .has(Quirk::WasmFloatingPointTextIsNotConstantFolded);
    }
}
