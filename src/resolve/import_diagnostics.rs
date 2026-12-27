//! Import-list validation over the same normalized provider records used by signature and body
//! resolution. Import diagnostics are file facts, so the module pass emits them once before
//! signature finalization; bounded body checking never reopens the import list.

use super::*;

mod deprecation;
pub(crate) use deprecation::check_import_deprecations;

/// Stable resolver output for every valid import occurrence in source order.
pub(crate) struct BoundImportInventory {
    files: Vec<Vec<BoundImport>>,
}

struct BoundImport {
    span: Span,
    classifiers: Vec<TypeName>,
    imports_classifier: bool,
}

/// Validate and bind one import from left to right. The successful product contains only selected
/// identities; later checks cannot reopen the source spelling or provider lookup.
/// One import diagnostic: where, kotlinc's name for it where krusty names it, and its message.
type ImportReport = (Span, Option<crate::diag::DiagnosticName>, String);

fn bind_import_path(
    import: &crate::ast::ImportPath,
    source: &dyn SymbolSource,
    resolver: &crate::symbol_resolver::SymbolResolver<'_>,
    access_package: TypeName,
    prohibit_typealias_callable_imports: bool,
) -> Result<BoundImport, ImportReport> {
    use crate::libraries::Callables;
    use crate::symbol_source::SymbolNamespace;
    let unresolved = |segment: &str, span: Span| {
        let report = crate::diagnostic_wording::unresolved_import(segment);
        (span, Some(report.name), report.message)
    };
    let mut prefix = ResolvedQualifier::Package(TypeName::ROOT);
    let mut classifiers = Vec::new();
    let mut imports_classifier = false;
    let mut alias_qualifier = None;
    for (index, (segment, span)) in import.segments.iter().enumerate() {
        // A `.*` suffix means every stored segment is a qualifier, never the imported name.
        let terminal = index + 1 == import.segments.len() && !import.wildcard;
        match prefix {
            ResolvedQualifier::Value => break,
            ResolvedQualifier::Package(package) => {
                let symbols = source.symbols(SymbolNamespace::Package(package), segment);
                if let Some(classifier) = symbols.classifier_name {
                    if terminal {
                        if let Some(shape) = source.classifier(classifier) {
                            if shape.access == crate::libraries::ClassifierAccess::PackagePrivate
                                && access_package != classifier.namespace()
                            {
                                return Err((
                                    *span,
                                    None,
                                    format!(
                                        "cannot access '{}': it is package-private in file.",
                                        classifier_access_display_from_shape(classifier, &shape),
                                    ),
                                ));
                            }
                        }
                    }
                    alias_qualifier = matches!(
                        symbols.classifier_declaration,
                        Some(crate::libraries::ClassifierDeclaration::TypeAlias(_))
                    )
                    .then_some((segment.as_str(), *span));
                    classifiers.push(classifier);
                    imports_classifier = terminal;
                    prefix = ResolvedQualifier::Classifier(classifier);
                } else if source.package_exists(package, segment) {
                    prefix =
                        ResolvedQualifier::Package(crate::types::type_name_child(package, segment));
                } else if terminal
                    && (!matches!(symbols.callables, Callables::None)
                        || !matches!(symbols.companion_extensions, Callables::None)
                        || symbols.importable_declaration)
                {
                    break;
                } else {
                    return Err(unresolved(segment, *span));
                }
            }
            ResolvedQualifier::Classifier(owner) => {
                let symbols = source.symbols(SymbolNamespace::Classifier(owner), segment);
                if let Some(classifier) = symbols.classifier_name {
                    alias_qualifier = matches!(
                        symbols.classifier_declaration,
                        Some(crate::libraries::ClassifierDeclaration::TypeAlias(_))
                    )
                    .then_some((segment.as_str(), *span));
                    classifiers.push(classifier);
                    imports_classifier = terminal;
                    prefix = ResolvedQualifier::Classifier(classifier);
                    continue;
                }
                if !terminal {
                    return Err(unresolved(segment, *span));
                }
                let inherited = crate::symbol_resolver::members_in_hierarchy(
                    source,
                    Ty::obj_name(owner),
                    segment,
                );
                let owner_type = source.classifier(owner);
                let imported_object_member =
                    crate::symbol_resolver::imported_object_member_symbols(source, owner, segment);
                let classifier_callable = resolver
                    .classifier_call_candidates(owner, segment)
                    .is_some_and(|(_, candidates)| !candidates.is_empty());
                if !matches!(symbols.callables, Callables::None)
                    || symbols.importable_declaration
                    || imported_object_member.is_some()
                    || classifier_callable
                    || resolver
                        .accessible_classifier_associated_property(owner, segment)
                        .is_some()
                    || owner_type
                        .as_ref()
                        .is_some_and(|owner| owner.is_enum_entry(segment))
                    || owner_type.as_ref().is_some_and(|declared| {
                        declared.classifier_property(owner, segment).is_some()
                    })
                    || (owner_type.as_ref().is_some_and(|owner| owner.is_object())
                        && !matches!(inherited, Callables::None))
                {
                    if let Some((alias, span)) =
                        alias_qualifier.filter(|_| prohibit_typealias_callable_imports)
                    {
                        let owner_name = owner.segment();
                        let owner_name = owner_name.rsplit('$').next().unwrap_or(&owner_name);
                        return Err((
                            span,
                            Some(crate::diag::names::TYPEALIAS_AS_CALLABLE_QUALIFIER_IN_IMPORT_ERROR),
                            format!(
                                "Cannot use typealias '{alias}' as a callable qualifier in import. \
                                 Use original class '{owner_name}' instead or rewrite calls with \
                                 '{alias}' as a qualifier. See https://youtrack.jetbrains.com/issue/KT-64431."
                            ),
                        ));
                    }
                    break;
                }
                let Some(owner_type) = owner_type else {
                    return Err(unresolved(segment, *span));
                };
                let instance_member = !matches!(inherited, Callables::None)
                    || owner_type.member_records_named(segment).next().is_some();
                if instance_member {
                    return Err((
                        *span,
                        None,
                        format!(
                            "cannot import '{segment}'. Functions and properties can only be imported from packages or objects."
                        ),
                    ));
                }
                return Err(unresolved(segment, *span));
            }
        }
    }
    if import.wildcard {
        if let (ResolvedQualifier::Classifier(owner), Some((segment, span))) =
            (prefix, import.segments.last())
        {
            if source
                .classifier(owner)
                .is_some_and(|classifier| classifier.is_object())
            {
                return Err((
                    *span,
                    None,
                    format!("cannot import on demand from object '{segment}'."),
                ));
            }
        }
    }
    let span = match (import.segments.first(), import.segments.last()) {
        (Some((_, first)), Some((_, last))) => Span::new(first.lo, last.hi),
        _ => Span::new(0, 0),
    };
    Ok(BoundImport {
        span,
        classifiers,
        imports_classifier,
    })
}

