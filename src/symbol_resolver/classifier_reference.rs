//! Precedence and member facets for classifier-qualified callable references (`Classifier::name`).

use super::*;

/// One step of a classifier-qualified reference's member lookup.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum ClassifierReferenceStep {
    /// The members of the companion (or object) value the classifier denotes, bound to it.
    CompanionMembers,
    /// The classifier's own instance members, unbound, and the extensions on it.
    Outer,
    /// The extensions callable on the companion value.
    CompanionExtensions,
}

/// The companion (or object) value a classifier reference binds, with its member facets.
pub(crate) struct ClassifierReferenceLevel {
    pub(crate) receiver: Ty,
    pub(crate) facets: Option<Box<MemberFacets>>,
}

/// One candidate-collection step for a value or classifier callable reference.
pub(crate) struct ValueReferenceCandidateStep {
    pub(crate) receiver: Ty,
    pub(crate) unbound: bool,
    pub(crate) property: Option<ResolvedPropertyRef>,
    pub(crate) overloads: Vec<FunctionInfo>,
    pub(crate) inaccessible_extensions: Vec<FunctionInfo>,
}

impl SymbolResolver<'_> {
    /// The level for the companion (or object) value `classifier` denotes, whose members a
    /// reference binds. A classifier whose value is itself has none.
    pub(crate) fn classifier_companion_reference_level(
        &self,
        classifier: TypeName,
        name: &str,
    ) -> Option<ClassifierReferenceLevel> {
        let (singleton, facets) = self.classifier_value_member_facets(classifier, name)?;
        (singleton.kotlin_class_internal() != Some(classifier)).then_some(
            ClassifierReferenceLevel {
                receiver: singleton,
                facets,
            },
        )
    }

    /// The steps a reference `Classifier::name` takes, in kotlinc's precedence order. The
    /// companion's bound members come first when a function type is expected; the classifier's
    /// own instance members (and the extensions on it) come first otherwise; the companion's
    /// extensions always come last. Checked bodies and compact signature inference both walk this
    /// order, so the precedence has one definition.
    pub(crate) fn classifier_reference_steps(
        expects_function: bool,
    ) -> [ClassifierReferenceStep; 3] {
        if expects_function {
            [
                ClassifierReferenceStep::CompanionMembers,
                ClassifierReferenceStep::Outer,
                ClassifierReferenceStep::CompanionExtensions,
            ]
        } else {
            [
                ClassifierReferenceStep::Outer,
                ClassifierReferenceStep::CompanionMembers,
                ClassifierReferenceStep::CompanionExtensions,
            ]
        }
    }

    /// Member facets of the exact singleton denoted by a classifier. Keep the receiver even when
    /// the member name has no facets: classifier-defined callables can still own the same name.
    pub(crate) fn classifier_value_member_facets(
        &self,
        classifier: TypeName,
        name: &str,
    ) -> Option<(Ty, Option<Box<MemberFacets>>)> {
        let receiver = self.classifier_value_receiver(classifier)?;
        let facets = match self.resolve_symbol(SymRecv::Value(receiver), name, &[], &[]) {
            Some(Symbol::Member(facets)) => Some(facets),
            _ => None,
        };
        Some((receiver, facets))
    }

    /// Candidate sets for a value or classifier reference's lookup steps in shared order.
    pub(crate) fn value_reference_candidate_steps(
        &self,
        receiver: Ty,
        unbound: bool,
        expects_function: bool,
        spelling: &str,
    ) -> Option<Vec<ValueReferenceCandidateStep>> {
        let collect_step = |step_receiver: Ty,
                            step_unbound: bool,
                            facets: &MemberFacets,
                            members: bool,
                            extensions: bool| {
            let property = (members && facets.property_ref.is_some())
                .then(|| facets.property_ref.clone())
                .flatten()
                .or_else(|| {
                    extensions
                        .then(|| facets.extension_property_ref())
                        .flatten()
                });
            let overloads = facets
                .overloads
                .iter()
                .filter(|candidate| {
                    (members && candidate.kind == FnKind::Member)
                        || (extensions && candidate.kind == FnKind::Extension)
                })
                .cloned()
                .collect::<Vec<_>>();
            let inaccessible_extensions = if extensions {
                facets.inaccessible_extensions.clone()
            } else {
                Vec::new()
            };
            (property.is_some() || !overloads.is_empty() || !inaccessible_extensions.is_empty())
                .then_some(ValueReferenceCandidateStep {
                    receiver: step_receiver,
                    unbound: step_unbound,
                    property,
                    overloads,
                    inaccessible_extensions,
                })
        };
        let outer = || match self.resolve_symbol(SymRecv::Value(receiver), spelling, &[], &[]) {
            Some(Symbol::Member(facets)) => collect_step(receiver, unbound, &facets, true, true),
            _ => None,
        };
        let Some(classifier) = unbound
            .then(|| receiver.non_null().obj_internal())
            .flatten()
        else {
            return outer().map(|step| vec![step]);
        };
        let companion = self.classifier_companion_reference_level(classifier, spelling);
        let steps: Vec<_> = Self::classifier_reference_steps(expects_function)
            .into_iter()
            .filter_map(|step| match step {
                ClassifierReferenceStep::Outer => outer(),
                ClassifierReferenceStep::CompanionMembers
                | ClassifierReferenceStep::CompanionExtensions => {
                    let companion = companion.as_ref()?;
                    let members = step == ClassifierReferenceStep::CompanionMembers;
                    collect_step(
                        companion.receiver,
                        false,
                        companion.facets.as_ref()?,
                        members,
                        !members,
                    )
                }
            })
            .collect();
        (!steps.is_empty()).then_some(steps)
    }
}
