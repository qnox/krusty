//! A `TYPE_USE` nullability qualifier on a Java member's outermost type fixes that type's
//! nullability exactly as a declaration annotation does. A `@Nullable` return or field is `T?`, a
//! `@NonNull` parameter is `T` (an override taking `T?` overrides nothing), and a `@NonNull T` stays
//! `T & Any` under a nullable argument. The qualifier is read from a classfile's
//! `Runtime*TypeAnnotations` and from a Java source's annotation uses alike. Kotlin flattens a
//! qualifier on every classfile nested-class segment onto the member result. Its Java-source
//! frontend instead recognizes the outermost and innermost segments but not an intermediate one;
//! Krusty's provider boundaries preserve that observed policy. A non-static inner constructor also
//! aligns source parameter annotations after its enclosing-instance descriptor slot when its
//! classfile omits `MethodParameters`. Array component and nested-argument annotations must not
//! qualify the result; an annotation on the array dimension does qualify it.

use super::common;
use super::diagnostics_parity_support::expected_unsafe_call;

fn annotation(name: &str, retention: &str) -> String {
    format!(
        "package org.checkerframework.checker.nullness.qual;\n\
         import java.lang.annotation.*;\n\
         @Target({{ElementType.TYPE_USE, ElementType.TYPE_PARAMETER}})\n\
         @Retention(RetentionPolicy.{retention})\n\
         public @interface {name} {{}}\n"
    )
}

const API: &str = "import org.checkerframework.checker.nullness.qual.NonNull;\n\
    import org.checkerframework.checker.nullness.qual.Nullable;\n\
    class Outer { public class Inner { public int value; } }\n\
    class Three { public class Middle { public class Inner { public int value; } } }\n\
    class ConstructorOuter {\n\
    \x20   public class Inner { public Inner(@NonNull String required, String flexible) {} }\n\
    }\n\
    public class Api<T extends @Nullable Object> {\n\
    \x20   public @Nullable String label;\n\
    \x20   private final T value;\n\
    \x20   public Api(T value) { this.value = value; }\n\
    \x20   public @Nullable String describe() { return null; }\n\
    \x20   public @NonNull T required() { return value; }\n\
    \x20   public void take(@NonNull String p0) {}\n\
    \x20   public @Nullable String[] nullableComponent;\n\
    \x20   public String @Nullable [] nullableArray;\n\
    \x20   public java.util.List<@Nullable String> nestedArgument;\n\
    \x20   public @Nullable Outer.Inner nullableOuterSegment;\n\
    \x20   public Outer.@Nullable Inner nullableInnerSegment;\n\
    \x20   public @Nullable Three.Middle.Inner nullableOuterThree;\n\
    \x20   public Three.@Nullable Middle.Inner nullableMiddleThree;\n\
    \x20   public Three.Middle.@Nullable Inner nullableInnerThree;\n\
    }\n";

const USE: &str = "fun describe(api: Api<String>): Int = api.describe().length\n\
    fun label(api: Api<String>): Int = api.label.length\n\
    fun component(api: Api<String>): Int = api.nullableComponent.size\n\
    fun array(api: Api<String>): Int = api.nullableArray.size\n\
    fun nested(api: Api<String>): Int = api.nestedArgument.size\n\
    class Lenient : Api<String>(\"x\") { override fun take(text: String?) {} }\n\
    fun required(api: Api<String?>): String = api.required()\n\
    fun reassign(api: Api<String?>): String {\n\
    \x20   var value = api.required()\n\
    \x20   value = null\n\
    \x20   return value\n\
    }\n\
    fun outerSegment(api: Api<String>): Int = api.nullableOuterSegment.value\n\
    fun innerSegment(api: Api<String>): Int = api.nullableInnerSegment.value\n\
    fun outerThree(api: Api<String>): Int = api.nullableOuterThree.value\n\
    fun middleThree(api: Api<String>): Int = api.nullableMiddleThree.value\n\
    fun innerThree(api: Api<String>): Int = api.nullableInnerThree.value\n\
    private fun construct(owner: ConstructorOuter) { owner.Inner(null, null) }\n";

fn annotation_sources(retention: &str) -> [(String, String); 2] {
    [
        ("NonNull.java".to_string(), annotation("NonNull", retention)),
        (
            "Nullable.java".to_string(),
            annotation("Nullable", retention),
        ),
    ]
}

