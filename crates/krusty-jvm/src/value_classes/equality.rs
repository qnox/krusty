//! kotlinc's specialized `==`/`!=` over a value class (`JvmInlineClassLowering.specializeEqualsCall`).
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
//! A generated member's property comparison is the same `==`, so it takes the same specialization:
//! a data class's through this pass, a value class's where its `equals-impl` is built, since the
//! pass does not visit a generated static.

use super::{desc, erase, is_ieee_fp, BoxOp, Repr, ReprCtx, Under};
use krusty::ir::{Callee, ExprId, IrBinOp, IrConst, IrExpr, IrFile, IrIntrinsic, IrTypeOp};
use krusty::libraries::InlineKind;
use krusty::types::{Ty, TypeName};

/// What one `==`/`!=` over a value class needs.
pub(super) enum Decision {
    /// A non-null value class against `null`: the answer is a constant (`!=` when `true`).
    Vacuous(bool),
    /// kotlinc's specialized comparison.
    Specialized(Equality),
    /// A boxed `areEqual`, with the operands that have to be boxed for it.
    Box([Option<(ExprId, BoxOp)>; 2]),
}

/// How the `==`/`!=` at `id` compares, or `None` when `id` is not an equality.
///
/// kotlinc compares two values of the SAME value class by their unboxed underlying
/// (`areEqual`/`icmp`), but a value class against ANY OTHER operand (`Any`, a different type) is
/// compared BOXED, so the synthesized `equals` (with its `is X` type check) decides:
/// `A("") == ""` must be `false`, not a raw `areEqual("","")`.
///
/// The built-in unsigned classes are value classes too. They are absent from the file-wide
/// representation map, since their values travel as ordinary primitives, so they join it here and
/// only where one of them meets a value that is not of its class.
pub(super) fn decide(ctx: &ReprCtx<'_>, with_unsigned: &Under, id: ExprId) -> Option<Decision> {
    let (op, l, r) = match ctx.exprs[id as usize] {
        IrExpr::PrimitiveBinOp {
            op: op @ (IrBinOp::Eq | IrBinOp::Ne),
            lhs,
            rhs,
            ..
        }
        | IrExpr::Equality {
            op: op @ (IrBinOp::Eq | IrBinOp::Ne),
            lhs,
            rhs,
            ..
        } => (op, lhs, rhs),
        _ => return None,
    };
    let is_null = |e: ExprId| matches!(ctx.exprs[e as usize], IrExpr::Const(IrConst::Null));
    // `vc == null` on a NON-NULL value class is vacuously `false` (`!=` → `true`), regardless of
    // the underlying (a non-null `A(null)` is NOT null). kotlinc folds it to a constant.
    let vc_side = if is_null(l) {
        Some(r)
    } else if is_null(r) {
        Some(l)
    } else {
        None
    };
    if let Some(vc) = vc_side {
        krusty::trace_compiler!(
            "value_classes",
            "value/null comparison expr {id} value={vc} {:?} repr={} nonnull={}",
            &ctx.exprs[vc as usize],
            match ctx.repr(vc) {
                Repr::Unboxed(_) => "Unboxed",
                Repr::Boxed(_) => "Boxed",
                Repr::NotVc => "NotVc",
            },
            ctx.operand_nonnull(vc),
        );
        if matches!(ctx.repr(vc), Repr::Unboxed(_)) && ctx.operand_nonnull(vc) {
            return Some(Decision::Vacuous(matches!(op, IrBinOp::Ne)));
        }
    }
    let unsigned = ReprCtx {
        under: with_unsigned,
        ..*ctx
    };
    let ctx = if unsigned_meets_reference(&unsigned, l, r) {
        &unsigned
    } else {
        ctx
    };
    if let Some(specialized) = specialize(ctx, l, r) {
        return Some(Decision::Specialized(specialized));
    }
    let boxed = |a: ExprId, other: ExprId| {
        let Repr::Unboxed(x) = ctx.repr(a) else {
            return None;
        };
        // A `Float`/`Double` underlying uses IEEE TOTAL-ORDER equality (`NaN == NaN`,
        // `0.0 != -0.0`), which the synthesized `equals`/`areEqual` path implements but a raw
        // `dcmp`/`fcmp` does not — so box even a same-class pair to route through it.
        // `kotlin_class_internal` (not `obj_internal`): the erased underlying arrives as a bare
        // `Ty::Float`/`Ty::Double` variant, whose `obj_internal()` is `None` — which would miss
        // the total-order case and leave a raw `fcmp`/`dcmp` in place.
        let total_order = matches!(
            ctx.under
                .get(&x)
                .map(|u| erase(u, ctx.under))
                .and_then(|u| u.non_null().kotlin_class_internal()),
            Some(fq_name) if is_ieee_fp(fq_name)
        );
        // "Same value class, same representation" — both UNBOXED. If the other side is BOXED (a
        // nullable-`X` over a primitive, say), box this one too so both compare boxed
        // (`areEqual` → `equals`), not a raw `icmp` of `LX;` against the underlying.
        let same_vc = !total_order
            && matches!(ctx.repr(other), Repr::Unboxed(o) if o == x)
            // A type-parameter operand is compared as its box.
            && !ctx.is_ty_param_operand(a)
            && !ctx.is_ty_param_operand(other);
        // A non-null operand boxes directly; a possibly-null one (`A?` over a reference) boxes
        // null-safely (`a == null ? null : box-impl(a)`) so the ctor null-check isn't hit. Either
        // way `areEqual` then runs the synthesized `equals`.
        (!same_vc && !is_null(other)).then(|| (a, ctx.box_op(a, x)))
    };
    Some(Decision::Box([boxed(l, r), boxed(r, l)]))
}

