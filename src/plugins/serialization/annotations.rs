//! Source-annotation queries and annotations synthesized on serialization-plugin declarations.

use crate::ir::local_class_names::{local_class_owner_prefix, push_declaration_tail};
use crate::ir::{
    AnnoValue, AppliedAnnotation, ClassId, DeclarationAnnotations, IrConst, IrFile,
    RetainedAnnotation,
};
use crate::ir::{ExprId, IrExpr};
use crate::kt_string::KtString;
use crate::plugins::PluginContext;
use crate::types::Ty;
use crate::types::{type_name, AnnotationRetention, TypeName};

use super::runtime_bindings::SerializationRuntime;
use super::serial_elements::{ElementDeclaration, WireElement};
use super::SERIALIZABLE_FQ;
use crate::plugins::runtime_declarations::BoundRuntimeFunction;

pub(super) const SERIAL_NAME_FQ: &str = "kotlinx/serialization/SerialName";
pub(super) const CONTEXTUAL_FQ: &str = "kotlinx/serialization/Contextual";
const USE_CONTEXTUAL_SERIALIZATION_FQ: &str = "kotlinx/serialization/UseContextualSerialization";

/// `write$Self` is a Kotlin static helper, not merely a static JVM realization.
pub(super) fn write_self_annotations() -> DeclarationAnnotations {
    DeclarationAnnotations::new(vec![RetainedAnnotation {
        retention: AnnotationRetention::Runtime,
        annotation: AppliedAnnotation {
            source_line: 0,
            written_order: None,
            internal: type_name("kotlin/jvm/JvmStatic"),
            values: Vec::new(),
        },
        facts: Default::default(),
    }])
}

/// `@JvmField` on a private plugin cache (`$childSerializers`, a generic class's
/// `$cachedDescriptor`): kotlinc marks the field as the storage itself, not a property behind
/// accessors. It is written ahead of the field's nullability annotation.
pub(super) fn jvm_field_annotations() -> DeclarationAnnotations {
    DeclarationAnnotations::new(vec![RetainedAnnotation {
        retention: AnnotationRetention::Binary,
        annotation: AppliedAnnotation {
            source_line: 0,
            written_order: None,
            internal: type_name("kotlin/jvm/JvmField"),
            values: Vec::new(),
        },
        facts: Default::default(),
    }])
}

pub(super) fn custom_serializer_of(
    ctx: &PluginContext,
    ir: &IrFile,
    class_id: ClassId,
) -> Option<crate::types::TypeName> {
    ctx.class_annotation_class_literal(ir, class_id, type_name(SERIALIZABLE_FQ))
}

/// The serializer a property-level `@Serializable(with = S::class) val v: T` names. This is the
/// PROPERTY's annotation, which kotlinc also preserves on the `get<V>$annotations()` marker.
pub(super) fn field_serializer_of(
    ctx: &PluginContext,
    ir: &IrFile,
    class_id: ClassId,
    property: &str,
) -> Option<crate::types::TypeName> {
    ctx.property_annotation_class_literal(ir, class_id, property, type_name(SERIALIZABLE_FQ))
}

/// The serializer a property's elements are written and read with when the declaration names one:
/// the property-level annotation, or the same annotation on the declared type itself
/// (`val v: @Serializable(with = S::class) T`), which kotlinc honours identically but does not
/// preserve on a property marker.
pub(super) fn declared_serializer_of(
    ctx: &PluginContext,
    ir: &IrFile,
    class_id: ClassId,
    property: &str,
) -> Option<crate::types::TypeName> {
    field_serializer_of(ctx, ir, class_id, property).or_else(|| {
        super::type_argument_serializers::named_serializer(
            &super::type_argument_serializers::declared_type_spelling(ctx, ir, class_id, property),
        )
    })
}

