//! Field order of a local or anonymous class's captures across repeated checks of its body.
//!
//! Postponed generic-lambda checking may revisit the same construction while one receiver type is
//! temporarily `Pending`. Reconcile provisional capture inventories without replacing established
//! symbolic types or logical capture families. Only this layout algorithm interprets provisional
//! ordinals; recorded uses identify the selected logical value across reorder and forwarding.
//! The final check records kotlinc's first-use order and which captures need storage. No pending
//! semantic type may reach checked FIR.

use super::capture_storage::local_class_capture_expressions;
use super::context_capture::{context_argument_sites, ContextUseIdentity};
use super::scope::PathRoot;
use super::CheckerScope;
use super::{
    AnonymousObjectCapture, AnonymousObjectCaptureSource, ExprLowering, Local,
    ReceiverFnValueOrigin, ResolvedCall, ResolvedContextArgument, SelectedContextSources,
    StmtLowering, Ty,
};
use crate::ast::{
    ClassDecl, ClassInit, CtorDelegation, Decl, DeclId, Expr, ExprId, FunBody, FunDecl, Stmt,
    StmtId,
};
use crate::diag::Span;
use crate::fx_hash::{HashMap, HashSet};

/// Whether `delegate` is a non-contextual callable reference (`by receiver::property`).
///
/// Such a delegate is copied into the generated member accessors, so the captures it names cannot
/// stay constructor-parameter-only. A contextual reference instead keeps a `$delegate` field
/// initialized in `<init>`. The resolver's capture layout and the body checker both ask this one
/// question so that they agree on where a captured value is read.
pub(crate) fn is_property_reference_delegate(
    file: &crate::ast::File,
    context_args: &HashMap<ExprId, Vec<ResolvedContextArgument>>,
    delegate: ExprId,
) -> bool {
    matches!(file.expr(delegate), Expr::CallableRef { .. })
        && !context_args
            .get(&delegate)
            .is_some_and(|args| !args.is_empty())
}

/// Reconcile `selected` with the fields a previous check `established`. Returns the capture list
/// and, for each established field, its new ordinal (`None` when the capture was dropped).
pub(super) fn reconcile(
    established: Option<&[AnonymousObjectCapture]>,
    mut selected: Vec<AnonymousObjectCapture>,
    provisional: bool,
) -> (Vec<AnonymousObjectCapture>, Vec<Option<u32>>) {
    let Some(established) = established else {
        return (selected, Vec::new());
    };
    let mut field_remap = vec![None; established.len()];
    if !provisional {
        for (field, exact) in established.iter().enumerate() {
            if let Some(position) = selected
                .iter()
                .position(|capture| same_capture(capture, exact))
            {
                keep_established_facts(&mut selected[position], exact);
                field_remap[field] = u32::try_from(position).ok();
            }
        }
        return (selected, field_remap);
    }
    let mut pending = selected;
    let mut selected = Vec::with_capacity(established.len().max(pending.len()));
    for (field, exact) in established.iter().enumerate() {
        let Some(position) = pending
            .iter()
            .position(|capture| same_capture(capture, exact))
        else {
            field_remap[field] = u32::try_from(selected.len()).ok();
            selected.push(exact.clone());
            continue;
        };
        let mut capture = pending.remove(position);
        keep_established_facts(&mut capture, exact);
        field_remap[field] = u32::try_from(selected.len()).ok();
        selected.push(capture);
    }
    selected.extend(pending);
    (selected, field_remap)
}

/// Map each entry of `original` to its matching ordinal in `selected` (`None` if dropped).
pub(super) fn field_remap(
    original: &[AnonymousObjectCapture],
    selected: &[AnonymousObjectCapture],
) -> Vec<Option<u32>> {
    original
        .iter()
        .map(|exact| {
            selected
                .iter()
                .position(|capture| same_capture(capture, exact))
                .and_then(|position| u32::try_from(position).ok())
        })
        .collect()
}

pub(super) fn same_capture(
    capture: &AnonymousObjectCapture,
    exact: &AnonymousObjectCapture,
) -> bool {
    capture.enum_entry_storage == exact.enum_entry_storage
        && match (capture.source, exact.source) {
            (
                AnonymousObjectCaptureSource::ClassStorage(left),
                AnonymousObjectCaptureSource::ClassStorage(right),
            ) => left.identity == right.identity,
            (
                AnonymousObjectCaptureSource::ImplicitReceiver { .. },
                AnonymousObjectCaptureSource::ImplicitReceiver { .. },
            )
            | (
                AnonymousObjectCaptureSource::EnclosingInstance { .. },
                AnonymousObjectCaptureSource::EnclosingInstance { .. },
            ) => capture.same_direct_receiver(exact),
            (left, right) => {
                capture.name == exact.name
                    && left == right
                    && capture.lexical_binding == exact.lexical_binding
            }
        }
}

/// A capture keeps its established cell sharing, and its established type while the revisit knows
/// less: a pending type knows less than one that still holds an open call's variable (which that
/// call's solution completes), and both know less than a determined type.
fn keep_established_facts(capture: &mut AnonymousObjectCapture, exact: &AnonymousObjectCapture) {
    capture.shared_cell |= exact.shared_cell;
    // Demand discovered during a revisit cannot retag an already published capture family.
    capture.capture_dependency = exact.capture_dependency;
    capture.retain_constructor_projections(&exact.constructor_projections);
    if exact.type_knowledge() > capture.type_knowledge() {
        capture.ty = exact.ty;
        capture.storage_ty = exact.storage_ty;
    }
}

/// Put a local class's used receiver captures in the order its body first used them, as kotlinc
/// does, keeping every other capture in its field. `used` pairs each receiver's first-use position
/// with its declaration role. A reconstructed operand coordinate is not a receiver identity.
pub(super) fn order_receivers_by_first_use(
    captures: &mut [AnonymousObjectCapture],
    bindings: &mut [Option<u32>],
    mut used: Vec<(usize, super::ReceiverDeclarationRole)>,
) {
    used.sort_by_key(|(first_use, _)| *first_use);
    let fields = captures
        .iter()
        .enumerate()
        .filter(|(_, capture)| {
            matches!(
                capture.source,
                AnonymousObjectCaptureSource::ImplicitReceiver { .. }
                    | AnonymousObjectCaptureSource::EnclosingInstance { .. }
            ) && used
                .iter()
                .any(|(_, role)| Some(*role) == capture.receiver_role)
        })
        .map(|(field, _)| field)
        .collect::<Vec<_>>();
    let mut ordered = fields
        .iter()
        .map(|&field| (captures[field].clone(), bindings[field]))
        .collect::<Vec<_>>();
    ordered.sort_by_key(|(capture, _)| {
        used.iter()
            .position(|(_, role)| Some(*role) == capture.receiver_role)
    });
    for (field, (capture, binding)) in fields.into_iter().zip(ordered) {
        captures[field] = capture;
        bindings[field] = binding;
    }
}

/// kotlinc's first-use order of a local class's lexical-value captures.
///
/// kotlinc's closure analysis lists the values a closure reads itself, in source order, and then
/// the values of the closures it includes, in the order it meets them. A class's own code is its
/// property initializers, `init` blocks and delegation values; it includes its primary constructor
/// (parameter defaults, then super-constructor arguments, then a local superclass) and then its
/// members, in source order. A lambda or an anonymous object is included where it is written; a
/// local function where it is called or referenced, and a local or inner class where it is
/// constructed. One that is never used is never included by kotlinc and captures nothing there.
/// krusty's capture set still holds what such a declaration reads, so the walk includes it after
/// everything else its closure includes.
///
/// Every use is a resolved identity the checked body recorded: a read or write bound to the
/// class's capture storage, a read or write of a captured delegated local (which keeps its
/// lexical binding), or a capture of an included declaration. One declared inside the class names
/// this class's storage directly; one declared outside it names the lexical binding the class
/// captured for it. Nothing is matched by spelling, so a same-named member (`fun b() = b()`) is
/// not a use of a captured `b`.
///
/// Field identities do not change: `order[position]` is the capture field kotlinc puts at that
/// position of the constructor prefix and the field table. An implicit receiver the body uses
/// takes its place in that order, beside the values. An enclosing instance, and an implicit
/// receiver this visit did not see used, keeps its field. A value capture without a use means
/// the class body was not completely checked in this visit; such a visit publishes no order, and
/// checked FIR rejects a local class whose captures never received one.
///
/// The same walk decides storage. kotlinc's constructor code (the primary constructor's defaults and
/// super-constructor arguments, the property initializers and `init` blocks, and each secondary
/// constructor's defaults, delegation arguments and body) reads a capture from its constructor
/// parameter. A value capture whose every use is such a direct read needs no field. Shared cells
/// and captured delegated locals whose every use stays in constructor code (reads, writes, and
/// constructor-included local functions/objects) also stay in their constructor parameters without
/// backing fields. Every other use keeps a field: a member, a non-constructor lambda, an escaped
/// local function or classifier, an implicit context argument, and an inner class (which reads the
/// outer instance's storage). A data class's generated `copy` constructs the class again from its
/// storage, so its captures all keep fields.
pub(super) struct AnonymousCaptureFinalization<'a> {
    pub(super) declaration: DeclId,
    pub(super) construction: ExprId,
    pub(super) candidates: &'a [super::AnonymousCaptureCandidate],
    pub(super) established: Option<&'a [AnonymousObjectCapture]>,
    pub(super) postponed: bool,
    pub(super) forwarded: &'a super::receiver_uses::ReceiverUseSites,
}

fn has_undetermined_candidate(candidates: &[super::AnonymousCaptureCandidate]) -> bool {
    let undetermined = |ty: Ty| ty.mentions_pending() || ty.mentions_type_variable();
    candidates.iter().any(|candidate| {
        undetermined(candidate.ty) || candidate.delegate_storage.is_some_and(undetermined)
    })
}

