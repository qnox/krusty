//! Classifier-only traversal of the shared import scope tower.
//!
//! Classifier selection retains records without callable facets so a constructor-only name remains
//! visible and aliases resolving to one identity collapse before ambiguity is decided. The order is not the
//! callable order: a classifier declared in a `.kotlin_builtins` fragment is a simple default
//! import and outranks a star import. A stdlib class in the same package is only a default star.

use crate::symbol_source::{SymbolNamespace, SymbolSource};
use crate::types::TypeName;

use super::{CandidateSelection, FunctionScopeRef};

/// A classifier selected on the classifier tower together with the typealias declaration, when
/// any, whose record named it on the winning rung. The provenance travels with the selection, so a
/// consumer never rediscovers alias-ness from the spelling after a nearer rung already won.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ScopedClassifier {
    pub(crate) classifier: TypeName,
    pub(crate) alias: Option<crate::libraries::AliasExpansion>,
    pub(crate) scope_rung: crate::libraries::CallableScopeRung,
    pub(crate) scope_rank: u32,
}

impl ScopedClassifier {
    pub(crate) fn new(
        classifier: TypeName,
        alias: Option<crate::libraries::AliasExpansion>,
    ) -> Self {
        Self {
            classifier,
            alias,
            scope_rung: crate::libraries::CallableScopeRung::Unscoped,
            scope_rank: 0,
        }
    }
}

fn candidate_from_record(
    classifier_name: Option<TypeName>,
    declaration: Option<&crate::libraries::ClassifierDeclaration>,
) -> Option<ScopedClassifier> {
    classifier_name.map(|classifier| {
        ScopedClassifier::new(
            classifier,
            match declaration {
                Some(crate::libraries::ClassifierDeclaration::TypeAlias(alias)) => {
                    Some(alias.clone())
                }
                Some(crate::libraries::ClassifierDeclaration::Ordinary(_)) | None => None,
            },
        )
    })
}

/// Collect one candidate per declaration. Repeated records of one declaration collapse, but two
/// typealias declarations, or an alias and its own target, stay distinct even when they expand to
/// the same classifier, exactly as [`explicit_classifier_candidates`] keeps them.
fn retain_classifier_candidate(
    candidates: &mut Vec<ScopedClassifier>,
    candidate: ScopedClassifier,
) {
    let alias_identity = candidate.alias.as_ref().map(|alias| alias.identity);
    if !candidates.iter().any(|previous| {
        previous.classifier == candidate.classifier
            && previous.alias.as_ref().map(|alias| alias.identity) == alias_identity
    }) {
        candidates.push(candidate);
    }
}

/// Select the classifier facet from the same records already read for a receiver call. Import
/// classifier precedence differs from callable precedence, but never requires another name query.
fn select_from_collected_levels(
    levels: &[super::scope_level_callables::FunctionScopeLevel],
) -> CandidateSelection<ScopedClassifier> {
    use super::scope_level_callables::FunctionScopeLevelKind as Kind;
    for (kind, rank, builtin_only) in [
        (Kind::Flat, 0, false),
        (Kind::Explicit, 0, false),
        (Kind::CurrentPackage, 0, false),
        (Kind::Import, 2, true),
        (Kind::Import, 1, false),
        (Kind::Import, 2, false),
        (Kind::Import, 3, false),
    ] {
        let mut candidates = Vec::new();
        for level in levels
            .iter()
            .filter(|level| level.kind == kind && level.rank == rank)
        {
            for record in &level.symbols {
                let Some(mut candidate) = candidate_from_record(
                    record.classifier_name,
                    record.classifier_declaration.as_ref(),
                ) else {
                    continue;
                };
                if builtin_only
                    && !(record.builtin_classifier
                        && named_default_package(candidate.classifier.namespace()))
                {
                    continue;
                }
                candidate.scope_rung = level.kind.callable_scope_rung();
                candidate.scope_rank = level.rank;
                if kind == Kind::Explicit {
                    if !candidates.iter().any(|previous: &ScopedClassifier| {
                        previous.classifier == candidate.classifier
                            && previous.alias.as_ref().map(|alias| alias.identity)
                                == candidate.alias.as_ref().map(|alias| alias.identity)
                    }) {
                        candidates.push(candidate);
                    }
                } else {
                    retain_classifier_candidate(&mut candidates, candidate);
                }
            }
        }
        match choose(candidates) {
            CandidateSelection::None => {}
            selected => return selected,
        }
    }
    CandidateSelection::None
}

