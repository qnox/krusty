//! A klib declaration deprecated at the ERROR level is refused as the platform's kotlinc refuses it.

use super::common;
use krusty::compilation_target::CompilationTarget;
use krusty::klib_libraries::{KlibLibraries, KlibLibraryInput, KlibStdlibSemantics};

/// A member function, and an extension whose `@DeprecatedSinceKotlin` raises its level.
const SOURCE: &str = "fun main() {
    val builder = StringBuilder(\"ab\")
    builder.setCharAt(0, 'c')
    builder.toString().toUpperCase()
}
";

#[test]
fn a_deprecated_stdlib_declaration_is_refused_as_kotlinc_refuses_it() {
    for (target, semantics) in [
        (CompilationTarget::Native, KlibStdlibSemantics::Native),
        (CompilationTarget::WasmJs, KlibStdlibSemantics::Wasm),
        (CompilationTarget::WasmWasi, KlibStdlibSemantics::Wasm),
    ] {
        let reference = common::reference_outcome(target, &[("Use.kt", SOURCE)], &[])
            .unwrap_or_else(|| panic!("{target:?} reference is required"));
        assert!(!reference.accepted, "{target:?} reference accepted it");
        let stdlib = krusty::toolchain::kotlin_stdlib_klib(target)
            .unwrap_or_else(|| panic!("{target:?} stdlib is required"));
        let libraries =
            KlibLibraries::open(&[KlibLibraryInput::platform_stdlib(stdlib, semantics)])
                .unwrap_or_else(|error| panic!("{target:?} stdlib: {error}"));
        let records = common::front_end_diagnostic_records_with_provider(
            SOURCE,
            krusty::frontend::PlatformProvider::new(target, Box::new(libraries.for_compilation())),
            &krusty::features::LangFeatures::from_environment(),
        );
        // The reference records each error as `file:line:column: message`.
        let reported = common::diagnostic_locations(SOURCE, &records)
            .iter()
            .filter(|report| report.contains(": error: "))
            .map(|report| format!("Use.kt:{}", report.replacen(" error:", "", 1)))
            .collect::<Vec<_>>();
        assert_eq!(reported, reference.errors, "{target:?}");
    }
}