impl super::Checker<'_> {
    pub(super) fn record_provisional_anonymous_captures(
        &mut self,
        declaration: DeclId,
        construction: ExprId,
        candidates: &[super::AnonymousCaptureCandidate],
    ) -> Option<Vec<AnonymousObjectCapture>> {
        let established = self
            .discovered_anonymous_captures
            .get(&declaration)
            .cloned();
        let local_operator_callables = SelectedLocalOperatorCallables::from_checker(self);
        super::anonymous_object_capture::record_anonymous_construction_captures(
            self.file,
            super::anonymous_object_capture::AnonymousCaptureRecording {
                construction,
                lexical_scope: &self.anonymous_lexical_scope,
                candidates,
                established: established.as_deref(),
                preserve_missing: true,
                selected_local_callables:
                    super::anonymous_object_capture::SelectedLocalCallableCaptures {
                        calls: &self.resolved_calls,
                        expressions: &self.expr_lowers,
                        statements: &self.stmt_lowers,
                        local_operator_callables: &local_operator_callables,
                        constructor_arguments:
                            super::capture_storage::ConstructorArgumentUses::Candidates,
                        forwarded: None,
                    },
            },
            &mut self.discovered_anonymous_captures,
        );
        established
    }

    /// Finalize the selected anonymous prefix before publishing its checked lifetime demands.
    pub(super) fn finish_anonymous_capture_layout(
        &mut self,
        scope: &CheckerScope<'_>,
        finalization: AnonymousCaptureFinalization<'_>,
    ) -> bool {
        let AnonymousCaptureFinalization {
            declaration,
            construction,
            candidates,
            established,
            postponed,
            forwarded,
        } = finalization;
        let Some(owner) = self.body_class_storage_owner(declaration) else {
            return false;
        };
        let provisional = postponed || has_undetermined_candidate(candidates);
        if !provisional {
            self.finalized_anonymous_captures.insert(declaration);
        }
        let original = self
            .discovered_anonymous_captures
            .get(&declaration)
            .cloned()
            .unwrap_or_default();
        let local_operator_callables = SelectedLocalOperatorCallables::from_checker(self);
        super::anonymous_object_capture::record_anonymous_construction_captures(
            self.file,
            super::anonymous_object_capture::AnonymousCaptureRecording {
                construction,
                lexical_scope: &self.anonymous_lexical_scope,
                candidates,
                established,
                preserve_missing: provisional,
                selected_local_callables:
                    super::anonymous_object_capture::SelectedLocalCallableCaptures {
                        calls: &self.resolved_calls,
                        expressions: &self.expr_lowers,
                        statements: &self.stmt_lowers,
                        local_operator_callables: &local_operator_callables,
                        constructor_arguments:
                            super::capture_storage::ConstructorArgumentUses::Checked {
                                expressions: &self.expr_lowers,
                                types: &self.expr_types,
                                delegations: &self.resolved_primary_ctor_delegations,
                            },
                        forwarded: Some(forwarded),
                    },
            },
            &mut self.discovered_anonymous_captures,
        );
        let fields = field_remap(
            &original,
            self.discovered_anonymous_captures
                .get(&declaration)
                .map_or(&[], Vec::as_slice),
        );
        // Descendants were checked against provisional fields. Rewrite their selected sources
        // through the finalized permutation instead of replaying the nested class bodies.
        if !super::anonymous_capture_remap::remap_owned_anonymous_class_storage_captures(
            self.file,
            declaration,
            &self.anonymous_lexical_scope,
            &self.discovered_anonymous_super_forwards,
            &self.resolved_primary_ctor_delegations,
            super::anonymous_capture_remap::CaptureFieldRemap {
                owner,
                fields: &fields,
                original: &original,
            },
            &mut self.discovered_anonymous_captures,
        ) {
            return false;
        }
        if let Some(mut captures) = self.discovered_anonymous_captures.remove(&declaration) {
            self.extend_anonymous_selected_captures(scope, declaration, &mut captures);
            self.discovered_anonymous_captures
                .insert(declaration, captures);
        }
        self.refresh_anonymous_receiver_capture_fields(declaration, candidates);
        if let Some(captures) = self
            .discovered_anonymous_captures
            .get(&declaration)
            .cloned()
        {
            self.publish_anonymous_capture_layout(scope, declaration, &captures);
        }
        true
    }

    pub(super) fn publish_local_class_capture_layout(
        &mut self,
        scope: &CheckerScope<'_>,
        statement: StmtId,
        declaration: DeclId,
        class: &ClassDecl,
    ) {
        let Some(captures) = self.discovered_local_class_captures.get(&declaration) else {
            return;
        };
        let bindings = self
            .discovered_local_class_capture_bindings
            .get(&declaration)
            .map_or(&[][..], Vec::as_slice);
        let Some(owner) = self.body_class_storage_owner(declaration) else {
            self.diags
                .internal_error(class.span, "class storage has no checked classifier owner");
            return;
        };
        let mut uses = FirstUses::for_class(
            self,
            scope,
            Some(statement),
            (owner, class),
            captures,
            bindings,
        );
        uses.collect(Closure::Class(class, Some(declaration)));
        if let Some(unordered) = uses.unordered.take() {
            let message = format!("internal error: local class '{}': {unordered}", class.name);
            self.diags.error(class.span, message);
            return;
        }
        // A revisit that does not check the whole body (one for signature defaults) keeps the
        // order of the complete check: established capture fields keep their identities.
        let Some(order) = first_use_order(captures, &uses.fields) else {
            return;
        };
        let stored = stored_captures(class, captures, &uses.fields, &uses.stored);
        let construction_reads = uses.construction_reads;
        let layouts = &mut self.class_capture_uses.layouts;
        layouts.construction_reads.extend(construction_reads);
        layouts.orders.insert(declaration, order);
        layouts.stored.insert(declaration, stored);
    }

    /// Anonymous classes use the same checked storage demands and the same first-use constructor
    /// order as local classes. They have a declaration identity, not a local-declaration statement.
    pub(super) fn publish_anonymous_capture_layout(
        &mut self,
        scope: &CheckerScope<'_>,
        declaration: DeclId,
        captures: &[AnonymousObjectCapture],
    ) {
        let Decl::Class(class) = self.file.decl(declaration) else {
            return;
        };
        // The caller supplies the selected vector: a retained inline body may consume canonical
        // Pass-1 captures without running capture discovery in this checker instance.
        let bindings = captures
            .iter()
            .map(|capture| capture.lexical_binding)
            .collect::<Vec<_>>();
        let Some(owner) = self.body_class_storage_owner(declaration) else {
            self.diags
                .internal_error(class.span, "class storage has no checked classifier owner");
            return;
        };
        let mut uses = FirstUses::for_class(self, scope, None, (owner, class), captures, &bindings);
        uses.collect(Closure::Class(class, Some(declaration)));
        if let Some(unordered) = uses.unordered.take() {
            self.diags.internal_error(
                class.span,
                format!("internal error: anonymous class: {unordered}"),
            );
            return;
        }
        // A capture with no recorded use keeps its field position. The construction was checked
        // against this vector, so that vector is the order when first use cannot place every value.
        let order = first_use_order(captures, &uses.fields).unwrap_or_else(|| {
            (0..captures.len())
                .map(|field| u32::try_from(field).expect("too many anonymous captures"))
                .collect()
        });
        let stored = stored_captures(class, captures, &uses.fields, &uses.stored);
        let construction_reads = uses.construction_reads;
        let layouts = &mut self.class_capture_uses.layouts;
        layouts.construction_reads.extend(construction_reads);
        layouts.orders.insert(declaration, order);
        layouts.stored.insert(declaration, stored);
        if let Some(frame) = self.constructor_receiver_frames.finished(declaration) {
            layouts
                .constructor_frames
                .insert(declaration, frame.clone());
        }
    }

    /// Record the lexical identities of a local function's captured values in kotlinc's first-use
    /// order, which a class that includes the function takes them in. The function's own capture
    /// vector, which its lifted parameters and the capture dependencies follow, is left as it is.
    ///
    /// The walk is the class walk's: the function reads its values in source order (parameter
    /// defaults, then the body) and then includes the lambdas, local functions and classifiers it
    /// uses. Every use is the flow identity a read or write of the captured binding recorded, or
    /// the lexical identity an included declaration captured, never a spelling. A capture with no
    /// recorded use or no lexical identity has no first-use position; that is reported, and no
    /// order is published, rather than placing it by name or declaration. `locals` is the exact
    /// binding of each capture in `captured`.
    pub(super) fn record_local_function_first_use(
        &mut self,
        scope: &CheckerScope<'_>,
        statement: StmtId,
        function: &FunDecl,
        captured: &[(String, Ty, bool)],
        locals: &[Option<Local>],
        outer_receivers: &[super::ImplicitReceiver],
    ) {
        let bindings = locals
            .iter()
            .map(|local| {
                local
                    .as_ref()
                    .and_then(|local| local.lexical_capture_identity)
            })
            .collect::<Vec<_>>();
        let delegated = locals
            .iter()
            .enumerate()
            .filter_map(|(capture, local)| {
                Some((local.as_ref()?.flow_identity, u32::try_from(capture).ok()?))
            })
            .collect::<Vec<_>>();
        let receiver_uses = self.local_function_receiver_uses.get(statement).to_vec();
        let mut capture_keys = bindings
            .iter()
            .map(|binding| binding.map(LocalFunctionCaptureKey::Lexical))
            .collect::<Vec<_>>();
        capture_keys.extend(
            receiver_uses
                .iter()
                .map(|entry| Some(LocalFunctionCaptureKey::Receiver(entry.role))),
        );
        let mut context_delegated = delegated
            .iter()
            .map(|&(binding, field)| (ContextUseIdentity::Binding(binding), field))
            .collect::<Vec<_>>();
        for (offset, entry) in receiver_uses.iter().enumerate() {
            let field = u32::try_from(captured.len() + offset).expect("too many local captures");
            context_delegated.push((ContextUseIdentity::Receiver(entry.role), field));
            if let super::ReceiverDeclarationRole::ContextParameter(declaration) = entry.role {
                if let Some(identity) = self.context_parameter_flow_identity(scope, declaration) {
                    context_delegated.push((ContextUseIdentity::Binding(identity), field));
                }
            }
        }
        let span = self.file.stmt_spans[statement.0 as usize];
        let roots = callable_roots(&function.params, &function.body);
        let context_uses = self.context_argument_captures(&roots, &context_delegated);
        let mut receiver_expression_uses: HashMap<ExprId, Vec<u32>> = HashMap::default();
        if !receiver_uses.is_empty() {
            for (&expression, &identity) in &self.implicit_receiver_identities {
                let Some(role) = outer_receivers
                    .iter()
                    .find(|receiver| receiver.identity == identity)
                    .and_then(|receiver| receiver.receiver_role)
                    .or_else(|| scope.implicit_receiver_role(identity))
                else {
                    continue;
                };
                let Some(offset) = receiver_uses.iter().position(|entry| entry.role == role) else {
                    continue;
                };
                let field =
                    u32::try_from(captured.len() + offset).expect("too many local captures");
                receiver_expression_uses
                    .entry(expression)
                    .or_default()
                    .push(field);
            }
        }
        let mut uses = FirstUses {
            checker: self,
            statement: Some(statement),
            inner_classes: Vec::new(),
            read_namespace: CaptureReadNamespace::OwnStorage,
            owner: Owner::Function,
            classifier: None,
            span,
            captures: &[],
            bindings: &bindings,
            capture_keys,
            lexical_reads: delegated,
            fields: Vec::new(),
            included: std::iter::once(Inclusion::LocalFunction(statement)).collect(),
            context_uses,
            receiver_expression_uses,
            delegate_reads: HashMap::default(),
            local_operator_callables: SelectedLocalOperatorCallables::from_checker(self),
            unordered: None,
            use_site: CaptureUseSite::Body,
            stored: HashSet::default(),
            construction_reads: Vec::new(),
        };
        uses.collect(Closure::Callable(roots));
        let (first_uses, included_unordered, capture_keys) =
            (uses.fields, uses.unordered, uses.capture_keys);
        let unordered = (0..captured.len()).find(|&capture| {
            bindings[capture].is_none() || !first_uses.contains(&(capture as u32))
        });
        let order = match (included_unordered, unordered) {
            (Some(unordered), _) => Err(unordered),
            (None, Some(capture)) => Err(UnorderedCapture {
                function: function.name.clone(),
                capture: Some(captured[capture].0.clone()),
            }),
            (None, None) => {
                let mut keys = first_uses
                    .iter()
                    .filter_map(|&capture| capture_keys.get(capture as usize).copied().flatten())
                    .collect::<Vec<_>>();
                for entry in &receiver_uses {
                    let key = LocalFunctionCaptureKey::Receiver(entry.role);
                    if !keys.contains(&key) {
                        keys.push(key);
                    }
                }
                Ok(keys.into_boxed_slice())
            }
        };
        self.class_capture_uses
            .function_orders
            .insert(statement, order);
    }

    /// The captures that each expression under `roots` passes as an implicit context argument or
    /// receiver. `delegated` maps a capture's binding (flow identity) to the capture; each passed
    /// value is the flow identity the checker recorded when it selected the value.
    fn context_argument_captures(
        &self,
        roots: &[ExprId],
        delegated: &[(ContextUseIdentity, u32)],
    ) -> HashMap<ExprId, Vec<u32>> {
        let sources = SelectedContextSources {
            expr_types: &self.expr_types,
            implicit_receiver_selections: &self.implicit_receiver_selections,
            context_args: &self.context_args,
            resolved_calls: &self.resolved_calls,
            resolved_super_calls: &self.resolved_super_calls,
            stmt_lowers: &self.stmt_lowers,
        };
        let mut uses = HashMap::<ExprId, Vec<u32>>::default();
        for (site, identity) in context_argument_sites(self.file, sources, roots) {
            if let Some(&(_, capture)) = delegated.iter().find(|(binding, _)| *binding == identity)
            {
                uses.entry(site).or_default().push(capture);
            }
        }
        uses
    }

    /// Collect all local binding flow identities written directly by `expression` (including
    /// inline-spliced lambdas such as `run { ... }`), stopping at non-inline lambdas and local
    /// functions whose writes remain governed by capturing-closure stability rules.
    pub(super) fn collect_direct_written_bindings(
        &self,
        expression: ExprId,
        out: &mut HashSet<u32>,
    ) {
        self.visit_expression_writes(expression, false, &mut |usage| {
            if let StorageUse::Binding(written) = usage {
                out.insert(*written);
            }
            false
        });
    }

    /// Whether a statement anywhere in `expression` (a nested lambda's or local function's body
    /// too) assigns the local binding whose flow identity is `identity`.
    pub(super) fn expression_writes_binding(&self, expression: ExprId, identity: u32) -> bool {
        self.visit_expression_writes(
            expression,
            true,
            &mut |usage| matches!(usage, StorageUse::Binding(written) if *written == identity),
        )
    }

    fn visit_expression_writes(
        &self,
        expression: ExprId,
        descend_closures: bool,
        on_write: &mut impl FnMut(&StorageUse) -> bool,
    ) -> bool {
        let file = self.file;
        let mut pending = vec![expression];
        while let Some(expression) = pending.pop() {
            if !descend_closures
                && matches!(file.expr(expression), Expr::Lambda { .. })
                && !self.lambda_is_inline_spliced(expression)
            {
                continue;
            }
            if let Expr::IncDec { target, .. } = file.expr(expression) {
                if self
                    .resolved_inc_dec
                    .contains_key(&super::IncDecSite::Expression(expression))
                {
                    if let Some(PathRoot::Value(written)) = self.read_flow_roots.get(target) {
                        if on_write(&StorageUse::Binding(*written)) {
                            return true;
                        }
                    }
                }
            }
            let mut statements = Vec::new();
            file.any_child_expr(
                expression,
                &mut |child| {
                    pending.push(child);
                    false
                },
                &mut |statement| {
                    statements.push(statement);
                    false
                },
            );
            while let Some(statement) = statements.pop() {
                if !descend_closures && matches!(file.stmt(statement), Stmt::LocalFun(_)) {
                    continue;
                }
                if let Some(usage) = self.class_capture_uses.writes.get(&statement) {
                    if on_write(usage) {
                        return true;
                    }
                }
                file.any_child_stmt(statement, &mut |child| {
                    pending.push(child);
                    false
                });
            }
        }
        false
    }

    /// Record an assignment to capture storage or to a local's binding.
    pub(super) fn record_class_storage_write(&mut self, statement: StmtId, target: Option<Local>) {
        let target = match target.map(|local| (local.origin, local.flow_identity)) {
            Some((ReceiverFnValueOrigin::ClassStorage(storage), _)) => StorageUse::Field(storage),
            Some((ReceiverFnValueOrigin::EnumEntryPropertyStorage { owner, field, .. }, _)) => {
                StorageUse::EnumEntryField { owner, field }
            }
            Some((ReceiverFnValueOrigin::Local, identity)) => StorageUse::Binding(identity),
            _ => return,
        };
        self.class_capture_uses.writes.insert(statement, target);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum LocalFunctionCaptureKey {
    Lexical(u32),
    Receiver(super::ReceiverDeclarationRole),
}

/// Resolver-only storage-use facts that order local-class captures.
#[derive(Default)]
pub(super) struct ClassCaptureUses {
    /// Assignment statements and what each one writes.
    writes: HashMap<StmtId, StorageUse>,
    /// What gets published.
    pub(super) layouts: LocalClassCaptureLayouts,
    /// Each local function's captured lexical and receiver identities in first-use order, which a
    /// class that includes the function takes them in, or the capture no recorded use orders.
    function_orders: HashMap<StmtId, Result<Box<[LocalFunctionCaptureKey]>, UnorderedCapture>>,
}

/// Where a local class or closure read occurs in checked code.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CaptureReadSite {
    Expr(ExprId),
    Stmt(StmtId),
}

