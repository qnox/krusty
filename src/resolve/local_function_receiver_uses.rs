//! Outer implicit-receiver captures required by local functions and propagated to call sites.
//!
//! Checking a `Stmt::LocalFun` observes which outer implicit receivers its defaults and body read,
//! in first-use order. Every call, callable reference, and operator site that selects that local
//! function marks those receivers as used at the site's scope so enclosing anonymous objects and
//! local classes retain and order the required receiver fields.

use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct LocalFunctionReceiverUse {
    pub(super) role: ReceiverDeclarationRole,
}

#[derive(Default)]
pub(super) struct LocalFunctionReceiverUses {
    receivers: HashMap<StmtId, Vec<LocalFunctionReceiverUse>>,
}

impl LocalFunctionReceiverUses {
    pub(super) fn insert(&mut self, statement: StmtId, receivers: Vec<LocalFunctionReceiverUse>) {
        if receivers.is_empty() {
            self.receivers.remove(&statement);
        } else {
            self.receivers.insert(statement, receivers);
        }
    }

    pub(super) fn get(&self, statement: StmtId) -> &[LocalFunctionReceiverUse] {
        self.receivers.get(&statement).map_or(&[], Vec::as_slice)
    }
}

impl Checker<'_> {
    /// Record every outer non-singleton implicit receiver read while checking `statement`.
    pub(super) fn record_local_function_receiver_captures(
        &mut self,
        statement: StmtId,
        outer_receivers: &[ImplicitReceiver],
        uses_before: usize,
    ) {
        let mut by_role: Vec<(usize, LocalFunctionReceiverUse)> = Vec::new();
        for receiver in outer_receivers {
            if receiver.receiver_depth == usize::MAX {
                continue;
            }
            let Some(role) = receiver.receiver_role else {
                continue;
            };
            let first_use = self.implicit_receiver_identity_uses.first_use_since(
                uses_before,
                receiver.identity,
                receiver.extension_receiver,
            );
            if first_use == usize::MAX {
                continue;
            }
            if let Some((recorded_first_use, _)) = by_role
                .iter_mut()
                .find(|(_, recorded)| recorded.role == role)
            {
                *recorded_first_use = (*recorded_first_use).min(first_use);
            } else {
                by_role.push((first_use, LocalFunctionReceiverUse { role }));
            }
        }
        by_role.sort_by_key(|(first_use, _)| *first_use);
        let ordered = by_role.into_iter().map(|(_, entry)| entry).collect();
        self.local_function_receiver_uses.insert(statement, ordered);
    }

    /// Record receiver uses at `site` for each outer implicit receiver captured by `statement`.
    pub(super) fn record_local_function_receiver_uses_at(
        &mut self,
        scope: &CheckerScope<'_>,
        site: capture_field_order::CaptureReadSite,
        statement: StmtId,
    ) {
        let used = self.local_function_receiver_uses.get(statement);
        if used.is_empty() {
            return;
        }
        let roles = used.iter().map(|entry| entry.role).collect::<Vec<_>>();
        let receivers = self.implicit_receivers(scope);
        for role in roles {
            let Some(receiver) = receivers.iter().copied().find(|receiver| {
                receiver.receiver_depth != usize::MAX && receiver.receiver_role == Some(role)
            }) else {
                // A local function is selectable only where its declaring scope is visible, so
                // every receiver it captured is still an implicit receiver here. Skipping one would
                // leave the enclosing class layout without the capture the lowering reads.
                let span = match site {
                    capture_field_order::CaptureReadSite::Expr(expression) => {
                        self.file.expression_source_span(expression)
                    }
                    capture_field_order::CaptureReadSite::Stmt(statement) => {
                        self.file.stmt_spans[statement.0 as usize]
                    }
                };
                self.diags.internal_error(
                    span,
                    "local function selection lost an outer implicit receiver it captured",
                );
                return;
            };
            match site {
                capture_field_order::CaptureReadSite::Expr(expression) => {
                    self.mark_extension_receiver_used(expression, receiver);
                }
                capture_field_order::CaptureReadSite::Stmt(statement) => {
                    self.mark_extension_receiver_stmt_used(statement, receiver);
                }
            }
        }
    }

    pub(super) fn mark_local_function_ref(
        &mut self,
        scope: &CheckerScope<'_>,
        e: ExprId,
        stmt_id: StmtId,
        bound_receiver: bool,
        type_arguments: Box<[Ty]>,
    ) {
        self.expr_lowers.insert(
            e,
            ExprLowering::LocalFunction {
                stmt_id,
                bound_receiver,
                type_arguments,
            },
        );
        self.record_local_function_receiver_uses_at(
            scope,
            capture_field_order::CaptureReadSite::Expr(e),
            stmt_id,
        );
    }

    pub(super) fn mark_local_function_call(
        &mut self,
        scope: &CheckerScope<'_>,
        call: ExprId,
        selected: ResolvedLocalFunctionCall,
    ) {
        let stmt_id = selected.stmt_id;
        crate::trace_compiler!(
            "resolve",
            "selected local call={call:?} stmt={stmt_id:?} receiver={:?} context={:?}",
            selected.receiver,
            selected.context_args,
        );
        self.resolved_calls
            .insert(call, ResolvedCall::LocalFunction(Box::new(selected)));
        self.record_local_function_receiver_uses_at(
            scope,
            capture_field_order::CaptureReadSite::Expr(call),
            stmt_id,
        );
    }

    /// The innermost local function named `name` — its LAST overload, the most recent declaration.
    pub(super) fn lookup_local_fun(
        &self,
        scope: &CheckerScope<'_>,
        name: &str,
    ) -> Option<(StmtId, Signature)> {
        self.lookup_local_fun_overloads(scope, name)?
            .last()
            .cloned()
    }

    /// Every overload of the innermost local function named `name`. Stops at the first scope that
    /// declares it: an outer scope's same-named local function is shadowed, not merged.
    pub(super) fn lookup_local_fun_overloads(
        &self,
        scope: &CheckerScope<'_>,
        name: &str,
    ) -> Option<Vec<(StmtId, Signature)>> {
        self.lookup_local_fun_overload_rungs(scope, name)
            .into_iter()
            .next()
    }

    pub(super) fn lookup_local_fun_overload_rungs(
        &self,
        scope: &CheckerScope<'_>,
        name: &str,
    ) -> Vec<Vec<(StmtId, Signature)>> {
        self.lookup_lexical_callable_overload_rungs(scope, name)
            .into_iter()
            .map(|overloads| {
                overloads
                    .into_iter()
                    .filter_map(|callable| match callable.origin {
                        LexicalCallableOrigin::Local(statement) => {
                            Some((statement, callable.signature))
                        }
                        LexicalCallableOrigin::Member { .. } => None,
                    })
                    .collect::<Vec<_>>()
            })
            .filter(|overloads| !overloads.is_empty())
            .collect()
    }
}
