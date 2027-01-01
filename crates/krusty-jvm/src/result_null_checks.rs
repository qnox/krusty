//! Null checks over an erased call, property-read, or shared-cell read result.
//!
//! A generic call returns its JVM erasure (`Object` for `Cell<String>.read()`), and checked IR
//! narrows that slot to the substituted type with a coercion directly over the call. A generic
//! property read leaves its accessor's erasure the same way, and a captured `var` stored in a
//! `Ref$ObjectRef` cell reads its `element` as `Object`. kotlinc checks the value in the slot
//! that produced it and only then casts or unboxes the checked value, so a `!!` or a
//! platform-type assertion over such a coercion moves beneath it: `checkNotNull` reads the raw
//! slot, and the `checkcast` or unboxing follows.

use krusty::ir::{ExprId, IrExpr, IrFile, IrTypeOp};
use krusty::jvm::physical_type::ir_ty_to_jvm;
use krusty::types::Ty;

pub(super) fn check_before_result_coercion(ir: &mut IrFile) {
    materialize_unnamed_checks_before_result_coercion(ir);
    let placements = (0..ir.exprs.len())
        .filter_map(|assertion| {
            let assertion = assertion as ExprId;
            let IrExpr::NotNullAssert { operand, .. } = ir.exprs[assertion as usize] else {
                return None;
            };
            let root = operand;
            let mut coercion = operand;
            while let IrExpr::Block {
                value: Some(value), ..
            } = ir.exprs[coercion as usize]
            {
                coercion = value;
            }
            let IrExpr::TypeOp {
                op,
                arg,
                type_operand,
                ..
            } = ir.exprs[coercion as usize]
            else {
                return None;
            };
            let (slot, from_shared_cell) = match op {
                IrTypeOp::ImplicitCoercion => {
                    match crate::call_result_boundaries::terminal_call(&ir.exprs, arg) {
                        Some(call) => (
                            crate::call_result_boundaries::checked_result_slot(ir, call)?,
                            false,
                        ),
                        None => match generic_property_read_slot(ir, coercion, arg) {
                            Some(slot) => (slot, false),
                            None => (shared_cell_read_slot(ir, arg)?, true),
                        },
                    }
                }
                IrTypeOp::Cast if !ir.written_casts.contains(&coercion) => {
                    (shared_cell_read_slot(ir, arg)?, true)
                }
                _ => return None,
            };
            let slot = ir_ty_to_jvm(&slot);
            let target = ir_ty_to_jvm(&type_operand);
            (slot.is_reference()
                && ((target.is_reference() && slot != target)
                    || (from_shared_cell && target.is_jvm_scalar())))
            .then_some((assertion, root, coercion, from_shared_cell))
        })
        .collect::<Vec<_>>();
    for (assertion, root, coercion, from_shared_cell) in placements {
        let IrExpr::NotNullAssert { check, .. } = ir.exprs[assertion as usize].clone() else {
            unreachable!("a collected placement is a null assertion");
        };
        let (op, arg, type_operand, same_erased_upper_bound) = match ir.exprs[coercion as usize] {
            IrExpr::TypeOp {
                op,
                arg,
                type_operand,
                same_erased_upper_bound,
                ..
            } => (op, arg, type_operand, same_erased_upper_bound),
            _ => unreachable!("a collected placement asserts over a coercion"),
        };
        let (operand, same_erased_upper_bound) = if from_shared_cell {
            if let IrExpr::RefGet { holder, elem } = ir.exprs[arg as usize] {
                if !is_value_class_or_unsigned(ir, elem)
                    && !is_value_class_or_unsigned(ir, type_operand)
                    && ir_ty_to_jvm(&elem) != Ty::obj("java/lang/Object")
                {
                    let raw_read = ir.add_expr(IrExpr::RefGet {
                        holder,
                        elem: Ty::nullable(Ty::obj("kotlin/Any")),
                    });
                    ir.copy_position(arg, raw_read);
                    ir.copy_inline_copy_mark(arg, raw_read);
                    (raw_read, false)
                } else {
                    (arg, same_erased_upper_bound)
                }
            } else {
                (arg, same_erased_upper_bound)
            }
        } else {
            (arg, same_erased_upper_bound)
        };
        // The assertion keeps its identity as the consumer's operand, now as the coercion; the
        // former coercion node becomes the assertion over the producer's own slot.
        ir.exprs[coercion as usize] = IrExpr::NotNullAssert { operand, check };
        ir.exprs[assertion as usize] = IrExpr::type_op(op, root, type_operand)
            .with_same_erased_upper_bound(same_erased_upper_bound);
        if ir.declaration_result_coercions.remove(&coercion) {
            ir.declaration_result_coercions.insert(assertion);
        }
    }
    retain_checked_result_at_non_null_coercion(ir);
}

