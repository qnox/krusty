//! A target-neutral continuation object for a suspend function whose body can suspend.

use crate::fx_hash::{HashMap, HashSet};
use crate::ir::{
    Callee, ClassId, ExprId, IrCatch, IrClass, IrCtorArg, IrCtorParameterProvenance, IrEnclosure,
    IrExpr, IrField, IrFile, IrFunction, IrFunctionOverride, IrGeneratedParameterRole,
    IrGenericSig, IrLocalClassNameProvenance, IrModuleSource, IrParameterIdentity,
    IrPropertyOverride, IrTypeParameter,
};
use crate::types::{type_name, wk, Ty, TypeName};

use super::class_storage::{plan_frame_values, realize_frame_values, ContinuationFields};
use super::label_reentry::{split_at_suspensions, ReentryDecline};
use super::value_namespace::max_value_index;

#[cfg(test)]
mod tests;

#[derive(Clone, Copy)]
struct ResumeContract {
    class: ClassId,
    runtime: crate::ir::IrCoroutineRuntime,
    machine_result_ty: Ty,
    completion_result_ty: Ty,
    any: Ty,
    completion_field: u32,
    result_field: u32,
}

/// Lower one CPS-shaped suspend body into a generated continuation class and a wrapper entry.
pub(super) fn realize(
    ir: &mut IrFile,
    function: u32,
    suspend_functions: &HashSet<u32>,
) -> Result<(), ReentryDecline> {
    let Some(body) = ir.functions[function as usize].body else {
        return Ok(());
    };
    let runtime = ir
        .coroutine_runtime
        .ok_or_else(|| ReentryDecline::unsupported_call_shape())?;
    let (source_parameters, function_result) = ir
        .suspend_declared_sigs
        .get(&function)
        .cloned()
        .ok_or_else(|| ReentryDecline::unsupported_call_shape())?;
    let mut pre_values = super::value_namespace::function_value_types(ir, function, body);
    erase_inlined_type_parameters(ir, function, &mut pre_values);
    let mut type_parameters = machine_type_parameters(ir, function);
    adopt_value_type_parameters(
        ir,
        function,
        &mut type_parameters,
        &source_parameters,
        function_result,
        &pre_values,
    );
    super::machine_normalization::normalize(
        ir,
        function,
        body,
        function_result,
        suspend_functions,
        &type_parameters,
    );
    let mut source_values = super::value_namespace::function_value_types(ir, function, body);
    erase_inlined_type_parameters(ir, function, &mut source_values);
    adopt_value_type_parameters(
        ir,
        function,
        &mut type_parameters,
        &source_parameters,
        function_result,
        &source_values,
    );
    let parameter_names = type_parameters
        .iter()
        .map(|parameter| parameter.semantic_name.clone())
        .collect::<Vec<_>>();
    let has_unowned_type_parameter = source_parameters
        .iter()
        .copied()
        .chain(std::iter::once(function_result))
        .chain(source_values.values().copied())
        .any(|ty| crate::types::ty_mentions_undeclared_param(ty, &parameter_names))
        || type_parameters.iter().any(|parameter| {
            parameter.bounds.iter().any(|(bound, _)| {
                crate::types::ty_mentions_undeclared_param(*bound, &parameter_names)
            })
        });
    if has_unowned_type_parameter {
        return Err(ReentryDecline::unsupported_call_shape());
    }
    let source_receiver = ir.functions[function as usize]
        .dispatch_receiver
        .filter(|_| !ir.functions[function as usize].is_static);
    let receiver_offset = u32::from(source_receiver.is_some());
    let has_unplanned_shared_parameter =
        ir.shared_capture_parameters
            .iter()
            .any(|(&(owner, parameter), &element)| {
                owner == function
                    && receiver_offset
                        .checked_add(parameter)
                        .and_then(|slot| source_values.get(&slot))
                        != Some(&element)
            });
    if has_unplanned_shared_parameter
        || body_contains_unplanned_shared_cell(ir, body, &source_values)
    {
        // Every shared capture parameter must have the matching semantic element type in the
        // source value namespace. Its frame field is then emitted as the existing target-owned
        // shared-cell carrier.
        return Err(ReentryDecline::unsupported_call_shape());
    }
    let receiver = source_receiver;
    let receiver_slots = u32::from(receiver.is_some());
    let completion_slot = receiver_slots + ir.functions[function as usize].params.len() as u32 - 1;
    let any = Ty::nullable(Ty::obj_name(wk::any()));
    let machine_result_ty = Ty::obj_args_name(type_name("kotlin/Result"), &[any]);
    let completion_result_ty = Ty::obj_args_name(type_name("kotlin/Result"), &[function_result]);
    let class_name = machine_name(ir, function);
    // A target whose coroutine base class takes each resumed value as an `invokeSuspend` argument
    // lets the machine inherit the resume protocol from it.
    let inherited_base = runtime
        .base
        .filter(|base| base.resume_entry_parameter.is_some() || base.inbox.is_some());
    let type_arguments = type_parameters
        .iter()
        .map(IrTypeParameter::ty)
        .collect::<Vec<_>>();
    let machine_ty = if type_arguments.is_empty() {
        Ty::obj_name(class_name)
    } else {
        Ty::obj_args_name(class_name, &type_arguments)
    };
    let class = ir.add_class(IrClass::synthetic(class_name));
    {
        let machine = &mut ir.classes[class as usize];
        machine.is_compiler_generated = true;
        machine.is_local_class = true;
        // A serialized body's machine is declared by that body, as its object literals are.
        machine.is_source_declared = true;
        machine.declaration_context = Some(crate::ir::IrClassDeclarationContext::Executable);
        machine.enclosure = Some(IrEnclosure::Function(function));
        match inherited_base {
            Some(base) => {
                // The base class implements `Continuation`: it owns `resumeWith`, `context` and
                // `intercepted()`, and hands the machine each resumed value to `invokeSuspend`.
                machine.superclass = base.class;
                machine.interfaces = Vec::<TypeName>::new().into();
                machine.supertypes = vec![Ty::obj_name(base.class)];
            }
            None => {
                machine.superclass = wk::any();
                machine.interfaces = vec![wk::continuation()].into();
                machine.supertypes = vec![Ty::obj_args_name(wk::continuation(), &[any])];
            }
        }
    }
    if !type_parameters.is_empty() {
        ir.insert_class_signature_name(
            class_name,
            IrGenericSig {
                type_params: type_parameters.clone(),
                params: Vec::new(),
                ret: None,
                supers: vec![match inherited_base {
                    Some(base) => Ty::obj_name(base.class),
                    None => Ty::obj_args_name(wk::continuation(), &[any]),
                }],
            },
        );
    }

    let frame = plan_frame_values(ir, function, body, class);
    let result_field = u32::try_from(ir.classes[class as usize].fields.len())
        .expect("a continuation frame has fewer than u32::MAX fields");
    ir.classes[class as usize]
        .fields
        .push(IrField::new("result".to_string(), machine_result_ty).with_is_private(false));
    let label_field = u32::try_from(ir.classes[class as usize].fields.len())
        .expect("a continuation frame has fewer than u32::MAX fields");
    ir.classes[class as usize]
        .fields
        .push(IrField::new("label".to_string(), Ty::Int).with_is_private(false));
    let constructor_value_count = receiver_slots + source_parameters.len() as u32 + 1;
    let completion_field = *frame
        .slots
        .get(&completion_slot)
        .ok_or_else(|| ReentryDecline::unsupported_call_shape())?;
    let storage = ContinuationFields {
        class,
        machine_ty,
        label: label_field,
        result: result_field,
        runtime,
        suspend_functions: suspend_functions.clone(),
    };
    let next_value = max_value_index(ir).saturating_add(1);
    let labels = split_at_suspensions(ir, body, suspend_functions, &storage, next_value)?;
    if labels == 0 {
        return Err(ReentryDecline::unsupported_call_shape());
    }
    realize_frame_values(ir, &frame, class, machine_ty);

    let run = ir.add_fun(IrFunction {
        name: "invokeSuspend".to_string(),
        params: Vec::new(),
        ret: any,
        body: Some(body),
        is_static: false,
        dispatch_receiver: Some(class_name),
        param_checks: Vec::new(),
    });
    ir.synthetic_methods.insert(run);
    ir.note_class_method(class, run);

    if let Some(base) = inherited_base {
        let entry = build_resume_entry(
            ir,
            class,
            runtime,
            base,
            machine_result_ty,
            any,
            result_field,
        )?;
        ir.synthetic_methods.insert(entry);
        ir.note_class_method(class, entry);
        ir.classes[class as usize].methods = vec![run, entry];
        publish_resume_entry(ir, class, entry, base, machine_result_ty, any);
    } else {
        let resume = build_resume_with(
            ir,
            ResumeContract {
                class,
                runtime,
                machine_result_ty,
                completion_result_ty,
                any,
                completion_field,
                result_field,
            },
        )?;
        ir.synthetic_methods.insert(resume);
        ir.note_class_method(class, resume);
        let context = build_context_getter(ir, class, runtime, completion_field)?;
        ir.synthetic_methods.insert(context);
        ir.note_class_method(class, context);
        ir.classes[class as usize].methods = vec![run, resume, context];
        publish_resume_with(
            ir,
            class,
            resume,
            runtime.resume_with,
            runtime.resume_with_declared_parameter,
            runtime.resume_with_declared_result,
            machine_result_ty,
        );
        publish_context_override(ir, class, context, runtime);
    }

    let constructor_args = (0..constructor_value_count)
        .map(|slot| {
            let value = ir.add_expr(IrExpr::GetValue(slot));
            let value_ty = if slot == completion_slot {
                ir.functions[function as usize].params[slot as usize - receiver_slots as usize]
            } else if receiver.is_some() && slot == 0 {
                Ty::obj_name(receiver.expect("receiver slot has a receiver"))
            } else {
                source_parameters[(slot - receiver_slots) as usize]
            };
            ir.set_logical_type(value, value_ty);
            value
        })
        .collect::<Vec<_>>();
    let mut ctor_args = Vec::with_capacity(constructor_args.len());
    for slot in 0..constructor_args.len() as u32 {
        let frame_slot = slot;
        let field_index = *frame
            .slots
            .get(&frame_slot)
            .ok_or_else(|| ReentryDecline::unsupported_call_shape())?;
        let ty = if slot == completion_slot {
            ir.functions[function as usize].params[slot as usize - receiver_slots as usize]
        } else if receiver.is_some() && slot == 0 {
            Ty::obj_name(receiver.expect("receiver slot has a receiver"))
        } else {
            source_parameters[(slot - receiver_slots) as usize]
        };
        // A `Unit` parameter is a value the machine keeps like any other: its frame field is the
        // `kotlin/Unit` object, so the constructor takes that object too.
        let ty = crate::types::stored_value_ty(ty);
        ctor_args.push(IrCtorArg {
            name: None,
            context_kind: crate::types::ContextParameterKind::None,
            ty,
            declared_ty: Some(ty),
            is_field: true,
            field_index: Some(field_index),
            has_default: false,
            is_vararg: false,
            type_param: None,
            check: None,
            anonymous_super_forward: None,
            capture: None,
            // These are ordinary generated primary-constructor value parameters. They are not
            // closure-prefix roles: the shared constructor emitter stores their explicit
            // field_index values using the same field-store plan as source `val` parameters.
            provenance: IrCtorParameterProvenance::Value,
            capture_identity: None,
        });
    }
    {
        let machine = &mut ir.classes[class as usize];
        machine.constructor_prefix_count = 0;
        machine.ctor_param_count = constructor_value_count;
        machine.ctor_args = ctor_args;
    }
    if let Some(base) = inherited_base {
        // The base class receives the completion; the machine keeps its own copy as a frame value.
        let completion_ty = ir.functions[function as usize].params
            [completion_slot as usize - receiver_slots as usize];
        let completion_ref = |ir: &mut IrFile| {
            let value = ir.add_expr(IrExpr::GetValue(completion_slot + 1));
            ir.set_logical_type(value, completion_ty);
            value
        };
        let mut super_args = vec![completion_ref(ir)];
        let mut super_params = vec![Ty::nullable(Ty::obj_args_name(wk::continuation(), &[any]))];
        if base.constructor_takes_context {
            // `completion?.context`, which the base's completion-only constructor derives.
            let nullable_context = Ty::nullable(runtime.context_ty);
            let subject = completion_ref(ir);
            let null = ir.add_expr(IrExpr::Const(crate::ir::IrConst::Null));
            let absent = ir.add_expr(IrExpr::primitive_bin_op(
                crate::ir::IrBinOp::RefEq,
                subject,
                null,
            ));
            let none = ir.add_expr(IrExpr::Const(crate::ir::IrConst::Null));
            ir.set_logical_type(none, nullable_context);
            let receiver = completion_ref(ir);
            let context = ir.add_expr(IrExpr::Checked(Box::new(
                crate::ir::IrCheckedOperation::ExternalPropertyRead {
                    target: runtime.context,
                    dispatch: crate::ir::IrPropertyDispatch::Ordinary,
                    receiver: Some(receiver),
                    arguments: Vec::new(),
                    parameters: Vec::new(),
                    result: runtime.context_ty,
                    substitutions: Vec::new(),
                    source_receiver: Some(runtime.context_receiver_ty),
                },
            )));
            let derived = ir.add_expr(IrExpr::When {
                branches: vec![(Some(absent), none), (None, context)],
                origin: crate::ir::IrWhenOrigin::Synthesized,
            });
            ir.set_logical_type(derived, nullable_context);
            super_args.push(derived);
            super_params.push(nullable_context);
        }
        let machine = &mut ir.classes[class as usize];
        machine.super_args = super_args;
        machine.super_ctor_params = super_params;
        ir.external_super_constructors.insert(
            class_name,
            crate::ir::IrExternalConstructorTarget::unresolved(base.constructor),
        );
    }
    let construct = ir.add_expr(IrExpr::New {
        internal: class_name,
        args: constructor_args,
        ctor_params: None,
        declared_params: Some(
            ir.classes[class as usize]
                .ctor_args
                .iter()
                .map(|argument| argument.ty)
                .collect::<Vec<_>>()
                .into_boxed_slice(),
        ),
        ctor_desc: None,
        external_target: None,
        defaults: Box::default(),
        default_prefix_count: 0,
    });
    ir.set_logical_type(construct, machine_ty);
    let invoke = ir.add_expr(IrExpr::MethodCall {
        class,
        index: 0,
        receiver: construct,
        args: Vec::new(),
        type_arguments: Box::default(),
    });
    ir.set_logical_type(invoke, any);
    let returned = ir.add_expr(IrExpr::Return(Some(invoke)));
    let wrapper = ir.add_expr(IrExpr::Block {
        stmts: vec![returned],
        value: None,
    });
    ir.functions[function as usize].body = Some(wrapper);
    // A source function's machine is a local class of its file; a serialized body's is one of its
    // dependency file's package, named like the class `machine_name` declares.
    let package = type_name(&ir.package.as_deref().unwrap_or("").replace('.', "/"));
    let (source, segment) = match ir.source_debug.current() {
        Some(source) => (
            crate::ir::IrLocalClassNameRoot::Source(IrModuleSource { source, package }),
            format!("Continuation${}${function}", source.raw()),
        ),
        None => (
            crate::ir::IrLocalClassNameRoot::Dependency { package },
            format!("Continuation${function}"),
        ),
    };
    ir.local_class_name_provenance.insert(
        class,
        IrLocalClassNameProvenance {
            source,
            lexical_owner: None,
            segments: vec![segment].into(),
            ordinal: None,
            parents: Box::default(),
        },
    );
    Ok(())
}

