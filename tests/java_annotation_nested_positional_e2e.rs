//! A positional argument of a Java annotation written as a constructor call (an annotation nested
//! in another annotation's argument) is accepted by kotlinc 2.4. The same argument on a top-level
//! annotation use is an error.

use super::common;

const NESTED: &str = "import jl.Inner
import jl.Outer

@Outer(inner = Inner(1), many = [Inner(2), Inner(b = \"x\")]) class Nested
";

const TOP_LEVEL: &str = "import jl.Inner

@Inner(3) class TopLevel
";

fn library() -> std::path::PathBuf {
    let java = [
        (
            "Inner.java".to_string(),
            "package jl;\npublic @interface Inner { int a() default 1; String b() default \"\"; }\n"
                .to_string(),
        ),
        (
            "Outer.java".to_string(),
            "package jl;\npublic @interface Outer { Inner inner(); Inner[] many() default {}; }\n"
                .to_string(),
        ),
    ];
    common::javac_compile(&java, &[])
        .map(|(dir, _)| dir)
        .expect("javac must build the Java annotation fixture")
}

fn compile(source: &str) -> common::CompilerDiagnosticResult {
    common::compiler_diagnostics_with_shared_args(
        &[("Use.kt", source)],
        &[library()],
        &["-no-reflect".to_string()],
    )
}

/// Krusty's and kotlinc's complete `file:line:column: message` reports: errors, then warnings.
fn reports(result: &common::CompilerDiagnosticResult) -> [(Vec<String>, Vec<String>); 2] {
    let krusty_output = format!("{}{}", result.krusty_stderr, result.krusty_stdout);
    let render = |diagnostics: Vec<common::CompilerError>| {
        diagnostics
            .iter()
            .map(|diagnostic| {
                format!(
                    "{}:{}:{}: {}",
                    diagnostic.file, diagnostic.line, diagnostic.column, diagnostic.message
                )
            })
            .collect::<Vec<_>>()
    };
    [
        (
            render(common::compiler_errors(&krusty_output)),
            render(common::compiler_errors(&result.reference_stderr)),
        ),
        (
            render(common::compiler_warnings(&krusty_output)),
            render(common::compiler_warnings(&result.reference_stderr)),
        ),
    ]
}

#[test]
fn a_positional_argument_of_a_nested_java_annotation_is_accepted() {
    let result = compile(NESTED);
    assert_eq!(
        (result.krusty_code, result.reference_code),
        (0, 0),
        "krusty: {}{}\nkotlinc: {}",
        result.krusty_stdout,
        result.krusty_stderr,
        result.reference_stderr
    );
    let [(krusty_errors, kotlinc_errors), (krusty_warnings, kotlinc_warnings)] = reports(&result);
    assert_eq!(krusty_errors, kotlinc_errors);
    assert_eq!(krusty_warnings, kotlinc_warnings);
    assert_eq!(kotlinc_errors, Vec::<String>::new());
    assert_eq!(kotlinc_warnings, Vec::<String>::new());
}

#[test]
fn a_positional_argument_of_a_top_level_java_annotation_is_an_error_without_the_feature() {
    let result = compile(TOP_LEVEL);
    common::expect_identical_rejection(&result, "top-level Java annotation");
    let [(krusty_errors, kotlinc_errors), (krusty_warnings, kotlinc_warnings)] = reports(&result);
    assert_eq!(krusty_errors, kotlinc_errors);
    assert_eq!(
        kotlinc_errors,
        ["Use.kt:3:8: only named arguments are available for Java annotations."]
    );
    assert_eq!(krusty_warnings, kotlinc_warnings);
    assert_eq!(kotlinc_warnings, Vec::<String>::new());
}

/// A release that does not know `EnforceMissingNamedArgumentsOnJavaAnnotation` leaves the nested
/// argument alone even when the feature is enabled by name.
#[test]
fn enabling_the_unknown_feature_leaves_a_nested_positional_argument_alone() {
    let result = common::compiler_diagnostics_with_shared_args(
        &[("Use.kt", NESTED)],
        &[library()],
        &[
            "-no-reflect".to_string(),
            "-XXLanguage:+EnforceMissingNamedArgumentsOnJavaAnnotation".to_string(),
        ],
    );
    let [(krusty_errors, kotlinc_errors), (krusty_warnings, kotlinc_warnings)] = reports(&result);
    assert_eq!(krusty_errors, kotlinc_errors);
    assert_eq!(krusty_warnings, kotlinc_warnings);
}

/// The release that introduced the diagnostic. The command line does not list it yet, so krusty
/// compiles in process under that release's features while kotlinc is run for it.
const RELEASE: krusty::kotlin_version::KotlinVersion =
    krusty::kotlin_version::KotlinVersion::V2_5_0;

/// Compile `NESTED` with kotlinc `arguments` and with krusty under `RELEASE`'s language 2.5 plus
/// `features`; both must report the same errors and warnings at the same positions in the same
/// order, and krusty must report `expected_errors` errors and `expected_warnings` warnings.
fn assert_nested_like_kotlinc_rc(
    arguments: &[&str],
    features: &[krusty::features::FeatureSetting],
    expected_errors: usize,
    expected_warnings: usize,
) {
    let work = common::scratch_dir().expect("allocate a scratch directory");
    let library = library();
    let consumer = work.join("Use.kt");
    std::fs::write(&consumer, NESTED).expect("write the consumer");
    let mut command_line = vec![
        consumer.to_string_lossy().into_owned(),
        "-cp".to_string(),
        library.to_string_lossy().into_owned(),
        "-d".to_string(),
        work.join("kotlinc").to_string_lossy().into_owned(),
        "-no-reflect".to_string(),
    ];
    command_line.extend(arguments.iter().map(|argument| argument.to_string()));
    let (_, kotlinc_stderr) =
        common::kotlinc_server::kotlinc_compile_for_release(&RELEASE.to_string(), &command_line)
            .expect("the reference kotlinc of the release is available");

    let settings = krusty::language_settings::LanguageSettings::for_release(
        RELEASE,
        krusty::language_version::LanguageVersion::V2_5,
        None,
        features,
    )
    .expect("language settings of the release");
    let classpath_entries = vec![library, common::stdlib_jar()];
    let jdk = common::jdk_modules();
    let cp = common::cached_classpath(&classpath_entries, Some(jdk.as_path()));
    let platform = Box::new(
        krusty::jvm::jvm_libraries::JvmLibraries::new(cp).expect("JVM provider initialization"),
    );
    let inputs = [krusty::source::SourceInput::kotlin(NESTED).with_file_stem("Use")];
    let mut diags = krusty::diag::DiagSink::new();
    let analysis = krusty::frontend::analyze_source_set_in_and_prepare(
        &inputs,
        common::with_native_plugins(krusty::compilation_target::CompilationTarget::Jvm, platform),
        &krusty::features::Session::from(settings.features.clone()),
        |_, _| {},
        &mut diags,
    );
    let _ = krusty::compiler::check_frontend_only(analysis, &mut diags);
    let rendered: String = diags
        .diags
        .iter()
        .map(|diagnostic| {
            let (line, column) = krusty::diag::line_col(NESTED, diagnostic.span.lo);
            let severity = match diagnostic.severity {
                krusty::diag::Severity::Error => "error",
                krusty::diag::Severity::Warning => "warning",
            };
            format!(
                "Use.kt:{line}:{column}: {severity}: {}\n",
                diagnostic.message(krusty::diag::DiagnosticNames::Hidden)
            )
        })
        .collect();
    let reported = |stderr: &str| {
        (
            common::compiler_errors(stderr),
            common::compiler_warnings(stderr),
        )
    };
    let (errors, warnings) = reported(&rendered);
    assert_eq!(
        (&errors, &warnings),
        (&reported(&kotlinc_stderr).0, &reported(&kotlinc_stderr).1),
        "krusty: {rendered}\nkotlinc: {kotlinc_stderr}"
    );
    assert_eq!(
        (errors.len(), warnings.len()),
        (expected_errors, expected_warnings),
        "krusty: {rendered}\nkotlinc: {kotlinc_stderr}"
    );
    let _ = std::fs::remove_dir_all(work);
}

#[test]
fn a_nested_positional_argument_warns_under_kotlinc_2_5() {
    assert_nested_like_kotlinc_rc(&[], &[], 0, 2);
}

#[test]
fn progressive_makes_a_nested_positional_argument_an_error_under_kotlinc_2_5() {
    let table =
        krusty::features::FeatureTable::for_version(RELEASE).expect("the release's features");
    let progressive: Vec<_> = table
        .progressive()
        .map(|feature| krusty::features::FeatureSetting {
            feature: feature.name.clone(),
            enabled: true,
        })
        .collect();
    assert_nested_like_kotlinc_rc(&["-progressive"], &progressive, 2, 0);
}
