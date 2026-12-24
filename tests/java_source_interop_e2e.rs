//! Java-source interop tests compile Java fixtures through the shared harness, add those classes to
//! krusty's classpath, and run the Java and Kotlin outputs together.

use super::common;
use super::diagnostics_parity_support::{errors, expected_unsafe_call, ObservedError};

/// javac_compile alone: one Java class in, its `.class` bytes out.
#[test]
fn javac_compile_returns_class_bytes() {
    let Some(out) = common::javac_compile(
        &[(
            "J.java".to_string(),
            "public class J { public static String ok() { return \"OK\"; } }".to_string(),
        )],
        &[],
    ) else {
        eprintln!("skipping: JDK unavailable");
        return;
    };
    let (dir, classes) = out;
    assert_eq!(classes.len(), 1, "one class expected, got {classes:?}");
    assert_eq!(classes[0].0, "J");
    // Class-file magic.
    assert_eq!(&classes[0].1[..4], &[0xCA, 0xFE, 0xBA, 0xBE]);
    assert!(dir.join("J.class").is_file());
    cleanup(&dir);
}

/// Nested types come back too, named by their relative path stem.
#[test]
fn javac_compile_collects_nested_classes() {
    let Some((_dir, classes)) = common::javac_compile(
        &[(
            "Outer.java".to_string(),
            "public class Outer { public interface Inner { void run(); } }".to_string(),
        )],
        &[],
    ) else {
        eprintln!("skipping: JDK unavailable");
        return;
    };
    let mut names: Vec<&str> = classes.iter().map(|(n, _)| n.as_str()).collect();
    names.sort();
    assert_eq!(names, ["Outer", "Outer$Inner"]);
    cleanup(&_dir);
}

/// Remove a `javac_compile` scratch tree (the classes dir's parent holds both `src/` and
/// `classes/`).
fn cleanup(classes_dir: &std::path::Path) {
    if let Some(root) = classes_dir.parent() {
        let _ = std::fs::remove_dir_all(root);
    }
}

/// A public Java instance field is a Kotlin property, including when it is inherited and its
/// declared generic type is specialized by the receiver's superclass chain. Keep this in the
/// compiler harness: the contract is frontend typing plus executable JVM lowering, not LSP wiring.
#[test]
fn public_java_instance_fields_are_typed_and_executable() {
    let java_classpath = common::classpath_jars_for("");
    let Some((java_dir, _)) = common::javac_compile(
        &[
            (
                "p/Box.java".to_string(),
                "package p; public class Box<T extends CharSequence> { public final T value; public final kotlin.jvm.functions.Function0<Integer> callback = () -> 1; public Box() { this.value = null; } public Box(T value) { this.value = value; } public T getValue() { throw new AssertionError(\"getter must not win over field\"); } public String getCallback() { return \"getter\"; } }"
                    .to_string(),
            ),
            (
                "p/StringBox.java".to_string(),
                "package p; public final class StringBox extends Box<String> { public StringBox(String value) { super(value); } }"
                    .to_string(),
            ),
        ],
        &java_classpath,
    ) else {
        eprintln!("skipping: JDK unavailable");
        return;
    };
    let source = r#"
class SourceBox : p.Box<String>()
class ShadowBox : p.Box<String>() { val value: Int = 7 }

fun nullableValueLength(box: p.Box<String>?): Int = box?.value?.length ?: 0
fun directValue(box: p.Box<String>): String = box.value

fun box(): String {
    val direct: String = directValue(p.StringBox("O"))
    val inherited: String = p.StringBox("K").value
    // `SourceBox()` leaves the Java field null. The field is platform-typed, so a NON-null target
    // here is a narrowing kotlinc guards — measured: it throws `NullPointerException: value must not
    // be null` rather than binding null. This case is about the field being READ and executed, so it
    // keeps the nullable target that admits the null; the guard itself is covered by
    // `platform_call_assertions_e2e`.
    val sourceInherited: String? = SourceBox().value
    return if (ShadowBox().value == 7) direct + inherited + sourceInherited else "FAIL"
}
"#;
    let jdk = common::jdk_modules();
    let mut classpath = common::classpath_jars_for(source);
    classpath.push(java_dir.clone());
    let diagnostics = common::front_end_diagnostics(source, &classpath, Some(jdk.as_path()));
    assert!(
        diagnostics.is_empty(),
        "public Java fields should resolve as Kotlin properties: {diagnostics:?}"
    );
    let result = common::compile_and_run_box(source, "Main", &classpath, Some(jdk.as_path()));
    let nullable_diagnostics = common::front_end_diagnostics(
        "fun invalid(box: p.Box<String>?): Int = box.callback()",
        &classpath,
        Some(jdk.as_path()),
    );
    cleanup(&java_dir);

    assert_eq!(result.as_deref(), Some("OKnull"));
    assert_eq!(nullable_diagnostics, [expected_unsafe_call("Box<String>?")]);
}

/// Public and protected Java fields remain writable when a superclass also exposes bean accessors.
#[test]
fn java_instance_field_writes_public_and_protected() {
    run_mixed(
        &[
            (
                "p/Grand.java",
                "package p; public class Grand { protected String prot; protected String accessed; protected int count; }",
            ),
            (
                "p/Base.java",
                "package p; public class Base extends Grand { public String pub; public int publicCount; public String getPub() { return \"getter\"; } public String getProt() { return \"getter\"; } public String getAccessed() { return accessed; } public void setAccessed(String value) { accessed = value; } public int getCount() { return 99; } public int getPublicCount() { return 99; } }",
            ),
        ],
        r#"
class Sub : p.Base() {
    fun setAll() {
        prot = "p"
        this.prot = "q"
        publicCount++
        ++publicCount
        count++
        ++count
    }
    fun readAll(): String = pub + prot + publicCount + count
    fun expressionUpdates(): String {
        publicCount = 1
        count = 1
        val oldPublic = publicCount++
        val newPublic = ++publicCount
        val oldProtected = count++
        val newProtected = ++count
        return "$oldPublic$newPublic$oldProtected$newProtected"
    }
}
fun box(): String {
    val sub = Sub()
    sub.pub = "a"
    sub.setAll()
    sub.publicCount++
    sub.accessed = "z"
    val read = sub.readAll() + sub.accessed
    val expressions = Sub().expressionUpdates()
    return if (read == "aq32z" && expressions == "1313") "OK" else "FAIL:$read:$expressions"
}
"#,
    );
}

/// Java package-private visibility is honored from Kotlin in the SAME package: a package-private
/// class's package-private static member is callable (`UiThreadPriority.adjust()` in intellij's
/// `platform-impl/bootstrap`, called from `ui.kt` in the same package). Kotlin has no
/// package-private keyword, but the compiler maps Java package-private to package-scoped access.
#[test]
fn package_private_java_members_are_accessible_within_the_same_package() {
    run_mixed(
        &[(
            "p/Api.java",
            "package p; public final class Api {\n\
                 String field = \"F\";\n\
                 static String staticField = \"S\";\n\
                 Api() {}\n\
                 String instanceMethod() { return \"I\"; }\n\
                 static String staticMethod() { return \"M\"; }\n\
             }",
        )],
        "package p\n\
         fun box(): String {\n\
             val api = Api()\n\
             api.field = \"A\"\n\
             Api.staticField = \"B\"\n\
             val result = api.field + Api.staticField + api.instanceMethod() + Api.staticMethod()\n\
             return if (result == \"ABIM\") \"OK\" else result\n\
         }\n",
    );
}

#[test]
fn package_private_java_field_does_not_hide_public_method_property() {
    let source = "fun box(): String {\n\
             val values = java.util.HashMap<String, String>()\n\
             values[\"key\"] = \"value\"\n\
             return if (values.size == 1) \"OK\" else values.size.toString()\n\
         }\n";
    assert_eq!(common::checker_diags_with_stdlib(source), Some(Vec::new()));
    let result = common::compile_and_run_with_stdlib(source, "Main")
        .expect("HashMap.size must select the public method property");
    assert_eq!(result, "OK");
}

#[test]
fn package_private_java_static_rejected_cross_package() {
    let diagnostics = mixed_diagnostics(
        &[(
            "p/Helper.java",
            "package p; final class Helper { static void adjust() { } }",
        )],
        "package q\nfun bad() { p.Helper.adjust() }\n",
    )
    .expect("javac");
    assert_eq!(
        diagnostics,
        [
            "cannot access 'class Helper : Any': it is package-private in file.",
            "cannot access 'static fun adjust(): Unit': it is package-private in 'p.Helper'."
        ]
    );
}

#[test]
fn package_private_java_static_field_read_within_same_package() {
    run_mixed(
        &[(
            "p/Pub.java",
            "package p; public class Pub { static int count = 7; }",
        )],
        "package p\n\
         fun box(): String = if (Pub.count + p.Pub.count == 14) \"OK\" else \"FAIL\"\n",
    );
}

/// The circular direction: Java extends a Kotlin class while Kotlin calls the Java class. Both
/// sources enter the production frontend together; its JVM provider publishes Java declaration
/// headers during Pass 1, Kotlin is emitted, and only then does javac compile the real Java body.
#[test]
fn java_extends_kotlin_via_production_source_headers() {
    let kotlin = r#"
open class A {
    open fun name(): String = "FAIL:A"
}

fun box(): String = J().name()
"#;
    let java = "public class J extends A { @Override public String name() { return \"OK\"; } }";
    assert_eq!(run_kotlin_first(kotlin, &[("J", java)]), "OK");
}

/// An annotated package declaration (`package-info.java`) is legal Java (JLS 7.4.1). It declares
/// no type, so the module's other Java headers still publish.
#[test]
fn annotated_package_declaration_publishes_no_header() {
    let kotlin = r#"
package p

fun box(): String = J.ok()
"#;
    let package_info = "@Deprecated\npackage p;\n";
    let java = "package p;\npublic class J { public static String ok() { return \"OK\"; } }\n";
    assert_eq!(
        run_kotlin_first(kotlin, &[("package-info", package_info), ("J", java)]),
        "OK"
    );
}

