//! The Compose runtime API the generated code calls: the declarations kotlinc's plugin binds
//! (`ComposeCallableIds` and the `Composer` members it names), selected at the handoff by their
//! Kotlin signatures and called by their selected identities.

use crate::ir::{
    AnnoRetention, AnnoValue, AppliedAnnotation, Callee, ExprId, IrConst, IrExpr, IrFile,
    RetainedAnnotation,
};
use crate::plugins::runtime_declarations::{
    record_requirements, BoundRuntimeFunction, PluginRuntime, RuntimeDeclaration, RuntimeFunction,
    RuntimeRequirement,
};
use crate::types::{type_name, FnSig, Ty};

const RUNTIME: &str = "androidx/compose/runtime";
const INTERNAL: &str = "androidx/compose/runtime/internal";
const COMPOSABLE_LAMBDA: &str = "androidx/compose/runtime/internal/ComposableLambda";
pub(super) const COMPOSER: &str = "androidx/compose/runtime/Composer";
const SCOPE_UPDATE_SCOPE: &str = "androidx/compose/runtime/ScopeUpdateScope";
const FUNCTION_KEY_META: &str = "androidx/compose/runtime/internal/FunctionKeyMeta";
const COMPOSABLE_TARGET: &str = "androidx/compose/runtime/ComposableTarget";
const COMPOSABLE_INFERRED_TARGET: &str = "androidx/compose/runtime/ComposableInferredTarget";

pub(super) fn composer() -> Ty {
    Ty::obj(COMPOSER)
}

/// The type `ComposerParamTransformer` gives a composable `() -> Unit` value: a function of the
/// caller's composer and `$changed`.
pub(super) fn composable_lambda() -> Ty {
    composable_function(&[])
}

/// The type `ComposerParamTransformer` gives a composable function value that takes `parameters`
/// (its receiver first): the same function of them, then the caller's composer and `$changed`.
pub(super) fn composable_function(parameters: &[Ty]) -> Ty {
    with_composer_frame(parameters, Ty::Unit, 0, false)
}

/// The type `ComposerParamTransformer` gives a composable function-typed parameter declared as
/// `signature`: its shape kept, so a receiver is still the `@ExtensionFunctionType` first
/// argument, its result kept at the `invoke` boundary, and the caller's composer and `$changed`
/// appended.
pub(super) fn composable_function_of(signature: &FnSig) -> Ty {
    with_composer_frame(
        &signature.params,
        signature.ret,
        signature.context_count,
        signature.has_receiver,
    )
}

fn with_composer_frame(
    parameters: &[Ty],
    result: Ty,
    context_count: usize,
    has_receiver: bool,
) -> Ty {
    let mut physical = parameters.to_vec();
    physical.extend([composer(), Ty::Int]);
    Ty::fun_with_shape(physical, result, context_count, has_receiver, false)
}

/// The runtime functions a restartable function calls.
pub(super) struct ComposeRuntime {
    pub(super) start_restart_group: BoundRuntimeFunction,
    pub(super) end_restart_group: BoundRuntimeFunction,
    pub(super) should_execute: BoundRuntimeFunction,
    pub(super) skip_to_group_end: BoundRuntimeFunction,
    /// `startReplaceGroup(key)` and `endReplaceGroup()`, which bracket a branch.
    pub(super) start_movable_group: BoundRuntimeFunction,
    pub(super) end_movable_group: BoundRuntimeFunction,
    pub(super) start_replace_group: BoundRuntimeFunction,
    pub(super) end_replace_group: BoundRuntimeFunction,
    /// `startDefaults()` and `endDefaults()`, which bracket the evaluation of a default argument
    /// that is not a constant, and the `defaultsInvalid` getter that decides whether to evaluate it.
    pub(super) start_defaults: BoundRuntimeFunction,
    pub(super) end_defaults: BoundRuntimeFunction,
    pub(super) defaults_invalid: BoundRuntimeFunction,
    pub(super) update_scope: BoundRuntimeFunction,
    pub(super) source_information: BoundRuntimeFunction,
    /// `sourceInformationMarkerStart(composer, key, information)` and
    /// `sourceInformationMarkerEnd(composer)`, which bracket a function without a group.
    pub(super) source_information_marker_start: BoundRuntimeFunction,
    pub(super) source_information_marker_end: BoundRuntimeFunction,
    pub(super) is_trace_in_progress: BoundRuntimeFunction,
    pub(super) trace_event_start: BoundRuntimeFunction,
    pub(super) trace_event_end: BoundRuntimeFunction,
    pub(super) update_changed_flags: BoundRuntimeFunction,
    /// `Composer.changed`, by the declared parameter type each overload compares: `Any?` and one
    /// for each primitive.
    pub(super) changed: Vec<(Ty, BoundRuntimeFunction)>,
    /// `Composer.changedInstance`, which compares a function value by identity.
    pub(super) changed_instance: BoundRuntimeFunction,
    /// `composableLambdaInstance(key, tracked, block)`, the runtime's wrapper of a composable
    /// lambda that captures nothing.
    pub(super) composable_lambda_instance: BoundRuntimeFunction,
    /// `rememberComposableLambda`, itself composable: it takes the caller's composer and
    /// `$changed` after its declared parameters.
    pub(super) remember_composable_lambda: BoundRuntimeFunction,
    /// `remember(calculation)`, the overload without keys, which the plugin expands in place.
    pub(super) remember: BoundRuntimeFunction,
    /// `Composer.cache(invalid, block)`, which that expansion calls.
    pub(super) cache: BoundRuntimeFunction,
}

