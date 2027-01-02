//! kotlinc treats a fixed set of Java collection classes as pure implementations of a Kotlin
//! mutable collection interface, so their members take that interface's nullability: null is not a
//! `String` for `ArrayList<String>.add`, and a map's `put` rejects a null value. The interfaces and
//! every other Java class (`Vector`, `ConcurrentMap`) keep their flexible parameters.

use super::common;

const SOURCE: &str = "fun lists() {
    java.util.ArrayList<String>().add(null)
    java.util.LinkedList<String>().add(null)
    java.util.ArrayList<String?>().add(null)
}

fun sets() {
    java.util.HashSet<String>().add(null)
    java.util.LinkedHashSet<String>().add(null)
    java.util.TreeSet<String>().add(null)
}

fun maps() {
    java.util.HashMap<String, String>().put(\"a\", null)
    java.util.LinkedHashMap<String, String>().put(\"a\", null)
    java.util.TreeMap<String, String>().put(\"a\", null)
    java.util.concurrent.ConcurrentHashMap<String, String>().put(\"a\", null)
    java.util.concurrent.ConcurrentSkipListMap<String, String>().put(\"a\", null)
    java.util.HashMap<String, String?>().put(\"a\", null)
}

fun collections(map: Map<String, String>, list: List<String>) {
    java.util.HashMap<String, String>().putAll(map)
    java.util.ArrayList<String>().addAll(list)
    java.util.HashMap<String, String>(map)
    java.util.ArrayList<String>(list)
}

fun impure() {
    java.util.Vector<String>().add(null)
    java.util.Hashtable<String, String>().put(\"a\", null)
    java.util.ArrayDeque<String>().add(null)
}
";

fn render(diagnostics: Vec<common::CompilerError>) -> Vec<String> {
    diagnostics
        .iter()
        .map(|diagnostic| {
            format!(
                "{}:{}:{}: {}",
                diagnostic.file, diagnostic.line, diagnostic.column, diagnostic.message
            )
        })
        .collect()
}

#[test]
fn a_pure_collection_implementation_takes_its_kotlin_interfaces_parameters() {
    let result = common::compiler_diagnostics_with_shared_args(
        &[("Use.kt", SOURCE)],
        &[],
        &["-no-reflect".to_string()],
    );
    let krusty_output = format!("{}{}", result.krusty_stderr, result.krusty_stdout);
    let krusty = render(common::compiler_errors(&krusty_output));
    let kotlinc = render(common::compiler_errors(&result.reference_stderr));
    assert_eq!(krusty, kotlinc);
    assert_eq!(
        kotlinc,
        [
            "Use.kt:2:39: null cannot be a value of a non-null type 'String'.",
            "Use.kt:3:40: null cannot be a value of a non-null type 'String'.",
            "Use.kt:8:37: null cannot be a value of a non-null type 'String'.",
            "Use.kt:9:43: null cannot be a value of a non-null type 'String'.",
            "Use.kt:10:37: null cannot be a value of a non-null type 'String'.",
            "Use.kt:14:50: null cannot be a value of a non-null type 'String'.",
            "Use.kt:15:56: null cannot be a value of a non-null type 'String'.",
            "Use.kt:16:50: null cannot be a value of a non-null type 'String'.",
            "Use.kt:17:71: null cannot be a value of a non-null type 'String'.",
            "Use.kt:18:75: null cannot be a value of a non-null type 'String'."
        ]
    );
}

const INTERSECTION_JAVA: &[(&str, &str)] = &[
    (
        "JavaBase.java",
        "public class JavaBase { public String f(String x) { return x; } }\n",
    ),
    (
        "Both.java",
        "public class Both extends JavaBase implements KotlinSlot {}\n",
    ),
    (
        "GenericBase.java",
        "public class GenericBase<E> { public E g(E x) { return x; } }\n",
    ),
    (
        "GenericBoth.java",
        "public class GenericBoth<E> extends GenericBase<E> implements GenericSlot<E> {}\n",
    ),
];

/// Library classes, compiled by javac: a class that says it purely implements `MutableMap`, and a
/// plain subclass of a pure implementation.
const LIBRARY_JAVA: &[(&str, &str)] = &[
    (
        "PureMap.java",
        "@kotlin.jvm.PurelyImplements(\"kotlin.collections.MutableMap\")\n\
         public class PureMap<K, V> extends java.util.AbstractMap<K, V> {\n\
         \x20   public java.util.Set<java.util.Map.Entry<K, V>> entrySet() { return null; }\n\
         }\n",
    ),
    (
        "PlainMap.java",
        "public class PlainMap<K, V> extends java.util.HashMap<K, V> {}\n",
    ),
];

const INTERSECTION_KOTLIN: &str = "interface KotlinSlot {
    fun f(x: String): String
}

interface GenericSlot<T> {
    fun g(x: T): T
}

fun intersections() {
    Both().f(null)
    GenericBoth<String>().g(null)
    PureMap<String, String>().put(\"a\", null)
    PlainMap<String, String>().put(\"a\", null)
}
";

/// A Java class inheriting one slot from a Java superclass and from a Kotlin supertype gets
/// kotlinc's intersection override of both, whose parameters take the rigid declaration's
/// nullability: `Both().f(null)` and `PureMap.put(\"a\", null)` are errors. A supertype the Java
/// class names flexibly (`GenericSlot<E>`) keeps the parameter flexible, and so does a plain Java
/// subclass of a pure implementation.
#[test]
fn an_inherited_java_member_takes_the_rigid_slot_it_intersects() {
    let library = LIBRARY_JAVA
        .iter()
        .map(|(name, source)| (name.to_string(), source.to_string()))
        .collect::<Vec<_>>();
    let (library, _) = common::javac_compile(&library, &[common::stdlib_jar()])
        .expect("javac compiles the library");
    let mut sources = INTERSECTION_JAVA.to_vec();
    sources.push(("Use.kt", INTERSECTION_KOTLIN));
    let result = common::compiler_diagnostics(&sources, &[library]);
    let krusty_output = format!("{}{}", result.krusty_stderr, result.krusty_stdout);
    let krusty = render(common::compiler_errors(&krusty_output));
    let kotlinc = render(common::compiler_errors(&result.reference_stderr));
    assert_eq!(krusty, kotlinc);
    assert_eq!(
        kotlinc,
        [
            "Use.kt:10:14: null cannot be a value of a non-null type 'String'.",
            "Use.kt:12:40: null cannot be a value of a non-null type 'String'."
        ]
    );
}

const CONCURRENT_MAP_SOURCE: &str = "import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.ConcurrentMap
import java.util.concurrent.ConcurrentSkipListMap

fun nullableValues(map: ConcurrentMap<String, String?>) {}
fun nullableKeys(map: ConcurrentMap<String?, String>) {}
fun rigid(map: ConcurrentMap<String, String>) {}
fun mutable(map: MutableMap<String, String?>) {}

fun maps(hash: ConcurrentHashMap<String, String>, skip: ConcurrentSkipListMap<String, String>) {
    nullableValues(hash)
    nullableKeys(skip)
    rigid(ConcurrentHashMap<String, String?>())
    mutable(hash)
}
";

/// `ConcurrentMapPurelyImplemented` makes the concurrent maps purely implement `ConcurrentMap`, so
/// their supertype states its arguments rigidly; without it the Java edge's flexible arguments admit
/// the nullable ones.
fn concurrent_map_diagnostics(feature: &str) -> (Vec<String>, Vec<String>) {
    let result = common::compiler_diagnostics_with_shared_args(
        &[("Use.kt", CONCURRENT_MAP_SOURCE)],
        &[],
        &["-no-reflect".to_string(), feature.to_string()],
    );
    let krusty_output = format!("{}{}", result.krusty_stderr, result.krusty_stdout);
    (
        render(common::compiler_errors(&krusty_output)),
        render(common::compiler_errors(&result.reference_stderr)),
    )
}

/// Whether the reference release declares `ConcurrentMapPurelyImplemented`; an older one ignores
/// the setting.
fn release_declares_the_feature() -> bool {
    krusty::features::FeatureTable::for_version(krusty::kotlin_version::environment_release())
        .and_then(|table| table.get("ConcurrentMapPurelyImplemented").map(|_| ()))
        .is_some()
}

const FLEXIBLE_EDGE_ERRORS: [&str; 2] = [
    "Use.kt:13:11: argument type mismatch: actual type is 'ConcurrentHashMap<String, String?>', but 'ConcurrentMap<String, String>' was expected.",
    "Use.kt:14:13: argument type mismatch: actual type is 'ConcurrentHashMap<String, String>', but 'MutableMap<String, String?>' was expected.",
];

#[test]
fn the_concurrent_maps_purely_implement_concurrent_map_when_the_feature_is_on() {
    let (krusty, kotlinc) =
        concurrent_map_diagnostics("-XXLanguage:+ConcurrentMapPurelyImplemented");
    assert_eq!(krusty, kotlinc);
    if release_declares_the_feature() {
        assert_eq!(
            kotlinc,
            [
                "Use.kt:11:20: argument type mismatch: actual type is 'ConcurrentHashMap<String, String>', but 'ConcurrentMap<String, String?>' was expected.",
                "Use.kt:12:18: argument type mismatch: actual type is 'ConcurrentSkipListMap<String, String>', but 'ConcurrentMap<String?, String>' was expected.",
                FLEXIBLE_EDGE_ERRORS[0],
                FLEXIBLE_EDGE_ERRORS[1],
            ]
        );
    } else {
        assert_eq!(kotlinc, FLEXIBLE_EDGE_ERRORS);
    }
}

#[test]
fn the_concurrent_maps_keep_their_flexible_concurrent_map_edge_when_the_feature_is_off() {
    let (krusty, kotlinc) =
        concurrent_map_diagnostics("-XXLanguage:-ConcurrentMapPurelyImplemented");
    assert_eq!(krusty, kotlinc);
    assert_eq!(kotlinc, FLEXIBLE_EDGE_ERRORS);
}

/// A factory whose result has this call's type variables as flexible arguments.
const FLEXIBLE_FACTORY_JAVA: &[(&str, &str)] = &[(
    "Maps.java",
    "public class Maps {\n\
     \x20   public static <K, V> java.util.HashMap<K, V> hash(K key, V value) { return null; }\n\
     }\n",
)];

/// `HashMap<K!, V!>.putAll` overrides `MutableMap.putAll` through a pure implementation, and its
/// arguments keep the flexibility the receiver bound them with: a plain `Map<K, V>` fits, and a
/// mismatch names the flexible parameter.
const FLEXIBLE_RECEIVER_SOURCE: &str =
    "fun <K, V> copy(key: K, value: V, map: Map<K, V>, mutable: MutableMap<K, V>) {
    Maps.hash(key, value).putAll(map)
    Maps.hash(key, value).putAll(mutable)
    Maps.hash(key, value).putAll(value)
}
";

#[test]
fn a_pure_implementation_keeps_the_flexibility_its_receiver_bound() {
    let java: Vec<(String, String)> = FLEXIBLE_FACTORY_JAVA
        .iter()
        .map(|(name, body)| (name.to_string(), body.to_string()))
        .collect();
    let (library, _) = common::javac_compile(&java, &[]).expect("javac compiles the factory");
    let result = common::compiler_diagnostics_with_shared_args(
        &[("Use.kt", FLEXIBLE_RECEIVER_SOURCE)],
        std::slice::from_ref(&library),
        &["-no-reflect".to_string()],
    );
    let krusty_output = format!("{}{}", result.krusty_stderr, result.krusty_stdout);
    let krusty = render(common::compiler_errors(&krusty_output));
    let kotlinc = render(common::compiler_errors(&result.reference_stderr));
    assert_eq!(krusty, kotlinc);
    assert_eq!(
        kotlinc,
        [
            "Use.kt:4:34: argument type mismatch: actual type is 'V (of fun <K, V> copy)', but 'Map<out K! (of fun <K, V> copy), out V! (of fun <K, V> copy)>' was expected."
        ]
    );
}
