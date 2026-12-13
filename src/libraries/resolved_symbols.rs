//! The symbol facets a package or classifier exposes to the resolver.

use super::{
    ClassifierDeclaration, FunctionInfo, FunctionSet, LibraryType, PropertyInfo, PropertySet,
};
use crate::types::TypeName;

/// The callable half of a [`ResolvedSymbols`].
#[derive(Clone, Default)]
pub enum Callables {
    #[default]
    None,
    Functions(FunctionSet),
    Properties(PropertySet),
    Both {
        functions: FunctionSet,
        properties: PropertySet,
    },
}

impl Callables {
    pub fn from_parts(functions: FunctionSet, properties: PropertySet) -> Self {
        match (
            functions.overloads.is_empty(),
            properties.overloads.is_empty(),
        ) {
            (true, true) => Self::None,
            (false, true) => Self::Functions(functions),
            (true, false) => Self::Properties(properties),
            (false, false) => Self::Both {
                functions,
                properties,
            },
        }
    }

    pub fn into_parts(self) -> (FunctionSet, PropertySet) {
        match self {
            Self::None => (FunctionSet::default(), PropertySet::default()),
            Self::Functions(functions) => (functions, PropertySet::default()),
            Self::Properties(properties) => (FunctionSet::default(), properties),
            Self::Both {
                functions,
                properties,
            } => (functions, properties),
        }
    }

    pub fn functions(&self) -> &[FunctionInfo] {
        match self {
            Self::Functions(functions) | Self::Both { functions, .. } => &functions.overloads,
            Self::None | Self::Properties(_) => &[],
        }
    }

    pub fn properties(&self) -> &[PropertyInfo] {
        match self {
            Self::Properties(properties) | Self::Both { properties, .. } => &properties.overloads,
            Self::None | Self::Functions(_) => &[],
        }
    }

    /// The candidates of several records' facets, concatenated in record order.
    pub fn concat<'a>(parts: impl IntoIterator<Item = &'a Callables>) -> Self {
        let mut functions = FunctionSet::default();
        let mut properties = PropertySet::default();
        for part in parts {
            functions.overloads.extend(part.functions().iter().cloned());
            properties
                .overloads
                .extend(part.properties().iter().cloned());
        }
        Self::from_parts(functions, properties)
    }
}

/// What a fully-qualified name resolves to in a [`crate::symbol_source::SymbolSource`] — the
/// platform-neutral namespace record (the spec's top-level memo value). Kotlin has TWO namespaces
/// (classifier vs callable) and one name can occupy both at once, so this is a RECORD: the `classifier`
/// (at most one) AND the `callables`. The resolver forms candidate FQNs from the import scope, queries
/// `resolve_symbols` per fqn, and selects by syntactic position (type → classifier; call → callables ∪
/// the classifier's constructors, then property-`invoke` fallback; value → property / object).
#[derive(Clone, Default)]
pub struct ResolvedSymbols {
    /// Resolved classifier identity. This is carried by the record instead of reconstructed from the
    /// queried spelling: a lexical scope may expose `Local` whose declaration identity is
    /// `pkg/Owner$Local`, and a typealias spelling denotes its target. Providers and scopes therefore
    /// return exactly the same record and the selection loop does not need an origin-specific branch.
    pub classifier_name: Option<TypeName>,
    /// Exact declaration that supplied `classifier_name`, including a typealias's already-decoded
    /// expansion. Providers record whether the declaration was ordinary or an alias; consumers do
    /// not infer that semantic fact from identity equality or perform another lookup after
    /// selection.
    pub classifier_declaration: Option<ClassifierDeclaration>,
    /// Shared with the type-name memo, so cloning a record never deep-clones the classifier.
    pub classifier: Option<std::sync::Arc<LibraryType>>,
    /// The winning classifier was declared in a `.kotlin_builtins` fragment.
    ///
    /// This is part of the classifier facet. A composite keeps the flag of the child that supplied
    /// the classifier; a later child's builtins declaration does not mark an earlier one.
    pub builtin_classifier: bool,
    pub callables: Callables,
    /// A package's written `companion fun/val C.name` declarations under this name. Kotlin names
    /// them only through their associated classifier (`C.name`), once the package brings them into
    /// scope, so they are kept out of `callables`: an unqualified or value-receiver call never
    /// sees them. Each candidate is receiver-less and carries its `associated_classifier`.
    pub companion_extensions: Callables,
    /// A declaration that is importable but has no classifier or callable candidate, such as a
    /// primitive typealias or enum entry.
    pub importable_declaration: bool,
}

/// The classifier half of a [`ResolvedSymbols`]: the declaration that occupies a key's classifier
/// namespace, without that key's callables. A provider that can answer this half alone avoids
/// building the callable half for a query that never reads it; [`ResolvedSymbols`] carries the
/// same four fields, so the two halves cannot disagree about which classifier a key denotes.
#[derive(Clone, Default)]
pub struct ClassifierFacet {
    /// See [`ResolvedSymbols::classifier_name`].
    pub classifier_name: Option<TypeName>,
    /// See [`ResolvedSymbols::classifier_declaration`].
    pub classifier_declaration: Option<ClassifierDeclaration>,
    /// See [`ResolvedSymbols::classifier`].
    pub classifier: Option<std::sync::Arc<LibraryType>>,
    /// See [`ResolvedSymbols::builtin_classifier`].
    pub builtin_classifier: bool,
}

impl ClassifierFacet {
    /// The classifier this key declares at `internal`. A typealias occupies its source key but
    /// names its expanded classifier, so a different `classifier_name` declares nothing here.
    pub fn declared_at(&self, internal: TypeName) -> Option<std::sync::Arc<LibraryType>> {
        (self.classifier_name == Some(internal))
            .then(|| self.classifier.clone())
            .flatten()
    }
}

impl ResolvedSymbols {
    /// The classifier half of this record.
    pub fn classifier_facet(&self) -> ClassifierFacet {
        ClassifierFacet {
            classifier_name: self.classifier_name,
            classifier_declaration: self.classifier_declaration.clone(),
            classifier: self.classifier.clone(),
            builtin_classifier: self.builtin_classifier,
        }
    }

    /// Nothing resolves this name (both namespaces empty).
    pub fn is_empty(&self) -> bool {
        self.classifier_name.is_none()
            && self.classifier.is_none()
            && matches!(self.callables, Callables::None)
            && matches!(self.companion_extensions, Callables::None)
            && !self.importable_declaration
    }
}
