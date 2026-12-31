//! Result callbacks bound to exact local slots in a single checked Compose frame.

use crate::fx_hash::{HashMap, HashSet};
use crate::ir::{ExprId, FunId, IrExpr, IrFile};
use crate::plugins::{PluginRejection, PluginSourceView};
use crate::types::{FnSig, Ty, TyKind, TypeName};

use super::super::durable_keys::{java_string_hash, KeyPath};
use super::callback_parameters::{callback_result, declared_function_type};
use super::{
    argument_state, call_location, matching_value_calls, push_body_children, signature_string,
    statement_value, supplied_arguments, unsupported, ArgumentState, BodyScope, CallValues,
    ComposableCallSite, ComposableLambda, FunctionBody, LambdaIdentity, LambdaLiteral, LambdaSite,
    Memoization, SLOTS_PER_INT,
};

pub(super) struct LocalCallback {
    pub(super) binding: CallbackBinding,
    pub(super) lambda: ExprId,
    pub(super) implementation: FunId,
    pub(super) signature: &'static FnSig,
}

impl LocalCallback {
    pub(super) fn invocation(callbacks: &[Self], call: ExprId) -> bool {
        callbacks
            .iter()
            .any(|callback| callback.binding.invokes.contains(&call))
    }

    pub(super) fn forwarded(callbacks: &[Self], call: ExprId, value: ExprId) -> bool {
        callbacks
            .iter()
            .any(|callback| callback.binding.forwarded.contains(&(call, value)))
    }
}

/// The function whose local composable result callbacks are registered: its group key path, its
/// qualified name and its implementation.
pub(super) struct CallbackCaller<'a> {
    pub(super) path: &'a KeyPath<'a>,
    pub(super) qualified: &'a str,
    pub(super) function: FunId,
}

/// The statements of a body's own scope: a block that is itself a statement or the value of the
/// body (a result lambda returns its source block as one value) declares its locals in that scope.
fn scope_statements(ir: &IrFile, statements: &[ExprId]) -> Vec<ExprId> {
    let mut scope = Vec::new();
    let mut pending = statements.iter().rev().copied().collect::<Vec<_>>();
    while let Some(statement) = pending.pop() {
        match ir.expr(statement) {
            IrExpr::Block { stmts, value } => {
                pending.extend(value.iter().copied());
                pending.extend(stmts.iter().rev().copied());
            }
            _ => scope.push(statement),
        }
    }
    scope
}

pub(super) fn include_invocations(
    ir: &IrFile,
    roots: &[ExprId],
    callbacks: &[LocalCallback],
    calls: &mut Vec<ExprId>,
) {
    if callbacks
        .iter()
        .all(|callback| callback.binding.invokes.is_empty())
    {
        return;
    }
    let named = calls.drain(..).collect::<HashSet<_>>();
    for statement in scope_statements(ir, roots) {
        matching_value_calls(
            ir,
            statement_value(ir, statement),
            &|call| named.contains(&call) || LocalCallback::invocation(callbacks, call),
            calls,
        );
    }
}

#[derive(Clone, PartialEq, Eq)]
pub(in crate::plugins::compose) struct CallbackBinding {
    pub(super) declaration: ExprId,
    /// Reads in the declaration's own frame whose physical type the transform widens.
    pub(super) reads: Vec<ExprId>,
    pub(super) invokes: Vec<ExprId>,
    pub(super) forwarded: Vec<(ExprId, ExprId)>,
}

impl CallbackBinding {
    pub(in crate::plugins::compose) fn apply_type(&self, ir: &mut IrFile, result: Ty) {
        let IrExpr::Variable { ty, .. } = &mut ir.exprs[self.declaration as usize] else {
            unreachable!("a checked callback binding still declares its local");
        };
        *ty = result;
        for &read in &self.reads {
            ir.set_logical_type(read, result);
            if ir.physical_type(read).is_some() {
                ir.set_physical_type(read, result);
            }
        }
    }
}

fn result_callback(ty: Ty, composable: TypeName) -> Option<&'static FnSig> {
    let TyKind::Fun(signature) = ty.kind() else {
        return None;
    };
    (signature.ret != Ty::Unit
        && signature
            .type_annotations()
            .any(|annotation| annotation == composable))
    .then_some(signature)
}

