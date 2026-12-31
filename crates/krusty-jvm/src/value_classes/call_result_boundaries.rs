//! Physical results at checked generic-call boundaries involving a value class.
//!
//! Common lowering retains the selected declaration result, the substituted semantic result, and
//! their coercion. JVM generic erasure runs before this module, but value-class carriers are known
//! only inside value-class lowering. Joining both facts here avoids two incorrect approximations:
//! treating a declared `Tagged<A>` result as its box before its carrier is known, and attaching a
//! value-class representation fact to unrelated generic scalar/reference coercions.

use krusty::ir::{ExprId, IrExpr, IrFile, IrTypeOp, NullCheck};
use krusty::types::Ty;

use super::{erase, Under};

fn value_class(ty: Ty, underlying: &Under) -> bool {
    ty.non_null()
        .obj_internal()
        .is_some_and(|classifier| underlying.contains_key(&classifier))
}

fn physical_boundary(
    declared: Ty,
    erased_result: Option<Ty>,
    target: Ty,
    underlying: &Under,
) -> Option<Option<Ty>> {
    // A type parameter whose erased upper bound is a value class is declared as that value class.
    let declared = super::member_names::value_class_bound_occurrence(declared, underlying);
    let declared_value_class = value_class(declared, underlying);
    let target_value_class = value_class(target, underlying);
    if !declared_value_class && !target_value_class {
        return None;
    }

    // A declaration that names a value class returns its carrier. A bare type parameter
    // instantiated with that class instead returns through its already-erased reference slot.
    let physical = if declared_value_class {
        erase(&declared, underlying)
    } else {
        erased_result?
    };
    let target = if target_value_class {
        erase(&target, underlying)
    } else {
        target
    };
    let different_slots = krusty::jvm::physical_type::ir_ty_to_jvm(&physical)
        != krusty::jvm::physical_type::ir_ty_to_jvm(&target);
    // A bare type parameter crosses the erased generic slot as a box even when that slot and the
    // value class's carrier share the same descriptor (for example, `T` and `Slot(Any?)` are both
    // `Object`). Preserve the physical slot as a representation fact; descriptor equality alone
    // cannot express the box/carrier distinction.
    Some((declared.is_ty_param() || different_slots).then_some(physical))
}

/// Whether `coercion` reads a bare type parameter's result, which its call leaves boxed.
fn is_generic_call_result(
    ir: &IrFile,
    coercion: ExprId,
    call_result: ExprId,
    underlying: &Under,
) -> bool {
    ir.declaration_result_coercions.contains(&coercion)
        && crate::call_result_boundaries::declaration_result_call(ir, call_result)
            .and_then(|call| ir.call_declared_ret.get(&call))
            .is_some_and(|declared| {
                declared.is_ty_param()
                    && !value_class(
                        super::member_names::value_class_bound_occurrence(*declared, underlying),
                        underlying,
                    )
            })
}

/// `x!!` over a generic result read at a value class checks the reference the call left, and only
/// then reads the value class out of it, as kotlinc does. The assertion moves beneath the
/// declaration-result coercion, which keeps the outer expression id.
fn check_before_reading(ir: &mut IrFile, underlying: &Under) {
    let assertions = (0..ir.exprs.len())
        .filter_map(|index| {
            let assertion = ExprId::try_from(index).expect("expression arena index");
            let IrExpr::NotNullAssert {
                operand,
                check: NullCheck::Source,
            } = ir.exprs[index]
            else {
                return None;
            };
            let IrExpr::TypeOp {
                op: IrTypeOp::ImplicitCoercion,
                arg,
                type_operand,
                ..
            } = ir.exprs[operand as usize]
            else {
                return None;
            };
            (value_class(type_operand, underlying)
                && (is_generic_call_result(ir, operand, arg, underlying)
                    || super::boxedness::is_erased_reference_slot_read(
                        &ir.exprs[arg as usize],
                        underlying,
                    )))
            .then_some((assertion, operand, arg))
        })
        .collect::<Vec<_>>();

    for (assertion, coercion, reference) in assertions {
        let check = ir.exprs[assertion as usize].clone();
        let mut read = ir.exprs[coercion as usize].clone();
        // The read keeps the assertion's own types: its value is known not to be `null`.
        if let IrExpr::TypeOp {
            arg, type_operand, ..
        } = &mut read
        {
            *arg = coercion;
            *type_operand = type_operand.non_null();
        }
        ir.exprs[assertion as usize] = read;
        ir.exprs[coercion as usize] = match check {
            IrExpr::NotNullAssert { check, .. } => IrExpr::NotNullAssert {
                operand: reference,
                check,
            },
            _ => unreachable!("collected from an assertion"),
        };
        ir.copy_types(reference, coercion);
        if ir.declaration_result_coercions.remove(&coercion) {
            ir.declaration_result_coercions.insert(assertion);
        }
    }
}

