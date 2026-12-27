//! Types and signatures proven publishable at the Pass-1 boundary.

use crate::types::Ty;

/// A type proven suitable for publication. The field is private: pending/error types and a call's
/// inference variables cannot be manufactured by users of the resolved module index.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ResolvedTy(Ty);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum UnpublishableType {
    Pending,
    Error,
    /// A call's inference variable outlived that call's solver. Only the solver owns it, so no
    /// declaration, caller or backend may receive it, not even approximated by its bound.
    InferenceVariable,
}

impl ResolvedTy {
    pub fn new(ty: Ty) -> Result<Self, UnpublishableType> {
        // A capture lives only while the member access that made it is checked; what is published
        // is the projection that reads the same values.
        let ty = ty.canonical_semantic().approximate_captures();
        if ty.mentions_pending() {
            Err(UnpublishableType::Pending)
        } else if ty.mentions_error() {
            Err(UnpublishableType::Error)
        } else if ty.mentions_type_variable() {
            Err(UnpublishableType::InferenceVariable)
        } else {
            Ok(Self(ty))
        }
    }

    pub const fn get(self) -> Ty {
        self.0
    }

    /// The types of a run of published types.
    pub fn types(published: &[Self]) -> Vec<Ty> {
        published.iter().map(|ty| ty.0).collect()
    }
}

/// Expansion of a published type alias. [`ResolvedTy`] rejects a type that mentions an error, so
/// an unresolved right-hand side is [`Error`](Self::Error): the alias is still in the index, and
/// one lookup applies [`Ty::Error`](Ty::Error).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ResolvedAliasExpansion {
    Type(ResolvedTy),
    Error,
}

impl ResolvedAliasExpansion {
    pub const fn get(self) -> Ty {
        match self {
            Self::Type(ty) => ty.get(),
            Self::Error => Ty::Error,
        }
    }

    /// Publish `ty`, recording an error expansion instead of rejecting it.
    pub fn from_type(ty: Ty) -> Result<Self, UnpublishableType> {
        match ResolvedTy::new(ty) {
            Ok(ty) => Ok(Self::Type(ty)),
            Err(UnpublishableType::Error) => Ok(Self::Error),
            Err(reason) => Err(reason),
        }
    }

    /// An error expansion is stored and still reported, so the alias stays a failed declaration
    /// and its right-hand side diagnostic is kept.
    pub fn publication(self) -> Result<(), UnpublishableType> {
        match self {
            Self::Error => Err(UnpublishableType::Error),
            Self::Type(_) => Ok(()),
        }
    }
}

/// The declaration's exposed result and any distinct checking context for its own inferred body.
/// Both views have removed solver-local parameters; only the exposed view approximates anonymous
/// implementation types. Callers, metadata and ABI consume `published` exclusively.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DeclarationResultTypes {
    pub published: ResolvedTy,
    pub inferred_body_result: Option<ResolvedTy>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ResolvedSignature {
    pub parameters: Box<[ResolvedTy]>,
    pub result: ResolvedTy,
    /// Declaration-owned body evidence before anonymous exposure, with solver-local parameters
    /// removed. This is checking context, never a caller-visible result or emitted ABI slot.
    pub(super) inferred_body_result: Option<ResolvedTy>,
    /// The typealias an inferred result was reached through, kotlinc's abbreviation attribute on
    /// the result type (`val text = StringBuilder()` has type `java.lang.StringBuilder`
    /// abbreviated as `kotlin.text.StringBuilder`). It never takes part in type identity: only
    /// `@Metadata` reads it, as the declaration's `abbreviatedType`.
    pub result_abbreviation: Option<ResolvedTypeAbbreviations>,
    /// The typealias application an explicit result is written as (`fun names(): Names`). A
    /// call's result carries it, so a declaration inferred from that call records it as well.
    pub declared_result_alias: Option<crate::libraries::DeclaredResultAlias>,
}