pub(super) fn collect(
    ir: &IrFile,
    source: &PluginSourceView<'_>,
    body: &FunctionBody,
    composable: TypeName,
    named_calls: &[ExprId],
) -> Result<Vec<LocalCallback>, &'static str> {
    let mut callbacks = Vec::new();
    let mut by_slot = HashMap::default();
    let statements = scope_statements(ir, &body.statements);
    for &declaration in &statements {
        let IrExpr::Variable {
            index, ty, init, ..
        } = *ir.expr(declaration)
        else {
            continue;
        };
        let Some(signature) = result_callback(ty, composable) else {
            continue;
        };
        if signature.context_count != 0
            || signature.suspend
            || signature.params.len() >= SLOTS_PER_INT
        {
            return Err("a local composable result callback with an unsupported function type");
        }
        let Some(lambda) = init else {
            return Err("a local composable result callback without a lambda initializer");
        };
        // An alias of another value is no binding of its own: reading that value other than by
        // calling it is diagnosed where the value is declared.
        if matches!(ir.expr(lambda), IrExpr::GetValue(_)) {
            continue;
        }
        let IrExpr::Lambda {
            impl_fn, sam: None, ..
        } = *ir.expr(lambda)
        else {
            return Err("a local composable result callback without a lambda initializer");
        };
        if by_slot.insert(index, callbacks.len()).is_some() {
            return Err("multiple composable result callback bindings in one local slot");
        }
        callbacks.push(LocalCallback {
            binding: CallbackBinding {
                declaration,
                reads: Vec::new(),
                invokes: Vec::new(),
                forwarded: Vec::new(),
            },
            lambda,
            implementation: impl_fn,
            signature,
        });
    }
    let lookup = |expression| match *ir.expr(expression) {
        IrExpr::GetValue(slot) => by_slot.get(&slot).copied(),
        _ => None,
    };
    let mut invokes = Vec::new();
    for &statement in &statements {
        matching_value_calls(
            ir,
            statement_value(ir, statement),
            &|call| matches!(*ir.expr(call), IrExpr::InvokeFunction { func, .. } if lookup(func).is_some()),
            &mut invokes,
        );
    }
    let planned = invokes.into_iter().collect::<HashSet<_>>();
    let mut pending = statements.clone();
    pending.reverse();
    while let Some(expression) = pending.pop() {
        match ir.expr(expression) {
            IrExpr::Variable {
                index, ty, init, ..
            } if result_callback(*ty, composable).is_some() => {
                let alias = init.is_some_and(|init| matches!(ir.expr(init), IrExpr::GetValue(_)));
                if !alias
                    && by_slot
                        .get(index)
                        .is_none_or(|&slot| callbacks[slot].binding.declaration != expression)
                {
                    return Err("a local composable result callback declared outside the current body's statements");
                }
                pending.extend(init.iter().copied());
            }
            IrExpr::InvokeFunction {
                func,
                args,
                params,
                ret,
                ..
            } if lookup(*func).is_some() => {
                let callback = &mut callbacks[lookup(*func).expect("a checked frame binding")];
                if !planned.contains(&expression)
                    || *params != callback.signature.params
                    || *ret != callback.signature.ret
                {
                    return Err("a local composable result callback invoked outside a supported value expression");
                }
                callback.binding.reads.push(*func);
                callback.binding.invokes.push(expression);
                pending.extend(args.iter().rev().copied());
            }
            IrExpr::Call {
                callee,
                args,
                dispatch_receiver,
                ..
            } if named_calls.contains(&expression) => {
                let mut operands = Vec::new();
                operands.extend(dispatch_receiver.iter().copied());
                for (parameter, argument) in supplied_arguments(callee, args) {
                    if let Some(slot) = lookup(argument) {
                        let callback = &mut callbacks[slot];
                        let expected = declared_function_type(ir, callee, parameter);
                        if callback_result(ir, source, callee, parameter, composable)
                            != Some(callback.signature.ret)
                            || !matches!(expected.map(Ty::kind), Some(TyKind::Fun(signature)) if signature.params == callback.signature.params && signature.has_receiver == callback.signature.has_receiver)
                        {
                            return Err("a local composable result callback passed to a different function type");
                        }
                        callback.binding.reads.push(argument);
                        callback.binding.forwarded.push((expression, argument));
                    } else {
                        operands.push(argument);
                    }
                }
                pending.extend(operands.into_iter().rev());
            }
            IrExpr::SetValue { var, .. } if by_slot.contains_key(var) => {
                return Err("an assignment to a local composable result callback");
            }
            IrExpr::GetValue(_) if lookup(expression).is_some() => {
                return Err("a local composable result callback that escapes its planned calls");
            }
            _ => {
                let first = pending.len();
                push_body_children(ir, expression, &mut pending);
                pending[first..].reverse();
            }
        }
    }
    Ok(callbacks)
}

