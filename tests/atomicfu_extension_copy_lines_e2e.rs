//! The copies kotlinc's atomicfu plugin makes of an atomic extension build every return without
//! offsets, so no closing brace or `return` of the declaration reaches their line tables, or the
//! callers they are inlined into.

use super::common;
use super::compiler_plugin_fixture::{assert_same_classes_and_box, plugin_switches, PluginFixture};

const SOURCE: &str = r#"
import kotlinx.atomicfu.AtomicInt
import kotlinx.atomicfu.atomic

internal inline fun AtomicInt.bump(amount: Int) {
    addAndGet(amount)
}

internal inline fun AtomicInt.early(amount: Int): Int {
    if (amount > 0) {
        return amount
    }
    return incrementAndGet()
}

internal inline fun AtomicInt.expression() =
    value

internal inline fun AtomicInt.quit(amount: Int) {
    if (amount > 0) return
    incrementAndGet()
}

internal class Holder {
    private val count = atomic(0)

    fun run(): Int {
        count.bump(1)
        val early = count.early(2) + count.early(0)
        count.quit(3)
        count.quit(0)
        return early * 100 + count.expression()
    }
}

fun box(): String {
    val result = Holder().run()
    return if (result == 403) "OK" else "$result"
}
"#;

#[test]
fn an_atomic_extension_copy_marks_no_line_for_a_return_like_kotlinc() {
    let classpath = common::classpath_jars_for("// WITH_STDLIB\n// WITH_ATOMICFU\n");
    let switches = plugin_switches("atomicfu-compiler-plugin.jar", "unused", &[]);
    let fixture = PluginFixture::new("atomicfu-extension-copy-lines");
    let sources = [("Holder.kt", SOURCE)];
    let reference = fixture.kotlinc("main", &sources, &classpath, &switches);
    let krusty = fixture.krusty("main", &sources, &classpath, &switches);
    assert_same_classes_and_box(&reference, &krusty, &classpath);
}
