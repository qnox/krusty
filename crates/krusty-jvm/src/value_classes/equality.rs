//! kotlinc's specialized `==`/`!=` and `equals` call over a value class
//! (`JvmInlineClassLowering.specializeEqualsCall`).
//!
//! The left operand is of value class `V` (nullable or not), and at least one operand is carried
//! unboxed: a non-null `V`, or a `V?` over a reference carrier. A non-null `V` that arrives as its
//! box (`x as V`) is unboxed before the comparison, on either side. The comparison calls
//! `equals-impl0(left, right)` when the right operand is an unboxed `V` too, and
//! `equals-impl(left, right)` (the right side as a reference) otherwise:
//! - a nullable left operand is null-checked first, giving `right == null` when it is null, and is
//!   unboxed when `V?` is boxed;
//! - a nullable unboxed right operand is null-checked next, giving `false` when it is null.
//!
//! An operand that is not already a variable read goes to a temporary, in source order, which the
//! bytecode optimizer folds back onto the stack as kotlinc's does. `!=` negates the same
//! expression. Two boxed operands, or a value class only on the right, keep the boxed `areEqual`.
//!
//! An `equals` call takes the same shapes with the receiver on the left. Its argument may be any
//! value: one of another class is compared through `equals-impl`, boxed first when it is an unboxed
//! value class. Two unsigned values of different classes compare their carriers with `areEqual`.
//! A `null` literal keeps the member call.
//!
//! A generated member's property comparison is the same `==`, so it takes the same specialization:
//! a data class's through this pass, a value class's where its `equals-impl` is built, since the
//! pass does not visit a generated static.

use super::{desc, erase, Repr, ReprCtx, Under};
use krusty::ir::{
    Callee, ExprId, IrBinOp, IrConst, IrExpr, IrFile, IrIntrinsic, IrTypeOp, IrValueClassAnyMember,
    ValueClassAdapter,
};
use krusty::libraries::InlineKind;
use krusty::types::{type_name, wk, Ty, TypeName};

/// The specialized comparison chosen for one `==`/`!=`, `equals` call, or generated property
/// comparison.
#[derive(Clone, Copy)]
pub(super) struct Equality {
    value_class: TypeName,
    lhs: ExprId,
    rhs: ExprId,
    left: Operand,
    right: Operand,
    comparison: Comparison,
    negate: bool,
    /// A null-checked operand that is already a variable read is copied to a temporary as well, as
    /// kotlinc copies the operands of a value class's `equals-impl`.
    copies_reads: bool,
}

/// What compares the two values once neither is null.
#[derive(Clone, Copy)]
enum Comparison {
    /// `equals-impl0` over two carriers of the value class.
    SameClass,
    /// `equals-impl` of the left carrier against a reference.
    Reference,
    /// The two unsigned values' carriers, the right one's being `other`.
    Carriers { other: Ty },
}

/// The representation change between an operand as it is and as the comparison takes it.
#[derive(Clone, Copy)]
enum Adaptation {
    None,
    Unbox(TypeName),
    Box(TypeName),
}

/// How one operand is carried.
#[derive(Clone, Copy)]
struct Operand {
    nullable: bool,
    /// The operand is compared as the value class's carrier, so a `null` is that carrier's.
    unboxed: bool,
    /// The operand's type as a temporary holds it.
    ty: Ty,
    adaptation: Adaptation,
}

fn is_null(ctx: &ReprCtx<'_>, id: ExprId) -> bool {
    matches!(ctx.exprs[id as usize], IrExpr::Const(IrConst::Null))
}

fn carrier_type(ctx: &ReprCtx<'_>, value_class: TypeName, nullable: bool) -> Option<Ty> {
    let carrier = erase(ctx.under.get(&value_class)?, ctx.under);
    Some(if nullable {
        Ty::nullable(carrier)
    } else {
        carrier
    })
}

/// The specialization kotlinc applies to the `==`/`!=` at `id`, if any.
pub(super) fn specialize(ctx: &ReprCtx<'_>, id: ExprId) -> Option<Equality> {
    let (negate, lhs, rhs) = match ctx.exprs[id as usize] {
        IrExpr::PrimitiveBinOp { op, lhs, rhs, .. } | IrExpr::Equality { op, lhs, rhs, .. }
            if matches!(op, IrBinOp::Eq | IrBinOp::Ne) =>
        {
            (matches!(op, IrBinOp::Ne), lhs, rhs)
        }
        _ => return None,
    };
    specialize_operands(ctx, lhs, rhs, negate)
}

