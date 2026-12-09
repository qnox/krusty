//! Target-dependent folding rules for constants in ordinary bodies.

use super::IrFile;
use crate::compilation_target::CompilationTarget;
use crate::kotlin_version::{KotlincPlatform, Quirk};

impl IrFile {
    /// Whether this release folds numeric operations on a NaN constant operand in ordinary code.
    pub(crate) fn folds_nan_operands(&self) -> bool {
        self.reference.has(Quirk::NanOperandFoldedToConstant)
    }

    /// Whether this release recognizes numeric steps in its ordinary body evaluator.
    pub(crate) fn folds_numeric_step_calls(&self) -> bool {
        self.reference.has(Quirk::NumericStepCallsAreFolded)
    }

    /// Record the target's folding decisions before any body is lowered.
    pub(crate) fn record_body_constant_folding(&mut self, target: CompilationTarget) {
        let string_length = Quirk::StringLengthIsFoldedInBodies;
        self.string_length_at_run_time = !match target {
            CompilationTarget::Jvm => self.reference.has_on(string_length, KotlincPlatform::Jvm),
            CompilationTarget::Js => self.reference.has(string_length),
            CompilationTarget::WasmWasi => self
                .reference
                .has_on(string_length, KotlincPlatform::WasmWasi),
            CompilationTarget::Native => true,
            CompilationTarget::WasmJs => false,
        };
        self.record_floating_point_text(target);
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
