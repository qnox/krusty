//! A qualifier on a Java vararg parameter's array (`Object @Nullable ... values`) does not make the
//! Kotlin `vararg` nullable: kotlinc still accepts element arguments, no argument, and a spread. A
//! qualifier on the elements (`@Nullable Object ... values`) is a distinct, unaffected fact.

use std::path::PathBuf;

use super::common;

const CHECKER_NULLABLE: &str = "package org.checkerframework.checker.nullness.qual;\n\
    import java.lang.annotation.*;\n\
    @Target({ElementType.TYPE_USE, ElementType.TYPE_PARAMETER})\n\
    @Retention(RetentionPolicy.RUNTIME)\n\
    public @interface Nullable {}\n";

const VARARGS: &str = "import org.checkerframework.checker.nullness.qual.Nullable;\n\
    public class Varargs {\n\
    \x20   public static int array(Object @Nullable ... values) { return values == null ? -1 : values.length; }\n\
    \x20   public static int both(@Nullable Object @Nullable ... values) { return values == null ? -1 : values.length; }\n\
    \x20   public static int elements(@Nullable Object ... values) { return values.length; }\n\
    }\n";

const USE: &str = "fun box(): String {\n\
    if (Varargs.array(1.0, 2.0) != 2) return \"array elements\"\n\
    if (Varargs.array() != 0) return \"array empty\"\n\
    if (Varargs.array(*arrayOf<Any?>(1, 2, 3)) != 3) return \"array spread\"\n\
    if (Varargs.both(1.0, null) != 2) return \"both elements\"\n\
    if (Varargs.both() != 0) return \"both empty\"\n\
    if (Varargs.elements(\"a\", null, \"b\") != 3) return \"elements\"\n\
    return \"OK\"\n\
}\n";

fn classpath() -> Vec<PathBuf> {
    let sources = [
        ("Nullable.java".to_string(), CHECKER_NULLABLE.to_string()),
        ("Varargs.java".to_string(), VARARGS.to_string()),
    ];
    let (library, _) =
        common::javac_compile(&sources, &[]).expect("javac must compile the vararg fixture");
    vec![library, common::stdlib_jar()]
}

#[test]
fn a_nullable_java_vararg_array_still_takes_element_arguments_like_kotlinc() {
    let classpath = classpath();
    let classes = common::classes_against_kotlinc_module_cp(&[("Use.kt", USE)], &classpath[..1]);
    assert_eq!(classes.differences(), Vec::<String>::new());

    let jdk = common::jdk_modules();
    let compiled = common::compile_in_process(USE, "Use", &classpath, Some(jdk.as_path()))
        .unwrap_or_else(|| {
            panic!(
                "the accepted fixture must lower and emit: {:?}",
                common::front_end_diagnostics(USE, &classpath, Some(jdk.as_path()))
            )
        });
    assert_eq!(
        common::run_box(&compiled, "UseKt", &classpath).expect("box runner"),
        "OK"
    );
}

/// `String @NotNull ...` is a non-null flexible array. An expanded element call is accepted.
/// Both compilers' diagnostic lists are empty: no errors and no warnings.
#[test]
fn a_not_null_java_vararg_accepts_an_expanded_element_with_no_diagnostics() {
    const PROGRAM: &str = include_str!("box_regressions/javaNotNullVarargExpandedCall.kt");
    let files = box_program_files(PROGRAM);
    let java = files
        .iter()
        .filter(|(name, _)| name.ends_with(".java"))
        .cloned()
        .collect::<Vec<_>>();
    let kotlin = files
        .iter()
        .find(|(name, _)| name.ends_with(".kt"))
        .expect("the box program has one Kotlin file");
    let (library, _) =
        common::javac_compile(&java, &[]).expect("javac must compile the annotated vararg fixture");
    let jdk = common::jdk_modules();
    let classpath = [library.clone(), common::stdlib_jar()];
    let krusty = common::front_end_diagnostics(&kotlin.1, &classpath, Some(jdk.as_path()));
    assert_eq!(krusty.len(), 0, "krusty diagnostic count: {krusty:?}");
    assert_eq!(krusty, Vec::<String>::new());

    let work = common::scratch_dir().expect("scratch dir");
    let source = work.join(&kotlin.0);
    std::fs::write(&source, &kotlin.1).expect("write the Kotlin file");
    let classpath_for_kotlinc = std::env::join_paths(
        classpath
            .iter()
            .chain(std::iter::once(&jdk))
            .map(std::path::PathBuf::as_path),
    )
    .expect("kotlinc classpath");
    let args = vec![
        "-cp".to_string(),
        classpath_for_kotlinc.to_string_lossy().into_owned(),
        "-d".to_string(),
        work.join("out").to_string_lossy().into_owned(),
        source.to_string_lossy().into_owned(),
    ];
    let (code, stderr) = crate::common_core::kotlinc_server::kotlinc_compile_unrecorded(&args)
        .expect("kotlinc 2.4.21");
    let _ = std::fs::remove_dir_all(work);
    let reference = diagnostic_list(&stderr);
    assert_eq!(
        (code, reference.as_slice()),
        (0, &[] as &[common::CompilerError]),
        "kotlinc diagnostic list:\n{stderr}"
    );
    assert_eq!(reference.len(), 0);

    let compiled = common::compile_in_process(&kotlin.1, "box", &classpath, Some(jdk.as_path()))
        .unwrap_or_else(|| panic!("the accepted call must emit: {krusty:?}"));
    assert_eq!(
        common::run_box(&compiled, "BoxKt", &classpath).expect("box runner"),
        "OK"
    );
}

fn diagnostic_list(output: &str) -> Vec<common::CompilerError> {
    let mut diagnostics = common::compiler_errors(output);
    diagnostics.extend(common::compiler_warnings(output));
    diagnostics
}

fn box_program_files(source: &str) -> Vec<(String, String)> {
    let mut files = Vec::new();
    let mut name = None;
    let mut body = String::new();
    for line in source.lines() {
        if let Some(file) = line.strip_prefix("// FILE: ") {
            if let Some(name) = name.take() {
                files.push((name, std::mem::take(&mut body)));
            }
            name = Some(file.trim().to_string());
        } else if name.is_some() {
            body.push_str(line);
            body.push('\n');
        }
    }
    if let Some(name) = name {
        files.push((name, body));
    }
    files
}