fn build_context_getter(
    ir: &mut IrFile,
    class: ClassId,
    runtime: crate::ir::IrCoroutineRuntime,
    completion_field: u32,
) -> Result<u32, ReentryDecline> {
    let owner = ir.classes[class as usize].fq_name_id();
    let machine = ir.add_expr(IrExpr::GetValue(0));
    ir.set_logical_type(machine, Ty::obj_name(owner));
    let completion = ir.add_expr(IrExpr::GetField {
        receiver: machine,
        class,
        index: completion_field,
    });
    let context = ir.add_expr(IrExpr::Checked(Box::new(
        crate::ir::IrCheckedOperation::ExternalPropertyRead {
            target: runtime.context,
            dispatch: crate::ir::IrPropertyDispatch::Ordinary,
            receiver: Some(completion),
            arguments: Vec::new(),
            parameters: Vec::new(),
            result: runtime.context_ty,
            substitutions: Vec::new(),
            source_receiver: Some(runtime.context_receiver_ty),
        },
    )));
    let returned = ir.add_expr(IrExpr::Return(Some(context)));
    let function = ir.add_fun(IrFunction {
        name: "getContext".to_string(),
        params: Vec::new(),
        ret: runtime.context_ty,
        body: Some(returned),
        is_static: false,
        dispatch_receiver: Some(owner),
        param_checks: Vec::new(),
    });
    Ok(function)
}