/// The slot a property read leaves before its declaration-result coercion, when that slot is a
/// type parameter's erasure: `Simple<T : Base>.nul: T?` read as `Both?` leaves `Base`, exactly as a
/// generic call does. Any other read keeps its own representation boundary.
fn generic_property_read_slot(
    ir: &IrFile,
    coercion: ExprId,
    read: ExprId,
) -> Option<krusty::types::Ty> {
    if !ir.declaration_result_coercions.contains(&coercion) {
        return None;
    }
    let IrExpr::PropertyRead { ty, .. } = ir.exprs.get(read as usize)? else {
        return None;
    };
    matches!(ty.non_null().kind(), krusty::types::TyKind::TyParam(..)).then_some(*ty)
}

fn is_value_class_or_unsigned(ir: &IrFile, ty: Ty) -> bool {
    let base = ty.non_null();
    base.is_unsigned()
        || base
            .obj_internal()
            .is_some_and(|name| ir.is_value_class_name(name))
}

/// The `Object` slot read from a captured `Ref$ObjectRef.element` before smart-cast narrowing
/// or unboxing. Non-null value-class cells are excluded because value-class erasure runs later.
fn shared_cell_read_slot(ir: &IrFile, read: ExprId) -> Option<Ty> {
    let IrExpr::RefGet { elem, .. } = ir.exprs.get(read as usize)? else {
        return None;
    };
    let (_, descriptor) = crate::shared_captures::holder_class(elem);
    if descriptor != "Ljava/lang/Object;" || !ir_ty_to_jvm(elem).is_reference() {
        return None;
    }
    if !elem.is_nullable() && is_value_class_or_unsigned(ir, *elem) {
        return None;
    }
    Some(krusty::jvm::physical_type::descriptor_operand_ty(
        descriptor,
    ))
}

/// Common lowering gives `!!` a separate coercion from its nullable input to its non-null
/// result. After moving the check beneath the declaration conversion, keep that conversion at
/// this outer edge too, so the consumer can select the checked producer's reference slot.
fn retain_checked_result_at_non_null_coercion(ir: &mut IrFile) {
    for index in 0..ir.exprs.len() {
        let IrExpr::TypeOp {
            op: IrTypeOp::ImplicitCoercion,
            arg: inner,
            type_operand: target,
            ..
        } = ir.exprs[index]
        else {
            continue;
        };
        if !ir.declaration_result_coercions.contains(&inner)
            || !ir_ty_to_jvm(&target).is_reference()
        {
            continue;
        }
        let IrExpr::TypeOp {
            op: IrTypeOp::ImplicitCoercion,
            arg: checked,
            type_operand: nullable,
            ..
        } = ir.exprs[inner as usize]
        else {
            continue;
        };
        if nullable.is_nullable()
            && target == nullable.non_null()
            && matches!(
                ir.expr(checked),
                IrExpr::NotNullAssert {
                    check: krusty::ir::NullCheck::Source,
                    ..
                }
            )
        {
            ir.exprs[index] = IrExpr::type_op(IrTypeOp::ImplicitCoercion, checked, target);
            ir.declaration_result_coercions.remove(&inner);
            ir.declaration_result_coercions.insert(index as ExprId);
        }
    }
}

