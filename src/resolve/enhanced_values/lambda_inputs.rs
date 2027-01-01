//! The marks of a lambda's receiver and parameters. A lambda's body is checked while the call taking it is
//! still being selected, so what an input takes from the call's type arguments is read back once
//! the call is committed: a read records which declared input it reads, and the marks are
//! computed from the selected declaration when asked for.

use std::cell::OnceCell;

use super::super::lexical_bindings::{LexicalValueDeclaration, LexicalValueRole};
use super::super::selected_result_publication::DispatchBinding;
use super::super::{Checker, ImplicitReceiver, Local, ResolvedCall};
use crate::ast::{Expr, ExprId};
use crate::diag::Span;
use crate::fx_hash::HashMap;
use crate::libraries::TypeEnhancement;
use crate::resolve::receiver_capture_identity::{LambdaReceiverSlot, ReceiverDeclarationRole};
use crate::types::{Ty, TyKind};

/// What a lambda takes: its receiver, or the parameter in a slot.
#[derive(Clone, Copy)]
enum LambdaInputPosition {
    Receiver,
    Parameter(u32),
}

/// An input of a lambda, by the lambda's source span.
#[derive(Clone, Copy)]
struct LambdaInput {
    lambda: Span,
    position: LambdaInputPosition,
}

/// What a selected call gives the inputs of one of its function parameters.
pub(in crate::resolve) struct FunctionInputMarks {
    has_receiver: bool,
    context_count: usize,
    /// One per input of the function type, in its order.
    pub(in crate::resolve) marks: Vec<TypeEnhancement>,
}

/// A member selected on a lambda's receiver without writing it.
#[derive(Clone, Copy)]
struct ImplicitReceiverUse {
    input: LambdaInput,
    ty: Ty,
}

#[derive(Default)]
pub(super) struct EnhancedLambdaInputs {
    reads: HashMap<ExprId, LambdaInput>,
    receiver_uses: HashMap<ExprId, ImplicitReceiverUse>,
    /// Reads of a property through one of `reads`, answered when asked for.
    properties: HashMap<ExprId, ResolvedCall>,
    /// Each lambda written as a call argument, with its call, by the lambda's span.
    arguments: OnceCell<HashMap<Span, (ExprId, ExprId)>>,
}