fn specialize_operands(
    ctx: &ReprCtx<'_>,
    lhs: ExprId,
    rhs: ExprId,
    negate: bool,
) -> Option<Equality> {
    if is_null(ctx, lhs) || is_null(ctx, rhs) {
        return None;
    }
    let left_nullable = !ctx.operand_nonnull(lhs);
    let (value_class, left) = match ctx.repr(lhs) {
        Repr::Unboxed(x) => (
            x,
            Operand {
                nullable: left_nullable,
                unboxed: true,
                ty: carrier_type(ctx, x, left_nullable)?,
                adaptation: Adaptation::None,
            },
        ),
        Repr::Boxed(x) if left_nullable => (x, boxed_receiver(x)),
        Repr::Boxed(x) => (x, arriving_boxed(ctx, x)?),
        _ => return None,
    };
    let right_nullable = !ctx.operand_nonnull(rhs);
    let right = match ctx.repr(rhs) {
        Repr::Unboxed(y) if y == value_class => Operand {
            nullable: right_nullable,
            unboxed: true,
            ty: carrier_type(ctx, y, right_nullable)?,
            adaptation: Adaptation::None,
        },
        Repr::Boxed(y) if y == value_class && !right_nullable => arriving_boxed(ctx, y)?,
        Repr::Boxed(y) if y == value_class => Operand {
            nullable: true,
            unboxed: false,
            ty: Ty::nullable(Ty::obj_name(y)),
            adaptation: Adaptation::None,
        },
        Repr::NotVc => Operand {
            nullable: right_nullable,
            unboxed: false,
            ty: ctx
                .types
                .get(&rhs)
                .filter(|ty| ty.is_nullable() || !ty.is_jvm_scalar())?,
            adaptation: Adaptation::None,
        },
        _ => return None,
    };
    let comparison = if right.unboxed {
        Comparison::SameClass
    } else {
        Comparison::Reference
    };
    (left.unboxed || right.unboxed).then_some(Equality {
        value_class,
        lhs,
        rhs,
        left,
        right,
        comparison,
        negate,
        copies_reads: false,
    })
}

/// The comparison a value class's `equals-impl` makes of its property held in the locals `left` and
/// `right`, when the property's type is itself a value class carried unboxed. Temporaries start at
/// `fresh`.
pub(super) fn unboxed_property_comparison(
    ir: &mut IrFile,
    under: &Under,
    declared: Ty,
    (left, right): (ExprId, ExprId),
    mut fresh: u32,
) -> Option<ExprId> {
    let owner = declared.non_null().obj_internal()?;
    let carrier = erase(under.get(&owner)?, under);
    let nullable = declared.is_nullable();
    if !nullable {
        return Some(compare(
            ir,
            owner,
            &carrier,
            Comparison::SameClass,
            left,
            right,
        ));
    }
    if super::nullable_is_boxed(owner, under) {
        return None;
    }
    let operand = Operand {
        nullable,
        unboxed: true,
        ty: Ty::nullable(carrier),
        adaptation: Adaptation::None,
    };
    let comparison = ir.add_expr(IrExpr::primitive_bin_op(IrBinOp::Eq, left, right));
    let equality = Equality {
        value_class: owner,
        lhs: left,
        rhs: right,
        left: operand,
        right: operand,
        comparison: Comparison::SameClass,
        negate: false,
        copies_reads: true,
    };
    realize(ir, comparison, equality, under, &mut fresh);
    Some(comparison)
}

/// The specialization of the property comparison a generated `equals` makes at `id`.
pub(super) fn specialize_generated_property(ctx: &ReprCtx<'_>, id: ExprId) -> Option<Equality> {
    let (left, right) = generated_property_operands(&ctx.exprs[id as usize])?;
    specialize_operands(ctx, left, right, false)
}

fn generated_property_operands(expression: &IrExpr) -> Option<(ExprId, ExprId)> {
    let IrExpr::Call { callee, args, .. } = expression else {
        return None;
    };
    match (&**callee, args.as_slice()) {
        (
            Callee::Intrinsic {
                operation: IrIntrinsic::GeneratedPropertyEquals { .. },
                ..
            },
            &[left, right],
        ) => Some((left, right)),
        _ => None,
    }
}