/// Unwrap an external provider result bridge beneath `produced`, either directly or at the tail
/// of an operand-binding block chain, when it targets `expected_type`.
fn peel_provider_result_bridge(
    ir: &IrFile,
    produced: ExprId,
    expected_type: Ty,
) -> (ExprId, Option<(Option<ExprId>, ExprId, ExprId)>) {
    let mut parent_block = None;
    let mut current = produced;
    while let Some(IrExpr::Block {
        value: Some(next), ..
    }) = ir.exprs.get(current as usize)
    {
        parent_block = Some(current);
        current = *next;
    }
    if ir.jvm_external_result_coercions.contains(&current) {
        if let Some(IrExpr::TypeOp {
            op: IrTypeOp::ImplicitCoercion,
            arg: underlying,
            type_operand,
            ..
        }) = ir.exprs.get(current as usize)
        {
            if *type_operand == expected_type {
                return (*underlying, Some((parent_block, current, *underlying)));
            }
        }
    }
    (produced, None)
}

/// Rewire `owner_block`'s trailing block value to `new_tail` and record `slot` on each enclosing
/// block from `root` through `owner_block`.
fn rewire_block_tail(
    ir: &mut IrFile,
    root: ExprId,
    owner_block: ExprId,
    new_tail: ExprId,
    slot: Ty,
) {
    if let IrExpr::Block { value, .. } = &mut ir.exprs[owner_block as usize] {
        *value = Some(new_tail);
    }
    let mut current = root;
    while let IrExpr::Block {
        value: Some(next), ..
    } = ir.exprs[current as usize]
    {
        ir.set_physical_type(current, slot);
        if current == owner_block {
            break;
        }
        current = next;
    }
}