fn assert_rejected_like_kotlinc(
    result: &common::CompilerDiagnosticResult,
    tag: &str,
    classfile: bool,
) {
    let unsafe_at = |location: &str, receiver: &str| {
        format!("Use.kt:{location}: {}", expected_unsafe_call(receiver))
    };
    let krusty_classfile_errors: [&str; 12] = [
        &unsafe_at("1:53", "String?"),
        &unsafe_at("2:45", "String?"),
        &unsafe_at("4:53", "Array<String!>?"),
        "Use.kt:6:36: 'take' overrides nothing. Potential signatures for overriding:",
        "| fun take(p0: String): Unit",
        "Use.kt:10:13: null cannot be a value of a non-null type 'String'.",
        &unsafe_at("13:67", "Outer.Inner?"),
        &unsafe_at("14:67", "Outer.Inner?"),
        &unsafe_at("15:63", "Three.Middle.Inner?"),
        &unsafe_at("16:65", "Three.Middle.Inner?"),
        &unsafe_at("17:63", "Three.Middle.Inner?"),
        "Use.kt:18:62: null cannot be a value of a non-null type 'String'.",
    ];
    // Krusty's semantic array model stores the invariant lower bound while kotlinc renders the
    // flexible upper-bound projection. Classfiles flatten every pure INNER_TYPE path. Kotlinc's
    // Java-source provider omits the intermediate segment on line 16 while keeping the outermost
    // and innermost segments; both provider-specific complete ledgers are pinned below.
    let kotlinc_classfile_errors: [&str; 12] = [
        &unsafe_at("1:53", "String?"),
        &unsafe_at("2:45", "String?"),
        &unsafe_at("4:53", "Array<(out) String!>?"),
        "Use.kt:6:36: 'take' overrides nothing. Potential signatures for overriding:",
        "| fun take(p0: String): Unit",
        "Use.kt:10:13: null cannot be a value of a non-null type 'String'.",
        &unsafe_at("13:67", "Outer.Inner?"),
        &unsafe_at("14:67", "Outer.Inner?"),
        &unsafe_at("15:63", "Three.Middle.Inner?"),
        &unsafe_at("16:65", "Three.Middle.Inner?"),
        &unsafe_at("17:63", "Three.Middle.Inner?"),
        "Use.kt:18:62: null cannot be a value of a non-null type 'String'.",
    ];
    let krusty_source_errors: [&str; 11] = [
        &unsafe_at("1:53", "String?"),
        &unsafe_at("2:45", "String?"),
        &unsafe_at("4:53", "Array<String!>?"),
        "Use.kt:6:36: 'take' overrides nothing. Potential signatures for overriding:",
        "| fun take(p0: String): Unit",
        "Use.kt:10:13: null cannot be a value of a non-null type 'String'.",
        &unsafe_at("13:67", "Outer.Inner?"),
        &unsafe_at("14:67", "Outer.Inner?"),
        &unsafe_at("15:63", "Three.Middle.Inner?"),
        &unsafe_at("17:63", "Three.Middle.Inner?"),
        "Use.kt:18:62: null cannot be a value of a non-null type 'String'.",
    ];
    let kotlinc_source_errors: [&str; 11] = [
        &unsafe_at("1:53", "String?"),
        &unsafe_at("2:45", "String?"),
        &unsafe_at("4:53", "Array<(out) String!>?"),
        "Use.kt:6:36: 'take' overrides nothing. Potential signatures for overriding:",
        "| fun take(p0: String): Unit",
        "Use.kt:10:13: null cannot be a value of a non-null type 'String'.",
        &unsafe_at("13:67", "Outer.Inner?"),
        &unsafe_at("14:67", "Outer.Inner?"),
        &unsafe_at("15:63", "Three.Middle.Inner?"),
        &unsafe_at("17:63", "Three.Middle.Inner?"),
        "Use.kt:18:62: null cannot be a value of a non-null type 'String'.",
    ];

    let (krusty_errors, kotlinc_errors): (&[&str], &[&str]) = if classfile {
        (&krusty_classfile_errors, &kotlinc_classfile_errors)
    } else {
        (&krusty_source_errors, &kotlinc_source_errors)
    };

    assert_eq!(result.krusty_code, 1, "{tag}: {}", result.krusty_stderr);
    assert_eq!(
        result.reference_code, 1,
        "{tag}: {}",
        result.reference_stderr
    );
    assert_eq!(result.krusty_stdout, "", "{tag}");
    assert_eq!(
        common::rendered_error_blocks(&result.krusty_stderr, true),
        krusty_errors,
        "{tag}"
    );
    assert_eq!(
        common::rendered_error_blocks(&result.reference_stderr, true),
        kotlinc_errors,
        "{tag}"
    );
    assert_eq!(
        common::compiler_warnings(&result.krusty_stderr),
        [],
        "{tag}"
    );
    assert_eq!(
        common::compiler_warnings(&result.reference_stderr),
        [],
        "{tag}"
    );
    assert_eq!(
        common::compiler_module_warnings(&result.krusty_stderr),
        Vec::<String>::new(),
        "{tag}"
    );
    assert_eq!(
        common::compiler_module_warnings(&result.reference_stderr),
        Vec::<String>::new(),
        "{tag}"
    );
}