/// A typealias application that abbreviates a resolved type: the alias's qualified identity and
/// its type arguments, in the alias's own parameter order.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ResolvedTypeAbbreviation {
    pub alias: crate::types::TypeName,
    pub arguments: Box<[Ty]>,
    /// Expanded-type argument indices from the inferred result root to the node abbreviated by
    /// `alias`. Constructor aliases abbreviate the root and therefore carry an empty path; a
    /// class literal through `Alias<T>` abbreviates the represented `KClass` argument at `[0]`.
    pub argument_path: Box<[u32]>,
    /// The alias use is marked `?` (`Names?`, `Foo<T>?`). An alias whose own expansion is
    /// nullable (`typealias MaybeNames = Names?`) abbreviates a nullable type unmarked.
    pub marked_nullable: bool,
}

/// The typealias applications an inferred result is spelled through: kotlinc attaches an
/// abbreviation to every node of the result that was reached through an alias, so a result can
/// carry several, each at its own `argument_path`. It also carries the parameter names a written
/// function type gave the result's occurrences. Never empty.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ResolvedTypeAbbreviations {
    abbreviations: Box<[ResolvedTypeAbbreviation]>,
    parameter_names: Option<Box<crate::ir::CastParameterNames>>,
}

impl ResolvedTypeAbbreviations {
    /// The abbreviations of one result, or `None` when it has none.
    pub fn new(abbreviations: impl IntoIterator<Item = ResolvedTypeAbbreviation>) -> Option<Self> {
        Self::with_parameter_names(abbreviations, None)
    }

    /// The abbreviations and written parameter names of one result, or `None` when it has neither.
    pub fn with_parameter_names(
        abbreviations: impl IntoIterator<Item = ResolvedTypeAbbreviation>,
        parameter_names: Option<crate::ir::CastParameterNames>,
    ) -> Option<Self> {
        let abbreviations: Box<[_]> = abbreviations.into_iter().collect();
        let parameter_names = parameter_names
            .filter(|names| !names.is_empty())
            .map(Box::new);
        (!abbreviations.is_empty() || parameter_names.is_some()).then_some(Self {
            abbreviations,
            parameter_names,
        })
    }

    pub fn iter(&self) -> impl Iterator<Item = &ResolvedTypeAbbreviation> {
        self.abbreviations.iter()
    }

    /// The names a written function type gave the result's occurrences, by position.
    pub fn parameter_names(&self) -> Option<&crate::ir::CastParameterNames> {
        self.parameter_names.as_deref()
    }

    /// The abbreviation of the result root itself.
    pub fn root(&self) -> Option<&ResolvedTypeAbbreviation> {
        self.abbreviations
            .iter()
            .find(|abbreviation| abbreviation.argument_path.is_empty())
    }

    /// The same abbreviations, for the result's argument `index`: each path gains the step down.
    pub fn below(self, index: u32) -> Self {
        Self {
            abbreviations: self
                .abbreviations
                .into_vec()
                .into_iter()
                .map(|mut abbreviation| {
                    let mut path = Vec::with_capacity(abbreviation.argument_path.len() + 1);
                    path.push(index);
                    path.extend_from_slice(&abbreviation.argument_path);
                    abbreviation.argument_path = path.into_boxed_slice();
                    abbreviation
                })
                .collect(),
            parameter_names: self
                .parameter_names
                .map(|names| Box::new((*names).below(index as usize))),
        }
    }
}

impl From<ResolvedTypeAbbreviation> for ResolvedTypeAbbreviations {
    fn from(abbreviation: ResolvedTypeAbbreviation) -> Self {
        Self {
            abbreviations: Box::new([abbreviation]),
            parameter_names: None,
        }
    }
}

impl ResolvedTypeAbbreviation {
    /// An alias application that abbreviates the result root itself.
    pub fn root(
        alias: crate::types::TypeName,
        arguments: Box<[Ty]>,
        marked_nullable: bool,
    ) -> Self {
        Self {
            alias,
            arguments,
            argument_path: Box::new([]),
            marked_nullable,
        }
    }
}

