//! kotlinc's mandatory stack normalization for a method that is not a coroutine
//! (`OptimizationMethodVisitor.performTransformations`: `FixStackWithLabelNormalization`, then
//! `UninitializedStoresProcessor`), run when its class is written.
//!
//! The emitter brackets an inlined body that must be entered with an empty operand stack
//! (`requiresEmptyStackOnEntry`) with `InlineMarker.beforeInlineCall`/`afterInlineCall` when the
//! caller has already pushed operands (see `ir_emit::bytecode_inline_call`). FixStack stores those
//! operands into locals above every other at the opening marker and reloads them under the call's
//! result at the closing one; an object a `new` left among them is then constructed after its
//! arguments instead. A coroutine runs the same passes inside its own transformation, so only the
//! other methods are handled here. The normalized body then goes through kotlinc's optimizer like
//! a transformed coroutine's.
//!
//! The pass works on the whole finished method, so the saved operands take slots above every slot
//! the method uses, as kotlinc's do, wherever the markers came from.
//!
//! Normalization is not optional once the markers are written: a handler entered over the caller's
//! operands loses them, so the body as emitted need not even verify. A method the passes cannot
//! normalize is therefore reported as a failure of the class, never written as emitted.

use super::ClassWriter;
use crate::jvm::bytecode::{instruction_len, CodegenMarker, CODEGEN_MARKER_OP};
use crate::jvm::bytecode_passes::coroutines::process_uninitialized_stores;
use crate::jvm::bytecode_passes::fix_stack::fix_stack;
use crate::jvm::bytecode_passes::insn_list::EditableMethod;

use super::constant_pool_queries::PoolLookup;

/// The offsets of the `beforeInlineCall`/`afterInlineCall` markers in `code`, or `None` when the
/// body does not decode.
fn inline_call_markers(code: &[u8]) -> Option<Vec<usize>> {
    let mut found = Vec::new();
    let mut pc = 0;
    while pc < code.len() {
        let len = instruction_len(code, pc)?;
        if code[pc] == CODEGEN_MARKER_OP
            && matches!(
                CodegenMarker::from_operand(*code.get(pc + 1)?),
                Some(
                    CodegenMarker::BeforeInlineCall
                        | CodegenMarker::BeforeInlineCallWithReservedLocals
                        | CodegenMarker::AfterInlineCall
                        | CodegenMarker::SaveStackBeforeTry
                        | CodegenMarker::RestoreStackInTryCatch
                )
            )
        {
            found.push(pc);
        }
        pc += len;
    }
    Some(found)
}

/// The first remaining [`CODEGEN_MARKER_OP`] instruction in `code`, if any, or `Err(())` when
/// `code` fails instruction decoding.
fn stray_codegen_marker(code: &[u8]) -> Result<Option<(usize, Option<CodegenMarker>)>, ()> {
    let mut pc = 0;
    while pc < code.len() {
        let len = instruction_len(code, pc).ok_or(())?;
        if code[pc] == CODEGEN_MARKER_OP {
            let marker = code
                .get(pc + 1)
                .copied()
                .and_then(CodegenMarker::from_operand);
            return Ok(Some((pc, marker)));
        }
        pc += len;
    }
    Ok(None)
}

impl ClassWriter {
    /// Reject any method whose final bytecode still contains an internal [`CODEGEN_MARKER_OP`]
    /// stand-in instruction after coroutine transformation and inline-call stack normalization.
    pub(super) fn reject_stray_codegen_markers(&self) -> Vec<String> {
        let mut failures = Vec::new();
        for method in &self.methods {
            let Some(code) = method.code.as_deref() else {
                continue;
            };
            let name = self.cp.utf8_at(method.name).unwrap_or("?");
            let desc = self.cp.utf8_at(method.desc).unwrap_or("?");
            match stray_codegen_marker(code) {
                Ok(None) => {}
                Ok(Some((pc, marker))) => failures.push(format!(
                    "{}.{name}{desc}: internal codegen marker ({marker:?}) reached the finished \
                     class file at pc {pc}",
                    self.internal_name
                )),
                Err(()) => failures.push(format!(
                    "{}.{name}{desc}: bytecode could not be decoded after transformations",
                    self.internal_name
                )),
            }
        }
        failures
    }

