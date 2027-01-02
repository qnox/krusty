//! The name universe a source set's declarations bind against.
//!
//! Before any signature exists, every file's package, imports and type aliases decide which simple
//! names it can see and what each one binds to. Kotlin has no global simple-name index: a bare name
//! binds only through a default-import, an explicit import, or the file's own package, so this is
//! built per file and never widened afterwards. The module's own declared identities are collected
//! in the same pass, because a source declaration shadows a classpath type of the same simple name.

use super::*;
use crate::spelling::Spelled;
use crate::symbol_resolver::qualified_classifiers::UnresolvedSegment;

pub(in crate::resolve) struct BootstrapSymbolSource<'a> {
    declarations: &'a crate::fx_hash::HashSet<TypeName>,
    aliases: &'a crate::fx_hash::HashSet<TypeName>,
    enclosing_names: &'a crate::fx_hash::HashSet<TypeName>,
    libraries: &'a dyn SymbolSource,
}

/// Module declarations and aliases ready to overlay a library [`SymbolSource`] during Pass-1
/// signature collection.
pub(in crate::resolve) struct SourceBootstrapSymbols {
    declarations: crate::fx_hash::HashSet<TypeName>,
    aliases: crate::fx_hash::HashSet<TypeName>,
    enclosing_names: crate::fx_hash::HashSet<TypeName>,
}

impl SourceBootstrapSymbols {
    pub(in crate::resolve) fn over<'a>(
        &'a self,
        libraries: &'a dyn SymbolSource,
    ) -> BootstrapSymbolSource<'a> {
        BootstrapSymbolSource {
            declarations: &self.declarations,
            aliases: &self.aliases,
            enclosing_names: &self.enclosing_names,
            libraries,
        }
    }
}

/// Every name enclosing a source declaration or alias, indexed once for package probes while the
/// source type universe is built.
fn bootstrap_enclosing_names(
    declarations: &crate::fx_hash::HashSet<TypeName>,
    aliases: &crate::fx_hash::HashSet<TypeName>,
) -> crate::fx_hash::HashSet<TypeName> {
    let mut enclosing = crate::fx_hash::HashSet::default();
    for declaration in declarations.iter().chain(aliases) {
        let mut owner = declaration.parent();
        // A name already present brought its own ancestors with it.
        while let Some(current) = owner.filter(|current| enclosing.insert(*current)) {
            owner = current.parent();
        }
    }
    enclosing
}

impl BootstrapSymbolSource<'_> {
    /// The classifier a source declaration or alias of this module occupies at the key, which
    /// shadows whatever the libraries declare there. `None` when the key is not source-declared.
    fn declared_facet(
        &self,
        namespace: crate::symbol_source::SymbolNamespace,
        name: &str,
    ) -> Option<crate::libraries::ClassifierFacet> {
        let declaration = match namespace {
            crate::symbol_source::SymbolNamespace::Package(package) => {
                crate::types::existing_type_name_child(package, name)
            }
            crate::symbol_source::SymbolNamespace::Classifier(owner) => {
                crate::types::existing_type_name_nested_child(owner, name)
            }
        }
        .filter(|declaration| {
            self.declarations.contains(declaration) || self.aliases.contains(declaration)
        })?;
        Some(crate::libraries::ClassifierFacet {
            classifier_name: Some(declaration),
            classifier_declaration: Some(crate::libraries::ClassifierDeclaration::Ordinary(
                declaration,
            )),
            classifier: Some(std::sync::Arc::new(
                crate::libraries::LibraryType::declaration_header(),
            )),
            builtin_classifier: false,
        })
    }
}

impl SymbolSource for BootstrapSymbolSource<'_> {
    fn classifier_declaration_name(
        &self,
        declaration: crate::libraries::ClassifierDeclarationKey,
    ) -> Option<Option<crate::types::ClassifierDeclarationName>> {
        use crate::libraries::ClassifierDeclarationKey as Key;
        let declares = match declaration {
            Key::Ordinary(identity) => self.declarations.contains(&identity),
            Key::TypeAlias(identity) => self.aliases.contains(&identity),
        };
        if declares {
            Some(None)
        } else {
            self.libraries.classifier_declaration_name(declaration)
        }
    }

    fn platform_flexible_upper_bound(&self, lower: Ty) -> Ty {
        self.libraries.platform_flexible_upper_bound(lower)
    }

    fn classifier_symbols(
        &self,
        namespace: crate::symbol_source::SymbolNamespace,
        name: &str,
    ) -> std::sync::Arc<crate::libraries::ClassifierFacet> {
        self.declared_facet(namespace, name).map_or_else(
            || self.libraries.classifier_symbols(namespace, name),
            std::sync::Arc::new,
        )
    }

    fn symbols(
        &self,
        namespace: crate::symbol_source::SymbolNamespace,
        name: &str,
    ) -> std::sync::Arc<crate::libraries::ResolvedSymbols> {
        let library = self.libraries.symbols(namespace, name);
        match self.declared_facet(namespace, name) {
            Some(facet) => std::sync::Arc::new(crate::libraries::ResolvedSymbols {
                classifier_name: facet.classifier_name,
                classifier_declaration: facet.classifier_declaration,
                classifier: facet.classifier,
                builtin_classifier: facet.builtin_classifier,
                callables: library.callables.clone(),
                companion_extensions: library.companion_extensions.clone(),
                importable_declaration: library.importable_declaration,
            }),
            None => library,
        }
    }

    fn package_exists(&self, parent: TypeName, name: &str) -> bool {
        crate::types::existing_type_name_child(parent, name)
            .is_some_and(|package| self.enclosing_names.contains(&package))
            || self.libraries.package_exists(parent, name)
    }
}

