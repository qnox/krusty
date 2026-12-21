//! Classifier facts the declaration walk needs before it starts.
//!
//! A supertype spelling, a classifier's visibility, and (on the non-streamed path) the lexical
//! views of local and anonymous classes are all decided from declarations alone. They are
//! inventoried here, over the whole source set, because a parenless supertype in one file may name
//! a classifier declared in another and the walk must not reopen that question per declaration.

use super::*;
use crate::resolve::local_class_scope::{local_class_enclosing_tparams, local_class_sibling_names};

/// Enclosing type parameters of one file's local classes, by declaration.
type LocalClassEnclosingTParams = HashMap<DeclId, Vec<EnclosingTypeParameterDeclaration>>;

/// Sibling classifier names visible to one file's local classes, by declaration.
type LocalClassSiblingNames = HashMap<DeclId, Vec<(String, TypeName)>>;

/// The declaration-derived classifier facts, collected once for the whole source set.
pub(in crate::resolve) struct DeclaredClassifierInventory {
    /// Lexical scope of each file's anonymous classes. `None` on the compact path, which keeps the
    /// stable Pass-1 context instead of reconstructing a `DeclId` from a source range.
    pub(in crate::resolve) legacy_anonymous_lexical_scopes: Option<Vec<AnonymousLexicalClassScope>>,
    /// Enclosing type parameters of each file's local classes; `None` on the compact path.
    pub(in crate::resolve) legacy_local_class_tparams: Option<Vec<LocalClassEnclosingTParams>>,
    /// Sibling names of each file's local classes; `None` on the compact path.
    pub(in crate::resolve) legacy_local_class_siblings: Option<Vec<LocalClassSiblingNames>>,
    /// Declared visibility of every source classifier, by qualified identity.
    pub(in crate::resolve) source_classifier_visibility: HashMap<TypeName, Visibility>,
    /// Direct supertypes each source classifier was written with, already bound to qualified
    /// identities.
    pub(in crate::resolve) source_direct_supertypes: HashMap<TypeName, Vec<TypeName>>,
    /// Source classifiers declared as interfaces, whose nested classifiers are never inherited.
    pub(in crate::resolve) source_interfaces: crate::fx_hash::HashSet<TypeName>,
}

