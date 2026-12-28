//! The marks of a lambda's parameters. A lambda's body is checked while the call taking it is
//! still being selected, so what a parameter takes from the call's type arguments is read back once
//! the call is committed: a read records which declared parameter it reads, and the marks are
//! computed from the selected declaration when asked for.

use std::cell::OnceCell;

use super::super::lexical_bindings::{LexicalValueDeclaration, LexicalValueRole};
use super::super::selected_result_publication::DispatchBinding;
use super::super::{Checker, Local, ResolvedCall};
use crate::ast::{Expr, ExprId};
use crate::diag::Span;
use crate::fx_hash::HashMap;
use crate::libraries::TypeEnhancement;
use crate::types::{Ty, TyKind};

/// A read of a parameter of a lambda, by the lambda's source span and the parameter's slot.
#[derive(Clone, Copy)]
struct LambdaInput {
    lambda: Span,
    slot: u32,
}

#[derive(Default)]
pub(super) struct EnhancedLambdaInputs {
    reads: HashMap<ExprId, LambdaInput>,
    /// Each lambda written as a call argument, with its call, by the lambda's span.
    arguments: OnceCell<HashMap<Span, (ExprId, ExprId)>>,
}

impl Checker<'_> {
    /// Record that `read` reads `local`, a lambda parameter of a flexible type that data flow has
    /// not proven present.
    pub(in crate::resolve) fn record_lambda_input_read(
        &mut self,
        read: ExprId,
        declaration: Option<LexicalValueDeclaration>,
        local: &Local,
        proven_present: bool,
    ) {
        let input = declaration.and_then(|declaration| match declaration.role() {
            LexicalValueRole::LambdaParameter { expression, slot } => Some(LambdaInput {
                lambda: expression,
                slot,
            }),
            _ => None,
        });
        match input {
            Some(input) if local.ty.is_platform_nullable() && !proven_present => {
                self.enhanced_locals.lambda_inputs.reads.insert(read, input);
            }
            _ => {
                self.enhanced_locals.lambda_inputs.reads.remove(&read);
            }
        }
    }

    /// Whether `read` reads a lambda parameter, whose marks are known only once the lambda's call
    /// is committed.
    pub(in crate::resolve) fn reads_lambda_input(&self, read: ExprId) -> bool {
        self.enhanced_locals.lambda_inputs.reads.contains_key(&read)
    }

    /// The marks of the lambda parameter `read` reads, `None` when it reads none.
    pub(in crate::resolve) fn lambda_input_enhancement(
        &self,
        read: ExprId,
    ) -> Option<TypeEnhancement> {
        let input = *self.enhanced_locals.lambda_inputs.reads.get(&read)?;
        Some(self.committed_input_marks(input).unwrap_or_default())
    }

    fn committed_input_marks(&self, input: LambdaInput) -> Option<TypeEnhancement> {
        let &(call, lambda) = self.lambda_arguments().get(&input.lambda)?;
        let selected = self.resolved_calls.get(&call)?;
        let arguments = self.resolved_call_arg_slots.get(&call)?;
        let parameter = arguments
            .argument_bindings
            .iter()
            .find(|binding| binding.argument == lambda)?
            .parameter;
        let target = selected.selected_result_target();
        // A member's parameters as declared still name its class's type parameters.
        let declared_member = match selected {
            ResolvedCall::Member(selected) => selected.member.declared_params.as_deref(),
            _ => None,
        };
        let parameters: &[Ty] = match declared_member {
            Some(parameters) => parameters,
            None => &target.signature?.params,
        };
        let TyKind::Fun(function) = parameters.get(parameter)?.non_null().kind() else {
            return None;
        };
        let position =
            function.context_count + usize::from(function.has_receiver) + input.slot as usize;
        let declared = *function.params.get(position)?;
        let receiver = self
            .checked_call_receiver(call)
            .map(|receiver| (self.expr_types[receiver.0 as usize], receiver));
        let mut bindings = HashMap::default();
        if let (Some(DispatchBinding::Explicit(owner)), Some((receiver_ty, receiver))) =
            (target.dispatch, receiver)
        {
            let marks = self.value_enhancement(receiver);
            self.bind_class_parameters(owner, receiver_ty, &marks, &mut bindings);
        }
        let explicit = self.has_checked_explicit_type_arguments(call);
        if let Some(signature) = target.signature.filter(|_| !explicit) {
            let receiver = receiver.filter(|_| target.receiver_parameter);
            let values = arguments
                .argument_bindings
                .iter()
                .filter_map(|binding| {
                    let declared = *signature.params.get(binding.parameter)?;
                    let declared = if binding.vararg_element {
                        declared.array_read_elem().unwrap_or(declared)
                    } else {
                        declared
                    };
                    Some((declared, binding.argument))
                })
                .collect::<Vec<_>>();
            bindings.extend(
                self.operand_parameter_marks(
                    &signature.formals,
                    signature
                        .receiver
                        .zip(receiver)
                        .map(|(declared, (_, value))| (declared, value)),
                    &values,
                ),
            );
        }
        Some(TypeEnhancement::NONE.substitute(declared, &|name| bindings.get(name).cloned()))
    }

    fn lambda_arguments(&self) -> &HashMap<Span, (ExprId, ExprId)> {
        self.enhanced_locals
            .lambda_inputs
            .arguments
            .get_or_init(|| {
                let mut lambdas = HashMap::default();
                for (index, expression) in self.file.expr_arena.iter().enumerate() {
                    let arguments = match expression {
                        Expr::Call { args, .. }
                        | Expr::SafeCall {
                            args: Some(args), ..
                        } => args,
                        _ => continue,
                    };
                    for &argument in arguments {
                        if matches!(self.file.expr(argument), Expr::Lambda { .. }) {
                            lambdas.insert(self.span(argument), (ExprId(index as u32), argument));
                        }
                    }
                }
                lambdas
            })
    }
}
