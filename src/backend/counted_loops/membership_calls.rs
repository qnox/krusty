//! The membership calls kotlinc's `RangeContainsLowering` compares instead of calling: a
//! `contains` call an `in` wrote whose receiver is a range literal.
//!
//! Checked FIR lowers `x in a..b` as kotlinc's fir2ir does, as the selected range operator and
//! `contains` calls. The calls are recognized here, after inline expansion, so a source body, an
//! inlined body and a KLIB body reach the same comparison. They are matched by the shapes of the
//! declarations they select, as kotlinc's handlers match them: a range is a literal when it is a
//! builtin scalar's range construction, the stdlib `until` over progression element types, or the
//! stdlib floating-point `rangeTo`; `contains` is any member of that range, a stdlib `contains`
//! extension on a `ClosedRange`, or, for a reference value over a counted range, the generic
//! `Iterable<T>.contains`.

use super::super::{BackendCallableFact, BackendClassifierSource, CheckedBackendCallables};
use crate::fir::FirRangeOperation;
use crate::ir::{
    Callee, ExprId, IrCheckedOperation, IrExpr, IrFile, IrNodeOrigin, IrOperatorOrigin,
};
use crate::libraries::ExternalCallableKind;
use crate::types::{type_name, SemanticCallableOwner, Ty, TyKind};

use super::contains::Membership;

/// A recognized membership call: the comparison, and whether the value is a reference compared
/// as the counted element it may box.
pub(super) struct MembershipCall {
    pub(super) membership: Membership,
    pub(super) widened: bool,
    /// The range literal the call no longer builds.
    pub(super) range: ExprId,
}

/// Which `contains` a membership call selects.
#[derive(Clone, Copy, PartialEq, Eq)]
enum ContainsRole {
    /// The range's own operator or a stdlib closed-range extension: a comparison in the widest
    /// numeric type of the bounds and the value.
    Closed,
    /// `Iterable<T>.contains`, which holds for a boxed element of the range.
    Iterable,
}

/// The bounds of a range literal and the types its builder received them at.
struct RangeLiteral {
    operation: FirRangeOperation,
    start: ExprId,
    end: ExprId,
    start_type: Ty,
    end_type: Ty,
}

/// `expression` as a membership in a range literal, when it is one.
pub(super) fn recognize(
    ir: &IrFile,
    callables: &CheckedBackendCallables,
    classifiers: &dyn BackendClassifierSource,
    expression: ExprId,
) -> Option<MembershipCall> {
    // kotlinc's `RangeContainsLowering` keys on the `in` operator's statement origin: an explicit
    // `(a..b).contains(x)` stays a call.
    if !matches!(
        ir.fir_origins.get(&expression),
        Some(IrNodeOrigin::Operator {
            operator: IrOperatorOrigin::In,
            ..
        })
    ) {
        return None;
    }
    let IrExpr::Call {
        callee,
        dispatch_receiver,
        args,
    } = ir.expr(expression)
    else {
        return None;
    };
    let Callee::External {
        target,
        extension_receiver_parameter,
        ..
    } = &**callee
    else {
        return None;
    };
    let role = contains_role(callables.callable(*target)?, classifiers)?;
    let (range, value) =
        receiver_and_value(*dispatch_receiver, args, *extension_receiver_parameter)?;
    let literal = range_literal(ir, callables, range)?;
    let value_type = ir.checked_type(value)?;
    // A stdlib extension returns false for a null argument (`IntRange.contains(Int?)`); kotlinc
    // calls it.
    if role == ContainsRole::Closed && value_type.is_nullable() {
        return None;
    }
    let (comparison, widened) = match role {
        ContainsRole::Closed => {
            let operands = [
                literal.start_type.range_operand_bound(),
                literal.end_type.range_operand_bound(),
                value_type.range_operand_bound(),
            ];
            if !operands.iter().copied().all(is_comparable_scalar) {
                return None;
            }
            // Unsigned membership is compared only between operands of one type; a mixed one
            // calls the overload the stdlib declares for it.
            let uniform = operands[0] == operands[1] && operands[1] == operands[2];
            if !uniform && operands.iter().any(|operand| operand.is_unsigned()) {
                return None;
            }
            let comparison = Ty::range_comparison_type(operands[0], operands[1], operands[2])?;
            if comparison.is_unsigned() && ir.range_runtime.unsigned_compare(comparison).is_none() {
                return None;
            }
            (comparison, false)
        }
        ContainsRole::Iterable => {
            let start = literal.start_type.range_operand_bound();
            if start != literal.end_type.range_operand_bound()
                || !matches!(start, Ty::Int | Ty::Long | Ty::Char)
                || !value_type.is_reference()
            {
                return None;
            }
            (start.range_counter_type()?, true)
        }
    };
    Some(MembershipCall {
        membership: Membership {
            operation: literal.operation,
            value,
            start: literal.start,
            end: literal.end,
            comparison,
        },
        widened,
        range,
    })
}

/// The range and the value of a `contains` call: a member's dispatch receiver and argument, or an
/// extension's receiver argument and value argument.
fn receiver_and_value(
    dispatch_receiver: Option<ExprId>,
    args: &[ExprId],
    extension_receiver_parameter: Option<u32>,
) -> Option<(ExprId, ExprId)> {
    match (dispatch_receiver, args, extension_receiver_parameter) {
        (Some(range), &[value], None) => Some((range, value)),
        (None, &[range, value], Some(0)) => Some((range, value)),
        _ => None,
    }
}

