//! Typealias abbreviations follow checked expression values into inferred declarations.

use super::super::selected_result_publication::{bind_result_alias_arguments, DispatchBinding};
use super::super::{Checker, Local, ReceiverFnValueOrigin, ResolvedCall};
use crate::ast::{ExprId, Param};
use crate::fir::DeclarationId;
use crate::fx_hash::HashMap;
use crate::spelling::Spelled;
use crate::symbol_resolver::GSigBinds;
use crate::symbol_source::SymbolSource;
use crate::types::{ty_subst_applied_arguments, Ty};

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
        if let Some((ty, spelling)) = self.applied_declaration_abbreviation(expression, call) {
            self.stage_abbreviation(expression, Some(ty), Some(spelling));
        } else {
            self.stage_abbreviation(expression, None, None);
        }
    }

    fn selected_abbreviation(&self, expression: ExprId, call: &ResolvedCall) -> Option<Spelled> {
        let (ty, spelling) = self.applied_declaration_abbreviation(expression, call)?;
        (self.expr_types[expression.0 as usize] == ty).then_some(spelling)
    }

    fn applied_declaration_abbreviation(
        &self,
        expression: ExprId,
        call: &ResolvedCall,
    ) -> Option<(Ty, Spelled)> {
        let mut spelling = self.declaration_abbreviation(call.stable_declaration()?)?;
        let target = call.selected_result_target();
        let dispatch = match target.dispatch {
            Some(DispatchBinding::Explicit(owner)) => {
                let receiver = match call {
                    ResolvedCall::Member(member) => {
                        Some(member.declaring_receiver.unwrap_or(member.receiver))
                    }
                    _ => self
                        .checked_call_receiver(expression)
                        .map(|receiver| self.expr_types[receiver.0 as usize]),
                };
                receiver.map(|receiver| (owner, receiver))
            }
            Some(DispatchBinding::Implicit { owner, actual }) => Some((owner, actual)),
            None => None,
        };
        let source = self.fed_source();
        let declaring_self = dispatch.and_then(|(owner, _)| {
            source
                .classifier(owner)
                .map(|classifier| classifier.declared_self_type(owner))
        });
        let receiver = dispatch.map(|(_, receiver)| receiver);
        let formals = target
            .signature
            .map_or_else(Vec::new, |signature| signature.formals.clone());
        let formal_bounds = target
            .signature
            .map_or(&[][..], |signature| signature.formal_bounds.as_slice());
        let selected_arguments = self.selected_call_type_arguments(expression);
        let exact = target
            .signature
            .zip(selected_arguments)
            .into_iter()
            .flat_map(|(signature, arguments)| {
                signature
                    .formals
                    .iter()
                    .copied()
                    .zip(arguments.iter().copied())
                    .filter_map(|(formal, argument)| Some((formal, argument?)))
            });
        let (_, bindings) = bind_result_alias_arguments(
            formals,
            formal_bounds,
            declaring_self,
            declaring_self.zip(receiver),
            exact,
            |actual, owner| {
                let actual = actual.non_null();
                let view = if actual.kotlin_class_internal() == Some(owner) {
                    actual
                } else {
                    crate::symbol_resolver::applied_hierarchy(&source, actual)
                        .into_iter()
                        .find_map(|(classifier, ty, _)| (classifier == owner).then_some(ty))?
                };
                Some((view, view.type_args().to_vec()))
            },
        );
        // An erased alias argument can mention a formal absent from the expanded result. Its
        // substitution must come from the selection, even when the expanded type did not change.
        apply_abbreviation_arguments(&mut spelling, &bindings)?;
        let applied = ty_subst_applied_arguments(target.declared, &bindings);
        Some((applied, spelling))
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

fn apply_abbreviation_arguments(spelling: &mut Spelled, bindings: &GSigBinds) -> Option<()> {
    for (argument, spelling) in &mut spelling.alias_args {
        if argument.mentions_open_ty_param(&|name| bindings.contains_key(name)) {
            return None;
        }
        *argument = ty_subst_applied_arguments(*argument, bindings);
        apply_abbreviation_arguments(spelling, bindings)?;
    }
    for spelling in &mut spelling.args {
        apply_abbreviation_arguments(spelling, bindings)?;
    }
    Some(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::TyParamName;

    #[test]
    fn applies_formals_in_erased_and_nested_alias_arguments() {
        let formal = Ty::ty_param("T", Ty::nullable(Ty::obj("kotlin/Any")));
        let inner = Spelled {
            alias_args: vec![(formal, Spelled::default())],
            ..Spelled::default()
        };
        let mut outer = Spelled {
            alias_args: vec![(Ty::String, inner)],
            ..Spelled::default()
        };
        let mut bindings = GSigBinds::default();
        assert_eq!(apply_abbreviation_arguments(&mut outer, &bindings), None);

        bindings.insert(TyParamName::from("T"), Ty::Int);
        assert_eq!(
            apply_abbreviation_arguments(&mut outer, &bindings),
            Some(())
        );
        assert_eq!(outer.alias_args[0].0, Ty::String);
        assert_eq!(outer.alias_args[0].1.alias_args[0].0, Ty::Int);
    }
}
