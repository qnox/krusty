//! The JVM realization of a library value class's members that its class file declares as statics
//! over the carrier.

use crate::jvm::classreader::{ClassInfo, MethodSig};
use crate::libraries::{InlineKind, LibraryMember, MemberRealization};
use crate::types::TypeName;

/// Realizes the generated `hashCode()` of value class `owner` as the static `hashCode-impl` its
/// class file declares, receiving the carrier. kotlinc calls and reflects every value class's
/// `hashCode` so, not only the unsigned ones.
pub(super) fn realize_hash_code_impl(
    ci: &ClassInfo,
    m: &MethodSig,
    owner: TypeName,
    member: &mut LibraryMember,
) {
    let Some(realized) = (member.name == "hashCode"
        && member.params.is_empty()
        && !m.is_static()
        && ci.meta.is_value
        && ci.meta.inline.is_some())
    .then(|| {
        ci.methods
            .iter()
            .find(|candidate| candidate.name == "hashCode-impl" && candidate.is_static())
    })
    .flatten() else {
        return;
    };
    member.owner = Some(owner);
    member.physical_name = Some("hashCode-impl".to_string());
    member.descriptor = realized.descriptor.clone();
    member.realization = MemberRealization::Direct {
        pass_receiver: true,
    };
    member.inline = InlineKind::None;
    member.inline_body_plan = None;
}
