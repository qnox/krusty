//! Atomic accesses through a property reference, resolved to the field it designates.
//!
//! The target stdlib declares each atomic field access as an intrinsic over a property reference,
//! and kotlinc lowers the intrinsic after inlining, once the reference is the literal the inlined
//! lambda returns. A library's atomicfu helper is such an inline function: it applies the
//! intrinsic to the result of invoking its lambda parameter. Its body lowers each access to an
//! [`IrCheckedOperation::AtomicFieldThrough`], and the caller's lambda lowers its property
//! reference to an [`IrCheckedOperation::FieldDesignation`]. After the unit expands its inline
//! calls, each access reaches the designation its expanded lambda produces and becomes the
//! [`IrCheckedOperation::AtomicField`] on that field. An access that reaches anything else, and a
//! designation no access consumes, decline the body.

use crate::ir::{ExprId, IrCheckedOperation, IrExpr, IrFile, IrTypeOp};
use crate::libraries::AtomicOperation;
use crate::types::Ty;

use super::decline::KlibBodyDeclineReason;

fn mismatch(detail: &str) -> KlibBodyDeclineReason {
    KlibBodyDeclineReason::SignatureMismatch(detail.to_owned())
}

/// The field `reference` designates, with the statements evaluated before it: the designation
/// itself, or the value of a block (an expanded lambda's body) that ends in one.
fn designation(ir: &IrFile, mut reference: ExprId) -> Option<(Vec<ExprId>, ExprId)> {
    let mut statements = Vec::new();
    loop {
        match ir.expr(reference) {
            IrExpr::Checked(operation)
                if matches!(**operation, IrCheckedOperation::FieldDesignation { .. }) =>
            {
                return Some((statements, reference));
            }
            IrExpr::Block {
                stmts,
                value: Some(value),
            } => {
                statements.extend(stmts.iter().copied());
                reference = *value;
            }
            _ => return None,
        }
    }
}

/// Resolve the atomic access `site` to the field its reference designates, in place.
pub(super) fn resolve(ir: &mut IrFile, site: ExprId) -> Result<(), KlibBodyDeclineReason> {
    let IrExpr::Checked(access) = ir.expr(site) else {
        unreachable!("the site is an atomic access")
    };
    let IrCheckedOperation::AtomicFieldThrough {
        operation,
        reference,
        operands,
    } = (**access).clone()
    else {
        unreachable!("the site is an atomic access")
    };
    let Some((statements, designation)) = designation(ir, reference) else {
        return Err(KlibBodyDeclineReason::UnsupportedOperation(
            "an atomic field access through another receiver than a property reference",
        ));
    };
    let IrExpr::Checked(designated) = ir.expr(designation) else {
        unreachable!("a designation was found")
    };
    let IrCheckedOperation::FieldDesignation {
        receiver,
        class,
        index,
        ty: field,
        final_,
    } = **designated
    else {
        unreachable!("a designation was found")
    };
    if final_ && operation != AtomicOperation::Load {
        return Err(mismatch("an atomic field access writes a final field"));
    }
    let result = operation.result_type(field);
    let ty = ir
        .logical_type(site)
        .ok_or_else(|| mismatch("an atomic field access has no type"))?;
    // A read crosses a generic declaration's boundary as the `Any?` the atomic's storage erases
    // to: a primitive field's value read at `Any?` is boxed there, and an `Any?` field read at
    // its declared type is cast back, as kotlinc's backends represent the coercion.
    let any = Ty::nullable(Ty::obj("kotlin/Any"));
    let crossing =
        (ty == any && !result.is_reference()) || (result == any && ty != any && !ty.is_nullable());
    if ty != result && !crossing {
        return Err(mismatch(
            "an atomic field access disagrees with its field's storage type",
        ));
    }
    if operands
        .iter()
        .any(|operand| ir.logical_type(*operand) != Some(field))
    {
        return Err(mismatch(
            "an atomic field access operand disagrees with its field's storage type",
        ));
    }
    let access = IrExpr::Checked(Box::new(IrCheckedOperation::AtomicField {
        operation,
        storage: crate::ir::IrAtomicFieldStorage::Instance {
            receiver,
            class,
            index,
        },
        operands,
    }));
    if crossing {
        // The access answers the field's own type; the site's `Any?` is that value coerced.
        let access = ir.add_expr(access);
        ir.set_logical_type(access, result);
        let crossed = IrExpr::type_op(IrTypeOp::ImplicitCoercion, access, ty);
        if statements.is_empty() {
            ir.exprs[site as usize] = crossed;
        } else {
            let crossed = ir.add_expr(crossed);
            ir.set_logical_type(crossed, ty);
            ir.exprs[site as usize] = IrExpr::Block {
                stmts: statements,
                value: Some(crossed),
            };
        }
        return Ok(());
    }
    if statements.is_empty() {
        ir.exprs[site as usize] = access;
    } else {
        let access = ir.add_expr(access);
        ir.set_logical_type(access, ty);
        ir.exprs[site as usize] = IrExpr::Block {
            stmts: statements,
            value: Some(access),
        };
    }
    Ok(())
}

