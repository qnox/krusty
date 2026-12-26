//! The `codegen/box` corpus through krusty's native pipeline.
//!
//! Every case is a Kotlin source set with `fun box(): String` that returns `"OK"` when the compiler
//! got it right. Its Kotlin files are compiled together by krusty's own code generator with a
//! program entry that prints `box()`'s result, linked by krusty's linker against the prebuilt
//! runtime, and RUN; the executable must print `OK` and exit cleanly. The driver, the verdict and
//! the committed ratchet are every runnable target's (`box_lane`); this file is what is Native's.
//!
//! Multi-file cases use the production source-set path. Multi-module cases are analyzed one source
//! module at a time against generated KLIB dependencies, while one target emission session retains
//! the program backend state; folded `dependsOn` sources remain common inputs rather than being
//! flattened into platform sources.

use std::path::Path;
use std::process::Command;

use super::common::native_backend::{native_box_outcome, NativeBox};
use krusty::conformance::TestTarget;
use krusty_native::{CraneliftBackend, Entry, NativeTarget};

use super::box_lane::{self, Lane, ModuleCase, Outcome};
use super::box_ratchet::Platform;

#[path = "kotlin_box_native_conformance/projected_library_types.rs"]
mod projected_library_types;

/// The prefix the native backend puts on every decline; what follows names the construct.
const DECLINE_PREFIX: &str = "krusty: the native backend does not support ";

fn host() -> Option<NativeTarget> {
    let target = NativeTarget::host()?;
    (krusty_native::can_link(target) && box_lane::stdlib_klib_available(TestTarget::Native))
        .then_some(target)
}

/// Why a case is outside this harness before any compilation, or `None` when it applies.
fn not_applicable(src: &str) -> Option<&'static str> {
    // A case that NAMES its backends and does not name this one is written for a platform this is
    // not: `// TARGET_BACKEND: JVM` over `object : Runnable` is a program about the JDK, and
    // compiling it here means resolving `java.lang.Runnable` for a target that has no JDK. The
    // widening that admitted them was deliberate and its own comment said when to withdraw it —
    // "when the native target grows its own frontend semantics (klib ingestion, phase 7)" — which
    // is what the klib provider is.
    if !krusty::conformance::backend_targeted(src, &["NATIVE"]) {
        return Some(box_lane::TARGETED_AT_ANOTHER_BACKEND);
    }
    // Backend mutes are target-specific. A JVM mute cannot hide a shared-frontend or common-IR
    // failure from the Native lane; that failure belongs in this lane's exact outcome ratchet.
    if krusty::conformance::backend_muted(src, &["NATIVE"]) {
        return Some("muted on the native backend");
    }
    if krusty::conformance::directive(src, "FULL_JDK") {
        return Some("requires the JDK runtime");
    }
    None
}

#[test]
fn native_applicability_uses_native_directives_not_jvm_mutes() {
    assert_eq!(
        not_applicable("// TARGET_BACKEND: NATIVE\n// IGNORE_BACKEND: JVM\nfun box() = \"OK\""),
        None,
        "a JVM-only mute must not remove Native coverage"
    );
    assert_eq!(
        not_applicable("// TARGET_BACKEND: NATIVE\n// IGNORE_BACKEND: NATIVE"),
        Some("muted on the native backend")
    );
    assert_eq!(
        not_applicable("// TARGET_BACKEND: JVM\nfun box() = \"OK\""),
        Some(box_lane::TARGETED_AT_ANOTHER_BACKEND)
    );
    assert_eq!(
        not_applicable("// TARGET_BACKEND: ANY\nfun box() = \"OK\""),
        None
    );
    assert_eq!(
        not_applicable("// IGNORE_BACKEND: ANY\nfun box() = \"OK\""),
        Some("muted on the native backend")
    );
    assert_eq!(
        not_applicable("// KJS_WITH_FULL_RUNTIME\n// JVM_TARGET: 1.8\nfun box() = \"OK\""),
        None,
        "another backend's runner options do not remove Native coverage"
    );
    assert_eq!(
        not_applicable("import kotlin.experimental.ExperimentalTypeInference\nfun box() = \"OK\""),
        None,
        "an annotation name is not an unmodeled compiler option"
    );
    assert_eq!(
        not_applicable("// MODULE: lib\nfun answer() = \"OK\""),
        None,
        "a missing harness topology is an expected failure, not an exclusion"
    );
}

/// Why an applicable case cannot yet be constructed by this runner.
fn harness_limitation(src: &str) -> Option<&'static str> {
    let configuration =
        krusty::conformance::platform_compiler_configuration(src, TestTarget::Native).ok()?;
    configuration
        .arguments
        .iter()
        .filter_map(|arg| arg.strip_prefix("-Xbinary="))
        .filter_map(|binary| binary.split_once('='))
        .any(|(option, setting)| {
            option == "genericSafeCasts" && !krusty_native::supports_binary_option(option, setting)
        })
        .then_some("Native compiler options are not modeled by the harness")
}

#[test]
fn applicable_harness_gaps_are_expected_failures() {
    assert_eq!(
        harness_limitation(
            "// FREE_COMPILER_ARGS: -Xbinary=genericSafeCasts=false\nfun box() = \"OK\""
        ),
        Some("Native compiler options are not modeled by the harness")
    );
    assert_eq!(
        harness_limitation(
            "// FREE_COMPILER_ARGS: -Xbinary=genericSafeCasts=true\nfun box() = \"OK\""
        ),
        None
    );
}

struct NativeLane {
    target: Option<NativeTarget>,
}

/// The KLIB backend that writes Native module libraries for `target`.
fn library_backend(
    target: krusty_native::NativeTarget,
    directive_source: &str,
) -> Result<krusty::klib::backend::KlibBackend, Outcome> {
    let features = krusty::features::LangFeatures::from_source_in_environment(directive_source);
    krusty::klib::backend::KlibBackend::new(
        krusty::klib::write::KlibPlatform::Native,
        krusty::klib::write::KlibStamp::new(
            krusty::kotlin_version::environment_release(),
            features.language_version(),
        ),
    )
    .with_annotations_in_metadata(features.has("AnnotationsInMetadata"))
    .with_native_target(target)
    .map_err(|error| Outcome::Harness(error.to_string()))
}

impl NativeLane {
    fn run_artifacts(
        &self,
        scratch: &Path,
        stem: &str,
        suffix: &str,
        source: &str,
        program: box_lane::CompiledProgram,
    ) -> Outcome {
        let target = self.target.expect("checked by `unavailable`");
        let objects = program
            .artifacts
            .iter()
            .filter_map(|(name, object)| name.ends_with(".o").then_some(object))
            .collect::<Vec<_>>();
        if objects.is_empty() {
            return Outcome::Frontend(
                "the frontend produced no checked file and said nothing".to_string(),
            );
        }
        let object_refs = objects
            .iter()
            .map(|object| object.as_slice())
            .collect::<Vec<_>>();
        let image = match krusty_native::link_program_with_libraries(
            &object_refs,
            &program.native_imports,
            target,
        ) {
            Ok(image) => image,
            Err(error) => {
                return box_lane::retain_failure(
                    &format!("native-{stem}-{suffix}"),
                    source,
                    &program.artifacts,
                    Outcome::Failed(format!("link: {error}")),
                );
            }
        };
        let executable = scratch.join(format!(
            "{stem}-{suffix}-{}-{}",
            std::process::id(),
            rayon::current_thread_index().unwrap_or(0)
        ));
        if let Err(error) = std::fs::write(&executable, &image) {
            return Outcome::Harness(format!("writing the executable: {error}"));
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            if let Err(error) =
                std::fs::set_permissions(&executable, std::fs::Permissions::from_mode(0o755))
            {
                return Outcome::Harness(format!("setting executable permissions: {error}"));
            }
        }
        let outcome = box_lane::run_program(Command::new(&executable).env_clear());
        let mut artifacts = program.artifacts;
        artifacts.push(("program.elf".into(), image));
        let outcome = box_lane::retain_failure(
            &format!("native-{stem}-{suffix}"),
            source,
            &artifacts,
            outcome,
        );
        let _ = std::fs::remove_file(&executable);
        outcome
    }
}

impl Lane for NativeLane {
    fn compile_klib_modules_and_run(
        &self,
        scratch: &Path,
        stem: &str,
        modules: &[krusty::conformance::ModuleUnit],
        directive_source: &str,
    ) -> Outcome {
        let target = self.target.expect("checked by `unavailable`");
        let backend = CraneliftBackend::new(target)
            .with_entry(Entry::Box)
            .verified();
        let library = match library_backend(target, directive_source) {
            Ok(library) => library,
            Err(outcome) => return outcome,
        };
        let program = match box_lane::compile_modules_from_klibs(
            ModuleCase {
                scratch,
                stem,
                modules,
            },
            directive_source,
            TestTarget::Native,
            &backend,
            &library,
            DECLINE_PREFIX,
        ) {
            Ok(program) => program,
            Err(outcome) => return outcome,
        };
        self.run_artifacts(scratch, stem, "klib-modules", directive_source, program)
    }

    fn platform(&self) -> Platform {
        Platform::Native
    }

    fn label(&self) -> &'static str {
        "Native"
    }
    fn env_infix(&self) -> &'static str {
        "NATIVE"
    }

    fn test_target(&self) -> TestTarget {
        TestTarget::Native
    }

    fn unavailable(&self) -> Option<String> {
        self.target.is_none().then(|| {
            "no prebuilt native runtime for this host, or no Kotlin/Native stdlib KLIB".to_string()
        })
    }

    fn not_applicable(&self, src: &str) -> Option<&'static str> {
        not_applicable(src)
    }

    fn harness_limitation(&self, src: &str) -> Option<&'static str> {
        harness_limitation(src)
    }

    fn compile_and_run(
        &self,
        scratch: &Path,
        stem: &str,
        sources: &[(String, String)],
        directive_source: &str,
    ) -> Outcome {
        let target = self.target.expect("checked by `unavailable`");
        let backend = CraneliftBackend::new(target)
            .with_entry(Entry::Box)
            .verified();
        let program = match box_lane::compile(
            sources,
            directive_source,
            TestTarget::Native,
            &backend,
            "box",
            DECLINE_PREFIX,
        ) {
            Ok(program) => program,
            Err(outcome) => return outcome,
        };
        self.run_artifacts(scratch, stem, "single", directive_source, program)
    }

    fn compile_modules_and_run(
        &self,
        scratch: &Path,
        stem: &str,
        modules: &[krusty::conformance::ModuleUnit],
        directive_source: &str,
    ) -> Outcome {
        let Some(entry_module) = modules.last() else {
            return Outcome::Harness("a module graph has no final source module".to_string());
        };
        let target = self.target.expect("checked by `unavailable`");
        let backend = CraneliftBackend::new(target)
            .with_entry(Entry::Box)
            .with_entry_module(entry_module.name.clone())
            .verified();
        let metadata = match library_backend(target, directive_source) {
            Ok(metadata) => metadata,
            Err(outcome) => return outcome,
        };
        let program = match box_lane::compile_modules(
            ModuleCase {
                scratch,
                stem,
                modules,
            },
            directive_source,
            TestTarget::Native,
            &backend,
            &metadata,
            DECLINE_PREFIX,
        ) {
            Ok(program) => program,
            Err(outcome) => return outcome,
        };
        self.run_artifacts(scratch, stem, "modules", directive_source, program)
    }
}

#[test]
fn native_calls_a_constructor_with_actualized_unsigned_parameters() {
    let source =
        include_str!("box_regressions/multimodule/unsignedConstructorAcrossFragmentFiles.kt");
    let stem = "unsignedConstructorAcrossFragmentFiles";
    let target = host().expect("Native KLIB/runtime is required for this test");
    let lane = NativeLane {
        target: Some(target),
    };
    let backend = CraneliftBackend::new(target)
        .with_entry(Entry::Box)
        .verified();
    let features = krusty::features::LangFeatures::from_source_in_environment(source);
    let program = box_lane::with_source_fragments(source, |inputs| {
        box_lane::compile_source_inputs_with_features(
            inputs,
            source,
            TestTarget::Native,
            &backend,
            "box",
            DECLINE_PREFIX,
            &features,
        )
    })
    .expect("the shared program compiles");
    assert_eq!(
        lane.run_artifacts(
            &std::env::temp_dir(),
            stem,
            "explicit-fragments",
            source,
            program
        ),
        Outcome::Pass,
    );
}

#[test]
fn kotlin_codegen_box_native_conformance() {
    box_lane::run(&NativeLane { target: host() });
}

#[test]
fn native_dependency_interface_aliases_join_by_identity() {
    let source = include_str!("box_regressions/multimodule/nativeInterfaceAliasJoin.kt");
    super::box_reference_classes::checked_box(source, "nativeInterfaceAliasJoin")
        .expect("pinned kotlinc must run the exact KLIB module graph");
    assert_eq!(
        run_native_abi_case(source, "nativeInterfaceAliasJoin"),
        Outcome::Pass,
        "consumer files must share interface import numbers and join their aliases"
    );
}

fn assert_native_library_abi_case(source: &str, stem: &str, message: &str) {
    super::box_reference_classes::checked_box(source, stem)
        .expect("pinned kotlinc must run the exact KLIB module graph");
    assert_eq!(
        run_native_abi_case(source, stem),
        Outcome::Pass,
        "{message}"
    );
}

#[test]
fn native_library_class_calls_super_of_a_method_of_its_own_library() {
    assert_native_library_abi_case(
        include_str!("box_regressions/multimodule/DependencyBodySuperCallsMethodOfLibraryClass.kt"),
        "DependencyBodySuperCallsMethodOfLibraryClass",
        "a library class must call the base method of its own library through super",
    );
}

#[test]
fn native_library_class_calls_super_of_open_and_final_members_of_its_own_library() {
    assert_native_library_abi_case(
        include_str!(
            "box_regressions/multimodule/DependencyBodySuperCallsOpenAndFinalMembersOfLibraryClass.kt"
        ),
        "DependencyBodySuperCallsOpenAndFinalMembersOfLibraryClass",
        "a library class must call open and final base members of its own library through super",
    );
}

#[test]
fn native_library_body_smart_casts_a_stable_property_after_its_null_test() {
    let source =
        include_str!("box_regressions/multimodule/DependencyBodySmartCastsStableProperty.kt");
    super::box_reference_classes::checked_box(source, "DependencyBodySmartCastsStableProperty")
        .expect("pinned kotlinc must run the exact KLIB module graph");
    assert_eq!(
        run_native_abi_case(source, "DependencyBodySmartCastsStableProperty"),
        Outcome::Pass,
        "a library body must read a smart-cast stable property as its non-null type"
    );
}

#[test]
fn native_library_private_class_delegation_leaves_superclass_defaults() {
    let source =
        include_str!("box_regressions/multimodule/DependencyBodyDelegatesToSuperclassDefaults.kt");
    super::box_reference_classes::checked_box(
        source,
        "DependencyBodyDelegatesToSuperclassDefaults",
    )
    .expect("pinned kotlinc must run the exact KLIB module graph");
    assert_eq!(
        run_native_abi_case(source, "DependencyBodyDelegatesToSuperclassDefaults"),
        Outcome::Pass,
        "a private class's delegation must take the superclass constructor's defaults"
    );
}

#[test]
fn native_library_constructor_reads_a_companion_property_runs() {
    let source =
        include_str!("box_regressions/multimodule/DependencyConstructorReadsCompanionProperty.kt");
    let stem = "DependencyConstructorReadsCompanionProperty";
    super::box_reference_classes::checked_box(source, stem)
        .expect("pinned kotlinc must run the exact KLIB module graph");
    let target = host().expect("Native KLIB/runtime is required for this test");
    let lane = NativeLane {
        target: Some(target),
    };
    let modules = krusty::conformance::split_modules(source).expect("valid module test shape");
    let units = krusty::conformance::module_units(&modules);
    assert_eq!(
        lane.compile_klib_modules_and_run(
            &std::env::temp_dir(),
            &format!("native-{stem}"),
            &units,
            source
        ),
        Outcome::Pass,
        "a constructor argument read from a companion must be lowered from its KLIB"
    );
}

/// A library member tests a `lateinit` property of its class through `::property.isInitialized`.
#[test]
fn native_official_dependency_tests_whether_a_lateinit_property_is_initialized_runs() {
    run_native_against_official_producer(
        include_str!("box_regressions/multimodule/DependencyTestsLateinitInitialization.kt"),
        "DependencyTestsLateinitInitialization",
    );
}

#[test]
fn native_library_class_with_vararg_constructor_runs() {
    let source =
        include_str!("box_regressions/multimodule/DependencyClassWithVarargConstructor.kt");
    let stem = "DependencyClassWithVarargConstructor";
    super::box_reference_classes::checked_box(source, stem)
        .expect("pinned kotlinc must run the exact KLIB module graph");
    let target = host().expect("Native KLIB/runtime is required for this test");
    let lane = NativeLane {
        target: Some(target),
    };
    let modules = krusty::conformance::split_modules(source).expect("valid module test shape");
    let units = krusty::conformance::module_units(&modules);
    assert_eq!(
        lane.compile_klib_modules_and_run(
            &std::env::temp_dir(),
            &format!("native-{stem}"),
            &units,
            source
        ),
        Outcome::Pass,
        "a class with a vararg constructor must be lowered from its KLIB"
    );
}

#[test]
fn native_library_body_runs_a_restricted_suspension_lambda() {
    let source =
        include_str!("box_regressions/multimodule/DependencyBodyRunsRestrictedSuspensionLambda.kt");
    super::box_reference_classes::checked_box(
        source,
        "DependencyBodyRunsRestrictedSuspensionLambda",
    )
    .expect("pinned kotlinc must run the exact KLIB module graph");
    assert_eq!(
        run_native_abi_case(source, "DependencyBodyRunsRestrictedSuspensionLambda"),
        Outcome::Pass,
        "a library body must run a lambda whose receiver restricts suspension"
    );
}

#[test]
fn native_dependency_interface_call_reaches_a_unit_parameter_implementor() {
    let source = include_str!("box_regressions/multimodule/dependencyInterfaceUnitImplementor.kt");
    super::box_reference_classes::checked_box(source, "dependencyInterfaceUnitImplementor")
        .expect("pinned kotlinc must run the exact KLIB module graph");
    assert_eq!(
        run_native_abi_case(source, "dependencyInterfaceUnitImplementor"),
        Outcome::Pass,
        "an implementor with a Unit parameter must be reached through a dependency interface"
    );
}

#[test]
fn native_math_floor_and_ceil_round_toward_the_right_infinity() {
    let source = include_str!("box_regressions/mathFloorCeil.kt");
    expect_native_klib_box(source, "nativeMathFloorCeil");
}

#[test]
fn native_dependency_annotation_property_read_runs() {
    let source = include_str!("box_regressions/multimodule/dependencyAnnotationPropertyRead.kt");
    super::box_reference_classes::checked_box(source, "dependencyAnnotationPropertyRead")
        .expect("pinned kotlinc must run the exact KLIB module graph");
    assert_eq!(
        run_native_abi_case(source, "dependencyAnnotationPropertyRead"),
        Outcome::Pass,
        "a property of a dependency's annotation instance must read through its exported accessor"
    );
}

