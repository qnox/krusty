//! The `@SerializableWith` that associates a serializable class with its serializer on the targets
//! that look a serializer up through the class's associated objects, as kotlinc attaches it.

use super::{
    annotations::custom_serializer_of, cached_serializer, generated_classifier,
    serializer_accessor_owner, SerializationPlugin,
};
use crate::ir::{ClassId, IrFile};
use crate::plugins::PluginContext;
use crate::types::{type_name, Ty};

/// The annotation that associates a class with its serializer on the targets that look it up so.
pub(super) const SERIALIZABLE_WITH_FQ: &str = "kotlinx/serialization/SerializableWith";

impl SerializationPlugin {
    /// This plugin for a compilation of `target`: Native, JS and Wasm find a class's serializer
    /// through the `@SerializableWith` the plugin attaches to it, as kotlinc does there.
    pub fn for_target(
        mut self,
        target: Option<crate::compilation_target::CompilationTarget>,
    ) -> Self {
        self.associates_serializers = target
            .is_some_and(|target| target != crate::compilation_target::CompilationTarget::Jvm);
        self
    }

    /// Attach the `@SerializableWith` that associates `class_id` with its serializer, on a target
    /// that looks the serializer up that way: the `with =` class a declaration names, the
    /// `$serializer` of a plain class, or the companion (the object itself, for an object) that
    /// answers `serializer()` for every other kind.
    pub(super) fn associate_serializer(
        &self,
        ir: &mut IrFile,
        ctx: &PluginContext,
        class_id: ClassId,
    ) {
        if !self.associates_serializers {
            return;
        }
        let class = &ir.classes[class_id as usize];
        let serializer = match custom_serializer_of(ctx, ir, class_id) {
            Some(custom) => custom,
            None if class.is_enum
                || class.is_object
                || cached_serializer::is_polymorphic_base(class)
                || class.is_sealed
                || !class.type_params.is_empty() =>
            {
                serializer_accessor_owner(ir, class_id)
            }
            None => generated_classifier::serializer_name(class.fq_name_id()),
        };
        ir.classes[class_id as usize]
            .applied_annotations
            .push(crate::ir::RetainedAnnotation {
                retention: crate::ir::AnnoRetention::Runtime,
                annotation: crate::ir::AppliedAnnotation {
                    source_line: 0,
                    internal: type_name(SERIALIZABLE_WITH_FQ),
                    values: vec![(
                        "serializer".to_owned(),
                        crate::ir::AnnoValue::Class(Ty::obj_name(serializer)),
                    )],
                    written_order: None,
                },
                facts: Default::default(),
            });
    }
}