fn hide_method_parameters_attribute(library: &std::path::Path, classes: &[(String, Vec<u8>)]) {
    let (_, original) = classes
        .iter()
        .find(|(name, _)| name == "ConstructorOuter$Inner")
        .expect("javac emits the non-static inner class");
    let mut bytes = original.clone();
    let attribute_name = b"MethodParameters";
    let matches = bytes
        .windows(attribute_name.len())
        .enumerate()
        .filter_map(|(offset, candidate)| (candidate == attribute_name).then_some(offset))
        .collect::<Vec<_>>();
    assert_eq!(
        matches.len(),
        1,
        "javac fixture has one MethodParameters UTF8 entry"
    );
    bytes[matches[0]] = b'X';
    std::fs::write(library.join("ConstructorOuter$Inner.class"), &bytes)
        .expect("replace the fixture with an equivalent class lacking MethodParameters");

    let parsed = krusty::jvm::classreader::parse_class(&bytes).expect("parse patched inner class");
    let constructor = parsed
        .method(
            "<init>",
            "(LConstructorOuter;Ljava/lang/String;Ljava/lang/String;)V",
        )
        .expect("inner constructor");
    assert_eq!(
        constructor.parameter_nullability,
        vec![
            None,
            Some(krusty::jvm::classreader::JavaNullability::NotNull),
            None
        ]
    );
}

fn assert_classfile_type_use_qualifiers(retention: &str) {
    let mut java = annotation_sources(retention).to_vec();
    java.push(("Api.java".to_string(), API.to_string()));
    let (library, classes) =
        common::javac_compile(&java, &[]).expect("javac compiles the Java API");
    hide_method_parameters_attribute(&library, &classes);
    let result = common::compiler_diagnostics(&[("Use.kt", USE)], &[library]);
    assert_rejected_like_kotlinc(
        &result,
        &format!("{retention} classfile type-use nullability"),
        true,
    );
}

fn assert_java_source_type_use_qualifiers(retention: &str) {
    let [(non_null_name, non_null), (nullable_name, nullable)] = annotation_sources(retention);
    let (annotations, _) =
        common::javac_compile(&[(non_null_name, non_null), (nullable_name, nullable)], &[])
            .expect("javac compiles the annotations");
    let result =
        common::compiler_diagnostics(&[("Api.java", API), ("Use.kt", USE)], &[annotations]);
    assert_rejected_like_kotlinc(
        &result,
        &format!("{retention} Java source type-use nullability"),
        false,
    );
}

#[test]
fn concurrent_map_override_preserves_nullable_callback_result() {
    const SOURCE: &str = r#"
import java.util.concurrent.ConcurrentHashMap

fun box(): String {
    val concrete = ConcurrentHashMap<String, ArrayDeque<Int>>()
    concrete["concrete"] = ArrayDeque(listOf(1))
    concrete.computeIfPresent("concrete") { _, entries ->
        entries.removeFirstOrNull()
        entries.ifEmpty { null }
    }

    val viaInterface: MutableMap<String, ArrayDeque<Int>> = concrete
    viaInterface["interface"] = ArrayDeque(listOf(2))
    viaInterface.computeIfPresent("interface") { _, _ -> null }
    return if (concrete.isEmpty()) "OK" else "unexpected entries"
}
"#;
    let expected = common::kotlinc_box_result_with_classpath(SOURCE, &[]);
    assert_eq!(expected, "OK");
    let stdlib = common::stdlib_jar();
    let jdk = common::jdk_modules();
    assert_eq!(
        common::expect_box_run(SOURCE, "OverrideNullableCallback", &[stdlib], Some(&jdk)),
        expected,
    );
}