fn named_default_package(package: TypeName) -> bool {
    crate::resolve::KOTLIN_NAMED_DEFAULT_IMPORT_PACKAGES
        .iter()
        .any(|name| package == crate::types::type_name(&name.replace('.', "/")))
}

/// The classifier candidates `name` denotes in `owners` (packages, or classifiers whose nested
/// classifiers are in scope), each with the declaration that supplied it. Candidates naming one
/// classifier collapse before ambiguity is decided; a collapsed candidate whose records name
/// different aliases names no single alias, so it carries none.
pub(crate) fn scoped_classifier_candidates_at_scope_level<S: SymbolSource + ?Sized>(
    source: &S,
    name: &str,
    owners: &[TypeName],
) -> Vec<ScopedClassifier> {
    let mut candidates: Vec<ScopedClassifier> = Vec::new();
    for &owner in owners {
        let namespace = if source.classifier(owner).is_some() {
            SymbolNamespace::Classifier(owner)
        } else {
            SymbolNamespace::Package(owner)
        };
        let record = source.classifier_symbols(namespace, name);
        let candidate = candidate_from_record(
            record.classifier_name,
            record.classifier_declaration.as_ref(),
        );
        let Some(candidate) = candidate else {
            continue;
        };
        retain_classifier_candidate(&mut candidates, candidate);
    }
    candidates
}

/// Classifier facets of every explicit import under `name`. Callable/property-only imports do not
/// participate. Repeated imports of the same declaration collapse, but two typealias declarations
/// remain distinct even when they expand to the same classifier.
pub(crate) fn explicit_classifier_candidates<S: SymbolSource + ?Sized>(
    source: &S,
    imports: &super::FunctionImportScope,
    name: &str,
) -> Vec<ScopedClassifier> {
    let mut candidates: Vec<ScopedClassifier> = Vec::new();
    for (owner, declared_name) in imports.explicit_targets(name) {
        let record = source.classifier_symbols(owner, &declared_name);
        let Some(classifier) = record.classifier_name else {
            continue;
        };
        let alias = match &record.classifier_declaration {
            Some(crate::libraries::ClassifierDeclaration::TypeAlias(alias)) => Some(alias.clone()),
            Some(crate::libraries::ClassifierDeclaration::Ordinary(_)) | None => None,
        };
        let alias_identity = alias.as_ref().map(|alias| alias.identity);
        if !candidates.iter().any(|previous| {
            previous.classifier == classifier
                && previous.alias.as_ref().map(|alias| alias.identity) == alias_identity
        }) {
            let mut selected = ScopedClassifier::new(classifier, alias);
            selected.scope_rung = crate::libraries::CallableScopeRung::ExplicitImport;
            candidates.push(selected);
        }
    }
    candidates
}

impl<T> CandidateSelection<T> {
    pub(crate) fn map<U>(self, f: impl FnOnce(T) -> U) -> CandidateSelection<U> {
        match self {
            Self::None => CandidateSelection::None,
            Self::Selected(selected) => CandidateSelection::Selected(f(selected)),
            Self::Ambiguous => CandidateSelection::Ambiguous,
        }
    }
}