/// Everything the declaration walk needs in order to bind a written name, decided once for the
/// whole source set.
pub(in crate::resolve) struct SourceTypeUniverse {
    /// Type aliases declared per source file, in declaration order.
    pub(in crate::resolve) file_type_aliases: Vec<Vec<(String, Vec<String>, TypeRef)>>,
    /// What the alias templates were typed from, to type them again once annotations are bound.
    pub(in crate::resolve) aliases: SourceAliases,
    /// Each file's package spelling, empty for the root package.
    pub(in crate::resolve) source_packages: Vec<String>,
    /// Each file's package identity, parallel to [`Self::source_packages`]. Declaration
    /// collection copies this identity instead of reparsing the dotted spelling per declaration.
    pub(in crate::resolve) source_package_ids: Vec<TypeName>,
    /// Each file's imports, normalized away from the two source forms.
    pub(in crate::resolve) source_imports: Vec<Vec<CompactSourceImport>>,
    /// Names visible to every file in the set.
    pub(in crate::resolve) class_names: ClassNames,
    /// Per-file view of [`Self::class_names`], extended with that file's own imports and alias
    /// expansions. Two files may import different aliases under the same spelling.
    pub(in crate::resolve) file_class_names: Vec<ClassNames>,
    /// Classifier identities this module declares. A source declaration shadows a classpath type
    /// of the same simple name, so only a duplicate among these is a conflict.
    pub(in crate::resolve) user_defined: crate::fx_hash::HashSet<TypeName>,
    /// Identities this module declares as a base class, for classifying a parenless supertype
    /// before `ModuleSymbols` can exist.
    pub(in crate::resolve) user_base_classes: crate::fx_hash::HashSet<TypeName>,
    /// Source declarations and aliases ready to overlay libraries during Pass-1 inheritance walks.
    pub(in crate::resolve) bootstrap_symbols: SourceBootstrapSymbols,
}

