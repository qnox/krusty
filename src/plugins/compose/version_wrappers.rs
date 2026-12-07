//! Compose's version overloads are generated before adding the composer frame, so the wrapper
//! forwards that frame and the omitted source parameters through the normal composable call.

use super::durable_keys::java_string_hash;
use super::source_facts::{ArgumentState, ComposableCallSite, RestartableFunction};
use crate::ir::version_overloads::{
    parameter_versions, plan, wrapper_annotations, VersionOverload, INTRODUCED_AT,
};
use crate::ir::{Callee, ExprId, FnParamInfo, IrExpr, IrFile, IrFunction, IrParameterIdentity};
use crate::metadata::id_signature::{
    callable_mangled, CallableShape, ClassScope, DeclarationContainer, Placement,
    TypeParameterShape,
};
use crate::types::{type_name, Ty, TyParamName};

pub(super) fn synthesize(
    ir: &mut IrFile,
    functions: &[RestartableFunction],
    file_name: &str,
) -> Vec<RestartableFunction> {
    let mut wrappers = Vec::new();
    for original in functions {
        let arity = original.declared_parameters().len();
        let versions = parameter_versions(ir.declared_parameters(original.function), arity);
        let versions = versions.iter().map(Option::as_deref).collect::<Vec<_>>();
        for overload in plan(&versions) {
            wrappers.push(synthesize_wrapper(ir, original, file_name, overload));
        }
    }
    wrappers
}

fn synthesize_wrapper(
    ir: &mut IrFile,
    original: &RestartableFunction,
    file_name: &str,
    overload: VersionOverload,
) -> RestartableFunction {
    let VersionOverload { version, kept } = overload;
    let original_function = ir.functions[original.function as usize].clone();
    let dispatch = u32::from(original.dispatch);
    let source_count = original.declared_parameters().len();
    let old_frame = source_count as u32 + dispatch;
    let new_frame = kept.len() as u32 + dispatch;
    let mut positions = vec![None; old_frame as usize];
    if original.dispatch {
        positions[0] = Some(0);
    }
    for (new, &old) in kept.iter().enumerate() {
        positions[old + dispatch as usize] = Some(new as u32 + dispatch);
    }
    let mut parameters = kept
        .iter()
        .map(|&index| {
            let mut parameter = original.parameters[index].clone();
            parameter.used = true;
            if let Some(default) = parameter.default.as_mut() {
                (default.value, _) = crate::ir::clone_expression_dag(ir, default.value);
                crate::ir::remap_forest_value_indices(ir, &[default.value], 0, &|old| {
                    if old >= old_frame {
                        return old - old_frame + new_frame;
                    }
                    positions[old as usize]
                        .expect("a retained default only reads values available in its version")
                });
            }
            parameter
        })
        .collect::<Vec<_>>();
    if let Some(receiver) = original.dispatch_parameter() {
        let mut receiver = receiver.clone();
        receiver.used = true;
        parameters.push(receiver);
    }
    let call = forward_call(ir, original, &positions[dispatch as usize..]);
    let statement = if original.restartable {
        call
    } else {
        ir.add_expr(IrExpr::Return(Some(call)))
    };
    let body = block(ir, statement);
    let body = if original.restartable {
        block(ir, body)
    } else {
        body
    };
    let function = ir.add_fun(IrFunction {
        name: original_function.name,
        params: kept
            .iter()
            .map(|&index| original_function.params[index])
            .collect(),
        ret: original_function.ret,
        body: Some(body),
        is_static: original_function.is_static,
        dispatch_receiver: original_function.dispatch_receiver,
        param_checks: kept
            .iter()
            .map(|&index| original_function.param_checks.get(index).copied().flatten())
            .collect(),
    });
    let visibility = ir.method_visibility(original.function);
    ir.set_method_visibility(function, visibility);
    if original.receiver {
        ir.extension_receiver_fns.insert(function);
    }
    if ir.inline_fns.contains(&original.function) {
        ir.inline_fns.insert(function);
    }
    if let Some(mut signature) = ir.signatures.get(&original.function).cloned() {
        signature.params = kept.iter().map(|&index| signature.params[index]).collect();
        ir.signatures.insert(function, signature);
    }
    if let IrExpr::MethodCall { class, .. } = ir.exprs[call as usize] {
        ir.classes[class as usize].methods.push(function);
    }
    publish_annotations(ir, original, function, &kept, version.as_deref());
    let prefix = &parameters[..kept.len()];
    let identities = kept
        .iter()
        .zip(prefix)
        .map(|(&old, parameter)| {
            ir.fn_params
                .get(&original.function)
                .and_then(|param_info| param_info.identities.get(old))
                .cloned()
                .unwrap_or_else(|| IrParameterIdentity::source(parameter.name.clone()))
        })
        .collect();
    let mut param_info = FnParamInfo::identities(identities);
    if prefix.iter().any(|parameter| parameter.default.is_some()) {
        param_info.defaults = Some(
            prefix
                .iter()
                .map(|parameter| parameter.default.map(|d| d.value))
                .collect(),
        );
    }
    ir.fn_params.insert(function, param_info);

    let mut arguments = positions[dispatch as usize..]
        .iter()
        .map(|position| {
            position.map_or(ArgumentState::Omitted, |position| {
                ArgumentState::Forwarded(position - dispatch)
            })
        })
        .collect::<Vec<_>>();
    if original.dispatch {
        arguments.push(ArgumentState::Forwarded(kept.len() as u32));
    }
    let owner = owner_name(ir, function);
    let name = &ir.functions[function as usize].name;
    let qualified = if owner.is_empty() {
        name.clone()
    } else {
        format!("{owner}.{name}")
    };
    let mut lifting = original.lifting.clone();
    lifting.1 = u32::MAX - kept.len() as u32;
    RestartableFunction {
        function,
        restartable: original.restartable,
        key: 0,
        offsets: (0, 0),
        source_information: None,
        trace: original
            .trace
            .as_ref()
            .map(|_| format!("{qualified} ({file_name}:0)")),
        key_meta: false,
        inferred_target: original.inferred_target.clone(),
        applier_target: original.applier_target.clone(),
        opening_line: 0,
        declaration_line: 0,
        closing_line: 0,
        parameters,
        receiver: original.receiver,
        dispatch: original.dispatch,
        calls: vec![ComposableCallSite {
            call,
            arguments,
            library_mask: false,
            inline_callee: false,
            value_parameters: Vec::new(),
            receiver: original.receiver,
            stability: Vec::new(),
            marker: None,
        }],
        lifting,
    }
}

