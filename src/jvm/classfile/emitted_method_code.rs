//! A method this writer emitted, read back as the body an inliner reads from a class file.
//!
//! kotlinc inlines a same-module inline function from the method node it compiled for it
//! (`IrSourceCompilerForInline`), not from the class file it later writes: that node has the
//! function's code, lines and locals, and the source map of the class it was compiled in, but none
//! of the bytecode rewrites that run when the class is written. This is that node in the form the
//! inliner reads a dependency's body in.

use std::sync::Arc;

use super::bytecode_analysis::{entry_locals, VerificationType};
use super::{ClassWriter, Const};
use crate::jvm::bytecode_passes::{
    coroutines::{
        markers::{
            is_after_inline_marker, is_before_inline_marker, is_restore_stack_in_try_catch_marker,
            is_save_stack_before_try_marker,
        },
        process_uninitialized_stores,
    },
    descriptors,
    fix_stack::fix_stack,
    insn_list::EditableMethod,
    local_slots,
};
use crate::jvm::classreader::{ExcEntry, MethodCode, MethodLocal, C};
use crate::jvm::method_node::{dead_line_resumes, split_dead_lines, MethodNode};
use crate::jvm::source_map::DependencyMap;

/// The one method a writer holds, with its body.
pub struct EmittedMethod {
    pub name: String,
    pub descriptor: String,
    pub body: MethodCode,
}

impl ClassWriter {
    /// The writer's only method, as emitted, before the rewrites that run when the class is
    /// written. `None` unless the writer declares exactly one method and it has a body whose
    /// debug tables and source map read back.
    fn sole_emitted_method(&self) -> Option<EmittedMethod> {
        let [method] = self.methods.as_slice() else {
            return None;
        };
        let code = method.code.clone()?;
        let code_length = u16::try_from(code.len()).ok()?;
        let source_cp = self.reader_pool();
        let locals = method
            .lvt
            .iter()
            .map(|&(name, desc, slot, start, length)| {
                let start_pc = start.unwrap_or(0);
                Some(MethodLocal {
                    start_pc,
                    length: length.unwrap_or(code_length.checked_sub(start_pc)?),
                    slot,
                    name: self.cp.utf8_at(name)?.to_string(),
                    descriptor: self.cp.utf8_at(desc)?.to_string(),
                })
            })
            .collect::<Option<Vec<_>>>()?;
        // A method something was inlined into keeps its own map until the class is written; the
        // node carries that map, as kotlinc's method node carries its codegen's source mapper.
        let source_map = method.source_map.as_ref().unwrap_or(&self.source_map);
        let dependency_source_map = match source_map.render() {
            Some(text) => Some(Arc::new(DependencyMap::parse(&text)?)),
            None => None,
        };
        // The builder's facts describe its own bytes: once a pass rewrote them they no longer hold.
        let builder = method
            .rewrite_source
            .as_ref()
            .map(|source| &source.builder)
            .filter(|builder| builder.bytes == method.code.as_deref().unwrap_or_default());
        let (lines, dead_lines) = split_dead_lines(&method.lnt, |index| {
            builder.and_then(|builder| builder.revived_dead_line_pc(index))
        });
        let body = MethodCode {
            max_stack: method.max_stack,
            max_locals: method.max_locals,
            code,
            source_cp: source_cp.into(),
            stackmap: None,
            handlers: method
                .exceptions
                .iter()
                .map(|&(start_pc, end_pc, handler_pc, catch_type)| ExcEntry {
                    start_pc,
                    end_pc,
                    handler_pc,
                    catch_type,
                })
                .collect(),
            locals,
            lines,
            source_file: self.source_file.clone(),
            defining_class: self.internal_name.clone(),
            dependency_source_map,
            bootstrap_methods: self.bootstrap_methods.clone(),
            jumps_after_line: builder
                .map(|builder| builder.jumps_after_line())
                .unwrap_or_default(),
            inline_local_ranges: builder
                .map(|builder| {
                    builder
                        .inline_local_ranges()
                        .iter()
                        .filter_map(|(range, first_local)| {
                            Some((
                                u16::try_from(range.start).ok()?,
                                u16::try_from(range.end).ok()?,
                                *first_local,
                            ))
                        })
                        .collect()
                })
                .unwrap_or_default(),
            dead_lines,
        };
        Some(EmittedMethod {
            name: self.cp.utf8_at(method.name)?.to_string(),
            descriptor: self.cp.utf8_at(method.desc)?.to_string(),
            body,
        })
    }
}