/// JLS 7.6 permits an empty top-level declaration. It publishes no Java header and does not hide
/// the declarations on either side of it.
#[test]
fn a_stray_top_level_semicolon_declares_no_header() {
    let kotlin = r#"
package p

fun box(): String = J.ok()
"#;
    let java =
        "package p;\n;\npublic class J { public static String ok() { return \"OK\"; } }\n;\n";
    assert_eq!(run_kotlin_first(kotlin, &[("J", java)]), "OK");
}

/// A Java source annotation element declared with a `default` may be omitted where Kotlin applies
/// the annotation. The source header does not evaluate the default; it records only that one exists.
#[test]
fn a_java_source_annotation_element_with_a_default_may_be_omitted() {
    let kotlin = r#"
@Marker(name = "tagged")
class Tagged

@Marker(name = "weighed", weight = 7)
class Weighed

fun box(): String = "OK"
"#;
    let java = "import java.lang.annotation.*;\n\
        @Retention(RetentionPolicy.RUNTIME)\n\
        public @interface Marker { String name(); int weight() default 3; }";
    assert_eq!(run_kotlin_first(kotlin, &[("Marker", java)]), "OK");
}

/// A bounded type variable erases to its leftmost bound (JLS §4.6). The Kotlin call is emitted
/// against the header krusty reads from the Java source, then runs against javac's class, so a
/// header that erased `T` to `Object` fails with `NoSuchMethodError`.
#[test]
fn java_source_headers_erase_type_variables_to_their_bounds() {
    let java = r#"
import java.util.List;

public final class JUtil<N extends Number> {
    public N number;
    public JUtil(N number) { this.number = number; }
    public N get() { return number; }
    public static <T extends Comparable<T>> T max(List<T> xs) {
        T best = xs.get(0);
        for (T x : xs) if (x.compareTo(best) > 0) best = x;
        return best;
    }
    public static <T extends Comparable<? super T>> T[] same(T[] xs) { return xs; }
    public static <A, B extends A> B pick(A a, B b) { return b; }
    public static <E extends CharSequence & Comparable<E>> E first(E e) { return e; }
}
"#;
    let kotlin = r#"
fun box(): String {
    val ints = JUtil<Int>(40)
    val biggest: Int = JUtil.max(listOf(1, 2, 0))
    val total = ints.get() + ints.number + biggest
    val word = JUtil.max(listOf("K", "O")) + JUtil.same(arrayOf("K"))[0]
    val picked = JUtil.pick<Any, String>(1, "!") + JUtil.first("?")
    return if (total == 82 && word == "OK" && picked == "!?") "OK" else "FAIL: $total $word $picked"
}
"#;
    assert_eq!(run_kotlin_first(kotlin, &[("JUtil", java)]), "OK");
}

/// A non-static Java member class inherits its enclosing class's type-variable scope. This runs
/// Kotlin emitted from the source stub against javac's real nested class, so losing the enclosing
/// bound changes `Cell.get` from `Number` to `Object` and fails at linkage.
#[test]
fn java_member_class_headers_inherit_enclosing_type_variable_bounds() {
    let java = r#"
public final class Tray<T extends Number> {
    public final class Cell<U extends T> {
        private final U value;
        public Cell(U value) { this.value = value; }
        public U get() { return value; }
    }
    public Cell<T> cell(T value) { return new Cell<>(value); }
}
"#;
    let kotlin = r#"
fun box(): String {
    val value = Tray<Int>().cell(42).get()
    return if (value == 42) "OK" else "FAIL: $value"
}
"#;
    assert_eq!(run_kotlin_first(kotlin, &[("Tray", java)]), "OK");
}

/// Kotlin-first mixed compilation, as a build tool runs it: the Kotlin and Java sources enter the
/// production frontend together, whose JVM provider publishes Java declaration headers during
/// Pass 1; Kotlin is emitted, only then does javac compile the real Java against krusty's output,
/// and `box()` runs with the real classes only.
fn run_kotlin_first(kotlin: &str, java: &[(&str, &str)]) -> String {
    let jdk = common::jdk_modules();
    let jars = common::classpath_jars_for(kotlin);
    let mut cp_paths = jars.clone();
    cp_paths.push(jdk.clone());
    let classpath = std::sync::Arc::new(krusty::jvm::classpath::Classpath::new(cp_paths));
    let mut inputs = vec![krusty::source::SourceInput::kotlin(kotlin).with_file_stem("Main")];
    let mut stems = vec!["Main".to_string()];
    for (stem, source) in java {
        inputs.push(krusty::source::SourceInput::java(source).with_file_stem(stem));
        stems.push(stem.to_string());
    }
    let mut diagnostics = krusty::diag::DiagSink::new();
    let analysis = krusty::frontend::analyze_source_set_in_and_prepare(
        &inputs,
        krusty::frontend::PlatformProvider::jvm(Box::new(
            krusty::jvm::jvm_libraries::JvmLibraries::new(classpath.clone())
                .expect("JVM provider initialization"),
        )),
        &krusty::features::Session::from(krusty::features::LangFeatures::from_environment()),
        |files, symbols| krusty::jvm::prepare_module_symbols(files, &stems, symbols),
        &mut diagnostics,
    );
    let outputs = krusty::compiler::emit_analyzed(
        analysis,
        &stems,
        &krusty_jvm::JvmBackend::new(classpath),
        &mut diagnostics,
    );
    assert!(
        !diagnostics.has_errors(),
        "mixed-source production frontend rejected the sources: {:?}",
        diagnostics
            .diags
            .iter()
            .map(|diagnostic| diagnostic.message(krusty::diag::DiagnosticNames::Hidden))
            .collect::<Vec<_>>()
    );
    let kotlin_classes = outputs
        .into_iter()
        .filter_map(|(path, bytes)| {
            path.strip_suffix(".class")
                .map(|name| (name.to_string(), bytes))
        })
        .collect::<Vec<_>>();

    let root = common::scratch_dir().expect("scratch directory");
    let kotlindir = root.join("kotlin");

    // Real javac sees krusty's output; provider-owned Java headers never reach the runtime.
    for (name, bytes) in &kotlin_classes {
        let p = kotlindir.join(format!("{name}.class"));
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(&p, bytes).unwrap();
    }
    let mut javac_cp = jars.clone();
    javac_cp.push(kotlindir.clone());
    let java_sources = java
        .iter()
        .map(|(stem, source)| (format!("{stem}.java"), source.to_string()))
        .collect::<Vec<_>>();
    let Some((javadir, java_classes)) = common::javac_compile(&java_sources, &javac_cp) else {
        let _ = std::fs::remove_dir_all(&root);
        panic!("javac should compile the Java sources against krusty's output");
    };
    cleanup(&javadir);
    let _ = std::fs::remove_dir_all(&root);

    // Run with the real classes only.
    let mut classes = kotlin_classes;
    classes.extend(java_classes);
    let box_class = common::find_box_class(&classes).expect("box() class");
    common::run_box(&classes, &box_class, &jars).expect("box run")
}

#[test]
fn java_source_constants_resolve_across_kotlin_file_class_names() {
    let sources = [
        (
            "Main.kt",
            r#"@file:Label(Names.FACADE)

package p

@Target(AnnotationTarget.FILE)
annotation class Label(val value: String)

const val START = 3
const val FINISH = Edges.FROM_RENAMED_FACADE + Edges.SIMPLE_CHAIN + Edges.EXPLICIT_JAVA

fun readRuntime(): Int = Edges.RUNTIME
fun readShadowed(): Int = Shadowed.RUNTIME
fun readInherited(): Int = Inherited.RUNTIME
fun readEnclosing(): Int = Shadowed.Nested.RUNTIME
fun readImported(): Int = Imported.RUNTIME
fun readWildcardImported(): Int = WildcardImported.RUNTIME
"#,
        ),
        (
            "Renamed.kt",
            r#"@file:JvmName("Custom")

package p

const val MID = Edges.FROM_DEFAULT_FACADE + 4
"#,
        ),
        (
            "p/Edges.java",
            r#"package p;

import q.*;

public class Edges {
    public static final int FROM_DEFAULT_FACADE = MainKt.START;
    public static final int SIMPLE_CHAIN = FROM_DEFAULT_FACADE;
    public static final int EXPLICIT_JAVA = q.MainKt.START;
    public static final int FROM_RENAMED_FACADE = Custom.MID;
    public static int MUTABLE = 17;
    public static final int RUNTIME = MUTABLE;
}
"#,
        ),
        (
            "q/MainKt.java",
            r#"package q;

public class MainKt {
    public static final int START = 99;
}
"#,
        ),
        (
            "p/Names.java",
            r#"package p;

public class Names {
    public static final String NAME = "MainKt";
    public static final String FACADE = NAME;
}
"#,
        ),
        (
            "p/Shadowed.java",
            r#"package p;

public class Shadowed {
    public static final class Holder {
        public final int MID = 19;
    }
    public static final Holder Custom = new Holder();
    public static final int RUNTIME = Custom.MID;
    public static final class Nested {
        public static final int RUNTIME = Custom.MID;
    }
}
"#,
        ),
        (
            "p/Inherited.java",
            r#"package p;

public class Inherited extends Shadowed {
    public static final int RUNTIME = Custom.MID;
}
"#,
        ),
        (
            "p/Imported.java",
            r#"package p;

import static p.Shadowed.Custom;

public class Imported {
    public static final int RUNTIME = Custom.MID;
}
"#,
        ),
        (
            "p/WildcardImported.java",
            r#"package p;

import static p.Shadowed.*;

public class WildcardImported {
    public static final int RUNTIME = Custom.MID;
}
"#,
        ),
        ("Root.kt", "const val START = 5"),
        ("ReadRoot.kt", "const val RESULT = RootEdges.VALUE"),
        (
            "RootEdges.java",
            r#"import q.*;

public class RootEdges {
    public static final int VALUE = RootKt.START;
}
"#,
        ),
        (
            "q/RootKt.java",
            r#"package q;

public class RootKt {
    public static final int START = 99;
}
"#,
        ),
    ];
    let classes = common::classes_against_kotlinc_module(&sources);
    let differences = classes.differences();
    assert!(differences.is_empty(), "{}", differences.join("\n\n"));
}

