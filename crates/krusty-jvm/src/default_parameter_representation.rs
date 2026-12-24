//! JVM representation facts shared by default-stub realization and emission.
//!
//! A primitive-bounded Kotlin type parameter has two physical forms at this boundary: its real
//! method uses the primitive bound, and its `$default` stub uses the corresponding JDK wrapper when
//! the parameter has a default. kotlinc's stub takes a parameter without one as the primitive:
//! `fun <C : Char> f(a: C, b: C = a)` gives `f$default(char, Character, int, Object)`.

use krusty::ir::{Callee, ExprId, IrConst, IrExpr, IrFile};
use krusty::jvm::physical_type::ir_ty_to_jvm;
use krusty::types::{Ty, TyKind, TypeName};

/// Record every parameter each `$default` stub takes boxed: value-class boxes collected during
/// representation lowering together with defaulted primitive-bounded Kotlin type parameters, as
/// their JDK wrappers.
pub(super) fn record_stub_boxed_params(ir: &mut IrFile, value_class_boxed: Vec<(u32, usize, Ty)>) {
    for (function, index, ty) in value_class_boxed {
        record_stub_boxed_param(ir, function, index, ty);
    }
    record_defaulted_primitive_bounds(ir);
}

fn record_stub_boxed_param(ir: &mut IrFile, function: u32, index: usize, ty: Ty) {
    let parameters = ir.default_stub_boxed_params.entry(function).or_default();
    if !parameters.iter().any(|&(parameter, _)| parameter == index) {
        parameters.push((index, ty));
    }
}

/// Record, with the parameters each `$default` stub takes boxed, every defaulted one that is a
/// primitive-bounded type parameter, as its JDK wrapper.
pub(super) fn record_defaulted_primitive_bounds(ir: &mut IrFile) {
    let mut boxed = Vec::new();
    for (function, parameters) in ir
        .function_facts
        .iter()
        .filter_map(|(function, facts)| Some((function, facts.params.as_ref()?)))
    {
        let Some(defaults) = &parameters.defaults else {
            continue;
        };
        let declaration = &ir.functions[function as usize];
        // The defaults are recorded before a value class's member becomes static over its
        // receiver.
        let receiver =
            usize::from(declaration.is_static && declaration.dispatch_receiver.is_some());
        let defaulted = (0..declaration.params.len())
            .filter(|&index| {
                index
                    .checked_sub(receiver)
                    .and_then(|index| defaults.get(index))
                    .is_some_and(Option::is_some)
            })
            .collect::<Vec<_>>();
        // Representation lowering may have already erased `declaration.params` to the carrier (as
        // on primary `constructor-impl`); consult the un-erased Kotlin member signature whenever
        // one was recorded.
        let declared_params = match ir.jvm_value_class_member_signatures.get(&function) {
            Some(signature) => {
                assert_eq!(
                    signature.params.len(),
                    declaration.params.len(),
                    "recorded value-class member signature arity must match physical parameter count for {}",
                    declaration.name
                );
                signature.params.as_slice()
            }
            None => declaration.params.as_slice(),
        };
        for (index, wrapper) in defaulted_primitive_bounds(declared_params, &defaulted) {
            boxed.push((function, index, wrapper));
        }
    }
    for (function, index, wrapper) in boxed {
        record_stub_boxed_param(ir, function, index, wrapper);
    }
}

/// Each of the `defaulted` positions of `parameters` that is a primitive-bounded type parameter,
/// with the JDK wrapper the `$default` stub takes it as.
pub(super) fn defaulted_primitive_bounds(
    parameters: &[Ty],
    defaulted: &[usize],
) -> Vec<(usize, Ty)> {
    defaulted
        .iter()
        .filter_map(|&index| {
            let (_, wrapper) = primitive_bounded_type_parameter(*parameters.get(index)?)?;
            Some((index, wrapper))
        })
        .collect()
}

/// `(primitive, JDK wrapper)` when `declared` is a non-null type parameter bounded by a JVM
/// primitive.
pub(super) fn primitive_bounded_type_parameter(declared: Ty) -> Option<(Ty, Ty)> {
    let TyKind::TyParam(_, bound) = declared.non_null().kind() else {
        return None;
    };
    if declared.is_nullable() {
        return None;
    }
    let primitive = ir_ty_to_jvm(&bound);
    primitive_wrapper(primitive).map(|wrapper| (primitive, wrapper))
}

/// A scalar zero passed to this stub is boxed by the value class itself.
pub(super) fn scalar_stub_value_class(ir: &IrFile, real: Ty, stub: Ty) -> Option<TypeName> {
    let real = ir_ty_to_jvm(&real);
    if !real.is_jvm_scalar() {
        return None;
    }
    let class = stub.obj_internal()?;
    let carrier = super::value_classes::boxed_value_class_carrier(ir, class)?;
    (ir_ty_to_jvm(&carrier) == real).then_some(class)
}

/// Build the value-class box of the scalar zero for an omitted stub operand.
pub(super) fn boxed_scalar_zero(
    ir: &mut IrFile,
    real: Ty,
    stub: Ty,
    box_callee: impl FnOnce(TypeName, Ty) -> Callee,
) -> Option<ExprId> {
    let class = scalar_stub_value_class(ir, real, stub)?;
    let placeholder = ir.add_expr(IrExpr::Const(IrConst::zero_for_value_type(real)));
    let boxed = ir.add_expr(IrExpr::Call {
        callee: Box::new(box_callee(class, real)),
        dispatch_receiver: None,
        args: vec![placeholder],
    });
    ir.set_physical_type(boxed, stub);
    Some(boxed)
}

