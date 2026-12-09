//! Enum entries are declaration headers, not bodies.

use super::*;
use crate::fir::DeclarationKind;

/// Publish the compact entry inventory into the transitional module table before any inferred
/// companion/member signature is solved, so the ordinary shared resolver exposes entries and the
/// synthetic `values`/`valueOf` callables. The legacy collector also fills this table when it owns
/// a full class AST; bounded Pass 1 must not depend on that implementation accident.
pub(super) fn publish_compact_enum_entries(
    headers: &crate::fir::StreamedHeaderModule,
    classifier_types: &HashMap<crate::fir::DeclarationId, TypeName>,
    table: &mut SymbolTable,
) {
    for stub in headers
        .stubs
        .iter()
        .filter(|stub| stub.kind == DeclarationKind::EnumEntry)
    {
        let Some(spelling) = stub
            .lookup_name
            .and_then(|name| headers.lookup_names.get(name))
        else {
            continue;
        };
        let mut owner = headers
            .declarations
            .anchor(stub.id)
            .and_then(|anchor| anchor.owner);
        let classifier_declaration = loop {
            let Some(declaration) = owner else { break None };
            let Some(anchor) = headers.declarations.anchor(declaration) else {
                break None;
            };
            if anchor.kind == DeclarationKind::Classifier {
                if let Some(classifier) = classifier_types.get(&declaration).copied() {
                    break Some((classifier, declaration));
                }
            }
            owner = anchor.owner;
        };
        let Some((classifier, declaration)) = classifier_declaration else {
            continue;
        };
        table
            .class_with_declaration_mut(classifier, declaration)
            .expect("a collected enum declaration")
            .declare_enum_entry(spelling);
    }
}
