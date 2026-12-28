//! The getter of the `java.util.concurrent.atomic` field updater that replaces an atomic property is
//! as visible as the property, so a nested class reaches a public or internal one directly and a
//! private one through an accessor.

use super::common;
use super::compiler_plugin_fixture::{assert_same_classes_and_box, plugin_switches, PluginFixture};

const SOURCE: &str = r#"
import kotlinx.atomicfu.atomic

internal class Holder {
    val open = atomic(0)
    internal val module = atomic(0L)
    private val own = atomic("")

    fun set() {
        open.value = 1
        module.value = 2L
        own.value = "own"
    }

    fun read(): String = "${open.value} ${module.value} ${own.value}"

    inner class Nested {
        fun set() {
            open.value = 3
            module.value = 4L
            own.value = "nested"
        }
    }
}

fun box(): String {
    val holder = Holder()
    holder.set()
    val first = holder.read()
    holder.Nested().set()
    val second = holder.read()
    return if (first == "1 2 own" && second == "3 4 nested") "OK" else "$first, $second"
}
"#;

#[test]
fn an_updater_getter_has_the_visibility_of_its_atomic_property_like_kotlinc() {
    let classpath = common::classpath_jars_for("// WITH_STDLIB\n// WITH_ATOMICFU\n");
    let switches = plugin_switches("atomicfu-compiler-plugin.jar", "unused", &[]);
    let fixture = PluginFixture::new("atomicfu-updater-getter-visibility");
    let sources = [("Holder.kt", SOURCE)];
    let reference = fixture.kotlinc("main", &sources, &classpath, &switches);
    let krusty = fixture.krusty("main", &sources, &classpath, &switches);
    assert_same_classes_and_box(&reference, &krusty, &classpath);
}
