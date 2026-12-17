//! A Java `?` argument for an F-bounded self-type parameter (`AbstractThrowableAssert<?, ? extends
//! Throwable>`, AssertJ's fluent API) is bounded by its declaration, so a member returning `SELF`
//! still exposes the class's own members, as in kotlinc.

use std::path::PathBuf;

use super::common;

const BASE: &str = "public abstract class Base<SELF extends Base<SELF, ACTUAL>, ACTUAL> {\n\
    \x20   public SELF isInstanceOf(Class<?> type) { return null; }\n\
    }\n";

const MID: &str = "public abstract class Mid<SELF extends Mid<SELF, ACTUAL>, ACTUAL> extends Base<SELF, ACTUAL> {}\n";

const THROWABLE: &str = "public class ThrowableAssert<SELF extends ThrowableAssert<SELF, ACTUAL>, ACTUAL extends Throwable>\n\
    \x20   extends Mid<SELF, ACTUAL> {\n\
    \x20   public SELF hasMessage(String message) { return null; }\n\
    \x20   public static ThrowableAssert<?, ? extends Throwable> assertThatThrownBy() { return null; }\n\
    }\n";

const USE: &str = "fun inherited() {\n\
    ThrowableAssert.assertThatThrownBy().isInstanceOf(String::class.java).hasMessage(\"m\")\n\
    }\n\
    fun declared() {\n\
    ThrowableAssert.assertThatThrownBy().hasMessage(\"m\").hasMessage(\"n\")\n\
    }\n";

fn classpath() -> Vec<PathBuf> {
    let sources = [
        ("Base.java".to_string(), BASE.to_string()),
        ("Mid.java".to_string(), MID.to_string()),
        ("ThrowableAssert.java".to_string(), THROWABLE.to_string()),
    ];
    let (library, _) =
        common::javac_compile(&sources, &[]).expect("javac must compile the self-type fixture");
    vec![library, common::stdlib_jar()]
}

#[test]
fn a_java_wildcard_self_type_keeps_its_declared_bound_like_kotlinc() {
    let classpath = classpath();
    let classes = common::classes_against_kotlinc_module_cp(&[("Use.kt", USE)], &classpath[..1]);
    assert_eq!(classes.differences(), Vec::<String>::new());

    let jdk = common::jdk_modules();
    let compiled = common::compile_in_process(USE, "Use", &classpath, Some(jdk.as_path()));
    assert!(
        compiled.is_some(),
        "the accepted fixture must lower and emit: {:?}",
        common::front_end_diagnostics(USE, &classpath, Some(jdk.as_path()))
    );
}

/// A JDK `Class<?>` is bounded by `Class`'s own `T`, which Java declares without a bound, so the
/// wildcard reads as `Any!` and satisfies the `T : Any` of `Class<T>.kotlin` and of a source
/// extension with the same bound, as in kotlinc. The star's placeholder bound `Any?` does not.
const CLASS_WILDCARD: &str = r#"
import kotlin.reflect.KClass

fun <T : Any> Class<T>.declared(): KClass<T> = kotlin
val <T : Any> Class<T>.declaredName: String get() = simpleName

fun loaded(): KClass<*> = Class.forName("kotlin.Unit").kotlin
fun viaLoader(loader: ClassLoader): KClass<*> = loader.loadClass("kotlin.Unit")!!.kotlin
fun viaExtension(loader: ClassLoader) = loader.loadClass("kotlin.Unit").declared()
fun viaProperty(loader: ClassLoader) = loader.loadClass("kotlin.Unit").declaredName

fun box(): String {
    val loader = Unit::class.java.classLoader
    if (loaded() != Unit::class || viaLoader(loader) != Unit::class) return "kotlin"
    if (viaExtension(loader) != Unit::class) return "extension"
    return if (viaProperty(loader) == "Unit") "OK" else "property"
}
"#;

