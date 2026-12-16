//! Lines of dead code that kotlinc's dead-code pass removes: how a written table carries them and
//! where a method node stands them.

use super::{AssembledCode, MethodNode, Node};

/// A line of removed dead code: how many other entries of the table precede it, the line, and the
/// bytecode offset where reachable code resumed (when known from the builder).
pub(crate) type DeadLineEntry = (usize, u16, Option<u16>);

/// `lnt` without its entries for lines of removed dead code, and those entries. The builder
/// writes its table in offset order; such an entry stands at offset 0 after an entry at a later
/// offset (see `line_numbers::DeadLine`).
///
/// `resume` gives the offset reachable code resumed at for the table entry at an index, when known.
pub(crate) fn split_dead_lines(
    lnt: &[(u16, u16)],
    mut resume: impl FnMut(usize) -> Option<u16>,
) -> (Vec<(u16, u16)>, Vec<DeadLineEntry>) {
    let mut lines = Vec::with_capacity(lnt.len());
    let mut dead = Vec::new();
    for (index, &(pc, line)) in lnt.iter().enumerate() {
        if pc == 0 && lines.last().is_some_and(|&(last, _)| last > 0) {
            let resume_pc = resume(index);
            dead.push((lines.len(), line, resume_pc));
        } else {
            lines.push((pc, line));
        }
    }
    (lines, dead)
}

/// Put each line of removed dead code back where it stood in `node`, starting at a label no
/// instruction stands at, as kotlinc's line number keeps the label its dead-code pass removed. It
/// is written at offset 0 in this place.
pub(crate) fn place_dead_lines(node: &mut MethodNode, dead: &[DeadLineEntry], offsets: &[usize]) {
    for &(before, line, resume_pc) in dead.iter().rev() {
        let at = if let Some(pc) = resume_pc {
            let insn_index = offsets.partition_point(|&at| at < usize::from(pc));
            if insn_index == 0 {
                0
            } else {
                let mut seen_insns = 0;
                node.nodes
                    .iter()
                    .position(|entry| {
                        if matches!(entry, Node::Insn(_)) {
                            seen_insns += 1;
                            seen_insns == insn_index
                        } else {
                            false
                        }
                    })
                    .map_or(node.nodes.len(), |pos| pos + 1)
            }
        } else {
            let mut seen = 0;
            node.nodes
                .iter()
                .position(|entry| {
                    if matches!(entry, Node::Line { .. }) {
                        seen += 1;
                    }
                    seen == before
                })
                .map_or(0, |at| at + 1)
        };
        let start = node.new_label();
        node.nodes.insert(at, Node::Line { line, start });
    }
}

/// For each line node of `node`, in node order (the order of the table assembly writes), the offset
/// reachable code resumed at when no node places the line's label, else `None`. Assembly writes
/// such a dead line at offset 0; the offset of the instruction that follows it in the node (the
/// end of the code when none does) is where it stands.
pub(crate) fn dead_line_resumes(node: &MethodNode, assembled: &AssembledCode) -> Vec<Option<u16>> {
    let code_end = u16::try_from(assembled.code.len()).unwrap_or(u16::MAX);
    let mut resumes = Vec::new();
    let mut ordinal = 0;
    for entry in &node.nodes {
        match entry {
            Node::Insn(_) => ordinal += 1,
            Node::Line { start, .. } => {
                resumes.push(assembled.offset_of(*start).is_none().then(|| {
                    assembled
                        .insn_offsets
                        .get(ordinal)
                        .copied()
                        .unwrap_or(code_end)
                }))
            }
            Node::Label(_) => {}
        }
    }
    resumes
}
