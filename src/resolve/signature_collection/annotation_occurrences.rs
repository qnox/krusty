//! Binding of annotation references written on declarations.
//!
//! An annotation is resolved once, through the ordinary scope and import rules, and recorded
//! against the occurrence's source span. Signature projection then reads the bound identity by
//! stable declaration; no later phase recovers an annotation from its spelling.

use super::*;

pub(in crate::resolve) fn resolved_annotation_identities(
    annotations: &[AnnotationRef],
    class_names: &ClassNames,
) -> Vec<TypeName> {
    annotations
        .iter()
        .filter_map(|annotation| class_names.get_class(&annotation.name))
        .collect()
}

pub(in crate::resolve) fn resolved_header_annotation_identities(
    annotations: &[TypeRef],
    class_names: &ClassNames,
) -> Vec<TypeName> {
    annotations
        .iter()
        .filter_map(|annotation| class_names.classifier_binding(&annotation.name).ok())
        .collect()
}

/// One compact declaration's annotation identities, consumed from the bindings annotation
/// resolution already selected. Signature projection never re-enters classifier lookup for a
/// declaration that has a stable identity.
pub(in crate::resolve) fn compact_declaration_annotation_identities(
    headers: &crate::fir::StreamedHeaderModule,
    declaration: Option<crate::fir::DeclarationId>,
    bindings: &BoundAnnotations,
) -> Vec<TypeName> {
    streamed_resolved_declaration_annotations(
        headers,
        declaration.expect("a compact source declaration has a stable declaration"),
        bindings,
    )
}

/// The same identities for a declaration that may also arrive through the non-streamed path used
/// for dependency modules, which still reads the source spelling. `source` is evaluated only on
/// that path, so the compact path pays no source lookup.
pub(in crate::resolve) fn declaration_annotation_identities(
    compact_headers: Option<&crate::fir::StreamedHeaderModule>,
    declaration: Option<crate::fir::DeclarationId>,
    bindings: &BoundAnnotations,
    source: impl FnOnce() -> Vec<TypeName>,
) -> Vec<TypeName> {
    match compact_headers {
        Some(headers) => compact_declaration_annotation_identities(headers, declaration, bindings),
        None => source(),
    }
}

/// Bind declaration type-parameter annotations in the exact classifier scope already built for
/// their owning signature. Source spelling is lookup input once; Pass 1 temporarily associates the
/// result with the occurrence, then projects declaration-owned facts to stable identities.
pub(in crate::resolve) struct DeclarationAnnotationResolution<'a> {
    pub(in crate::resolve) file_index: u32,
    pub(in crate::resolve) attempted: &'a mut crate::fx_hash::HashSet<(u32, u32, u32)>,
}

pub(in crate::resolve) fn resolve_declaration_type_parameter_annotations(
    file: &File,
    declaration_start: u32,
    class_names: &ClassNames,
    resolved: &mut BoundAnnotations,
    resolution: &mut DeclarationAnnotationResolution<'_>,
    diags: &mut DiagSink,
) {
    let Some(parameters) = file
        .declaration_type_parameter_annotations
        .get(&declaration_start)
    else {
        return;
    };
    for annotation in parameters
        .iter()
        .flat_map(|parameter| &parameter.annotations)
    {
        let key = (
            resolution.file_index,
            annotation.span.lo,
            annotation.span.hi,
        );
        if !resolution.attempted.insert(key) {
            continue;
        }
        let Some(identity) = class_names.annotation_binding(&annotation.name) else {
            let report = crate::diagnostic_wording::unresolved_reference(&annotation.name);
            diags.report_error(annotation.span, report);
            continue;
        };
        let previous = resolved.insert(key, identity);
        debug_assert!(
            previous.is_none_or(|previous| previous == identity),
            "annotation occurrence {key:?} was rebound from {previous:?} to {identity:?}"
        );
    }
}

