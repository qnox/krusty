use super::*;
use crate::enclosing_declarations::EnclosingDeclaration::{
    self, InstanceInitializer, StaticInitializer,
};
use crate::features::Session;

#[test]
fn source_set_records_anonymous_source_provenance_without_a_backend_name() {
    let source = "fun build(): Any = object {}";
    let inputs = [SourceInput::kotlin(source).with_file_stem("Widget")];
    let mut diagnostics = DiagSink::new();
    let analysis = analyze_source_set_in(
        &inputs,
        crate::frontend::PlatformProvider::jvm(Box::new(EmptySymbolSource)),
        &Session::default(),
        &mut diagnostics,
    );

    assert!(!diagnostics.has_errors(), "{:?}", diagnostics.diags);
    let declaration = *analysis.files[0]
        .anonymous_object_classes
        .values()
        .next()
        .expect("anonymous declaration");
    let crate::ast::Decl::Class(_) = analysis.files[0].decl(declaration) else {
        panic!("anonymous declaration was not a class");
    };
    assert_eq!(
        analysis.files[0].local_class_name_provenance[&declaration],
        crate::ast::LocalClassNameProvenance {
            lexical_owner: None,
            segments: vec!["build".to_string()],
            ordinal: Some(1),
            parents: vec![EnclosingDeclaration::Function("build".to_string())],
        }
    );
    let enclosing = analysis.files[0]
        .anonymous_object_enclosing_functions
        .get(&declaration)
        .copied()
        .expect("anonymous enclosure identity");
    let crate::ast::AnonymousEnclosingFunction::TopLevel(function) = enclosing else {
        panic!("top-level build owner was not recorded exactly");
    };
    assert!(matches!(
        analysis.files[0].decl(function),
        crate::ast::Decl::Fun(function) if function.name == "build"
    ));
}

#[test]
fn anonymous_member_ownership_keeps_the_exact_enclosing_executable() {
    let source =
        include_str!("../../../../tests/fixtures/captured_field_storage/anonymousLantern.kt");
    let inputs = [SourceInput::kotlin(source).with_file_stem("Lantern")];
    let mut diagnostics = DiagSink::new();
    let analysis = analyze_source_set_in(
        &inputs,
        crate::frontend::PlatformProvider::jvm(Box::new(EmptySymbolSource)),
        &Session::default(),
        &mut diagnostics,
    );
    assert!(!diagnostics.has_errors(), "{:?}", diagnostics.diags);
    let file = &analysis.files[0];
    let lantern = file
        .decls
        .iter()
        .copied()
        .find(|declaration| {
            matches!(file.decl(*declaration), crate::ast::Decl::Class(class) if class.name == "Lantern")
        })
        .expect("the Lantern classifier");
    assert_eq!(file.anonymous_object_classes.len(), 1);
    let wick = file.anonymous_object_classes.values().next().unwrap();
    assert_eq!(
        file.anonymous_object_enclosing_functions.get(wick),
        Some(&crate::ast::AnonymousEnclosingFunction::Member {
            class: lantern,
            method: 0,
        })
    );
}

#[test]
fn stable_nested_classifier_provenance_keeps_exact_anonymous_ownership() {
    let source = "fun build(): Any = object { inner class Nested }";
    let inputs = [SourceInput::kotlin(source).with_file_stem("Widget")];
    let mut diagnostics = DiagSink::new();
    let analysis = analyze_source_set_in(
        &inputs,
        crate::frontend::PlatformProvider::jvm(Box::new(EmptySymbolSource)),
        &Session::default(),
        &mut diagnostics,
    );

    assert!(!diagnostics.has_errors(), "{:?}", diagnostics.diags);
    let nested_ast = analysis.files[0]
        .hoisted_classifier_source_names
        .iter()
        .find_map(|(declaration, source_name)| (source_name == "Nested").then_some(*declaration))
        .expect("nested anonymous member classifier");
    let crate::ast::Decl::Class(nested) = analysis.files[0].decl(nested_ast) else {
        panic!("nested declaration was not a classifier")
    };
    let index = analysis
        .streamed
        .as_ref()
        .expect("explicit public signature must finalize")
        .module
        .index();
    let declaration = stable_declaration_at(
        &analysis,
        0,
        nested.span,
        crate::fir::DeclarationKind::Classifier,
    );
    assert!(index
        .declaration_header(declaration)
        .expect("nested classifier header")
        .flags
        .has(crate::fir::DeclarationFlags::LOCAL_CLASS));
    let anonymous_ast = *analysis.files[0]
        .anonymous_object_classes
        .values()
        .next()
        .expect("anonymous declaration");
    let crate::ast::Decl::Class(anonymous_class) = analysis.files[0].decl(anonymous_ast) else {
        panic!("anonymous declaration was not a classifier")
    };
    let anonymous = stable_declaration_at(
        &analysis,
        0,
        anonymous_class.span,
        crate::fir::DeclarationKind::Classifier,
    );
    assert_eq!(
        index.local_class_name_provenance(declaration),
        Some(&crate::fir::LocalClassNameProvenance {
            source: crate::fir::SourceFileId::from_raw(0),
            lexical_owner: Some(anonymous),
            segments: vec!["Nested".to_string()].into_boxed_slice(),
            ordinal: None,
            parents: Box::default(),
        })
    );
}

