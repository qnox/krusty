//! Publication of source `typealias` declarations: each alias's expansion, target classifier, and
//! the spelling template of its right-hand side as written.
//!
//! The template is what a use site expands (`Cargo` abbreviates where `typealias Box = PBox<Cargo>`
//! is used) and what the alias's own `@Metadata` records. Like any declared type occurrence it
//! carries the type-use annotations its right-hand side wrote: kotlinc records them on the alias's
//! `underlying_type` and `expanded_type`, and on the expanded type of every use.

use super::*;

/// One source alias declaration to publish under its qualified identity.
pub(in crate::resolve) struct SourceAlias<'a> {
    pub(in crate::resolve) identity: TypeName,
    pub(in crate::resolve) declaration_name: crate::types::ClassifierDeclarationName,
    /// The classifier whose body declares the alias, and the alias's name there; `None` for a
    /// top-level alias.
    pub(in crate::resolve) nested_in: Option<(TypeName, &'a str)>,
    pub(in crate::resolve) formals: &'a [String],
    pub(in crate::resolve) target: &'a TypeRef,
    pub(in crate::resolve) declaration_annotations: Vec<TypeName>,
}

/// What the alias's right-hand side is resolved against: the aliases and classifiers visible at
/// its declaration and the type-use annotations its file recorded.
pub(in crate::resolve) struct SourceAliasScope<'a> {
    pub(in crate::resolve) visible_aliases: &'a [(String, Vec<String>, TypeRef)],
    pub(in crate::resolve) names: &'a ClassNames,
    pub(in crate::resolve) annotations: &'a crate::spelling::RecordedTypeAnnotations,
}

/// Source declaration identities for ordinary compilation, or parser declarations for the
/// non-streamed path. Compact source indices never index the parsed source slice.
pub(in crate::resolve) enum TopLevelSourceAliases<'a> {
    Compact {
        headers: &'a crate::fir::StreamedHeaderModule,
        source: crate::fir::SourceFileId,
        positions: &'a [usize],
    },
    Parsed(&'a File),
}

/// Publish a file's top-level aliases with the annotations bound to each source declaration.
pub(in crate::resolve) fn publish_top_level_source_aliases(
    table: &mut SymbolTable,
    package: TypeName,
    inventory: TopLevelSourceAliases<'_>,
    visible_aliases: &[(String, Vec<String>, TypeRef)],
    names: &ClassNames,
    diags: &mut DiagSink,
) {
    let annotations = match &inventory {
        TopLevelSourceAliases::Compact {
            headers, source, ..
        } => compact_source_type_annotations(table, headers, *source),
        TopLevelSourceAliases::Parsed(_) => crate::spelling::RecordedTypeAnnotations::default(),
    };
    let scope = SourceAliasScope {
        visible_aliases,
        names,
        annotations: &annotations,
    };
    let mut publish = |table: &mut SymbolTable,
                       name: &str,
                       formals: &[String],
                       target: &TypeRef,
                       declaration_annotations: Vec<TypeName>| {
        let alias = SourceAlias {
            identity: crate::types::type_name_child(package, name),
            declaration_name: crate::types::ClassifierDeclarationName::TopLevel {
                package,
                name: name.into(),
            },
            nested_in: None,
            formals,
            target,
            declaration_annotations,
        };
        publish_source_alias(table, alias, &scope, diags);
    };
    match inventory {
        TopLevelSourceAliases::Compact {
            headers,
            source,
            positions,
        } => {
            if !headers.has_headers(source) {
                return;
            }
            for declaration in compact_top_level_alias_ids(
                headers,
                positions.iter().map(|&position| &headers.stubs[position]),
            ) {
                let (name, formals, target) =
                    streamed_type_alias_header_by_declaration(headers, declaration)
                        .expect("an inventoried top-level alias has a compact declaration header");
                let annotation_identities = compact_declaration_annotation_identities(
                    headers,
                    Some(declaration),
                    &table.resolved_annotations,
                );
                publish(table, &name, &formals, &target, annotation_identities);
            }
        }
        TopLevelSourceAliases::Parsed(file) => {
            for alias in &file.type_alias_decls {
                let annotation_identities =
                    resolved_annotation_identities(&alias.annotations, names);
                publish(
                    table,
                    &alias.name,
                    &alias.type_params,
                    &alias.target,
                    annotation_identities,
                );
            }
        }
    }
}

