use crate::fx_hash::HashMap;

use crate::ast::{Expr, ExprId, File, Stmt, StmtId};
use crate::resolve::{
    ImplicitReceiverSelection, ReceiverDeclarationRole, ResolvedCall, ResolvedContextArgument,
    ResolvedSuperCall, StmtLowering,
};
use crate::types::{Ty, TyKind};

/// Whether the checked lambda's value-parameter shape introduces Kotlin's implicit `it`.
/// Context and extension receivers are not value parameters, and a written empty arrow or an
/// anonymous function never introduces an omitted parameter.
pub(super) fn lambda_binds_implicit_it(
    file: &File,
    expression: ExprId,
    signature: Option<&crate::types::FnSig>,
) -> bool {
    matches!(file.expr(expression), Expr::Lambda { params, .. } if params.is_empty())
        && !file.anon_fun_lambdas.contains(&expression.0)
        && !file.lambda_explicit_arrows.contains(&expression.0)
        && signature.is_some_and(|signature| {
            let receivers = signature.context_count + usize::from(signature.has_receiver);
            signature.params.len().saturating_sub(receivers) == 1
        })
}

/// Semantic selections consumed by context-capture analysis. Keeping the related checker handoff
/// maps together prevents each new selected operation from widening the shared traversal's API.
pub(crate) struct SelectedContextSources<'a> {
    pub(crate) expr_types: &'a [Ty],
    pub(crate) implicit_receiver_selections: &'a HashMap<ExprId, ImplicitReceiverSelection>,
    pub(crate) context_args: &'a HashMap<ExprId, Vec<ResolvedContextArgument>>,
    pub(crate) resolved_calls: &'a HashMap<ExprId, ResolvedCall>,
    pub(crate) resolved_super_calls: &'a HashMap<ExprId, ResolvedSuperCall>,
    pub(crate) stmt_lowers: &'a HashMap<StmtId, StmtLowering>,
}

/// Every checker-selected context source used by `body`, normalized to the callable boundary that
/// owns `body`. Direct implicit receivers stay separate because their receiver coordinates still
/// include that callable's own receiver rungs; sources used through nested callables have those
/// nested bindings and receiver rungs removed.
pub(crate) fn selected_context_values(
    file: &File,
    sources: SelectedContextSources<'_>,
    body: ExprId,
    deep: bool,
) -> (Vec<ResolvedContextArgument>, Vec<ImplicitReceiverSelection>) {
    let scanned = scan_context_sources(file, sources, &[body], deep, false);
    (scanned.0, scanned.1)
}

/// The selected source of an implicit argument or receiver use in the capture-layout walk.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum ContextUseIdentity {
    Binding(u32),
    Receiver(ReceiverDeclarationRole),
}

/// The selected source of each implicit context argument or receiver and the expression that
/// passes it. A context receiver without a lexical alias still has a declaration identity.
pub(super) fn context_argument_sites(
    file: &File,
    sources: SelectedContextSources<'_>,
    roots: &[ExprId],
) -> Vec<(ExprId, ContextUseIdentity)> {
    scan_context_sources(file, sources, roots, true, true).2
}

type ScannedContextSources = (
    Vec<ResolvedContextArgument>,
    Vec<ImplicitReceiverSelection>,
    Vec<(ExprId, ContextUseIdentity)>,
);