#[test]
fn native_dependency_annotation_class_instance_check_runs() {
    let source = include_str!("box_regressions/multimodule/dependencyAnnotationInstanceCheck.kt");
    super::box_reference_classes::checked_box(source, "dependencyAnnotationInstanceCheck")
        .expect("pinned kotlinc must run the exact KLIB module graph");
    assert_eq!(
        run_native_abi_case(source, "dependencyAnnotationInstanceCheck"),
        Outcome::Pass,
        "a library body must test a value against its annotation class"
    );
}

#[test]
fn native_map_entry_call_reaches_whoever_made_the_entry() {
    let source = include_str!("box_regressions/multimodule/mapEntryByMaker.kt");
    super::box_reference_classes::checked_box(source, "mapEntryByMaker")
        .expect("pinned kotlinc must run the exact KLIB module graph");
    assert_eq!(
        run_native_abi_case(source, "mapEntryByMaker"),
        Outcome::Pass,
        "an entry of a library class and a runtime entry must each answer through their own members"
    );
}

#[test]
fn native_list_plus_assign_reaches_whoever_made_the_list() {
    let source = include_str!("box_regressions/multimodule/mutableListAlgorithmsByMaker.kt");
    super::box_reference_classes::checked_box(source, "mutableListAlgorithmsByMaker")
        .expect("pinned kotlinc must run the exact KLIB module graph");
    assert_eq!(
        run_native_abi_case(source, "mutableListAlgorithmsByMaker"),
        Outcome::Pass,
        "a list of a library class and a runtime list must each take `+=` through their own members"
    );
}

#[test]
fn native_library_body_calls_its_own_suspend_function() {
    let source =
        include_str!("box_regressions/multimodule/DependencyBodyCallsItsOwnSuspendFunction.kt");
    super::box_reference_classes::checked_box(source, "DependencyBodyCallsItsOwnSuspendFunction")
        .expect("pinned kotlinc must run the exact KLIB module graph");
    assert_eq!(
        run_native_abi_case(source, "DependencyBodyCallsItsOwnSuspendFunction"),
        Outcome::Pass,
        "a library body must call a suspend function its library declares"
    );
}

#[test]
fn native_count_trailing_zero_bits_reaches_the_runtime() {
    let source = include_str!("box_regressions/countTrailingZeroBits.kt");
    expect_native_klib_box(source, "nativeCountTrailingZeroBits");
}

#[test]
fn native_class_member_overriding_an_interface_member_dispatches_virtually() {
    let source = include_str!("box_regressions/classMemberOverridesInterfaceMember.kt");
    expect_native_klib_box(source, "nativeClassMemberOverridesInterfaceMember");
}

#[test]
fn native_array_list_ensure_capacity_grows_its_storage() {
    let source = include_str!("box_regressions/arrayListEnsureCapacityGrowth.kt");
    expect_native_klib_box(source, "nativeArrayListEnsureCapacityGrowth");
}

/// PLATFORM-SPECIFIC: only on Native is a built list an `ArrayList` (on the JVM `buildList`
/// returns a `ListBuilder`, so the cast fails there). Kotlin/Native's `ArrayList.ensureCapacity`
/// never checks mutability, unlike its writers: it returns early for a request the storage
/// satisfies and otherwise registers a modification and grows. A built list therefore accepts the
/// call while it still refuses a write.
#[test]
fn native_ensure_capacity_on_a_built_array_list_does_not_check_mutability() {
    let source = "fun box(): String {\n\
         \x20   val built = buildList<Int> { add(1) } as ArrayList<Int>\n\
         \x20   built.ensureCapacity(1000)\n\
         \x20   try {\n\
         \x20       built.add(2)\n\
         \x20       return \"a built list accepted a write\"\n\
         \x20   } catch (e: UnsupportedOperationException) {\n\
         \x20   }\n\
         \x20   return if (built.size == 1 && built[0] == 1) \"OK\" else \"content ${built.size}\"\n\
         }\n";
    expect_native_only_box(source, "nativeEnsureCapacityOnBuiltList");
}

#[test]
fn native_library_private_class_delegates_to_a_dependency_class_constructor() {
    let source = include_str!(
        "box_regressions/multimodule/DependencyBodyConstructsPrivateClassBelowDependencyClass.kt"
    );
    super::box_reference_classes::checked_box(
        source,
        "DependencyBodyConstructsPrivateClassBelowDependencyClass",
    )
    .expect("pinned kotlinc must run the exact KLIB module graph");
    assert_eq!(
        run_native_abi_case(
            source,
            "DependencyBodyConstructsPrivateClassBelowDependencyClass"
        ),
        Outcome::Pass,
        "a private class's constructor must reach the dependency superclass constructor"
    );
}

#[test]
fn native_library_interface_private_member_called_by_a_default_runs() {
    let source = include_str!(
        "box_regressions/multimodule/DependencyInterfacePrivateMemberCalledByDefault.kt"
    );
    super::box_reference_classes::checked_box(
        source,
        "DependencyInterfacePrivateMemberCalledByDefault",
    )
    .expect("pinned kotlinc must run the exact KLIB module graph");
    assert_eq!(
        run_native_abi_case(source, "DependencyInterfacePrivateMemberCalledByDefault"),
        Outcome::Pass,
        "a private member of a library interface must run as the member itself"
    );
}

#[test]
fn native_library_object_literal_reads_a_lazy_delegated_property() {
    run_native_against_official_producer(
        include_str!("box_regressions/multimodule/DependencyBodyDelegatesObjectLiteralProperty.kt"),
        "DependencyBodyDelegatesObjectLiteralProperty",
    );
}

#[test]
fn native_official_dependency_interface_default_calls_a_private_member_in_a_lambda_runs() {
    run_native_against_official_producer(
        include_str!(
            "box_regressions/multimodule/DependencyInterfaceDefaultCallsAPrivateMemberInALambda.kt"
        ),
        "DependencyInterfaceDefaultCallsAPrivateMemberInALambda",
    );
}

#[test]
fn native_reified_suspend_inline_extension_from_a_library_runs() {
    let source = include_str!("box_regressions/multimodule/reifiedSuspendInlineExtension.kt");
    super::box_reference_classes::checked_box(source, "reifiedSuspendInlineExtension")
        .expect("pinned kotlinc must run the exact KLIB module graph");
    assert_eq!(
        run_native_abi_case(source, "reifiedSuspendInlineExtension"),
        Outcome::Pass,
        "a reified suspend inline extension of a library must expand in the consumer"
    );
}

#[test]
fn native_lambdas_converted_to_a_dependency_fun_interface_answer_by_identity() {
    let source = include_str!("box_regressions/multimodule/dependencyFunInterfaceLambda.kt");
    super::box_reference_classes::checked_box(source, "dependencyFunInterfaceLambda")
        .expect("pinned kotlinc must run the exact KLIB module graph");
    assert_eq!(
        run_native_abi_case(source, "dependencyFunInterfaceLambda"),
        Outcome::Pass,
        "a lambda converted to a dependency's fun interface must answer the dependency's calls"
    );
}

#[test]
fn native_a_lambda_converted_to_a_dependency_fun_interface_inherits_its_defaults() {
    let programs = [
        (
            "dependencyFunInterfaceDefaultProperty",
            include_str!("box_regressions/multimodule/dependencyFunInterfaceDefaultProperty.kt"),
        ),
        (
            "dependencyFunInterfaceDefaultVarSetter",
            include_str!("box_regressions/multimodule/dependencyFunInterfaceDefaultVarSetter.kt"),
        ),
    ];
    for (stem, source) in programs {
        super::box_reference_classes::checked_box(source, stem)
            .expect("pinned kotlinc must run the exact KLIB module graph");
        assert_eq!(
            run_native_abi_case(source, stem),
            Outcome::Pass,
            "{stem}: a converted object must answer a dependency interface's inherited defaults"
        );
    }
}

#[test]
fn native_library_object_values_preserve_identity() {
    let source = include_str!("box_regressions/libraryObjectValues.kt");
    expect_native_klib_box(source, "nativeLibraryObjectValues");
}

#[test]
fn native_library_generic_any_override_uses_the_canonical_vtable_slot() {
    let source = include_str!("box_regressions/multimodule/libraryGenericAnyOverride.kt");
    super::box_reference_classes::checked_box(source, "libraryGenericAnyOverride")
        .expect("pinned kotlinc must run the exact KLIB module graph");
    assert_eq!(
        run_native_abi_case(source, "libraryGenericAnyOverride"),
        Outcome::Pass,
        "generic KLIB implementation must dispatch its Any.toString override"
    );
}

/// A default lambda an inline function expands keeps the values of its own parameters and of the
/// callee's parameters it captures: each answers what the program computes under kotlinc.
#[test]
fn native_an_inlined_default_lambda_restores_its_parameters_and_captures() {
    let source = include_str!("box_regressions/inlineDefaultLambdaParametersAndCaptures.kt");
    expect_native_klib_box(source, "nativeInlineDefaultLambdaParametersAndCaptures");
}

#[test]
fn native_a_hash_set_copies_the_collection_it_is_given() {
    let source = include_str!("box_regressions/hashSetCopyConstructor.kt");
    expect_native_klib_box(source, "nativeHashSetCopyConstructor");
}

#[test]
fn native_a_byte_array_decodes_to_a_string() {
    let source = include_str!("box_regressions/byteArrayDecodeToString.kt");
    expect_native_klib_box(source, "nativeByteArrayDecodeToString");
}

#[test]
fn native_a_not_null_member_delegate_holds_what_was_written_to_it() {
    let source = include_str!("box_regressions/notNullDelegateMember.kt");
    expect_native_klib_box(source, "nativeNotNullDelegateMember");
}

#[test]
fn native_a_local_not_null_delegate_is_read_through_a_capture() {
    let source = include_str!("box_regressions/notNullDelegateLocalCapture.kt");
    expect_native_klib_box(source, "nativeNotNullDelegateLocalCapture");
}

#[test]
fn native_a_not_null_delegate_is_rewritten() {
    let source = include_str!("box_regressions/notNullDelegateRewritten.kt");
    expect_native_klib_box(source, "nativeNotNullDelegateRewritten");
}

#[test]
fn native_an_observable_member_delegate_notifies_its_instance() {
    let source = include_str!("box_regressions/observableDelegateMember.kt");
    expect_native_klib_box(source, "nativeObservableDelegateMember");
}

// Delegation to a property reference calls the standard library's inline `getValue`/`setValue`,
// which only the Native stdlib KLIB carries, so these programs are analysed against it.
#[test]
fn a_property_delegating_to_a_bound_reference_reads_through_it() {
    // `by O::z` is the stdlib's `inline` `KProperty0.getValue`, expanded from its KLIB template.
    expect_native_klib_box(
        "object Source {\n\
         \x20   val held: Int = 42\n\
         }\n\
         class Holder {\n\
         \x20   val borrowed by Source::held\n\
         }\n\
         fun box(): String = if (Holder().borrowed == 42) \"OK\" else \"fail: ${Holder().borrowed}\"\n",
        "nativeDelegateToABoundReference",
    );
}

#[test]
fn a_property_delegating_to_a_top_level_reference_reads_and_writes() {
    // The mutable half: `setValue` on a `KMutableProperty0` is the reference's own `set`, so the
    // write has to reach the property the reference names and not a field of the delegate.
    expect_native_klib_box(
        "var held: String = \"fail\"\n\
         var borrowed by ::held\n\
         fun box(): String {\n\
         \x20   borrowed = \"OK\"\n\
         \x20   if (held != \"OK\") return \"fail write: $held\"\n\
         \x20   return if (borrowed == \"OK\") \"OK\" else \"fail read: $borrowed\"\n\
         }\n",
        "nativeDelegateToATopLevelReference",
    );
}

#[test]
fn a_property_delegating_to_an_unbound_reference_is_handed_the_owner() {
    // A `KProperty1` names a member and is HANDED the object, which for a delegate is the owner
    // of the delegating property — the one operand that separates these two overloads.
    expect_native_klib_box(
        "class Cell(val held: String) {\n\
         \x20   val borrowed by Cell::held\n\
         }\n\
         fun box(): String {\n\
         \x20   val cell = Cell(\"OK\")\n\
         \x20   return if (cell.borrowed == \"OK\") \"OK\" else \"fail: ${cell.borrowed}\"\n\
         }\n",
        "nativeDelegateToAnUnboundReference",
    );
}

#[test]
fn a_local_property_delegating_to_a_reference_reads_through_it() {
    expect_native_klib_box(
        "val held: String = \"OK\"\n\
         fun box(): String {\n\
         \x20   val borrowed by ::held\n\
         \x20   return borrowed\n\
         }\n",
        "nativeLocalDelegateToAReference",
    );
}

#[test]
fn delegating_to_a_reference_reaches_the_source_accessor() {
    // The delegate is the reference, not a copy of the value: each read asks the property again,
    // which a source-written getter makes visible.
    expect_native_klib_box(
        "var reads = 0\n\
         val held: Int\n\
         \x20   get() {\n\
         \x20       reads++\n\
         \x20       return reads\n\
         \x20   }\n\
         val borrowed by ::held\n\
         fun box(): String {\n\
         \x20   if (borrowed != 1) return \"fail first: $borrowed\"\n\
         \x20   if (borrowed != 2) return \"fail second: $borrowed\"\n\
         \x20   return if (reads == 2) \"OK\" else \"fail count: $reads\"\n\
         }\n",
        "nativeDelegateToAReferenceAsksAgain",
    );
}

/// An OBJECT's `const val`, whose static the object itself owns — and the object's initializer
/// still runs, which is what separates reaching the constant from reaching the object.
#[test]
fn a_reference_to_an_objects_const_is_delegated_to() {
    let source = "var sideEffect = \"Fail\"\n\
         object Property {\n\
         \x20   init {\n\
         \x20       sideEffect = \"OK\"\n\
         \x20   }\n\
         \x20   const val PROPERTY_VALUE: String = \"O\"\n\
         }\n\
         const val TOP_LEVEL_PROPERTY_VALUE: String = \"K\"\n\
         val value1: String by Property::PROPERTY_VALUE\n\
         val value2: String by ::TOP_LEVEL_PROPERTY_VALUE\n\
         fun box(): String {\n\
         \x20   if (sideEffect != \"OK\") return \"fail the object's initializer\"\n\
         \x20   return value1 + value2\n\
         }\n";
    expect_native_klib_box(source, "nativeObjectConstReference");
}

#[test]
fn native_an_explicit_not_null_delegate_write_evaluates_this_ref() {
    let source = include_str!("box_regressions/notNullDelegateExplicitWriteEffects.kt");
    expect_native_klib_box(source, "nativeNotNullDelegateExplicitWriteEffects");
}

#[test]
fn native_a_not_null_delegate_read_before_it_was_written_raises() {
    let source = include_str!("box_regressions/notNullDelegateReadBeforeWrite.kt");
    expect_native_klib_box(source, "nativeNotNullDelegateReadBeforeWrite");
}

#[test]
fn native_an_observable_delegate_reports_each_write_after_it_happened() {
    let source = include_str!("box_regressions/observableDelegateWrites.kt");
    expect_native_klib_box(source, "nativeObservableDelegateWrites");
}

#[test]
fn native_library_suspend_coroutine_runs() {
    let source = include_str!("box_regressions/librarySuspendCoroutine.kt");
    expect_native_klib_box(source, "nativeLibrarySuspendCoroutine");
}

#[test]
fn native_a_coroutine_machine_is_intercepted_through_its_base_class() {
    let source = include_str!("box_regressions/interceptedContinuation.kt");
    expect_native_klib_box(source, "nativeInterceptedContinuation");
}

#[test]
fn native_an_intercepted_machine_is_one_instance_and_released_on_completion() {
    let source = include_str!("box_regressions/InterceptedMachineIdentity.kt");
    expect_native_klib_box(source, "nativeInterceptedMachineIdentity");
}

#[test]
fn native_a_suspend_lambda_with_a_unit_parameter_runs() {
    let source = include_str!("box_regressions/suspendLambdaUnitParameter.kt");
    expect_native_klib_box(source, "nativeSuspendLambdaUnitParameter");
}

#[test]
fn native_suspension_as_library_property_receiver_runs() {
    let source = include_str!("box_regressions/SuspensionAsLibraryPropertyReceiver.kt");
    expect_native_klib_box(source, "nativeSuspensionAsLibraryPropertyReceiver");
}

#[test]
fn native_dependency_interface_context_properties_pass_their_context_values() {
    let source = include_str!("box_regressions/multimodule/dependencyInterfaceContextProperty.kt");
    let stem = "dependencyInterfaceContextProperty";
    super::box_reference_classes::checked_box(source, stem)
        .expect("pinned kotlinc must run the whole context property module graph");
    assert_eq!(
        run_native_abi_case(source, stem),
        Outcome::Pass,
        "interface accessors must receive their context values before the property value"
    );
}

fn expect_native_klib_box(source: &str, stem: &str) {
    super::common::expect_box_ok_with_stdlib(source, &format!("{stem}Oracle"));
    let target = host().expect("Native KLIB/runtime is required for this test");
    let lane = NativeLane {
        target: Some(target),
    };
    let outcome = lane.compile_and_run(
        &std::env::temp_dir(),
        stem,
        &[(format!("{stem}.kt"), source.to_string())],
        source,
    );
    assert_eq!(outcome, Outcome::Pass, "{stem}");
}

/// PLATFORM-SPECIFIC: `kotlin.native.Platform` exists only on Native, so there is no JVM oracle.
/// Its facts are private `external` functions the standard library binds to the runtime by
/// `@GCUnsafeCall("Konan_Platform_*")`; `getAvailableProcessors` asks the environment first
/// (`KOTLIN_NATIVE_AVAILABLE_PROCESSORS`, a `String?`) and the system after.
#[test]
fn native_platform_facts_come_from_the_runtime_entries() {
    const SOURCE: &str = r#"
@file:OptIn(kotlin.experimental.ExperimentalNativeApi::class)

import kotlin.native.OsFamily
import kotlin.native.Platform

fun box(): String {
    if (Platform.getAvailableProcessors() < 1) return "processors"
    if (!Platform.isLittleEndian) return "endian"
    if (Platform.osFamily != OsFamily.LINUX) return "os " + Platform.osFamily
    return "OK"
}
"#;
    let target = host().expect("Native KLIB/runtime is required for this test");
    let lane = NativeLane {
        target: Some(target),
    };
    let outcome = lane.compile_and_run(
        &std::env::temp_dir(),
        "nativePlatformFacts",
        &[("nativePlatformFacts.kt".to_string(), SOURCE.to_string())],
        SOURCE,
    );
    assert_eq!(outcome, Outcome::Pass, "nativePlatformFacts");
}

