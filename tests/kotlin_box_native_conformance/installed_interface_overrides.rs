//! Installed overrides of non-public interface members in an official-producer library.

use super::run_native_against_official_producer;

// PLATFORM-SPECIFIC: official Kotlin/Native KLIB production and linking. The complete portable
// Kotlin input is the shared multi-module regression.
//
/// A library body calls overrides of private interface members: the itable plan decides how each
/// installed override carries its values.
#[test]
fn native_library_body_calls_overrides_of_private_interface_members() {
    run_native_against_official_producer(
        include_str!(
            "../box_regressions/multimodule/DependencyBodyOverridesPrivateInterfaceMembers.kt"
        ),
        "DependencyBodyOverridesPrivateInterfaceMembers",
    );
}
