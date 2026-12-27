//! Physical JVM types and descriptors for common-IR declarations.
//!
//! Declaration descriptors themselves live in `jvm::method_descriptors`, which planning and
//! emission both call. This module keeps the function- and field-shaped adapters that need the
//! file's capture map.

use super::*;

pub(crate) use krusty::jvm::method_descriptors::jvm_tys;
pub(crate) use krusty::jvm::method_descriptors::{ir_method_desc, jvm_declared_ty, jvm_value_ty};

/// An instance expression's JVM operand type: its recorded physical type when lowering
/// specialized one, else its nominal classifier.
pub(super) fn instance_jvm_ty(ir: &IrFile, expr: ExprId, nominal: krusty::types::TypeName) -> Ty {
    ir.physical_type(expr)
        .map_or(Ty::obj_name(nominal), |physical| jvm_value_ty(&physical))
}

pub(crate) fn jvm_function_params(ir: &IrFile, function: krusty::ir::FunId) -> Vec<Ty> {
    let mut parameters = jvm_tys(&ir.functions[function as usize].params);
    for (parameter, physical) in parameters.iter_mut().enumerate() {
        let ordinal = u32::try_from(parameter).expect("too many JVM function parameters");
        if ir
            .shared_capture_parameters
            .contains_key(&(function, ordinal))
        {
            *physical = Ty::obj(ref_class(physical).0);
        }
    }
    parameters
}

/// The types a common-IR function's generic `Signature` spells: its declared parameters, with each
/// shared mutable capture typed as its cell. kotlinc types an object cell `Ref.ObjectRef<T>`, so a
/// lifted function that takes one signs `(Lkotlin/jvm/internal/Ref$ObjectRef<Ljava/lang/String;>;)V`.
pub(super) fn signature_function_params(ir: &IrFile, function: krusty::ir::FunId) -> Vec<Ty> {
    shared_capture_cells(ir, function, &ir.functions[function as usize].params).into_owned()
}

/// `parameters` with each shared mutable capture of `function` typed as its cell, as the JVM
/// descriptor declares it.
pub(super) fn shared_capture_cells<'a>(
    ir: &IrFile,
    function: krusty::ir::FunId,
    parameters: &'a [Ty],
) -> std::borrow::Cow<'a, [Ty]> {
    let cell = |ordinal: usize| {
        let ordinal = u32::try_from(ordinal).expect("too many JVM function parameters");
        ir.shared_capture_parameters.get(&(function, ordinal))
    };
    if !(0..parameters.len()).any(|ordinal| cell(ordinal).is_some()) {
        return std::borrow::Cow::Borrowed(parameters);
    }
    std::borrow::Cow::Owned(
        parameters
            .iter()
            .enumerate()
            .map(|(ordinal, ty)| cell(ordinal).map_or(*ty, crate::shared_captures::holder_ty))
            .collect(),
    )
}

/// The JVM descriptor a common-IR function is declared with: its result is the wrapper where
/// `override_results` boxes it.
pub(crate) fn function_descriptor(
    ir: &IrFile,
    override_results: &crate::override_results::OverrideResults,
    function: krusty::ir::FunId,
) -> String {
    method_descriptor(
        &jvm_function_params(ir, function),
        jvm_declared_ty(&override_results.physical_result(ir, function)),
    )
}

/// Whether `ty` is the JVM erasure of an unbounded type parameter (`Object`), or an array of one at
/// any depth. Nullability is no part of the erasure: `Array<T?>` erases to `Object[]` too.
pub(super) fn jvm_is_erased_top(ty: Ty) -> bool {
    let ty = ty.non_null();
    match ty.obj_internal() {
        Some(name) if krusty::jvm::jvm_class_map::is_jvm_erased_top(name) => true,
        _ => ty.array_elem().is_some_and(jvm_is_erased_top),
    }
}

pub(super) fn ir_type_desc(ty: &Ty) -> String {
    type_descriptor(jvm_declared_ty(ty))
}

/// The `java.lang.Void` a source `Nothing`, `Nothing?` or inferred `null` declaration is named
/// in the local-variable table, or `None` for any other declared type.
pub(super) fn void_declaration_ty(declared: &Ty) -> Option<Ty> {
    let ty = jvm_value_ty(declared);
    (ty.obj_internal() == Some(krusty::types::wk::java_void())).then_some(ty)
}

pub(super) fn local_variable_desc(ty: Ty) -> String {
    // A local is a value slot. `void` is only a method result, so a type that erases to `Unit`
    // — the type itself, or a parameter bounded by it — is the `kotlin.Unit` singleton here.
    let descriptor = type_descriptor(ty);
    if descriptor == "V" {
        type_descriptor(Ty::obj("kotlin/Unit"))
    } else {
        descriptor
    }
}

pub(super) fn field_jvm_tys(fields: &[IrField]) -> Vec<Ty> {
    fields.iter().map(|field| jvm_value_ty(&field.ty)).collect()
}

/// The primary constructor's physical parameter types, a local class's captures in kotlinc's order.
pub(crate) fn class_ctor_jvm_tys(ir: &IrFile, class: &IrClass) -> Vec<Ty> {
    super::capture_order::physical(ir, class, ctor_jvm_tys_by_identity(class))
}

/// A secondary constructor's capture prefix types, in the class's physical capture order.
pub(crate) fn secondary_prefix_jvm_tys(
    ir: &IrFile,
    class: &IrClass,
    constructor: &krusty::ir::IrSecondaryCtor,
) -> Vec<Ty> {
    super::capture_order::physical(ir, class, jvm_tys(&constructor.prefix_params))
}

/// The primary constructor's parameter types with its captures in field (identity) order.
pub(crate) fn ctor_jvm_tys_by_identity(class: &IrClass) -> Vec<Ty> {
    // A constructor parameter is a value slot. `Unit` is the `kotlin.Unit` singleton there;
    // `V` is only a method result and is not a legal parameter descriptor.
    if class.ctor_args.is_empty() {
        jvm_tys(
            &class.fields[..class.ctor_param_count as usize]
                .iter()
                .map(|field| field.ty)
                .collect::<Vec<_>>(),
        )
    } else {
        jvm_tys(
            &class
                .ctor_args
                .iter()
                .map(|argument| argument.ty)
                .collect::<Vec<_>>(),
        )
    }
}
