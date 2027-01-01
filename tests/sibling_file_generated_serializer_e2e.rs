//! `X.serializer()` of a `@Serializable` class another file declares.

use super::common;
use super::compiler_plugin_fixture::{assert_same_classes_and_box, PluginFixture};
use super::serialization_companion_byte_parity_e2e::plugin_and_runtime;

const PROGRAM: &str =
    include_str!("box_regressions/serialization/siblingFileGeneratedSerializer.kt");

#[test]
fn a_sibling_files_generated_serializer_is_called_as_kotlinc_calls_it() {
    let (plugin, runtime) = plugin_and_runtime()
        .expect("the serialization plugin and runtime must be available to this regression");
    let switches = vec![format!("-Xplugin={}", plugin.display())];
    let fixture = PluginFixture::new("sibling-file-generated-serializer");
    let declarations = common::program_file(PROGRAM, "Declarations.kt");
    let main = common::program_file(PROGRAM, "Main.kt");
    let sources = [
        ("Declarations.kt", declarations.as_str()),
        ("Main.kt", main.as_str()),
    ];
    let reference = fixture.kotlinc("main", &sources, &runtime, &switches);
    let krusty = fixture.krusty("main", &sources, &runtime, &switches);
    assert_same_classes_and_box(&reference, &krusty, &runtime);
}