/// The JVM zero placeholder type emitted at an omitted call argument before stub boxing.
/// A defaulted primitive-bounded type parameter passes `valueOf(0)` (`primitive` before boxing).
pub(super) fn omitted_placeholder_ty(real: Ty, stub: Ty) -> Ty {
    let primitive = ir_ty_to_jvm(&real);
    if primitive_wrapper(primitive) == Some(stub) {
        primitive
    } else {
        stub
    }
}

pub(super) fn primitive_wrapper(primitive: Ty) -> Option<Ty> {
    let internal = match primitive {
        Ty::Boolean => "java/lang/Boolean",
        Ty::Byte => "java/lang/Byte",
        Ty::Short => "java/lang/Short",
        Ty::Char => "java/lang/Character",
        Ty::Int => "java/lang/Integer",
        Ty::Long => "java/lang/Long",
        Ty::Float => "java/lang/Float",
        Ty::Double => "java/lang/Double",
        _ => return None,
    };
    Some(Ty::obj(internal))
}

pub(super) fn primitive_unbox_method(primitive: Ty) -> Option<&'static str> {
    match primitive {
        Ty::Boolean => Some("booleanValue"),
        Ty::Byte => Some("byteValue"),
        Ty::Short => Some("shortValue"),
        Ty::Char => Some("charValue"),
        Ty::Int => Some("intValue"),
        Ty::Long => Some("longValue"),
        Ty::Float => Some("floatValue"),
        Ty::Double => Some("doubleValue"),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::{omitted_placeholder_ty, record_defaulted_primitive_bounds};
    use krusty::ir::{FnParamInfo, IrExpr, IrFile, IrFunction, IrGenericSig};
    use krusty::types::Ty;

    fn add_static_ctor_impl(ir: &mut IrFile, param_ty: Ty) -> u32 {
        let body = ir.add_expr(IrExpr::UnitInstance);
        ir.add_fun(IrFunction {
            name: "constructor-impl".to_string(),
            param_checks: Vec::new(),
            params: vec![param_ty],
            ret: param_ty,
            body: Some(body),
            is_static: true,
            dispatch_receiver: None,
        })
    }

    #[test]
    fn records_defaulted_primitive_bounds_from_value_class_member_signatures() {
        let mut ir = IrFile::default();
        let default_expr = ir.add_expr(IrExpr::Const(krusty::ir::IrConst::Int(1234)));
        let non_default_expr = ir.add_expr(IrExpr::Const(krusty::ir::IrConst::Int(0)));

        let ctor_fid = add_static_ctor_impl(&mut ir, Ty::Int);
        ir.facts_mut(ctor_fid).params = Some(FnParamInfo::source_defaults(
            vec!["x".to_string()],
            vec![Some(default_expr)],
        ));
        let int_ty_param = Ty::ty_param("T", Ty::Int);
        ir.jvm_value_class_member_signatures.insert(
            ctor_fid,
            IrGenericSig {
                type_params: Vec::new(),
                params: vec![int_ty_param],
                ret: Some(Ty::obj("Z")),
                supers: Vec::new(),
            },
        );

        let no_default_fid = add_static_ctor_impl(&mut ir, Ty::Int);
        ir.facts_mut(no_default_fid).params = Some(FnParamInfo::source_defaults(
            vec!["x".to_string()],
            vec![None],
        ));
        ir.jvm_value_class_member_signatures.insert(
            no_default_fid,
            IrGenericSig {
                type_params: Vec::new(),
                params: vec![int_ty_param],
                ret: Some(Ty::obj("Z")),
                supers: Vec::new(),
            },
        );

        let string_fid = add_static_ctor_impl(&mut ir, Ty::obj("java/lang/String"));
        ir.facts_mut(string_fid).params = Some(FnParamInfo::source_defaults(
            vec!["x".to_string()],
            vec![Some(non_default_expr)],
        ));
        ir.jvm_value_class_member_signatures.insert(
            string_fid,
            IrGenericSig {
                type_params: Vec::new(),
                params: vec![Ty::ty_param("T", Ty::obj("kotlin/String"))],
                ret: Some(Ty::obj("S")),
                supers: Vec::new(),
            },
        );

        record_defaulted_primitive_bounds(&mut ir);

        assert_eq!(
            ir.default_stub_boxed_params.get(&ctor_fid),
            Some(&vec![(0, Ty::obj("java/lang/Integer"))])
        );
        assert!(!ir.default_stub_boxed_params.contains_key(&no_default_fid));
        assert!(!ir.default_stub_boxed_params.contains_key(&string_fid));
    }

    #[test]
    fn omitted_placeholder_ty_uses_primitive_when_stub_boxes_it() {
        let integer = Ty::obj("java/lang/Integer");
        assert_eq!(omitted_placeholder_ty(Ty::Int, integer), Ty::Int);
        assert_eq!(
            omitted_placeholder_ty(Ty::ty_param("T", Ty::Int), integer),
            Ty::Int
        );
        assert_eq!(omitted_placeholder_ty(Ty::Int, Ty::obj("Z")), Ty::obj("Z"));
        assert_eq!(
            omitted_placeholder_ty(Ty::obj("java/lang/String"), Ty::obj("java/lang/String")),
            Ty::obj("java/lang/String")
        );
    }
}