impl super::SymbolResolver<'_> {
    /// Lexical classifier declarations precede the file/import tower for a receiver alias call.
    /// The selected declaration, including an ordinary classifier that shadows an alias, is final.
    pub(super) fn scoped_receiver_constructor_classifier(
        &self,
        name: &str,
        levels: &[super::scope_level_callables::FunctionScopeLevel],
    ) -> CandidateSelection<ScopedClassifier> {
        for (rank, &owner) in self.lexical_classes.iter().enumerate() {
            let mut candidates =
                scoped_classifier_candidates_at_scope_level(&self.src, name, &[owner]);
            for candidate in &mut candidates {
                candidate.scope_rank =
                    u32::try_from(rank).expect("lexical scope depth exceeds callable rank");
            }
            match choose(candidates) {
                CandidateSelection::None => {}
                selected => return selected,
            }
        }
        select_from_collected_levels(levels)
    }

    /// [`Self::classifier_in_scope`] with the alias declaration that named the selection, if any.
    pub(crate) fn scoped_classifier_in_scope(
        &self,
        name: &str,
    ) -> CandidateSelection<ScopedClassifier> {
        select(&self.src, self.fn_scope, name)
    }

    /// Bare-call variant of [`Self::scoped_classifier_in_scope`]: an ambiguous import level
    /// contributes no constructor candidate so lower levels (such as default imports) still
    /// compete.
    pub(crate) fn scoped_call_classifier_in_scope(
        &self,
        name: &str,
    ) -> CandidateSelection<ScopedClassifier> {
        call_target(&self.src, self.fn_scope, name)
    }

    /// [`Self::scoped_classifier_in_scope`] for the root of an expression qualifier.
    pub(crate) fn scoped_expression_qualifier_in_scope(
        &self,
        name: &str,
    ) -> CandidateSelection<ScopedClassifier> {
        expression_qualifier(&self.src, self.fn_scope, name)
    }
}

/// One rung of classifier import precedence.
///
/// `builtins_only` keeps a resolved classifier only when it is declared in a `.kotlin_builtins`
/// fragment. The package list says where to look; the resolved class decides whether that look is
/// a simple import.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ClassifierImportLevel {
    pub(crate) packages: Vec<TypeName>,
    pub(crate) builtins_only: bool,
    pub(crate) callable_position: (crate::libraries::CallableScopeRung, u32),
}

impl From<Vec<TypeName>> for ClassifierImportLevel {
    fn from(packages: Vec<TypeName>) -> Self {
        Self {
            packages,
            builtins_only: false,
            callable_position: (crate::libraries::CallableScopeRung::Unscoped, 0),
        }
    }
}

/// Classifier candidates at one import rung. A builtins rung resolves the name in the builtin
/// packages, then keeps the candidate only when that class is a `.kotlin_builtins` declaration.
pub(crate) fn classifier_candidates_at_import_level<S: SymbolSource + ?Sized>(
    source: &S,
    name: &str,
    level: &ClassifierImportLevel,
) -> Vec<TypeName> {
    scoped_classifier_candidates_at_import_level(source, name, level)
        .into_iter()
        .map(|candidate| candidate.classifier)
        .collect()
}

/// [`classifier_candidates_at_import_level`] with each candidate's declaration provenance.
pub(crate) fn scoped_classifier_candidates_at_import_level<S: SymbolSource + ?Sized>(
    source: &S,
    name: &str,
    level: &ClassifierImportLevel,
) -> Vec<ScopedClassifier> {
    let mut candidates = scoped_classifier_candidates_at_scope_level(source, name, &level.packages);
    for candidate in &mut candidates {
        (candidate.scope_rung, candidate.scope_rank) = level.callable_position;
    }
    if level.builtins_only {
        candidates.retain(|candidate| {
            let (namespace, leaf) = SymbolNamespace::classifier_key(candidate.classifier);
            let record = source.classifier_symbols(namespace, leaf);
            record.builtin_classifier && record.classifier_name == Some(candidate.classifier)
        });
    }
    candidates
}