impl Checker<'_> {
    /// Record that `read` reads `local`, a lambda parameter, unless it is of a flexible type that
    /// data flow has proven present.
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
                position: LambdaInputPosition::Parameter(slot),
            }),
            _ => None,
        });
        match input {
            // Its own type need not be flexible: the mark may sit on a type argument.
            Some(input) if !(local.ty.is_platform_nullable() && proven_present) => {
                self.enhanced_locals.lambda_inputs.reads.insert(read, input);
            }
            _ => {
                self.enhanced_locals.lambda_inputs.reads.remove(&read);
            }
        }
    }

    /// Record that `expression` reads `receiver` as `this`, or selects a member on it without
    /// writing it. Only a lambda receiver is recorded, and one of a flexible type only where data
    /// flow has not proven it present. Its own type need not be flexible: `Box(javaValue())`
    /// carries the mark on a type argument.
    pub(in crate::resolve) fn record_lambda_receiver_use(
        &mut self,
        expression: ExprId,
        receiver: &ImplicitReceiver,
    ) {
        let input = match receiver.receiver_role {
            Some(ReceiverDeclarationRole::Lambda {
                expression: lambda,
                slot: LambdaReceiverSlot::Extension,
            }) if !(receiver.ty.is_platform_nullable() && receiver.proven_present) => {
                Some(LambdaInput {
                    lambda,
                    position: LambdaInputPosition::Receiver,
                })
            }
            _ => None,
        };
        let written = matches!(
            self.file.expr(expression),
            Expr::Name(name) if name == "this" || name.starts_with("this@")
        );
        let inputs = &mut self.enhanced_locals.lambda_inputs;
        inputs.reads.remove(&expression);
        inputs.receiver_uses.remove(&expression);
        match input {
            Some(input) if written => {
                inputs.reads.insert(expression, input);
            }
            Some(input) => {
                let ty = receiver.ty;
                inputs
                    .receiver_uses
                    .insert(expression, ImplicitReceiverUse { input, ty });
            }
            None => {}
        }
    }

    /// The expressions selecting a member on an implicit receiver that may be `null` according to
    /// Java, with the receiver's type, in source order of the arena.
    pub(in crate::resolve) fn java_nullable_receiver_uses(&self) -> Vec<(ExprId, Ty)> {
        let mut uses = self
            .enhanced_locals
            .lambda_inputs
            .receiver_uses
            .iter()
            .filter(|(_, used)| {
                used.ty.is_platform_nullable()
                    && self
                        .committed_input_marks(used.input)
                        .is_some_and(|marks| marks.warns_on_use())
            })
            .map(|(&expression, used)| (expression, used.ty))
            .collect::<Vec<_>>();
        uses.sort_unstable_by_key(|(expression, _)| expression.0);
        uses
    }

    /// Whether `read` reads a lambda parameter or receiver, or a local copied from one, whose marks
    /// are known only once the lambda's call is committed.
    pub(in crate::resolve) fn reads_lambda_input(&self, read: ExprId) -> bool {
        let inputs = &self.enhanced_locals.lambda_inputs;
        inputs.reads.contains_key(&read)
            || inputs.properties.contains_key(&read)
            || self.enhanced_locals.copies.contains_key(&read)
    }

    /// Defer a property read through a lambda input, whose marks are not known yet, or one that
    /// writes no receiver, which may be a lambda's. Returns whether it is deferred.
    pub(in crate::resolve) fn defer_lambda_input_property(
        &mut self,
        read: ExprId,
        receiver: Option<ExprId>,
        property: &ResolvedCall,
    ) -> bool {
        let deferred = match receiver {
            Some(receiver) => self.reads_lambda_input(receiver),
            None => true,
        };
        let properties = &mut self.enhanced_locals.lambda_inputs.properties;
        if deferred {
            properties.insert(read, property.clone());
        } else {
            properties.remove(&read);
        }
        deferred
    }

    /// The marks of a property read deferred by [`Self::defer_lambda_input_property`].
    pub(in crate::resolve) fn lambda_input_property_enhancement(
        &self,
        read: ExprId,
    ) -> Option<TypeEnhancement> {
        let property = self.enhanced_locals.lambda_inputs.properties.get(&read)?;
        self.call_result_enhancement(property, self.receiver_marks(read), None)
            .warns_on_use()
            .then(|| TypeEnhancement::NONE.with_use_warning(true))
    }

    /// The marks of the lambda input `read` reads, `None` when it reads none.
    pub(in crate::resolve) fn lambda_input_enhancement(
        &self,
        read: ExprId,
    ) -> Option<TypeEnhancement> {
        let input = *self.enhanced_locals.lambda_inputs.reads.get(&read)?;
        Some(self.committed_input_marks(input).unwrap_or_default())
    }

    /// The type and marks of the receiver `expression` selects on. One that is not written is a
    /// lambda's receiver, recorded as this expression's use of it.
    pub(super) fn receiver_marks(&self, expression: ExprId) -> Option<(Ty, TypeEnhancement)> {
        if let Some(receiver) = self.checked_call_receiver(expression) {
            let ty = self.expr_types[receiver.0 as usize];
            let marks = self.value_enhancement(receiver);
            return Some(
                if matches!(self.file.expr(expression), Expr::SafeCall { .. }) {
                    (ty.non_null(), marks.proven_present())
                } else {
                    (ty, marks)
                },
            );
        }
        let used = self
            .enhanced_locals
            .lambda_inputs
            .receiver_uses
            .get(&expression)?;
        let marks = self.committed_input_marks(used.input).unwrap_or_default();
        Some((used.ty, marks))
    }

    fn committed_input_marks(&self, input: LambdaInput) -> Option<TypeEnhancement> {
        let &(call, lambda) = self.lambda_arguments().get(&input.lambda)?;
        let inputs = self.committed_function_inputs(call, lambda)?;
        let position = match input.position {
            LambdaInputPosition::Receiver if inputs.has_receiver => inputs.context_count,
            LambdaInputPosition::Receiver => return None,
            LambdaInputPosition::Parameter(slot) => {
                inputs.context_count + usize::from(inputs.has_receiver) + slot as usize
            }
        };
        inputs.marks.into_iter().nth(position)
    }

    /// The marks the committed `call` gives each input of the function type that takes its
    /// `argument`, context parameters and receiver included, `None` when the parameter is not
    /// declared as a function type.
    pub(in crate::resolve) fn committed_function_inputs(
        &self,
        call: ExprId,
        argument: ExprId,
    ) -> Option<FunctionInputMarks> {
        let selected = self.resolved_calls.get(&call)?;
        let arguments = self.resolved_call_arg_slots.get(&call)?;
        let parameter = arguments
            .argument_bindings
            .iter()
            .find(|binding| binding.argument == argument)?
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
        let receiver = self.receiver_marks(call);
        let mut bindings = HashMap::default();
        if let (
            Some(DispatchBinding::Explicit(owner) | DispatchBinding::Implicit { owner, .. }),
            Some((receiver_ty, marks)),
        ) = (target.dispatch, &receiver)
        {
            self.bind_class_parameters(owner, *receiver_ty, marks, &mut bindings);
        }
        let explicit = self.has_checked_explicit_type_arguments(call);
        if let Some(signature) = target.signature.filter(|_| !explicit) {
            let values = arguments
                .argument_bindings
                .iter()
                // What an argument takes does not say what the call gives it.
                .filter(|binding| binding.argument != argument)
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
            let receiver = receiver
                .filter(|_| target.receiver_parameter)
                .zip(signature.receiver)
                .map(|((actual, marks), declared)| (declared, actual, marks));
            bindings.extend(self.operand_parameter_marks(&signature.formals, receiver, &values));
        }
        Some(FunctionInputMarks {
            has_receiver: function.has_receiver,
            context_count: function.context_count,
            marks: function
                .params
                .iter()
                .map(|&declared| {
                    TypeEnhancement::NONE.substitute(declared, &|name| bindings.get(name).cloned())
                })
                .collect(),
        })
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
