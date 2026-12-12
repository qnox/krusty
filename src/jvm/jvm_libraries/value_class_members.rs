//! The JVM realization of a library value class's members that its class file declares as statics
//! over the carrier.

use crate::libraries::{InlineKind, LibraryMember, MemberRealization};
use crate::types::TypeName;

/// Realizes the generated `hashCode()` of value class `owner` as the static `hashCode-impl` its
/// class file declares (`descriptor`), receiving the carrier. kotlinc calls and reflects every
/// value class's `hashCode` so, not only the unsigned ones.
pub(super) fn realize_hash_code(owner: TypeName, descriptor: &str, member: &mut LibraryMember) {
    member.owner = Some(owner);
    member.physical_name = Some("hashCode-impl".to_string());
    member.descriptor = descriptor.to_string();
    member.realization = MemberRealization::Direct {
        pass_receiver: true,
    };
    member.inline = InlineKind::None;
    member.inline_body_plan = None;
}