pub(in crate::resolve) fn source_type_universe(
    files: &[File],
    libraries: &dyn SemanticPlatform,
    diags: &mut DiagSink,
    compact_headers: Option<&crate::fir::StreamedHeaderModule>,
    replaced_expects: &[crate::source::ReplacedExpect],
    generated_classifiers: &[GeneratedSourceClassifier],
) -> SourceTypeUniverse {
    let file_type_aliases = compact_headers.map_or_else(
        || {
            files
                .iter()
                .map(|file| file.type_alias_fun.clone())
                .collect::<Vec<_>>()
        },
        |headers| {
            (0..headers.sources.len())
                .map(|file_index| {
                    let source = crate::fir::SourceFileId::from_raw(file_index as u32);
                    if headers.has_headers(source) {
                        streamed_pass_one_file_type_aliases(headers, source)
                            .expect("production file type aliases must have compact headers")
                    } else {
                        Vec::new()
                    }
                })
                .collect()
        },
    );
    let source_packages = compact_headers.map_or_else(
        || {
            files
                .iter()
                .map(|file| file.package.clone().unwrap_or_default())
                .collect::<Vec<_>>()
        },
        |headers| {
            (0..headers.sources.len())
                .map(|source| {
                    compact_source_package_spelling(
                        headers,
                        crate::fir::SourceFileId::from_raw(source as u32),
                    )
                    .unwrap_or_default()
                })
                .collect()
        },
    );
    let source_package_ids = compact_headers.map_or_else(
        || {
            files
                .iter()
                .map(|file| super::super::source_package::identity(file.package.as_deref()))
                .collect::<Vec<_>>()
        },
        |headers| {
            (0..headers.sources.len())
                .map(|source| {
                    headers
                        .sources
                        .get(crate::fir::SourceFileId::from_raw(source as u32))
                        .map(|file| file.package)
                        .unwrap_or(TypeName::ROOT)
                })
                .collect()
        },
    );
    let source_imports = compact_headers.map_or_else(
        || {
            files
                .iter()
                .map(|file| {
                    file.import_paths
                        .iter()
                        .map(|import| CompactSourceImport {
                            visible_name: import.imported_name().unwrap_or_default().to_owned(),
                            path: import.path(),
                            wildcard: import.wildcard,
                        })
                        .collect::<Vec<_>>()
                })
                .collect::<Vec<_>>()
        },
        |headers| {
            (0..headers.sources.len())
                .map(|source| {
                    compact_source_imports(
                        headers,
                        crate::fir::SourceFileId::from_raw(source as u32),
                    )
                    .unwrap_or_default()
                })
                .collect()
        },
    );
    let platform_default_imports = libraries.platform_default_import_packages();
    // Pass 1: every class simple-name -> internal name (no bodies, just the type universe). Nothing is
    // pre-seeded: every referenced type resolves through the file's imports and default packages below
    // (the import machinery), so a bare name binds ONLY to a default-import / imported / same-package class
    // — kotlinc semantics — never to an arbitrary classpath class. A classpath `typealias`
    // (`ArrayList` → `java/util/ArrayList`) resolves through the same probe: `resolve_type` returns the
    // alias's target.
    let mut class_names = ClassNames::new(std::sync::Arc::new(HashMap::default()));
    // A user-declared top-level class *shadows* any classpath/JDK type of the same simple name
    // (legal Kotlin — the JDK one would need an explicit import). Only a duplicate among the
    // user's own declarations is a conflict, so track which names the user has defined. The dedup
    // key is the package-qualified *internal* name, not the simple name: two classes sharing a
    // simple name in different packages (e.g. a test's root-package `EmptyContinuation` and the
    // injected `helpers.EmptyContinuation`) are distinct declarations, not a conflict.
    let mut user_defined: crate::fx_hash::HashSet<TypeName> = crate::fx_hash::HashSet::default();
    // Bootstrap class/interface identity for the same all-files pass. `ModuleSymbols` cannot exist
    // until this table is complete, but a parenless supertype still needs semantic classification:
    // another-file source base and a classpath base must produce the same `super_internal` shape.
    let mut user_base_classes: crate::fx_hash::HashSet<TypeName> =
        crate::fx_hash::HashSet::default();
    let mut source_aliases: crate::fx_hash::HashSet<TypeName> = crate::fx_hash::HashSet::default();
    // Class-target aliases also participate in the temporary classifier name map. Structural
    // aliases do not, but both sets participate in the same scope selection below.
    let mut classifier_aliases: crate::fx_hash::HashSet<TypeName> =
        crate::fx_hash::HashSet::default();
    if let Some(headers) = compact_headers {
        let actualized = replaced_expects
            .iter()
            .map(|pair| (pair.expect, pair.actual))
            .collect::<HashMap<_, _>>();
        let mut canonical_declarations = HashMap::default();
        for stub in headers
            .stubs
            .iter()
            .filter(|stub| stub.kind == crate::fir::DeclarationKind::Classifier)
        {
            diags.set_file(stub.source.raw());
            let (source_name, internal) = compact_classifier_identity(headers, stub)
                .expect("a compact classifier must retain its lookup name and source package");
            user_defined.insert(internal);
            let canonical = actualized.get(&stub.id).copied().unwrap_or(stub.id);
            if *canonical_declarations.entry(internal).or_insert(canonical) != canonical {
                diags.error(
                    stub.range,
                    format!("conflicting declarations: {source_name}"),
                );
            }
            if !stub.flags.has(crate::fir::DeclarationFlags::INTERFACE)
                && !stub.flags.has(crate::fir::DeclarationFlags::SINGLETON)
            {
                user_base_classes.insert(internal);
            }
            class_names.insert_name(source_name, internal);
        }
        for (source, aliases) in file_type_aliases.iter().enumerate() {
            let package = headers
                .sources
                .get(crate::fir::SourceFileId::from_raw(source as u32))
                .map(|file| file.package)
                .unwrap_or(TypeName::ROOT);
            for (alias, _, target) in aliases {
                source_aliases.insert(crate::types::type_name_child(package, alias));
                if target.name != "<fun>" && !target.name.is_empty() {
                    classifier_aliases.insert(crate::types::type_name_child(package, alias));
                }
            }
        }
    } else {
        for (i, file) in files.iter().enumerate() {
            diags.set_file(i as u32);
            for &d in &file.decls {
                if let Decl::Class(c) = file.decl(d) {
                    let internal = class_internal(file, &c.name);
                    if !user_defined.insert(type_name(&internal)) {
                        diags.error(c.span, format!("conflicting declarations: {}", c.name));
                    }
                    if !c.is_interface() && !c.is_singleton() {
                        user_base_classes.insert(type_name(&internal));
                    }
                    class_names.insert(c.name.clone(), internal.clone());
                }
            }
            let package = source_package_ids[i];
            for (alias, _, target) in &file_type_aliases[i] {
                let identity = crate::types::type_name_child(package, alias);
                source_aliases.insert(identity);
                if target.name != "<fun>" && !target.name.is_empty() {
                    classifier_aliases.insert(identity);
                }
            }
        }
    }
    // A plugin-generated nested classifier binds like a declared one, but it is no source
    // declaration: `user_defined` stays the set of classifiers this module's sources declare.
    let mut bootstrap_declarations = user_defined.clone();
    for generated in generated_classifiers {
        bootstrap_declarations.insert(generated.identity);
        class_names.insert_name(generated.source_name.clone(), generated.identity);
    }
    let bootstrap_symbols = SourceBootstrapSymbols {
        enclosing_names: bootstrap_enclosing_names(&bootstrap_declarations, &source_aliases),
        declarations: bootstrap_declarations,
        aliases: source_aliases,
    };
    // (The library set's `seed` already merged the intrinsic Kotlin built-in → target class mapping,
    // e.g. the ported `JavaToKotlinClassMap`, beneath any classpath/user declarations.)

    // Resolve every referenced simple name through the file's imports — an explicit import, a
    // wildcard/default-import package that actually provides the type, or a dotted FQ. This is Kotlin's
    // import-driven name resolution (there is no global simple-name index): a bare name binds ONLY to a
    // default-import / imported / same-package class, verified to exist via `resolve_type`. Runs BEFORE
    // alias expansion so a user `typealias A = Foo` (Foo a classpath type) finds `Foo` already resolved.
    let imports_by_file = {
        let mut consensus: HashMap<String, Option<TypeName>> = HashMap::default();
        // A classpath `typealias` resolves to its TARGET classifier above. When the target takes a
        // different argument list than the alias declares (`Lens<S, A>` = `PLens<S, S, A, A>`), a use
        // site must substitute into the alias's expansion instead of pasting its arguments onto the
        // target — so record the template under the spelling that named the alias.
        let mut expansion_consensus: HashMap<String, Option<crate::libraries::AliasExpansion>> =
            HashMap::default();
        let source_count = compact_headers.map_or(files.len(), |headers| headers.sources.len());
        let mut imports_by_file = Vec::with_capacity(source_count);
        for file_index in 0..source_count {
            let mut imap: HashMap<String, Vec<String>> = HashMap::default();
            for import in source_imports[file_index]
                .iter()
                .filter(|import| !import.wildcard)
            {
                let path = import.path.replace('.', "/");
                let paths = imap.entry(import.visible_name.clone()).or_default();
                if !paths.contains(&path) {
                    paths.push(path);
                }
            }
            let source = bootstrap_symbols.over(libraries);
            let own = source_package_ids[file_index];
            let explicit_star = source_imports[file_index]
                .iter()
                .filter(|import| import.wildcard)
                .filter_map(
                    |import| match qualifier_path(&import.path, &source, None).ok()? {
                        ResolvedQualifier::Package(package) => Some(package),
                        ResolvedQualifier::Classifier(classifier) => Some(classifier),
                        ResolvedQualifier::Value => None,
                    },
                )
                .collect::<Vec<_>>();
            let kotlin_defaults = super::super::source_package::kotlin_default_packages().to_vec();
            let platform_defaults = platform_default_imports
                .iter()
                .copied()
                .map(|package| super::super::source_package::identity(Some(package)))
                .collect();
            let levels = crate::symbol_resolver::classifier_precedence_levels(&[
                vec![own],
                explicit_star,
                kotlin_defaults,
                platform_defaults,
            ]);
            let mut file_imports = HashMap::default();
            let mut file_expansions: HashMap<String, crate::libraries::AliasExpansion> =
                HashMap::default();
            let mut file_source_aliases = HashMap::default();
            let mut file_unresolved = HashMap::default();
            let mut file_ambiguous = crate::fx_hash::HashSet::default();
            let mut file_classifier_segments = HashMap::default();
            // Candidate simple names: every type referenced in the file (so a WILDCARD import can supply
            // it) plus the explicit-import names themselves.
            let mut names = crate::fx_hash::HashSet::default();
            if let Some(headers) = compact_headers {
                collect_streamed_header_type_names(
                    headers,
                    crate::fir::SourceFileId::from_raw(file_index as u32),
                    &mut names,
                );
            } else {
                collect_file_type_names(&files[file_index], &mut names);
            }
            // An alias template is typed from its declaration file. Its component names (`List` in
            // `typealias F = (List<String>) -> Unit`) must therefore be import-resolved too.
            for (_, _, target) in &file_type_aliases[file_index] {
                collect_typeref_names(target, &mut names);
            }
            names.extend(imap.keys().cloned());
            for name in names {
                // `collect_file_type_names` deliberately combines ordinary `TypeRef` spellings with
                // supertype/delegation fields that the parser stores in JVM-like slash form. Normalize
                // that representation ONCE before selecting any provider: explicit imports,
                // same-package source declarations, module classifiers, and library classifiers must
                // all see the same Kotlin source spelling. Keep `name` unchanged below as the binding
                // key because later consumers query `class_names` with the original AST spelling.
                let source_name = name.replace('/', ".");
                // Imports share syntax but not namespaces: an explicit import of a callable named
                // `Metadata` leaves the default-imported classifier `kotlin.Metadata` visible in a
                // type position (kotlinc 2.4.21). Only an import that names a classifier is a
                // classifier root.
                let explicit_classifiers = crate::resolve::explicit_classifier_selection(
                    &source_name,
                    imap.get(&source_name).map(Vec::as_slice),
                    &source,
                );
                let explicit_classifier = match explicit_classifiers.as_slice() {
                    [selected] => Some(selected),
                    _ => None,
                };
                let (full, unresolved, classifier_segment) = if explicit_classifiers.len() > 1 {
                    // Two imports of distinct classifiers under one name conflict; the import
                    // list reports it and a use of the name is ambiguous.
                    file_ambiguous.insert(name.clone());
                    (None, None, None)
                } else if let Some(selected) = explicit_classifier {
                    (Some(selected.classifier), None, Some(0))
                } else if source_name.contains('.') {
                    let root = source_name.split('.').next().unwrap_or_default();
                    match classifier_from_imports(root, &imap, &levels, &source) {
                        InheritedNestedClassifier::Ambiguous => {
                            (None, Some(UnresolvedSegment::new(root, 0)), None)
                        }
                        scoped_root => {
                            match classifier_path_with_binding_identity(
                                &source_name,
                                &source,
                                scoped_root.found(),
                            ) {
                                Ok((classifier, _, segment)) => {
                                    (Some(classifier), None, Some(segment))
                                }
                                Err(QualifierError::UnresolvedSegment {
                                    name, segment, ..
                                }) => (
                                    None,
                                    Some(UnresolvedSegment::new(name, segment.unwrap_or(0))),
                                    None,
                                ),
                                Err(QualifierError::AmbiguousRoot { name, .. }) => {
                                    (None, Some(UnresolvedSegment::new(name, 0)), None)
                                }
                                Err(QualifierError::NotANameChain { .. }) => {
                                    (None, Some(UnresolvedSegment::new(root, 0)), None)
                                }
                            }
                        }
                    }
                } else {
                    match classifier_from_imports(&source_name, &imap, &levels, &source) {
                        InheritedNestedClassifier::Ambiguous => {
                            file_ambiguous.insert(name.clone());
                            (None, None, None)
                        }
                        selected => {
                            let classifier = selected.found();
                            let unresolved = classifier
                                .is_none()
                                .then(|| UnresolvedSegment::new(source_name.as_str(), 0));
                            let classifier_segment = classifier.map(|_| 0);
                            (classifier, unresolved, classifier_segment)
                        }
                    }
                };
                let full = full.map(|full| libraries.canonical_source_type_name(full));
                if let Some(identity) =
                    full.filter(|identity| bootstrap_symbols.aliases.contains(identity))
                {
                    file_source_aliases.insert(name.clone(), identity);
                }
                // A structural alias has no classifier facet to install in `ClassNames`; its
                // selected template below is the binding. A class-target alias keeps its temporary
                // classifier edge so legacy signature collection and the compact graph agree.
                let full = full.filter(|identity| {
                    !bootstrap_symbols.aliases.contains(identity)
                        || classifier_aliases.contains(identity)
                });
                if let Some(segment) = unresolved {
                    file_unresolved.insert(name.clone(), segment);
                }
                if let Some(segment) = classifier_segment {
                    file_classifier_segments.insert(name.clone(), segment);
                }
                match consensus.get_mut(&name) {
                    Some(previous) if *previous != full => *previous = None,
                    Some(_) => {}
                    None => {
                        consensus.insert(name.clone(), full);
                    }
                }
                // Probe the alias's OWN fully-qualified name the way the classifier itself was
                // resolved: an explicit import is FINAL (a miss does not reopen star imports), a
                // fully-qualified spelling names the alias directly, and star/default levels are
                // consulted in precedence order rather than flattened. Whether the template APPLIES
                // is decided at the use site, against the classifier that actually resolved.
                let expansion = if let Some(selected) = explicit_classifier {
                    Ok(selected.alias.clone())
                } else if source_name.contains('.') {
                    Ok(Some(super::super::source_package::identity(Some(
                        source_name.as_str(),
                    )))
                    .and_then(|identity| libraries.type_alias_expansion(identity)))
                } else {
                    // Alias metadata follows the SAME winning classifier level. A higher-precedence
                    // class/source alias is final even when it has no classpath expansion; never skip
                    // it and borrow a same-named alias template from a lower default import.
                    levels
                        .iter()
                        .find_map(|level| {
                            let candidates = level
                                .packages
                                .iter()
                                .filter_map(|&package| {
                                    let record = source.classifier_symbols(
                                        crate::symbol_source::SymbolNamespace::Package(package),
                                        &source_name,
                                    );
                                    let target = record.classifier_name?;
                                    if level.builtins_only && !record.builtin_classifier {
                                        return None;
                                    }
                                    Some((record.classifier_declaration.clone(), target))
                                })
                                .collect::<Vec<_>>();
                            if candidates.is_empty() {
                                return None;
                            }
                            let mut ordinary = false;
                            let mut selected: Option<crate::libraries::AliasExpansion> = None;
                            for (declaration, target) in candidates {
                                if full != Some(libraries.canonical_source_type_name(target)) {
                                    return Some(Ok(None));
                                }
                                let Some(declaration) = declaration else {
                                    // A selected provider must publish the declaration that supplied
                                    // its classifier facet. Do not recover it from the source spelling.
                                    return Some(Err(()));
                                };
                                let expansion = match declaration {
                                    crate::libraries::ClassifierDeclaration::Ordinary(_) => {
                                        if selected.is_some() {
                                            return Some(Err(()));
                                        }
                                        ordinary = true;
                                        continue;
                                    }
                                    crate::libraries::ClassifierDeclaration::TypeAlias(
                                        expansion,
                                    ) => expansion,
                                };
                                if ordinary {
                                    return Some(Err(()));
                                }
                                match &selected {
                                    None => selected = Some(expansion),
                                    Some(previous) if *previous == expansion => {}
                                    Some(_) => return Some(Err(())),
                                }
                            }
                            Some(Ok(if ordinary { None } else { selected }))
                        })
                        .unwrap_or(Ok(None))
                }
                .map(|expansion| expansion.filter(|expansion| full == Some(expansion.target)));
                let expansion = match expansion {
                    Ok(expansion) => expansion,
                    Err(()) => {
                        file_ambiguous.insert(name.clone());
                        None
                    }
                };
                if let Some(expansion) = expansion {
                    // Module-wide agreement mirrors the classifier `consensus` beside it: a
                    // spelling two files bind to DIFFERENT aliases has no module-level answer, and
                    // each file's own map below still expands it correctly.
                    match expansion_consensus.get_mut(&name) {
                        Some(previous) if previous.as_ref() != Some(&expansion) => *previous = None,
                        Some(_) => {}
                        None => {
                            expansion_consensus.insert(name.clone(), Some(expansion.clone()));
                        }
                    }
                    file_expansions.insert(name.clone(), expansion);
                }
                if let Some(full) = full.filter(|_| !file_ambiguous.contains(&name)) {
                    file_imports.insert(name, full);
                }
            }
            imports_by_file.push((
                file_imports,
                file_expansions,
                file_source_aliases,
                file_unresolved,
                file_ambiguous,
                file_classifier_segments,
            ));
        }
        for (simple, full) in consensus {
            if let Some(full) = full {
                class_names.insert_name(simple.clone(), full);
                if let Some(expansion) = expansion_consensus.remove(&simple).flatten() {
                    class_names.insert_alias_expansion(simple, expansion);
                }
            }
        }
        imports_by_file
    };

    // Expand the input files' USER type aliases into class_names (classpath aliases already resolved
    // through the import pass, via `resolve_type`'s alias redirect).
    // `typealias A = B` where B is a user/classpath/import-resolved class → A resolves to the same internal.
    // `typealias A = Primitive` → A maps to `"__ty/<PrimName>"` (decoded in ty_of_ref).
    // `typealias A = java.lang.Foo` → A resolves to the JVM internal name `java/lang/Foo`.
    // Multiple passes handle chains: A = B, B = C.
    // Keep the exact alias declaration and declaring file beside each spelling until both
    // file visibility and the selected declaration have been checked.
    let mut alias_entries = Vec::new();
    // so the alias's qualified identity is captured alongside, for `Type.abbreviated_type`.
    let mut source_alias_identities: Vec<(String, TypeName)> = Vec::new();
    for file_index in 0..source_packages.len() {
        let alias_package = &source_packages[file_index];
        for (alias, _, target) in &file_type_aliases[file_index] {
            // A function-type alias has no classifier to fold into this map. Every alias template
            // is recorded by `seed_source_alias_expansions` after each file's names exist.
            if target.name == "<fun>" || target.name.is_empty() {
                continue;
            }
            let identity = crate::types::type_name_child(source_package_ids[file_index], alias);
            alias_entries.push(SourceAliasTarget {
                spelling: alias.clone(),
                identity,
                target: target.name.clone(),
                file: file_index,
            });
            // A FULLY QUALIFIED spelling (`app.Cargo`) reaches name resolution intact — the parse
            // seam expands only simple spellings — and qualified resolution answers it with the
            // alias's OWN declaration, because an alias declaration is a name a package contains.
            // That is right for resolving the name and wrong for the type it denotes: an alias is a
            // resolution edge, not a classifier, so the dotted spelling has to expand to the target
            // exactly as the bare one does. Without this the emitted descriptor named `app/Cargo`,
            // a class nothing declares or emits.
            if !alias_package.is_empty() {
                alias_entries.push(SourceAliasTarget {
                    spelling: format!("{alias_package}.{alias}"),
                    identity,
                    target: target.name.clone(),
                    file: file_index,
                });
            }
        }
        // Identities come from `type_alias_fun`, not `type_aliases`: the latter records only aliases
        // with a CLASSIFIER target, so a function-type alias (`typealias Handler<T> = (T) -> String`,
        // whose target has no class name) is absent from it — and it abbreviates like any other.
        let package = &source_packages[file_index];
        let package_name = source_package_ids[file_index];
        for (alias, _, _) in &file_type_aliases[file_index] {
            let identity = crate::types::type_name_child(package_name, alias);
            source_alias_identities.push((alias.clone(), identity));
            // A use site may spell the alias fully qualified (`app.Cargo`); kotlinc abbreviates it
            // identically, so the dotted spelling resolves to the same declaration.
            if !package.is_empty() {
                source_alias_identities.push((format!("{package}.{alias}"), identity));
            }
        }
    }
    for (spelling, identity) in &source_alias_identities {
        class_names.insert_source_alias_identity(spelling.clone(), *identity);
    }
    let fragments = crate::source::SourceFragments::new(files.iter().map(|file| file.fragment));
    let visible_aliases = |from: Option<usize>, selected: Option<&HashMap<String, TypeName>>| {
        alias_entries
            .iter()
            .filter(|entry| {
                let visible = match from {
                    Some(from) => fragments.sees(Some(from as u32), Some(entry.file as u32), None),
                    None => (0..source_packages.len()).all(|from| {
                        fragments.sees(Some(from as u32), Some(entry.file as u32), None)
                    }),
                };
                visible
                    && selected.is_none_or(|selected| {
                        selected.get(&entry.spelling) == Some(&entry.identity)
                    })
            })
            .map(|entry| {
                (
                    entry.spelling.clone(),
                    (entry.identity, entry.target.clone()),
                )
            })
            .collect::<HashMap<_, _>>()
    };
    let shared_aliases = visible_aliases(None, None);
    expand_type_aliases(&mut class_names, &shared_aliases, None);
    let class_names = class_names.into_shared();
    let mut selected_source_aliases = Vec::with_capacity(imports_by_file.len());
    let mut file_class_names: Vec<ClassNames> = imports_by_file
        .into_iter()
        .enumerate()
        .map(
            |(
                file_index,
                (imports, expansions, source_aliases, unresolved, ambiguous, classifier_segments),
            )| {
                let mut names = class_names.clone();
                for (simple, full) in imports {
                    names.insert_name(simple, full);
                }
                // Alias templates are per FILE: two files may import different aliases under the same
                // spelling, and each must expand through its own.
                for (simple, expansion) in expansions {
                    names.insert_alias_expansion(simple, expansion);
                }
                for (spelling, segment) in unresolved {
                    names.insert_unresolved_segment(spelling, segment);
                }
                for spelling in ambiguous {
                    names.mark_ambiguous(spelling);
                }
                for (spelling, segment) in classifier_segments {
                    names.insert_classifier_segment(spelling, segment);
                }
                let aliases = visible_aliases(Some(file_index), Some(&source_aliases));
                expand_type_aliases(&mut names, &aliases, Some(&source_aliases));
                selected_source_aliases.push(source_aliases);
                names
            },
        )
        .collect();
    let aliases = SourceAliases {
        file_type_aliases: file_type_aliases.clone(),
        source_package_ids: source_package_ids.clone(),
        selected: selected_source_aliases,
    };
    seed_source_alias_expansions(&mut file_class_names, &aliases);
    SourceTypeUniverse {
        file_type_aliases,
        aliases,
        source_packages,
        source_package_ids,
        source_imports,
        class_names,
        file_class_names,
        user_defined,
        user_base_classes,
        bootstrap_symbols,
    }
}