/// A capture read whose value comes from the enclosing class's constructor parameter rather than
/// instance storage.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ConstructionRead {
    Expr(ExprId),
    LocalCallable {
        site: CaptureReadSite,
        callable: StmtId,
    },
}

/// Selected local operator, destructuring, and compound-assignment functions grouped by source site.
pub(super) struct SelectedLocalOperatorCallables {
    expr_operators: HashMap<ExprId, Vec<StmtId>>,
    stmt_destructures: HashMap<StmtId, Vec<StmtId>>,
    stmt_operators: HashMap<StmtId, Vec<StmtId>>,
}

impl SelectedLocalOperatorCallables {
    pub(super) fn from_checker(checker: &super::Checker<'_>) -> Self {
        if checker.resolved_operator_calls.is_empty()
            && checker.resolved_destructure_components.is_empty()
            && checker.resolved_stmt_operator_calls.is_empty()
        {
            return Self {
                expr_operators: HashMap::default(),
                stmt_destructures: HashMap::default(),
                stmt_operators: HashMap::default(),
            };
        }
        let mut expr_grouped: HashMap<ExprId, Vec<(u8, StmtId)>> = HashMap::default();
        for (&(expr, op), selected) in checker.resolved_operator_calls.iter() {
            if let ResolvedCall::LocalFunction(call) = selected.call.as_ref() {
                expr_grouped
                    .entry(expr)
                    .or_default()
                    .push((op as u8, call.stmt_id));
            }
        }
        let mut stmt_destructures_grouped: HashMap<StmtId, Vec<(usize, StmtId)>> =
            HashMap::default();
        for (&(stmt, index), target) in checker.resolved_destructure_components.iter() {
            if let ResolvedCall::LocalFunction(call) = target.call.as_ref() {
                stmt_destructures_grouped
                    .entry(stmt)
                    .or_default()
                    .push((index, call.stmt_id));
            }
        }
        let mut stmt_operators_grouped: HashMap<StmtId, Vec<(u8, StmtId)>> = HashMap::default();
        for (&(stmt, op), selected) in checker.resolved_stmt_operator_calls.iter() {
            if let ResolvedCall::LocalFunction(call) = selected.call.as_ref() {
                stmt_operators_grouped
                    .entry(stmt)
                    .or_default()
                    .push((op as u8, call.stmt_id));
            }
        }
        fn finalize<K: Eq + std::hash::Hash, O: Ord>(
            grouped: HashMap<K, Vec<(O, StmtId)>>,
        ) -> HashMap<K, Vec<StmtId>> {
            grouped
                .into_iter()
                .map(|(k, mut entries)| {
                    entries.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1 .0.cmp(&b.1 .0)));
                    let mut out = Vec::with_capacity(entries.len());
                    for (_, stmt) in entries {
                        if !out.contains(&stmt) {
                            out.push(stmt);
                        }
                    }
                    (k, out)
                })
                .collect()
        }
        Self {
            expr_operators: finalize(expr_grouped),
            stmt_destructures: finalize(stmt_destructures_grouped),
            stmt_operators: finalize(stmt_operators_grouped),
        }
    }

    pub(super) fn expr_local_callables(
        &self,
        calls: &HashMap<ExprId, ResolvedCall>,
        expressions: &HashMap<ExprId, ExprLowering>,
        expression: ExprId,
    ) -> Vec<StmtId> {
        let mut out = Vec::new();
        if let Some(
            ExprLowering::LocalFunction { stmt_id, .. }
            | ExprLowering::AdaptedLocalFunctionRef { stmt_id, .. },
        ) = expressions.get(&expression)
        {
            out.push(*stmt_id);
        }
        if let Some(ResolvedCall::LocalFunction(call)) = calls.get(&expression) {
            if !out.contains(&call.stmt_id) {
                out.push(call.stmt_id);
            }
        }
        if let Some(operators) = self.expr_operators.get(&expression) {
            for &stmt_id in operators {
                if !out.contains(&stmt_id) {
                    out.push(stmt_id);
                }
            }
        }
        out
    }

    pub(super) fn stmt_local_callables(
        &self,
        statements: &HashMap<StmtId, StmtLowering>,
        statement: StmtId,
    ) -> Vec<StmtId> {
        let mut out = Vec::new();
        if let Some(destructures) = self.stmt_destructures.get(&statement) {
            for &stmt_id in destructures {
                if !out.contains(&stmt_id) {
                    out.push(stmt_id);
                }
            }
        }
        if let Some(operators) = self.stmt_operators.get(&statement) {
            for &stmt_id in operators {
                if !out.contains(&stmt_id) {
                    out.push(stmt_id);
                }
            }
        }
        if let Some(StmtLowering::PlusAssign(target)) = statements.get(&statement) {
            if let ResolvedCall::LocalFunction(call) = target.call.as_ref() {
                if !out.contains(&call.stmt_id) {
                    out.push(call.stmt_id);
                }
            }
        }
        out
    }
}

