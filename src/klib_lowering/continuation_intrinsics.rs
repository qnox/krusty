//! The continuation intrinsics, which a KLIB body calls where kotlinc's pre-serialization inliner
//! expanded `suspendCoroutineUninterceptedOrReturn<T>(block)` into
//! `returnIfSuspended<T>(block(getContinuation<T>()))`: Native's pair, which its provider
//! authenticates, and Kotlin/Wasm's `getContinuation<T>()` and `suspendOrReturn<T>(blockResult)`,
//! which are recognized here by their exact declared signature.
//!
//! Together the two are that one suspension point: the body's own continuation handed to the
//! block, and the block's answer taken as the point's outcome. Body lowering realizes them with
//! the same common operations a source call of the suspension primitive lowers to, so the
//! coroutine preparation sees one kind of suspension point whichever form reached it.

use crate::libraries::{CompilerIntrinsic, KlibBodyCallable};
use crate::types::{Ty, TyKind, TyParamName};

use super::decline::KlibBodyDeclineReason;

/// Which of the two intrinsics a call selected.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ContinuationIntrinsic {
    /// `getContinuation<T>()`: the enclosing suspend body's continuation.
    Current,
    /// `returnIfSuspended<T>(argument)`: the enclosing body suspends on `COROUTINE_SUSPENDED` and
    /// otherwise goes on with `argument` as its `T`.
    ReturnIfSuspended,
}

/// The selected declaration's generic call shape: its one type parameter, and its parameters and
/// result in terms of it.
pub(crate) struct ContinuationIntrinsicCall {
    pub(super) operation: ContinuationIntrinsic,
    pub(super) formal: TyParamName,
    pub(super) params: Vec<Ty>,
    pub(super) result: Ty,
}

fn mismatch(detail: &str) -> KlibBodyDeclineReason {
    KlibBodyDeclineReason::SignatureMismatch(detail.to_owned())
}

/// Kotlin/Wasm's continuation intrinsic `selected` is by its exact declaration: a top-level,
/// non-inline function of `kotlin.wasm.internal` that is either the non-suspend
/// `getContinuation<T>()` or the suspend `suspendOrReturn<T>(blockResult: Any?)`. The declared
/// operand and result types are checked against the same generic contract as Native's pair.
fn wasm_declared_operation(selected: KlibBodyCallable<'_>) -> Option<ContinuationIntrinsic> {
    let in_wasm_internal = matches!(
        selected.declaration_owner(),
        Some(crate::types::SemanticCallableOwner::Package(package))
            if package.matches("kotlin/wasm/internal")
    );
    let modifiers = selected.declaration_modifiers()?;
    if !in_wasm_internal
        || selected.kind() != crate::libraries::ExternalCallableKind::TopLevel
        || modifiers.is_inline
        || modifiers.has_reified_type_parameters
    {
        return None;
    }
    match (selected.name(), modifiers.is_suspend()) {
        ("getContinuation", false) => Some(ContinuationIntrinsic::Current),
        ("suspendOrReturn", true) => Some(ContinuationIntrinsic::ReturnIfSuspended),
        _ => None,
    }
}

/// The continuation intrinsic `selected` is, from the operation its provider authenticated or, for
/// Kotlin/Wasm's pair, its exact declaration, and the generic contract it published; `None` for
/// any other declaration.
pub(super) fn authenticate(
    selected: KlibBodyCallable<'_>,
) -> Result<Option<ContinuationIntrinsicCall>, KlibBodyDeclineReason> {
    let (operation, declared) = match selected.compiler_intrinsic() {
        Some(CompilerIntrinsic::CurrentContinuation) => (ContinuationIntrinsic::Current, false),
        Some(CompilerIntrinsic::ReturnIfSuspended) => {
            (ContinuationIntrinsic::ReturnIfSuspended, false)
        }
        Some(_) => return Ok(None),
        None => match wasm_declared_operation(selected) {
            Some(operation) => (operation, true),
            None => return Ok(None),
        },
    };
    // A declaration recognized only by its name and package is another function when its shape
    // differs; one a provider authenticated as the intrinsic must have the shape.
    let other = |detail: &str| {
        if declared {
            Ok(None)
        } else {
            Err(mismatch(detail))
        }
    };
    let Some(generic) = selected.generic_signature() else {
        return other("a continuation intrinsic has no generic contract");
    };
    let [formal] = generic.formals.as_slice() else {
        return other("a continuation intrinsic does not have one type parameter");
    };
    if !selected.is_top_level() || selected.context_count() != 0 || generic.receiver.is_some() {
        return other("a continuation intrinsic has a different selected call shape");
    }
    let is_formal = |ty: Ty| matches!(ty.kind(), TyKind::TyParam(name, _) if name == *formal);
    let any = Ty::nullable(Ty::obj_name(crate::types::wk::any()));
    let valid = match operation {
        ContinuationIntrinsic::Current => {
            generic.params.is_empty()
                && matches!(generic.ret.kind(), TyKind::Obj(owner, arguments)
                    if owner.matches("kotlin/coroutines/Continuation")
                        && matches!(arguments.as_slice(), &[argument] if is_formal(argument)))
        }
        ContinuationIntrinsic::ReturnIfSuspended => {
            generic.params.as_slice() == [any] && is_formal(generic.ret)
        }
    };
    if !valid {
        return other(
            "a continuation intrinsic has incompatible declared operand and result types",
        );
    }
    Ok(Some(ContinuationIntrinsicCall {
        operation,
        formal: *formal,
        params: generic.params.clone(),
        result: generic.ret,
    }))
}

