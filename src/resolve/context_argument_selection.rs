//! Selection of the scope value that fills each implicit context parameter of a call.
//!
//! The implicit-receiver tower is searched nearest-first, then the lexical bindings. A selected
//! binding is recorded with its flow identity, so a later phase maps the value by identity and
//! never resolves its spelling or shadow depth again.
//!
//! A lifted local function captures the bindings its body passes this way. Each is retrieved by
//! the identity its selection recorded, so a nearer same-named value never stands in for it.

use super::scope::{ContextValue, Ns};
use super::{
    selected_context_values, CheckerScope, ImplicitReceiverSelection, Local,
    MissingContextParameter, MissingContextParameters, ReceiverDeclarationRole,
    ReceiverFnValueOrigin, SelectedContextSources,
};
use crate::ast::ExprId;
use crate::fx_hash::HashSet;
use crate::types::{Ty, TyKind};

use crate::context_parameters::ContextBindingSource;

/// The lexical binding a named context receiver is also visible as.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ContextBinding {
    pub name: String,
    pub source: ContextBindingSource,
    /// Flow identity recorded at selection; synthetic checked-FIR reads carry none.
    pub flow_identity: Option<u32>,
}

/// Runtime identity of a value selected for an implicit context parameter.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ResolvedContextArgument {
    Binding {
        name: String,
        source: ContextBindingSource,
        flow_identity: Option<u32>,
    },
    ImplicitReceiver(ImplicitReceiverSelection),
}

/// Whether a scope value of type `have` may fill a context parameter whose type is a type variable
/// bounded by `bound`. Context selection and signature evaluation share this one rule.
///
/// A bound that mentions one of the call's own type variables (`C : Slot<T>`, `C : () -> T`) is
/// open: the value is checked against the bound's classifier (or, for a function type, its shape)
/// and the call's inference then relates the arguments. An enclosing declaration's type parameter
/// is rigid, so its bound goes through the ordinary assignability relation.
pub(super) fn value_within_bound(
    have: Ty,
    bound: Ty,
    oracle: &dyn crate::assignable::TypeOracle,
) -> bool {
    if !bound.mentions_type_variable() {
        return bound.is_erased_top()
            || crate::assignable::is_assignable(
                &crate::assignable::TyCtx::new(),
                oracle,
                have,
                bound,
            );
    }
    match (have.kind(), bound.kind()) {
        (TyKind::Fun(have), TyKind::Fun(bound)) => {
            have.params.len() == bound.params.len()
                && have.has_receiver == bound.has_receiver
                && have.suspend == bound.suspend
        }
        _ => match (have.obj_internal(), bound.obj_internal()) {
            (Some(h), Some(b)) => crate::assignable::is_subtype(
                &crate::assignable::TyCtx::new(),
                oracle,
                Ty::obj_name(h),
                Ty::obj_name(b),
            ),
            _ => false,
        },
    }
}