/// The constructor order and storage of each checked local class's captures, by local classifier.
#[derive(Default)]
pub struct LocalClassCaptureLayouts {
    /// The first-use order: `order[position]` is the capture field kotlinc puts at that position.
    pub orders: HashMap<DeclId, Box<[u32]>>,
    /// By capture field, whether code that runs after construction uses it, so it needs a field.
    pub stored: HashMap<DeclId, Box<[bool]>>,
    /// Reads that take a captured value from the constructor parameter, either directly or
    /// through a lambda or local callable invoked in the constructor.
    pub construction_reads: HashSet<ConstructionRead>,
    /// Each anonymous constructor header's receiver coordinates, against its construction site's.
    pub(super) constructor_frames:
        HashMap<DeclId, super::constructor_receiver_frames::ConstructorReceiverFrame>,
}

/// A local function's captured value that no recorded use places. Every capture is a read, write,
/// implicit context argument or included declaration the checker recorded, so this is an internal
/// error; only a class that includes the function needs the order, and it reports this rather than
/// placing the value by name.
#[derive(Clone, Debug, Eq, PartialEq)]
struct UnorderedCapture {
    function: String,
    /// `None` when the function's order was never recorded at all.
    capture: Option<String>,
}

impl std::fmt::Display for UnorderedCapture {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match &self.capture {
            Some(capture) => write!(
                f,
                "no recorded use orders captured value '{capture}' of local function '{}'",
                self.function
            ),
            None => write!(
                f,
                "local function '{}' has no recorded capture order",
                self.function
            ),
        }
    }
}

#[derive(Clone, Copy)]
enum StorageUse {
    /// Capture storage of the innermost classifier.
    Field(super::ClassStorageSource),
    EnumEntryField {
        owner: crate::types::TypeName,
        field: u32,
    },
    /// A local's lexical binding, by flow identity.
    Binding(u32),
}

fn first_use_order(captures: &[AnonymousObjectCapture], uses: &[u32]) -> Option<Box<[u32]>> {
    // Value captures and the receivers this walk actually met, an enclosing instance among them,
    // share one order. A receiver the walk did not meet stays in its field.
    let movable = captures
        .iter()
        .enumerate()
        .filter(|(field, capture)| {
            is_value_capture(capture)
                || (matches!(
                    capture.source,
                    AnonymousObjectCaptureSource::ImplicitReceiver { .. }
                        | AnonymousObjectCaptureSource::EnclosingInstance { .. }
                ) && uses.iter().any(|used| *used as usize == *field))
        })
        .map(|(field, _)| field)
        .collect::<Vec<_>>();
    let mut ranked = Vec::with_capacity(movable.len());
    for &field in &movable {
        let first_use = uses.iter().position(|used| *used as usize == field)?;
        ranked.push((first_use, field));
    }
    ranked.sort_unstable();
    let mut order = (0..captures.len())
        .map(|field| u32::try_from(field).expect("too many local-class captures"))
        .collect::<Box<[u32]>>();
    for (&position, (_, field)) in movable.iter().zip(ranked) {
        order[position] = u32::try_from(field).expect("too many local-class captures");
    }
    Some(order)
}

fn stored_captures(
    class: &ClassDecl,
    captures: &[AnonymousObjectCapture],
    used: &[u32],
    stored: &HashSet<u32>,
) -> Box<[bool]> {
    captures
        .iter()
        .enumerate()
        .map(|(field, capture)| {
            let field = u32::try_from(field).expect("too many class captures");
            let constructor_value = is_value_capture(capture)
                || (matches!(
                    capture.receiver,
                    Some(
                        crate::fir::FirCapturedReceiver::Context { .. }
                            | crate::fir::FirCapturedReceiver::Callable { .. }
                            | crate::fir::FirCapturedReceiver::Lambda(_)
                    )
                ) && used.contains(&field));
            class.is_data || !constructor_value || stored.contains(&field)
        })
        .collect()
}

fn is_value_capture(capture: &AnonymousObjectCapture) -> bool {
    // A receiver forwarded through another classifier's storage keeps its receiver role.
    capture.receiver.is_none()
        && matches!(
            capture.source,
            AnonymousObjectCaptureSource::LexicalValue
                | AnonymousObjectCaptureSource::ClassStorage(_)
                | AnonymousObjectCaptureSource::EnumEntryPropertyStorage { .. }
        )
}

#[derive(Clone, Copy, Eq, Hash, PartialEq)]
enum Inclusion {
    LocalFunction(StmtId),
    Classifier(DeclId),
}

enum Closure<'w> {
    /// A class whose own code is walked: the local class (with its declaration) or an inner class.
    Class(&'w ClassDecl, Option<DeclId>),
    /// A body: parameter defaults, then the body.
    Callable(Vec<ExprId>),
    /// Constructor code of the local class: its direct reads are construction reads.
    Construction(Vec<ExprId>, CaptureReadNamespace),
    /// A lambda whose lexical values come from the constructor that creates it.
    ConstructorLambda(ExprId, CaptureReadNamespace),
    /// A local function or classifier, included where it is used.
    Included(Inclusion),
    /// A local superclass whose constructor receives this class's constructor-prefix parameters
    /// directly, without reading backing fields of this class.
    Superclass(DeclId),
    /// Enclosing-instance receiver forwarded to an inner superclass constructor between default
    /// parameters and explicit super-constructor arguments.
    SuperOuter(u32, bool),
    /// A local function referenced or called in constructor code: its captures follow the
    /// enclosing closure's own reads, and unshared value captures come from the constructor
    /// parameters rather than storage fields.
    ConstructorLocalFunction(StmtId, CaptureReadSite),
    /// Dispatch receiver of a local delegated-property accessor. The accessor is a local
    /// function: its captures follow the enclosing closure's own reads, as kotlinc's do.
    DelegateDispatch(u32),
}

/// Whose captures a walk orders.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Owner {
    /// A local class: its captures are its storage fields.
    Class,
    /// A local function: its captures are lexical bindings. Class storage it reaches belongs to
    /// an enclosing class, not to the function.
    Function,
}

/// Anonymous superclass arguments are selected on the lexical construction rung. A storage
/// ordinal there belongs to the enclosing classifier, before the anonymous capture prefix exists.
#[derive(Clone, Copy, PartialEq, Eq)]
enum CaptureReadNamespace {
    OwnStorage,
    ConstructionStorage,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum CaptureUseSite {
    Body,
    Constructor,
    ConstructorLambda,
}

/// The captures (local class fields or local function captures) in the order kotlinc's closure
/// analysis first meets them.
struct FirstUses<'w, 'c> {
    checker: &'w super::Checker<'c>,
    /// The local class's or function's statement, which owns a class's inner classes.
    statement: Option<StmtId>,
    /// Named inner declarations whose code reaches this class through its enclosing instance.
    inner_classes: Vec<DeclId>,
    /// A scratch body selected these reads before its owner finalized the receiver prefix.
    /// Included classifiers already carry finalized coordinates and do not use this permutation.
    read_namespace: CaptureReadNamespace,
    owner: Owner,
    classifier: Option<crate::types::TypeName>,
    /// The declaration's source range: a declaration inside it reads the captures directly.
    span: Span,
    captures: &'w [AnonymousObjectCapture],
    /// The lexical binding identity of each capture, parallel to `captures`.
    bindings: &'w [Option<u32>],
    /// Semantic capture keys (lexical binding or outer receiver role) parallel to `captures`.
    capture_keys: Vec<Option<LocalFunctionCaptureKey>>,
    /// Selected lexical reads: binding flow identity and capture field. Constructor arguments
    /// and delegated locals keep this identity instead of becoming class-storage reads.
    lexical_reads: Vec<(u32, u32)>,
    fields: Vec<u32>,
    included: HashSet<Inclusion>,
    /// The captures each expression passes as an implicit context argument or receiver.
    context_uses: HashMap<ExprId, Vec<u32>>,
    /// Implicit-receiver captures read directly at an expression, by the receiver's declaration
    /// role. A local delegate's dispatch receiver is not here: that accessor is included at the
    /// property read.
    receiver_expression_uses: HashMap<ExprId, Vec<u32>>,
    /// Local delegated-property reads in this class, and the dispatch-receiver capture the
    /// accessor passes.
    delegate_reads: HashMap<ExprId, u32>,
    local_operator_callables: SelectedLocalOperatorCallables,
    /// An included local function whose captures have no complete first-use order.
    unordered: Option<UnorderedCapture>,
    use_site: CaptureUseSite,
    /// Fields some use other than a construction read names.
    stored: HashSet<u32>,
    construction_reads: Vec<ConstructionRead>,
}

/// One closure: what it reads itself, then what it includes, by source position, then the local
/// declarations it holds that nothing included.
struct ClosureUses<'w> {
    direct: Vec<u32>,
    /// The captures an object constructed in constructor code carries. kotlinc lays them out after
    /// every value the closure reads itself, in construction order.
    constructed: Vec<u32>,
    nested: Vec<(u32, Closure<'w>)>,
    declared: Vec<Inclusion>,
}

/// Constructor code of the walked local class (`declaration`), or of an inner class, which is not
/// the class under construction.
fn constructor_code<'w>(
    declaration: Option<DeclId>,
    roots: Vec<ExprId>,
    namespace: CaptureReadNamespace,
) -> Closure<'w> {
    if declaration.is_some() {
        Closure::Construction(roots, namespace)
    } else {
        Closure::Callable(roots)
    }
}

