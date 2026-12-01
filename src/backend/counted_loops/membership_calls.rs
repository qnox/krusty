//! The membership calls kotlinc's `RangeContainsLowering` compares instead of calling: a
//! `contains` call an `in` wrote whose receiver is a range literal.
//!
//! Checked FIR lowers `x in a..b` as kotlinc's fir2ir does, as the selected range operator and
//! `contains` calls. The calls are recognized here, after inline expansion, so a source body, an
//! inlined body and a KLIB body reach the same comparison. They are matched by the shapes of the
//! declarations they select, as kotlinc's handlers match them: a range is a literal when it is a
//! builtin scalar's range construction, the stdlib `until` over progression element types, the
//! stdlib floating-point `rangeTo`, or the stdlib `rangeTo` of a `Comparable` receiver; `contains`
//! is any member of that range, a stdlib `contains` extension on a `ClosedRange`, or, for a
//! reference value over a counted range, the generic `Iterable<T>.contains`.

use super::super::{BackendCallableFact, BackendClassifierSource, CheckedBackendCallables};
use crate::fir::FirRangeOperation;
use crate::ir::{Callee, ExprId, IrCallOperator, IrCheckedOperation, IrExpr, IrFile};
use crate::libraries::ExternalCallableKind;
use crate::types::{type_name, SemanticCallableOwner, Ty, TyKind};

use super::contains::Membership;

/// A recognized membership call: the test it stands for and the range literal it no longer builds.
pub(super) struct MembershipCall {
    pub(super) test: MembershipTest,
    pub(super) range: ExprId,
}

/// How a recognized membership compares its value with the bounds.
pub(super) enum MembershipTest {
    /// In the widest numeric type of the bounds and the value.
    Scalar(Membership),
    /// A reference value, as the counted element it may box.
    Element(Membership),
    /// Through `Comparable.compareTo` of the value with each bound (`ComparableRangeInfo`).
    Comparable(ComparableMembership),
}

/// Membership in the closed range the stdlib's `Comparable` `rangeTo` builds.
pub(super) struct ComparableMembership {
    pub(super) value: ExprId,
    pub(super) start: ExprId,
    pub(super) end: ExprId,
    /// `Comparable<T>` for the range's element `T`: the view the value calls `compareTo` through.
    pub(super) view: Ty,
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

/// What a range literal builds: a range of a scalar, or of a `Comparable` element.
#[derive(Clone, Copy)]
enum LiteralKind {
    Scalar(FirRangeOperation),
    /// `ComparableRangeToHandler`: the `rangeTo` of a `Comparable` receiver, whose result's one
    /// type argument is the element.
    Comparable,
}

/// The bounds of a range literal and the types its builder received them at.
struct RangeLiteral {
    kind: LiteralKind,
    /// The range's own checked type.
    ty: Ty,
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
    let IrExpr::Call {
        callee,
        dispatch_receiver,
        args,
    } = ir.expr(expression)
    else {
        return None;
    };
    // kotlinc's `RangeContainsLowering` keys on the `in` operator's statement origin: an explicit
    // `(a..b).contains(x)` stays a call.
    let Callee::External {
        target,
        extension_receiver_parameter,
        operator: Some(IrCallOperator::In),
        ..
    } = &**callee
    else {
        return None;
    };
    let role = contains_role(callables.callable(*target)?, classifiers)?;
    let (range, value) =
        receiver_and_value(*dispatch_receiver, args, *extension_receiver_parameter)?;
    let literal = range_literal(ir, callables, classifiers, range)?;
    let value_type = ir.checked_type(value)?;
    // A stdlib extension returns false for a null argument (`IntRange.contains(Int?)`); kotlinc
    // calls it.
    if role == ContainsRole::Closed && value_type.is_nullable() {
        return None;
    }
    let operation = match literal.kind {
        LiteralKind::Scalar(operation) => operation,
        LiteralKind::Comparable => {
            // `contains` of a `ClosedRange<T>` takes a `T`: the `Comparable` element itself, never
            // a primitive kotlinc's numeric header would compare instead.
            if role != ContainsRole::Closed || !value_type.is_reference() {
                return None;
            }
            let [element] = *literal.ty.type_args() else {
                return None;
            };
            ir.range_runtime.comparable_compare_to.as_ref()?;
            return Some(MembershipCall {
                test: MembershipTest::Comparable(ComparableMembership {
                    value,
                    start: literal.start,
                    end: literal.end,
                    view: Ty::obj_args_name(crate::types::wk::comparable(), &[element]),
                }),
                range,
            });
        }
    };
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
    let membership = Membership {
        operation,
        value,
        start: literal.start,
        end: literal.end,
        comparison,
    };
    Some(MembershipCall {
        test: if widened {
            MembershipTest::Element(membership)
        } else {
            MembershipTest::Scalar(membership)
        },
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
/// `UntilHandler`, floating-point `rangeTo` and `ComparableRangeToHandler` headers read it. `downTo` builds a progression,
/// which is not a closed range, and a floating-point `rangeUntil` an `OpenEndRange`: membership in
/// either calls its `contains`.
fn range_literal(
    ir: &IrFile,
    callables: &CheckedBackendCallables,
    classifiers: &dyn BackendClassifierSource,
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
                kind: LiteralKind::Scalar(operation),
                ty: ir.checked_type(range)?,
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
            let kind = range_builder(callables.callable(*target)?, classifiers)?;
            // A Java receiver keeps the assertion that guarded the builder's call: kotlinc checks
            // it before comparing too.
            let (start, end) =
                receiver_and_value(*dispatch_receiver, args, *extension_receiver_parameter)?;
            Some(RangeLiteral {
                kind,
                ty: ir.checked_type(range)?,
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
    match (fact.declaration_owner?, fact.kind) {
        (SemanticCallableOwner::Classifier(_), ExternalCallableKind::Member)
            if fact.params.len() == 1 =>
        {
            Some(ContainsRole::Closed)
        }
        (SemanticCallableOwner::Package(package), ExternalCallableKind::Extension) => {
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
/// header handlers match, in their order: `S.until(to: E)` over progression element types
/// (`UntilHandler`), `F.rangeTo(that: G)` over `Float` or `Double` (`FloatingPointRangeToHandler`),
/// and `rangeTo` of a receiver that is a `Comparable` (`ComparableRangeToHandler`). Only the stdlib
/// declares in `kotlin.ranges`.
fn range_builder(
    fact: &BackendCallableFact,
    classifiers: &dyn BackendClassifierSource,
) -> Option<LiteralKind> {
    let (Some(SemanticCallableOwner::Package(package)), ExternalCallableKind::Extension) =
        (fact.declaration_owner, fact.kind)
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
            Some(LiteralKind::Scalar(FirRangeOperation::Until))
        }
        "rangeTo" if floating(receiver) && floating(end) => {
            Some(LiteralKind::Scalar(FirRangeOperation::Through))
        }
        "rangeTo"
            if receiver.kotlin_class_internal().is_some_and(|class| {
                classifiers.is_subclassifier(class, crate::types::wk::comparable())
            }) =>
        {
            Some(LiteralKind::Comparable)
        }
        _ => None,
    }
}