impl super::Checker<'_> {
    /// Resolve each context-parameter type to one semantic scope value. The implicit-receiver tower is
    /// searched nearest-first, followed by lexical bindings. The returned identities are the complete
    /// checker/lowerer handoff; lowering does not repeat resolution.
    pub(super) fn select_context_arguments(
        &self,
        scope: &CheckerScope<'_>,
        ctx_types: &[Ty],
    ) -> Option<Vec<ResolvedContextArgument>> {
        self.select_context_arguments_with_types(scope, ctx_types)
            .ok()
            .map(|arguments| {
                arguments
                    .into_iter()
                    .map(|(argument, _)| argument)
                    .collect()
            })
    }

    /// `signature`'s parameters with each leading context parameter specialized by what the
    /// explicit type arguments and the value arguments already say, so that a context value is
    /// chosen for `Slot<T>` knowing `T` (`context(s: Slot<T>) fun <T> f(x: T)` called as `f(2)`
    /// takes the `Slot<Int>`, not a nearer `Slot<String>`).
    pub(super) fn context_parameters_under_arguments(
        &self,
        signature: &crate::libraries::GenericSig,
        type_args: &[Ty],
        (call_sig, context_count): (&super::CallSig, usize),
        partial: &[Option<Ty>],
        (argument_names, trailing_lambda): (Option<&[Option<String>]>, bool),
    ) -> Vec<Ty> {
        let mut params = signature.params.clone();
        if context_count == 0 || context_count > params.len() {
            return params;
        }
        let value_parameters = (context_count..params.len()).collect::<Vec<_>>();
        let value_call_sig = call_sig.select_parameters(&value_parameters);
        let Some(mapping) = super::call_argument_parameter_indices(
            partial.len(),
            value_parameters.len(),
            argument_names,
            trailing_lambda,
            &value_call_sig,
        ) else {
            return params;
        };
        let mut bindings = crate::symbol_resolver::seeded_gsig_binds(signature, type_args);
        let inferred = crate::symbol_resolver::infer_generic_call_bindings_from_symbols(
            &self.fed_source(),
            signature,
            mapping.iter().zip(partial).filter_map(|(&value, actual)| {
                let parameter = value_parameters[value];
                let actual = (*actual).filter(|actual| {
                    *actual != Ty::Error && self.postponed_type_variables_in(*actual).is_empty()
                })?;
                call_sig
                    .parameter_contributes_to_inference(parameter)
                    .then_some((parameter, actual, false))
            }),
            call_sig.vararg_index,
        );
        for (formal, actual) in inferred {
            bindings.entry(formal).or_insert(actual);
        }
        for parameter in &mut params[..context_count] {
            *parameter = crate::symbol_resolver::ty_subst_keep_unbound(*parameter, &bindings);
        }
        params
    }

    /// The number of leading context parameters of a local function declaration.
    pub(super) fn local_function_context_count(&self, declaration: crate::ast::StmtId) -> usize {
        match self.file.stmt(declaration) {
            crate::ast::Stmt::LocalFun(function) => function.context_count,
            _ => 0,
        }
    }

    /// The number of leading context parameters a lexical callable declares.
    pub(super) fn lexical_context_count(&self, origin: super::LexicalCallableOrigin) -> usize {
        match origin {
            super::LexicalCallableOrigin::Local(declaration) => {
                self.local_function_context_count(declaration)
            }
            super::LexicalCallableOrigin::Member { .. } => 0,
        }
    }

    /// Pick the scope values that fill a lexical callable's leading context parameters, whose
    /// declared types (as far as the value arguments fixed them) are `wanted`. For a generic
    /// callable the selected values' types are further inputs of the call's one inference
    /// (`context(c: C) fun <C : Slot<X>> read(): X`): they bind into `inference`'s bindings, the
    /// same map the value arguments filled, so a formal the value arguments left open is fixed by
    /// the caller's single substitution rather than a later pass.
    pub(super) fn context_arguments_for_lexical_call(
        &self,
        scope: &CheckerScope<'_>,
        wanted: &[Ty],
        mut inference: Option<(
            &crate::libraries::GenericSig,
            &mut crate::symbol_resolver::GSigBinds,
        )>,
        sig: &super::Signature,
    ) -> Option<Vec<ResolvedContextArgument>> {
        if wanted.is_empty() || wanted.len() > sig.params.len() {
            return None;
        }
        let matched = self
            .select_context_arguments_with_types(scope, wanted)
            .ok()?;
        if let Some((generic, bindings)) = inference.as_mut() {
            if generic
                .formals
                .iter()
                .any(|formal| !bindings.contains_key(formal.as_str()))
            {
                let call_sig = sig.call_sig();
                super::callable_candidate_selection::bind_context_argument_types(
                    bindings,
                    &generic.params,
                    matched.iter().map(|(_, actual)| *actual).enumerate(),
                    |parameter| call_sig.parameter_contributes_to_inference(parameter),
                );
            }
        }
        Some(matched.into_iter().map(|(source, _)| source).collect())
    }

    pub(super) fn select_context_arguments_with_types(
        &self,
        scope: &CheckerScope<'_>,
        ctx_types: &[Ty],
    ) -> Result<Vec<(ResolvedContextArgument, Ty)>, MissingContextParameters> {
        let matches = |have: Ty, want: Ty| -> bool {
            if have == want {
                return true;
            }
            // A context parameter whose type is a type variable admits a value within the
            // variable's bound, not merely any reference.
            if let Some(bound) = want.ty_param_bound() {
                return value_within_bound(have, bound, self);
            }
            // Between two proper types this is the ordinary assignability relation, type
            // arguments included: `Slot<Int>` does not fill `Slot<String>`. A type naming a
            // variable is related by the call's inference instead.
            let proper = |ty: Ty| !ty.mentions_ty_param() && !ty.mentions_type_variable();
            if proper(want) && proper(have) {
                return value_within_bound(have, want, self);
            }
            match (have.obj_internal(), want.obj_internal()) {
                (Some(h), Some(w)) => self.obj_name_is_subtype(h, w),
                _ => want.mentions_ty_param() && have.erased_recv() == want.erased_recv(),
            }
        };
        let mut out = Vec::with_capacity(ctx_types.len());
        let mut missing = Vec::new();
        for (index, &want) in ctx_types.iter().enumerate() {
            match self.fill_context_parameter(scope, index, want, &matches) {
                Ok(selected) => out.push(selected),
                Err(parameter) => missing.push(parameter),
            }
        }
        if missing.is_empty() {
            Ok(out)
        } else {
            Err(MissingContextParameters(missing))
        }
    }

    /// The value that fills one context parameter, or the parameter that nothing fills.
    fn fill_context_parameter(
        &self,
        scope: &CheckerScope<'_>,
        index: usize,
        want: Ty,
        matches: &dyn Fn(Ty, Ty) -> bool,
    ) -> Result<(ResolvedContextArgument, Ty), MissingContextParameter> {
        // A narrowed receiver keeps its actual receiver-path identity. A lexical context
        // parameter with an escaped `this` name must not become that receiver's flow proof.
        let narrowed_receiver = self
            .current_receiver_narrowing(scope)
            .or_else(|| self.lookup_path_narrowing(scope, &self.current_receiver_path(scope)?));
        if let Some(actual) = narrowed_receiver.filter(|actual| matches(*actual, want)) {
            let receiver = self
                .declared_implicit_receivers(scope)
                .into_iter()
                .find(|receiver| receiver.current)
                .ok_or(MissingContextParameter { index, ty: want })?;
            let selected = ResolvedContextArgument::ImplicitReceiver(ImplicitReceiverSelection {
                ty: actual,
                current: receiver.current,
                receiver_depth: receiver.receiver_depth,
                classifier: self.class_receiver_classifier(&receiver),
                context_binding: None,
                singleton: self.selected_implicit_singleton(&receiver, actual, receiver.current),
                object_receiver: self.named_object_receiver(&receiver),
                context_parameter: receiver
                    .receiver_role
                    .is_some_and(ReceiverDeclarationRole::is_context_parameter),
                context_receiver_role: receiver
                    .receiver_role
                    .filter(|role| role.is_context_parameter()),
                narrowed_to: None,
                construction_sites: self
                    .implicit_receiver_selection(receiver)
                    .construction_sites,
            });
            crate::trace_compiler!(
                "resolve",
                "context argument want={want:?} selected={selected:?}"
            );
            return Ok((selected, actual));
        }
        // The selected binding's flow identity is recorded with the selection, so a later
        // phase maps the value by identity instead of resolving its coordinate again.
        let mut selected_identity = None;
        let selected = scope.find_context_value(
            |receiver| matches(receiver, want),
            |binding| {
                let local = binding.value().filter(|local| {
                    matches!(local.origin, ReceiverFnValueOrigin::Local)
                        && local.is_context_parameter
                        && matches(local.ty, want)
                });
                selected_identity = local.map(|local| local.flow_identity);
                local.is_some()
            },
        );
        let Some(selected) = selected else {
            crate::trace_compiler!(
                "resolve",
                "context argument missing want={want:?} receivers={:?}",
                self.implicit_receivers(scope)
                    .into_iter()
                    .map(|receiver| receiver.ty)
                    .collect::<Vec<_>>(),
            );
            return Err(MissingContextParameter { index, ty: want });
        };
        let (selected, actual) = match selected {
            ContextValue::ImplicitReceiver {
                ty,
                identity,
                current,
                receiver_depth,
                context_name,
                context_shadow_depth,
            } => {
                // A named context parameter has a lexical alias, but its runtime identity is
                // still the selected implicit-receiver rung. Preserve both facts: FIR reads the
                // receiver coordinate and uses `context_binding` only when a nested body must
                // capture the named alias. Reclassifying it as an ordinary local loses the
                // receiver when Pass 2 reconstructs a lambda scope.
                // The alias is the binding at the coordinate just selected in this scope.
                let receiver = self
                    .implicit_receivers(scope)
                    .into_iter()
                    .find(|receiver| receiver.identity == identity)
                    .ok_or(MissingContextParameter { index, ty: want })?;
                let receiver_role = receiver.receiver_role;
                let context_binding = context_receiver_binding(
                    scope,
                    context_name,
                    context_shadow_depth,
                    receiver_role,
                )
                .map_err(|()| MissingContextParameter { index, ty: want })?;
                let argument =
                    ResolvedContextArgument::ImplicitReceiver(ImplicitReceiverSelection {
                        ty,
                        current,
                        receiver_depth,
                        classifier: self.class_receiver_classifier(&receiver),
                        context_binding,
                        singleton: self.selected_implicit_singleton(&receiver, ty, current),
                        object_receiver: self.named_object_receiver(&receiver),
                        context_parameter: receiver_role
                            .is_some_and(ReceiverDeclarationRole::is_context_parameter),
                        context_receiver_role: receiver_role
                            .filter(|role| role.is_context_parameter()),
                        narrowed_to: None,
                        construction_sites:
                            super::constructor_receiver_frames::scoped_construction_sites(
                                &self.constructor_receiver_frames,
                                scope,
                                receiver_depth,
                            ),
                    });
                (argument, ty)
            }
            ContextValue::Binding { name } => {
                let identity =
                    selected_identity.ok_or(MissingContextParameter { index, ty: want })?;
                let (local, source) = selected_context_binding(scope, &name, identity)
                    .ok_or(MissingContextParameter { index, ty: want })?;
                let ty = local.ty;
                // A selected lexical binding keeps its own certified storage, including an
                // escaped source name such as `this`. Receiver aliases enter through the
                // implicit-receiver arm and its declaration-role authority instead.
                let argument = ResolvedContextArgument::Binding {
                    name,
                    source,
                    flow_identity: selected_identity,
                };
                (argument, ty)
            }
        };
        crate::trace_compiler!(
            "resolve",
            "context argument want={want:?} selected={selected:?}"
        );
        Ok((selected, actual))
    }

    /// A context argument over a postponed call's type variables adds its constraint against the
    /// context parameter it fills to that call, as an implicit extension receiver does.
    pub(super) fn constrain_postponed_context_arguments(
        &mut self,
        span: crate::diag::Span,
        parameters: &[Ty],
        actuals: &[Option<Ty>],
    ) {
        for (&parameter, actual) in parameters.iter().zip(actuals) {
            if let Some(actual) = actual.filter(|actual| self.postponed_call_mentions(*actual)) {
                self.expect_assignable(parameter, actual, span, "context argument");
            }
        }
    }

    /// [`Self::constrain_postponed_context_arguments`] for a selected top-level property read.
    pub(super) fn constrain_postponed_property_context(
        &mut self,
        span: crate::diag::Span,
        access: &super::ResolvedPropertyAccess,
    ) {
        let property = &access.property;
        let parameters = &property.getter.params[..property.context_count];
        let actuals = access
            .context_args
            .iter()
            .map(|argument| match argument {
                ResolvedContextArgument::ImplicitReceiver(selected) => Some(selected.ty),
                _ => None,
            })
            .collect::<Vec<_>>();
        self.constrain_postponed_context_arguments(span, parameters, &actuals);
    }

    /// Each binding a local function's `body` passes as an implicit context argument or receiver,
    /// with its name: the exact binding the checker selected, found by its recorded flow identity.
    pub(super) fn selected_context_bindings(
        &self,
        scope: &CheckerScope<'_>,
        body: ExprId,
    ) -> Vec<(String, Local)> {
        let sources = SelectedContextSources {
            expr_types: &self.expr_types,
            implicit_receiver_selections: &self.implicit_receiver_selections,
            context_args: &self.context_args,
            resolved_calls: &self.resolved_calls,
            resolved_super_calls: &self.resolved_super_calls,
            stmt_lowers: &self.stmt_lowers,
        };
        let (selected, direct_receivers) = selected_context_values(self.file, sources, body, true);
        let receiver_binding = |selection: ImplicitReceiverSelection| {
            let binding = selection.context_binding?;
            Some((binding.name, binding.flow_identity?))
        };
        selected
            .into_iter()
            .filter_map(|source| match source {
                ResolvedContextArgument::Binding {
                    name,
                    flow_identity,
                    ..
                } => Some((name, flow_identity?)),
                ResolvedContextArgument::ImplicitReceiver(selection) => receiver_binding(selection),
            })
            .chain(direct_receivers.into_iter().filter_map(receiver_binding))
            .filter_map(|(name, identity)| {
                let (local, _) = selected_context_binding(scope, &name, identity)?;
                Some((name, local))
            })
            .collect()
    }

    /// A local function's captures in name order, each with its exact binding and how many nearer
    /// same-named bindings shadow it in `scope`, where the function is declared. A value `captured`
    /// names is the binding that name resolves to there. A value the body passes as a context
    /// argument (`selected`) is the binding the checker selected, and is a capture of its own unless
    /// a captured name already resolves to that same binding: a context value shadowed by a nearer
    /// same-named local is a second capture, not a duplicate of the local.
    pub(super) fn captured_local_bindings(
        &self,
        scope: &CheckerScope<'_>,
        captured: Vec<(String, Ty, bool)>,
        selected: Vec<(String, Local)>,
        capturable: &HashSet<String>,
    ) -> CapturedLocals {
        let mut bound = captured
            .into_iter()
            .map(|capture| {
                let local = self.lookup(scope, &capture.0);
                (capture, local)
            })
            .collect::<Vec<_>>();
        for (name, local) in selected {
            let already_captured = bound.iter().any(|(_, captured)| {
                captured.is_some_and(|captured| captured.flow_identity == local.flow_identity)
            });
            if capturable.contains(&name) && !already_captured {
                bound.push(((name, local.ty, false), Some(local)));
            }
        }
        bound.sort_by(|left, right| left.0 .0.cmp(&right.0 .0));
        let mut out = CapturedLocals::default();
        for (capture, local) in bound {
            let shadow_depth = local
                .and_then(|local| local.lexical_capture_identity)
                .and_then(|identity| self.lexical_binding_by_identity(scope, &capture.0, identity))
                .map_or(0, |(_, depth)| depth);
            out.captured.push(capture);
            out.locals.push(local);
            out.shadow_depths.push(shadow_depth);
        }
        out
    }
}

