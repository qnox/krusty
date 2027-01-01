//! A default entry of a library object's member extension.

use super::run_native_against_official_producer;

/// A consumer calls a member extension of a library's companion object, leaving its default out:
/// the call reaches the declaration's default entry.
#[test]
fn native_official_member_extension_of_an_object_leaving_a_default_runs_the_default_entry() {
    run_native_against_official_producer(
        include_str!("../box_regressions/multimodule/OmittedDefaultOfObjectMemberExtension.kt"),
        "OmittedDefaultOfObjectMemberExtension",
    );
}
