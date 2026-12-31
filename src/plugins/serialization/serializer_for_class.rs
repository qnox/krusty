//! `@Serializer(forClass = X::class)`: a class that serves as the serializer of another class.
//!
//! kotlinc's serialization plugin makes such a class a `KSerializer<X>` whether or not it writes
//! that supertype.

use super::serial_elements::{ElementDeclaration, SerialElements};
use super::serializer_class::{build_descriptor, DescriptorConstruction};
use super::{annotations, runtime_bindings, SerializationRuntime, KSERIALIZER_FQ};
use crate::ir::{AnnoValue, ClassId, IrConst, IrExpr, IrFile};
use crate::kt_string::KtString;
use crate::libraries::PluginExpressionDeclaration;
use crate::plugins::{
    FrontendClassContext, FrontendClassifierHeader, FrontendProperty, PluginContext,
    PluginRejection, PluginSourceView,
};
use crate::types::{type_name, Ty, TypeName};

const SERIALIZER_FQ: &str = "kotlinx/serialization/Serializer";

/// The identity of the `descriptor` the plugin declares on such a class.
pub(super) fn descriptor_property_declaration() -> PluginExpressionDeclaration {
    PluginExpressionDeclaration {
        plugin: "serialization",
        operation: "descriptor",
    }
}

/// The `descriptor` kotlinc adds to such a class unless the class declares it.
pub(super) fn descriptor_declaration(ctx: &FrontendClassContext<'_>) -> Option<FrontendProperty> {
    serializer_supertype(&ctx.header)?;
    if ctx
        .declared_property_names
        .iter()
        .any(|name| name == "descriptor")
    {
        return None;
    }
    Some(FrontendProperty {
        name: "descriptor".to_string(),
        ty: Ty::obj("kotlinx/serialization/descriptors/SerialDescriptor"),
        declaration: descriptor_property_declaration(),
    })
}

/// `KSerializer<X>` for a class `header` annotates `@Serializer(forClass = X::class)`.
pub(super) fn serializer_supertype(header: &FrontendClassifierHeader<'_>) -> Option<Ty> {
    let serializer = type_name(SERIALIZER_FQ);
    let annotation = header
        .annotations
        .iter()
        .position(|&annotation| annotation == serializer)?;
    let (_, served) = header
        .annotation_class_arguments
        .iter()
        .find(|(ordinal, _)| *ordinal as usize == annotation)?;
    Some(Ty::obj_args(KSERIALIZER_FQ, &[Ty::obj_name(*served)]))
}

/// The classes of this file the plugin declared a `descriptor` on, with the property's index.
fn descriptor_properties(ir: &IrFile) -> Vec<(ClassId, u32)> {
    ir.plugin_declarations
        .properties
        .get(&descriptor_property_declaration())
        .cloned()
        .unwrap_or_default()
}

pub(super) fn declares_descriptor(ir: &IrFile, class_id: ClassId) -> bool {
    descriptor_properties(ir)
        .iter()
        .any(|&(declaring, _)| declaring == class_id)
}

/// The class `class_id` serves, as its `@Serializer(forClass = …)` names it.
fn served_class(ir: &IrFile, class_id: ClassId) -> Option<TypeName> {
    let serializer = type_name(SERIALIZER_FQ);
    let application = ir.classes[class_id as usize]
        .applied_annotations
        .applications()
        .find(|application| application.internal == serializer)?;
    application
        .values
        .iter()
        .find_map(|(_, value)| match value {
            AnnoValue::Class(served) => served.obj_internal(),
            _ => None,
        })
}

/// The served class, when this file declares it.
fn served_class_in_file(ir: &IrFile, class_id: ClassId) -> Option<ClassId> {
    let served = served_class(ir, class_id)?;
    ir.class_id_by_name(served)
}

