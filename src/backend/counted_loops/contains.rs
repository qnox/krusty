//! kotlinc's `RangeContainsLowering` over a range literal: `x in a..b` is `a <= x && x <= b`.
//!
//! The comparisons run in the widest numeric type of the bounds and the value. A bound or value
//! that may have side effects keeps its place in the evaluation order:
//! - when the value may, it is stored after whichever bounds may (`a`, `b`, then `x`);
//! - otherwise, when both bounds may, the first-written one is stored and the other bound's
//!   comparison goes first, so `&&` cannot skip it;
//! - otherwise nothing is stored.
//!
//! On a target preferring Java-like counter loops a constant inclusive upper bound becomes the
//! exclusive one a step above it (`x < 11` for `x in 1..10`), as kotlinc's `RangeToHandler` builds
//! the header both loops and membership read. The conjunction is a `when` that yields `false` when
//! the first comparison fails; `!in` negates it.
//!
//! A range `Comparable.rangeTo` builds is compared through `Comparable.compareTo` instead:
//! `0 <= x.compareTo(a) && x.compareTo(b) <= 0`, with the same evaluation order.
//!
//! An `indices` range is `0 until size`, its size read from the `indices` receiver as kotlinc's
//! `IndicesHandler` reads it.

use crate::fir::FirRangeOperation;
use crate::ir::{
    Callee, ExprId, IrBinOp, IrConst, IrExpr, IrIntrinsic, IrRuntimeFunction, IrTypeOp,
};
use crate::types::Ty;

use super::header::Direction;
use super::membership_calls::{
    ComparableMembership, IndicesBound, IndicesMembership, ValueMembership,
};
use super::{
    constant_bound, converted_constant, unsigned_widening, CounterLoopStyle, HeaderInlining,
    Realizer,
};

/// A checked membership test in a range literal, compared in `comparison`.
pub(super) struct Membership {
    pub(super) operation: FirRangeOperation,
    pub(super) value: ExprId,
    pub(super) start: ExprId,
    pub(super) end: ExprId,
    pub(super) comparison: Ty,
}

/// The operands after [`Realizer::ordered_operands`]: the declarations of those it stored, then
/// what each comparison reads.
struct OrderedOperands {
    statements: Vec<ExprId>,
    value: ExprId,
    lower: ExprId,
    upper: ExprId,
    lower_first: bool,
}

/// The bounds `x` is compared with: `lower <= x` and `x <= upper` (`x < upper` when exclusive).
struct Bounds {
    lower: ExprId,
    upper: ExprId,
    upper_inclusive: bool,
    /// `shouldUpperComeFirst`: the upper bound is written, and evaluated, first.
    upper_first: bool,
}