    /// Normalize the inline-call stacks, then, when every earlier step succeeded, reject a method
    /// that still holds an internal marker.
    pub(super) fn normalize_inline_call_stacks(&mut self, failures: &mut Vec<String>) {
        failures.extend(self.fix_inline_call_stacks());
        if failures.is_empty() {
            failures.extend(self.reject_stray_codegen_markers());
        }
    }

    /// Normalize the operand stack around the inline calls of every method that saved it and is
    /// not a transformed coroutine. Each method that cannot be normalized is reported, by name and
    /// descriptor, with the reason.
    pub(super) fn fix_inline_call_stacks(&mut self) -> Vec<String> {
        let mut failures = Vec::new();
        for index in 0..self.methods.len() {
            let method = &self.methods[index];
            if method
                .rewrite_source
                .as_deref()
                .is_some_and(|source| source.transformed.is_some())
            {
                continue;
            }
            let Some(code) = method.code.as_deref() else {
                continue;
            };
            let outcome = match inline_call_markers(code) {
                Some(markers) if markers.is_empty() => continue,
                Some(_) => self.fix_inline_call_stack(index),
                None => Err("the body does not decode".to_string()),
            };
            if let Err(reason) = outcome {
                let method = &self.methods[index];
                let name = self.cp.utf8_at(method.name).unwrap_or("?");
                let desc = self.cp.utf8_at(method.desc).unwrap_or("?");
                failures.push(format!(
                    "{}.{name}{desc}: the operand stack around its inline calls cannot be saved: \
                     {reason}",
                    self.internal_name
                ));
            }
        }
        failures
    }

    fn fix_inline_call_stack(&mut self, index: usize) -> Result<(), String> {
        let method = &self.methods[index];
        let bytes = method.code.as_deref().ok_or("the method has no body")?;
        let source = method
            .rewrite_source
            .as_deref()
            .ok_or("the method has no rewrite source")?;
        let (access, name, desc) = (source.access, source.name.clone(), source.desc.clone());
        let pool = PoolLookup::new(&self.cp, &self.bootstrap_methods);
        let node = self
            .finished_node(method, source, bytes, &pool)
            .ok_or("the finished body cannot be read")?
            .node;
        let mut body = EditableMethod::new(node);
        fix_stack(&mut body, &self.internal_name)
            .map_err(|error| format!("FixStack failed: {error:?}"))?;
        process_uninitialized_stores(&mut body)
            .map_err(|error| format!("the uninitialized stores cannot be moved: {error:?}"))?;
        self.install_transformed(index, access, &name, &desc, body.finish())
    }
}

#[cfg(test)]
mod tests {
    use super::inline_call_markers;
    use crate::jvm::bytecode::CODEGEN_MARKER_OP;
    use crate::jvm::classfile::{ClassWriter, CodeBuilder, ACC_PUBLIC, ACC_STATIC};

    /// `static int f()` whose bracketed "inline call" leaves two values instead of one result:
    /// FixStack cannot restore the saved operand under it.
    fn writer_with_unnormalizable_markers() -> ClassWriter {
        let mut writer = ClassWriter::new("T", "java/lang/Object");
        let mut code = CodeBuilder::new(0);
        code.push_int(1, &mut writer);
        code.inline_call_marker(true);
        code.push_int(2, &mut writer);
        code.push_int(3, &mut writer);
        code.inline_call_marker(false);
        code.iadd();
        code.iadd();
        code.ireturn();
        code.link();
        writer.add_method(ACC_PUBLIC | ACC_STATIC, "f", "()I", &code);
        writer
    }

    #[test]
    fn a_method_the_passes_cannot_normalize_fails_the_class() {
        let finished = writer_with_unnormalizable_markers().finish_with_coroutines();
        assert!(finished.bytes.is_empty(), "the class is not written");
        assert_eq!(finished.failures.len(), 1, "{:?}", finished.failures);
        assert!(
            finished.failures[0].starts_with("T.f()I: the operand stack around its inline calls"),
            "{:?}",
            finished.failures
        );
    }