/// The program of the worker termination tests: a worker queues a job, requests its termination,
/// queues another, parks on its own queue and observes the future, the worker and the job log.
/// The answers are the ones kotlinc-native's runtime gives (2.4.21).
fn worker_termination_program(process_scheduled: bool, expected: &str) -> String {
    format!(
        r#"
@file:OptIn(kotlin.native.concurrent.ObsoleteWorkersApi::class, kotlin.experimental.ExperimentalNativeApi::class)

import kotlin.native.concurrent.Worker

fun box(): String {{
    val worker = Worker.current
    val log = StringBuilder()
    worker.executeAfter(0L) {{ log.append("a") }}
    val future = worker.requestTermination({process_scheduled})
    log.append(future.state.toString() + ";")
    worker.executeAfter(0L) {{ log.append("x") }}
    for (i in 1..4) {{ log.append(if (worker.park(20000L, true)) "T" else "F") }}
    log.append(";" + future.state)
    try {{
        worker.executeAfter(0L) {{ }}
        log.append(";accepted")
    }} catch (e: Throwable) {{
        log.append(";" + e.message)
    }}
    log.append(";" + future.result)
    log.append(";" + future.state)
    return if (log.toString() == "{expected}") "OK" else log.toString()
}}
"#
    )
}

fn expect_worker_termination(stem: &str, process_scheduled: bool, expected: &str) {
    let source = worker_termination_program(process_scheduled, expected);
    let target = host().expect("Native KLIB/runtime is required for this test");
    let lane = NativeLane {
        target: Some(target),
    };
    let outcome = lane.compile_and_run(
        &std::env::temp_dir(),
        stem,
        &[(format!("{stem}.kt"), source.clone())],
        &source,
    );
    assert_eq!(outcome, Outcome::Pass, "{stem}");
}

/// PLATFORM-SPECIFIC: `kotlin.native.concurrent.Worker` exists only on Native, so there is no JVM
/// oracle; the expected log is kotlinc-native's. `requestTermination` is `external`, bound to the
/// runtime by `@GCUnsafeCall("Kotlin_Worker_requestTerminationWorkerInternal")`. With
/// `processScheduledJobs` the termination job queues behind the queued jobs: the first runs, the one
/// queued after the request lands behind the termination job and is dropped with it. The worker
/// takes jobs until the termination job runs, then refuses them, and its future is computed.
#[test]
fn native_a_worker_requests_its_termination() {
    expect_worker_termination(
        "native_a_worker_requests_its_termination",
        true,
        "SCHEDULED;aTFFF;COMPUTED;Worker is already terminated;kotlin.Unit;INVALID",
    );
}

/// PLATFORM-SPECIFIC: `kotlin.native.concurrent.Worker` exists only on Native, so there is no JVM
/// oracle; the expected log is kotlinc-native's. Without `processScheduledJobs` the termination job
/// goes in front of the queue, so the job queued before the request never runs.
#[test]
fn native_a_worker_termination_without_processing_scheduled_jobs_drops_the_queue() {
    expect_worker_termination(
        "native_a_worker_termination_without_processing_scheduled_jobs_drops_the_queue",
        false,
        "SCHEDULED;FFFF;COMPUTED;Worker is already terminated;kotlin.Unit;INVALID",
    );
}

/// PLATFORM-SPECIFIC: `kotlin.native.concurrent.Worker` exists only on Native, so there is no JVM
/// oracle. `Worker.start` is `external`, bound to the runtime by
/// `@GCUnsafeCall("Kotlin_Worker_startInternal")`: the worker it makes runs the jobs sent to it on a
/// thread of its own, in order, and wakes a thread parked on its own worker when it answers.
#[test]
fn native_a_started_worker_runs_jobs_on_its_own_thread() {
    const SOURCE: &str = r#"
@file:OptIn(kotlin.native.concurrent.ObsoleteWorkersApi::class, kotlin.experimental.ExperimentalNativeApi::class)

import kotlin.native.concurrent.Worker

fun box(): String {
    val main = Worker.current
    val worker = Worker.start()
    if (worker.id == main.id) return "same worker"
    var log = ""
    var onWorker = -1
    worker.executeAfter(0) { log += "a"; onWorker = Worker.current.id }
    worker.executeAfter(0) { log += "b"; main.executeAfter(0) {} }
    if (!main.park(5_000_000, true)) return "no answer, log=" + log
    if (log != "ab") return "log=" + log
    if (onWorker != worker.id) return "ran on " + onWorker
    worker.requestTermination(true)
    return "OK"
}
"#;
    let target = host().expect("Native KLIB/runtime is required for this test");
    let lane = NativeLane {
        target: Some(target),
    };
    let outcome = lane.compile_and_run(
        &std::env::temp_dir(),
        "nativeStartedWorker",
        &[("nativeStartedWorker.kt".to_string(), SOURCE.to_string())],
        SOURCE,
    );
    assert_eq!(outcome, Outcome::Pass, "nativeStartedWorker");
}

/// Once a second thread exists each thread allocates from chunks it leases. A collection returns
/// every lease, and a thread that ends returns its own, so objects allocated before, between and
/// after both keep their contents.
#[test]
fn native_leased_allocation_survives_collections_and_ended_threads() {
    const SOURCE: &str = r#"
@file:OptIn(kotlin.native.concurrent.ObsoleteWorkersApi::class, kotlin.native.runtime.NativeRuntimeApi::class)

import kotlin.native.concurrent.Worker
import kotlin.native.runtime.GC

class Small(val n: Int)
class Wide(val a: Long, val b: Long, val c: Long, val d: Long, val e: Long)

fun churn(seed: Int): Long {
    val kept = ArrayList<Any>()
    var sum = 0L
    for (i in 0 until 40_000) {
        val small = Small(seed + i)
        val wide = Wide(i.toLong(), 1, 2, 3, 4)
        if (i % 7 == 0) { kept.add(small); kept.add(wide) }
        sum += small.n + wide.a
    }
    GC.collect()
    for (o in kept) { sum += if (o is Small) o.n.toLong() else (o as Wide).e }
    return sum
}

class Slot { var result = 0L; var done = false }

fun box(): String {
    val main = Worker.current
    val before = churn(1)
    val slots = Array(2) { Slot() }
    val workers = Array(2) { Worker.start() }
    for (i in 0 until 2) workers[i].executeAfter(0) {
        slots[i].result = churn(1)
        slots[i].done = true
        main.executeAfter(0) {}
    }
    val during = churn(1)
    while (!slots.all { it.done }) {
        if (!main.park(30_000_000, true)) return "a worker never finished"
    }
    for (worker in workers) worker.requestTermination(true)
    val after = churn(1)
    if (before != during) return "main changed: $before $during"
    if (slots.any { it.result != before }) return "a worker differs from $before"
    if (after != before) return "after the workers ended: $after $before"
    return "OK"
}
"#;
    let target = host().expect("Native KLIB/runtime is required for this test");
    let lane = NativeLane {
        target: Some(target),
    };
    let outcome = lane.compile_and_run(
        &std::env::temp_dir(),
        "nativeLeasedAllocation",
        &[("nativeLeasedAllocation.kt".to_string(), SOURCE.to_string())],
        SOURCE,
    );
    assert_eq!(outcome, Outcome::Pass, "nativeLeasedAllocation");
}

/// A singleton is published before its initializer finishes, so a thread that loops inside the
/// initializer must keep the lock: a thread that reads the object meanwhile sees it complete.
#[test]
fn native_a_loop_in_a_singleton_initializer_does_not_expose_a_half_built_object() {
    const SOURCE: &str = r#"
@file:OptIn(kotlin.native.concurrent.ObsoleteWorkersApi::class)

import kotlin.native.concurrent.Worker

object Slow {
    var total = 0L
    var ready = 0
    init {
        var i = 0L
        while (i < 400_000_000L) { total += i and 3L; i++ }
        ready = 42
    }
}

fun box(): String {
    val worker = Worker.start()
    worker.executeAfter(0) { Slow.ready }
    // The worker holds the lock inside the initializer; this thread waits for it.
    Worker.current.park(5_000, false)
    val seen = Slow.ready
    worker.requestTermination(true)
    return if (seen == 42) "OK" else "saw a half-built object: $seen"
}
"#;
    let target = host().expect("Native KLIB/runtime is required for this test");
    let lane = NativeLane {
        target: Some(target),
    };
    let outcome = lane.compile_and_run(
        &std::env::temp_dir(),
        "nativeSingletonInitializerLoop",
        &[(
            "nativeSingletonInitializerLoop.kt".to_string(),
            SOURCE.to_string(),
        )],
        SOURCE,
    );
    assert_eq!(outcome, Outcome::Pass, "nativeSingletonInitializerLoop");
}

/// PLATFORM-SPECIFIC: `kotlin.native.concurrent.Worker` exists only on Native, so there is no JVM
/// oracle; kotlinc-native runs threads in parallel and prints `OK`. Here threads take turns on one
/// lock, and a thread that loops in Kotlin without blocking must still give the lock to one that has
/// waited for it: the worker spins until the main thread, which can only run once the worker lets
/// it, sets the flag.
#[test]
fn native_a_thread_that_loops_in_kotlin_gives_the_lock_to_a_waiting_thread() {
    const SOURCE: &str = r#"
@file:OptIn(kotlin.native.concurrent.ObsoleteWorkersApi::class, kotlin.experimental.ExperimentalNativeApi::class)

import kotlin.concurrent.Volatile
import kotlin.native.concurrent.Worker

@Volatile var stop = false

fun box(): String {
    val main = Worker.current
    val worker = Worker.start()
    var done = false
    var spun = 0L
    worker.executeAfter(0) {
        while (!stop) { spun++ }
        done = true
        main.executeAfter(0) {}
    }
    // Parking gives up the lock; the worker takes it and loops without ever blocking.
    main.park(20_000, false)
    // Taking the lock back means waiting for the worker's loop to hand it over.
    stop = true
    if (!main.park(5_000_000, true)) return "the worker never finished"
    if (!done) return "not done"
    if (spun <= 0L) return "the worker never ran"
    worker.requestTermination(true)
    return "OK"
}
"#;
    let target = host().expect("Native KLIB/runtime is required for this test");
    let lane = NativeLane {
        target: Some(target),
    };
    let outcome = lane.compile_and_run(
        &std::env::temp_dir(),
        "nativeLoopGivesUpTheLock",
        &[(
            "nativeLoopGivesUpTheLock.kt".to_string(),
            SOURCE.to_string(),
        )],
        SOURCE,
    );
    assert_eq!(outcome, Outcome::Pass, "nativeLoopGivesUpTheLock");
}

/// PLATFORM-SPECIFIC: `kotlin.native.concurrent.Worker` exists only on Native, so there is no JVM
/// oracle; kotlinc-native prints `OK`. Threads that allocate in loops hand the lock to each other
/// every time slice, so a collection finds each thread parked in a safepoint, with its references in
/// registers and on its stack: every thread must compute what it computes alone.
#[test]
fn native_threads_that_allocate_while_taking_turns_keep_everything_they_reach() {
    const SOURCE: &str = r#"
@file:OptIn(kotlin.native.concurrent.ObsoleteWorkersApi::class, kotlin.experimental.ExperimentalNativeApi::class)

import kotlin.native.concurrent.Worker

class Node(val value: Int, val next: Node?)

fun work(seed: Int): Long {
    var sum = 0L
    for (round in 0 until 120) {
        var head: Node? = null
        for (i in 0 until 20000) head = Node(i + seed, head)
        var n = head
        while (n != null) { sum += n.value; n = n.next }
        val map = HashMap<Int, String>()
        for (i in 0 until 2000) map[i] = "v" + (i + seed)
        for (i in 0 until 2000) sum += map[i]!!.length
    }
    return sum
}

class Slot { var result = 0L; var done = false }

fun box(): String {
    val main = Worker.current
    val count = 3
    val expected = LongArray(count) { work(it) }
    val slots = Array(count) { Slot() }
    val workers = Array(count) { Worker.start() }
    for (i in 0 until count) workers[i].executeAfter(0) {
        slots[i].result = work(i)
        slots[i].done = true
        main.executeAfter(0) {}
    }
    val mine = work(100)
    if (mine != work(100)) return "the main thread computed two answers"
    while (!slots.all { it.done }) {
        if (!main.park(30_000_000, true)) return "a worker never finished"
    }
    for (i in 0 until count) if (slots[i].result != expected[i]) return "worker " + i + " computed " + slots[i].result + ", alone " + expected[i]
    for (worker in workers) worker.requestTermination(true)
    return "OK"
}
"#;
    let target = host().expect("Native KLIB/runtime is required for this test");
    let lane = NativeLane {
        target: Some(target),
    };
    let outcome = lane.compile_and_run(
        &std::env::temp_dir(),
        "nativeThreadsTakeTurnsAllocating",
        &[(
            "nativeThreadsTakeTurnsAllocating.kt".to_string(),
            SOURCE.to_string(),
        )],
        SOURCE,
    );
    assert_eq!(outcome, Outcome::Pass, "nativeThreadsTakeTurnsAllocating");
}

/// PLATFORM-SPECIFIC: `kotlin.native.concurrent.Worker` exists only on Native, so there is no JVM
/// oracle; the expected result is kotlinc-native's (2.4.21). Workers started one after the other
/// each serve their own queue: a job runs on the worker it was given to, and waiting for the first
/// to end does not wait on the thread serving the second.
#[test]
fn native_workers_started_together_each_serve_their_own_queue_and_end_independently() {
    const SOURCE: &str = r#"
@file:OptIn(kotlin.native.concurrent.ObsoleteWorkersApi::class, kotlin.experimental.ExperimentalNativeApi::class)

import kotlin.concurrent.AtomicInt
import kotlin.native.concurrent.Worker

fun box(): String {
    val main = Worker.current
    repeat(40) { round ->
        val first = Worker.start()
        val second = Worker.start()
        val ranOnFirst = AtomicInt(-1)
        val ranOnSecond = AtomicInt(-1)
        first.executeAfter(0L) { ranOnFirst.value = Worker.current.id; main.executeAfter(0L) {} }
        second.executeAfter(0L) { ranOnSecond.value = Worker.current.id; main.executeAfter(0L) {} }
        while (ranOnFirst.value < 0 || ranOnSecond.value < 0) {
            if (!main.park(5_000_000L, true)) return "round " + round + ": no answer"
        }
        if (ranOnFirst.value != first.id) return "round " + round + ": first job ran on " + ranOnFirst.value
        if (ranOnSecond.value != second.id) return "round " + round + ": second job ran on " + ranOnSecond.value
        first.requestTermination(true).result
        second.requestTermination(true).result
    }
    return "OK"
}
"#;
    let target = host().expect("Native KLIB/runtime is required for this test");
    let lane = NativeLane {
        target: Some(target),
    };
    let stem = "native_workers_started_together_each_serve_their_own_queue_and_end_independently";
    let outcome = lane.compile_and_run(
        &std::env::temp_dir(),
        stem,
        &[(format!("{stem}.kt"), SOURCE.to_string())],
        SOURCE,
    );
    assert_eq!(outcome, Outcome::Pass, "{stem}");
}

/// PLATFORM-SPECIFIC: `kotlin.native.concurrent.Worker` exists only on Native, so there is no JVM
/// oracle; the expected log is kotlinc-native's (2.4.21). A started worker keeps its name and ends
/// when its termination job has run, even though it sat idle until then; the termination future
/// is consumed once the worker is over, and a worker whose `errorReporting` is off discards the
/// exception of a job.
#[test]
fn native_a_started_worker_keeps_its_name_ends_when_idle_and_honours_error_reporting() {
    const SOURCE: &str = r#"
@file:OptIn(kotlin.native.concurrent.ObsoleteWorkersApi::class, kotlin.experimental.ExperimentalNativeApi::class)

import kotlin.concurrent.AtomicInt
import kotlin.native.concurrent.Worker

fun box(): String {
    val log = StringBuilder()
    val counter = AtomicInt(0)
    val worker = Worker.start(name = "runner")
    log.append(worker.name)
    worker.executeAfter(0L) { counter.incrementAndGet() }
    val future = worker.requestTermination(true)
    future.result
    log.append(";" + counter.value + ";" + future.state)
    try {
        worker.executeAfter(0L) { }
        log.append(";accepted")
    } catch (e: Throwable) {
        log.append(";" + e.message)
    }
    val quiet = Worker.start(errorReporting = false)
    quiet.executeAfter(0L) { throw RuntimeException("dropped") }
    log.append(";" + (quiet.name == "worker " + quiet.id))
    quiet.requestTermination(true).result
    return if (log.toString() == "runner;1;INVALID;Worker is already terminated;true") "OK" else log.toString()
}
"#;
    let target = host().expect("Native KLIB/runtime is required for this test");
    let lane = NativeLane {
        target: Some(target),
    };
    let stem = "native_a_started_worker_keeps_its_name_ends_when_idle_and_honours_error_reporting";
    let outcome = lane.compile_and_run(
        &std::env::temp_dir(),
        stem,
        &[(format!("{stem}.kt"), SOURCE.to_string())],
        SOURCE,
    );
    assert_eq!(outcome, Outcome::Pass, "{stem}");
}

/// A class inherits a stdlib interface's defaults through abstract classes, one of which also
/// implements another interface: the interface table of the concrete class carries the record of
/// the stdlib interface, so a call through it reaches the default and not another interface's slot.
#[test]
fn native_a_class_inherits_a_stdlib_interface_default_through_an_abstract_chain() {
    expect_native_klib_box(
        include_str!("box_regressions/InheritedStdlibInterfaceDefaultThroughAbstractChain.kt"),
        "nativeInheritedStdlibInterfaceDefaultThroughAbstractChain",
    );
}

/// A class below an abstract chain extends a stdlib class that implements a stdlib interface's
/// members and itself implements a subinterface overriding them with defaults, beside an
/// interface of its own: a call through each stdlib interface reaches the member, not the slot
/// another interface's member holds.
#[test]
fn native_a_class_inherits_stdlib_class_members_of_stdlib_interfaces_through_an_abstract_chain() {
    expect_native_klib_box(
        include_str!("box_regressions/InheritedStdlibInterfaceDefaultOverriddenByStdlibClass.kt"),
        "nativeInheritedStdlibInterfaceDefaultOverriddenByStdlibClass",
    );
}

/// `StringBuilder.deleteAt` removes one UTF-16 unit and answers the builder; the program is the
/// portable regression every backend runs, which the JVM oracle checks first.
#[test]
fn native_string_builder_delete_at_removes_one_unit() {
    expect_native_klib_box(
        include_str!("box_regressions/StringBuilderDeleteAt.kt"),
        "nativeStringBuilderDeleteAt",
    );
}

/// Require the native backend to LOWER `src` and the program to END ABNORMALLY with exit status
/// `code`, and its whole stderr, less the stack-frame lines kotlinc-native prints (`    at …`, its
/// addresses differ on every run, and `    ... and N more …`), to be exactly `report`. A host
/// without the Native KLIB or runtime fails the test: it must never pass without having run.
fn expect_native_exit_report(src: &str, stem: &str, code: i32, report: &str) {
    let target = host().expect("Native KLIB/runtime is required for this test");
    match native_box_outcome(src, stem, target) {
        NativeBox::Exited {
            code: ended,
            stdout,
            stderr,
        } => {
            assert_eq!(ended, Some(code), "{stem}: stderr {stderr:?}");
            assert_eq!(stdout, "", "{stem}");
            let frames_removed: String = stderr
                .lines()
                .filter(|line| !line.starts_with("    at ") && !line.starts_with("    ... and "))
                .map(|line| format!("{line}\n"))
                .collect();
            assert_eq!(frames_removed, report, "{stem}");
        }
        NativeBox::Unavailable => panic!("{stem}: the Native target is unavailable"),
        NativeBox::Declined(reason) => {
            panic!("{stem}: the native backend must lower this program — {reason}")
        }
        NativeBox::Answered(answer) => {
            panic!("{stem}: it ran to completion, answering {answer:?}")
        }
        failure => panic!(
            "{stem}: the native backend ran it wrong — {}",
            failure.as_failure()
        ),
    }
}

