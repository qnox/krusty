//! A serializable superclass that a sibling file declares: the subclass's generated members call
//! that class's `write$Self` and deserialization constructor, as kotlinc's plugin does.

use super::compiler_plugin_fixture::{assert_same_classes_and_box, PluginFixture};
use super::serialization_companion_byte_parity_e2e::plugin_and_runtime;

/// The shared regression program, which every lane runs.
const PROGRAM: &str = include_str!("box_regressions/serialization/superclassAcrossFiles.kt");

#[test]
fn a_subclass_compiles_as_kotlinc_compiles_it_over_a_sibling_files_superclass() {
    let (plugin, runtime) = plugin_and_runtime()
        .expect("the serialization plugin and runtime must be available to this regression");
    let (head, main) = PROGRAM
        .split_once("// FILE: Main.kt\n")
        .expect("the program names its second file");
    let (_, bases) = head
        .split_once("// FILE: Bases.kt\n")
        .expect("the program names its first file");
    let switches = vec![format!("-Xplugin={}", plugin.display())];
    let fixture = PluginFixture::new("serializable-superclass-across-files");
    let sources = [("Bases.kt", bases), ("Main.kt", main)];
    let reference = fixture.kotlinc("main", &sources, &runtime, &switches);
    let krusty = fixture.krusty("main", &sources, &runtime, &switches);
    assert_same_classes_and_box(&reference, &krusty, &runtime);
}