/// An operand whose type is a non-null value class and that arrives as its box (`x as V`): unboxed
/// before the comparison.
fn arriving_boxed(ctx: &ReprCtx<'_>, value_class: TypeName) -> Option<Operand> {
    Some(Operand {
        nullable: false,
        unboxed: true,
        ty: carrier_type(ctx, value_class, false)?,
        adaptation: Adaptation::Unbox(value_class),
    })
}

/// A `V?` left operand that is a box: null-checked, then unboxed.
fn boxed_receiver(value_class: TypeName) -> Operand {
    Operand {
        nullable: true,
        unboxed: false,
        ty: Ty::nullable(Ty::obj_name(value_class)),
        adaptation: Adaptation::Unbox(value_class),
    }
}

/// An already-selected `equals(Any?)` call whose receiver is a value class.
#[derive(Clone, Copy)]
pub(super) struct EqualsCall {
    value_class: TypeName,
    receiver: ExprId,
    argument: ExprId,
}

/// The `equals(Any?)` call at `id`, if it is one on a value class in `under`.
pub(super) fn equals_call(ir: &IrFile, id: ExprId, under: &Under) -> Option<EqualsCall> {
    match &ir.exprs[id as usize] {
        IrExpr::Call {
            callee,
            dispatch_receiver: Some(receiver),
            args,
        } => match (&**callee, args.as_slice()) {
            (
                Callee::Virtual {
                    owner,
                    name,
                    params,
                    ..
                },
                &[argument],
            ) if name == "equals"
                && under.contains_key(owner)
                && params.as_ref().is_none_or(|(parameters, _)| {
                    matches!(parameters.as_slice(), [parameter] if parameter.non_null().obj_internal() == Some(wk::any()))
                }) =>
            {
                Some(EqualsCall {
                    value_class: *owner,
                    receiver: *receiver,
                    argument,
                })
            }
            _ => None,
        },
        IrExpr::MethodCall {
            class,
            index,
            receiver,
            args,
            ..
        } => {
            let class = &ir.classes[*class as usize];
            let member = class.methods.get(*index as usize)?;
            let any_member = ir
                .jvm_value_class_any_delegators
                .get(member)
                .or_else(|| ir.jvm_value_class_generated_any.get(member));
            match (any_member, args.as_slice()) {
                (Some(IrValueClassAnyMember::Equals), &[Some(argument)])
                    if under.contains_key(&class.fq_name) =>
                {
                    Some(EqualsCall {
                        value_class: class.fq_name,
                        receiver: *receiver,
                        argument,
                    })
                }
                _ => None,
            }
        }
        _ => None,
    }
}

/// The call at `id` with its argument as checked before the widening to `Any?`. kotlinc chooses the
/// comparison from that value's own type, so the widening must not box it first.
pub(super) fn unwidened(ir: &IrFile, id: ExprId, call: EqualsCall) -> Option<IrExpr> {
    let IrExpr::TypeOp {
        op: IrTypeOp::ImplicitCoercion,
        arg,
        type_operand,
        ..
    } = ir.exprs[call.argument as usize]
    else {
        return None;
    };
    if type_operand.non_null().obj_internal() != Some(wk::any()) {
        return None;
    }
    let mut unwidened = ir.exprs[id as usize].clone();
    match &mut unwidened {
        IrExpr::Call { args, .. } => args[0] = arg,
        IrExpr::MethodCall { args, .. } => args[0] = Some(arg),
        _ => unreachable!("an `equals` call is a call"),
    }
    Some(unwidened)
}

