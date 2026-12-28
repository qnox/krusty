//! Which operands of a classpath inline call are inline parameters, by the one rule
//! [`krusty::types::is_inline_parameter`] states. A literal lambda passed anywhere else is an
//! ordinary value, even when the call's type arguments make the parameter a function type there
//! (`with({ "" }) { … }` passes the lambda as the receiver `T`).

use krusty::backend::{BackendCallableFact, CheckedBackendCallables};
use krusty::fir::ExternalCallableId;
use krusty::ir::{Callee, ExprId, IrExpr, IrFile};
use krusty::libraries::ExternalCallableKind;
use krusty::types::{InlineParameterModifier, SemanticCallRole, Ty};

/// Pre-realization inline modifier and receiver-slot layout shared between
/// [`publish_external_inline_calls`] and [`super::external_calls`].
pub(crate) struct ExternalInlineLayout {
    pub(crate) value_modifiers: Box<[InlineParameterModifier]>,
    pub(crate) extension_receiver: Option<usize>,
}

impl ExternalInlineLayout {
    /// Align a dependency callable's declared inline modifiers to the semantic operands of `call`.
    /// Calls that omit default arguments route to a `$default` bridge rather than testing
    /// `inline_default_masks` or receiving plugin-appended runtime operands.
    pub(crate) fn for_call(
        ir: &IrFile,
        callables: &CheckedBackendCallables,
        call: ExprId,
        target: ExternalCallableId,
        callable: &BackendCallableFact,
        defaults: &[u32],
        extension_receiver_parameter: Option<u32>,
    ) -> Self {
        let mut value_modifiers = crate::suspend_coroutine_blocks::jvm_inline_roles(
            callable,
            callable.inline_modifiers.clone(),
        );
        if defaults.is_empty() {
            value_modifiers = value_defaulted_parameters(ir, call, value_modifiers);
            let appended = callables.plugin_runtime_appended(target);
            if !appended.is_empty() && !value_modifiers.is_empty() {
                value_modifiers = value_modifiers
                    .iter()
                    .copied()
                    .chain(appended.iter().map(|_| InlineParameterModifier::None))
                    .collect();
            }
        }
        let extension_receiver = extension_receiver_parameter
            .map(|parameter| parameter as usize)
            .or_else(|| {
                (callable.kind == ExternalCallableKind::Extension).then_some(callable.context_count)
            });
        Self {
            value_modifiers,
            extension_receiver,
        }
    }

    /// Physical parameter slot corresponding to source value parameter `source_parameter` after
    /// accounting for an intervening extension receiver.
    pub(crate) fn physical_default_slot(&self, source_parameter: u32) -> usize {
        let source = source_parameter as usize;
        source
            + usize::from(
                self.extension_receiver
                    .is_some_and(|receiver| source >= receiver),
            )
    }
}

/// The modifiers of an inline call whose callee tests its own default mask: a parameter the call
/// supplies and the callee's body stores its default into is no inline parameter. kotlinc passes a
/// lambda for it as a function value, which the body invokes.
fn value_defaulted_parameters(
    ir: &IrFile,
    expression: ExprId,
    roles: Box<[InlineParameterModifier]>,
) -> Box<[InlineParameterModifier]> {
    let Some(fact) = ir.inline_default_masks.get(&expression) else {
        return roles;
    };
    let mut roles = roles.into_vec();
    for &ordinal in &fact.value_parameters {
        if let Some(role) = roles.get_mut(ordinal as usize) {
            *role = InlineParameterModifier::Noinline;
        }
    }
    roles.into_boxed_slice()
}

