//! Frontend publication of serialization's generated nested classifier.

use crate::plugins::{
    FrontendCallable, FrontendCallableOwner, FrontendClassContext, FrontendClassifierHeader,
};
use crate::types::{type_name, GeneratedClassifierFact, GeneratedClassifierKind, Visibility};

use super::serializer_factory::{FACTORY, SERIALIZER_FACTORY};
use super::{KSERIALIZER_FQ, SERIALIZABLE_FQ};

/// The Kotlin name of the generated serializer object. It begins with `$`, so the JVM spelling
/// `Foo$$serializer` cannot be split back into it; metadata records this exact source name.
pub(super) const SERIALIZER_OBJECT_NAME: &str = "$serializer";

/// The stable classifier identity of a serialized class's generated serializer object.
pub(super) fn serializer_name(classifier: crate::types::TypeName) -> crate::types::TypeName {
    classifier.nested_child(SERIALIZER_OBJECT_NAME)
}

/// Declare `serializer(vararg typeParamsSerializers)` on the owner of `serializer()` where the
/// runtime reaches a serializer through `SerializerFactory`: an object, an enum, a polymorphic or
/// sealed base and a generic class, unless a custom serializer serializes it.
pub(super) fn publish_serializer_factory_declaration(
    ctx: &FrontendClassContext<'_>,
    members: &mut Vec<FrontendCallable>,
) {
    let header = &ctx.header;
    let through_owner = header.kind != crate::libraries::TypeKind::Class
        || header.is_sealed
        || header.is_abstract
        || !ctx.type_parameters.type_params().is_empty();
    if !through_owner
        || !serializable_by_plugin(header.annotations, header.annotation_class_arguments)
    {
        return;
    }
    let any = crate::types::Ty::nullable(crate::types::Ty::obj("kotlin/Any"));
    let serializer = type_name(KSERIALIZER_FQ);
    let star = crate::types::Ty::star_projection(any);
    let ret = crate::types::Ty::obj_args_name(serializer, &[star]);
    members.push(FrontendCallable {
        owner: accessor_owner(header.kind),
        name: "serializer".to_string(),
        params: vec![crate::types::Ty::obj_args("kotlin/Array", &[ret])],
        param_names: vec!["typeParamsSerializers".to_string()],
        ret,
        generic_sig: None,
        plugin_expression: Some(FACTORY),
        is_override: true,
        vararg_index: Some(0),
        implements: Some(type_name(SERIALIZER_FACTORY)),
    });
}

/// A named object is already the singleton value through which its generated accessors are
/// called. Ordinary classes expose them through their companion value.
fn accessor_owner(kind: crate::libraries::TypeKind) -> FrontendCallableOwner {
    if kind == crate::libraries::TypeKind::Object {
        FrontendCallableOwner::Classifier
    } else {
        FrontendCallableOwner::Companion
    }
}

pub(super) fn publish_serializer_accessor_declaration(
    ctx: &FrontendClassContext<'_>,
    members: &mut Vec<FrontendCallable>,
) {
    if !ctx
        .header
        .annotations
        .iter()
        .any(|annotation| annotation.matches(SERIALIZABLE_FQ))
    {
        return;
    }
    let serializer = type_name(KSERIALIZER_FQ);
    // kotlinc's accessor declares its own unbounded copy of each class type parameter, whatever
    // the class parameter's bound: its metadata records no upper bound.
    let any = crate::types::Ty::nullable(crate::types::Ty::obj("kotlin/Any"));
    let parameters = ctx
        .type_parameters
        .type_params()
        .iter()
        .map(|name| crate::types::Ty::ty_param(name, any))
        .collect::<Vec<_>>();
    let class = crate::types::Ty::obj_args_name(ctx.header.classifier, &parameters);
    let params = parameters
        .iter()
        .map(|&parameter| crate::types::Ty::obj_args_name(serializer, &[parameter]))
        .collect::<Vec<_>>();
    let param_names = (0..params.len())
        .map(|index| format!("typeSerial{index}"))
        .collect::<Vec<_>>();
    let ret = crate::types::Ty::obj_args_name(serializer, &[class]);
    let generic_sig = (!parameters.is_empty()).then(|| crate::libraries::GenericSig {
        formals: crate::types::TyParamName::all(ctx.type_parameters.type_params()),
        formal_bounds: vec![Vec::new(); parameters.len()],
        receiver: None,
        params: params.clone(),
        ret,
        return_policy: crate::libraries::GenericReturnPolicy::Exact,
    });
    members.push(FrontendCallable {
        owner: accessor_owner(ctx.header.kind),
        name: "serializer".to_string(),
        params,
        param_names,
        ret,
        generic_sig,
        plugin_expression: Some(crate::libraries::PluginExpressionDeclaration {
            plugin: "serialization",
            operation: "serializer",
        }),
        is_override: false,
        vararg_index: None,
        implements: None,
    });
}