fn publish_context_override(
    ir: &mut IrFile,
    class: ClassId,
    function: u32,
    runtime: crate::ir::IrCoroutineRuntime,
) {
    let owner = ir.classes[class as usize].fq_name_id();
    let target = crate::fir::ResolvedPropertyOverrideTarget::External(runtime.context_getter);
    ir.property_overrides
        .entry(owner)
        .or_default()
        .push(IrPropertyOverride {
            implementation: target.into(),
            implementation_getter: Some(function),
            implementation_setter: None,
            implementation_owner: owner,
            overridden: target,
            overridden_owner: wk::continuation(),
            overridden_is_interface: true,
            name: "context".to_string(),
            declared_type: runtime.context_ty,
            applied_type: runtime.context_ty,
            implementation_type: runtime.context_ty,
            declared_receiver: None,
            implementation_receiver: None,
            declared_contexts: Vec::new(),
            implementation_contexts: Vec::new(),
            declared_context_identities: Vec::new(),
            overridden_setter_value: None,
            implementation_mutable: false,
            has_kotlin_superclass_override: false,
            depth: 1,
        });
}

fn body_contains_unplanned_shared_cell(
    ir: &IrFile,
    body: ExprId,
    source_values: &HashMap<u32, Ty>,
) -> bool {
    let mut pending = vec![body];
    let mut seen = HashSet::default();
    let mut planned = HashSet::default();
    while let Some(expression) = pending.pop() {
        if !seen.insert(expression) {
            continue;
        }
        if let IrExpr::Variable {
            index,
            init: Some(initializer),
            ..
        } = ir.expr(expression)
        {
            if let Some(element) = ir.shared_cell_element(*initializer) {
                if matches!(ir.expr(*initializer), IrExpr::GetField { .. })
                    && source_values.get(index) != Some(&crate::types::stored_value_ty(element))
                {
                    return true;
                }
                planned.insert(*initializer);
            }
        }
        match ir.expr(expression) {
            IrExpr::Lambda { captures, .. } => pending.extend(captures.iter().copied()),
            _ => {
                crate::ir::for_each_child(&ir.exprs, expression, &mut |child| pending.push(child));
            }
        }
    }
    // Every fresh cell needs storage. A capture-field read can also be passed
    // directly to a holder consumer, such as a closure or `RefGet`.
    seen.into_iter().any(|expression| {
        matches!(ir.expr(expression), IrExpr::RefNew { .. }) && !planned.contains(&expression)
    })
}