/// Publish `call_inline_modifiers` and `call_declared_params` once for every unrealized
/// [`Callee::External`] inline call before `function_references` and `lambda_classes` run, aligned
/// to each call's current semantic `args`. [`super::external_calls`] later updates those entries when
/// it materializes receivers, defaults, masks, and markers.
pub(crate) fn publish_external_inline_calls(ir: &mut IrFile, callables: &CheckedBackendCallables) {
    for raw in 0..ir.exprs.len() {
        let call = raw as ExprId;
        let Some(IrExpr::Call { callee, args, .. }) = ir.exprs.get(raw) else {
            continue;
        };
        let Callee::External {
            target,
            defaults,
            extension_receiver_parameter,
            ..
        } = &**callee
        else {
            continue;
        };
        let Some(callable) = callables.callable(*target) else {
            continue;
        };
        if !callable.inline.can_inline() {
            continue;
        }
        let layout = ExternalInlineLayout::for_call(
            ir,
            callables,
            call,
            *target,
            callable,
            defaults,
            *extension_receiver_parameter,
        );
        if layout.value_modifiers.is_empty() {
            continue;
        }
        let mut full_roles = layout.value_modifiers.clone().into_vec();
        if let Some(position) = layout.extension_receiver {
            if position > full_roles.len() {
                continue;
            }
            full_roles.insert(position, InlineParameterModifier::None);
        }
        let mut omitted = Vec::with_capacity(defaults.len() + 1);
        if callable.kind == ExternalCallableKind::Extension {
            if let Some(position) = layout.extension_receiver {
                omitted.push(position);
            }
        }
        let mut valid_defaults = true;
        for &default_parameter in defaults {
            let physical = layout.physical_default_slot(default_parameter);
            if physical >= full_roles.len() {
                valid_defaults = false;
                break;
            }
            omitted.push(physical);
        }
        if !valid_defaults {
            continue;
        }
        let kept = (0..full_roles.len())
            .filter(|slot| !omitted.contains(slot))
            .collect::<Vec<_>>();
        if kept.len() != args.len() {
            continue;
        }
        let modifiers = kept
            .iter()
            .map(|&slot| full_roles[slot])
            .collect::<Box<[InlineParameterModifier]>>();
        ir.call_inline_modifiers.insert(call, modifiers);
        if let Some(declared) = callable.declared_params.as_deref() {
            let params = kept
                .iter()
                .take_while(|&&slot| slot < declared.len())
                .map(|&slot| declared[slot])
                .collect::<Box<[Ty]>>();
            if !params.is_empty() || kept.is_empty() {
                ir.call_declared_params.insert(call, params);
            }
        }
    }
}

/// Whether operand `parameter` of the realized inline call `call` is an inline parameter, from the
/// declaration's published modifiers and declared parameter types. `None` when the call published
/// either fact for no such operand.
pub(crate) fn is_inline_parameter(ir: &IrFile, call: ExprId, parameter: usize) -> Option<bool> {
    let modifier = *ir.call_inline_modifiers.get(&call)?.get(parameter)?;
    let declared = *ir.call_declared_params.get(&call)?.get(parameter)?;
    Some(krusty::types::is_inline_parameter(modifier, declared))
}

/// Whether the extension receiver operand of an unrealized [`Callee::External`] inline call is an
/// inline parameter.
pub(crate) fn is_inline_extension_receiver(ir: &IrFile, call: ExprId) -> bool {
    if !ir.inline_call_sites.contains(&call) {
        return false;
    }
    let Some(IrExpr::Call {
        callee,
        dispatch_receiver: Some(_),
        ..
    }) = ir.exprs.get(call as usize)
    else {
        return false;
    };
    if !matches!(**callee, Callee::External { .. }) {
        return false;
    }
    ir.ext_call_source_receiver
        .get(&call)
        .is_some_and(|&declared| {
            krusty::types::is_inline_parameter(InlineParameterModifier::None, declared)
        })
}

/// Whether operand `parameter` of the realized inline call `call` is a `crossinline` parameter.
/// `None` when the call published no modifier for that operand.
fn is_crossinline_parameter(ir: &IrFile, call: ExprId, parameter: usize) -> Option<bool> {
    let modifier = *ir.call_inline_modifiers.get(&call)?.get(parameter)?;
    Some(modifier == InlineParameterModifier::Crossinline)
}

/// Whether the literal for operand `parameter` of the realized inline call `call` is a
/// `crossinline` literal whose body the callee may move elsewhere, so kotlinc reaches the caller's
/// declarations from it as from outside the caller's class. A coroutine intrinsic
/// (`suspendCoroutine`) runs its block in place: its lambda keeps the caller's scope, as
/// kotlinc's `IrInlineScopeResolver` keeps it for `isBuiltInSuspendCoroutine`. `None` when the
/// call published no modifier for that operand.
pub(crate) fn crossinline_literal_moves(
    ir: &IrFile,
    call: ExprId,
    parameter: usize,
) -> Option<bool> {
    Some(is_crossinline_parameter(ir, call, parameter)? && moves_crossinline_literals(ir, call))
}

