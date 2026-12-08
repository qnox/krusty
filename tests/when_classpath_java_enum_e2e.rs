//! Classpath enum constants participate in `when` exhaustiveness.
use super::common;
use std::path::PathBuf;

const JAVA_ENUM: &str = "package p;\npublic enum Color { RED, GREEN }\n";

fn compile_java_enum() -> Option<(PathBuf, Vec<PathBuf>, common::JavacOutput)> {
    let jdk = common::jdk_modules();
    let jars = common::classpath_jars_for("");
    let output =
        common::javac_compile(&[("Color.java".to_string(), JAVA_ENUM.to_string())], &jars)?;
    Some((jdk, jars, output))
}

fn remove_java_output(javadir: &std::path::Path) {
    if let Some(root) = javadir.parent() {
        let _ = std::fs::remove_dir_all(root);
    }
}

#[test]
fn exhaustive_when_over_classpath_java_enum_as_value() {
    let Some((jdk, jars, (javadir, mut classes))) = compile_java_enum() else {
        return;
    };
    let mut cp = jars.clone();
    cp.push(javadir.clone());

    const MAIN: &str = "\
        fun f(c: p.Color): Int = when (c) { p.Color.RED -> 1; p.Color.GREEN -> 2 }\n\
        fun box(): String {\n\
        \x20 val r = f(p.Color.RED) + f(p.Color.GREEN)\n\
        \x20 return if (r == 3) \"OK\" else \"fail: $r\"\n\
        }\n";
    let compiled = common::compile_in_process(MAIN, "MainKt", &cp, Some(jdk.as_path()));
    remove_java_output(&javadir);
    let main_classes =
        compiled.expect("exhaustive `when` over a classpath Java enum should compile");

    classes.extend(main_classes);
    let box_class = common::find_box_class(&classes).expect("box() class");
    let got = common::run_box(&classes, &box_class, &jars).expect("box run");
    assert_eq!(got, "OK");
}

#[test]
fn non_exhaustive_when_over_classpath_java_enum_still_rejected() {
    let Some((jdk, jars, (javadir, _))) = compile_java_enum() else {
        return;
    };
    let mut cp = jars.clone();
    cp.push(javadir.clone());

    const MAIN: &str =
        "fun f(c: p.Color): Int = when (c) { p.Color.RED -> 1 }\nfun box(): String = \"OK\"\n";
    let diags = common::front_end_diagnostics(MAIN, &cp, Some(jdk.as_path()));
    remove_java_output(&javadir);
    assert_eq!(
        diags,
        vec![
            "'when' expression must be exhaustive. Add the 'GREEN' branch or an 'else' branch."
                .to_string()
        ]
    );
}

#[test]
fn exhaustive_when_warns_only_while_a_java_platform_value_may_be_null() {
    use krusty::kotlin_version::{environment_release, KotlinVersion};

    let java = r#"
public class Conditions {
    public static Boolean flag() { return null; }
}
"#;
    let kotlin = r#"
fun unchecked() = when (Conditions.flag()) {
    true -> 1
    false -> 2
}

fun negated() = when (Conditions.flag()) {
    !is Boolean -> 0
    true -> 1
    false -> 2
}

fun explicitNull() = when (Conditions.flag()) {
    true -> 1
    false, null -> 2
}

fun elseCoversNull() = when (Conditions.flag()) {
    true -> 1
    else -> 2
}

fun checked(): Int {
    val flag = Conditions.flag()
    if (flag == null) return 0
    return when (flag) {
        true -> 1
        false -> 2
    }
}
"#;
    let result = common::compiler_diagnostics_with_shared_args(
        &[("Conditions.java", java), ("PlatformWhen.kt", kotlin)],
        &[common::stdlib_jar()],
        &["-Xrender-internal-diagnostic-names".to_owned()],
    );
    let actual = format!("{}{}", result.krusty_stderr, result.krusty_stdout);
    assert_eq!(
        (result.reference_code, result.krusty_code),
        (0, 0),
        "{}\n{actual}",
        result.reference_stderr
    );
    let reference = common::compiler_warnings(&result.reference_stderr);
    let expected_count = 2 * usize::from(environment_release() >= KotlinVersion::V2_5_0);
    assert_eq!(
        reference.len(),
        expected_count,
        "{}",
        result.reference_stderr
    );
    assert_eq!(common::compiler_warnings(&actual), reference);
}