/// Add direct nested classifiers from the supplied lexical owners. Owners carry lexical-precedence
/// ranks (nearest is lowest); one arena scan therefore handles ordinary nested classes, inherited
/// lexical owners, and enum-entry anonymous subclass scopes without origin-specific name probing.
///
/// Each owner's companion object contributes its own static classifier scope directly after the
/// owner's (kotlinc's `companionStaticScope` tower element): `Edge` declared in `companion object`
/// is visible unqualified in the containing class, and an owner's own `Edge` shadows it.
///
/// `identities` are the semantic identities of the file's parser declarations. A member class of a
/// body-local or anonymous classifier has one that no source path spells.
pub(in crate::resolve) fn extend_lexical_nested_classifier_names(
    file: &File,
    identities: Option<&HashMap<DeclId, TypeName>>,
    lexical_owner_ranks: &HashMap<TypeName, usize>,
    class_names: &mut ClassNames,
) {
    extend_static_rung_classifier_names(file, identities, lexical_owner_ranks, None, class_names);
}

/// [`extend_lexical_nested_classifier_names`] for the header of `header_owner`, which contributes
/// no rung even when it is the companion of an enclosing owner: `companion object : Base<Edge>() {
/// class Edge }` does not see its own `Edge`.
pub(in crate::resolve) fn extend_header_lexical_nested_classifier_names(
    file: &File,
    identities: Option<&HashMap<DeclId, TypeName>>,
    (lexical_owner_ranks, header_owner): (&HashMap<TypeName, usize>, TypeName),
    class_names: &mut ClassNames,
) {
    extend_static_rung_classifier_names(
        file,
        identities,
        lexical_owner_ranks,
        Some(header_owner),
        class_names,
    );
}

/// Classifiers visible while a nested typealias's right-hand side is typed.
///
/// Direct nested classifiers, including each owner's companion, come from
/// [`extend_lexical_nested_classifier_names`]. The owner chain only supplies that function's
/// ranks (nearest is lowest). Inherited nested classifiers use [`InheritedNestedClassifiers`],
/// the same installation as the classifier body: enclosing inheritors first, then the owner's
/// own, then the static rung so an own or companion classifier shadows an inherited one.
pub(in crate::resolve) fn install_nested_alias_classifier_scope(
    names: &mut ClassNames,
    file: &File,
    owner: TypeName,
    target: &TypeRef,
    inheritance: &InheritedNestedClassifiers<'_>,
) {
    let mut referenced = crate::fx_hash::HashSet::default();
    collect_typeref_names(target, &mut referenced);
    let mut chain = Vec::new();
    let mut current = Some(owner);
    while let Some(name) = current {
        chain.push(name);
        current = name.nested_owner();
    }
    if chain.len() > 1 {
        inheritance.extend(names, &referenced, &chain[1..], false);
    }
    inheritance.extend(names, &referenced, std::slice::from_ref(&owner), false);
    let ranks = chain
        .into_iter()
        .enumerate()
        .map(|(rank, name)| (name, rank))
        .collect::<HashMap<_, _>>();
    extend_lexical_nested_classifier_names(file, None, &ranks, names);
}