/// Refuse a generated `descriptor` whose served class this file does not declare: its properties
/// are not described to the backend yet.
pub(super) fn reject_unsupported(
    ir: &IrFile,
    source: &PluginSourceView<'_>,
    rejections: &mut Vec<PluginRejection>,
) {
    for (class_id, _) in descriptor_properties(ir) {
        if served_class_in_file(ir, class_id).is_some() {
            continue;
        }
        let line = ir.classes[class_id as usize].decl_line;
        let start = crate::plugins::line_start(source.text, line);
        rejections.push(PluginRejection {
            span: crate::diag::Span::new(start, start),
            message: "krusty's serialization compiler plugin does not generate the descriptor of \
                      a `@Serializer` for a class another file or a library declares yet"
                .to_string(),
            refusal: true,
        });
    }
}

/// The elements kotlinc describes for a served class: its own stored properties that are not
/// private or transient, and that are primary-constructor properties or mutable.
fn served_elements(ir: &IrFile, ctx: &PluginContext, served: ClassId) -> Vec<(KtString, bool)> {
    SerialElements::of(ctx, ir, served)
        .wire(ir, served)
        .iter()
        .filter(|element| {
            matches!(element.declared, ElementDeclaration::Property(class) if class == served)
        })
        .filter(|element| {
            let class = &ir.classes[served as usize];
            class
                .properties
                .iter()
                .find(|property| property.name == element.name)
                .is_some_and(|property| {
                    !property.visibility.is_private()
                        && (property.is_var
                            || class.ctor_args.iter().any(|argument| {
                                argument.field_index.is_some()
                                    && argument.field_index == property.backing_field
                            }))
                })
        })
        .map(|element| (element.serial_name(ctx, ir), element.optional))
        .collect()
}

/// Initialize each declared `descriptor`, after whatever the class itself initializes.
pub(super) fn complete_descriptors(ir: &mut IrFile, ctx: &PluginContext) {
    for (class_id, property) in descriptor_properties(ir) {
        let Some(served) = served_class_in_file(ir, class_id) else {
            continue;
        };
        let field = ir.classes[class_id as usize].properties[property as usize]
            .backing_field
            .expect("a plugin-declared property is stored");
        let runtime = ir
            .plugin_facts
            .get::<SerializationRuntime>()
            .cloned()
            .expect("a file that declares a descriptor bound its runtime at the handoff");
        let elements = served_elements(ir, ctx, served);
        let serial_name = annotations::class_serial_name(ir, served);
        let name = ir.add_expr(IrExpr::Const(IrConst::String(serial_name)));
        // No generated serializer stands behind the descriptor.
        let serializer = ir.add_expr(IrExpr::Const(IrConst::Null));
        let count = ir.add_expr(IrExpr::Const(IrConst::Int(elements.len() as i32)));
        let local = 1;
        let internal = type_name(runtime_bindings::PLUGIN_GENERATED_DESCRIPTOR);
        let mut statements = build_descriptor(
            ir,
            &runtime,
            DescriptorConstruction {
                internal,
                constructor: &runtime.descriptor,
                arguments: vec![name, serializer, count],
                local,
            },
            elements,
        );
        let receiver = ir.add_expr(IrExpr::GetValue(0));
        let value = ir.add_expr(IrExpr::GetValue(local));
        let store = ir.add_expr(IrExpr::SetField {
            receiver,
            class: class_id,
            index: field,
            value,
        });
        ir.property_initializer_stores.insert(store);
        statements.push(store);
        let descriptor = ir.add_expr(IrExpr::Block {
            stmts: statements,
            value: None,
        });
        // kotlinc generates the initializer over the whole class declaration.
        let owner = &ir.classes[class_id as usize];
        let (start_line, end_line) = (owner.decl_start_line, owner.decl_end_line);
        ir.initializer_blocks.insert(descriptor);
        ir.set_source_line(descriptor, start_line);
        ir.set_end_line(descriptor, end_line);
        let existing = ir.classes[class_id as usize].init_body;
        let init = match existing {
            Some(existing) => ir.add_expr(IrExpr::Block {
                stmts: vec![existing, descriptor],
                value: None,
            }),
            None => descriptor,
        };
        ir.classes[class_id as usize].init_body = Some(init);
    }
}