pub(in crate::resolve) fn declared_classifier_inventory(
    files: &[File],
    compact_headers: Option<&crate::fir::StreamedHeaderModule>,
    compact_local_contexts: Option<&[PassOneLocalClassContext]>,
    file_class_names: &[ClassNames],
    user_defined: &crate::fx_hash::HashSet<TypeName>,
) -> DeclaredClassifierInventory {
    // Inspection-only lexical views remain parser-keyed. Production keeps the stable Pass-1
    // context directly and never reconstructs a `DeclId` from a source range.
    let legacy_anonymous_lexical_scopes = compact_headers.is_none().then(|| {
        files
            .iter()
            .map(anonymous_lexical_class_scope)
            .collect::<Vec<_>>()
    });
    let legacy_local_class_tparams = compact_headers.is_none().then(|| {
        files
            .iter()
            .map(local_class_enclosing_tparams)
            .collect::<Vec<_>>()
    });
    let legacy_local_class_siblings = compact_headers.is_none().then(|| {
        files
            .iter()
            .map(local_class_sibling_names)
            .collect::<Vec<_>>()
    });
    let source_classifier_visibility = compact_headers.map_or_else(
        || {
            files
                .iter()
                .flat_map(|file| {
                    file.decls.iter().filter_map(|&declaration| {
                        let Decl::Class(class) = file.decl(declaration) else {
                            return None;
                        };
                        Some((
                            type_name(&class_internal(file, &class.name)),
                            class.visibility,
                        ))
                    })
                })
                .collect::<HashMap<_, _>>()
        },
        |headers| {
            headers
                .stubs
                .iter()
                .filter(|stub| stub.kind == crate::fir::DeclarationKind::Classifier)
                .map(|stub| {
                    let (_, identity) = compact_classifier_identity(headers, stub).expect(
                        "a compact classifier must retain its lookup name and source package",
                    );
                    (identity, stub.visibility)
                })
                .collect()
        },
    );
    let mut source_direct_supertypes: HashMap<TypeName, Vec<TypeName>> = HashMap::default();
    let mut source_interfaces = crate::fx_hash::HashSet::default();
    if let Some(headers) = compact_headers {
        let empty_context = PassOneLocalClassContext::default();
        for stub in headers
            .stubs
            .iter()
            .filter(|stub| stub.kind == crate::fir::DeclarationKind::Classifier)
        {
            let source = stub.source.raw() as usize;
            let context = compact_local_contexts
                .and_then(|contexts| contexts.get(source))
                .unwrap_or(&empty_context);
            // Parser-hoisted local classifiers keep their source header, but their generated
            // module name is deliberately not entered under the source spelling in the file-wide
            // import table. Extend this compact header-only view with classifiers from the
            // declaration's lexical body before recording hierarchy edges.
            let mut names = file_class_names[source].clone();
            for (simple, internal) in context.sibling_classifiers(headers, stub.id) {
                names.insert_name(simple, internal);
            }
            let classifier_header = streamed_classifier_header_by_declaration(headers, stub.id)
                .expect("a production classifier must have a compact header");
            let (source_name, internal) = compact_classifier_identity(headers, stub)
                .expect("a compact classifier must retain its stable identity");
            let lexical_classifiers =
                compact_declaration_lexical_class_names(headers, context, stub.id, |candidate| {
                    user_defined.contains(&candidate)
                });
            let mut supertypes = classifier_header
                .supertypes
                .iter()
                .filter_map(|supertype| {
                    function_supertype_classifier(supertype).or_else(|| {
                        declared_supertype_name_from_source_name(
                            &source_name,
                            &supertype.name,
                            &names,
                            &lexical_classifiers,
                        )
                    })
                })
                .collect::<Vec<_>>();
            supertypes.extend(classifier_header.base.as_ref().and_then(|base| {
                declared_supertype_name_from_source_name(
                    &source_name,
                    &base.name,
                    &names,
                    &lexical_classifiers,
                )
            }));
            if stub
                .flags
                .has(crate::fir::DeclarationFlags::ANNOTATION_CLASS)
            {
                supertypes.push(type_name("kotlin/Annotation"));
            }
            if stub.flags.has(crate::fir::DeclarationFlags::INTERFACE) {
                source_interfaces.insert(internal);
            }
            source_direct_supertypes.insert(internal, supertypes);
        }
    } else {
        for (file_index, file) in files.iter().enumerate() {
            for &declaration in &file.decls {
                let Decl::Class(class) = file.decl(declaration) else {
                    continue;
                };
                let mut names = file_class_names[file_index].clone();
                for (simple, internal) in legacy_local_class_siblings
                    .as_ref()
                    .expect("legacy local classifier scopes")[file_index]
                    .get(&declaration)
                    .into_iter()
                    .flatten()
                {
                    names.insert_name(simple.clone(), *internal);
                }
                let classifier_header = legacy_classifier_header(class);
                let internal = type_name(&class_internal(file, &class.name));
                let lexical_classifiers = declaration_lexical_class_names(
                    file,
                    declaration,
                    &legacy_anonymous_lexical_scopes
                        .as_ref()
                        .expect("legacy anonymous classifier scopes")[file_index],
                    |candidate| user_defined.contains(&candidate),
                );
                let mut supertypes = classifier_header
                    .supertypes
                    .iter()
                    .filter_map(|supertype| {
                        function_supertype_classifier(supertype).or_else(|| {
                            declared_supertype_name(
                                class,
                                &supertype.name,
                                &names,
                                &lexical_classifiers,
                            )
                        })
                    })
                    .collect::<Vec<_>>();
                supertypes.extend(classifier_header.base.as_ref().and_then(|base| {
                    declared_supertype_name(class, &base.name, &names, &lexical_classifiers)
                }));
                supertypes.extend(implicit_source_supertypes(class));
                if class.is_interface() {
                    source_interfaces.insert(internal);
                }
                source_direct_supertypes.insert(internal, supertypes);
            }
        }
    }
    DeclaredClassifierInventory {
        legacy_anonymous_lexical_scopes,
        legacy_local_class_tparams,
        legacy_local_class_siblings,
        source_classifier_visibility,
        source_direct_supertypes,
        source_interfaces,
    }
}

