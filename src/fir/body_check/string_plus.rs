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
    is_string_plus_extension_callable(&extension.callable)
}

/// Whether `callable` is `kotlin.plus(String?, Any?): String`.
pub(crate) fn is_string_plus_extension_callable(callable: &LibraryCallable) -> bool {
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

impl super::BodyFirChecker<'_> {
    /// The checked arguments of a `String.plus` `target`, each the concatenation operand
    /// [`Self::concatenation_operand`] makes of its `source` argument. Any other call's arguments
    /// are returned unchanged.
    pub(super) fn string_plus_arguments(
        &mut self,
        target: &crate::fir::FirCallTarget,
        sources: &[crate::ast::ExprId],
        mut arguments: Box<[crate::fir::FirCallArgument]>,
    ) -> Box<[crate::fir::FirCallArgument]> {
        if !matches!(
            target,
            crate::fir::FirCallTarget::Intrinsic {
                operation: crate::fir::FirIntrinsic::StringPlus { .. },
                ..
            }
        ) {
            return arguments;
        }
        if let ([source], [crate::fir::FirCallArgument::Expression { value, .. }]) =
            (sources, &mut *arguments)
        {
            *value = self.concatenation_operand(*source, *value);
        }
        arguments
    }

    /// The checked `value` of `source` as a string concatenation appends it. kotlinc types a call
    /// through an intersection override at the intersection of the override's results, not at the
    /// selected member's result the checker commits: a concatenation appends it at that
    /// intersection, whose representation is `Any?`, uncast (`append(Object)` on the JVM), where
    /// a consumer requiring the committed type casts it. `value` is viewed at `Any?` for that.
    pub(super) fn concatenation_operand(
        &mut self,
        source: crate::ast::ExprId,
        value: crate::fir::FirExprId,
    ) -> crate::fir::FirExprId {
        if !self.info.intersection_override_results.contains(&source) {
            return value;
        }
        let Some(origin) = self.body.expr(value).map(|operand| operand.origin) else {
            return value;
        };
        let any =
            crate::fir::ResolvedTy::new(nullable_any()).expect("Any? is a publishable FIR type");
        self.body.add_implicit_conversion(
            value,
            any,
            crate::fir::FirConversion {
                origin,
                kind: crate::fir::FirConversionKind::NullabilityWidening { to: any },
            },
        )
    }
}