/// An unnamed platform check materializes its operand so it can check and then yield the same
/// value. When that operand is a generic call result, the temporary must own the declaration's
/// erased slot, not the call-site narrowing: kotlinc stores `Object`, checks that local, and casts
/// or unboxes only the final read. Common lowering keeps the whole sequence as one block, which
/// makes this JVM representation choice explicit and unambiguous here.
fn materialize_unnamed_checks_before_result_coercion(ir: &mut IrFile) {
    let placements = (0..ir.exprs.len())
        .filter_map(|block| {
            let IrExpr::Block {
                stmts,
                value: Some(result),
            } = ir.exprs.get(block)?
            else {
                return None;
            };
            let [declaration, assertion] = stmts.as_slice() else {
                return None;
            };
            let IrExpr::Variable {
                index,
                init: Some(init_root),
                named: false,
                ..
            } = ir.exprs.get(*declaration as usize)?
            else {
                return None;
            };
            let IrExpr::NotNullAssert {
                operand: checked,
                check: krusty::ir::NullCheck::Unnamed { .. },
            } = ir.exprs.get(*assertion as usize)?
            else {
                return None;
            };
            let IrExpr::GetValue(checked_value) = ir.exprs.get(*checked as usize)? else {
                return None;
            };
            let mut outer_owner_block = None;
            let mut coercion = *init_root;
            while let Some(IrExpr::Block {
                value: Some(next), ..
            }) = ir.exprs.get(coercion as usize)
            {
                outer_owner_block = Some(coercion);
                coercion = *next;
            }
            let IrExpr::TypeOp {
                op: IrTypeOp::ImplicitCoercion,
                arg: produced,
                type_operand,
                ..
            } = ir.exprs.get(coercion as usize)?
            else {
                return None;
            };
            let is_declaration_coercion = ir.declaration_result_coercions.contains(&coercion);
            if !is_declaration_coercion && !ir.jvm_external_result_coercions.contains(&coercion) {
                return None;
            }
            let (yielded_value, needs_result_coercion) = match ir.exprs.get(*result as usize)? {
                IrExpr::TypeOp {
                    op: IrTypeOp::ImplicitCoercion,
                    arg: yielded,
                    type_operand: yielded_type,
                    ..
                } if yielded_type == type_operand || *yielded_type == type_operand.non_null() => {
                    let IrExpr::GetValue(yielded_value) = ir.exprs.get(*yielded as usize)? else {
                        return None;
                    };
                    (*yielded_value, false)
                }
                IrExpr::GetValue(yielded_value) => (*yielded_value, true),
                _ => return None,
            };
            if checked_value != index || yielded_value != *index {
                return None;
            }
            let (call_root, peeled_bridge) = if is_declaration_coercion {
                peel_provider_result_bridge(ir, *produced, *type_operand)
            } else {
                (*produced, None)
            };
            let call = crate::call_result_boundaries::terminal_call(&ir.exprs, call_root)?;
            if !crate::call_result_boundaries::emits_as_call(ir, call) {
                return None;
            }
            let slot = crate::call_result_boundaries::checked_result_slot(ir, call)?;
            let physical = ir_ty_to_jvm(&slot);
            let target = ir_ty_to_jvm(type_operand);
            (physical.is_reference()
                && ((target.is_reference() && physical != target) || target.is_jvm_scalar()))
            .then_some((
                block as ExprId,
                *declaration,
                *init_root,
                outer_owner_block,
                coercion,
                *produced,
                peeled_bridge,
                call,
                *result,
                *type_operand,
                slot,
                needs_result_coercion,
            ))
        })
        .collect::<Vec<_>>();

    for (
        block,
        declaration,
        init_root,
        outer_owner_block,
        coercion,
        produced,
        peeled_bridge,
        call,
        result,
        type_operand,
        slot,
        needs_result_coercion,
    ) in placements
    {
        let unwrapped_produced = match peeled_bridge {
            Some((Some(inner_owner), bridge, underlying)) => {
                ir.jvm_external_result_coercions.remove(&bridge);
                ir.set_physical_type(underlying, slot);
                rewire_block_tail(ir, produced, inner_owner, underlying, slot);
                produced
            }
            Some((None, bridge, underlying)) => {
                ir.jvm_external_result_coercions.remove(&bridge);
                underlying
            }
            None => produced,
        };
        let new_init = if let Some(owner_block) = outer_owner_block {
            rewire_block_tail(ir, init_root, owner_block, unwrapped_produced, slot);
            init_root
        } else {
            unwrapped_produced
        };
        let IrExpr::Variable { ty, init, .. } = &mut ir.exprs[declaration as usize] else {
            unreachable!("a collected unnamed check starts with a variable declaration");
        };
        *ty = slot;
        *init = Some(new_init);
        if needs_result_coercion {
            let (coerced, _) = krusty::ir::clone_expression_dag(ir, result);
            ir.exprs[coerced as usize] =
                IrExpr::type_op(IrTypeOp::ImplicitCoercion, result, type_operand);
            let IrExpr::Block { value, .. } = &mut ir.exprs[block as usize] else {
                unreachable!("a collected unnamed check is owned by a block");
            };
            *value = Some(coerced);
        }
        ir.set_physical_type(unwrapped_produced, slot);
        ir.set_physical_type(new_init, slot);
        ir.set_physical_type(call, slot);
        ir.declaration_result_coercions.remove(&coercion);
        ir.jvm_external_result_coercions.remove(&coercion);
    }
}

#[cfg(test)]
mod tests {
    use super::check_before_result_coercion;
    use krusty::ir::{Callee, IrExpr, IrFile, IrFunction, IrTypeOp, NullCheck};
    use krusty::types::Ty;

