//! `EXPOSED_TYPEALIAS_EXPANDED_TYPE`: a typealias whose effective visibility is more permissive than
//! that of a classifier its expansion mentions (`FirExposedVisibilityDeclarationChecker`).
//!
//! A declaration's effective visibility is its declared visibility narrowed by every enclosing
//! classifier's. The lattice follows kotlinc's `EffectiveVisibility`: `public` above everything,
//! `protected` (per container) and `internal` unrelated to each other, `internal & protected`
//! below both, and the private forms at the bottom. A relation kotlinc cannot decide counts as an
//! exposure, as it does there.

use super::{Checker, Span, Ty, TyKind, TypeName};
use crate::libraries::ClassifierAccess;
use crate::types::Visibility;

/// kotlinc's `EffectiveVisibility`, for the forms a classifier or alias can have.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::resolve) enum EffectiveVisibility {
    Public,
    /// `protected` in `container`.
    Protected(TypeName),
    Internal,
    /// `internal` declared inside a `protected` member of `container`.
    InternalProtected(TypeName),
    PrivateInClass,
    PrivateInFile,
}

/// How permissive one effective visibility is relative to another.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::resolve) enum Permissiveness {
    Less,
    Same,
    More,
    Unknown,
}

impl EffectiveVisibility {
    /// kotlinc's rendering of the visibility in a diagnostic.
    pub(in crate::resolve) fn name(self, container_name: &dyn Fn(TypeName) -> String) -> String {
        match self {
            Self::Public => "public".to_string(),
            Self::Protected(container) => format!("protected (in {})", container_name(container)),
            Self::Internal => "internal".to_string(),
            Self::InternalProtected(container) => {
                format!("internal & protected (in {})", container_name(container))
            }
            Self::PrivateInClass => "private-in-class".to_string(),
            Self::PrivateInFile => "private-in-file".to_string(),
        }
    }

    /// `self` relative to `other`, where `is_subclass(a, b)` says class `a` derives from `b`.
    pub(in crate::resolve) fn relation(
        self,
        other: Self,
        is_subclass: &dyn Fn(TypeName, TypeName) -> bool,
    ) -> Permissiveness {
        use Permissiveness::{Less, More, Same, Unknown};
        if self == other {
            return Same;
        }
        match (self, other) {
            (Self::Public, _) => More,
            (_, Self::Public) => Less,
            (Self::PrivateInClass, _) => Less,
            (_, Self::PrivateInClass) => More,
            (Self::PrivateInFile, _) => Less,
            (_, Self::PrivateInFile) => More,
            (Self::Internal, Self::Protected(_)) | (Self::Protected(_), Self::Internal) => Unknown,
            (Self::Internal, Self::InternalProtected(_)) => More,
            (Self::InternalProtected(_), Self::Internal) => Less,
            (Self::Protected(container), Self::InternalProtected(inner)) => {
                if container == inner || is_subclass(inner, container) {
                    More
                } else {
                    Unknown
                }
            }
            (Self::InternalProtected(inner), Self::Protected(container)) => {
                if container == inner || is_subclass(inner, container) {
                    Less
                } else {
                    Unknown
                }
            }
            (Self::Protected(container), Self::Protected(other)) => {
                if is_subclass(other, container) {
                    More
                } else if is_subclass(container, other) {
                    Less
                } else {
                    Unknown
                }
            }
            (Self::InternalProtected(a), Self::InternalProtected(b)) => {
                if is_subclass(b, a) {
                    More
                } else if is_subclass(a, b) {
                    Less
                } else {
                    Unknown
                }
            }
            (Self::Internal, Self::Internal) => Same,
        }
    }

    /// The visibility of a member of this one that declares `inner`.
    pub(in crate::resolve) fn narrowed_by(
        self,
        inner: Self,
        is_subclass: &dyn Fn(TypeName, TypeName) -> bool,
    ) -> Self {
        match inner.relation(self, is_subclass) {
            Permissiveness::Less | Permissiveness::Same => inner,
            Permissiveness::More => self,
            Permissiveness::Unknown => match (self, inner) {
                (Self::Internal, Self::Protected(container))
                | (Self::Protected(container), Self::Internal) => {
                    Self::InternalProtected(container)
                }
                _ => inner,
            },
        }
    }
}