/// The owned inventory of [`SourceAliasModule`].
pub(in crate::resolve) struct SourceAliases {
    file_type_aliases: Vec<Vec<(String, Vec<String>, TypeRef)>>,
    source_package_ids: Vec<TypeName>,
    selected: Vec<HashMap<String, TypeName>>,
}

/// Selected aliases visible while their templates are typed and then published.
struct SourceAliasModule<'a> {
    file_type_aliases: &'a [Vec<(String, Vec<String>, TypeRef)>],
    source_package_ids: &'a [TypeName],
    selected: &'a [HashMap<String, TypeName>],
}

pub(in crate::resolve) enum SourceAliasSeed {
    Ready(crate::libraries::AliasExpansion),
    /// The target names another alias that is not seeded yet.
    Wait,
    /// The target cannot form a semantic alias expansion.
    Skip,
}

/// The identity a selected alias publishes. Top-level and nested aliases share one expansion; only
/// the declaring container differs.
pub(in crate::resolve) struct SourceAliasDeclaration {
    pub(in crate::resolve) identity: TypeName,
    pub(in crate::resolve) declaration_name: crate::types::ClassifierDeclarationName,
}

/// One source alias occurrence, before per-file visibility and identity selection.
struct SourceAliasTarget {
    spelling: String,
    identity: TypeName,
    target: String,
    file: usize,
}