/// Whether one operand is a built-in unsigned value and the other is a reference that is not of
/// its class. Two values of one unsigned class compare as their primitive carriers, which needs no
/// realization. The other operand has to be known to be a reference: an unsigned result that
/// nothing classifies (`a and b`) must not pass for one.
fn unsigned_meets_reference(ctx: &ReprCtx<'_>, left: ExprId, right: ExprId) -> bool {
    let class = |id| match ctx.repr(id) {
        Repr::Unboxed(x) | Repr::Boxed(x) => Some(x),
        Repr::NotVc => None,
    };
    let is_null = |id: ExprId| matches!(ctx.exprs[id as usize], IrExpr::Const(IrConst::Null));
    let meets = |value: ExprId, other: ExprId| {
        class(value).is_some_and(|x| {
            is_builtin_unsigned(x)
                && class(other) != Some(x)
                && (class(other).is_some() || is_reference_operand(ctx, other))
        })
    };
    !is_null(left) && !is_null(right) && (meets(left, right) || meets(right, left))
}

/// Whether the declared or recorded type of the value at `id` is a reference.
fn is_reference_operand(ctx: &ReprCtx<'_>, id: ExprId) -> bool {
    let ty = match &ctx.exprs[id as usize] {
        IrExpr::GetValue(slot) => ctx.slots.get(slot).copied(),
        IrExpr::GetStatic(index) => ctx.types.static_type(*index),
        IrExpr::RefGet { elem, .. } => Some(*elem),
        IrExpr::PropertyRead { ty, .. } | IrExpr::InvokeFunction { ret: ty, .. } => Some(*ty),
        IrExpr::TypeOp {
            op: IrTypeOp::ImplicitCoercion | IrTypeOp::Cast | IrTypeOp::CastNonNull,
            type_operand,
            ..
        } => Some(*type_operand),
        _ => ctx.types.get(&id),
    };
    ty.is_some_and(Ty::is_reference)
}

fn is_builtin_unsigned(class: TypeName) -> bool {
    [Ty::UByte, Ty::UShort, Ty::UInt, Ty::ULong]
        .into_iter()
        .any(|ty| ty.kotlin_class_internal() == Some(class))
}

