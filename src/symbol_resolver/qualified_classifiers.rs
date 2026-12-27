//! Left-to-right binding of qualified classifier paths.
//!
//! The first segment contributes ordinary classifier-scope and root-package namespace facets. Each
//! candidate then advances through exactly one package or classifier namespace; resolution never
//! flattens the spelling or retries alternative nesting layouts. Value roots are selected before
//! this operation by expression resolution and are never reinterpreted here.

use super::*;

/// The segment at which a written classifier path stopped: its text and its zero-based position
/// in the written path, so a diagnostic can locate that segment even when the text repeats.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct UnresolvedSegment {
    pub(crate) name: String,
    pub(crate) index: u32,
}

impl UnresolvedSegment {
    pub(crate) fn new(name: impl Into<String>, index: u32) -> Self {
        Self {
            name: name.into(),
            index,
        }
    }
}

/// Why a written classifier path did not bind to one classifier.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum ClassifierMiss {
    /// The path stopped at this segment.
    Unresolved(UnresolvedSegment),
    /// Several complete classifiers are equally visible at the nearest scope rung, each with the
    /// typealias declaration that named it there.
    Ambiguous(Vec<ScopedClassifier>),
}

#[derive(Clone, Copy, Eq, PartialEq)]
pub(crate) enum ClassifierRootMode {
    Type,
    ExpressionQualifier,
    CallTarget,
}

impl ClassifierRootMode {
    /// Whether an ambiguous classifier rung yields to lower rungs instead of stopping lookup.
    pub(crate) fn skips_ambiguous_rung(self) -> bool {
        matches!(self, Self::CallTarget | Self::ExpressionQualifier)
    }
}

impl ClassifierMiss {
    /// The segment a miss stopped at; a path that failed without naming one stopped at its first
    /// segment.
    pub(crate) fn unresolved_segment(miss: Option<Self>, spelling: &str) -> UnresolvedSegment {
        match miss {
            Some(Self::Unresolved(segment)) => segment,
            _ => UnresolvedSegment::new(spelling, 0),
        }
    }
}

#[derive(Clone, Copy)]
enum ClassifierPathPrefix {
    Package(TypeName),
    Classifier(TypeName),
}

/// A completed left-to-right classifier path. `classifier_segment` is the zero-based written
/// segment where the walk first left the package namespace; it remains authoritative even when
/// the selected declaration is an alias whose expansion has different classifier nesting.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct CompletedClassifierPath {
    pub(crate) selected: ScopedClassifier,
    pub(crate) classifier_segment: u32,
}

impl CompletedClassifierPath {
    pub(crate) fn ordinary_root(classifier: TypeName) -> Self {
        Self {
            selected: ScopedClassifier::new(classifier, None),
            classifier_segment: 0,
        }
    }
}

fn alias_on_selected_classifier(
    classifier: TypeName,
    declaration: Option<&crate::libraries::ClassifierDeclaration>,
) -> Option<crate::libraries::AliasExpansion> {
    let Some(crate::libraries::ClassifierDeclaration::TypeAlias(binding)) = declaration else {
        return None;
    };
    (binding.target == classifier).then(|| binding.clone())
}

/// Advance `classifier` through direct nested-classifier `segments`, returning the first missing
/// segment without consulting inherited classifiers or retrying alternate roots.
pub(crate) fn direct_nested_classifier_suffix<'a>(
    src: &dyn SymbolSource,
    mut classifier: TypeName,
    first_index: u32,
    segments: impl IntoIterator<Item = &'a str>,
) -> Result<TypeName, UnresolvedSegment> {
    for (offset, segment) in (first_index..).zip(segments) {
        let Some(nested) = src
            .classifier_symbols(SymbolNamespace::Classifier(classifier), segment)
            .classifier_name
        else {
            return Err(UnresolvedSegment::new(segment, offset));
        };
        classifier = nested;
    }
    Ok(classifier)
}

