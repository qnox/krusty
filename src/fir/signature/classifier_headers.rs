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
use crate::fir::{DeclarationFlags, DeclarationKind, ResolvedInterfaceDelegation};
use crate::types::{Ty, TypeName};

#[derive(Clone, Debug, PartialEq)]
pub struct ResolvedClassifierHeader {
    pub declaration_name: Option<crate::types::ClassifierDeclarationName>,
    pub declaration: DeclarationId,
    pub classifier: TypeName,
    pub superclass: Option<ResolvedTy>,
    /// How many of [`Self::interfaces`] the declaration lists before its superclass.
    interfaces_before_superclass: u32,
    pub interfaces: Box<[ResolvedTy]>,
    /// Resolutions of written parent occurrences for checking their type uses.
    pub(crate) checked_parents: Option<CheckedClassifierParents>,
    pub interface_delegations: Box<[ResolvedInterfaceDelegation]>,
    /// Constructor-supplied implicit receivers available to every instance body, in source order.
    pub context_parameters: Box<[ResolvedClassifierContextParameter]>,
    /// Closed direct subclass identities for a sealed classifier. Pass 1 computes this from stable
    /// declarations; common-IR lowering copies it without reopening a symbol table.
    pub sealed_subclasses: Box<[TypeName]>,
    /// Whether this classifier leaves inherited abstract members unimplemented (computed from
    /// normalized hierarchy obligations in Pass 1).
    pub has_unimplemented_abstract_members: bool,
}

/// Parent types checked at their original source ordinals. Hierarchy normalization may drop a
/// written edge or add an implicit one, so the final inheritance slots cannot identify type uses.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct CheckedClassifierParents {
    /// The separately parsed parent written with constructor arguments.
    pub(crate) explicit_superclass: Option<ResolvedTy>,
    /// The superclass written without a constructor call, when it owns the superclass spelling.
    pub(crate) listed_superclass: Option<usize>,
    /// One slot per other written parent, including failed type resolutions.
    pub(crate) supertypes: Box<[Option<ResolvedTy>]>,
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

/// Keep the resolved, validated written parents in declaration order. The superclass slot
/// counts only surviving interfaces before it, even when validation removed a source parent.
pub(crate) fn written_classifier_parents(
    syntax: &HeaderSyntaxArena,
    supertypes: &[HeaderTypeId],
    resolved: &[Ty],
    base: Option<HeaderTypeId>,
    explicit: Option<Ty>,
    listed: Option<usize>,
    retained: impl Fn(Ty) -> bool,
) -> Option<(Option<DeclaredSuperclass>, Vec<Ty>)> {
    let slot = superclass_slot(syntax, supertypes, base, listed)?;
    let mut before = 0;
    let mut interfaces = Vec::new();
    for (ordinal, &parent) in resolved.iter().enumerate() {
        if Some(ordinal) != listed && retained(parent) {
            before += usize::from(ordinal < slot);
            interfaces.push(parent);
        }
    }
    let superclass = explicit
        .or_else(|| listed.map(|ordinal| resolved[ordinal]))
        .filter(|&parent| retained(parent))
        .map(|ty| DeclaredSuperclass::after(ty, before));
    Some((superclass, interfaces))
}

/// How many of `supertypes` are written before the superclass: `base` when it is written with a
/// constructor call, else the one at ordinal `listed`. An implicit superclass comes first.
fn superclass_slot(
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
    /// Whether the source names the superclass, rather than the declaration kind implying it.
    pub(crate) fn writes_superclass(&self) -> bool {
        self.superclass.is_some()
            && self.checked_parents.as_ref().is_some_and(|parents| {
                parents.explicit_superclass.is_some() || parents.listed_superclass.is_some()
            })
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

    /// The direct supertypes the declaration has: the written ones, then the root class it extends
    /// implicitly when it writes no superclass, also when it lists interfaces. Each is a classifier
    /// application; a written function type is one of the function classifier it instantiates.
    pub(crate) fn direct_supertypes(&self) -> impl Iterator<Item = Ty> + '_ {
        let any = crate::types::wk::any();
        let root = (self.superclass.is_none() && self.classifier != any).then(|| Ty::obj_name(any));
        self.declared_supertypes()
            .map(|supertype| supertype.get())
            .chain(root)
            .map(crate::libraries::function_classifiers::supertype_classifier)
    }
}

impl ResolvedModuleIndex {
    /// Select the source fragment's classifier declaration. An expect and its actual share the
    /// classifier name, while their members and bounds belong to distinct declarations.
    pub(crate) fn classifier_in_source(
        &self,
        classifier: TypeName,
        source: Option<u32>,
    ) -> Option<DeclarationId> {
        self.retained_expect_classifiers
            .get(&classifier)
            .and_then(|declarations| {
                self.source_fragments.visible_expect(
                    source,
                    declarations.iter().filter_map(|&declaration| {
                        let anchor = self.declaration_anchor(declaration)?;
                        Some((declaration, anchor.source.raw(), declaration))
                    }),
                )
            })
            .or_else(|| {
                self.classifier_declaration(classifier)
                    .filter(|&declaration| {
                        let declared_in = self
                            .declaration_anchor(declaration)
                            .map(|anchor| anchor.source.raw());
                        self.source_fragments
                            .sees(source, declared_in, Some(declaration))
                    })
            })
    }