/// The specialized comparison chosen for one `==`/`!=`.
#[derive(Clone, Copy)]
pub(super) struct Equality {
    value_class: TypeName,
    left: Operand,
    right: Operand,
    /// A null-checked operand that is already a variable read is copied to a temporary as well, as
    /// kotlinc copies the operands of a value class's `equals-impl`.
    copies_reads: bool,
}

/// How one operand is carried.
#[derive(Clone, Copy)]
struct Operand {
    nullable: bool,
    /// The operand is compared as the value class's carrier, not as a reference to a box or
    /// another object.
    unboxed: bool,
    /// The operand arrives as its box and is unboxed before the comparison.
    arrives_boxed: bool,
    /// The operand's type as a temporary holds it.
    ty: Ty,
}

/// The specialization kotlinc applies to `left == right`, if any.
pub(super) fn specialize(ctx: &ReprCtx<'_>, left: ExprId, right: ExprId) -> Option<Equality> {
    let is_null = |id: ExprId| matches!(ctx.exprs[id as usize], IrExpr::Const(IrConst::Null));
    if is_null(left)
        || is_null(right)
        || ctx.is_ty_param_operand(left)
        || ctx.is_ty_param_operand(right)
    {
        return None;
    }
    let carrier = |x: TypeName, nullable: bool| {
        let carrier = erase(ctx.under.get(&x)?, ctx.under);
        Some(if nullable {
            Ty::nullable(carrier)
        } else {
            carrier
        })
    };
    let boxed = |x: TypeName, nullable: bool| {
        Some(Operand {
            nullable,
            unboxed: !nullable,
            arrives_boxed: !nullable,
            ty: if nullable {
                Ty::nullable(Ty::obj_name(x))
            } else {
                carrier(x, false)?
            },
        })
    };
    let left_nullable = !ctx.operand_nonnull(left);
    let (value_class, left) = match ctx.repr(left) {
        Repr::Unboxed(x) => (
            x,
            Operand {
                nullable: left_nullable,
                unboxed: true,
                arrives_boxed: false,
                ty: carrier(x, left_nullable)?,
            },
        ),
        Repr::Boxed(x) => (x, boxed(x, left_nullable)?),
        _ => return None,
    };
    let right_nullable = !ctx.operand_nonnull(right);
    let right = match ctx.repr(right) {
        Repr::Unboxed(y) if y == value_class => Operand {
            nullable: right_nullable,
            unboxed: true,
            arrives_boxed: false,
            ty: carrier(y, right_nullable)?,
        },
        Repr::Boxed(y) if y == value_class => boxed(y, right_nullable)?,
        Repr::NotVc => Operand {
            nullable: right_nullable,
            unboxed: false,
            arrives_boxed: false,
            ty: ctx
                .types
                .get(&right)
                .filter(|ty| ty.is_nullable() || !ty.is_jvm_scalar())?,
        },
        _ => return None,
    };
    (left.unboxed || right.unboxed).then_some(Equality {
        value_class,
        left,
        right,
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
        return Some(compare(ir, owner, &carrier, true, left, right));
    }
    if super::nullable_is_boxed(owner, under) {
        return None;
    }
    let operand = Operand {
        nullable,
        unboxed: true,
        arrives_boxed: false,
        ty: Ty::nullable(carrier),
    };
    let comparison = ir.add_expr(IrExpr::primitive_bin_op(IrBinOp::Eq, left, right));
    let equality = Equality {
        value_class: owner,
        left: operand,
        right: operand,
        copies_reads: true,
    };
    realize(ir, comparison, equality, under, &mut fresh);
    Some(comparison)
}

/// The specialization of the property comparison a generated `equals` makes at `id`.
pub(super) fn specialize_generated_property(ctx: &ReprCtx<'_>, id: ExprId) -> Option<Equality> {
    let (left, right) = generated_property_operands(&ctx.exprs[id as usize])?;
    specialize(ctx, left, right)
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

/// Rewrite the `==`/`!=` at `id` as `equality`. `fresh` is the next unused local slot.
pub(super) fn realize(
    ir: &mut IrFile,
    id: ExprId,
    equality: Equality,
    under: &Under,
    fresh: &mut u32,
) {
    let (op, lhs, rhs) = match ir.exprs[id as usize] {
        IrExpr::PrimitiveBinOp { op, lhs, rhs, .. } | IrExpr::Equality { op, lhs, rhs, .. } => {
            (op, lhs, rhs)
        }
        ref other => {
            let (lhs, rhs) = generated_property_operands(other)
                .expect("a specialized equality is `==`/`!=` or a generated property comparison");
            (IrBinOp::Eq, lhs, rhs)
        }
    };
    let Equality {
        value_class: owner,
        left,
        right,
        copies_reads,
    } = equality;
    let carrier = under
        .get(&owner)
        .map(|underlying| erase(underlying, under))
        .expect("a specialized value class has an underlying type");
    // kotlinc's `specializeEqualsCall` builds the specialized comparison at the `==`'s offsets:
    // every node built here takes its position.
    let built = ir.exprs.len();
    let position = ir.position(id);
    let mut carried = |operand: Operand, value: ExprId| match operand.arrives_boxed {
        true => unbox(ir, value, owner),
        false => value,
    };
    let lhs = carried(left, lhs);
    let rhs = carried(right, rhs);
    let left_check = left.nullable;
    let right_check = right.unboxed && right.nullable;
    if !left_check && !right_check {
        let equals = compare(ir, owner, &carrier, right.unboxed, lhs, rhs);
        ir.exprs[id as usize] = negated_if(ir, equals, matches!(op, IrBinOp::Ne));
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
    let mut left_value = read(ir, left_slot);
    if left_check && !left.unboxed {
        left_value = unbox(ir, left_value, owner);
    }
    let right_value = read(ir, right_slot);
    let mut equals = compare(ir, owner, &carrier, right.unboxed, left_value, right_value);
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
    ir.exprs[id as usize] = negated_if(ir, block, matches!(op, IrBinOp::Ne));
    ir.settle_positions(built..ir.exprs.len(), position);
}

/// `value`, or `value == false` for `!=`, which kotlinc emits as the negated branch over it.
pub(super) fn negated_if(ir: &mut IrFile, value: ExprId, negate: bool) -> IrExpr {
    if !negate {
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
    let call = compare(ir, owner, carrier, true, left, right);
    let comparison = negated_if(ir, call, negate);
    ir.settle_positions(built..ir.exprs.len(), position);
    comparison
}

/// `equals-impl0(left, right)` over two carriers, or `equals-impl(left, right)` with a reference.
pub(super) fn compare(
    ir: &mut IrFile,
    owner: TypeName,
    carrier: &Ty,
    right_unboxed: bool,
    left: ExprId,
    right: ExprId,
) -> ExprId {
    let carrier = desc(carrier);
    let value = Ty::obj_name(owner);
    let (name, descriptor, right_parameter) = if right_unboxed {
        ("equals-impl0", format!("({carrier}{carrier})Z"), value)
    } else {
        (
            "equals-impl",
            format!("({carrier}Ljava/lang/Object;)Z"),
            Ty::nullable(Ty::obj("kotlin/Any")),
        )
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
        .insert(call, vec![value, right_parameter].into_boxed_slice());
    call
}

/// The actual value passed to the already-selected `equals(Any?)` declaration. Common IR keeps the
/// checked widening to `Any?`; JVM value-class realization needs the value underneath when two
/// unboxed instances can compare their carriers directly.
pub(super) fn value_class_equals_argument(exprs: &[IrExpr], argument: ExprId) -> ExprId {
    match &exprs[argument as usize] {
        IrExpr::TypeOp {
            op: krusty::ir::IrTypeOp::ImplicitCoercion,
            arg,
            type_operand,
            ..
        } if type_operand
            .non_null()
            .obj_internal()
            .is_some_and(|classifier| classifier == krusty::types::wk::any()) =>
        {
            *arg
        }
        _ => argument,
    }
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