#[test]
fn java_receiver_type_argument_preserves_nullable_callback_result() {
    let (library, _) = common::javac_compile(
        &[(
            "Callbacks.java".to_owned(),
            r#"
package sample;

import java.util.function.Function;

public class Callbacks<V> {
    public V projected(Function<? super V, ? extends V> callback) {
        return callback.apply(null);
    }

    public V invariant(Function<V, V> callback) {
        return callback.apply(null);
    }
}
"#
            .to_owned(),
        )],
        &[],
    )
    .expect("javac compiles the generic callback fixture");
    const SOURCE: &str = r#"
import sample.Callbacks

fun box(): String {
    val callbacks = Callbacks<String>()
    check(callbacks.projected { null } == null)
    check(callbacks.invariant { null } == null)
    return "OK"
}
"#;
    let expected =
        common::kotlinc_box_result_with_classpath(SOURCE, std::slice::from_ref(&library));
    assert_eq!(expected, "OK");
    let stdlib = common::stdlib_jar();
    let jdk = common::jdk_modules();
    assert_eq!(
        common::expect_box_run(
            SOURCE,
            "ReceiverNullableCallback",
            &[stdlib, library],
            Some(&jdk)
        ),
        expected,
    );
}

#[test]
fn kotlin_declared_java_callback_keeps_rigid_result() {
    const SOURCE: &str = "import java.util.function.Function\n\
        fun rigid(callback: Function<String, String>) {}\n\
        fun probe() = rigid { null }\n";
    let result = common::compiler_diagnostics(&[("Rigid.kt", SOURCE)], &[]);
    let expected = ["Rigid.kt:3:23: null cannot be a value of a non-null type 'String'."];
    assert_eq!(result.krusty_code, 1, "{}", result.krusty_stderr);
    assert_eq!(result.reference_code, 1, "{}", result.reference_stderr);
    assert_eq!(
        common::rendered_error_blocks(&result.krusty_stderr, true),
        expected
    );
    assert_eq!(
        common::rendered_error_blocks(&result.reference_stderr, true),
        expected
    );
}

#[test]
fn visible_classfile_type_use_qualifiers_keep_their_paths() {
    assert_classfile_type_use_qualifiers("RUNTIME");
}

#[test]
fn invisible_classfile_type_use_qualifiers_keep_their_paths() {
    assert_classfile_type_use_qualifiers("CLASS");
}

#[test]
fn visible_java_source_type_use_qualifiers_keep_their_paths() {
    assert_java_source_type_use_qualifiers("RUNTIME");
}

#[test]
fn invisible_java_source_type_use_qualifiers_keep_their_paths() {
    assert_java_source_type_use_qualifiers("CLASS");
}

#[test]
fn jspecify_package_default_checks_the_java_result_at_its_initializer() {
    let java = [
        (
            "NullMarked.java",
            "package org.jspecify.annotations;\n\
             import java.lang.annotation.*;\n\
             @Target(ElementType.PACKAGE) @Retention(RetentionPolicy.RUNTIME)\n\
             public @interface NullMarked {}\n",
        ),
        (
            "package-info.java",
            "@org.jspecify.annotations.NullMarked package sample;\n",
        ),
        (
            "Items.java",
            "package sample;\n\
             public interface Items { java.util.List<String> values(); }\n",
        ),
    ];
    let sources = java.map(|(name, source)| (name.to_owned(), source.to_owned()));
    let (library, _) = common::javac_compile(&sources, &[]).expect("compile the Java fixture");
    let source = r#"import sample.Items

fun lengths(input: Items): List<Int> {
    val items = input.values()
    return items.map { it.length }
}

fun first(input: Items): String = input.values().get(0)
"#;
    let compared = common::compare_with_kotlinc_plugin_jdk_cp(
        "MarkedItems",
        source,
        "MarkedItemsKt",
        &[library],
        "1.8",
        &[],
    )
    .expect("both compilers emit the Kotlin facade");
    assert!(
        compared.krusty_bytes == compared.reference_bytes,
        "package-default nullability must match kotlinc:\nKrusty:\n{}\nkotlinc:\n{}",
        compared.krusty,
        compared.reference,
    );
}

#[test]
fn lambda_result_of_a_marked_type_variable_is_published_as_enhanced() {
    let java = [
        (
            "NullMarked.java",
            "package org.jspecify.annotations;\n\
             import java.lang.annotation.*;\n\
             @Target(ElementType.TYPE) @Retention(RetentionPolicy.RUNTIME)\n\
             public @interface NullMarked {}\n",
        ),
        (
            "Values.java",
            "package sample;\n\
             @org.jspecify.annotations.NullMarked public final class Values {\n\
                 public static <T> T identity(T value) { return value; }\n\
             }\n",
        ),
    ];
    let sources = java.map(|(name, source)| (name.to_owned(), source.to_owned()));
    let (library, _) = common::javac_compile(&sources, &[]).expect("compile the Java fixture");
    let source = r#"import sample.Values

fun lambda(): suspend () -> Any = suspend { Values.identity("x") }
"#;
    let compared = common::compare_with_kotlinc_plugin_jdk_cp(
        "MarkedLambdaResult",
        source,
        "MarkedLambdaResultKt",
        &[library],
        "1.8",
        &[],
    )
    .expect("both compilers emit the Kotlin facade");
    assert!(
        compared.krusty_bytes == compared.reference_bytes,
        "a lambda over a marked type variable result must match kotlinc:\nKrusty:\n{}\nkotlinc:\n{}",
        compared.krusty,
        compared.reference,
    );
}