/// Whether `call`'s callee may move its `crossinline` literals ([`crossinline_literal_moves`]).
fn moves_crossinline_literals(ir: &IrFile, call: ExprId) -> bool {
    ir.semantic_call_roles.get(&call) != Some(&SemanticCallRole::KotlinSuspendCoroutine)
}

/// Whether operand `parameter` of the realized inline call `call` is an inline parameter of a
/// suspend function type, whose function value, when the call does not inline it, the inlined
/// code invokes as a suspension point. `None` when the call published either fact for no such
/// operand.
pub(crate) fn is_inline_suspend_parameter(
    ir: &IrFile,
    call: ExprId,
    parameter: usize,
) -> Option<bool> {
    let declared = *ir.call_declared_params.get(&call)?.get(parameter)?;
    let suspend = matches!(declared.non_null().kind(), krusty::types::TyKind::Fun(signature) if signature.suspend);
    Some(is_inline_parameter(ir, call, parameter)? && suspend)
}

/// The `crossinline` literal bodies a walk over common IR has met, so it can tell which code exports
/// its private access ([`crossinline_literal_bodies`]).
#[derive(Default)]
pub(crate) struct CrossinlineBodies(krusty::fx_hash::HashSet<ExprId>);

impl CrossinlineBodies {
    /// The children a walk visits under `expression`, each with whether its code exports private
    /// access: what `expression`'s own code does, or, for the body of one of its `crossinline`
    /// literals or the code an expansion spliced from such a body, always. A callable reference placed as a literal inlines its template, which is
    /// no child of the reference: where that template's code exports private access (the
    /// reference is itself a `crossinline` literal, or it stands in code that exports), the walk
    /// meets the template where the reference stands.
    pub(crate) fn children(
        &mut self,
        ir: &IrFile,
        expression: ExprId,
        export_private: bool,
    ) -> Vec<(ExprId, bool)> {
        self.0.extend(crossinline_literal_bodies(ir, expression));
        let mut children = Vec::new();
        krusty::ir::for_each_child(&ir.exprs, expression, &mut |child| children.push(child));
        if let Some((_, _, template, _)) = ir.callable_reference_inline_template(expression) {
            if export_private || self.0.contains(&template) {
                children.push(template);
            }
        }
        children
            .into_iter()
            .map(|child| {
                let crossinline = self.0.contains(&child) || ir.is_crossinline_body(child);
                (child, export_private || crossinline)
            })
            .collect()
    }
}

/// The operands `call`'s inline modifiers describe, in order; empty for a node that is no call.
fn call_operands(ir: &IrFile, call: ExprId) -> Vec<Option<ExprId>> {
    match ir.expr(call) {
        // A call of a `$default` stub takes its member's receiver as the first operand: the
        // modifiers describe the declared parameters, so the operands are the ones after it.
        krusty::ir::IrExpr::Call { .. } if ir.calls_default_stub(call) => ir
            .compiled_inline_operands(call)
            .expect("a call of a default stub is a compiled inline call")
            .arguments
            .into_iter()
            .map(Some)
            .collect(),
        krusty::ir::IrExpr::Call { args, .. } => args.iter().copied().map(Some).collect(),
        krusty::ir::IrExpr::MethodCall { args, .. } => args.clone(),
        _ => Vec::new(),
    }
}

/// The bodies of the literals `call` passes to its `crossinline` parameters: a lambda's inline
/// body, or the template of a callable reference placed as that lambda. The callee may move such a
/// body into an object it creates, a class of its own, so kotlinc's `SyntheticAccessorLowering`
/// reaches every private declaration from it through a synthetic accessor, even where the body is
/// inlined into the class that declares it.
fn crossinline_literal_bodies(ir: &IrFile, call: ExprId) -> Vec<ExprId> {
    if !moves_crossinline_literals(ir, call) {
        return Vec::new();
    }
    let Some(modifiers) = ir.call_inline_modifiers.get(&call) else {
        return Vec::new();
    };
    call_operands(ir, call)
        .into_iter()
        .zip(modifiers.iter())
        .filter(|(_, &modifier)| modifier == InlineParameterModifier::Crossinline)
        .filter_map(|(argument, _)| literal_body(ir, argument?))
        .collect()
}

