//! A sealed `@Serializable` hierarchy that spans files of one module: the base's serializer names
//! every concrete subclass, whichever file declares it, as kotlinc's plugin does.

use super::compiler_plugin_fixture::{assert_same_classes_and_box, PluginFixture};
use super::serialization_companion_byte_parity_e2e::plugin_and_runtime;

const BASES: &str = "import kotlinx.serialization.Serializable\n\
                     @Serializable\n\
                     sealed class Base\n\
                     @Serializable\n\
                     sealed class Shape<T>\n\
                     @Serializable\n\
                     class Holder(val base: Base, val shape: Shape<String>)\n\
                     @Serializable\n\
                     sealed interface Event\n";

const MEMBERS: &str = "import kotlinx.serialization.Serializable\n\
                       import kotlinx.serialization.builtins.serializer\n\
                       import kotlinx.serialization.json.Json\n\
                       @Serializable\n\
                       class Leaf(val id: Long) : Base()\n\
                       @Serializable\n\
                       object Unit0 : Base()\n\
                       @Serializable\n\
                       class Generic<V>(val value: V) : Base()\n\
                       @Serializable\n\
                       sealed class Middle : Base()\n\
                       @Serializable\n\
                       class Under(val name: String) : Middle()\n\
                       @Serializable\n\
                       class Sized<A>(val item: A) : Shape<A>()\n\
                       @Serializable\n\
                       class Opened(val id: Long) : Event\n\
                       @Serializable\n\
                       sealed interface Failure : Event\n\
                       @Serializable\n\
                       class Refused(val reason: String) : Failure\n\
                       fun box(): String {\n\
                       \x20   val held = Json.encodeToString(Holder.serializer(), Holder(Under(\"u\"), Sized(\"s\")))\n\
                       \x20   if (held != \"{\\\"base\\\":{\\\"type\\\":\\\"Under\\\",\\\"name\\\":\\\"u\\\"},\\\"shape\\\":{\\\"type\\\":\\\"Sized\\\",\\\"item\\\":\\\"s\\\"}}\") return held\n\
                       \x20   val leaf = Json.encodeToString(Base.serializer(), Leaf(7))\n\
                       \x20   if (leaf != \"{\\\"type\\\":\\\"Leaf\\\",\\\"id\\\":7}\") return leaf\n\
                       \x20   val unit = Json.encodeToString(Base.serializer(), Unit0)\n\
                       \x20   if (unit != \"{\\\"type\\\":\\\"Unit0\\\"}\") return unit\n\
                       \x20   val shape = Json.decodeFromString(Shape.serializer(String.serializer()), \"{\\\"type\\\":\\\"Sized\\\",\\\"item\\\":\\\"z\\\"}\")\n\
                       \x20   val refused = Json.encodeToString(Event.serializer(), Refused(\"r\"))\n\
                       \x20   if (refused != \"{\\\"type\\\":\\\"Refused\\\",\\\"reason\\\":\\\"r\\\"}\") return refused\n\
                       \x20   return if ((shape as Sized<String>).item == \"z\") \"OK\" else \"shape\"\n\
                       }\n";

#[test]
fn a_sealed_serializer_names_the_subclasses_sibling_files_declare() {
    let (plugin, mut runtime) = plugin_and_runtime()
        .expect("the serialization plugin and runtime must be available to this regression");
    runtime.push(
        krusty::toolchain::serialization_json_jar()
            .expect("kotlinx-serialization-json must be available to this regression"),
    );
    let switches = vec![format!("-Xplugin={}", plugin.display())];
    let fixture = PluginFixture::new("serializable-sealed-across-files");
    let sources = [("Bases.kt", BASES), ("Members.kt", MEMBERS)];
    let reference = fixture.kotlinc("main", &sources, &runtime, &switches);
    let krusty = fixture.krusty("main", &sources, &runtime, &switches);
    assert_same_classes_and_box(&reference, &krusty, &runtime);
}
