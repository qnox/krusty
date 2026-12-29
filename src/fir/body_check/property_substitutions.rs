//! Publication of the substitutions the resolver recorded with a selected property access.

use super::*;

impl BodyFirChecker<'_> {
    /// Publish the substitutions the resolver recorded with a selected member-extension property
    /// access. A dependency property has no module declaration and publishes none here.
    pub(super) fn selected_member_extension_substitutions(
        &self,
        expression: ExprId,
        declaration: Option<DeclarationId>,
        getter: Option<&crate::libraries::LibraryCallable>,
        selected: Option<&crate::resolve::SelectedGenericCall>,
    ) -> Result<Box<[FirTypeSubstitution]>, BodyCheckFailure> {
        let Some(selected) = selected else {
            return Ok(Box::new([]));
        };
        // A dependency member extension names its formals through its getter's provider identity,
        // as a dependency call does; the arguments are the ones selection already fixed. Kotlin
        // admits a reified formal only on an inline accessor, and no provider records which.
        let Some(declaration) = declaration else {
            let Some(getter) = getter.and_then(|getter| getter.external_identity) else {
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

    /// [`Self::selected_member_extension_substitutions`] for a module declaration, which has no
    /// getter to name.
    pub(super) fn member_extension_substitutions(
        &self,
        expression: ExprId,
        declaration: Option<DeclarationId>,
        selected: Option<&crate::resolve::SelectedGenericCall>,
    ) -> Result<Box<[FirTypeSubstitution]>, BodyCheckFailure> {
        self.selected_member_extension_substitutions(expression, declaration, None, selected)
    }

    /// The selected getter's parameters, specialized by the arguments selection bound, as the
    /// emitted declaration is instantiated.
    pub(super) fn selected_params(
        getter: &crate::libraries::LibraryCallable,
        selected: Option<&crate::resolve::SelectedGenericCall>,
    ) -> Vec<Ty> {
        let (Some(generic), Some(selected)) = (getter.generic_sig.as_deref(), selected) else {
            return getter.params.to_vec();
        };
        let bindings = selected
            .materialized_arguments()
            .filter_map(|(ordinal, argument)| {
                generic
                    .formals
                    .get(ordinal)
                    .map(|formal| (crate::types::TyParamName::new(formal), argument))
            })
            .collect::<crate::symbol_resolver::GSigBinds>();
        getter
            .params
            .iter()
            .map(|parameter| crate::symbol_resolver::ty_subst(*parameter, &bindings))
            .collect()
    }
}
