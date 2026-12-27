//! JVM debug tables for declared and explicitly published generated functions.

use super::{jvm_declared_ty, jvm_function_params, method_descriptor, slot_words};
use krusty::ir::IrFile;
use krusty::jvm::classfile::ClassWriter;

/// One synthesized value-class member's JVM name, descriptor, and local-variable table entries.
pub(super) fn attach_declared_method_debug(
    ir: &IrFile,
    override_results: &crate::override_results::OverrideResults,
    c: &krusty::ir::IrClass,
    cw: &mut ClassWriter,
) {
    let owner = c.fq_name();
    for &fid in &c.methods {
        attach_declared_function_debug(ir, override_results, fid, &owner, cw);
    }
}

/// Attach kotlinc's `LineNumberTable` + `LocalVariableTable` to a declared method. Source methods
/// take their line/name identities from lowering; generated methods use their producer-owned
/// publication contract. A property-annotation marker has no source line but still publishes its
/// receiver/context parameters as locals. Every path rejects incomplete parameter identities.
pub(super) fn attach_declared_function_debug(
    ir: &IrFile,
    override_results: &crate::override_results::OverrideResults,
    fid: u32,
    owner: &str,
    cw: &mut ClassWriter,
) {
    let Some(function) = ir.functions.get(fid as usize) else {
        return;
    };
    if ir
        .jvm_property_annotation_markers()
        .any(|marker| marker == fid)
    {
        attach_property_annotation_marker_debug(ir, fid, cw);
        return;
    }
    let generated = ir.generated_function_publication(fid);
    let line = match generated {
        Some(publication) if publication.debug.records_locals() => publication.debug.line(),
        Some(_) => return,
        // Another file's inline function, compiled here only to be inlined, has its parameters'
        // names but not its declaration line, which only that file's source unit carries.
        None if ir.foreign_inline_templates.contains(&fid) => ir.function_position(fid).decl_line,
        None => {
            let Some(line) = ir.function_position(fid).decl_line else {
                return;
            };
            Some(line)
        }
    };
    if function.body.is_none() {
        return;
    }
    let line = line.filter(|_| !opens_on_no_line(ir, fid));
    let param_tys = jvm_function_params(ir, fid);
    let parameter_identities = ir.function_parameter_identities(fid);
    if !param_tys.is_empty() {
        let parameter_identities = parameter_identities
            .expect("a debug-published function carries exact parameter identities");
        assert_eq!(
            parameter_identities.len(),
            param_tys.len(),
            "debug parameter identities exactly match physical arity for function {fid} ({})",
            function.name,
        );
    }
    let descriptor = method_descriptor(
        &param_tys,
        jvm_declared_ty(&override_results.physical_result(ir, fid)),
    );
    let assertion_names = crate::parameter_names::function_assertions(ir, fid, &param_tys);
    let mut locals = Vec::new();
    let mut slot = 0u16;
    // A named object's `@JvmStatic` member is static on the JVM although its declaration is not.
    if !function.is_static && super::jvm_static_members::singleton_static_owner(ir, fid).is_none() {
        locals.push(("this".to_string(), format!("L{owner};"), 0));
        slot = 1;
    }
    let mut body_pc = 0u16;
    let local_names = crate::parameter_names::function_locals(ir, fid, &param_tys);
    for (index, ty) in param_tys.iter().enumerate() {
        let name = local_names
            .as_ref()
            .and_then(|names| names.get(index))
            .cloned()
            .expect("a debug-published parameter needs its canonical source identity");
        if function
            .param_checks
            .get(index)
            .is_some_and(Option::is_some)
        {
            let guarded = assertion_names
                .as_ref()
                .and_then(|names| names.get(index))
                .and_then(Clone::clone)
                .expect("a checked parameter carries an assertion identity");
            body_pc += aload_len(slot) + cw.string_ldc_len(&guarded).unwrap_or(2) + 3;
        }
        if let Some(name) = name {
            locals.push((name, krusty::jvm::names::type_descriptor(*ty), slot));
        }
        slot += slot_words(*ty);
    }
    // An emitted `inline fun` stores `$i$f$` at this slot before any statement. That marker has
    // no line, so a body that marks none of its own takes the declaration line after it.
    if opens_with_inline_depth_marker(ir, fid, !function.is_static) {
        body_pc += inline_depth_marker_width(slot);
    }
    cw.set_method_debug(
        &function.name,
        &descriptor,
        line.map(|line| (body_pc, line)),
        &locals,
    );
    // Only the generating producer may request a closing-line entry, and only the declared-method
    // emitter can identify the implicit fallthrough return's exact bytecode position. A diverging
    // body has no recorded return and therefore retains the declaration-line-only table.
    let Some(start) = line else { return };
    let Some(fallthrough_line) =
        generated.and_then(|publication| publication.debug.fallthrough_line())
    else {
        return;
    };
    let Some(return_pc) = cw.method_implicit_void_return_pc(&function.name, &descriptor) else {
        return;
    };
    if return_pc <= body_pc {
        return;
    }
    cw.set_method_lines(
        &function.name,
        &descriptor,
        &[(body_pc, start), (return_pc, fallthrough_line)],
    );
}