/// The implementations of the lambdas written inside a `crossinline` literal's body, at any depth.
/// The callee moves such a body into an object it regenerates, so kotlinc writes each lambda in it
/// as a class of its own (`Owner$function$1$1`) and never as an `invokedynamic`: the regenerated
/// object reaches the class, which it could not reach as a private method of the caller.
pub(crate) fn lambdas_in_crossinline_literals(
    ir: &IrFile,
) -> krusty::fx_hash::HashSet<krusty::ir::FunId> {
    lambdas_under(
        ir,
        (0..ir.exprs.len()).flat_map(|call| crossinline_literal_bodies(ir, call as ExprId)),
    )
}

/// The implementations of the lambdas written inside the block of a coroutine intrinsic, at any
/// depth: `suspendCoroutine` and `suspendCoroutineUninterceptedOrReturn` declare their block
/// `crossinline`, so kotlinc writes each lambda in it as a class although the block is inlined in
/// place ([`crossinline_literal_moves`]) and no copy of it is ever made.
pub(crate) fn lambdas_in_coroutine_intrinsic_blocks(
    ir: &IrFile,
) -> krusty::fx_hash::HashSet<krusty::ir::FunId> {
    let calls = (0..ir.exprs.len() as ExprId)
        .filter(|&call| !moves_crossinline_literals(ir, call))
        .flat_map(|call| {
            call_operands(ir, call)
                .into_iter()
                .flatten()
                .filter_map(|argument| literal_body(ir, argument))
        });
    // The unintercepted block is already spliced into the invocation that entered it.
    let unintercepted = ir.intrinsic_suspension_points.keys().copied();
    lambdas_under(ir, calls.chain(unintercepted))
}

fn lambdas_under(
    ir: &IrFile,
    roots: impl Iterator<Item = ExprId>,
) -> krusty::fx_hash::HashSet<krusty::ir::FunId> {
    let mut found = krusty::fx_hash::HashSet::default();
    let mut seen = krusty::fx_hash::HashSet::default();
    let mut pending = roots.collect::<Vec<_>>();
    while let Some(expression) = pending.pop() {
        if !seen.insert(expression) {
            continue;
        }
        if let krusty::ir::IrExpr::Lambda {
            impl_fn,
            inline_body,
            ..
        } = ir.expr(expression)
        {
            found.insert(*impl_fn);
            pending.extend(inline_body.iter().copied());
            pending.extend(ir.functions[*impl_fn as usize].body);
        }
        krusty::ir::for_each_child(&ir.exprs, expression, &mut |child| pending.push(child));
    }
    found
}

/// Lambda implementations passed to inline parameters of inline calls in `ir` (compiled module
/// inline calls, same-module inline calls, and classpath inline calls).
pub(crate) fn inlined_lambda_implementations(
    ir: &IrFile,
) -> krusty::fx_hash::HashSet<krusty::ir::FunId> {
    let mut found = krusty::fx_hash::HashSet::default();
    let mut record = |argument: ExprId| {
        if let Some(IrExpr::Lambda { impl_fn, .. }) = ir.exprs.get(argument as usize) {
            found.insert(*impl_fn);
        }
    };
    for (call, _) in ir.compiled_inline_calls() {
        let takes_body = |parameter| is_inline_parameter(ir, call, parameter) == Some(true);
        match ir.exprs.get(call as usize) {
            Some(IrExpr::Call { args, .. }) => {
                for (parameter, &argument) in args.iter().enumerate() {
                    if takes_body(parameter) {
                        record(argument);
                    }
                }
            }
            Some(IrExpr::MethodCall { args, .. }) => {
                for (parameter, argument) in args.iter().enumerate() {
                    if let Some(argument) = *argument {
                        if takes_body(parameter) {
                            record(argument);
                        }
                    }
                }
            }
            _ => {}
        }
    }
    for &call in ir.inline_call_sites.iter().chain(&ir.module_inline_calls) {
        if ir.compiled_inline_call(call).is_some() {
            continue;
        }
        let Some(IrExpr::Call {
            dispatch_receiver,
            args,
            ..
        }) = ir.exprs.get(call as usize)
        else {
            continue;
        };
        for (parameter, &argument) in args.iter().enumerate() {
            if is_inline_parameter(ir, call, parameter) == Some(true) {
                record(argument);
            }
        }
        if let Some(receiver) = *dispatch_receiver {
            if is_inline_extension_receiver(ir, call) {
                record(receiver);
            }
        }
    }
    found
}

