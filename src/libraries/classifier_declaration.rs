//! Declaration provenance attached to a resolved classifier facet, including typealias expansion.

use crate::types::{ClassifierDeclarationName, Ty, TypeName};

/// The already-selected declaration whose own name is required. An ordinary classifier and an
/// alias may share a flattened identity while occupying different semantic declaration keys.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ClassifierDeclarationKey {
    Ordinary(TypeName),
    TypeAlias(TypeName),
}

/// A source alias's retained expansion before a use selects its target classifier.
#[derive(Clone, Debug, PartialEq)]
pub struct TypeAliasTemplate {
    pub declaration_name: Option<ClassifierDeclarationName>,
    pub formals: Vec<String>,
    pub expansion: Ty,
}

/// A classpath typealias expansion as a selected use site needs it.
#[derive(Clone, Debug, PartialEq)]
pub struct AliasExpansion {
    /// Stable qualified identity of the alias declaration. Source spelling is resolved to this
    /// identity before the template is selected.
    pub identity: TypeName,
    /// The alias's own declared container and exact segment, independent of its target.
    /// `None` means that the selected snapshot supplies no declaration-name evidence.
    /// Provider copies share this immutable fact, keeping the enclosing declaration enums compact.
    pub declaration_name: Option<std::sync::Arc<ClassifierDeclarationName>>,
    /// The alias's target classifier. A template applies only when the spelling that named it
    /// actually resolved to this classifier.
    pub target: TypeName,
    /// The alias's semantic type-parameter identities, in declaration order: the substitution
    /// domain. Source spellings remain declaration metadata and need not equal these identities.
    pub formals: Vec<String>,
    /// The target applied to its arguments, with alias parameters represented as `Ty::TyParam`.
    pub expansion: Ty,
    /// Source spellings inherited by arguments in the expansion.
    pub expansion_spelling: crate::spelling::Spelled,
}

impl AliasExpansion {
    /// Apply this selected declaration's template to the checked type arguments.
    pub(crate) fn apply(&self, arguments: &[Ty]) -> Option<Ty> {
        if self.formals.len() != arguments.len() {
            return None;
        }
        let bindings = self
            .formals
            .iter()
            .map(crate::types::TyParamName::from)
            .zip(arguments.iter().copied())
            .collect::<crate::types::TyParamBindings>();
        Some(crate::types::ty_subst_alias_expansion(
            self.expansion,
            &bindings,
        ))
    }
}

/// A provider may normalize an ordinary platform declaration onto a common semantic classifier
/// (for example a JVM class onto its Kotlin classifier). That is distinct from a source typealias:
/// consumers use this tagged provenance instead of inferring alias-ness from differing declaration
/// and classifier identities.
#[derive(Clone, Debug, PartialEq)]
pub enum ClassifierDeclaration {
    Ordinary(TypeName),
    TypeAlias(AliasExpansion),
}

/// The source classifier denoted by a resolved type-alias expansion.
///
/// Function types keep their semantic arity and suspend family here. JVM continuation-bearing
/// descriptors are representation details and never participate in this identity.
pub(crate) fn type_alias_target_classifier(expansion: Ty) -> Option<TypeName> {
    match expansion.non_null() {
        Ty::Unit => Some(crate::types::type_name("kotlin/Unit")),
        Ty::Nothing => Some(crate::types::type_name("kotlin/Nothing")),
        expansion => {
            super::function_classifiers::supertype_classifier(expansion).kotlin_class_internal()
        }
    }
}
