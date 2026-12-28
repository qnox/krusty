//! The standard library's enum reflection intrinsics, which a KLIB body calls where its source
//! wrote `enumValueOf<T>(name)`, `enumValues<T>()` or `enumEntries<T>()`.
//!
//! The selected declaration is recognized by the operation its provider authenticated, and its
//! generic contract (one type parameter, no receiver, and the parameters and result the
//! operation's source declaration has) is checked against it. Body lowering realizes the call as
//! the common operation a source call of the intrinsic lowers to: the type argument names the
//! enum, which inline specialization binds when the argument is a reified parameter.

use crate::libraries::{CompilerIntrinsic, KlibBodyCallable};
use crate::types::{Ty, TyKind, TyParamName};

use super::decline::KlibBodyDeclineReason;

/// Which reflection operation a call selected.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum EnumReflection {
    /// `enumValueOf<T>(name: String): T`.
    ValueOf,
    /// `enumValues<T>(): Array<T>`.
    Values,
    /// `enumEntries<T>(): EnumEntries<T>`.
    Entries,
}

/// The selected declaration's generic call shape: its one type parameter, and its parameters and
/// result in terms of it.
pub(crate) struct EnumReflectionCall {
    pub(super) operation: EnumReflection,
    pub(super) formal: TyParamName,
    pub(super) params: Vec<Ty>,
    pub(super) result: Ty,
    /// The selected declaration as the file's checked call edges name it, when the linker
    /// records one: a body that a library is written from keeps it to serialize the call.
    pub(super) identity: Option<crate::fir::ExternalCallableId>,
}

fn mismatch(detail: &str) -> KlibBodyDeclineReason {
    KlibBodyDeclineReason::SignatureMismatch(detail.to_owned())
}

/// The enum reflection operation `selected` is, from the operation its provider authenticated and
/// the generic contract it published; `None` for any other declaration.
pub(super) fn authenticate(
    selected: KlibBodyCallable<'_>,
) -> Result<Option<EnumReflectionCall>, KlibBodyDeclineReason> {
    let operation = match selected.compiler_intrinsic() {
        Some(CompilerIntrinsic::EnumValueOf) => EnumReflection::ValueOf,
        Some(CompilerIntrinsic::EnumValues) => EnumReflection::Values,
        Some(CompilerIntrinsic::EnumEntries) => EnumReflection::Entries,
        _ => return Ok(None),
    };
    let Some(generic) = selected.generic_signature() else {
        return Err(mismatch(
            "an enum reflection intrinsic has no generic contract",
        ));
    };
    let [formal] = generic.formals.as_slice() else {
        return Err(mismatch(
            "an enum reflection intrinsic does not have one type parameter",
        ));
    };
    if !selected.is_top_level() || selected.context_count() != 0 || generic.receiver.is_some() {
        return Err(mismatch(
            "an enum reflection intrinsic has a different selected call shape",
        ));
    }
    let is_formal = |ty: Ty| matches!(ty.kind(), TyKind::TyParam(name, _) if name == *formal);
    let valid = match operation {
        EnumReflection::ValueOf => {
            generic.params.as_slice() == [Ty::String] && is_formal(generic.ret)
        }
        EnumReflection::Values => {
            generic.params.is_empty() && generic.ret.array_elem().is_some_and(is_formal)
        }
        EnumReflection::Entries => {
            generic.params.is_empty()
                && generic.ret.kotlin_class_internal().is_some_and(|owner| {
                    owner == crate::types::type_name("kotlin/enums/EnumEntries")
                })
                && generic.ret.type_args().len() == 1
                && is_formal(generic.ret.type_args()[0])
        }
    };
    if !valid {
        return Err(mismatch(
            "an enum reflection intrinsic has incompatible declared operand and result types",
        ));
    }
    Ok(Some(EnumReflectionCall {
        operation,
        formal: *formal,
        params: generic.params.clone(),
        result: generic.ret,
        identity: None,
    }))
}
