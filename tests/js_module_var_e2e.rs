//! Kotlin/JS and Kotlin/Wasm use distinct rules for mutable imports in module files.

use krusty::compilation_target::CompilationTarget;
use krusty::features::LangFeatures;
use krusty::klib_libraries::{KlibLibraries, KlibLibraryInput, KlibStdlibSemantics};
use krusty::kotlin_version::{environment_release, KotlinVersion};

use crate::common;

const FEATURE: &str = "ProhibitVarInJsModuleFile";

#[test]
fn mutable_imports_follow_the_js_module_rules_of_each_target() {
    let has_migration = environment_release() >= KotlinVersion::V2_5_0;
    for (target, semantics, message) in [
        (
            CompilationTarget::Js,
            KlibStdlibSemantics::Plain,
            "'var' declarations are prohibited in files annotated with '@JsModule' or '@JsNonModule'. Use 'val' instead.",
        ),
        (
            CompilationTarget::WasmJs,
            KlibStdlibSemantics::Wasm,
            "'var' declarations are prohibited in files annotated with '@JsModule' without '@JsQualifier'. Instead, use 'val' or add '@JsQualifier'.",
        ),
    ] {
        let stdlib = krusty::toolchain::kotlin_stdlib_klib(target)
            .unwrap_or_else(|| panic!("{target:?} stdlib is required"));
        let libraries = KlibLibraries::open(&[KlibLibraryInput::platform_stdlib(stdlib, semantics)])
            .unwrap_or_else(|error| panic!("{target:?} stdlib: {error}"));
        for (qualifier, qualified) in [("", false), ("@file:kotlin.js.JsQualifier(\"nested\")", true)] {
            let source = format!(
                "@file:kotlin.js.JsModule(\"library\")\n\
                 @file:OptIn(kotlin.js.ExperimentalWasmJsInterop::class)\n\
                 {qualifier}\n\
                 external var mutable: Int\n\
                 external val immutable: Int\n\
                 external object Container {{ var member: Int }}\n"
            );
            let sources = [("Module.kt", source.as_str())];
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
            let reference = common::reference_outcome(target, &sources, &[])
                .unwrap_or_else(|| panic!("{target:?} reference is required"));
            assert!(reference.accepted, "{target:?}: {reference:?}");
            let warnings = check(&features);
            let warns = has_migration && !(target == CompilationTarget::WasmJs && qualified);
            if warns {
                let suffix = "This will become an error in language version 2.6. See: https://youtrack.jetbrains.com/issue/KT-88343";
                assert_eq!(
                    common::diagnostic_locations(&source, &warnings),
                    [format!("4:10: warning: {message} {suffix}")],
                    "{target:?}"
                );
            } else {
                assert!(warnings.is_empty(), "{target:?}: {warnings:?}");
            }
            if !has_migration {
                continue;
            }
            features.enable(FEATURE);
            let reference = common::reference_outcome(
                target,
                &sources,
                &[format!("-XXLanguage:+{FEATURE}")],
            )
            .unwrap_or_else(|| panic!("{target:?} reference is required"));
            let errors = check(&features);
            if warns {
                assert!(!reference.accepted);
                assert_eq!(reference.errors, [format!("Module.kt:4:10: {message}")]);
                assert_eq!(
                    common::diagnostic_locations(&source, &errors),
                    [format!("4:10: error: {message}")],
                    "{target:?}"
                );
            } else {
                assert!(reference.accepted, "{target:?}: {reference:?}");
                assert!(errors.is_empty(), "{target:?}: {errors:?}");
            }
        }
    }
}
