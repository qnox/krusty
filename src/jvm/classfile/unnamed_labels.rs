//! The labels nothing names that the code generator marks, and their return to a node read from
//! the builder's own bytes.

use super::CodeBuilder;
use crate::jvm::method_node::{MethodNode, Node};
use std::collections::BTreeMap;

impl CodeBuilder {
    /// A label nothing names stands here (see [`Self::unnamed_labels`]).
    pub fn mark_unnamed_label(&mut self) {
        if !self.dead {
            self.unnamed_labels.push(self.bytes.len());
        }
    }

    /// Give a node read from this builder's own bytes the labels nothing names that the builder
    /// recorded, as a finished method has: a label stands before the instructions of its offset,
    /// unless one already names that offset.
    pub(crate) fn restore_unnamed_labels(&self, node: &mut MethodNode) -> Option<()> {
        if self.unnamed_labels.is_empty() {
            return Some(());
        }
        let mut offsets: BTreeMap<usize, (usize, bool)> = BTreeMap::new();
        let mut pc = 0;
        for (position, entry) in node.nodes.iter().enumerate() {
            let at = offsets.entry(pc).or_insert((position, false));
            at.1 |= matches!(entry, Node::Label(_));
            if matches!(entry, Node::Insn(_)) {
                pc += crate::jvm::bytecode::instruction_len(&self.bytes, pc)?;
            }
        }
        offsets.entry(pc).or_insert((node.nodes.len(), false));
        let mut placed = Vec::new();
        for offset in &self.unnamed_labels {
            let &(position, named) = offsets.get(offset)?;
            if !named && !placed.iter().any(|&(at, _)| at == position) {
                placed.push((position, node.new_label()));
            }
        }
        placed.sort_by_key(|&(position, _)| std::cmp::Reverse(position));
        for (position, label) in placed {
            node.nodes.insert(position, Node::Label(label));
            node.unnamed_labels.push(label);
        }
        Some(())
    }
}
