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

/// A recognized membership call: the test it stands for and the range literal it no longer
/// builds, when its range is one.
pub(super) struct MembershipCall {
    pub(super) test: MembershipTest,
    pub(super) literal: Option<ExprId>,
}

/// How a recognized membership compares its value with the bounds.
pub(super) enum MembershipTest {
    /// In the widest numeric type of the bounds and the value.
    Scalar(Membership),
    /// A reference value, as the counted element it may box.
    Element(Membership),
    /// Through `Comparable.compareTo` of the value with each bound (`ComparableRangeInfo`).
    Comparable(ComparableMembership),
    /// From 0 until the size of an `indices` read's receiver (`IndicesHandler`).
    Indices(IndicesMembership),
    /// Between the `first` and `last` of a range value (`DefaultProgressionHandler`).
    Value(ValueMembership),
}

/// Membership in a value of a stdlib range class.
pub(super) struct ValueMembership {
    pub(super) value: ExprId,
    pub(super) range: ExprId,
    /// The range class the bounds are read from.
    pub(super) view: Ty,
    pub(super) bounds: crate::ir::IrRangeBounds,
    /// The widest numeric type of the bounds and the value.
    pub(super) comparison: Ty,
}

/// Membership in the `indices` of an array, a `Collection` or a `CharSequence`.
pub(super) struct IndicesMembership {
    pub(super) value: ExprId,
    /// The receiver of the `indices` read, whose size the range ends before.
    pub(super) receiver: ExprId,
    pub(super) bound: IndicesBound,
    /// The widest numeric type of the `Int` bounds and the value.
    pub(super) comparison: Ty,
}

/// How an `indices` range reads its receiver's size: the getter kotlinc's `IndicesHandler` calls
/// on the receiver as the class the `indices` extension declares it.
pub(super) enum IndicesBound {
    /// An array's own size.
    Array,
    /// The selected member property, read on the receiver as `view`.
    Member {
        property: crate::ir::IrRuntimeProperty,
        view: Ty,
    },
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
    let value_type = ir.checked_type(value)?;
    if let Some(indices) = indices_read(ir, callables, range) {
        // `IntRange.contains(Int?)` and a value of no primitive numeric class are called.
        if role != ContainsRole::Closed || !value_type.is_numeric() {
            return None;
        }
        let (receiver, bound) = indices;
        return Some(MembershipCall {
            test: MembershipTest::Indices(IndicesMembership {
                value,
                receiver,
                bound,
                comparison: Ty::range_comparison_type(Ty::Int, Ty::Int, value_type)?,
            }),
            literal: Some(range),
        });
    }
    let Some(literal) = range_literal(ir, callables, classifiers, range) else {
        return range_value(ir, range, value, value_type, role);
    };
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
                literal: Some(range),
            });
        }
    };
    let (comparison, widened) = match role {
        ContainsRole::Closed => (
            closed_comparison(ir, [literal.start_type, literal.end_type, value_type])?,
            false,
        ),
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
        literal: Some(range),
    })
}

/// The type a `contains` of a closed range compares its two bounds and value in, when the
/// stdlib declares what comparing them needs.
fn closed_comparison(ir: &IrFile, operands: [Ty; 3]) -> Option<Ty> {
    let operands = operands.map(Ty::range_operand_bound);
    if !operands.iter().copied().all(is_comparable_scalar) {
        return None;
    }
    let comparison = Ty::range_comparison_type(operands[0], operands[1], operands[2])?;
    if comparison.is_unsigned() && ir.range_runtime.unsigned_compare(comparison).is_none() {
        return None;
    }
    if comparison.is_unsigned()
        && operands.iter().any(|&operand| {
            operand != comparison
                && ir
                    .range_runtime
                    .unsigned_widening(operand, comparison)
                    .is_none()
        })
    {
        return None;
    }
    Some(comparison)
}

