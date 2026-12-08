//! Read-only callable-reference applicability while an enclosing overload is still being ranked.
//!
//! The probe reuses authoritative member and local-extension selection. It never records a target;
//! the selected-reference pass repeats the same applicability decision and owns lowering state.

use super::*;

impl Checker<'_> {
    pub(super) fn receiver_qualified_callable_reference_adapts_to(
        &self,
        scope: &CheckerScope<'_>,
        receiver: ExprId,
        name: &str,
        expected: &'static crate::types::FnSig,
    ) -> Option<bool> {
        if let Some(result) =
            self.classifier_callable_reference_adapts_to(scope, receiver, name, expected)
        {
            return Some(result);
        }

        let receiver_ty = self.expr_types[receiver.0 as usize];
        if receiver_ty == Ty::Error {
            return None;
        }
        let candidates = self.callable_ref_candidates(receiver_ty, name);
        if self
            .select_bound_callable_ref(&candidates, Some(Ty::from(TyKind::Fun(expected))))
            .is_some()
        {
            return Some(true);
        }
        let extension_receiver = self
            .expression_function_type(scope, receiver, receiver_ty)
            .unwrap_or(receiver_ty);
        Some(self.local_extension_reference_adapts_to(
            scope,
            name,
            extension_receiver,
            expected,
            false,
        ))
    }
}

impl Checker<'_> {
    /// Applicability of a receiver-less reference that names no local function. Selection walks the
    /// implicit receiver tower before the top-level family, so a member or extension of an
    /// implicit receiver (`::add` inside a builder lambda) is a candidate here exactly as it is
    /// when the reference is selected.
    pub(super) fn scope_resolved_callable_reference_adapts_to(
        &self,
        scope: &CheckerScope<'_>,
        name: &str,
        expected: &'static crate::types::FnSig,
    ) -> bool {
        let expectation = Ty::from(TyKind::Fun(expected));
        let implicit_receiver_fits = self
            .implicit_receiver_reference_candidates(scope, name)
            .iter()
            .any(|candidates| {
                self.select_bound_callable_ref(candidates, Some(expectation))
                    .is_some()
            });
        implicit_receiver_fits
            || self
                .resolver()
                .top_level_candidates(name)
                .into_iter()
                .any(|mut function| {
                    function.kind == crate::libraries::FnKind::TopLevel
                        && self
                            .specialize_callable_ref_candidate(
                                &mut function,
                                None,
                                Some(&expected.params),
                                Some(expected.ret),
                                None,
                            )
                            .is_ok()
                        && self
                            .callable_ref_argument_plan(&function, expected)
                            .is_some()
                        && self.callable_ref_is_compatible(
                            &expected.params,
                            function.callable.ret,
                            function.callable.suspend,
                            expected,
                            true,
                        )
                })
    }

    /// Applicability of a receiver-less reference that names a classifier in scope, `::ClassA`, to
    /// the shape an enclosing overload supplies, or `None` when the name is no classifier. The
    /// constructors are mapped by the same parameter plan the selected reference uses; an
    /// interface (a SAM constructor) and an inner class (whose outer instance is a leading
    /// parameter) are left to the selected reference pass.
    pub(super) fn constructor_reference_adapts_to(
        &self,
        scope: &CheckerScope<'_>,
        name: &str,
        expected: &'static crate::types::FnSig,
    ) -> Option<bool> {
        let InheritedNestedClassifier::Found(internal) = self.select_classifier(scope, name) else {
            return None;
        };
        // A same-named local function or implicit-receiver callable stays postponed until the
        // call supplies its types; same-named top-level factories are mapped below with the
        // constructors.
        if self.names_scoped_receiverless_function(scope, name) {
            return Some(true);
        }
        let factory_fits = self
            .resolver()
            .top_level_candidates(name)
            .into_iter()
            .any(|function| {
                function.kind == crate::libraries::FnKind::TopLevel
                    && !function.is_extension()
                    && self
                        .callable_ref_parameter_plan(
                            &function.callable.params,
                            &function.call_sig,
                            &expected.params,
                        )
                        .is_some()
            });
        if factory_fits {
            return Some(true);
        }
        let source = self.fed_source();
        let classifier = source.classifier(internal)?;
        if classifier.is_interface() || classifier.outer_instance.is_some() {
            return Some(true);
        }
        if classifier.inheritance.is_abstract
            || classifier.is_object()
            || classifier.is_annotation()
        {
            return Some(false);
        }
        let result = classifier.declared_self_type(internal);
        Some(classifier.constructors.iter().any(|constructor| {
            self.callable_ref_parameter_plan(
                &constructor.params,
                &constructor.call_sig,
                &expected.params,
            )
            .is_some()
                && self.reference_result_fits(result, expected)
        }))
    }

    /// Whether a receiver-less reference name also denotes a local function or a member or
    /// extension of an implicit receiver.
    fn names_scoped_receiverless_function(&self, scope: &CheckerScope<'_>, name: &str) -> bool {
        self.lookup_local_fun_overloads(scope, name).is_some()
            || self
                .implicit_receiver_reference_candidates(scope, name)
                .iter()
                .any(|candidates| candidates.method.is_some() || !candidates.overloads.is_empty())
    }

    /// The callables a receiver-less reference `name` denotes on each implicit receiver in scope.
    /// A context-parameter receiver is not a dispatch or extension receiver of a bare reference,
    /// so it contributes none. This is the one walk both reference probes share.
    fn implicit_receiver_reference_candidates(
        &self,
        scope: &CheckerScope<'_>,
        name: &str,
    ) -> Vec<CallableRefCandidates> {
        self.implicit_rungs(scope)
            .into_iter()
            .filter_map(|rung| {
                let implicit_rungs::ImplicitRung::Receiver(receiver) = rung else {
                    return None;
                };
                if receiver
                    .receiver_role
                    .is_some_and(ReceiverDeclarationRole::is_context_parameter)
                {
                    return None;
                }
                Some(self.callable_ref_candidates(receiver.ty, name))
            })
            .collect()
    }
}
