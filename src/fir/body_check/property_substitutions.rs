//! Publication of the substitutions the resolver recorded with a selected property access.

use super::*;

impl BodyFirChecker<'_> {
    /// Publish the substitutions the resolver recorded with a selected member-extension property
    /// access. A dependency property has no module declaration and publishes none here.
    pub(super) fn member_extension_substitutions(
        &self,
        expression: ExprId,
        declaration: Option<DeclarationId>,
        selected: Option<&crate::resolve::SelectedGenericCall>,
    ) -> Result<Box<[FirTypeSubstitution]>, BodyCheckFailure> {
        let (Some(declaration), Some(selected)) = (declaration, selected) else {
            return Ok(Box::new([]));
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
