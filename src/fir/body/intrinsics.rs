//! Builtin and classifier-contributed intrinsic operations carried on checked FIR expressions.

use crate::fir::ResolvedTy;

use super::{ExternalCallableId, FirCallTarget, FirSamConversion, FirTypeSubstitution};

/// An intrinsic's selected declaration, as the ordinary call a library keeps.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FirKeptCall {
    pub target: FirCallTarget,
    pub substitutions: Box<[FirTypeSubstitution]>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum FirIntrinsic {
    /// The exact `kotlin.assert` declaration selected by resolution. Its operands remain lazy until
    /// target realization: a disabled assertion evaluates neither the condition nor its message.
    Assert {
        mode: crate::types::AssertionMode,
    },
    ArrayGet,
    ArraySet,
    StringGet,
    /// `String.plus`, the member or the `String?` extension; `operator` when the source spelled it
    /// `+` rather than calling `plus`.
    StringPlus {
        operator: bool,
        inline_dependency: Option<ExternalCallableId>,
    },
    NullableAnyToString {
        inline_dependency: Option<ExternalCallableId>,
    },
    PrimitiveCompare {
        operand: ResolvedTy,
        /// A comparison of operands whose source types select the direct primitive operator.
        direct_relational: bool,
    },
    CoroutineContext,
    /// The selected stdlib coroutine primitive. Its function block is checked as an ordinary
    /// argument, but common lowering must inline that exact checked block against the current
    /// continuation rather than emit a call to the stdlib declaration's intrinsic-only stub.
    /// `callee` is the selected declaration's source name: the spliced block opens an inline frame
    /// named after it.
    SuspendCoroutineUninterceptedOrReturn {
        callee: Box<str>,
        /// The selected declaration as an ordinary call. A compilation that writes a library keeps
        /// the primitive a call, as kotlinc serializes it, and the program linking the library
        /// realizes it.
        kept_call: Option<Box<FirKeptCall>>,
    },
    UnsignedToString {
        source: ResolvedTy,
    },
    PrimitiveArrayNew {
        element: ResolvedTy,
    },
    /// `enumValueOf<T>(name)` of a reified type parameter, inside the inline function that declares
    /// it, named by inline specialization the same way.
    EnumValueOf {
        classifier: ResolvedTy,
        /// The selected standard-library declaration, which a library body that holds this
        /// operation is serialized as a call of.
        inline_dependency: Option<ExternalCallableId>,
    },
    /// `enumValues<T>()` of a reified type parameter, inside the inline function that declares it.
    /// Inline specialization names the enum; until then `classifier` is that parameter.
    EnumValues {
        classifier: ResolvedTy,
        /// The selected standard-library declaration, which a library body that holds this
        /// operation is serialized as a call of.
        inline_dependency: Option<ExternalCallableId>,
    },
    /// `enumEntries<T>()` of a reified type parameter, inside the inline function that declares
    /// it, named by inline specialization the same way.
    EnumEntries {
        classifier: ResolvedTy,
    },
}

/// Language-defined callable contributed by a classifier. Its identity is the classifier plus this
/// operation, never the source spelling or a platform method descriptor.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum FirClassifierCallable {
    EnumValues,
    /// The classifier's own implicit `valueOf` member — `E.valueOf(name)`.
    EnumValueOf,
    /// The standard library's top-level `enumValueOf<E>(name)`. It resolves to the same lookup as
    /// the member, but it is a different — and `inline` — declaration, so the two stay apart.
    TopLevelEnumValueOf,
    /// The standard library's top-level `enumEntries<E>()`, realized as `E.getEntries()`.
    EnumEntries,
    ArrayConstructor {
        element: ResolvedTy,
    },
    SamConstructor {
        conversion: Box<FirSamConversion>,
    },
}
