//! The JVM lowering of an inline extension function of an atomic, as kotlinc's
//! `AtomicfuJvmIrTransformer` lowers it.
//!
//! The receiver of `inline fun AtomicInt.advance(delta: Int): Int` has no run-time class once the
//! file's atomics are lowered, so the function is replaced by one function per representation the
//! receiver can have, each taking the receiver's handler in its place:
//!
//! ```text
//! private static synthetic inline int advance$atomicfu$ATOMIC_FIELD_UPDATER$Int(
//!     AtomicIntegerFieldUpdater handler$atomicfu, Object obj$atomicfu, int delta)
//! private static synthetic inline int advance$atomicfu$BOXED_ATOMIC$Int(
//!     AtomicInteger handler$atomicfu, int delta)
//! private static synthetic inline int advance$atomicfu$ATOMIC_ARRAY$Int(
//!     AtomicIntegerArray handler$atomicfu, int index$atomicfu, int delta)
//! ```
//!
//! An operation on the receiver becomes the handler's own (`value` reads
//! `handler$atomicfu.get(obj$atomicfu)`), and `counter.advance(2)` on an atomic property calls the
//! field-updater function with the property's updater and instance, as `slots[i].advance(2)` on an
//! atomic array's element calls the array function with the array and the index. Each function keeps the
//! declaration's visibility (a private extension's above; an `internal` one's are public on the
//! JVM). The declaration stays in the file's Kotlin metadata, as kotlinc's does, while the class
//! file only has the three functions.

use super::field_updaters::{call, operation_result, LoweredUpdater};
use super::source_facts::{
    AtomicExtension, AtomicValue, ExtensionCall, ExtensionHandler, EXTENSION_HANDLERS,
};
use super::update_functions::{Placement, UpdateFunction};
use crate::fx_hash::HashMap;
use crate::ir::{Callee, ExprId, FunId, IrExpr, IrFile, IrFunction, IrParameterIdentity};
use crate::plugins::runtime_declarations::BoundRuntimeFunction;
use crate::types::{InlineExpansionMode, InlineParameterModifier, Ty};

pub(super) fn lower(
    ir: &mut IrFile,
    extensions: &[AtomicExtension],
    calls: &[ExtensionCall],
    updaters: &[LoweredUpdater],
) {
    let mut updates = Vec::new();
    let mut forwards = Vec::new();
    let replacements = extensions
        .iter()
        .map(|extension| {
            let functions = EXTENSION_HANDLERS
                .into_iter()
                .enumerate()
                .map(|(index, handler)| {
                    specialize(ir, extension, index, handler, &mut updates, &mut forwards)
                })
                .collect::<Vec<_>>();
            // Only the specializations are compiled; the declaration keeps its metadata record.
            ir.inline_only_fns.insert(extension.function);
            functions
        })
        .collect::<Vec<_>>();
    declare_update_functions(ir, updates);
    for forward in forwards {
        let IrExpr::Call { callee, args, .. } = &mut ir.exprs[forward.expression as usize] else {
            unreachable!("a recorded forwarded extension call is a call");
        };
        let replacement = replacements[forward.callee][forward.handler];
        let type_arguments = match &mut **callee {
            Callee::Local { type_arguments, .. }
            | Callee::LocalWithDefaults { type_arguments, .. } => std::mem::take(type_arguments),
            _ => Box::default(),
        };
        **callee = Callee::Local {
            function: replacement,
            type_arguments,
        };
        args.remove(0);
        for (place, value) in std::iter::once(forward.handler_value)
            .chain(forward.selector)
            .enumerate()
        {
            args.insert(place, value);
        }
        if ir.compiled_inline_call(forward.expression).is_some() {
            ir.record_compiled_inline_call(forward.expression, replacement);
        }
    }
    for extension_call in calls {
        let updater = &updaters[extension_call.updater];
        let selector = updater.read_handler(
            ir,
            extension_call.read,
            extension_call.instance,
            extension_call.index,
        );
        let IrExpr::Call { callee, args, .. } = &mut ir.exprs[extension_call.expression as usize]
        else {
            unreachable!("a recorded atomic extension call is a call");
        };
        let handler = EXTENSION_HANDLERS
            .iter()
            .position(|&handler| handler == updater.handler)
            .expect("an atomic's handler is one an extension is specialized for");
        let replacement = replacements[extension_call.extension][handler];
        let type_arguments = match &mut **callee {
            Callee::Local { type_arguments, .. }
            | Callee::LocalWithDefaults { type_arguments, .. } => std::mem::take(type_arguments),
            _ => Box::default(),
        };
        **callee = Callee::Local {
            function: replacement,
            type_arguments,
        };
        args.insert(1, selector);
        // A call the backend inlines from a compiled body now inlines the specialization's.
        if ir.compiled_inline_call(extension_call.expression).is_some() {
            ir.record_compiled_inline_call(extension_call.expression, replacement);
        }
    }
}