    #[test]
    fn a_source_assertions_non_null_shell_retains_only_its_exact_result_boundary() {
        for (marked, target, retained) in [
            (true, Ty::String, true),
            (false, Ty::String, false),
            (true, Ty::obj("java/lang/CharSequence"), false),
        ] {
            let mut ir = IrFile::default();
            let declared = Ty::ty_param("T", Ty::nullable(Ty::obj("kotlin/Any")));
            let function = ir.add_fun(IrFunction {
                name: "produced".to_string(),
                params: Vec::new(),
                ret: declared,
                body: None,
                is_static: true,
                dispatch_receiver: None,
                param_checks: Vec::new(),
            });
            let call = ir.add_expr(IrExpr::Call {
                callee: Box::new(Callee::local(function)),
                dispatch_receiver: None,
                args: Vec::new(),
            });
            ir.call_declared_ret.insert(call, declared);
            let conversion = ir.add_expr(IrExpr::type_op(
                IrTypeOp::ImplicitCoercion,
                call,
                Ty::nullable(Ty::String),
            ));
            if marked {
                ir.declaration_result_coercions.insert(conversion);
            }
            let assertion = ir.add_expr(IrExpr::NotNullAssert {
                operand: conversion,
                check: NullCheck::Source,
            });
            let outer = ir.add_expr(IrExpr::type_op(
                IrTypeOp::ImplicitCoercion,
                assertion,
                target,
            ));

            check_before_result_coercion(&mut ir);

            assert_eq!(ir.declaration_result_coercions.contains(&outer), retained);
            assert_eq!(
                ir.declaration_result_coercions.contains(&assertion),
                marked && !retained
            );
            assert!(matches!(
                ir.expr(conversion),
                IrExpr::NotNullAssert { operand, check: NullCheck::Source } if *operand == call
            ));
            assert!(matches!(
                ir.expr(outer),
                IrExpr::TypeOp { arg, type_operand, .. }
                    if *arg == if retained { conversion } else { assertion }
                        && *type_operand == target
            ));
        }
    }

    #[test]
    fn an_unnamed_check_casts_a_plain_materialized_result_after_the_check() {
        let mut ir = IrFile::default();
        let body = ir.add_expr(IrExpr::UnitInstance);
        let function = ir.add_fun(IrFunction {
            name: "pick".to_string(),
            params: Vec::new(),
            ret: Ty::obj("kotlin/Any"),
            body: Some(body),
            is_static: true,
            dispatch_receiver: None,
            param_checks: Vec::new(),
        });
        let call = ir.add_expr(IrExpr::Call {
            callee: Box::new(Callee::local(function)),
            dispatch_receiver: None,
            args: Vec::new(),
        });
        ir.call_declared_ret
            .insert(call, Ty::ty_param("T", Ty::nullable(Ty::obj("kotlin/Any"))));
        let set = Ty::obj("kotlin/collections/Set");
        let initial_coercion = ir.add_expr(IrExpr::type_op(IrTypeOp::ImplicitCoercion, call, set));
        ir.declaration_result_coercions.insert(initial_coercion);
        let declaration = ir.add_expr(IrExpr::Variable {
            index: 0,
            ty: set,
            init: Some(initial_coercion),
            named: false,
        });
        let checked = ir.add_expr(IrExpr::GetValue(0));
        let assertion = ir.add_expr(IrExpr::NotNullAssert {
            operand: checked,
            check: NullCheck::Unnamed {
                site: krusty::ir::NullCheckSite::Value,
            },
        });
        let result = ir.add_expr(IrExpr::GetValue(0));
        let block = ir.add_expr(IrExpr::Block {
            stmts: vec![declaration, assertion],
            value: Some(result),
        });

        check_before_result_coercion(&mut ir);

        assert!(matches!(
            ir.expr(declaration),
            IrExpr::Variable { ty, init: Some(value), .. }
                if *ty == Ty::nullable(Ty::obj("kotlin/Any")) && *value == call
        ));
        let IrExpr::Block {
            value: Some(coerced),
            ..
        } = ir.expr(block)
        else {
            panic!("the materialization remains a value block");
        };
        assert!(matches!(
            ir.expr(*coerced),
            IrExpr::TypeOp {
                op: IrTypeOp::ImplicitCoercion,
                arg,
                type_operand, .. } if *arg == result && *type_operand == set
        ));
        assert!(!ir.declaration_result_coercions.contains(&initial_coercion));
    }