#[test]
fn jspecify_marked_type_variable_result_is_checked_where_it_is_used() {
    let java = [
        (
            "NullMarked.java",
            "package org.jspecify.annotations;\n\
             import java.lang.annotation.*;\n\
             @Target(ElementType.PACKAGE) @Retention(RetentionPolicy.RUNTIME)\n\
             public @interface NullMarked {}\n",
        ),
        (
            "package-info.java",
            "@org.jspecify.annotations.NullMarked package sample;\n",
        ),
        (
            "Aborts.java",
            "package sample;\n\
             public class Aborts {\n\
             public static <V> V abort(String message) { throw new IllegalStateException(message); }\n\
             public static String name() { return \"n\"; }\n\
             }\n",
        ),
    ];
    let sources = java.map(|(name, source)| (name.to_owned(), source.to_owned()));
    let (library, _) = common::javac_compile(&sources, &[]).expect("compile the Java fixture");
    let source = r#"import sample.Aborts

fun used(): Int {
    val value = Aborts.abort<String>("x")
    return value.length
}

fun discarded() {
    Aborts.abort<Unit>("x")
    println(1)
}

fun returned(): String = Aborts.abort("x")

fun inTryArm(): String {
    val value: String =
        try {
            Aborts.name()
        } catch (e: Throwable) {
            Aborts.abort("arm ${e.message}")
        }
    return value
}
"#;
    let compared = common::compare_with_kotlinc_plugin_jdk_cp(
        "MarkedTypeVariableResult",
        source,
        "MarkedTypeVariableResultKt",
        &[library],
        "1.8",
        &[],
    )
    .expect("both compilers emit the Kotlin facade");
    assert!(
        compared.krusty_bytes == compared.reference_bytes,
        "a marked type-variable result must match kotlinc:\nKrusty:\n{}\nkotlinc:\n{}",
        compared.krusty,
        compared.reference,
    );
}

#[test]
fn jspecify_method_can_restore_flexibility_inside_a_marked_class() {
    let java = [
        (
            "NullMarked.java",
            "package org.jspecify.annotations;\n\
             import java.lang.annotation.*;\n\
             @Target(ElementType.TYPE) @Retention(RetentionPolicy.RUNTIME)\n\
             public @interface NullMarked {}\n",
        ),
        (
            "NullUnmarked.java",
            "package org.jspecify.annotations;\n\
             import java.lang.annotation.*;\n\
             @Target(ElementType.METHOD) @Retention(RetentionPolicy.RUNTIME)\n\
             public @interface NullUnmarked {}\n",
        ),
        (
            "Values.java",
            "package sample;\n\
             @org.jspecify.annotations.NullMarked public interface Values {\n\
                 String strict();\n\
                 @org.jspecify.annotations.NullUnmarked String flexible(String input);\n\
             }\n",
        ),
    ];
    let sources = java.map(|(name, source)| (name.to_owned(), source.to_owned()));
    let (library, _) = common::javac_compile(&sources, &[]).expect("compile the Java fixture");
    let source = r#"import sample.Values

fun strict(values: Values): String = values.strict()
fun flexible(values: Values): String? = values.flexible(null)
"#;
    let compared = common::compare_with_kotlinc_plugin_jdk_cp(
        "ScopedValues",
        source,
        "ScopedValuesKt",
        &[library],
        "1.8",
        &[],
    )
    .expect("both compilers emit the Kotlin facade");
    assert!(
        compared.krusty_bytes == compared.reference_bytes,
        "the reset must preserve platform flexibility:\nKrusty:\n{}\nkotlinc:\n{}",
        compared.krusty,
        compared.reference,
    );
}