impl SymbolResolver<'_> {
    /// Advance through `segments`, one namespace per segment. The result carries the provenance of
    /// the declaration the FINAL segment bound: `dep.Cargo` selects the `dep.Cargo` typealias
    /// itself, so package qualification keeps that alias, while `Alias.Nested` ends on a nested
    /// classifier that no alias names.
    fn advance_classifier_path(
        &self,
        mut prefix: ClassifierPathPrefix,
        segments: &[&str],
        first_segment: u32,
        mut alias: Option<crate::libraries::AliasExpansion>,
    ) -> Result<CompletedClassifierPath, UnresolvedSegment> {
        let mut classifier_segment = match prefix {
            ClassifierPathPrefix::Classifier(_) => Some(first_segment.saturating_sub(1)),
            ClassifierPathPrefix::Package(_) => None,
        };
        for (index, segment) in segments.iter().enumerate() {
            let written =
                first_segment + u32::try_from(index).expect("too many qualifier segments");
            let (classifier, declaration) = match prefix {
                ClassifierPathPrefix::Package(package) => {
                    let symbols = self
                        .src
                        .classifier_symbols(SymbolNamespace::Package(package), segment);
                    if let Some(classifier) = symbols.classifier_name {
                        classifier_segment.get_or_insert(written);
                        (classifier, symbols.classifier_declaration.clone())
                    } else if self.src.package_exists(package, segment) {
                        alias = None;
                        prefix = ClassifierPathPrefix::Package(crate::types::type_name_child(
                            package, segment,
                        ));
                        continue;
                    } else {
                        return Err(UnresolvedSegment::new(*segment, written));
                    }
                }
                ClassifierPathPrefix::Classifier(owner) => {
                    let symbols = self
                        .src
                        .classifier_symbols(SymbolNamespace::Classifier(owner), segment);
                    let Some(classifier) = symbols.classifier_name else {
                        return Err(UnresolvedSegment::new(*segment, written));
                    };
                    (classifier, symbols.classifier_declaration.clone())
                }
            };
            alias = alias_on_selected_classifier(classifier, declaration.as_ref());
            prefix = ClassifierPathPrefix::Classifier(classifier);
        }
        match prefix {
            ClassifierPathPrefix::Classifier(classifier) => Ok(CompletedClassifierPath {
                selected: ScopedClassifier::new(classifier, alias),
                classifier_segment: classifier_segment
                    .expect("a completed classifier path must retain its written boundary"),
            }),
            ClassifierPathPrefix::Package(_) => Err(UnresolvedSegment::new(
                segments.last().copied().unwrap_or_default(),
                first_segment
                    + u32::try_from(segments.len().saturating_sub(1))
                        .expect("too many qualifier segments"),
            )),
        }
    }

    /// Bind a fully qualified classifier name (`a.b.Outer.Nested`) from the root package, outside
    /// any file's imports, as a compiler argument names one.
    pub(crate) fn fully_qualified_classifier(&self, name: &str) -> Option<TypeName> {
        self.fully_qualified_declaration(name)
            .map(|selected| selected.classifier)
    }

    /// The declaration a fully qualified name binds from the root package: a classifier, or the
    /// typealias naming one, which [`ScopedClassifier::alias`] then carries.
    pub(crate) fn fully_qualified_declaration(&self, name: &str) -> Option<ScopedClassifier> {
        let segments = name
            .split('.')
            .filter(|segment| !segment.is_empty())
            .collect::<Vec<_>>();
        if segments.is_empty() {
            return None;
        }
        self.advance_classifier_path(
            ClassifierPathPrefix::Package(TypeName::ROOT),
            &segments,
            0,
            None,
        )
        .ok()
        .map(|selected| selected.selected)
    }

    /// A typealias declared in `owner`'s classifier namespace, completed through `rest`.
    ///
    /// Nested classes use the `$` identity and are not returned here. `None` means `owner` declares
    /// no typealias of that name, so another rung may still bind it. A missing later segment is
    /// `Err`: the alias already won the root, and the caller must not select a different one.
    pub(crate) fn declared_nested_alias_path(
        &self,
        owner: TypeName,
        name: &str,
        rest: &[&str],
    ) -> Option<Result<CompletedClassifierPath, UnresolvedSegment>> {
        let symbols = self
            .src
            .classifier_symbols(SymbolNamespace::Classifier(owner), name);
        let classifier = symbols.classifier_name?;
        let alias =
            alias_on_selected_classifier(classifier, symbols.classifier_declaration.as_ref())?;
        Some(self.advance_classifier_path(
            ClassifierPathPrefix::Classifier(classifier),
            rest,
            1,
            Some(alias),
        ))
    }

    /// Advance a qualified classifier path from an already selected first-segment identity.
    /// Failure is final: the caller must not retry another root or reconstruct the path spelling.
    pub(crate) fn classifier_path_from_selected_root(
        &self,
        classifier: TypeName,
        segments: &[&str],
    ) -> (Option<TypeName>, Option<UnresolvedSegment>) {
        match direct_nested_classifier_suffix(&self.src, classifier, 1, segments.iter().copied()) {
            Ok(nested) => (Some(nested), None),
            Err(segment) => (None, Some(segment)),
        }
    }

    /// Bind a qualified classifier and retain the first segment that could not advance from the
    /// selected namespace facet. Signature diagnostics consume the failed segment directly; they
    /// must not reconstruct it later from a module-wide spelling map, because import and
    /// same-package bindings are file-scoped facts. The selection keeps the alias declaration the
    /// final segment bound, whether the path reached it unqualified or through its package.
    pub(crate) fn qualified_scoped_classifier_binding_in_scope(
        &self,
        spelling: &str,
        mode: ClassifierRootMode,
    ) -> (
        CandidateSelection<ScopedClassifier>,
        Option<UnresolvedSegment>,
    ) {
        let segments = spelling
            .split(['.', '/'])
            .filter(|segment| !segment.is_empty())
            .collect::<Vec<_>>();
        let Some(&first) = segments.first() else {
            return (
                CandidateSelection::None,
                Some(UnresolvedSegment::new(spelling, 0)),
            );
        };
        // Expression qualification commits the first segment once. A missing later segment never
        // reinterprets that root as a lower-priority classifier or package.
        let root_selection = match mode {
            ClassifierRootMode::Type => self.scoped_classifier_in_scope(first),
            ClassifierRootMode::ExpressionQualifier => {
                self.scoped_expression_qualifier_in_scope(first)
            }
            ClassifierRootMode::CallTarget => self.scoped_call_classifier_in_scope(first),
        };
        match root_selection {
            CandidateSelection::Selected(root) if segments.len() == 1 => {
                return (CandidateSelection::Selected(root), None);
            }
            CandidateSelection::Selected(root) => {
                match self.advance_classifier_path(
                    ClassifierPathPrefix::Classifier(root.classifier),
                    &segments[1..],
                    1,
                    None,
                ) {
                    Ok(selected) => return (CandidateSelection::Selected(selected.selected), None),
                    Err(segment) => return (CandidateSelection::None, Some(segment)),
                }
            }
            CandidateSelection::Ambiguous => {
                return (
                    CandidateSelection::Ambiguous,
                    Some(UnresolvedSegment::new(first, 0)),
                );
            }
            CandidateSelection::None => {}
        }
        if self.src.package_exists(TypeName::ROOT, first) {
            match self.advance_classifier_path(
                ClassifierPathPrefix::Package(crate::types::type_name_child(TypeName::ROOT, first)),
                &segments[1..],
                1,
                None,
            ) {
                Ok(selected) => return (CandidateSelection::Selected(selected.selected), None),
                Err(segment) => {
                    let segment = if !segment.name.is_empty() {
                        segment
                    } else {
                        UnresolvedSegment::new(first, 0)
                    };
                    return (CandidateSelection::None, Some(segment));
                }
            }
        }
        (
            CandidateSelection::None,
            Some(UnresolvedSegment::new(first, 0)),
        )
    }

    /// Bind a type path by testing complete candidates at each classifier-scope rung. Selection
    /// happens only after the whole candidate path is applicable, so an incomplete same-named root
    /// does not hide a complete explicit-import or package path. Every completed path carries the
    /// typealias declaration on its final segment, so an ambiguity names its candidates exactly.
    pub(crate) fn qualified_type_classifier_binding_in_scope(
        &self,
        spelling: &str,
    ) -> (
        CandidateSelectionWithTies<CompletedClassifierPath>,
        Option<UnresolvedSegment>,
    ) {
        let segments = spelling
            .split(['.', '/'])
            .filter(|segment| !segment.is_empty())
            .collect::<Vec<_>>();
        let Some(&first) = segments.first() else {
            return (
                CandidateSelectionWithTies::None,
                Some(UnresolvedSegment::new(spelling, 0)),
            );
        };
        let mut failure = None;
        let mut consider = |candidates: Vec<ScopedClassifier>| {
            let mut completed: Vec<CompletedClassifierPath> = Vec::new();
            for candidate in candidates {
                let position = (candidate.scope_rung, candidate.scope_rank);
                match self.advance_classifier_path(
                    ClassifierPathPrefix::Classifier(candidate.classifier),
                    &segments[1..],
                    1,
                    candidate.alias,
                ) {
                    Ok(mut path) => {
                        (path.selected.scope_rung, path.selected.scope_rank) = position;
                        record_completed_path(&mut completed, path);
                    }
                    Err(miss) => {
                        if failure
                            .as_ref()
                            .is_none_or(|deepest: &UnresolvedSegment| miss.index > deepest.index)
                        {
                            failure = Some(miss);
                        }
                    }
                }
            }
            match completed.len() {
                0 => None,
                1 => completed.pop().map(CandidateSelectionWithTies::Selected),
                _ => Some(CandidateSelectionWithTies::Ambiguous(completed)),
            }
        };
        let selected =
            |selection: CandidateSelectionWithTies<CompletedClassifierPath>| match selection {
                CandidateSelectionWithTies::Selected(_) => (selection, None),
                CandidateSelectionWithTies::Ambiguous(_) | CandidateSelectionWithTies::None => {
                    (selection, Some(UnresolvedSegment::new(first, 0)))
                }
            };
        match self.fn_scope {
            Some(FunctionScopeRef::Imports(imports)) => {
                // Every explicit import under the root is one rung. Conflicting imports stay
                // candidates: the use site reports the ambiguity between their complete paths.
                let explicit = super::classifier_scope::explicit_classifier_candidates(
                    &self.src, imports, first,
                );
                if let Some(selection) = consider(explicit) {
                    return selected(selection);
                }
                for level in imports.classifier_levels() {
                    let candidates =
                        super::classifier_scope::scoped_classifier_candidates_at_import_level(
                            &self.src, first, level,
                        );
                    if let Some(selection) = consider(candidates) {
                        return selected(selection);
                    }
                }
            }
            Some(FunctionScopeRef::Flat(packages)) => {
                let candidates =
                    super::classifier_scope::scoped_classifier_candidates_at_scope_level(
                        &self.src, first, packages,
                    );
                if let Some(selection) = consider(candidates) {
                    return selected(selection);
                }
            }
            None => {}
        }
        if self.src.package_exists(TypeName::ROOT, first) {
            match self.advance_classifier_path(
                ClassifierPathPrefix::Package(crate::types::type_name_child(TypeName::ROOT, first)),
                &segments[1..],
                1,
                None,
            ) {
                Ok(path) => return (CandidateSelectionWithTies::Selected(path), None),
                Err(mut package_failure) => {
                    if package_failure.name.is_empty() {
                        package_failure.name = first.to_string();
                    }
                    if failure.as_ref().is_none_or(|deepest: &UnresolvedSegment| {
                        package_failure.index > deepest.index
                    }) {
                        failure = Some(package_failure);
                    }
                }
            }
        }
        (
            CandidateSelectionWithTies::None,
            failure.or_else(|| Some(UnresolvedSegment::new(first, 0))),
        )
    }
}