/// The specialization kotlinc applies to `call`, if any. `ctx` knows the unsigned classes too.
/// kotlinc decides by each operand's type, so a box whose type is a non-null value class is unboxed.
pub(super) fn specialize_call(ctx: &ReprCtx<'_>, call: EqualsCall) -> Option<Equality> {
    let EqualsCall {
        value_class,
        receiver,
        argument,
    } = call;
    if is_null(ctx, argument) {
        return None;
    }
    // The class and carrying of an operand whose type is a value class.
    let classify = |id: ExprId| {
        let nullable = !ctx.operand_nonnull(id);
        match ctx.repr(id) {
            Repr::Unboxed(x) => Some((x, nullable, true, Adaptation::None)),
            Repr::Boxed(x) if !nullable => Some((x, false, true, Adaptation::Unbox(x))),
            Repr::Boxed(x) => Some((x, true, false, Adaptation::None)),
            // A literal records no representation, and an unsigned one is its carrier.
            Repr::NotVc => {
                let unsigned = match ctx.exprs[id as usize] {
                    IrExpr::Const(IrConst::UByte(_)) => Ty::UByte,
                    IrExpr::Const(IrConst::UShort(_)) => Ty::UShort,
                    IrExpr::Const(IrConst::UInt(_)) => Ty::UInt,
                    IrExpr::Const(IrConst::ULong(_)) => Ty::ULong,
                    _ => return None,
                };
                Some((
                    unsigned.kotlin_class_internal()?,
                    false,
                    true,
                    Adaptation::None,
                ))
            }
        }
    };
    let left_nullable = !ctx.operand_nonnull(receiver);
    let left = match classify(receiver) {
        Some((x, nullable, true, adaptation)) if x == value_class => Operand {
            nullable,
            unboxed: true,
            ty: carrier_type(ctx, x, nullable)?,
            adaptation,
        },
        Some((x, true, false, _)) if x == value_class => boxed_receiver(x),
        // A receiver of the class itself that records no representation fact, such as a
        // generic result.
        None if ctx.unboxed_value_class(receiver, ctx.under) == Some(value_class) => Operand {
            nullable: left_nullable,
            unboxed: true,
            ty: carrier_type(ctx, value_class, left_nullable)?,
            adaptation: Adaptation::None,
        },
        _ => return None,
    };
    let unsigned = |class: TypeName| Ty::obj_name(class).canonical_semantic().is_unsigned();
    let (right, comparison) = match classify(argument) {
        Some((y, nullable, true, adaptation)) => {
            // kotlinc compares two unsigned values by their carriers, whatever their classes.
            let comparison = if unsigned(value_class) && unsigned(y) && !nullable {
                Comparison::Carriers {
                    other: carrier_type(ctx, y, false)?,
                }
            } else if y == value_class {
                Comparison::SameClass
            } else {
                Comparison::Reference
            };
            let adaptation = match (comparison, adaptation) {
                (Comparison::Reference, Adaptation::None) => Adaptation::Box(y),
                (Comparison::Reference, _) => Adaptation::None,
                _ => adaptation,
            };
            let operand = Operand {
                nullable,
                unboxed: true,
                ty: carrier_type(ctx, y, nullable)?,
                adaptation,
            };
            (operand, comparison)
        }
        Some((y, nullable, false, adaptation)) => {
            let operand = Operand {
                nullable,
                unboxed: false,
                ty: Ty::nullable(Ty::obj_name(y)),
                adaptation,
            };
            (operand, Comparison::Reference)
        }
        // Any other value, as the call already passes it.
        None => {
            let operand = Operand {
                nullable: !ctx.operand_nonnull(argument),
                unboxed: false,
                ty: Ty::nullable(Ty::obj_name(wk::any())),
                adaptation: Adaptation::None,
            };
            (operand, Comparison::Reference)
        }
    };
    (left.unboxed || right.unboxed).then_some(Equality {
        value_class,
        lhs: receiver,
        rhs: argument,
        left,
        right,
        comparison,
        negate: false,
        copies_reads: false,
    })
}

