//! Which members of a class with a target-owned layout a support unit emits from their KLIB bodies
//! as functions of their receiver: the receiver members of a builtin value type, and the final
//! members of an extensible represented class.

use crate::klib_libraries::KlibDeclarationBodies;
use crate::libraries::KlibBodyCallable;

use super::callee_facts::KlibCalleeFacts;

/// Whether `candidate` is a member with a body of a builtin type whose members a support unit emits
/// as functions of their receiver value
/// ([`emits_receiver_members`](crate::libraries::KlibBodyClassContract::emits_receiver_members))
/// and whose layout the target does not own. A bodyless one is the target's to realize.
pub(crate) fn is_receiver_member(
    candidate: KlibBodyCallable<'_>,
    bodies: &KlibDeclarationBodies,
    callees: &KlibCalleeFacts<'_>,
) -> bool {
    let represented = matches!(
        candidate.declaration_owner(),
        Some(crate::types::SemanticCallableOwner::Classifier(owner))
            if callees.target_represents(owner)
    );
    candidate.is_member()
        && candidate.class_contract().is_some_and(|class| {
            if represented {
                callees.leaves_member(candidate)
                    || emits_represented_final_member(candidate, class, bodies)
            } else {
                class.emits_receiver_members()
            }
        })
        && bodies.function_has_body(candidate.identity()) == Some(true)
}

/// Whether the member `candidate` of a class the target lays out itself is emitted from its body
/// as a function of its receiver value: a final member of an extensible (open or abstract) class, whose subclasses inherit it; a final
/// represented class such as a string builder is a value the target owns wholesale. The body reads its
/// receiver through public members, which the target realizes as it does a source read; a body
/// that reads the layout declines.
pub(crate) fn emits_represented_final_member(
    candidate: KlibBodyCallable<'_>,
    class: &crate::libraries::KlibBodyClassContract,
    bodies: &KlibDeclarationBodies,
) -> bool {
    !class.is_value
        && !class.is_expect
        && class.kind == crate::libraries::TypeKind::Class
        && matches!(
            class.modality,
            crate::metadata::semantic::KotlinModality::Open
                | crate::metadata::semantic::KotlinModality::Abstract
        )
        && candidate.accessor().is_none()
        && bodies.is_final_function(candidate.identity())
}