/// The function `handler` makes of `extension`: a copy of its body whose receiver operations are
/// the handler's, declared after the file's own functions as kotlinc adds it.
fn specialize(
    ir: &mut IrFile,
    extension: &AtomicExtension,
    index: usize,
    handler: ExtensionHandler,
    updates: &mut Vec<UpdateOfCopy>,
    forwards: &mut Vec<ForwardOfCopy>,
) -> FunId {
    let source = extension.function;
    let declaration = ir.functions[source as usize].clone();
    let body = declaration
        .body
        .expect("a recorded atomic extension has a body");
    let name = format!(
        "{}$atomicfu${}${}",
        declaration.name,
        handler.name(),
        extension.value.jvm_suffix()
    );
    let (body, copies) = crate::ir::clone_body_into_declaration(ir, body, &declaration.name, &name);
    // The selector parameter follows the handler, so every later value moves one place.
    let selector = handler.selector();
    let shift = u32::from(selector.is_some());
    // kotlinc's copy reads each declared value parameter through a new reference at the
    // parameter's own declaration line, in an inlined lambda that captures it too. It builds every
    // return of the copy without offsets.
    let position = ir.function_position(source);
    let declared = declaration.params.len() as u32;
    for (value, copy) in parameter_value_reads(ir, body, 1..declared) {
        let line = position
            .parameter_lines
            .get(value as usize - 1)
            .copied()
            .or(position.header_line());
        if let Some(line) = line {
            ir.clear_position(copy);
            ir.set_source_line(copy, line);
            ir.set_start_line_if_absent(copy, line);
            ir.set_end_line_if_absent(copy, line);
        }
    }
    for copy in crate::ir::value_namespace_expressions(ir, body) {
        if matches!(ir.exprs[copy as usize], IrExpr::Return(_)) {
            ir.clear_implicit_return_end_line(copy);
            ir.clear_fallthrough_return_line(copy);
            ir.clear_position(copy);
            ir.take_statement_line(copy);
        }
    }
    crate::ir::shift_value_indices(ir, body, 1, shift);
    let mut threaded = HashMap::default();
    for operation in &extension.operations {
        let expression = copies[&operation.expression];
        // kotlinc reads the handler and the selector without offsets, and builds the handler's
        // call at the operation's, so the call's line is marked at its instruction.
        let (handler_value, selected) = reads(
            ir,
            copies[&operation.receiver],
            &operation.lambdas,
            &copies,
            selector,
            &mut threaded,
        );
        let arguments = selected
            .into_iter()
            .chain(operation.arguments.iter().map(|argument| copies[argument]))
            .collect();
        let function = &operation.functions[index];
        let mut lowered = call(ir, function, Some(handler_value), arguments);
        ir.copy_position(expression, lowered);
        lowered = operation_result(ir, lowered, function, extension.value);
        ir.copy_position(expression, lowered);
        replace(ir, expression, lowered);
    }
    for update in &extension.updates {
        let (handler_value, selected) = reads(
            ir,
            copies[&update.receiver],
            &update.lambdas,
            &copies,
            selector,
            &mut threaded,
        );
        updates.push(UpdateOfCopy {
            function: update.function,
            value: extension.value,
            handler,
            get: update.get[index].clone(),
            compare_and_set: update.compare_and_set[index].clone(),
            expression: copies[&update.expression],
            arguments: std::iter::once(handler_value)
                .chain(selected)
                .chain([copies[&update.action]])
                .collect(),
        });
    }
    for forward in &extension.forwards {
        let (handler_value, selected) = reads(
            ir,
            copies[&forward.receiver],
            &forward.lambdas,
            &copies,
            selector,
            &mut threaded,
        );
        forwards.push(ForwardOfCopy {
            expression: copies[&forward.expression],
            callee: forward.callee,
            handler: index,
            handler_value,
            selector: selected,
        });
    }
    let handler_ty = Ty::obj_name(handler.class(extension.value));
    retype_handler_captures(ir, body, &|value| value == 0, handler_ty);
    let params = std::iter::once(handler_ty)
        .chain(selector.map(|(_, ty)| ty))
        .chain(declaration.params[1..].iter().copied())
        .collect::<Vec<_>>();
    let shape = IrFunction {
        name,
        param_checks: vec![None; params.len()],
        params,
        ret: declaration.ret,
        body: Some(body),
        is_static: true,
        dispatch_receiver: None,
    };
    let function = crate::ir::clone_class_method(ir, source, shape, &HashMap::default());
    // The copy is inlined like the declaration, and follows the file's declarations.
    ir.inline_fns.insert(function);
    ir.facts_mut(function).source_order.take();
    // Nor does the copy have a closing brace for a `Unit` body's appended return to mark.
    ir.function_position_mut(function).close_line = None;
    if let Some(signature) = ir.signatures.get_mut(&function) {
        signature.params = std::iter::once(handler_ty)
            .chain(selector.map(|(_, ty)| ty))
            .chain(signature.params.iter().skip(1).copied())
            .collect();
    }
    ir.extension_receiver_fns.remove(&function);
    // kotlinc's copy returns without the closing brace's line.
    ir.function_position_mut(function).close_line = None;
    ir.synthetic_methods.insert(function);
    if let Some(parameters) = ir.facts_mut(function).params.as_mut() {
        let declared = parameters
            .identities
            .split_off(1.min(parameters.identities.len()));
        parameters.identities =
            std::iter::once(IrParameterIdentity::producer_value("handler$atomicfu"))
                .chain(selector.map(|(name, _)| IrParameterIdentity::producer_value(name)))
                .chain(declared)
                .collect();
        // The handler and the selector take the receiver's place: plain values, no lambdas.
        let added = 1 + usize::from(selector.is_some());
        if !parameters.inline_modifiers.is_empty() {
            let declared = parameters.inline_modifiers.split_off(1);
            parameters.inline_modifiers = std::iter::repeat_n(InlineParameterModifier::None, added)
                .chain(declared)
                .collect();
        }
        if !parameters.expansion_modes.is_empty() {
            let declared = parameters.expansion_modes.split_off(1);
            parameters.expansion_modes =
                std::iter::repeat_n(InlineExpansionMode::Materialize, added)
                    .chain(declared)
                    .collect();
        }
    }
    function
}

