//! A klib declaration deprecated at the ERROR level is refused as the platform's kotlinc refuses it.

use super::common;
use krusty::compilation_target::CompilationTarget;
use krusty::klib_libraries::{KlibLibraries, KlibLibraryInput, KlibStdlibSemantics};

/// A member function, an extension whose `@DeprecatedSinceKotlin` raises its level, and a generic
/// extension whose rendering names its type parameter.
const SOURCE: &str = "fun main() {
    val builder = StringBuilder(\"ab\")
    builder.setCharAt(0, 'c')
    val upper = builder.toString().toUpperCase()
    val removed = mutableListOf(1).remove(index = 0)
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
        // The reference records each error as `file:line:column: message`; a diagnostic of any
        // other severity keeps its severity here and so fails the comparison.
        let reported = common::diagnostic_locations(SOURCE, &records)
            .iter()
            .map(|report| format!("Use.kt:{}", report.replacen(" error:", "", 1)))
            .collect::<Vec<_>>();
        assert_eq!(reported, reference.errors, "{target:?}");
    }
}

/// Generic declarations a library made by kotlinc-native deprecates: each rendering names the
/// declared type parameters.
const GENERIC_LIBRARY: &str = "package fixture
@Deprecated(\"old function\", level = DeprecationLevel.ERROR)
fun <T : Any, U> old(first: T, second: U): T = first
@Deprecated(\"old class\", level = DeprecationLevel.ERROR)
class Old<T : Number>(val value: T)
";

const GENERIC_USE: &str = "import fixture.*
fun main() {
    old(1, 2)
    Old(3)
}
";

#[test]
fn a_deprecated_generic_library_declaration_names_its_type_parameters() {
    let Some(root) = std::env::var_os("KRUSTY_KOTLIN_NATIVE").map(std::path::PathBuf::from) else {
        assert!(
            std::env::var_os("KRUSTY_REQUIRE_KLIB").is_none(),
            "Native distribution required"
        );
        return;
    };
    let work = common::scratch_dir().expect("allocate the deprecated library directory");
    let source = work.join("Library.kt");
    std::fs::write(&source, GENERIC_LIBRARY).unwrap();
    let library = work.join("deprecatedGenerics");
    common::kotlinc_native_library(&[&source], &[], &library);
    let reference = common::reference_outcome(
        CompilationTarget::Native,
        &[("Use.kt", GENERIC_USE)],
        &["-l".to_string(), library.display().to_string()],
    )
    .expect("Native reference is required");
    assert!(!reference.accepted, "reference accepted it");
    let libraries = KlibLibraries::open(&[
        KlibLibraryInput::platform_stdlib(
            root.join("klib/common/stdlib"),
            KlibStdlibSemantics::Native,
        ),
        KlibLibraryInput::dependency(library),
    ])
    .expect("read the deprecated library");
    let records = common::front_end_diagnostic_records_with_provider(
        GENERIC_USE,
        krusty::frontend::PlatformProvider::new(
            CompilationTarget::Native,
            Box::new(libraries.for_compilation()),
        ),
        &krusty::features::LangFeatures::from_environment(),
    );
    let reported = common::diagnostic_locations(GENERIC_USE, &records)
        .iter()
        .map(|report| format!("Use.kt:{}", report.replacen(" error:", "", 1)))
        .collect::<Vec<_>>();
    assert_eq!(reported, reference.errors);
}
