//! An inlined line node keeps its visit position and the earlier label it numbers.

use super::CodeBuilder;
use crate::jvm::bytecode::instruction_len;
use crate::jvm::method_node::{LabelId, MethodNode, Node};
use std::collections::BTreeMap;

#[derive(Default)]
struct Start {
    position: Option<usize>,
    label: Option<LabelId>,
}

impl CodeBuilder {
    pub(super) fn has_copied_line_starts(&self, lines: &[(u16, u16)]) -> bool {
        !self.copied_line_starts.is_empty() && lines == self.line_marks()
    }

    /// The original code can be written when class rewrites leave it unchanged.
    pub(super) fn write_copied_line_starts(&self, lines: &mut [(u16, u16)]) {
        for &(index, start) in &self.copied_line_starts {
            lines[index].0 = start;
        }
    }

    /// Restore the start labels without moving the line nodes. Scratch reads group all zero-offset
    /// entries at the front. Final class writes have already put dead lines back in visit order.
    pub(super) fn restore_copied_line_starts(
        &self,
        node: &mut MethodNode,
        scratch_read: bool,
    ) -> Option<()> {
        let mut starts: BTreeMap<_, Start> = self
            .copied_line_starts
            .iter()
            .map(|&(_, pc)| (usize::from(pc), Start::default()))
            .collect();
        let mut pc = 0;
        for (position, entry) in node.nodes.iter().enumerate() {
            if let Some(start) = starts.get_mut(&pc) {
                start.position.get_or_insert(position);
                if let Node::Label(label) = entry {
                    start.label.get_or_insert(*label);
                }
            }
            if matches!(entry, Node::Insn(_)) {
                pc += instruction_len(&self.bytes, pc)?;
            }
        }
        let mut unplaced = Vec::new();
        for start in starts.values_mut() {
            if start.label.is_none() {
                let position = start.position?;
                let label = node.new_label();
                start.label = Some(label);
                unplaced.push((position, label));
            }
        }
        let mut marks = self.copied_line_starts.iter().copied().rev().peekable();
        let mut corrected = Vec::with_capacity(marks.len());
        let mut trailing_zeroes = 0;
        for (index, &(pc, line)) in self.line_marks.iter().enumerate().rev() {
            if let Some((ordinal, anchor_pc)) = marks.next_if(|&(ordinal, _)| ordinal == index) {
                let label = starts[&usize::from(anchor_pc)].label?;
                corrected.push((ordinal + trailing_zeroes, line, label));
            }
            trailing_zeroes += usize::from(scratch_read && pc == 0);
        }
        let mut ordinal = 0;
        for entry in &mut node.nodes {
            if let Node::Line { line, start } = entry {
                if let Some(&(expected_ordinal, expected_line, label)) = corrected.last() {
                    if ordinal == expected_ordinal {
                        if *line != expected_line {
                            return None;
                        }
                        *start = label;
                        corrected.pop();
                    }
                }
                ordinal += 1;
            }
        }
        if !corrected.is_empty() {
            return None;
        }
        for (position, label) in unplaced.into_iter().rev() {
            node.nodes.insert(position, Node::Label(label));
        }
        Some(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::jvm::classfile::{ClassWriter, ACC_PUBLIC, ACC_STATIC};
    use crate::jvm::method_node::{CodeAttribute, Insn};

    #[test]
    fn scratch_read_retains_the_earlier_start_of_a_copied_line() {
        let writer = ClassWriter::new("T", "java/lang/Object");
        let mut code = CodeBuilder::new(0);
        let start = code.new_label();
        code.aconst_null();
        code.bind(start);
        code.pop();
        code.copy_inlined_line(42, start);
        code.nop();
        code.ret_void();
        assert_eq!(code.line_marks(), &[(2, 42)]);
        let input = CodeAttribute {
            code: &code.bytes,
            lines: code.line_marks(),
            max_stack: code.max_stack,
            max_locals: code.max_locals,
            locals: &[],
            handlers: &[],
            jumps_after_line: &[],
            dead_lines: &[],
            inline_local_ranges: &[],
        };
        let node = writer
            .read_emitted_code(ACC_STATIC, "f", "()V", &input, &code)
            .expect("builder code reads back");
        let pop = Node::Insn(Insn::Op(0x57));
        let pop_at = node.nodes.iter().position(|node| *node == pop).unwrap();
        let line = node
            .nodes
            .iter()
            .position(|node| matches!(node, Node::Line { line: 42, .. }))
            .unwrap();
        let Node::Line { start, .. } = node.nodes[line] else {
            unreachable!("selected the copied line");
        };
        assert_eq!(node.nodes[pop_at - 1], Node::Label(start));
        assert_eq!(line, pop_at + 2);
        assert_eq!(node.nodes[line + 1], Node::Insn(Insn::Op(0x00)));
    }

    #[test]
    fn scratch_read_reanchors_only_the_copied_visit_after_reordering_dead_lines() {
        let writer = ClassWriter::new("T", "java/lang/Object");
        let mut code = CodeBuilder::new(0);
        let start = code.new_label();
        let resume = code.new_label();
        code.aconst_null();
        code.bind(start);
        code.pop();
        code.inlined_line(42);
        code.copy_inlined_line(42, start);
        code.nop();
        code.goto(resume);
        code.begin_kept_dead_lines();
        code.inlined_line(43);
        code.bind(resume);
        code.end_kept_dead_lines();
        code.ret_void();
        code.link();
        assert_eq!(code.line_marks(), &[(2, 42), (2, 42), (0, 43)]);
        let input = CodeAttribute {
            code: &code.bytes,
            lines: code.line_marks(),
            max_stack: code.max_stack,
            max_locals: code.max_locals,
            locals: &[],
            handlers: &[],
            jumps_after_line: &[],
            dead_lines: &[],
            inline_local_ranges: &[],
        };
        let node = writer
            .read_emitted_code(ACC_STATIC, "f", "()V", &input, &code)
            .expect("builder code reads back");
        let labels: Vec<_> = node
            .nodes
            .iter()
            .filter_map(|entry| match entry {
                Node::Line { line, start } => Some((*line, *start)),
                _ => None,
            })
            .collect();
        let effect_at = |label| {
            let at = node
                .nodes
                .iter()
                .position(|node| *node == Node::Label(label))
                .unwrap();
            node.nodes[at..]
                .iter()
                .find(|node| matches!(node, Node::Insn(_)))
                .unwrap()
        };
        assert_eq!(
            labels.iter().map(|&(line, _)| line).collect::<Vec<_>>(),
            [43, 42, 42]
        );
        assert_eq!(*effect_at(labels[1].1), Node::Insn(Insn::Op(0x00)));
        assert_eq!(*effect_at(labels[2].1), Node::Insn(Insn::Op(0x57)));
    }

    #[test]
    fn unchanged_method_writes_the_copied_lines_original_start() {
        let mut writer = ClassWriter::new("T", "java/lang/Object");
        let mut code = CodeBuilder::new(0);
        let call = writer.methodref("T", "effect", "()V");
        let start = code.new_label();
        code.bind(start);
        code.invokestatic(call, 0, 0);
        code.copy_inlined_line(42, start);
        code.ret_void();
        code.link();
        writer.add_method(ACC_PUBLIC | ACC_STATIC, "f", "()V", &code);
        assert_eq!(writer.methods[0].lnt, [(3, 42)]);
        assert!(writer.rewrite_methods().is_empty());
        assert_eq!(
            writer.methods[0].code.as_deref(),
            Some(code.bytes.as_slice())
        );
        assert_eq!(writer.methods[0].lnt, [(0, 42)]);
    }
}
