//! kotlinc's syntactic `usedAsExpression` for `if` and `when`.
//!
//! kotlinc's raw FIR builder decides it from the node's parent alone: the statements of a block, a
//! loop body, the body of a function, accessor, constructor, initializer or lambda, and a `finally`
//! section never use their value; a branch of an `if`/`when` and the tail of a block or `try`
//! inherit the use of the construct they belong to; every other position (an operand, an
//! initializer, an argument, a `return` value, an expression body) uses it. A node is built as used,
//! and the construct that gives its value no use marks it here. No types take part, and a
//! diagnostic reads the recorded fact instead of deriving a second one.

use super::*;

impl Parser<'_> {
    /// Record that the value of `expression`, and of every `if`/`when` it passes its value on to,
    /// is not used.
    pub(in crate::parser) fn mark_value_unused(&mut self, expression: ExprId) {
        let mut pending = vec![expression];
        while let Some(current) = pending.pop() {
            match &mut self.file.expr_arena[current.0 as usize] {
                Expr::If {
                    then_branch,
                    else_branch,
                    used_as_expression,
                    ..
                } => {
                    *used_as_expression = false;
                    pending.push(*then_branch);
                    pending.extend(*else_branch);
                }
                Expr::When {
                    arms,
                    used_as_expression,
                    ..
                } => {
                    *used_as_expression = false;
                    pending.extend(arms.iter().map(|arm| arm.body));
                }
                Expr::Block { trailing, .. } => pending.extend(*trailing),
                Expr::Try { body, catches, .. } => {
                    pending.push(*body);
                    pending.extend(catches.iter().map(|clause| clause.body));
                }
                _ => {}
            }
        }
    }
}

impl File {
    /// kotlinc's syntactic `usedAsExpression` of an `if` or `when`: whether the position it stands
    /// in makes its value an expression. Every other expression is never asked.
    pub fn used_as_expression(&self, expression: ExprId) -> bool {
        match self.expr(expression) {
            Expr::If {
                used_as_expression, ..
            }
            | Expr::When {
                used_as_expression, ..
            } => *used_as_expression,
            _ => false,
        }
    }
}