/// The reads in `body` of a value `read` selects, and in each lambda inlined there the reads of a
/// capture that is such a read.
fn parameter_value_reads(
    ir: &IrFile,
    body: ExprId,
    values: std::ops::Range<u32>,
) -> Vec<(u32, ExprId)> {
    parameter_reads(ir, body, &|value| values.contains(&value).then_some(value))
}

fn parameter_reads(
    ir: &IrFile,
    body: ExprId,
    read: &dyn Fn(u32) -> Option<u32>,
) -> Vec<(u32, ExprId)> {
    let mut reads = Vec::new();
    for expression in crate::ir::value_namespace_expressions(ir, body) {
        match &ir.exprs[expression as usize] {
            IrExpr::GetValue(value) => {
                if let Some(parameter) = read(*value) {
                    reads.push((parameter, expression));
                }
            }
            IrExpr::Lambda {
                captures,
                inline_body: Some(inline_body),
                ..
            } => {
                let captured = captures
                    .iter()
                    .map(|&capture| match ir.exprs[capture as usize] {
                        IrExpr::GetValue(value) => read(value),
                        _ => None,
                    })
                    .collect::<Vec<_>>();
                reads.extend(parameter_reads(ir, *inline_body, &|value| {
                    captured.get(value as usize).copied().flatten()
                }));
            }
            _ => {}
        }
    }
    reads
}

