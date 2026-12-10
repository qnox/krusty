//! A positional argument of a Java annotation written as a constructor call (an annotation nested
//! in another annotation's argument) is accepted silently by kotlinc 2.4. Kotlin 2.5 warns, or
//! rejects it in progressive mode. A positional argument on a top-level annotation use is an error.

use super::common;
use krusty::kotlin_version::KotlinVersion;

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
fn a_nested_positional_argument_is_accepted_silently_under_kotlinc_2_4() {
    assert_nested_like_kotlinc(KotlinVersion::V2_4_21, &[], &[], 0, 0);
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
    let release = KotlinVersion::V2_4_21.to_string();
    let stdlib = common::kotlinc_server::kotlinc_lib_for_release(&release)
        .expect("the reference release's libraries are available")
        .join("kotlin-stdlib.jar");
    let work = common::scratch_dir().expect("allocate a scratch directory");
    let consumer = work.join("Use.kt");
    std::fs::write(&consumer, NESTED).expect("write the consumer");
    let classpath = std::env::join_paths([library(), stdlib]).expect("join the fixture classpath");
    let args = [
        consumer.to_string_lossy().into_owned(),
        "-cp".to_owned(),
        classpath.to_string_lossy().into_owned(),
        "-no-reflect".to_owned(),
        "-no-stdlib".to_owned(),
        "-XXLanguage:+EnforceMissingNamedArgumentsOnJavaAnnotation".to_owned(),
    ];
    let mut reference_args = args.to_vec();
    reference_args.extend([
        "-d".to_owned(),
        work.join("kotlinc").to_string_lossy().into_owned(),
    ]);
    let (reference_code, reference_stderr) =
        common::kotlinc_server::kotlinc_compile_for_release(&release, &reference_args)
            .expect("Kotlin 2.4 reference compiler");
    let output_directory = work.join("krusty");
    let krusty = std::process::Command::new(common::krusty_binary())
        .env(krusty::kotlin_version::REFERENCE_VERSION_VARIABLE, &release)
        .args(&args)
        .arg("-d")
        .arg(&output_directory)
        .output()
        .expect("run the Krusty CLI with the unknown feature");
    let krusty_stderr = String::from_utf8_lossy(&krusty.stderr);
    assert_eq!(reference_code, 0, "{reference_stderr}");
    assert!(krusty.status.success(), "{krusty_stderr}");
    assert_eq!(
        reference_stderr.trim(),
        "warning: unknown language feature 'EnforceMissingNamedArgumentsOnJavaAnnotation' in passed internal argument '-XXLanguage:+EnforceMissingNamedArgumentsOnJavaAnnotation'"
    );
    assert_eq!(krusty_stderr.trim(), reference_stderr.trim());
    assert!(output_directory.join("Nested.class").is_file());
    let _ = std::fs::remove_dir_all(work);
}

/// Compile `NESTED` against the same release and standard library in both compilers. Compare all
/// located errors and warnings, in order, and check their counts for this release and mode.
fn assert_nested_like_kotlinc(
    release: KotlinVersion,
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
    let release_name = release.to_string();
    let (kotlinc_status, kotlinc_stderr) =
        common::kotlinc_server::kotlinc_compile_for_release(&release_name, &command_line)
            .expect("the reference kotlinc of the release is available");
    assert_eq!(kotlinc_status, i32::from(expected_errors > 0));

    let settings = krusty::language_settings::LanguageSettings::for_release(
        release,
        krusty::language_version::LanguageVersion::default_for(release),
        None,
        features,
    )
    .expect("language settings of the release");
    let stdlib = common::kotlinc_server::kotlinc_lib_for_release(&release_name)
        .expect("the reference release's libraries are available")
        .join("kotlin-stdlib.jar");
    let classpath_entries = vec![library, stdlib];
    let jdk = common::jdk_modules();
    let inputs = [krusty::source::SourceInput::kotlin(NESTED).with_file_stem("Use")];
    let mut diags = krusty::diag::DiagSink::new();
    let output = common::on_compiler_thread(|| {
        let cp = common::cached_classpath(&classpath_entries, Some(jdk.as_path()));
        let platform = Box::new(
            krusty::jvm::jvm_libraries::JvmLibraries::new(cp.clone())
                .expect("JVM provider initialization")
                .with_api_version(settings.api_version),
        );
        let analysis = krusty::frontend::analyze_source_set_in_and_prepare(
            &inputs,
            common::with_native_plugins(
                krusty::compilation_target::CompilationTarget::Jvm,
                platform,
            ),
            &krusty::features::Session::from(settings.features.clone()),
            |_, _| {},
            &mut diags,
        );
        let backend = krusty_jvm::JvmBackend::new(cp)
            .with_annotations_in_metadata(settings.features.has("AnnotationsInMetadata"))
            .with_pre_release_metadata(settings.features.is_pre_release())
            .with_metadata_version(Some(settings.language_version.metadata_version()));
        krusty::compiler::emit_analyzed(analysis, &["Use".to_owned()], &backend, &mut diags)
    });
    assert_eq!(diags.has_errors(), expected_errors > 0);
    if expected_errors == 0 {
        assert!(output
            .iter()
            .any(|(path, _)| path.ends_with("Nested.class")));
    }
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
    assert_nested_like_kotlinc(KotlinVersion::V2_5_0, &[], &[], 0, 2);
}

#[test]
fn progressive_makes_a_nested_positional_argument_an_error_under_kotlinc_2_5() {
    let release = KotlinVersion::V2_5_0;
    let table =
        krusty::features::FeatureTable::for_version(release).expect("the release's features");
    let progressive: Vec<_> = table
        .progressive()
        .map(|feature| krusty::features::FeatureSetting {
            feature: feature.name.clone(),
            enabled: true,
        })
        .collect();
    assert_nested_like_kotlinc(release, &["-progressive"], &progressive, 2, 0);
}
