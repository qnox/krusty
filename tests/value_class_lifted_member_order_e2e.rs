//! Where a value class's lambdas and local functions go among its members, against kotlinc.
//!
//! kotlinc's inline-class lowering adds the private primary `<init>` and the representation
//! members (`constructor-impl`, `box-impl`, `unbox-impl`, `equals-impl0`) after the declared
//! members and the `Any` overrides. The methods lifted out of member bodies, a local function's
//! `m_impl$local` and an indy lambda's `m_impl$lambda$0`, come after all of those, ahead of the
//! static initializer. krusty placed them after the last declared member, ahead of the boxed `Any`
//! overrides and `<init>`.

use super::common;

const SOURCE: &str = include_str!("box_regressions/liftedMembersRun.kt");

#[test]
fn lifted_members_follow_the_representation_members() {
    common::assert_classes_identical_to_kotlinc(
        "ValueClassLiftedMembers",
        &common::portable_sources::for_jvm(SOURCE),
        &["Text"],
    );
}
