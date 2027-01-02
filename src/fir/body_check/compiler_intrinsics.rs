//! Checked FIR construction for provider-selected compiler intrinsics.

use super::{BodyCheckFailure, BodyFirChecker};
use crate::ast::ExprId;
use crate::fir::{FirBinaryOperation, FirIntrinsic, FirKeptCall};
use crate::libraries::CompilerIntrinsic;
use crate::resolve::ResolvedTopLevelCall;
use crate::types::{AssertionCompilation, Ty};

pub(super) fn primitive_arithmetic(
    operation: FirBinaryOperation,
) -> Option<crate::libraries::PrimitiveBinaryIntrinsic> {
    use crate::libraries::PrimitiveBinaryIntrinsic::*;
    Some(match operation {
        FirBinaryOperation::Add => Add,
        FirBinaryOperation::Subtract => Subtract,
        FirBinaryOperation::Multiply => Multiply,
        FirBinaryOperation::Divide => Divide,
        FirBinaryOperation::Remainder => Remainder,
        _ => return None,
    })
}

pub(super) fn binary_operation(intrinsic: CompilerIntrinsic) -> Option<FirBinaryOperation> {
    Some(match intrinsic {
        CompilerIntrinsic::PrimitiveBinary(operation, _) => match operation {
            crate::libraries::PrimitiveBinaryIntrinsic::Add => FirBinaryOperation::Add,
            crate::libraries::PrimitiveBinaryIntrinsic::Subtract => FirBinaryOperation::Subtract,
            crate::libraries::PrimitiveBinaryIntrinsic::Multiply => FirBinaryOperation::Multiply,
            crate::libraries::PrimitiveBinaryIntrinsic::Divide => FirBinaryOperation::Divide,
            crate::libraries::PrimitiveBinaryIntrinsic::Remainder => FirBinaryOperation::Remainder,
        },
        CompilerIntrinsic::PrimitiveBitAnd => FirBinaryOperation::BitwiseAnd,
        CompilerIntrinsic::PrimitiveBitOr => FirBinaryOperation::BitwiseOr,
        CompilerIntrinsic::PrimitiveBitXor => FirBinaryOperation::BitwiseXor,
        CompilerIntrinsic::PrimitiveShiftLeft => FirBinaryOperation::ShiftLeft,
        CompilerIntrinsic::PrimitiveShiftRight => FirBinaryOperation::ShiftRight,
        CompilerIntrinsic::PrimitiveUnsignedShiftRight => FirBinaryOperation::UnsignedShiftRight,
        CompilerIntrinsic::ArrayFactory(_)
        | CompilerIntrinsic::ListStorageConstruction(_)
        | CompilerIntrinsic::IterableToList
        | CompilerIntrinsic::ThrowableConstructor { .. }
        | CompilerIntrinsic::ThrowableMessage
        | CompilerIntrinsic::ThrowableCause
        | CompilerIntrinsic::ClassName(_)
        | CompilerIntrinsic::ClassIsInstance
        | CompilerIntrinsic::ReinterpretBits
        | CompilerIntrinsic::ScalarInstruction(_)
        | CompilerIntrinsic::LinearMemory(_)
        | CompilerIntrinsic::FloatingIsNaN { .. }
        | CompilerIntrinsic::FloatingIsInfinite { .. }
        | CompilerIntrinsic::FloatingAdjacent { .. }
        | CompilerIntrinsic::CountLeadingZeroBits { .. }
        | CompilerIntrinsic::CountOneBits { .. }
        | CompilerIntrinsic::CharIsSurrogate(_)
        | CompilerIntrinsic::RadixToString { .. }
        | CompilerIntrinsic::SteadyTime(_)
        | CompilerIntrinsic::WallClockNanos
        | CompilerIntrinsic::StringRangeEquals
        | CompilerIntrinsic::StringIndexOf { .. }
        | CompilerIntrinsic::StringReplaceChar
        | CompilerIntrinsic::ArrayCopy { .. }
        | CompilerIntrinsic::UncheckedArrayGet { .. }
        | CompilerIntrinsic::UncheckedArraySet { .. }
        | CompilerIntrinsic::ArrayGet
        | CompilerIntrinsic::ArraySet
        | CompilerIntrinsic::ArraySize
        | CompilerIntrinsic::ArrayStorageCopy
        | CompilerIntrinsic::CharCode
        | CompilerIntrinsic::StringLength
        | CompilerIntrinsic::StringGet
        | CompilerIntrinsic::StringPlus
        | CompilerIntrinsic::StringCompare
        | CompilerIntrinsic::CompareValues
        | CompilerIntrinsic::StringSubSequence
        | CompilerIntrinsic::CharArrayToString(_)
        | CompilerIntrinsic::NullableAnyToString
        | CompilerIntrinsic::NumericConversion
        | CompilerIntrinsic::PrimitiveUnary(_)
        | CompilerIntrinsic::PrimitiveCompare
        | CompilerIntrinsic::BooleanNot
        | CompilerIntrinsic::PrimitiveHashCode
        | CompilerIntrinsic::PrimitiveEquals
        | CompilerIntrinsic::PrimitiveBitNot
        | CompilerIntrinsic::Assert { .. }
        | CompilerIntrinsic::AssertFailsWith
        | CompilerIntrinsic::AssertionSwitch
        | CompilerIntrinsic::Print
        | CompilerIntrinsic::Println
        | CompilerIntrinsic::StartCoroutine
        | CompilerIntrinsic::CoroutineContext
        | CompilerIntrinsic::CoroutineSuspended
        | CompilerIntrinsic::SuspendCoroutineUninterceptedOrReturn
        | CompilerIntrinsic::StartCoroutineUninterceptedOrReturn
        | CompilerIntrinsic::EnumValues
        | CompilerIntrinsic::EnumValueOf
        | CompilerIntrinsic::EnumEntries
        | CompilerIntrinsic::EnumName
        | CompilerIntrinsic::TypeOf
        | CompilerIntrinsic::IsEmpty
        | CompilerIntrinsic::IsNotEmpty
        | CompilerIntrinsic::Count
        | CompilerIntrinsic::TrimIndent
        | CompilerIntrinsic::TrimMargin
        | CompilerIntrinsic::TextTrim
        | CompilerIntrinsic::CollectionSizeOrDefault
        | CompilerIntrinsic::FloatingRangeMembership
        | CompilerIntrinsic::ClosedRangeContains
        | CompilerIntrinsic::RangeDownTo
        | CompilerIntrinsic::RangeUntil
        | CompilerIntrinsic::ProgressionStep
        | CompilerIntrinsic::ProgressionReversed
        | CompilerIntrinsic::WithIndex
        | CompilerIntrinsic::Indices(_)
        | CompilerIntrinsic::UnsignedCompare { .. }
        | CompilerIntrinsic::UnsignedDivide { .. }
        | CompilerIntrinsic::UnsignedRemainder { .. }
        | CompilerIntrinsic::ResultFailure(_)
        | CompilerIntrinsic::ResultFailureException
        | CompilerIntrinsic::PrimitiveIteratorNext
        | CompilerIntrinsic::CurrentContinuation
        | CompilerIntrinsic::ReturnIfSuspended
        | CompilerIntrinsic::InterceptedContinuation
        | CompilerIntrinsic::JsCode => return None,
    })
}