/// A lifted local function's captures in parameter order: each capture's name, type and
/// shared-cell hint, its exact binding, and its shadow depth where the function is declared.
#[derive(Default)]
pub(super) struct CapturedLocals {
    pub(super) captured: Vec<(String, Ty, bool)>,
    pub(super) locals: Vec<Option<Local>>,
    pub(super) shadow_depths: Vec<u32>,
}

/// A receiver declaration role certifies nonlexical receiver storage. Any other named alias
/// requires its actual selected lexical binding; a missing certificate is not a receiver fallback.
fn context_receiver_binding(
    scope: &CheckerScope<'_>,
    name: Option<String>,
    shadow_depth: usize,
    receiver_role: Option<ReceiverDeclarationRole>,
) -> Result<Option<ContextBinding>, ()> {
    let Some(name) = name else {
        return Ok(None);
    };
    if matches!(
        receiver_role,
        Some(ReceiverDeclarationRole::Lambda { .. } | ReceiverDeclarationRole::Extension(_))
    ) {
        return Ok(None);
    }
    let local = scope
        .shadowed_binding(Ns::Value, &name, shadow_depth)
        .and_then(|binding| binding.value())
        .ok_or(())?;
    let (local, source) = selected_context_binding(scope, &name, local.flow_identity).ok_or(())?;
    Ok(Some(ContextBinding {
        name,
        source,
        flow_identity: Some(local.flow_identity),
    }))
}

