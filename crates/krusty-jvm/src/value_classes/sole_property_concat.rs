//! Keep generic value-class sole-property operands at their erased reference carrier in string
//! templates and concatenated `.toString()` calls, matching kotlinc.

use super::{erase, Under};
use crate::concatenated_to_string::AnyToStringCalls;
use krusty::backend::CheckedBackendCallables;
use krusty::fx_hash::{HashMap, HashSet};
use krusty::ir::{ExprId, IrExpr, IrFile, IrTypeOp};
use krusty::types::{Ty, TyKind, TypeName};

/// Whether this value class's declared property crosses a generic JVM slot. The declaration's
/// underlying type owns that fact; the recursively erased carrier alone cannot distinguish
/// `R<T>.value: T` from `Outer.inner: Inner` when both ultimately erase to `Object`. An applied
/// `Outer<T>.inner: Inner<T>` holds the bare value of `Inner` too, although its type names `T`.
pub(super) fn property_has_erased_generic_slot(
    class: TypeName,
    declared: Ty,
    under: &Under,
) -> bool {
    let occurrence = match declared.non_null().kind() {
        TyKind::DefinitelyNotNull(parameter) => parameter,
        _ => declared.non_null(),
    };
    occurrence.is_ty_param()
        && under
            .get(&class)
            .is_some_and(|carrier| erase(carrier, under).is_erased_top())
}

/// Retarget single-use substitution coercions over generic value-class sole-property reads to the
/// property's erased reference carrier when consumed by string concatenation or a non-value-class
/// `.toString()` operand of one.
pub(super) fn keep_erased_parts(
    ir: &mut IrFile,
    callables: &CheckedBackendCallables,
    sole_property_coercions: &HashSet<ExprId>,
    under: &Under,
) {
    if sole_property_coercions.is_empty() {
        return;
    }
    let uses = expression_use_counts(ir);
    let to_string_calls = AnyToStringCalls::new(ir);
    let mut retargets = Vec::new();
    for expression in &ir.exprs {
        let IrExpr::StringConcat(parts, ..) = expression else {
            continue;
        };
        for &part in parts {
            let candidate =
                if let Some(receiver) = to_string_calls.to_string_receiver(ir, callables, part) {
                    if is_value_class_coercion(ir, receiver, under) {
                        continue;
                    }
                    receiver
                } else {
                    part
                };
            if uses.get(&candidate).copied().unwrap_or(0) != 1 {
                continue;
            }
            let IrExpr::TypeOp {
                op: IrTypeOp::ImplicitCoercion,
                arg,
                type_operand,
                ..
            } = ir.expr(candidate)
            else {
                continue;
            };
            if !sole_property_coercions.contains(arg) {
                continue;
            }
            let Some(declared) = ir.logical_type(*arg) else {
                continue;
            };
            if !declared.is_ty_param()
                || krusty::ir::erased_occurrence(declared)
                    .and_then(|ty| ty.non_null().obj_internal())
                    .is_some_and(|classifier| under.contains_key(&classifier))
            {
                continue;
            }
            let Some(carrier) = ir.physical_type(*arg) else {
                continue;
            };
            if carrier.is_reference() && carrier != *type_operand {
                retargets.push((candidate, carrier));
            }
        }
    }
    for (candidate, carrier) in retargets {
        if let IrExpr::TypeOp {
            op: IrTypeOp::ImplicitCoercion,
            type_operand,
            ..
        } = &mut ir.exprs[candidate as usize]
        {
            *type_operand = carrier;
        }
        ir.set_physical_type(candidate, carrier);
        ir.set_logical_type(candidate, carrier);
    }
}

fn is_value_class_coercion(ir: &IrFile, expression: ExprId, under: &Under) -> bool {
    matches!(
        ir.expr(expression),
        IrExpr::TypeOp {
            op: IrTypeOp::ImplicitCoercion,
            type_operand,
            ..
        } if type_operand
            .non_null()
            .obj_internal()
            .is_some_and(|classifier| under.contains_key(&classifier))
    )
}

