//! PLATFORM-SPECIFIC: the Native consumer imports kotlinc-native's own KLIB of the library. A
//! producer that inlines before it serializes, as Kotlin 2.4.20 and later do, leaves each caller
//! holding the inline functions' inlined bodies; one that does not, as a Kotlin 2.2 producer made
//! kotlinx-coroutines' published KLIBs, serializes the calls, so the consumer expands them, and the
//! lambda's `return` from the outer inline function, itself.
//! The portable program is
//! `tests/box_regressions/multimodule/libraryInlineFunctionReturnsFromLambda.kt`.

use crate::common;
use krusty::diag::DiagSink;
use krusty::klib_libraries::{KlibLibraries, KlibLibraryInput, KlibStdlibSemantics};

const PROGRAM: &str =
    include_str!("box_regressions/multimodule/libraryInlineFunctionReturnsFromLambda.kt");
const NESTED_PROGRAM: &str =
    include_str!("box_regressions/multimodule/libraryInlineFunctionsNestedDeeply.kt");
const ENCLOSING_LAMBDA_PROGRAM: &str = include_str!(
    "box_regressions/multimodule/libraryInlineLambdaReturnsFromEnclosingInlineLambda.kt"
);
const IDENTITY_NULL_PROOF_PROGRAM: &str =
    include_str!("box_regressions/multimodule/libraryIdentityNullTestProvesNonNull.kt");
const OPEN_CLASS_DEFAULTS_PROGRAM: &str =
    include_str!("box_regressions/multimodule/libraryInlineMemberOfOpenClassLeavingDefaults.kt");
const WHEN_OVER_VALUE_CLASS_PROGRAM: &str =
    include_str!("box_regressions/multimodule/libraryInlineWhenOverValueClassLambdaResults.kt");
const SHARED_STDLIB_CALL_PROGRAM: &str =
    include_str!("box_regressions/multimodule/libraryAndProgramCallTheSameStdlibInlineFunction.kt");
const SUSPENDING_VALUE_CLASS_PROGRAM: &str =
    include_str!("box_regressions/multimodule/libraryInlineValueClassResultAcrossSuspension.kt");
const FORWARDING_PROGRAM: &str =
    include_str!("box_regressions/multimodule/libraryInlineMemberOfOpenClassForwardingLambdas.kt");

/// `text` without its `// FILE:` line and the lines `skipped` names.
fn without_lines(text: &str, skipped: &[&str]) -> String {
    text.lines()
        .filter(|line| !line.starts_with("// FILE:") && !skipped.contains(line))
        .map(|line| format!("{line}\n"))
        .collect()
}

#[test]
fn a_library_inline_return_from_a_lambda_runs_from_an_inlined_klib() {
    library_inline_returns_run(PROGRAM, &[]);
}

#[test]
fn a_library_inline_return_from_a_lambda_runs_from_serialized_inline_calls() {
    library_inline_returns_run(PROGRAM, &["-Xklib-ir-inliner=disabled"]);
}

#[test]
fn deeply_nested_library_inline_calls_expand_from_serialized_inline_calls() {
    library_inline_returns_run(NESTED_PROGRAM, &["-Xklib-ir-inliner=disabled"]);
}

#[test]
fn a_return_from_a_lambda_nested_in_inline_calls_leaves_its_enclosing_lambda_in_serialized_inline_calls(
) {
    library_inline_returns_run(ENCLOSING_LAMBDA_PROGRAM, &["-Xklib-ir-inliner=disabled"]);
}

#[test]
fn an_identity_null_test_proves_a_type_parameter_value_non_null_in_serialized_inline_calls() {
    library_inline_returns_run(IDENTITY_NULL_PROOF_PROGRAM, &["-Xklib-ir-inliner=disabled"]);
}

#[test]
fn an_inline_member_of_an_open_class_leaving_defaults_expands_from_serialized_inline_calls() {
    library_inline_returns_run(OPEN_CLASS_DEFAULTS_PROGRAM, &["-Xklib-ir-inliner=disabled"]);
}

#[test]
fn an_inline_member_forwarding_lambdas_to_an_open_class_member_expands_from_serialized_inline_calls(
) {
    library_inline_returns_run(FORWARDING_PROGRAM, &["-Xklib-ir-inliner=disabled"]);
}

#[test]
fn a_when_typed_by_a_type_parameter_over_value_class_arms_expands_from_serialized_inline_calls() {
    library_inline_returns_run(
        WHEN_OVER_VALUE_CLASS_PROGRAM,
        &["-Xklib-ir-inliner=disabled"],
    );
}