impl BodyScope<'_> {
    pub(super) fn local_callbacks(
        &self,
        ir: &IrFile,
        body: &FunctionBody,
        direct: &[ExprId],
        span: crate::diag::Span,
        rejections: &mut Vec<PluginRejection>,
    ) -> Option<Vec<LocalCallback>> {
        match collect(ir, self.source, body, self.composable, direct) {
            Ok(callbacks) => Some(callbacks),
            Err(reason) => {
                rejections.push(PluginRejection {
                    refusal: true,
                    span,
                    message: unsupported(reason),
                });
                None
            }
        }
    }

    pub(super) fn register_local_callbacks(
        &self,
        ir: &IrFile,
        callbacks: Vec<LocalCallback>,
        caller: CallbackCaller<'_>,
        direct_calls: &mut crate::fx_hash::HashSet<ExprId>,
        rejections: &mut Vec<PluginRejection>,
        lambdas: &mut Vec<ComposableLambda>,
    ) {
        let CallbackCaller {
            path,
            qualified,
            function: owner,
        } = caller;
        for callback in callbacks {
            let Some(name) = ir.value_names.get(&callback.binding.declaration) else {
                rejections.push(PluginRejection {
                    refusal: true,
                    span: self
                        .source
                        .expression_span(ir, callback.binding.declaration)
                        .unwrap_or(crate::diag::Span::new(0, 0)),
                    message: unsupported(
                        "a local composable result callback without a source name",
                    ),
                });
                continue;
            };
            let (receiver, parameters) = if callback.signature.has_receiver {
                let (&receiver, rest) = callback
                    .signature
                    .params
                    .split_first()
                    .expect("a checked extension callback has a receiver");
                (Some(receiver), rest)
            } else {
                (None, callback.signature.params.as_slice())
            };
            let signature = signature_string(
                "$anonymous$",
                receiver,
                parameters.iter().map(|&ty| (ty, None)),
                (callback.signature.ret, None),
            );
            let local_path = path.local_lambda_path(&signature, name);
            let key = java_string_hash(&local_path);
            let plan = self.materialized_lambda(
                ir,
                LambdaLiteral {
                    site: LambdaSite::Binding(callback.binding),
                    lambda: callback.lambda,
                    implementation: callback.implementation,
                    path: &local_path,
                    receiver: receiver.is_some(),
                },
                LambdaIdentity {
                    key,
                    memoization: Memoization::DirectResult,
                    qualified_caller: qualified,
                    caller_parameters: ir.functions[owner as usize].params.len() as u32,
                    path,
                    callee: None,
                    sibling: 0,
                    variable: None,
                },
                direct_calls,
                rejections,
                lambdas,
            );
            lambdas.extend(plan);
        }
    }

    pub(super) fn local_invoke(
        &self,
        ir: &IrFile,
        call: ExprId,
        values: CallValues<'_>,
        span: crate::diag::Span,
        rejections: &mut Vec<PluginRejection>,
    ) -> Option<(ComposableCallSite, String)> {
        let IrExpr::InvokeFunction { args, .. } = ir.expr(call) else {
            unreachable!("an authenticated local invocation invokes its callback");
        };
        let location = self.source.call_span(ir, call);
        let arguments = args
            .iter()
            .map(|&argument| argument_state(ir, argument, values))
            .collect::<Option<Vec<_>>>();
        let (Some(location), Some(mut arguments)) = (location, arguments) else {
            rejections.push(PluginRejection { refusal: true, span, message: unsupported("a local composable callback invocation without a checked argument state or source position") });
            return None;
        };
        arguments.push(ArgumentState::Uncertain);
        Some((
            ComposableCallSite {
                call,
                arguments,
                library_mask: false,
                inline_callee: false,
                value_parameters: Vec::new(),
                receiver: false,
                stability: Vec::new(),
                marker: None,
            },
            call_location(self.positions, location),
        ))
    }
}