/// Keep one completion per selected declaration. One declaration reached through several providers
/// is one candidate; two typealiases, or an alias and its own target, are distinct declarations
/// even when they expand to the same classifier, so a use of their name is ambiguous.
fn record_completed_path(
    completed: &mut Vec<CompletedClassifierPath>,
    path: CompletedClassifierPath,
) {
    if completed.iter().any(|candidate| {
        candidate.selected.classifier == path.selected.classifier
            && candidate.classifier_segment == path.classifier_segment
            && candidate.selected.alias == path.selected.alias
    }) {
        return;
    }
    completed.push(path);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{type_name, type_name_nested_child};

    #[test]
    fn call_target_root_skips_ambiguous_star_import_level_for_qualified_nested_path() {
        struct QualifiedRootScope;

        impl SymbolSource for QualifiedRootScope {
            fn symbols(
                &self,
                namespace: SymbolNamespace,
                name: &str,
            ) -> std::sync::Arc<crate::libraries::ResolvedSymbols> {
                let internal = match namespace {
                    SymbolNamespace::Package(package)
                        if name == "Outer"
                            && ["s1", "s2", "kotlin"]
                                .iter()
                                .any(|known| package.matches(known)) =>
                    {
                        Some(crate::types::type_name_child(package, name))
                    }
                    SymbolNamespace::Classifier(owner)
                        if owner == type_name("kotlin/Outer") && name == "Nested" =>
                    {
                        Some(type_name_nested_child(owner, name))
                    }
                    _ => None,
                };
                std::sync::Arc::new(crate::libraries::ResolvedSymbols {
                    builtin_classifier: false,
                    classifier_name: internal,
                    classifier_declaration: internal
                        .map(crate::libraries::ClassifierDeclaration::Ordinary),
                    classifier: internal.map(|_| {
                        std::sync::Arc::new(crate::libraries::LibraryType::declaration_header())
                    }),
                    callables: crate::libraries::Callables::None,
                    companion_extensions: crate::libraries::Callables::None,
                    importable_declaration: false,
                })
            }
        }

        let imports = FunctionImportScope::new(
            std::iter::empty(),
            [
                vec![type_name("use")],
                vec![type_name("s1"), type_name("s2")],
                vec![type_name("kotlin")],
                Vec::new(),
            ],
        );
        let resolver = SymbolResolver::new_import_scoped_with_module(
            &crate::libraries::EmptySymbolSource,
            &QualifiedRootScope,
            &imports,
        );
        let (type_selection, type_failed) = resolver
            .qualified_scoped_classifier_binding_in_scope("Outer.Nested", ClassifierRootMode::Type);
        assert!(matches!(type_selection, CandidateSelection::Ambiguous));
        assert_eq!(type_failed.as_deref(), Some("Outer"));

        let (call_selection, call_failed) = resolver.qualified_scoped_classifier_binding_in_scope(
            "Outer.Nested",
            ClassifierRootMode::CallTarget,
        );
        match call_selection {
            CandidateSelection::Selected(selected) => {
                assert_eq!(selected.classifier, type_name("kotlin/Outer$Nested"));
            }
            _ => panic!("expected qualified CallTarget path to reach kotlin/Outer$Nested"),
        }
        assert_eq!(call_failed, None);
    }
}
