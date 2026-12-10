//! Import-scope ownership and callable views over one scope-tower level.

use super::{classifier_scope, imported_object_member_symbols, SymbolResolver};
use crate::libraries::{
    Callables, FunctionInfo, FunctionSet, Origin, PropKind, PropertyInfo, PropertySet,
    ResolvedSymbols,
};
use crate::symbol_source::{SymbolNamespace, SymbolSource};
use crate::types::TypeName;

#[derive(Clone, Debug)]
pub(crate) struct CallableImport {
    owner: SymbolNamespace,
    declared_name: String,
}

impl CallableImport {
    pub(crate) fn new(owner: SymbolNamespace, declared_name: String) -> Self {
        Self {
            owner,
            declared_name,
        }
    }
}

/// Name-aware import scope for unqualified top-level and extension callables.
#[derive(Clone, Debug)]
pub(crate) struct FunctionImportScope {
    /// Every explicit import of a visible name, in import order. Callables imported under one name
    /// from several owners are all candidates at the explicit level, as in kotlinc.
    explicit: crate::fx_hash::HashMap<String, Vec<CallableImport>>,
    /// Callable precedence: own package, explicit stars, Kotlin default stars, platform defaults.
    levels: [Vec<TypeName>; 4],
    /// Classifier precedence. Builtin classifiers outrank explicit stars; see
    /// [`classifier_scope::classifier_precedence_levels`].
    classifier_levels: Vec<classifier_scope::ClassifierImportLevel>,
}

impl FunctionImportScope {
    pub(crate) fn new(
        explicit_imports: impl IntoIterator<Item = (String, CallableImport)>,
        levels: [Vec<TypeName>; 4],
    ) -> Self {
        let classifier_levels = classifier_scope::classifier_precedence_levels(&levels);
        let mut explicit = crate::fx_hash::HashMap::<String, Vec<CallableImport>>::default();
        for (name, import) in explicit_imports {
            let imports = explicit.entry(name).or_default();
            imports.retain(|existing| {
                existing.owner != import.owner || existing.declared_name != import.declared_name
            });
            imports.push(import);
        }
        Self {
            explicit,
            levels,
            classifier_levels,
        }
    }

    pub(crate) fn has_explicit(&self, name: &str) -> bool {
        !self.explicit_targets(name).is_empty()
    }

    pub(crate) fn explicit_classifier_member_targets(&self, name: &str) -> Vec<(TypeName, String)> {
        self.explicit_targets(name)
            .into_iter()
            .filter_map(|(owner, declared_name)| match owner {
                SymbolNamespace::Classifier(owner) => Some((owner, declared_name)),
                SymbolNamespace::Package(_) => None,
            })
            .collect()
    }

    /// Every explicit import of `name`, in import order. `name$default` is the default stub of
    /// each imported callable.
    pub(crate) fn explicit_targets(&self, name: &str) -> Vec<(SymbolNamespace, String)> {
        if let Some(imports) = self.explicit.get(name) {
            return imports
                .iter()
                .map(|import| (import.owner, import.declared_name.clone()))
                .collect();
        }
        let Some(base) = name.strip_suffix("$default") else {
            return Vec::new();
        };
        self.explicit.get(base).map_or_else(Vec::new, |imports| {
            imports
                .iter()
                .map(|import| (import.owner, format!("{}$default", import.declared_name)))
                .collect()
        })
    }

    pub(crate) fn levels(&self) -> &[Vec<TypeName>; 4] {
        &self.levels
    }

    pub(crate) fn classifier_levels(&self) -> &[classifier_scope::ClassifierImportLevel] {
        &self.classifier_levels
    }
}

#[derive(Clone, Copy)]
pub(super) enum FunctionScopeRef<'a> {
    Flat(&'a [TypeName]),
    Imports(&'a FunctionImportScope),
}

impl FunctionScopeRef<'_> {
    pub(super) fn package_count(self) -> usize {
        match self {
            Self::Flat(packages) => packages.len(),
            Self::Imports(scope) => {
                scope.explicit.len() + scope.levels.iter().map(Vec::len).sum::<usize>()
            }
        }
    }
}

