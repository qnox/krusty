//! Step execution for classifier-qualified callable references (`Classifier::name`) in checked
//! bodies, sharing step precedence with signature inference.

use super::*;

pub(super) struct CompanionCallableReference {
    pub(super) companion: TypeName,
    pub(super) receiver_ty: Ty,
    pub(super) candidates: CallableRefCandidates,
}

impl Checker<'_> {
    pub(super) fn adapted_instance_candidate(
        &self,
        overloads: &[crate::libraries::FunctionInfo],
        unbound_receiver: Option<Ty>,
        expected: &'static crate::types::FnSig,
    ) -> Option<(
        crate::libraries::FunctionInfo,
        Vec<AdaptedRefArgument>,
        Vec<Ty>,
    )> {
        let source = self.fed_source();
        callable_reference_selection::select_adapted_instance_candidate(
            callable_reference_selection::ReferenceSource {
                source: &source,
                profile: self.file.language.reference,
            },
            overloads,
            self.file.language.callable_references_to_contextual,
            unbound_receiver,
            self.instance_reference_expectation(expected),
            callable_reference_selection::InstanceReferenceRules {
                is_assignable: |actual, target| self.receiver_is_assignable(actual, target),
                admits: |expected, target| self.postponed_reference_input_fits(expected, target),
                shape_at_least_as_specific: |left_params: &[Ty], right_params: &[Ty]| {
                    self.callable_ref_parameter_shape_at_least_as_specific(
                        left_params,
                        right_params,
                    )
                },
            },
        )
    }

    pub(super) fn companion_callable_reference(
        &self,
        classifier: TypeName,
        name: &str,
    ) -> Option<CompanionCallableReference> {
        let level = self
            .resolver()
            .classifier_companion_reference_level(classifier, name)?;
        let companion = level.receiver.kotlin_class_internal()?;
        let candidates = self.callable_ref_candidates_from_facets(
            level.receiver,
            name,
            level.facets.map(|facets| *facets),
        );
        Some(CompanionCallableReference {
            companion,
            receiver_ty: level.receiver,
            candidates,
        })
    }

    pub(super) fn resolve_unbound_companion_member_ref(
        &mut self,
        expression: ExprId,
        receiver: ExprId,
        companion: Option<&CompanionCallableReference>,
        expected: Option<Ty>,
    ) -> Option<Ty> {
        let companion = companion?;
        let selection = self.select_bound_callable_ref(&companion.candidates, expected)?;
        let ty = self.record_bound_callable_ref(
            expression,
            CallableReferenceBinding::Bound,
            companion.receiver_ty,
            selection,
            expected,
        )?;
        self.record_companion_receiver(
            expression,
            receiver,
            companion.companion,
            companion.receiver_ty,
        );
        Some(ty)
    }

    pub(super) fn resolve_unbound_outer_ref(
        &mut self,
        expression: ExprId,
        name: &str,
        receiver_ty: Ty,
        extension_receiver_ty: Ty,
        expected: &mut Option<Ty>,
        outer_extension_candidates: &mut Option<CallableRefCandidates>,
    ) -> Option<Ty> {
        // The federated classifier answers with one property/member structure regardless of whether
        // its declaration is in this module or a dependency. The selected target is handed to lowering
        // verbatim; no provider-specific re-resolution remains there.
        // Nullability on a callable-reference classifier LHS does not remove the
        // classifier's instance-member rung (`A?::foo` denotes the same member as
        // `A::foo`). Keep the nullable application only for the extension rung below,
        // where `A?` is a semantically distinct extension receiver type.
        let receiver_candidates = self.callable_ref_candidates(receiver_ty, name);
        *expected =
            self.natural_reference_expectation(*expected, &receiver_candidates, Some(receiver_ty));
        let (declared, synthetic) =
            synthetic_property_references::by_level(self.select_callable_property_ref(
                receiver_candidates.property.as_ref(),
                &[receiver_ty],
                *expected,
            ));
        if let Some(property) = declared {
            return self.record_callable_property_ref(
                expression,
                CallableReferenceBinding::Unbound,
                receiver_ty,
                property,
                *expected,
            );
        }
        let expected_member_function = (*expected)
            .filter(|_| !self.active_reference_rejects_functions)
            .map(|ty| ty.kind());
        if let Some(TyKind::Fun(expected_fun)) = expected_member_function {
            if let Some((selected, argument_mapping, type_arguments)) = self
                .adapted_instance_candidate(
                    &receiver_candidates.overloads,
                    Some(receiver_ty),
                    expected_fun,
                )
            {
                let ret = selected.callable.ret;
                return Some(self.record_adapted_member_ref(
                    expression,
                    CallableReferenceBinding::Unbound,
                    receiver_ty,
                    selected.member_with_return(ret),
                    AdaptedReferenceArguments {
                        mapping: argument_mapping,
                        type_arguments,
                    },
                    expected_fun,
                ));
            }
        }
        // Without an expected function shape, the preferred instance member determines the
        // inferred reference type. With an expectation, every instance candidate was already
        // tested above; committing the preferred but inapplicable member here would hide a
        // receiverless associated/extension candidate on the next tower rung.
        if expected.is_none() {
            if let Some(member) = receiver_candidates.method.clone() {
                crate::trace_compiler!(
                    "resolve",
                    "unbound callable reference selected member {}.{}{} ret={:?}",
                    member.owner.map(TypeName::render).unwrap_or_default(),
                    member.name,
                    member.descriptor,
                    member.ret,
                );
                if let Some(ty) = self.record_member_ref(
                    expression,
                    CallableReferenceBinding::Unbound,
                    receiver_ty,
                    member,
                ) {
                    return Some(ty);
                }
            }
        }
        if let Some(property) = synthetic {
            let unbound = CallableReferenceBinding::Unbound;
            return self.record_callable_property_ref(
                expression,
                unbound,
                receiver_ty,
                property,
                *expected,
            );
        }
        let extension_candidates = if extension_receiver_ty == receiver_ty {
            receiver_candidates.clone()
        } else {
            self.callable_ref_candidates(extension_receiver_ty, name)
        };
        let extension_selection = self.select_extension_callable_ref(
            &extension_candidates,
            extension_receiver_ty,
            *expected,
            CallableReferenceBinding::Unbound,
        );
        if let Some(ty) = self.record_extension_callable_ref_selection(
            expression,
            ReferenceReceiver::Unbound(extension_receiver_ty),
            name,
            *expected,
            extension_selection,
        ) {
            return Some(ty);
        }
        *outer_extension_candidates = Some(extension_candidates);
        None
    }

    pub(super) fn resolve_unbound_companion_extension_ref(
        &mut self,
        expression: ExprId,
        receiver: ExprId,
        name: &str,
        companion: Option<&CompanionCallableReference>,
        expected: Option<Ty>,
    ) -> Option<Ty> {
        let companion = companion?;
        // Extension callables on the companion use the same candidate record and overload selector
        // as every other bound receiver.
        let extension_selection = self.select_extension_callable_ref(
            &companion.candidates,
            companion.receiver_ty,
            expected,
            CallableReferenceBinding::Bound,
        );
        let ty = self.record_extension_callable_ref_selection(
            expression,
            ReferenceReceiver::Expression {
                ty: companion.receiver_ty,
                expression: receiver,
            },
            name,
            expected,
            extension_selection,
        )?;
        if ty != Ty::Error {
            self.record_companion_receiver(
                expression,
                receiver,
                companion.companion,
                companion.receiver_ty,
            );
        }
        Some(ty)
    }
}
