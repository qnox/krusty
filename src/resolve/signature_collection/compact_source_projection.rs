//! Projection of compact Pass-1 headers into the facts signature collection reads directly.
//!
//! Packages, imports, type-alias expansion, lexical classifier names, and annotation retention and
//! target policy all exist in the compact header module. This module reads them there rather than
//! re-walking the transient parse, and disappears with the rest of the legacy publisher.

use super::*;
use crate::fx_hash::HashSet;

pub(in crate::resolve) fn publish_compact_parser_classifier_identities(
    contexts: Option<&[PassOneLocalClassContext]>,
    source_count: usize,
    table: &mut SymbolTable,
) {
    let contexts =
        contexts.expect("compact headers require declaration-bound local-class contexts");
    assert_eq!(
        contexts.len(),
        source_count,
        "every compact source must publish one local-class context"
    );
    for (source, context) in contexts.iter().enumerate() {
        for (&parser, &identity) in &context.parser_classifier_identities {
            assert!(
                table
                    .stable_parser_classifier_identities
                    .insert(
                        (
                            u32::try_from(source).expect("too many source files"),
                            parser
                        ),
                        identity
                    )
                    .is_none(),
                "one parser classifier coordinate binds one stable semantic identity"
            );
        }
    }
}

pub(in crate::resolve) fn compact_parser_classifier_identity(
    contexts: Option<&[PassOneLocalClassContext]>,
    source: usize,
    parser: DeclId,
) -> Option<TypeName> {
    contexts?
        .get(source)?
        .parser_classifier_identities
        .get(&parser)
        .copied()
}

pub(in crate::resolve) fn compact_parser_declaration_stub<'a>(
    headers: &'a crate::fir::StreamedHeaderModule,
    contexts: Option<&[PassOneLocalClassContext]>,
    source: usize,
    parser: DeclId,
) -> Option<&'a crate::fir::DeclarationStub> {
    let declaration = contexts?
        .get(source)?
        .parser_declaration_identities
        .get(&parser)?;
    headers.stub(*declaration)
}

/// Excluded signatures do not contribute candidates after actualization. Their written shape
/// is still checked when it can be validated independently of the resolved class representation.
pub(in crate::resolve) fn checked_compact_stub<'a>(
    headers: &'a crate::fir::StreamedHeaderModule,
    contexts: Option<&[PassOneLocalClassContext]>,
    source_declaration: (usize, DeclId),
    file: &File,
    diags: &mut DiagSink,
) -> Option<&'a crate::fir::DeclarationStub> {
    let (source, parser) = source_declaration;
    let declaration = *contexts?
        .get(source)?
        .parser_declaration_identities
        .get(&parser)?;
    if headers.declaration_was_excluded(declaration) {
        super::value_class_declaration::ValueClassDeclaration::check_excluded_primary_constructor(
            file, parser, diags,
        );
    }
    headers.stub(declaration)
}

pub(in crate::resolve) fn projected_parser_classifier_identity(
    file: &File,
    headers: Option<&crate::fir::StreamedHeaderModule>,
    contexts: Option<&[PassOneLocalClassContext]>,
    source: usize,
    parser: DeclId,
) -> Option<TypeName> {
    match headers {
        Some(_) => compact_parser_classifier_identity(contexts, source, parser),
        None => match file.decl(parser) {
            Decl::Class(class) => Some(type_name(&class_internal(file, &class.name))),
            Decl::Fun(_) | Decl::Property(_) => None,
        },
    }
}

pub(in crate::resolve) fn projected_sibling_classifiers(
    headers: Option<&crate::fir::StreamedHeaderModule>,
    contexts: Option<&[PassOneLocalClassContext]>,
    source: usize,
    stub: Option<&crate::fir::DeclarationStub>,
) -> Option<Vec<(String, TypeName)>> {
    let (headers, stub) = headers.zip(stub)?;
    contexts
        .and_then(|contexts| contexts.get(source))
        .map(|context| context.sibling_classifiers(headers, stub.id))
}

pub(in crate::resolve) fn compact_enclosing_classifier_identity(
    headers: &crate::fir::StreamedHeaderModule,
    classifier: &crate::fir::DeclarationStub,
) -> Option<TypeName> {
    let owner = headers
        .declarations
        .anchor(classifier.id)?
        .owner
        .and_then(|owner| headers.stub(owner))?;
    if owner.kind != crate::fir::DeclarationKind::Classifier {
        return None;
    }
    compact_classifier_identity(headers, owner).map(|(_, identity)| identity)
}

