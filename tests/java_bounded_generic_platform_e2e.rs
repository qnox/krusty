//! A Java value that binds a type parameter with a not-null bound keeps its flexibility: the
//! result of `same(java())` is still `String!`, so kotlinc checks it where a `String` is required.

use super::common;

const SOURCE: &str = "\
fun <T : Any> same(t: T): T = t\n\
fun <T : CharSequence> T.self(): T = this\n\
fun <T> unbounded(t: T): T = t\n\
fun <T : Any> pick(a: T, b: T): T = b\n\
class Box<T : Any>(val t: T) {\n\
    fun get(): T = t\n\
}\n\
\n\
fun argument(): String {\n\
    val v: String = same(System.getProperty(\"java.version\"))\n\
    return v\n\
}\n\
\n\
fun receiver(): String {\n\
    val v: String = System.getProperty(\"java.version\").self()\n\
    return v\n\
}\n\
\n\
fun carried(): String {\n\
    val v = same(System.getProperty(\"java.version\"))\n\
    val w: String = v\n\
    return w\n\
}\n\
\n\
fun nullable(): String {\n\
    val v: String = unbounded(System.getProperty(\"java.version\"))\n\
    return v\n\
}\n\
\n\
fun joined(): String {\n\
    val v = pick(\"a\", System.getProperty(\"java.version\"))\n\
    val w: String = v\n\
    return w\n\
}\n\
\n\
fun member(): String {\n\
    val v: String = Box(System.getProperty(\"java.version\")).get()\n\
    return v\n\
}\n\
\n\
fun constructed(): String {\n\
    val v: String = Box(System.getProperty(\"java.version\")).t\n\
    return v\n\
}\n\
\n\
fun written(m: MutableMap<String, String>) {\n\
    m[same(System.getProperty(\"a\"))] = same(System.getProperty(\"b\"))\n\
    m.put(same(System.getProperty(\"a\")), same(System.getProperty(\"b\")))\n\
}\n\
";

#[test]
fn a_bounded_generic_result_of_a_java_value_is_checked_like_kotlinc() {
    common::assert_class_code_matches_kotlinc(
        "BoundedGenericPlatform",
        SOURCE,
        "BoundedGenericPlatformKt",
    );
}

/// `@NotNull T` is `T & Any`, not a `T : Any` bound: a Java value substituted for `T` does not
/// make the annotated parameter accept `null`, in a call or in an override.
#[test]
fn an_annotated_not_null_type_variable_stays_not_null_under_a_java_argument_like_kotlinc() {
    let sources = [
        (
            "org/jetbrains/annotations/NotNull.java",
            "package org.jetbrains.annotations;\n\
             public @interface NotNull {}\n",
        ),
        (
            "p/Sink.java",
            "package p;\n\
             import org.jetbrains.annotations.NotNull;\n\
             public interface Sink<T> {\n\
                 void put(@NotNull T value);\n\
             }\n",
        ),
        (
            "p/Sinks.java",
            "package p;\n\
             public interface Sinks extends Sink<String> {\n\
                 static Sink<String> make() { return null; }\n\
             }\n",
        ),
    ]
    .map(|(path, source)| (path.to_string(), source.to_string()));
    let Some((java_dir, _)) = common::javac_compile(&sources, &[]) else {
        eprintln!("skipping: JDK unavailable");
        return;
    };
    let source = "\
import p.Sinks\n\
\n\
fun call() { Sinks.make().put(null) }\n\
\n\
interface Loose : Sinks {\n\
    override fun put(value: String?)\n\
}\n";
    let result =
        common::compiler_diagnostics(&[("Main.kt", source)], std::slice::from_ref(&java_dir));
    if let Some(root) = java_dir.parent() {
        let _ = std::fs::remove_dir_all(root);
    }
    let mut krusty = common::compiler_errors(&result.krusty_stderr);
    krusty.extend(common::compiler_errors(&result.krusty_stdout));
    let reference = common::compiler_errors(&result.reference_stderr);
    assert_eq!(reference.len(), 2, "kotlinc's diagnostics changed");
    assert_eq!(krusty, reference);
}