    #[test]
    fn source_assertion_moves_before_shared_cell_narrowing_and_unboxing() {
        let holder = 0;
        let base = Ty::obj("Base");
        let sub = Ty::obj("Sub");
        let erased_any = Ty::nullable(Ty::obj("kotlin/Any"));
        for (op, written, elem, target, should_move, expected_elem) in [
            (
                IrTypeOp::Cast,
                false,
                Ty::nullable(Ty::String),
                Ty::String,
                true,
                erased_any,
            ),
            (
                IrTypeOp::Cast,
                false,
                Ty::nullable(base),
                sub,
                true,
                erased_any,
            ),
            (
                IrTypeOp::Cast,
                true,
                erased_any,
                Ty::nullable(Ty::String),
                false,
                erased_any,
            ),
            (
                IrTypeOp::ImplicitCoercion,
                false,
                Ty::nullable(Ty::Int),
                Ty::Int,
                true,
                erased_any,
            ),
            (
                IrTypeOp::ImplicitCoercion,
                false,
                erased_any,
                Ty::Int,
                true,
                erased_any,
            ),
            (
                IrTypeOp::ImplicitCoercion,
                false,
                Ty::Int,
                Ty::Int,
                false,
                Ty::Int,
            ),
        ] {
            let mut ir = IrFile::default();
            let holder_read = ir.add_expr(IrExpr::GetValue(holder));
            let cell_read = ir.add_expr(IrExpr::RefGet {
                holder: holder_read,
                elem,
            });
            let coercion = ir.add_expr(IrExpr::type_op(op, cell_read, target));
            if written {
                ir.written_casts.insert(coercion);
            }
            let assertion = ir.add_expr(IrExpr::NotNullAssert {
                operand: coercion,
                check: NullCheck::Source,
            });

            check_before_result_coercion(&mut ir);

            if should_move {
                assert!(matches!(
                    ir.expr(coercion),
                    IrExpr::NotNullAssert {
                        operand,
                        check: NullCheck::Source
                    } if matches!(
                        ir.expr(*operand),
                        IrExpr::RefGet { elem: actual, .. } if *actual == expected_elem
                    )
                ));
                assert!(matches!(
                    ir.expr(assertion),
                    IrExpr::TypeOp {
                        op: outer_op,
                        arg,
                        type_operand,
                        ..
                    } if *outer_op == op && *arg == coercion && *type_operand == target
                ));
            } else {
                assert!(matches!(
                    ir.expr(coercion),
                    IrExpr::TypeOp {
                        op: inner_op,
                        arg,
                        type_operand,
                        ..
                    } if *inner_op == op && *arg == cell_read && *type_operand == target
                ));
                assert!(matches!(
                    ir.expr(assertion),
                    IrExpr::NotNullAssert {
                        operand,
                        check: NullCheck::Source
                    } if *operand == coercion
                ));
            }
        }
    }