/// The shared unqualified-name resolution loop. Each caller applies its own classifier or callable
/// selection rules to the namespace-separated records returned for this one scope rung.
pub(super) fn symbols_at_scope_level(
    src: &dyn SymbolSource,
    name: &str,
    packages: &[TypeName],
    owners_may_be_classifiers: bool,
) -> Vec<std::sync::Arc<ResolvedSymbols>> {
    packages
        .iter()
        .filter_map(|pkg| {
            // An explicit star import (`import a.b.C.*`) names a package or a classifier. A
            // classifier brings its static-scope callables into scope, as the explicit
            // `import a.b.C.name` already does through the same namespace.
            let classifier = owners_may_be_classifiers
                .then(|| src.classifier(*pkg))
                .flatten();
            let Some(classifier) = classifier else {
                let record = src.symbols(SymbolNamespace::Package(*pkg), name);
                return (!record.is_empty()).then_some(record);
            };
            // An object's own members are what a star import of it names (kotlinc reports the
            // import itself and still resolves them). A class contributes only its static scope,
            // never the members of its companion object, which `C.member` reaches through the
            // companion instance.
            let record = if classifier.is_object() {
                imported_object_member_symbols(src, *pkg, name)
                    .unwrap_or_else(|| src.symbols(SymbolNamespace::Classifier(*pkg), name))
            } else {
                without_companion_object_members(
                    &src.symbols(SymbolNamespace::Classifier(*pkg), name),
                )
            };
            (!record.is_empty()).then_some(record)
        })
        .collect()
}

/// `record` without the callables that dispatch on a companion object's instance.
fn without_companion_object_members(
    record: &std::sync::Arc<ResolvedSymbols>,
) -> std::sync::Arc<ResolvedSymbols> {
    let (mut functions, mut properties) = record.callables.clone().into_parts();
    let declared = functions.overloads.len() + properties.overloads.len();
    functions
        .overloads
        .retain(|function| function.callable.singleton_dispatch.is_none());
    properties
        .overloads
        .retain(|property| property.getter.singleton_dispatch.is_none());
    if functions.overloads.len() + properties.overloads.len() == declared {
        return std::sync::Arc::clone(record);
    }
    let mut filtered = (**record).clone();
    filtered.callables = Callables::from_parts(functions, properties);
    std::sync::Arc::new(filtered)
}

fn has_callables(record: &ResolvedSymbols) -> bool {
    !matches!(record.callables, Callables::None)
}

pub(super) fn symbols_in_function_scope(
    src: &dyn SymbolSource,
    name: &str,
    scope: FunctionScopeRef<'_>,
) -> Vec<std::sync::Arc<ResolvedSymbols>> {
    symbol_levels_in_function_scope(src, name, scope)
        .into_iter()
        .next()
        .unwrap_or_default()
}

