//! The selected builtin scalar member a call resolved to, recognized by its declaration: the
//! owning builtin classifier, the member name and its declared signature. Constant evaluation reads
//! the declaration the checker selected; it never takes a spelling at the call site for the member.

use crate::libraries::PrimitiveBinaryIntrinsic;
use crate::types::{builtin_semantic, SemanticCallableOwner, Ty};

use super::ResolvedCall;

/// The builtin arithmetic operation (`plus`, `minus`, `times`, `div`, `rem`) that `call` selected
/// on a signed numeric or `Char` receiver, from its owner, name and parameter and result types.
pub(super) fn selected_scalar_arithmetic(call: &ResolvedCall) -> Option<PrimitiveBinaryIntrinsic> {
    let ResolvedCall::Member(resolved) = call else {
        return None;
    };
    let member = &resolved.member;
    let SemanticCallableOwner::Classifier(owner) = member.declaration_owner? else {
        return None;
    };
    let owner = builtin_semantic(owner)?;
    let [parameter] = member.physical_params.as_slice() else {
        return None;
    };
    let operation = match member.name.as_str() {
        "plus" => PrimitiveBinaryIntrinsic::Add,
        "minus" => PrimitiveBinaryIntrinsic::Subtract,
        "times" => PrimitiveBinaryIntrinsic::Multiply,
        "div" => PrimitiveBinaryIntrinsic::Divide,
        "rem" => PrimitiveBinaryIntrinsic::Remainder,
        _ => return None,
    };
    let signature_matches = if owner == Ty::Char {
        // `Char.plus(Int): Char`, `Char.minus(Int): Char` and `Char.minus(Char): Int`.
        matches!(
            (operation, *parameter, member.ret),
            (PrimitiveBinaryIntrinsic::Add, Ty::Int, Ty::Char)
                | (PrimitiveBinaryIntrinsic::Subtract, Ty::Int, Ty::Char)
                | (PrimitiveBinaryIntrinsic::Subtract, Ty::Char, Ty::Int)
        )
    } else {
        is_signed_numeric(owner) && is_signed_numeric(*parameter) && is_signed_numeric(member.ret)
    };
    signature_matches.then_some(operation)
}

fn is_signed_numeric(ty: Ty) -> bool {
    matches!(
        ty,
        Ty::Byte | Ty::Short | Ty::Int | Ty::Long | Ty::Float | Ty::Double
    )
}