fn block(ir: &mut IrFile, statement: ExprId) -> ExprId {
    ir.add_expr(IrExpr::Block {
        stmts: vec![statement],
        value: None,
    })
}

fn forward_call(
    ir: &mut IrFile,
    original: &RestartableFunction,
    indices: &[Option<u32>],
) -> ExprId {
    let args = indices
        .iter()
        .map(|slot| {
            slot.map(|slot| {
                let argument = ir.add_expr(IrExpr::GetValue(slot));
                ir.mark_positionless(argument);
                argument
            })
        })
        .collect::<Vec<_>>();
    let call = if original.dispatch {
        let (class, index) = ir
            .classes
            .iter()
            .enumerate()
            .find_map(|(class, owner)| {
                owner
                    .methods
                    .iter()
                    .position(|&function| function == original.function)
                    .map(|index| (class as u32, index as u32))
            })
            .expect("a member belongs to its class");
        let receiver = ir.add_expr(IrExpr::GetValue(0));
        ir.mark_positionless(receiver);
        IrExpr::MethodCall {
            class,
            index,
            receiver,
            args,
        }
    } else {
        IrExpr::Call {
            callee: Box::new(Callee::Local(original.function)),
            dispatch_receiver: None,
            args: args.into_iter().flatten().collect(),
        }
    };
    let call = ir.add_expr(call);
    ir.set_logical_type(call, ir.functions[original.function as usize].ret);
    ir.mark_positionless(call);
    call
}

fn publish_annotations(
    ir: &mut IrFile,
    original: &RestartableFunction,
    function: u32,
    kept: &[usize],
    version: Option<&str>,
) {
    let annotations = ir
        .function_annotations
        .get(&original.function)
        .cloned()
        .unwrap_or_default();
    ir.function_annotations
        .insert(function, wrapper_annotations(&annotations, version));
    let parameters = ir.declared_parameters(original.function);
    let mut declaration = parameters.clone();
    declaration.nullable = kept
        .iter()
        .map(|&index| parameters.is_nullable(index))
        .collect();
    declaration.no_infer = kept
        .iter()
        .map(|&index| parameters.is_no_infer(index))
        .collect();
    declaration.annotations = kept
        .iter()
        .map(|&index| {
            parameters
                .annotations_of(index)
                .map(|annotation| annotation.without(type_name(INTRODUCED_AT)))
                .unwrap_or_default()
        })
        .collect();
    *ir.declared_parameters_mut(function) = declaration;
}

fn owner_name(ir: &IrFile, function: u32) -> String {
    ir.functions[function as usize]
        .dispatch_receiver
        .map_or_else(
            || ir.package.clone().unwrap_or_default(),
            |owner| owner.render(),
        )
        .replace(['/', '$'], ".")
}

/// The fallback Compose uses when a wrapper was generated after it assigned durable keys.
pub(super) fn source_key(ir: &IrFile, wrapper: &RestartableFunction) -> i32 {
    let declaration = &ir.functions[wrapper.function as usize];
    let facts = ir.declared_parameters(wrapper.function);
    let params = declaration
        .params
        .iter()
        .enumerate()
        .map(|(index, &ty)| {
            if facts.is_nullable(index) {
                Ty::nullable(ty)
            } else {
                ty
            }
        })
        .collect::<Vec<_>>();
    let receiver = wrapper.receiver.then(|| &params[0]);
    let source_type_parameters = ir.signatures.get(&wrapper.function);
    let type_parameters = source_type_parameters
        .into_iter()
        .flat_map(|signature| {
            signature
                .type_params
                .iter()
                .map(|parameter| TypeParameterShape {
                    id: TyParamName::new(&parameter.semantic_name),
                    bounds: parameter.bounds.iter().map(|(bound, _)| bound).collect(),
                })
        })
        .collect();
    let owner = owner_name(ir, wrapper.function);
    let package = ir
        .package
        .as_deref()
        .unwrap_or_default()
        .split('/')
        .filter(|name| !name.is_empty())
        .map(str::to_owned)
        .collect::<Vec<_>>();
    let classes = wrapper
        .dispatch
        .then(|| ClassScope {
            name: owner.rsplit('.').next().expect("a member has a class name"),
            type_parameters: Vec::new(),
            expect: false,
        })
        .into_iter()
        .collect::<Vec<_>>();
    let signature = callable_mangled(
        DeclarationContainer {
            package: &package,
            classes: &classes,
            native_interop_library: false,
        },
        &CallableShape {
            name: &declaration.name,
            contexts: Vec::new(),
            receiver,
            params: params.iter().skip(usize::from(wrapper.receiver)).collect(),
            vararg: None,
            type_parameters,
            expect: false,
            placement: Placement::Ordinary,
        },
    )
    .expect("a composable version overload has a finalized callable signature");
    java_string_hash(&format!("{owner}#{signature}"))
}
