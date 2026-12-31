//! Native backend — Kotlin to a self-contained executable, with no JVM in the result and no other
//! compiler in the loop.
//!
//! The decisions this module implements, in order: krusty owns its runtime; krusty owns its code generator, so it emits no C; Cranelift owns instruction
//! selection and register allocation and nothing else; and the final link is krusty's, because
//! zero-toolchain cross-compilation needs it to be. The pipeline is therefore:
//!
//! checked common IR → codegen (Cranelift) → relocatable object → linker (with the runtime
//! prebuilt into krusty by `build.rs`) → static ELF executable.
//!
//! The runtime a program links against — allocator, conservative-root/precise-heap collector,
//! object model, strings, `_start`, syscalls — is freestanding C under `runtime/`, compiled once
//! when krusty is built, for every target, and carried inside the compiler ([`prebuilt`]). A user's
//! build touches no C toolchain; building krusty needs a C cross-compiler (clang) or gets no native
//! targets, and says so.
//!
//! What is here so far is the TARGET — the architecture and operating system a build names — the
//! prebuilt runtime that target's link draws on, and the LINKER that draws on it. The code
//! generator whose objects it links follows.

mod associated_objects;
pub mod bitcode;
mod c_abi;
mod captures;
pub mod cinterop;
mod classes;
mod codegen;
mod compiler_tool;
mod dependency_references;
mod included_archives;
mod interface_calls;
mod interop_libraries;
mod interop_stubs;
mod intrinsics;
mod laid_out_classes;
mod linker;
mod platform_libraries;
mod prebuilt;
mod runtime;
#[cfg(test)]
mod runtime_entries;
mod runtime_quirks;
mod runtime_shared_state;
#[cfg(test)]
mod runtime_state;
mod symbols;

#[cfg(feature = "test-support")]
pub use codegen::DriverEntry;
pub use codegen::{CraneliftBackend, DependencyOperations, Entry, BOX_RESULT_FRAME};
pub use compiler_tool::{
    compile_native, NativeCompileError, NativeCompileOptions, NativeCompiled, NativeProduct,
    NativeSource,
};
pub use interop_libraries::{signature_link, NativeKlibInputs, NativeKlibInputsOpenError};
pub use interop_stubs::BitcodeStubs;
pub use linker::{
    can_link, link_program, link_program_with_libraries, runtime_symbols, runtime_weak_symbols,
    Export, ExportKind, ImportLibrary, ProgramLinkError,
};
pub use platform_libraries::{PlatformLibraries, PlatformLibrariesError, PlatformLibraryMismatch};
pub use prebuilt::{prebuilt_available, runtime_objects};
#[cfg(feature = "test-support")]
pub use runtime_quirks::library_quirks;

/// Whether the Native compiler implements a requested `-Xbinary` setting.
pub fn supports_binary_option(name: &str, value: &str) -> bool {
    // Native lowering always checks the generic boundaries of calls through erased bridges.
    matches!((name, value), ("genericSafeCasts", "true"))
}

/// The C compiler the build script built the embedded runtime with (`KRUSTY_RUNTIME_CC`, else
/// clang), for tests that compile against the runtime's headers.
pub const RUNTIME_COMPILER: &str = env!("KRUSTY_RUNTIME_COMPILER");
pub use krusty::native_target::{Arch, NativeTarget, Os};