fn callable_roots(params: &[crate::ast::Param], body: &FunBody) -> Vec<ExprId> {
    params
        .iter()
        .filter_map(|parameter| parameter.default)
        .chain(body_expression(body))
        .collect()
}

fn body_expression(body: &FunBody) -> Option<ExprId> {
    match body {
        FunBody::Expr(body) | FunBody::Block(body) => Some(*body),
        FunBody::None => None,
    }
}

impl<'w, 'c> FirstUses<'w, 'c> {
    fn for_class(
        checker: &'w super::Checker<'c>,
        scope: &CheckerScope<'_>,
        statement: Option<StmtId>,
        class: (crate::types::TypeName, &ClassDecl),
        captures: &'w [AnonymousObjectCapture],
        bindings: &'w [Option<u32>],
    ) -> Self {
        let (classifier, class) = class;
        let lexical_reads = captures
            .iter()
            .zip(bindings)
            .enumerate()
            .filter_map(|(field, (capture, binding))| {
                let (local, _) =
                    checker.lexical_binding_by_identity(scope, &capture.name, (*binding)?)?;
                Some((local.flow_identity, u32::try_from(field).ok()?))
            })
            .collect();
        // An implicit context argument passes a captured value without spelling it; the checker
        // recorded the binding it selected, which identifies the capture.
        let mut captured_flows = captures
            .iter()
            .zip(bindings)
            .enumerate()
            .filter(|(_, (capture, _))| {
                capture.source == AnonymousObjectCaptureSource::LexicalValue
            })
            .filter_map(|(field, (capture, binding))| {
                let (local, _) =
                    checker.lexical_binding_by_identity(scope, &capture.name, (*binding)?)?;
                Some((
                    ContextUseIdentity::Binding(local.flow_identity),
                    u32::try_from(field).ok()?,
                ))
            })
            .collect::<Vec<_>>();
        // A context receiver has a declaration role even when no lexical alias was declared.
        // Named aliases can also be selected as values, using their binding's flow identity.
        for (field, capture) in captures.iter().enumerate() {
            if !matches!(
                capture.source,
                AnonymousObjectCaptureSource::ImplicitReceiver { .. }
            ) {
                continue;
            }
            let Some(role) = capture
                .receiver_role
                .filter(|role| role.is_context_parameter())
            else {
                continue;
            };
            let field = u32::try_from(field).expect("too many class captures");
            captured_flows.push((ContextUseIdentity::Receiver(role), field));
            if let super::ReceiverDeclarationRole::ContextParameter(declaration) = role {
                if let Some(identity) = checker.context_parameter_flow_identity(scope, declaration)
                {
                    captured_flows.push((ContextUseIdentity::Binding(identity), field));
                }
            }
        }
        let context_uses = checker
            .context_argument_captures(&local_class_capture_expressions(class), &captured_flows);
        let receiver_expression_uses = receiver_expression_uses(checker, scope, captures);
        let delegate_reads = delegated_dispatch_reads(checker.file, checker, class, captures);
        let local_operator_callables = SelectedLocalOperatorCallables::from_checker(checker);
        let capture_keys = captures
            .iter()
            .enumerate()
            .map(|(field, capture)| {
                if let Some(identity) = bindings.get(field).copied().flatten() {
                    Some(LocalFunctionCaptureKey::Lexical(identity))
                } else if matches!(
                    capture.source,
                    AnonymousObjectCaptureSource::ImplicitReceiver { .. }
                        | AnonymousObjectCaptureSource::EnclosingInstance { .. }
                ) {
                    capture.receiver_role.map(LocalFunctionCaptureKey::Receiver)
                } else {
                    None
                }
            })
            .collect();
        Self {
            checker,
            statement,
            inner_classes: Vec::new(),
            read_namespace: CaptureReadNamespace::OwnStorage,
            owner: Owner::Class,
            classifier: Some(classifier),
            span: class.span,
            captures,
            bindings,
            capture_keys,
            lexical_reads,
            fields: Vec::new(),
            included: HashSet::default(),
            context_uses,
            receiver_expression_uses,
            delegate_reads,
            local_operator_callables,
            unordered: None,
            use_site: CaptureUseSite::Body,
            stored: HashSet::default(),
            construction_reads: Vec::new(),
        }
    }

    fn collect(&mut self, closure: Closure<'w>) {
        let previous_namespace = self.read_namespace;
        let mut closure_uses = ClosureUses {
            direct: Vec::new(),
            constructed: Vec::new(),
            nested: Vec::new(),
            declared: Vec::new(),
        };
        match closure {
            Closure::Class(class, declaration) => self.class(class, declaration, &mut closure_uses),
            Closure::Callable(roots) => {
                for root in roots {
                    self.expression(root, &mut closure_uses);
                }
            }
            Closure::Construction(roots, namespace) => {
                self.read_namespace = namespace;
                self.use_site = CaptureUseSite::Constructor;
                for root in roots {
                    self.expression(root, &mut closure_uses);
                }
                self.use_site = CaptureUseSite::Body;
            }
            Closure::ConstructorLambda(body, namespace) => {
                self.read_namespace = namespace;
                self.use_site = CaptureUseSite::ConstructorLambda;
                self.expression(body, &mut closure_uses);
                self.use_site = CaptureUseSite::Body;
            }
            Closure::Included(inclusion) => {
                if !self.included.insert(inclusion) {
                    return;
                }
                match inclusion {
                    Inclusion::LocalFunction(statement) => {
                        self.local_function(statement, &mut closure_uses);
                    }
                    Inclusion::Classifier(declaration) => {
                        self.classifier(declaration, &mut closure_uses);
                    }
                }
            }
            Closure::ConstructorLocalFunction(statement, site) => {
                self.constructor_local_function(statement, site, &mut closure_uses);
            }
            Closure::Superclass(superclass) => {
                self.superclass_captures(superclass, &mut closure_uses);
            }
            Closure::SuperOuter(field, in_constructor) => {
                if in_constructor {
                    closure_uses.direct.push(field);
                } else {
                    self.stored_use(field, &mut closure_uses);
                }
            }
            Closure::DelegateDispatch(field) => self.stored_use(field, &mut closure_uses),
        }
        closure_uses.nested.sort_by_key(|(position, _)| *position);
        for field in closure_uses
            .direct
            .into_iter()
            .chain(closure_uses.constructed)
        {
            if !self.fields.contains(&field) {
                self.fields.push(field);
            }
        }
        for (_, nested) in closure_uses.nested {
            self.collect(nested);
        }
        for declared in closure_uses.declared {
            self.collect(Closure::Included(declared));
        }
        self.read_namespace = previous_namespace;
    }

    fn position(&self, expression: ExprId) -> u32 {
        self.checker
            .file
            .expr_span(expression)
            .map_or(0, |span| span.lo)
    }

    fn inside_class(&self, span: Span) -> bool {
        self.span.lo <= span.lo && span.hi <= self.span.hi
    }

    /// A use of `field` by code that is not a construction read.
    fn stored_use(&mut self, field: u32, uses: &mut ClosureUses<'w>) {
        self.stored.insert(field);
        uses.direct.push(field);
    }

    /// The field of the capture whose lexical binding is `identity`.
    fn captured_binding(&self, identity: u32) -> Option<u32> {
        let field = self
            .bindings
            .iter()
            .position(|binding| *binding == Some(identity))?;
        u32::try_from(field).ok()
    }

    fn captured_receiver_role(&self, role: super::ReceiverDeclarationRole) -> Option<u32> {
        let field = self
            .capture_keys
            .iter()
            .position(|key| *key == Some(LocalFunctionCaptureKey::Receiver(role)))?;
        u32::try_from(field).ok()
    }

    /// The field of the capture an outside declaration's capture `capture` (with lexical binding
    /// `binding`) is carried by.
    fn carried_capture(
        &self,
        capture: &AnonymousObjectCapture,
        binding: Option<u32>,
    ) -> Option<u32> {
        if let Some(identity) = binding {
            return self.captured_binding(identity);
        }
        if matches!(
            capture.source,
            AnonymousObjectCaptureSource::ImplicitReceiver { .. }
                | AnonymousObjectCaptureSource::EnclosingInstance { .. }
        ) {
            if let Some(field) = capture
                .receiver_role
                .and_then(|role| self.captured_receiver_role(role))
            {
                return Some(field);
            }
        }
        let field = self.captures.iter().position(|carried| {
            is_value_capture(carried)
                && carried.source != AnonymousObjectCaptureSource::LexicalValue
                && carried.source == capture.source
        })?;
        u32::try_from(field).ok()
    }

