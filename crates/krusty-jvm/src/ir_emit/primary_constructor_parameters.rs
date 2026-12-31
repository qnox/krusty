//! The primary constructor's physical parameters as every consumer of the `<init>` sees them: the
//! backing field each one stores into, and the nullability and user annotations its source
//! parameter carries. A plain parameter (`class C(p: String)`) is an argument only, so it has no
//! field but is annotated like a property-backed one.

use super::*;
use crate::declared_type_nullability::declared_nullability_kind;

/// The backing field each physical constructor parameter stores into, `None` for a plain parameter.
/// A synthesized class (no `ctor_args`) stores every parameter into its leading fields.
pub(super) fn primary_ctor_parameter_fields(
    c: &IrClass,
    parameter_count: usize,
) -> Vec<Option<usize>> {
    if c.ctor_args.is_empty() {
        (0..parameter_count).map(Some).collect()
    } else if c
        .ctor_args
        .iter()
        .any(|argument| argument.field_index.is_some())
    {
        c.ctor_args
            .iter()
            .map(|argument| argument.field_index.map(|field| field as usize))
            .collect()
    } else {
        let mut field = 0usize;
        c.ctor_args
            .iter()
            .map(|argument| {
                argument.is_field.then(|| {
                    let current = field;
                    field += 1;
                    current
                })
            })
            .collect()
    }
}

/// One SOURCE parameter of the primary constructor: the compiler's prefix (enclosing instance,
/// lexical captures) is left out, as kotlinc sizes the parameter-annotation tables by the source
/// parameters.
pub(super) struct SourceCtorParameter<'a> {
    /// 0 = primitive, platform or nullable-bounded type parameter (no annotation), 1 = non-null
    /// reference (`@NotNull`), 2 = nullable reference (`@Nullable`).
    pub(super) nullability: u8,
    pub(super) annotations: Option<&'a krusty::ir::DeclarationAnnotations>,
}

/// Whether the primary constructor's parameters carry `@NotNull`/`@Nullable`. kotlinc annotates no
/// private `<init>`: a declared `private constructor`, a sealed class, an enum, a value class, and
/// a primary hidden behind a marker accessor are all invisible from outside. The annotation
/// descriptors must not be interned with that constructor either, or they shift the pool ahead of
/// the constructor's own `()V`.
fn annotates_parameter_nullability(ir: &IrFile, c: &IrClass) -> bool {
    !super::method_access::primary_constructor_is_private(
        ir,
        c,
        crate::coroutine_classes::is_continuation_class(c),
        ir.has_value_param_ctor(&c.fq_name()),
    )
}

pub(super) fn primary_ctor_source_parameters<'a>(
    ir: &IrFile,
    c: &'a IrClass,
) -> Vec<SourceCtorParameter<'a>> {
    let mut parameters = source_parameters(ir, c);
    if !annotates_parameter_nullability(ir, c) {
        for parameter in &mut parameters {
            parameter.nullability = 0;
        }
    }
    parameters
}

fn source_parameters<'a>(ir: &IrFile, c: &'a IrClass) -> Vec<SourceCtorParameter<'a>> {
    let prefix = c.constructor_prefix_count as usize;
    if c.ctor_args.is_empty() {
        return c.fields[..c.ctor_param_count as usize]
            .iter()
            .enumerate()
            .skip(prefix)
            .map(|(index, field)| SourceCtorParameter {
                nullability: declared_nullability_kind(
                    ir,
                    super::field_nullability::declared_field_type(c, index),
                    field.ty,
                ),
                annotations: None,
            })
            .collect();
    }
    let fields = primary_ctor_parameter_fields(c, c.ctor_args.len());
    c.ctor_args
        .iter()
        .zip(fields)
        .enumerate()
        .skip(prefix)
        .map(|(index, (argument, field))| SourceCtorParameter {
            nullability: match field {
                Some(field) => {
                    let stored = c.fields[field].ty;
                    let declared = argument
                        .declared_ty
                        .unwrap_or_else(|| super::field_nullability::declared_field_type(c, field));
                    declared_nullability_kind(ir, declared, stored)
                }
                None => declared_nullability_kind(
                    ir,
                    argument.declared_ty.unwrap_or(argument.ty),
                    argument.ty,
                ),
            },
            annotations: c.ctor_param_annotations.get(index),
        })
        .collect()
}

