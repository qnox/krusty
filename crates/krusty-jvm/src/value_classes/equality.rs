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

use super::{call_results::CallTypes, desc, erase, Repr, ReprCtx, Under};
use krusty::ir::{Callee, ExprId, IrBinOp, IrConst, IrExpr, IrFile, IrTypeOp};
use krusty::libraries::InlineKind;
use krusty::types::{wk, Ty, TypeName};

/// The specialized comparison chosen for one `==`/`!=`.
#[derive(Clone, Copy)]
pub(super) struct Equality {
    value_class: TypeName,
    left: Operand,
    right: Operand,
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
    if is_null(left) || is_null(right) {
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
    })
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
        _ => unreachable!("a specialized equality is a primitive or recorded `==`/`!=`"),
    };
    let Equality {
        value_class: owner,
        left,
        right,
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
        IrExpr::GetValue(slot) => slot,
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

/// kotlinc's specialization of each call `a.equals(b)` on a value class, which arrives as
/// `equals-impl(a, b)` over `a`'s carrier, by `b`'s static type:
/// - a non-null value of the same class: `a == b`, which [`specialize`] turns into
///   `equals-impl0(a, b)` over both carriers;
/// - the `null` literal: the box's own `equals(null)`;
/// - anything else stays `equals-impl`, with `b` as a reference.
///
/// The boundary pass then boxes and unboxes the operands of the rewritten node.
pub(super) fn specialize_calls(ir: &mut IrFile, under: &Under) {
    for id in 0..ir.exprs.len() as ExprId {
        let IrExpr::Call {
            callee,
            dispatch_receiver: None,
            args,
        } = &ir.exprs[id as usize]
        else {
            continue;
        };
        let Callee::Static { owner, name, .. } = &**callee else {
            continue;
        };
        let (&[receiver, argument], "equals-impl") = (args.as_slice(), name.as_str()) else {
            continue;
        };
        let owner = *owner;
        if !under.contains_key(&owner) {
            continue;
        }
        // The argument as written, without its coercion to the parameter's `Any?`.
        let value = match &ir.exprs[argument as usize] {
            IrExpr::TypeOp {
                op: IrTypeOp::ImplicitCoercion,
                arg,
                type_operand,
                ..
            } if type_operand.non_null().obj_internal() == Some(wk::any()) => *arg,
            _ => argument,
        };
        let built = ir.exprs.len();
        let position = ir.position(id);
        if matches!(ir.exprs[value as usize], IrExpr::Const(IrConst::Null)) {
            let boxed = ir.add_expr(super::per_branch_boxing::box_call(receiver, owner));
            ir.set_physical_type(boxed, Ty::obj_name(owner));
            let any = Ty::nullable(Ty::obj("kotlin/Any"));
            ir.call_declared_params
                .insert(id, vec![any].into_boxed_slice());
            ir.exprs[id as usize] = IrExpr::Call {
                callee: Box::new(Callee::Virtual {
                    owner,
                    name: "equals".to_string(),
                    descriptor: "(Ljava/lang/Object;)Z".to_string(),
                    params: None,
                    interface: false,
                    module_target: None,
                    target: None,
                }),
                dispatch_receiver: Some(boxed),
                args: vec![argument],
            };
        } else if !is_flow_proven_cast(&ir.exprs[value as usize])
            && CallTypes::of(ir)
                .get(&value)
                .is_some_and(|ty| !ty.is_nullable() && ty.obj_internal() == Some(owner))
        {
            ir.call_declared_params.remove(&id);
            ir.exprs[id as usize] = IrExpr::primitive_bin_op(IrBinOp::Eq, receiver, value);
        } else {
            continue;
        }
        ir.settle_positions(built..ir.exprs.len(), position);
    }
}

/// A cast the checker added from what flow proved, which the source never wrote. kotlinc leaves
/// an `equals` argument as declared where only the variable's initializer narrows it.
fn is_flow_proven_cast(expression: &IrExpr) -> bool {
    matches!(
        expression,
        IrExpr::TypeOp {
            flow_proven: true,
            ..
        }
    )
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
