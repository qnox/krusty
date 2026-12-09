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
use super::source_facts::{AtomicExtension, ExtensionCall, ExtensionHandler, EXTENSION_HANDLERS};
use crate::fx_hash::HashMap;
use crate::ir::{Callee, ExprId, FunId, IrExpr, IrFile, IrFunction, IrParameterIdentity};
use crate::types::{InlineExpansionMode, InlineParameterModifier, Ty};

pub(super) fn lower(
    ir: &mut IrFile,
    extensions: &[AtomicExtension],
    calls: &[ExtensionCall],
    updaters: &[LoweredUpdater],
) {
    let replacements = extensions
        .iter()
        .map(|extension| {
            let functions = EXTENSION_HANDLERS
                .into_iter()
                .enumerate()
                .map(|(index, handler)| specialize(ir, extension, index, handler))
                .collect::<Vec<_>>();
            // Only the specializations are compiled; the declaration keeps its metadata record.
            ir.inline_only_fns.insert(extension.function);
            functions
        })
        .collect::<Vec<_>>();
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
        **callee = Callee::Local(replacement);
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
    // declaration's start, so a read of one maps to the declaration's line, in an inlined lambda
    // that captures it too. It builds an expression body's return without offsets.
    let header_line = ir.function_position(source).header_line();
    let declared = declaration.params.len() as u32;
    for copy in parameter_reads(ir, body, &|value| (1..declared).contains(&value)) {
        if let Some(line) = header_line {
            ir.clear_position(copy);
            ir.set_source_line(copy, line);
            ir.set_start_line_if_absent(copy, line);
            ir.set_end_line_if_absent(copy, line);
        }
    }
    for copy in crate::ir::value_namespace_expressions(ir, body) {
        if matches!(ir.exprs[copy as usize], IrExpr::Return(_))
            && ir.implicit_return_end_line(copy).is_some()
        {
            ir.clear_implicit_return_end_line(copy);
            ir.clear_position(copy);
        }
    }
    crate::ir::shift_value_indices(ir, body, 1, shift);
    for operation in &extension.operations {
        let expression = copies[&operation.expression];
        // kotlinc reads the handler and the selector without offsets, and builds the handler's
        // call at the operation's, so the call's line is marked at its instruction.
        let handler_value = ir.add_expr(IrExpr::GetValue(0));
        ir.clear_position(handler_value);
        let selected = selector.map(|_| {
            let selected = ir.add_expr(IrExpr::GetValue(1));
            ir.clear_position(selected);
            selected
        });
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
    let handler_ty = Ty::obj_name(handler.class(extension.value));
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
    if let Some(signature) = ir.signatures.get_mut(&function) {
        signature.params = std::iter::once(handler_ty)
            .chain(selector.map(|(_, ty)| ty))
            .chain(signature.params.iter().skip(1).copied())
            .collect();
    }
    ir.extension_receiver_fns.remove(&function);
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
fn parameter_reads(ir: &IrFile, body: ExprId, read: &dyn Fn(u32) -> bool) -> Vec<ExprId> {
    let mut reads = Vec::new();
    for expression in crate::ir::value_namespace_expressions(ir, body) {
        match &ir.exprs[expression as usize] {
            IrExpr::GetValue(value) if read(*value) => reads.push(expression),
            IrExpr::Lambda {
                captures,
                inline_body: Some(inline_body),
                ..
            } => {
                let captured = captures
                    .iter()
                    .map(|&capture| matches!(ir.exprs[capture as usize], IrExpr::GetValue(value) if read(value)))
                    .collect::<Vec<_>>();
                reads.extend(parameter_reads(ir, *inline_body, &|value| {
                    captured.get(value as usize).copied().unwrap_or(false)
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