    fn class(
        &mut self,
        class: &'w ClassDecl,
        declaration: Option<DeclId>,
        uses: &mut ClosureUses<'w>,
    ) {
        // Only the local class itself is under construction: an inner class's code reads this
        // class's storage through its outer instance.
        self.use_site = if declaration.is_some() {
            CaptureUseSite::Constructor
        } else {
            CaptureUseSite::Body
        };
        if let Some(declaration) = declaration {
            self.inner_classes = self
                .statement
                .and_then(|statement| self.checker.file.local_class_nested.get(&statement))
                .cloned()
                .unwrap_or_default();
            // Anonymous classes have no local-class statement. Their hoisted inner declarations
            // belong to the same recorded owner graph as capture discovery. Follow only named
            // inner edges: crossing another anonymous construction changes the storage namespace.
            for &candidate in &self.checker.file.decls {
                let chain = self
                    .checker
                    .anonymous_lexical_scope
                    .declaration_chain(candidate);
                let Some(depth) = chain.iter().position(|owner| *owner == declaration) else {
                    continue;
                };
                if depth != 0
                    && chain[..depth].iter().all(|inner| {
                        matches!(self.checker.file.decl(*inner), Decl::Class(class) if class.inner_of.is_some())
                    })
                    && !self.inner_classes.contains(&candidate)
                {
                    self.inner_classes.push(candidate);
                }
            }
        }
        let anonymous = declaration.is_some_and(|declaration| {
            self.checker
                .anonymous_lexical_scope
                .declarations
                .contains(&declaration)
        });
        // The constructor evaluates the delegate expressions, ahead of its initializers.
        for delegation in &class.interface_delegations {
            self.expression(delegation.value, uses);
        }
        for step in &class.init_order {
            match step {
                ClassInit::PropInit(index) => {
                    let property = &class.body_props[*index];
                    if let Some(init) = property.init {
                        self.expression(init, uses);
                    }
                    if let Some(delegate) = property.delegate {
                        // Non-contextual property-reference delegates (`by x::p`) are lowered into
                        // member accessors, so captures they name must stay stored. Contextual
                        // property-reference delegates keep a `$delegate` field initialized in
                        // `<init>`, so their captures stay construction-only.
                        let callable_ref_delegate = is_property_reference_delegate(
                            self.checker.file,
                            &self.checker.context_args,
                            delegate,
                        );
                        let previous = self.use_site;
                        if callable_ref_delegate {
                            self.use_site = CaptureUseSite::Body;
                        }
                        self.expression(delegate, uses);
                        self.use_site = previous;
                    }
                }
                ClassInit::Block(body) => self.expression(*body, uses),
            }
        }
        self.use_site = CaptureUseSite::Body;
        // The primary constructor is the class's first declaration. Its superclass constructor
        // call includes a local superclass.
        let defaults = class
            .props
            .iter()
            .filter_map(|property| property.default)
            .collect::<Vec<_>>();
        let base_args = class
            .base_args
            .iter()
            .copied()
            .filter(|argument| {
                !declaration
                    .and_then(|declaration| {
                        self.checker
                            .discovered_anonymous_super_forwards
                            .get(&declaration)
                    })
                    .is_some_and(|forwarded| forwarded.contains(argument))
            })
            .collect::<Vec<_>>();
        let namespace = if anonymous {
            CaptureReadNamespace::ConstructionStorage
        } else {
            CaptureReadNamespace::OwnStorage
        };
        if !defaults.is_empty() {
            uses.nested
                .push((0, constructor_code(declaration, defaults, namespace)));
        }
        if let Some(field) = declaration
            .and_then(|declaration| {
                self.checker
                    .resolved_primary_ctor_delegations
                    .get(&declaration)
            })
            .and_then(|delegation| match delegation.target {
                super::ResolvedCtorDelegationTarget::Super {
                    implicit_outer: Some(super_outer),
                    ..
                } => enclosing_classifier_capture_field(self.captures, super_outer),
                _ => None,
            })
        {
            uses.nested
                .push((0, Closure::SuperOuter(field, declaration.is_some())));
        }
        if !base_args.is_empty() {
            uses.nested
                .push((0, constructor_code(declaration, base_args, namespace)));
        }
        if let Some(superclass) = declaration.and_then(|declaration| {
            self.checker
                .local_superclass_declaration(declaration, class)
        }) {
            uses.nested.push((0, Closure::Superclass(superclass)));
        }
        for method in &class.methods {
            let roots = callable_roots(&method.params, &method.body);
            uses.nested.push((method.span.lo, Closure::Callable(roots)));
        }
        for property in &class.body_props {
            if let Some(body) = property.getter.as_ref().and_then(body_expression) {
                let position = self.position(body);
                uses.nested.push((position, Closure::Callable(vec![body])));
            }
            if let Some(setter) = &property.setter {
                if let Some(body) = setter.body.as_ref().and_then(body_expression) {
                    uses.nested
                        .push((setter.span.lo, Closure::Callable(vec![body])));
                }
            }
        }
        for constructor in &class.secondary_ctors {
            let delegation = match &constructor.delegation {
                CtorDelegation::None => &[][..],
                CtorDelegation::This(call) | CtorDelegation::Super(call) => call.args.as_slice(),
            };
            let roots = constructor
                .params
                .iter()
                .filter_map(|parameter| parameter.default)
                .chain(delegation.iter().copied())
                .chain(constructor.body)
                .collect();
            uses.nested.push((
                constructor.span.lo,
                constructor_code(declaration, roots, CaptureReadNamespace::OwnStorage),
            ));
        }
        // An inner class is a local declaration of the class, included where it is constructed.
        let file = self.checker.file;
        for &declaration in &self.inner_classes {
            if matches!(file.decl(declaration), Decl::Class(inner) if inner.inner_of.is_some()) {
                uses.declared.push(Inclusion::Classifier(declaration));
            }
        }
    }

    /// An included local function. One declared inside the class reads its storage directly; one
    /// declared outside it uses the values the class captured for it.
    fn local_function(&mut self, statement: StmtId, uses: &mut ClosureUses<'w>) {
        let checker = self.checker;
        let Stmt::LocalFun(function) = checker.file.stmt(statement) else {
            return;
        };
        // A function nested in the walked function has its own recorded order, which includes
        // the values it passes implicitly; one inside a class reads the class's storage.
        if matches!(self.owner, Owner::Class)
            && self.inside_class(checker.file.stmt_spans[statement.0 as usize])
        {
            for root in callable_roots(&function.params, &function.body) {
                self.expression(root, uses);
            }
            return;
        }
        let fields = match self.external_local_function_order(statement, function) {
            Ok((fields, _)) => fields,
            Err(unordered) => {
                self.unordered.get_or_insert(unordered);
                return;
            }
        };
        for field in fields {
            self.stored_use(field, uses);
        }
    }

    /// A local function referenced or called in constructor code: each unshared value it carries
    /// from this class comes from the constructor parameter at `site`, so it is a
    /// construction read rather than a use of storage.
    fn constructor_local_function(
        &mut self,
        statement: StmtId,
        site: CaptureReadSite,
        uses: &mut ClosureUses<'w>,
    ) {
        let checker = self.checker;
        let Stmt::LocalFun(function) = checker.file.stmt(statement) else {
            return;
        };
        if matches!(self.owner, Owner::Class)
            && self.inside_class(checker.file.stmt_spans[statement.0 as usize])
        {
            if self.included.insert(Inclusion::LocalFunction(statement)) {
                self.local_function(statement, uses);
            }
            return;
        }
        let (fields, order_len) = match self.external_local_function_order(statement, function) {
            Ok(order) => order,
            Err(unordered) => {
                self.unordered.get_or_insert(unordered);
                return;
            }
        };
        let all_owned_and_unshared = fields.len() == order_len
            && fields.iter().all(|field| {
                self.captures
                    .get(*field as usize)
                    .is_some_and(|capture| !capture.shared_cell)
            });
        if all_owned_and_unshared {
            if !fields.is_empty() {
                self.construction_reads
                    .push(ConstructionRead::LocalCallable {
                        site,
                        callable: statement,
                    });
            }
            uses.direct.extend(fields);
        } else {
            for field in fields {
                self.stored_use(field, uses);
            }
        }
    }

    fn external_local_function_order(
        &self,
        statement: StmtId,
        function: &FunDecl,
    ) -> Result<(Vec<u32>, usize), UnorderedCapture> {
        external_local_function_order_for_keys(
            &self.checker.class_capture_uses.function_orders,
            &self.capture_keys,
            statement,
            function,
        )
    }

    /// An included classifier: every value it carries from this class is a use of storage.
    fn classifier(&mut self, declaration: DeclId, uses: &mut ClosureUses<'w>) {
        for field in self.carried_fields(declaration, uses) {
            self.stored_use(field, uses);
        }
    }

    /// Captures forwarded to a local superclass constructor. Both primary and secondary `super(...)`
    /// delegations forward this class's constructor-prefix parameters directly, without reading a
    /// backing field on this class. Leave `self.included` untouched so a separate construction of
    /// `superclass` inside a member body still marks its captures as stored.
    fn superclass_captures(&mut self, declaration: DeclId, uses: &mut ClosureUses<'w>) {
        let carried = self.carried_fields(declaration, uses);
        uses.direct.extend(carried);
    }

    /// An anonymous object constructed in this class's constructor code. Each value it carries
    /// from this class is passed from the constructor parameter at `construction`, so it is a
    /// construction read rather than a use of storage.
    fn constructed_classifier(
        &mut self,
        declaration: DeclId,
        construction: ExprId,
        uses: &mut ClosureUses<'w>,
    ) {
        if !self.included.insert(Inclusion::Classifier(declaration)) {
            return;
        }
        let carried = self.carried_fields(declaration, uses);
        if !carried.is_empty() {
            self.construction_reads
                .push(ConstructionRead::Expr(construction));
        }
        uses.constructed.extend(carried);
    }

    /// The fields of this class that an included classifier carries: an inner class's code reads
    /// this class's storage directly; any other classifier contributes its captures, in its
    /// first-use order.
    fn carried_fields(&mut self, declaration: DeclId, uses: &mut ClosureUses<'w>) -> Vec<u32> {
        let checker = self.checker;
        let file = checker.file;
        let Decl::Class(class) = file.decl(declaration) else {
            return Vec::new();
        };
        let (captures, bindings) = match (
            checker.discovered_local_class_captures.get(&declaration),
            checker.discovered_anonymous_captures.get(&declaration),
        ) {
            (Some(captures), _) => (
                captures,
                checker
                    .discovered_local_class_capture_bindings
                    .get(&declaration)
                    .cloned()
                    .unwrap_or_default(),
            ),
            (None, Some(captures)) => (
                captures,
                captures
                    .iter()
                    .map(|capture| capture.lexical_binding)
                    .collect(),
            ),
            (None, None) => {
                let inner = self.inner_classes.contains(&declaration);
                if inner {
                    self.class(class, None, uses);
                    if let Some(superclass) = self
                        .checker
                        .local_superclass_declaration(declaration, class)
                    {
                        uses.nested
                            .push((0, Closure::Included(Inclusion::Classifier(superclass))));
                    }
                }
                return Vec::new();
            }
        };
        let mut physical = captures.iter().enumerate().collect::<Vec<_>>();
        if let Some(order) = checker.class_capture_uses.layouts.orders.get(&declaration) {
            physical.sort_by_key(|(field, _)| {
                order.iter().position(|ordered| *ordered as usize == *field)
            });
        }
        let inside = file
            .anonymous_object_classes
            .values()
            .any(|object| *object == declaration)
            || self.inside_class(class.span);
        let mut fields = Vec::new();
        for (field, capture) in physical {
            let carried = if inside {
                match capture.source {
                    AnonymousObjectCaptureSource::ClassStorage(storage) => (self.classifier
                        == Some(storage.owner))
                    .then(|| self.logical_capture_field(storage.identity))
                    .flatten(),
                    AnonymousObjectCaptureSource::ImplicitReceiver { .. }
                    | AnonymousObjectCaptureSource::EnclosingInstance { .. } => capture
                        .receiver_role
                        .and_then(|role| self.captured_receiver_role(role)),
                    // A value the class captured, which the nested classifier captures again.
                    _ => bindings
                        .get(field)
                        .copied()
                        .flatten()
                        .and_then(|identity| self.captured_binding(identity)),
                }
            } else {
                self.carried_capture(capture, bindings.get(field).copied().flatten())
            };
            fields.extend(carried);
        }
        fields
    }