/// Make `expression` evaluate `lowered`. The backend realizes a plugin's runtime calls among the
/// expressions the plugin adds, so the operation becomes a block whose value is the new call.
fn replace(ir: &mut IrFile, expression: ExprId, lowered: ExprId) {
    if let Some(line) = ir.statement_line(expression) {
        ir.set_statement_line(lowered, line);
    }
    ir.exprs[expression as usize] = IrExpr::Block {
        stmts: vec![],
        value: Some(lowered),
    };
}

/// A call a specialization makes of another extension's specialization for the same handler,
/// passing its own handler and selector.
pub(super) struct ForwardOfCopy {
    expression: ExprId,
    callee: usize,
    handler: usize,
    handler_value: ExprId,
    selector: Option<ExprId>,
}

/// An update function a specialization applies to its handler: the call is made of the function
/// kotlinc declares for it once its specializations are.
pub(super) struct UpdateOfCopy {
    function: UpdateFunction,
    value: AtomicValue,
    handler: ExtensionHandler,
    get: BoundRuntimeFunction,
    compare_and_set: BoundRuntimeFunction,
    /// The copy's call of the atomicfu update function, which becomes the call of the generated one.
    expression: ExprId,
    /// The call's handler, selector and action.
    arguments: Vec<ExprId>,
}

