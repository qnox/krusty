//! The rungs a bound callable reference (`receiver::name`) is resolved through, in one place.

use super::*;

/// What a bound reference's rungs select among, gathered before any of them runs.
pub(super) struct BoundReferenceSite<'a> {
    pub(super) receiver: ExprId,
    pub(super) receiver_ty: Ty,
    pub(super) name: &'a str,
    /// The receiver's own candidates; `None` for a receiver that is or may be null.
    pub(super) member_candidates: Option<&'a CallableRefCandidates>,
    pub(super) extension_candidates: &'a CallableRefCandidates,
    pub(super) extension_receiver: Ty,
    /// The inner class a bound constructor reference names, when the outer instance matched.
    pub(super) constructor: Option<TypeName>,
}

/// The receiver a reference is named on.
pub(super) struct NamedReceiver {
    pub(super) ty: crate::fir::ResolvedTy,
    pub(super) unbound: bool,
    /// Not written at the site, so a member the site cannot see does not shadow farther names.
    pub(super) implicit: bool,
}

impl NamedReceiver {
    pub(super) fn written(ty: crate::fir::ResolvedTy, unbound: bool) -> Self {
        Self {
            ty,
            unbound,
            implicit: false,
        }
    }

    pub(super) fn implicit(ty: crate::fir::ResolvedTy) -> Self {
        Self {
            ty,
            unbound: false,
            implicit: true,
        }
    }
}

impl Checker<'_> {
    /// Whether `function` is a member the site cannot see: on an implicit receiver it does not
    /// shadow a farther declaration of the same name.
    pub(super) fn hidden_implicit_member(&self, function: &crate::libraries::FunctionInfo) -> bool {
        !self.suppresses_diagnostic("INVISIBLE_MEMBER")
            && !self.suppresses_diagnostic("INVISIBLE_REFERENCE")
            && super::access_control::site_hides_member(self, function)
    }

    /// The candidates a bare reference finds on an implicit receiver.
    pub(super) fn implicit_reference_candidates(
        &self,
        receiver: Ty,
        name: &str,
    ) -> CallableRefCandidates {
        let mut candidates = self.callable_ref_candidates(receiver, name);
        let found = candidates.overloads.len();
        candidates
            .overloads
            .retain(|function| !self.hidden_implicit_member(function));
        if candidates.overloads.len() != found {
            candidates.method = crate::symbol_resolver::select_instance_reference_from_functions(
                self,
                receiver,
                &candidates.overloads,
            );
        }
        candidates
    }

    /// Report a bare reference no rung resolved: a hidden member it could have named is reported
    /// as such, and otherwise the name is unresolved.
    pub(super) fn report_hidden_or_unresolved_reference(
        &mut self,
        scope: &CheckerScope<'_>,
        expression: ExprId,
        name: &str,
    ) {
        for receiver in self.implicit_receivers(scope) {
            let overloads = self.callable_ref_candidates(receiver.ty, name).overloads;
            if let Some(hidden) = overloads
                .iter()
                .find(|function| self.hidden_implicit_member(function))
            {
                let span = self.member_name_span(expression, name);
                self.reject_function_if_inaccessible(hidden, hidden.callable.owner, span);
                return;
            }
        }
        self.report_unresolved_callable_reference(expression, name);
    }

    /// Resolve a bound reference under `expected`, which is `None` for a reference's natural
    /// type: a member of the receiver, then a local extension function, then an extension, then
    /// the constructor of an inner class, because an applicable function of the same name is
    /// chosen before the classifier. `Some(Ty::Error)` is a reported failure.
    pub(super) fn resolve_bound_reference_rungs(
        &mut self,
        scope: &CheckerScope<'_>,
        expression: ExprId,
        expected: Option<Ty>,
        site: &BoundReferenceSite<'_>,
    ) -> Option<Ty> {
        let name = site.name;
        if let Some(candidates) = site.member_candidates {
            let expected = self.natural_reference_expectation(expected, candidates, None);
            if let Some(selection) = self.select_bound_callable_ref(candidates, expected) {
                if let Some(ty) = self.record_bound_callable_ref(
                    expression,
                    CallableReferenceBinding::Bound,
                    site.receiver_ty,
                    selection,
                    expected,
                ) {
                    return Some(ty);
                }
            }
        }
        let expected_function = local_extension_applicability::function_expectation(expected);
        let candidate = match self.selected_local_extension_reference(
            expression,
            scope,
            name,
            site.extension_receiver,
            expected_function,
            false,
        ) {
            Ok(candidate) => candidate,
            Err(error) => return Some(error),
        };
        if let Some(candidate) = candidate {
            self.record_local_reference_diagnostic(
                expression,
                candidate.statement,
                candidate.signature.ret,
                Some(site.extension_receiver),
            );
            self.record_local_function_reference(
                scope,
                expression,
                &candidate,
                expected_function,
                true,
            );
            return Some(expected_function.map_or_else(
                || {
                    if candidate.signature.is_suspend() {
                        Ty::fun_suspend(candidate.parameters.clone(), candidate.ret)
                    } else {
                        Ty::fun(candidate.parameters.clone(), candidate.ret)
                    }
                },
                |signature| Ty::from(TyKind::Fun(signature)),
            ));
        }
        let extension = self.select_extension_callable_ref(
            site.extension_candidates,
            site.extension_receiver,
            expected,
            CallableReferenceBinding::Bound,
        );
        if let Some(ty) = self.record_extension_callable_ref_selection(
            expression,
            ReferenceReceiver::Expression {
                ty: site.extension_receiver,
                expression: site.receiver,
            },
            name,
            expected,
            extension,
        ) {
            return Some(ty);
        }
        let internal = site.constructor?;
        self.constructor_reference(
            scope,
            expression,
            expected,
            Ty::obj_name(internal),
            ConstructorReferenceOuter::Expression(site.receiver),
        )
    }
}
