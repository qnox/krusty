//! The initialization annotation is diagnosed by the shared checker for the targets that publish it.

use krusty::compilation_target::CompilationTarget;
use krusty::features::LangFeatures;
use krusty::klib_libraries::{KlibLibraries, KlibLibraryInput, KlibStdlibSemantics};
use krusty::kotlin_version::{environment_release, KotlinVersion};

use crate::common;

const FEATURE: &str = "ForbidNonTopLevelEagerInitialization";
const MESSAGE: &str =
    "'@EagerInitialization' is only applicable to a top-level property with an initializer.";

#[test]
fn eager_initialization_on_a_non_initialized_or_member_property_follows_kotlinc() {
    let release = environment_release();
    let has_migration = release >= KotlinVersion::V2_5_0;
    for (target, semantics, annotation) in [
        (
            CompilationTarget::Native,
            KlibStdlibSemantics::Native,
            "kotlin.native.EagerInitialization",
        ),
        (
            CompilationTarget::WasmJs,
            KlibStdlibSemantics::Wasm,
            "kotlin.EagerInitialization",
        ),
        (
            CompilationTarget::WasmWasi,
            KlibStdlibSemantics::Wasm,
            "kotlin.EagerInitialization",
        ),
    ] {
        let source = format!(
            "@file:Suppress(\"DEPRECATION\")\n\
             @file:OptIn(kotlin.ExperimentalStdlibApi::class)\n\
             import {annotation} as InitEagerly\n\
             @InitEagerly val initialized = \"top\"\n\
             @InitEagerly val getter: String get() = \"getter\"\n\
             @InitEagerly val delegated by lazy {{ \"delegate\" }}\n\
             object Holder {{\n\
                 @InitEagerly val member = \"member\"\n\
             }}\n"
        );
        let sources = [("Initialization.kt", source.as_str())];
        let stdlib = krusty::toolchain::kotlin_stdlib_klib(target)
            .unwrap_or_else(|| panic!("{target:?} stdlib is required"));
        let libraries =
            KlibLibraries::open(&[KlibLibraryInput::platform_stdlib(stdlib, semantics)])
                .unwrap_or_else(|error| panic!("{target:?} stdlib: {error}"));
        let check = |features: &LangFeatures| {
            common::front_end_diagnostic_records_with_provider(
                &source,
                krusty::frontend::PlatformProvider::new(
                    target,
                    Box::new(libraries.for_compilation()),
                ),
                features,
            )
        };
        let mut features = LangFeatures::from_environment();
        let diagnostics = check(&features);
        let reference = common::reference_outcome(target, &sources, &[])
            .unwrap_or_else(|| panic!("{target:?} reference is required"));
        assert!(reference.accepted, "{target:?}: {reference:?}");
        if !has_migration {
            assert!(diagnostics.is_empty(), "{target:?}: {diagnostics:?}");
            continue;
        }
        let positions = ["5:1", "6:1", "8:1"];
        let warning_suffix = "This will become an error in language version 2.6. See: https://youtrack.jetbrains.com/issue/KT-89476";
        assert_eq!(
            common::diagnostic_locations(&source, &diagnostics),
            positions.map(|position| format!("{position}: warning: {MESSAGE} {warning_suffix}")),
            "{target:?}"
        );
        assert!(diagnostics.iter().all(|report| report.name
            == Some(krusty::diag::names::INAPPLICABLE_EAGER_INITIALIZATION_WARNING)));

        features.enable(FEATURE);
        let reference =
            common::reference_outcome(target, &sources, &[format!("-XXLanguage:+{FEATURE}")])
                .unwrap_or_else(|| panic!("{target:?} reference is required"));
        assert!(!reference.accepted, "{target:?}: {reference:?}");
        assert_eq!(
            reference.errors,
            positions.map(|position| format!("Initialization.kt:{position}: {MESSAGE}")),
            "{target:?} reference errors"
        );
        let diagnostics = check(&features);
        assert_eq!(
            common::diagnostic_locations(&source, &diagnostics),
            positions.map(|position| format!("{position}: error: {MESSAGE}")),
            "{target:?}"
        );
        assert!(diagnostics.iter().all(|report| report.name
            == Some(krusty::diag::names::INAPPLICABLE_EAGER_INITIALIZATION_ERROR)));
    }
}
