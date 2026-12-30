//! The serialization plugin copies a property's default into the methods it adds. A class the copy
//! writes, such as a suspend lambda's, is a class of its own, named and enclosed as kotlinc names
//! it in that method.

use super::compiler_plugin_fixture::{assert_same_classes_and_box, PluginFixture};
use super::serialization_companion_byte_parity_e2e::plugin_and_runtime;

const SOURCE: &str = "import kotlinx.serialization.Serializable\n\
    import kotlinx.serialization.Transient\n\
    \n\
    fun keep(block: suspend () -> Unit, value: Int): Int = if (block.hashCode() != 0) value else 0\n\
    \n\
    @Serializable\n\
    class Box(\n\
    \x20   @Transient val block: suspend () -> Unit = {},\n\
    \x20   val number: Int = run {\n\
    \x20       val one = { 1 }\n\
    \x20       one()\n\
    \x20   },\n\
    \x20   val held: Int = keep({}, 2),\n\
    ) {\n\
    \x20   val mapped: Int = listOf(1).map { it }.size\n\
    }\n\
    \n\
    fun box(): String {\n\
    \x20   val box = Box()\n\
    \x20   return if (box.number + box.held + box.mapped == 4) \"OK\" else \"fail\"\n\
    }\n";

#[test]
fn a_copied_default_writes_classes_of_its_own() {
    let (plugin, runtime) = plugin_and_runtime()
        .expect("the serialization plugin and runtime must be available to this regression");
    let switches = vec![format!("-Xplugin={}", plugin.display())];
    let fixture = PluginFixture::new("serializable-copied-default");
    let sources = [("Main.kt", SOURCE)];
    let reference = fixture.kotlinc("main", &sources, &runtime, &switches);
    let krusty = fixture.krusty("main", &sources, &runtime, &switches);
    assert_same_classes_and_box(&reference, &krusty, &runtime);
}