    /// Publish only a classifier's stable semantic identity. Ordinary body-local parent types may
    /// depend on statement-local aliases and are completed by `publish_classifier_header` after the
    /// authoritative Pass-2 lexical check; no provisional parent edge is stored here.
    pub(crate) fn publish_classifier_identity(
        &mut self,
        declaration: DeclarationId,
        classifier: TypeName,
    ) {
        if let Some(existing) = self.classifier_identities.insert(declaration, classifier) {
            assert_eq!(
                existing, classifier,
                "a stable classifier declaration cannot change semantic identity"
            );
        }
        if self.source_fragments.is_replaced_expect(declaration) {
            let views = self
                .retained_expect_classifiers
                .entry(classifier)
                .or_default();
            if !views.contains(&declaration) {
                views.push(declaration);
            }
            return;
        }
        match self.classifier_declarations.get(&classifier).copied() {
            None => {
                self.classifier_declarations
                    .insert(classifier, Some(declaration));
            }
            Some(Some(existing)) if existing == declaration => {}
            Some(Some(existing)) => {
                let is_source_classifier = |declaration| {
                    self.declaration_headers
                        .get(declaration)
                        .is_some_and(|header| {
                            header.kind == DeclarationKind::Classifier
                                && !header.flags.has(DeclarationFlags::COMPILER_GENERATED)
                        })
                };
                assert!(
                    is_source_classifier(existing) && is_source_classifier(declaration),
                    "distinct generated classifiers cannot share one stable semantic identity"
                );
                self.classifier_declarations.insert(classifier, None);
            }
            Some(None) => {}
        }
    }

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

    /// Publish the written parents of a body-local classifier at their source ordinals, as the
    /// streamed path does for every other classifier, when its header does not carry them yet.
    /// The checked supertypes follow the header's declared order, superclass included: a
    /// superclass written with a constructor call is the separate explicit parent, and a listed
    /// one owns its slot among the other parents. `false` when a written parent was not checked.
    pub(crate) fn publish_local_written_parents(
        &mut self,
        declaration: DeclarationId,
        checked: Option<&[Ty]>,
        class: &crate::ast::ClassDecl,
        platform: &dyn crate::libraries::SemanticPlatform,
    ) -> bool {
        if self
            .classifier_header(declaration)
            .is_none_or(|header| header.checked_parents.is_some())
        {
            return true;
        }
        let checked = match checked {
            Some(supertypes) => supertypes,
            None if class.base_class.is_some() || !class.supertypes.is_empty() => return false,
            None => &[],
        };
        let is_interface = |ty: Ty| {
            let Some(owner) = ty.non_null().kotlin_class_internal() else {
                return false;
            };
            self.classifier_declaration(owner)
                .and_then(|declaration| self.declaration_header(declaration))
                .is_some_and(|header| header.flags.has(DeclarationFlags::INTERFACE))
                || platform
                    .classifier(owner)
                    .is_some_and(|classifier| classifier.is_interface())
        };
        let superclass_slot = (!class.is_interface())
            .then(|| checked.iter().position(|ty| !is_interface(*ty)))
            .flatten();
        let (explicit, listed, supertypes) = if class.base_class.is_some() {
            let rest = checked
                .iter()
                .enumerate()
                .filter(|(slot, _)| Some(*slot) != superclass_slot)
                .map(|(_, ty)| *ty)
                .collect::<Vec<_>>();
            (superclass_slot.map(|slot| checked[slot]), None, rest)
        } else {
            (None, superclass_slot, checked.to_vec())
        };
        self.publish_checked_classifier_parents(declaration, explicit, listed, &supertypes);
        true
    }

    pub(crate) fn publish_checked_classifier_parents(
        &mut self,
        declaration: DeclarationId,
        explicit_superclass: Option<Ty>,
        listed_superclass: Option<usize>,
        supertypes: &[Ty],
    ) {
        let header = self
            .classifiers
            .get_mut(&declaration)
            .expect("written parents belong to a published classifier header");
        let parents = CheckedClassifierParents {
            explicit_superclass: explicit_superclass.and_then(|ty| ResolvedTy::new(ty).ok()),
            listed_superclass,
            supertypes: supertypes
                .iter()
                .map(|&ty| ResolvedTy::new(ty).ok())
                .collect(),
        };
        assert!(
            header.checked_parents.replace(parents).is_none(),
            "a classifier may publish its checked parent occurrences only once"
        );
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
        // A function type written with a constructor call is no superclass: it is implemented like
        // any other function supertype, and the body check reports the call.
        let mut interfaces = interfaces.into_iter().collect::<Vec<_>>();
        let superclass = match superclass {
            Some(parent) if parent.ty.non_null().is_fun() => {
                interfaces.insert(parent.interfaces_before as usize, parent.ty);
                None
            }
            superclass => superclass,
        };
        // A type parameter is no supertype; the body check reports it.
        let superclass = superclass
            .filter(|parent| !parent.ty.non_null().is_ty_param())
            .map(|parent| ResolvedTy::new(parent.ty.non_null()))
            .transpose()?;
        // A nullable supertype, written through a typealias, is diagnosed by the body check; the
        // hierarchy itself names the classifier.
        let interfaces = interfaces
            .into_iter()
            .filter(|parent| !parent.non_null().is_ty_param())
            .map(|parent| ResolvedTy::new(parent.non_null()))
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
                        checked_parents: None,
                        interface_delegations,
                        context_parameters,
                        sealed_subclasses,
                        has_unimplemented_abstract_members: false,
                    },
                )
                .is_none(),
            "a stable classifier may publish only one semantic header"
        );
        Ok(())
    }

    pub(crate) fn publish_unimplemented_abstract_members(
        &mut self,
        declaration: DeclarationId,
        has_unimplemented: bool,
    ) {
        if let Some(header) = self.classifiers.get_mut(&declaration) {
            header.has_unimplemented_abstract_members = has_unimplemented;
        }
    }
}
