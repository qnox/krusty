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

impl Checker<'_> {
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
