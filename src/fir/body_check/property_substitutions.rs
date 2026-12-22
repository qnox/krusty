//! Publication of the substitutions the resolver recorded with a selected property access.

use super::*;

impl BodyFirChecker<'_> {
    /// Publish the substitutions the resolver recorded with a selected member-extension property
    /// access. A dependency property has no module declaration and publishes none here.
    pub(super) fn member_extension_substitutions(
        &self,
        expression: ExprId,
        declaration: Option<DeclarationId>,
        external_getter: Option<ExternalCallableId>,
        selected: Option<&crate::resolve::SelectedGenericCall>,
    ) -> Result<Box<[FirTypeSubstitution]>, BodyCheckFailure> {
        let Some(selected) = selected else {
            return Ok(Box::new([]));
        };
        // A dependency member extension names its formals through its getter's provider identity,
        // as a dependency call does; the arguments are the ones selection already fixed. Kotlin
        // admits a reified formal only on an inline accessor, and no provider records which.
        let Some(declaration) = declaration else {
            let Some(getter) = external_getter else {
                return Ok(Box::new([]));
            };
            return self.external_substitutions(
                self.file.expr_span(expression),
                getter,
                &[],
                selected.materialized_arguments().map(|(ordinal, value)| {
                    super::calls::substitutions::CheckedTypeArgument::from_selected(
                        selected, ordinal, value,
                    )
                }),
            );
        };
        self.module_substitutions(
            self.file.expr_span(expression),
            declaration,
            selected.materialized_arguments().map(|(ordinal, value)| {
                super::calls::substitutions::CheckedTypeArgument::from_selected(
                    selected, ordinal, value,
                )
            }),
        )
    }
}
