//! The JVM realization of the unsigned member operations the provider-boundary realization layer
//! classifies (`builtin_member_realization::unsigned_member_operation`).
//!
//! On a JDK 8+ target kotlinc does not call or inline these stdlib declarations. A call to
//! `UInt.compareTo(UInt)`, `div(UInt)`, `rem(UInt)` or `toString()` (and the `ULong` ones) is the
//! JDK's own unsigned operation on the carrier, whatever the stdlib's own implementation looks like
//! (kotlinc's `IntrinsicMethods` maps the declaration, not its body). The stdlib's inline bodies are what kotlinc emits
//! only where it builds the call itself, such as the counted-loop comparator. Which declarations these
//! are is decided by that classification; this module applies the realization to every classified
//! member, so a classified member can never keep its ordinary stdlib call or inline body.

use crate::jvm::metadata::MetaFn;
use crate::libraries::builtin_declaration::BuiltinMemberDeclaration;
use crate::libraries::builtin_member_realization::{
    self as rules, UnsignedElement, UnsignedMemberOperation,
};
use crate::libraries::{CompilerIntrinsic, InlineKind, LibraryMember, MemberRealization};
use crate::types::{type_name, TypeName};

/// Applies builtin unsigned-range, iterator-next, arithmetic, and bitwise realizations to a
/// declared classpath member when its metadata facts match.
pub(super) fn realize_declared_member(
    owner: TypeName,
    declaration: &MetaFn,
    member: &mut LibraryMember,
) {
    let facts = BuiltinMemberDeclaration {
        owner,
        name: &member.name,
        params: &member.params,
        ret: member.ret,
        is_property: false,
        is_operator: declaration.is_operator(),
        is_infix: declaration.is_infix(),
        annotations: &member.annotations,
    };
    let range = rules::unsigned_range_construction(&facts);
    let operation = rules::unsigned_member_operation(&facts);
    let unsigned_bitwise = rules::unsigned_bitwise_intrinsic(&facts);
    if let Some(realization) = range.or_else(|| rules::primitive_iterator_next(&facts)) {
        member.realization = realization;
    }
    if let Some((element, operation)) = operation {
        realize_unsigned_member(element, operation, member);
    }
    if let Some(intrinsic) = unsigned_bitwise {
        realize_unsigned_bitwise_member(intrinsic, member);
    }
}

/// Realizes `member`, classified as `operation` on `element`. JDK unsigned arithmetic and
/// `toString` become the JDK method. Bitwise members become the primitive intrinsic and lose the
/// stdlib inline body; the call-site result type supplies `constructor-impl`.
pub(super) fn realize_unsigned_member(
    element: UnsignedElement,
    operation: UnsignedMemberOperation,
    member: &mut LibraryMember,
) {
    realize_jdk_unsigned_member(element, operation, member);
}

/// Attach an already classified primitive operation directly to its exact declaration. The source
/// signature selected the intrinsic; the JVM value-class boundary owns its physical result shape.
pub(super) fn realize_unsigned_bitwise_member(
    intrinsic: CompilerIntrinsic,
    member: &mut LibraryMember,
) {
    member.realization = MemberRealization::Intrinsic(intrinsic);
    member.inline = InlineKind::None;
    member.inline_body_plan = None;
}

/// The JVM descriptor of `element`'s carrier and the JDK class whose static methods implement its
/// unsigned operations.
const fn jdk_carrier(element: UnsignedElement) -> (&'static str, &'static str) {
    match element {
        UnsignedElement::UInt => ("I", "java/lang/Integer"),
        UnsignedElement::ULong => ("J", "java/lang/Long"),
    }
}

/// Whether a member of `UInt` or `ULong`, declared by `declaration_owner` and realized on
/// `physical_owner`, is the JDK's own unsigned operation on its carrier. kotlinc's
/// `IntrinsicMethods` implements exactly those declarations with an intrinsic method of its own
/// instead of a call of the declaration.
pub fn realizes_jdk_unsigned_operation(
    declaration_owner: Option<crate::types::SemanticCallableOwner>,
    physical_owner: TypeName,
) -> bool {
    let Some(crate::types::SemanticCallableOwner::Classifier(owner)) = declaration_owner else {
        return false;
    };
    let element = if owner == crate::types::wk::uint() {
        UnsignedElement::UInt
    } else if owner == crate::types::wk::ulong() {
        UnsignedElement::ULong
    } else {
        return false;
    };
    physical_owner == type_name(jdk_carrier(element).1)
}

