//! A method body in the tree form kotlinc's inliner works on.
//!
//! kotlinc inlines by transforming ASM `MethodNode`s: an instruction list where branch targets,
//! try/catch ranges, line numbers and local-variable ranges all hang off label nodes, and every
//! constant-pool operand is symbolic (an owner/name/descriptor, a constant value). Nothing in that
//! form depends on byte offsets or on which class's pool a body was read from, which is what lets
//! `MethodInliner` insert, delete and rewrite instructions freely and then write the result into
//! any class.
//!
//! This module is that form for krusty: [`MethodNode`] and its [`Node`]s, a reader that decodes a
//! method body against the pool of the class it was written into ([`MethodNode::read_code`]: a
//! class file's, or that of a class krusty is still writing) and an assembler that lays one out
//! again against any constant pool ([`MethodNode::assemble`]). Stack-map frames are deliberately
//! absent: kotlinc's writer recomputes them (`COMPUTE_FRAMES`) after inlining, and krusty's frame
//! computer does the same over the assembled body.
//!
//! Its consumers are the bytecode rewrites a class's methods get when it is written, which carry
//! the rewritten body in this form (see `classfile::method_rewrite`), and the unified inliner, a
//! port of kotlinc's `MethodInliner`.

mod assemble;
mod dead_lines;
mod flow;
mod nodes;
mod operand;
mod pool;
mod read;
mod stack_shape;

pub use assemble::{
    encode_instruction, AssembleError, AssembledCode, AssembledLocal, ConstantSink,
};
pub(crate) use dead_lines::{
    dead_line_resumes, drop_repeated_first_line, has_optimizable_conditions, place_dead_lines,
    remove_dead_lines, split_dead_lines, DeadLineEntry,
};
pub use flow::LabelPositions;
pub(crate) use nodes::InlineLocalRange;
pub use nodes::{Constant, Handle, Insn, LabelId, LocalVariable, MethodNode, Node, TryCatchBlock};
pub use operand::Operand;
pub use pool::{ConstantPoolView, PoolEntry};
pub use read::{CodeAttribute, MalformedCode};
pub use stack_shape::{is_terminal, stack_shapes, word_delta, Category, ShapeError};

#[cfg(test)]
mod tests;