#[test]
fn jspecify_respects_nullable_class_and_method_bounds() {
    let java = [
        (
            "NullMarked.java",
            "package org.jspecify.annotations;\n\
             import java.lang.annotation.*;\n\
             @Target(ElementType.TYPE) @Retention(RetentionPolicy.RUNTIME)\n\
             public @interface NullMarked {}\n",
        ),
        (
            "Nullable.java",
            "package org.jspecify.annotations;\n\
             import java.lang.annotation.*;\n\
             @Target(ElementType.TYPE_USE) @Retention(RetentionPolicy.RUNTIME)\n\
             public @interface Nullable {}\n",
        ),
        (
            "Box.java",
            "package sample;\n\
             import org.jspecify.annotations.*;\n\
             @NullMarked public class Box<T extends @Nullable Object> {\n\
                 private final T value;\n\
                 public Box(T value) { this.value = value; }\n\
                 public T value() { return value; }\n\
                 public <U extends @Nullable Object> U echo(U value) { return value; }\n\
             }\n",
        ),
        (
            "NonNull.java",
            "package org.jspecify.annotations;
             import java.lang.annotation.*;
             @Target(ElementType.TYPE_USE) @Retention(RetentionPolicy.RUNTIME)
             public @interface NonNull {}
",
        ),
        (
            "View.java",
            "package sample;
             import org.jspecify.annotations.*;
             @NullMarked public interface View<T extends @Nullable Object> {
                 T value();
                 @NonNull T required();
             }
",
        ),
        (
            "NullableBox.java",
            "package sample;\n\
             @org.jspecify.annotations.NullMarked public class NullableBox
                 extends Box<@org.jspecify.annotations.Nullable String> {
                 public NullableBox() { super(null); }
             }
",
        ),
        (
            "ForwardingBox.java",
            "package sample;
             import org.jspecify.annotations.*;
             @NullMarked public class ForwardingBox<T extends @Nullable Object> extends Box<T> {
                 public ForwardingBox(T value) { super(value); }
             }",
        ),
    ];
    let sources = java.map(|(name, source)| (name.to_owned(), source.to_owned()));
    let (library, _) = common::javac_compile(&sources, &[]).expect("compile the Java fixture");
    let source = r#"import sample.Box
import sample.NullableBox
import sample.ForwardingBox
import sample.View

private class NullableView : View<String?> {
    override fun value(): String? = null
    override fun required(): String = "value"
}

private fun forwarded(value: ForwardingBox<String?>): Box<String?> = value

fun box(): String {
    val result = Box<String?>(null)
    if (result.value() != null) return "class bound"
    if (result.echo<String?>(null) != null) return "method bound"
    if (NullableBox().value() != null) return "supertype argument"
    if (forwarded(ForwardingBox<String?>(null)).value() != null) return "forwarded argument"
    val view: View<String?> = NullableView()
    if (view.value() != null || view.required() != "value") return "override bound"
    return "OK"
}
"#;
    assert_eq!(
        common::kotlinc_box_result_with_classpath(source, std::slice::from_ref(&library)),
        "OK"
    );
    let classpath = [library, common::stdlib_jar()];
    let jdk = common::jdk_modules();
    let compiled = common::compile_in_process(source, "Main", &classpath, Some(jdk.as_path()))
        .expect("compile against Java nullable bounds");
    assert_eq!(
        common::run_box(&compiled, "MainKt", &classpath).expect("box runner"),
        "OK"
    );

    let invalid = r#"import sample.View
typealias MaybeText = String?
class InvalidView : View<String?> {
    override fun value(): String? = null
    override fun required(): MaybeText = null
}
"#;
    let [library, stdlib] = classpath;
    let diagnostics =
        common::compiler_diagnostics(&[("InvalidView.kt", invalid)], &[library, stdlib, jdk]);
    assert_eq!(
        (diagnostics.reference_code, diagnostics.krusty_code),
        (1, 1)
    );
    diagnostics.assert_identical_stderr("explicit @NonNull still narrows the substituted result");
}

#[test]
fn jspecify_rejects_nullable_arguments_to_default_non_null_class_bounds() {
    let java = [
        (
            "NullMarked.java",
            "package org.jspecify.annotations;\n\
             import java.lang.annotation.*;\n\
             @Target(ElementType.TYPE) @Retention(RetentionPolicy.RUNTIME)\n\
             public @interface NullMarked {}\n",
        ),
        (
            "Strict.java",
            "package sample;\n\
             @org.jspecify.annotations.NullMarked public class Strict<T> {}\n",
        ),
    ];
    let sources = java.map(|(name, source)| (name.to_owned(), source.to_owned()));
    let (library, _) = common::javac_compile(&sources, &[]).expect("compile the Java fixture");
    let source = "import sample.Strict\nfun use(input: Strict<String?>) = input\n";
    let classpath = [library, common::stdlib_jar(), common::jdk_modules()];
    let diagnostics = common::compiler_diagnostics(&[("StrictBounds.kt", source)], &classpath);
    assert_eq!(
        (diagnostics.reference_code, diagnostics.krusty_code),
        (1, 1)
    );
    diagnostics.assert_identical_stderr("the marked class has a non-null implicit upper bound");
}

