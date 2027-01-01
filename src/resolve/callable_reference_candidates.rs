//! What one receiver/name lookup offers a callable reference, and what a nullable classifier
//! qualifier leaves of it.

use super::*;

/// Every callable-reference facet published by one receiver/name lookup. Keeping the provider's one
/// answer intact prevents property, method, and extension rungs from independently rediscovering the
/// same name and accidentally selecting from different candidate snapshots.
#[derive(Clone)]
pub(super) struct CallableRefCandidates {
    pub(super) property: Option<crate::symbol_resolver::ResolvedPropertyRef>,
    pub(super) method: Option<crate::libraries::LibraryMember>,
    pub(super) overloads: Vec<crate::libraries::FunctionInfo>,
    pub(super) inaccessible_extensions: Vec<crate::libraries::FunctionInfo>,
    pub(super) extension_property: Option<crate::symbol_resolver::ResolvedPropertyRef>,
}

impl CallableRefCandidates {
    pub(super) fn none() -> Self {
        Self {
            property: None,
            method: None,
            overloads: Vec::new(),
            inaccessible_extensions: Vec::new(),
            extension_property: None,
        }
    }

    fn names_member(&self) -> bool {
        self.property.is_some()
            || self
                .overloads
                .iter()
                .any(|candidate| candidate.kind == crate::libraries::FnKind::Member)
    }

    pub(super) fn drop_members(&mut self) {
        self.property = None;
        self.method = None;
        self.overloads
            .retain(|candidate| candidate.kind != crate::libraries::FnKind::Member);
    }
}

impl Checker<'_> {
    /// Report `A?::name` where only a member of `A` carries the name: such a member needs a
    /// non-null receiver. Returns the type of the rejected reference.
    pub(super) fn report_member_on_nullable_receiver(
        &mut self,
        expression: ExprId,
        receiver_ty: Ty,
        qualifier_ty: Ty,
        name: &str,
    ) -> Option<Ty> {
        if !self
            .callable_ref_candidates(receiver_ty, name)
            .names_member()
        {
            return None;
        }
        if self.silent_error_exprs.insert(expression) {
            self.diags.error(
                self.member_name_span(expression, name),
                format!(
                    "bound callable reference cannot be created on receiver of nullable type '{}'.",
                    qualifier_ty.source_name()
                ),
            );
        }
        Some(Ty::Error)
    }
}
