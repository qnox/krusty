//! The serialization plugin copies a property's default into the methods it adds. A class the copy
//! writes, such as a suspend lambda's, is a class of its own, named and enclosed as kotlinc names
//! it in that method.

use super::compiler_plugin_fixture::{assert_same_classes_and_box, PluginFixture};
use super::serialization_companion_byte_parity_e2e::plugin_and_runtime;

/// The shared program runs on every backend; here its classes are compared with kotlinc's.
const SOURCE: &str =
    include_str!("box_regressions/serialization/copiedDefaultWritesItsOwnClasses.kt");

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