/// PLATFORM-SPECIFIC: `kotlin.native.processUnhandledException` exists only on Native, so there is
/// no JVM oracle. It is `external`, bound to the runtime by `@GCUnsafeCall`; with no hook
/// installed it reports the exception, causes included, and ends the program as
/// `terminateWithUnhandledException` does, which is how kotlinx.coroutines' last-resort handler
/// uses it.
#[test]
fn native_processing_an_unhandled_exception_reports_it_and_terminates() {
    const SOURCE: &str = r#"
@file:OptIn(kotlin.experimental.ExperimentalNativeApi::class)

import kotlin.native.processUnhandledException

fun box(): String {
    processUnhandledException(IllegalStateException("outer", RuntimeException("inner")))
    return "returned"
}
"#;
    expect_native_exit_report(
        SOURCE,
        "nativeProcessUnhandledException",
        134,
        "Uncaught Kotlin exception: kotlin.IllegalStateException: outer\nCaused by: kotlin.RuntimeException: inner\n",
    );
}

/// PLATFORM-SPECIFIC: `kotlin.native.setUnhandledExceptionHook` exists only on Native, so there is
/// no JVM oracle; kotlinc-native 2.4.21 runs the hook on the exception and returns from
/// `processUnhandledException` when the hook does. The hook is a Kotlin function the library
/// exports to the runtime, which no Kotlin body calls.
#[test]
fn native_processing_an_unhandled_exception_runs_the_installed_hook_and_carries_on() {
    const SOURCE: &str = r#"
@file:OptIn(kotlin.experimental.ExperimentalNativeApi::class)

import kotlin.native.processUnhandledException
import kotlin.native.setUnhandledExceptionHook

fun box(): String {
    var seen = ""
    setUnhandledExceptionHook { seen += it.message + ";" }
    processUnhandledException(IllegalStateException("first"))
    processUnhandledException(IllegalStateException("second"))
    return if (seen == "first;second;") "OK" else "seen=" + seen
}
"#;
    let target = host().expect("Native KLIB/runtime is required for this test");
    let lane = NativeLane {
        target: Some(target),
    };
    let outcome = lane.compile_and_run(
        &std::env::temp_dir(),
        "nativeUnhandledExceptionHook",
        &[(
            "nativeUnhandledExceptionHook.kt".to_string(),
            SOURCE.to_string(),
        )],
        SOURCE,
    );
    assert_eq!(outcome, Outcome::Pass, "nativeUnhandledExceptionHook");
}

/// PLATFORM-SPECIFIC: as above. kotlinc-native 2.4.21 reports the exception a hook raises, in place
/// of the one it was given, and ends the program.
#[test]
fn native_an_unhandled_exception_hook_that_throws_is_reported_and_terminates() {
    const SOURCE: &str = r#"
@file:OptIn(kotlin.experimental.ExperimentalNativeApi::class)

import kotlin.native.processUnhandledException
import kotlin.native.setUnhandledExceptionHook

fun box(): String {
    setUnhandledExceptionHook { throw RuntimeException("hook throws") }
    processUnhandledException(IllegalStateException("given"))
    return "returned"
}
"#;
    expect_native_exit_report(
        SOURCE,
        "nativeThrowingUnhandledExceptionHook",
        134,
        "Uncaught Kotlin exception: kotlin.RuntimeException: hook throws\n",
    );
}

/// PLATFORM-SPECIFIC: `kotlin.native.concurrent.Worker` exists only on Native, so there is no JVM
/// oracle; the expected answer is kotlinc-native's (2.4.21). An exception a started worker's job
/// leaves uncaught goes through the program's unhandled exception hook, which runs on the worker
/// and lets the program carry on.
#[test]
fn native_a_worker_job_that_throws_runs_the_installed_unhandled_exception_hook() {
    const SOURCE: &str = r#"
@file:OptIn(kotlin.native.concurrent.ObsoleteWorkersApi::class, kotlin.experimental.ExperimentalNativeApi::class)

import kotlin.concurrent.AtomicInt
import kotlin.native.concurrent.Worker
import kotlin.native.setUnhandledExceptionHook

fun box(): String {
    val seen = AtomicInt(0)
    setUnhandledExceptionHook { seen.incrementAndGet() }
    val worker = Worker.start()
    worker.executeAfter(0L) { throw RuntimeException("boom") }
    worker.requestTermination(true).result
    return if (seen.value == 1) "OK" else "seen=" + seen.value
}
"#;
    let target = host().expect("Native KLIB/runtime is required for this test");
    let lane = NativeLane {
        target: Some(target),
    };
    let outcome = lane.compile_and_run(
        &std::env::temp_dir(),
        "nativeWorkerJobHook",
        &[("nativeWorkerJobHook.kt".to_string(), SOURCE.to_string())],
        SOURCE,
    );
    assert_eq!(outcome, Outcome::Pass, "nativeWorkerJobHook");
}

/// PLATFORM-SPECIFIC: as above. With no hook installed, an exception a started worker's job leaves
/// uncaught is reported in full and ends the program with status 134, as kotlinc-native does.
#[test]
fn native_a_worker_job_that_throws_without_a_hook_is_reported_and_terminates() {
    const SOURCE: &str = r#"
@file:OptIn(kotlin.native.concurrent.ObsoleteWorkersApi::class)

import kotlin.native.concurrent.Worker

fun box(): String {
    val worker = Worker.start()
    worker.executeAfter(0L) { throw IllegalStateException("outer", RuntimeException("inner")) }
    worker.requestTermination(true).result
    return "returned"
}
"#;
    expect_native_exit_report(
        SOURCE,
        "nativeWorkerJobWithoutHook",
        134,
        "Uncaught Kotlin exception: kotlin.IllegalStateException: outer\nCaused by: kotlin.RuntimeException: inner\n",
    );
}

/// PLATFORM-SPECIFIC: `kotlin.native.runtime.GC` exists only on Native, so there is no JVM oracle.
/// `GC.collect` is `external`, bound to the runtime by `@GCUnsafeCall`; every object reachable
/// from the program must survive the collection it requests.
#[test]
fn native_a_collection_keeps_every_reachable_object() {
    let source = "@file:OptIn(kotlin.native.runtime.NativeRuntimeApi::class)\n\
         import kotlin.native.runtime.GC\n\
         class Node(val next: Node?, val value: Int)\n\
         fun box(): String {\n\
         \x20   var list: Node? = null\n\
         \x20   for (i in 1..1000) list = Node(list, i)\n\
         \x20   GC.collect()\n\
         \x20   var sum = 0\n\
         \x20   var node = list\n\
         \x20   while (node != null) {\n\
         \x20       sum += node.value\n\
         \x20       node = node.next\n\
         \x20   }\n\
         \x20   return if (sum == 500500) \"OK\" else \"sum=\" + sum\n\
         }\n";
    let target = host().expect("Native KLIB/runtime is required for this test");
    let lane = NativeLane {
        target: Some(target),
    };
    let outcome = lane.compile_and_run(
        &std::env::temp_dir(),
        "nativeGcCollect",
        &[("nativeGcCollect.kt".to_string(), source.to_string())],
        source,
    );
    assert_eq!(outcome, Outcome::Pass, "nativeGcCollect");
}

/// PLATFORM-SPECIFIC: `kotlin.native.concurrent.Worker` exists only on Native, so there is no JVM
/// oracle. kotlinx.coroutines' `runBlocking` parks its thread through `Worker.current`,
/// `Worker.park` and `executeAfter`, which the standard library binds to the runtime by
/// `@GCUnsafeCall("Kotlin_Worker_*")`; the answers below are the ones Kotlin/Native gives.
#[test]
fn native_a_worker_parks_until_a_job_arrives_and_runs_it() {
    const SOURCE: &str = r#"
@file:OptIn(kotlin.native.concurrent.ObsoleteWorkersApi::class, kotlin.experimental.ExperimentalNativeApi::class)

import kotlin.native.concurrent.Worker
import kotlin.time.Duration.Companion.milliseconds
import kotlin.time.TimeSource

fun box(): String {
    val worker = Worker.current
    if (worker.id != Worker.current.id) return "fail: current worker changes"

    // Nothing is queued: a park with a timeout gives up after it, having run nothing.
    val before = TimeSource.Monotonic.markNow()
    if (worker.park(20_000, process = true)) return "fail: parked with an empty queue"
    if (before.elapsedNow() < 20.milliseconds) return "fail: park returned before its timeout"
    if (worker.processQueue()) return "fail: processed an empty queue"

    // A job already queued is run by park, once per call, in order.
    val log = StringBuilder()
    worker.executeAfter(0) { log.append('a') }
    worker.executeAfter(0) { log.append('b') }
    if (!worker.park(0, process = true)) return "fail: first queued job not run"
    if (log.toString() != "a") return "fail: ran ${log}"
    if (!worker.processQueue()) return "fail: second queued job not processed"
    if (log.toString() != "ab") return "fail: ran ${log}"

    // Without `process` park only reports that a job arrived and leaves it queued.
    worker.executeAfter(0) { log.append('c') }
    if (!worker.park(0, process = false)) return "fail: arrival not reported"
    if (log.toString() != "ab") return "fail: park without process ran a job"
    if (!worker.processQueue() || log.toString() != "abc") return "fail: queued job lost"

    // A delayed job is not queued before it is due, and an unbounded park wakes for it.
    worker.executeAfter(30_000) { log.append('d') }
    if (worker.park(0, process = true)) return "fail: delayed job ran early"
    if (worker.processQueue()) return "fail: delayed job processed through the queue"
    if (!worker.park(-1, process = true)) return "fail: park did not run the delayed job"
    if (log.toString() != "abcd") return "fail: ran ${log}"

    // Delayed jobs run in the order they are due, not the order they were scheduled.
    worker.executeAfter(40_000) { log.append('f') }
    worker.executeAfter(10_000) { log.append('e') }
    if (!worker.park(-1, process = true) || !worker.park(-1, process = true)) return "fail: delayed jobs not run"
    if (log.toString() != "abcdef") return "fail: ran ${log}"

    // A delay too long to represent never comes due, and does not wrap into the past.
    worker.executeAfter(Long.MAX_VALUE) { log.append('x') }
    if (worker.park(0, process = true) || worker.processQueue()) return "fail: unreachable delay ran"

    return "OK"
}
"#;
    let target = host().expect("Native KLIB/runtime is required for this test");
    let lane = NativeLane {
        target: Some(target),
    };
    let outcome = lane.compile_and_run(
        &std::env::temp_dir(),
        "nativeWorkerPark",
        &[("nativeWorkerPark.kt".to_string(), SOURCE.to_string())],
        SOURCE,
    );
    assert_eq!(outcome, Outcome::Pass, "nativeWorkerPark");
}

/// PLATFORM-SPECIFIC: Native's collector runs between enum entries, before their owner runs
/// its block initializers. A reference published by an entry still belongs to the owner.
#[test]
fn native_enum_entries_can_publish_roots_before_class_initialization() {
    if krusty::kotlin_version::environment_release() < krusty::kotlin_version::KotlinVersion::V2_5_0
    {
        return;
    }
    const SOURCE: &str = r#"
// LANGUAGE: +CompanionBlocks +CompanionExtensions
@file:OptIn(kotlin.native.runtime.NativeRuntimeApi::class)

import kotlin.native.runtime.GC

private class Payload(val text: String)

private fun publish(tag: String): String {
    WithStaticRoots.payload = Payload(tag + "K")
    return tag
}

private fun collect(): String {
    GC.collect()
    return ""
}

private enum class WithStaticRoots(val tag: String) {
    First(publish("O")),
    Second(collect());

    companion {
        lateinit var payload: Payload
    }
}

fun box(): String {
    check(WithStaticRoots.First.tag == "O")
    return WithStaticRoots.payload.text
}
"#;
    let lane = NativeLane {
        target: Some(host().expect("Native KLIB/runtime is required for this test")),
    };
    let outcome = lane.compile_and_run(
        &std::env::temp_dir(),
        "nativeEnumStaticRoots",
        &[("NativeEnumStaticRoots.kt".to_string(), SOURCE.to_string())],
        SOURCE,
    );
    assert_eq!(outcome, Outcome::Pass, "nativeEnumStaticRoots");
}

/// A Native-only program, which has no JVM oracle: its `box` states the language-defined answer.
fn expect_native_only_box(source: &str, stem: &str) {
    let target = host().expect("Native KLIB/runtime is required for this test");
    let lane = NativeLane {
        target: Some(target),
    };
    let outcome = lane.compile_and_run(
        &std::env::temp_dir(),
        stem,
        &[(format!("{stem}.kt"), source.to_string())],
        source,
    );
    assert_eq!(outcome, Outcome::Pass, "{stem}");
}

/// PLATFORM-SPECIFIC: `CPointer` exists only on Native. A pointer is an address: `Long.toCPointer`
/// builds one from the address, `toLong` reads it back, and the null address is the `null`
/// pointer.
#[test]
fn native_a_pointer_is_an_address_and_the_null_address_is_null() {
    let source = "import kotlinx.cinterop.*\n\
         @OptIn(ExperimentalForeignApi::class)\n\
         fun box(): String {\n\
         \x20   val none = 0L.toCPointer<ByteVar>()\n\
         \x20   if (none != null) return \"fail 1\"\n\
         \x20   val some = 4096L.toCPointer<ByteVar>()\n\
         \x20   if (some == null) return \"fail 2\"\n\
         \x20   if (some.toLong() != 4096L) return \"fail 3: ${some.toLong()}\"\n\
         \x20   if (some.rawValue.toLong() != 4096L) return \"fail 4: ${some.rawValue.toLong()}\"\n\
         \x20   return \"OK\"\n\
         }\n";
    expect_native_only_box(source, "nativePointerFromAddress");
}

/// PLATFORM-SPECIFIC: platform pointer types retain their class when held in an erased slot.
#[test]
fn native_pointer_boxes_keep_their_type_and_address_value() {
    let source = r#"
        @file:OptIn(kotlinx.cinterop.ExperimentalForeignApi::class)
        import kotlinx.cinterop.*

        fun <T> hide(value: T): Any? = value

        fun box(): String {
            val address = 0x1234_5678_89AB_CDEF.toCPointer<ByteVar>()!!
            val same = 0x1234_5678_89AB_CDEF.toCPointer<IntVar>()!!
            val other = 0x1234_5678_89AB_CDEE.toCPointer<ByteVar>()!!
            val boxed = hide(address)!!
            val raw = hide(address.rawValue)!!
            val zero = hide(NativePtr.NULL)!!
            if (boxed !is CPointer<*> || boxed.toLong() != address.toLong()) return "pointer cast"
            if (raw !is NativePtr || raw.toLong() != address.toLong()) return "raw cast"
            if (zero !is NativePtr || zero.toLong() != 0L) return "zero address"
            if (boxed != hide(same) || boxed == hide(other) || raw == boxed) return "equality"
            if (boxed.hashCode() != -1684038761 || raw.hashCode() != boxed.hashCode()) return "hash"
            if (boxed.toString() != "CPointer(raw=0x1234567889abcdef)") return "pointer text"
            if (raw.toString() != "0x1234567889abcdef" || zero.toString() != "0x0") return "raw text"
            val absent: CPointer<ByteVar>? = null
            if (hide(absent) != null) return "absent pointer"
            return "OK"
        }
    "#;
    expect_native_only_box(source, "nativePointerBoxes");
}

/// PLATFORM-SPECIFIC: pointer arithmetic advances the address by whole elements of the pointee.
#[test]
fn native_pointer_arithmetic_advances_the_address() {
    let source = "import kotlinx.cinterop.*\n\
         @OptIn(ExperimentalForeignApi::class)\n\
         fun box(): String {\n\
         \x20   val base = 1000L.toCPointer<ByteVar>()!!\n\
         \x20   val bytes = (base + 24L)!!\n\
         \x20   if (bytes.toLong() != 1024L) return \"fail 1: ${bytes.toLong()}\"\n\
         \x20   val ints = 1000L.toCPointer<IntVar>()!!\n\
         \x20   val moved = (ints + 3)!!\n\
         \x20   if (moved.toLong() != 1012L) return \"fail 2: ${moved.toLong()}\"\n\
         \x20   return \"OK\"\n\
         }\n";
    expect_native_only_box(source, "nativePointerArithmetic");
}

/// PLATFORM-SPECIFIC: `GC.lastGCInfo` reads pool names the runtime hands the library as C strings
/// (`NativePtr`), which the library turns into `String`s through `CPointer<ByteVar>.toKString()`.
#[test]
fn native_the_last_collection_reports_its_pools_by_name() {
    let source = "@file:OptIn(kotlin.native.runtime.NativeRuntimeApi::class, kotlin.ExperimentalStdlibApi::class)\n\
         import kotlin.native.runtime.GC\n\
         fun box(): String {\n\
         \x20   GC.collect()\n\
         \x20   val info = GC.lastGCInfo ?: return \"fail 1\"\n\
         \x20   if (info.memoryUsageBefore.isEmpty()) return \"fail 2\"\n\
         \x20   if (info.memoryUsageAfter.keys != info.memoryUsageBefore.keys) return \"fail 3\"\n\
         \x20   if (info.sweepStatistics.keys.any { it.isEmpty() }) return \"fail 4\"\n\
         \x20   if (info.memoryUsageAfter.values.any { it.totalObjectsSizeBytes < 0 }) return \"fail 5\"\n\
         \x20   return \"OK\"\n\
         }\n";
    expect_native_only_box(source, "nativeGcInfoPoolNames");
}

/// The receiver-reuse program starts its suspend lambda through the stdlib KLIB's `startCoroutine`.
#[test]
fn native_apply_receiver_single_store_runs() {
    let source = include_str!("box_regressions/applyReceiverSingleStore.kt");
    expect_native_klib_box(source, "nativeApplyReceiverSingleStore");
}

fn run_native_abi_case(source: &str, stem: &str) -> Outcome {
    if let Some(reason) = not_applicable(source) {
        return Outcome::NotApplicable(reason);
    }
    let Some(target) = host() else {
        return Outcome::Harness("required Native target/KLIB setup is unavailable".into());
    };
    let answer =
        match super::kotlin_native_multimodule_support::kotlin_native_multimodule_outcome(source) {
            Some(super::kotlin_native_multimodule_support::NativeModulesOutcome::Answer(
                answer,
            )) => answer,
            Some(super::kotlin_native_multimodule_support::NativeModulesOutcome::Rejected(
                reason,
            )) => {
                return Outcome::Harness(format!(
                    "the pinned kotlinc-native module oracle rejected the final module: {reason}"
                ));
            }
            None => {
                return Outcome::Harness(
                    "required pinned kotlinc-native module oracle is unavailable".into(),
                );
            }
        };
    assert_eq!(
        answer, "OK",
        "{}: pinned kotlinc-native must run the exact KLIB module graph as OK",
        stem
    );
    let modules = krusty::conformance::split_modules(source).expect("valid module test shape");
    let units = krusty::conformance::module_units(&modules);
    let lane = NativeLane {
        target: Some(target),
    };
    lane.compile_modules_and_run(
        &std::env::temp_dir(),
        &format!("native-{stem}"),
        &units,
        source,
    )
}

