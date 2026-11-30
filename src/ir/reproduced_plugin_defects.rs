//! Which of a reference release's bundled-plugin defects this compilation reproduces. A plugin
//! lowering asks the IR it transforms rather than the release's quirk table, which stays the
//! driver's and the IR's business.

use super::IrFile;
use crate::kotlin_version::Quirk;

impl IrFile {
    /// Whether atomicfu's `addAndGet(delta)` evaluates its delta expression a second time after the
    /// update, as kotlinc-native's atomicfu plugin does
    /// ([`Quirk::NativeAtomicAddAndGetEvaluatesDeltaTwice`]).
    pub fn reproduces_native_atomic_add_and_get_delta_copy(&self) -> bool {
        self.reference
            .has(Quirk::NativeAtomicAddAndGetEvaluatesDeltaTwice)
    }

    /// Whether a lambda literal's run initializes its file, as Kotlin/Wasm before 2.5 does
    /// ([`Quirk::WasmLambdaRunInitializesItsFile`]).
    pub fn reproduces_wasm_lambda_run_file_initialization(&self) -> bool {
        self.reference.has(Quirk::WasmLambdaRunInitializesItsFile)
    }
}
