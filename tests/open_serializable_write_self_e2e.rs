//! An inheritable serializable class publishes its `write$Self` like kotlinc.
//!
//! kotlinc's serialization plugin keeps a final class's `write$Self` internal, so its JVM name
//! carries the module (`write$Self$main`). An open or abstract class's subclass, possibly in
//! another module, calls it, so it is public under its plain name, and so is the
//! deserialization constructor's metadata. An open or abstract class's metadata also lists its own
//! elements in program order (`propertiesNamesInProgramOrder`), leaving out a `@Transient`
//! property. A `write$Self` without elements is a bare `return` with no line.

use super::common::compare_with_kotlinc_plugin;
use super::serialization_companion_byte_parity_e2e::plugin_and_runtime;

const SRC: &str = "import kotlinx.serialization.Serializable\n\
                   import kotlinx.serialization.Transient\n\
                   @Serializable\n\
                   open class Base(val id: Int, @Transient val cache: Int = 0, val label: String)\n\
                   @Serializable\n\
                   internal open class Empty\n\
                   @Serializable\n\
                   class Plain\n\
                   @Serializable\n\
                   abstract class Shape(val sides: Int, @Transient val area: Double = 0.0, val name: String)\n";

fn assert_byte_identical(class: &str) {
    let (plugin, cp) = plugin_and_runtime()
        .expect("the serialization plugin and runtime must be available to this regression");
    let extra = vec![format!("-Xplugin={}", plugin.display())];
    let built =
        compare_with_kotlinc_plugin("OpenSerializableWriteSelf", SRC, class, &cp, "25", &extra)
            .expect("the reference compiler and javap must be available to this regression");
    assert!(
        built.krusty_bytes == built.reference_bytes,
        "{class} must be byte-identical to kotlinc's:\n--- kotlinc\n{}\n--- krusty\n{}",
        built.reference,
        built.krusty
    );
}

#[test]
fn an_open_class_publishes_its_write_self_and_element_order() {
    assert_byte_identical("Base");
}

#[test]
fn an_open_class_serializer_calls_the_public_write_self() {
    assert_byte_identical("Base$$serializer");
}

#[test]
fn an_open_class_without_elements_has_a_lineless_write_self() {
    assert_byte_identical("Empty");
}

#[test]
fn an_abstract_class_publishes_its_write_self() {
    assert_byte_identical("Shape");
}

#[test]
fn a_sealed_class_publishes_the_serial_element_order_of_its_release() {
    let source = r#"
        import kotlinx.serialization.Serializable
        import kotlinx.serialization.Transient

        @Serializable
        sealed class Shape(val sides: Int, @Transient val cached: Int = 0, val label: String)

        @Serializable
        class Circle : Shape(0, label = "circle")
    "#;
    let (plugin, cp) = plugin_and_runtime()
        .expect("the serialization plugin and runtime must be available to this regression");
    let extra = vec![format!("-Xplugin={}", plugin.display())];
    let built = compare_with_kotlinc_plugin(
        "SealedSerializablePropertyOrder",
        source,
        "Shape",
        &cp,
        "25",
        &extra,
    )
    .expect("the reference compiler and javap must be available to this regression");
    let serial_names = |bytes: &[u8]| {
        krusty::jvm::classreader::parse_class(bytes)
            .expect("readable sealed class")
            .meta
            .serial_element_names
            .into_vec()
            .into_iter()
            .map(|element| element.name)
            .collect::<Vec<_>>()
    };
    assert_eq!(
        serial_names(&built.krusty_bytes),
        serial_names(&built.reference_bytes),
    );
}

#[test]
fn a_final_class_without_elements_has_a_lineless_write_self() {
    assert_byte_identical("Plain");
}
