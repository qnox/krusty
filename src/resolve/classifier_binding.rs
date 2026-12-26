//! Bind-once classifier selection, including the exact typealias declaration (when any) that won
//! the root scope-tower rung. Consumers apply the returned alias template directly; they never
//! rediscover alias-ness from the source spelling after selection.

use super::*;
use crate::symbol_resolver::qualified_classifiers::UnresolvedSegment;
use crate::symbol_resolver::{CandidateSelectionWithTies, ClassifierMiss, ScopedClassifier};

/// The typealias binding selected on the classifier tower together with its expanded classifier.
/// A declared alias carries its qualified identity. `identity` is absent only for a statement-local
/// alias, whose lexical scope slot is itself the stable binding for the lifetime of this check.
#[derive(Clone)]
pub(super) struct SelectedTypeAlias {
    pub(super) identity: Option<TypeName>,
    pub(super) formals: Vec<String>,
    pub(super) expansion: Ty,
    pub(super) expansion_spelling: crate::spelling::Spelled,
}

/// The classifier header being checked, and which part of it.
#[derive(Clone, Copy)]
pub(super) struct ClassifierHeader {
    pub(super) owner: TypeName,
    part: ClassifierHeaderPart,
}

/// Both parts see the owner's own and enclosing nested classifiers and the classifiers inherited by
/// enclosing classes, whose bodies surround the header. Only primary-constructor parameters see the
/// owner's body scope, and with it the classifiers the owner itself inherits; type-parameter bounds
/// stay outside that body.
#[derive(Clone, Copy, PartialEq, Eq)]
enum ClassifierHeaderPart {
    TypeParameterBounds,
    PrimaryConstructor,
}

type SelectedAliasProvenance = Result<Option<SelectedTypeAlias>, InvalidAliasProvenance>;

#[derive(Clone, Copy)]
struct InvalidAliasProvenance;

fn selected_alias_from_expansion(
    identity: TypeName,
    classifier: TypeName,
    binding: Option<crate::libraries::AliasExpansion>,
) -> Result<SelectedTypeAlias, InvalidAliasProvenance> {
    let binding = binding.ok_or(InvalidAliasProvenance)?;
    if binding.identity != identity || binding.target != classifier {
        return Err(InvalidAliasProvenance);
    }
    Ok(SelectedTypeAlias {
        identity: Some(binding.identity),
        formals: binding.formals,
        expansion: binding.expansion,
        expansion_spelling: binding.expansion_spelling,
    })
}

fn selected_alias_from_declaration(
    classifier: TypeName,
    declaration: Option<&crate::libraries::ClassifierDeclaration>,
) -> SelectedAliasProvenance {
    match declaration.ok_or(InvalidAliasProvenance)? {
        crate::libraries::ClassifierDeclaration::Ordinary(_) => Ok(None),
        crate::libraries::ClassifierDeclaration::TypeAlias(binding) => {
            selected_alias_from_expansion(binding.identity, classifier, Some(binding.clone()))
                .map(Some)
        }
    }
}

/// The alias template an explicit import's classifier facet carries, validated against the
/// classifier it names.
fn explicit_import_alias(candidate: &ScopedClassifier) -> SelectedAliasProvenance {
    candidate
        .alias
        .clone()
        .map(|alias| {
            selected_alias_from_expansion(alias.identity, candidate.classifier, Some(alias))
        })
        .transpose()
}

/// Star/default-import candidates whose classifier facets name no typealias declaration.
fn unaliased_candidates(candidates: Vec<TypeName>) -> Vec<ScopedClassifier> {
    candidates
        .into_iter()
        .map(|classifier| ScopedClassifier::new(classifier, None))
        .collect()
}

fn same_selected_alias(
    left: Option<&SelectedTypeAlias>,
    right: Option<&SelectedTypeAlias>,
) -> bool {
    match (left, right) {
        (None, None) => true,
        (Some(left), Some(right)) => {
            left.identity == right.identity
                && left.formals == right.formals
                && left.expansion == right.expansion
                && left.expansion_spelling == right.expansion_spelling
        }
        (None, Some(_)) | (Some(_), None) => false,
    }
}