/// Record source-alias templates before signature collection types their use sites.
///
/// Pass 1 types declared signatures before `source_alias_expansions` exists. A name edge only knows
/// the target classifier, so attaching the alias's use-site arguments to that classifier loses any
/// duplicated, fixed, or projected arguments in the right-hand side. Type each template from its
/// declaring file and install it only under spellings whose ordinary scope lookup selected that
/// exact alias declaration.
fn expand_type_aliases(
    class_names: &mut ClassNames,
    aliases: &HashMap<String, (TypeName, String)>,
    selected: Option<&HashMap<String, TypeName>>,
) {
    for _ in 0..8 {
        let mut changed = false;
        for (alias, (identity, target)) in aliases {
            if selected.is_some_and(|selected| selected.get(alias) != Some(identity)) {
                continue;
            }
            let resolved = if let Some(internal) = class_names.get(target) {
                Some(internal)
            } else if Ty::from_name(target).is_some() {
                Some(crate::types::type_name(&format!("__ty/{target}")))
            } else if target.contains('/') {
                Some(crate::types::type_name(target))
            } else if target.contains('.') {
                Some(crate::types::type_name(&target.replace('.', "/")))
            } else {
                None
            };
            if let Some(internal) = resolved {
                // Normalize only the source alias already selected by this file. Equality of
                // expanded targets does not authenticate a different alias declaration.
                changed |= class_names.get(alias) != Some(internal);
                class_names.insert_name(alias.clone(), internal);
                class_names.insert_source_alias_identity(alias.clone(), *identity);
            }
        }
        if !changed {
            break;
        }
    }
}