pub(in crate::resolve) fn projected_classifier_identity(
    file: &File,
    headers: Option<&crate::fir::StreamedHeaderModule>,
    stub: Option<&crate::fir::DeclarationStub>,
    source_name: &str,
    user_defined: &HashSet<TypeName>,
    class_names: &ClassNames,
) -> TypeName {
    match headers {
        Some(headers) => {
            compact_classifier_identity(
                headers,
                stub.expect("compact class declaration must retain its stub"),
            )
            .expect("compact classifier stub must retain its stable identity")
            .1
        }
        None => {
            let own = class_internal(file, source_name);
            let identity = if user_defined.contains(&type_name(&own)) {
                own
            } else {
                class_names
                    .get(source_name)
                    .map(TypeName::render)
                    .unwrap_or_else(|| class_internal(file, source_name))
            };
            type_name(&identity)
        }
    }
}

pub(in crate::resolve) fn projected_enclosing_classifier_identity(
    file: &File,
    headers: Option<&crate::fir::StreamedHeaderModule>,
    stub: Option<&crate::fir::DeclarationStub>,
    legacy_owner: &str,
) -> Option<TypeName> {
    match headers {
        Some(headers) => compact_enclosing_classifier_identity(
            headers,
            stub.expect("compact class declaration must retain its stub"),
        ),
        None => Some(type_name(&class_internal(file, legacy_owner))),
    }
}

pub(in crate::resolve) fn compact_classifier_identity(
    headers: &crate::fir::StreamedHeaderModule,
    stub: &crate::fir::DeclarationStub,
) -> Option<(String, TypeName)> {
    let source_name = headers.lookup_names.get(stub.lookup_name?)?.to_owned();
    let package = headers.sources.get(stub.source)?.package;
    // A root local classifier's source path is lookup input, not a target class name. Give it an
    // opaque module-stable semantic identity. A classifier MEMBER declared by that local class
    // keeps ordinary semantic ownership beneath the opaque root; the backend independently consumes
    // declaration-keyed lexical provenance and chooses the physical spelling later.
    if stub.flags.has(crate::fir::DeclarationFlags::LOCAL_CLASS) {
        let nested_member = stub
            .flags
            .has(crate::fir::DeclarationFlags::CLASSIFIER_MEMBER);
        let nested = nested_member.then_some(()).and_then(|()| {
            let owner = headers
                .declarations
                .anchor(stub.id)?
                .owner
                .and_then(|owner| headers.stub(owner))?;
            if !owner.flags.has(crate::fir::DeclarationFlags::LOCAL_CLASS) {
                return None;
            }
            let (_, owner_identity) = compact_classifier_identity(headers, owner)?;
            let segment = headers
                .local_class_name_provenance
                .get(&stub.id)?
                .segments
                .last()?;
            Some((owner_identity, segment))
        });
        if let Some((owner, segment)) = nested {
            return Some((
                source_name,
                crate::types::type_name_nested_child(owner, segment),
            ));
        }
        return Some((
            source_name,
            crate::fir::classifier_identity(package, stub.id),
        ));
    }
    // A nested classifier's stable identity follows its declaration owner, not the spelling stored
    // on this stub. Source classifiers usually retain a dotted lookup path (`Outer.Inner`), but a
    // frontend plugin has no parser path to preserve: its synthesized companion is deliberately
    // published simply as `Companion`. The exact owner edge is common semantic state for both
    // forms, so use it as the authority and retain only the final source segment as lookup input.
    let enclosing_classifier = headers
        .declarations
        .anchor(stub.id)?
        .owner
        .and_then(|owner| headers.stub(owner))
        .filter(|owner| owner.kind == crate::fir::DeclarationKind::Classifier)
        .and_then(|owner| compact_classifier_identity(headers, owner));
    if let Some((_, owner)) = enclosing_classifier {
        // The source path is dotted; a `$` belongs to a backticked name (`Dollar$Point`).
        let segment = source_name.rsplit('.').next()?;
        let identity = crate::types::type_name_nested_child(owner, segment);
        return Some((source_name, identity));
    }
    Some((
        source_name.clone(),
        crate::types::type_name_child(package, &source_name.replace('.', "$")),
    ))
}