/// Same-package Kotlin classifiers and Kotlin file facade names reserve their simple names
/// against Java wildcard and `java.lang.*` imports during Java constant-link resolution, while
/// a Java-constant-backed `@file:JvmName` in a file with zero Kotlin `const val`s still lets
/// non-shadowed wildcard Java constant links finish.
#[test]
fn java_source_constants_respect_classifier_shadowing_empty_facades_and_deferred_jvm_name() {
    let sources = [
        (
            "Classifiers.kt",
            r#"package p

object Foo {
    @JvmField
    val X = 1
}

object Integer {
    @JvmField
    val MAX_VALUE = 1
}
"#,
        ),
        (
            "EmptyFacade.kt",
            r#"package p

class EmptyFacade
"#,
        ),
        (
            "DeferredLayout.kt",
            r#"@file:JvmName(Names.FACADE)

package p

fun readWildcard(): Int = Edges.WILDCARD
fun readFromEmptyFacade(): Int = Edges.FROM_EMPTY_FACADE
fun readFoo(): Int = Edges.FROM_FOO
fun readInteger(): Int = Edges.FROM_INTEGER
"#,
        ),
        (
            "p/Names.java",
            r#"package p;

public class Names {
    public static final String NAME = "CustomLayout";
    public static final String FACADE = NAME;
}
"#,
        ),
        (
            "p/Edges.java",
            r#"package p;

import q.*;

public class Edges {
    public static final int FROM_FOO = Foo.X;
    public static final int FROM_INTEGER = Integer.MAX_VALUE;
    public static final int FROM_EMPTY_FACADE = EmptyFacadeKt.Z;
    public static final int WILDCARD = Other.Y;
}
"#,
        ),
        (
            "q/Foo.java",
            r#"package q;

public class Foo {
    public static final int X = 2;
}
"#,
        ),
        (
            "q/EmptyFacadeKt.java",
            r#"package q;

public class EmptyFacadeKt {
    public static final int Z = 7;
}
"#,
        ),
        (
            "q/Other.java",
            r#"package q;

public class Other {
    public static final int Y = 42;
}
"#,
        ),
    ];
    let settings = krusty::language_settings::LanguageSettings::for_release(
        krusty::kotlin_version::environment_release(),
        krusty::language_version::LanguageVersion::V2_4,
        None,
        &[],
    )
    .expect("Kotlin 2.4 language settings");
    let classes = common::classes_against_kotlinc_module_with_settings(&sources, &settings);
    let differences = classes.differences();
    assert!(differences.is_empty(), "{}", differences.join("\n\n"));
}

/// A Java `static final` initializer is a constant expression (JLS §15.29), not only a literal or a
/// field name: operators, casts, string concatenation and conditionals over Java fields and Kotlin
/// object, companion and top-level constants fold into the field's `ConstantValue`, and Kotlin reads
/// of the field inline the folded value exactly as kotlinc does.
#[test]
fn java_source_constant_expressions_fold_over_java_and_kotlin_constants() {
    let sources = [
        (
            "Main.kt",
            r#"package p

class Foo { companion object { const val FOO = 1 } }
object Holder { const val H = 6 }
const val TOP = 5

const val BAZ = Bar.BAR + 1
const val MASKED: Int = Bar.MASKED
const val WIDE: Long = Bar.WIDE
const val FLAG: Boolean = Bar.FLAG
const val LETTER: Char = Bar.LETTER
const val HALF: Double = Bar.HALF
const val SHIFTED: Int = Bar.SHIFTED
const val SELECTED: Byte = Bar.SELECTED
const val STRING_EQ: Boolean = Bar.STRING_EQ
const val STRING_NE: Boolean = Bar.STRING_NE
const val STRING_EQ_FALSE: Boolean = Bar.STRING_EQ_FALSE
const val STRING_JOINED_EQ: Boolean = Bar.STRING_JOINED_EQ
const val PLAIN: String = Bar.PLAIN
const val INFERRED = Bar.PLAIN
const val INFERRED_TEXT = Bar.TEXT
const val TEXT_CONST: String = Bar.TEXT
const val JOINED_CONST: String = Bar.JOINED

fun readRuntime(): Int = Bar.NOT_CONSTANT
fun text(): String = Bar.TEXT
fun joined(): String = Bar.JOINED
fun plain(): String = Bar.PLAIN
"#,
        ),
        (
            "p/Bar.java",
            r#"package p;

public class Bar {
    public static final int BAR = Foo.FOO + 1;
    public static final String PLAIN = "plain";
    public static final int MASKED = (BAR << 3) | 0x7;
    public static final long WIDE = (long) BAR * 1_000_000_000L;
    public static final String TEXT = "n=" + BAR + ',' + (BAR > 1 ? "big" : "small") + 1.5f;
    public static final boolean FLAG = BAR >= 2 && !(Holder.H == 7) && p.MainKt.TOP != 0;
    public static final char LETTER = (char) ('a' + BAR);
    public static final double HALF = BAR / 4.0;
    public static final int SHIFTED = -1 >>> 28;
    public static final String JOINED = "a" + "b" + (1 + 2);
    public static final byte SELECTED = (byte) (BAR == 2 ? 200 : 100);
    public static final boolean STRING_EQ = "a" == "a";
    public static final boolean STRING_NE = "a" != "b";
    public static final boolean STRING_EQ_FALSE = "a" == "b";
    public static final boolean STRING_JOINED_EQ = ("a" + "b") == "ab";
    public static int RUNTIME = 3;
    public static final int NOT_CONSTANT = RUNTIME + 1;
}
"#,
        ),
    ];
    let classes = common::classes_against_kotlinc_module(&sources);
    let differences = classes.differences();
    assert!(differences.is_empty(), "{}", differences.join("\n\n"));
}

/// One Java source naming a type absent from the classpath (an unbuilt dependency module, a library
/// that was never downloaded) must not withdraw the module's other Java declarations, nor its own
/// resolvable members. kotlinc compiles the Kotlin against both Java sources without a diagnostic;
/// withdrawing every header instead made each Kotlin reference into the module's Java unresolved.
#[test]
fn an_unresolved_type_in_one_java_source_keeps_the_module_java_headers() {
    let sources = [
        (
            "p/Good.java",
            "package p;\npublic class Good { public static String ok() { return \"O\"; } }\n",
        ),
        (
            "p/Partial.java",
            "package p;\nimport missing.dependency.Absent;\npublic class Partial {\n    \
             public static String name() { return \"K\"; }\n    \
             public static Absent absent() { return null; }\n}\n",
        ),
        (
            "Main.kt",
            "package p\n\nfun box(): String = Good.ok() + Partial.name()\n",
        ),
    ];
    let result = common::compiler_diagnostics(&sources, &[common::stdlib_jar()]);
    let texts = sources.map(|(_, text)| text);
    assert_eq!(result.krusty_code, result.reference_code);
    assert_eq!(result.reference_code, 0, "{}", result.reference_stderr);
    assert_eq!(
        diagnostic_ledger(&result.reference_stderr, &texts),
        Vec::<String>::new()
    );
    assert_eq!(
        diagnostic_ledger(&result.krusty_stderr, &texts),
        Vec::<String>::new()
    );
    assert_stdout_has_no_errors(&result.krusty_stdout, &texts);
}

/// Java sources whose declarations name `Absent`, which nothing provides. kotlinc's Java model keeps
/// the unresolved type under its written name, so each Kotlin use of a declaration naming it reports
/// the missing class, and a healthy member of the same class does not.
const UNRESOLVED_JAVA_SOURCES: [(&str, &str); 3] = [
    (
        "p/Partial.java",
        "package p;\nimport missing.dependency.Absent;\npublic class Partial {\n    \
         public static String name() { return \"K\"; }\n    \
         public static Absent absent() { return null; }\n    \
         public static void take(Absent value) {}\n    \
         public static <T extends Absent> T bounded() { return null; }\n    \
         public static java.util.List<Absent> list() { return null; }\n    \
         public static Absent FIELD = null;\n    \
         public static Absent[] array() { return null; }\n    \
         public static java.util.List<Absent> generic() { return null; }\n}\n",
    ),
    (
        "p/Derived.java",
        "package p;\nimport missing.dependency.Absent;\npublic class Derived extends Absent {\n    \
         public static String ok() { return \"O\"; }\n}\n",
    ),
    (
        "p/Healthy.java",
        "package p;\npublic class Healthy { public static String ok() { return \"O\"; } }\n",
    ),
];

const UNRESOLVED_JAVA_USES: &str = "package p\n\n\
     fun healthy() = Healthy.ok() + Partial.name()\n\
     fun returned() = Partial.absent()\n\
     fun parameter() = Partial.take(null)\n\
     fun bound() { Partial.bounded<Nothing>() }\n\
     fun argument() = Partial.list()\n\
     fun field() = Partial.FIELD\n\
     fun through() = Derived.ok()\n\
     fun constructed() = Derived()\n\
     class Inheriting : Derived()\n\
     fun indexedArray() = Partial.array()[0]\n\
     fun indexedGeneric() = Partial.generic()[0]\n\
     fun mismatch() = Partial.take(Any())\n\
     fun boundCall() = Partial.bounded(Any())\n";

/// A Kotlin use of a Java source declaration that names an unresolved type reports exactly what
/// kotlinc reports: the missing class at a return, parameter, type argument, field, index, or
/// rejected argument, nothing at a type-parameter bound, and the missing supertype through and
/// below a class that inherits it. The constructor diagnostic follows the default eager check.
/// `bounded(Any())` keeps the ordinary inference diagnostics.
/// Healthy members of the same classes stay usable.
#[test]
fn uses_of_unresolved_java_source_types_report_kotlincs_diagnostics() {
    let mut sources = UNRESOLVED_JAVA_SOURCES.to_vec();
    sources.push(("Main.kt", UNRESOLVED_JAVA_USES));
    let result = common::compiler_diagnostics(&sources, &[common::stdlib_jar()]);
    let texts = source_texts(&sources);
    assert_same_diagnostic_ledger(&result, &texts, &unresolved_java_use_ledger("Absent"));
}

