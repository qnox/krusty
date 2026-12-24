//! kotlinc's applicability gates for its optimization passes (`OptimizationMethodVisitor`'s
//! companion): the optimizer, or a pass, declines a method whose analysis frames would weigh too
//! much, and leaves it as it is.
//!
//! The gates keep kotlinc's formulas: a frame weighs `max_locals + max_stack` values, and a
//! method's weight is in MiB (`getTotalFramesWeight`). The whole-method gate bounds passes
//! that can retain every node's frame. Pop propagation uses sparse frame retention, so its
//! source-interpreter gate follows kotlinc's `countInsnsWithFramesUntil`.
//!
//! kotlinc multiplies the counts as a 32-bit `Int`, so a product past `Int.MAX_VALUE` wraps. Here
//! every product is checked instead, and a method whose weight does not fit is declined.

use crate::fx_hash::HashMap;
use std::collections::BTreeSet;

use super::opcodes::NOP;
use crate::jvm::method_node::{Insn, LabelId, MethodNode, Node};

/// `MEMORY_LIMIT_BY_METHOD_MB`.
const MEMORY_LIMIT_MB: u64 = 50;

/// `TRY_CATCH_BLOCKS_SOFT_LIMIT`: past this many handlers, the handlers' ranges count too.
const TRY_CATCH_BLOCKS_SOFT_LIMIT: usize = 16;

const MIB: u64 = 1024 * 1024;

/// `canBeOptimized`: whether kotlinc's optimization passes may run over `method` at all. A method
/// they may not run over gets only the final dead-code step (see `pipeline`). An analysis frame
/// holds one value per local and stack slot, so the weight counts the frames once.
pub(crate) fn fits_optimization(method: &MethodNode) -> bool {
    optimization_fits(
        retained_frames(method),
        method.try_catch_blocks.len(),
        handler_range_frames(method),
        usize::from(method.max_locals),
        usize::from(method.max_stack),
    )
}

/// `canBeOptimized` over its counts: `frames` in the method, `handlers` try/catch blocks whose
/// ranges hold `handler_frames` frames together (`None` when that sum does not fit), and a frame's
/// width. Unlike the source-interpreter gate, the handler ranges' frames are not multiplied by the
/// method's.
fn optimization_fits(
    frames: usize,
    handlers: usize,
    handler_frames: Option<usize>,
    max_locals: usize,
    max_stack: usize,
) -> bool {
    if handlers > TRY_CATCH_BLOCKS_SOFT_LIMIT
        && weight(handler_frames, max_locals, max_stack)
            .is_none_or(|weight| weight > MEMORY_LIMIT_MB)
    {
        return false;
    }
    weight(Some(frames), max_locals, max_stack).is_some_and(|weight| weight < MEMORY_LIMIT_MB)
}

/// `canBeOptimizedUsingSourceInterpreter`: whether a pass analyzing `method` with a source
/// interpreter may run. Such an analysis holds, per frame and value, a set of the instructions
/// that can have pushed it, so its weight counts the frames squared.
pub(crate) fn fits_source_interpreter(method: &MethodNode) -> bool {
    let max_locals = usize::from(method.max_locals);
    let max_stack = usize::from(method.max_stack);
    if method.try_catch_blocks.len() > TRY_CATCH_BLOCKS_SOFT_LIMIT
        && !source_handler_coverage_fits(
            retained_frames(method),
            handler_range_frames(method),
            max_locals,
            max_stack,
        )
    {
        return false;
    }
    let frames = (0..method.nodes.len())
        .filter(|&index| counts_as_source_frame(&method.nodes, index))
        .count();
    source_interpreter_fits(frames, max_locals, max_stack)
}

/// Source analysis counts every instruction except NOP. A NOP or metadata node counts
/// only when its immediate successor is a label, including an exclusive handler end.
fn counts_as_source_frame(nodes: &[Node], index: usize) -> bool {
    matches!(&nodes[index], Node::Insn(insn) if !matches!(insn, Insn::Op(NOP)))
        || matches!(nodes.get(index + 1), Some(Node::Label(_)))
}