impl ClassWriter {
    /// The pool as the class-file reader holds it, slot 0 included.
    fn reader_pool(&self) -> Vec<C> {
        std::iter::once(C::Other)
            .chain(
                (1..=self.cp.slot_count()).map(|slot| match self.cp.entry_at(slot) {
                    Some(entry) => pool_entry(entry),
                    // The second slot of a `long` or `double` names no entry.
                    None => C::Other,
                }),
            )
            .collect()
    }

    /// [`Self::sole_emitted_method`] with the slots no access and no variable names closed, as
    /// kotlinc's node has them: its codegen never enters a local nothing stores, where krusty's
    /// emission reserves one (a diverging `try`'s result) that only the class writer's last pass
    /// closes. The inliner hands slots out in the order the body names them, so a gap would place
    /// the body's later locals differently.
    pub fn sole_emitted_method_for_inlining(&mut self) -> Option<EmittedMethod> {
        let emitted = self.sole_emitted_method()?;
        let access = self.methods.first()?.access;
        let mut node =
            MethodNode::read(access, &emitted.name, &emitted.descriptor, &emitted.body).ok()?;
        let mut changed = false;
        if node.nodes.iter().any(|entry| {
            is_before_inline_marker(entry)
                || is_after_inline_marker(entry)
                || is_save_stack_before_try_marker(entry)
                || is_restore_stack_in_try_catch_marker(entry)
        }) {
            let mut editable = EditableMethod::new(node);
            fix_stack(&mut editable, &self.internal_name).ok()?;
            process_uninitialized_stores(&mut editable).ok()?;
            node = editable.finish();
            changed = true;
        }
        let receiver = u16::from(access & 0x0008 == 0);
        let parameters = descriptors::argument_types(&emitted.descriptor)?
            .into_iter()
            .map(|argument| descriptors::size(argument) as u16)
            .sum::<u16>()
            + receiver;
        changed |= local_slots::compact(&mut node, &(0..parameters).collect());
        if !changed {
            return Some(emitted);
        }
        let body = self.reassemble_inline_method(&node, &emitted.body, None)?;
        Some(EmittedMethod { body, ..emitted })
    }

    /// Assemble a changed inline body with this writer's pool while retaining its source identity.
    /// The caller can use a scratch writer to relocate the body without changing the caller's pool.
    pub fn reassemble_inline_method(
        &mut self,
        node: &MethodNode,
        origin: &MethodCode,
        omitted: Option<&[usize]>,
    ) -> Option<MethodCode> {
        let assembled = node.assemble(self).ok()?;
        let stackmap = if let Some(omitted) = omitted {
            let frame_body = super::stack_maps::Body {
                access: node.access,
                name: &node.name,
                descriptor: &node.desc,
                code: &assembled.code,
                exceptions: &assembled.exception_table,
                labels: Vec::new(),
            };
            let mut entry =
                entry_locals(node.access, &node.name, &node.desc, &self.internal_name).ok()?;
            let mut slot = usize::from(node.access & 0x0008 == 0);
            for (index, parameter) in descriptors::argument_types(&node.desc)?
                .into_iter()
                .enumerate()
            {
                let width = descriptors::size(parameter);
                if omitted.contains(&index) {
                    entry
                        .get_mut(slot..slot + width)?
                        .fill(VerificationType::Top);
                }
                slot += width;
                if let Some(name) = parameter
                    .strip_prefix('L')
                    .and_then(|name| name.strip_suffix(';'))
                {
                    self.class_ref(name);
                } else if parameter.starts_with('[') {
                    self.class_ref(parameter);
                }
            }
            let frames = self.compute_frames_from(&frame_body, Some(entry)).ok()?;
            self.encode_frames(&frame_body, &frames)
        } else {
            None
        };
        let jumps_after_line: Vec<(u16, u16)> = node
            .jumps_after_line()
            .into_iter()
            .filter_map(|(ordinal, label)| {
                Some((
                    *assembled.insn_offsets.get(ordinal)?,
                    assembled.offset_of(label)?,
                ))
            })
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .collect();
        // A line number whose label no node places was written at offset 0: a dead line, which
        // stands ahead of the instruction that follows it in the node.
        let resumes = dead_line_resumes(node, &assembled);
        let (lines, dead_lines) = split_dead_lines(&assembled.line_numbers, |index| {
            resumes.get(index).copied().flatten()
        });
        let inline_local_ranges = node
            .inline_local_ranges
            .iter()
            .filter_map(|range| {
                Some((
                    assembled.offset_of(range.start)?,
                    assembled.offset_of(range.end)?,
                    range.first_local,
                ))
            })
            .collect();
        Some(MethodCode {
            max_stack: assembled.max_stack,
            max_locals: assembled.max_locals,
            code: assembled.code,
            source_cp: self.reader_pool().into(),
            stackmap,
            handlers: assembled
                .exception_table
                .into_iter()
                .map(|(start_pc, end_pc, handler_pc, catch_type)| ExcEntry {
                    start_pc,
                    end_pc,
                    handler_pc,
                    catch_type,
                })
                .collect(),
            locals: assembled
                .local_variables
                .into_iter()
                .map(|local| MethodLocal {
                    start_pc: local.start_pc,
                    length: local.length,
                    slot: local.slot,
                    name: local.name,
                    descriptor: local.desc,
                })
                .collect(),
            lines,
            source_file: origin.source_file.clone(),
            defining_class: origin.defining_class.clone(),
            dependency_source_map: origin.dependency_source_map.clone(),
            bootstrap_methods: self.bootstrap_methods.clone(),
            jumps_after_line,
            inline_local_ranges,
            dead_lines,
        })
    }
}