/// The same uses through class files compiled against a dependency that is absent: kotlinc names
/// the missing class by its full name here, because the class file records it. The rendered bound
/// of `bounded` stays the simple name kotlinc prints.
#[test]
fn uses_of_classfile_signatures_naming_an_absent_class_report_kotlincs_diagnostics() {
    let mut java = UNRESOLVED_JAVA_SOURCES
        .iter()
        .map(|(path, text)| (path.to_string(), text.to_string()))
        .collect::<Vec<_>>();
    java.push((
        "missing/dependency/Absent.java".to_string(),
        "package missing.dependency;\npublic class Absent {}\n".to_string(),
    ));
    let Some((classes, _)) = common::javac_compile(&java, &[]) else {
        eprintln!("skipping: JDK unavailable");
        return;
    };
    std::fs::remove_file(classes.join("missing/dependency/Absent.class"))
        .expect("javac emitted the dependency class");
    let kotlin = [("Main.kt", UNRESOLVED_JAVA_USES)];
    let result = common::compiler_diagnostics(&kotlin, &[common::stdlib_jar(), classes.clone()]);
    cleanup(&classes);
    let class = "missing.dependency.Absent";
    let mut expected = unresolved_java_use_ledger(class);
    let bound = expected
        .last_mut()
        .expect("the bound call is the last diagnostic");
    *bound = bound.replace(&format!("<T : {class}!>"), "<T : Absent!>");
    assert_same_diagnostic_ledger(&result, &[UNRESOLVED_JAVA_USES], &expected);
}

fn source_texts<'a>(sources: &'a [(&str, &str)]) -> Vec<&'a str> {
    sources.iter().map(|(_, text)| *text).collect()
}

fn unresolved_java_use_ledger(class: &str) -> Vec<String> {
    let missing = format!(
        "cannot access class '{class}'. Check your module classpath for missing or conflicting dependencies."
    );
    let supertype = |owner: &str| {
        format!(
            "cannot access '{class}' which is a supertype of '{owner}'. Check your module classpath for missing or conflicting dependencies."
        )
    };
    let at = |line, column, message: &str| format!("Main.kt:{line}:{column}: error: {message}");
    let release = krusty::kotlin_version::environment_release();
    let eager_check = krusty::features::LangFeatures::for_release_default(release)
        .has("AllowEagerSupertypeAccessibilityChecks");
    let mut expected = vec![
        at(4, 26, &missing),
        at(5, 27, &missing),
        at(7, 26, &missing),
        at(8, 23, &missing),
        at(9, 25, &supertype("p.Derived")),
        at(11, 1, &supertype("p.Inheriting")),
        at(12, 22, &missing),
        at(12, 30, &missing),
        at(13, 24, &missing),
        at(13, 32, &missing),
        at(14, 26, &missing),
        at(
            14,
            31,
            &format!("argument type mismatch: actual type is 'Any', but '{class}!' was expected."),
        ),
        at(
            15,
            27,
            "cannot infer type for type parameter 'T'. Specify it explicitly.",
        ),
        at(
            15,
            35,
            &format!("too many arguments for 'static fun <T : {class}!> bounded(): T!'."),
        ),
    ];
    if eager_check {
        expected.insert(5, at(10, 21, &supertype("p.Derived")));
    }
    expected
}

fn assert_same_diagnostic_ledger(
    result: &common::CompilerDiagnosticResult,
    sources: &[&str],
    expected: &[String],
) {
    let reference = diagnostic_ledger(&result.reference_stderr, sources);
    let krusty = diagnostic_ledger(&result.krusty_stderr, sources);
    assert_eq!(result.krusty_code, result.reference_code);
    assert_eq!(result.reference_code, 1, "{}", result.reference_stderr);
    assert_eq!(reference, expected, "kotlinc ledger:\n{reference:#?}");
    assert_eq!(krusty, reference, "krusty ledger:\n{krusty:#?}");
    assert_stdout_has_no_errors(&result.krusty_stdout, sources);
}

fn assert_stdout_has_no_errors(stdout: &str, sources: &[&str]) {
    let errors = diagnostic_ledger(stdout, sources)
        .into_iter()
        .filter(|entry| entry.contains(": error:") || entry.starts_with("error:"))
        .collect::<Vec<_>>();
    assert_eq!(errors, Vec::<String>::new(), "stdout contained errors");
}

/// Ordered diagnostic ledger. Located diagnostics keep message continuations. A following source
/// line and its caret are the compiler's excerpt, not part of the message. A module diagnostic
/// (`error: …` with no location) is its own entry.
fn diagnostic_ledger(output: &str, sources: &[&str]) -> Vec<String> {
    let source_lines = sources
        .iter()
        .flat_map(|source| source.lines())
        .collect::<std::collections::HashSet<_>>();
    let mut ledger = Vec::new();
    let mut lines = output.lines().peekable();
    while let Some(line) = lines.next() {
        if let Some(header) = located_diagnostic(line) {
            let mut entry = header;
            while let Some(next) = lines.peek().copied() {
                if located_diagnostic(next).is_some()
                    || module_diagnostic(next).is_some()
                    || source_lines.contains(next)
                    || is_caret_line(next)
                    || next.starts_with("krusty:")
                {
                    break;
                }
                entry.push('\n');
                entry.push_str(lines.next().expect("peeked continuation"));
            }
            if lines.peek().is_some_and(|next| source_lines.contains(next)) {
                lines.next();
            }
            if lines.peek().is_some_and(|next| is_caret_line(next)) {
                lines.next();
            }
            ledger.push(entry);
        } else if let Some(module) = module_diagnostic(line) {
            ledger.push(module);
        }
    }
    ledger
}

fn located_diagnostic(line: &str) -> Option<String> {
    let (location, severity, message) =
        ["error", "warning", "info"].iter().find_map(|severity| {
            let (location, message) = line.split_once(&format!(": {severity}: "))?;
            Some((location, *severity, message))
        })?;
    let mut fields = location.rsplitn(3, ':');
    let column = fields.next()?.parse::<usize>().ok()?;
    let line_no = fields.next()?.parse::<usize>().ok()?;
    let file = std::path::Path::new(fields.next()?).file_name()?.to_str()?;
    Some(format!("{file}:{line_no}:{column}: {severity}: {message}"))
}

fn module_diagnostic(line: &str) -> Option<String> {
    ["error", "warning", "info"].iter().find_map(|severity| {
        let message = line.strip_prefix(&format!("{severity}: "))?;
        Some(format!("{severity}: {message}"))
    })
}

fn is_caret_line(line: &str) -> bool {
    let trimmed = line.trim();
    !trimmed.is_empty() && trimmed.bytes().all(|byte| byte == b'^')
}

/// A continuation that is neither a source excerpt nor a caret stays in the ledger, and a module
/// diagnostic is not discarded for lack of a location.
#[test]
fn diagnostic_ledger_keeps_continuations_and_module_errors() {
    let output = "\
Main.kt:1:1: error: first\n\
the detail continues\n\
fun shown() = 1\n\
^\n\
error: the module itself failed\n\
Main.kt:2:1: warning: noted\n";
    let sources = ["fun shown() = 1\nfun other() = 2\n"];
    assert_eq!(
        diagnostic_ledger(output, &sources),
        vec![
            "Main.kt:1:1: error: first\nthe detail continues".to_string(),
            "error: the module itself failed".to_string(),
            "Main.kt:2:1: warning: noted".to_string(),
        ]
    );
}