pub(super) fn realize(ir: &mut IrFile, underlying: &Under) {
    check_before_reading(ir, underlying);
    let mut coercions = ir
        .declaration_result_coercions
        .iter()
        .copied()
        .collect::<Vec<_>>();
    coercions.sort_unstable();
    let boundaries = coercions
        .into_iter()
        .filter_map(|coercion| match ir.exprs.get(coercion as usize)? {
            IrExpr::TypeOp {
                op: IrTypeOp::ImplicitCoercion,
                arg,
                type_operand,
                ..
            } => Some((*arg, *type_operand)),
            _ => None,
        })
        .filter_map(|(expression, target)| {
            // A retained inline body has already crossed and removed its declaration ABI; its
            // result slot is specialized to the call-site type.
            if ir.inline_regions.contains(&expression) {
                return None;
            }
            let call = crate::call_result_boundaries::declaration_result_call(ir, expression)?;
            let declared = *ir.call_declared_ret.get(&call)?;
            let erased = ir
                .physical_type(expression)
                .or_else(|| crate::call_result_boundaries::erased_result_slot(ir, call, declared));
            physical_boundary(declared, erased, target, underlying)
                .map(|physical| (expression, physical))
        })
        .collect::<Vec<_>>();

    for (expression, physical) in boundaries {
        if let Some(physical) = physical {
            ir.set_physical_type(expression, physical);
        } else {
            ir.take_physical_type(expression);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use krusty::types::type_name;

    fn carriers() -> Under {
        [
            (type_name("test/Tagged"), Ty::String),
            (type_name("test/Token"), Ty::String),
            (type_name("test/Slot"), Ty::nullable(Ty::obj("kotlin/Any"))),
        ]
        .into_iter()
        .collect()
    }

    #[test]
    fn a_declared_generic_value_class_result_is_already_its_carrier() {
        let underlying = carriers();
        let parameter = Ty::ty_param("A", Ty::nullable(Ty::obj("kotlin/Any")));
        let declared = Ty::obj_args("test/Tagged", &[parameter]);
        let target = Ty::obj_args("test/Tagged", &[Ty::Int]);

        assert_eq!(
            physical_boundary(declared, None, target, &underlying),
            Some(None)
        );
    }

    #[test]
    fn a_bare_type_parameter_result_keeps_its_erased_box_boundary() {
        let underlying = carriers();
        let declared = Ty::ty_param("T", Ty::nullable(Ty::obj("kotlin/Any")));
        let erased = Ty::nullable(Ty::obj("kotlin/Any"));
        let target = Ty::obj("test/Token");

        assert_eq!(
            physical_boundary(declared, Some(erased), target, &underlying),
            Some(Some(erased))
        );
    }

    #[test]
    fn a_bare_type_parameter_keeps_a_box_when_its_carrier_has_the_same_descriptor() {
        let underlying = carriers();
        let erased = Ty::nullable(Ty::obj("kotlin/Any"));
        let declared = Ty::ty_param("T", erased);

        assert_eq!(
            physical_boundary(declared, Some(erased), Ty::obj("test/Slot"), &underlying),
            Some(Some(erased))
        );
    }

    #[test]
    fn a_declared_value_class_is_boxed_only_after_its_carrier_result() {
        let underlying = carriers();
        let declared = Ty::obj("test/Token");

        assert_eq!(
            physical_boundary(declared, Some(declared), Ty::obj("kotlin/Any"), &underlying),
            Some(Some(Ty::String))
        );
    }

    #[test]
    fn an_unrelated_nullable_generic_scalar_is_not_a_value_class_boundary() {
        let underlying = carriers();
        let declared = Ty::ty_param("T", Ty::nullable(Ty::obj("kotlin/Any")));

        assert_eq!(
            physical_boundary(
                declared,
                Some(Ty::nullable(Ty::obj("kotlin/Any"))),
                Ty::nullable(Ty::Int),
                &underlying,
            ),
            None
        );
    }
}