pub(super) fn serial_name_of(
    ctx: &PluginContext,
    ir: &IrFile,
    class_id: ClassId,
    property: &str,
) -> Option<KtString> {
    ctx.property_annotation_const_string(ir, class_id, property, type_name(SERIAL_NAME_FQ))
}

/// The class name used in the serial form: a declared `@SerialName("…")`, or the stable qualified
/// source name recorded by common lowering. The plugin must not reinterpret `$` in a JVM/internal
/// name because it is also a legal source identifier.
pub(super) fn class_serial_name(ir: &IrFile, class_id: ClassId) -> KtString {
    class_serial_name_override(ir, class_id).unwrap_or_else(|| {
        class_qualified_serial_name(ir, class_id)
            .expect("a serializable source classifier has a qualified declaration name")
    })
}

fn class_qualified_serial_name(ir: &IrFile, class_id: ClassId) -> Option<KtString> {
    let Some(provenance) = ir.local_class_name_provenance.get(&class_id) else {
        return ir.class_source_qualified_name(class_id);
    };
    let mut path = local_class_owner_prefix(provenance, |owner| {
        class_qualified_serial_name(ir, owner)?
            .as_str()
            .map(str::to_owned)
    })?;
    let started_empty = path.is_empty();
    push_declaration_tail(&mut path, provenance, &provenance.parents);
    if started_empty && path.starts_with('.') {
        path.remove(0);
    }
    Some(KtString::from(path))
}

/// Whether the class states its own `@SerialName`.
pub(super) fn class_declares_serial_name(ir: &IrFile, class_id: ClassId) -> bool {
    class_serial_name_override(ir, class_id).is_some()
}

/// A class-level `@SerialName("…")`. An application whose value is not its `String` constant is a
/// frontend defect, not a reason to fall back to the qualified name.
fn class_serial_name_override(ir: &IrFile, class_id: ClassId) -> Option<KtString> {
    let serial_name = type_name(SERIAL_NAME_FQ);
    let application = ir.classes[class_id as usize]
        .applied_annotations
        .applications()
        .find(|application| application.internal == serial_name)?;
    match application.values.first() {
        Some((_, crate::ir::AnnoValue::Const(crate::ir::IrConst::String(value)))) => {
            Some(value.clone())
        }
        other => panic!("a class-level `@SerialName` carries its String value, not {other:?}"),
    }
}

/// Whether a property is serialized with a `ContextualSerializer`: it is marked `@Contextual`, or
/// its type is named by the file's `@UseContextualSerialization`. A serializer the declaration names
/// itself (`@Serializable(with = S::class)` on the property or its type) takes precedence over both,
/// as kotlinc consults a property's own serializer before the contextual rules.
pub(super) fn property_is_contextual(
    ctx: &PluginContext,
    ir: &IrFile,
    class_id: ClassId,
    property: &str,
) -> bool {
    if declared_serializer_of(ctx, ir, class_id, property).is_some() {
        return false;
    }
    if ctx.property_has_annotation(ir, class_id, property, type_name(CONTEXTUAL_FQ)) {
        return true;
    }
    // `val at: @Contextual T` marks the type, not the property.
    if super::type_argument_serializers::is_contextual_spelling(
        ctx.property_declared_type(ir, class_id, property),
    ) {
        return true;
    }
    ctx.property_canonical_type(ir, class_id, property)
        .is_some_and(|canonical| {
            ctx.file_annotation_mentions_canonical_type(
                ir,
                type_name(USE_CONTEXTUAL_SERIALIZATION_FQ),
                canonical,
            )
        })
}

/// Whether a TYPE is named by the file's `@UseContextualSerialization`. This is the ELEMENT form of
/// the property rule above: `List<FlexibleMap>` serializes its ELEMENTS contextually, so the
/// collection's element serializer is a `ContextualSerializer` even though no property of that type
/// exists.
pub(super) fn type_is_contextual(
    ctx: &PluginContext,
    ir: &IrFile,
    internal: crate::types::TypeName,
) -> bool {
    ctx.file_annotation_mentions_canonical_type(
        ir,
        type_name(USE_CONTEXTUAL_SERIALIZATION_FQ),
        internal,
    )
}