/// A none-applicable overload family has no resolved callee. `take(Absent)` beside `take(String)`
/// does not add a missing class to the rejection: kotlinc lists both candidates and their argument
/// mismatches, and nothing else.
#[test]
fn a_rejected_overload_naming_a_missing_class_is_not_a_resolved_callee() {
    let sources = [
        (
            "p/Partial.java",
            "package p;\nimport missing.dependency.Absent;\npublic class Partial {\n    \
             public static void take(Absent v) {}\n    \
             public static void take(String v) {}\n}\n",
        ),
        ("Use.kt", "package p\nfun use() = Partial.take(Any())\n"),
    ];
    let result = common::compiler_diagnostics(&sources, &[common::stdlib_jar()]);
    // Captured from kotlinc 2.4.21. The family has no resolved callee, so neither ledger names a
    // missing class. Krusty still rejects the static as unresolved rather than listing each
    // candidate's argument mismatch.
    assert_exact_compiler_ledgers(
        &result,
        &source_texts(&sources),
        1,
        1,
        &["\
Use.kt:2:21: error: none of the following candidates is applicable:

static fun take(v: Absent!): Unit:
  Argument type mismatch: actual type is 'Any', but 'Absent!' was expected.

static fun take(v: String!): Unit:
  Argument type mismatch: actual type is 'Any', but 'String!' was expected."],
        &["Use.kt:2:13: error: unresolved Java static 'Partial.take' for given argument types"],
    );
}

/// A root-package class spelled the same as an unresolved import, or as an ambiguous inherited
/// member type, does not satisfy that reference. kotlinc binds the root class and reports nothing;
/// the reference here stays unresolved evidence, so each program's ledger is its own.
#[test]
fn a_root_package_class_does_not_satisfy_unresolved_or_ambiguous_java_types() {
    let unresolved = [
        (
            "Absent.java",
            "public class Absent { public String token() { return \"root\"; } }\n",
        ),
        (
            "p/Partial.java",
            "package p;\nimport missing.dependency.Absent;\n\
             public class Partial { public Absent absent() { return null; } }\n",
        ),
        (
            "Use.kt",
            "package p\nfun use() = Partial().absent().token()\n",
        ),
    ];
    let unresolved_result = common::compiler_diagnostics(&unresolved, &[common::stdlib_jar()]);
    assert_exact_compiler_ledgers(
        &unresolved_result,
        &source_texts(&unresolved),
        0,
        1,
        &[],
        &[
            "Use.kt:2:23: error: cannot access class 'Absent'. Check your module classpath for missing or conflicting dependencies.",
            "Use.kt:2:32: error: unresolved reference 'token' on receiver of type 'Absent'.",
        ],
    );

    let ambiguous = [
        (
            "Item.java",
            "public class Item { public String root() { return \"r\"; } }\n",
        ),
        (
            "lib/A.java",
            "package lib;\npublic interface A { interface Item { String root(); } }\n",
        ),
        (
            "lib/B.java",
            "package lib;\npublic interface B { interface Item { String other(); } }\n",
        ),
        (
            "p/Both.java",
            "package p;\npublic abstract class Both implements lib.A, lib.B {\n    \
             public abstract Item item();\n}\n",
        ),
        ("ItemUse.kt", "fun use(b: p.Both) = b.item().root()\n"),
    ];
    let ambiguous_result = common::compiler_diagnostics(&ambiguous, &[common::stdlib_jar()]);
    assert_exact_compiler_ledgers(
        &ambiguous_result,
        &source_texts(&ambiguous),
        0,
        1,
        &[],
        &[
            "ItemUse.kt:1:24: error: cannot access class 'Item'. Check your module classpath for missing or conflicting dependencies.",
            "ItemUse.kt:1:31: error: unresolved reference 'root' on receiver of type 'Item'.",
        ],
    );
}

/// Each compiler's complete ordered ledger and exit status. The lists are independent, so a case
/// the compilers answer differently still pins both, including an empty ledger.
fn assert_exact_compiler_ledgers(
    result: &common::CompilerDiagnosticResult,
    sources: &[&str],
    reference_code: i32,
    krusty_code: i32,
    reference: &[&str],
    krusty: &[&str],
) {
    let owned = |entries: &[&str]| {
        entries
            .iter()
            .map(|entry| entry.to_string())
            .collect::<Vec<_>>()
    };
    assert_eq!(
        result.reference_code, reference_code,
        "kotlinc exit\n{}",
        result.reference_stderr
    );
    assert_eq!(
        result.krusty_code, krusty_code,
        "krusty exit\n{}",
        result.krusty_stderr
    );
    assert_eq!(
        diagnostic_ledger(&result.reference_stderr, sources),
        owned(reference),
        "kotlinc ledger:\n{}",
        result.reference_stderr
    );
    assert_eq!(
        diagnostic_ledger(&result.krusty_stderr, sources),
        owned(krusty),
        "krusty ledger:\n{}",
        result.krusty_stderr
    );
    assert_stdout_has_no_errors(&result.krusty_stdout, sources);
}

#[test]
fn kotlin_covariant_supertype_is_invariant_in_a_java_class_header() {
    let kotlin = r#"
        open class A<T> : Collection<T> {
            override val size: Int get() = 0
            override fun contains(element: T): Boolean = false
            override fun containsAll(elements: Collection<T>): Boolean = false
            override fun isEmpty(): Boolean = true
            override fun iterator(): Iterator<T> = emptyList<T>().iterator()
        }

        interface L<E> : List<E>
    "#;
    let Some(kotlin_classes) = common::compile_lib("java_invariant_supertype", kotlin) else {
        return;
    };
    let java = r#"
        public abstract class B<E> extends A<E> implements L<E> {
            public void insert(E value) { add(0, value); }
        }
    "#;
    let result = common::javac_compile(
        &[("B.java".to_string(), java.to_string())],
        &[kotlin_classes, common::stdlib_jar()],
    );
    assert!(result.is_some(), "javac must see L<E> as java.util.List<E>");
}

/// The `// MODULE:` chaining shape with a Java file in the DEPENDENCY module: `lib` is a Java
/// class plus Kotlin that uses it, `main` is Kotlin `box()` against lib's emitted dir on the
/// classpath — the same javac-first, dir-chaining flow `compile_module_test` performs per module.
#[test]
fn module_dependency_with_java_source() {
    let jdk = common::jdk_modules();
    let jars = common::classpath_jars_for("");
    // Module `lib`: J.java + lib.kt (Kotlin wrapping the Java class).
    let Some((javadir, java_classes)) = common::javac_compile(
        &[(
            "J.java".to_string(),
            "public class J { public static String part() { return \"O\"; } }".to_string(),
        )],
        &jars,
    ) else {
        eprintln!("skipping: JDK unavailable");
        return;
    };
    let mut libcp = jars.clone();
    libcp.push(javadir.clone());
    let lib_kotlin = common::compile_in_process(
        "class A { fun part(): String = J.part() + \"K\" }",
        "Lib",
        &libcp,
        Some(jdk.as_path()),
    )
    .expect("lib kotlin compiles against the javac dir");
    // Write lib's FULL output (kotlin + java classes) to one dir — the chained module classpath.
    let root = std::env::temp_dir().join(format!("krusty_modjava_e2e_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let libdir = root.join("lib");
    for (name, bytes) in lib_kotlin.iter().chain(java_classes.iter()) {
        let p = libdir.join(format!("{name}.class"));
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(&p, bytes).unwrap();
    }
    if let Some(jroot) = javadir.parent() {
        let _ = std::fs::remove_dir_all(jroot);
    }
    // Module `main`: box() against lib's dir.
    let mut maincp = jars.clone();
    maincp.push(libdir);
    let main_classes = common::compile_in_process(
        "fun box(): String = A().part()",
        "MainKt",
        &maincp,
        Some(jdk.as_path()),
    )
    .expect("main compiles against lib's emitted dir");
    let mut classes = lib_kotlin;
    classes.extend(java_classes);
    classes.extend(main_classes);
    let _ = std::fs::remove_dir_all(&root);
    let box_class = common::find_box_class(&classes).expect("box class");
    let got = common::run_box(&classes, &box_class, &jars).expect("box run");
    assert_eq!(got, "OK");
}

/// Kotlin `box()` calling a static method on a javac-compiled Java class (the
/// `constants/numberLiteralCoercionToInferredType.kt` shape, minus the K2-ignored parts).
#[test]
fn kotlin_calls_java_static() {
    run_mixed(
        &[(
            "J.java",
            "public class J { public static String greet() { return \"OK\"; } }",
        )],
        "fun box(): String = J.greet()",
    );
}

/// Kotlin class extending a javac-compiled Java base and overriding its method (the
/// `fakeOverride/kt40180.kt` shape).
#[test]
fn kotlin_extends_java_base() {
    run_mixed(
        &[(
            "Base.java",
            "public class Base { public String foo(String s) { return \"FAIL:base\"; } }",
        )],
        r#"
class Derived : Base() {
    override fun foo(s: String): String = s
}

fun box(): String = Derived().foo("OK")
"#,
    );
}

#[test]
fn nullable_value_reaches_unannotated_java_parameters() {
    run_mixed(
        &[
            (
                "PlatformBase.java",
                r#"
public class PlatformBase {
    public String normalize(String value) {
        return value == null ? "OK" : value;
    }
    public static String normalizeStatic(String value) {
        return value == null ? "OK" : value;
    }
}
"#,
            ),
            (
                "PlatformContainer.java",
                r#"
public class PlatformContainer {
    public static class Value {
        private final String value;

        public Value(String value) {
            this.value = value;
        }

        public String normalize() {
            return value == null ? "OK" : value;
        }
    }
}
"#,
            ),
        ],
        r#"
class PlatformDerived : PlatformBase() {
    fun normalizeNullable(value: String?): String {
        val inherited = super.normalize(value)
        val direct = PlatformBase.normalizeStatic(value)
        val literal = PlatformBase.normalizeStatic(null)
        val constructed = PlatformContainer.Value(value).normalize()
        return if (inherited == "OK" && direct == "OK" && literal == "OK" && constructed == "OK") "OK" else "fail"
    }
}

fun box(): String = PlatformDerived().normalizeNullable(null)
"#,
    );
}

#[test]
fn java_parameter_annotations_control_nullable_arguments() {
    let java = [
        (
            "NotNull.java",
            r#"
package org.jetbrains.annotations;
import java.lang.annotation.*;
@Target(ElementType.PARAMETER)
@Retention(RetentionPolicy.CLASS)
public @interface NotNull {}
"#,
        ),
        (
            "Nullable.java",
            r#"
package org.jetbrains.annotations;
import java.lang.annotation.*;
@Target(ElementType.PARAMETER)
@Retention(RetentionPolicy.CLASS)
public @interface Nullable {}
"#,
        ),
        (
            "PlatformApi.java",
            r#"
import org.jetbrains.annotations.*;
public class PlatformApi {
    public static void required(@NotNull String value) {}
    public static void optional(@Nullable String value) {}
}
"#,
        ),
    ];
    let Some(diagnostics) = mixed_diagnostics(
        &java,
        r#"
fun call(value: String?) {
    PlatformApi.optional(value)
    PlatformApi.required(value)
}
"#,
    ) else {
        return;
    };

    // kotlinc 2.4.20 resolves the call to `required` and reports the argument, not the static.
    assert_eq!(
        diagnostics,
        ["argument type mismatch: actual type is 'String?', but 'String' was expected."]
    );
}

#[test]
fn java_constant_field_keeps_its_explicit_nullable_annotation() {
    let java = [
        (
            "org/jetbrains/annotations/Nullable.java",
            r#"
package org.jetbrains.annotations;
import java.lang.annotation.*;
@Target(ElementType.FIELD)
@Retention(RetentionPolicy.CLASS)
public @interface Nullable {}
"#,
        ),
        (
            "Lib.java",
            r#"
import org.jetbrains.annotations.*;
public class Lib {
    @Nullable public static final String TEXT = "hello";
    public static final String PLAIN = "plain";
}
"#,
        ),
    ];
    let kotlin = "fun annotated(): String = Lib.TEXT\n\
                  fun plain(): String = Lib.PLAIN\n";
    let Some((javadir, _)) = compile_java(&java) else {
        eprintln!("skipping: JDK unavailable");
        return;
    };
    let result = common::compiler_diagnostics(
        &[("Constants.kt", kotlin)],
        &[common::stdlib_jar(), javadir.clone()],
    );
    cleanup(&javadir);
    assert_eq!((result.krusty_code, result.reference_code), (1, 1));
    let mut krusty = errors(&result.krusty_stderr);
    krusty.extend(errors(&result.krusty_stdout));
    let reference = errors(&result.reference_stderr);
    assert_eq!(
        krusty, reference,
        "krusty and kotlinc report the same errors"
    );
    assert_eq!(
        krusty,
        vec![ObservedError {
            file: "Constants.kt".to_string(),
            line: 1,
            column: 27,
            message: "return type mismatch: expected 'String', actual 'String?'.".to_string(),
        }]
    );
}

fn compile_java(java: &[(&str, &str)]) -> Option<common::JavacOutput> {
    let sources = java
        .iter()
        .map(|(name, source)| (name.to_string(), source.to_string()))
        .collect::<Vec<_>>();
    common::javac_compile(&sources, &[])
}

fn mixed_diagnostics(java: &[(&str, &str)], kotlin: &str) -> Option<Vec<String>> {
    let (javadir, _) = compile_java(java)?;
    let jdk = common::jdk_modules();
    let mut classpath = common::classpath_jars_for(kotlin);
    classpath.push(javadir.clone());
    let diagnostics = common::front_end_diagnostics(kotlin, &classpath, Some(jdk.as_path()));
    if let Some(root) = javadir.parent() {
        let _ = std::fs::remove_dir_all(root);
    }
    Some(diagnostics)
}

#[test]
fn inherited_java_sam_target_wins_static_overload_specificity() {
    run_mixed(
        &[(
            "Test.java",
            r#"
public class Test {
    public interface MyRunnable extends Runnable {}
    public static void foo(MyRunnable value) {}
    public static void foo(Runnable value) { throw new AssertionError("less specific"); }
}
"#,
        )],
        r#"
// LANGUAGE: +EliminateAmbiguitiesOnInheritedSamInterfaces
fun box(): String {
    Test.foo {}
    return "OK"
}
"#,
    );
}

/// kotlinc reads `String getIsInstanceType()` as the synthetic property `isInstanceType` (never
/// `instanceType`) and a non-boolean `String isName()` as `isName`. A lowercase `getisLower()`, a
/// getter with a parameter, and a static getter are no synthetic properties. Both compilers must
/// report exactly the same unresolved references.
#[test]
fn java_is_prefixed_getter_spellings_match_kotlinc() {
    let java = [(
        "p/Expr.java",
        "package p; public class Expr { \
         public String getIsInstanceType() { return \"S\"; } \
         public String isName() { return \"N\"; } \
         public String getisLower() { return \"L\"; } \
         public String getIsParam(int x) { return \"P\"; } \
         public static String getIsStatic() { return \"T\"; } }",
    )];
    let kotlin = "fun probe(e: p.Expr): String {\n\
                  \x20   val a: String = e.isInstanceType\n\
                  \x20   val b: String = e.isName\n\
                  \x20   e.instanceType\n\
                  \x20   e.isLower\n\
                  \x20   e.lower\n\
                  \x20   e.isParam\n\
                  \x20   p.Expr.isStatic\n\
                  \x20   return a + b\n\
                  }\n";
    let Some((javadir, _)) = compile_java(&java) else {
        eprintln!("skipping: JDK unavailable");
        return;
    };
    let result = common::compiler_diagnostics(
        &[("Probe.kt", kotlin)],
        &[common::stdlib_jar(), javadir.clone()],
    );
    cleanup(&javadir);
    assert_eq!((result.krusty_code, result.reference_code), (1, 1));
    let unresolved = |line, column, message: &str| ObservedError {
        file: "Probe.kt".to_string(),
        line,
        column,
        message: message.to_string(),
    };
    let expected = vec![
        unresolved(
            4,
            7,
            "unresolved reference 'instanceType' on receiver of type 'Expr'.",
        ),
        unresolved(
            5,
            7,
            "unresolved reference 'isLower' on receiver of type 'Expr'.",
        ),
        unresolved(
            6,
            7,
            "unresolved reference 'lower' on receiver of type 'Expr'.",
        ),
        unresolved(
            7,
            7,
            "unresolved reference 'isParam' on receiver of type 'Expr'.",
        ),
        unresolved(8, 12, "unresolved reference 'isStatic'."),
    ];
    let mut krusty = errors(&result.krusty_stderr);
    krusty.extend(errors(&result.krusty_stdout));
    assert_eq!(krusty, expected);
    assert_eq!(errors(&result.reference_stderr), expected);
}

const ACCESSOR_PAIRS_JAVA: (&str, &str) = (
    "p/Accessors.java",
    "package p; public class Accessors { \
     private String mutable = \"M\"; \
     public boolean isBoth() { return true; } \
     public String getIsBoth() { return \"G\"; } \
     public String isWritableBoth() { return mutable; } \
     public void setWritableBoth(String value) { mutable = value; } \
     public String getIsWritableBoth() { return mutable; } \
     public void setIsWritableBoth(String value) { mutable = value; } \
     public String getIsMutable() { return mutable; } \
     public void setIsMutable(String value) { mutable = value; } \
     public String getIsPlain() { return \"Q\"; } \
     public void setPlain(String value) { } \
     public int getURLPath() { return 1; } \
     public String getUrlPath() { return \"path\"; } }",
);

/// `isBoth()` and `getIsBoth()` both declare the synthetic property `isBoth`, so a read is
/// ambiguous. `setIsMutable` is the setter of `getIsMutable` (`isMutable` is a `var`), while
/// `setPlain` is no setter of `getIsPlain`: a setter is named from its getter's own spelling.
#[test]
fn java_accessor_collisions_and_setter_pairing_match_kotlinc() {
    let kotlin = "fun probe(a: p.Accessors) {\n\
                  \x20   val both = a.isBoth\n\
                  \x20   a.isMutable = \"x\"\n\
                  \x20   a.isPlain = \"y\"\n\
                  }\n";
    let Some((javadir, _)) = compile_java(&[ACCESSOR_PAIRS_JAVA]) else {
        eprintln!("skipping: JDK unavailable");
        return;
    };
    let result = common::compiler_diagnostics(
        &[("Accessors.kt", kotlin)],
        &[common::stdlib_jar(), javadir.clone()],
    );
    cleanup(&javadir);
    assert_eq!((result.krusty_code, result.reference_code), (1, 1));
    let expected = [
        "Accessors.kt:2:18: overload resolution ambiguity between candidates:",
        "| val isBoth: Boolean",
        "| val isBoth: String!",
        "Accessors.kt:4:7: 'val' cannot be reassigned.",
    ];
    assert_eq!(
        common::rendered_error_blocks(&result.krusty_stdout, false),
        Vec::<String>::new()
    );
    assert_eq!(
        common::rendered_error_blocks(&result.krusty_stderr, true),
        expected
    );
    assert_eq!(
        common::rendered_error_blocks(&result.reference_stderr, true),
        expected
    );
}

/// A write must not select an arbitrary setter when two Java getter/setter pairs declare the same
/// synthetic property. This is equally ambiguous through an explicit or implicit receiver.
#[test]
fn java_accessor_write_collisions_match_kotlinc() {
    let kotlin = "fun explicit(a: p.Accessors) {\n\
                  \x20   a.isWritableBoth = \"x\"\n\
                  }\n\
                  fun p.Accessors.implicit() {\n\
                  \x20   isWritableBoth = \"y\"\n\
                  }\n";
    let Some((javadir, _)) = compile_java(&[ACCESSOR_PAIRS_JAVA]) else {
        eprintln!("skipping: JDK unavailable");
        return;
    };
    let result = common::compiler_diagnostics(
        &[("AccessorWrites.kt", kotlin)],
        &[common::stdlib_jar(), javadir.clone()],
    );
    cleanup(&javadir);
    assert_eq!((result.krusty_code, result.reference_code), (1, 1));
    let expected = [
        "AccessorWrites.kt:2:7: overload resolution ambiguity between candidates:",
        "| var isWritableBoth: String!",
        "| var isWritableBoth: String!",
        "AccessorWrites.kt:5:5: overload resolution ambiguity between candidates:",
        "| var isWritableBoth: String!",
        "| var isWritableBoth: String!",
    ];
    assert_eq!(
        common::rendered_error_blocks(&result.krusty_stdout, false),
        Vec::<String>::new()
    );
    assert_eq!(
        common::rendered_error_blocks(&result.krusty_stderr, true),
        expected
    );
    assert_eq!(
        common::rendered_error_blocks(&result.reference_stderr, true),
        expected
    );
}

/// The conventional `getUrlPath` declaration precedes the acronym form `getURLPath` in Kotlin's
/// candidate order even when the Java class file declares them in the opposite order.
#[test]
fn java_smart_decapitalization_collision_has_stable_candidate_order() {
    let kotlin = "fun probe(a: p.Accessors) = a.urlPath\n";
    let Some((javadir, _)) = compile_java(&[ACCESSOR_PAIRS_JAVA]) else {
        eprintln!("skipping: JDK unavailable");
        return;
    };
    let result = common::compiler_diagnostics(
        &[("AccessorOrder.kt", kotlin)],
        &[common::stdlib_jar(), javadir.clone()],
    );
    cleanup(&javadir);
    assert_eq!((result.krusty_code, result.reference_code), (1, 1));
    let expected = [
        "AccessorOrder.kt:1:31: overload resolution ambiguity between candidates:",
        "| val urlPath: String!",
        "| val urlPath: Int",
    ];
    assert_eq!(
        common::rendered_error_blocks(&result.krusty_stdout, false),
        Vec::<String>::new()
    );
    assert_eq!(
        common::rendered_error_blocks(&result.krusty_stderr, true),
        expected
    );
    assert_eq!(
        common::rendered_error_blocks(&result.reference_stderr, true),
        expected
    );
}

/// The `var` paired through `getIsMutable`/`setIsMutable` writes and reads at runtime.
#[test]
fn java_get_is_accessor_pairs_with_its_own_setter() {
    run_mixed(
        &[ACCESSOR_PAIRS_JAVA],
        r#"
fun box(): String {
    val accessors = p.Accessors()
    accessors.isMutable = "OK"
    return accessors.isMutable
}
"#,
    );
}

/// `getIsInstanceType()` is the Java getter of Kotlin property `isInstanceType`, even inside an
/// extension that uses the same name. A boolean `isInstanceType()` would also be that getter;
/// protobuf spells the accessor with `get`.
#[test]
fn java_get_is_accessor_is_an_is_property() {
    run_mixed(
        &[(
            "p/Expr.java",
            "package p; public class Expr { public boolean hasIsInstanceType() { return true; } public String getIsInstanceType() { return \"OK\"; } public int getIsInstanceTypeId() { return 7; } }",
        )],
        r#"
fun p.Expr.isInstanceType(): String = if (hasIsInstanceType()) isInstanceType else "missing"
fun box(): String {
    val value = p.Expr()
    return if (value.isInstanceType() == "OK" && value.isInstanceTypeId == 7) "OK" else "FAIL"
}
"#,
    );
}

#[test]
fn kotlin_getter_shaped_function_is_not_a_java_synthetic_property() {
    let library = common::compile_lib(
        "kotlin-getter-is-not-property",
        "package lib\nclass K { fun getFoo(): String = \"K\" }\n",
    )
    .expect("Kotlin dependency");
    let source = "import lib.K\nfun probe(k: K): String = k.foo\n";
    let result =
        common::compiler_diagnostics(&[("Use.kt", source)], &[library, common::stdlib_jar()]);
    common::expect_identical_rejection(&result, "Kotlin getter-shaped function");
}

/// Compile the Java sources with javac, then the Kotlin source with krusty against the javac output
/// dir on the classpath, and run `box()` with both class sets in one loader. Asserts "OK".
fn run_mixed(java: &[(&str, &str)], kotlin: &str) {
    let Some((javadir, java_classes)) = compile_java(java) else {
        eprintln!("skipping: JDK unavailable");
        return;
    };
    let jdk = common::jdk_modules();
    // Gate-canonical jars (stdlib/test/annotations — Intrinsics must resolve at runtime); the javac
    // output dir joins only the COMPILE classpath. The run classpath stays jars-only so the pooled
    // BoxRunner JVM (keyed by classpath) is reused across tests — the Java classes ride along as
    // bytes in the in-memory loader.
    let jars: Vec<std::path::PathBuf> = common::classpath_jars_for(kotlin);
    let mut cp = jars.clone();
    cp.push(javadir.clone());
    let mut classes = match common::compile_in_process(kotlin, "MainKt", &cp, Some(jdk.as_path())) {
        Some(c) => c,
        None => {
            let d = common::front_end_diagnostics(kotlin, &cp, Some(jdk.as_path()));
            panic!("krusty should compile Kotlin against the javac output dir; diags: {d:?}");
        }
    };
    // Scratch src+classes tree done — everything needed is in memory now.
    if let Some(root) = javadir.parent() {
        let _ = std::fs::remove_dir_all(root);
    }
    classes.extend(java_classes);
    let box_class = common::find_box_class(&classes).expect("box() class");
    let got = common::run_box(&classes, &box_class, &jars).expect("box run");
    assert_eq!(got, "OK");
}

#[test]
fn inferred_return_worklist_tracks_java_synthetic_property_name() {
    let Some((javadir, _)) = compile_java(&[
        (
            "demo/SyntheticBase.java",
            "package demo; public class SyntheticBase {}",
        ),
        (
            "demo/SyntheticCatalog.java",
            "package demo; public class SyntheticCatalog { public SyntheticBase[] getEntries() { return new SyntheticBase[0]; } }",
        ),
    ]) else {
        eprintln!("skipping: JDK unavailable");
        return;
    };
    let jdk = common::jdk_modules();
    let sources = [
        "package demo\nfun box(): String = entryName()",
        "package demo\nfun entryName() = SyntheticCatalogImpl().entries[0].name",
        "package demo\nclass SyntheticEntry(val name: String) : SyntheticBase()\nclass SyntheticCatalogImpl : SyntheticCatalog() { override fun getEntries() = values(); fun values() = arrayOf(SyntheticEntry(\"OK\")) }",
    ];
    let mut classpath = common::classpath_jars_for(&sources.join("\n"));
    classpath.push(javadir.clone());
    let diagnostics =
        common::front_end_diagnostics_files(&sources, &classpath, Some(jdk.as_path()));
    if let Some(root) = javadir.parent() {
        let _ = std::fs::remove_dir_all(root);
    }
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
}

#[test]
fn inferred_return_worklist_tracks_unicode_java_synthetic_property_name() {
    let Some((javadir, _)) = compile_java(&[
        (
            "demo/SyntheticBase.java",
            "package demo; public class SyntheticBase {}",
        ),
        (
            "demo/UnicodeSyntheticCatalog.java",
            "package demo; public class UnicodeSyntheticCatalog { public SyntheticBase[] getÄpfel() { return new SyntheticBase[0]; } }",
        ),
    ]) else {
        eprintln!("skipping: JDK unavailable");
        return;
    };
    let jdk = common::jdk_modules();
    let sources = [
        "package demo\nfun unicodeBox(): String = unicodeEntryName()",
        "package demo\nfun unicodeEntryName() = UnicodeSyntheticCatalogImpl().äpfel[0].name",
        "package demo\nclass UnicodeSyntheticEntry(val name: String) : SyntheticBase()\nclass UnicodeSyntheticCatalogImpl : UnicodeSyntheticCatalog() { override fun getÄpfel() = values(); fun values() = arrayOf(UnicodeSyntheticEntry(\"OK\")) }",
    ];
    let mut classpath = common::classpath_jars_for(&sources.join("\n"));
    classpath.push(javadir.clone());
    let diagnostics =
        common::front_end_diagnostics_files(&sources, &classpath, Some(jdk.as_path()));
    if let Some(root) = javadir.parent() {
        let _ = std::fs::remove_dir_all(root);
    }
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
}

#[test]
fn same_package_java_package_classifier_keeps_public_member_access() {
    run_mixed(
        &[(
            "fixtures/PackageType.java",
            r#"
                package fixtures;
                class PackageType {
                    public PackageType() {}
                    public String value() { return "O"; }
                    public static String staticValue() { return "K"; }
                }
            "#,
        )],
        r#"
            package fixtures
            fun box(): String = PackageType().value() + PackageType.staticValue()
        "#,
    );
}

#[test]
fn cross_package_java_package_classifier_constructor_is_rejected() {
    let Some(diagnostics) = mixed_diagnostics(
        &[(
            "fixtures/PackageType.java",
            r#"
                package fixtures;
                class PackageType {
                    public PackageType() {}
                }
            "#,
        )],
        r#"
            package consumer
            import fixtures.PackageType
            fun use(): Any = PackageType()
        "#,
    ) else {
        eprintln!("skipping: JDK unavailable");
        return;
    };
    assert_eq!(
        diagnostics,
        [
            "cannot access 'class PackageType : Any': it is package-private in file.",
            "cannot access 'class PackageType : Any': it is package-private in file.",
        ]
    );
}

#[test]
fn subclass_calls_protected_java_super_member() {
    run_mixed(
        &[(
            "fixtures/Parent.java",
            r#"
                package fixtures;
                public class Parent {
                    protected String value() { return "OK"; }
                }
            "#,
        )],
        r#"
            package consumer
            import fixtures.Parent
            class Child : Parent() {
                fun read(): String = super.value()
            }
            fun box(): String = Child().read()
        "#,
    );
}

#[test]
fn subclass_resolves_protected_nested_classifier_from_java_base() {
    run_mixed(
        &[(
            "fixtures/Parent.java",
            r#"
                package fixtures;
                public class Parent {
                    protected static class Category {
                        public Category() {}
                        public String value() { return "OK"; }
                    }
                }
            "#,
        )],
        r#"
            import fixtures.Parent
            class Child : Parent() {
                fun value(): String = Category().value()
            }
            fun box(): String = Child().value()
        "#,
    );
}

#[test]
fn override_uses_inherited_java_nested_enum_in_signature_and_body() {
    run_mixed(
        &[(
            "fixtures/Parent.java",
            r#"
                package fixtures;
                public class Parent {
                    public enum DialogStyle { NO_STYLE, COMPACT }
                    protected DialogStyle getStyle() { return DialogStyle.NO_STYLE; }
                }
            "#,
        )],
        r#"
            package consumer
            import fixtures.Parent
            class Child : Parent() {
                override fun getStyle(): DialogStyle = DialogStyle.COMPACT
                fun value(): String = getStyle().name
            }
            fun box(): String = if (Child().value() == "COMPACT") "OK" else "FAIL"
        "#,
    );
}

#[test]
fn inherited_classifier_does_not_expose_its_protected_member() {
    let Some(diagnostics) = mixed_diagnostics(
        &[(
            "fixtures/Parent.java",
            r#"
                package fixtures;
                public class Parent {
                    protected static class Category {
                        public Category() {}
                        protected String secret() { return "hidden"; }
                    }
                }
            "#,
        )],
        r#"
            import fixtures.Parent
            class Child : Parent() {
                fun value(): String = Category().secret()
            }
        "#,
    ) else {
        eprintln!("skipping: JDK unavailable");
        return;
    };
    assert_eq!(
        diagnostics,
        ["cannot access 'fun secret(): String!': it is protected in 'fixtures.Parent.Category'."]
    );
}

#[test]
fn inherited_classifier_does_not_expose_its_protected_constructor() {
    let Some(diagnostics) = mixed_diagnostics(
        &[(
            "fixtures/Parent.java",
            r#"
                package fixtures;
                public class Parent {
                    protected static class Category {
                        protected Category() {}
                        public String value() { return "hidden"; }
                    }
                }
            "#,
        )],
        r#"
            import fixtures.Parent
            class Child : Parent() {
                fun value(): String = Category().value()
            }
        "#,
    ) else {
        eprintln!("skipping: JDK unavailable");
        return;
    };
    assert_eq!(
        diagnostics,
        ["cannot access 'constructor(): Parent.Category': it is protected in 'fixtures.Parent.Category'."]
    );
}

#[test]
fn same_package_subclass_resolves_package_nested_classifier() {
    run_mixed(
        &[(
            "fixtures/Parent.java",
            r#"
                package fixtures;
                public class Parent {
                    static class Category {
                        public Category() {}
                        public String value() { return "OK"; }
                    }
                }
            "#,
        )],
        r#"
            package fixtures
            class Child : Parent() {
                fun value(): String = Category().value()
            }
            fun box(): String = Child().value()
        "#,
    );
}

#[test]
fn package_nested_classifier_does_not_shadow_cross_package_source_type() {
    run_mixed(
        &[(
            "fixtures/Parent.java",
            r#"
                package fixtures;
                public class Parent {
                    static class Category {}
                }
            "#,
        )],
        r#"
            import fixtures.Parent
            class Category(val value: String)
            class Child : Parent() {
                fun value(): String = Category("OK").value
            }
            fun box(): String = Child().value()
        "#,
    );
}

#[test]
fn primary_constructor_parameter_precedes_peer_inherited_nested_classifiers() {
    let java = [
        (
            "fixtures/Left.java",
            "package fixtures; public interface Left { class Category {} }",
        ),
        (
            "fixtures/Right.java",
            "package fixtures; public interface Right { class Category {} }",
        ),
    ];
    let kotlin = r#"
            package fixtures
            class Category(val value: String)
            class Child(val category: Category) : Left, Right
            fun box(): String = Child(Category("OK")).category.value
        "#;
    let Some((javadir, _)) = compile_java(&java) else {
        eprintln!("skipping: JDK unavailable");
        return;
    };
    let differential = common::compiler_diagnostics(
        &[("PrimaryConstructorHeaderScope.kt", kotlin)],
        std::slice::from_ref(&javadir),
    );
    cleanup(&javadir);
    assert_eq!(
        (differential.krusty_code, differential.reference_code),
        (0, 0),
        "primary-constructor header scope differs: krusty={} kotlinc={}",
        differential.krusty_stderr,
        differential.reference_stderr,
    );
    run_mixed(&java, kotlin);
}

/// A Java interface's nested class reaches neither a Kotlin sub-interface nor an implementing
/// class by its simple name, exactly as for a Kotlin interface.
#[test]
fn java_interface_nested_class_is_not_inherited_by_sub_interface_or_implementer() {
    let java = [(
        "fixtures/Outer.java",
        "package fixtures; public interface Outer { class Nested {} }",
    )];
    let kotlin = "package fixtures\n\
                  \n\
                  interface Sub : Outer {\n\
                  \x20   fun make(): Nested = Nested()\n\
                  }\n\
                  \n\
                  abstract class Impl : Outer {\n\
                  \x20   fun make(): Nested = Nested()\n\
                  }\n";
    let Some((javadir, _)) = compile_java(&java) else {
        eprintln!("skipping: JDK unavailable");
        return;
    };
    let result = common::compiler_diagnostics(
        &[("JavaInterfaceNestedScope.kt", kotlin)],
        std::slice::from_ref(&javadir),
    );
    cleanup(&javadir);
    common::expect_identical_rejection(&result, "java_interface_nested_classifier_scope");
}

#[test]
fn private_nested_classifier_from_java_base_does_not_shadow_source_type() {
    run_mixed(
        &[(
            "fixtures/Parent.java",
            r#"
                package fixtures;
                public class Parent {
                    private static class Category {}
                }
            "#,
        )],
        r#"
            import fixtures.Parent
            class Category(val value: String)
            class Child : Parent() {
                fun value(): String = Category("OK").value
            }
            fun box(): String = Child().value()
        "#,
    );
}

#[test]
fn dollar_named_top_level_class_is_not_an_inherited_classifier() {
    run_mixed(
        &[
            (
                "fixtures/Parent.java",
                "package fixtures; public class Parent {}",
            ),
            (
                "fixtures/Parent$Category.java",
                r#"
                    package fixtures;
                    public class Parent$Category {
                        public Parent$Category() {}
                        public String value() { return "FAIL"; }
                    }
                "#,
            ),
        ],
        r#"
            import fixtures.Parent
            class Category(val value: String)
            class Child : Parent() {
                fun value(): String = Category("OK").value
            }
            fun box(): String = Child().value()
        "#,
    );
}

#[test]
fn protected_java_member_is_not_visible_through_base_value() {
    let Some(diagnostics) = mixed_diagnostics(
        &[(
            "fixtures/Parent.java",
            r#"
                package fixtures;
                public class Parent {
                    protected String value() { return "hidden"; }
                }
            "#,
        )],
        r#"
            package consumer
            import fixtures.Parent
            class Child : Parent() {
                fun read(parent: Parent): String = parent.value()
            }
        "#,
    ) else {
        eprintln!("skipping: JDK unavailable");
        return;
    };
    assert_eq!(
        diagnostics,
        ["cannot access 'fun value(): String!': it is protected in 'fixtures.Parent'."]
    );
}

#[test]
fn dependency_internal_member_is_not_visible() {
    let Some(diagnostics) = common::diagnostics_against(
        "internal_member_visibility",
        "package fixtures\n\
         class PublicApi {\n\
             @PublishedApi internal fun hidden(): String = \"hidden\"\n\
         }",
        "package consumer\n\
         import fixtures.PublicApi\n\
         fun read(api: PublicApi): String = api.hidden()",
    ) else {
        return;
    };
    assert_eq!(
        diagnostics,
        ["cannot access 'fun hidden(): String': it is internal in 'fixtures.PublicApi'."]
    );
}

#[test]
fn boxed_java_primitive_returns_work_in_kotlin_contexts() {
    run_mixed(
        &[(
            "BoxedSource.java",
            r#"
                package fixtures;
                public final class BoxedSource {
                    private final Integer value;
                    public BoxedSource(Integer value) { this.value = value; }
                    public Integer read() { return value; }
                    public static Integer readStatic() { return null; }
                    public Boolean positive() { return value != null && value > 0; }
                    public static Byte byteValue() { return (byte) 1; }
                    public static Short shortValue() { return (short) 2; }
                    public static Long longValue() { return 3L; }
                    public static Character charValue() { return 'x'; }
                    public static Float floatValue() { return 4.0f; }
                    public static Double doubleValue() { return 5.0; }
                }
            "#,
        )],
        r#"
            import fixtures.BoxedSource

            fun boxedReturn(): Int = BoxedSource(5).read()
            fun acceptInt(value: Int): Int = value
            tailrec fun boxedTail(n: Int): Int =
                if (BoxedSource(n).positive()) boxedTail(n - 1) else n
            tailrec fun boxedTailUnit(n: Int, result: IntArray) {
                if (BoxedSource(n).positive()) boxedTailUnit(n - 1, result)
                else result[0] = n
            }

            fun box(): String {
                val fallback = BoxedSource(null).read() ?: 7
                val present = BoxedSource(4).read() ?: 7
                val staticFallback = BoxedSource.readStatic() ?: 9
                val assigned: Int = BoxedSource(5).read()
                val returned = boxedReturn()
                val accepted = acceptInt(BoxedSource(6).read())
                val nullable: Int? = BoxedSource(null).read()
                val nullFallback = BoxedSource(null).read() ?: null
                val indexed = intArrayOf(11)[BoxedSource(0).read()]
                val conditional = if (BoxedSource(1).positive()) 12 else 0
                val selected = when {
                    BoxedSource(1).positive() -> 13
                    else -> 0
                }
                var remaining = 1
                while (BoxedSource(remaining).positive()) {
                    remaining--
                }
                var doRemaining = 1
                do {
                    doRemaining--
                } while (BoxedSource(doRemaining).positive())
                val tail = boxedTail(2)
                val tailUnit = intArrayOf(-1)
                boxedTailUnit(2, tailUnit)
                val byte: Byte = BoxedSource.byteValue()
                val short: Short = BoxedSource.shortValue()
                val long: Long = BoxedSource.longValue()
                val char: Char = BoxedSource.charValue()
                val float: Float = BoxedSource.floatValue()
                val double: Double = BoxedSource.doubleValue()
                return if (
                    fallback == 7 &&
                    present == 4 &&
                    staticFallback == 9 &&
                    assigned == 5 &&
                    returned == 5 &&
                    accepted == 6 &&
                    nullable == null &&
                    nullFallback == null &&
                    indexed == 11 &&
                    conditional == 12 &&
                    selected == 13 &&
                    remaining == 0 &&
                    doRemaining == 0 &&
                    tail == 0 &&
                    tailUnit[0] == 0 &&
                    byte == 1.toByte() &&
                    short == 2.toShort() &&
                    long == 3L &&
                    char == 'x' &&
                    float == 4.0f &&
                    double == 5.0
                ) "OK" else "fail"
            }
        "#,
    );
}

/// Expression-position static call on a same-(root-)package class must resolve like the ctor and
/// type positions do (the `imported_type_internal` fallback in the static-receiver path).
#[test]
fn root_package_static_call_matches_other_positions() {
    run_mixed(
        &[(
            "K.java",
            "public class K { public static String s() { return \"OK\"; } }",
        )],
        "fun box(): String = K.s()",
    );
}

/// A top-level VALUE named like the class shadows it in receiver position (Kotlin shadowing —
/// `value_root_shadows_classifier` must keep winning over the classpath fallback): `K.s()` then
/// resolves `s` against the String value and fails, it must NOT silently become the static call.
#[test]
fn value_shadows_classpath_class_in_static_receiver_position() {
    let Some((javadir, _)) = common::javac_compile(
        &[(
            "K.java".to_string(),
            "public class K { public static String s() { return \"FAIL:static\"; } }".to_string(),
        )],
        &[],
    ) else {
        eprintln!("skipping: JDK unavailable");
        return;
    };
    let jdk = common::jdk_modules();
    let mut cp = common::classpath_jars_for("");
    cp.push(javadir.clone());
    let src = "val K = \"value\"\nfun box(): String = K.s()";
    let d = common::front_end_diagnostics(src, &cp, Some(jdk.as_path()));
    if let Some(root) = javadir.parent() {
        let _ = std::fs::remove_dir_all(root);
    }
    assert!(
        !d.is_empty(),
        "value K must shadow class K; expected a resolution error, got clean compile"
    );
}