/// A typealias declared in a classifier. Its expansion shares the nested-alias fixpoint.
struct NestedSourceAlias {
    owner: TypeName,
    name: String,
    formals: Vec<String>,
    target: TypeRef,
}

pub(super) fn seed_source_alias_expansions(
    file_class_names: &mut [ClassNames],
    aliases: &SourceAliases,
) {
    let file_type_aliases = aliases.file_type_aliases.as_slice();
    let source_package_ids = aliases.source_package_ids.as_slice();
    let module = SourceAliasModule {
        file_type_aliases,
        source_package_ids,
        selected: &aliases.selected,
    };
    let mut seeded: Vec<Vec<Option<crate::libraries::AliasExpansion>>> = file_type_aliases
        .iter()
        .map(|aliases| vec![None; aliases.len()])
        .collect();
    let mut skipped: Vec<Vec<bool>> = file_type_aliases
        .iter()
        .map(|aliases| vec![false; aliases.len()])
        .collect();
    loop {
        let mut progressed = false;
        for file_index in 0..file_type_aliases.len() {
            let mut names = file_class_names[file_index].clone();
            module.install_selected(&mut names, file_index, &seeded);
            for alias_index in 0..file_type_aliases[file_index].len() {
                if seeded[file_index][alias_index].is_some() || skipped[file_index][alias_index] {
                    continue;
                }
                let (alias, formals, target) = &file_type_aliases[file_index][alias_index];
                let waits = reference_waits_for_alias(target, &mut |name| {
                    module.target_waits_for_alias(file_index, name, &seeded, &skipped)
                });
                // Until a referenced alias is seeded, its name binds only a placeholder
                // classifier, which the template would keep.
                if waits {
                    continue;
                }
                let package = source_package_ids[file_index];
                match source_alias_expansion(
                    &names,
                    formals,
                    target,
                    SourceAliasDeclaration {
                        identity: crate::types::type_name_child(package, alias),
                        declaration_name: crate::types::ClassifierDeclarationName::TopLevel {
                            package,
                            name: alias.as_str().into(),
                        },
                    },
                ) {
                    SourceAliasSeed::Ready(expansion) => {
                        seeded[file_index][alias_index] = Some(expansion);
                        progressed = true;
                        // The next alias in this file resolves against the expansions just
                        // seeded. Readiness and `ty_of_ref` share this snapshot.
                        module.install_selected(&mut names, file_index, &seeded);
                    }
                    SourceAliasSeed::Skip => skipped[file_index][alias_index] = true,
                    SourceAliasSeed::Wait => {}
                }
            }
        }
        if !progressed {
            break;
        }
    }
    for (file_index, class_names) in file_class_names.iter_mut().enumerate() {
        module.install_selected(class_names, file_index, &seeded);
    }
}