fn extend_static_rung_classifier_names(
    file: &File,
    identities: Option<&HashMap<DeclId, TypeName>>,
    lexical_owner_ranks: &HashMap<TypeName, usize>,
    header_owner: Option<TypeName>,
    class_names: &mut ClassNames,
) {
    let identity = |declaration: DeclId| identities?.get(&declaration).copied();
    let declaration_internal = |declaration: DeclId, class: &ClassDecl| {
        identity(declaration)
            .or_else(|| class_names.get(&class.name))
            .unwrap_or_else(|| type_name(&class_internal(file, &class.name)))
    };
    let mut static_rungs = lexical_owner_ranks
        .iter()
        .map(|(&owner, &rank)| (owner, 2 * rank))
        .collect::<HashMap<_, _>>();
    for &declaration in &file.decls {
        let Decl::Class(class) = file.decl(declaration) else {
            continue;
        };
        let Some(&rank) = lexical_owner_ranks.get(&declaration_internal(declaration, class)) else {
            continue;
        };
        let Some(companion_declaration) = class.companion else {
            continue;
        };
        let Decl::Class(companion) = file.decl(companion_declaration) else {
            continue;
        };
        // A companion that is itself a lexical owner keeps its own (nearer) rank.
        let companion = declaration_internal(companion_declaration, companion);
        if Some(companion) == header_owner || lexical_owner_ranks.contains_key(&companion) {
            continue;
        }
        static_rungs.insert(companion, 2 * rank + 1);
    }
    let mut lexical_nested = HashMap::<String, (usize, TypeName)>::default();
    for &declaration in &file.decls {
        let Decl::Class(nested) = file.decl(declaration) else {
            continue;
        };
        // An entry's body is named by its entry, a value, never by a classifier name.
        if file.enum_entry_classes.contains(&declaration) {
            continue;
        }
        let Some((owner, simple)) = nested.name.rsplit_once('.') else {
            continue;
        };
        let owner = identity(declaration)
            .and_then(TypeName::nested_owner)
            .unwrap_or_else(|| type_name(&class_internal(file, owner)));
        let Some(&rank) = static_rungs.get(&owner) else {
            continue;
        };
        let internal = declaration_internal(declaration, nested);
        match lexical_nested.entry(simple.to_string()) {
            std::collections::hash_map::Entry::Vacant(entry) => {
                entry.insert((rank, internal));
            }
            std::collections::hash_map::Entry::Occupied(mut entry) if rank < entry.get().0 => {
                entry.insert((rank, internal));
            }
            std::collections::hash_map::Entry::Occupied(_) => {}
        }
    }
    for (simple, (_, internal)) in &lexical_nested {
        class_names.insert_name(simple.clone(), *internal);
    }
    install_lexical_type_aliases(
        file,
        &static_rungs,
        header_owner,
        &lexical_nested,
        class_names,
    );
}

/// Install nested alias expansions already seeded for this file.
///
/// `seed_source_alias_expansions` types the templates, including an alias that names a sibling
/// alias declared later. A same-named top-level class stays in the file map and must not settle
/// the nested alias early. This only ranks the seeded templates into the lexical scope: a nearer
/// rung wins a shared spelling, and a nested class on an equal or nearer rung keeps its spelling.
/// A failed right-hand side is a `Ready` expansion whose type is an error, installed here with
/// the others.
fn install_lexical_type_aliases(
    file: &File,
    static_rungs: &HashMap<TypeName, usize>,
    header_owner: Option<TypeName>,
    nested_classes: &HashMap<String, (usize, TypeName)>,
    class_names: &mut ClassNames,
) {
    let declaration_internal = |class: &ClassDecl| {
        class_names
            .get(&class.name)
            .unwrap_or_else(|| type_name(&class_internal(file, &class.name)))
    };
    let mut aliases = Vec::new();
    for &declaration in &file.decls {
        let Decl::Class(class) = file.decl(declaration) else {
            continue;
        };
        if class.type_aliases.is_empty() {
            continue;
        }
        let owner = declaration_internal(class);
        let Some(&rank) = static_rungs.get(&owner) else {
            continue;
        };
        if Some(owner) == header_owner {
            continue;
        }
        for alias in &class.type_aliases {
            aliases.push((rank, owner, alias));
        }
    }
    aliases.sort_by_key(|(rank, _, alias)| (*rank, alias.span.lo));
    let mut installed = HashMap::<String, usize>::default();
    for (rank, owner, alias) in aliases {
        if installed
            .get(&alias.name)
            .is_some_and(|installed_rank| *installed_rank <= rank)
        {
            continue;
        }
        if nested_classes
            .get(&alias.name)
            .is_some_and(|(class_rank, _)| *class_rank <= rank)
        {
            continue;
        }
        let identity = crate::types::type_name_child(owner, &alias.name);
        let Some(expansion) = class_names.alias_expansion_by_identity(identity).cloned() else {
            continue;
        };
        class_names.insert_name(alias.name.clone(), expansion.target);
        class_names.insert_source_alias_identity(alias.name.clone(), expansion.identity);
        class_names.insert_alias_expansion(alias.name.clone(), expansion);
        installed.insert(alias.name.clone(), rank);
    }
}

