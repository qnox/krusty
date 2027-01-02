//! JVM realization of Kotlin non-null parameter contracts.
//!
//! Checked FIR/common IR retain semantic parameter types and source names. Whether those contracts
//! become `Intrinsics.checkNotNullParameter` calls is a JVM backend choice, made here before type
//! erasure. Value-class lowering may subsequently remove a guard when the selected carrier is a
//! primitive. No frontend phase records an intrinsic name or makes a JVM representation decision.

use krusty::fx_hash::HashSet;
use krusty::ir::{FunId, IrFile, IrLambdaForm, IrParameterProvenance, IrParameterRole};
use krusty::types::{Ty, TyKind};

/// kotlinc guards a parameter whose type is non-null and whose JVM type is not primitive, which
/// includes `Unit` (`kotlin.Unit`), `Nothing` (`java.lang.Void`), and type parameters whose
/// ultimate bound erases to a reference type (including `Unit` and `Nothing`, but not `Int`/`Char`).
pub(super) fn requires_reference_guard(ir: &IrFile, ty: Ty) -> bool {
    // `T & Any` keeps `T`'s boxed representation even where `T`'s bound is a primitive's nullable
    // form, so it is always a reference.
    if matches!(ty.kind(), TyKind::DefinitelyNotNull(_)) {
        return true;
    }
    if crate::declared_type_nullability::admits_null_by_some_bound(ir, ty) {
        return false;
    }
    let mut current = ty;
    let mut seen = HashSet::default();
    while let TyKind::TyParam(_, bound) | TyKind::Var(_, bound) = current.kind() {
        if !seen.insert(current) {
            return true;
        }
        current = bound;
    }
    current.is_reference() || current == Ty::Unit || current == Ty::Nothing
}

