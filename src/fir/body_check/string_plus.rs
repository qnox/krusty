//! `String.plus`, recognized by its exact declaration signature: the member
//! `kotlin.String.plus(Any?): String`, and the extension `kotlin.plus(String?, Any?): String` the
//! checker selects for a nullable receiver. Checked FIR records either as
//! [`crate::fir::FirIntrinsic::StringPlus`].

use crate::libraries::{LibraryCallable, LibraryMember};
use crate::resolve::ResolvedExtensionCall;
use crate::types::{SemanticCallableOwner, Ty, KOTLIN_STRING};

/// The member `operator fun plus(other: Any?): String` declared by `kotlin.String`.
pub(super) fn is_string_plus_member(member: &LibraryMember) -> bool {
    member.declaration_owner == Some(SemanticCallableOwner::Classifier(KOTLIN_STRING))
        && member.name == "plus"
        && member.params == [nullable_any()]
        && member.ret == Ty::String
}

/// The extension `operator fun String?.plus(other: Any?): String` declared in package `kotlin`.
pub(super) fn is_string_plus_extension(extension: &ResolvedExtensionCall) -> bool {
    let callable = &extension.callable;
    callable.declaration_owner == KOTLIN_STRING.parent().map(SemanticCallableOwner::Package)
        && callable.name == "plus"
        && callable.context_count == 0
        && declared_signature(callable)
            == (
                Some(Ty::nullable(Ty::String)),
                &[nullable_any()][..],
                Ty::String,
            )
}

/// An extension's declared receiver, value parameters and result. A provider that decodes a
/// generic signature (Kotlin metadata on the JVM) publishes the Kotlin types there, beside its
/// platform parameter shapes; a KLIB provider publishes them as the parameters, receiver first.
fn declared_signature(callable: &LibraryCallable) -> (Option<Ty>, &[Ty], Ty) {
    match callable.generic_sig.as_deref() {
        Some(signature) if signature.formals.is_empty() => {
            (signature.receiver, &signature.params, signature.ret)
        }
        Some(_) => (None, &[], Ty::Error),
        None => match callable.params.split_first() {
            Some((receiver, params)) => (Some(*receiver), params, callable.ret),
            None => (None, &[], callable.ret),
        },
    }
}

fn nullable_any() -> Ty {
    Ty::nullable(Ty::obj("kotlin/Any"))
}