// PLATFORM-SPECIFIC: This checks the Native oracle's generated module runner. The whole portable
// program is also selected by every backend from the shared box inventory.
#[test]
fn native_reference_runner_calls_the_packaged_final_module_box() {
    let source = include_str!("box_regressions/multimodule/packagedFinalModuleBox.kt");
    let stem = "packagedFinalModuleBox";
    super::box_reference_classes::checked_box(source, stem)
        .expect("pinned kotlinc must run the whole packaged module graph");
    assert_eq!(
        run_native_abi_case(source, stem),
        Outcome::Pass,
        "the Native oracle and product must both call the final module's declared box"
    );
}

// PLATFORM-SPECIFIC: `@EagerInitialization` initializes its file when the program starts on Native
// and Wasm, while the JVM ignores it and initializes the file on first use, so the JVM result is no
// oracle for this program and an owned portable `box_regressions` case cannot hold it. The same file
// runs on Wasm in `kotlin_box_wasm_conformance`; the shared `fileInitialization*` regressions cover
// the lazy side on every lane.
#[test]
fn an_eager_initialization_property_initializes_its_file_at_start() {
    let stem = "nativeFileInitializationEagerProperty";
    let source = include_str!("platform_regressions/fileInitializationEagerProperty.kt");
    let Some(target) = host() else {
        panic!("Native KLIB/runtime is required for this test");
    };
    let lane = NativeLane {
        target: Some(target),
    };
    let sources = box_lane::prepare_sources(source, stem, TestTarget::Native)
        .unwrap_or_else(|outcome| panic!("{outcome:?}"));
    let outcome = lane.compile_and_run(&std::env::temp_dir(), stem, &sources, source);
    assert_eq!(outcome, Outcome::Pass, "{stem}");
}

/// A library body's string template holds constants of other types than `String`.
#[test]
fn native_official_dependency_template_folds_constants_of_other_types_runs() {
    run_native_against_official_producer(
        include_str!("box_regressions/multimodule/DependencyTemplateFoldsConstants.kt"),
        "DependencyTemplateFoldsConstants",
    );
}

/// A library suspend member of a generic class bounded by an interface and its nested class.
#[test]
fn native_official_dependency_continuation_bound_of_a_class_formal_runs() {
    run_native_against_official_producer(
        include_str!("box_regressions/multimodule/DependencyContinuationBoundOfAClassFormal.kt"),
        "DependencyContinuationBoundOfAClassFormal",
    );
}

/// A library `when` over a nullable parameter proves it non-null in its `else` branch.
#[test]
fn native_official_dependency_when_subject_proves_non_null_runs() {
    run_native_against_official_producer(
        include_str!("box_regressions/multimodule/DependencyWhenSubjectProvesNonNull.kt"),
        "DependencyWhenSubjectProvesNonNull",
    );
}

/// A library lambda post-increments a variable it captures.
#[test]
fn native_official_dependency_post_increments_a_captured_variable_runs() {
    run_native_against_official_producer(
        include_str!("box_regressions/multimodule/DependencyPostfixIncrementOfACapturedVar.kt"),
        "DependencyPostfixIncrementOfACapturedVar",
    );
}

/// A library inline member bounded by a nested interface of a private sealed interface.
#[test]
fn native_official_dependency_inline_bound_of_a_private_nested_classifier_runs() {
    run_native_against_official_producer(
        include_str!(
            "box_regressions/multimodule/DependencyInlineBoundOfAPrivateNestedClassifier.kt"
        ),
        "DependencyInlineBoundOfAPrivateNestedClassifier",
    );
}

/// A library body reads top-level properties declared nullable whose initializers are constants.
#[test]
fn native_official_dependency_reads_a_nullable_top_level_property_initialized_by_a_constant_runs() {
    run_native_against_official_producer(
        include_str!(
            "box_regressions/multimodule/DependencyReadsANullableTopLevelPropertyInitializedByAConstant.kt"
        ),
        "DependencyReadsANullableTopLevelPropertyInitializedByAConstant",
    );
}

/// A library body holds function references that kotlinc adapts to their expected function type.
#[test]
fn native_official_dependency_adapted_function_references_run() {
    run_native_against_official_producer(
        include_str!("box_regressions/multimodule/DependencyAdaptedFunctionReferences.kt"),
        "DependencyAdaptedFunctionReferences",
    );
}

/// A library member returns `setOf` of an anonymous object as a set of its supertype.
#[test]
fn native_official_dependency_returns_a_set_of_an_anonymous_object_runs() {
    run_native_against_official_producer(
        include_str!("box_regressions/multimodule/DependencyReturnsSetOfAnonymousObject.kt"),
        "DependencyReturnsSetOfAnonymousObject",
    );
}

/// A library body returns and calls an unbound reference to an extension function.
#[test]
fn native_official_dependency_lowers_an_unbound_reference_to_an_extension_function() {
    run_native_against_official_producer(
        include_str!(
            "box_regressions/multimodule/DependencyReferencesExtensionFunctionAsReflectiveType.kt"
        ),
        "DependencyReferencesExtensionFunctionAsReflectiveType",
    );
}

/// A library body adapts a reference bound to an extension function's receiver.
#[test]
fn native_official_dependency_bound_adapter_binds_the_extension_receiver_runs() {
    run_native_against_official_producer(
        include_str!("box_regressions/multimodule/DependencyBoundAdapterOverExtensionReceiver.kt"),
        "DependencyBoundAdapterOverExtensionReceiver",
    );
}

/// A library body constructs a class private to its library file with only the leading arguments:
/// the construction reaches the constructor's default entry.
#[test]
fn native_official_dependency_construction_leaving_defaults_runs_the_default_entry() {
    run_native_against_official_producer(
        include_str!("box_regressions/multimodule/DependencyBodyConstructsClassLeavingDefaults.kt"),
        "DependencyBodyConstructsClassLeavingDefaults",
    );
}

/// A library body calls an abstract member of an internal class of its own library.
#[test]
fn native_official_dependency_calls_an_abstract_member_of_an_internal_class_runs() {
    run_native_against_official_producer(
        include_str!(
            "box_regressions/multimodule/DependencyBodyCallsAbstractMemberOfInternalClass.kt"
        ),
        "DependencyBodyCallsAbstractMemberOfInternalClass",
    );
}

/// A library member reads `name` of a bound function reference.
#[test]
fn native_official_dependency_reads_the_name_of_a_function_reference_runs() {
    run_native_against_official_producer(
        include_str!("box_regressions/multimodule/DependencyReadsNameOfFunctionReference.kt"),
        "DependencyReadsNameOfFunctionReference",
    );
}

/// A library body compares a floating-point value with an operand its null or type test proved.
#[test]
fn native_official_dependency_compares_a_smart_cast_floating_point_operand_runs() {
    run_native_against_official_producer(
        include_str!("box_regressions/multimodule/DependencyBodyComparesSmartCastFloatingPoint.kt"),
        "DependencyBodyComparesSmartCastFloatingPoint",
    );
}

/// A library member passes a reference to a generic class's constructor as an initializer.
#[test]
fn native_official_dependency_references_a_generic_class_constructor_runs() {
    run_native_against_official_producer(
        include_str!("box_regressions/multimodule/DependencyReferencesGenericConstructor.kt"),
        "DependencyReferencesGenericConstructor",
    );
}

/// A library's file-private factory builds an object literal extending a generic builder and
/// passes a builder-receiver lambda to a file-private generic setup extension.
#[test]
fn native_official_dependency_builds_an_object_literal_through_a_private_setup_runs() {
    run_native_against_official_producer(
        include_str!(
            "box_regressions/multimodule/DependencyBuildsAnObjectLiteralThroughAPrivateSetup.kt"
        ),
        "DependencyBuildsAnObjectLiteralThroughAPrivateSetup",
    );
}

/// A library member constructs a class private to its enclosing class whose constructor takes
/// another such class.
#[test]
fn native_official_dependency_constructs_a_private_class_taking_a_private_class_runs() {
    run_native_against_official_producer(
        include_str!(
            "box_regressions/multimodule/DependencyConstructsPrivateClassTakingPrivateClass.kt"
        ),
        "DependencyConstructsPrivateClassTakingPrivateClass",
    );
}

// PLATFORM-SPECIFIC: official Kotlin/Native KLIB production and linking, as above. The complete
// portable Kotlin input is the shared multi-module regression.
//
/// A library function passes `select as Sel<*>` to a generic constructor: the official producer
/// types the call `WithOwner<out Any?>` and the parameter takes the projected value.
#[test]
fn native_official_dependency_star_projected_cast_fits_a_generic_constructor_parameter() {
    run_native_against_official_producer(
        include_str!("box_regressions/multimodule/starProjectedCastConstructorArgument.kt"),
        "starProjectedCastConstructorArgument",
    );
}

// PLATFORM-SPECIFIC: official Kotlin/Native KLIB production and linking exercise the import of a
// library body. The complete portable Kotlin input is the shared multi-module regression.
//
/// A library function that tests a value against a file-private interface of its library and calls
/// that interface's member is lowered from the official producer's body: the interface is
/// installed in the unit, so the type test and the member call dispatch through it.
#[test]
fn native_official_dependency_file_private_interface_dispatches_through_its_installed_class() {
    run_native_against_official_producer(
        include_str!(
            "box_regressions/multimodule/dependencyInstalledInterfaceTypeTestAndMemberCall.kt"
        ),
        "dependencyInstalledInterfaceTypeTestAndMemberCall",
    );
}

// PLATFORM-SPECIFIC: official Kotlin/Native KLIB production and linking, as above. The complete
// portable Kotlin input is the shared multi-module regression.
//
/// Two files of the consumer each install a different file-private interface of the library:
/// their members take distinct module-wide numbers, so each call reaches its own member.
#[test]
fn native_official_dependency_interfaces_installed_by_two_files_keep_distinct_numbers() {
    run_native_against_official_producer(
        include_str!("box_regressions/multimodule/dependencyInstalledInterfacesInTwoFiles.kt"),
        "dependencyInstalledInterfacesInTwoFiles",
    );
}

// PLATFORM-SPECIFIC: official Kotlin/Native KLIB production and linking, as above. The complete
// portable Kotlin input is the shared multi-module regression.
//
/// A library lambda calls an abstract member of its receiver's class before anything constructs
/// the class: the call is the class's dispatch slot, which the private subclass implements.
#[test]
fn native_official_dependency_abstract_member_called_before_construction_dispatches() {
    run_native_against_official_producer(
        include_str!(
            "box_regressions/multimodule/dependencyAbstractMemberCalledBeforeConstruction.kt"
        ),
        "dependencyAbstractMemberCalledBeforeConstruction",
    );
}

// PLATFORM-SPECIFIC: official Kotlin/Native KLIB production and linking, as above. The complete
// portable Kotlin input is the shared multi-module regression.
//
/// A library body reads properties whose getter an interface implements by default (delegated,
/// overridden, direct interface parameter, and qualified `super`).
#[test]
fn native_official_dependency_interface_default_accessor_dispatches() {
    run_native_against_official_producer(
        include_str!("box_regressions/multimodule/dependencyInterfaceDefaultAccessor.kt"),
        "DependencyInterfaceDefaultAccessor",
    );
}

// PLATFORM-SPECIFIC: official Kotlin/Native KLIB production and linking, as above. The complete
// portable Kotlin input is the shared multi-module regression.
//
/// A library lambda's parameter is a class private to the library's file: the lambda's header
/// names the class as the body that creates it does.
#[test]
fn native_official_dependency_lambda_over_file_private_class_runs() {
    run_native_against_official_producer(
        include_str!("box_regressions/multimodule/dependencyLambdaOverFilePrivateClass.kt"),
        "dependencyLambdaOverFilePrivateClass",
    );
}

// PLATFORM-SPECIFIC: official Kotlin/Native KLIB production and linking, as above. The complete
// portable Kotlin input is the shared multi-module regression.
//
/// A library body reads and writes a property a class private to its file inherits: the
/// accessors link to the inherited property's.
#[test]
fn native_official_dependency_file_private_class_inherited_property_runs() {
    run_native_against_official_producer(
        include_str!("box_regressions/multimodule/dependencyFilePrivateClassInheritedProperty.kt"),
        "dependencyFilePrivateClassInheritedProperty",
    );
}

// PLATFORM-SPECIFIC: official Kotlin/Native KLIB production and linking, as above. The complete
// portable Kotlin input is the shared multi-module regression.
//
/// A library lambda destructures its parameter: each named component is a local of the lambda.
#[test]
fn native_official_dependency_lambda_destructures_its_parameter() {
    run_native_against_official_producer(
        include_str!("box_regressions/multimodule/DependencyBodyDestructuresLambdaParameter.kt"),
        "DependencyBodyDestructuresLambdaParameter",
    );
}

/// A library's private class implements an interface member with a member it inherits, and no body
/// calls that member.
#[test]
fn native_official_dependency_inherited_implementation_nothing_calls() {
    run_native_against_official_producer(
        include_str!("box_regressions/multimodule/inheritedInterfaceImplementationNeverCalled.kt"),
        "inheritedInterfaceImplementationNeverCalled",
    );
}

/// A library body calls an override and leaves out an argument whose default the overridden
/// declaration declares: the call goes through that declaration's default.
#[test]
fn native_official_dependency_override_call_takes_the_inherited_default() {
    run_native_against_official_producer(
        include_str!(
            "box_regressions/multimodule/DependencyBodyCallsOverrideWithInheritedDefault.kt"
        ),
        "DependencyBodyCallsOverrideWithInheritedDefault",
    );
}

/// A library body builds an object literal whose `init` block runs a member of the literal.
#[test]
fn native_official_dependency_object_literal_with_an_init_block_runs() {
    run_native_against_official_producer(
        include_str!("box_regressions/multimodule/DependencyObjectLiteralWithInitBlock.kt"),
        "DependencyObjectLiteralWithInitBlock",
    );
}

/// A library body calls a function and leaves out its `vararg`: the call passes an empty pack.
#[test]
fn native_official_dependency_body_call_leaving_out_a_vararg_passes_an_empty_pack() {
    run_native_against_official_producer(
        include_str!("box_regressions/multimodule/DependencyBodyCallsVarargWithoutElements.kt"),
        "DependencyBodyCallsVarargWithoutElements",
    );
}

/// A library body stores a `!!` read into a nullable property, which kotlinc types as the
/// property's nullable type.
#[test]
fn native_official_dependency_not_null_assertion_into_a_nullable_property_runs() {
    run_native_against_official_producer(
        include_str!(
            "box_regressions/multimodule/DependencyBodyAssertsNonNullIntoNullableProperty.kt"
        ),
        "DependencyBodyAssertsNonNullIntoNullableProperty",
    );
}

// PLATFORM-SPECIFIC: official Kotlin/Native KLIB production and linking, as above. The complete
// portable Kotlin input is the shared multi-module regression.
//
/// A library data class's generated `hashCode` hashes a function-typed property. The official
/// producer serializes the call as a member of `kotlin.Function3`, which no KLIB declares: the
/// language owns function classifiers, whose `hashCode` is the one `Any` declares.
#[test]
fn native_official_dependency_data_class_hashes_its_function_typed_property() {
    run_native_against_official_producer(
        include_str!("box_regressions/multimodule/dependencyDataClassFunctionTypeHashCode.kt"),
        "dependencyDataClassFunctionTypeHashCode",
    );
}

/// A library body calls an array factory with no elements: the omitted vararg is an empty pack.
#[test]
fn native_official_dependency_array_factory_with_no_elements_is_empty() {
    run_native_against_official_producer(
        include_str!(
            "box_regressions/multimodule/DependencyBodyCallsArrayFactoryWithNoElements.kt"
        ),
        "DependencyBodyCallsArrayFactoryWithNoElements",
    );
}

/// A library body constructs a value class with its defaulted parameter omitted.
#[test]
fn native_official_dependency_body_constructs_value_class_with_default() {
    // PLATFORM-SPECIFIC: `@JvmInline` is optional only on the JVM, and the Native producer
    // rejects it in platform sources; the portable program is the shared multi-module regression.
    let source = include_str!(
        "box_regressions/multimodule/DependencyBodyConstructsValueClassWithDefault.kt"
    );
    let stem = "DependencyBodyConstructsValueClassWithDefault";
    super::box_reference_classes::checked_box(source, stem)
        .expect("pinned kotlinc must run the whole producer and consumer");
    compile_native_against_official_producer(
        &source.replace("OPTIONAL_JVM_INLINE_ANNOTATION", ""),
        stem,
    );
}

/// A library body calls an interface member with only the leading arguments: the call reaches the
/// member's default entry through the interface.
#[test]
fn native_official_dependency_interface_call_leaving_defaults_runs_the_default_entry() {
    run_native_against_official_producer(
        include_str!(
            "box_regressions/multimodule/DependencyBodyCallsInterfaceMemberLeavingDefaults.kt"
        ),
        "DependencyBodyCallsInterfaceMemberLeavingDefaults",
    );
}

/// A library body tests for a sealed interface private to its file and calls a member of it.
#[test]
fn native_official_dependency_uses_private_sealed_interface() {
    run_native_against_official_producer(
        include_str!("box_regressions/multimodule/DependencyBodyUsesPrivateSealedInterface.kt"),
        "DependencyBodyUsesPrivateSealedInterface",
    );
}

/// A library body reads an abstract accessor of a public interface nested in a private one.
#[test]
fn native_official_dependency_reads_an_accessor_of_a_class_nested_in_a_private_interface() {
    run_native_against_official_producer(
        include_str!(
            "box_regressions/multimodule/DependencyBodyReadsAccessorOfClassNestedInPrivateInterface.kt"
        ),
        "DependencyBodyReadsAccessorOfClassNestedInPrivateInterface",
    );
}

/// A library body loops over a stepped progression: the progression is not a range literal, so
/// the loop iterates through the iterator protocol and each call stays a reached declaration.
#[test]
fn native_official_dependency_loops_over_stepped_range() {
    run_native_against_official_producer(
        include_str!("box_regressions/multimodule/DependencyBodyLoopsOverSteppedRange.kt"),
        "DependencyBodyLoopsOverSteppedRange",
    );
}

/// A library body returns a range value, so counted-loop preparation leaves its construction.
#[test]
fn native_official_dependency_returns_a_range_value() {
    run_native_against_official_producer(
        include_str!("box_regressions/multimodule/DependencyBodyReturnsARangeValue.kt"),
        "DependencyBodyReturnsARangeValue",
    );
}

/// A library body constructs a class private to its file that extends a standard library class.
#[test]
fn native_official_dependency_constructs_private_class_extending_library_class() {
    run_native_against_official_producer(
        include_str!(
            "box_regressions/multimodule/DependencyBodyConstructsPrivateClassExtendingLibraryClass.kt"
        ),
        "DependencyBodyConstructsPrivateClassExtendingLibraryClass",
    );
}