/// The type parameters the frame of `function` is declared under: its dispatch class's, its own
/// signature's, the ones its lambda declares, and the ones its lambda's closure captured from the
/// callables around it. The captured parameters' declarations are published with the lambda.
fn frame_declared_type_parameters(ir: &IrFile, function: u32) -> Vec<&IrTypeParameter> {
    let mut declared = Vec::new();
    if let Some(owner) = ir
        .functions
        .get(function as usize)
        .and_then(|function| function.dispatch_receiver)
    {
        if let Some(signature) = ir.class_signature_name(owner) {
            declared.extend(signature.type_params.iter());
        }
        declared.extend(enclosing_class_type_parameters(ir, owner));
    }
    if let Some(signature) = ir.signatures.get(&function) {
        declared.extend(signature.type_params.iter());
    }
    declared.extend(
        ir.recorded_lambda_type_parameters(function)
            .into_iter()
            .flatten(),
    );
    // An inner class names the parameters of the classes around it, which it captures without
    // declaring: each is declared by the class that owns it.
    if let Some(owner) = ir
        .functions
        .get(function as usize)
        .and_then(|function| function.dispatch_receiver)
    {
        declared.extend(ir.captured_class_type_parameters(owner));
    }
    // A parameter only the lambda's captured values name is still the frame's to declare.
    declared.extend(
        ir.recorded_lambda_closure_type_parameters(function)
            .into_iter()
            .flatten(),
    );
    // A local or anonymous class declared in a generic callable keeps naming that callable's type
    // parameters, and so does the callable around the callable it is declared in.
    if let Some(owner) = ir
        .functions
        .get(function as usize)
        .and_then(|function| function.dispatch_receiver)
    {
        declared.extend(ir.enclosing_callable_type_parameters(owner));
    }
    declared
}