#[test]
fn java_nullness_enhancement_does_not_assert_java_call_operands() {
    let java = [
        (
            "NullMarked.java",
            "package org.jspecify.annotations;\n\
             import java.lang.annotation.*;\n\
             @Target(ElementType.PACKAGE) @Retention(RetentionPolicy.RUNTIME)\n\
             public @interface NullMarked {}\n",
        ),
        (
            "NonNull.java",
            "package org.jspecify.annotations;\n\
             import java.lang.annotation.*;\n\
             @Target(ElementType.TYPE_USE) @Retention(RetentionPolicy.RUNTIME)\n\
             public @interface NonNull {}\n",
        ),
        (
            "package-info.java",
            "@org.jspecify.annotations.NullMarked package sample;\n",
        ),
        (
            "Api.java",
            "package sample;\n\
             public interface Api {\n\
                 Api value();\n\
                 Api use(Api input);\n\
             }\n",
        ),
        (
            "Other.java",
            "package plain;\n\
             import sample.Api;\n\
             import org.jspecify.annotations.NonNull;\n\
             public interface Other {\n\
                 Api value();\n\
                 Api use(Api input);\n\
                 Api useExplicit(@NonNull Api input);\n\
                 static void useStatic(@NonNull Api input) {}\n\
                 Integer boxedValue();\n\
                 void usePrimitive(@NonNull int input);\n\
                 void useBoxed(@NonNull Integer input);\n\
             }\n",
        ),
    ];
    let java = java.map(|(name, source)| (name.to_owned(), source.to_owned()));
    let (library, _) = common::javac_compile(&java, &[]).expect("compile the Java boundaries");
    let source = r#"import plain.Other
import sample.Api

fun javaArgument(api: Api) { api.use(api.value()) }
fun kotlinArgument(api: Api) { accept(api.value()) }
fun explicitReturn(api: Api): Api = api.value()
fun inferredReturn(api: Api) = api.value()
private fun accept(input: Api) {}

fun unmarkedToMarked(api: Api, other: Other) { api.use(other.value()) }
fun markedToUnmarked(api: Api, other: Other) { other.use(api.value()) }
fun markedToExplicit(api: Api, other: Other) { other.useExplicit(api.value()) }
fun unmarkedToExplicit(other: Other) { other.useExplicit(other.value()) }
fun unmarkedToStatic(other: Other) { Other.useStatic(other.value()) }
fun unbox(other: Other) { other.usePrimitive(other.boxedValue()) }
fun keepBoxed(other: Other) { other.useBoxed(other.boxedValue()) }
"#;
    let compared = common::compare_with_kotlinc_plugin_jdk_cp(
        "EnhancedJavaArguments",
        source,
        "EnhancedJavaArgumentsKt",
        &[library],
        "1.8",
        &[],
    )
    .expect("both compilers emit the Java boundary fixture");
    assert!(
        compared.krusty_bytes == compared.reference_bytes,
        "Java argument assertions must match kotlinc:\nKrusty:\n{}\nkotlinc:\n{}",
        compared.krusty,
        compared.reference,
    );
}

#[test]
fn enhanced_null_marked_type_variable_lambdas_without_explicit_return_type_match_kotlinc() {
    let java = [
        (
            "NullMarked.java",
            "package org.jspecify.annotations;\n\
             import java.lang.annotation.*;\n\
             @Target({ElementType.TYPE, ElementType.PACKAGE}) @Retention(RetentionPolicy.RUNTIME)\n\
             public @interface NullMarked {}\n",
        ),
        (
            "Values.java",
            "package sample;\n\
             import org.jspecify.annotations.NullMarked;\n\
             @NullMarked public class Values {\n\
                 public static <T> T identity(T value) { return value; }\n\
                 public static <T extends CharSequence> T bounded(T value) { return value; }\n\
             }\n",
        ),
    ];
    let java = java.map(|(name, source)| (name.to_owned(), source.to_owned()));
    let (library, _) = common::javac_compile(&java, &[]).expect("compile Values.java");
    let source = r#"import sample.Values

fun a() = { Values.identity("x") }
fun b() = { Values.bounded("x") }
fun d() = { x: Int -> if (x > 0) Values.identity("x") else "y" }
fun f() = fun() = Values.identity("x")
fun n() = suspend { Values.identity("x") }
fun g() = Values.identity("x")
val v = { Values.identity("x") }
val c: () -> String = { Values.identity("x") }
fun e(): () -> String = { Values.identity("x") }
"#;
    for class_name in [
        "EnhancedNullMarkedTypeVariableLambdaKt",
        "EnhancedNullMarkedTypeVariableLambdaKt$n$1",
    ] {
        let compared = common::compare_with_kotlinc_plugin_jdk_cp(
            "EnhancedNullMarkedTypeVariableLambda",
            source,
            class_name,
            std::slice::from_ref(&library),
            "1.8",
            &[],
        )
        .unwrap_or_else(|| panic!("both compilers must emit {class_name}"));
        assert!(
            compared.krusty_bytes == compared.reference_bytes,
            "{class_name} must match kotlinc:\nKrusty:\n{}\nkotlinc:\n{}",
            compared.krusty,
            compared.reference,
        );
    }
}