    #[test]
    fn only_the_inline_call_markers_are_found() {
        // aload_0; beforeInlineCall; iconst_1; mark(I)V; pop; afterInlineCall; areturn
        let code = [
            0x2a,
            CODEGEN_MARKER_OP,
            2,
            0x04,
            CODEGEN_MARKER_OP,
            1,
            0x57,
            CODEGEN_MARKER_OP,
            3,
            0xb0,
        ];
        assert_eq!(inline_call_markers(&code), Some(vec![1, 7]));
    }

    #[test]
    fn a_method_with_stray_suspend_marker_fails_the_class() {
        let mut writer = ClassWriter::new("T", "java/lang/Object");
        let mut code = CodeBuilder::new(0);
        code.suspend_marker(0, &mut writer);
        code.ret_void();
        code.link();
        writer.add_method(ACC_PUBLIC | ACC_STATIC, "f", "()V", &code);

        let finished = writer.finish_with_coroutines();
        assert!(finished.bytes.is_empty(), "the class is not written");
        assert_eq!(
            finished.failures,
            vec![
                "T.f()V: internal codegen marker (Some(Mark)) reached the finished class file at pc 1"
                    .to_string()
            ]
        );
    }

    #[test]
    fn an_operand_byte_of_0xff_is_not_a_stray_codegen_marker() {
        let mut writer = ClassWriter::new("T", "java/lang/Object");
        let mut code = CodeBuilder::new(0);
        code.instruction(&[0x10, 0xff], 1, false); // bipush -1
        code.ireturn();
        code.link();
        writer.add_method(ACC_PUBLIC | ACC_STATIC, "f", "()I", &code);

        let finished = writer.finish_with_coroutines();
        assert!(finished.failures.is_empty(), "{:?}", finished.failures);
        assert!(!finished.bytes.is_empty(), "the class is written");
    }

    #[test]
    fn live_inline_bracket_over_diverging_body_balances_and_normalizes_try_stack() {
        let mut writer = ClassWriter::new("T", "java/lang/Object");
        let mut code = CodeBuilder::new(1);
        let try_start = code.new_label();
        let try_end = code.new_label();
        let handler = code.new_label();
        let after = code.new_label();
        let entry_stack = code.stack_snapshot();

        // Push live operand, then enter try whose body opens a live inline bracket that diverges.
        code.push_int(1, &mut writer);
        let live_stack = code.stack_snapshot();
        code.save_stack_before_try();
        code.bind(try_start);
        code.nop();
        code.restore_stack_in_try_catch();
        code.restore_stack(&live_stack);

        code.inline_call_marker(true);
        let ex = writer.class_ref("java/lang/RuntimeException");
        let ex_init = writer.methodref("java/lang/RuntimeException", "<init>", "()V");
        code.new_obj(ex);
        code.dup();
        code.invokespecial(ex_init, 0, 0);
        code.athrow();
        // Inside the dead stream after `athrow`, the closing bracket is still emitted.
        code.inline_call_marker(false);
        code.bind(try_end);

        let catch_ci = writer.class_ref("java/lang/Exception");
        code.add_exception(try_start, try_end, handler, catch_ci);
        code.bind_handler(handler, &[(try_start, try_end)]);
        code.set_stack_widths([1]);
        code.astore(0);
        code.restore_stack_in_try_catch();
        code.restore_stack(&live_stack);
        code.push_int(2, &mut writer);
        code.iadd();
        code.goto(after);

        code.bind(after);
        code.restore_stack(&entry_stack);
        code.set_stack(1);
        code.ireturn();
        code.link();
        writer.add_method(ACC_PUBLIC | ACC_STATIC, "f", "()I", &code);

        let finished = writer.finish_with_coroutines();
        assert!(finished.failures.is_empty(), "{:?}", finished.failures);
        assert!(!finished.bytes.is_empty(), "class is written cleanly");
    }
}