/// kotlinc's `generateNonNullAssertions` skips a private function's guards, except that a private
/// `operator` extension still guards its extension receiver (`<this>`); its value parameters stay
/// unguarded.
fn realize_private_operator_receiver(ir: &mut IrFile, function: FunId) {
    let receivers = ir
        .function_parameter_identities(function)
        .map(|identities| {
            identities
                .iter()
                .map(|identity| identity.role == IrParameterRole::ExtensionReceiver)
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    let declared_nullable = ir.declared_parameters(function).nullable.clone();
    let guarded = ir
        .functions
        .get(function as usize)
        .map(|value| {
            value
                .params
                .iter()
                .map(|&ty| requires_reference_guard(ir, ty))
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    let Some(function) = ir.functions.get_mut(function as usize) else {
        return;
    };
    function.param_checks.resize(function.params.len(), None);
    for (ordinal, check) in function.param_checks.iter_mut().enumerate() {
        if receivers.get(ordinal).copied().unwrap_or(false)
            && !declared_nullable.get(ordinal).copied().unwrap_or(false)
            && guarded[ordinal]
        {
            *check = Some(krusty::ir::IrParameterCheck::NonNull);
        }
    }
}

fn realize_function(ir: &mut IrFile, function: FunId) {
    if ir.method_visibility(function).is_private() {
        if ir.operator_fns.contains(&function) {
            realize_private_operator_receiver(ir, function);
        }
        return;
    }
    let Some(parameters) = ir
        .functions
        .get(function as usize)
        .map(|value| value.params.clone())
    else {
        return;
    };
    let declared_nullable = ir.declared_parameters(function).nullable.clone();
    // A guard quotes the parameter's name. A value parameter whose provider publishes none (a
    // Java-declared parameter of a mapped collection interface, forwarded by delegation) has no
    // spelling to quote, and a name is never invented for it.
    let unnamed = ir
        .function_parameter_identities(function)
        .map(|identities| {
            identities
                .iter()
                .map(|identity| {
                    identity.role == IrParameterRole::Value && identity.source_name.is_none()
                })
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    let guarded = parameters
        .iter()
        .map(|&ty| requires_reference_guard(ir, ty))
        .collect::<Vec<_>>();
    let checks = &mut ir.functions[function as usize].param_checks;
    checks.resize(parameters.len(), None);
    for (ordinal, guarded) in guarded.into_iter().enumerate() {
        if checks[ordinal].is_some()
            || declared_nullable.get(ordinal).copied().unwrap_or(false)
            || unnamed.get(ordinal).copied().unwrap_or(false)
            || !guarded
        {
            continue;
        }
        checks[ordinal] = Some(krusty::ir::IrParameterCheck::NonNull);
    }
}

/// kotlinc's `generateNonNullAssertions` skips a private function unless it is the local function
/// of a lambda literal (`LOCAL_FUNCTION_FOR_LAMBDA`): that one guards its own receiver, the
/// context receivers, context parameters (named or anonymous), and value parameters — a bare `_`
/// or destructuring pattern included — but not the values it captures or the ones a compiler
/// plugin adds (Compose's `$composer`). Kotlin 2.5 applies the same contract to lifted anonymous
/// functions used by invokedynamic. A suspend lambda's class handles its own resumption arguments.
fn realize_lambda(ir: &mut IrFile, function: FunId) {
    if ir.suspend_funs.contains(&function) {
        return;
    }
    let Some(identities) = ir.function_parameter_identities(function) else {
        return;
    };
    let guarded = identities
        .iter()
        .map(|identity| match identity.role {
            IrParameterRole::ExtensionReceiver
            | IrParameterRole::ContextReceiver { .. }
            | IrParameterRole::AnonymousContextParameter { .. }
            | IrParameterRole::UnusedValue
            | IrParameterRole::DestructuredValue => true,
            // The role decides the guard; the source name is only the message it quotes.
            IrParameterRole::Value | IrParameterRole::ContextValue => {
                assert!(
                    identity.source_name.is_some(),
                    "a lambda's declared value or context parameter carries its source identity"
                );
                identity.provenance == IrParameterProvenance::SourceDeclared
            }
            _ => false,
        })
        .collect::<Vec<_>>();
    let guarded = ir.functions[function as usize]
        .params
        .iter()
        .zip(guarded)
        .map(|(&ty, guarded)| guarded && requires_reference_guard(ir, ty))
        .collect::<Vec<_>>();
    let lambda = &mut ir.functions[function as usize];
    lambda.param_checks.resize(lambda.params.len(), None);
    for (check, guarded) in lambda.param_checks.iter_mut().zip(guarded) {
        if guarded {
            *check = Some(krusty::ir::IrParameterCheck::NonNull);
        }
    }
}

pub(super) fn realize(ir: &mut IrFile) {
    let guards_anonymous_indy = !ir
        .reference
        .has(krusty::kotlin_version::Quirk::JvmAnonymousIndyFunctionSkipsParameterChecks);
    let class_invokes = if guards_anonymous_indy {
        ir.classes
            .iter()
            .filter_map(|class| class.lambda.as_ref().map(|lambda| lambda.invoke))
            .collect::<HashSet<_>>()
    } else {
        HashSet::default()
    };
    let mut lambdas = ir
        .lambda_origins
        .iter()
        .filter_map(|(&function, origin)| {
            (origin.form == IrLambdaForm::Literal
                || guards_anonymous_indy
                    && !class_invokes.contains(&function)
                    && !ir.inline_only_fns.contains(&function))
            .then_some(function)
        })
        .collect::<Vec<_>>();
    lambdas.sort_unstable();
    for function in lambdas {
        realize_lambda(ir, function);
    }
    let mut functions = ir
        .checked_callable_functions
        .values()
        .copied()
        .collect::<HashSet<_>>();
    functions.extend(
        ir.operator_fns
            .iter()
            .copied()
            .filter(|function| ir.lifted_functions.contains_key(function)),
    );
    // Property accessors are source declarations materialized after ordinary callable lowering.
    // Consume their exact common-IR identity edges rather than recovering accessor shape from a
    // JVM method name. This also covers context and extension-receiver parameters.
    for layout in ir.local_property_layouts.values() {
        let (getter, setter) = match layout {
            krusty::ir::IrLocalPropertyLayout::TopLevelStorage { getter, setter, .. }
            | krusty::ir::IrLocalPropertyLayout::Member { getter, setter, .. } => {
                (*getter, *setter)
            }
            krusty::ir::IrLocalPropertyLayout::TopLevelAccessor { getter, setter, .. }
            | krusty::ir::IrLocalPropertyLayout::MemberExtension { getter, setter, .. } => {
                (Some(*getter), *setter)
            }
        };
        functions.extend(getter);
        functions.extend(setter);
    }
    // Interface-delegation forwarders are compiler-generated but public, and kotlinc checks their
    // parameters like any source override's. Their exact identities are the override edges they
    // publish.
    for edges in ir.function_overrides.values() {
        functions.extend(edges.iter().filter_map(|edge| edge.implementation_function));
    }
    for edges in ir.property_overrides.values() {
        for edge in edges {
            functions.extend(edge.implementation_getter);
            functions.extend(edge.implementation_setter);
        }
    }
    for function in functions {
        realize_function(ir, function);
    }

    // A sealed class's constructor is private in the class file and unguarded, except one kotlinc
    // hides for taking a value class: that keeps its declared visibility when the guards are chosen.
    let hidden_for_value_class = ir
        .classes
        .iter()
        .map(|class| {
            crate::value_classes::member_signature_is_mangled(
                ir,
                class.ctor_args.iter().map(|parameter| &parameter.ty),
                &Ty::Unit,
            )
        })
        .collect::<Vec<_>>();
    let guarded_constructor_parameters = ir
        .classes
        .iter()
        .map(|class| {
            class
                .ctor_args
                .iter()
                .map(|parameter| {
                    parameter
                        .declared_ty
                        .is_some_and(|declared| requires_reference_guard(ir, declared))
                })
                .collect::<Vec<_>>()
        })
        .collect::<Vec<_>>();
    for ((class, hidden), guarded) in ir
        .classes
        .iter_mut()
        .zip(hidden_for_value_class)
        .zip(guarded_constructor_parameters)
    {
        // kotlinc guards no private function's parameters.
        let private = ir.ctor_visibilities.get(&class.fq_name_id())
            == Some(&krusty::types::Visibility::Private);
        if !class.is_source_declared || (class.is_sealed && !hidden) || private {
            continue;
        }
        let assertion_names = crate::parameter_names::constructor_assertions(&class.ctor_args);
        for ((parameter, assertion_name), guarded) in
            class.ctor_args.iter_mut().zip(assertion_names).zip(guarded)
        {
            if parameter.check.is_none() && guarded {
                parameter.check = assertion_name;
            }
        }
    }
    realize_secondary_constructors(ir);
}

/// kotlinc guards a declared secondary constructor's non-null reference parameters like a
/// function's, unless no source caller outside the class can reach it: a private one, an enum's, a
/// sealed class's that takes no value class (private in the class file) and one the compiler generated. A value class's
/// secondary constructor becomes a static `constructor-impl` carrying these contracts, and one
/// taking a value class is hidden behind a marker overload in the class file while keeping its
/// declared visibility; value-class lowering keeps the contracts its carriers admit.
fn realize_secondary_constructors(ir: &mut IrFile) {
    let generated = ir
        .classes
        .iter()
        .map(|class| {
            (0..class.secondary_ctors.len())
                .map(|ordinal| {
                    ir.is_generated_secondary_constructor(class.fq_name_id(), ordinal as u32)
                })
                .collect::<Vec<_>>()
        })
        .collect::<Vec<_>>();
    let hidden_for_value_class = ir
        .classes
        .iter()
        .map(|class| {
            class
                .secondary_ctors
                .iter()
                .map(|constructor| {
                    crate::value_classes::member_signature_is_mangled(
                        ir,
                        &constructor.params,
                        &Ty::Unit,
                    )
                })
                .collect::<Vec<_>>()
        })
        .collect::<Vec<_>>();
    let guarded = ir
        .classes
        .iter()
        .map(|class| {
            class
                .secondary_ctors
                .iter()
                .map(|constructor| {
                    constructor
                        .named_params
                        .iter()
                        .map(|&(_, ty)| {
                            requires_reference_guard(ir, ty)
                                .then_some(krusty::ir::IrParameterCheck::NonNull)
                        })
                        .collect::<Vec<_>>()
                })
                .collect::<Vec<_>>()
        })
        .collect::<Vec<_>>();
    for (((class, generated), hidden), guarded) in ir
        .classes
        .iter_mut()
        .zip(generated)
        .zip(hidden_for_value_class)
        .zip(guarded)
    {
        if !class.is_source_declared || class.is_enum {
            continue;
        }
        for (((constructor, generated), hidden), checks) in class
            .secondary_ctors
            .iter_mut()
            .zip(generated)
            .zip(hidden)
            .zip(guarded)
        {
            if generated
                || (class.is_sealed && !hidden)
                || constructor.synthetic
                || constructor.metadata_visibility == Some(krusty::types::Visibility::Private)
            {
                continue;
            }
            constructor.param_checks = checks;
        }
    }
}

/// kotlinc guards no parameter of a method declared on a coroutine state-machine class
/// (`generateNonNullAssertions` skips a parent of origin `SUSPEND_LAMBDA` or
/// `CONTINUATION_CLASS`). That includes the implementation of a lambda literal written in a
/// suspend lambda's body: its `invokedynamic` handle names a private method of the suspend
/// lambda's class, so it keeps no receiver or value-parameter guard there, although the same
/// lambda placed on a facade or an ordinary class guards them. Placement is physical, so this runs
/// once lambda implementations have been reparented onto the class that emits them.
pub(super) fn drop_in_coroutine_classes(ir: &mut IrFile) {
    let methods = ir
        .classes
        .iter()
        .filter(|class| super::coroutine_classes::is_coroutine_state_machine(class))
        .flat_map(|class| class.methods.iter().copied())
        .collect::<Vec<_>>();
    for method in methods {
        if let Some(function) = ir.functions.get_mut(method as usize) {
            function.param_checks.fill(None);
        }
    }
}

/// Drop every `Intrinsics.checkNotNullParameter` guard the lowering recorded.
///
/// `-Xno-param-assertions` removes the parameter null checks kotlinc emits at the entry of every
/// function reachable from Java. Applied to the IR rather than at the emission site on purpose: the
/// guards are also what the `LineNumberTable` and `LocalVariableTable` start offsets are computed
/// from, so suppressing them at one site and not the other would emit debug tables pointing into the
/// middle of the method.
pub(super) fn strip(ir: &mut IrFile) {
    for function in &mut ir.functions {
        function.param_checks.fill(None);
    }
    for class in &mut ir.classes {
        for parameter in &mut class.ctor_args {
            parameter.check = None;
        }
        for constructor in &mut class.secondary_ctors {
            constructor.param_checks.clear();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{realize, requires_reference_guard};
    use krusty::ir::{
        FnParamInfo, IrCapturedDeclaration, IrCapturingCallable, IrExpr, IrFile, IrFunction,
        IrLambdaForm, IrLambdaOrigin, IrParameterCheck, IrParameterIdentity, IrValueCapture,
    };
    use krusty::kotlin_version::{KotlinVersion, ReferenceProfile};
    use krusty::types::Ty;

    fn add_lambda(
        ir: &mut IrFile,
        form: IrLambdaForm,
        params: Vec<Ty>,
        identities: Vec<IrParameterIdentity>,
    ) -> u32 {
        let body = ir.add_expr(IrExpr::UnitInstance);
        let fid = ir.add_fun(IrFunction {
            name: "box$lambda$0".to_string(),
            params,
            ret: Ty::Unit,
            body: Some(body),
            is_static: true,
            dispatch_receiver: None,
            param_checks: Vec::new(),
        });
        ir.facts_mut(fid).params = Some(FnParamInfo::identities(identities));
        ir.lambda_origins.insert(
            fid,
            IrLambdaOrigin {
                identity: 0,
                lexical_owner: None,
                enclosing_name: "box".to_string(),
                binding_name: None,
                ordinal: 0,
                implementation_name: "box".to_string(),
                implementation_ordinal: 0,
                receiver_parameter: None,
                label: None,
                form,
                explicit_suspend: false,
                restricted_receiver: false,
                enhanced_result: false,
                result_spelling: Default::default(),
                class_provenance: None,
                deep_copy: false,
            },
        );
        fid
    }

    #[test]
    fn type_parameter_guards_non_null_reference_and_unit_bounds_but_not_primitives() {
        let ir = IrFile::default();
        assert!(requires_reference_guard(&ir, Ty::ty_param("R", Ty::Unit)));
        assert!(requires_reference_guard(
            &ir,
            Ty::ty_param("R", Ty::Nothing)
        ));
        assert!(requires_reference_guard(
            &ir,
            Ty::ty_param("R", Ty::obj("kotlin/Any"))
        ));
        assert!(requires_reference_guard(
            &ir,
            Ty::ty_param("T", Ty::nullable(Ty::Int)).marked_definitely_not_null()
        ));
        assert!(!requires_reference_guard(&ir, Ty::ty_param("T", Ty::Char)));
        assert!(!requires_reference_guard(&ir, Ty::ty_param("T", Ty::Int)));
        assert!(!requires_reference_guard(
            &ir,
            Ty::ty_param("R", Ty::nullable(Ty::obj("kotlin/Any")))
        ));
    }

    #[test]
    fn lambda_and_anonymous_function_guard_context_parameters_and_receivers() {
        let params = vec![
            Ty::String,
            Ty::String,
            Ty::nullable(Ty::String),
            Ty::Int,
            Ty::String,
            Ty::String,
        ];
        let identities = vec![
            IrParameterIdentity::captured_value(
                Some("cap".to_string()),
                0,
                IrValueCapture {
                    declaration: IrCapturedDeclaration::Variable,
                    capturer: IrCapturingCallable::AnonymousFunction,
                    crossinline_parameter: None,
                },
            ),
            IrParameterIdentity::context_value("x"),
            IrParameterIdentity::context_value("opt"),
            IrParameterIdentity::context_value("n"),
            IrParameterIdentity::context_receiver(0),
            IrParameterIdentity::source("v"),
        ];

        for (version, form, expect_guards) in [
            (KotlinVersion::V2_5_0, IrLambdaForm::AnonymousFunction, true),
            (
                KotlinVersion::V2_4_21,
                IrLambdaForm::AnonymousFunction,
                false,
            ),
            (KotlinVersion::V2_4_21, IrLambdaForm::Literal, true),
        ] {
            let mut ir = IrFile::default();
            ir.reference = ReferenceProfile::of_release(version);
            let fid = add_lambda(&mut ir, form, params.clone(), identities.clone());
            realize(&mut ir);
            let expected = if expect_guards {
                vec![
                    None,
                    Some(IrParameterCheck::NonNull),
                    None,
                    None,
                    Some(IrParameterCheck::NonNull),
                    Some(IrParameterCheck::NonNull),
                ]
            } else {
                vec![]
            };
            assert_eq!(ir.functions[fid as usize].param_checks, expected);
        }
    }
}