/// How a qualified classifier spelling meets a scope-tower rung whose root lacks the written
/// suffix. A qualifier in an expression commits to the first rung that binds its root; a type
/// reference considers only complete paths, so `A.B` in a type reaches an imported `A` that has
/// `B` past a nearer lexical `A` that does not (kotlinc 2.4.20).
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum QualifiedRoot {
    Committed,
    /// The root of a bare call target: an ambiguous classifier level contributes no constructor and
    /// lookup continues to lower levels (for example, default imports beneath ambiguous star
    /// imports, or package/import levels beneath ambiguous inherited nested classifiers).
    CallTarget,
    /// The root of a qualified expression's receiver chain. It commits like [`Self::Committed`],
    /// but a root written through a JDK class a Kotlin classifier maps onto (`import
    /// java.util.Map`) names that Java classifier, whose statics `Map.of(...)` selects; only a
    /// type position (or a constructor call) reads the mapped Kotlin declaration.
    ReceiverRoot,
    CompletePath,
}

impl QualifiedRoot {
    /// Whether an ambiguous classifier rung yields to lower rungs instead of stopping lookup.
    pub(super) fn skips_ambiguous_rung(self) -> bool {
        matches!(self, Self::CallTarget | Self::ReceiverRoot)
    }
}

type ClassifierBinding = (
    InheritedNestedClassifier,
    Option<ClassifierMiss>,
    Option<SelectedTypeAlias>,
    Option<u32>,
);

/// One complete path from an import rung: the candidate it names (with the typealias declaration
/// it was written through) and the selection a single completion commits.
struct ImportedCompletion {
    candidate: ScopedClassifier,
    alias: Option<SelectedTypeAlias>,
    classifier_segment: Option<u32>,
}

enum CompleteImportedSelection {
    None(Option<ClassifierBinding>),
    Selected(ClassifierBinding),
    Ambiguous(Vec<ScopedClassifier>),
}