/// The program resolves and runs as kotlinc's does. Its classes are not yet kotlinc's: an extension
/// property read on a platform receiver lacks kotlinc's `checkNotNullExpressionValue`, and the
/// result type inferred from the star is `KClass<*>` where kotlinc approximates `KClass<out Any>`.
#[test]
fn a_jdk_class_wildcard_satisfies_a_non_null_receiver_bound_like_kotlinc() {
    common::expect_box_same_as_kotlinc(CLASS_WILDCARD, "ClassWildcard");
}

// PLATFORM-SPECIFIC: Class<T>.kotlin narrows a Java wildcard to fit Kotlin's non-null bound.
const CLASS_WILDCARD_CHAIN: &str = r#"
fun load(name: String): Class<*>? = if (name.isEmpty()) null else Class.forName(name)

fun pairs(names: List<String>) =
    names.mapNotNull { name -> load(name)?.kotlin }
        .mapNotNull { type -> type to type.simpleName }

fun box(): String {
    val result = pairs(listOf("java.lang.String", "")).single()
    return if (result.first == String::class && result.second == "String") "OK" else "FAIL"
}
"#;

#[test]
fn a_non_null_java_capture_keeps_its_projection_between_calls() {
    common::expect_box_same_as_kotlinc(CLASS_WILDCARD_CHAIN, "ClassWildcardChain");
}

#[test]
fn java_wildcard_collection_map_in_secondary_constructor_compiles_and_runs_like_kotlinc() {
    const JAVA_FAILURE: &str = "import java.util.List;\n\
        public interface JavaFailure {\n\
        \x20   String getMessage();\n\
        \x20   List<? extends JavaFailure> getCauses();\n\
        }\n";
    const JAVA_IMPL: &str = "import java.util.Collections;\n\
        import java.util.List;\n\
        public final class JavaFailureImpl implements JavaFailure {\n\
        \x20   private final String message;\n\
        \x20   private final List<JavaFailure> causes;\n\
        \x20   public JavaFailureImpl(String message, List<JavaFailure> causes) {\n\
        \x20       this.message = message;\n\
        \x20       this.causes = causes;\n\
        \x20   }\n\
        \x20   @Override public String getMessage() { return message; }\n\
        \x20   @Override public List<? extends JavaFailure> getCauses() {\n\
        \x20       return causes == null ? Collections.emptyList() : causes;\n\
        \x20   }\n\
        }\n";
    const KT_WRAP: &str = "data class Wrap(val message: String, val causes: List<Wrap>) {\n\
        \x20   constructor(failure: JavaFailure) : this(\n\
        \x20       failure.message,\n\
        \x20       failure.causes.map { Wrap(it) },\n\
        \x20   )\n\
        }\n\
        fun box(): String {\n\
        \x20   val leaf: JavaFailure = JavaFailureImpl(\"leaf\", java.util.Collections.emptyList())\n\
        \x20   val root = JavaFailureImpl(\"root\", java.util.Collections.singletonList(leaf))\n\
        \x20   val wrapped = Wrap(root)\n\
        \x20   return if (wrapped == Wrap(\"root\", listOf(Wrap(\"leaf\", emptyList())))) \"OK\" else \"FAIL: $wrapped\"\n\
        }\n";

    let (library, _) = common::javac_compile(
        &[
            ("JavaFailure.java".to_string(), JAVA_FAILURE.to_string()),
            ("JavaFailureImpl.java".to_string(), JAVA_IMPL.to_string()),
        ],
        &[],
    )
    .expect("javac must compile the wildcard list fixture");
    let cp = vec![library, common::stdlib_jar()];
    let diagnostics = common::compiler_diagnostics(&[("Wrap.kt", KT_WRAP)], &cp);
    assert_eq!(
        (
            diagnostics.reference_code,
            diagnostics.reference_stderr.as_str()
        ),
        (0, "")
    );
    assert_eq!(
        (diagnostics.krusty_code, diagnostics.krusty_stderr.as_str()),
        (0, "")
    );
    let mut run_cp = cp;
    let jdk = common::jdk_modules();
    run_cp.push(jdk.clone());
    assert_eq!(
        common::compile_and_run_box(KT_WRAP, "Wrap", &run_cp, Some(jdk.as_path()))
            .expect("Wrap must compile and run"),
        "OK"
    );
}
