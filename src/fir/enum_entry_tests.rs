//! Stable ownership of the declarations an enum entry's body declares.

use super::*;
use crate::diag::DiagSink;
use crate::source::SourceInput;

#[test]
fn classifier_hoisted_from_enum_entry_body_keeps_the_entry_class_as_stable_owner() {
    let source_text = r#"
enum class Choice {
    ONE {
        val label = "one"
        inner class Inner { fun read() = label }
    }
}
"#;
    let mut diagnostics = DiagSink::new();
    let file = crate::frontend::parse_source_with_detected_features(source_text, &mut diagnostics);
    assert_eq!(diagnostics.diags.len(), 0, "{:?}", diagnostics.diags);
    let sources = [SourceInput::kotlin(source_text).with_file_stem("Choice")];
    let headers = inventory_parsed_source_headers(&sources, std::slice::from_ref(&file));
    let entry = headers
        .stubs
        .iter()
        .find(|stub| {
            stub.kind == DeclarationKind::EnumEntry
                && stub
                    .lookup_name
                    .and_then(|name| headers.lookup_names.get(name))
                    == Some("ONE")
        })
        .expect("enum entry stub");
    let entry_class = headers
        .stubs
        .iter()
        .find(|stub| {
            stub.kind == DeclarationKind::Classifier
                && headers
                    .declarations
                    .anchor(stub.id)
                    .is_some_and(|anchor| anchor.owner == Some(entry.id))
        })
        .expect("enum entry class stub");
    let inner = headers
        .stubs
        .iter()
        .find(|stub| {
            stub.kind == DeclarationKind::Classifier
                && headers
                    .declarations
                    .anchor(stub.id)
                    .is_some_and(|anchor| anchor.owner == Some(entry_class.id))
        })
        .unwrap_or_else(|| {
            panic!(
                "hoisted inner classifier stub: {:?}",
                headers
                    .stubs
                    .iter()
                    .map(|stub| (
                        stub.kind,
                        stub.lookup_name
                            .and_then(|name| headers.lookup_names.get(name)),
                        headers.declarations.anchor(stub.id),
                    ))
                    .collect::<Vec<_>>()
            )
        });
    assert_eq!(
        headers
            .declarations
            .anchor(inner.id)
            .and_then(|anchor| anchor.owner),
        Some(entry_class.id)
    );
    let HeaderDeclarationKind::Classifier { source_name, .. } = headers
        .syntax
        .declaration(inner.id)
        .expect("hoisted classifier header")
        .kind
    else {
        panic!("inner declaration must retain a classifier header")
    };
    assert_eq!(headers.lookup_names.get(source_name), Some("Inner"));
}

#[test]
fn anonymous_classifier_in_enum_entry_keeps_entry_and_nested_owner_edges() {
    let source_text = r#"
enum class Choice {
    ONE {
        val label = "one"
        val holder = object {
            inner class Inner { val value = label }
        }
    }
}
"#;
    let mut diagnostics = DiagSink::new();
    let file = crate::frontend::parse_source_with_detected_features(source_text, &mut diagnostics);
    assert_eq!(diagnostics.diags.len(), 0, "{:?}", diagnostics.diags);
    let anonymous_declaration = file
        .anonymous_object_classes
        .values()
        .copied()
        .next()
        .expect("anonymous classifier declaration");
    let anonymous_range = match file.decl(anonymous_declaration) {
        crate::ast::Decl::Class(class) => class.span,
        crate::ast::Decl::Fun(_) | crate::ast::Decl::Property(_) => {
            panic!("anonymous declaration must be a classifier")
        }
    };
    let inner_range = file
        .decls
        .iter()
        .find_map(|declaration| match file.decl(*declaration) {
            crate::ast::Decl::Class(class) if class.name.rsplit('.').next() == Some("Inner") => {
                Some(class.span)
            }
            crate::ast::Decl::Class(_)
            | crate::ast::Decl::Fun(_)
            | crate::ast::Decl::Property(_) => None,
        })
        .expect("nested inner classifier declaration");

    let mut ids = DeclarationIds::default();
    let mut names = LookupNames::default();
    let stubs = extract_file_stubs(&file, SourceFileId::from_raw(0), &mut ids, &mut names);
    let entry = stubs
        .iter()
        .find(|stub| {
            stub.kind == DeclarationKind::EnumEntry
                && stub.lookup_name.and_then(|name| names.get(name)) == Some("ONE")
        })
        .expect("enum entry stub");
    let anonymous = stubs
        .iter()
        .find(|stub| stub.kind == DeclarationKind::Classifier && stub.range == anonymous_range)
        .expect("anonymous classifier stub");
    let inner = stubs
        .iter()
        .find(|stub| stub.kind == DeclarationKind::Classifier && stub.range == inner_range)
        .expect("nested inner classifier stub");

    let entry_class = stubs
        .iter()
        .find(|stub| {
            stub.kind == DeclarationKind::Classifier
                && ids
                    .anchor(stub.id)
                    .is_some_and(|anchor| anchor.owner == Some(entry.id))
        })
        .expect("enum entry class stub");
    let holder = stubs
        .iter()
        .find(|stub| {
            stub.kind == DeclarationKind::Property
                && stub.lookup_name.and_then(|name| names.get(name)) == Some("holder")
        })
        .expect("holder property stub");
    assert_eq!(
        ids.anchor(holder.id).and_then(|anchor| anchor.owner),
        Some(entry_class.id)
    );
    assert_eq!(
        ids.anchor(anonymous.id).and_then(|anchor| anchor.owner),
        Some(holder.id)
    );
    assert_eq!(
        ids.anchor(inner.id).and_then(|anchor| anchor.owner),
        Some(anonymous.id)
    );
}