/// Bind annotation occurrences written in one class body's lexical classifier scope. Annotation
/// references are also retained in `detached_type_refs`, but rebinding a member annotation later
/// from file scope loses own/inherited nested classifiers. The smallest enclosing class owns the
/// occurrence; nested declarations will bind their own bodies when their header is visited.
pub(in crate::resolve) fn resolve_class_body_annotation_references(
    file: &File,
    declaration: DeclId,
    class: &ClassDecl,
    class_names: &ClassNames,
    file_index: u32,
    resolved: &mut BoundAnnotations,
) {
    let declaration_type_parameter_annotations = file
        .declaration_type_parameter_annotations
        .values()
        .flatten()
        .flat_map(|parameter| {
            parameter
                .annotations
                .iter()
                .map(|annotation| annotation.span)
        })
        .collect::<crate::fx_hash::HashSet<_>>();
    for reference in &file.detached_type_refs {
        if reference.span.lo < class.span.lo || reference.span.hi > class.span.hi {
            continue;
        }
        // These occurrences belong to the declaration inventory below, which has the exact
        // function/local/enum-entry lexical scope. The broad class-body walk must never pre-bind
        // them through an enclosing classifier rung.
        if declaration_type_parameter_annotations.contains(&reference.span) {
            continue;
        }
        let belongs_to_nested = file.decls.iter().copied().any(|candidate| {
            if candidate == declaration {
                return false;
            }
            let Decl::Class(candidate) = file.decl(candidate) else {
                return false;
            };
            candidate.span.lo >= class.span.lo
                && candidate.span.hi <= class.span.hi
                && reference.span.lo >= candidate.span.lo
                && reference.span.hi <= candidate.span.hi
        });
        if belongs_to_nested {
            continue;
        }
        if let Some(identity) = class_names.annotation_binding(&reference.name) {
            resolved.insert((file_index, reference.span.lo, reference.span.hi), identity);
        }
    }
}

fn enum_entry_expression_roots<'a>(
    file: &'a File,
    entry: &'a crate::ast::AstEnumEntry,
) -> impl Iterator<Item = ExprId> + 'a {
    entry
        .annotation_args
        .iter()
        .flatten()
        .copied()
        .chain(entry.args.iter().copied())
        .chain(
            file.enum_entry_methods(entry)
                .iter()
                .flat_map(fun_expression_roots),
        )
        .chain(
            file.enum_entry_properties(entry)
                .iter()
                .flat_map(property_expression_roots),
        )
        .chain(
            file.enum_entry_init_order(entry)
                .iter()
                .filter_map(|step| match step {
                    ClassInit::Block(body) => Some(*body),
                    ClassInit::PropInit(_) => None,
                }),
        )
}

/// Resolve every local function reachable below the supplied expression roots. Local classes are
/// deliberately skipped here: parser normalization hoists them into `File::decls`, where the class
/// inventory runs with that declaration's own lexical classifier scope. The iterative walk keeps this
/// ownership pass bounded by arena size rather than expression nesting depth.
pub(in crate::resolve) fn resolve_local_type_parameter_annotation_inventory(
    file: &File,
    roots: impl IntoIterator<Item = ExprId>,
    class_names: &ClassNames,
    resolved: &mut BoundAnnotations,
    resolution: &mut DeclarationAnnotationResolution<'_>,
    diags: &mut DiagSink,
) {
    let mut expressions = roots.into_iter().collect::<Vec<_>>();
    let mut seen_expressions = crate::fx_hash::HashSet::default();
    let mut seen_statements = crate::fx_hash::HashSet::default();
    while let Some(expression) = expressions.pop() {
        if !seen_expressions.insert(expression) {
            continue;
        }
        let mut children = Vec::new();
        let mut statements = Vec::new();
        file.any_child_expr(
            expression,
            &mut |child| {
                children.push(child);
                false
            },
            &mut |statement| {
                statements.push(statement);
                false
            },
        );
        expressions.extend(children);
        for statement in statements {
            if !seen_statements.insert(statement) {
                continue;
            }
            match file.stmt(statement) {
                Stmt::LocalFun(function) => {
                    resolve_declaration_type_parameter_annotations(
                        file,
                        function.signature_span.lo,
                        class_names,
                        resolved,
                        resolution,
                        diags,
                    );
                    file.any_fun_expr(function, &mut |root| {
                        expressions.push(root);
                        false
                    });
                }
                // Hoisted declarations receive their own exact class inventory.
                Stmt::LocalClass(_) => {}
                _ => {
                    file.any_child_stmt(statement, &mut |child| {
                        expressions.push(child);
                        false
                    });
                }
            }
        }
    }
}