/// Classifier precedence derived from the callable import levels
/// `[own package, explicit stars, Kotlin default stars, platform defaults]`.
///
/// Own package stays first. Builtins in `kotlin`, `kotlin.annotation`, `kotlin.collections`, and
/// `kotlin.ranges` are the next rung and outrank explicit stars. Those same packages remain
/// default stars after the explicit stars, so `kotlin.collections.ArrayList` is still found when
/// no star import supplies another `ArrayList`. Callable lookup keeps the stored order, so
/// `import other.*` still outranks `kotlin.collections.map`.
pub(crate) fn classifier_precedence_levels(
    levels: &[Vec<TypeName>; 4],
) -> Vec<ClassifierImportLevel> {
    let named = levels[2]
        .iter()
        .copied()
        .filter(|&package| named_default_package(package))
        .collect();
    vec![
        ClassifierImportLevel {
            packages: levels[0].clone(),
            builtins_only: false,
            callable_position: (crate::libraries::CallableScopeRung::CurrentPackage, 0),
        },
        ClassifierImportLevel {
            packages: named,
            builtins_only: true,
            callable_position: (crate::libraries::CallableScopeRung::Import, 2),
        },
        ClassifierImportLevel {
            packages: levels[1].clone(),
            builtins_only: false,
            callable_position: (crate::libraries::CallableScopeRung::Import, 1),
        },
        ClassifierImportLevel {
            packages: levels[2].clone(),
            builtins_only: false,
            callable_position: (crate::libraries::CallableScopeRung::Import, 2),
        },
        ClassifierImportLevel {
            packages: levels[3].clone(),
            builtins_only: false,
            callable_position: (crate::libraries::CallableScopeRung::Import, 3),
        },
    ]
}

pub(super) fn select(
    source: &dyn SymbolSource,
    scope: Option<FunctionScopeRef<'_>>,
    name: &str,
) -> CandidateSelection<ScopedClassifier> {
    scoped_selection_with(source, scope, name, choose)
}

/// If `candidates` has more than one entry and exactly one of them owns a companion object in
/// `source`, return that lone companion owner's index; otherwise `None`.
pub(crate) fn unique_companion_candidate<T>(
    source: &dyn SymbolSource,
    candidates: &[T],
    classifier: impl Fn(&T) -> TypeName,
) -> Option<usize> {
    if candidates.len() <= 1 {
        return None;
    }
    let mut with_companion = candidates.iter().enumerate().filter(|(_, candidate)| {
        source
            .classifier(classifier(candidate))
            .is_some_and(|declaration| declaration.companion_object.is_some())
    });
    match (with_companion.next(), with_companion.next()) {
        (Some((index, _)), None) => Some(index),
        _ => None,
    }
}

/// [`select`] for the root of an expression qualifier (`Some.foo`). An ambiguous classifier rung
/// yields to lower rungs first (so default imports outrank ambiguous star imports); if no lower
/// rung binds a single classifier, kotlinc keeps those that also denote a value, a class with a
/// companion object, and only the remaining tie is an ambiguity: a lone companion owner is the
/// qualifier.
pub(super) fn expression_qualifier(
    source: &dyn SymbolSource,
    scope: Option<FunctionScopeRef<'_>>,
    name: &str,
) -> CandidateSelection<ScopedClassifier> {
    match scoped_selection_skipping_ambiguous_rungs(source, scope, name) {
        super::CandidateSelectionWithTies::None => CandidateSelection::None,
        super::CandidateSelectionWithTies::Selected(selected) => {
            CandidateSelection::Selected(selected)
        }
        super::CandidateSelectionWithTies::Ambiguous(mut candidates) => {
            if let Some(index) =
                unique_companion_candidate(source, &candidates, |candidate| candidate.classifier)
            {
                CandidateSelection::Selected(candidates.swap_remove(index))
            } else {
                choose(candidates)
            }
        }
    }
}

/// [`select`] for a bare call target (`Name(...)`): an ambiguous import level contributes no
/// constructor candidate so lower levels (such as default imports) still compete.
pub(super) fn call_target(
    source: &dyn SymbolSource,
    scope: Option<FunctionScopeRef<'_>>,
    name: &str,
) -> CandidateSelection<ScopedClassifier> {
    match scoped_selection_skipping_ambiguous_rungs(source, scope, name) {
        super::CandidateSelectionWithTies::None => CandidateSelection::None,
        super::CandidateSelectionWithTies::Selected(selected) => {
            CandidateSelection::Selected(selected)
        }
        super::CandidateSelectionWithTies::Ambiguous(_) => CandidateSelection::Ambiguous,
    }
}