/// Every runtime function [`ComposeRuntime::bind`] selects, which the pass declares up front.
pub(super) fn requirements() -> Vec<RuntimeRequirement> {
    record_requirements(|runtime| ComposeRuntime::bind(runtime).map(drop))
}

impl ComposeRuntime {
    /// Select every runtime function the pass calls, or say which one the classpath lacks.
    pub(super) fn bind(runtime: &mut dyn PluginRuntime) -> Result<Self, String> {
        let composer = composer();
        let package = RuntimeDeclaration::Package(type_name(RUNTIME));
        let member = RuntimeDeclaration::Member(type_name(COMPOSER));
        let mut function = |declaration, name, params: Vec<Ty>, ret| {
            runtime.function(&RuntimeFunction {
                declaration,
                name,
                params,
                ret,
                appended: Vec::new(),
            })
        };
        Ok(Self {
            start_restart_group: function(member, "startRestartGroup", vec![Ty::Int], composer)?,
            end_restart_group: function(
                member,
                "endRestartGroup",
                Vec::new(),
                Ty::nullable(Ty::obj(SCOPE_UPDATE_SCOPE)),
            )?,
            should_execute: function(
                member,
                "shouldExecute",
                vec![Ty::Boolean, Ty::Int],
                Ty::Boolean,
            )?,
            skip_to_group_end: function(member, "skipToGroupEnd", Vec::new(), Ty::Unit)?,
            start_movable_group: function(
                member,
                "startMovableGroup",
                vec![Ty::Int, nullable_any()],
                Ty::Unit,
            )?,
            end_movable_group: function(member, "endMovableGroup", Vec::new(), Ty::Unit)?,
            start_replace_group: function(member, "startReplaceGroup", vec![Ty::Int], Ty::Unit)?,
            end_replace_group: function(member, "endReplaceGroup", Vec::new(), Ty::Unit)?,
            start_defaults: function(member, "startDefaults", Vec::new(), Ty::Unit)?,
            end_defaults: function(member, "endDefaults", Vec::new(), Ty::Unit)?,
            defaults_invalid: function(
                RuntimeDeclaration::MemberGetter(type_name(COMPOSER)),
                "defaultsInvalid",
                Vec::new(),
                Ty::Boolean,
            )?,
            update_scope: function(
                RuntimeDeclaration::Member(type_name(SCOPE_UPDATE_SCOPE)),
                "updateScope",
                vec![composable_lambda()],
                Ty::Unit,
            )?,
            source_information: function(
                package,
                "sourceInformation",
                vec![composer, Ty::String],
                Ty::Unit,
            )?,
            source_information_marker_start: function(
                package,
                "sourceInformationMarkerStart",
                vec![composer, Ty::Int, Ty::String],
                Ty::Unit,
            )?,
            source_information_marker_end: function(
                package,
                "sourceInformationMarkerEnd",
                vec![composer],
                Ty::Unit,
            )?,
            is_trace_in_progress: function(package, "isTraceInProgress", Vec::new(), Ty::Boolean)?,
            trace_event_start: function(
                package,
                "traceEventStart",
                vec![Ty::Int, Ty::Int, Ty::Int, Ty::String],
                Ty::Unit,
            )?,
            trace_event_end: function(package, "traceEventEnd", Vec::new(), Ty::Unit)?,
            update_changed_flags: function(package, "updateChangedFlags", vec![Ty::Int], Ty::Int)?,
            changed: std::iter::once(nullable_any())
                .chain(PRIMITIVES)
                .map(|compared| {
                    function(member, "changed", vec![compared], Ty::Boolean)
                        .map(|bound| (compared, bound))
                })
                .collect::<Result<_, _>>()?,
            changed_instance: function(
                member,
                "changedInstance",
                vec![nullable_any()],
                Ty::Boolean,
            )?,
            composable_lambda_instance: function(
                RuntimeDeclaration::Package(type_name(INTERNAL)),
                "composableLambdaInstance",
                vec![Ty::Int, Ty::Boolean, Ty::obj("kotlin/Any")],
                Ty::obj(COMPOSABLE_LAMBDA),
            )?,
            // Itself composable: compiled with the transform's `$composer` and `$changed`.
            remember_composable_lambda: runtime.function(&RuntimeFunction {
                declaration: RuntimeDeclaration::Package(type_name(INTERNAL)),
                name: "rememberComposableLambda",
                params: vec![Ty::Int, Ty::Boolean, Ty::obj("kotlin/Any")],
                ret: Ty::obj(COMPOSABLE_LAMBDA),
                appended: vec![Ty::nullable(composer), Ty::Int],
            })?,
            remember: runtime.function(&RuntimeFunction {
                declaration: package,
                name: "remember",
                params: vec![Ty::fun(Vec::new(), type_variable())],
                ret: type_variable(),
                appended: vec![Ty::nullable(composer), Ty::Int],
            })?,
            cache: runtime.function(&RuntimeFunction {
                declaration: RuntimeDeclaration::PackageExtension(type_name(RUNTIME)),
                name: "cache",
                params: vec![composer, Ty::Boolean, Ty::fun(Vec::new(), type_variable())],
                ret: type_variable(),
                appended: Vec::new(),
            })?,
        })
    }

