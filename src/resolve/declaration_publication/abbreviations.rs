//! Typealias abbreviations follow checked expression values into inferred declarations.

use super::super::{Checker, Local, ReceiverFnValueOrigin, ResolvedCall};
use crate::ast::{ExprId, Param};
use crate::fir::DeclarationId;
use crate::fx_hash::HashMap;
use crate::spelling::Spelled;
use crate::types::Ty;

#[derive(Default)]
pub(super) struct ValueAbbreviations {
    locals: HashMap<u32, (Ty, Spelled)>,
    staged: HashMap<ExprId, (Option<Ty>, Spelled)>,
    expressions: HashMap<ExprId, Spelled>,
}

impl Checker<'_> {
    pub(in crate::resolve) fn record_parameter_abbreviation(
        &mut self,
        identity: u32,
        parameter: &Param,
        ty: Ty,
    ) {
        let spelling = self
            .checked_declaration_spelling(&parameter.ty)
            .and_then(Spelled::inferred_abbreviations)
            .map(|spelling| {
                if parameter.is_vararg {
                    spelling.as_array_element()
                } else {
                    spelling
                }
            });
        self.store_local_abbreviation(identity, ty, spelling);
    }

    pub(super) fn record_local_abbreviation(
        &mut self,
        identity: u32,
        initializer: ExprId,
        declared: Ty,
    ) {
        let spelling = self.checked_value_abbreviation(initializer, declared);
        self.store_local_abbreviation(identity, declared, spelling);
    }

    fn store_local_abbreviation(&mut self, identity: u32, declared: Ty, spelling: Option<Spelled>) {
        let locals = &mut self.flexible_values.abbreviations.locals;
        if let Some(spelling) = spelling {
            locals.insert(identity, (declared, spelling));
        } else {
            locals.remove(&identity);
        }
    }

    pub(super) fn record_local_read_abbreviation(&mut self, read: ExprId, local: &Local, ty: Ty) {
        let spelling = if matches!(local.origin, ReceiverFnValueOrigin::Local) {
            self.flexible_values
                .abbreviations
                .locals
                .get(&local.flow_identity)
                .filter(|(declared, _)| *declared == local.declared_ty && *declared == ty)
                .map(|(_, spelling)| spelling.clone())
        } else {
            None
        };
        self.stage_abbreviation(read, None, spelling);
    }

    /// A transparent wrapper, including a non-null assertion, keeps the classifier's abbreviation.
    pub(super) fn stage_abbreviation_alias(&mut self, expression: ExprId, value: ExprId) {
        let spelling = self
            .flexible_values
            .abbreviations
            .expressions
            .get(&value)
            .cloned();
        self.stage_abbreviation(expression, None, spelling);
    }

    /// An unchanged common type keeps the first completing arm's spelling. A join that computes a
    /// different common type owns that type's spelling instead.
    pub(super) fn stage_join_abbreviation(
        &mut self,
        expression: ExprId,
        first: Option<ExprId>,
        joined: Ty,
    ) {
        let spelling = first.and_then(|value| self.checked_value_abbreviation(value, joined));
        self.stage_abbreviation(expression, None, spelling);
    }

    pub(super) fn stage_selected_abbreviation(&mut self, expression: ExprId, call: &ResolvedCall) {
        let spelling = call
            .stable_declaration()
            .and_then(|declaration| self.declaration_abbreviation(declaration));
        self.stage_abbreviation(
            expression,
            Some(call.selected_result_target().declared),
            spelling,
        );
    }

    fn selected_abbreviation(&self, expression: ExprId, call: &ResolvedCall) -> Option<Spelled> {
        let declaration = call.stable_declaration()?;
        let selected = self.expr_types[expression.0 as usize];
        if selected != call.selected_result_target().declared {
            return None;
        }
        self.declaration_abbreviation(declaration)
    }

    fn declaration_abbreviation(&self, declaration: DeclarationId) -> Option<Spelled> {
        let inferred = self
            .inferred_declaration_publications
            .results
            .get(&declaration);
        let declared = &self.finalized_declaration_spellings(Some(declaration)).ret;
        declared
            .inferred_abbreviations()
            .or_else(|| inferred.and_then(Spelled::inferred_abbreviations))
    }

    fn stage_abbreviation(
        &mut self,
        expression: ExprId,
        required_type: Option<Ty>,
        spelling: Option<Spelled>,
    ) {
        let staged = &mut self.flexible_values.abbreviations.staged;
        if let Some(spelling) = spelling {
            staged.insert(expression, (required_type, spelling));
        } else {
            staged.remove(&expression);
        }
    }

    pub(super) fn record_value_abbreviation(&mut self, expression: ExprId) {
        let spelling = self
            .flexible_values
            .abbreviations
            .staged
            .remove(&expression)
            .and_then(|(required_type, spelling)| {
                required_type
                    .is_none_or(|ty| self.expr_types[expression.0 as usize] == ty)
                    .then_some(spelling)
            })
            .or_else(|| {
                self.resolved_calls
                    .get(&expression)
                    .and_then(|call| self.selected_abbreviation(expression, call))
            });
        let expressions = &mut self.flexible_values.abbreviations.expressions;
        if let Some(spelling) = spelling {
            expressions.insert(expression, spelling);
        } else {
            expressions.remove(&expression);
        }
    }

    pub(super) fn checked_value_abbreviation(&self, value: ExprId, ty: Ty) -> Option<Spelled> {
        (self.expr_types[value.0 as usize] == ty)
            .then(|| {
                self.flexible_values
                    .abbreviations
                    .expressions
                    .get(&value)
                    .cloned()
            })
            .flatten()
    }
}