impl SourceAliasModule<'_> {
    fn target_waits_for_alias(
        &self,
        file_index: usize,
        target_name: &str,
        seeded: &[Vec<Option<crate::libraries::AliasExpansion>>],
        skipped: &[Vec<bool>],
    ) -> bool {
        let Some(&identity) = self.selected[file_index].get(target_name) else {
            return false;
        };
        self.alias_position(identity)
            .is_some_and(|(decl_file, index)| {
                seeded[decl_file][index].is_none() && !skipped[decl_file][index]
            })
    }

    fn alias_position(&self, identity: TypeName) -> Option<(usize, usize)> {
        self.file_type_aliases
            .iter()
            .enumerate()
            .find_map(|(file, aliases)| {
                aliases
                    .iter()
                    .enumerate()
                    .find_map(|(index, (name, _, _))| {
                        (crate::types::type_name_child(self.source_package_ids[file], name)
                            == identity)
                            .then_some((file, index))
                    })
            })
    }

    /// Install only the declaration identity already selected by the file's ordinary classifier
    /// lookup. A lower imported alias must not become a template for a same-package class merely
    /// because both denote the same target classifier.
    fn install_selected(
        &self,
        names: &mut ClassNames,
        file_index: usize,
        seeded: &[Vec<Option<crate::libraries::AliasExpansion>>],
    ) {
        for (spelling, &identity) in &self.selected[file_index] {
            let Some((decl_file, index)) = self.alias_position(identity) else {
                continue;
            };
            if let Some(expansion) = &seeded[decl_file][index] {
                names.insert_alias_expansion(spelling.clone(), expansion.clone());
            }
        }
    }
}

/// Whether any alias named by `target` is still unseeded. The head name and every nested part
/// — the result, arguments, function components, and qualifier arguments — share this walk.
/// `name_waits` is the caller's notion of a name that has not been installed yet.
pub(in crate::resolve) fn reference_waits_for_alias(
    target: &TypeRef,
    name_waits: &mut impl FnMut(&str) -> bool,
) -> bool {
    if name_waits(&target.name) {
        return true;
    }
    target
        .fun_params
        .iter()
        .any(|component| reference_waits_for_alias(component, name_waits))
        || target
            .arg
            .as_deref()
            .is_some_and(|component| reference_waits_for_alias(component, name_waits))
        || target
            .targs
            .iter()
            .any(|component| reference_waits_for_alias(component, name_waits))
        || target.qualifier_arguments.iter().any(|segment| {
            segment
                .arguments
                .iter()
                .any(|component| reference_waits_for_alias(component, name_waits))
        })
}

pub(in crate::resolve) fn source_alias_expansion(
    names: &ClassNames,
    formals: &[String],
    target: &TypeRef,
    declaration: SourceAliasDeclaration,
) -> SourceAliasSeed {
    let function_syntax = target.name == "<fun>" || !target.fun_params.is_empty();
    let chained = names.alias_expansion(&target.name).is_some();
    if !function_syntax
        && !chained
        && names.get_class(&target.name).is_none()
        && Ty::from_name(&target.name).is_none()
    {
        return unresolved_alias_seed(declaration, formals);
    }
    let mut diags = DiagSink::new();
    let symbolic = TParams::symbolic_from_decl_with(formals, &[], &|_| None);
    let expansion = ty_of_ref(target, names, &symbolic, &mut diags);
    if expansion.mentions_error() {
        // A target that is already an unresolved alias has its error expansion. This alias is
        // unresolved too, through the same record. A component that this snapshot has not
        // installed yet is still waiting. A function alias whose components are not waiting is
        // unresolved as well: the missing classifier does not appear on a later pass.
        let target_is_unresolved = names
            .alias_expansion(&target.name)
            .is_some_and(|alias| alias.expansion.mentions_error());
        return if target_is_unresolved || !chained {
            unresolved_alias_seed(declaration, formals)
        } else {
            SourceAliasSeed::Wait
        };
    }
    let Some(target_classifier) = crate::libraries::type_alias_target_classifier(expansion) else {
        return SourceAliasSeed::Skip;
    };
    SourceAliasSeed::Ready(crate::libraries::AliasExpansion {
        identity: declaration.identity,
        declaration_name: Some(std::sync::Arc::new(declaration.declaration_name)),
        target: target_classifier,
        formals: formals.to_vec(),
        expansion,
        expansion_spelling: Spelled::default(),
    })
}