/// Rewrite the comparison at `id` as `equality`. `fresh` is the next unused local slot.
pub(super) fn realize(
    ir: &mut IrFile,
    id: ExprId,
    equality: Equality,
    under: &Under,
    fresh: &mut u32,
) {
    let Equality {
        value_class: owner,
        lhs,
        rhs,
        left,
        right,
        comparison,
        negate,
        copies_reads,
    } = equality;
    let carrier = under
        .get(&owner)
        .map(|underlying| erase(underlying, under))
        .expect("a specialized value class has an underlying type");
    // kotlinc's `specializeEqualsCall` builds the specialized comparison at the comparison's
    // offsets: every node built here takes its position.
    let built = ir.exprs.len();
    let position = ir.position(id);
    // A box whose type is not nullable is unboxed where it is produced, as kotlinc does, so a
    // temporary holds its carrier. A `V?` box waits for its null check.
    let mut unbox_non_null = |value: ExprId, operand: Operand| match operand.adaptation {
        Adaptation::Unbox(_) if !operand.nullable => (
            adapt(ir, value, operand.adaptation, under),
            Operand {
                adaptation: Adaptation::None,
                ..operand
            },
        ),
        _ => (value, operand),
    };
    let (lhs, left) = unbox_non_null(lhs, left);
    let (rhs, right) = unbox_non_null(rhs, right);
    let left_check = left.nullable;
    let right_check = right.unboxed && right.nullable;
    if !left_check && !right_check {
        let left_value = adapt(ir, lhs, left.adaptation, under);
        let right_value = adapt(ir, rhs, right.adaptation, under);
        let equals = compare(ir, owner, &carrier, comparison, left_value, right_value);
        ir.exprs[id as usize] = negated_if(ir, equals, negate);
        ir.settle_positions(built..ir.exprs.len(), position);
        return;
    }
    let mut stmts = Vec::new();
    let mut hold = |ir: &mut IrFile, value: ExprId, ty: Ty| match ir.exprs[value as usize] {
        IrExpr::GetValue(slot) if !copies_reads => slot,
        _ => {
            let slot = *fresh;
            *fresh += 1;
            stmts.push(ir.add_expr(IrExpr::Variable {
                index: slot,
                ty,
                init: Some(value),
                named: false,
            }));
            slot
        }
    };
    let left_slot = hold(ir, lhs, left.ty);
    let right_slot = hold(ir, rhs, right.ty);
    let read = |ir: &mut IrFile, slot: u32| ir.add_expr(IrExpr::GetValue(slot));
    let left_value = read(ir, left_slot);
    let left_value = adapt(ir, left_value, left.adaptation, under);
    let right_value = read(ir, right_slot);
    let right_value = adapt(ir, right_value, right.adaptation, under);
    let mut equals = compare(ir, owner, &carrier, comparison, left_value, right_value);
    if right_check {
        let unequal = constant(ir, IrConst::Boolean(false));
        equals = if_null(ir, right_slot, unequal, equals);
    }
    if left_check {
        let both_null = if right.nullable {
            let right_value = read(ir, right_slot);
            let null = constant(ir, IrConst::Null);
            ir.add_expr(IrExpr::primitive_bin_op(IrBinOp::Eq, right_value, null))
        } else {
            constant(ir, IrConst::Boolean(false))
        };
        equals = if_null(ir, left_slot, both_null, equals);
    }
    let block = ir.add_expr(IrExpr::Block {
        stmts,
        value: Some(equals),
    });
    ir.exprs[id as usize] = negated_if(ir, block, negate);
    ir.settle_positions(built..ir.exprs.len(), position);
}

fn adapt(ir: &mut IrFile, value: ExprId, adaptation: Adaptation, under: &Under) -> ExprId {
    match adaptation {
        Adaptation::None => value,
        Adaptation::Unbox(owner) => unbox(ir, value, owner),
        Adaptation::Box(owner) => {
            debug_assert!(under.contains_key(&owner));
            ir.add_expr(IrExpr::Call {
                callee: Box::new(Callee::ValueClassAdapter {
                    adapter: ValueClassAdapter::Box,
                    owner,
                }),
                dispatch_receiver: None,
                args: vec![value],
            })
        }
    }
}

/// `value`, or `value == false` for `!=`, which kotlinc emits as the negated branch over it.
pub(super) fn negated_if(ir: &mut IrFile, value: ExprId, negate: bool) -> IrExpr {
    if !negate {
        // A primitive comparison is the node itself, so a condition branches on it directly.
        if let comparison @ IrExpr::PrimitiveBinOp { .. } = &ir.exprs[value as usize] {
            return comparison.clone();
        }
        return IrExpr::Block {
            stmts: Vec::new(),
            value: Some(value),
        };
    }
    let zero = constant(ir, IrConst::Int(0));
    IrExpr::primitive_bin_op(IrBinOp::Eq, value, zero)
}

