//! A delegated property of a `@Serializable` class is not an element. The deserialization
//! constructor initializes a delegate that has a field, and leaves nothing for one the JVM keeps no
//! field for, or keeps only a bound receiver for, as kotlinc does.

use super::compiler_plugin_fixture::{assert_same_classes_and_box, PluginFixture};
use super::serialization_companion_byte_parity_e2e::plugin_and_runtime;

const SOURCE: &str = "import kotlinx.serialization.Serializable\n\
    import kotlinx.serialization.Transient\n\
    import kotlinx.serialization.json.Json\n\
    import kotlin.properties.ReadOnlyProperty\n\
    import kotlin.reflect.KProperty\n\
    object Named {\n\
    \x20   operator fun getValue(owner: Any?, property: KProperty<*>): String = \"object\"\n\
    }\n\
    val stored: ReadOnlyProperty<Any?, String> = ReadOnlyProperty { _, _ -> \"stored\" }\n\
    class Source { var text: Int = 3 }\n\
    val source = Source()\n\
    @Serializable\n\
    class ByMap(val id: Int) {\n\
    \x20   @Transient\n\
    \x20   private val values: Map<String, Int> = mapOf(\"size\" to 123)\n\
    \x20   val size: Int by values\n\
    }\n\
    @Serializable\n\
    class ByValues(val id: Int) {\n\
    \x20   val named: String by Named\n\
    \x20   val kept: String by stored\n\
    \x20   val lazily: String by lazy { \"lazy\" }\n\
    \x20   val own: Int by ::id\n\
    \x20   val other: Int by source::text\n\
    \x20   val last: Int = 7\n\
    }\n\
    fun box(): String {\n\
    \x20   val map = Json.decodeFromString(ByMap.serializer(), \"{\\\"id\\\":1}\")\n\
    \x20   if (map.size != 123) return \"map\"\n\
    \x20   val values = Json.decodeFromString(ByValues.serializer(), \"{\\\"id\\\":2}\")\n\
    \x20   val read = \"${values.named} ${values.kept} ${values.lazily}\"\n\
    \x20   if (read != \"object stored lazy\") return read\n\
    \x20   if (values.own != 2 || values.other != 3 || values.last != 7) return \"references\"\n\
    \x20   return \"OK\"\n\
    }\n";

#[test]
fn deserialization_constructors_store_only_the_delegates_that_keep_a_field() {
    let (plugin, mut runtime) = plugin_and_runtime()
        .expect("the serialization plugin and runtime must be available to this regression");
    runtime.push(
        krusty::toolchain::serialization_json_jar()
            .expect("kotlinx-serialization-json must be available to this regression"),
    );
    let switches = vec![format!("-Xplugin={}", plugin.display())];
    let fixture = PluginFixture::new("serializable-delegated-property");
    let sources = [("Main.kt", SOURCE)];
    let reference = fixture.kotlinc("main", &sources, &runtime, &switches);
    let krusty = fixture.krusty("main", &sources, &runtime, &switches);
    assert_same_classes_and_box(&reference, &krusty, &runtime);
}

/// A delegate whose lambda declares a lambda of its own: the constructor's copy numbers and orders
/// both as the class initializer's.
const NESTED: &str = "import kotlinx.serialization.Serializable\n\
    @Serializable\n\
    class H(val id: Int = 1) {\n\
    \x20   val a: String by lazy { \"OK\" }\n\
    \x20   val b: Int by lazy { val f = { 3 }; f() + id }\n\
    }\n\
    fun box(): String = if (H().b == 4) H().a else \"b\"\n";

#[test]
fn a_copied_delegate_names_its_nested_lambda_as_the_initializer() {
    let (plugin, runtime) = plugin_and_runtime()
        .expect("the serialization plugin and runtime must be available to this regression");
    let switches = vec![format!("-Xplugin={}", plugin.display())];
    let fixture = PluginFixture::new("serializable-nested-delegate");
    let sources = [("Main.kt", NESTED)];
    let reference = fixture.kotlinc("main", &sources, &runtime, &switches);
    let krusty = fixture.krusty("main", &sources, &runtime, &switches);
    assert_same_classes_and_box(&reference, &krusty, &runtime);
}

/// Under `-Xlambdas=class` the constructor's copy of a delegate writes lambda classes of its own.
#[test]
fn a_copied_delegate_writes_lambda_classes_of_its_own() {
    let (plugin, runtime) = plugin_and_runtime()
        .expect("the serialization plugin and runtime must be available to this regression");
    let switches = vec![
        format!("-Xplugin={}", plugin.display()),
        "-Xlambdas=class".to_owned(),
    ];
    let fixture = PluginFixture::new("serializable-class-lambda-delegate");
    let sources = [("Main.kt", NESTED)];
    let reference = fixture.kotlinc("main", &sources, &runtime, &switches);
    let krusty = fixture.krusty("main", &sources, &runtime, &switches);
    assert_same_classes_and_box(&reference, &krusty, &runtime);
}

/// The delegate's `provideDelegate` is passed a reference to the property, which takes a class-name
/// position in the constructor's copy: the later delegate's lambda class is numbered after it.
const PROVIDED: &str = "import kotlinx.serialization.Serializable\n\
    import kotlin.properties.ReadOnlyProperty\n\
    import kotlin.reflect.KProperty\n\
    class Provider {\n\
    \x20   operator fun provideDelegate(\n\
    \x20       owner: Any?,\n\
    \x20       property: KProperty<*>,\n\
    \x20   ): ReadOnlyProperty<Any?, String> = ReadOnlyProperty { _, _ -> \"a\" }\n\
    }\n\
    @Serializable\n\
    class H(val id: Int = 1) {\n\
    \x20   val a by Provider()\n\
    \x20   private val c by lazy { \"c\" }\n\
    \x20   fun go(): String = c + a\n\
    }\n\
    fun box(): String = if (H().go() == \"ca\") \"OK\" else \"fail\"\n";

#[test]
fn a_copy_after_a_provided_delegate_numbers_its_lambda_classes_as_kotlinc() {
    let (plugin, runtime) = plugin_and_runtime()
        .expect("the serialization plugin and runtime must be available to this regression");
    let switches = vec![
        format!("-Xplugin={}", plugin.display()),
        "-Xlambdas=class".to_owned(),
    ];
    let fixture = PluginFixture::new("serializable-provided-delegate");
    let sources = [("Main.kt", PROVIDED)];
    let reference = fixture.kotlinc("main", &sources, &runtime, &switches);
    let krusty = fixture.krusty("main", &sources, &runtime, &switches);
    assert_same_classes_and_box(&reference, &krusty, &runtime);
}

/// The elements are chosen in shared code, so the program runs on every backend.
#[test]
fn the_shared_delegated_property_program_runs_on_the_jvm() {
    let (plugin, runtime) = plugin_and_runtime()
        .expect("the serialization plugin and runtime must be available to this regression");
    let switches = vec![format!("-Xplugin={}", plugin.display())];
    let fixture = PluginFixture::new("serializable-delegated-shared");
    let sources = [(
        "Main.kt",
        include_str!("box_regressions/serialization/delegatedPropertyElements.kt"),
    )];
    let reference = fixture.kotlinc("main", &sources, &runtime, &switches);
    let krusty = fixture.krusty("main", &sources, &runtime, &switches);
    assert_same_classes_and_box(&reference, &krusty, &runtime);
}