pub(super) fn symbol_levels_in_function_scope(
    src: &dyn SymbolSource,
    name: &str,
    scope: FunctionScopeRef<'_>,
) -> Vec<Vec<std::sync::Arc<ResolvedSymbols>>> {
    tagged_symbol_levels_in_function_scope(src, name, scope)
        .into_iter()
        .map(|level| level.symbols)
        .collect()
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum FunctionScopeLevelKind {
    Flat,
    Explicit,
    CurrentPackage,
    Import,
}

impl FunctionScopeLevelKind {
    pub(super) fn ambiguity_checks(self) -> bool {
        matches!(self, Self::Import)
    }

    pub(super) fn callable_scope_rung(self) -> crate::libraries::CallableScopeRung {
        match self {
            Self::Flat => crate::libraries::CallableScopeRung::Unscoped,
            Self::Explicit => crate::libraries::CallableScopeRung::ExplicitImport,
            Self::CurrentPackage => crate::libraries::CallableScopeRung::CurrentPackage,
            Self::Import => crate::libraries::CallableScopeRung::Import,
        }
    }
}

pub(super) struct FunctionScopeLevel {
    pub(super) kind: FunctionScopeLevelKind,
    pub(super) rank: u32,
    pub(super) symbols: Vec<std::sync::Arc<ResolvedSymbols>>,
}

impl FunctionScopeLevel {
    /// Whether the file brings this level into scope itself: its own package, an explicit import
    /// or an explicit star import, rather than a default import.
    pub(super) fn is_written_scope(&self) -> bool {
        match self.kind {
            FunctionScopeLevelKind::Explicit | FunctionScopeLevelKind::CurrentPackage => true,
            FunctionScopeLevelKind::Import => self.rank == EXPLICIT_STAR_IMPORT_RANK,
            FunctionScopeLevelKind::Flat => false,
        }
    }
}

/// The rank of the explicit star imports in [`FunctionImportScope`]'s callable levels.
pub(super) const EXPLICIT_STAR_IMPORT_RANK: u32 = 1;

pub(super) fn tagged_symbol_levels_in_function_scope(
    src: &dyn SymbolSource,
    name: &str,
    scope: FunctionScopeRef<'_>,
) -> Vec<FunctionScopeLevel> {
    declaration_levels_in_function_scope(src, name, scope)
        .into_iter()
        .filter_map(|mut level| {
            if matches!(
                level.kind,
                FunctionScopeLevelKind::CurrentPackage | FunctionScopeLevelKind::Import
            ) {
                level.symbols.retain(|record| has_callables(record));
            }
            (!level.symbols.is_empty()).then_some(level)
        })
        .collect()
}

/// One name inventory retains every declaration facet. Callable-only consumers keep their
/// established filtered view through `tagged_symbol_levels_in_function_scope`.
pub(super) fn declaration_levels_in_function_scope(
    src: &dyn SymbolSource,
    name: &str,
    scope: FunctionScopeRef<'_>,
) -> Vec<FunctionScopeLevel> {
    match scope {
        FunctionScopeRef::Flat(packages) => {
            let records = symbols_at_scope_level(src, name, packages, false);
            (!records.is_empty())
                .then_some(FunctionScopeLevel {
                    kind: FunctionScopeLevelKind::Flat,
                    rank: 0,
                    symbols: records,
                })
                .into_iter()
                .collect()
        }
        FunctionScopeRef::Imports(imports) => {
            let mut result = Vec::new();
            let mut explicit = Vec::new();
            for (owner, declared_name) in imports.explicit_targets(name) {
                let record = match owner {
                    SymbolNamespace::Classifier(classifier) => {
                        imported_object_member_symbols(src, classifier, &declared_name)
                            .unwrap_or_else(|| src.symbols(owner, &declared_name))
                    }
                    SymbolNamespace::Package(_) => src.symbols(owner, &declared_name),
                };
                crate::trace_compiler!(
                    "resolve",
                    "import scope {name}: explicit target={:?}.{} empty={}",
                    owner,
                    declared_name,
                    record.is_empty()
                );
                if !record.is_empty() {
                    explicit.push(record);
                }
            }
            if !explicit.is_empty() {
                result.push(FunctionScopeLevel {
                    kind: FunctionScopeLevelKind::Explicit,
                    rank: 0,
                    symbols: explicit,
                });
            }
            for (index, level) in imports.levels().iter().enumerate() {
                let records = symbols_at_scope_level(
                    src,
                    name,
                    level,
                    u32::try_from(index).is_ok_and(|rank| rank == EXPLICIT_STAR_IMPORT_RANK),
                );
                if !records.is_empty() {
                    crate::trace_compiler!(
                        "resolve",
                        "import scope {name}: level packages={} records={}",
                        level.len(),
                        records.len()
                    );
                    result.push(FunctionScopeLevel {
                        rank: u32::try_from(index).expect("import scope depth exceeds u32"),
                        kind: if index == 0 {
                            FunctionScopeLevelKind::CurrentPackage
                        } else {
                            FunctionScopeLevelKind::Import
                        },
                        symbols: records,
                    });
                }
            }
            result
        }
    }
}

pub(super) fn callables_from_symbols(symbols: &[std::sync::Arc<ResolvedSymbols>]) -> Callables {
    let mut functions = FunctionSet::default();
    let mut properties = PropertySet::default();
    for record in symbols {
        functions
            .overloads
            .extend(record.callables.functions().iter().cloned());
        properties
            .overloads
            .extend(record.callables.properties().iter().cloned());
    }
    Callables::from_parts(functions, properties)
}

/// Keep the candidates of the nearest scope-tower level among `candidates`, the ones that fit a
/// call or a reference. That level owns the use: a farther fitting declaration never competes
/// with a nearer one on specificity or conversion cost, and a nearer level whose declarations do
/// not fit leaves the use to the next.
pub(crate) fn retain_nearest_scope_level<T>(
    candidates: &mut Vec<T>,
    level: impl Fn(&T) -> (u8, u32),
) {
    if let Some(nearest) = candidates.iter().map(&level).min() {
        candidates.retain(|candidate| level(candidate) == nearest);
    }
}

/// Keep the functions of the level that owns the family, the level of its first candidate: what a
/// query about the family the source names sees, as opposed to a selection, which falls through.
pub(super) fn owning_scope_level(mut functions: Vec<FunctionInfo>) -> Vec<FunctionInfo> {
    if let Some(owner) = functions.first().map(scope_level) {
        functions.retain(|function| scope_level(function) == owner);
    }
    functions
}

/// The distinct values that the nearest scope-tower level among `fitting` produces, in order: the
/// [`retain_nearest_scope_level`] rule for a use that only needs what its candidates produce.
pub(crate) fn nearest_level_distinct<T: PartialEq>(fitting: Vec<((u8, u32), T)>) -> Vec<T> {
    let nearest = fitting.iter().map(|(level, _)| *level).min();
    let mut distinct = Vec::new();
    for (level, value) in fitting {
        if Some(level) == nearest && !distinct.contains(&value) {
            distinct.push(value);
        }
    }
    distinct
}

/// The nearest-first scope-tower position of the level that offers `function`.
pub(crate) fn scope_level(function: &FunctionInfo) -> (u8, u32) {
    function.scope_rung.selection_key(function.scope_rank)
}

/// Whether two candidates are one declaration reached twice: by its stable or source identity,
/// else its external identity, else its realized coordinates.
pub(crate) fn same_callable_declaration(left: &FunctionInfo, right: &FunctionInfo) -> bool {
    if let (Some(left), Some(right)) = (left.stable_declaration, right.stable_declaration) {
        return left == right;
    }
    if let (Some(left), Some(right)) = (left.source_member, right.source_member) {
        return left == right;
    }
    if let (Some(left), Some(right)) = (
        left.callable.external_identity,
        right.callable.external_identity,
    ) {
        return left == right;
    }
    left.kind == right.kind
        && left.callable.owner == right.callable.owner
        && left.callable.name == right.callable.name
        && left.callable.descriptor == right.callable.descriptor
}

/// Whether a classpath callable is visible for an unqualified call in `fn_scope`.
pub(super) fn fn_in_scope(o: &FunctionInfo, fn_scope: Option<FunctionScopeRef<'_>>) -> bool {
    if !matches!(o.callable.origin, Origin::Library) {
        return true;
    }
    match fn_scope {
        None => true,
        Some(FunctionScopeRef::Flat(scope)) => scope
            .iter()
            .any(|&package| o.callable.owner_package_matches_name(package)),
        Some(FunctionScopeRef::Imports(_)) => true,
    }
}

/// Materialize one scope level's functions when the consumer needs ownership of the full set.
fn function_set_from_symbols(symbols: &[std::sync::Arc<ResolvedSymbols>]) -> FunctionSet {
    let capacity = symbols
        .iter()
        .map(|record| record.callables.functions().len())
        .sum();
    let mut overloads = Vec::with_capacity(capacity);
    for record in symbols {
        overloads.extend(record.callables.functions().iter().cloned());
    }
    FunctionSet { overloads }
}

/// Function overloads borrowed in the same record order as the materialized callable union.
/// Receiver walks filter a level down to applicable extensions, so they copy only retained
/// candidates rather than every overload in every record.
pub(super) fn level_functions(
    symbols: &[std::sync::Arc<ResolvedSymbols>],
) -> impl Iterator<Item = &FunctionInfo> {
    symbols
        .iter()
        .flat_map(|record| record.callables.functions().iter())
}

/// Property overloads borrowed in record order.
pub(super) fn level_properties(
    symbols: &[std::sync::Arc<ResolvedSymbols>],
) -> impl Iterator<Item = &PropertyInfo> {
    symbols
        .iter()
        .flat_map(|record| record.callables.properties().iter())
}

impl SymbolResolver<'_> {
    /// [`Self::top_level_candidates`]. Every candidate already carries the scope rung of the
    /// level that offers it, so one selection ranks the family against candidates from another
    /// family on the same scope tower (a classifier's constructors).
    pub(crate) fn ranked_top_level_candidates(&self, name: &str) -> Vec<FunctionInfo> {
        self.top_level_candidates(name)
    }

    /// The receiver-less function overloads named `name` on the scope tower, from the level that
    /// owns the name outward, each stamped with its level's scope rung. Selection, not lookup,
    /// decides which level is the first with an applicable candidate: as in kotlinc's tower, an
    /// explicitly imported `ByteString(vararg Byte)` that does not accept the arguments leaves the
    /// call to a current-package `ByteString(ByteBuffer)`.
    pub(crate) fn top_level_candidates(&self, name: &str) -> Vec<FunctionInfo> {
        let (functions, _) = self.top_level_tower(name);
        crate::trace_compiler!(
            "resolve",
            "top-level candidate inventory {name}: {:?}",
            functions
                .overloads
                .iter()
                .map(|function| (
                    function.kind,
                    function.callable.owner.render(),
                    function.callable.name.as_str(),
                    function.semantic_params(),
                    function.semantic_receiver(),
                    function
                        .generic_sig
                        .as_ref()
                        .map(|signature| signature.formal_bounds.as_slice()),
                    function.scope_rung,
                    function.scope_rank,
                ))
                .collect::<Vec<_>>()
        );
        functions
            .into_top_level()
            // `$default` is a physical realization attached to its source declaration, never a
            // source-level overload candidate. Letting it into this family can select a synthetic
            // by declaration order and later append `$default` a second time.
            .filter(|function| !function.callable.default_call)
            .collect()
    }

    /// Callable records by Kotlin scope-tower level, nearest first. A declaration with the same
    /// spelling but the wrong callable facet or an inapplicable receiver does not hide a declaration
    /// at the next level; selection, not lookup, decides which level is the first applicable one.
    pub(super) fn symbol_levels_in_scope(
        &self,
        name: &str,
    ) -> Vec<Vec<std::sync::Arc<ResolvedSymbols>>> {
        self.fn_scope
            .map(|scope| symbol_levels_in_function_scope(&self.src, name, scope))
            .unwrap_or_default()
    }

    /// [`Self::top_level_candidates`] at the level that owns `name` only. A query about the
    /// family a call names (whether it inlines a lambda, its unique stable signature) must not
    /// mix in a farther level that only a failed selection would fall through to.
    pub(crate) fn owning_level_top_level_functions(&self, name: &str) -> FunctionSet {
        FunctionSet {
            overloads: owning_scope_level(self.top_level_candidates(name)),
        }
    }

    /// The receiver-less tower named `name`: its function family from the owning level outward
    /// ([`Self::top_level_tower_functions`]) and every level's symbols, nearest first.
    pub(super) fn top_level_tower(
        &self,
        name: &str,
    ) -> (FunctionSet, Vec<Vec<std::sync::Arc<ResolvedSymbols>>>) {
        let levels = self
            .fn_scope
            .map(|scope| tagged_symbol_levels_in_function_scope(&self.src, name, scope))
            .unwrap_or_default();
        let functions = self.top_level_tower_functions(&levels);
        (
            functions,
            levels.into_iter().map(|level| level.symbols).collect(),
        )
    }

    /// The top-level properties named `name` at the nearest scope level that declares a visible
    /// one: the property facet of [`SymbolResolver::select_symbol`] on a receiver-less name,
    /// without collecting and selecting among the same name's function overloads.
    pub(crate) fn top_level_properties(&self, name: &str) -> Vec<PropertyInfo> {
        self.top_level_properties_for_access(name, super::PropertyAccess::Read)
    }

    pub(crate) fn top_level_properties_for_write(&self, name: &str) -> Vec<PropertyInfo> {
        self.top_level_properties_for_access(name, super::PropertyAccess::Write)
    }

    fn top_level_properties_for_access(
        &self,
        name: &str,
        access: super::PropertyAccess,
    ) -> Vec<PropertyInfo> {
        self.symbol_levels_in_scope(name)
            .iter()
            .map(|symbols| {
                level_properties(symbols)
                    .filter(|property| property.kind == PropKind::TopLevel)
                    .filter(|property| self.property_visible(property))
                    .filter(|property| match access {
                        super::PropertyAccess::Read => property.readable(),
                        super::PropertyAccess::Write => property.write_selectable(),
                    })
                    .cloned()
                    .collect::<Vec<_>>()
            })
            .find(|properties| !properties.is_empty())
            .unwrap_or_default()
    }

    /// The receiver-less function family of the scope tower named by `levels`, nearest first, each
    /// function stamped with the scope rung of its level. The family starts at the nearest level
    /// that declares an accessible function named `name`. An inaccessible declaration is never a
    /// successful candidate, so, as in kotlinc's tower, a level offering only inaccessible
    /// functions does not own the name and resolution continues outward: a file-private or
    /// dependency-internal `minOf` under an explicit star import leaves the default-imported
    /// `kotlin.comparisons.minOf` selectable. Every farther level offering an accessible function
    /// follows it, for selection to fall through to when no nearer candidate applies. When no
    /// level declares an accessible function, the nearest level declaring any keeps the name so
    /// the call reports the inaccessible declarations instead of an unresolved reference.
    pub(super) fn top_level_tower_functions(&self, levels: &[FunctionScopeLevel]) -> FunctionSet {
        let mut nearest_inaccessible = None;
        let mut tower = Vec::new();
        for level in levels {
            let mut functions = function_set_from_symbols(&level.symbols);
            // Extensions require a receiver. Only the receiver-less facet can own this scope
            // level or supply the inaccessible candidates retained for a bare-call diagnostic.
            if functions.top_level().next().is_none() {
                continue;
            }
            for function in &mut functions.overloads {
                function.scope_rung = level.kind.callable_scope_rung();
                function.scope_rank = level.rank;
            }
            if functions
                .top_level()
                .any(|function| self.non_member_callable_accessible(function))
            {
                // One declaration reached through two levels (a package's own declaration under a
                // star import of that package) stays one candidate, on its nearest level.
                functions.overloads.retain(|function| {
                    !tower
                        .iter()
                        .any(|nearer| same_callable_declaration(nearer, function))
                });
                tower.append(&mut functions.overloads);
            } else if tower.is_empty() {
                nearest_inaccessible.get_or_insert(functions);
            }
        }
        if tower.is_empty() {
            return nearest_inaccessible.unwrap_or_default();
        }
        FunctionSet { overloads: tower }
    }

    pub(super) fn nearest_top_level_properties(
        &self,
        levels: Vec<Vec<std::sync::Arc<ResolvedSymbols>>>,
    ) -> Vec<PropertyInfo> {
        levels
            .iter()
            .map(|symbols| {
                level_properties(symbols)
                    .filter(|property| property.kind == PropKind::TopLevel)
                    .filter(|property| self.property_visible(property))
                    .filter(|property| property.readable())
                    .cloned()
                    .collect::<Vec<_>>()
            })
            .find(|properties| !properties.is_empty())
            .unwrap_or_default()
    }
}

