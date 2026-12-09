//! Constant semantics of an already selected numeric call.

use super::ResolvedCall;
use crate::fir::{ExternalCallableId, FirConstNumericUnary};
use crate::libraries::intrinsic_const_numeric::is_intrinsic_const;
use crate::types::{wk, SemanticCallableOwner, Ty};

pub(crate) fn selected_numeric_unary(
    selected: &ResolvedCall,
) -> Option<(ExternalCallableId, FirConstNumericUnary)> {
    match selected {
        ResolvedCall::Member(call) => {
            let member = &call.member;
            let SemanticCallableOwner::Classifier(owner) = member.declaration_owner? else {
                return None;
            };
            let receiver = crate::types::builtin_semantic(owner)?;
            let result = member.declared_ret.unwrap_or(member.ret);
            if member.stable_declaration.is_some()
                || member.suspend()
                || member.is_infix()
                || member.is_member_extension()
                || member.context_count != 0
                || member.call_sig.vararg_index.is_some()
                || !member
                    .declared_params
                    .as_deref()
                    .unwrap_or(&member.params)
                    .is_empty()
                || member
                    .generic_sig
                    .as_ref()
                    .is_some_and(|sig| !sig.formals.is_empty())
            {
                return None;
            }
            // The Kotlin builtin table treats these exact operators as intrinsic even on a
            // declaration without the annotation. The body folding policy is release-specific.
            let step = (member.is_operator()
                && result == receiver
                && (receiver.is_numeric_or_char() || receiver.is_unsigned()))
            .then(|| match member.name.as_str() {
                "inc" => Some(FirConstNumericUnary::Increment),
                "dec" => Some(FirConstNumericUnary::Decrement),
                _ => None,
            })
            .flatten();
            let operation = step.or_else(|| {
                (receiver.is_unsigned()
                    && (result.is_numeric() || result.is_unsigned())
                    && conversion_target(&member.name) == Some(result)
                    && is_intrinsic_const(&member.annotations))
                .then_some(FirConstNumericUnary::Conversion)
            })?;
            Some((member.external_identity?, operation))
        }
        ResolvedCall::Extension(call) => {
            let callable = &call.callable;
            let receiver = callable.source_receiver?;
            let result = callable.declared_ret.unwrap_or(callable.ret);
            let parameters = callable
                .declared_params
                .as_deref()
                .unwrap_or(&callable.params);
            (call.stable_declaration.is_none()
                && callable.declaration_owner
                    == Some(SemanticCallableOwner::Package(wk::kotlin_package()))
                && callable.context_count == 0
                && !callable.suspend
                && !call.vararg
                && call.params.is_empty()
                && parameters == [receiver]
                && callable
                    .generic_sig
                    .as_ref()
                    .is_none_or(|sig| sig.formals.is_empty())
                && receiver.is_numeric()
                && result.is_unsigned()
                && conversion_target(&callable.name) == Some(result)
                && is_intrinsic_const(&callable.annotations))
            .then_some((
                callable.external_identity?,
                FirConstNumericUnary::Conversion,
            ))
        }
        _ => None,
    }
}

fn conversion_target(name: &str) -> Option<Ty> {
    Some(match name {
        "toByte" => Ty::Byte,
        "toShort" => Ty::Short,
        "toInt" => Ty::Int,
        "toLong" => Ty::Long,
        "toFloat" => Ty::Float,
        "toDouble" => Ty::Double,
        "toUByte" => Ty::UByte,
        "toUShort" => Ty::UShort,
        "toUInt" => Ty::UInt,
        "toULong" => Ty::ULong,
        _ => return None,
    })
}