    fn logical_capture_field(&self, identity: crate::fir::ClassCaptureIdentity) -> Option<u32> {
        let owner = self.classifier?;
        let mut selected = self
            .captures
            .iter()
            .enumerate()
            .filter(|(_, capture)| capture.represents_identity(owner, identity));
        let (field, _) = selected.next()?;
        selected
            .next()
            .is_none()
            .then(|| u32::try_from(field).ok())
            .flatten()
    }

    /// The capture field a recorded use names, if it is one of this class's captures.
    fn storage_use(&self, used: StorageUse) -> Option<u32> {
        match used {
            StorageUse::Field(source)
                if self.owner == Owner::Class
                    && self.read_namespace == CaptureReadNamespace::ConstructionStorage =>
            {
                let owner = self.classifier?;
                let mut selected = self.captures.iter().enumerate().filter(|(_, capture)| {
                    capture.receiver.is_none()
                        && capture.represents_identity(owner, source.identity)
                });
                let (field, _) = selected.next()?;
                if selected.next().is_some() {
                    return None;
                }
                u32::try_from(field).ok()
            }
            StorageUse::Field(storage)
                if self.owner == Owner::Class && self.classifier == Some(storage.owner) =>
            {
                self.logical_capture_field(storage.identity)
            }
            StorageUse::Field(_) => None,
            StorageUse::EnumEntryField { owner, field }
                if self.owner == Owner::Class
                    && self.read_namespace == CaptureReadNamespace::ConstructionStorage =>
            {
                let mut selected = self.captures.iter().enumerate().filter(|(_, capture)| {
                    capture.receiver.is_none()
                        && capture.source
                            == AnonymousObjectCaptureSource::EnumEntryPropertyStorage {
                                owner,
                                field,
                            }
                });
                let (field, _) = selected.next()?;
                selected
                    .next()
                    .is_none()
                    .then(|| u32::try_from(field).ok())
                    .flatten()
            }
            StorageUse::EnumEntryField { .. } => None,
            StorageUse::Binding(identity) => self
                .lexical_reads
                .iter()
                .find(|(binding, _)| *binding == identity)
                .map(|(_, field)| *field),
        }
    }

    fn expression(&mut self, expression: ExprId, uses: &mut ClosureUses<'w>) {
        let checker = self.checker;
        let file = checker.file;
        let position = self.position(expression);
        if let Some(&object) = file.anonymous_object_classes.get(&expression) {
            // A forwarded super-constructor argument runs at the construction site, which binds it
            // as the object's argument, not as a read of this class's constructor parameter.
            let use_site = std::mem::replace(&mut self.use_site, CaptureUseSite::Body);
            for &argument in checker
                .discovered_anonymous_super_forwards
                .get(&object)
                .into_iter()
                .flatten()
            {
                self.expression(argument, uses);
            }
            self.use_site = use_site;
            // Interface delegates execute at this enclosing site too. Preserve its construction
            // lifetime: an initializer can use its parameter, while a later method needs storage.
            if let Decl::Class(class) = file.decl(object) {
                for delegation in &class.interface_delegations {
                    self.expression(delegation.value, uses);
                }
            }
            // An object constructed in constructor code takes the values it captures from this
            // class's constructor parameters, as kotlinc's constructor code does.
            if self.use_site == CaptureUseSite::Constructor {
                self.constructed_classifier(object, expression, uses);
                return;
            }
            let object = Closure::Included(Inclusion::Classifier(object));
            uses.nested.push((position, object));
            return;
        }
        let read = match checker.expr_lowers.get(&expression) {
            Some(
                ExprLowering::ClassStorageRead(storage)
                | ExprLowering::ReceiverFnInvoke {
                    origin: ReceiverFnValueOrigin::ClassStorage(storage),
                    ..
                },
            ) => Some(StorageUse::Field(*storage)),
            Some(
                ExprLowering::EnumEntryStorageRead { owner, field }
                | ExprLowering::ReceiverFnInvoke {
                    origin: ReceiverFnValueOrigin::EnumEntryPropertyStorage { owner, field, .. },
                    ..
                },
            ) => Some(StorageUse::EnumEntryField {
                owner: *owner,
                field: *field,
            }),
            _ => match checker.read_flow_roots.get(&expression) {
                Some(PathRoot::Value(identity)) => Some(StorageUse::Binding(*identity)),
                _ => None,
            },
        };
        if let Some(read) = read {
            match (self.storage_use(read), read) {
                (Some(field), _) if self.use_site != CaptureUseSite::Body => {
                    self.construction_reads
                        .push(ConstructionRead::Expr(expression));
                    uses.direct.push(field);
                }
                (Some(field), _) => self.stored_use(field, uses),
                (None, _) => {}
            }
        }
        // An implicit context argument is a use of the value it passes, where the call is. In
        // constructor code it reads the constructor parameter, like a direct read of the name.
        let context = self.context_uses.get(&expression).cloned();
        for capture in context.into_iter().flatten() {
            if self.use_site == CaptureUseSite::Constructor {
                uses.direct.push(capture);
            } else {
                self.stored_use(capture, uses);
            }
        }
        let receivers = self.receiver_expression_uses.get(&expression).cloned();
        for capture in receivers.into_iter().flatten() {
            if self.use_site == CaptureUseSite::Constructor {
                uses.direct.push(capture);
            } else {
                self.stored_use(capture, uses);
            }
        }
        if let Some(&field) = self.delegate_reads.get(&expression) {
            uses.nested
                .push((position, Closure::DelegateDispatch(field)));
        }
        for function in self.local_operator_callables.expr_local_callables(
            &checker.resolved_calls,
            &checker.expr_lowers,
            expression,
        ) {
            let nested = if self.use_site != CaptureUseSite::Body {
                Closure::ConstructorLocalFunction(function, CaptureReadSite::Expr(expression))
            } else {
                Closure::Included(Inclusion::LocalFunction(function))
            };
            uses.nested.push((position, nested));
        }
        if let Some(classifier) = checker
            .resolved_constructors
            .get(&expression)
            .and_then(|constructor| checker.constructed_local_classifier(constructor))
        {
            let classifier = Closure::Included(Inclusion::Classifier(classifier));
            uses.nested.push((position, classifier));
        }
        if let Expr::Lambda { body, .. } = file.expr(expression) {
            let lambda = match self.use_site {
                CaptureUseSite::Body => Closure::Callable(vec![*body]),
                CaptureUseSite::Constructor | CaptureUseSite::ConstructorLambda => {
                    Closure::ConstructorLambda(*body, self.read_namespace)
                }
            };
            uses.nested.push((position, lambda));
            return;
        }
        // The child walk takes two closures at once, so they share the list through a `RefCell`.
        let children = std::cell::RefCell::new(Vec::new());
        file.any_child_expr(
            expression,
            &mut |child| {
                children.borrow_mut().push(Ok(child));
                false
            },
            &mut |statement| {
                children.borrow_mut().push(Err(statement));
                false
            },
        );
        for child in children.into_inner() {
            match child {
                Ok(child) => self.expression(child, uses),
                Err(statement) => self.statement(statement, uses),
            }
        }
    }

    fn statement(&mut self, statement: StmtId, uses: &mut ClosureUses<'w>) {
        let checker = self.checker;
        // A local function or class is included where it is used, not where it is declared.
        match checker.file.stmt(statement) {
            Stmt::LocalFun(_) => {
                uses.declared.push(Inclusion::LocalFunction(statement));
                return;
            }
            Stmt::LocalClass(_) => {
                if let Some(&declaration) = checker.file.local_class_decls.get(&statement) {
                    uses.declared.push(Inclusion::Classifier(declaration));
                }
                return;
            }
            _ => {}
        }
        // A write to `super.x` or to `field` reads the enclosing instance ahead of its value.
        let written_on = match checker.stmt_lowers.get(&statement) {
            Some(super::StmtLowering::SuperPropertyWrite { target }) => target.receiver.classifier,
            Some(super::StmtLowering::BackingFieldWrite {
                dispatch_receiver: Some(receiver),
            }) => receiver.classifier,
            _ => None,
        };
        if let Some(declaration) = written_on {
            if let Some(field) = enclosing_class_capture_field(checker, self.captures, declaration)
            {
                if self.use_site == CaptureUseSite::Constructor {
                    uses.direct.push(field);
                } else {
                    self.stored_use(field, uses);
                }
            }
        }
        if let Some(field) = checker
            .class_capture_uses
            .writes
            .get(&statement)
            .and_then(|written| self.storage_use(*written))
        {
            if self.use_site != CaptureUseSite::Body
                && self
                    .captures
                    .get(field as usize)
                    .is_some_and(|capture| capture.shared_cell || capture.storage_ty.is_some())
            {
                uses.direct.push(field);
            } else {
                self.stored_use(field, uses);
            }
        }
        let position = checker.file.stmt_spans[statement.0 as usize].lo;
        for function in self
            .local_operator_callables
            .stmt_local_callables(&checker.stmt_lowers, statement)
        {
            let nested = if self.use_site != CaptureUseSite::Body {
                Closure::ConstructorLocalFunction(function, CaptureReadSite::Stmt(statement))
            } else {
                Closure::Included(Inclusion::LocalFunction(function))
            };
            uses.nested.push((position, nested));
        }
        let mut children = Vec::new();
        checker.file.any_child_stmt(statement, &mut |child| {
            children.push(child);
            false
        });
        for child in children {
            self.expression(child, uses);
        }
    }
}

fn enclosing_class_capture_field(
    checker: &super::Checker<'_>,
    captures: &[AnonymousObjectCapture],
    declaration: crate::fir::DeclarationId,
) -> Option<u32> {
    let classifier = checker
        .resolved_index?
        .classifier_header(declaration)?
        .classifier;
    enclosing_classifier_capture_field(captures, classifier)
}