// PLATFORM-SPECIFIC: official Kotlin/Native KLIB production and linking, as above. The complete
// portable Kotlin input is the shared multi-module regression.
//
/// As above for a reflective function type: `KFunction1.hashCode` reaches `Any` through the
/// classifier's declared supertypes `KFunction` and `Function1`.
#[test]
fn native_official_dependency_data_class_hashes_its_reflective_function_typed_property() {
    run_native_against_official_producer(
        include_str!(
            "box_regressions/multimodule/dependencyDataClassReflectiveFunctionTypeHashCode.kt"
        ),
        "dependencyDataClassReflectiveFunctionTypeHashCode",
    );
}

/// A library body smart casts a value of one interface to another, unrelated interface: the cast
/// narrows, since any class can implement both.
#[test]
fn native_official_dependency_smart_casts_to_an_unrelated_interface() {
    run_native_against_official_producer(
        include_str!("box_regressions/multimodule/DependencyBodySmartCastsToUnrelatedInterface.kt"),
        "DependencyBodySmartCastsToUnrelatedInterface",
    );
}

/// A class below an abstract chain of a library, over a stdlib class and `ContinuationInterceptor`,
/// is called through the stdlib interfaces from another module.
#[test]
fn native_official_dependency_class_inherits_stdlib_interface_default_through_an_abstract_chain() {
    run_native_against_official_producer(
        include_str!(
            "box_regressions/multimodule/DependencyClassInheritsStdlibInterfaceDefaultThroughAbstractChain.kt"
        ),
        "DependencyClassInheritsStdlibInterfaceDefaultThroughAbstractChain",
    );
}

/// Run the shared two-module program's consumer against the library the pinned kotlinc-native
/// produces, after kotlinc has established the program's result.
pub(super) fn run_native_against_official_producer(source: &str, stem: &str) {
    super::box_reference_classes::checked_box(source, stem)
        .expect("pinned kotlinc must run the whole producer and consumer");
    compile_native_against_official_producer(source, stem);
}

// PLATFORM-SPECIFIC: kotlinx.cinterop.convert is provided by Kotlin/Native.
#[test]
fn native_c_integer_conversions_link_from_an_official_klib_body() {
    let producer = r#"
@file:OptIn(kotlinx.cinterop.ExperimentalForeignApi::class)
import kotlinx.cinterop.convert

@Suppress("NOTHING_TO_INLINE")
inline fun widenSigned(value: Int): Long = value.convert<Long>()

@Suppress("NOTHING_TO_INLINE")
inline fun widenUnsigned(value: UInt): Long = value.convert<Long>()
"#;
    let consumer = r#"
fun box(): String {
    if (widenSigned(-3) != -3L) return "signed widening"
    if (widenUnsigned(0xFFFFFFFDu) != 4294967293L) return "unsigned widening"
    return "OK"
}
"#;
    let source = format!("// MODULE: lib\n{producer}// MODULE: main(lib)\n{consumer}");
    use super::kotlin_native_multimodule_support::{
        kotlin_native_multimodule_outcome, NativeModulesOutcome,
    };
    assert_eq!(
        kotlin_native_multimodule_outcome(&source),
        Some(NativeModulesOutcome::Answer("OK".into())),
    );
    compile_native_against_official_producer(&source, "integerConversionsFromOfficialKlib");
}

// PLATFORM-SPECIFIC: `kotlin.native.processUnhandledException` and its hook are Kotlin/Native
// only. A library body, not the program, calls the runtime entry: the library's exported hook runner
// must be emitted with it, and the program's own hook runs.
#[test]
fn native_a_library_body_processing_an_unhandled_exception_runs_the_programs_hook() {
    let producer = r#"
@file:OptIn(kotlin.experimental.ExperimentalNativeApi::class)
import kotlin.native.processUnhandledException

fun report(message: String) {
    processUnhandledException(IllegalStateException(message))
}
"#;
    let consumer = r#"
@file:OptIn(kotlin.experimental.ExperimentalNativeApi::class)
import kotlin.native.setUnhandledExceptionHook

fun box(): String {
    var seen = ""
    setUnhandledExceptionHook { seen += it.message + ";" }
    report("first")
    report("second")
    return if (seen == "first;second;") "OK" else "seen=" + seen
}
"#;
    let source = format!("// MODULE: lib\n{producer}// MODULE: main(lib)\n{consumer}");
    use super::kotlin_native_multimodule_support::{
        kotlin_native_multimodule_outcome, NativeModulesOutcome,
    };
    assert_eq!(
        kotlin_native_multimodule_outcome(&source),
        Some(NativeModulesOutcome::Answer("OK".into())),
    );
    compile_native_against_official_producer(&source, "libraryProcessesUnhandledException");
}

// PLATFORM-SPECIFIC: `kotlin.native.processUnhandledException` is Kotlin/Native only. A library body
// calls the runtime entry while no module of the program ever installs an unhandled exception hook,
// so nothing in the program reaches the hook holder: the library's hook runner, which the runtime
// calls back through, must still be emitted with the holder object and its internal accessor. The
// call is never made, so the program answers; what is pinned is that it compiles and links.
#[test]
fn native_a_library_body_reaching_the_entry_emits_the_hook_holder_without_a_program_hook() {
    let producer = r#"
@file:OptIn(kotlin.experimental.ExperimentalNativeApi::class)
import kotlin.native.processUnhandledException

fun report(message: String) {
    processUnhandledException(IllegalStateException(message))
}
"#;
    let consumer = r#"
fun box(): String {
    var calls = 0
    if (calls > 0) report("never")
    return "OK"
}
"#;
    let source = format!("// MODULE: lib\n{producer}// MODULE: main(lib)\n{consumer}");
    use super::kotlin_native_multimodule_support::{
        kotlin_native_multimodule_outcome, NativeModulesOutcome,
    };
    assert_eq!(
        kotlin_native_multimodule_outcome(&source),
        Some(NativeModulesOutcome::Answer("OK".into())),
    );
    compile_native_against_official_producer(&source, "libraryReachesEntryWithoutHook");
}

fn compile_native_against_official_producer(source: &str, stem: &str) {
    let Some(target) = host() else {
        if std::env::var_os("KRUSTY_REQUIRE_NATIVE_CONFORMANCE").is_some() {
            panic!("required Native target/KLIB setup is unavailable");
        }
        return;
    };
    let modules = krusty::conformance::split_modules(source).expect("the module program");
    let Some((consumer, producers)) = modules.split_last() else {
        panic!("producer and consumer modules")
    };
    let mut official = Vec::new();
    for producer in producers {
        let [(producer_stem, producer_text)] = producer.files.as_slice() else {
            panic!("one complete producer")
        };
        let work = super::common::scratch_dir().expect("official producer directory");
        let producer_file = work.join(format!("{producer_stem}.kt"));
        std::fs::write(&producer_file, producer_text).expect("write the producer source");
        let mut arguments = vec![
            "-nopack".to_owned(),
            "-module-name".to_owned(),
            producer.name.clone(),
        ];
        for dependency in &producer.deps {
            let (_, library): &(String, std::path::PathBuf) = official
                .iter()
                .find(|(name, _)| name == dependency)
                .expect("a producer's dependencies precede it");
            arguments.push("-l".to_owned());
            arguments.push(library.display().to_string());
        }
        let Some((produced, library)) = crate::reference_invocation_support::run_reference(
            krusty::compilation_target::CompilationTarget::Native,
            &work,
            &[producer_file],
            &arguments,
            false,
        ) else {
            if std::env::var_os("KRUSTY_REQUIRE_NATIVE_CONFORMANCE").is_some() {
                panic!("KRUSTY_KOTLIN_NATIVE is required for the official producer");
            }
            return;
        };
        assert_eq!(produced.status, 0, "official producer: {}", produced.stderr);
        official.push((producer.name.clone(), library));
    }
    let work = super::common::scratch_dir().expect("official consumer directory");
    let stdlib = krusty::toolchain::kotlin_stdlib_klib(
        krusty::compilation_target::CompilationTarget::Native,
    )
    .expect("the Native stdlib KLIB");
    let mut inputs_libraries = vec![krusty::klib_libraries::KlibLibraryInput::platform_stdlib(
        stdlib,
        krusty::klib_libraries::KlibStdlibSemantics::Native,
    )];
    inputs_libraries.extend(
        official
            .into_iter()
            .map(|(_, library)| krusty::klib_libraries::KlibLibraryInput::dependency(library)),
    );
    let (libraries, native_imports) = krusty_native::NativeKlibInputs::open(
        &inputs_libraries,
        target,
        krusty::klib_libraries::KlibSignatureLink::default(),
    )
    .map(krusty_native::NativeKlibInputs::into_parts)
    .expect("the official producer artifact and the Native stdlib");
    let stems = consumer
        .files
        .iter()
        .map(|(stem, _)| stem.clone())
        .collect::<Vec<_>>();
    let inputs = consumer
        .files
        .iter()
        .zip(&stems)
        .map(|((_, text), stem)| krusty::source::SourceInput::kotlin(text).with_file_stem(stem))
        .collect::<Vec<_>>();
    let mut diags = krusty::diag::DiagSink::new();
    let analysis = krusty::frontend::analyze_source_set_streaming(
        &inputs,
        krusty::frontend::PlatformProvider::new(
            krusty::compilation_target::CompilationTarget::Native,
            Box::new(libraries.for_compilation()),
        ),
        &krusty::features::Session::new(
            krusty::features::LangFeatures::from_environment(),
            &consumer.name,
        ),
        &mut diags,
    );
    let backend = CraneliftBackend::new(target)
        .with_entry(Entry::Box)
        .with_entry_module(consumer.name.clone())
        .verified();
    let artifacts = krusty::compiler::emit_analyzed(analysis, &stems, &backend, &mut diags);
    assert!(diags.diags.is_empty(), "{:#?}", diags.diags);
    let outcome = NativeLane {
        target: Some(target),
    }
    .run_artifacts(
        &work,
        stem,
        "import",
        source,
        box_lane::CompiledProgram {
            artifacts,
            native_imports,
        },
    );
    assert_eq!(outcome, Outcome::Pass);
    std::fs::remove_dir_all(work).expect("remove the producer directory");
}

#[test]
fn native_virtual_getter_reads_a_captured_inline_parameter_from_an_official_klib() {
    run_native_against_official_producer(
        include_str!("box_regressions/multimodule/objectCapturesInlineParameter.kt"),
        "objectCapturesInlineParameter",
    );
}

/// Compile `box()` returning `"OK"` against the Native stdlib, as a program whose runtime
/// references the `@ExportForCppRuntime` symbols `runtime_exports`, and run it.
fn run_native_ok_program_over_runtime_exports(
    target: NativeTarget,
    runtime_exports: &[&str],
) -> (Outcome, Vec<Vec<u8>>) {
    let source = "fun box(): String = \"OK\"\n";
    let stdlib = krusty::toolchain::kotlin_stdlib_klib(
        krusty::compilation_target::CompilationTarget::Native,
    )
    .expect("the Native stdlib KLIB");
    let (libraries, native_imports) = krusty_native::NativeKlibInputs::open(
        &[krusty::klib_libraries::KlibLibraryInput::platform_stdlib(
            stdlib,
            krusty::klib_libraries::KlibStdlibSemantics::Native,
        )],
        target,
        krusty::klib_libraries::KlibSignatureLink::default(),
    )
    .map(krusty_native::NativeKlibInputs::into_parts)
    .expect("the Native stdlib");
    let libraries = libraries.with_runtime_exports(
        runtime_exports
            .iter()
            .map(|name| name.to_string())
            .collect(),
    );
    let mut diags = krusty::diag::DiagSink::new();
    let analysis = krusty::frontend::analyze_source_set_streaming(
        &[krusty::source::SourceInput::kotlin(source).with_file_stem("runtimeExports")],
        krusty::frontend::PlatformProvider::new(
            krusty::compilation_target::CompilationTarget::Native,
            Box::new(libraries),
        ),
        &krusty::features::Session::new(
            krusty::features::LangFeatures::from_environment(),
            "runtimeExports",
        ),
        &mut diags,
    );
    let backend = CraneliftBackend::new(target)
        .with_entry(Entry::Box)
        .with_entry_module("runtimeExports".to_owned())
        .verified();
    let artifacts = krusty::compiler::emit_analyzed(
        analysis,
        &["runtimeExports".to_owned()],
        &backend,
        &mut diags,
    );
    assert!(diags.diags.is_empty(), "{:#?}", diags.diags);
    let objects = artifacts
        .iter()
        .filter(|(name, _)| name.ends_with(".o"))
        .map(|(_, object)| object.clone())
        .collect();
    let work = super::common::scratch_dir().expect("scratch directory");
    let outcome = NativeLane {
        target: Some(target),
    }
    .run_artifacts(
        &work,
        "runtimeExports",
        "exports",
        source,
        box_lane::CompiledProgram {
            artifacts,
            native_imports,
        },
    );
    std::fs::remove_dir_all(work).expect("remove the scratch directory");
    (outcome, objects)
}

/// Whether one of the program's objects defines `symbol` as a global.
fn objects_define(objects: &[Vec<u8>], symbol: &str) -> bool {
    use object::{Object, ObjectSymbol};
    objects.iter().any(|bytes| {
        object::File::parse(bytes.as_slice())
            .expect("a relocatable object")
            .symbols()
            .any(|candidate| {
                candidate.is_global() && !candidate.is_undefined() && candidate.name() == Ok(symbol)
            })
    })
}

// PLATFORM-SPECIFIC: the C runtime calls library functions back through `@ExportForCppRuntime`
// symbols, which exists only on Native.
#[test]
fn native_program_defines_the_library_exports_its_runtime_references() {
    let target = host().expect("the Native KLIB and runtime are required for this test");
    let hook = "Kotlin_runUnhandledExceptionHook";
    let (outcome, objects) = run_native_ok_program_over_runtime_exports(target, &[hook]);
    assert_eq!(outcome, Outcome::Pass);
    assert!(
        objects_define(&objects, hook),
        "the library's hook runner is emitted under the symbol the runtime references"
    );
    let (outcome, objects) = run_native_ok_program_over_runtime_exports(target, &[]);
    assert_eq!(outcome, Outcome::Pass);
    assert!(
        !objects_define(&objects, hook),
        "a program whose runtime references no export carries none"
    );
}

/// PLATFORM-SPECIFIC: `kotlin.native.ref.WeakReference` exists only on Native, so there is no JVM
/// oracle. The standard library binds `getWeakReferenceImpl` to the runtime by
/// `@GCUnsafeCall("Konan_getWeakReferenceImpl")`; a collection must clear a reference whose
/// referent died and leave one whose referent is alive.
#[test]
fn native_a_weak_reference_is_cleared_when_its_referent_dies() {
    // Kotlin/Native's weak references and collector have no JVM counterpart, so the program is not
    // portable and stays out of `box_regressions`.
    let source = r####"@file:OptIn(kotlin.experimental.ExperimentalNativeApi::class, kotlin.native.runtime.NativeRuntimeApi::class)

import kotlin.native.ref.WeakReference
import kotlin.native.runtime.GC

class Box(val value: Int)

fun weakToTemporary(): WeakReference<Box> {
    val temporary = Box(7)
    val weak = WeakReference(temporary)
    check(weak.get()?.value == 7)
    return weak
}

fun box(): String {
    val kept = Box(1)
    val keptWeak = WeakReference(kept)
    val cleared = weakToTemporary()
    val explicit = WeakReference(kept)
    explicit.clear()
    GC.collect()
    if (cleared.get() != null) return "a dead referent was not cleared"
    if (keptWeak.get() !== kept) return "a live referent was cleared"
    if (explicit.get() != null) return "a cleared reference answered"
    if (kept.value != 1) return "the referent changed"
    return "OK"
}
"####;
    let target = host().expect("Native KLIB/runtime is required for this test");
    let lane = NativeLane {
        target: Some(target),
    };
    let outcome = lane.compile_and_run(
        &std::env::temp_dir(),
        "nativeWeakReference",
        &[("nativeWeakReference.kt".to_string(), source.to_string())],
        source,
    );
    assert_eq!(outcome, Outcome::Pass, "nativeWeakReference");
}

// PLATFORM-SPECIFIC: Kotlin/Native's order of class initialization (`class_initialization_order`).
#[test]
fn native_class_initialization_follows_kotlin_native() {
    let source = super::class_initialization_order::program(
        super::class_initialization_order::native_trace(),
    );
    assert_eq!(
        run_native_abi_case(&source, "classInitializationOrder"),
        Outcome::Pass,
        "Native class initialization follows the selected Kotlin release"
    );
}

#[test]
fn native_class_properties_export_their_checked_accessors() {
    for (source, stem) in [
        (
            include_str!("box_regressions/classPropertyDependencyExports.kt"),
            "classPropertyDependencyExports",
        ),
        (
            include_str!("box_regressions/delegatedPropertyDependencyExports.kt"),
            "delegatedPropertyDependencyExports",
        ),
    ] {
        super::box_reference_classes::checked_box(source, stem)
            .expect("pinned kotlinc must run the whole property export module graph");
        assert_eq!(
            run_native_abi_case(source, stem),
            Outcome::Pass,
            "property accessor declarations must retain their module export identities"
        );
    }
}

#[test]
fn native_dependency_interface_properties_dispatch_their_exact_accessor_roles() {
    for (source, stem) in [
        (
            include_str!("box_regressions/delegatedLibraryClassMembers.kt"),
            "delegatedLibraryClassMembers",
        ),
        (
            include_str!("box_regressions/multimodule/dependencyInterfacePropertyCalls.kt"),
            "dependencyInterfacePropertyCalls",
        ),
    ] {
        super::box_reference_classes::checked_box(source, stem)
            .expect("pinned kotlinc must run the whole interface property module graph");
        assert_eq!(
            run_native_abi_case(source, stem),
            Outcome::Pass,
            "interface getters and setters must use their exact property dispatch identities"
        );
    }
}

/// A required inline dependency function whose body cannot become a template rejects its caller:
/// it is never compiled as a direct call of the dependency function.
// PLATFORM-SPECIFIC: Native expands required KLIB inline bodies in common IR; JVM uses bytecode.
#[test]
fn native_a_declined_required_inline_body_rejects_the_caller() {
    let case = super::dependency_template_rejections::DECLINED_REQUIRED_INLINE_BODY;
    super::box_reference_classes::checked_box(case.source, case.stem)
        .expect("pinned kotlinc must run the required-inline rejection fixture");
    let Some(target) = host() else {
        if std::env::var_os("KRUSTY_REQUIRE_NATIVE_CONFORMANCE").is_some() {
            panic!(
                "{}: required Native target/KLIB setup is unavailable",
                case.stem
            );
        }
        return;
    };
    let modules = krusty::conformance::split_modules(case.source).expect("valid module test shape");
    let units = krusty::conformance::module_units(&modules);
    let lane = NativeLane {
        target: Some(target),
    };
    let outcome =
        lane.compile_modules_and_run(&std::env::temp_dir(), case.stem, &units, case.source);
    super::dependency_template_rejections::assert_required_inline_rejection(
        case.stem,
        &outcome,
        &super::dependency_template_rejections::declined_count_of(),
    );
}