/// Realizes `member`, classified as `operation` on `element`, as the JDK static method that
/// implements it on the carrier, with the receiver passed as its first argument.
fn realize_jdk_unsigned_member(
    element: UnsignedElement,
    operation: UnsignedMemberOperation,
    member: &mut LibraryMember,
) {
    let (carrier, jdk_owner) = jdk_carrier(element);
    let (jdk_name, descriptor) = match operation {
        UnsignedMemberOperation::CompareTo => ("compareUnsigned", format!("({carrier}{carrier})I")),
        UnsignedMemberOperation::Divide => {
            ("divideUnsigned", format!("({carrier}{carrier}){carrier}"))
        }
        UnsignedMemberOperation::Remainder => (
            "remainderUnsigned",
            format!("({carrier}{carrier}){carrier}"),
        ),
        UnsignedMemberOperation::ToString => {
            ("toUnsignedString", format!("({carrier})Ljava/lang/String;"))
        }
    };
    member.owner = Some(type_name(jdk_owner));
    member.physical_name = Some(jdk_name.to_string());
    member.descriptor = descriptor;
    member.realization = MemberRealization::Direct {
        pass_receiver: true,
    };
    member.inline = InlineKind::None;
    member.inline_body_plan = None;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::Ty;

    fn realized(
        element: UnsignedElement,
        operation: UnsignedMemberOperation,
        mut member: LibraryMember,
    ) -> (
        Option<String>,
        Option<String>,
        String,
        MemberRealization,
        bool,
    ) {
        realize_unsigned_member(element, operation, &mut member);
        (
            member.owner.map(|owner| owner.render()),
            member.physical_name,
            member.descriptor,
            member.realization,
            member.inline == InlineKind::None && member.inline_body_plan.is_none(),
        )
    }

    /// Whatever realization, descriptor or inline body the stdlib member arrived with, a classified
    /// operation becomes the JDK method: none of those shapes can keep the ordinary stdlib path.
    #[test]
    fn every_classified_member_becomes_its_jdk_operation() {
        let direct = || {
            let mut member = LibraryMember::new(
                "compareTo-WZ4Q5Ns".to_owned(),
                vec![Ty::UInt],
                Ty::Int,
                "(II)I".to_owned(),
            );
            member.realization = MemberRealization::Direct {
                pass_receiver: true,
            };
            member
        };
        let dispatched = || {
            let mut member = direct();
            member.realization = MemberRealization::Dispatch;
            member
        };
        let boxed_descriptor = || {
            let mut member = direct();
            member.descriptor = "(Lkotlin/UInt;)I".to_owned();
            member
        };
        let inline = || {
            let mut member = direct();
            member.inline = InlineKind::CanInline;
            member
        };
        let expected = (
            Some("java/lang/Integer".to_owned()),
            Some("compareUnsigned".to_owned()),
            "(II)I".to_owned(),
            MemberRealization::Direct {
                pass_receiver: true,
            },
            true,
        );
        for member in [direct(), dispatched(), boxed_descriptor(), inline()] {
            assert_eq!(
                realized(
                    UnsignedElement::UInt,
                    UnsignedMemberOperation::CompareTo,
                    member
                ),
                expected
            );
        }
        let long_member = LibraryMember::new(
            "toString-impl".to_owned(),
            Vec::new(),
            Ty::String,
            "(J)Ljava/lang/String;".to_owned(),
        );
        assert_eq!(
            realized(
                UnsignedElement::ULong,
                UnsignedMemberOperation::ToString,
                long_member
            ),
            (
                Some("java/lang/Long".to_owned()),
                Some("toUnsignedString".to_owned()),
                "(J)Ljava/lang/String;".to_owned(),
                MemberRealization::Direct {
                    pass_receiver: true,
                },
                true,
            )
        );
    }

    #[test]
    fn a_bitwise_member_becomes_the_primitive_intrinsic_and_drops_its_inline_body() {
        let mut member = LibraryMember::new(
            "shr-pVg5ArA".to_owned(),
            vec![Ty::Int],
            Ty::UInt,
            "(II)I".to_owned(),
        );
        member.owner = Some(type_name("kotlin/UInt"));
        member.inline = InlineKind::CanInline;
        realize_unsigned_bitwise_member(
            CompilerIntrinsic::PrimitiveUnsignedShiftRight,
            &mut member,
        );
        assert_eq!(
            member.realization,
            MemberRealization::Intrinsic(CompilerIntrinsic::PrimitiveUnsignedShiftRight)
        );
        assert_eq!(
            member.owner.map(|owner| owner.render()),
            Some("kotlin/UInt".to_owned())
        );
        assert_eq!(member.descriptor, "(II)I");
        assert!(member.inline == InlineKind::None && member.inline_body_plan.is_none());

        let mut inverted = LibraryMember::new(
            "inv-s-VKNKU".to_owned(),
            Vec::new(),
            Ty::ULong,
            "(J)J".to_owned(),
        );
        inverted.inline = InlineKind::MustInline;
        realize_unsigned_bitwise_member(CompilerIntrinsic::PrimitiveBitNot, &mut inverted);
        assert_eq!(
            inverted.realization,
            MemberRealization::Intrinsic(CompilerIntrinsic::PrimitiveBitNot)
        );
        assert!(inverted.inline == InlineKind::None && inverted.inline_body_plan.is_none());
    }
}