impl ResolvedSignature {
    pub(crate) fn inferred_body_result(&self) -> Option<ResolvedTy> {
        self.inferred_body_result
    }

    /// The typealias application the result is spelled through at its root: the explicit
    /// result's alias, or the abbreviation an inferred result was reached through.
    pub(crate) fn result_alias(&self) -> Option<crate::libraries::DeclaredResultAlias> {
        self.result_abbreviation
            .as_ref()
            .and_then(ResolvedTypeAbbreviations::root)
            .map(|abbreviation| {
                crate::libraries::DeclaredResultAlias::new(
                    abbreviation.alias,
                    &abbreviation.arguments,
                    abbreviation.marked_nullable,
                )
            })
            .or(self.declared_result_alias)
    }

    pub fn new(
        parameters: impl IntoIterator<Item = Ty>,
        result: Ty,
    ) -> Result<Self, UnpublishableType> {
        let parameters = parameters
            .into_iter()
            .map(ResolvedTy::new)
            .collect::<Result<Vec<_>, _>>()?
            .into_boxed_slice();
        Ok(Self {
            parameters,
            result: ResolvedTy::new(result)?,
            inferred_body_result: None,
            result_abbreviation: None,
            declared_result_alias: None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{ResolvedTy, UnpublishableType};
    use crate::fx_hash::HashMap;
    use crate::types::{ty_subst, Ty, TyParamName};

    fn variable() -> Ty {
        Ty::type_variable(
            TyParamName::new("\0call:T"),
            Ty::nullable(Ty::obj("kotlin/Any")),
        )
    }

    #[test]
    fn an_inference_variable_is_rejected_at_the_root_and_nested() {
        let rejected = UnpublishableType::InferenceVariable;
        for ty in [
            variable(),
            Ty::nullable(variable()),
            Ty::fun(vec![Ty::Int], variable()),
            Ty::fun(vec![variable()], Ty::Unit),
            Ty::obj_args("kotlin/collections/List", &[variable()]),
            Ty::obj_args(
                "kotlin/collections/Map",
                &[Ty::String, Ty::fun(Vec::new(), variable())],
            ),
            Ty::ty_param("OuterT", variable()),
            Ty::obj_args(
                "kotlin/collections/List",
                &[Ty::ty_param("OuterT", Ty::nullable(variable()))],
            ),
            Ty::ty_param("OuterT", Ty::ty_param("InnerT", variable())),
        ] {
            assert_eq!(ResolvedTy::new(ty), Err(rejected), "{ty:?}");
        }
    }

    #[test]
    fn a_variable_bounded_by_an_ordinary_type_is_still_rejected() {
        let bounded = Ty::type_variable(TyParamName::new("\0call:T"), Ty::String);
        assert_eq!(
            ResolvedTy::new(Ty::obj_args("kotlin/collections/List", &[bounded])),
            Err(UnpublishableType::InferenceVariable)
        );
    }

    #[test]
    fn declaration_type_parameters_and_solved_calls_publish() {
        let declared = Ty::ty_param("T", Ty::nullable(Ty::obj("kotlin/Any")));
        let list_of_declared = Ty::obj_args("kotlin/collections/List", &[declared]);
        let bounded_by_declared = Ty::ty_param("R", Ty::obj_args("kotlin/Comparable", &[declared]));
        for published in [declared, list_of_declared, bounded_by_declared] {
            assert_eq!(
                ResolvedTy::new(published).map(ResolvedTy::get),
                Ok(published)
            );
        }

        let unsolved = Ty::obj_args("kotlin/collections/List", &[variable()]);
        let solved = ty_subst(
            unsolved,
            &HashMap::from_iter([(TyParamName::new("\0call:T"), Ty::String)]),
        );
        let expected = Ty::obj_args("kotlin/collections/List", &[Ty::String]);
        assert_eq!(solved, expected);
        assert_eq!(ResolvedTy::new(solved).map(ResolvedTy::get), Ok(expected));
    }
}