/// The type parameters an inner class names from the classes enclosing it: its own signature
/// declares only its own, while its members read the enclosing instance's. The class records the
/// identities it captures, and the enclosing class's signature declares each.
fn enclosing_class_type_parameters(ir: &IrFile, class: TypeName) -> Vec<&IrTypeParameter> {
    let Some(class) = ir
        .classes
        .iter()
        .find(|candidate| candidate.fq_name_id() == class)
    else {
        return Vec::new();
    };
    class
        .captured_type_params
        .iter()
        .filter_map(|captured| ir.class_type_parameter_by_identity(captured))
        .collect()
}

/// Type parameters a generated machine must carry to keep its spilled fields exact. A local
/// continuation class is its own generic declaration, so parameters captured from the source
/// callable or enclosing class become parameters of this generated class while keeping their
/// original semantic names and bounds.
pub(super) fn machine_type_parameters(ir: &IrFile, function: u32) -> Vec<IrTypeParameter> {
    let mut names = HashSet::default();
    frame_declared_type_parameters(ir, function)
        .into_iter()
        .filter_map(|parameter| {
            if !names.insert(parameter.semantic_name.clone()) {
                return None;
            }
            let mut parameter = parameter.clone();
            parameter.captured_from_enclosing = false;
            Some(parameter)
        })
        .collect()
}

/// A value an inlined body declares at a non-reified type parameter keeps that parameter as its
/// type, erased: the inline function's own parameter is declared by no frame that contains the
/// expansion. Such a value holds its erasure, the parameter's bound, so the machine stores it as
/// that bound instead of capturing a parameter nothing can supply.
fn erase_inlined_type_parameters(ir: &IrFile, function: u32, values: &mut HashMap<u32, Ty>) {
    let declared = frame_declared_type_parameters(ir, function)
        .iter()
        .map(|parameter| parameter.semantic_name.clone())
        .collect::<Vec<_>>();
    for ty in values.values_mut() {
        let mut inlined = Vec::new();
        crate::types::undeclared_type_parameters(*ty, &declared, &mut inlined);
        if inlined.is_empty() {
            continue;
        }
        let erasures = inlined
            .iter()
            .filter_map(|parameter| {
                Some((
                    parameter.ty_param_name()?.to_string(),
                    parameter.ty_param_bound()?,
                ))
            })
            .collect::<HashMap<_, _>>();
        *ty = crate::types::ty_subst_keep_unbound_closed(*ty, &erasures);
    }
}

fn adopt_value_type_parameters(
    ir: &IrFile,
    function: u32,
    type_parameters: &mut Vec<IrTypeParameter>,
    source_parameters: &[Ty],
    function_result: Ty,
    source_values: &HashMap<u32, Ty>,
) {
    let mut slots: Vec<(u32, Ty)> = source_values
        .iter()
        .map(|(&slot, &ty)| (slot, ty))
        .collect();
    slots.sort_by_key(|&(slot, _)| slot);
    adopt_captured_type_parameters(
        ir,
        function,
        type_parameters,
        source_parameters
            .iter()
            .copied()
            .chain(std::iter::once(function_result))
            .chain(slots.into_iter().map(|(_, ty)| ty)),
    );
}

/// A lambda implementation names the type parameters of the callable around it in its frame values
/// (`var listener: Listener<E>?` in a lambda of a generic inline function) without declaring them.
/// The machine is a generic class of its own, so each such parameter becomes one of its parameters,
/// keeping its identity and bounds. A bound that names yet another parameter brings that one in
/// too.
fn adopt_captured_type_parameters(
    ir: &IrFile,
    function: u32,
    type_parameters: &mut Vec<IrTypeParameter>,
    values: impl Iterator<Item = Ty>,
) {
    let mut captured = Vec::new();
    let mut declared = type_parameters
        .iter()
        .map(|parameter| parameter.semantic_name.clone())
        .collect::<Vec<_>>();
    for ty in values {
        crate::types::undeclared_type_parameters(ty, &declared, &mut captured);
    }
    let mut cursor = 0;
    while let Some(&parameter) = captured.get(cursor) {
        cursor += 1;
        let Some(name) = parameter.ty_param_name() else {
            continue;
        };
        if crate::types::declares_formal(&declared, name) {
            continue;
        }
        declared.push(name.to_string());
        let mut authoritative = frame_declared_type_parameters(ir, function)
            .into_iter()
            .find(|parameter| parameter.semantic_name == name)
            .or_else(|| ir.inline_function_type_parameter(name))
            .cloned()
            .unwrap_or_else(|| {
                panic!(
                    "a type parameter `{name}` captured by function {function} is published by none of its declarations"
                )
            });
        authoritative.captured_from_enclosing = false;
        for &(bound, _) in &authoritative.bounds {
            crate::types::undeclared_type_parameters(bound, &declared, &mut captured);
        }
        type_parameters.push(authoritative);
    }
}