/// Resolve `alias` and publish its expansion, its target classifier, and its spelling template.
/// An expansion that mentions an error stays visible: the right-hand side already reported that
/// error, and a use of the alias is that expansion rather than a second unresolved name.
pub(in crate::resolve) fn publish_source_alias(
    table: &mut SymbolTable,
    alias: SourceAlias<'_>,
    scope: &SourceAliasScope<'_>,
    diags: &mut DiagSink,
) {
    let symbolic = TParams::symbolic_from_decl_with(alias.formals, &[], &|candidate| {
        scope.names.get_class(candidate)
    });
    let mut target_spellings = HashMap::default();
    // An alias whose expansion is already an error was reported on its own right-hand side.
    // Rewriting a use of it into that unresolved target would report the target again, including
    // when the same type also names an unrelated unresolved classifier. Leave the use in place so
    // resolution applies the recorded error expansion.
    let diagnosing_aliases = scope
        .visible_aliases
        .iter()
        .filter(|(name, _, _)| {
            scope
                .names
                .alias_expansion(name)
                .is_none_or(|recorded| !recorded.expansion.mentions_error())
        })
        .cloned()
        .collect::<Vec<_>>();
    let expanded_target = crate::parser::expanded_type_alias_target(
        &diagnosing_aliases,
        alias.target,
        &mut target_spellings,
    );
    let expansion = ty_of_ref(&expanded_target, scope.names, &symbolic, diags);
    if expansion.mentions_error() {
        publish_error_alias(table, alias);
        return;
    }
    let spellings = crate::spelling::SourceSpellings {
        aliases: &target_spellings,
        annotations: scope.annotations,
    };
    let spelling = spelling_of_ref(
        &expanded_target,
        scope.names,
        &symbolic,
        &table.alias_expansion_spellings,
        spellings,
    );
    if let Some(target) = crate::libraries::type_alias_target_classifier(expansion) {
        table.source_alias_fqns.insert(alias.identity, target);
    }
    if let Some((owner, name)) = alias.nested_in {
        table
            .nested_type_aliases
            .insert((owner, name.to_owned()), alias.identity);
    }
    let formals = alias.formals.to_vec();
    table.source_alias_expansions.insert(
        alias.identity,
        crate::libraries::TypeAliasTemplate {
            declaration_name: Some(alias.declaration_name),
            formals: formals.clone(),
            expansion,
        },
    );
    if !alias.declaration_annotations.is_empty() {
        table
            .source_alias_annotations
            .insert(alias.identity, alias.declaration_annotations);
    }
    // Recorded unconditionally: even a right-hand side that spells no alias carries the formals and
    // expansion a use site needs to place ITS spellings into the parameter positions (`typealias
    // Boxed<T> = PBox<T, T>` spells nothing, yet `Boxed<Cargo>` abbreviates both expanded arguments).
    table
        .alias_expansion_spellings
        .insert(alias.identity, (spelling, formals, expansion));
}

/// The classifier a published alias header records as its target. An expansion that mentions an
/// error has no classifier: the target is the alias's own identity, and a use applies
/// [`Ty::Error`](Ty::Error). A resolved expansion with no classifier is not a header.
fn alias_target(identity: TypeName, expansion: Ty) -> Result<TypeName, ()> {
    if expansion.mentions_error() {
        return Ok(identity);
    }
    crate::libraries::type_alias_target_classifier(expansion).ok_or(())
}

/// Publish one alias header. A right-hand side that does not resolve is still published, with
/// the alias's own identity as its target and a [`Ty::Error`](Ty::Error) expansion, and the
/// failure stands so the right-hand side diagnostic is kept.
pub(in crate::resolve) fn publish_alias_header(
    index: &mut crate::fir::ResolvedModuleIndex,
    declaration: crate::fir::DeclarationId,
    identity: TypeName,
    declaration_name: crate::types::ClassifierDeclarationName,
    resolved: Result<Ty, crate::fir::DiagnosticId>,
) -> Result<(), ()> {
    let (target, expansion) = match resolved {
        Ok(expansion) => (alias_target(identity, expansion)?, expansion),
        Err(_) => (identity, Ty::Error),
    };
    index
        .publish_type_alias_header(
            declaration,
            identity,
            Some(declaration_name),
            target,
            expansion,
            crate::spelling::Spelled::default(),
        )
        .map_err(|_| ())
}

/// An unresolved alias, carried by the ordinary alias tables: its own qualified identity, the
/// formals it declares, and a [`Ty::Error`](Ty::Error) expansion. Application of that template
/// propagates the error. The right-hand side already reported it.
pub(in crate::resolve) fn unresolved_alias_expansion(
    identity: TypeName,
    declaration_name: crate::types::ClassifierDeclarationName,
    formals: &[String],
) -> crate::libraries::AliasExpansion {
    crate::libraries::AliasExpansion {
        identity,
        declaration_name: Some(std::sync::Arc::new(declaration_name)),
        target: identity,
        formals: formals.to_vec(),
        expansion: Ty::Error,
        expansion_spelling: Default::default(),
    }
}

/// Keep a typealias whose expansion mentions an error in the source alias tables. No spelling
/// template is recorded: metadata is not emitted for a failed expansion, and a resolved type
/// rejects the error. The recorded expansion is [`Ty::Error`](Ty::Error), under the alias's own
/// identity, with the formals the alias declares.
fn publish_error_alias(table: &mut SymbolTable, alias: SourceAlias<'_>) {
    let recorded =
        unresolved_alias_expansion(alias.identity, alias.declaration_name, alias.formals);
    table
        .source_alias_fqns
        .insert(alias.identity, recorded.target);
    if let Some((owner, name)) = alias.nested_in {
        table
            .nested_type_aliases
            .insert((owner, name.to_owned()), alias.identity);
    }
    table.source_alias_expansions.insert(
        alias.identity,
        crate::libraries::TypeAliasTemplate {
            declaration_name: recorded.declaration_name.as_deref().cloned(),
            formals: recorded.formals,
            expansion: recorded.expansion,
        },
    );
}