/// The `equals-impl0` comparison of two non-null unboxed operands of one value class, negated for
/// `!=`. kotlinc builds it at the `==`'s offsets, so the nodes built here take its position.
pub(super) fn same_class_comparison(
    ir: &mut IrFile,
    id: ExprId,
    owner: TypeName,
    carrier: &Ty,
    left: ExprId,
    right: ExprId,
    negate: bool,
) -> IrExpr {
    let built = ir.exprs.len();
    let position = ir.position(id);
    let call = compare(ir, owner, carrier, Comparison::SameClass, left, right);
    let comparison = negated_if(ir, call, negate);
    ir.settle_positions(built..ir.exprs.len(), position);
    comparison
}

/// kotlinc's comparison of two unsigned carriers: the primitive `==` of one carrier type, and
/// `areEqual` over the boxed carriers of two different ones.
fn compare_carriers(
    ir: &mut IrFile,
    left_carrier: Ty,
    right_carrier: Ty,
    left: ExprId,
    right: ExprId,
) -> ExprId {
    let mut read_as = |value: ExprId, carrier: Ty| {
        ir.add_expr(IrExpr::type_op(IrTypeOp::ImplicitCoercion, value, carrier))
    };
    let left = read_as(left, left_carrier);
    let right = read_as(right, right_carrier);
    if left_carrier == right_carrier {
        return ir.add_expr(IrExpr::primitive_bin_op(IrBinOp::Eq, left, right));
    }
    let any = Ty::nullable(Ty::obj_name(wk::any()));
    let call = ir.add_expr(IrExpr::Call {
        callee: Box::new(Callee::Static {
            owner: type_name("kotlin/jvm/internal/Intrinsics"),
            name: "areEqual".to_string(),
            descriptor: "(Ljava/lang/Object;Ljava/lang/Object;)Z".to_string(),
            inline: InlineKind::None,
        }),
        dispatch_receiver: None,
        args: vec![left, right],
    });
    ir.call_declared_params
        .insert(call, vec![any, any].into_boxed_slice());
    call
}

/// `equals-impl0(left, right)` over two carriers of one value class, `equals-impl(left, right)`
/// with a reference, or the unsigned carriers' comparison.
fn compare(
    ir: &mut IrFile,
    owner: TypeName,
    carrier: &Ty,
    comparison: Comparison,
    left: ExprId,
    right: ExprId,
) -> ExprId {
    if let Comparison::Carriers { other } = comparison {
        return compare_carriers(ir, *carrier, other, left, right);
    }
    let carrier = desc(carrier);
    let value = Ty::obj_name(owner);
    let any = Ty::nullable(Ty::obj_name(wk::any()));
    let (owner, name, descriptor, parameters) = match comparison {
        Comparison::SameClass => (
            owner,
            "equals-impl0",
            format!("({carrier}{carrier})Z"),
            [value, value],
        ),
        Comparison::Reference => (
            owner,
            "equals-impl",
            format!("({carrier}Ljava/lang/Object;)Z"),
            [value, any],
        ),
        Comparison::Carriers { .. } => unreachable!("carriers are compared by `compare_carriers`"),
    };
    let call = ir.add_expr(IrExpr::Call {
        callee: Box::new(Callee::Static {
            owner,
            name: name.to_string(),
            descriptor,
            inline: InlineKind::None,
        }),
        dispatch_receiver: None,
        args: vec![left, right],
    });
    // The declared parameters: the value class, and the other operand as the class or `Any?`. An
    // `Any?` carrier erases to `Object` like the second parameter, which only this tells apart.
    ir.call_declared_params
        .insert(call, parameters.to_vec().into_boxed_slice());
    call
}

/// `if (slot == null) when_null else otherwise`.
fn if_null(ir: &mut IrFile, slot: u32, when_null: ExprId, otherwise: ExprId) -> ExprId {
    let value = ir.add_expr(IrExpr::GetValue(slot));
    let null = constant(ir, IrConst::Null);
    let is_null = ir.add_expr(IrExpr::primitive_bin_op(IrBinOp::Eq, value, null));
    ir.add_when(
        vec![(Some(is_null), when_null), (None, otherwise)],
        Ty::Boolean,
    )
}

fn constant(ir: &mut IrFile, value: IrConst) -> ExprId {
    ir.add_expr(IrExpr::Const(value))
}

fn unbox(ir: &mut IrFile, receiver: ExprId, owner: TypeName) -> ExprId {
    super::unboxing_rewrites::unbox_call(ir, receiver, owner)
}