/// kotlinc hides the generated `$serializer` implementation from source resolution while keeping
/// it callable by compiler-generated code.
pub(super) fn generated_serializer_annotations() -> DeclarationAnnotations {
    DeclarationAnnotations::new(vec![RetainedAnnotation {
        retention: AnnotationRetention::Runtime,
        annotation: AppliedAnnotation {
            source_line: 0,
            written_order: None,
            internal: type_name("kotlin/Deprecated"),
            values: vec![
                (
                    "message".to_string(),
                    AnnoValue::Const(IrConst::String(KtString::from(
                        "This synthesized declaration should not be used directly",
                    ))),
                ),
                (
                    "level".to_string(),
                    AnnoValue::enum_entry(
                        type_name("kotlin/DeprecationLevel"),
                        "HIDDEN".to_string(),
                    ),
                ),
            ],
        },
        facts: crate::types::AnnotationSemanticFacts {
            deprecated_hidden: true,
            deprecated_error: false,
            optional_expectation: false,
        },
    }])
}

/// The serial-info applications on the property behind `element`, in source order. An element
/// inherited from a superclass compiled apart from this file publishes none.
pub(super) fn element_serial_info(
    ctx: &PluginContext,
    ir: &IrFile,
    element: &WireElement,
) -> Vec<AppliedAnnotation> {
    let ElementDeclaration::Property(class) = element.declared else {
        return Vec::new();
    };
    ctx.property_applications(ir, class, &element.name)
        .filter(|application| ctx.is_serial_info_annotation(application.internal))
        .cloned()
        .collect()
}

/// The serial-info applications on the class itself, in source order.
pub(super) fn class_serial_info(
    ctx: &PluginContext,
    ir: &IrFile,
    class_id: ClassId,
) -> Vec<AppliedAnnotation> {
    ir.classes[class_id as usize]
        .applied_annotations
        .applications_of_every_retention()
        .filter(|application| ctx.is_serial_info_annotation(application.internal))
        .cloned()
        .collect()
}

/// The descriptor being populated: its class, the local holding it, and the class whose code
/// populates it.
pub(super) struct Descriptor {
    pub(super) class: TypeName,
    pub(super) local: u32,
    pub(super) scope: TypeName,
    /// The line the descriptor's initialization is attributed to.
    pub(super) line: u32,
}

/// The instance `application` states, constructed in the code of `scope`. One this compilation
/// cannot construct is left as a plugin residual: dropping it would change the descriptor.
fn instance_or_residual(
    ir: &mut IrFile,
    ctx: &PluginContext,
    application: &AppliedAnnotation,
    scope: TypeName,
) -> ExprId {
    super::serial_annotations::instance(ir, ctx, application, scope).unwrap_or_else(|| {
        ir.add_expr(IrExpr::PluginPlaceholder {
            plugin: "serialization",
            kind: "serial-info-annotation",
            exprs: Vec::new(),
            data: vec![application.internal],
            types: Vec::new(),
        })
    })
}

/// `arrayOf<Annotation>(…)` of the instances `applications` state, as a serializer's constructor
/// takes them.
pub(super) fn recorded_array(
    ir: &mut IrFile,
    ctx: &PluginContext,
    applications: &[AppliedAnnotation],
    scope: TypeName,
) -> ExprId {
    let elements = applications
        .iter()
        .map(|application| instance_or_residual(ir, ctx, application, scope))
        .collect::<Vec<_>>();
    ir.add_expr(IrExpr::Vararg {
        array_type: Ty::obj_args("kotlin/Array", &[super::class_ty("kotlin/Annotation")]),
        spreads: vec![false; elements.len()],
        elements,
        spreads_read_when_filled: Default::default(),
    })
}

