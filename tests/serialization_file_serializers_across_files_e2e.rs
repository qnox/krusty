//! `@file:UseSerializers` naming serializers a sibling file declares. krusty only read the served
//! type of a serializer the same file declared, so the file did not compile.

use super::compiler_plugin_fixture::{assert_same_classes_and_box, PluginFixture};
use super::serialization_companion_byte_parity_e2e::plugin_and_runtime;

/// The shared regression program, which every lane runs.
const PROGRAM: &str = include_str!("box_regressions/serialization/fileSerializersAcrossFiles.kt");

#[test]
fn a_file_applies_serializers_another_file_declares_as_kotlinc_does() {
    let (plugin, runtime) = plugin_and_runtime()
        .expect("the serialization plugin and runtime must be available to this regression");
    let (head, main) = PROGRAM
        .split_once("// FILE: Main.kt\n")
        .expect("the program names its second file");
    let (_, serializers) = head
        .split_once("// FILE: Serializers.kt\n")
        .expect("the program names its first file");
    let switches = vec![format!("-Xplugin={}", plugin.display())];
    let fixture = PluginFixture::new("file-serializers-across-files");
    let sources = [("Serializers.kt", serializers), ("Main.kt", main)];
    let reference = fixture.kotlinc("main", &sources, &runtime, &switches);
    let krusty = fixture.krusty("main", &sources, &runtime, &switches);
    assert_same_classes_and_box(&reference, &krusty, &runtime);
}