    /// The `changed` overload kotlinc's `irChanged` calls for a value of the stable type `ty`: the
    /// primitive one that type has, or the one taking `Any?`.
    pub(super) fn changed_for(&self, ty: Ty) -> &BoundRuntimeFunction {
        let compared = if PRIMITIVES.contains(&ty) {
            ty
        } else {
            nullable_any()
        };
        &self
            .changed
            .iter()
            .find(|(declared, _)| *declared == compared)
            .expect("every compared type has a bound `changed` overload")
            .1
    }
}

/// The `T` of the generic runtime functions `remember` and `cache`.
fn type_variable() -> Ty {
    Ty::ty_param("T", nullable_any())
}

fn nullable_any() -> Ty {
    Ty::nullable(Ty::obj("kotlin/Any"))
}

/// The primitive types `Composer.changed` has an overload for, beside its `Any?` one.
pub(super) const PRIMITIVES: [Ty; 8] = [
    Ty::Boolean,
    Ty::Char,
    Ty::Byte,
    Ty::Short,
    Ty::Int,
    Ty::Float,
    Ty::Long,
    Ty::Double,
];

/// A call of the selected runtime function `function` on `receiver`, or of a top-level one.
pub(super) fn call(
    ir: &mut IrFile,
    function: &BoundRuntimeFunction,
    receiver: Option<ExprId>,
    args: Vec<ExprId>,
) -> ExprId {
    // A source call of an extension checks the values it passes: its receiver is the call's
    // receiver operand, not one of the checked parameters.
    let mut params = function.params.clone();
    if let Some(receiver) = function.extension_receiver_position {
        params.remove(receiver as usize);
    }
    let call = ir.add_expr(IrExpr::Call {
        callee: Box::new(Callee::External {
            delegated_forwarder: None,
            target: function.target,
            default_provider: None,
            params,
            ret: function.ret,
            substitutions: Vec::new(),
            defaults: Vec::new(),
            extension_receiver_parameter: None,
            operator: None,
        }),
        dispatch_receiver: receiver,
        args,
    });
    ir.set_logical_type(call, function.ret);
    call
}

/// `@ComposableTarget(applier)`, the concrete applier a function's own calls need.
pub(super) fn composable_target(applier: &str) -> RetainedAnnotation {
    RetainedAnnotation {
        retention: AnnoRetention::Binary,
        annotation: AppliedAnnotation {
            written_order: None,
            internal: type_name(COMPOSABLE_TARGET),
            values: vec![(
                "applier".to_string(),
                AnnoValue::Const(IrConst::String(applier.into())),
            )],
        },
        facts: Default::default(),
    }
}

