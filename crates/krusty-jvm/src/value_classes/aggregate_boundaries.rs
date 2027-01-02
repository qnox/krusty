//! Erased reference boundaries for a dynamic invoke, a string template, and a vararg.
//!
//! Each element that enters an `Object` slot boxes. A spread contributes the array itself, so it
//! crosses into the vararg's own array type: `IntSpreadBuilder.addSpread` and `Arrays.copyOf` read
//! the carrier (`int[]` for `UIntArray`), and a spread that arrives as the box (a smart cast to
//! `UIntArray`, a nullable `UIntArray?` local) is unboxed first. A string-template part flows into
//! `StringBuilder.append(Object)` and boxes, unless it is an unboxed value or a boxed value-class
//! operand whose semantic type carries an unboxed representation (non-null value classes and
//! nullable value classes over non-null reference carriers), which kotlinc unboxes and renders
//! through `"null"` on `null` or static `toString-impl` over its carrier.

use super::value_boundaries::{carrier_join_box, record_value_boundary};
use super::{BoxOp, Repr, ReprCtx, Under};
use krusty::fx_hash::HashSet;
use krusty::ir::{ExprId, IrExpr};
use krusty::types::Ty;

pub(super) fn record(
    exprs: &[IrExpr],
    id: ExprId,
    repr_ctx: &ReprCtx<'_>,
    rendered_value_class_text: &HashSet<ExprId>,
    under: &Under,
    ops: &mut Vec<(ExprId, BoxOp)>,
) {
    let aggregate = match &exprs[id as usize] {
        IrExpr::InvokeFunction { args, .. } => Some((args.clone(), Vec::new(), None, false)),
        IrExpr::StringConcat(args, ..) => Some((args.clone(), Vec::new(), None, true)),
        IrExpr::Vararg {
            array_type,
            elements,
            spreads,
            ..
        } => Some((elements.clone(), spreads.clone(), Some(*array_type), false)),
        _ => None,
    };
    let Some((args, spread_flags, array_type, template)) = aggregate else {
        return;
    };
    for (index, element) in args.into_iter().enumerate() {
        if spread_flags.get(index).copied().unwrap_or(false) {
            if let Some(array_type) = array_type {
                record_value_boundary(ops, exprs, repr_ctx, element, array_type, under);
            }
            continue;
        }
        let representation = repr_ctx.repr(element);
        krusty::trace_compiler!(
            "value_classes",
            "reference aggregate expr {id} element {element} {:?} repr={}",
            &exprs[element as usize],
            match representation {
                Repr::Unboxed(_) => "Unboxed",
                Repr::Boxed(_) => "Boxed",
                Repr::NotVc => "NotVc",
            }
        );
        // A function value's argument and an array element are `Object` slots like any other.
        if !template {
            let slot = Ty::obj("kotlin/Any");
            record_value_boundary(ops, exprs, repr_ctx, element, slot, under);
            continue;
        }
        if rendered_value_class_text.contains(&element) {
            continue;
        }
        let template_renders_value_class = !repr_ctx.is_ty_param_operand(element);
        // A conditional over a suspend call's box may still merge on the carrier.
        let representation = match representation {
            Repr::Boxed(class)
                if carrier_join_box(exprs, repr_ctx, element, class, under).is_some() =>
            {
                Repr::Unboxed(class)
            }
            representation => representation,
        };
        match representation {
            Repr::Unboxed(value_class) => {
                // Synthesis already rendered this value-class carrier to text. The expression keeps
                // the nested class as its logical type so concat selects kotlinc's Object boundary,
                // but this exact provenance says the physical String must not be rendered again.
                let op = match repr_ctx.box_op(element, value_class) {
                    BoxOp::Box(value_class) if template_renders_value_class => {
                        BoxOp::StringOf(value_class, id)
                    }
                    BoxOp::BoxNull(value_class)
                        if template_renders_value_class
                            && !super::nullable_is_boxed(value_class, under) =>
                    {
                        BoxOp::StringOfNull(value_class)
                    }
                    BoxOp::BoxNull(value_class)
                        if template_renders_value_class
                            && !repr_ctx
                                .physical
                                .physical(element)
                                .is_some_and(Ty::is_nullable) =>
                    {
                        BoxOp::StringOf(value_class, id)
                    }
                    op => op,
                };
                ops.push((element, op));
            }
            Repr::Boxed(value_class) if template_renders_value_class => {
                if repr_ctx.operand_nonnull(element) {
                    ops.push((element, BoxOp::Unbox(value_class)));
                    ops.push((element, BoxOp::StringOf(value_class, id)));
                } else if !super::nullable_is_boxed(value_class, under) {
                    ops.push((element, BoxOp::UnboxNull(value_class)));
                    ops.push((element, BoxOp::StringOfNull(value_class)));
                }
            }
            Repr::Boxed(_) | Repr::NotVc => {}
        }
    }
}