impl Realizer<'_> {
    /// The node testing membership in the `indices` of a receiver: `0 <= x && x < size`.
    pub(super) fn indices_contains(&mut self, membership: &IndicesMembership) -> IrExpr {
        let start = self.add_checked(IrExpr::Const(IrConst::Int(0)), Ty::Int);
        let end = self.indices_size(membership.receiver, &membership.bound);
        self.range_contains(&Membership {
            operation: FirRangeOperation::Until,
            value: membership.value,
            start,
            end,
            comparison: membership.comparison,
        })
    }

    /// The node testing membership in a range value: `range.first <= x && x <= range.last`, the
    /// range stored first unless reading it again has no effect.
    pub(super) fn value_contains(&mut self, membership: &ValueMembership) -> IrExpr {
        let (declaration, range) = self.temporary_if_necessary(membership.range);
        let start = self.bound_read(range, membership.view, membership.bounds.first);
        let again = self.reread(range);
        let end = self.bound_read(again, membership.view, membership.bounds.last);
        let test = self.range_contains(&Membership {
            operation: FirRangeOperation::Through,
            value: membership.value,
            start,
            end,
            comparison: membership.comparison,
        });
        let Some(declaration) = declaration else {
            return test;
        };
        let test = self.add_checked(test, Ty::Boolean);
        IrExpr::Block {
            stmts: vec![declaration],
            value: Some(test),
        }
    }

    /// `receiver.property`, read on `receiver` as the class `view`.
    fn bound_read(
        &mut self,
        receiver: ExprId,
        view: Ty,
        property: crate::ir::IrRuntimeProperty,
    ) -> ExprId {
        let read = self.add_checked(
            IrExpr::Checked(Box::new(
                crate::ir::IrCheckedOperation::ExternalPropertyRead {
                    target: property.property,
                    dispatch: crate::ir::IrPropertyDispatch::Ordinary,
                    receiver: Some(receiver),
                    arguments: Vec::new(),
                    parameters: Vec::new(),
                    result: property.ty,
                    substitutions: Vec::new(),
                    source_receiver: Some(view),
                },
            )),
            property.ty,
        );
        if let Some(class) = view.non_null().obj_internal() {
            self.ir.dispatch_classes.insert(read, class);
        }
        read
    }

    /// The size an `indices` range of `receiver` ends before: an array's own size, or the selected
    /// member read on the receiver as the class the `indices` extension declares it.
    fn indices_size(&mut self, receiver: ExprId, bound: &IndicesBound) -> ExprId {
        let (property, view) = match *bound {
            IndicesBound::Array => {
                return self.add_checked(
                    IrExpr::Call {
                        callee: Box::new(Callee::Intrinsic {
                            operation: IrIntrinsic::ArraySize,
                            ret: Ty::Int,
                        }),
                        dispatch_receiver: Some(receiver),
                        args: Vec::new(),
                    },
                    Ty::Int,
                );
            }
            IndicesBound::Member { property, view } => (property, view),
        };
        let class = view.non_null().obj_internal();
        let receiver_class = self
            .ir
            .checked_type(receiver)
            .and_then(|ty| ty.non_null().obj_internal());
        let receiver = if receiver_class == class {
            receiver
        } else {
            self.add_checked(IrExpr::type_op(IrTypeOp::Cast, receiver, view), view)
        };
        self.bound_read(receiver, view, property)
    }

    /// The node testing `membership` (before an `!in` negates it).
    pub(super) fn range_contains(&mut self, membership: &Membership) -> IrExpr {
        let comparison = membership.comparison;
        let bounds = self.membership_bounds(membership);
        let value = self.cast(membership.value, comparison);
        let ordered = self.ordered_operands(value, &bounds);
        let lower = self.cast(ordered.lower, comparison);
        let upper = self.cast(ordered.upper, comparison);
        let value_for_lower = self.reread(ordered.value);
        let value_for_lower = self.cast(value_for_lower, comparison);
        let lower_clause = self.lower_clause(comparison, lower, value_for_lower);
        let value_for_upper = self.reread(ordered.value);
        let value_for_upper = self.cast(value_for_upper, comparison);
        let upper_operation = if bounds.upper_inclusive {
            IrBinOp::Le
        } else {
            IrBinOp::Lt
        };
        let upper_clause = self.upper_clause(upper_operation, comparison, value_for_upper, upper);
        self.conjunction(ordered, lower_clause, upper_clause)
    }

    /// The node testing whether the reference value of `membership` is a boxed element of its
    /// counted range: `value is T && start <= value as T && value as T <= end`, the bounds and
    /// the value stored first in their written order.
    pub(super) fn element_contains(&mut self, membership: &Membership) -> IrExpr {
        let comparison = membership.comparison;
        let start = self.coerced(membership.start, comparison);
        let (start_declaration, start) = self.stored(start, comparison);
        let end = self.coerced(membership.end, comparison);
        let (end_declaration, end) = self.stored(end, comparison);
        let value_type = crate::types::stored_value_ty(
            self.ir
                .checked_type(membership.value)
                .expect("a membership value carries its checked type"),
        );
        let (value_declaration, value) = self.stored(membership.value, value_type);
        let value_read = self.reread(value);
        let matches = self.add(IrExpr::type_op(
            IrTypeOp::InstanceOf,
            value_read,
            comparison,
        ));
        let value_read = self.reread(value);
        let scalar = self.coerced(value_read, comparison);
        let (scalar_declaration, scalar) = self.stored(scalar, comparison);
        let (low, high, high_strict) = match membership.operation {
            FirRangeOperation::Through => (start, end, false),
            FirRangeOperation::OpenEnd | FirRangeOperation::Until => (start, end, true),
            FirRangeOperation::DownTo => (end, start, false),
        };
        let low = self.reread(low);
        let scalar_for_low = self.reread(scalar);
        let above_low = self.primitive_comparison(IrBinOp::Le, comparison, low, scalar_for_low);
        let scalar_for_high = self.reread(scalar);
        let high = self.reread(high);
        let high_operation = if high_strict {
            IrBinOp::Lt
        } else {
            IrBinOp::Le
        };
        let below_high =
            self.primitive_comparison(high_operation, comparison, scalar_for_high, high);
        let contained = self.add(IrExpr::primitive_bin_op(
            IrBinOp::And,
            above_low,
            below_high,
        ));
        let matched = self.add_checked(
            IrExpr::Block {
                stmts: vec![scalar_declaration],
                value: Some(contained),
            },
            Ty::Boolean,
        );
        let mismatch = self.add(IrExpr::Const(IrConst::Boolean(false)));
        let result = self.add_checked(
            IrExpr::When {
                branches: vec![(Some(matches), matched), (None, mismatch)],
                origin: crate::ir::IrWhenOrigin::Synthesized,
            },
            Ty::Boolean,
        );
        IrExpr::Block {
            stmts: vec![start_declaration, end_declaration, value_declaration],
            value: Some(result),
        }
    }

    /// `operand` converted to `target`, as a membership compares it.
    fn coerced(&mut self, operand: ExprId, target: Ty) -> ExprId {
        self.add(IrExpr::type_op(IrTypeOp::ImplicitCoercion, operand, target))
    }

    /// A temporary of type `ty` holding `operand`, and a read of it.
    fn stored(&mut self, operand: ExprId, ty: Ty) -> (ExprId, ExprId) {
        let slot = self.allocate_temporary();
        let declaration = self.add(IrExpr::Variable {
            index: slot,
            ty,
            init: Some(operand),
            named: false,
        });
        (declaration, self.add_checked(IrExpr::GetValue(slot), ty))
    }

    /// The node testing membership in the closed range `Comparable.rangeTo` builds (kotlinc's
    /// `ComparableRangeInfo`): `0 <= value.compareTo(start) && value.compareTo(end) <= 0`, both
    /// through the selected `Comparable.compareTo`, with the operands ordered and stored as for a
    /// numeric range. The value is the dispatch receiver of both calls, as the stdlib's
    /// `ClosedRange.contains` makes it, so a `compareTo` with side effects sees the same order.
    pub(super) fn comparable_range_contains(
        &mut self,
        membership: &ComparableMembership,
        compare_to: &IrRuntimeFunction,
    ) -> IrExpr {
        let bounds = Bounds {
            lower: membership.start,
            upper: membership.end,
            upper_inclusive: true,
            upper_first: false,
        };
        let ordered = self.ordered_operands(membership.value, &bounds);
        let value_for_upper = self.comparable_receiver(ordered.value, membership.view);
        let upper_call = self.compare_to_call(compare_to, value_for_upper, ordered.upper);
        let value_for_lower = self.comparable_receiver(ordered.value, membership.view);
        let lower_call = self.compare_to_call(compare_to, value_for_lower, ordered.lower);
        let zero = self.add_checked(IrExpr::Const(IrConst::Int(0)), Ty::Int);
        let lower_clause = self.primitive_comparison(IrBinOp::Le, Ty::Int, zero, lower_call);
        let zero = self.add_checked(IrExpr::Const(IrConst::Int(0)), Ty::Int);
        let upper_clause = self.primitive_comparison(IrBinOp::Le, Ty::Int, upper_call, zero);
        self.conjunction(ordered, lower_clause, upper_clause)
    }

    /// One use of the compared value as the receiver of `Comparable.compareTo`: cast to the
    /// `Comparable<T>` view the member is called through.
    fn comparable_receiver(&mut self, value: ExprId, view: Ty) -> ExprId {
        let read = self.reread(value);
        self.add_checked(IrExpr::type_op(IrTypeOp::Cast, read, view), view)
    }

    /// `receiver.compareTo(other)` of the selected `Comparable` member.
    fn compare_to_call(
        &mut self,
        compare_to: &IrRuntimeFunction,
        receiver: ExprId,
        other: ExprId,
    ) -> ExprId {
        let call = self.add_checked(
            IrExpr::Call {
                callee: Box::new(Callee::External {
                    delegated_forwarder: None,
                    target: compare_to.function,
                    default_provider: None,
                    params: compare_to.parameters.clone(),
                    ret: compare_to.result,
                    substitutions: Vec::new(),
                    defaults: Vec::new(),
                    extension_receiver_parameter: None,
                    operator: None,
                }),
                dispatch_receiver: Some(receiver),
                args: vec![other],
            },
            compare_to.result,
        );
        self.ir
            .dispatch_classes
            .insert(call, crate::types::wk::comparable());
        call
    }

    /// `RangeContainsLowering`'s evaluation order: which operands are stored, and which comparison
    /// goes first.
    fn ordered_operands(&mut self, value: ExprId, bounds: &Bounds) -> OrderedOperands {
        let mut statements = Vec::new();
        let (value_stored, value) = self.temporary_if_necessary(value);
        let (lower, upper, lower_first) = if let Some(value_declaration) = value_stored {
            let (lower_declaration, lower) = self.temporary_if_necessary(bounds.lower);
            let (upper_declaration, upper) = self.temporary_if_necessary(bounds.upper);
            if bounds.upper_first {
                statements.extend(upper_declaration);
                statements.extend(lower_declaration);
            } else {
                statements.extend(lower_declaration);
                statements.extend(upper_declaration);
            }
            statements.push(value_declaration);
            (lower, upper, true)
        } else if self.has_side_effects(bounds.lower) && self.has_side_effects(bounds.upper) {
            if bounds.upper_first {
                let (declaration, upper) = self.temporary_if_necessary(bounds.upper);
                statements.extend(declaration);
                (bounds.lower, upper, true)
            } else {
                let (declaration, lower) = self.temporary_if_necessary(bounds.lower);
                statements.extend(declaration);
                (lower, bounds.upper, false)
            }
        } else {
            (bounds.lower, bounds.upper, true)
        };
        OrderedOperands {
            statements,
            value,
            lower,
            upper,
            lower_first,
        }
    }

    /// The comparisons joined by `&&` in their evaluation order, after the stored operands.
    fn conjunction(
        &mut self,
        ordered: OrderedOperands,
        lower_clause: ExprId,
        upper_clause: ExprId,
    ) -> IrExpr {
        let (first, second) = if ordered.lower_first {
            (lower_clause, upper_clause)
        } else {
            (upper_clause, lower_clause)
        };
        let false_value = self.add_checked(IrExpr::Const(IrConst::Boolean(false)), Ty::Boolean);
        let conjunction = IrExpr::When {
            branches: vec![(Some(first), second), (None, false_value)],
            origin: crate::ir::IrWhenOrigin::Synthesized,
        };
        if ordered.statements.is_empty() {
            conjunction
        } else {
            let conjunction = self.add_checked(conjunction, Ty::Boolean);
            IrExpr::Block {
                stmts: ordered.statements,
                value: Some(conjunction),
            }
        }
    }

    /// The `RangeToHandler`, `UntilHandler` and `RangeUntilHandler` headers (and a floating-point
    /// `rangeTo`'s, which has no exclusive form) as membership reads them.
    fn membership_bounds(&mut self, membership: &Membership) -> Bounds {
        let Membership {
            operation,
            start,
            end,
            comparison,
            ..
        } = *membership;
        match operation {
            FirRangeOperation::Through => {
                let exclusive = (self.style == CounterLoopStyle::JavaLike
                    && !matches!(comparison, Ty::Float | Ty::Double))
                .then(|| self.moved_bound(end, Direction::Increasing))
                .flatten();
                Bounds {
                    lower: start,
                    upper: exclusive.unwrap_or(end),
                    upper_inclusive: exclusive.is_none(),
                    upper_first: false,
                }
            }
            FirRangeOperation::Until | FirRangeOperation::OpenEnd => Bounds {
                lower: start,
                upper: end,
                upper_inclusive: false,
                upper_first: false,
            },
            // Checked FIR never selects `downTo` for membership: it builds a progression, which
            // is not a closed range. Its bounds are still the reverse of the written order.
            FirRangeOperation::DownTo => Bounds {
                lower: end,
                upper: start,
                upper_inclusive: true,
                upper_first: true,
            },
        }
    }

    /// `canHaveSideEffects`: anything but a constant or a read of a value.
    fn has_side_effects(&self, expression: ExprId) -> bool {
        match self.ir.expr(expression) {
            IrExpr::Const(_) | IrExpr::GetValue(_) => false,
            // kotlinc inserts no cast for an upcast, so a coercion the checker proved to be one
            // (a type variable read at its bound) reads the same value and has the side effects
            // of the operand. A numeric conversion or a smart cast is a real operation, and keeps
            // its temporary.
            IrExpr::TypeOp {
                op: IrTypeOp::ImplicitCoercion,
                arg,
                upcast: true,
                ..
            } => self.has_side_effects(*arg),
            _ => true,
        }
    }

    /// The value beneath the implicit casts kotlinc's operand does not carry: an upcast is no
    /// node there, and a `T` narrowed to `T & Any`, then read at its scalar bound, is still a `T`.
    fn without_type_parameter_views(&self, mut operand: ExprId) -> ExprId {
        loop {
            operand = self.ir.without_upcasts(operand);
            let IrExpr::TypeOp {
                op: IrTypeOp::ImplicitCoercion,
                arg,
                type_operand,
                ..
            } = *self.ir.expr(operand)
            else {
                return operand;
            };
            let views = self.ir.checked_type(arg).is_some_and(|from| {
                let Some(parameter) = from.ty_param_name() else {
                    return false;
                };
                let narrows = type_operand.ty_param_name() == Some(parameter)
                    && type_operand
                        .ty_param_bound()
                        .is_some_and(|bound| !bound.is_nullable());
                narrows || from.through_scalar_bound() == type_operand
            });
            if !views {
                return operand;
            }
            operand = arg;
        }
    }

    /// `createTemporaryVariableIfNecessary`: an operand that may have side effects is stored in a
    /// temporary of its own type and read from it.
    fn temporary_if_necessary(&mut self, operand: ExprId) -> (Option<ExprId>, ExprId) {
        if !self.has_side_effects(operand) {
            return (None, operand);
        }
        // The temporary holds the value beneath them, and a reading converts it again.
        let operand = self.without_type_parameter_views(operand);
        let ty = self
            .ir
            .checked_type(operand)
            .expect("a range operand carries its checked type");
        let slot = self.allocate_temporary();
        let declaration = self.add(IrExpr::Variable {
            index: slot,
            ty,
            init: Some(operand),
            named: false,
        });
        let read = self.add_checked(IrExpr::GetValue(slot), ty);
        (Some(declaration), read)
    }

    /// `castIfNecessary`: a constant is folded to the comparison type and any other operand of
    /// another type is converted. A constant the call coerced to its parameter (`0` passed as
    /// `LongRange.contains`'s `Long`) is the constant kotlinc's argument already is.
    fn cast(&mut self, operand: ExprId, target: Ty) -> ExprId {
        let ty = self.ir.checked_type(operand);
        if ty == Some(Ty::Nothing)
            || (ty == Some(target) && matches!(self.ir.expr(operand), IrExpr::Const(_)))
        {
            return operand;
        }
        // A wider unsigned type takes the selected conversion on every target: a coercion of the
        // signed carrier would sign-extend. kotlinc converts an unsigned constant with the inline
        // member like any other operand, so only a target that inlines nothing folds one.
        let widening = unsigned_widening(self.ir, operand, target).cloned();
        let folds = widening.is_none() || self.inlining != HeaderInlining::Kotlinc;
        if let Some(constant) = constant_bound(self.ir, operand).filter(|_| folds) {
            if let Some(converted) = converted_constant(&constant, target) {
                let converted = self.add_checked(IrExpr::Const(converted), target);
                return self.derived_constant(operand, converted);
            }
        }
        if ty == Some(target) {
            return operand;
        }
        if let Some(widening) = widening {
            return self.widen_unsigned_operand(operand, &widening);
        }
        self.add_checked(IrExpr::implicit_coercion(operand, ty, target), target)
    }

    /// `lower <= value`. An unsigned one is `0 <= value.compareTo(lower)`, as kotlinc's
    /// `RangeContainsLowering` writes it: the value is the receiver of each ordering call.
    fn lower_clause(&mut self, ty: Ty, lower: ExprId, value: ExprId) -> ExprId {
        if !ty.is_unsigned() {
            return self.primitive_comparison(IrBinOp::Le, ty, lower, value);
        }
        let zero = self.add_checked(IrExpr::Const(IrConst::Int(0)), Ty::Int);
        let ordering = self.unsigned_ordering(ty, value, lower);
        self.add_checked(
            IrExpr::primitive_bin_op(IrBinOp::Le, zero, ordering),
            Ty::Boolean,
        )
    }

    /// `value <= upper` (`<` when exclusive). An unsigned one is `value.compareTo(upper) <= 0`.
    fn upper_clause(&mut self, operation: IrBinOp, ty: Ty, value: ExprId, upper: ExprId) -> ExprId {
        if !ty.is_unsigned() {
            return self.primitive_comparison(operation, ty, value, upper);
        }
        let ordering = self.unsigned_ordering(ty, value, upper);
        let zero = self.add_checked(IrExpr::Const(IrConst::Int(0)), Ty::Int);
        self.add_checked(
            IrExpr::primitive_bin_op(operation, ordering, zero),
            Ty::Boolean,
        )
    }

    /// `value.compareTo(bound)` of two unsigned values: the inline `UInt.compareTo`/
    /// `ULong.compareTo`, whose body is the ordering function resolution selected for the
    /// checked membership. A target that realizes kotlinc's inlined calls calls that function and
    /// marks the call as inlined; another orders the values with its unsigned comparison.
    fn unsigned_ordering(&mut self, ty: Ty, value: ExprId, bound: ExprId) -> ExprId {
        // The operands are compared in the selected type; targets choose only its representation.
        self.ir.set_logical_type(value, ty);
        self.ir.set_logical_type(bound, ty);
        let compare = self
            .unsigned_compare
            .clone()
            .expect("checked unsigned membership carries its selected ordering");
        if self.inlining == HeaderInlining::Kotlinc {
            let call = self.runtime_call(&compare, vec![value, bound]);
            self.inlined_call(call);
            return call;
        }
        self.add_checked(
            IrExpr::Call {
                callee: Box::new(Callee::Intrinsic {
                    operation: IrIntrinsic::UnsignedCompare { operand: ty },
                    ret: Ty::Int,
                }),
                dispatch_receiver: None,
                args: vec![value, bound],
            },
            Ty::Int,
        )
    }

    fn primitive_comparison(
        &mut self,
        operation: IrBinOp,
        ty: Ty,
        lhs: ExprId,
        rhs: ExprId,
    ) -> ExprId {
        // The operands are compared in the selected type; targets choose only its representation.
        self.ir.set_logical_type(lhs, ty);
        self.ir.set_logical_type(rhs, ty);
        self.add_checked(IrExpr::primitive_bin_op(operation, lhs, rhs), Ty::Boolean)
    }
}

/// The conversions a scalar membership's operands take, in the order they are cast.
pub(super) fn unsigned_conversions(
    ir: &crate::ir::IrFile,
    membership: &Membership,
) -> Vec<super::IrRuntimeFunction> {
    [membership.value, membership.start, membership.end]
        .into_iter()
        .filter_map(|operand| unsigned_widening(ir, operand, membership.comparison).cloned())
        .collect()
}
