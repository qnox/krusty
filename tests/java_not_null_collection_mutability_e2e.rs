//! A Java collection annotated `@NotNull` is `(Mutable)List<T!>`, not `MutableList<T!>`: the
//! annotation fixes nullability alone, so a read-only `List` still reaches a Java parameter, a Kotlin
//! override may narrow it to either face, and a result is usable as both. A declaration inferred from
//! one publishes the same flexible type kotlinc writes into its metadata and generic signature,
//! raw (`@NotNull List`) or parameterized.

use std::path::PathBuf;

use super::common;

const NOT_NULL: &str = "package org.jetbrains.annotations;\n\
    import java.lang.annotation.*;\n\
    @Retention(RetentionPolicy.CLASS)\n\
    @Target({ElementType.METHOD, ElementType.FIELD, ElementType.PARAMETER, \
    ElementType.LOCAL_VARIABLE})\n\
    public @interface NotNull { String value() default \"\"; }\n";

const API: &str = "package jn;\n\
    import java.util.*;\n\
    import org.jetbrains.annotations.NotNull;\n\
    public class Api {\n\
        public static int take(@NotNull List<String> xs) { return xs.size(); }\n\
        public static @NotNull List<String> give() { return new ArrayList<>(Arrays.asList(\"a\")); }\n\
        public @NotNull Map<String, Object> getAttributes() { return Collections.emptyMap(); }\n\
        public static int entries(@NotNull Map<String, Object> values) { return values.size(); }\n\
        public static int keys(@NotNull Set<String> keys) { return keys.size(); }\n\
        public static <T> @NotNull List<T> same(@NotNull List<T> xs) { return xs; }\n\
        public static int count(@NotNull Iterable<String> xs) { int n = 0; for (String x : xs) n++; return n; }\n\
        @SuppressWarnings(\"rawtypes\") public static @NotNull List raw() { return new ArrayList(); }\n\
    }\n";

const BASE: &str = "package jn;\n\
    import java.util.List;\n\
    import org.jetbrains.annotations.NotNull;\n\
    public abstract class Base {\n\
        public abstract @NotNull List<String> items();\n\
        public abstract int accept(@NotNull List<String> xs);\n\
    }\n";

const HANDLER: &str = "package jn;\n\
    import java.util.List;\n\
    import org.jetbrains.annotations.NotNull;\n\
    public interface Handler { int handle(@NotNull List<String> xs); }\n";

fn classpath() -> Vec<PathBuf> {
    let sources = [
        ("NotNull.java".to_string(), NOT_NULL.to_string()),
        ("Api.java".to_string(), API.to_string()),
        ("Base.java".to_string(), BASE.to_string()),
        ("Handler.java".to_string(), HANDLER.to_string()),
    ];
    let (library, _) =
        common::javac_compile(&sources, &[]).expect("javac must compile the collection fixture");
    vec![library, common::stdlib_jar()]
}

const USE: &str = "import jn.*\n\
class ReadOnly(private val ro: List<String>) : Base() {\n\
    override fun items(): List<String> = ro\n\
    override fun accept(xs: List<String>): Int = xs.size\n\
}\n\
class Mutable(private val m: MutableList<String>) : Base() {\n\
    override fun items(): MutableList<String> = m\n\
    override fun accept(xs: MutableList<String>): Int = xs.size\n\
}\n\
fun mutableArgument(m: MutableList<String>) = Api.same(m)\n\
fun explicit(ro: List<String>) = Api.same<String>(ro)\n\
fun declared(ro: List<String>): List<String> = Api.same(ro)\n\
fun <T> generic(x: List<T>) = Api.same(x)\n\
val given = Api.give()\n\
fun raw() = Api.raw()\n\
fun joined(flag: Boolean) = if (flag) Api.give() else null\n\
fun <T> orNull(x: T, flag: Boolean): T? = if (flag) x else null\n\
fun genericJoined(flag: Boolean) = orNull(Api.give(), flag)\n\
fun asserted(flag: Boolean) = joined(flag)!!\n\
fun genericAsserted(flag: Boolean) = genericJoined(flag)!!\n\
fun <T> present(x: T?): T = x!!\n\
fun presentJoined() = present(joined(true))\n\
fun box(): String {\n\
    val ro: List<String> = listOf(\"x\")\n\
    val m: MutableList<String> = mutableListOf(\"y\")\n\
    var n = Api.take(ro) + Api.take(m) + Api.keys(setOf(\"k\")) + Api.count(ro)\n\
    val g = Api.give()\n\
    g.add(\"b\")\n\
    val r: List<String> = g\n\
    val mm: MutableList<String> = g\n\
    var v = Api.give()\n\
    v = m\n\
    val same: List<String> = Api.same(ro)\n\
    val h = Handler { xs -> xs.size }\n\
    n += h.handle(ro) + ReadOnly(ro).accept(m) + Mutable(m).items().size + v.size + same.size\n\
    n += r.size + mm.size + generic(ro).size + given.size\n\
    return if (n == 15) \"OK\" else \"n=$n\"\n\
}\n";