/// Operation and operand types of an exact compiler-supplied primitive binary declaration. The
/// operand carriers are the provider-owned rule shared with target realization of references.
pub(super) fn binary_semantics(
    intrinsic: CompilerIntrinsic,
    parameter: Ty,
    result: Ty,
) -> Option<(FirBinaryOperation, Ty, Ty)> {
    let operation = binary_operation(intrinsic)?;
    let (receiver, argument) =
        crate::libraries::builtin_member_realization::primitive_binary_operands(
            intrinsic, parameter, result,
        )?;
    Some((operation, receiver, argument))
}

/// Construct the intrinsic operation carried by a selected top-level declaration.
///
/// Selection and authentication have already happened at the provider boundary. A target-stdlib
/// intrinsic is not one of these: its call stays an ordinary call the target emitter realizes.
///
/// `assert` takes the file's explicit `-Xassertions` mode, else its platform's default. Under
/// [`AssertionCompilation::Legacy`] it is no intrinsic: the call stays an ordinary inline call.
pub(super) fn selected_top_level(
    operation: Option<CompilerIntrinsic>,
    assertions: Option<AssertionCompilation>,
    callee: &str,
) -> Option<FirIntrinsic> {
    match operation {
        Some(CompilerIntrinsic::Assert { platform_default }) => {
            match assertions.unwrap_or(platform_default) {
                AssertionCompilation::Legacy => None,
                AssertionCompilation::Checked(mode) => Some(FirIntrinsic::Assert { mode }),
            }
        }
        Some(CompilerIntrinsic::SuspendCoroutineUninterceptedOrReturn) => {
            Some(FirIntrinsic::SuspendCoroutineUninterceptedOrReturn {
                callee: callee.into(),
                kept_call: None,
            })
        }
        _ => None,
    }
}

impl BodyFirChecker<'_> {
    /// Intrinsic metadata for a selected library call, keeping the external declaration and
    /// substitutions on `suspendCoroutineUninterceptedOrReturn` when serialized to a library.
    pub(super) fn selected_library_intrinsic(
        &self,
        expression: ExprId,
        selected: &ResolvedTopLevelCall,
        dispatch_ty: Option<Ty>,
    ) -> Result<Option<FirIntrinsic>, BodyCheckFailure> {
        let intrinsic = selected_top_level(
            selected.callable.compiler_intrinsic,
            self.file.language.assertions,
            selected.callable.name.as_str(),
        );
        match intrinsic {
            Some(FirIntrinsic::SuspendCoroutineUninterceptedOrReturn { callee, .. })
                if selected.stable_declaration.is_none()
                    && selected.callable.external_identity.is_some() =>
            {
                let (target, substitutions) = self.external_call_target(
                    expression,
                    &selected.callable,
                    dispatch_ty,
                    selected.callable.params.iter().copied(),
                    None,
                    selected.callable.inline_body_plan.as_deref(),
                )?;
                Ok(Some(FirIntrinsic::SuspendCoroutineUninterceptedOrReturn {
                    callee,
                    kept_call: Some(Box::new(FirKeptCall {
                        target,
                        substitutions,
                    })),
                }))
            }
            other => Ok(other),
        }
    }
}