/// The body a literal argument inlines: a lambda's inline body, or a callable reference's template.
fn literal_body(ir: &IrFile, argument: ExprId) -> Option<ExprId> {
    match ir.expr(argument) {
        krusty::ir::IrExpr::Lambda {
            inline_body: Some(body),
            ..
        } => Some(*body),
        krusty::ir::IrExpr::CallableReference(_) => ir
            .callable_reference_inline_template(argument)
            .map(|(_, _, body, _)| body),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use krusty::fir::ExternalCallableId;
    use krusty::ir::IrFunction;
    use krusty::libraries::{ExternalCallableRealization, InlineKind, LibraryCallable};
    use krusty::types::{type_name, SemanticCallableOwner};

    struct TestCallables(Vec<(ExternalCallableId, ExternalCallableRealization)>);

    impl krusty::symbol_source::SymbolSource for TestCallables {
        fn external_callable(
            &self,
            identity: ExternalCallableId,
        ) -> Option<ExternalCallableRealization> {
            self.0
                .iter()
                .find(|(id, _)| *id == identity)
                .map(|(_, realization)| realization.clone())
        }
    }

    fn realization_for(
        kind: ExternalCallableKind,
        declared_params: Vec<Ty>,
        inline_modifiers: Box<[InlineParameterModifier]>,
        source_receiver: Option<Ty>,
    ) -> ExternalCallableRealization {
        let mut callable = LibraryCallable::library(
            type_name("dep/DepKt"),
            "fn",
            declared_params.clone(),
            Ty::Unit,
            Ty::Unit,
            "()V",
        );
        callable.inline = InlineKind::CanInline;
        callable.declared_params = Some(declared_params.into_boxed_slice());
        callable.inline_modifiers = inline_modifiers;
        callable.source_receiver = source_receiver;
        ExternalCallableRealization {
            callable,
            kind,
            declaration_owner: None,
            parameter_identities: Box::new([]),
            declaration_signature: None,
            dependency_callable: None,
            direct_c_function: None,
            struct_member: None,
            klib_body_companion_receiver: None,
            klib_body_type_parameters: Box::new([]),
            klib_body_declaration_modifiers: None,
            klib_body_class_contract: None,
            klib_body_accessor: None,
            klib_body_vararg_index: None,
            klib_body_parameter_defaults: None,
            declares_parameter_defaults: false,
            default_parameters: Default::default(),
            composable_parameters: Default::default(),
            synthetic_parameters: Default::default(),
            klib_compiled_function_parameters: None,
            target_scheme: None,
            companion_extension: false,
        }
    }

    fn push_external_call(
        ir: &mut IrFile,
        target: ExternalCallableId,
        dispatch_receiver: Option<ExprId>,
        args: Vec<ExprId>,
        defaults: Vec<u32>,
        extension_receiver_parameter: Option<u32>,
    ) -> ExprId {
        ir.add_expr(IrExpr::Call {
            callee: Box::new(Callee::External {
                delegated_forwarder: None,
                target,
                default_provider: None,
                params: vec![Ty::Unit; args.len()],
                ret: Ty::Unit,
                substitutions: Vec::new(),
                defaults,
                extension_receiver_parameter,
                operator: None,
            }),
            dispatch_receiver,
            args,
        })
    }

    #[test]
    fn external_inline_parameters_handle_noinline_generics_defaults_and_receivers() {
        let mut ir = IrFile::default();
        let unit = ir.add_expr(IrExpr::UnitInstance);
        let fun_ty = Ty::fun(vec![], Ty::Unit);
        let generic_t = Ty::ty_param("T", Ty::nullable(Ty::obj_name(krusty::types::wk::any())));

        // TopLevel(flag: Boolean = false, noinline f: () -> Unit) called explicitly and with default omitted.
        let t_noinline = ExternalCallableId::from_raw(1);
        let explicit_call =
            push_external_call(&mut ir, t_noinline, None, vec![unit, unit], vec![], None);
        let defaulted_call =
            push_external_call(&mut ir, t_noinline, None, vec![unit], vec![0], None);

        // TopLevel<T>(value: T, block: (T) -> Unit) where caller passes a lambda to generic T.
        let t_generic = ExternalCallableId::from_raw(2);
        let generic_call =
            push_external_call(&mut ir, t_generic, None, vec![unit, unit], vec![], None);

        // Extension (() -> Unit).run(flag: Boolean = false, noinline after: () -> Unit)
        let t_ext = ExternalCallableId::from_raw(3);
        let ext_defaulted_call =
            push_external_call(&mut ir, t_ext, Some(unit), vec![unit], vec![0], None);
        ir.inline_call_sites.insert(ext_defaulted_call);
        ir.ext_call_source_receiver
            .insert(ext_defaulted_call, fun_ty);

        // Generic extension <T> T.ext(flag: Boolean = false, noinline cb: (T) -> Unit) and its
        // inline sibling <T> T.extInline(flag: Boolean = false, cb: (T) -> Unit): neither has a
        // concrete extension receiver (`source_receiver` is `None`), while the defaulted `flag` still
        // shifts past the receiver slot in `declared_params`.
        let t_generic_ext_noinline = ExternalCallableId::from_raw(4);
        let generic_ext_noinline_call = push_external_call(
            &mut ir,
            t_generic_ext_noinline,
            Some(unit),
            vec![unit],
            vec![0],
            None,
        );
        ir.inline_call_sites.insert(generic_ext_noinline_call);

        let t_generic_ext_inline = ExternalCallableId::from_raw(5);
        let generic_ext_inline_call = push_external_call(
            &mut ir,
            t_generic_ext_inline,
            Some(unit),
            vec![unit],
            vec![0],
            None,
        );
        ir.inline_call_sites.insert(generic_ext_inline_call);

        // Member extension: class Host { inline fun String.m(flag: Boolean = false, noinline cb: () -> Unit) }.
        // Semantic `args` hold `[receiver, cb]` when `flag` (source ordinal 0, physical slot 1 after the
        // receiver) is omitted.
        let t_member_ext = ExternalCallableId::from_raw(6);
        let member_ext_call = push_external_call(
            &mut ir,
            t_member_ext,
            Some(unit),
            vec![unit, unit],
            vec![0],
            Some(0),
        );

        let provider = TestCallables(vec![
            (
                t_noinline,
                realization_for(
                    ExternalCallableKind::TopLevel,
                    vec![Ty::Boolean, fun_ty],
                    Box::new([
                        InlineParameterModifier::None,
                        InlineParameterModifier::Noinline,
                    ]),
                    None,
                ),
            ),
            (
                t_generic,
                realization_for(
                    ExternalCallableKind::TopLevel,
                    vec![generic_t, fun_ty],
                    Box::new([InlineParameterModifier::None, InlineParameterModifier::None]),
                    None,
                ),
            ),
            (
                t_ext,
                realization_for(
                    ExternalCallableKind::Extension,
                    vec![fun_ty, Ty::Boolean, fun_ty],
                    Box::new([
                        InlineParameterModifier::None,
                        InlineParameterModifier::Noinline,
                    ]),
                    Some(fun_ty),
                ),
            ),
            (
                t_generic_ext_noinline,
                realization_for(
                    ExternalCallableKind::Extension,
                    vec![generic_t, Ty::Boolean, fun_ty],
                    Box::new([
                        InlineParameterModifier::None,
                        InlineParameterModifier::Noinline,
                    ]),
                    None,
                ),
            ),
            (
                t_generic_ext_inline,
                realization_for(
                    ExternalCallableKind::Extension,
                    vec![generic_t, Ty::Boolean, fun_ty],
                    Box::new([InlineParameterModifier::None, InlineParameterModifier::None]),
                    None,
                ),
            ),
            (
                t_member_ext,
                realization_for(
                    ExternalCallableKind::Member,
                    vec![generic_t, Ty::Boolean, fun_ty],
                    Box::new([
                        InlineParameterModifier::None,
                        InlineParameterModifier::Noinline,
                    ]),
                    None,
                ),
            ),
        ]);
        let callables =
            CheckedBackendCallables::freeze(&ir, &provider).expect("test callables freeze cleanly");
        publish_external_inline_calls(&mut ir, &callables);

        assert_eq!(is_inline_parameter(&ir, explicit_call, 0), Some(false));
        assert_eq!(is_inline_parameter(&ir, explicit_call, 1), Some(false));
        assert_eq!(is_inline_parameter(&ir, defaulted_call, 0), Some(false));
        assert_eq!(is_inline_parameter(&ir, generic_call, 0), Some(false));
        assert_eq!(is_inline_parameter(&ir, generic_call, 1), Some(true));
        assert!(is_inline_extension_receiver(&ir, ext_defaulted_call));
        assert_eq!(is_inline_parameter(&ir, ext_defaulted_call, 0), Some(false));
        assert!(!is_inline_extension_receiver(
            &ir,
            generic_ext_noinline_call
        ));
        assert_eq!(
            is_inline_parameter(&ir, generic_ext_noinline_call, 0),
            Some(false)
        );
        assert!(!is_inline_extension_receiver(&ir, generic_ext_inline_call));
        assert_eq!(
            is_inline_parameter(&ir, generic_ext_inline_call, 0),
            Some(true)
        );
        assert_eq!(is_inline_parameter(&ir, member_ext_call, 0), Some(false));
        assert_eq!(is_inline_parameter(&ir, member_ext_call, 1), Some(false));
    }

    #[test]
    fn lambdas_in_crossinline_literals_reads_external_calls_and_skips_suspend_coroutine() {
        let mut ir = IrFile::default();
        let fun_ty = Ty::fun(vec![], Ty::Unit);
        let make_lambda =
            |ir: &mut IrFile, body_expr: Option<ExprId>, inline_body: Option<ExprId>| {
                let fid = ir.add_fun(IrFunction {
                    name: "lam".into(),
                    params: Vec::new(),
                    ret: Ty::Unit,
                    body: body_expr,
                    is_static: true,
                    dispatch_receiver: None,
                    param_checks: Vec::new(),
                });
                let node = ir.add_expr(IrExpr::Lambda {
                    impl_fn: fid,
                    arity: 0,
                    captures: Vec::new(),
                    inline_body,
                    sam: None,
                });
                (fid, node)
            };
        let (nested_cross_fid, nested_cross_node) = make_lambda(&mut ir, None, None);
        let (_outer_cross_fid, outer_cross_node) =
            make_lambda(&mut ir, None, Some(nested_cross_node));

        let (nested_sc_fid, nested_sc_node) = make_lambda(&mut ir, None, None);
        let (_outer_sc_fid, outer_sc_node) = make_lambda(&mut ir, None, Some(nested_sc_node));

        let t_cross = ExternalCallableId::from_raw(10);
        let _cross_call =
            push_external_call(&mut ir, t_cross, None, vec![outer_cross_node], vec![], None);

        let t_sc = ExternalCallableId::from_raw(11);
        let _sc_call = push_external_call(&mut ir, t_sc, None, vec![outer_sc_node], vec![], None);

        let mut sc_realization = realization_for(
            ExternalCallableKind::TopLevel,
            vec![fun_ty],
            Box::new([InlineParameterModifier::Crossinline]),
            None,
        );
        sc_realization.declaration_owner = Some(SemanticCallableOwner::Package(type_name(
            "kotlin/coroutines",
        )));
        sc_realization.callable.name = "suspendCoroutine".into();
        sc_realization.callable.ret = Ty::Unit;
        sc_realization.callable.params = vec![Ty::fun(
            vec![Ty::obj_args("kotlin/coroutines/Continuation", &[Ty::Unit])],
            Ty::Unit,
        )];

        let provider = TestCallables(vec![
            (
                t_cross,
                realization_for(
                    ExternalCallableKind::TopLevel,
                    vec![fun_ty],
                    Box::new([InlineParameterModifier::Crossinline]),
                    None,
                ),
            ),
            (t_sc, sc_realization),
        ]);
        let callables =
            CheckedBackendCallables::freeze(&ir, &provider).expect("test callables freeze cleanly");
        publish_external_inline_calls(&mut ir, &callables);

        let found = lambdas_in_crossinline_literals(&ir);
        assert!(found.contains(&nested_cross_fid));
        assert!(!found.contains(&nested_sc_fid));
    }
}