/// The frames the analyzer retains for `method`: one per node, and the entry frame.
fn retained_frames(method: &MethodNode) -> usize {
    method.nodes.len() + 1
}

/// `getTotalTcbSize`, over the frames the analyzer retains: the nodes from each handler range's
/// start label up to its end label, summed; `None` when the sum does not fit. A range whose end
/// comes before its start, or whose labels are not in the method, counts to the end of the method.
fn handler_range_frames(method: &MethodNode) -> Option<usize> {
    let wanted: BTreeSet<LabelId> = method
        .try_catch_blocks
        .iter()
        .flat_map(|block| [block.start, block.end])
        .collect();
    let at: HashMap<LabelId, usize> = method
        .nodes
        .iter()
        .enumerate()
        .filter_map(|(index, node)| match node {
            Node::Label(label) if wanted.contains(label) => Some((*label, index)),
            _ => None,
        })
        .collect();
    let end = method.nodes.len();
    method
        .try_catch_blocks
        .iter()
        .try_fold(0usize, |sum, block| {
            let start = at.get(&block.start).copied().unwrap_or(end);
            let stop = at
                .get(&block.end)
                .copied()
                .filter(|&stop| stop >= start)
                .unwrap_or(end);
            sum.checked_add(stop - start)
        })
}

/// The analyzer still indexes the raw protected ranges. That coverage bounds the Kotlin
/// frame count, so checking the raw product keeps the existing limit for handler-heavy methods.
fn source_handler_coverage_fits(
    frames: usize,
    handler_frames: Option<usize>,
    max_locals: usize,
    max_stack: usize,
) -> bool {
    let handler_cells = handler_frames.and_then(|size| size.checked_mul(frames));
    weight(handler_cells, max_locals, max_stack).is_some_and(|weight| weight <= MEMORY_LIMIT_MB)
}

fn source_interpreter_fits(frames: usize, max_locals: usize, max_stack: usize) -> bool {
    weight(frames.checked_mul(frames), max_locals, max_stack)
        .is_some_and(|weight| weight < MEMORY_LIMIT_MB)
}