/// The range literal `range` builds, as kotlinc's `RangeToHandler`, `RangeUntilHandler`,
/// `UntilHandler` and floating-point `rangeTo` header read it. `downTo` builds a progression,
/// which is not a closed range, and a floating-point `rangeUntil` an `OpenEndRange`: membership in
/// either calls its `contains`.
fn range_literal(
    ir: &IrFile,
    callables: &CheckedBackendCallables,
    range: ExprId,
) -> Option<RangeLiteral> {
    match ir.expr(range) {
        IrExpr::Checked(checked) => match **checked {
            IrCheckedOperation::RangeConstruction {
                operation: operation @ (FirRangeOperation::Through | FirRangeOperation::OpenEnd),
                start,
                start_type,
                end,
                end_type,
                ..
            } => Some(RangeLiteral {
                operation,
                start,
                end,
                start_type,
                end_type,
            }),
            _ => None,
        },
        IrExpr::Call {
            callee,
            dispatch_receiver,
            args,
        } => {
            let Callee::External {
                target,
                extension_receiver_parameter,
                ..
            } = &**callee
            else {
                return None;
            };
            let operation = range_builder(callables.callable(*target)?)?;
            // A Java receiver keeps the assertion that guarded the builder's call: kotlinc checks
            // it before comparing too.
            let (start, end) =
                receiver_and_value(*dispatch_receiver, args, *extension_receiver_parameter)?;
            Some(RangeLiteral {
                operation,
                start,
                end,
                start_type: ir.checked_type(start)?,
                end_type: ir.checked_type(end)?,
            })
        }
        _ => None,
    }
}

/// A primitive kotlinc's `RangeContainsLowering` compares in.
fn is_comparable_scalar(ty: Ty) -> bool {
    matches!(
        ty,
        Ty::Int
            | Ty::Long
            | Ty::Char
            | Ty::Short
            | Ty::Byte
            | Ty::Double
            | Ty::Float
            | Ty::UInt
            | Ty::ULong
    )
}

/// A type kotlinc's progression handlers build a counted range of (`progressionElementTypes`).
fn is_progression_element(ty: Ty) -> bool {
    matches!(
        ty,
        Ty::Int
            | Ty::Long
            | Ty::Char
            | Ty::Short
            | Ty::Byte
            | Ty::UInt
            | Ty::ULong
            | Ty::UShort
            | Ty::UByte
    )
}

/// The `contains` `fact` declares, by the shape kotlinc's `RangeContainsLowering` matches:
/// - `contains(value): Boolean`, any member: the range literal its receiver is decides the
///   comparison;
/// - `operator fun R.contains(value): Boolean` in `kotlin.ranges`, for an `R` that is a
///   `ClosedRange` (`matchStdlibExtensionContainsCall`);
/// - `operator fun <T> Iterable<T>.contains(element: T): Boolean` in `kotlin.collections`.
fn contains_role(
    fact: &BackendCallableFact,
    classifiers: &dyn BackendClassifierSource,
) -> Option<ContainsRole> {
    if fact.name != "contains" || fact.ret != Ty::Boolean {
        return None;
    }
    match (fact.declaration_owner?, fact.kind, fact.source_receiver) {
        (SemanticCallableOwner::Classifier(_), ExternalCallableKind::Member, None)
            if fact.params.len() == 1 =>
        {
            Some(ContainsRole::Closed)
        }
        (SemanticCallableOwner::Package(package), ExternalCallableKind::Extension, Some(_)) => {
            let [receiver, value] = fact.params.as_slice() else {
                return None;
            };
            let TyKind::Obj(receiver_class, _) = receiver.kind() else {
                return None;
            };
            if package == type_name("kotlin/ranges")
                && classifiers
                    .is_subclassifier(receiver_class, type_name("kotlin/ranges/ClosedRange"))
            {
                Some(ContainsRole::Closed)
            } else if package == type_name("kotlin/collections")
                && receiver_class == type_name("kotlin/collections/Iterable")
                && receiver.type_args().len() == 1
                && matches!(value.kind(), TyKind::TyParam(..))
            {
                Some(ContainsRole::Iterable)
            } else {
                None
            }
        }
        _ => None,
    }
}

/// The range literal an extension builder in `kotlin.ranges` declares, by the shapes kotlinc's
/// header handlers match: `S.until(to: E)` over progression element types (`UntilHandler`) and
/// `F.rangeTo(that: G)` over `Float` or `Double` (`FloatingPointRangeToHandler`). Only the stdlib
/// declares in `kotlin.ranges`.
fn range_builder(fact: &BackendCallableFact) -> Option<FirRangeOperation> {
    let (Some(SemanticCallableOwner::Package(package)), ExternalCallableKind::Extension, Some(_)) =
        (fact.declaration_owner, fact.kind, fact.source_receiver)
    else {
        return None;
    };
    let &[receiver, end] = fact.params.as_slice() else {
        return None;
    };
    if package != type_name("kotlin/ranges") {
        return None;
    }
    let floating = |ty: Ty| matches!(ty, Ty::Double | Ty::Float);
    match fact.name.as_str() {
        "until" if is_progression_element(receiver) && is_progression_element(end) => {
            Some(FirRangeOperation::Until)
        }
        "rangeTo" if floating(receiver) && floating(end) => Some(FirRangeOperation::Through),
        _ => None,
    }
}
