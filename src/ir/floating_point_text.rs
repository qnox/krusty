//! Whether common lowering folds the text of a `Float` or `Double` constant.

use super::IrFile;
use crate::compilation_target::CompilationTarget;
use crate::kotlin_version::Quirk;

impl IrFile {
    /// Decide [`IrFile::floating_point_text_at_run_time`] for a compilation for `target`:
    /// kotlinc-wasm leaves the text to the run time while the reference profile has
    /// [`Quirk::WasmFloatingPointTextIsNotConstantFolded`]. Runs once the file's profile is set,
    /// before any body is lowered.
    pub fn record_floating_point_text(&mut self, target: CompilationTarget) {
        self.floating_point_text_at_run_time = matches!(
            target,
            CompilationTarget::WasmJs | CompilationTarget::WasmWasi
        ) && self
            .reference
            .has(Quirk::WasmFloatingPointTextIsNotConstantFolded);
    }
}
