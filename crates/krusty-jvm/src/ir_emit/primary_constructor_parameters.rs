//! The primary constructor's physical parameters as every consumer of the `<init>` sees them: the
//! backing field each one stores into, and the nullability and user annotations its source
//! parameter carries. A plain parameter (`class C(p: String)`) is an argument only, so it has no
//! field but is annotated like a property-backed one.

use super::*;
use crate::declared_type_nullability::declared_reference_nullability;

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
    let mut parameters = source_parameters(c);
    if !annotates_parameter_nullability(ir, c) {
        for parameter in &mut parameters {
            parameter.nullability = 0;
        }
    }
    parameters
}

fn source_parameters(c: &IrClass) -> Vec<SourceCtorParameter<'_>> {
    let prefix = c.constructor_prefix_count as usize;
    if c.ctor_args.is_empty() {
        return c.fields[..c.ctor_param_count as usize]
            .iter()
            .skip(prefix)
            .map(|field| SourceCtorParameter {
                nullability: field_nullability_kind(field.ty),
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
                    let field = &c.fields[field];
                    field_nullability_kind(field.ty)
                }
                None => plain_parameter_nullability(argument),
            },
            annotations: c.ctor_param_annotations.get(index),
        })
        .collect()
}

/// A plain parameter is classified by its declared type, like a property-backed one: the
/// occurrence (`T`, `T?`, `T & Any`) answers, not the class's declared bound for `T`.
fn plain_parameter_nullability(argument: &krusty::ir::IrCtorArg) -> u8 {
    let descriptor = krusty::jvm::names::type_descriptor(argument.ty);
    if !(descriptor.starts_with('L') || descriptor.starts_with('[')) {
        return 0;
    }
    declared_reference_nullability(argument.declared_ty.unwrap_or(argument.ty))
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
