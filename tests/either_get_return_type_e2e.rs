//! `Either<String, Integer>.get()` is a Java method returning `Object`. A bean getter of that
//! type stays that type when same-named setters also take `String` and `Integer`.

use super::common;

const PROGRAM: &str = include_str!("box_regressions/eitherGetReturnsObject.kt");

fn classpath(java: &[(&str, &str)]) -> Vec<std::path::PathBuf> {
    let sources = java
        .iter()
        .map(|(name, source)| ((*name).to_string(), (*source).to_string()))
        .collect::<Vec<_>>();
    let (classes, _) = common::javac_compile(&sources, &[]).expect("javac must compile Either");
    vec![classes, common::stdlib_jar()]
}

fn errors(result: &common::CompilerDiagnosticResult) -> Vec<common::CompilerError> {
    let stdout = common::compiler_errors(&result.krusty_stdout);
    assert_eq!(stdout, [], "krusty emitted errors on stdout");
    common::compiler_errors(&result.krusty_stderr)
}

#[test]
fn either_get_returns_object_like_kotlinc() {
    let (kotlin, java) = krusty::conformance::split_files(PROGRAM).expect("box file splits");
    let java = java
        .iter()
        .map(|(name, source)| (name.as_str(), source.as_str()))
        .collect::<Vec<_>>();
    let classpath = classpath(&java);
    let kotlin_files = kotlin
        .iter()
        .map(|(name, source)| (format!("{name}.kt"), source.as_str()))
        .collect::<Vec<_>>();
    let kotlin_refs = kotlin_files
        .iter()
        .map(|(name, source)| (name.as_str(), *source))
        .collect::<Vec<_>>();
    let result = common::compiler_diagnostics(&kotlin_refs, &classpath);
    let reference = common::compiler_errors(&result.reference_stderr);
    assert_eq!(
        result.reference_code, 0,
        "kotlinc rejected Either.get: {}",
        result.reference_stderr
    );
    assert_eq!(
        (reference.len(), &reference),
        (0, &Vec::new()),
        "kotlinc diagnostics"
    );
    let krusty = errors(&result);
    assert_eq!(
        (result.krusty_code, krusty.len(), &krusty),
        (0, reference.len(), &reference),
        "krusty diagnostics differ from kotlinc\nstdout: {}\nstderr: {}",
        result.krusty_stdout,
        result.krusty_stderr
    );

    let source = kotlin
        .iter()
        .map(|(_, source)| source.as_str())
        .collect::<Vec<_>>()
        .join("\n");
    let jdk = common::jdk_modules();
    let compiled = common::compile_in_process(&source, "box", &classpath, Some(jdk.as_path()))
        .unwrap_or_else(|| {
            panic!(
                "the accepted call must lower: {:?}",
                common::front_end_diagnostics(&source, &classpath, Some(jdk.as_path()))
            )
        });
    let box_class = common::find_box_class(&compiled).expect("box class");
    assert_eq!(
        common::run_box(&compiled, &box_class, &classpath).expect("box runner"),
        "OK"
    );
}