fn expression_use_counts(ir: &IrFile) -> HashMap<ExprId, usize> {
    let mut uses = HashMap::default();
    for id in 0..ir.exprs.len() {
        krusty::ir::for_each_child(&ir.exprs, id as ExprId, &mut |child| {
            *uses.entry(child).or_insert(0) += 1;
        });
    }
    uses
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::concatenated_to_string::test_any_to_string_callables;
    use krusty::fir::{ExternalCallableId, ResolvedFunctionOverrideTarget};
    use krusty::ir::{Callee, IrConcatForm, IrVirtualTarget};
    use krusty::types::{type_name, wk};

    #[test]
    fn keeps_erased_reference_carrier_for_single_use_generic_sole_property_in_concat() {
        let mut ir = IrFile::default();
        let mut under = Under::default();
        let s_vc = type_name("test/S");
        under.insert(s_vc, Ty::String);

        let ext_any_to_string = ExternalCallableId::from_raw(1);
        let any_to_string_target = Some(IrVirtualTarget::Function(
            ResolvedFunctionOverrideTarget::External(ext_any_to_string),
        ));

        let object = Ty::obj("java/lang/Object");
        let t_param = Ty::ty_param("T", Ty::obj("kotlin/Any"));
        let t_s_param = Ty::ty_param("U", Ty::obj_name(s_vc));

        // Plain generic sole-property read (`X<String>.x: String`) -> retargets to Object.
        let prop_str = ir.add_expr(IrExpr::GetValue(0));
        ir.set_logical_type(prop_str, t_param);
        ir.set_physical_type(prop_str, object);
        let coerced_str = ir.add_expr(IrExpr::type_op(
            IrTypeOp::ImplicitCoercion,
            prop_str,
            Ty::String,
        ));
        ir.set_logical_type(coerced_str, Ty::String);
        ir.set_physical_type(coerced_str, Ty::String);

        // Non-value-class `.toString()` operand (`X<String>.x.toString()`) -> receiver retargets to Object.
        let prop_str_to_string = ir.add_expr(IrExpr::GetValue(1));
        ir.set_logical_type(prop_str_to_string, t_param);
        ir.set_physical_type(prop_str_to_string, object);
        let coerced_str_to_string = ir.add_expr(IrExpr::type_op(
            IrTypeOp::ImplicitCoercion,
            prop_str_to_string,
            Ty::String,
        ));
        ir.set_logical_type(coerced_str_to_string, Ty::String);
        ir.set_physical_type(coerced_str_to_string, Ty::String);
        let str_to_string_call = ir.add_expr(IrExpr::Call {
            callee: Box::new(Callee::Virtual {
                owner: wk::any(),
                name: "toString".to_string(),
                descriptor: "()Ljava/lang/String;".to_string(),
                params: None,
                interface: false,
                module_target: None,
                target: any_to_string_target.clone(),
            }),
            dispatch_receiver: Some(coerced_str_to_string),
            args: vec![],
        });

        // Value-class-bounded sole-property read (`OuterGenS<S>.inner: S`) -> must stay S.
        let prop_vc_bound = ir.add_expr(IrExpr::GetValue(2));
        ir.set_logical_type(prop_vc_bound, t_s_param);
        ir.set_physical_type(prop_vc_bound, Ty::String);
        let coerced_vc_bound = ir.add_expr(IrExpr::type_op(
            IrTypeOp::ImplicitCoercion,
            prop_vc_bound,
            Ty::obj_name(s_vc),
        ));
        ir.set_logical_type(coerced_vc_bound, Ty::obj_name(s_vc));
        ir.set_physical_type(coerced_vc_bound, Ty::obj_name(s_vc));

        // Nested value-class `.toString()` receiver (`XN<S>.x.toString()`) -> must stay S.
        let prop_nested_vc = ir.add_expr(IrExpr::GetValue(3));
        ir.set_logical_type(prop_nested_vc, t_param);
        ir.set_physical_type(prop_nested_vc, object);
        let coerced_nested_vc = ir.add_expr(IrExpr::type_op(
            IrTypeOp::ImplicitCoercion,
            prop_nested_vc,
            Ty::obj_name(s_vc),
        ));
        ir.set_logical_type(coerced_nested_vc, Ty::obj_name(s_vc));
        ir.set_physical_type(coerced_nested_vc, Ty::obj_name(s_vc));
        let nested_vc_to_string_call = ir.add_expr(IrExpr::Call {
            callee: Box::new(Callee::Virtual {
                owner: wk::any(),
                name: "toString".to_string(),
                descriptor: "()Ljava/lang/String;".to_string(),
                params: None,
                interface: false,
                module_target: None,
                target: any_to_string_target,
            }),
            dispatch_receiver: Some(coerced_nested_vc),
            args: vec![],
        });

        let bang = ir.add_expr(IrExpr::Const(krusty::ir::IrConst::String("!".into())));
        ir.add_expr(IrExpr::StringConcat(
            vec![
                coerced_str,
                str_to_string_call,
                coerced_vc_bound,
                nested_vc_to_string_call,
                bang,
            ],
            IrConcatForm::Template,
        ));

        let sole_property_coercions =
            HashSet::from_iter([prop_str, prop_str_to_string, prop_vc_bound, prop_nested_vc]);
        let callables = test_any_to_string_callables(ext_any_to_string);
        keep_erased_parts(&mut ir, &callables, &sole_property_coercions, &under);

        assert_eq!(ir.physical_type(coerced_str), Some(object));
        assert_eq!(ir.logical_type(coerced_str), Some(object));
        assert_eq!(ir.physical_type(coerced_str_to_string), Some(object));
        assert_eq!(ir.logical_type(coerced_str_to_string), Some(object));
        assert_eq!(ir.physical_type(coerced_vc_bound), Some(Ty::obj_name(s_vc)));
        assert_eq!(
            ir.physical_type(coerced_nested_vc),
            Some(Ty::obj_name(s_vc))
        );
        assert_eq!(ir.logical_type(coerced_nested_vc), Some(Ty::obj_name(s_vc)));
    }

    #[test]
    fn only_a_declared_type_parameter_marks_a_generic_property_slot() {
        let generic = type_name("fixture/Generic");
        let nullable_generic = type_name("fixture/NullableGeneric");
        let inner = type_name("fixture/Inner");
        let outer = type_name("fixture/Outer");
        let any = Ty::obj("kotlin/Any");
        let parameter = Ty::ty_param("T", any);
        let under = Under::from_iter([
            (generic, parameter),
            (nullable_generic, Ty::nullable(parameter)),
            (inner, any),
            (outer, Ty::obj_name(inner)),
        ]);

        assert!(property_has_erased_generic_slot(generic, parameter, &under));
        assert!(property_has_erased_generic_slot(
            nullable_generic,
            Ty::nullable(parameter),
            &under
        ));
        assert!(!property_has_erased_generic_slot(
            outer,
            Ty::obj_name(inner),
            &under
        ));
        assert!(!property_has_erased_generic_slot(
            outer,
            Ty::obj_args_name(inner, &[parameter]),
            &under
        ));
    }
}
