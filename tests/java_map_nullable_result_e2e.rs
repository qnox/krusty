//! A Java method that overrides `Map.get` or `MutableMap.remove` answers `V?`, as the Kotlin
//! declaration does, so `val x: String = treeMap["a"]` is an error. `getOrDefault` answers `V`.

use super::common;

const SOURCE: &str = "\
class Names : java.util.TreeMap<String, String>() {\n\
    fun first() { val x: String = get(\"a\") }\n\
}\n\
fun tree(m: java.util.TreeMap<String, String>) { val x: String = m[\"a\"] }\n\
fun hash(m: java.util.HashMap<String, String>) { val x: String = m.get(\"a\") }\n\
fun linked(m: java.util.LinkedHashMap<String, String>) { val x: String = m[\"a\"] }\n\
fun concurrent(m: java.util.concurrent.ConcurrentHashMap<String, String>) { val x: String = m.get(\"a\") }\n\
fun removed(m: java.util.TreeMap<String, String>) { val x: String = m.remove(\"a\") }\n\
fun used(m: java.util.TreeMap<String, String>) = m[\"a\"].length\n\
fun kept(m: java.util.TreeMap<String, String>) { val x: String = m.getOrDefault(\"a\", \"b\") }\n\
";

#[test]
fn a_java_override_of_a_map_member_answers_the_nullable_value_like_kotlinc() {
    let result = common::compiler_diagnostics(
        &[("Main.kt", SOURCE)],
        &[common::stdlib_jar(), common::jdk_modules()],
    );
    let mismatch = |line, column| common::CompilerError {
        file: "Main.kt".to_string(),
        line,
        column,
        message: "initializer type mismatch: expected 'String', actual 'String?'.".to_string(),
    };
    let unsafe_call = common::CompilerError {
        file: "Main.kt".to_string(),
        line: 9,
        column: 56,
        message: "unsafe call on receiver of nullable type 'String?'. Consider using a safe call \
                  '?.' or non-null asserted call '!!.'."
            .to_string(),
    };
    let expected = [
        mismatch(2, 31),
        mismatch(4, 64),
        mismatch(5, 68),
        mismatch(6, 72),
        mismatch(7, 95),
        mismatch(8, 71),
        unsafe_call,
    ];
    let mut krusty = common::compiler_errors(&result.krusty_stdout);
    krusty.extend(common::compiler_errors(&result.krusty_stderr));
    assert_eq!(result.reference_code, 1, "kotlinc unexpectedly accepted");
    assert_eq!(result.krusty_code, 1, "krusty unexpectedly accepted");
    assert_eq!(common::compiler_errors(&result.reference_stderr), expected);
    assert_eq!(krusty, expected);
}

/// A result annotation on the Java override states its nullability in place of the declaration's.
#[test]
fn a_not_null_annotated_java_override_of_get_answers_the_value_like_kotlinc() {
    let sources = [
        (
            "org/jetbrains/annotations/NotNull.java",
            "package org.jetbrains.annotations;\n\
             public @interface NotNull {}\n",
        ),
        (
            "p/Full.java",
            "package p;\n\
             import org.jetbrains.annotations.NotNull;\n\
             public class Full extends java.util.HashMap<String, String> {\n\
                 @NotNull @Override public String get(Object key) { return \"x\"; }\n\
             }\n",
        ),
    ]
    .map(|(path, source)| (path.to_string(), source.to_string()));
    let Some((java_dir, _)) = common::javac_compile(&sources, &[]) else {
        eprintln!("skipping: JDK unavailable");
        return;
    };
    let result = common::compiler_diagnostics(
        &[(
            "Main.kt",
            "fun f(m: p.Full) { val x: String = m.get(\"a\") }\n",
        )],
        &[
            common::stdlib_jar(),
            common::jdk_modules(),
            java_dir.clone(),
        ],
    );
    if let Some(root) = java_dir.parent() {
        let _ = std::fs::remove_dir_all(root);
    }
    assert_eq!(result.reference_code, 0, "{}", result.reference_stderr);
    assert_eq!(result.krusty_code, 0, "{}", result.krusty_stderr);
}
