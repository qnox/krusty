//! A published class's members that no provider records.

use crate::klib_libraries::tests::unrecorded_members::recomposer_unrecorded_members;

/// A member of a published class that the library serializes with a body but no provider records
/// (an internal or private one) is read as a private class member: only its class's bodies call it.
#[test]
fn a_member_with_no_provider_record_is_a_private_class_member_of_its_published_class() {
    let (libraries, class, internal) = recomposer_unrecorded_members();
    let bodies = libraries.declaration_bodies();
    for identity in &internal {
        assert!(
            crate::klib_lowering::is_private_class_member(bodies, identity, &class),
            "{identity:?} is a member its class's own bodies emit"
        );
    }
}
