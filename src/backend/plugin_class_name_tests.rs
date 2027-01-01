//! The names of plugin-generated classes as the backend boundary reads them.

use crate::ir::IrFile;
use crate::plugins::compose::singleton_lambdas::singletons_class;
use crate::plugins::serialization::generated_classifier::publish_generated_classifier_facts;
use crate::plugins::serialization::SERIALIZABLE_FQ;
use crate::plugins::FrontendClassifierHeader;
use crate::types::type_name;

#[test]
fn generated_singletons_have_their_declared_class_name() {
    for (internal, qualified) in [
        ("ComposableSingletons$MainKt", "ComposableSingletons$MainKt"),
        (
            "demo/ui/ComposableSingletons$MainKt",
            "demo.ui.ComposableSingletons$MainKt",
        ),
    ] {
        let mut ir = IrFile::default();
        let class = ir.add_class(singletons_class(crate::types::type_name(internal)));
        assert!(ir.classes[class as usize].is_compiler_generated);
        let names = crate::backend::class_names::source_class_names(&ir, class)
            .expect("a singleton declaration has its own Kotlin IR class name");
        assert_eq!(names.simple, "ComposableSingletons$MainKt");
        assert_eq!(names.qualified, qualified);
    }
}

#[test]
fn generated_header_names_survive_the_frozen_backend_boundary() {
    use crate::backend::{BackendClassifierSource, BackendModuleFacts, CheckedBackendClassifiers};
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
            companion_annotations: &[],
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