pub(super) fn publish_generated_classifier_facts(
    header: &FrontendClassifierHeader<'_>,
    classifiers: &mut Vec<GeneratedClassifierFact>,
) {
    classifiers.extend(generated_serializer_classifier_fact(header));
    if header
        .annotations
        .iter()
        .any(|annotation| annotation.matches(SERIALIZABLE_FQ))
        && header.kind != crate::libraries::TypeKind::Object
        && header.companion.is_none()
    {
        classifiers.push(GeneratedClassifierFact {
            classifier: header.classifier.nested_child("Companion"),
            lexical_owner: header.classifier,
            purpose: crate::types::GeneratedClassifierPurpose::SerializationCompanion,
            source_name: "Companion".into(),
            visibility: Visibility::Public,
            kind: GeneratedClassifierKind::Class,
            is_abstract: false,
            is_final: true,
            captures_outer: false,
            // kotlinc marks the `$serializer` synthetic but not the companion it adds: another
            // file's `InnerClasses` entry for it is `public static final`.
            compiler_generated: false,
        });
    }
}

/// Whether `@Serializable` is among `annotations` WITHOUT a custom serializer: the plugin, not a
/// user `KSerializer`, then serializes the class. A custom serializer is `@Serializable`'s explicit
/// class-literal argument (`with = S::class`).
pub(super) fn serializable_by_plugin(
    annotations: &[crate::types::TypeName],
    annotation_class_arguments: &[(u32, crate::types::TypeName)],
) -> bool {
    let Some(serializable_ordinal) = annotations
        .iter()
        .position(|annotation| *annotation == type_name(SERIALIZABLE_FQ))
    else {
        return false;
    };
    !annotation_class_arguments
        .iter()
        .any(|(ordinal, _)| *ordinal as usize == serializable_ordinal)
}