fn reports(
    file: &File,
    module: &dyn SymbolSource,
    libraries: &dyn SemanticPlatform,
    resolver: &crate::symbol_resolver::SymbolResolver<'_>,
    access_package: TypeName,
) -> (Vec<ImportReport>, Vec<BoundImport>) {
    let source =
        crate::symbol_source::CompositeSource::new(vec![module, libraries as &dyn SymbolSource]);
    let mut reports = Vec::new();
    let mut bound = Vec::new();
    for import in &file.import_paths {
        match bind_import_path(
            import,
            &source,
            resolver,
            access_package,
            file.language.prohibit_typealias_callable_imports,
        ) {
            Ok(import) => bound.push(import),
            Err(report) => reports.push(report),
        }
    }

    // Classifiers occupy a single-symbol namespace: two distinct explicit imports under one
    // visible name are conflicting imports. Callable/property facets deliberately do not enter
    // this set; Kotlin unions those declarations and overload/value selection decides later.
    let mut classifiers_by_name = HashMap::<String, Vec<(TypeName, Option<TypeName>)>>::default();
    for import in &file.import_paths {
        let Some((visible, owner, declared_name)) = explicit_import_target(import, &source) else {
            continue;
        };
        let record = source.classifier_symbols(owner, &declared_name);
        let Some(classifier) = record.classifier_name else {
            continue;
        };
        let alias = match &record.classifier_declaration {
            Some(crate::libraries::ClassifierDeclaration::TypeAlias(alias)) => Some(alias.identity),
            Some(crate::libraries::ClassifierDeclaration::Ordinary(_)) | None => None,
        };
        let classifiers = classifiers_by_name.entry(visible).or_default();
        if !classifiers.contains(&(classifier, alias)) {
            classifiers.push((classifier, alias));
        }
    }
    let conflicting = classifiers_by_name
        .into_iter()
        .filter_map(|(name, classifiers)| (classifiers.len() > 1).then_some(name))
        .collect::<HashSet<_>>();
    for import in &file.import_paths {
        let Some((visible, owner, declared_name)) = explicit_import_target(import, &source) else {
            continue;
        };
        if !conflicting.contains(&visible)
            || source
                .classifier_symbols(owner, &declared_name)
                .classifier_name
                .is_none()
        {
            continue;
        }
        let Some((_, span)) = import.segments.last() else {
            continue;
        };
        reports.push((
            *span,
            None,
            format!("conflicting import: imported name '{visible}' is ambiguous."),
        ));
    }
    (reports, bound)
}

fn emit(diags: &mut DiagSink, file: u32, reports: Vec<ImportReport>) {
    diags.set_file(file);
    for (span, name, message) in reports {
        let identity = crate::diag::DiagnosticIdentity::ImportResolution { reference: span };
        let already_reported = diags
            .diags
            .iter()
            .any(|diagnostic| diagnostic.file == file && diagnostic.identity == Some(identity));
        if !already_reported {
            diags.error_with(span, name, Some(identity), message);
        }
    }
}

/// Validate every source file's import list while the complete module header provider is live.
/// This precedes signature finalization, so a failed signature cannot suppress file diagnostics.
pub(crate) fn check_module_import_paths(
    files: &[File],
    table: &SymbolTable,
    diags: &mut DiagSink,
) -> BoundImportInventory {
    let mut inventory = BoundImportInventory {
        files: Vec::with_capacity(files.len()),
    };
    for (file_index, file) in files.iter().enumerate() {
        let file_index = u32::try_from(file_index).expect("too many source files");
        let module = crate::module_symbols::ModuleSymbols::for_file(table, file_index);
        let source = crate::symbol_source::CompositeSource::new(vec![
            &module as &dyn SymbolSource,
            table.libraries.as_ref() as &dyn SymbolSource,
        ]);
        let scope = function_import_scope_with(
            file,
            table.libraries.platform_default_import_packages(),
            &source,
        );
        let package = source_package::identity(file.package.as_deref());
        let resolver = crate::symbol_resolver::SymbolResolver::new_import_scoped_with_module(
            table.libraries.as_ref(),
            &module,
            &scope,
        )
        .with_access_context(package, file_index, Vec::new());
        let (reports, bound) = reports(file, &module, table.libraries.as_ref(), &resolver, package);
        emit(diags, file_index, reports);
        inventory.files.push(bound);
    }
    inventory
}