/// Find the actual selected value, recording whether its lexical source crosses a class
/// boundary. The class certificate is positive scope evidence, not a failed capture lookup.
pub(super) fn selected_context_binding(
    scope: &CheckerScope<'_>,
    name: &str,
    identity: u32,
) -> Option<(Local, ContextBindingSource)> {
    let mut crossed_class = false;
    let mut seen = HashSet::default();
    let mut shadow_depth = 0;
    for rung in scope.ancestors() {
        let mut bindings = Vec::new();
        rung.own_bindings(Ns::Value, |candidate_name, binding| {
            if candidate_name == name {
                if let Some(local) = binding.value() {
                    bindings.push(local);
                }
            }
        });
        for local in bindings.into_iter().rev() {
            if !seen.insert(local.flow_identity) {
                continue;
            }
            if local.flow_identity == identity {
                let source = if crossed_class
                    || matches!(local.origin, ReceiverFnValueOrigin::ClassStorage(_))
                {
                    ContextBindingSource::RequiredClassCapture {
                        lexical_binding: local.lexical_capture_identity?,
                    }
                } else {
                    ContextBindingSource::ProvenLocalDepth {
                        shadow_depth,
                        lexical_binding: local.lexical_capture_identity,
                    }
                };
                return Some((local, source));
            }
            shadow_depth += 1;
        }
        crossed_class |= matches!(rung.kind(), super::scope::ScopeKind::Class { .. });
    }
    None
}

#[cfg(test)]
mod tests;
