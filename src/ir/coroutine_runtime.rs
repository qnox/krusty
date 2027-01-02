//! The stdlib declarations a suspend function's lowering calls, selected once by the handoff.
//!
//! A target's suspend lowering reads `COROUTINE_SUSPENDED` after every call that may suspend and
//! rethrows a failed resume as `Result.getOrThrow` does, whether or not the source names either. A
//! lowering that runs after checking cannot select a dependency declaration, so the handoff does:
//! it selects them through the compilation's symbol source and records their identities here, as it
//! does for the runtime declarations a plugin's generated code calls.

use crate::fir::{ExternalCallableId, ExternalPropertyId};

/// The dependency declarations the coroutine lowering of a file calls.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct IrCoroutineRuntime {
    /// `kotlin.coroutines.intrinsics.COROUTINE_SUSPENDED`.
    pub suspended: ExternalPropertyId,
    /// `kotlin.Result<*>.throwOnFailure()`, which rethrows a failed resume (`getOrThrow` inlines it).
    pub throw_on_failure: ExternalCallableId,
    /// The declared receiver type of [`Self::throw_on_failure`], the type its call passes.
    pub throw_on_failure_receiver: crate::types::Ty,
    /// `kotlin.createFailure(Throwable)`, the failure a `Result` holds (`Result.failure` inlines it).
    pub create_failure: ExternalCallableId,
    /// `kotlin.Result`'s constructor from the value it holds (`Result.success` inlines it).
    pub result_constructor: ExternalCallableId,
    /// `kotlin.Result.value`, the value or failure a `Result` holds.
    pub result_value: ExternalPropertyId,
    /// `kotlin.coroutines.Continuation.resumeWith(Result<Any?>)`.
    pub resume_with: ExternalCallableId,
    /// The provider declaration's un-applied `resumeWith` parameter type.
    pub resume_with_declared_parameter: crate::types::Ty,
    /// The provider declaration's un-applied `resumeWith` result type.
    pub resume_with_declared_result: crate::types::Ty,
    /// The exact `kotlin.coroutines.Continuation.context` property.
    pub context: ExternalPropertyId,
    /// The exact getter callable used by the Continuation property override contract.
    pub context_getter: ExternalCallableId,
    /// The declared type of `Continuation.context`.
    pub context_ty: crate::types::Ty,
    /// The selected property's receiver type, retained for its checked read.
    pub context_receiver_ty: crate::types::Ty,
    /// The continuation a target's stdlib declares for starting a `suspend fun main`, with its
    /// declared type: `kotlin.wasm.internal.EmptyContinuation`.
    pub launch_continuation: Option<(ExternalPropertyId, crate::types::Ty)>,
    /// The stdlib class a target's coroutine machine extends, when the target's runtime has one.
    pub base: Option<IrCoroutineBase>,
}

/// The target stdlib's internal coroutine base class: the class whose `intercepted()` wrapper and
/// resume protocol a machine inherits instead of re-implementing.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct IrCoroutineBase {
    /// The base class identity.
    pub class: crate::types::TypeName,
    /// Its constructor taking the completion continuation.
    pub constructor: ExternalCallableId,
    /// Its abstract resume entry point, which the machine overrides: `doResume()` on Wasm,
    /// `invokeSuspend(result)` on Native.
    pub resume_entry: ExternalCallableId,
    /// Whether the constructor also takes the machine's context, `completion?.context`, which the
    /// base's one-argument constructor derives from the completion.
    pub constructor_takes_context: bool,
    /// The entry's declared name, as the stdlib spells it.
    pub resume_entry_name: &'static str,
    /// The class declaring the entry, the base itself or one of its superclasses.
    pub resume_entry_owner: crate::types::TypeName,
    /// The entry's `Result` parameter, when the target's protocol passes the resumed value as an
    /// argument instead of through the base's inherited state.
    pub resume_entry_parameter: Option<crate::types::Ty>,
    /// The base's inherited slots a resume stores the value or failure in, when its entry takes no
    /// argument.
    pub inbox: Option<IrCoroutineInbox>,
}

/// The protected properties a base class's `resumeWith` fills before it calls its resume entry:
/// `result` on a success, `exception` on a failure.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct IrCoroutineInbox {
    /// The property holding the resumed value.
    pub result: ExternalPropertyId,
    /// The declared type of [`Self::result`].
    pub result_ty: crate::types::Ty,
    /// The property holding the resumed failure.
    pub exception: ExternalPropertyId,
    /// The declared type of [`Self::exception`].
    pub exception_ty: crate::types::Ty,
}