impl Checker<'_> {
    /// The effective visibility a declaration of `access` has when it is declared in `container`
    /// (`None` at the top level of a file).
    pub(in crate::resolve) fn declared_visibility(
        access: ClassifierAccess,
        container: Option<TypeName>,
    ) -> Option<EffectiveVisibility> {
        Some(match access {
            ClassifierAccess::Public => EffectiveVisibility::Public,
            ClassifierAccess::Internal => EffectiveVisibility::Internal,
            ClassifierAccess::Protected => EffectiveVisibility::Protected(container?),
            ClassifierAccess::Private if container.is_some() => EffectiveVisibility::PrivateInClass,
            ClassifierAccess::Private => EffectiveVisibility::PrivateInFile,
            // A Java package-private declaration has no Kotlin effective visibility to compare.
            ClassifierAccess::PackagePrivate => return None,
        })
    }

    /// The classifier a declaration is nested in, from its recorded lexical ownership.
    pub(in crate::resolve) fn declaring_classifier(
        name: Option<&crate::types::ClassifierDeclarationName>,
    ) -> Option<TypeName> {
        match name? {
            crate::types::ClassifierDeclarationName::Nested { owner, .. } => Some(*owner),
            crate::types::ClassifierDeclarationName::TopLevel { .. } => None,
        }
    }

    /// The classifier's own declared name, as kotlinc renders it.
    pub(in crate::resolve) fn classifier_display_name(&self, classifier: TypeName) -> String {
        match self
            .resolver()
            .classifier(classifier)
            .and_then(|shape| shape.declaration_name.clone())
        {
            Some(name) => name.name().to_string(),
            None => classifier.segment(),
        }
    }

    /// The effective visibility of the classifier `classifier`: its own declared visibility narrowed
    /// by each enclosing classifier's.
    pub(in crate::resolve) fn classifier_effective_visibility(
        &self,
        classifier: TypeName,
    ) -> Option<(EffectiveVisibility, TypeName)> {
        let shape = self.resolver().classifier(classifier)?;
        let container = Self::declaring_classifier(shape.declaration_name.as_ref());
        let own = Self::declared_visibility(shape.access, container)?;
        let Some(container) = container else {
            return Some((own, classifier));
        };
        let (enclosing, origin) = self.classifier_effective_visibility(container)?;
        let effective = enclosing.narrowed_by(own, &|a, b| self.obj_name_is_subtype(a, b));
        let introduced_by = if effective == enclosing && own != enclosing {
            origin
        } else {
            classifier
        };
        Some((effective, introduced_by))
    }

    /// The first classifier in `ty` (`argument` once below the outermost type), its arguments, or a
    /// function type's components whose effective visibility is less permissive than, or unrelated
    /// to, `target`.
    fn exposed_classifier_at(
        &self,
        ty: Ty,
        target: EffectiveVisibility,
        argument: bool,
    ) -> Option<(TypeName, TypeName, EffectiveVisibility, bool)> {
        let is_subclass = |a, b| self.obj_name_is_subtype(a, b);
        match ty.non_null().kind() {
            TyKind::Obj(classifier, arguments) => {
                if let Some((visibility, origin)) = self.classifier_effective_visibility(classifier)
                {
                    if matches!(
                        visibility.relation(target, &is_subclass),
                        Permissiveness::Less | Permissiveness::Unknown
                    ) {
                        return Some((classifier, origin, visibility, argument));
                    }
                }
                arguments
                    .as_slice()
                    .iter()
                    .find_map(|argument| self.exposed_classifier_at(*argument, target, true))
            }
            TyKind::InProjection(inner)
            | TyKind::OutProjection(inner)
            | TyKind::StarProjection(inner)
            | TyKind::MutabilityFlexible(inner) => {
                self.exposed_classifier_at(inner, target, argument)
            }
            TyKind::Fun(signature) => signature
                .params
                .iter()
                .copied()
                .chain(std::iter::once(signature.ret))
                .find_map(|component| self.exposed_classifier_at(component, target, true)),
            _ => None,
        }
    }

    /// The first classifier in `ty` (`argument` once below the outermost type), its arguments, or a function type's components whose
    /// effective visibility is less permissive than, or unrelated to, `alias`.
    fn exposed_classifier(
        &self,
        ty: Ty,
        alias: EffectiveVisibility,
        argument: bool,
    ) -> Option<(String, EffectiveVisibility, bool, bool)> {
        let (classifier, origin, visibility, argument) =
            self.exposed_classifier_at(ty, alias, argument)?;
        Some((
            self.classifier_display_name(origin),
            visibility,
            argument,
            origin != classifier,
        ))
    }

    /// The classifier identity in `ty` whose effective visibility is less permissive than, or
    /// unrelated to, `target`, together with its effective visibility.
    pub(in crate::resolve) fn exposed_classifier_identity(
        &self,
        ty: Ty,
        target: EffectiveVisibility,
    ) -> Option<(TypeName, EffectiveVisibility)> {
        self.exposed_classifier_at(ty, target, false)
            .map(|(_, origin, visibility, _)| (origin, visibility))
    }

    /// Check the typealias `identity`, at `name_span`, against its `expansion`.
    pub(super) fn check_type_alias_exposure(
        &mut self,
        declaration_name: Option<&crate::types::ClassifierDeclarationName>,
        visibility: Visibility,
        name_span: Span,
        expansion: Ty,
    ) {
        let container = Self::declaring_classifier(declaration_name);
        let access = match visibility {
            Visibility::Public => ClassifierAccess::Public,
            Visibility::Internal => ClassifierAccess::Internal,
            Visibility::Protected => ClassifierAccess::Protected,
            Visibility::Private => ClassifierAccess::Private,
            Visibility::PackagePrivate => return,
        };
        let Some(declared) = Self::declared_visibility(access, container) else {
            return;
        };
        let alias = match container.and_then(|c| self.classifier_effective_visibility(c)) {
            Some((enclosing, _)) => {
                enclosing.narrowed_by(declared, &|a, b| self.obj_name_is_subtype(a, b))
            }
            None => declared,
        };
        if self.suppresses_diagnostic("EXPOSED_TYPEALIAS_EXPANDED_TYPE") {
            return;
        }
        let Some((classifier, exposed, argument, from_container)) =
            self.exposed_classifier(expansion, alias, false)
        else {
            return;
        };
        self.diags.error_named(
            name_span,
            crate::diag::names::EXPOSED_TYPEALIAS_EXPANDED_TYPE,
            format!(
                "'{}' typealias exposes '{}' in expanded type{}{} '{}'.",
                alias.name(&|c| self.classifier_display_name(c)),
                exposed.name(&|c| self.classifier_display_name(c)),
                if argument { " argument" } else { "" },
                if from_container {
                    " containing declaration"
                } else {
                    ""
                },
                classifier,
            ),
        );
    }
}