/// `@ComposableInferredTarget(scheme)`, the applier scheme inferred for a function's lambdas.
pub(super) fn composable_inferred_target(scheme: &str) -> RetainedAnnotation {
    RetainedAnnotation {
        retention: AnnoRetention::Binary,
        annotation: AppliedAnnotation {
            written_order: None,
            internal: type_name(COMPOSABLE_INFERRED_TARGET),
            values: vec![(
                "scheme".to_string(),
                AnnoValue::Const(IrConst::String(scheme.into())),
            )],
        },
        facts: Default::default(),
    }
}

/// `@Composable`, binary-retained like the runtime declares it, which the function a composable
/// lambda is lowered to carries.
pub(super) fn composable() -> RetainedAnnotation {
    RetainedAnnotation {
        retention: AnnoRetention::Binary,
        annotation: AppliedAnnotation {
            written_order: None,
            internal: type_name(super::COMPOSABLE),
            values: Vec::new(),
        },
        facts: Default::default(),
    }
}

/// `@FunctionKeyMeta(key = …, startOffset = …, endOffset = …)`, binary-retained like the runtime
/// declares it.
pub(super) fn function_key_meta(key: i32, (start, end): (i32, i32)) -> RetainedAnnotation {
    RetainedAnnotation {
        retention: AnnoRetention::Binary,
        annotation: AppliedAnnotation {
            written_order: None,
            internal: type_name(FUNCTION_KEY_META),
            values: vec![
                ("key".to_string(), AnnoValue::Const(IrConst::Int(key))),
                (
                    "startOffset".to_string(),
                    AnnoValue::Const(IrConst::Int(start)),
                ),
                ("endOffset".to_string(), AnnoValue::Const(IrConst::Int(end))),
            ],
        },
        facts: Default::default(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generated_runtime_calls_publish_their_bound_results() {
        let mut ir = IrFile::default();
        let receiver = ir.add_expr(IrExpr::GetValue(0));
        ir.set_logical_type(receiver, composer());
        let key = ir.add_expr(IrExpr::Const(IrConst::Int(17)));
        let scope = Ty::nullable(Ty::obj(SCOPE_UPDATE_SCOPE));

        for (index, (receiver, args, params, result)) in [
            (Some(receiver), vec![key], vec![Ty::Int], composer()),
            (Some(receiver), Vec::new(), Vec::new(), scope),
            (None, vec![key], vec![Ty::Int], Ty::Int),
        ]
        .into_iter()
        .enumerate()
        {
            let function = BoundRuntimeFunction {
                target: crate::ir::ExternalCallableId::from_raw(index as u32),
                type_parameters: Vec::new(),
                params,
                ret: result,
                extension_receiver_position: None,
            };
            let expression = call(&mut ir, &function, receiver, args.clone());
            assert_eq!(ir.checked_type(expression), Some(result));
            let IrExpr::Call {
                callee,
                dispatch_receiver,
                args: actual_args,
            } = ir.expr(expression)
            else {
                panic!("a generated runtime call");
            };
            assert_eq!((*dispatch_receiver, actual_args), (receiver, &args));
            let Callee::External {
                target,
                params,
                ret,
                ..
            } = &**callee
            else {
                panic!("a call to the bound runtime declaration");
            };
            assert_eq!(
                (*target, params, *ret),
                (function.target, &function.params, result)
            );
        }
    }

    /// kotlinc's `$composer.cache(false, calculation)`: `cache` is a top-level extension of
    /// `Composer`, so its declared parameters lead with the receiver, which a source call of an
    /// extension passes as its receiver operand and does not check among its parameters.
    #[test]
    fn a_generated_call_of_a_bound_extension_checks_only_the_values_it_passes() {
        let mut ir = IrFile::default();
        let receiver = ir.add_expr(IrExpr::GetValue(0));
        ir.set_logical_type(receiver, composer());
        let invalid = ir.add_expr(IrExpr::Const(IrConst::Boolean(false)));
        let function = BoundRuntimeFunction {
            target: crate::ir::ExternalCallableId::from_raw(0),
            type_parameters: Vec::new(),
            params: vec![composer(), Ty::Boolean],
            ret: Ty::Int,
            extension_receiver_position: Some(0),
        };
        let expression = call(&mut ir, &function, Some(receiver), vec![invalid]);
        let IrExpr::Call { callee, .. } = ir.expr(expression) else {
            panic!("a generated runtime call");
        };
        let Callee::External {
            params,
            extension_receiver_parameter,
            ..
        } = &**callee
        else {
            panic!("a call to the bound runtime declaration");
        };
        assert_eq!(
            (params.as_slice(), *extension_receiver_parameter),
            (&[Ty::Boolean][..], None)
        );
    }
}
