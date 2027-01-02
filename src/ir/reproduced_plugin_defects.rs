//! Which of a reference release's bundled-plugin defects and platform behaviors this compilation
//! reproduces. A plugin lowering asks the IR it transforms rather than the release's quirk table,
//! which stays the driver's and the IR's business.

use super::IrFile;
use crate::compilation_target::CompilationTarget;
use crate::kotlin_version::{KotlincPlatform, Quirk};

impl IrFile {
    /// Whether atomicfu's `addAndGet(delta)` evaluates its delta expression a second time after the
    /// update, as kotlinc-native's atomicfu plugin does
    /// ([`Quirk::NativeAtomicAddAndGetEvaluatesDeltaTwice`]).
    pub fn reproduces_native_atomic_add_and_get_delta_copy(&self) -> bool {
        self.reference
            .has(Quirk::NativeAtomicAddAndGetEvaluatesDeltaTwice)
    }

    /// Whether an atomic array's `size` answers the array's length on `target`, as kotlinc-wasm,
    /// which runs no atomicfu transform, leaves it to the runtime's class
    /// ([`Quirk::WasmAtomicArrayAnswersItsSize`]). Without the quirk atomicfu rejects it, as
    /// kotlinc's JVM and Native transforms do.
    pub fn reproduces_atomic_array_size(&self, target: CompilationTarget) -> bool {
        let platform = match target {
            CompilationTarget::Jvm => KotlincPlatform::Jvm,
            CompilationTarget::Native => KotlincPlatform::Native,
            CompilationTarget::WasmJs => KotlincPlatform::WasmJs,
            CompilationTarget::WasmWasi => KotlincPlatform::WasmWasi,
            CompilationTarget::Js => return false,
        };
        self.reference
            .has_on(Quirk::WasmAtomicArrayAnswersItsSize, platform)
    }

    /// Whether serialization's `write$Self` compares an array element with its default by
    /// reference ([`Quirk::SerializationComparesArrayDefaultsByReference`]).
    pub fn reproduces_array_default_compared_by_reference(&self) -> bool {
        self.reference
            .has(Quirk::SerializationComparesArrayDefaultsByReference)
    }

    /// Whether a lambda literal's run initializes its file, as Kotlin/Wasm does
    /// ([`Quirk::WasmLambdaRunInitializesItsFile`]).
    pub fn reproduces_wasm_lambda_run_file_initialization(&self) -> bool {
        self.reference.has(Quirk::WasmLambdaRunInitializesItsFile)
    }
}