/// Classifier roots visible from a compact declaration, nearest first.
///
/// This is the stable-identity counterpart of [`declaration_lexical_class_names`]. Anonymous
/// objects use the structural owner edges extracted while their source was active; ordinary
/// nested classifiers use their already-qualified internal identity. No parser `DeclId` is
/// reconstructed or retained.
pub(in crate::resolve) fn compact_declaration_lexical_class_names(
    headers: &crate::fir::StreamedHeaderModule,
    context: &PassOneLocalClassContext,
    declaration: crate::fir::DeclarationId,
    mut exists: impl FnMut(TypeName) -> bool,
) -> Vec<TypeName> {
    let mut stable_chain = Vec::new();
    let mut seen = crate::fx_hash::HashSet::default();
    let mut current = Some(declaration);
    while let Some(candidate) = current {
        if !seen.insert(candidate) {
            break;
        }
        stable_chain.push(candidate);
        // An anonymous object belongs to the classifier whose body constructs it. Any other
        // declaration sits in its header owner: a local classifier in the function or property that
        // declares it, which sits in its own classifier. Walking through those non-classifier owners
        // keeps every enclosing classifier's body scope, so a local class in a member function sees
        // that class's nested classifiers.
        current = context
            .anonymous_owners
            .get(&candidate)
            .copied()
            .or_else(|| {
                headers
                    .declarations
                    .anchor(candidate)
                    .and_then(|anchor| anchor.owner)
            });
    }

    let mut classes = Vec::new();
    for candidate in stable_chain {
        // The walk passes through functions and properties; only classifiers own a body scope.
        let Some(stub) = headers
            .stub(candidate)
            .filter(|stub| stub.kind == crate::fir::DeclarationKind::Classifier)
        else {
            continue;
        };
        let Some((_, internal)) = compact_classifier_identity(headers, stub) else {
            continue;
        };
        if context.anonymous_declarations.contains(&candidate) {
            if !classes.contains(&internal) {
                classes.push(internal);
            }
        } else {
            for lexical in
                crate::symbol_resolver::lexical_enclosing_classifier_names(internal, &mut exists)
            {
                if !classes.contains(&lexical) {
                    classes.push(lexical);
                }
            }
        }
    }
    classes
}

/// The member classifiers a body-local or anonymous classifier, and each such classifier around
/// `declaration`, brings into its member scope, the nearest owner's first. Their identities are
/// children of a local identity, which no source path of the declaration spells.
pub(in crate::resolve) fn local_member_classifier_names(
    headers: &crate::fir::StreamedHeaderModule,
    context: &PassOneLocalClassContext,
    declaration: crate::fir::DeclarationId,
) -> Vec<(String, TypeName)> {
    let mut names: Vec<(String, TypeName)> = Vec::new();
    let mut seen = crate::fx_hash::HashSet::default();
    let mut current = Some(declaration);
    while let Some(owner) = current {
        if !seen.insert(owner) {
            break;
        }
        let local = headers.stub(owner).is_some_and(|stub| {
            stub.flags.has(crate::fir::DeclarationFlags::LOCAL_CLASS)
                || stub
                    .flags
                    .has(crate::fir::DeclarationFlags::ANONYMOUS_OBJECT)
        });
        if local {
            for member in headers
                .owned_stubs(owner)
                .filter(|stub| stub.kind == crate::fir::DeclarationKind::Classifier)
            {
                let Some((simple, identity)) = headers
                    .source_simple_name(member)
                    .zip(compact_classifier_identity(headers, member))
                    .map(|(simple, (_, identity))| (simple, identity))
                else {
                    continue;
                };
                if names.iter().all(|(known, _)| known != simple) {
                    names.push((simple.to_owned(), identity));
                }
            }
        }
        current = context
            .anonymous_owners
            .get(&owner)
            .copied()
            .or_else(|| headers.declarations.anchor(owner)?.owner);
    }
    names
}

pub(in crate::resolve) fn compact_source_package_spelling(
    headers: &crate::fir::StreamedHeaderModule,
    source: crate::fir::SourceFileId,
) -> Option<String> {
    let scope = headers.scopes.file(source)?;
    headers
        .scopes
        .path(scope.package)
        .iter()
        .map(|segment| headers.lookup_names.get(*segment))
        .collect::<Option<Vec<_>>>()
        .map(|segments| segments.join("."))
}

#[derive(Clone)]
pub(in crate::resolve) struct CompactSourceImport {
    pub(in crate::resolve) visible_name: String,
    pub(in crate::resolve) path: String,
    pub(in crate::resolve) wildcard: bool,
}

pub(in crate::resolve) fn compact_source_imports(
    headers: &crate::fir::StreamedHeaderModule,
    source: crate::fir::SourceFileId,
) -> Option<Vec<CompactSourceImport>> {
    let scope = headers.scopes.file(source)?;
    headers
        .scopes
        .imports(scope.imports)
        .iter()
        .map(|import| {
            let segments = headers
                .scopes
                .path(import.path)
                .iter()
                .map(|segment| headers.lookup_names.get(*segment))
                .collect::<Option<Vec<_>>>()?;
            let path = segments.join(".");
            let visible_name = import
                .alias
                .and_then(|alias| headers.lookup_names.get(alias))
                .or_else(|| segments.last().copied())
                .unwrap_or_default()
                .to_owned();
            Some(CompactSourceImport {
                visible_name,
                path,
                wildcard: import.wildcard,
            })
        })
        .collect()
}