/// [`recorded_array`] of the annotations on `class_id` itself, for a serializer its owner's
/// initializer constructs: kotlinc builds the array on the owner's line.
pub(super) fn class_recorded_array(
    ir: &mut IrFile,
    ctx: &PluginContext,
    class_id: ClassId,
    scope: TypeName,
) -> ExprId {
    let applications = class_serial_info(ctx, ir, class_id);
    let array = recorded_array(ir, ctx, &applications, scope);
    attribute_to_owner(ir, array, class_id);
    array
}

/// Attribute `array` to the line `class_id`'s declaration starts on. An empty array builds no
/// annotation, so it has no line of its own.
pub(super) fn attribute_to_owner(ir: &mut IrFile, array: ExprId, class_id: ClassId) {
    if matches!(ir.expr(array), IrExpr::Vararg { elements, .. } if elements.is_empty()) {
        return;
    }
    let line = ir.classes[class_id as usize].decl_start_line;
    if line != 0 {
        ir.set_source_line(array, line);
    }
}

/// Whether evaluating `expression` constructs an annotation instance.
pub(super) fn constructs_annotations(ir: &IrFile, expression: ExprId) -> bool {
    let mut pending = vec![expression];
    while let Some(expression) = pending.pop() {
        if ir.annotation_constructions.contains_key(&expression) {
            return true;
        }
        crate::ir::for_each_child(&ir.exprs, expression, &mut |child| pending.push(child));
    }
    false
}

/// Evaluate every annotation `construction` builds in `scope`: a serializer is built by the code
/// that uses it, not by the classifier whose annotations it records.
pub(super) fn construct_in(ir: &mut IrFile, construction: ExprId, scope: TypeName) {
    let mut pending = vec![construction];
    while let Some(expression) = pending.pop() {
        if let Some(site) = ir.annotation_constructions.get_mut(&expression) {
            site.scopes = vec![Some(scope)];
        }
        crate::ir::for_each_child(&ir.exprs, expression, &mut |child| pending.push(child));
    }
}

/// [`attribute_to_owner`] every array `construction` takes as an argument.
pub(super) fn attribute_arrays_to_owner(ir: &mut IrFile, construction: ExprId, class_id: ClassId) {
    let mut arrays = Vec::new();
    crate::ir::for_each_child(&ir.exprs, construction, &mut |child| {
        if matches!(ir.expr(child), IrExpr::Vararg { .. }) {
            arrays.push(child);
        }
    });
    for array in arrays {
        attribute_to_owner(ir, array, class_id);
    }
}

/// Push the instance `application` states onto `descriptor`.
pub(super) fn push(
    ir: &mut IrFile,
    ctx: &PluginContext,
    application: &AppliedAnnotation,
    push: &BoundRuntimeFunction,
    descriptor: Descriptor,
) -> ExprId {
    let annotation = instance_or_residual(ir, ctx, application, descriptor.scope);
    let receiver = ir.add_expr(IrExpr::GetValue(descriptor.local));
    let call = SerializationRuntime::push_call(ir, push, descriptor.class, receiver, annotation);
    ir.set_source_line(call, descriptor.line);
    call
}

#[cfg(test)]
mod tests {
    use super::{class_serial_name, write_self_annotations};
    use crate::enclosing_declarations::EnclosingDeclaration;
    use crate::ir::{
        IrClass, IrFile, IrLocalClassNameProvenance, IrLocalClassNameRoot, IrLocalClassOwner,
        IrModuleSource,
    };
    use crate::types::type_name;

    #[test]
    fn write_self_has_exact_jvm_static_annotation() {
        let annotations = write_self_annotations();
        let applications = annotations.applications().collect::<Vec<_>>();
        assert_eq!(applications.len(), 1);
        assert_eq!(applications[0].internal, type_name("kotlin/jvm/JvmStatic"));
        assert!(applications[0].values.is_empty());
    }