/// `getTotalFramesWeight`: `size` frames of `max_locals + max_stack` values, in whole MiB; `None`
/// when `size` is `None` or the product does not fit.
fn weight(size: Option<usize>, max_locals: usize, max_stack: usize) -> Option<u64> {
    let width = u64::try_from(max_locals.checked_add(max_stack)?).ok()?;
    u64::try_from(size?)
        .ok()?
        .checked_mul(width)
        .map(|cells| cells / MIB)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::jvm::method_node::{Insn, TryCatchBlock};

    const ICONST_0: u8 = 0x03;
    const RETURN: u8 = 0xb1;

    fn op(code: u8) -> Node {
        Node::Insn(Insn::Op(code))
    }

    #[test]
    fn every_node_retains_a_frame() {
        // A label nothing names, a line number and a `nop` hold no frame of kotlinc's, but each
        // holds one of krusty's analyzer.
        let mut method = MethodNode::new(0x0009, "f", "()V");
        let loose = method.new_label();
        let line = method.new_label();
        method.nodes = vec![
            Node::Label(loose),
            Node::Label(line),
            Node::Line {
                line: 1,
                start: line,
            },
            op(NOP),
            op(RETURN),
        ];
        assert_eq!(retained_frames(&method), 6);
    }

    #[test]
    fn source_frames_use_the_immediate_label_lookahead() {
        let mut method = MethodNode::new(0x0009, "f", "()V");
        let first = method.new_label();
        let second = method.new_label();
        let third = method.new_label();
        method.nodes = vec![
            Node::Label(first),
            Node::Line {
                line: 1,
                start: first,
            },
            op(NOP),
            Node::Label(second),
            Node::Label(third),
            op(NOP),
            op(RETURN),
            op(NOP),
        ];
        let counted: Vec<_> = (0..method.nodes.len())
            .filter(|&index| counts_as_source_frame(&method.nodes, index))
            .collect();
        assert_eq!(counted, [2, 3, 6]);
    }

    #[test]
    fn a_handler_range_counts_its_nodes() {
        let mut method = MethodNode::new(0x0009, "f", "()V");
        let start = method.new_label();
        let end = method.new_label();
        let handler = method.new_label();
        method.nodes = vec![
            Node::Label(start),
            op(ICONST_0),
            op(NOP),
            Node::Label(end),
            op(RETURN),
            Node::Label(handler),
            op(RETURN),
        ];
        method.try_catch_blocks = vec![TryCatchBlock {
            start,
            end,
            handler,
            catch_type: None,
        }];
        assert_eq!(handler_range_frames(&method), Some(3));
    }

    #[test]
    fn the_weight_is_the_frames_squared_times_the_width_in_mib() {
        // 1,001 frames: 1,002,001 cells per unit of width; 52 wide is 49.7 MiB, 53 wide 50.6 MiB.
        assert!(source_interpreter_fits(1_001, 51, 1));
        assert!(!source_interpreter_fits(1_001, 52, 1));
        // The width counts the operand stack as much as the locals.
        assert!(!source_interpreter_fits(1_001, 1, 52));
    }

    #[test]
    fn many_handlers_count_their_ranges() {
        // Past 16 handlers, handler frames times the method's frames must weigh at most 50 MiB.
        assert!(!source_handler_coverage_fits(100, None, 1, 1));
        // 26,738 * 1,000 * 2 is 50.99 MiB, 26,739 * 1,000 * 2 is 51.00.
        assert!(source_handler_coverage_fits(1_000, Some(26_738), 1, 1));
        assert!(!source_handler_coverage_fits(1_000, Some(26_739), 1, 1));
    }

    #[test]
    fn the_optimizer_weighs_the_frames_once() {
        // 52,428,800 cells are 50 MiB: kotlinc optimizes only below that.
        assert!(optimization_fits(52_428_799, 0, Some(0), 1, 0));
        assert!(!optimization_fits(52_428_800, 0, Some(0), 1, 0));
        // 400 frames of 131,071 values are 49.99 MiB, 401 frames 50.12.
        assert!(optimization_fits(400, 0, Some(0), 65_535, 65_536));
        assert!(!optimization_fits(401, 0, Some(0), 65_535, 65_536));
        // The operand stack counts as much as the locals.
        assert!(!optimization_fits(401, 0, Some(0), 65_536, 65_535));
    }

    #[test]
    fn many_handlers_weigh_their_ranges_for_the_optimizer() {
        // Past 16 handlers, the handlers' frames must weigh at most 50 MiB (51 is too much),
        // without being multiplied by the method's frames.
        let at_most = 51 * 1_048_576 - 1;
        assert!(optimization_fits(1_000, 17, Some(at_most), 1, 0));
        assert!(!optimization_fits(1_000, 17, Some(at_most + 1), 1, 0));
        // At 16 handlers their ranges do not count.
        assert!(optimization_fits(1_000, 16, None, 1, 0));
        assert!(optimization_fits(1_000, 16, Some(usize::MAX), 1, 0));
    }

    #[test]
    fn a_weight_the_optimizer_cannot_fit_declines() {
        assert!(!optimization_fits(usize::MAX, 0, Some(0), 2, 0));
        assert!(!optimization_fits(3, 0, Some(0), usize::MAX, 1));
        assert!(!optimization_fits(3, 0, Some(0), 1, usize::MAX));
        assert!(!optimization_fits(2, 17, None, 1, 1));
        assert!(!optimization_fits(2, 17, Some(usize::MAX), 2, 0));
    }

    #[test]
    fn a_weight_that_does_not_fit_declines() {
        assert!(!source_interpreter_fits(usize::MAX, 1, 1));
        assert!(!source_interpreter_fits(3, usize::MAX, 1));
        assert!(!source_interpreter_fits(3, 1, usize::MAX));
        assert!(!source_handler_coverage_fits(2, Some(usize::MAX), 1, 1));
    }
}