fn scoped_selection_skipping_ambiguous_rungs(
    source: &dyn SymbolSource,
    scope: Option<FunctionScopeRef<'_>>,
    name: &str,
) -> super::CandidateSelectionWithTies<ScopedClassifier> {
    let mut first_ambiguous: Option<Vec<ScopedClassifier>> = None;
    let selection = scoped_selection_with(source, scope, name, |candidates| {
        if candidates.len() > 1 {
            first_ambiguous.get_or_insert(candidates);
            CandidateSelection::None
        } else {
            choose(candidates)
        }
    });
    match selection {
        CandidateSelection::None => match first_ambiguous {
            Some(candidates) => super::CandidateSelectionWithTies::Ambiguous(candidates),
            None => super::CandidateSelectionWithTies::None,
        },
        CandidateSelection::Selected(selected) => {
            super::CandidateSelectionWithTies::Selected(selected)
        }
        CandidateSelection::Ambiguous => {
            unreachable!("ambiguity at a rung is recorded in first_ambiguous")
        }
    }
}

fn scoped_selection_with(
    source: &dyn SymbolSource,
    scope: Option<FunctionScopeRef<'_>>,
    name: &str,
    mut choose: impl FnMut(Vec<ScopedClassifier>) -> CandidateSelection<ScopedClassifier>,
) -> CandidateSelection<ScopedClassifier> {
    match scope {
        None => CandidateSelection::None,
        Some(FunctionScopeRef::Flat(packages)) => choose(
            scoped_classifier_candidates_at_scope_level(source, name, packages),
        ),
        Some(FunctionScopeRef::Imports(imports)) => {
            match choose(explicit_classifier_candidates(source, imports, name)) {
                CandidateSelection::None => {}
                selected => return selected,
            }
            for level in imports.classifier_levels() {
                match choose(scoped_classifier_candidates_at_import_level(
                    source, name, level,
                )) {
                    CandidateSelection::None => {}
                    selected => return selected,
                }
            }
            CandidateSelection::None
        }
    }
}

fn choose(mut candidates: Vec<ScopedClassifier>) -> CandidateSelection<ScopedClassifier> {
    match candidates.len() {
        0 => CandidateSelection::None,
        1 => CandidateSelection::Selected(candidates.remove(0)),
        _ => CandidateSelection::Ambiguous,
    }
}

#[cfg(test)]
mod tests {
    use crate::types::type_name;

    #[test]
    fn named_default_classifiers_outrank_explicit_stars() {
        let levels = super::classifier_precedence_levels(&[
            vec![type_name("own")],
            vec![type_name("foo"), type_name("java/util")],
            crate::resolve::KOTLIN_DEFAULT_IMPORT_PACKAGES
                .iter()
                .map(|package| type_name(&package.replace('.', "/")))
                .collect(),
            vec![type_name("java/lang")],
        ]);
        assert_eq!(levels[0].packages, vec![type_name("own")]);
        assert!(!levels[0].builtins_only);
        assert_eq!(
            levels[1].packages,
            crate::resolve::KOTLIN_NAMED_DEFAULT_IMPORT_PACKAGES
                .iter()
                .map(|package| type_name(&package.replace('.', "/")))
                .collect::<Vec<_>>()
        );
        assert!(levels[1].builtins_only);
        assert_eq!(
            levels[2].packages,
            vec![type_name("foo"), type_name("java/util")]
        );
        assert!(!levels[2].builtins_only);
        assert_eq!(
            levels[3].packages,
            crate::resolve::KOTLIN_DEFAULT_IMPORT_PACKAGES
                .iter()
                .map(|package| type_name(&package.replace('.', "/")))
                .collect::<Vec<_>>()
        );
        assert!(!levels[3].builtins_only);
        assert_eq!(levels[4].packages, vec![type_name("java/lang")]);
        assert!(!levels[4].builtins_only);
    }

