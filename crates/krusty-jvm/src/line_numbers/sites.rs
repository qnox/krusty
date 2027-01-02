//! One entry point per kotlinc mark site that writes more than the start line of its node.
//!
//! kotlinc's `ExpressionCodegen` decides these from the IR node's kind and its offsets alone
//! (2.4.21, `ExpressionCodegen.kt`): `visitConst` (897, with a `nop` for a Boolean), `visitWhen`
//! (1011, with a `nop` for a source `when`), `visitTry` (1277) and `visitBreakContinue` (1258,
//! then a `nop`). `visitGetValue` (743), `visitFieldAccess` (809, 832) and `visitThrow` (1448)
//! write the start line alone and stay with the node-kind rule `marks_line_at_start`.
//!
//! Each function takes the node's lines and says what that visit writes: the line to mark and
//! whether a `nop` carries it. Emission resolves the line to a physical one (an inline copy maps
//! through the class's source map) and writes the answer with `Emitter::write_site`; no emission
//! code decides on its own which of these kinds writes an anchor.

/// A node's offsets as source lines.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct NodeLines {
    /// The line of the node's start offset, which these sites mark. Its end offset is marked only
    /// by function ends and `finally` copies.
    pub(crate) source_line: Option<u32>,
}

/// What a kotlinc visit writes at its site.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct SiteMark {
    /// The line `markLineNumber` is asked for; `None` or `0` marks nothing.
    pub(crate) line: Option<u32>,
    /// Whether the visit writes a `nop` right behind the mark, so the line has an instruction to
    /// stand on even when the node's own code is not materialized.
    pub(crate) nop_after: bool,
}

fn start(lines: NodeLines, nop_after: bool) -> SiteMark {
    SiteMark {
        line: lines.source_line,
        nop_after,
    }
}

/// `visitConst`: a Boolean constant also writes a `nop`, because a constant condition is decided
/// statically and the debugger still has to stop on its line.
pub(crate) fn visit_const(boolean: bool, lines: NodeLines) -> SiteMark {
    start(lines, boolean)
}

/// `visitConst` of a constant whose value is discarded: the line is marked, and the `nop` stands
/// where kotlinc's optimizer removes the constant and its `pop`.
pub(crate) fn visit_discarded_const(lines: NodeLines) -> SiteMark {
    start(lines, true)
}

/// `visitWhen`: a `when` written in the source writes a `nop` on its line; every other `when`
/// (an `if` included) marks its line and leaves that to the first branch instruction.
pub(crate) fn visit_when(source: bool, lines: NodeLines) -> SiteMark {
    start(lines, source)
}

/// The line a folded safe-call comparison's answer is left on after its join: marked alone, for
/// the declaration that stores it to write its own row behind.
pub(crate) fn visit_folded_answer(lines: NodeLines) -> SiteMark {
    start(lines, false)
}

/// `visitBreakContinue`: the jump's line, then a `nop` ahead of the finally copies and the jump.
pub(crate) fn visit_break_continue(lines: NodeLines) -> SiteMark {
    start(lines, true)
}

/// `visitTry`: the `try`'s line. The `nop` that opens the protected region is not a line anchor;
/// it is the region's first instruction and is written where the region's label is bound.
pub(crate) fn visit_try(lines: NodeLines) -> SiteMark {
    start(lines, false)
}

#[cfg(test)]
mod tests {
    use super::{
        visit_break_continue, visit_const, visit_discarded_const, visit_try, visit_when, NodeLines,
    };

    const LINES: NodeLines = NodeLines {
        source_line: Some(7),
    };

    #[test]
    fn only_a_boolean_const_a_source_when_and_a_jump_anchor_their_line_on_a_nop() {
        assert!(visit_const(true, LINES).nop_after);
        assert!(!visit_const(false, LINES).nop_after);
        assert!(visit_discarded_const(LINES).nop_after);
        assert!(visit_when(true, LINES).nop_after);
        assert!(!visit_when(false, LINES).nop_after);
        assert!(visit_break_continue(LINES).nop_after);
        assert!(!visit_try(LINES).nop_after);
    }

    #[test]
    fn every_site_marks_the_start_line_and_never_the_end() {
        for mark in [
            visit_const(true, LINES),
            visit_when(false, LINES),
            visit_break_continue(LINES),
            visit_try(LINES),
        ] {
            assert_eq!(mark.line, Some(7));
        }
    }
}