/// Every type-use annotation application of one compact source, as Pass 1 bound it, and the name
/// of each named function-type parameter. An application's arguments and its retention are the
/// checker's to decide; see [`crate::spelling::TypeUseAnnotation`].
pub(in crate::resolve) fn compact_source_type_annotations(
    table: &SymbolTable,
    headers: &crate::fir::StreamedHeaderModule,
    source: crate::fir::SourceFileId,
) -> crate::spelling::RecordedTypeAnnotations {
    let mut recorded = crate::spelling::RecordedTypeAnnotations::default();
    for (occurrence, name) in headers.function_type_parameter_names(source) {
        recorded.record_parameter_name(occurrence, name);
    }
    for (occurrence, annotations) in headers.type_use_annotations(source) {
        let bound = annotations
            .iter()
            .filter(|&&span| {
                let reference = AnnotationRef {
                    name: String::new(),
                    at: span.lo,
                    name_end: span.hi,
                    application_end: span.hi,
                    span,
                    property_site: None,
                };
                table
                    .resolved_annotation(source.raw(), &reference)
                    .is_some()
            })
            .map(|&span| {
                crate::spelling::TypeUseAnnotation::Bound(crate::spelling::AnnotationOccurrence {
                    source: source.raw(),
                    span,
                })
            })
            .collect();
        recorded.record(occurrence, bound);
    }
    recorded
}

/// Every source file's declared aliases and the package and imports each file resolves them in.
pub(in crate::resolve) struct SourceAliasDeclarations<'a> {
    pub(in crate::resolve) aliases: &'a [Vec<(String, Vec<String>, TypeRef)>],
    pub(in crate::resolve) packages: &'a [String],
    pub(in crate::resolve) package_ids: &'a [TypeName],
    pub(in crate::resolve) imports: &'a [Vec<CompactSourceImport>],
}

/// The aliases an alias right-hand side in source `file_index` is resolved against, in ascending
/// precedence: qualified spellings, star imports, same-package declarations, explicit imports.
pub(in crate::resolve) fn visible_source_aliases(
    table: &SymbolTable,
    declarations: SourceAliasDeclarations<'_>,
    file_index: usize,
) -> Vec<(String, Vec<String>, TypeRef)> {
    let package_source = &declarations.packages[file_index];
    let mut visible_aliases = Vec::new();
    // A source sees only the aliases of its own fragment and of the fragments it refines: a
    // common alias over an `expect` class expands to that class, not to its actual typealias.
    let fragment_sees = |declaration_file_index: usize, name: &str| {
        table.source_fragments.sees_alias(
            Some(file_index as u32),
            crate::types::type_name_child(declarations.package_ids[declaration_file_index], name),
        )
    };
    // Qualified spellings are absolute and independent of import precedence.
    for (declaration_file_index, declaration_package) in declarations.packages.iter().enumerate() {
        for (name, formals, target) in &declarations.aliases[declaration_file_index] {
            if !fragment_sees(declaration_file_index, name) {
                continue;
            }
            let qualified = if declaration_package.is_empty() {
                name.clone()
            } else {
                format!("{declaration_package}.{name}")
            };
            visible_aliases.push((qualified, formals.clone(), target.clone()));
        }
    }
    // Star imports contribute below same-package declarations.
    for imported_package in declarations.imports[file_index]
        .iter()
        .filter(|import| import.wildcard)
        .map(|import| import.path.as_str())
    {
        for (declaration_file_index, _) in declarations
            .packages
            .iter()
            .enumerate()
            .filter(|candidate| candidate.1.as_str() == imported_package)
        {
            visible_aliases.extend(
                declarations.aliases[declaration_file_index]
                    .iter()
                    .filter(|(name, _, _)| fragment_sees(declaration_file_index, name))
                    .cloned(),
            );
        }
    }
    // Same-package declarations outrank star imports and include aliases from sibling files.
    for (declaration_file_index, _) in declarations
        .packages
        .iter()
        .enumerate()
        .filter(|candidate| candidate.1 == package_source)
    {
        visible_aliases.extend(
            declarations.aliases[declaration_file_index]
                .iter()
                .filter(|(name, _, _)| fragment_sees(declaration_file_index, name))
                .cloned(),
        );
    }
    // Explicit imports are final and may rename the lookup spelling.
    for import in declarations.imports[file_index]
        .iter()
        .filter(|import| !import.wildcard)
    {
        let spelling = &import.visible_name;
        let imported = super::super::source_package::identity(Some(import.path.as_str()));
        for (declaration_file_index, &declaration_package) in
            declarations.package_ids.iter().enumerate()
        {
            for (name, formals, target) in &declarations.aliases[declaration_file_index] {
                if crate::types::type_name_child(declaration_package, name) == imported
                    && fragment_sees(declaration_file_index, name)
                {
                    visible_aliases.push((spelling.clone(), formals.clone(), target.clone()));
                }
            }
        }
    }
    visible_aliases
}