/// The machine's classifier: `$Continuation$<file>$<function>` in the unit's package. A function
/// lowered from a serialized dependency body has no source file of this compilation; its machine
/// is a compiler-generated class of that support unit, unique there by the function alone.
fn machine_name(ir: &IrFile, function: u32) -> TypeName {
    let package = ir.package.as_deref().unwrap_or("").replace('.', "/");
    let segment = match ir.source_debug.current() {
        Some(source) => format!("$Continuation${}${function}", source.raw()),
        None => format!("$Continuation${function}"),
    };
    let classifier = if package.is_empty() {
        segment
    } else {
        format!("{package}/{segment}")
    };
    type_name(&classifier)
}

fn build_resume_with(ir: &mut IrFile, contract: ResumeContract) -> Result<u32, ReentryDecline> {
    let ResumeContract {
        class,
        runtime,
        machine_result_ty,
        completion_result_ty,
        any,
        completion_field,
        result_field,
    } = contract;
    let owner = ir.classes[class as usize].fq_name_id();
    let completion_ty = ir.classes[class as usize].fields[completion_field as usize].ty;
    let exception_index = 2;
    let returned_index = 3;
    let result = ir.add_expr(IrExpr::GetValue(1));
    let receiver = ir.add_expr(IrExpr::GetValue(0));
    ir.set_logical_type(receiver, Ty::obj_name(owner));
    let store = ir.add_expr(IrExpr::SetField {
        receiver,
        class,
        index: result_field,
        value: result,
    });
    let value = ir.add_expr(IrExpr::Variable {
        index: returned_index,
        ty: any,
        init: None,
        named: false,
    });
    let self_value = ir.add_expr(IrExpr::GetValue(0));
    ir.set_logical_type(self_value, Ty::obj_name(owner));
    let run_call = ir.add_expr(IrExpr::MethodCall {
        class,
        index: 0,
        receiver: self_value,
        args: Vec::new(),
        type_arguments: Box::default(),
    });
    ir.set_logical_type(run_call, any);
    let save_return = ir.add_expr(IrExpr::SetValue {
        var: returned_index,
        value: run_call,
    });
    let attempt = ir.add_expr(IrExpr::Block {
        stmts: vec![value, save_return],
        value: None,
    });
    let exception = ir.add_expr(IrExpr::GetValue(exception_index));
    let failed = failure_result(ir, runtime, completion_result_ty, exception);
    let notify_failure = notify_completion(
        ir,
        class,
        runtime.resume_with,
        completion_field,
        completion_ty,
        completion_result_ty,
        failed,
    )?;
    let return_none = ir.add_expr(IrExpr::Return(None));
    let caught = ir.add_expr(IrExpr::Block {
        stmts: vec![notify_failure, return_none],
        value: None,
    });
    let attempt = ir.add_expr(IrExpr::Try {
        body: attempt,
        catches: vec![IrCatch::generated(
            exception_index,
            type_name("kotlin/Throwable"),
            caught,
        )],
        finally: None,
        result: Ty::Unit,
    });
    ir.set_logical_type(attempt, Ty::Unit);
    let marker = ir.add_expr(IrExpr::Checked(Box::new(
        crate::ir::IrCheckedOperation::ExternalPropertyRead {
            target: runtime.suspended,
            dispatch: crate::ir::IrPropertyDispatch::Ordinary,
            receiver: None,
            arguments: Vec::new(),
            parameters: Vec::new(),
            result: any,
            substitutions: Vec::new(),
            source_receiver: None,
        },
    )));
    let value = ir.add_expr(IrExpr::GetValue(returned_index));
    let pending = ir.add_expr(IrExpr::primitive_bin_op(
        crate::ir::IrBinOp::RefEq,
        value,
        marker,
    ));
    let pending_body = ir.add_expr(IrExpr::Block {
        stmts: Vec::new(),
        value: None,
    });
    // The step completed with its erased value, which a `Result` holds as it is.
    let value = ir.add_expr(IrExpr::GetValue(returned_index));
    let success = result_holding(ir, runtime, completion_result_ty, value);
    let notified = notify_completion(
        ir,
        class,
        runtime.resume_with,
        completion_field,
        completion_ty,
        completion_result_ty,
        success,
    )?;
    let success_body = ir.add_expr(IrExpr::Block {
        stmts: vec![notified],
        value: None,
    });
    let not_pending = ir.add_expr(IrExpr::When {
        branches: vec![(Some(pending), pending_body), (None, success_body)],
        origin: crate::ir::IrWhenOrigin::Synthesized,
    });
    ir.set_logical_type(not_pending, Ty::Unit);
    let body = ir.add_expr(IrExpr::Block {
        stmts: vec![store, attempt, not_pending],
        value: None,
    });
    let resume = ir.add_fun(IrFunction {
        name: "resumeWith".to_string(),
        params: vec![machine_result_ty],
        ret: Ty::Unit,
        body: Some(body),
        is_static: false,
        dispatch_receiver: Some(owner),
        param_checks: vec![None],
    });
    ir.facts_mut(resume).params = Some(crate::ir::FnParamInfo::identities(vec![
        IrParameterIdentity::generated(IrGeneratedParameterRole::ContinuationResult, None),
    ]));
    Ok(resume)
}

