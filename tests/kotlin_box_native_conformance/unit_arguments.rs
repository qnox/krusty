//! A `Unit` argument of a library interface's generic member.

use super::run_native_against_official_producer;

/// A consumer passes `Unit` for the type parameter of a library interface's member: the argument is
/// the `Unit` instance in the erased reference slot.
#[test]
fn native_official_unit_passed_to_a_generic_interface_member_runs() {
    run_native_against_official_producer(
        include_str!("../box_regressions/multimodule/UnitPassedToGenericInterfaceMember.kt"),
        "UnitPassedToGenericInterfaceMember",
    );
}