/// One declaration-owned inventory for annotation-bearing type parameters. Direct members inherit
/// their containing class's already-built classifier scope; local functions are discovered once from
/// the AST's shared expression inventory instead of adding origin-specific resolver call sites.
pub(in crate::resolve) fn resolve_declaration_type_parameter_annotation_inventory(
    file: &File,
    declaration: DeclId,
    class_names: &ClassNames,
    resolved: &mut BoundAnnotations,
    resolution: &mut DeclarationAnnotationResolution<'_>,
    diags: &mut DiagSink,
    include_local_bodies: bool,
) {
    let mut direct_owners = Vec::new();
    match file.decl(declaration) {
        Decl::Fun(function) => direct_owners.push(function.signature_span.lo),
        Decl::Property(property) => direct_owners.push(property.span.lo),
        Decl::Class(class) => {
            direct_owners.push(class.span.lo);
            direct_owners.extend(
                class
                    .methods
                    .iter()
                    .map(|function| function.signature_span.lo),
            );
            direct_owners.extend(class.body_props.iter().map(|property| property.span.lo));
        }
    }
    for declaration_start in direct_owners {
        resolve_declaration_type_parameter_annotations(
            file,
            declaration_start,
            class_names,
            resolved,
            resolution,
            diags,
        );
    }

    if !include_local_bodies {
        return;
    }
    let mut roots = Vec::new();
    file.any_decl_expr(declaration, &mut |root| {
        roots.push(root);
        false
    });
    if let Decl::Class(class) = file.decl(declaration) {
        let entry_roots = class
            .enum_entries
            .iter()
            .flat_map(|entry| enum_entry_expression_roots(file, entry))
            .collect::<crate::fx_hash::HashSet<_>>();
        roots.retain(|root| !entry_roots.contains(root));
    }
    resolve_local_type_parameter_annotation_inventory(
        file,
        roots,
        class_names,
        resolved,
        resolution,
        diags,
    );
}

/// One enum entry together with the class that declares it. An entry's own classifier identity is
/// `Class.Entry`, so neither half answers a lookup alone.
pub(in crate::resolve) struct DeclaredEnumEntry<'a> {
    pub(in crate::resolve) class: &'a ClassDecl,
    pub(in crate::resolve) entry: &'a crate::ast::AstEnumEntry,
}

pub(in crate::resolve) fn resolve_enum_entry_type_parameter_annotation_inventory(
    file: &File,
    declared: DeclaredEnumEntry<'_>,
    class_names: &ClassNames,
    resolved: &mut BoundAnnotations,
    resolution: &mut DeclarationAnnotationResolution<'_>,
    diags: &mut DiagSink,
    include_local_bodies: bool,
) {
    let DeclaredEnumEntry { class, entry } = declared;
    let mut entry_class_names = class_names.clone();
    let entry_owner = type_name(&class_internal(
        file,
        &format!("{}.{}", class.name, entry.name),
    ));
    extend_lexical_nested_classifier_names(
        file,
        None,
        &HashMap::from_iter([(entry_owner, 0)]),
        &mut entry_class_names,
    );
    for declaration_start in file
        .enum_entry_methods(entry)
        .iter()
        .map(|function| function.signature_span.lo)
        .chain(
            file.enum_entry_properties(entry)
                .iter()
                .map(|property| property.span.lo),
        )
    {
        resolve_declaration_type_parameter_annotations(
            file,
            declaration_start,
            &entry_class_names,
            resolved,
            resolution,
            diags,
        );
    }
    if include_local_bodies {
        resolve_local_type_parameter_annotation_inventory(
            file,
            enum_entry_expression_roots(file, entry),
            &entry_class_names,
            resolved,
            resolution,
            diags,
        );
    }
}
