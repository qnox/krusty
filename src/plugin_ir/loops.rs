//! `while` and `do`-`while` loops and the jumps out of them.

use krusty_plugin_api::ir::{
    BlockIr, BlockOrigin, ExpressionIr, ExpressionKind, LoopBodyIr, LoopIr, StatementIr,
};

use super::function::{plugin_span, BodyEncoder};
use super::Refusal;
use crate::diag::Span;
use crate::fir::{ControlTargetId, FirExprId, FirExprKind, FirLoopHeader};
use crate::types::Ty;

impl BodyEncoder<'_, '_> {
    /// How many loops out from the innermost one `target` is.
    pub(super) fn loop_depth(&self, target: ControlTargetId, span: Span) -> Result<u32, Refusal> {
        let depth = self.loops.iter().rev().position(|&open| open == target);
        depth
            .map(|depth| depth as u32)
            .ok_or_else(|| self.refuse(span, "a jump out of a loop of another body"))
    }

    pub(super) fn loop_statement(
        &mut self,
        target: ControlTargetId,
        header: &FirLoopHeader,
        body: FirExprId,
        span: Span,
    ) -> Result<StatementIr, Refusal> {
        let (condition, post_test) = match header {
            FirLoopHeader::While { condition } => (*condition, false),
            FirLoopHeader::DoWhile { condition } => (*condition, true),
            _ => return Err(self.refuse(span, "a `for` loop")),
        };
        let label = self.calls.loop_label(span).map(str::to_owned);
        // A `do`-`while`'s condition sees what its body declares.
        let saved = self.values.len();
        let encoded = self.loop_parts(target, condition, body, post_test);
        self.values.truncate(saved);
        let (condition, body) = encoded?;
        // kotlinc ends a loop without a body at its condition, before a `;`.
        let written = self.raw_text.get(span.lo as usize..span.hi as usize);
        let end = match written.and_then(|text| text.strip_suffix(';')) {
            Some(text) if matches!(body, LoopBodyIr::Empty) => {
                Span::new(span.lo, span.lo + text.trim_end().len() as u32)
            }
            _ => span,
        };
        let loop_span = plugin_span(self.offsets, end);
        let encoded = ExpressionIr {
            span: loop_span,
            kind: ExpressionKind::Loop(Box::new(LoopIr {
                post_test,
                label,
                condition,
                body,
            })),
        };
        if !post_test {
            return Ok(StatementIr::Expression(encoded));
        }
        // fir2ir holds every `do`-`while` in a block of its own.
        Ok(StatementIr::Expression(ExpressionIr {
            span: loop_span,
            kind: ExpressionKind::Block(Box::new(BlockIr {
                ty: self.ty(Ty::Unit, span)?,
                origin: BlockOrigin::None,
                statements: vec![StatementIr::Expression(encoded)],
            })),
        }))
    }

    fn loop_parts(
        &mut self,
        target: ControlTargetId,
        condition: FirExprId,
        body: FirExprId,
        post_test: bool,
    ) -> Result<(ExpressionIr, LoopBodyIr), Refusal> {
        let leading = (!post_test)
            .then(|| self.expression(condition))
            .transpose()?;
        self.loops.push(target);
        let body = self.loop_body(body, post_test);
        self.loops.pop();
        let body = body?;
        let condition = match leading {
            Some(condition) => condition,
            None => self.expression(condition)?,
        };
        Ok((condition, body))
    }

    fn loop_body(&mut self, body: FirExprId, post_test: bool) -> Result<LoopBodyIr, Refusal> {
        let observed = self.observed.body;
        let Some(node) = observed.expr(body) else {
            return Err(self.refuse(Span::new(0, 0), "a loop body missing from its body"));
        };
        let span = self
            .observed
            .source_map
            .origins()
            .source_span(node.origin)
            .map_or(Span::new(0, 0), |(_, span)| span);
        let braced = self
            .raw_text
            .get(span.lo as usize..span.hi as usize)
            .is_some_and(|text| text.starts_with('{'));
        if let FirExprKind::Block { statements, result } = &node.kind {
            if braced {
                let mut encoded =
                    Vec::with_capacity(statements.len() + usize::from(result.is_some()));
                for &statement in statements.iter() {
                    encoded.push(self.statement(statement)?);
                }
                if let Some(result) = result {
                    let value = self.discarded(*result, span)?;
                    encoded.push(StatementIr::Expression(value));
                }
                let braces = plugin_span(self.offsets, span);
                // A `do`-`while`'s body is a composite, which holds its statements as written.
                let (span, statements) = match only_do_while_block(&encoded) {
                    Some((span, wrapped)) if !post_test => (span, wrapped.statements.clone()),
                    _ => (braces, encoded),
                };
                return Ok(LoopBodyIr::Braced { span, statements });
            }
            if result.is_none() {
                return match statements.as_ref() {
                    [] => Ok(LoopBodyIr::Empty),
                    [only] => match self.statement(*only)? {
                        StatementIr::Expression(body) => Ok(LoopBodyIr::Expression(body)),
                        StatementIr::Variable(_) => {
                            Err(self.refuse(span, "a declaration as a loop body"))
                        }
                    },
                    _ => Err(self.refuse(span, "an unbraced loop body of several statements")),
                };
            }
        }
        Ok(LoopBodyIr::Expression(self.discarded(body, span)?))
    }
}

/// The `do`-`while`'s block where `statements` hold nothing else. fir2ir makes that block the braced
/// block around it, rather than nesting one in the other.
fn only_do_while_block(
    statements: &[StatementIr],
) -> Option<(krusty_plugin_api::ir::Span, &BlockIr)> {
    let [StatementIr::Expression(only)] = statements else {
        return None;
    };
    let ExpressionKind::Block(block) = &only.kind else {
        return None;
    };
    let [StatementIr::Expression(ExpressionIr {
        kind: ExpressionKind::Loop(loop_ir),
        ..
    })] = block.statements.as_slice()
    else {
        return None;
    };
    loop_ir.post_test.then_some((only.span, block))
}

/// `block`, or the `do`-`while` block that is all it holds.
pub(super) fn merged_do_while_block(block: ExpressionIr) -> ExpressionIr {
    let ExpressionKind::Block(outer) = &block.kind else {
        return block;
    };
    match only_do_while_block(&outer.statements) {
        Some((span, inner)) => ExpressionIr {
            span,
            kind: ExpressionKind::Block(Box::new(inner.clone())),
        },
        None => block,
    }
}
