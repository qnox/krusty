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