impl Checker<'_> {
    /// Recover the alias template carried by the exact provider declaration that selected a
    /// classifier segment. Qualified expression walks retain this alongside the normalized target
    /// classifier instead of rediscovering alias-ness from the segment's spelling.
    pub(super) fn selected_provider_alias(
        &self,
        classifier: TypeName,
        declaration: Option<&crate::libraries::ClassifierDeclaration>,
    ) -> Result<Option<SelectedTypeAlias>, ()> {
        match declaration {
            None | Some(crate::libraries::ClassifierDeclaration::Ordinary(_)) => Ok(None),
            Some(crate::libraries::ClassifierDeclaration::TypeAlias(binding)) => {
                selected_alias_from_expansion(binding.identity, classifier, Some(binding.clone()))
                    .map(Some)
                    .map_err(|_| ())
            }
        }
    }

    /// Select the classifier root from the scope tower, then commit every remaining segment through
    /// the shared qualifier loop. The third result is the alias binding from the same winning root
    /// rung. The fourth result is the zero-based written segment that first bound as a classifier.
    /// There is no import/module/classpath retry after this returns.
    pub(super) fn select_classifier_binding(
        &self,
        scope: &CheckerScope<'_>,
        name: &str,
    ) -> ClassifierBinding {
        self.select_classifier_binding_with(scope, name, QualifiedRoot::Committed)
    }

    /// Bind a type reference's classifier: each scope-tower rung offers its root, and a rung whose
    /// root does not contain the written suffix yields to the next one, as kotlinc's type resolution
    /// selects among complete paths only.
    pub(super) fn select_type_classifier_binding(
        &self,
        scope: &CheckerScope<'_>,
        name: &str,
    ) -> ClassifierBinding {
        self.select_classifier_binding_with(scope, name, QualifiedRoot::CompletePath)
    }

    pub(super) fn select_classifier_binding_with(
        &self,
        scope: &CheckerScope<'_>,
        name: &str,
        mode: QualifiedRoot,
    ) -> ClassifierBinding {
        let segments = name
            .split(['.', '/'])
            .filter(|segment| !segment.is_empty())
            .map(|segment| (None, segment.to_string()))
            .collect::<Vec<_>>();
        let Some((_, root_name)) = segments.first() else {
            return (
                InheritedNestedClassifier::NotFound,
                Some(ClassifierMiss::Unresolved(UnresolvedSegment::new(name, 0))),
                None,
                None,
            );
        };
        let source = self.fed_source();
        // The miss of the nearest rung that bound the root: a lower rung may still supply a
        // complete path, but its own misses never replace this one.
        let nearest_miss: std::cell::RefCell<Option<ClassifierBinding>> = Default::default();
        let mut saw_ambiguous: Option<ClassifierBinding> = None;
        let offer = |root: TypeName, alias: Option<SelectedTypeAlias>| {
            let binding = self.commit_classifier_suffix(
                &source,
                ResolvedQualifier::Classifier(root),
                root_name,
                &segments,
                alias,
                mode,
            );
            if mode == QualifiedRoot::CompletePath
                && binding.0 == InheritedNestedClassifier::NotFound
            {
                nearest_miss.borrow_mut().get_or_insert(binding);
                None
            } else {
                Some(binding)
            }
        };
        let scoped = scope.symbols(root_name, &source);
        if let Some(internal) = scoped.classifier_name {
            if let Some(binding) = offer(internal, None) {
                return binding;
            }
        }
        if let Some(alias) = self.selected_lexical_type_alias(scope, root_name) {
            let Ok((internal, alias)) = alias else {
                return Self::invalid_alias_selection(root_name);
            };
            if let Some(binding) = offer(internal, Some(alias)) {
                return binding;
            }
        }
        if let Some(internal) = self.classifier_header_lexical_type_name(root_name) {
            if let Some(binding) = offer(internal, None) {
                return binding;
            }
        }
        if let Some(internal) = self.enclosing_nested_type_name(root_name) {
            if let Some(binding) = offer(internal, None) {
                return binding;
            }
        }
        let inherited = match self.inherited_nested_type_name(root_name) {
            InheritedNestedClassifier::NotFound => self.classifier_header_inherited_type(root_name),
            inherited => inherited,
        };
        match inherited {
            InheritedNestedClassifier::Found(internal) => {
                if let Some(binding) = offer(internal, None) {
                    return binding;
                }
            }
            InheritedNestedClassifier::Ambiguous => {
                let binding = (
                    InheritedNestedClassifier::Ambiguous,
                    Some(ClassifierMiss::Unresolved(UnresolvedSegment::new(
                        root_name.as_str(),
                        0,
                    ))),
                    None,
                    None,
                );
                if mode.skips_ambiguous_rung() {
                    saw_ambiguous.get_or_insert(binding);
                } else {
                    return nearest_miss.take().unwrap_or(binding);
                }
            }
            InheritedNestedClassifier::NotFound => {}
        }
        // Explicit imports rank above the current package. Every explicit import under the root is
        // one rung; conflicting imports are reported on the import list and stay candidates here.
        let explicit = crate::symbol_resolver::explicit_classifier_candidates(
            &source,
            &self.function_import_scope,
            root_name,
        );
        match explicit.as_slice() {
            [] => {}
            [candidate] => {
                let Ok(alias) = explicit_import_alias(candidate) else {
                    return Self::invalid_alias_selection(root_name);
                };
                if let Some(binding) = offer(candidate.classifier, alias) {
                    return binding;
                }
            }
            // An expression qualifier commits its root before any suffix is examined, and a
            // conflicting import binds no root: the reference names its unbound root (kotlinc
            // 2.4.20 reports `Same()` as an unresolved reference).
            [_, _, ..] if mode != QualifiedRoot::CompletePath => {
                let binding = (
                    InheritedNestedClassifier::NotFound,
                    Some(ClassifierMiss::Unresolved(UnresolvedSegment::new(
                        root_name.as_str(),
                        0,
                    ))),
                    None,
                    None,
                );
                if mode.skips_ambiguous_rung() {
                    saw_ambiguous.get_or_insert((
                        InheritedNestedClassifier::Ambiguous,
                        Some(ClassifierMiss::Unresolved(UnresolvedSegment::new(
                            root_name.as_str(),
                            0,
                        ))),
                        None,
                        None,
                    ));
                } else {
                    return binding;
                }
            }
            // A type reference selects among the complete explicit paths: one completion binds,
            // several are an ambiguity between those candidates.
            [_, _, ..] => {
                let mut completed: Vec<(ClassifierBinding, ScopedClassifier)> = Vec::new();
                for candidate in &explicit {
                    let Ok(alias) = explicit_import_alias(candidate) else {
                        return Self::invalid_alias_selection(root_name);
                    };
                    let Some(binding) = offer(candidate.classifier, alias) else {
                        continue;
                    };
                    let InheritedNestedClassifier::Found(classifier) = binding.0 else {
                        return binding;
                    };
                    let alias = (classifier == candidate.classifier)
                        .then(|| candidate.alias.clone())
                        .flatten();
                    completed.push((binding, ScopedClassifier::new(classifier, alias)));
                }
                match completed.len() {
                    0 => {}
                    1 => return completed.remove(0).0,
                    _ => {
                        return (
                            InheritedNestedClassifier::Ambiguous,
                            Some(ClassifierMiss::Ambiguous(
                                completed
                                    .into_iter()
                                    .map(|(_, candidate)| candidate)
                                    .collect(),
                            )),
                            None,
                            None,
                        );
                    }
                }
            }
        }
        if let Some((classifier, alias)) = self.selected_same_package_classifier(root_name) {
            let Ok(alias) = alias else {
                return Self::invalid_alias_selection(root_name);
            };
            if let Some(binding) = offer(classifier, alias) {
                return binding;
            }
        }
        if let Some(classifier) = self.alias_ahead_of_imported_classifier(scope, root_name, &source)
        {
            let Ok(alias) = self.selected_scoped_type_alias(scope, root_name, classifier) else {
                return Self::invalid_alias_selection(root_name);
            };
            if let Some(binding) = offer(classifier, Some(alias)) {
                return binding;
            }
        }
        if mode == QualifiedRoot::CompletePath {
            match self.complete_imported_classifier_binding(root_name, &segments, &source) {
                CompleteImportedSelection::Selected(binding) => return binding,
                CompleteImportedSelection::Ambiguous(candidates) => {
                    return (
                        InheritedNestedClassifier::Ambiguous,
                        Some(ClassifierMiss::Ambiguous(candidates)),
                        None,
                        None,
                    );
                }
                CompleteImportedSelection::None(miss) => {
                    if let Some(miss) = miss {
                        nearest_miss.borrow_mut().get_or_insert(miss);
                    }
                }
            }
        } else {
            let mut tie_broken = false;
            let selection = match imported_classifier_selection(
                root_name,
                &self.imports,
                &self.import_levels,
                &source,
                mode,
            ) {
                // The root of an expression receiver that several imports supply is still a
                // qualifier when exactly one of them has a companion object, which makes it a
                // value as well.
                CandidateSelectionWithTies::Ambiguous(candidates)
                    if mode == QualifiedRoot::ReceiverRoot =>
                {
                    if let Some(index) =
                        crate::symbol_resolver::classifier_scope::unique_companion_candidate(
                            &source,
                            &candidates,
                            |c| *c,
                        )
                    {
                        tie_broken = true;
                        CandidateSelectionWithTies::Selected(candidates[index])
                    } else {
                        CandidateSelectionWithTies::Ambiguous(candidates)
                    }
                }
                other => other,
            };
            match selection {
                CandidateSelectionWithTies::Selected(internal) => {
                    crate::trace_compiler!(
                        "resolve",
                        "classifier root={root_name} imported={}",
                        internal.render()
                    );
                    let internal = self.binding_identity(internal, mode);
                    // A root chosen among several imports by its companion object is a class, not
                    // an alias; the other candidates are not its provenance.
                    let alias = if tie_broken {
                        Ok(None)
                    } else {
                        self.selected_imported_type_alias(root_name, internal, mode)
                    };
                    let Ok(alias) = alias else {
                        return Self::invalid_alias_selection(root_name);
                    };
                    if let Some(binding) = offer(internal, alias) {
                        return binding;
                    }
                }
                CandidateSelectionWithTies::Ambiguous(candidates) => {
                    let binding = (
                        InheritedNestedClassifier::Ambiguous,
                        Some(ClassifierMiss::Ambiguous(unaliased_candidates(candidates))),
                        None,
                        None,
                    );
                    if mode.skips_ambiguous_rung() {
                        saw_ambiguous.get_or_insert(binding);
                    } else {
                        return nearest_miss.take().unwrap_or(binding);
                    }
                }
                CandidateSelectionWithTies::None => {}
            }
        }
        if let Some(miss) = nearest_miss.take() {
            return miss;
        }
        if segments.len() > 1 && source.package_exists(TypeName::ROOT, root_name) {
            return self.commit_classifier_suffix(
                &source,
                ResolvedQualifier::Package(crate::types::type_name_child(
                    TypeName::ROOT,
                    root_name,
                )),
                root_name,
                &segments,
                None,
                mode,
            );
        }
        if let Some(ambiguous) = saw_ambiguous {
            return ambiguous;
        }
        (
            InheritedNestedClassifier::NotFound,
            Some(ClassifierMiss::Unresolved(UnresolvedSegment::new(
                root_name.as_str(),
                0,
            ))),
            None,
            None,
        )
    }

    /// The identity a selected classifier binds as: the canonical Kotlin declaration, except that a
    /// receiver root keeps the JDK class it was written as.
    fn binding_identity(&self, internal: TypeName, mode: QualifiedRoot) -> TypeName {
        match mode {
            QualifiedRoot::ReceiverRoot => internal,
            QualifiedRoot::Committed | QualifiedRoot::CallTarget | QualifiedRoot::CompletePath => {
                self.libraries.canonical_source_type_name(internal)
            }
        }
    }

    /// Walk the written suffix from one selected root through the shared qualifier loop.
    fn commit_classifier_suffix(
        &self,
        source: &CachedCompositeSource<'_>,
        root: ResolvedQualifier,
        root_name: &str,
        segments: &[(Option<ExprId>, String)],
        mut selected_alias: Option<SelectedTypeAlias>,
        mode: QualifiedRoot,
    ) -> ClassifierBinding {
        match walk_qualifier_namespace_facets_with_binding_identity(
            source,
            root.classifier(),
            None,
            root_name,
            &segments[1..],
        ) {
            Ok((
                ResolvedQualifier::Classifier(internal),
                declaration_identity,
                classifier_segment,
            )) => {
                let internal = self.binding_identity(internal, mode);
                if let Some(declaration) = declaration_identity {
                    let Ok(alias) = selected_alias_from_declaration(internal, Some(&declaration))
                    else {
                        let failed = segments
                            .last()
                            .map_or(root_name, |(_, segment)| segment.as_str());
                        return Self::invalid_alias_selection(failed);
                    };
                    selected_alias = alias;
                }
                (
                    InheritedNestedClassifier::Found(internal),
                    None,
                    selected_alias,
                    classifier_segment,
                )
            }
            Ok((ResolvedQualifier::Value | ResolvedQualifier::Package(_), _, _)) => (
                InheritedNestedClassifier::NotFound,
                segments.last().map(|(_, segment)| {
                    ClassifierMiss::Unresolved(UnresolvedSegment::new(
                        segment.as_str(),
                        u32::try_from(segments.len() - 1).expect("too many qualifier segments"),
                    ))
                }),
                None,
                None,
            ),
            Err(QualifierError::UnresolvedSegment { name, segment, .. }) => (
                InheritedNestedClassifier::NotFound,
                Some(ClassifierMiss::Unresolved(UnresolvedSegment::new(
                    name,
                    segment.unwrap_or(0),
                ))),
                None,
                None,
            ),
            Err(QualifierError::AmbiguousRoot { name, .. }) => (
                InheritedNestedClassifier::NotFound,
                Some(ClassifierMiss::Unresolved(UnresolvedSegment::new(name, 0))),
                None,
                None,
            ),
            Err(QualifierError::NotANameChain { .. }) => (
                InheritedNestedClassifier::NotFound,
                Some(ClassifierMiss::Unresolved(UnresolvedSegment::new(
                    root_name, 0,
                ))),
                None,
                None,
            ),
        }
    }

    /// Select star/default-imported type paths only after advancing every root through the written
    /// suffix. Root ambiguity is not path ambiguity: `p.A` and `q.A` may share one import rung while
    /// only one of them declares the requested `B` in `A.B`.
    fn complete_imported_classifier_binding(
        &self,
        root_name: &str,
        segments: &[(Option<ExprId>, String)],
        source: &CachedCompositeSource<'_>,
    ) -> CompleteImportedSelection {
        let mut nearest_miss = None;
        for level in &self.import_levels {
            let candidates = crate::symbol_resolver::classifier_candidates_at_import_level(
                source, root_name, level,
            );
            if candidates.is_empty() {
                continue;
            }
            let roots = level
                .packages
                .iter()
                .filter_map(|&owner| {
                    let namespace = if source.classifier(owner).is_some() {
                        crate::symbol_source::SymbolNamespace::Classifier(owner)
                    } else {
                        crate::symbol_source::SymbolNamespace::Package(owner)
                    };
                    let record = source.classifier_symbols(namespace, root_name);
                    let root = record
                        .classifier_name
                        .filter(|root| candidates.contains(root))?;
                    Some((
                        self.libraries.canonical_source_type_name(root),
                        record.classifier_declaration.clone(),
                    ))
                })
                .collect::<Vec<_>>();
            debug_assert!(!roots.is_empty());

            // One completion per selected declaration: two typealiases that complete to the same
            // classifier, or an alias and its own target, are distinct candidates.
            let mut completed: Vec<ImportedCompletion> = Vec::new();
            for (root, declaration) in roots {
                let alias = selected_alias_from_declaration(root, declaration.as_ref());
                let declared_alias = match &declaration {
                    Some(crate::libraries::ClassifierDeclaration::TypeAlias(binding)) => {
                        Some(binding.clone())
                    }
                    _ => None,
                };
                let binding = self.commit_classifier_suffix(
                    source,
                    ResolvedQualifier::Classifier(root),
                    root_name,
                    segments,
                    alias.as_ref().ok().cloned().flatten(),
                    QualifiedRoot::CompletePath,
                );
                let InheritedNestedClassifier::Found(classifier) = binding.0 else {
                    nearest_miss.get_or_insert(binding);
                    continue;
                };
                let Ok(_) = alias else {
                    return CompleteImportedSelection::Selected(Self::invalid_alias_selection(
                        root_name,
                    ));
                };
                let selected_alias = binding.2;
                let classifier_segment = binding.3;
                if completed.iter().any(|previous| {
                    previous.candidate.classifier == classifier
                        && same_selected_alias(previous.alias.as_ref(), selected_alias.as_ref())
                        && previous.classifier_segment == classifier_segment
                }) {
                    continue;
                }
                completed.push(ImportedCompletion {
                    candidate: ScopedClassifier::new(
                        classifier,
                        declared_alias.filter(|_| classifier == root),
                    ),
                    alias: selected_alias,
                    classifier_segment,
                });
            }

            match completed.len() {
                0 => {}
                1 => {
                    let completion = completed.pop().expect("one completed type path");
                    return CompleteImportedSelection::Selected((
                        InheritedNestedClassifier::Found(completion.candidate.classifier),
                        None,
                        completion.alias,
                        completion.classifier_segment,
                    ));
                }
                _ => {
                    return CompleteImportedSelection::Ambiguous(
                        completed
                            .into_iter()
                            .map(|completion| completion.candidate)
                            .collect(),
                    );
                }
            }
        }
        CompleteImportedSelection::None(nearest_miss)
    }

    fn enclosing_nested_type_name(&self, name: &str) -> Option<TypeName> {
        // Probe the current class and its structural lexical owners in nearest-first order. Each
        // owner's companion object contributes its static classifier scope right after the owner.
        let source = self.fed_source();
        self.lexical_source_class_names()
            .into_iter()
            .find_map(|outer| self.static_rung_nested_type_name(&source, outer, name))
    }

    /// A nested classifier of one lexical class rung: the owner's own nested classifiers, then
    /// those of its companion object (kotlinc's `staticScope`, then `companionStaticScope`).
    fn static_rung_nested_type_name(
        &self,
        source: &CachedCompositeSource<'_>,
        owner: TypeName,
        name: &str,
    ) -> Option<TypeName> {
        let own = type_name_nested_child(owner, name);
        if source.classifier(own).is_some() {
            return Some(own);
        }
        let companion = source.classifier(owner)?.companion_object.as_ref()?.1;
        let nested = type_name_nested_child(companion, name);
        source.classifier(nested).is_some().then_some(nested)
    }

    /// Classifier declarations visible in a classifier header before package/import lookup. The
    /// current classifier is recursively visible, as are its own nested declarations and siblings
    /// owned by enclosing lexical classifiers. Supertype-list resolution does not install this
    /// context; primary-constructor parameter declarations do.
    fn classifier_header_lexical_type_name(&self, name: &str) -> Option<TypeName> {
        let owner = self.classifier_header?.owner;
        if owner.nested_segment_ref() == name {
            return Some(owner);
        }
        let source = self.fed_source();
        if let Some(nested) = self.static_rung_nested_type_name(&source, owner, name) {
            return Some(nested);
        }
        let mut enclosing = owner.nested_owner();
        while let Some(candidate_owner) = enclosing {
            if let Some(candidate) =
                self.static_rung_nested_type_name(&source, candidate_owner, name)
            {
                return Some(candidate);
            }
            enclosing = candidate_owner.nested_owner();
        }
        None
    }

    /// Enters `owner`'s classifier header at its primary constructor, returning the header to
    /// restore once the header has been checked.
    pub(super) fn enter_classifier_header(
        &mut self,
        owner: Option<TypeName>,
    ) -> Option<ClassifierHeader> {
        let part = ClassifierHeaderPart::PrimaryConstructor;
        std::mem::replace(
            &mut self.classifier_header,
            owner.map(|owner| ClassifierHeader { owner, part }),
        )
    }

    /// Moves the current classifier header on to its type-parameter bounds.
    pub(super) fn enter_classifier_type_parameter_bounds(&mut self) {
        if let Some(header) = &mut self.classifier_header {
            header.part = ClassifierHeaderPart::TypeParameterBounds;
        }
    }

    /// Inherited nested classifiers visible in the current classifier header part (see
    /// [`ClassifierHeaderPart`]). They rank with the lexical class rungs, ahead of the file and imports.
    fn classifier_header_inherited_type(&self, name: &str) -> InheritedNestedClassifier {
        let mut owner = self.classifier_header.and_then(|header| match header.part {
            ClassifierHeaderPart::PrimaryConstructor => Some(header.owner),
            ClassifierHeaderPart::TypeParameterBounds => header.owner.nested_owner(),
        });
        while let Some(candidate_owner) = owner {
            match self.inherited_nested_type_for_owner(name, candidate_owner) {
                InheritedNestedClassifier::NotFound => {}
                found => return found,
            }
            owner = candidate_owner.nested_owner();
        }
        InheritedNestedClassifier::NotFound
    }

    fn invalid_alias_selection(
        name: &str,
    ) -> (
        InheritedNestedClassifier,
        Option<ClassifierMiss>,
        Option<SelectedTypeAlias>,
        Option<u32>,
    ) {
        (
            InheritedNestedClassifier::Ambiguous,
            Some(ClassifierMiss::Unresolved(UnresolvedSegment::new(name, 0))),
            None,
            None,
        )
    }

    pub(super) fn select_classifier(
        &self,
        scope: &CheckerScope<'_>,
        name: &str,
    ) -> InheritedNestedClassifier {
        self.select_classifier_binding(scope, name).0
    }

    fn selected_alias_from_identity(
        &self,
        identity: TypeName,
        classifier: TypeName,
    ) -> SelectedAliasProvenance {
        selected_alias_from_expansion(identity, classifier, self.source_alias_binding(identity))
            .map(Some)
    }

    /// Classifier and alias provenance from the current-package rung. The package namespace and
    /// source lookup name identify the declaration before the target classifier is selected, so an
    /// alias keeps its own stable identity even when the provider normalizes the classifier facet to
    /// the alias target.
    fn selected_same_package_classifier(
        &self,
        name: &str,
    ) -> Option<(TypeName, SelectedAliasProvenance)> {
        let namespace = crate::symbol_source::SymbolNamespace::Package(self.source_package_name());
        let record = self.fed_source().classifier_symbols(namespace, name);
        let classifier = self
            .libraries
            .canonical_source_type_name(record.classifier_name?);
        let alias =
            selected_alias_from_declaration(classifier, record.classifier_declaration.as_ref());
        Some((classifier, alias))
    }

    /// Alias provenance from the exact star/default import rung that selected `classifier`.
    fn selected_imported_type_alias(
        &self,
        name: &str,
        classifier: TypeName,
        mode: QualifiedRoot,
    ) -> SelectedAliasProvenance {
        let source = self.fed_source();
        for level in &self.import_levels {
            let candidates = level
                .packages
                .iter()
                .filter_map(|&package| {
                    let record = source.classifier_symbols(
                        crate::symbol_source::SymbolNamespace::Package(package),
                        name,
                    );
                    record
                        .classifier_name
                        .filter(|_| !level.builtins_only || record.builtin_classifier)
                        .map(|target| {
                            (
                                record.classifier_declaration.clone(),
                                self.binding_identity(target, mode),
                            )
                        })
                })
                .collect::<Vec<_>>();
            if candidates.is_empty() {
                continue;
            }
            if mode.skips_ambiguous_rung() {
                let mut distinct: Vec<(TypeName, Option<TypeName>)> = Vec::new();
                for (declaration, target) in &candidates {
                    let alias_identity =
                        declaration
                            .as_ref()
                            .and_then(|declaration| match declaration {
                                crate::libraries::ClassifierDeclaration::TypeAlias(alias) => {
                                    Some(alias.identity)
                                }
                                crate::libraries::ClassifierDeclaration::Ordinary(_) => None,
                            });
                    if !distinct.contains(&(*target, alias_identity)) {
                        distinct.push((*target, alias_identity));
                    }
                }
                if distinct.len() > 1 {
                    continue;
                }
            }
            if candidates
                .iter()
                .any(|(_, candidate)| *candidate != classifier)
            {
                return Err(InvalidAliasProvenance);
            }
            let mut ordinary = false;
            let mut selected: Option<SelectedTypeAlias> = None;
            for (declaration, _) in candidates {
                let Some(declaration) = declaration else {
                    // The selected provider did not publish alias provenance. Do not reinterpret
                    // that classifier through an equally named declaration from another source.
                    return Err(InvalidAliasProvenance);
                };
                let Some(alias) = selected_alias_from_declaration(classifier, Some(&declaration))?
                else {
                    // An ordinary classifier is the complete selected declaration, not missing
                    // alias provenance. Multiple provider/package records may normalize onto one
                    // common semantic classifier; the target-equality check above has already
                    // proved that identity. A same-target alias still conflicts with the ordinary
                    // declaration.
                    if selected.is_some() {
                        return Err(InvalidAliasProvenance);
                    }
                    ordinary = true;
                    continue;
                };
                if ordinary {
                    return Err(InvalidAliasProvenance);
                }
                match &selected {
                    None => selected = Some(alias),
                    Some(previous)
                        if previous.identity == alias.identity
                            && previous.formals == alias.formals
                            && previous.expansion == alias.expansion
                            && previous.expansion_spelling == alias.expansion_spelling => {}
                    Some(_) => return Err(InvalidAliasProvenance),
                }
            }
            return if ordinary { Ok(None) } else { Ok(selected) };
        }
        Ok(None)
    }

    fn selected_lexical_type_alias(
        &self,
        scope: &CheckerScope<'_>,
        name: &str,
    ) -> Option<Result<(TypeName, SelectedTypeAlias), InvalidAliasProvenance>> {
        if let Some(alias) = scope.type_alias(name) {
            return Some(Ok((
                alias.target,
                SelectedTypeAlias {
                    identity: None,
                    formals: alias.formals,
                    expansion: alias.expansion,
                    expansion_spelling: alias.expansion_spelling,
                },
            )));
        }
        let identity = self.lexical_source_alias_identity(name)?;
        let Some(binding) = self.source_alias_binding(identity) else {
            return Some(Err(InvalidAliasProvenance));
        };
        Some(Ok((
            binding.target,
            SelectedTypeAlias {
                identity: Some(binding.identity),
                formals: binding.formals,
                expansion: binding.expansion,
                expansion_spelling: binding.expansion_spelling,
            },
        )))
    }

    fn selected_scoped_type_alias(
        &self,
        scope: &CheckerScope<'_>,
        name: &str,
        classifier: TypeName,
    ) -> Result<SelectedTypeAlias, InvalidAliasProvenance> {
        let identity = self
            .scoped_source_alias_identity(scope, name)
            .ok_or(InvalidAliasProvenance)?;
        self.selected_alias_from_identity(identity, classifier)?
            .ok_or(InvalidAliasProvenance)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selected_alias_rejects_missing_or_mismatched_provider_contracts() {
        let alias = crate::types::type_name("fixture/Alias");
        let target = crate::types::type_name("fixture/Target");
        let other = crate::types::type_name("fixture/Other");
        assert!(selected_alias_from_expansion(alias, target, None).is_err());
        assert!(selected_alias_from_expansion(
            alias,
            target,
            Some(crate::libraries::AliasExpansion {
                identity: alias,
                declaration_name: None,
                target: other,
                formals: vec!["T".to_string()],
                expansion: Ty::obj_name(other),
                expansion_spelling: Default::default(),
            }),
        )
        .is_err());
    }

    #[test]
    fn ordinary_declaration_may_normalize_to_a_different_classifier_identity() {
        let declaration = crate::types::type_name("platform/Declaration");
        let classifier = crate::types::type_name("common/Classifier");
        assert!(matches!(
            selected_alias_from_declaration(
                classifier,
                Some(&crate::libraries::ClassifierDeclaration::Ordinary(
                    declaration
                )),
            ),
            Ok(None)
        ));
    }
}
