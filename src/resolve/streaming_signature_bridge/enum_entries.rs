//! Enum entries are declaration headers, not bodies.

use super::*;

/// Publish the compact entry inventory into the transitional module table before any inferred
/// companion/member signature is solved, so the ordinary shared resolver exposes entries and the
/// synthetic `values`/`valueOf` callables, whether or not the legacy collector owns the class AST.
pub(super) fn publish_compact_enum_entries(
    headers: &crate::fir::StreamedHeaderModule,
    classifier_types: &HashMap<crate::fir::DeclarationId, TypeName>,
    table: &mut SymbolTable,
) {
    for stub in &headers.stubs {
        if stub.kind != crate::fir::DeclarationKind::EnumEntry {
            continue;
        }
        let spelling = stub
            .lookup_name
            .and_then(|name| headers.lookup_names.get(name));
        let owner = headers
            .declarations
            .enclosing_classifier(stub.id, |owner| classifier_types.get(&owner).copied());
        if let Some((spelling, (declaration, classifier))) = spelling.zip(owner) {
            table
                .class_with_declaration_mut(classifier, declaration)
                .expect("a collected enum declaration")
                .declare_enum_entry(spelling);
        }
    }
}