/// Register each source annotation classifier from compact headers with the default retention.
/// Its declared `@Retention` and `@Target` are published once the classifier-annotation pass has
/// checked those applications.
pub(in crate::resolve) fn collect_compact_annotation_policies(
    headers: &crate::fir::StreamedHeaderModule,
    table: &mut SymbolTable,
) {
    for stub in headers.stubs.iter().filter(|stub| {
        stub.kind == crate::fir::DeclarationKind::Classifier
            && stub
                .flags
                .has(crate::fir::DeclarationFlags::ANNOTATION_CLASS)
    }) {
        let (_, annotation) = compact_classifier_identity(headers, stub)
            .expect("a compact annotation classifier must retain its stable identity");
        table
            .annotation_retentions
            .insert(annotation, crate::types::AnnotationRetention::Default);
    }
}

pub(in crate::resolve) fn normalize_referenced_library_annotations(
    table: &mut SymbolTable,
    libraries: &dyn SemanticPlatform,
) {
    let referenced = table
        .resolved_annotations
        .values()
        .map(|binding| binding.classifier)
        .collect::<crate::fx_hash::HashSet<_>>();
    for annotation in referenced {
        if table.annotation_retentions.contains_key(&annotation) {
            continue;
        }
        let Some(library) = libraries.classifier(annotation) else {
            continue;
        };
        if !library.is_annotation() {
            continue;
        }
        if let Some(targets) = library.annotation_targets {
            // A policy published earlier for the identity stays.
            table.annotation_targets.publish_valid(annotation, targets);
        }
        let retention = match library.retention.as_deref() {
            Some("RUNTIME") => crate::types::AnnotationRetention::Runtime,
            Some("CLASS") => crate::types::AnnotationRetention::Binary,
            Some("SOURCE") => crate::types::AnnotationRetention::Source,
            _ => continue,
        };
        table.annotation_retentions.insert(annotation, retention);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compact_companion_identities_follow_their_exact_classifier_owners() {
        let source = "package sample\n\
                      class First\n\
                      class Second\n";
        let mut diagnostics = crate::diag::DiagSink::new();
        let file = crate::frontend::parse_source_with_detected_features(source, &mut diagnostics);
        assert!(diagnostics.diags.is_empty(), "{:?}", diagnostics.diags);
        let mut headers = crate::fir::inventory_parsed_source_headers(
            &[crate::source::SourceInput::kotlin(source).with_file_stem("Companions")],
            &[file],
        );
        let owners = headers
            .stubs
            .iter()
            .filter(|stub| stub.kind == crate::fir::DeclarationKind::Classifier)
            .map(|stub| stub.id)
            .collect::<Vec<_>>();
        for (sibling, owner) in owners.into_iter().enumerate() {
            let anchor = headers
                .declarations
                .anchor(owner)
                .expect("source classifier anchor");
            let declaration = headers.declarations.intern(crate::fir::DeclarationAnchor {
                source: anchor.source,
                range: anchor.range,
                owner: Some(owner),
                kind: crate::fir::DeclarationKind::Classifier,
                sibling: u32::try_from(sibling).expect("test sibling"),
            });
            let lookup_name = headers.lookup_names.intern("Companion");
            headers.push_stub(crate::fir::DeclarationStub {
                id: declaration,
                source: anchor.source,
                range: anchor.range,
                lookup_name: Some(lookup_name),
                body: None,
                signature_inference: None,
                initialization_order: None,
                kind: crate::fir::DeclarationKind::Classifier,
                visibility: crate::types::Visibility::Public,
                flags: crate::fir::DeclarationFlags::default()
                    .with(crate::fir::DeclarationFlags::COMPANION, true)
                    // A companion object is a singleton, generated or written.
                    .with(crate::fir::DeclarationFlags::SINGLETON, true)
                    .with(crate::fir::DeclarationFlags::COMPILER_GENERATED, true),
            });
        }
        let companions = headers
            .stubs
            .iter()
            .filter(|stub| {
                stub.kind == crate::fir::DeclarationKind::Classifier
                    && stub.flags.has(crate::fir::DeclarationFlags::COMPANION)
            })
            .map(|stub| compact_classifier_identity(&headers, stub).map(|(_, identity)| identity))
            .collect::<Option<Vec<_>>>()
            .expect("every companion must retain one compact identity");

        assert_eq!(
            companions,
            [
                crate::types::type_name("sample/First$Companion"),
                crate::types::type_name("sample/Second$Companion"),
            ]
        );
    }
}