/// The user annotations of the primary constructor's `RuntimeVisibleParameterAnnotations` slots.
/// An inner class's synthetic `this$0` is excluded (`visitAnnotableParameterCount`), whereas a
/// local class's captured-variable prefix parameters occupy leading slots before the source
/// parameters.
pub(super) fn annotation_slots(
    c: &IrClass,
    source_parameters: &[SourceCtorParameter<'_>],
) -> Vec<krusty::ir::DeclarationAnnotations> {
    let leading_captures =
        (c.constructor_prefix_count as usize).saturating_sub(usize::from(c.is_inner_class));
    std::iter::repeat_with(|| krusty::ir::DeclarationAnnotations::new(Vec::new()))
        .take(leading_captures)
        .chain(source_parameters.iter().map(|parameter| {
            parameter
                .annotations
                .cloned()
                .unwrap_or_else(|| krusty::ir::DeclarationAnnotations::new(Vec::new()))
        }))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::primary_ctor_source_parameters;
    use krusty::ir::{
        IrAccessorLines, IrClass, IrCtorArg, IrCtorParameterProvenance, IrField, IrFile,
        IrProperty, IrPropertyOrigin,
    };
    use krusty::types::{type_name, ContextParameterKind, Ty, Visibility};

    fn property(name: &str, ty: Ty, backing_field: u32) -> IrProperty {
        IrProperty {
            name: name.to_string(),
            origin: IrPropertyOrigin::Declaration,
            declaration_span: None,
            diagnostic_span: None,
            getter_diagnostic_span: None,
            setter_diagnostic_span: None,
            context_params: Vec::new(),
            source_order: backing_field,
            decl_line: 1,
            accessor_lines: IrAccessorLines::default(),
            ty,
            type_params: Vec::new(),
            visibility: Visibility::Public,
            return_value_status: Default::default(),
            annotations: Box::new([]),
            initializer: None,
            storage_ty: None,
            backing_field: Some(backing_field),
            is_var: false,
            is_open: false,
            dispatched: false,
            modifiers: Default::default(),
            delegate_field: None,
            has_constant_initializer: false,
            is_private: false,
            setter_visibility: Visibility::Public,
            getter: None,
            setter: None,
            needs_access_bridge: false,
            accessor_annotations: Default::default(),
        }
    }

    fn ctor_arg(
        name: &str,
        ty: Ty,
        declared_ty: Option<Ty>,
        field_index: Option<u32>,
    ) -> IrCtorArg {
        IrCtorArg {
            name: Some(name.to_string()),
            context_kind: ContextParameterKind::None,
            ty,
            declared_ty,
            is_field: field_index.is_some(),
            field_index,
            has_default: false,
            is_vararg: false,
            type_param: None,
            check: None,
            anonymous_super_forward: None,
            capture: None,
            provenance: IrCtorParameterProvenance::Value,
            capture_identity: None,
        }
    }

    #[test]
    fn erased_nullable_carrier_property_params_keep_declared_nullability() {
        let ir = IrFile::default();
        let result_ty = Ty::obj_name(type_name("kotlin/Result"));
        let erased_carrier = Ty::nullable(Ty::obj("kotlin/Any"));
        let tparam_t = Ty::ty_param("T", Ty::nullable(Ty::obj("kotlin/Any")));

        let mut class = IrClass::synthetic(type_name("Holder"));
        class
            .fields
            .push(IrField::new("viaDeclared".into(), erased_carrier));
        class
            .fields
            .push(IrField::new("viaProperty".into(), erased_carrier));
        class
            .fields
            .push(IrField::new("nullableProp".into(), erased_carrier));
        class.fields.push(IrField::new("prim".into(), Ty::Int));
        class
            .fields
            .push(IrField::new("tparam".into(), erased_carrier));

        class.properties.push(property("viaDeclared", result_ty, 0));
        class.properties.push(property("viaProperty", result_ty, 1));
        class
            .properties
            .push(property("nullableProp", Ty::nullable(result_ty), 2));
        class.properties.push(property("prim", result_ty, 3));
        class.properties.push(property("tparam", tparam_t, 4));

        class.ctor_args.push(ctor_arg(
            "viaDeclared",
            erased_carrier,
            Some(result_ty),
            Some(0),
        ));
        class
            .ctor_args
            .push(ctor_arg("viaProperty", erased_carrier, None, Some(1)));
        class.ctor_args.push(ctor_arg(
            "nullableProp",
            erased_carrier,
            Some(Ty::nullable(result_ty)),
            Some(2),
        ));
        class
            .ctor_args
            .push(ctor_arg("prim", Ty::Int, Some(result_ty), Some(3)));
        class
            .ctor_args
            .push(ctor_arg("tparam", erased_carrier, Some(tparam_t), Some(4)));
        class
            .ctor_args
            .push(ctor_arg("plain", erased_carrier, Some(result_ty), None));
        class.ctor_param_count = class.ctor_args.len() as u32;

        let nullabilities: Vec<u8> = primary_ctor_source_parameters(&ir, &class)
            .into_iter()
            .map(|parameter| parameter.nullability)
            .collect();
        assert_eq!(nullabilities, vec![1, 1, 2, 0, 0, 1]);
    }
}