    #[test]
    fn unnamed_check_unwraps_provider_bridge_and_keeps_erased_slot_over_platform_narrowing() {
        let object = Ty::obj("java/lang/Object");
        let nullable_object = Ty::nullable(object);
        let declared_t = Ty::ty_param("T", Ty::nullable(Ty::obj("kotlin/Any")));
        let platform_string = Ty::platform_nullable(Ty::String);

        for wrap_in_block in [false, true] {
            let mut ir = IrFile::default();
            let call = ir.add_expr(IrExpr::Call {
                callee: Box::new(Callee::Virtual {
                    owner: krusty::types::type_name("java/util/function/Supplier"),
                    name: "get".to_string(),
                    descriptor: "()Ljava/lang/Object;".to_string(),
                    params: Some((Vec::new(), object)),
                    interface: true,
                    module_target: None,
                    target: None,
                }),
                dispatch_receiver: None,
                args: Vec::new(),
            });
            ir.call_declared_ret.insert(call, declared_t);
            ir.set_physical_type(call, object);

            let bridge = ir.add_expr(IrExpr::type_op(
                IrTypeOp::ImplicitCoercion,
                call,
                platform_string,
            ));
            ir.jvm_external_result_coercions.insert(bridge);

            let produced = if wrap_in_block {
                ir.add_expr(IrExpr::Block {
                    stmts: Vec::new(),
                    value: Some(bridge),
                })
            } else {
                bridge
            };

            let outer_coercion = ir.add_expr(IrExpr::type_op(
                IrTypeOp::ImplicitCoercion,
                produced,
                platform_string,
            ));
            ir.declaration_result_coercions.insert(outer_coercion);

            let declaration = ir.add_expr(IrExpr::Variable {
                index: 0,
                ty: platform_string,
                init: Some(outer_coercion),
                named: false,
            });
            let checked = ir.add_expr(IrExpr::GetValue(0));
            let assertion = ir.add_expr(IrExpr::NotNullAssert {
                operand: checked,
                check: NullCheck::Unnamed {
                    site: krusty::ir::NullCheckSite::Value,
                },
            });
            let read = ir.add_expr(IrExpr::GetValue(0));
            let narrowed = ir.add_expr(IrExpr::type_op(
                IrTypeOp::ImplicitCoercion,
                read,
                Ty::String,
            ));
            ir.add_expr(IrExpr::Block {
                stmts: vec![declaration, assertion],
                value: Some(narrowed),
            });

            check_before_result_coercion(&mut ir);

            let expected_init = if wrap_in_block { produced } else { call };
            assert!(matches!(
                ir.expr(declaration),
                IrExpr::Variable { ty, init: Some(value), .. }
                    if *ty == nullable_object && *value == expected_init
            ));
            if wrap_in_block {
                assert!(matches!(
                    ir.expr(produced),
                    IrExpr::Block { value: Some(inner), .. } if *inner == call
                ));
                assert_eq!(ir.physical_type(produced), Some(nullable_object));
            }
            assert_eq!(ir.physical_type(call), Some(nullable_object));
            assert!(!ir.declaration_result_coercions.contains(&outer_coercion));
            assert!(!ir.jvm_external_result_coercions.contains(&bridge));
        }
    }

    #[test]
    fn unnamed_check_keeps_erased_slot_for_primitive_specialization() {
        let mut ir = IrFile::default();
        let object = Ty::obj("java/lang/Object");
        let nullable_object = Ty::nullable(object);
        let declared_t = Ty::ty_param("T", Ty::nullable(Ty::obj("kotlin/Any")));

        let call = ir.add_expr(IrExpr::Call {
            callee: Box::new(Callee::Virtual {
                owner: krusty::types::type_name("java/util/function/Supplier"),
                name: "get".to_string(),
                descriptor: "()Ljava/lang/Object;".to_string(),
                params: Some((Vec::new(), object)),
                interface: true,
                module_target: None,
                target: None,
            }),
            dispatch_receiver: None,
            args: Vec::new(),
        });
        ir.call_declared_ret.insert(call, declared_t);
        ir.set_physical_type(call, object);

        let coercion = ir.add_expr(IrExpr::type_op(IrTypeOp::ImplicitCoercion, call, Ty::Int));
        ir.declaration_result_coercions.insert(coercion);

        let declaration = ir.add_expr(IrExpr::Variable {
            index: 0,
            ty: Ty::Int,
            init: Some(coercion),
            named: false,
        });
        let checked = ir.add_expr(IrExpr::GetValue(0));
        let assertion = ir.add_expr(IrExpr::NotNullAssert {
            operand: checked,
            check: NullCheck::Unnamed {
                site: krusty::ir::NullCheckSite::Value,
            },
        });
        let read = ir.add_expr(IrExpr::GetValue(0));
        let block = ir.add_expr(IrExpr::Block {
            stmts: vec![declaration, assertion],
            value: Some(read),
        });

        check_before_result_coercion(&mut ir);

        assert!(matches!(
            ir.expr(declaration),
            IrExpr::Variable { ty, init: Some(value), .. }
                if *ty == nullable_object && *value == call
        ));
        let IrExpr::Block {
            value: Some(yielded),
            ..
        } = ir.expr(block)
        else {
            panic!("the materialization remains a value block");
        };
        assert!(matches!(
            ir.expr(*yielded),
            IrExpr::TypeOp {
                op: IrTypeOp::ImplicitCoercion,
                arg,
                type_operand,
                ..
            } if *arg == read && *type_operand == Ty::Int
        ));
        assert_eq!(ir.physical_type(call), Some(nullable_object));
        assert!(!ir.declaration_result_coercions.contains(&coercion));
    }