fn marked_type_variable_fixture_java() -> std::path::PathBuf {
    let java = [
        (
            "NullMarked.java",
            "package org.jspecify.annotations;\n\
             import java.lang.annotation.*;\n\
             @Target(ElementType.TYPE) @Retention(RetentionPolicy.RUNTIME)\n\
             public @interface NullMarked {}\n",
        ),
        (
            "Nullable.java",
            "package org.jspecify.annotations;\n\
             import java.lang.annotation.*;\n\
             @Target(ElementType.TYPE_USE) @Retention(RetentionPolicy.RUNTIME)\n\
             public @interface Nullable {}\n",
        ),
        (
            "Checks.java",
            "package sample;\n\
             @org.jspecify.annotations.NullMarked public final class Checks {\n\
                 public static <T extends Throwable> T thrown(Class<T> type, Runnable body) {\n\
                     return type.cast(new RuntimeException());\n\
                 }\n\
                 public static String name() { return \"n\"; }\n\
             }\n",
        ),
        (
            "M.java",
            "package sample;\n\
             import org.jspecify.annotations.Nullable;\n\
             @org.jspecify.annotations.NullMarked public class M<E, N extends @Nullable Object, B extends CharSequence> {\n\
                 public M() {}\n\
                 public E getE() { return null; }\n\
                 public N getN() { return null; }\n\
                 public B getB() { return null; }\n\
                 public static <T> T id(T t) { return t; }\n\
             }\n",
        ),
    ];
    let sources = java.map(|(name, source)| (name.to_owned(), source.to_owned()));
    common::javac_compile(&sources, &[])
        .expect("compile the Java fixture")
        .0
}

#[test]
fn jspecify_marked_type_variable_result_keeps_enhanced_nullability_like_kotlinc() {
    let library = marked_type_variable_fixture_java();
    let source = r#"import sample.Checks
import sample.M

fun thrown(): RuntimeException = Checks.thrown(RuntimeException::class.java) { }

fun thrownByBlock(body: Runnable): RuntimeException = Checks.thrown(RuntimeException::class.java, body)

fun name(): String = Checks.name()

fun f1() = M.id("q")

fun inferredLocal(): String {
    val x = M.id("q")
    return x
}

fun elvisInt(): Int = M.id(3) ?: 5

fun getNonNull(m: M<String, String, String>): String = m.getE() + m.getN() + m.getB()

fun getNullable(m: M<String, String?, String>): String? = m.getN()

class SubOk : M<String, String?, String>() {
    override fun getN(): String? = null
}
"#;
    let compared = common::compare_with_kotlinc_plugin_jdk_cp(
        "MarkedVariable",
        source,
        "MarkedVariableKt",
        &[library],
        "1.8",
        &[],
    )
    .expect("both compilers emit the Kotlin facade");
    assert!(
        compared.krusty_bytes == compared.reference_bytes,
        "a null-marked variable result must match kotlinc:\nKrusty:\n{}\nkotlinc:\n{}",
        compared.krusty,
        compared.reference,
    );
}

#[test]
fn jspecify_marked_type_variable_result_keeps_rigid_non_null_diagnostics_like_kotlinc() {
    let library = marked_type_variable_fixture_java();
    let source = r#"import sample.M

fun badVar() {
    var x = M.id("q")
    x = null
}

fun badList() {
    val l = mutableListOf(M.id("a"))
    l.add(null)
}

class SubBad : M<String, String, String>() {
    override fun getE(): String? = "k"
    override fun getN(): String? = "k"
    override fun getB(): String? = "k"
}
"#;
    let classpath = [library, common::stdlib_jar(), common::jdk_modules()];
    let diagnostics = common::compiler_diagnostics(&[("BadMarkedVariable.kt", source)], &classpath);
    assert_eq!(
        (diagnostics.reference_code, diagnostics.krusty_code),
        (1, 1)
    );
    assert_eq!(
        common::rendered_error_blocks(&diagnostics.krusty_stderr, true),
        common::rendered_error_blocks(&diagnostics.reference_stderr, true),
        "a null-marked type-variable result stays rigid non-null"
    );
}