/// The machine's override of the base class's `invokeSuspend(result)`: record the resumed value
/// where the step reads it, then run the step. The base's `resumeWith` owns the completion
/// protocol around it.
fn build_resume_entry(
    ir: &mut IrFile,
    class: ClassId,
    runtime: crate::ir::IrCoroutineRuntime,
    base: crate::ir::IrCoroutineBase,
    machine_result_ty: Ty,
    any: Ty,
    result_field: u32,
) -> Result<u32, ReentryDecline> {
    let owner = ir.classes[class as usize].fq_name_id();
    let receiver = ir.add_expr(IrExpr::GetValue(0));
    ir.set_logical_type(receiver, Ty::obj_name(owner));
    let mut statements = Vec::new();
    let takes_result = match base.inbox {
        // The base's `resumeWith` stored the value or the failure in its own slots.
        Some(inbox) => {
            let inbox_read = |ir: &mut IrFile, target, ty| {
                let this = ir.add_expr(IrExpr::GetValue(0));
                ir.set_logical_type(this, Ty::obj_name(owner));
                let read = ir.add_expr(IrExpr::Checked(Box::new(
                    crate::ir::IrCheckedOperation::ExternalPropertyRead {
                        target,
                        dispatch: crate::ir::IrPropertyDispatch::Ordinary,
                        receiver: Some(this),
                        arguments: Vec::new(),
                        parameters: Vec::new(),
                        result: ty,
                        substitutions: Vec::new(),
                        source_receiver: Some(Ty::obj_name(base.class)),
                    },
                )));
                ir.set_logical_type(read, ty);
                read
            };
            let failure = inbox_read(ir, inbox.exception, inbox.exception_ty);
            let absent = ir.add_expr(IrExpr::Const(crate::ir::IrConst::Null));
            let succeeded = ir.add_expr(IrExpr::primitive_bin_op(
                crate::ir::IrBinOp::RefEq,
                failure,
                absent,
            ));
            let value = inbox_read(ir, inbox.result, inbox.result_ty);
            let success = result_holding(ir, runtime, machine_result_ty, value);
            let thrown = inbox_read(ir, inbox.exception, inbox.exception_ty);
            let failure = failure_result(ir, runtime, machine_result_ty, thrown);
            let resumed = ir.add_expr(IrExpr::When {
                branches: vec![(Some(succeeded), success), (None, failure)],
                origin: crate::ir::IrWhenOrigin::Synthesized,
            });
            ir.set_logical_type(resumed, machine_result_ty);
            // The failure is consumed: a later success must not see it again.
            let this = ir.add_expr(IrExpr::GetValue(0));
            ir.set_logical_type(this, Ty::obj_name(owner));
            let cleared = ir.add_expr(IrExpr::Const(crate::ir::IrConst::Null));
            ir.set_logical_type(cleared, inbox.exception_ty);
            let clear = ir.add_expr(IrExpr::Checked(Box::new(
                crate::ir::IrCheckedOperation::ExternalPropertyWrite {
                    target: inbox.exception,
                    dispatch: crate::ir::IrPropertyDispatch::Ordinary,
                    receiver: Some(this),
                    arguments: vec![cleared],
                    parameters: vec![inbox.exception_ty],
                    result: Ty::Unit,
                    substitutions: Vec::new(),
                    source_receiver: Some(Ty::obj_name(base.class)),
                },
            )));
            ir.set_logical_type(clear, Ty::Unit);
            let store = ir.add_expr(IrExpr::SetField {
                receiver,
                class,
                index: result_field,
                value: resumed,
            });
            statements.push(store);
            statements.push(clear);
            false
        }
        None => {
            let resumed = ir.add_expr(IrExpr::GetValue(1));
            let store = ir.add_expr(IrExpr::SetField {
                receiver,
                class,
                index: result_field,
                value: resumed,
            });
            statements.push(store);
            true
        }
    };
    let step_receiver = ir.add_expr(IrExpr::GetValue(0));
    ir.set_logical_type(step_receiver, Ty::obj_name(owner));
    let step = ir.add_expr(IrExpr::MethodCall {
        class,
        index: 0,
        receiver: step_receiver,
        args: Vec::new(),
        type_arguments: Box::default(),
    });
    ir.set_logical_type(step, any);
    let returned = ir.add_expr(IrExpr::Return(Some(step)));
    statements.push(returned);
    let body = ir.add_expr(IrExpr::Block {
        stmts: statements,
        value: None,
    });
    let entry = ir.add_fun(IrFunction {
        name: base.resume_entry_name.to_string(),
        params: if takes_result {
            vec![machine_result_ty]
        } else {
            Vec::new()
        },
        ret: any,
        body: Some(body),
        is_static: false,
        dispatch_receiver: Some(owner),
        param_checks: if takes_result { vec![None] } else { Vec::new() },
    });
    if takes_result {
        ir.facts_mut(entry).params = Some(crate::ir::FnParamInfo::identities(vec![
            IrParameterIdentity::generated(IrGeneratedParameterRole::ContinuationResult, None),
        ]));
    }
    Ok(entry)
}