#[test]
fn an_initializer_object_records_the_instance_or_static_initialization_it_runs_in() {
    let source = "class Holder {\n\
                  \x20   val kept = object {}\n\
                  \x20   init { object {} }\n\
                  \x20   companion object { val shared = object {} }\n\
                  }\n\
                  object Registry { init { object {} } }\n\
                  val top = object {}\n";
    let inputs = [SourceInput::kotlin(source).with_file_stem("Widget")];
    let mut diagnostics = DiagSink::new();
    let analysis = analyze_source_set_in(
        &inputs,
        crate::frontend::PlatformProvider::jvm(Box::new(EmptySymbolSource)),
        &Session::default(),
        &mut diagnostics,
    );

    assert!(!diagnostics.has_errors(), "{:?}", diagnostics.diags);
    let file = &analysis.files[0];
    let owner = |declaration| match declaration {
        Some(declaration) => match file.decl(declaration) {
            crate::ast::Decl::Class(class) => class.name.clone(),
            _ => panic!("an anonymous object's owner is a class"),
        },
        None => "<file>".to_string(),
    };
    let mut recorded = file
        .anonymous_object_classes
        .values()
        .map(|declaration| {
            let provenance = &file.local_class_name_provenance[declaration];
            (
                owner(provenance.lexical_owner),
                provenance.segments.clone(),
                provenance.parents.clone(),
            )
        })
        .collect::<Vec<_>>();
    recorded.sort();
    let row = |owner: &str, segments: &[&str], parents: &[EnclosingDeclaration]| {
        let segments = segments.iter().map(|name| name.to_string()).collect();
        (owner.to_string(), segments, parents.to_vec())
    };
    assert_eq!(
        recorded,
        vec![
            row("<file>", &["top"], &[StaticInitializer]),
            row("Holder", &[], &[InstanceInitializer]),
            row("Holder", &["kept"], &[InstanceInitializer]),
            row("Holder.Companion", &["shared"], &[StaticInitializer]),
            row("Registry", &[], &[StaticInitializer]),
        ]
    );
}

#[test]
fn annotation_arguments_retain_their_local_classifier_owners() {
    let source = r#"
annotation class Number(val value: Int)
@Number(object { val count = 1 }.count)
class WithObject
@Number({ class Local { val count = 1 }; Local().count }())
class WithLocalClass
"#;
    let inputs = [SourceInput::kotlin(source).with_file_stem("AnnotationArguments")];
    let mut diagnostics = DiagSink::new();
    let analysis = analyze_source_set_in(
        &inputs,
        crate::frontend::PlatformProvider::jvm(Box::new(EmptySymbolSource)),
        &Session::default(),
        &mut diagnostics,
    );
    use crate::diag::{line_col, names, Severity};

    let reported = diagnostics
        .diags
        .iter()
        .map(|diagnostic| {
            let input = &inputs[diagnostic.file as usize];
            (
                diagnostic.severity,
                diagnostic.name,
                input.file_stem,
                line_col(input.text, diagnostic.span.lo),
                line_col(input.text, diagnostic.span.hi),
                diagnostic.msg.as_str(),
            )
        })
        .collect::<Vec<_>>();
    assert_eq!(
        reported,
        [
            (
                Severity::Error,
                Some(names::ANNOTATION_ARGUMENT_MUST_BE_CONST),
                Some("AnnotationArguments"),
                (5, 9),
                (5, 59),
                "Annotation argument must be a compile-time constant.",
            ),
            (
                Severity::Error,
                Some(names::NON_CONST_VAL_USED_IN_CONSTANT_EXPRESSION),
                Some("AnnotationArguments"),
                (3, 9),
                (3, 39),
                "Only 'const val' can be used in constant expressions.",
            ),
        ]
    );
    let file = &analysis.files[0];
    let mut owners = file
        .local_class_name_provenance
        .values()
        .map(
            |provenance| match file.decl(provenance.lexical_owner.expect("an annotated class")) {
                crate::ast::Decl::Class(class) => class.name.as_str(),
                _ => panic!("the annotation belongs to a class"),
            },
        )
        .collect::<Vec<_>>();
    owners.sort_unstable();
    assert_eq!(owners, ["WithLocalClass", "WithObject"]);
}