    #[test]
    fn local_serial_names_match_kotlinc_qualified_paths() {
        let mut ir = IrFile::default();
        let root_src = IrLocalClassNameRoot::Source(IrModuleSource {
            source: crate::fir::SourceFileId::from_raw(0),
            package: type_name(""),
        });
        let pkg_src = IrLocalClassNameRoot::Source(IrModuleSource {
            source: crate::fir::SourceFileId::from_raw(1),
            package: type_name("demo/pkg"),
        });

        let local_id = ir.add_class(IrClass::synthetic(type_name("__krusty_local_1")));
        ir.local_class_name_provenance.insert(
            local_id,
            IrLocalClassNameProvenance {
                source: root_src,
                lexical_owner: None,
                segments: vec!["Local".into()].into_boxed_slice(),
                ordinal: None,
                parents: vec![EnclosingDeclaration::Function("foo".into())].into_boxed_slice(),
            },
        );

        let top_local = ir.add_class(IrClass::synthetic(type_name("demo/pkg/__krusty_local_2")));
        ir.local_class_name_provenance.insert(
            top_local,
            IrLocalClassNameProvenance {
                source: pkg_src,
                lexical_owner: None,
                segments: vec!["LocalInTop".into()].into_boxed_slice(),
                ordinal: None,
                parents: vec![EnclosingDeclaration::Function("topFun".into())].into_boxed_slice(),
            },
        );

        let host = ir.add_class(IrClass::synthetic(type_name("demo/pkg/Host")));
        ir.record_class_source_qualified_name(host, "demo.pkg.Host");
        let member_local = ir.add_class(IrClass::synthetic(type_name("demo/pkg/__krusty_local_3")));
        ir.local_class_name_provenance.insert(
            member_local,
            IrLocalClassNameProvenance {
                source: pkg_src,
                lexical_owner: Some(IrLocalClassOwner::Class(host)),
                segments: vec!["LocalInMember".into()].into_boxed_slice(),
                ordinal: None,
                parents: vec![EnclosingDeclaration::Function("memberFun".into())]
                    .into_boxed_slice(),
            },
        );

        let lambda_local = ir.add_class(IrClass::synthetic(type_name("demo/pkg/__krusty_local_4")));
        ir.local_class_name_provenance.insert(
            lambda_local,
            IrLocalClassNameProvenance {
                source: pkg_src,
                lexical_owner: None,
                segments: vec!["LocalInLambda".into()].into_boxed_slice(),
                ordinal: None,
                parents: vec![
                    EnclosingDeclaration::Function("inLambda".into()),
                    EnclosingDeclaration::Lambda,
                ]
                .into_boxed_slice(),
            },
        );

        let getter_local = ir.add_class(IrClass::synthetic(type_name("demo/pkg/__krusty_local_5")));
        ir.local_class_name_provenance.insert(
            getter_local,
            IrLocalClassNameProvenance {
                source: pkg_src,
                lexical_owner: None,
                segments: vec!["LocalInGetter".into()].into_boxed_slice(),
                ordinal: None,
                parents: vec![EnclosingDeclaration::Getter("prop".into())].into_boxed_slice(),
            },
        );

        assert_eq!(class_serial_name(&ir, local_id).as_str(), Some("foo.Local"));
        assert_eq!(
            class_serial_name(&ir, top_local).as_str(),
            Some("demo.pkg.topFun.LocalInTop")
        );
        assert_eq!(
            class_serial_name(&ir, member_local).as_str(),
            Some("demo.pkg.Host.memberFun.LocalInMember")
        );
        assert_eq!(
            class_serial_name(&ir, lambda_local).as_str(),
            Some("demo.pkg.inLambda.<anonymous>.LocalInLambda")
        );
        assert_eq!(
            class_serial_name(&ir, getter_local).as_str(),
            Some("demo.pkg.<get-prop>.LocalInGetter")
        );
    }
}