fn publish_resume_entry(
    ir: &mut IrFile,
    class: ClassId,
    function: u32,
    base: crate::ir::IrCoroutineBase,
    machine_result_ty: Ty,
    any: Ty,
) {
    let owner = ir.classes[class as usize].fq_name_id();
    let target = crate::fir::ResolvedFunctionOverrideTarget::External(base.resume_entry);
    let takes_result = base.resume_entry_parameter.is_some();
    let declared_parameters = base.resume_entry_parameter.into_iter().collect::<Vec<_>>();
    let applied_parameters = if takes_result {
        vec![machine_result_ty]
    } else {
        Vec::new()
    };
    let identities = if takes_result {
        vec![crate::fir::ResolvedParameterIdentity::Unnamed { ordinal: 0 }]
    } else {
        Vec::new()
    };
    ir.function_overrides
        .entry(owner)
        .or_default()
        .push(IrFunctionOverride {
            implementation: target,
            implementation_function: Some(function),
            implementation_owner: owner,
            overridden: target,
            overridden_owner: base.resume_entry_owner,
            overridden_semantic_role: None,
            collection_barrier: None,
            overridden_is_interface: false,
            name: base.resume_entry_name.to_string(),
            declared_parameters,
            declared_result: any,
            applied_parameters: applied_parameters.clone(),
            applied_result: any,
            implementation_parameters: applied_parameters,
            implementation_parameter_identities: identities.clone(),
            overridden_parameter_identities: identities,
            implementation_result: any,
            suspend: false,
            has_kotlin_superclass_override: false,
            depth: 1,
        });
}

/// `Result(createFailure(exception))`: the stdlib's inline `Result.failure`.
fn failure_result(
    ir: &mut IrFile,
    runtime: crate::ir::IrCoroutineRuntime,
    result_ty: Ty,
    exception: ExprId,
) -> ExprId {
    let failure = ir.add_expr(IrExpr::Call {
        callee: Box::new(Callee::External {
            delegated_forwarder: None,
            target: runtime.create_failure,
            default_provider: None,
            params: vec![Ty::obj_name(type_name("kotlin/Throwable"))],
            ret: Ty::obj_name(wk::any()),
            substitutions: Vec::new(),
            defaults: Vec::new(),
            extension_receiver_parameter: None,
            operator: None,
        }),
        dispatch_receiver: None,
        args: vec![exception],
    });
    ir.call_declared_ret
        .insert(failure, Ty::obj_name(wk::any()));
    result_holding(ir, runtime, result_ty, failure)
}

/// `Result(held)`, a `Result` holding a value or a failure: the stdlib's inline `Result.success`.
fn result_holding(
    ir: &mut IrFile,
    runtime: crate::ir::IrCoroutineRuntime,
    result_ty: Ty,
    held: ExprId,
) -> ExprId {
    let any = Ty::nullable(Ty::obj_name(wk::any()));
    let construction = ir.add_expr(IrExpr::New {
        internal: type_name("kotlin/Result"),
        args: vec![held],
        ctor_params: Some(vec![any]),
        declared_params: Some(Box::new([any])),
        ctor_desc: None,
        external_target: Some(runtime.result_constructor),
        defaults: Box::new([]),
        default_prefix_count: 0,
    });
    ir.set_logical_type(construction, result_ty);
    construction
}

fn notify_completion(
    ir: &mut IrFile,
    class: ClassId,
    resume_with: crate::fir::ExternalCallableId,
    completion_field: u32,
    completion_ty: Ty,
    result_ty: Ty,
    result: ExprId,
) -> Result<ExprId, ReentryDecline> {
    let machine = ir.add_expr(IrExpr::GetValue(0));
    ir.set_logical_type(
        machine,
        Ty::obj_name(ir.classes[class as usize].fq_name_id()),
    );
    let completion = ir.add_expr(IrExpr::GetField {
        receiver: machine,
        class,
        index: completion_field,
    });
    ir.set_logical_type(completion, completion_ty);
    let call = ir.add_expr(IrExpr::Call {
        callee: Box::new(Callee::External {
            delegated_forwarder: None,
            target: resume_with,
            default_provider: None,
            params: vec![result_ty],
            ret: Ty::Unit,
            substitutions: Vec::new(),
            defaults: Vec::new(),
            extension_receiver_parameter: None,
            operator: None,
        }),
        dispatch_receiver: Some(completion),
        args: vec![result],
    });
    ir.call_declared_ret.insert(call, Ty::Unit);
    Ok(call)
}

fn publish_resume_with(
    ir: &mut IrFile,
    class: ClassId,
    function: u32,
    identity: crate::fir::ExternalCallableId,
    declared_parameter: Ty,
    declared_result: Ty,
    result_ty: Ty,
) {
    let owner = ir.classes[class as usize].fq_name_id();
    let target = crate::fir::ResolvedFunctionOverrideTarget::External(identity);
    ir.function_overrides
        .entry(owner)
        .or_default()
        .push(IrFunctionOverride {
            implementation: target,
            implementation_function: Some(function),
            implementation_owner: owner,
            overridden: target,
            overridden_owner: wk::continuation(),
            overridden_semantic_role: None,
            collection_barrier: None,
            overridden_is_interface: true,
            name: "resumeWith".to_string(),
            declared_parameters: vec![declared_parameter],
            declared_result,
            applied_parameters: vec![result_ty],
            applied_result: Ty::Unit,
            implementation_parameters: vec![result_ty],
            implementation_parameter_identities: vec![
                crate::fir::ResolvedParameterIdentity::Unnamed { ordinal: 0 },
            ],
            overridden_parameter_identities: vec![crate::fir::ResolvedParameterIdentity::Unnamed {
                ordinal: 0,
            }],
            implementation_result: Ty::Unit,
            suspend: false,
            has_kotlin_superclass_override: false,
            depth: 1,
        });
}
