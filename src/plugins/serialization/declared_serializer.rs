//! The serializer instance a declaration names for itself with `@Serializable(with = X::class)`.

use crate::ir::{ExprId, IrExpr, IrFile, Spelled};
use crate::plugins::PluginContext;
use crate::types::{Ty, TypeName};

use super::type_parameter_serializers::TypeParameterSerializers;

/// An instance of the explicit serializer `X` a property (or its declared type) names, as the
/// element serializer plan selects and emits it.
pub(super) fn build_field_serializer_instance(
    ir: &mut IrFile,
    ctx: &PluginContext,
    classifier: TypeName,
    served: Ty,
    scope: TypeParameterSerializers<'_>,
    annotated: &Spelled,
) -> ExprId {
    super::element_serializer::declared_element_serializer(
        ir, ctx, classifier, served, scope, annotated,
    )
}

pub(super) fn emit_selected_construction(
    ir: &mut IrFile,
    construction: crate::ir::IrCustomSerializerConstruction,
    arguments: Vec<ExprId>,
) -> ExprId {
    let declared_here = ir.class_id_by_name(construction.serializer).is_some();
    let (target, external_target) = match construction.target {
        crate::ir::IrCustomSerializerConstructorTarget::Module(target, declaration) => {
            (Some((target, declaration)), None)
        }
        crate::ir::IrCustomSerializerConstructorTarget::External(target) => {
            (None, Some(target.declaration))
        }
    };
    let new = ir.add_expr(IrExpr::New {
        internal: construction.serializer,
        args: arguments,
        ctor_params: (!declared_here).then(|| construction.parameters.to_vec()),
        declared_params: Some(construction.parameters),
        ctor_desc: None,
        external_target,
        defaults: Box::new([]),
        default_prefix_count: 0,
    });
    if let Some((target, declaration)) = target {
        ir.construction_targets.insert(new, target);
        if !declared_here {
            ir.module_constructions.selected.insert(new, declaration);
        }
    }
    new
}