fn scan_context_sources(
    file: &File,
    sources: SelectedContextSources<'_>,
    roots: &[ExprId],
    deep: bool,
    collect_sites: bool,
) -> ScannedContextSources {
    #[derive(Clone, Copy, Default)]
    struct NestedReceiverCounts {
        all: usize,
        implicit_this: usize,
    }

    #[derive(Default)]
    struct ScanState {
        nested_bound_names: Vec<String>,
        out: Vec<ResolvedContextArgument>,
        direct_implicit_receivers: Vec<ImplicitReceiverSelection>,
        /// When collected, each selected context binding with the expression that uses it.
        sites: Option<Vec<(ExprId, ContextUseIdentity)>>,
    }

    fn push_unique(out: &mut Vec<ResolvedContextArgument>, source: &ResolvedContextArgument) {
        if !out.contains(source) {
            out.push(source.clone());
        }
    }

    /// Record `source`, normalized to the scanned callable's boundary. `site` is the expression
    /// whose implicit context argument or receiver it is; `None` for a source that is not one.
    fn record_source(
        state: &mut ScanState,
        site: Option<ExprId>,
        source: &ResolvedContextArgument,
        nested_callable: bool,
        nested_receiver_count: NestedReceiverCounts,
    ) {
        let identity = match source {
            ResolvedContextArgument::Binding { flow_identity, .. } => {
                flow_identity.map(ContextUseIdentity::Binding)
            }
            ResolvedContextArgument::ImplicitReceiver(selection) => selection
                .context_binding
                .as_ref()
                .and_then(|binding| binding.flow_identity)
                .map(ContextUseIdentity::Binding)
                .or_else(|| {
                    selection
                        .context_receiver_role
                        .map(ContextUseIdentity::Receiver)
                }),
        };
        if let (Some(site), Some(identity), Some(sites)) = (site, identity, state.sites.as_mut()) {
            sites.push((site, identity));
        }
        let nested_bound_names = &state.nested_bound_names;
        if !nested_callable {
            if let ResolvedContextArgument::ImplicitReceiver(selection) = source {
                let mut selection = selection.clone();
                if let Some(binding) = selection.context_binding.as_mut() {
                    let name = &binding.name;
                    let body_local_depth = nested_bound_names
                        .iter()
                        .filter(|bound| *bound == name)
                        .count()
                        + usize::from(name == "this") * nested_receiver_count.implicit_this;
                    let Some(source) = binding.source.outside_nested_bindings(body_local_depth)
                    else {
                        return;
                    };
                    binding.source = source;
                }
                if !state.direct_implicit_receivers.contains(&selection) {
                    state.direct_implicit_receivers.push(selection);
                }
                return;
            }
        }
        let normalized = match source {
            ResolvedContextArgument::Binding {
                name,
                source,
                flow_identity,
            } => {
                let nested_depth = nested_bound_names
                    .iter()
                    .filter(|bound| *bound == name)
                    .count();
                let Some(source) = source.outside_nested_bindings(nested_depth) else {
                    return;
                };
                ResolvedContextArgument::Binding {
                    name: name.clone(),
                    source,
                    flow_identity: *flow_identity,
                }
            }
            ResolvedContextArgument::ImplicitReceiver(selection) => {
                let mut selection = selection.clone();
                if let Some(binding) = selection.context_binding.as_mut() {
                    let name = &binding.name;
                    let nested_depth = nested_bound_names
                        .iter()
                        .filter(|bound| *bound == name)
                        .count()
                        + usize::from(name == "this") * nested_receiver_count.implicit_this;
                    let Some(source) = binding.source.outside_nested_bindings(nested_depth) else {
                        return;
                    };
                    binding.source = source;
                } else if selection.singleton.is_none() {
                    let Some(receiver_depth) = selection
                        .receiver_depth
                        .checked_sub(nested_receiver_count.all)
                    else {
                        return;
                    };
                    selection.receiver_depth = receiver_depth;
                    selection.current = receiver_depth == 0;
                }
                ResolvedContextArgument::ImplicitReceiver(selection)
            }
        };
        push_unique(&mut state.out, &normalized);
    }

    fn scan(
        file: &File,
        sources: &SelectedContextSources<'_>,
        e: ExprId,
        deep: bool,
        nested_callable: bool,
        nested_receiver_count: NestedReceiverCounts,
        state: &mut ScanState,
    ) {
        if let Some(selection) = sources.implicit_receiver_selections.get(&e) {
            record_source(
                state,
                Some(e),
                &ResolvedContextArgument::ImplicitReceiver(selection.clone()),
                nested_callable,
                nested_receiver_count,
            );
        }
        if let Some(target) = sources.resolved_super_calls.get(&e) {
            record_source(
                state,
                Some(e),
                &ResolvedContextArgument::ImplicitReceiver(target.receiver.clone()),
                nested_callable,
                nested_receiver_count,
            );
        }
        if let Some(context_args) = sources.context_args.get(&e) {
            for source in context_args {
                record_source(
                    state,
                    Some(e),
                    source,
                    nested_callable,
                    nested_receiver_count,
                );
            }
        }
        if let Some(call) = sources.resolved_calls.get(&e) {
            match call {
                ResolvedCall::TopLevel(target) => {
                    for source in target.context_args.iter().flatten() {
                        record_source(
                            state,
                            Some(e),
                            source,
                            nested_callable,
                            nested_receiver_count,
                        );
                    }
                }
                ResolvedCall::Extension(target) => {
                    for source in target.context_args.iter().flatten() {
                        record_source(
                            state,
                            Some(e),
                            source,
                            nested_callable,
                            nested_receiver_count,
                        );
                    }
                }
                ResolvedCall::MemberExtension {
                    dispatch_receiver,
                    context_args,
                    ..
                } => {
                    record_source(
                        state,
                        Some(e),
                        &ResolvedContextArgument::ImplicitReceiver(dispatch_receiver.clone()),
                        nested_callable,
                        nested_receiver_count,
                    );
                    for source in context_args.iter().flatten() {
                        record_source(
                            state,
                            Some(e),
                            source,
                            nested_callable,
                            nested_receiver_count,
                        );
                    }
                }
                ResolvedCall::LocalFunction(target) => {
                    if let Some(StmtLowering::LocalFunction(function)) =
                        sources.stmt_lowers.get(&target.stmt_id)
                    {
                        for capture in &function.captures {
                            record_source(
                                state,
                                None,
                                &ResolvedContextArgument::Binding {
                                    name: capture.name.clone(),
                                    source:
                                        crate::resolve::ContextBindingSource::ProvenLocalDepth {
                                            shadow_depth: 0,
                                            lexical_binding: capture.lexical_binding,
                                        },
                                    flow_identity: capture.flow_identity,
                                },
                                nested_callable,
                                nested_receiver_count,
                            );
                        }
                    }
                    for source in &target.context_args {
                        record_source(
                            state,
                            Some(e),
                            source,
                            nested_callable,
                            nested_receiver_count,
                        );
                    }
                }
                ResolvedCall::Member(_) | ResolvedCall::Companion(_) => {}
            }
        }
        if let Expr::Block { stmts, trailing } = file.expr(e) {
            let saved_bound_len = state.nested_bound_names.len();
            for &statement in stmts {
                if let Some(StmtLowering::SuperPropertyWrite { target }) =
                    sources.stmt_lowers.get(&statement)
                {
                    record_source(
                        state,
                        Some(e),
                        &ResolvedContextArgument::ImplicitReceiver(target.receiver.clone()),
                        nested_callable,
                        nested_receiver_count,
                    );
                }
                if let Some(StmtLowering::BackingFieldWrite {
                    dispatch_receiver: Some(receiver),
                }) = sources.stmt_lowers.get(&statement)
                {
                    record_source(
                        state,
                        Some(e),
                        &ResolvedContextArgument::ImplicitReceiver(receiver.clone()),
                        nested_callable,
                        nested_receiver_count,
                    );
                }
                match file.stmt(statement) {
                    Stmt::For {
                        name, range, body, ..
                    } => {
                        scan(
                            file,
                            sources,
                            range.start,
                            deep,
                            nested_callable,
                            nested_receiver_count,
                            state,
                        );
                        scan(
                            file,
                            sources,
                            range.end,
                            deep,
                            nested_callable,
                            nested_receiver_count,
                            state,
                        );
                        state.nested_bound_names.push(name.clone());
                        scan(
                            file,
                            sources,
                            *body,
                            deep,
                            nested_callable,
                            nested_receiver_count,
                            state,
                        );
                        state.nested_bound_names.pop();
                    }
                    Stmt::ForEach {
                        name,
                        iterable,
                        body,
                        ..
                    } => {
                        scan(
                            file,
                            sources,
                            *iterable,
                            deep,
                            nested_callable,
                            nested_receiver_count,
                            state,
                        );
                        state.nested_bound_names.push(name.clone());
                        scan(
                            file,
                            sources,
                            *body,
                            deep,
                            nested_callable,
                            nested_receiver_count,
                            state,
                        );
                        state.nested_bound_names.pop();
                    }
                    // Local functions are lifted and own a separate capture ABI. Their bodies must
                    // not influence the enclosing lambda's capture inventory.
                    Stmt::LocalFun(_) => {}
                    _ => {
                        file.any_child_stmt(statement, &mut |child| {
                            scan(
                                file,
                                sources,
                                child,
                                deep,
                                nested_callable,
                                nested_receiver_count,
                                state,
                            );
                            false
                        });
                    }
                }
                match file.stmt(statement) {
                    Stmt::Local { name, .. }
                    | Stmt::LocalLateinit { name, .. }
                    | Stmt::LocalDelegate { name, .. } => {
                        state.nested_bound_names.push(name.clone())
                    }
                    Stmt::Destructure { entries, .. } => state.nested_bound_names.extend(
                        entries
                            .iter()
                            .filter(|entry| !entry.ignored)
                            .map(|entry| entry.name.clone()),
                    ),
                    _ => {}
                }
            }
            if let Some(trailing) = trailing {
                scan(
                    file,
                    sources,
                    *trailing,
                    deep,
                    nested_callable,
                    nested_receiver_count,
                    state,
                );
            }
            state.nested_bound_names.truncate(saved_bound_len);
            return;
        }
        if let Expr::Try {
            body,
            catches,
            finally,
        } = file.expr(e)
        {
            scan(
                file,
                sources,
                *body,
                deep,
                nested_callable,
                nested_receiver_count,
                state,
            );
            for catch in catches {
                state.nested_bound_names.push(catch.name.clone());
                scan(
                    file,
                    sources,
                    catch.body,
                    deep,
                    nested_callable,
                    nested_receiver_count,
                    state,
                );
                state.nested_bound_names.pop();
            }
            if let Some(finally) = finally {
                scan(
                    file,
                    sources,
                    *finally,
                    deep,
                    nested_callable,
                    nested_receiver_count,
                    state,
                );
            }
            return;
        }
        let lambda_sig = match sources
            .expr_types
            .get(e.0 as usize)
            .copied()
            .unwrap_or(Ty::Error)
            .kind()
        {
            TyKind::Fun(sig) => Some(sig),
            _ => None,
        };
        let nested_params = match file.expr(e) {
            Expr::Lambda { params, .. } if !params.is_empty() => Some(params.clone()),
            Expr::Lambda { .. } if !file.anon_fun_lambdas.contains(&e.0) => {
                let implicit_it = lambda_binds_implicit_it(file, e, lambda_sig);
                Some(if implicit_it {
                    vec!["it".to_string()]
                } else {
                    Vec::new()
                })
            }
            Expr::Lambda { .. } => Some(Vec::new()),
            _ => None,
        };
        let expression_receiver_count = if nested_params.is_some() {
            lambda_sig.map_or(0, |sig| sig.context_count + usize::from(sig.has_receiver))
        } else {
            0
        };
        let expression_named_context_count = if nested_params.is_some() {
            lambda_sig.map_or(0, |sig| {
                (file.anon_fun_context_count.get(&e.0).copied().unwrap_or(0) as usize)
                    .min(sig.context_count)
            })
        } else {
            0
        };
        let expression_implicit_this_count =
            expression_receiver_count.saturating_sub(expression_named_context_count);
        let expression_is_lambda = nested_params.is_some();
        if !deep && expression_is_lambda {
            return;
        }
        let children = std::cell::RefCell::new(Vec::new());
        file.any_child_expr(
            e,
            &mut |child| {
                children.borrow_mut().push(child);
                false
            },
            &mut |statement| {
                file.any_child_stmt(statement, &mut |child| {
                    children.borrow_mut().push(child);
                    false
                });
                false
            },
        );
        for child in children.into_inner() {
            let saved_bound_len = state.nested_bound_names.len();
            if let Some(params) = &nested_params {
                state.nested_bound_names.extend(params.iter().cloned());
            }
            scan(
                file,
                sources,
                child,
                deep,
                nested_callable || expression_is_lambda,
                NestedReceiverCounts {
                    all: nested_receiver_count.all + expression_receiver_count,
                    implicit_this: nested_receiver_count.implicit_this
                        + expression_implicit_this_count,
                },
                state,
            );
            state.nested_bound_names.truncate(saved_bound_len);
        }
    }

    let mut state = ScanState {
        sites: collect_sites.then(Vec::new),
        ..ScanState::default()
    };
    for &root in roots {
        scan(
            file,
            &sources,
            root,
            deep,
            false,
            NestedReceiverCounts::default(),
            &mut state,
        );
    }
    (
        state.out,
        state.direct_implicit_receivers,
        state.sites.unwrap_or_default(),
    )
}
