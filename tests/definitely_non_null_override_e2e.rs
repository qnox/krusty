//! An override's `T & Any` parameter is a different type from `T`. kotlinc reports that a
//! member taking `T` overrides nothing and leaves the `T & Any` member unimplemented, for a
//! class's type parameter and for a function's own. The accepted overrides are the shared
//! `definitelyNonNullOverride.kt` box regression.

use super::common;
use super::diagnostics_parity_support::complete_errors;

const SOURCES: [(&str, &str); 2] = [
    (
        "Bases.kt",
        include_str!("fixtures/definitely_non_null_overrides/Bases.kt"),
    ),
    (
        "Overrides.kt",
        include_str!("fixtures/definitely_non_null_overrides/Overrides.kt"),
    ),
];

#[test]
fn an_override_taking_the_parameter_does_not_implement_its_definitely_non_null_face() {
    let work = common::scratch_dir().expect("allocate override fixture");
    let sources = SOURCES
        .iter()
        .map(|(name, text)| {
            let path = work.join(name);
            std::fs::write(&path, text).expect("write override fixture");
            path.to_str().expect("UTF-8 source path").to_owned()
        })
        .collect::<Vec<_>>();
    let reference = work.join("reference");
    let krusty = work.join("krusty");
    let mut args = vec![
        "-d".to_owned(),
        reference
            .to_str()
            .expect("UTF-8 reference output path")
            .to_owned(),
    ];
    args.extend(sources);
    let (exit, stderr) = common::kotlinc_compile(&args).expect("reference compiler available");
    assert_ne!(exit, 0, "{stderr}");
    args[1] = krusty
        .to_str()
        .expect("UTF-8 krusty output path")
        .to_owned();
    let output = std::process::Command::new(common::krusty_binary())
        .args(&args)
        .output()
        .expect("run krusty CLI");
    let args = args.iter().map(String::as_str).collect::<Vec<_>>();
    common::assert_same_cli_diagnostic_stream(&output, exit, &stderr, &work, &args);
    let _ = std::fs::remove_dir_all(work);
}

/// kotlinc's Java override checker lets `Foo.foo(T)` override the Kotlin extension `B.foo()` it
/// inherits. A Kotlin extension then overrides `Foo.foo` through its receiver, which the Java
/// parameter's flexible `T!` admits as `E & Any` (KT-74049).
#[test]
fn an_extension_overrides_a_java_member_that_overrides_an_extension_through_its_receiver() {
    let result = common::compiler_diagnostics(
        &[
            (
                "Base.kt",
                include_str!("fixtures/definitely_non_null_overrides/java/Base.kt"),
            ),
            (
                "Foo.java",
                include_str!("fixtures/definitely_non_null_overrides/java/Foo.java"),
            ),
            (
                "Implementations.kt",
                include_str!("fixtures/definitely_non_null_overrides/java/Implementations.kt"),
            ),
        ],
        &[common::stdlib_jar()],
    );
    assert_eq!(result.reference_code, 0, "{}", result.reference_stderr);
    assert_eq!(
        result.krusty_code, 0,
        "{}{}",
        result.krusty_stdout, result.krusty_stderr
    );
}

/// The negative control: a Java member that overrides no extension has no receiver slot, so a
/// Kotlin extension overrides nothing and leaves the Java member unimplemented. The Java class is
/// compiled first, so both compilers read it from the classpath.
#[test]
fn an_extension_does_not_override_a_java_member_that_overrides_no_extension() {
    let (library, _) = common::javac_compile(
        &[(
            "Bar.java".to_owned(),
            include_str!("fixtures/definitely_non_null_overrides/java/Bar.java").to_owned(),
        )],
        &[],
    )
    .expect("javac builds the Java fixture");
    let result = common::compiler_diagnostics(
        &[(
            "Unrelated.kt",
            include_str!("fixtures/definitely_non_null_overrides/java/Unrelated.kt"),
        )],
        &[library, common::stdlib_jar()],
    );
    assert_ne!(
        result.reference_code, 0,
        "kotlinc accepted the unrelated override"
    );
    assert_ne!(
        result.krusty_code, 0,
        "krusty accepted the unrelated override"
    );
    let mut observed = complete_errors(&result.krusty_stderr, true);
    observed.extend(complete_errors(&result.krusty_stdout, false));
    let expected = complete_errors(&result.reference_stderr, true);
    assert!(!expected.is_empty(), "{}", result.reference_stderr);
    assert_eq!(observed, expected);
}