    #[test]
    fn unnamed_check_unwraps_try_arm_block_and_external_bridge() {
        let object = Ty::obj("java/lang/Object");
        let platform_string = Ty::platform_nullable(Ty::String);
        for (bridge_target, check_target, expect_unbox_coercion) in [
            (platform_string, Ty::String, false),
            (Ty::Int, Ty::Int, true),
        ] {
            let mut ir = IrFile::default();
            let call = ir.add_expr(IrExpr::Call {
                callee: Box::new(Callee::Virtual {
                    owner: krusty::types::type_name("java/util/function/Supplier"),
                    name: "get".to_string(),
                    descriptor: "()Ljava/lang/Object;".to_string(),
                    params: None,
                    interface: true,
                    module_target: None,
                    target: None,
                }),
                dispatch_receiver: None,
                args: Vec::new(),
            });
            ir.set_physical_type(call, object);

            let bridge = ir.add_expr(IrExpr::type_op(
                IrTypeOp::ImplicitCoercion,
                call,
                bridge_target,
            ));
            ir.jvm_external_result_coercions.insert(bridge);

            let arm_block = ir.add_expr(IrExpr::Block {
                stmts: Vec::new(),
                value: Some(bridge),
            });

            let declaration = ir.add_expr(IrExpr::Variable {
                index: 0,
                ty: bridge_target,
                init: Some(arm_block),
                named: false,
            });
            let checked = ir.add_expr(IrExpr::GetValue(0));
            let assertion = ir.add_expr(IrExpr::NotNullAssert {
                operand: checked,
                check: NullCheck::Unnamed {
                    site: krusty::ir::NullCheckSite::Value,
                },
            });
            let read = ir.add_expr(IrExpr::GetValue(0));
            let value = if expect_unbox_coercion {
                read
            } else {
                ir.add_expr(IrExpr::type_op(
                    IrTypeOp::ImplicitCoercion,
                    read,
                    check_target,
                ))
            };
            let check_block = ir.add_expr(IrExpr::Block {
                stmts: vec![declaration, assertion],
                value: Some(value),
            });

            check_before_result_coercion(&mut ir);

            assert!(matches!(
                ir.expr(declaration),
                IrExpr::Variable { ty, init: Some(init), .. } if *ty == object && *init == arm_block
            ));
            assert!(matches!(
                ir.expr(arm_block),
                IrExpr::Block { value: Some(inner), .. } if *inner == call
            ));
            assert_eq!(ir.physical_type(arm_block), Some(object));
            assert_eq!(ir.physical_type(call), Some(object));
            assert!(!ir.jvm_external_result_coercions.contains(&bridge));
            if expect_unbox_coercion {
                let IrExpr::Block {
                    value: Some(yielded),
                    ..
                } = ir.expr(check_block)
                else {
                    panic!("the materialization remains a value block");
                };
                assert!(matches!(
                    ir.expr(*yielded),
                    IrExpr::TypeOp {
                        op: IrTypeOp::ImplicitCoercion,
                        arg,
                        type_operand,
                        ..
                    } if *arg == read && *type_operand == check_target
                ));
            }
        }
    }
}