fn attach_property_annotation_marker_debug(ir: &IrFile, fid: u32, cw: &mut ClassWriter) {
    let function = &ir.functions[fid as usize];
    if function.body.is_none() {
        return;
    }
    let param_tys = jvm_function_params(ir, fid);
    let identities = ir.function_parameter_identities(fid).unwrap_or_default();
    assert_eq!(
        identities.len(),
        param_tys.len(),
        "a property annotation marker retains every parameter identity"
    );
    let names = crate::parameter_names::property_annotation_marker_locals(ir, fid, &param_tys)
        .unwrap_or_default();
    let mut slot = 0;
    let mut locals = Vec::new();
    for (ty, name) in param_tys.iter().zip(names) {
        if let Some(name) = name {
            locals.push((name, krusty::jvm::names::type_descriptor(*ty), slot));
        }
        slot += slot_words(*ty);
    }
    let descriptor = method_descriptor(&param_tys, function.ret);
    cw.set_method_debug(&function.name, &descriptor, None, &locals);
}

/// Whether an emitted body of `fid` records its source locals' debug entries. Suspend lowering
/// does not preserve source-local expression IDs, so a suspend body records them only once its
/// coroutine machine is `transformed`.
pub(super) fn body_records_locals(ir: &IrFile, fid: u32, transformed: bool) -> bool {
    (ir.function_position(fid).decl_line.is_some()
        || ir.facts(fid).debug_locals
        || ir
            .generated_function_publication(fid)
            .is_some_and(|publication| publication.debug.records_locals()))
        && (!ir.suspend_funs.contains(&fid) || transformed)
}

/// Every named local `code` recorded, as `(start, length, slot, name, descriptor)`; one still open
/// stays in scope to the end of the code.
pub(super) fn ranged_body_locals(
    code: &krusty::jvm::classfile::CodeBuilder,
) -> Vec<(u16, u16, u16, String, String)> {
    let end = u16::try_from(code.bytes.len()).expect("a JVM method body fits in u16");
    code.named_local_entries()
        .iter()
        .map(|&(start, length, slot, ref name, ref desc)| {
            let length = length.unwrap_or(end.saturating_sub(start));
            (start, length, slot, name.clone(), desc.clone())
        })
        .collect()
}

/// Whether the method emitted for `fid` opens with kotlinc's inline-depth marker (`iconst_0;
/// istore` into `$i$f$<name>`): every emitted `inline fun`, a top-level one or a member. A member's
/// receiver is value 0, or its dispatch owner survives on a value class's static `-impl`. A
/// synthetic declaration has none, as kotlinc's `FakeInliningLocalVariables` skips a synthetic
/// origin (a compiler plugin's generated inline function).
pub(super) fn opens_with_inline_depth_marker(ir: &IrFile, fid: u32, receiver_value: bool) -> bool {
    !ir.synthetic_methods.contains(&fid)
        && (ir.top_level_inline_functions.contains(&fid)
            || (ir.inline_fns.contains(&fid)
                && (receiver_value || ir.functions[fid as usize].dispatch_receiver.is_some())))
}

/// The width of the `iconst_0` plus `istore` of the `$i$f$` local an emitted inline function
/// opens with.
fn inline_depth_marker_width(slot: u16) -> u16 {
    let store = if slot <= 3 {
        1
    } else if slot <= 0xff {
        2
    } else {
        4
    };
    1 + store
}

/// Whether a compiler plugin rebuilt the function's body without source offsets, as Compose
/// rebuilds a composable lambda's: kotlinc maps no line to its start.
fn opens_on_no_line(ir: &IrFile, fid: u32) -> bool {
    ir.functions[fid as usize]
        .body
        .is_some_and(|body| ir.is_positionless(body))
}

/// Byte width of `aload <slot>` (`aload_0..3`, `aload u1`, or `wide aload u2`).
fn aload_len(slot: u16) -> u16 {
    if slot <= 3 {
        1
    } else if slot <= 255 {
        2
    } else {
        4
    }
}