/// Supertype edges the declaration walk and nested-alias seeding share when they install
/// inherited nested classifiers.
pub(in crate::resolve) struct InheritedNestedClassifiers<'a> {
    pub(in crate::resolve) direct_supertypes: &'a HashMap<TypeName, Vec<TypeName>>,
    pub(in crate::resolve) interfaces: &'a crate::fx_hash::HashSet<TypeName>,
    pub(in crate::resolve) visibility: &'a HashMap<TypeName, Visibility>,
    pub(in crate::resolve) libraries: &'a dyn SymbolSource,
}

impl InheritedNestedClassifiers<'_> {
    /// Install inherited nested classifiers for `referenced` names.
    ///
    /// `lexical_inheritors` is nearest first. The first inheritor that resolves a name wins.
    /// `only_if_unbound` leaves a name that already has a binding, which is how a classifier
    /// header keeps package and lexical bindings ahead of its own inherited fallback.
    pub(in crate::resolve) fn extend(
        &self,
        class_names: &mut ClassNames,
        referenced: &crate::fx_hash::HashSet<String>,
        lexical_inheritors: &[TypeName],
        only_if_unbound: bool,
    ) {
        for name in referenced {
            if only_if_unbound && class_names.contains_binding(name) {
                continue;
            }
            let mut inherited = crate::symbol_resolver::InheritedNestedClassifierPath::NotFound;
            let mut first_missing_segment = None;
            let inheriting_supertypes = |owner| {
                source_nested_classifier_supertypes(
                    self.direct_supertypes,
                    self.interfaces,
                    self.libraries,
                    owner,
                )
            };
            for &lexical_inheritor in lexical_inheritors {
                match crate::symbol_resolver::inherited_nested_classifier_path(
                    name,
                    inheriting_supertypes(lexical_inheritor),
                    inheriting_supertypes,
                    |candidate| {
                        self.visibility
                            .get(&candidate)
                            .copied()
                            .is_some_and(|visibility| visibility != Visibility::Private)
                            || crate::symbol_resolver::inherited_classifier_shape(
                                self.libraries,
                                candidate,
                                lexical_inheritor,
                            )
                            .is_some()
                    },
                    |owner, segment| {
                        let candidate = owner.existing_nested_child(segment).unwrap_or_else(|| {
                            crate::types::type_name_nested_child(owner, segment)
                        });
                        if self.visibility.contains_key(&candidate) {
                            Some(candidate)
                        } else {
                            self.libraries
                                .classifier_symbols(
                                    crate::symbol_source::SymbolNamespace::Classifier(owner),
                                    segment,
                                )
                                .classifier_name
                        }
                    },
                ) {
                    crate::symbol_resolver::InheritedNestedClassifierPath::Found(resolved) => {
                        inherited =
                            crate::symbol_resolver::InheritedNestedClassifierPath::Found(resolved);
                        break;
                    }
                    crate::symbol_resolver::InheritedNestedClassifierPath::Ambiguous => {
                        inherited =
                            crate::symbol_resolver::InheritedNestedClassifierPath::Ambiguous;
                        break;
                    }
                    crate::symbol_resolver::InheritedNestedClassifierPath::MissingSegment(
                        segment,
                    ) => {
                        first_missing_segment.get_or_insert(segment);
                    }
                    crate::symbol_resolver::InheritedNestedClassifierPath::NotFound => {}
                }
            }
            match inherited {
                crate::symbol_resolver::InheritedNestedClassifierPath::Found(inherited) => {
                    class_names.insert_name(name.clone(), inherited);
                }
                crate::symbol_resolver::InheritedNestedClassifierPath::Ambiguous => {
                    class_names.mark_ambiguous(name.clone());
                }
                crate::symbol_resolver::InheritedNestedClassifierPath::MissingSegment(_)
                | crate::symbol_resolver::InheritedNestedClassifierPath::NotFound => {
                    if let Some(segment) = first_missing_segment {
                        if !class_names.contains_binding(name) {
                            class_names.insert_unresolved_segment(name.clone(), segment);
                        }
                    }
                }
            }
        }
    }
}