/// An unresolved right-hand side is still a seeded expansion: the alias's own identity, its
/// declared formals, and [`Ty::Error`](crate::types::Ty::Error). Callers install that `Ready`
/// template through the same path as a resolved alias.
fn unresolved_alias_seed(
    declaration: SourceAliasDeclaration,
    formals: &[String],
) -> SourceAliasSeed {
    SourceAliasSeed::Ready(unresolved_alias_expansion(
        declaration.identity,
        declaration.declaration_name,
        formals,
    ))
}

fn nested_source_aliases(files: &[File]) -> Vec<Vec<NestedSourceAlias>> {
    files
        .iter()
        .map(|file| {
            let mut aliases = Vec::new();
            for &declaration in &file.decls {
                let Decl::Class(class) = file.decl(declaration) else {
                    continue;
                };
                if class.type_aliases.is_empty() {
                    continue;
                }
                // The owner is the declaration's own identity in its file's package; a simple-name
                // lookup in the module-wide inventory would take another package's `Host`.
                let owner = type_name(&class_internal(file, &class.name));
                for alias in &class.type_aliases {
                    aliases.push(NestedSourceAlias {
                        owner,
                        name: alias.name.clone(),
                        formals: alias.type_params.clone(),
                        target: alias.target.clone(),
                    });
                }
            }
            aliases
        })
        .collect()
}

/// Seed nested alias expansions once supertypes are known.
///
/// The classifier scope is [`install_nested_alias_classifier_scope`]: the static rung supplies
/// own and companion classifiers, and inherited nested classifiers use the body-scope
/// installation. A sibling alias that is not seeded yet stays unresolved for this pass, so a
/// same-named top-level class is not installed in its place.
pub(in crate::resolve) fn seed_nested_alias_expansions(
    files: &[File],
    file_class_names: &mut [ClassNames],
    inheritance: &InheritedNestedClassifiers<'_>,
) {
    let nested_aliases = nested_source_aliases(files);
    let mut nested_seeded: Vec<Vec<Option<crate::libraries::AliasExpansion>>> = nested_aliases
        .iter()
        .map(|aliases| vec![None; aliases.len()])
        .collect();
    let mut nested_skipped: Vec<Vec<bool>> = nested_aliases
        .iter()
        .map(|aliases| vec![false; aliases.len()])
        .collect();
    loop {
        let mut progressed = false;
        for (file_index, file) in files.iter().enumerate() {
            let nested = &nested_aliases[file_index];
            for alias_index in 0..nested.len() {
                if nested_seeded[file_index][alias_index].is_some()
                    || nested_skipped[file_index][alias_index]
                {
                    continue;
                }
                let owner = nested[alias_index].owner;
                let target = nested[alias_index].target.clone();
                let mut blocked = false;
                let waits = reference_waits_for_alias(&target, &mut |name| {
                    let mut current = Some(owner);
                    while let Some(candidate) = current {
                        if let Some((index, _)) =
                            nested.iter().enumerate().find(|(index, other)| {
                                *index != alias_index
                                    && other.owner == candidate
                                    && other.name == name
                            })
                        {
                            if nested_seeded[file_index][index].is_none()
                                && !nested_skipped[file_index][index]
                            {
                                return true;
                            }
                            if nested_skipped[file_index][index] {
                                blocked = true;
                            }
                            return false;
                        }
                        current = candidate.nested_owner();
                    }
                    false
                });
                if waits {
                    continue;
                }
                if blocked {
                    nested_skipped[file_index][alias_index] = true;
                    continue;
                }
                let mut scope_names = file_class_names[file_index].clone();
                for expansion in nested_seeded[file_index].iter().flatten() {
                    scope_names.record_alias_expansion(expansion.clone());
                }
                install_nested_alias_classifier_scope(
                    &mut scope_names,
                    file,
                    owner,
                    &target,
                    inheritance,
                );
                let alias = &nested[alias_index];
                match source_alias_expansion(
                    &scope_names,
                    &alias.formals,
                    &alias.target,
                    SourceAliasDeclaration {
                        identity: crate::types::type_name_child(alias.owner, &alias.name),
                        declaration_name: crate::types::ClassifierDeclarationName::Nested {
                            owner: alias.owner,
                            name: alias.name.as_str().into(),
                        },
                    },
                ) {
                    SourceAliasSeed::Ready(expansion) => {
                        nested_seeded[file_index][alias_index] = Some(expansion);
                        progressed = true;
                    }
                    SourceAliasSeed::Skip => nested_skipped[file_index][alias_index] = true,
                    SourceAliasSeed::Wait => {}
                }
            }
        }
        if !progressed {
            break;
        }
    }
    for (names, seeded) in file_class_names.iter_mut().zip(&nested_seeded) {
        for expansion in seeded.iter().flatten() {
            names.record_alias_expansion(expansion.clone());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{bootstrap_enclosing_names, BootstrapSymbolSource};
    use crate::symbol_source::SymbolSource;
    use crate::types::{type_name, TypeName};

    #[test]
    fn a_bootstrap_package_exists_exactly_when_it_encloses_a_source_declaration_or_alias() {
        let declarations = [
            type_name("app/model/Order"),
            type_name("app/model/Order$Line"),
        ]
        .into_iter()
        .collect();
        let aliases = [type_name("app/alias/Id")].into_iter().collect();
        let enclosing_names = bootstrap_enclosing_names(&declarations, &aliases);
        let source = BootstrapSymbolSource {
            declarations: &declarations,
            aliases: &aliases,
            enclosing_names: &enclosing_names,
            libraries: &crate::libraries::EmptySymbolSource,
        };
        let app = type_name("app");
        assert!(source.package_exists(TypeName::ROOT, "app"));
        assert!(source.package_exists(app, "model"));
        assert!(source.package_exists(app, "alias"));
        // A declaration is not a package of itself, and an unrelated name is none.
        assert!(!source.package_exists(type_name("app/alias"), "Id"));
        assert!(!source.package_exists(app, "service"));
        assert!(!source.package_exists(TypeName::ROOT, "missing"));
    }
}