/// A required stdlib inline template must run with its receiver and caller's continuation.
// PLATFORM-SPECIFIC: this tests the Native KLIB inline entry and its continuation ABI.
#[test]
fn native_starts_a_suspend_extension_through_the_required_stdlib_template() {
    let src = super::dependency_template_rejections::STDLIB_SUSPEND_EXTENSION;
    let stem = "stdlibSuspendExtension";
    super::dependency_template_rejections::verify_stdlib_inline_with_kotlinc(stem, src);
    let Some(target) = host() else {
        if std::env::var_os("KRUSTY_REQUIRE_NATIVE_CONFORMANCE").is_some() {
            panic!("{stem}: required Native target/KLIB setup is unavailable");
        }
        return;
    };
    let lane = NativeLane {
        target: Some(target),
    };
    let outcome = lane.compile_and_run(
        &std::env::temp_dir(),
        stem,
        &[(format!("{stem}.kt"), src.to_string())],
        src,
    );
    assert_eq!(outcome, Outcome::Pass, "{stem}");
}

// PLATFORM-SPECIFIC: pins the Native backend's exact decline after expanding the stdlib template.
#[test]
fn native_declines_the_unresolved_type_test_in_a_stdlib_sequence_template() {
    let case = super::dependency_template_rejections::STDLIB_SEQUENCE_FILTER;
    super::dependency_template_rejections::verify_stdlib_inline_with_kotlinc(
        case.stem,
        case.source,
    );
    let Some(target) = host() else {
        if std::env::var_os("KRUSTY_REQUIRE_NATIVE_CONFORMANCE").is_some() {
            panic!(
                "{}: required Native target/KLIB setup is unavailable",
                case.stem
            );
        }
        return;
    };
    let lane = NativeLane {
        target: Some(target),
    };
    let outcome = lane.compile_and_run(
        &std::env::temp_dir(),
        case.stem,
        &[(format!("{}.kt", case.stem), case.source.to_owned())],
        case.source,
    );
    super::dependency_template_rejections::assert_stdlib_sequence_filter_declines(
        &outcome,
        "an `is` check",
    );
}

#[test]
fn native_module_abi_symbols_keep_same_named_internal_classifiers_distinct() {
    // PLATFORM-SPECIFIC: Native value-class syntax and module-qualified runtime/box/unbox symbols.
    let source = "// TARGET_BACKEND: NATIVE\n\
                 // MODULE: left\npackage shared\ninternal class Token(val value: String)\ninternal value class Packed(val value: String)\n\
                 // MODULE: right\npackage shared\ninternal class Token(val value: String)\ninternal value class Packed(val value: String)\n\
                 // MODULE: main(left, right)\nfun box() = \"OK\"\n";
    assert_eq!(
        run_native_abi_case(source, "multimoduleNativeAbiSymbols"),
        Outcome::Pass,
        "Native ABI identities must remain distinct across the exact module graph"
    );
}

// PLATFORM-SPECIFIC: Native object markers join source declarations to their KLIB export records.
// Both pinned reference compilers run the same module graph before Native linkage is checked.
#[test]
fn native_callable_reference_identity_survives_a_source_module_export() {
    let source = r#"// MODULE: library
// FILE: Library.kt
package referenceidentity
fun step(value: Int): Int = value + 1
fun different(value: Int): Int = value + 2
fun fromLibrary(): Any = ::step

// MODULE: main(library)
// FILE: Box.kt
import referenceidentity.*
fun box(): String {
    val original = fromLibrary()
    val imported: Any = ::step
    if (original != imported || imported != original) return "declaration identity"
    if (original.hashCode() != imported.hashCode()) return "declaration hash"
    if (original == ::different || ::different == imported) return "different declaration"
    return "OK"
}
"#;
    let stem = "sourceModuleReferenceIdentity";
    super::box_reference_classes::checked_box(source, stem)
        .expect("pinned kotlinc must run the exact reference-identity module graph");
    assert_eq!(
        run_native_abi_case(source, stem),
        Outcome::Pass,
        "Native reference identity must use the source declaration across its KLIB export"
    );
}

#[test]
fn native_generic_class_members_instantiate_their_declared_dependency_exports() {
    let source = include_str!("box_regressions/multimodule/multimoduleGenericClassMembers.kt");
    let stem = "multimoduleGenericClassMembers";
    super::box_reference_classes::checked_box(source, stem)
        .expect("the JVM oracle must run the complete generic-member module graph");
    assert_eq!(
        run_native_abi_case(source, stem),
        Outcome::Pass,
        "class and method formals must instantiate independently without changing the export ABI"
    );
}

#[test]
fn native_cross_module_superclasses_keep_selected_constructor_and_generic_method_frames() {
    let source = include_str!("box_regressions/multimodule/sourceLibraryGenericClassDispatch.kt");
    let stem = "sourceLibraryGenericClassDispatch";
    super::box_reference_classes::checked_box(source, stem)
        .expect("the JVM oracle must run the complete source superclass module graph");
    assert_eq!(
        run_native_abi_case(source, stem),
        Outcome::Pass,
        "Native must preserve selected superclass ABI across module boundaries"
    );
}

#[test]
fn native_common_subclass_uses_the_actualized_library_superclass_layout() {
    let source = include_str!(
        "box_regressions/multimodule/commonClassExtendsActualizedDependencyThrowable.kt"
    );
    assert_eq!(
        run_native_abi_case(source, "commonClassExtendsActualizedDependencyThrowable"),
        Outcome::Pass,
        "a common subclass must use its actual library superclass's layout"
    );
}

#[test]
fn native_cross_module_superclass_publishes_the_bridges_its_function_supertype_needs() {
    let source = include_str!("box_regressions/multimodule/sourceLibraryUnboxedFunctionBridge.kt");
    let stem = "sourceLibraryUnboxedFunctionBridge";
    super::box_reference_classes::checked_box(source, stem)
        .expect("the JVM oracle must run the complete source superclass module graph");
    assert_eq!(
        run_native_abi_case(source, stem),
        Outcome::Pass,
        "a library class's vtable bridges must be linkable by a subclass in another module"
    );
}

/// One module of two files: the superclass's secondary constructor is reached from the other file.
#[test]
fn native_cross_file_superclasses_keep_selected_secondary_constructor() {
    assert_eq!(
        run_native_portable_box(
            include_str!("box_regressions/crossFileSuperclassSecondary.kt"),
            "crossFileSuperclassSecondary",
        ),
        Outcome::Pass,
        "Native must preserve the selected superclass constructor across file boundaries"
    );
}

#[test]
fn native_data_class_signed_array_members_are_lowered_from_the_library_klib() {
    let source = include_str!("box_regressions/multimodule/dataClassSignedArrayMembers.kt");
    let stem = "dataClassSignedArrayMembers";
    super::box_reference_classes::checked_box(source, stem)
        .expect("the JVM oracle must run the complete signed-array KLIB module graph");
    assert_eq!(
        run_native_abi_case(source, stem),
        Outcome::Pass,
        "Native must lower generated signed-array data-class members from the producer KLIB"
    );
}

/// Run a portable one-file program on the KLIB Native lane, after the pinned JVM compiler ran it
/// to `OK`, which is the answer the Native program must give.
fn run_native_portable_box(source: &str, stem: &str) -> Outcome {
    super::box_reference_classes::checked_box(source, stem)
        .expect("pinned kotlinc must run the portable program as OK");
    let Some(target) = host() else {
        return Outcome::Harness("required Native target/KLIB setup is unavailable".into());
    };
    let lane = NativeLane {
        target: Some(target),
    };
    let sources = match box_lane::prepare_sources(source, stem, TestTarget::Native) {
        Ok(sources) => sources,
        Err(outcome) => return outcome,
    };
    lane.compile_and_run(&std::env::temp_dir(), stem, &sources, source)
}

/// A `StringBuilder` appended to through `Appendable` from a file declaring no `Appendable` of
/// its own: the call goes through the interface member, and the builder is one the runtime makes
/// rather than a class of the program. The stdlib's `joinTo` appends to its buffer this way.
#[test]
fn native_appendable_calls_reach_the_runtime_string_builder() {
    let source = r#"fun put(a: Appendable): Appendable = a.append('y').append("zz")

fun <A : Appendable> bounded(buffer: A): A {
    buffer.append(null)
    return buffer
}

fun box(): String {
    val sb = StringBuilder("x")
    if (put(sb) !== sb) return "fail answer"
    if (bounded(sb).toString() != "xyzznull") return "fail text: $sb"
    return "OK"
}
"#;
    assert_eq!(
        run_native_portable_box(source, "appendableRuntimeBuilder"),
        Outcome::Pass,
        "an `Appendable` call must reach the runtime builder's own `append`"
    );
}

/// A `StringBuilder` and a class of the program both appended to through one `Appendable` call
/// site: each keeps its own `append`.
#[test]
fn native_appendable_calls_reach_the_runtime_string_builder_beside_an_implementor() {
    let source = r#"class Counter : Appendable {
    var count = 0
    override fun append(value: Char): Appendable { count += 1; return this }
    override fun append(value: CharSequence?): Appendable { count += 10; return this }
    override fun append(value: CharSequence?, startIndex: Int, endIndex: Int): Appendable {
        count += 100
        return this
    }
}

fun put(a: Appendable) {
    a.append('y')
    a.append("zz")
}

fun box(): String {
    val sb = StringBuilder()
    put(sb)
    if (sb.toString() != "yzz") return "fail builder: $sb"
    val counter = Counter()
    put(counter)
    if (counter.count != 11) return "fail counter: ${counter.count}"
    return "OK"
}
"#;
    assert_eq!(
        run_native_portable_box(source, "appendableRuntimeBuilderBesideImplementor"),
        Outcome::Pass,
        "the runtime builder and the file's implementor must each keep their own `append`"
    );
}

/// `Appendable.append(value, startIndex, endIndex)` on the runtime's builder, from a file with no
/// implementor and from one whose own implementor shares the call site. A null value appends the
/// range of `"null"`.
#[test]
fn native_appendable_range_appends_reach_the_runtime_string_builder() {
    let alone = r#"class Letters : CharSequence {
    override val length: Int get() = 4
    override fun get(index: Int): Char = 'p' + index
    override fun subSequence(startIndex: Int, endIndex: Int): CharSequence =
        toString().subSequence(startIndex, endIndex)
    override fun toString(): String = "pqrs"
}

fun put(a: Appendable): Appendable =
    a.append("abcd", 1, 3).append(null, 1, 3).append(StringBuilder("xyz"), 0, 2)

fun box(): String {
    val sb = StringBuilder(">")
    if (put(sb) !== sb) return "fail answer"
    if (sb.toString() != ">bculxy") return "fail text: $sb"
    (sb as Appendable).append(sb, 0, 2)
    if (sb.toString() != ">bculxy>b") return "fail self: $sb"
    (sb as Appendable).append(Letters(), 1, 3)
    if (sb.toString() != ">bculxy>bqr") return "fail sequence: $sb"
    (sb as Appendable).append("😀", 0, 1)
    (sb as Appendable).append("😀", 1, 2)
    if (sb.toString() != ">bculxy>bqr😀") return "fail pair: $sb"
    return "OK"
}
"#;
    assert_eq!(
        run_native_portable_box(alone, "appendableRangeRuntimeBuilder"),
        Outcome::Pass,
        "a range `append` through `Appendable` must reach the runtime builder"
    );
    let beside = r#"class Counter : Appendable {
    var count = 0
    override fun append(value: Char): Appendable { count += 1; return this }
    override fun append(value: CharSequence?): Appendable { count += 10; return this }
    override fun append(value: CharSequence?, startIndex: Int, endIndex: Int): Appendable {
        count += 100 * (endIndex - startIndex)
        return this
    }
}

fun put(a: Appendable) {
    a.append('y')
    a.append("zz")
    a.append("abc", 0, 1)
    a.append(null, 2, 4)
}

fun box(): String {
    val sb = StringBuilder()
    put(sb)
    if (sb.toString() != "yzzall") return "fail builder: $sb"
    val counter = Counter()
    put(counter)
    if (counter.count != 311) return "fail counter: ${counter.count}"
    return "OK"
}
"#;
    assert_eq!(
        run_native_portable_box(beside, "appendableRangeRuntimeBuilderBesideImplementor"),
        Outcome::Pass,
        "a range `append` must reach the runtime builder and the file's implementor alike"
    );
}

// PLATFORM-SPECIFIC: the bounds a range `append` checks and the exceptions it raises are
// Kotlin/Native's builder's, which the JVM's `java.lang.StringBuilder` words and types otherwise.
// Pinned kotlinc-native runs the same module graph before the product does; the library appends
// through `Appendable` to the builder the final module hands it.
#[test]
fn native_appendable_range_append_checks_its_bounds_as_kotlin_native_does() {
    let source = r#"// TARGET_BACKEND: NATIVE
// MODULE: library
// FILE: Put.kt
package put

fun put(a: Appendable, value: CharSequence?, start: Int, end: Int) {
    a.append(value, start, end)
}

// MODULE: main(library)
// FILE: Box.kt
import put.put

fun failure(value: CharSequence?, start: Int, end: Int): String {
    val sb = StringBuilder("x")
    try {
        put(sb, value, start, end)
    } catch (e: IndexOutOfBoundsException) {
        return "bounds ${e.message} $sb"
    } catch (e: IllegalArgumentException) {
        return "argument ${e.message} $sb"
    }
    return "none $sb"
}

fun box(): String {
    val past = failure("abc", 1, 4)
    if (past != "bounds startIndex: 1, endIndex: 4, size: 3 x") return past
    val negative = failure("abc", -1, 2)
    if (negative != "bounds startIndex: -1, endIndex: 2, size: 3 x") return negative
    val reversed = failure("abc", 2, 1)
    if (reversed != "argument startIndex: 2 > endIndex: 1 x") return reversed
    val nothing = failure(null, 0, 5)
    if (nothing != "bounds startIndex: 0, endIndex: 5, size: 4 x") return nothing
    return "OK"
}
"#;
    assert_eq!(
        run_native_abi_case(source, "appendableRangeBounds"),
        Outcome::Pass,
        "a range `append` on the runtime builder must check its bounds as Kotlin/Native's does"
    );
}

#[test]
fn native_virtual_field_getter_exports_run_the_override() {
    let source = include_str!("box_regressions/multimodule/virtualFieldGetterExport.kt");
    let stem = "virtualFieldGetterExport";
    super::box_reference_classes::checked_box(source, stem)
        .expect("the JVM oracle must establish the virtual field getter result");
    assert_eq!(
        run_native_abi_case(source, stem),
        Outcome::Pass,
        "an open stored property must run the override"
    );
}

#[test]
fn native_virtual_explicit_getter_exports_run_the_override() {
    let source = include_str!("box_regressions/multimodule/virtualExplicitGetterExport.kt");
    let stem = "virtualExplicitGetterExport";
    super::box_reference_classes::checked_box(source, stem)
        .expect("the JVM oracle must establish the virtual explicit getter result");
    assert_eq!(
        run_native_abi_case(source, stem),
        Outcome::Pass,
        "an open explicit getter must run the override"
    );
}

#[test]
fn native_generic_elvis_preserves_its_non_null_type_parameter() {
    let source = include_str!("box_regressions/multimodule/genericElvisNullProof.kt");
    let stem = "genericElvisNullProof";
    super::box_reference_classes::checked_box(source, stem)
        .expect("pinned kotlinc must run the whole generic Elvis module graph");
    assert_eq!(run_native_abi_case(source, stem), Outcome::Pass);
}

#[test]
fn native_string_comparison_runs_the_whole_portable_program_through_klib() {
    let source = include_str!("box_regressions/stringCompareTo.kt");
    assert_eq!(
        run_native_portable_box(source, "StringComparisonProgram"),
        Outcome::Pass,
        "the Native KLIB driver must run every comparison control"
    );
}

/// Native runs `source`'s main module linked against the KLIB krusty writes for its library
/// module, after the exact Kotlin compiler runs the whole program.
fn expect_native_klib_route(source: &str, stem: &str) {
    // The reference compiler runs the program as the JVM lane prepares it, krusty as this lane does.
    let reference = krusty::conformance::prepare_test_source(source, TestTarget::Jvm);
    super::box_reference_classes::checked_box(&reference, stem)
        .expect("the exact Kotlin compiler must run the whole library-bodies program");
    let source = krusty::conformance::prepare_test_source(source, TestTarget::Native);
    let source = source.as_str();
    let modules = krusty::conformance::split_modules(source).expect("valid module fixture");
    let units = krusty::conformance::module_units(&modules);
    let lane = NativeLane { target: host() };
    assert_eq!(lane.unavailable(), None);
    assert_eq!(
        lane.compile_klib_modules_and_run(&std::env::temp_dir(), stem, &units, source),
        Outcome::Pass
    );
}

#[test]
fn native_links_a_library_that_calls_its_own_inline_functions_from_its_klib() {
    expect_native_klib_route(
        include_str!("box_regressions/multimodule/libraryKeepsItsOwnInlineCalls.kt"),
        "nativeLibraryKeepsItsOwnInlineCalls",
    );
}

#[test]
fn native_classifies_read_object_initializer_target_members_from_its_klib() {
    expect_native_klib_route(
        include_str!("box_regressions/multimodule/dependencyObjectInitTargetMember.kt"),
        "nativeDependencyObjectInitTargetMember",
    );
}

#[test]
fn native_links_a_library_s_generic_classes_from_its_klib() {
    expect_native_klib_route(
        include_str!("box_regressions/multimodule/libraryGenericClasses.kt"),
        "nativeLibraryGenericClasses",
    );
}

#[test]
fn native_links_a_library_s_nested_classes_from_its_klib() {
    expect_native_klib_route(
        include_str!("box_regressions/multimodule/libraryNestedClasses.kt"),
        "nativeLibraryNestedClasses",
    );
}

#[test]
fn native_reads_the_standard_library_s_kotlin_version_through_its_klib() {
    expect_native_klib_route(
        include_str!("box_regressions/multimodule/kotlinVersionCurrentRead.kt"),
        "nativeKotlinVersionCurrentRead",
    );
}

#[test]
fn native_links_a_library_s_annotation_classes_from_its_klib() {
    expect_native_klib_route(
        include_str!("box_regressions/multimodule/libraryAnnotationClasses.kt"),
        "nativeLibraryAnnotationClasses",
    );
}

#[test]
fn native_links_a_library_s_sealed_classes_from_its_klib() {
    expect_native_klib_route(
        include_str!("box_regressions/multimodule/librarySealedClasses.kt"),
        "nativeLibrarySealedClasses",
    );
}

#[test]
fn native_links_a_library_s_enum_classes_from_its_klib() {
    expect_native_klib_route(
        include_str!("box_regressions/multimodule/libraryEnumClasses.kt"),
        "nativeLibraryEnumClasses",
    );
}

#[test]
fn native_links_a_library_s_enum_synthetic_members_from_its_klib() {
    expect_native_klib_route(
        include_str!("box_regressions/multimodule/libraryEnumSyntheticMembers.kt"),
        "nativeLibraryEnumSyntheticMembers",
    );
}