/// Membership in `range` when it is a value of a stdlib range class. Those step by one, so
/// kotlinc's `DefaultProgressionHandler` reads the two bounds and compares. A progression, a
/// `ClosedRange` and a nullable value keep their call.
fn range_value(
    ir: &IrFile,
    range: ExprId,
    value: ExprId,
    value_type: Ty,
    role: ContainsRole,
) -> Option<MembershipCall> {
    if role != ContainsRole::Closed || value_type.is_nullable() {
        return None;
    }
    // A `contains` declared on `ClosedRange` receives the range upcast to it.
    let range = match *ir.expr(range) {
        IrExpr::TypeOp {
            op: crate::ir::IrTypeOp::ImplicitCoercion,
            arg,
            upcast: true,
            ..
        } => arg,
        _ => range,
    };
    // A smart cast leaves the value at its declared type, which is no range class: kotlinc's
    // header reads that type and keeps the call.
    if matches!(ir.expr(range), IrExpr::TypeOp { .. }) {
        return None;
    }
    let view = ir.checked_type(range)?;
    if view.is_nullable() {
        return None;
    }
    let bounds = ir.range_runtime.range_bounds(view.obj_internal()?)?;
    let comparison = closed_comparison(ir, [bounds.first.ty, bounds.last.ty, value_type])?;
    Some(MembershipCall {
        test: MembershipTest::Value(ValueMembership {
            value,
            range,
            view,
            bounds,
            comparison,
        }),
        literal: None,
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

/// The receiver of the `indices` read `range` is and how its size is read, by the getter shapes
/// kotlinc's `CollectionIndicesHandler`, `ArrayIndicesHandler` and `CharSequenceIndicesHandler`
/// match: `kotlin.collections.<get-indices>` of a `Collection`, of an array, or
/// `kotlin.text.<get-indices>` of a `CharSequence`.
fn indices_read(
    ir: &IrFile,
    callables: &CheckedBackendCallables,
    range: ExprId,
) -> Option<(ExprId, IndicesBound)> {
    let IrExpr::Checked(checked) = ir.expr(range) else {
        return None;
    };
    let IrCheckedOperation::ExternalPropertyRead {
        target,
        receiver,
        ref arguments,
        ..
    } = **checked
    else {
        return None;
    };
    // The extension receiver is the read's one operand, wherever the read lays it out.
    let receiver = match (receiver, arguments.as_slice()) {
        (Some(receiver), []) | (None, &[receiver]) => receiver,
        _ => return None,
    };
    let property = callables.property(target)?;
    if &*property.name != "indices" {
        return None;
    }
    let getter = callables.callable(property.getter)?;
    let (Some(SemanticCallableOwner::Package(package)), ExternalCallableKind::Extension) =
        (getter.declaration_owner, getter.kind)
    else {
        return None;
    };
    let &[declared_receiver] = getter.params.as_slice() else {
        return None;
    };
    let class = declared_receiver.kotlin_class_internal()?;
    let member = |property: Option<crate::ir::IrRuntimeProperty>| {
        Some(IndicesBound::Member {
            property: property.filter(|property| property.ty == Ty::Int)?,
            view: declared_receiver,
        })
    };
    let bound = if package == type_name("kotlin/collections") {
        if declared_receiver.is_unsigned_array() {
            // kotlinc's `isUnsignedArray()`: the value class's own `size`.
            member(ir.range_runtime.unsigned_array_size(class))?
        } else if declared_receiver.is_array() {
            IndicesBound::Array
        } else if class == crate::types::wk::collection() {
            member(ir.range_runtime.collection_size)?
        } else {
            return None;
        }
    } else if package == type_name("kotlin/text") && class == crate::types::wk::char_sequence() {
        member(ir.range_runtime.char_sequence_length)?
    } else {
        return None;
    };
    Some((receiver, bound))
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
            | Ty::UByte
            | Ty::UShort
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
    if let (Some(SemanticCallableOwner::Classifier(owner)), ExternalCallableKind::Member) =
        (fact.declaration_owner, fact.kind)
    {
        // `E.rangeTo(E)` and `E.rangeUntil(E)` of a progression element type `E` build a progression
        // of `E`; kotlinc's `RangeToHandler` and `RangeUntilHandler` match them by that declaration.
        return match (fact.name.as_str(), fact.params.as_slice()) {
            ("rangeTo", [end])
                if is_progression_element(*end) && end.kotlin_class_internal() == Some(owner) =>
            {
                Some(LiteralKind::Scalar(FirRangeOperation::Through))
            }
            ("rangeUntil", [end])
                if is_progression_element(*end) && end.kotlin_class_internal() == Some(owner) =>
            {
                Some(LiteralKind::Scalar(FirRangeOperation::OpenEnd))
            }
            _ => None,
        };
    }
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
