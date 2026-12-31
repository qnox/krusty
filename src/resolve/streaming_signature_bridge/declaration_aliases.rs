//! Nested source type-alias publication from stable compact headers.

use super::super::{
    compact_classifier_identity, ClassNames, PassOneLocalClassContext, SymbolTable,
};
use super::streamed_type_alias_header_by_declaration;
use crate::diag::DiagSink;
use crate::fir::{DeclarationKind, SourceFileId, StreamedHeaderModule};
use crate::parser::type_alias_expansion::VisibleTypeAlias;

/// The compact headers of one source file and the lexical names its nested aliases resolve against.
pub(in crate::resolve) struct CompactAliasFile<'a> {
    pub(in crate::resolve) headers: &'a StreamedHeaderModule,
    pub(in crate::resolve) local_contexts: Option<&'a [PassOneLocalClassContext]>,
    pub(in crate::resolve) file_class_names: &'a [ClassNames],
    pub(in crate::resolve) source: SourceFileId,
}

pub(in crate::resolve) fn publish_compact_nested_aliases(
    table: &mut SymbolTable,
    file: CompactAliasFile<'_>,
    visible_file_aliases: &[VisibleTypeAlias],
    install_scope: &mut dyn FnMut(&mut ClassNames, crate::types::TypeName, &crate::ast::TypeRef),
    diags: &mut DiagSink,
) {
    let CompactAliasFile {
        headers,
        local_contexts,
        file_class_names,
        source,
    } = file;
    let aliases = headers
        .stubs
        .iter()
        .filter(|stub| stub.source == source && stub.kind == DeclarationKind::TypeAlias)
        .filter_map(|stub| {
            let owner = headers.declarations.anchor(stub.id)?.owner?;
            if headers.declarations.anchor(owner)?.kind != DeclarationKind::Classifier {
                return None;
            }
            let (name, formals, target) =
                streamed_type_alias_header_by_declaration(headers, stub.id)?;
            Some((stub.id, owner, name, formals, target))
        })
        .collect::<Vec<_>>();
    let Some(base_names) = file_class_names.get(source.raw() as usize) else {
        return;
    };
    let context = local_contexts.and_then(|contexts| contexts.get(source.raw() as usize));
    let annotations = crate::resolve::signature_collection::compact_source_type_annotations(
        table, headers, source,
    );

    for (declaration, owner, alias, formals, target) in &aliases {
        let Some(owner_stub) = headers.stub(*owner) else {
            continue;
        };
        let Some((_, owner_identity)) = compact_classifier_identity(headers, owner_stub) else {
            continue;
        };
        let mut visible_aliases = visible_file_aliases.to_vec();
        visible_aliases.extend(
            aliases
                .iter()
                .filter(|(_, candidate_owner, ..)| candidate_owner == owner)
                .map(|(_, _, name, formals, target)| VisibleTypeAlias {
                    spelling: name.clone(),
                    declaration: crate::types::type_name_child(owner_identity, name),
                    formals: formals.clone(),
                    target: target.clone(),
                }),
        );

        let mut names = base_names.clone();
        install_scope(&mut names, owner_identity, target);
        if let Some(context) = context {
            for (source_name, identity) in context.sibling_classifiers(headers, *owner) {
                names.insert_name(source_name, identity);
            }
        }

        // A type alias is a declaration in the classifier's Kotlin type namespace, not a runtime
        // nested class. Its qualified identity therefore uses an ordinary name-tree child (`/`),
        // never the backend nested-class (`$`) relation.
        let alias = crate::resolve::signature_collection::SourceAlias {
            identity: crate::types::type_name_child(owner_identity, alias),
            declaration_name: crate::types::ClassifierDeclarationName::Nested {
                owner: owner_identity,
                name: alias.as_str().into(),
            },
            nested_in: Some((owner_identity, alias)),
            formals,
            target,
            declaration_annotations:
                crate::resolve::signature_collection::compact_declaration_annotation_identities(
                    headers,
                    Some(*declaration),
                    &table.resolved_annotations,
                ),
        };
        let scope = crate::resolve::signature_collection::SourceAliasScope {
            visible_aliases: &visible_aliases,
            names: &names,
            annotations: &annotations,
        };
        crate::resolve::signature_collection::publish_source_alias(table, alias, &scope, diags);
    }
}