/// Declare the update functions `updates` call, after the file's own functions and the
/// specializations as kotlinc does, each once per update function, handler and value.
fn declare_update_functions(ir: &mut IrFile, updates: Vec<UpdateOfCopy>) {
    let mut declared =
        HashMap::<(UpdateFunction, ExtensionHandler, &'static str), FunId>::default();
    for update in updates {
        let key = (update.function, update.handler, update.value.jvm_suffix());
        let function = match declared.get(&key) {
            Some(&function) => function,
            None => {
                let shape = super::update_functions::shape(
                    ir,
                    update.function,
                    update.value,
                    update.handler,
                    &update.get,
                    &update.compare_and_set,
                    Placement::File,
                );
                let function = ir.add_fun(IrFunction {
                    name: shape.name.clone(),
                    param_checks: vec![None; shape.params.len()],
                    params: shape.params.clone(),
                    ret: shape.ret,
                    body: Some(shape.body),
                    is_static: true,
                    dispatch_receiver: None,
                });
                ir.synthetic_methods.insert(function);
                shape.declare(ir, function);
                declared.insert(key, function);
                function
            }
        };
        ir.exprs[update.expression as usize] = IrExpr::Call {
            callee: Box::new(Callee::local(function)),
            dispatch_receiver: None,
            args: update.arguments,
        };
        ir.call_declared_params.insert(
            update.expression,
            ir.functions[function as usize]
                .params
                .clone()
                .into_boxed_slice(),
        );
        ir.call_declared_ret
            .insert(update.expression, ir.functions[function as usize].ret);
        ir.record_compiled_inline_call(update.expression, function);
    }
}

/// The handler and the selector an operation of a specialization reads: the specialization's own
/// parameters, or in a lambda the captures of them. The selector a lambda reads is a capture
/// added after its other captures, and each lambda between the body and the operation passes it on.
fn reads(
    ir: &mut IrFile,
    receiver: ExprId,
    lambdas: &[ExprId],
    copies: &HashMap<ExprId, ExprId>,
    selector: Option<(&'static str, Ty)>,
    threaded: &mut HashMap<ExprId, u32>,
) -> (ExprId, Option<ExprId>) {
    let handler = match (lambdas.is_empty(), &ir.exprs[receiver as usize]) {
        (false, &IrExpr::GetValue(capture)) => capture,
        _ => 0,
    };
    let handler = ir.add_expr(IrExpr::GetValue(handler));
    ir.clear_position(handler);
    let Some((name, ty)) = selector else {
        return (handler, None);
    };
    let mut selected = ir.add_expr(IrExpr::GetValue(1));
    ir.clear_position(selected);
    for lambda in lambdas.iter().map(|lambda| copies[lambda]) {
        let slot = *threaded
            .entry(lambda)
            .or_insert_with(|| capture_selector(ir, lambda, selected, name, ty));
        selected = ir.add_expr(IrExpr::GetValue(slot));
        ir.clear_position(selected);
    }
    (handler, Some(selected))
}

/// Make `lambda` capture `value` after its other captures, and answer the value it is read as in
/// the lambda's own body, where the captures precede its parameters and its locals.
fn capture_selector(ir: &mut IrFile, lambda: ExprId, value: ExprId, name: &str, ty: Ty) -> u32 {
    let IrExpr::Lambda {
        impl_fn,
        captures,
        inline_body,
        ..
    } = &ir.exprs[lambda as usize]
    else {
        unreachable!("a lambda of an atomic extension is a lambda");
    };
    let (impl_fn, inline_body) = (*impl_fn, *inline_body);
    let slot = captures.len() as u32;
    for body in inline_body
        .into_iter()
        .chain(ir.functions[impl_fn as usize].body)
    {
        crate::ir::shift_value_indices(ir, body, slot, 1);
    }
    if let IrExpr::Lambda { captures, .. } = &mut ir.exprs[lambda as usize] {
        captures.push(value);
    }
    let implementation = &mut ir.functions[impl_fn as usize];
    implementation.params.insert(slot as usize, ty);
    if implementation.param_checks.len() >= slot as usize {
        implementation.param_checks.insert(slot as usize, None);
    }
    if let Some(parameters) = ir.facts_mut(impl_fn).params.as_mut() {
        let at = slot as usize;
        if parameters.identities.len() >= at {
            parameters
                .identities
                .insert(at, IrParameterIdentity::producer_value(name));
        }
        if parameters.inline_modifiers.len() >= at {
            parameters
                .inline_modifiers
                .insert(at, InlineParameterModifier::None);
        }
        if parameters.expansion_modes.len() >= at {
            parameters
                .expansion_modes
                .insert(at, InlineExpansionMode::Materialize);
        }
    }
    slot
}

/// Give each lambda parameter that captures the handler the handler's type, which the lambdas of
/// the extension's copy declare as the atomic the receiver was.
fn retype_handler_captures(
    ir: &mut IrFile,
    root: ExprId,
    is_handler: &dyn Fn(u32) -> bool,
    handler_ty: Ty,
) {
    for expression in crate::ir::value_namespace_expressions(ir, root) {
        let IrExpr::Lambda {
            impl_fn,
            captures,
            inline_body: Some(inline_body),
            ..
        } = &ir.exprs[expression as usize]
        else {
            continue;
        };
        let (impl_fn, inline_body) = (*impl_fn, *inline_body);
        let flags = captures
            .iter()
            .map(|&capture| matches!(ir.exprs[capture as usize], IrExpr::GetValue(value) if is_handler(value)))
            .collect::<Vec<_>>();
        if !flags.contains(&true) {
            continue;
        }
        for (capture, _) in flags.iter().enumerate().filter(|(_, &flag)| flag) {
            if let Some(parameter) = ir.functions[impl_fn as usize].params.get_mut(capture) {
                *parameter = handler_ty;
            }
        }
        retype_handler_captures(
            ir,
            inline_body,
            &|value| flags.get(value as usize).copied().unwrap_or(false),
            handler_ty,
        );
    }
}