#[test]
fn a_program_expands_a_stdlib_inline_call_a_library_body_also_makes() {
    library_inline_returns_run(SHARED_STDLIB_CALL_PROGRAM, &["-Xklib-ir-inliner=disabled"]);
}

#[test]
fn a_value_class_result_local_survives_the_state_machine_of_a_library_suspend_function() {
    library_inline_returns_run(
        SUSPENDING_VALUE_CLASS_PROGRAM,
        &["-Xklib-ir-inliner=disabled"],
    );
}

/// Produce the program's library with `producer_arguments`, then compile and run its consumer
/// against the library's serialized bodies on Native.
fn library_inline_returns_run(program: &str, producer_arguments: &[&str]) {
    let Some(root) = std::env::var_os("KRUSTY_KOTLIN_NATIVE").map(std::path::PathBuf::from) else {
        assert!(
            std::env::var_os("KRUSTY_REQUIRE_KLIB").is_none(),
            "Native distribution required"
        );
        return;
    };
    // The shared program is two modules: the producer library and the consumer that supplies
    // `box`. Its single-file form is the JVM oracle.
    let (library_module, consumer_module) = program
        .split_once("// MODULE: main(lib)\n")
        .expect("the shared program declares a consumer module");
    let (_, producer) = library_module
        .split_once("// MODULE: lib\n")
        .expect("the shared program declares a library module");
    let native = |text: String| {
        krusty::conformance::prepare_test_source(&text, krusty::conformance::TestTarget::Native)
    };
    let producer = without_lines(producer, &[]);
    let consumer = without_lines(consumer_module, &["import fixture.*"]);
    common::expect_box_ok_with_stdlib(
        &format!("{producer}\n{consumer}"),
        "LibraryInlineReturnsOracle",
    );
    let (producer, consumer) = (native(producer), native(consumer));
    let work = common::scratch_dir().expect("allocate library inline return directory");
    let source = work.join("Library.kt");
    std::fs::write(&source, &producer).unwrap();
    let library = work.join("inlineReturns");
    common::kotlinc_native_library(&[&source], producer_arguments, &library);
    let libraries = KlibLibraries::open(&[
        KlibLibraryInput::platform_stdlib(
            root.join("klib/common/stdlib"),
            KlibStdlibSemantics::Native,
        ),
        KlibLibraryInput::dependency(library),
    ])
    .expect("read the serialized library");
    let consumer = format!("package fixture\n{consumer}");
    let inputs = [krusty::source::SourceInput::kotlin(&consumer).with_file_stem("Consumer")];
    let mut diags = DiagSink::new();
    let analysis = krusty::frontend::analyze_source_set_streaming(
        &inputs,
        krusty::frontend::PlatformProvider::new(
            krusty::compilation_target::CompilationTarget::Native,
            Box::new(libraries.for_compilation()),
        ),
        &krusty::features::Session::new(
            krusty::features::LangFeatures::from_environment(),
            "consumer",
        ),
        &mut diags,
    );
    let target = krusty_native::NativeTarget::host().expect("host Native target");
    let backend = krusty_native::CraneliftBackend::new(target)
        .with_entry(krusty_native::Entry::Box)
        .verified();
    let artifacts =
        krusty::compiler::emit_analyzed(analysis, &["Consumer".to_owned()], &backend, &mut diags);
    assert_eq!(
        diags
            .diags
            .iter()
            .map(|diag| diag.msg.as_str())
            .collect::<Vec<_>>(),
        Vec::<&str>::new()
    );
    let objects = artifacts
        .into_iter()
        .filter_map(|(name, bytes)| name.ends_with(".o").then_some(bytes))
        .collect::<Vec<_>>();
    assert!(!objects.is_empty());
    let image = krusty_native::link_program(
        &objects.iter().map(Vec::as_slice).collect::<Vec<_>>(),
        target,
    )
    .unwrap();
    let output = common::native_backend::run_native_image(&image, "LibraryInlineReturns", &[], &[])
        .unwrap_or_else(|failure| panic!("Native consumer: {}", failure.as_failure()));
    assert!(
        output.status.success(),
        "Native consumer: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        String::from_utf8(output.stdout).unwrap(),
        format!("{}OK", krusty::backend::BOX_RESULT_FRAME)
    );
    assert_eq!(output.stderr, Vec::<u8>::new());
    std::fs::remove_dir_all(work).unwrap();
}
