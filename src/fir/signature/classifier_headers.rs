//! A classifier's resolved header and the declaration order of its direct supertypes.
//!
//! Kotlin walks a classifier's supertypes in the order they are written, and that order decides
//! the order of inherited members and bridges. The resolved header keeps the superclass apart from
//! the interfaces, so it also records the superclass's slot among them. The index answers what a
//! recorded classifier declares from here: its direct supertypes and its type arguments' variance.

use super::super::{HeaderSyntaxArena, HeaderTypeId, ResolvedTy};
use super::{
    DeclarationId, ResolvedClassifierContextParameter, ResolvedModuleIndex, UnpublishableType,
};
use crate::fir::ResolvedInterfaceDelegation;
use crate::types::{Ty, TypeName};

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ResolvedClassifierHeader {
    pub declaration_name: Option<crate::types::ClassifierDeclarationName>,
    pub declaration: DeclarationId,
    pub classifier: TypeName,
    pub superclass: Option<ResolvedTy>,
    /// How many of [`Self::interfaces`] the declaration lists before its superclass.
    interfaces_before_superclass: u32,
    pub interfaces: Box<[ResolvedTy]>,
    pub interface_delegations: Box<[ResolvedInterfaceDelegation]>,
    /// Constructor-supplied implicit receivers available to every instance body, in source order.
    pub context_parameters: Box<[ResolvedClassifierContextParameter]>,
    /// Closed direct subclass identities for a sealed classifier. Pass 1 computes this from stable
    /// declarations; common-IR lowering copies it without reopening a symbol table.
    pub sealed_subclasses: Box<[TypeName]>,
    /// Whether a KLIB dependency declares a classifier of this identity too, which this
    /// declaration replaces where the program links a library's references to it.
    redeclares_dependency: bool,
}

/// A classifier's resolved superclass and how many declared interfaces precede it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct DeclaredSuperclass {
    pub(crate) ty: Ty,
    pub(crate) interfaces_before: u32,
}

impl DeclaredSuperclass {
    pub(crate) fn after(ty: Ty, interfaces_before: usize) -> Self {
        Self {
            ty,
            interfaces_before: u32::try_from(interfaces_before)
                .expect("a classifier's interface count fits u32"),
        }
    }
}

/// How many of `supertypes` are written before the superclass: `base` when it is written with a
/// constructor call, else the one at ordinal `listed`. An implicit superclass comes first.
pub(crate) fn superclass_slot(
    syntax: &HeaderSyntaxArena,
    supertypes: &[HeaderTypeId],
    base: Option<HeaderTypeId>,
    listed: Option<usize>,
) -> Option<usize> {
    let Some(base) = base else {
        return Some(listed.unwrap_or(0));
    };
    let base_start = syntax.ty(base)?.span.lo;
    supertypes.iter().try_fold(0, |before, supertype| {
        Some(before + usize::from(syntax.ty(*supertype)?.span.lo < base_start))
    })
}

impl ResolvedClassifierHeader {
    /// Whether a KLIB dependency declares a classifier of this identity, which this declaration
    /// replaces at link: the program's own module wins every signature it declares.
    pub(crate) fn redeclares_dependency(&self) -> bool {
        self.redeclares_dependency
    }

    /// The interfaces the declaration lists before its superclass.
    pub(crate) fn interfaces_written_before_superclass(&self) -> &[ResolvedTy] {
        &self.interfaces[..self.interfaces_before_superclass as usize]
    }

    /// The direct supertypes in declaration order: the superclass in its written slot among the
    /// interfaces.
    pub(crate) fn declared_supertypes(&self) -> impl Iterator<Item = ResolvedTy> + '_ {
        let (before, after) = self
            .interfaces
            .split_at(self.interfaces_written_before_superclass().len());
        before
            .iter()
            .copied()
            .chain(self.superclass)
            .chain(after.iter().copied())
    }
}