/// The class-file reader's form of one pool entry.
fn pool_entry(entry: &Const) -> C {
    match entry {
        Const::Utf8(text) => C::Utf8(text.clone()),
        Const::Utf8Units(units) => C::Utf8Units(units.clone()),
        Const::Integer(value) => C::Integer(*value),
        Const::Float(bits) => C::Float(*bits),
        Const::Long(value) => C::Long(*value),
        Const::Double(bits) => C::Double(*bits),
        Const::Class(name) => C::Class(*name),
        Const::String(value) => C::String(*value),
        Const::NameAndType(name, desc) => C::NameAndType(*name, *desc),
        Const::Methodref(class, member) => C::Methodref(*class, *member),
        Const::InterfaceMethodref(class, member) => C::InterfaceMethodref(*class, *member),
        Const::Fieldref(class, member) => C::Fieldref(*class, *member),
        Const::MethodHandle(kind, member) => C::MethodHandle(*kind, *member),
        Const::MethodType(desc) => C::MethodType(*desc),
        Const::InvokeDynamic(bootstrap, member) => C::InvokeDynamic(*bootstrap, *member),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::jvm::classfile::{CodeBuilder, ACC_PUBLIC, ACC_STATIC};
    use crate::jvm::method_node::{Insn, Node};

    /// A dead line at offset 0 is not counted as one by the table split, yet it is still an
    /// unplaced line of the node: the resume offsets must stay keyed by table entry, or a later
    /// dead line takes the earlier line's offset.
    #[test]
    fn a_reassembled_body_keeps_each_dead_lines_resume_offset() {
        let mut writer = ClassWriter::new("T", "java/lang/Object");
        let mut code = CodeBuilder::new(0);
        code.nop();
        code.nop();
        code.nop();
        code.ret_void();
        code.link();
        writer.add_method(ACC_PUBLIC | ACC_STATIC, "f", "()V", &code);
        let emitted = writer.sole_emitted_method().expect("emitted method");
        let mut node = MethodNode::read(
            ACC_PUBLIC | ACC_STATIC,
            &emitted.name,
            &emitted.descriptor,
            &emitted.body,
        )
        .expect("node");
        let first_dead = node.new_label();
        let live = node.new_label();
        let second_dead = node.new_label();
        let nop = || Node::Insn(Insn::Op(0x00));
        node.nodes = vec![
            Node::Line {
                line: 5,
                start: first_dead,
            },
            nop(),
            Node::Label(live),
            Node::Line {
                line: 7,
                start: live,
            },
            nop(),
            Node::Line {
                line: 6,
                start: second_dead,
            },
            nop(),
            Node::Insn(Insn::Op(0xb1)),
        ];
        let body = writer
            .reassemble_inline_method(&node, &emitted.body, None)
            .expect("reassembled body");
        assert_eq!(body.lines, vec![(0, 5), (1, 7)]);
        assert_eq!(body.dead_lines, vec![(2, 6, Some(2))]);
    }
}