pub(super) fn generated_serializer_classifier_fact(
    header: &FrontendClassifierHeader<'_>,
) -> Option<GeneratedClassifierFact> {
    // An enum, a sealed base, an abstract class and an object build their serializer at run time
    // (`EnumSerializer`, `SealedClassSerializer`, `PolymorphicSerializer`, `ObjectSerializer`); only
    // an ordinary class gets a `$serializer`.
    if !serializable_by_plugin(header.annotations, header.annotation_class_arguments)
        || matches!(
            header.kind,
            crate::libraries::TypeKind::Enum | crate::libraries::TypeKind::Object
        )
        || header.is_sealed
        || super::cached_serializer::frontend_is_polymorphic_base(header)
    {
        return None;
    }
    Some(GeneratedClassifierFact {
        classifier: header.classifier.nested_child(SERIALIZER_OBJECT_NAME),
        lexical_owner: header.classifier,
        purpose: crate::types::GeneratedClassifierPurpose::SerializationSerializer,
        source_name: SERIALIZER_OBJECT_NAME.into(),
        visibility: Visibility::Public,
        kind: GeneratedClassifierKind::Class,
        is_abstract: false,
        is_final: true,
        captures_outer: false,
        compiler_generated: true,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugins::{FrontendCallable, FrontendCallableOwner, IrPlugin};
    use crate::types::Ty;

    use super::super::{SerializationPlugin, KSERIALIZER_FQ};

    #[test]
    fn contributes_serializer_as_a_companion_member() {
        let annotation = [type_name(SERIALIZABLE_FQ)];
        let classifier = type_name("demo/Box");
        let mut members = Vec::new();
        SerializationPlugin::default().generate_frontend_declarations(
            &FrontendClassContext {
                header: FrontendClassifierHeader {
                    classifier,
                    companion: None,
                    kind: crate::libraries::TypeKind::Class,
                    is_sealed: false,
                    is_abstract: false,
                    annotations: &annotation,
                    annotation_class_arguments: &[],
                },
                type_parameters: &crate::types::TypeParameters::new(
                    vec!["T".to_string()],
                    vec![Ty::nullable(Ty::obj("kotlin/Any"))],
                    vec![crate::types::TypeVariance::Invariant],
                ),
                declared_functions: &[],
            },
            &mut members,
        );

        assert_eq!(
            members,
            vec![FrontendCallable {
                owner: FrontendCallableOwner::Companion,
                name: "serializer".to_string(),
                params: vec![Ty::obj_args(
                    KSERIALIZER_FQ,
                    &[Ty::ty_param("T", Ty::nullable(Ty::obj("kotlin/Any")))],
                )],
                param_names: vec!["typeSerial0".to_string()],
                ret: Ty::obj_args_name(
                    type_name(KSERIALIZER_FQ),
                    &[Ty::obj_args_name(
                        classifier,
                        &[Ty::ty_param("T", Ty::nullable(Ty::obj("kotlin/Any")))],
                    )],
                ),
                generic_sig: Some(crate::libraries::GenericSig {
                    formals: vec![crate::types::TyParamName::new("T")],
                    formal_bounds: vec![Vec::new()],
                    receiver: None,
                    params: vec![Ty::obj_args(
                        KSERIALIZER_FQ,
                        &[Ty::ty_param("T", Ty::nullable(Ty::obj("kotlin/Any")))],
                    )],
                    ret: Ty::obj_args_name(
                        type_name(KSERIALIZER_FQ),
                        &[Ty::obj_args_name(
                            classifier,
                            &[Ty::ty_param("T", Ty::nullable(Ty::obj("kotlin/Any")))],
                        )],
                    ),
                    return_policy: crate::libraries::GenericReturnPolicy::Exact,
                }),
                plugin_expression: Some(crate::libraries::PluginExpressionDeclaration {
                    plugin: "serialization",
                    operation: "serializer",
                }),
                is_override: false,
                vararg_index: None,
                implements: None,
            }]
        );
    }

    #[test]
    fn contributes_object_serializer_as_an_object_member() {
        let annotation = [type_name(SERIALIZABLE_FQ)];
        let mut members = Vec::new();
        SerializationPlugin::default().generate_frontend_declarations(
            &FrontendClassContext {
                header: FrontendClassifierHeader {
                    classifier: type_name("demo/Singleton"),
                    companion: None,
                    kind: crate::libraries::TypeKind::Object,
                    is_sealed: false,
                    is_abstract: false,
                    annotations: &annotation,
                    annotation_class_arguments: &[],
                },
                type_parameters: &crate::types::TypeParameters::default(),
                declared_functions: &[],
            },
            &mut members,
        );

        assert_eq!(members.len(), 1);
        assert_eq!(members[0].owner, FrontendCallableOwner::Classifier);
    }

    #[test]
    fn publishes_the_exact_generated_serializer_classifier_fact() {
        let annotation = [type_name(SERIALIZABLE_FQ)];
        let classifier = type_name("demo/Box");
        let context = FrontendClassifierHeader {
            classifier,
            companion: None,
            kind: crate::libraries::TypeKind::Class,
            is_sealed: false,
            is_abstract: false,
            annotations: &annotation,
            annotation_class_arguments: &[],
        };

        assert_eq!(
            generated_serializer_classifier_fact(&context),
            Some(GeneratedClassifierFact {
                classifier: classifier.nested_child(SERIALIZER_OBJECT_NAME),
                lexical_owner: classifier,
                purpose: crate::types::GeneratedClassifierPurpose::SerializationSerializer,
                source_name: SERIALIZER_OBJECT_NAME.into(),
                visibility: Visibility::Public,
                kind: GeneratedClassifierKind::Class,
                is_abstract: false,
                is_final: true,
                captures_outer: false,
                compiler_generated: true,
            })
        );
    }

    #[test]
    fn generated_header_names_survive_the_frozen_backend_boundary() {
        use crate::backend::{
            BackendClassifierSource, BackendModuleFacts, CheckedBackendClassifiers,
        };
        use crate::libraries::ClassifierDeclarationKey;
        use crate::metadata::class_id::ResolvedClassId;
        use crate::metadata::type_encoder::StringTable;

        let source = "package header_names\nclass `Owner$Literal`";
        let mut diagnostics = crate::diag::DiagSink::new();
        let analysis = crate::frontend::analyze_source_set_in(
            &[crate::frontend::SourceInput::kotlin(source)],
            crate::frontend::PlatformProvider::jvm(Box::new(crate::libraries::EmptySymbolSource)),
            &crate::features::Session::default(),
            &mut diagnostics,
        );
        assert_eq!(diagnostics.diags.len(), 0, "{:?}", diagnostics.diags);
        let (mut index, _, _, _) = analysis.streamed.unwrap().module.into_parts();
        let owner = type_name("header_names/Owner$Literal");
        let declaration = index.classifier_declaration(owner).unwrap();
        let annotations = [type_name(SERIALIZABLE_FQ)];
        let mut generated = Vec::new();
        publish_generated_classifier_facts(
            &FrontendClassifierHeader {
                classifier: owner,
                companion: None,
                kind: crate::libraries::TypeKind::Class,
                is_sealed: false,
                is_abstract: false,
                annotations: &annotations,
                annotation_class_arguments: &[],
            },
            &mut generated,
        );
        index.publish_generated_classifiers(declaration, generated.clone());
        let module = BackendModuleFacts::from_resolved_index(&index).unwrap();
        assert_eq!(module.generated_classifiers(), generated);
        let dependencies = crate::libraries::EmptySymbolSource;
        let checked = CheckedBackendClassifiers::new(&module, &dependencies);
        let mut actual = Vec::new();
        for generated in module.generated_classifiers() {
            let name = ResolvedClassId::resolve(
                ClassifierDeclarationKey::Ordinary(generated.classifier),
                &|key| checked.classifier_declaration_name(key),
            )
            .unwrap();
            let mut strings = StringTable::default();
            assert_eq!(strings.declaration_class_id(&name), Ok(0));
            assert_eq!(strings.serialize_types().as_bytes(), &[10, 0]);
            actual.push(strings.into_strings());
        }
        assert_eq!(
            actual,
            [
                vec!["header_names/Owner$Literal.$serializer"],
                vec!["header_names/Owner$Literal.Companion"],
            ]
        );
    }

    #[test]
    fn rejects_non_generating_serializable_forms() {
        let annotation = [type_name(SERIALIZABLE_FQ)];
        let custom = [(0, type_name("demo/OwnSerializer"))];
        for (kind, is_sealed, is_abstract, arguments) in [
            (
                crate::libraries::TypeKind::Class,
                false,
                false,
                custom.as_slice(),
            ),
            (crate::libraries::TypeKind::Enum, false, false, &[][..]),
            (crate::libraries::TypeKind::Class, true, true, &[][..]),
            (crate::libraries::TypeKind::Class, false, true, &[][..]),
        ] {
            let context = FrontendClassifierHeader {
                classifier: type_name("demo/NotGenerated"),
                companion: None,
                kind,
                is_sealed,
                is_abstract,
                annotations: &annotation,
                annotation_class_arguments: arguments,
            };
            assert_eq!(
                generated_serializer_classifier_fact(&context),
                None,
                "{kind:?}, sealed={is_sealed}, abstract={is_abstract}, arguments={arguments:?}"
            );
        }
    }
}