/// The direct supertypes through which `owner` inherits nested classifiers during signature
/// collection: its declared source supertypes, or its library supertypes, without interfaces.
pub(in crate::resolve) fn source_nested_classifier_supertypes(
    source_direct_supertypes: &HashMap<TypeName, Vec<TypeName>>,
    source_interfaces: &crate::fx_hash::HashSet<TypeName>,
    libraries: &dyn crate::symbol_source::SymbolSource,
    owner: TypeName,
) -> Vec<TypeName> {
    let Some(supertypes) = source_direct_supertypes.get(&owner) else {
        return crate::symbol_resolver::nested_classifier_supertypes(libraries, owner);
    };
    supertypes
        .iter()
        .copied()
        .filter(|supertype| {
            !source_interfaces.contains(supertype)
                && crate::symbol_resolver::inherits_nested_classifiers_through(
                    libraries, *supertype,
                )
        })
        .collect()
}

/// The classifier a function-type supertype instantiates (`class C : suspend (Int) -> R` extends
/// `kotlin/coroutines/SuspendFunction1`). Function-type syntax has no spelling to look up; its
/// arity and kind name the classifier.
fn function_supertype_classifier(supertype: &crate::ast::TypeRef) -> Option<TypeName> {
    (supertype.name == "<fun>").then(|| {
        crate::libraries::function_classifiers::function_classifier_identity(
            supertype.fun_params.len(),
            supertype.fun_suspend(),
        )
    })
}

/// Seed classifier identities from all sources before collecting any member signatures. The
/// source provenance keeps forward references inside their declaration's fragment scope.
pub(in crate::resolve) fn publish_source_classifier_headers(
    table: &mut SymbolTable,
    files: &[File],
    compact_headers: Option<&crate::fir::StreamedHeaderModule>,
    compact_local_contexts: Option<&[PassOneLocalClassContext]>,
    source_direct_supertypes: &HashMap<TypeName, Vec<TypeName>>,
) {
    if let Some(headers) = compact_headers {
        publish_compact_parser_classifier_identities(compact_local_contexts, files.len(), table);
        for stub in headers
            .stubs
            .iter()
            .filter(|stub| stub.kind == crate::fir::DeclarationKind::Classifier)
        {
            let (_, internal) = compact_classifier_identity(headers, stub)
                .expect("a compact classifier must retain its stable identity");
            table.source_class_headers.insert(
                internal,
                SourceClassHeader {
                    source: stub.source.raw(),
                    declaration: Some(stub.id),
                    flags: streamed_source_class_flags(headers, stub),
                    direct_supertypes: source_direct_supertypes
                        .get(&internal)
                        .cloned()
                        .unwrap_or_default()
                        .into(),
                },
            );
        }
    } else {
        for (source, file) in files.iter().enumerate() {
            for &declaration in &file.decls {
                if let Decl::Class(class) = file.decl(declaration) {
                    let internal = type_name(&class_internal(file, &class.name));
                    table.source_class_headers.insert(
                        internal,
                        SourceClassHeader {
                            source: source as u32,
                            declaration: None,
                            flags: source_class_flags(class),
                            direct_supertypes: source_direct_supertypes
                                .get(&internal)
                                .cloned()
                                .unwrap_or_default()
                                .into(),
                        },
                    );
                }
            }
        }
    }
}