#[test]
fn native_links_a_library_s_computed_properties_from_its_klib() {
    expect_native_klib_route(
        include_str!("box_regressions/multimodule/libraryComputedProperties.kt"),
        "nativeLibraryComputedProperties",
    );
}

#[test]
fn native_links_duplicate_library_declarations_from_their_klibs() {
    expect_native_klib_route(
        include_str!("box_regressions/multimodule/duplicateLibraryDeclarations.kt"),
        "nativeDuplicateLibraryDeclarationsKlib",
    );
}

#[test]
fn native_links_a_library_s_class_bodies_from_its_klib() {
    expect_native_klib_route(
        include_str!("box_regressions/multimodule/libraryClassBodies.kt"),
        "nativeLibraryClassBodies",
    );
}

#[test]
fn native_links_a_library_s_function_typed_property_from_its_klib() {
    expect_native_klib_route(
        include_str!("box_regressions/multimodule/libraryFunctionTypedProperty.kt"),
        "nativeLibraryFunctionTypedProperty",
    );
}

#[test]
fn native_links_a_library_s_top_level_function_bodies_from_its_klib() {
    expect_native_klib_route(
        include_str!("box_regressions/multimodule/libraryTopLevelFunctionBodies.kt"),
        "nativeLibraryTopLevelFunctionBodies",
    );
}

#[test]
fn native_links_a_library_using_its_type_aliases_from_its_klib() {
    expect_native_klib_route(
        include_str!("box_regressions/multimodule/libraryTypeAliases.kt"),
        "nativeLibraryTypeAliases",
    );
}

#[test]
fn native_links_a_library_with_annotated_declarations_from_its_klib() {
    expect_native_klib_route(
        include_str!("box_regressions/multimodule/libraryAnnotatedDeclarations.kt"),
        "nativeLibraryAnnotatedDeclarations",
    );
}

#[test]
fn native_links_a_library_with_constant_member_properties_from_its_klib() {
    expect_native_klib_route(
        include_str!("box_regressions/multimodule/libraryConstantMemberProperties.kt"),
        "nativeLibraryConstantMemberProperties",
    );
}

#[test]
fn native_links_a_library_with_annotation_class_declarations_from_its_klib() {
    expect_native_klib_route(
        include_str!("box_regressions/multimodule/libraryAnnotationClassDeclarations.kt"),
        "nativeLibraryAnnotationClassDeclarations",
    );
}

#[test]
fn native_links_a_library_with_parameter_annotations_from_its_klib() {
    expect_native_klib_route(
        include_str!("box_regressions/multimodule/libraryParameterAnnotations.kt"),
        "nativeLibraryParameterAnnotations",
    );
}

#[test]
fn native_links_a_library_with_annotation_scalar_arguments_from_its_klib() {
    expect_native_klib_route(
        include_str!("box_regressions/multimodule/libraryAnnotationScalarArguments.kt"),
        "nativeLibraryAnnotationScalarArguments",
    );
}

#[test]
fn native_links_a_library_s_top_level_properties_from_its_klib() {
    expect_native_klib_route(
        include_str!("box_regressions/multimodule/libraryTopLevelProperties.kt"),
        "nativeLibraryTopLevelProperties",
    );
}

#[test]
fn native_links_a_library_of_several_files_from_its_klib() {
    expect_native_klib_route(
        include_str!("box_regressions/multimodule/libraryMultipleFiles.kt"),
        "nativeLibraryMultipleFiles",
    );
}

#[test]
fn native_links_a_library_s_default_arguments_from_its_klib() {
    expect_native_klib_route(
        include_str!("box_regressions/multimodule/libraryDefaultArguments.kt"),
        "nativeLibraryDefaultArguments",
    );
}

#[test]
fn native_links_a_library_that_uses_a_class_the_program_redeclares_from_its_klib() {
    expect_native_klib_route(
        include_str!("box_regressions/multimodule/libraryUsesRedeclaredClass.kt"),
        "nativeLibraryUsesRedeclaredClass",
    );
}

#[test]
fn native_links_a_library_s_loops_from_its_klib() {
    expect_native_klib_route(
        include_str!("box_regressions/multimodule/libraryLoopBodies.kt"),
        "nativeLibraryLoopBodies",
    );
}

#[test]
fn native_links_a_library_s_try_and_throw_from_its_klib() {
    expect_native_klib_route(
        include_str!("box_regressions/multimodule/libraryTryBodies.kt"),
        "nativeLibraryTryBodies",
    );
}

#[test]
fn native_links_a_library_s_varargs_and_arrays_from_its_klib() {
    expect_native_klib_route(
        include_str!("box_regressions/multimodule/libraryVarargBodies.kt"),
        "nativeLibraryVarargBodies",
    );
}

#[test]
fn native_links_a_library_s_enum_constant_reads_from_its_klib() {
    expect_native_klib_route(
        include_str!("box_regressions/multimodule/libraryEnumEntryReads.kt"),
        "nativeLibraryEnumEntryReads",
    );
}

#[test]
fn native_links_a_library_s_lambdas_from_its_klib() {
    expect_native_klib_route(
        include_str!("box_regressions/multimodule/libraryLambdaBodies.kt"),
        "nativeLibraryLambdaBodies",
    );
}

#[test]
fn native_links_a_library_s_interfaces_abstract_classes_and_objects_from_its_klib() {
    let source = include_str!("box_regressions/multimodule/libraryClassForms.kt");
    let stem = "nativeLibraryClassForms";
    super::box_reference_classes::checked_box(source, stem)
        .expect("the exact Kotlin compiler must run the whole library class-forms program");
    let modules = krusty::conformance::split_modules(source).expect("valid module fixture");
    let units = krusty::conformance::module_units(&modules);
    let lane = NativeLane { target: host() };
    assert_eq!(lane.unavailable(), None);
    assert_eq!(
        lane.compile_klib_modules_and_run(&std::env::temp_dir(), stem, &units, source),
        Outcome::Pass
    );
}

#[test]
fn native_links_a_library_class_whose_constructor_parameters_are_not_properties_from_its_klib() {
    expect_native_klib_route(
        include_str!("box_regressions/multimodule/libraryClassConstructorParameters.kt"),
        "nativeLibraryClassConstructorParameters",
    );
}

#[test]
fn native_links_a_library_s_generic_library_calls_from_its_klib() {
    expect_native_klib_route(
        include_str!("box_regressions/multimodule/libraryExternalGenericCalls.kt"),
        "nativeLibraryExternalGenericCalls",
    );
}

#[test]
fn native_links_a_library_s_inline_function_bodies_from_its_klib() {
    expect_native_klib_route(
        include_str!("box_regressions/multimodule/libraryInlineFunctionBodies.kt"),
        "nativeLibraryInlineFunctionBodies",
    );
}

#[test]
fn native_links_a_library_s_public_inline_members_from_its_klib() {
    expect_native_klib_route(
        include_str!(
            "box_regressions/multimodule/publicInlineMemberNonLocalReturnAcrossModules.kt"
        ),
        "nativePublicInlineMemberNonLocalReturn",
    );
}

/// kotlinc-native's own program is the lane's oracle for every owned box regression: its answer
/// reaches the lane verbatim, as does its rejection of a program.
#[test]
fn the_kotlinc_native_program_answers_for_an_owned_regression() {
    super::box_klib_bytes::assert_reference_program_answers(TestTarget::Native);
}

/// kotlinc-native links the Compose runtime KLIBs the compose corpus provisions, loads its relocated
/// plugin build, and runs a real composition.
#[test]
fn the_kotlinc_native_program_drives_a_compose_composition() {
    super::box_klib_bytes::assert_reference_composes(TestTarget::Native);
}

/// kotlinc-native runs the shared Compose `else if` chain regression. krusty's own Compose pass does
/// not run on KLIB targets yet (#5528, #5591, #5480 and #5494 carry it), so the program's box lane
/// is JVM until they land.
#[test]
fn the_kotlinc_native_program_runs_the_compose_else_if_chain_regression() {
    super::box_klib_bytes::assert_reference_composes_else_if_chain(TestTarget::Native);
}

// PLATFORM-SPECIFIC: `kotlin.concurrent` field atomics on a property reference are Native-only.
#[test]
fn native_atomic_field_intrinsics_reach_companion_block_and_extension_storage() {
    // The JVM oracle cannot compile `kotlin.concurrent` field atomics; the pinned corpus cases
    // `volatile/intrinsicsOnCompanion{Blocks,Extensions}` are the kotlinc record for this program.
    let source = r#"// LANGUAGE: +CompanionExtensions +CompanionBlocks
// TARGET_BACKEND: NATIVE
// DISABLE_IR_VISIBILITY_CHECKS: ANY

@file:Suppress("INVISIBLE_MEMBER", "INVISIBLE_REFERENCE")

import kotlin.concurrent.*

class Block {
    companion {
        @Volatile var counter: Int = 1
        @Volatile var small: Byte = 1
        @Volatile var name: String = "a"
    }
}

class Extended

companion @Volatile var Extended.counter: Long = 1L

@Volatile var topLevel: Int = 10

fun box(): String {
    if (Block::counter.compareAndSetField(1, 2) != true) return "FAIL block set"
    if (Block::counter.compareAndSetField(1, 3) != false) return "FAIL block set again"
    if (Block::counter.getAndAddField(5) != 2) return "FAIL block add"
    if (Block.counter != 7) return "FAIL block value"
    if (Block::small.getAndAddField(2.toByte()) != 1.toByte()) return "FAIL byte add"
    if (Block.small != 3.toByte()) return "FAIL byte value"
    if (Block::name.getAndSetField("b") != "a") return "FAIL string swap"
    if (Block.name != "b") return "FAIL string value"
    if (::topLevel.compareAndSetField(10, 11) != true) return "FAIL top-level set"
    if (::topLevel.getAndAddField(2) != 11) return "FAIL top-level add"
    if (topLevel != 13) return "FAIL top-level value"
    if (Extended::counter.getAndAddField(4L) != 1L) return "FAIL extension add"
    if (Extended.counter != 5L) return "FAIL extension value"
    return "OK"
}
"#;
    let lane = NativeLane {
        target: Some(host().expect("Native KLIB/runtime is required for this test")),
    };
    let outcome = lane.compile_and_run(
        &std::env::temp_dir(),
        "nativeAtomicCompanionProperties",
        &[(
            "nativeAtomicCompanionProperties.kt".to_string(),
            source.to_string(),
        )],
        source,
    );
    assert_eq!(outcome, Outcome::Pass);
}

#[test]
fn native_links_a_library_function_that_reads_an_object_from_its_klib() {
    expect_native_klib_route(
        include_str!("box_regressions/multimodule/libraryObjectRead.kt"),
        "nativeLibraryObjectRead",
    );
}

#[test]
fn shared_strict_equality_library_bound_runs_with_the_pinned_native_stdlib() {
    let source = include_str!("box_regressions/multimodule/strictEqualsLibraryBound.kt");
    let stem = "strictEqualsLibraryBound";
    super::box_reference_classes::check_box_if_applicable(source, stem)
        .expect("compatible pinned kotlinc must run the complete equality-bound module graph");
    let modules = krusty::conformance::split_modules(source).expect("valid equality-bound fixture");
    let units = krusty::conformance::module_units(&modules);
    let target = host().expect("the equality-bound regression requires a Native target");
    let lane = NativeLane {
        target: Some(target),
    };
    assert_eq!(
        lane.compile_modules_and_run(&std::env::temp_dir(), stem, &units, source),
        Outcome::Pass,
    );
}

#[test]
fn native_links_a_library_s_value_classes_from_its_klib() {
    expect_native_klib_route(
        include_str!("box_regressions/multimodule/libraryValueClasses.kt"),
        "nativeLibraryValueClasses",
    );
}

#[path = "native_dependency_projected_arguments.rs"]
mod dependency_projected_arguments;

/// A library function ends in a `try` all of whose paths leave it.
#[test]
fn native_official_dependency_ends_in_a_try_whose_every_path_leaves_runs() {
    run_native_against_official_producer(
        include_str!("box_regressions/multimodule/DependencyEndsInATryWhoseEveryPathLeaves.kt"),
        "DependencyEndsInATryWhoseEveryPathLeaves",
    );
}

/// A library body calls an override and leaves out arguments an interface member declares.
#[test]
fn native_official_dependency_override_of_an_interface_member_takes_its_defaults() {
    run_native_against_official_producer(
        include_str!("box_regressions/multimodule/DependencyBodyCallsAnOverrideOfAnInterfaceMemberLeavingDefaults.kt"),
        "DependencyBodyCallsAnOverrideOfAnInterfaceMemberLeavingDefaults",
    );
}

/// A library body adapts a function value's `invoke` reference to a `Unit`-returning function type.
#[test]
fn native_official_dependency_adapts_a_function_value_invoke() {
    run_native_against_official_producer(
        include_str!("box_regressions/multimodule/DependencyBodyAdaptsAFunctionValueInvoke.kt"),
        "DependencyBodyAdaptsAFunctionValueInvoke",
    );
}

#[test]
fn native_calls_a_member_a_library_class_inherits_by_interface_delegation() {
    let portable = include_str!("box_regressions/multimodule/libraryInterfaceDelegation.kt");
    let stem = "libraryInterfaceDelegation";
    super::box_reference_classes::checked_box(
        &krusty::conformance::prepare_test_source(portable, TestTarget::Jvm),
        stem,
    )
    .expect("pinned kotlinc must run the exact KLIB module graph");
    assert_eq!(
        run_native_abi_case(
            &krusty::conformance::prepare_test_source(portable, TestTarget::Native),
            stem
        ),
        Outcome::Pass,
        "a library class's delegated member must be callable from the consumer"
    );
}

/// A library body of the `DependencyBodyReadsParameterAfterRequireNotNull` shape runs from its KLIB on Native.
#[test]
fn native_official_dependency_body_reads_parameter_after_require_not_null_runs() {
    run_native_against_official_producer(
        include_str!(
            "box_regressions/multimodule/DependencyBodyReadsParameterAfterRequireNotNull.kt"
        ),
        "DependencyBodyReadsParameterAfterRequireNotNull",
    );
}

/// A library body of the `DependencyBodyConstructsAnnotation` shape runs from its KLIB on Native.
#[test]
fn native_official_dependency_body_constructs_annotation_runs() {
    run_native_against_official_producer(
        include_str!("box_regressions/multimodule/DependencyBodyConstructsAnnotation.kt"),
        "DependencyBodyConstructsAnnotation",
    );
}

/// A library body of the `DependencyBodyReadsAnnotationProperty` shape runs from its KLIB on Native.
#[test]
fn native_official_dependency_body_reads_annotation_property_runs() {
    run_native_against_official_producer(
        include_str!("box_regressions/multimodule/DependencyBodyReadsAnnotationProperty.kt"),
        "DependencyBodyReadsAnnotationProperty",
    );
}

/// A library function passes a reference to a suspend function as a suspend function value.
#[test]
fn native_official_dependency_references_a_suspend_function_runs() {
    run_native_against_official_producer(
        include_str!("box_regressions/multimodule/DependencyReferencesASuspendFunction.kt"),
        "DependencyReferencesASuspendFunction",
    );
}

/// A library body reads a file-private property that is delegated.
#[test]
fn native_official_dependency_reads_a_file_private_delegated_property() {
    run_native_against_official_producer(
        include_str!(
            "box_regressions/multimodule/DependencyBodyReadsAFilePrivateDelegatedProperty.kt"
        ),
        "DependencyBodyReadsAFilePrivateDelegatedProperty",
    );
}

/// A library body references a suspend member another library's class overrides.
#[test]
fn native_official_dependency_references_a_suspend_member_another_library_overrides() {
    run_native_against_official_producer(
        include_str!("box_regressions/multimodule/DependencyBodyReferencesASuspendMemberAnotherLibraryOverrides.kt"),
        "DependencyBodyReferencesASuspendMemberAnotherLibraryOverrides",
    );
}

/// A library class implements a member of a class-private interface that an inline member calls.
#[test]
fn native_official_dependency_overrides_a_member_of_a_private_nested_interface_runs() {
    run_native_against_official_producer(
        include_str!(
            "box_regressions/multimodule/DependencyOverrideOfAPrivateNestedInterfaceMember.kt"
        ),
        "DependencyOverrideOfAPrivateNestedInterfaceMember",
    );
}

#[test]
fn native_library_property_delegated_to_an_atomic_runs() {
    let source = include_str!("box_regressions/multimodule/atomicfuDependencyDelegatedProperty.kt");
    let stem = "atomicfuDependencyDelegatedProperty";
    super::box_reference_classes::checked_box(source, stem)
        .expect("pinned kotlinc must run the exact KLIB module graph");
    let target = host().expect("Native KLIB/runtime is required for this test");
    let lane = NativeLane {
        target: Some(target),
    };
    let modules = krusty::conformance::split_modules(source).expect("valid module test shape");
    let units = krusty::conformance::module_units(&modules);
    assert_eq!(
        lane.compile_modules_and_run(&std::env::temp_dir(), stem, &units, source),
        Outcome::Pass,
        "a property delegated to an atomic must run through the atomic plugin"
    );
}

/// A library calls a default body of an interface private to its enclosing class.
#[test]
fn native_official_dependency_calls_a_default_body_of_a_private_nested_interface_runs() {
    run_native_against_official_producer(
        include_str!("box_regressions/multimodule/DependencyPrivateNestedInterfaceDefaultBody.kt"),
        "DependencyPrivateNestedInterfaceDefaultBody",
    );
}

#[path = "native_dependency_constructor_arguments.rs"]
mod dependency_constructor_arguments;
/// A library member references the constructor of a class private to its enclosing class.
#[test]
fn a_native_library_references_a_private_nested_class_constructor() {
    run_native_against_official_producer(
        include_str!(
            "box_regressions/multimodule/DependencyReferencesAPrivateNestedClassConstructor.kt"
        ),
        "DependencyReferencesAPrivateNestedClassConstructor",
    );
}

/// `Nothing::class` has no instance to read a descriptor from, but Kotlin/Native still answers a
/// class literal of it: equal to itself and distinct from other classes. The program is the
/// portable regression every backend runs, which the JVM oracle checks first.
#[test]
fn native_a_class_literal_of_nothing_is_its_own_class() {
    expect_native_klib_box(
        include_str!("box_regressions/NothingClassLiteral.kt"),
        "nativeNothingClassLiteral",
    );
}

/// A library constructor initializes a property with an object literal whose member reads a
/// library object.
#[test]
fn native_official_dependency_constructor_literal_reads_a_library_object_runs() {
    run_native_against_official_producer(
        include_str!("box_regressions/multimodule/DependencyConstructorLiteralReadsObject.kt"),
        "DependencyConstructorLiteralReadsObject",
    );
}

/// A library body declares a local suspend function that captures a variable and suspends.
#[test]
fn native_official_dependency_declares_a_local_suspend_function() {
    run_native_against_official_producer(
        include_str!("box_regressions/multimodule/DependencyBodyDeclaresALocalSuspendFunction.kt"),
        "DependencyBodyDeclaresALocalSuspendFunction",
    );
}