/// The call shape of `selected` when it is `kotlin.coroutines.intrinsics`'
/// `suspendCoroutineUninterceptedOrReturn`, by its exact signature: the top-level
/// `fun <T> suspendCoroutineUninterceptedOrReturn(block: (Continuation<T>) -> Any?): T` of that
/// package. `None` for any other declaration, an overload of the same name included.
pub(super) fn unintercepted_suspension(
    selected: KlibBodyCallable<'_>,
) -> Option<super::body_lowering::UninterceptedSuspensionCall> {
    let declared_in_intrinsics = matches!(
        selected.declaration_owner(),
        Some(crate::types::SemanticCallableOwner::Package(package))
            if package.matches("kotlin/coroutines/intrinsics")
    );
    if !declared_in_intrinsics
        || selected.name() != "suspendCoroutineUninterceptedOrReturn"
        || selected.kind() != crate::libraries::ExternalCallableKind::TopLevel
        || selected.context_count() != 0
    {
        return None;
    }
    let [formal] = selected.generic_signature()?.formals.as_slice() else {
        return None;
    };
    let [parameter] = selected.params() else {
        return None;
    };
    let result = selected.ret();
    let is_result_formal = matches!(result.kind(), TyKind::TyParam(name, _) if name == *formal);
    let function_shape = matches!(parameter.non_null().kind(), TyKind::Fun(function)
        if !function.suspend
            && function.context_count == 0
            && !function.has_receiver
            && function.params.len() == 1
            && function.ret.is_nullable()
            && function.ret.non_null() == Ty::obj("kotlin/Any")
            && matches!(function.params[0].non_null().kind(), TyKind::Obj(owner, arguments)
                if owner.matches("kotlin/coroutines/Continuation")
                    && arguments.as_slice() == std::slice::from_ref(&result)));
    (is_result_formal && function_shape).then_some(
        super::body_lowering::UninterceptedSuspensionCall {
            parameter: *parameter,
            result,
            formal: *formal,
        },
    )
}

/// The `suspendCoroutineUninterceptedOrReturn<T>(block)` call shape `selected` is, authenticated
/// against its serialized `declaration`; `None` for any other declaration.
///
/// A body serialized without inlining before serialization calls the primitive itself, where a
/// prepared copy holds the two intrinsics above. Either form is the one suspension point: body
/// lowering invokes the block with the continuation of the body the call is lowered into.
pub(super) fn authenticate_unintercepted_suspension(
    selected: KlibBodyCallable<'_>,
    arena: &crate::metadata::klib_ir::tree::KlibIrArena,
    declaration: &crate::metadata::klib_ir::tree::KlibIrFunction,
) -> Result<Option<super::body_lowering::UninterceptedSuspensionCall>, KlibBodyDeclineReason> {
    let Some(call) = unintercepted_suspension(selected) else {
        return Ok(None);
    };
    let header = super::function_lowering::function_header(Some(selected), arena, declaration)?;
    let (serialized_parameters, serialized_result, contexts, extension, receiver) =
        header.linked_signature();
    let suspend = declaration.base.flags & crate::metadata::function_flags::IS_SUSPEND != 0;
    if !suspend
        || serialized_parameters != selected.params()
        || serialized_result != selected.ret()
        || contexts != 0
        || extension
        || receiver.is_some()
    {
        return Err(mismatch(
            "the selected suspension intrinsic disagrees with its serialized header",
        ));
    }
    Ok(Some(call))
}

/// Whether `selected` is the standard library's `kotlin.coroutines.coroutineContext`, whose
/// provider authenticated it as that intrinsic: the getter of a top-level property of no
/// parameters that reads the context of the body's own continuation, and has no body of its own
/// (it throws `NotImplementedError("Implemented as intrinsic")`).
pub(super) fn is_coroutine_context(
    selected: KlibBodyCallable<'_>,
) -> Result<bool, KlibBodyDeclineReason> {
    if selected.compiler_intrinsic() != Some(CompilerIntrinsic::CoroutineContext) {
        return Ok(false);
    }
    if !selected.is_top_level()
        || selected.context_count() != 0
        || !selected.params().is_empty()
        || selected.ret() != Ty::obj("kotlin/coroutines/CoroutineContext")
    {
        return Err(mismatch(
            "the coroutine context intrinsic has a different selected call shape",
        ));
    }
    Ok(true)
}