#[test]
fn a_non_null_java_map_infers_the_read_only_result() {
    const SOURCE: &str = r#"
import jn.Api

fun box(): String {
    val ready: Map<String, String> = mapOf("k" to "v")
    check(Api.entries(ready) == 1)
    check(Api.entries(emptyMap()) == 0)
    return "OK"
}
"#;
    let classpath = classpath();
    let reference = common::kotlinc_box_result_with_classpath(SOURCE, &classpath[..1]);
    assert_eq!(reference, "OK");
    let jdk = common::jdk_modules();
    assert_eq!(
        common::expect_box_run(SOURCE, "NonNullJavaMap", &classpath, Some(&jdk)),
        reference,
    );
}

#[test]
fn rechecking_a_lambda_keeps_the_java_collection_result_flexible() {
    const SOURCE: &str = r#"
import jn.Api

class Stub<T> { infix fun returns(value: T): T = value }
fun <T> every(block: () -> T): Stub<T> = Stub()

fun box(): String {
    val api = Api()
    val ready: Map<String, String> = mapOf("k" to "v")
    val supplied = every { api.attributes } returns ready
    val inferred = every { api.attributes } returns mapOf("k" to "v")
    return if (supplied == inferred && supplied.size == 1) "OK" else "FAIL"
}
"#;
    let classpath = classpath();
    let reference = common::kotlinc_box_result_with_classpath(SOURCE, &classpath[..1]);
    assert_eq!(reference, "OK");
    let jdk = common::jdk_modules();
    assert_eq!(
        common::expect_box_run(SOURCE, "FlexibleJavaMapResult", &classpath, Some(&jdk)),
        reference,
    );
}