fn enclosing_classifier_capture_field(
    captures: &[AnonymousObjectCapture],
    classifier: crate::types::TypeName,
) -> Option<u32> {
    let role = super::ReceiverDeclarationRole::EnclosingClass(classifier);
    let field = captures.iter().position(|capture| {
        matches!(
            capture.source,
            AnonymousObjectCaptureSource::EnclosingInstance { .. }
        ) && capture.receiver_role == Some(role)
    })?;
    u32::try_from(field).ok()
}

fn push_unique_capture_field(uses: &mut HashMap<ExprId, Vec<u32>>, expression: ExprId, field: u32) {
    let fields = uses.entry(expression).or_default();
    if !fields.contains(&field) {
        fields.push(field);
    }
}

/// Implicit-receiver reads whose declaration role is one of `captures`, at the expression that
/// reads the receiver. A local delegate's `by` expression is the accessor's body, not a direct
/// read of the enclosing closure, so its dispatch receiver is left out.
fn receiver_expression_uses(
    checker: &super::Checker<'_>,
    scope: &CheckerScope<'_>,
    captures: &[AnonymousObjectCapture],
) -> HashMap<ExprId, Vec<u32>> {
    let mut uses: HashMap<ExprId, Vec<u32>> = HashMap::default();
    // A class receiver has no scope-level declaration role: the enclosing instance a body reads is
    // the capture whose role names the classifier the checker selected for that read.
    for (&expression, selection) in &checker.implicit_receiver_selections {
        let Some(classifier) = selection.classifier else {
            continue;
        };
        let Some(field) = captures.iter().position(|capture| {
            matches!(
                capture.source,
                AnonymousObjectCaptureSource::EnclosingInstance { .. }
            ) && matches!(
                capture.receiver_role,
                Some(super::ReceiverDeclarationRole::EnclosingClass(owner))
                    if checker.resolved_index.and_then(|index| index.classifier_declaration(owner))
                        == Some(classifier)
            )
        }) else {
            continue;
        };
        let Ok(field) = u32::try_from(field) else {
            continue;
        };
        uses.entry(expression).or_default().push(field);
    }
    for (&expression, &identity) in &checker.implicit_receiver_identities {
        let Some(role) = scope.implicit_receiver_role(identity).or_else(|| {
            let declaration = checker
                .implicit_receiver_selections
                .get(&expression)?
                .classifier?;
            let classifier = checker
                .resolved_index?
                .classifier_header(declaration)?
                .classifier;
            Some(super::ReceiverDeclarationRole::EnclosingClass(classifier))
        }) else {
            continue;
        };
        if delegate_dispatch_matches(checker, expression, captures, Some(role)) {
            continue;
        }
        let Some(field) = captures.iter().position(|capture| {
            matches!(
                capture.source,
                AnonymousObjectCaptureSource::ImplicitReceiver { .. }
                    | AnonymousObjectCaptureSource::EnclosingInstance { .. }
            ) && capture.receiver_role == Some(role)
        }) else {
            continue;
        };
        let Some(field) = u32::try_from(field).ok() else {
            continue;
        };
        push_unique_capture_field(&mut uses, expression, field);
    }
    for (&expression, target) in checker.resolved_super_calls.iter() {
        let Some(declaration) = target.receiver.classifier else {
            continue;
        };
        let Some(field) = enclosing_class_capture_field(checker, captures, declaration) else {
            continue;
        };
        push_unique_capture_field(&mut uses, expression, field);
    }
    uses
}

/// Property reads of a local delegated property whose accessor's dispatch receiver is a capture
/// of `captures`. The read is where the accessor is included.
fn delegated_dispatch_reads(
    file: &crate::ast::File,
    checker: &super::Checker<'_>,
    class: &ClassDecl,
    captures: &[AnonymousObjectCapture],
) -> HashMap<ExprId, u32> {
    let mut delegates = Vec::new();
    let mut names = Vec::new();
    for root in local_class_capture_expressions(class) {
        scan_delegate_sites(file, root, &mut delegates, &mut names);
    }
    let mut reads: HashMap<ExprId, u32> = HashMap::default();
    for (expression, name, span) in names {
        let Some((_, delegate, _)) = delegates
            .iter()
            .filter(|(property, _, declaration)| *property == name && declaration.hi <= span.lo)
            .max_by_key(|(_, _, declaration)| declaration.lo)
        else {
            continue;
        };
        let Some(field) = delegate_dispatch_field(checker, *delegate, captures) else {
            continue;
        };
        reads.insert(expression, field);
    }
    reads
}

fn scan_delegate_sites(
    file: &crate::ast::File,
    expression: ExprId,
    delegates: &mut Vec<(String, ExprId, Span)>,
    names: &mut Vec<(ExprId, String, Span)>,
) {
    if let (Expr::Name(name), Some(span)) = (file.expr(expression), file.expr_span(expression)) {
        names.push((expression, name.clone(), span));
    }
    let mut children = Vec::new();
    let mut statements = Vec::new();
    file.any_child_expr(
        expression,
        &mut |child| {
            children.push(child);
            false
        },
        &mut |statement| {
            statements.push(statement);
            false
        },
    );
    for statement in statements {
        if let Stmt::LocalDelegate { name, delegate, .. } = file.stmt(statement) {
            delegates.push((
                name.clone(),
                *delegate,
                file.stmt_spans[statement.0 as usize],
            ));
        }
        let mut nested = Vec::new();
        file.any_child_stmt(statement, &mut |child| {
            nested.push(child);
            false
        });
        for child in nested {
            scan_delegate_sites(file, child, delegates, names);
        }
    }
    for child in children {
        scan_delegate_sites(file, child, delegates, names);
    }
}

fn delegate_dispatch_matches(
    checker: &super::Checker<'_>,
    expression: ExprId,
    captures: &[AnonymousObjectCapture],
    role: Option<super::ReceiverDeclarationRole>,
) -> bool {
    let Some(target) = checker.delegate_getvalue_targets.get(&expression) else {
        return false;
    };
    let super::delegated_properties::DelegateGetValueTarget::MemberExtension {
        dispatch_receiver_role,
        dispatch_declaration,
        ..
    } = target
    else {
        return false;
    };
    captures.iter().any(|capture| {
        delegate_dispatch_capture(capture, dispatch_declaration, dispatch_receiver_role)
            && role.is_none_or(|role| capture.receiver_role == Some(role))
    })
}

fn delegate_dispatch_field(
    checker: &super::Checker<'_>,
    delegate: ExprId,
    captures: &[AnonymousObjectCapture],
) -> Option<u32> {
    let target = checker.delegate_getvalue_targets.get(&delegate)?;
    let super::delegated_properties::DelegateGetValueTarget::MemberExtension {
        dispatch_receiver_role,
        dispatch_declaration,
        ..
    } = target
    else {
        return None;
    };
    let field = captures.iter().position(|capture| {
        delegate_dispatch_capture(capture, dispatch_declaration, dispatch_receiver_role)
    })?;
    u32::try_from(field).ok()
}

fn delegate_dispatch_capture(
    capture: &AnonymousObjectCapture,
    declaration: &Option<super::ReceiverDeclarationRole>,
    role: &crate::fir::FirCapturedReceiver,
) -> bool {
    declaration.is_some_and(|declaration| capture.receiver_role == Some(declaration))
        || capture.receiver.as_ref() == Some(role)
}

fn external_local_function_order_for_keys(
    function_orders: &HashMap<StmtId, Result<Box<[LocalFunctionCaptureKey]>, UnorderedCapture>>,
    capture_keys: &[Option<LocalFunctionCaptureKey>],
    statement: StmtId,
    function: &FunDecl,
) -> Result<(Vec<u32>, usize), UnorderedCapture> {
    match function_orders.get(&statement) {
        Some(Ok(order)) => {
            let fields = order
                .iter()
                .filter_map(|key| {
                    let field = capture_keys
                        .iter()
                        .position(|capture_key| *capture_key == Some(*key))?;
                    u32::try_from(field).ok()
                })
                .collect();
            Ok((fields, order.len()))
        }
        Some(Err(unordered)) => Err(unordered.clone()),
        // Not yet checked: nothing records its order, so it is reported like a missing use.
        None => Err(UnorderedCapture {
            function: function.name.clone(),
            capture: None,
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::LangFeatures;
    use crate::frontend::parse_source;

    #[test]
    fn external_local_function_order_propagates_unordered_and_missing_orders() {
        let mut diags = crate::diag::DiagSink::new();
        let file = parse_source(
            "fun f() { fun helper() {} }",
            &LangFeatures::new(),
            &mut diags,
        );
        assert!(!diags.has_errors(), "{:#?}", diags.diags);
        let (statement, function) = (0..file.stmt_arena.len())
            .map(|raw| StmtId(raw as u32))
            .find_map(|id| match file.stmt(id) {
                Stmt::LocalFun(function) => Some((id, function)),
                _ => None,
            })
            .expect("source has local function");

        let mut orders = HashMap::default();
        let keys = [
            Some(LocalFunctionCaptureKey::Lexical(7)),
            Some(LocalFunctionCaptureKey::Receiver(
                crate::resolve::ReceiverDeclarationRole::Extension(Span { lo: 1, hi: 2 }),
            )),
        ];
        assert_eq!(
            external_local_function_order_for_keys(&orders, &keys, statement, function),
            Err(UnorderedCapture {
                function: "helper".to_string(),
                capture: None,
            })
        );

        let recorded_error = UnorderedCapture {
            function: "helper".to_string(),
            capture: Some("x".to_string()),
        };
        orders.insert(statement, Err(recorded_error.clone()));
        assert_eq!(
            external_local_function_order_for_keys(&orders, &keys, statement, function),
            Err(recorded_error)
        );

        orders.insert(
            statement,
            Ok(vec![
                LocalFunctionCaptureKey::Lexical(9),
                LocalFunctionCaptureKey::Receiver(
                    crate::resolve::ReceiverDeclarationRole::Extension(Span { lo: 1, hi: 2 }),
                ),
                LocalFunctionCaptureKey::Lexical(7),
            ]
            .into_boxed_slice()),
        );
        assert_eq!(
            external_local_function_order_for_keys(&orders, &keys, statement, function),
            Ok((vec![1, 0], 3))
        );
    }
}