impl SymbolResolver<'_> {
    /// The written `companion fun/val C.name` declarations of `classifier` that this file's scope
    /// brings in. Every function is stamped with the rung and level that brought it in, so the
    /// shared overload selector decides by applicability whether a nearer level shadows a farther
    /// one. A property is the nearest level's, as for a top-level property.
    pub(super) fn scoped_companion_extensions(
        &self,
        classifier: TypeName,
        name: &str,
    ) -> (Vec<FunctionInfo>, Vec<PropertyInfo>) {
        let Some(scope) = self.fn_scope.filter(|_| self.companion_extensions) else {
            return Default::default();
        };
        let mut functions = Vec::new();
        let mut properties = Vec::new();
        for level in declaration_levels_in_function_scope(&self.src, name, scope) {
            functions.extend(
                level
                    .symbols
                    .iter()
                    .flat_map(|record| record.companion_extensions.functions())
                    .filter(|function| function.associated_classifier == Some(classifier))
                    .cloned()
                    .map(|mut function| {
                        function.scope_rung = level.kind.callable_scope_rung();
                        function.scope_rank = level.rank;
                        function
                    }),
            );
            if properties.is_empty() {
                properties.extend(
                    level
                        .symbols
                        .iter()
                        .flat_map(|record| record.companion_extensions.properties())
                        .filter(|property| property.associated_classifier == Some(classifier))
                        .cloned(),
                );
            }
        }
        (functions, properties)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::libraries::{Callables, FnKind, FunctionSet, LibraryCallable, PropertySet};
    use crate::types::Ty;

    #[test]
    fn classifier_facets_do_not_stop_callable_scope_selection() {
        struct SplitScope;
        impl SymbolSource for SplitScope {
            fn symbols(
                &self,
                namespace: SymbolNamespace,
                name: &str,
            ) -> std::sync::Arc<ResolvedSymbols> {
                let mut record = ResolvedSymbols::default();
                if namespace == SymbolNamespace::Package(crate::types::type_name("near")) {
                    let classifier = crate::types::type_name("near/Selected");
                    record.classifier_name = Some(classifier);
                    record.classifier_declaration = Some(
                        crate::libraries::ClassifierDeclaration::Ordinary(classifier),
                    );
                } else if namespace == SymbolNamespace::Package(crate::types::type_name("far")) {
                    record.callables = Callables::Functions(FunctionSet {
                        overloads: vec![FunctionInfo::plain(
                            FnKind::Extension,
                            Some(Ty::String),
                            LibraryCallable::library(
                                "far/CallsKt",
                                name,
                                vec![Ty::String],
                                Ty::Unit,
                                Ty::Unit,
                                "(Ljava/lang/String;)V",
                            ),
                        )],
                    });
                }
                std::sync::Arc::new(record)
            }
        }
        let imports = FunctionImportScope::new(
            [],
            [
                vec![crate::types::type_name("near")],
                vec![crate::types::type_name("far")],
                Vec::new(),
                Vec::new(),
            ],
        );
        for name in ["pick", "pick$default"] {
            let inventory = declaration_levels_in_function_scope(
                &SplitScope,
                name,
                FunctionScopeRef::Imports(&imports),
            );
            assert_eq!(inventory.len(), 2);
            assert_eq!(
                inventory[0].symbols[0].classifier_name,
                Some(crate::types::type_name("near/Selected"))
            );
            let callable =
                symbols_in_function_scope(&SplitScope, name, FunctionScopeRef::Imports(&imports));
            assert_eq!(callable.len(), 1);
            assert_eq!(callable[0].classifier_name, None);
            let functions = level_functions(&callable).collect::<Vec<_>>();
            assert_eq!(functions.len(), 1);
            assert_eq!(
                functions[0].callable.owner,
                crate::types::type_name("far/CallsKt")
            );
        }
    }

    #[test]
    fn overloads_are_borrowed_in_record_order() {
        let function = |owner: &str| {
            FunctionInfo::plain(
                FnKind::Extension,
                Some(Ty::String),
                LibraryCallable::library(
                    owner,
                    "pick",
                    vec![Ty::String],
                    Ty::Unit,
                    Ty::Unit,
                    "(Ljava/lang/String;)V",
                ),
            )
        };
        let record = |owners: &[&str]| {
            std::sync::Arc::new(ResolvedSymbols {
                companion_extensions: crate::libraries::Callables::None,
                builtin_classifier: false,
                classifier_name: None,
                classifier_declaration: None,
                classifier: None,
                callables: Callables::from_parts(
                    FunctionSet {
                        overloads: owners.iter().map(|owner| function(owner)).collect(),
                    },
                    PropertySet::default(),
                ),
                importable_declaration: false,
            })
        };
        let symbols = vec![
            record(&["levels/AKt", "levels/BKt"]),
            record(&[]),
            record(&["levels/CKt"]),
        ];

        let borrowed = level_functions(&symbols).collect::<Vec<_>>();
        let copied = super::callables_from_symbols(&symbols);
        assert_eq!(borrowed.len(), copied.functions().len());
        assert!(borrowed
            .iter()
            .zip(copied.functions())
            .all(|(borrowed, copied)| borrowed.callable.owner == copied.callable.owner));
        assert!(std::ptr::eq(
            borrowed[2],
            &symbols[2].callables.functions()[0]
        ));
        assert_eq!(level_properties(&symbols).count(), 0);
    }

    #[test]
    fn receiverless_scope_selection_preserves_access_and_inaccessible_fallback() {
        use crate::types::{type_name, Visibility};

        let function = |kind, owner, visibility| {
            let mut function = FunctionInfo::plain(
                kind,
                (kind == FnKind::Extension).then_some(Ty::String),
                LibraryCallable::library(
                    owner,
                    "pick",
                    if kind == FnKind::Extension {
                        vec![Ty::String]
                    } else {
                        vec![]
                    },
                    Ty::String,
                    Ty::String,
                    if kind == FnKind::Extension {
                        "(Ljava/lang/String;)Ljava/lang/String;"
                    } else {
                        "()Ljava/lang/String;"
                    },
                ),
            );
            function.visibility = visibility;
            function
        };
        let level = |rank, overloads| FunctionScopeLevel {
            kind: FunctionScopeLevelKind::Import,
            rank,
            symbols: vec![std::sync::Arc::new(ResolvedSymbols {
                callables: Callables::Functions(FunctionSet { overloads }),
                ..ResolvedSymbols::default()
            })],
        };
        let extensions = || {
            level(
                0,
                vec![function(
                    FnKind::Extension,
                    "near/ExtensionsKt",
                    Visibility::Public,
                )],
            )
        };
        let inaccessible = || {
            level(
                1,
                vec![
                    function(FnKind::TopLevel, "middle/PrivateKt", Visibility::Private),
                    function(FnKind::Extension, "middle/ExtensionsKt", Visibility::Public),
                ],
            )
        };
        let accessible = |rank, owner| {
            level(
                rank,
                vec![function(FnKind::TopLevel, owner, Visibility::Public)],
            )
        };
        let positions = |functions: &FunctionSet| {
            functions
                .overloads
                .iter()
                .map(|function| {
                    (
                        function.callable.owner,
                        function.scope_rung,
                        function.scope_rank,
                    )
                })
                .collect::<Vec<_>>()
        };
        let resolver = SymbolResolver::new(&crate::libraries::EmptySymbolSource);
        // The nearest accessible level owns the name; every farther accessible level stays in the
        // family, stamped with its own rung, for selection to fall through to.
        let selected = resolver.top_level_tower_functions(&[
            extensions(),
            inaccessible(),
            accessible(2, "far/FunctionsKt"),
            accessible(3, "farther/FunctionsKt"),
        ]);
        let import = crate::libraries::CallableScopeRung::Import;
        assert_eq!(
            positions(&selected),
            [
                (type_name("far/FunctionsKt"), import, 2),
                (type_name("farther/FunctionsKt"), import, 3),
            ]
        );
        let retained = resolver.top_level_tower_functions(&[extensions(), inaccessible()]);
        assert_eq!(
            positions(&retained),
            [
                (type_name("middle/PrivateKt"), import, 1),
                (type_name("middle/ExtensionsKt"), import, 1),
            ]
        );
        assert!(!resolver.non_member_callable_accessible(retained.top_level().next().unwrap()));
        assert!(resolver
            .top_level_tower_functions(&[extensions()])
            .overloads
            .is_empty());
    }
}