#[test]
fn a_not_null_java_collection_accepts_both_faces_like_kotlinc() {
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

/// Every `file:line:column: error: message` record, in order.
fn errors(output: &str) -> Vec<String> {
    output
        .lines()
        .filter(|line| line.contains(": error: "))
        .map(|line| {
            let start = line.find("Invalid.kt").expect("an error names its file");
            line[start..].to_string()
        })
        .collect()
}

#[test]
fn a_not_null_java_collection_renders_its_mutability_flexibility_like_kotlinc() {
    use krusty::kotlin_version::{environment_release, KotlinVersion};

    let source = "import jn.Api\n\
        fun bad(): Set<String> = Api.give()\n\
        fun absent() = Api.take(null)\n\
        val set: Set<String> = Api.same(listOf(\"x\"))\n";
    let result = common::compiler_diagnostics(&[("Invalid.kt", source)], &classpath());
    assert_ne!(result.reference_code, 0, "kotlinc accepted the fixture");
    assert_ne!(result.krusty_code, 0, "krusty accepted the fixture");
    let reference = errors(&result.reference_stderr);
    let initializer_column = if environment_release() >= KotlinVersion::V2_5_0 {
        28
    } else {
        22
    };
    let initializer = format!(
        "Invalid.kt:4:{initializer_column}: error: initializer type mismatch: expected \
         'Set<String>', actual '(Mutable)List<String!>'."
    );
    assert_eq!(
        reference,
        [
            "Invalid.kt:2:26: error: return type mismatch: expected 'Set<String>', actual \
             '(Mutable)List<String!>'.",
            "Invalid.kt:3:25: error: null cannot be a value of a non-null type \
             '(Mutable)List<String!>'.",
            initializer.as_str(),
        ]
    );
    let mut krusty = errors(&result.krusty_stderr);
    krusty.extend(errors(&result.krusty_stdout));
    assert_eq!(krusty, reference);
}

#[test]
fn a_nullable_java_map_constrains_a_read_only_producer() {
    // PLATFORM-SPECIFIC: the nullable, mutability-flexible parameter comes from a Java classfile.
    let java = [
        ("Nullable.java".to_owned(), r#"package org.jspecify.annotations;
@java.lang.annotation.Retention(java.lang.annotation.RetentionPolicy.RUNTIME)
@java.lang.annotation.Target(java.lang.annotation.ElementType.TYPE_USE)
public @interface Nullable {}
"#.to_owned()),
        ("NonNull.java".to_owned(), r#"package org.jspecify.annotations;
@java.lang.annotation.Retention(java.lang.annotation.RetentionPolicy.RUNTIME)
@java.lang.annotation.Target(java.lang.annotation.ElementType.TYPE_USE)
public @interface NonNull {}
"#.to_owned()),
        ("Choose.java".to_owned(), r#"
import java.util.Collection;
import java.util.Map;
import org.jspecify.annotations.NonNull;
import org.jspecify.annotations.Nullable;

public final class Choose {
    public static String plain(Map<String, Object> values) { return "plain"; }
    public static String required(@NonNull Map<String, Object> values) { return "required"; }
    public static String optional(@Nullable Map<String, Object> values) { return "optional"; }
    public static String together(@Nullable Collection<String> options, @Nullable Map<String, Object> values) {
        return "together";
    }
}
"#.to_owned()),
    ];
    let source = r#"
fun plain() = Choose.plain(emptyMap())
fun required() = Choose.required(emptyMap())
fun optional() = Choose.optional(emptyMap())
fun together() = Choose.together(emptyList(), emptyMap())
fun typed() = Choose.optional(emptyMap<String, Any>())
fun platformNull() = Choose.optional(null)

fun box(): String {
    check(listOf(plain(), required(), optional(), together(), typed(), platformNull()) ==
        listOf("plain", "required", "optional", "together", "optional", "optional"))
    return "OK"
}
"#;
    let (library, _) = common::javac_compile(&java, &[]).expect("javac compiles the map fixture");
    assert_eq!(
        common::kotlinc_box_result_with_classpath(source, std::slice::from_ref(&library)),
        "OK"
    );
    let jdk = common::jdk_modules();
    assert_eq!(
        common::expect_box_run(
            source,
            "NullableJavaMap",
            &[library, common::stdlib_jar(), jdk.clone()],
            Some(jdk.as_path()),
        ),
        "OK"
    );
}

#[test]
fn a_kotlin_nullable_mutable_map_keeps_its_nominal_parameter() {
    let source = r#"private typealias MutableOptions = MutableMap<String, Any>?
private fun consume(options: MutableOptions) = options?.size ?: 0
fun invalid() = consume(emptyMap<String, Any>())
fun natural() = consume(emptyMap())
"#;
    let result = common::compiler_diagnostics(&[("Invalid.kt", source)], &[common::stdlib_jar()]);
    let expected = [
        "Invalid.kt:3:25: error: argument type mismatch: actual type is 'Map<String, Any>', but 'MutableMap<String, Any>?' was expected.",
        "Invalid.kt:4:25: error: cannot infer type for type parameter 'K'. Specify it explicitly.",
        "Invalid.kt:4:25: error: cannot infer type for type parameter 'V'. Specify it explicitly.",
        "Invalid.kt:4:25: error: argument type mismatch: actual type is 'Map<uninferred K (of fun <K, V> emptyMap), uninferred V (of fun <K, V> emptyMap)>', but 'MutableMap<String, Any>?' was expected.",
    ];
    assert_ne!(result.reference_code, 0);
    assert_ne!(result.krusty_code, 0);
    assert_eq!(errors(&result.reference_stderr), expected);
    assert_eq!(errors(&result.krusty_stderr), expected);
}