impl ResolvedModuleIndex {
    /// Direct supertypes already recorded for `classifier`. `None` means this index has no
    /// hierarchy for that classifier; an empty list means the recorded hierarchy has no parent
    /// other than the implicit `Any`.
    pub fn recorded_direct_supertypes(&self, classifier: TypeName) -> Option<Vec<TypeName>> {
        let declaration = self.classifier_declaration(classifier)?;
        let hierarchy = self.classifier_hierarchy(declaration)?;
        Some(
            hierarchy
                .iter()
                .filter(|entry| entry.depth == 1)
                .map(|entry| entry.classifier)
                .collect(),
        )
    }

    /// Declaration-site variance of a recorded classifier's type argument at `index`, counting
    /// its own parameters first and then the ones it captures, as [`Ty::type_args`] does.
    pub fn recorded_type_argument_variance(
        &self,
        classifier: TypeName,
        index: usize,
    ) -> Option<crate::types::TypeVariance> {
        let declaration = self.classifier_declaration(classifier)?;
        let parameter = *self.classifier_type_arguments(declaration)?.get(index)?;
        Some(self.type_parameter_header(parameter)?.flags.variance())
    }

    pub(crate) fn publish_classifier_declaration_name(
        &mut self,
        declaration: DeclarationId,
        name: crate::types::ClassifierDeclarationName,
    ) {
        let header = self
            .classifiers
            .get_mut(&declaration)
            .expect("a declaration name belongs to a published classifier header");
        assert!(
            header.declaration_name.replace(name).is_none(),
            "a classifier may publish its declaration name only once"
        );
    }

    /// Record that a KLIB dependency declares a classifier of `declaration`'s identity too.
    pub(crate) fn publish_dependency_redeclaration(&mut self, declaration: DeclarationId) {
        self.classifiers
            .get_mut(&declaration)
            .expect("a redeclaration belongs to a published classifier header")
            .redeclares_dependency = true;
    }

    pub(crate) fn publish_classifier_header(
        &mut self,
        declaration: DeclarationId,
        classifier: TypeName,
        superclass: Option<DeclaredSuperclass>,
        interfaces: impl IntoIterator<Item = Ty>,
        interface_delegations: impl IntoIterator<Item = ResolvedInterfaceDelegation>,
        context_parameters: impl IntoIterator<
            Item = (Option<Box<str>>, crate::types::ContextParameterKind, Ty),
        >,
        sealed_subclasses: impl IntoIterator<Item = TypeName>,
    ) -> Result<(), UnpublishableType> {
        let interfaces_before_superclass = superclass.map_or(0, |parent| parent.interfaces_before);
        let superclass = superclass
            .map(|parent| ResolvedTy::new(parent.ty))
            .transpose()?;
        let interfaces = interfaces
            .into_iter()
            .map(ResolvedTy::new)
            .collect::<Result<Vec<_>, _>>()?
            .into_boxed_slice();
        assert!(
            interfaces_before_superclass as usize <= interfaces.len(),
            "a superclass slot must lie within the declared interfaces"
        );
        let interface_delegations = interface_delegations
            .into_iter()
            .collect::<Vec<_>>()
            .into_boxed_slice();
        let context_parameters = context_parameters
            .into_iter()
            .map(|(name, kind, ty)| {
                Ok(ResolvedClassifierContextParameter {
                    name,
                    kind,
                    ty: ResolvedTy::new(ty)?,
                })
            })
            .collect::<Result<Vec<_>, UnpublishableType>>()?
            .into_boxed_slice();
        let sealed_subclasses = sealed_subclasses
            .into_iter()
            .collect::<Vec<_>>()
            .into_boxed_slice();
        self.publish_classifier_identity(declaration, classifier);
        assert!(
            self.classifiers
                .insert(
                    declaration,
                    ResolvedClassifierHeader {
                        declaration_name: None,
                        declaration,
                        classifier,
                        superclass,
                        interfaces_before_superclass,
                        interfaces,
                        interface_delegations,
                        context_parameters,
                        sealed_subclasses,
                        redeclares_dependency: false,
                    },
                )
                .is_none(),
            "a stable classifier may publish only one semantic header"
        );
        Ok(())
    }
}
