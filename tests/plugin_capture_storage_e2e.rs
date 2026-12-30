//! A capture only a class's initializers read takes no field, with a compiler plugin enabled as
//! without one. The plugins record where the fields they rewrite are, so they see the final layout.

use super::common;
use super::compiler_plugin_fixture::{
    assert_same_classes_and_box, plugin_switches, PluginFixture,
};

/// A capture read only during initialization: an object in a method of an inner class, an object
/// in an initializer of a class nested in that inner class, and a local class in a local class's
/// method.
const INITIALIZER_ONLY_CAPTURES: &str = r#"class Outer(val prefix: String) {
    inner class Inner {
        fun build(): String {
            val held = object { val text = prefix }
            return held.text
        }

        inner class Deeper {
            val text: String

            init {
                val held = object { val inner = prefix }
                text = held.inner
            }
        }
    }
}

fun local(seed: String): String {
    class Host {
        fun build(): String {
            class Held { val text = seed }
            return Held().text
        }
    }
    return Host().build()
}

fun box(): String {
    val inner = Outer("OK").Inner()
    if (inner.build() != "OK") return "build"
    if (inner.Deeper().text != "OK") return "deeper"
    return local("OK")
}
"#;

/// An atomic property declared after an enclosing instance that takes no field: the plugin names
/// the atomic's field by its position, which is the one the class is left with.
const ATOMIC_AFTER_A_CAPTURE: &str = r#"import kotlinx.atomicfu.atomic

class Outer(val seed: Int) {
    fun count(): Int {
        class Counter {
            private val value = atomic(seed)

            fun next(): Int = value.incrementAndGet()
        }
        return Counter().next()
    }
}

fun box(): String = if (Outer(1).count() == 2) "OK" else "count"
"#;

fn matches_kotlinc(plugin: &str, jar: &str) {
    let fixture = PluginFixture::new(&format!("captures-{plugin}"));
    let sources = [("Main.kt", INITIALIZER_ONLY_CAPTURES)];
    let switches = plugin_switches(jar, "unused", &[]);
    let reference = fixture.kotlinc("main", &sources, &[], &switches);
    let krusty = fixture.krusty("main", &sources, &[], &switches);
    assert_same_classes_and_box(&reference, &krusty, &[common::stdlib_jar()]);
}

#[test]
fn allopen_keeps_no_field_for_an_initializer_capture() {
    matches_kotlinc("allopen", "allopen-compiler-plugin.jar");
}

#[test]
fn noarg_keeps_no_field_for_an_initializer_capture() {
    matches_kotlinc("noarg", "noarg-compiler-plugin.jar");
}

#[test]
fn sam_with_receiver_keeps_no_field_for_an_initializer_capture() {
    matches_kotlinc("sam-with-receiver", "sam-with-receiver-compiler-plugin.jar");
}

#[test]
fn serialization_keeps_no_field_for_an_initializer_capture() {
    matches_kotlinc("serialization", "kotlinx-serialization-compiler-plugin.jar");
}

#[test]
fn assignment_keeps_no_field_for_an_initializer_capture() {
    matches_kotlinc("assignment", "assignment-compiler-plugin.jar");
}

#[test]
fn atomicfu_rewrites_an_atomic_declared_after_an_initializer_capture() {
    let fixture = PluginFixture::new("captures-atomicfu");
    let sources = [("Main.kt", ATOMIC_AFTER_A_CAPTURE)];
    let switches = plugin_switches("atomicfu-compiler-plugin.jar", "unused", &[]);
    let classpath = common::classpath_jars_for("// WITH_STDLIB\n// WITH_ATOMICFU\n");
    let reference = fixture.kotlinc("main", &sources, &classpath, &switches);
    let krusty = fixture.krusty("main", &sources, &classpath, &switches);
    assert_same_classes_and_box(&reference, &krusty, &classpath);
}

#[test]
fn compose_keeps_no_field_for_an_initializer_capture() {
    let fixture = PluginFixture::new("captures-compose");
    let sources = [("Main.kt", INITIALIZER_ONLY_CAPTURES)];
    let switches = plugin_switches("compose-compiler-plugin.jar", "unused", &[]);
    let mut classpath =
        krusty::toolchain::compose_runtime_jars().expect("the Compose runtime is provisioned");
    classpath.push(common::stdlib_jar());
    let reference = fixture.kotlinc("main", &sources, &classpath, &switches);
    let krusty = fixture.krusty("main", &sources, &classpath, &switches);
    assert_same_classes_and_box(&reference, &krusty, &classpath);
}