/// Resolve every atomic access the unit's function bodies still make through a reference, now
/// that inline calls are expanded, and decline a designation that remains: no target creates
/// a property reference to a field of a library class.
pub(super) fn resolve_all(ir: &mut IrFile) -> Result<(), KlibBodyDeclineReason> {
    let accesses = reachable(ir)
        .into_iter()
        .filter(|&expression| {
            matches!(
                ir.expr(expression),
                IrExpr::Checked(operation)
                    if matches!(**operation, IrCheckedOperation::AtomicFieldThrough { .. })
            )
        })
        .collect::<Vec<_>>();
    for access in accesses {
        resolve(ir, access)?;
    }
    if reachable(ir).into_iter().any(|expression| {
        matches!(
            ir.expr(expression),
            IrExpr::Checked(operation)
                if matches!(**operation, IrCheckedOperation::FieldDesignation { .. })
        )
    }) {
        return Err(KlibBodyDeclineReason::UnsupportedOperation(
            "a property reference used other than as an atomic field access's receiver",
        ));
    }
    Ok(())
}

/// The expressions of every function body the unit keeps, outside the inline functions it
/// expands at each call and never emits.
fn reachable(ir: &IrFile) -> Vec<ExprId> {
    let mut pending = ir
        .functions
        .iter()
        .enumerate()
        .filter(|(function, _)| !ir.inline_only_fns.contains(&(*function as u32)))
        .filter_map(|(_, function)| function.body)
        .collect::<Vec<_>>();
    // Every expression of the file is a candidate, and the walk visits most of them, so the
    // visited set is a dense table indexed by expression id.
    let mut seen = vec![false; ir.exprs.len()];
    let mut found = Vec::new();
    while let Some(expression) = pending.pop() {
        if std::mem::replace(&mut seen[expression as usize], true) {
            continue;
        }
        found.push(expression);
        crate::ir::for_each_child(&ir.exprs, expression, &mut |child| pending.push(child));
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A load of a `Long` field the producer types as `Any?`, or of an `Any?` field it types as
    /// `Long`, is the field's value coerced to the site's type, not a disagreement.
    #[test]
    fn a_field_read_at_the_erased_type_is_the_field_value_coerced() {
        let any = Ty::nullable(Ty::obj("kotlin/Any"));
        for (field, site) in [(Ty::Long, any), (any, Ty::Long)] {
            coerced_read(field, site);
        }
    }

    fn coerced_read(field: Ty, site_type: Ty) {
        let mut ir = IrFile::default();
        let receiver = ir.add_expr(IrExpr::Const(crate::ir::IrConst::Null));
        let designation = ir.add_expr(IrExpr::Checked(Box::new(
            IrCheckedOperation::FieldDesignation {
                receiver,
                class: 0,
                index: 0,
                ty: field,
                final_: false,
            },
        )));
        let site = ir.add_expr(IrExpr::Checked(Box::new(
            IrCheckedOperation::AtomicFieldThrough {
                operation: AtomicOperation::Load,
                reference: designation,
                operands: Vec::new(),
            },
        )));
        ir.set_logical_type(site, site_type);
        resolve(&mut ir, site).expect("the read resolves");
        let IrExpr::TypeOp {
            op: IrTypeOp::ImplicitCoercion,
            arg,
            type_operand,
            ..
        } = ir.expr(site)
        else {
            panic!("the read is coerced to its site's type");
        };
        assert_eq!(*type_operand, site_type);
        assert_eq!(ir.logical_type(*arg), Some(field));
        assert!(matches!(
            ir.expr(*arg),
            IrExpr::Checked(operation) if matches!(**operation, IrCheckedOperation::AtomicField { .. })
        ));
    }
}