    #[test]
    fn call_classifier_lookup_skips_ambiguous_explicit_star_level_for_default_import() {
        struct PairScope;

        impl crate::symbol_source::SymbolSource for PairScope {
            fn symbols(
                &self,
                namespace: crate::symbol_source::SymbolNamespace,
                name: &str,
            ) -> std::sync::Arc<crate::libraries::ResolvedSymbols> {
                let internal = match namespace {
                    crate::symbol_source::SymbolNamespace::Package(package)
                        if name == "Pair"
                            && ["s1", "s2", "kotlin"]
                                .iter()
                                .any(|known| package.matches(known)) =>
                    {
                        Some(crate::types::type_name_child(package, name))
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

        let imports = crate::symbol_resolver::FunctionImportScope::new(
            std::iter::empty(),
            [
                vec![type_name("use")],
                vec![type_name("s1"), type_name("s2")],
                vec![type_name("kotlin")],
                Vec::new(),
            ],
        );
        let resolver = crate::symbol_resolver::SymbolResolver::new_import_scoped_with_module(
            &crate::libraries::EmptySymbolSource,
            &PairScope,
            &imports,
        );
        assert!(matches!(
            resolver.scoped_classifier_in_scope("Pair"),
            crate::symbol_resolver::CandidateSelection::Ambiguous
        ));
        match resolver.scoped_call_classifier_in_scope("Pair") {
            crate::symbol_resolver::CandidateSelection::Selected(selected) => {
                assert_eq!(selected.classifier, type_name("kotlin/Pair"));
            }
            _ => panic!("expected default-import kotlin/Pair selection in call position"),
        }
    }

    #[test]
    fn expression_qualifier_skips_ambiguous_star_level_with_companion_for_default_import() {
        struct RegexAndFooScope;

        impl crate::symbol_source::SymbolSource for RegexAndFooScope {
            fn symbols(
                &self,
                namespace: crate::symbol_source::SymbolNamespace,
                name: &str,
            ) -> std::sync::Arc<crate::libraries::ResolvedSymbols> {
                let internal = match namespace {
                    crate::symbol_source::SymbolNamespace::Package(package)
                        if (name == "Regex"
                            && ["s1", "s2", "kotlin/text"]
                                .iter()
                                .any(|known| package.matches(known)))
                            || (name == "Foo"
                                && ["s1", "s2"].iter().any(|known| package.matches(known))) =>
                    {
                        Some(crate::types::type_name_child(package, name))
                    }
                    _ => None,
                };
                let classifier = internal.map(|classifier_name| {
                    let mut library = crate::libraries::LibraryType::declaration_header();
                    if classifier_name.matches("s1/Regex")
                        || classifier_name.matches("kotlin/text/Regex")
                        || classifier_name.matches("s1/Foo")
                    {
                        library.companion_object = Some((
                            "Companion".to_string(),
                            crate::types::type_name_nested_child(classifier_name, "Companion"),
                        ));
                    }
                    std::sync::Arc::new(library)
                });
                std::sync::Arc::new(crate::libraries::ResolvedSymbols {
                    builtin_classifier: false,
                    classifier_name: internal,
                    classifier_declaration: internal
                        .map(crate::libraries::ClassifierDeclaration::Ordinary),
                    classifier,
                    callables: crate::libraries::Callables::None,
                    companion_extensions: crate::libraries::Callables::None,
                    importable_declaration: false,
                })
            }
        }

        let imports = crate::symbol_resolver::FunctionImportScope::new(
            std::iter::empty(),
            [
                vec![type_name("use")],
                vec![type_name("s1"), type_name("s2")],
                vec![type_name("kotlin/text")],
                Vec::new(),
            ],
        );
        let resolver = crate::symbol_resolver::SymbolResolver::new_import_scoped_with_module(
            &crate::libraries::EmptySymbolSource,
            &RegexAndFooScope,
            &imports,
        );
        match resolver.scoped_expression_qualifier_in_scope("Regex") {
            crate::symbol_resolver::CandidateSelection::Selected(selected) => {
                assert_eq!(selected.classifier, type_name("kotlin/text/Regex"));
            }
            _ => panic!("expected lower default-import kotlin/text/Regex qualifier"),
        }
        match resolver.scoped_expression_qualifier_in_scope("Foo") {
            crate::symbol_resolver::CandidateSelection::Selected(selected) => {
                assert_eq!(selected.classifier, type_name("s1/Foo"));
            }
            _ => panic!("expected unique companion owner s1/Foo when no lower rung matches"),
        }
    }
}
