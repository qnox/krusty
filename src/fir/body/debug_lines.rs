//! Line-only source metadata carried through consuming FIR lowering.
//!
//! These values are output facts, not source locators: they name lines, and cannot be used to
//! recover text or reparse a body. They are attached once, after checking, and travel with the body
//! into lowering so a backend can record source positions without access to the source itself.

use crate::diag::Span;

use super::*;

/// The line facts of the parsed expression at `span`, keyed the way checked FIR carries it.
fn expression_lines(file: &crate::ast::File, span: Span) -> Option<FirExpressionDebugLines> {
    let raw = file.expression_at_span(span)? as usize;
    // A qualified call, or a qualified property read, is the selector's call in kotlinc: its own
    // syntax starts at the name.
    let selector_offset = match file.expr(crate::ast::ExprId(raw as u32)) {
        crate::ast::Expr::Member { name, .. } => Some(
            file.member_name_span(crate::ast::ExprId(raw as u32), name)
                .lo,
        ),
        crate::ast::Expr::Call { callee, .. } => match file.expr(*callee) {
            crate::ast::Expr::Member { name, .. } => Some(file.member_name_span(*callee, name).lo),
            _ => None,
        },
        crate::ast::Expr::SafeCall { name, .. } => Some(
            file.member_name_span(crate::ast::ExprId(raw as u32), name)
                .lo,
        ),
        _ => None,
    };
    Some(FirExpressionDebugLines {
        selector_offset,
        start: file.expr_lines.get(raw).copied().unwrap_or(0),
        source: file.expr_source_lines.get(raw).copied().unwrap_or(0),
        end: file.expr_end_lines.get(raw).copied().unwrap_or(0),
        start_offset: span.lo,
        positionless: false,
    })
}

/// The same, for the parsed statement at `span`.
fn statement_lines(file: &crate::ast::File, span: Span) -> Option<FirStatementDebugLines> {
    let raw = file.statement_at_span(span)?;
    Some(FirStatementDebugLines {
        source: file.stmt_lines.get(raw as usize).copied().unwrap_or(0),
        // An assignment's lvalue line. A member assignment is a STATEMENT, whose only line is its
        // first, so the accessor dispatch has no line of its own to restore unless the lvalue's
        // travels with it.
        target: file.assignment_target_lines.get(&raw).copied().unwrap_or(0),
    })
}

/// Line-only source metadata for one EXPRESSION.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct FirExpressionDebugLines {
    /// The line the expression's text starts on, kotlinc's `startOffset` line: a temporary holding
    /// the expression is declared there.
    pub start: u32,
    pub source: u32,
    pub end: u32,
    /// Where the expression's source text starts in its file, kotlinc's `startOffset`: compared
    /// only with another expression of the same file.
    pub start_offset: u32,
    /// Where a qualified call's selector name starts, which kotlinc's call offsets begin at:
    /// `Sized(2)` in `lib.Sized(2)`. `None` for every other expression.
    pub selector_offset: Option<u32>,
    /// kotlinc builds this expression without source offsets, so no line may begin at it: an
    /// implicit context argument, whose call's line is marked only at its dispatch.
    pub positionless: bool,
}

/// The same, for a STATEMENT. `target` is an assignment's lvalue line — where the member it writes
/// is named — and is 0 for every other statement form.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct FirStatementDebugLines {
    pub source: u32,
    pub target: u32,
}

/// A body's line-only source metadata: one entry per expression and statement, the file's line
/// count, and a local callable's closing line.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(super) struct FirBodyDebugLines {
    /// Physical source-line count for debug output; it carries no source lookup capability.
    source_line_count: u32,
    expressions: Vec<FirExpressionDebugLines>,
    statements: Vec<FirStatementDebugLines>,
    /// 1-based line of a block body's closing `}` (0 = unknown).
    close_line: u32,
    /// 1-based line of the declaration's header, where kotlinc maps code it generates for the
    /// declaration itself ahead of the body (0 = unknown).
    header_line: u32,
}

impl FirBodyDebugLines {
    pub(super) fn add_expression(&mut self) {
        self.expressions.push(FirExpressionDebugLines::default());
    }

    pub(super) fn add_statement(&mut self) {
        self.statements.push(FirStatementDebugLines::default());
    }

    pub(super) fn payload_bytes(&self) -> usize {
        self.expressions.len() * std::mem::size_of::<FirExpressionDebugLines>()
            + self.statements.len() * std::mem::size_of::<FirStatementDebugLines>()
    }
}

impl FirBody {
    pub fn expression_debug_lines(&self, expression: FirExprId) -> FirExpressionDebugLines {
        self.debug_lines
            .expressions
            .get(expression.raw() as usize)
            .copied()
            .unwrap_or_default()
    }

    pub fn statement_debug_line(&self, statement: FirStatementId) -> u32 {
        self.statement_debug_lines(statement).source
    }

    /// The line an assignment statement's LVALUE is named on — where its write dispatches — or 0
    /// when this statement is not an assignment.
    pub fn statement_target_debug_line(&self, statement: FirStatementId) -> u32 {
        self.statement_debug_lines(statement).target
    }

    fn statement_debug_lines(&self, statement: FirStatementId) -> FirStatementDebugLines {
        self.debug_lines
            .statements
            .get(statement.raw() as usize)
            .copied()
            .unwrap_or_default()
    }

    pub const fn source_line_count(&self) -> u32 {
        self.debug_lines.source_line_count
    }

    /// The closing `}` line of this body's block or lambda, where kotlinc marks the return a body
    /// falling off its end gets; 0 when there is none.
    pub const fn close_line(&self) -> u32 {
        self.debug_lines.close_line
    }

    /// The line of the declaration's header, where kotlinc maps the code it generates for the
    /// declaration ahead of its body; 0 when there is none.
    pub const fn header_line(&self) -> u32 {
        self.debug_lines.header_line
    }

    pub(crate) fn set_header_line(&mut self, line: u32) {
        self.debug_lines.header_line = line;
    }

    pub(crate) fn set_close_line(&mut self, line: u32) {
        self.debug_lines.close_line = line;
    }

    /// JVM default dispatchers use the destination file entry with the copied expression's
    /// original offsets. Keep real source origins for diagnostics and change only emitted lines.
    pub(crate) fn rebase_copied_debug_lines(
        &mut self,
        file: &crate::ast::File,
        source: SourceFileId,
        origins: &OriginStore,
        line_at: &impl Fn(u32) -> u32,
    ) {
        let written_span = |origin| {
            origins
                .source_span(origin)
                .and_then(|(owner, span)| (owner == source).then_some(span))
        };
        for (expression, lines) in self
            .expressions
            .iter_mut()
            .zip(&mut self.debug_lines.expressions)
        {
            if let Some(span) = written_span(expression.origin) {
                if lines.start != 0 {
                    lines.start = line_at(span.lo);
                }
                if lines.source != 0 {
                    let source_offset = file.expression_at_span(span).map_or(span.lo, |raw| {
                        file.expression_source_span(crate::ast::ExprId(raw)).lo
                    });
                    lines.source = line_at(source_offset);
                }
                if lines.end != 0 {
                    lines.end = line_at(span.hi);
                }
            }
            if let FirExprKind::Lambda { body, .. } = &mut expression.kind {
                body.rebase_copied_debug_lines(file, source, origins, line_at);
            }
        }
        for (statement, lines) in self
            .statements
            .iter_mut()
            .zip(&mut self.debug_lines.statements)
        {
            if let Some(span) = written_span(statement.origin) {
                if lines.source != 0 {
                    lines.source = line_at(span.lo);
                }
                if lines.target != 0 {
                    if let Some(target) = file
                        .statement_at_span(span)
                        .and_then(|statement| file.assignment_target_spans.get(&statement))
                    {
                        lines.target = line_at(target.lo);
                    }
                }
            }
            if let FirStatementKind::LocalFunction { body, .. } = &mut statement.kind {
                body.rebase_copied_debug_lines(file, source, origins, line_at);
            }
        }
        for body in &mut self.inline_nested_declaration_bodies {
            body.rebase_copied_debug_lines(file, source, origins, line_at);
        }
    }

    pub(crate) fn attach_debug_lines(
        &mut self,
        source: SourceFileId,
        file: &crate::ast::File,
        origins: &OriginStore,
    ) {
        self.debug_lines.source_line_count = file.source_line_count;
        // `Err` for a positionless origin, which no line may begin at.
        let source_span = |origin| {
            let mut current = origin;
            loop {
                match origins.get(current) {
                    None => return Ok(None),
                    Some(Origin::Source { file, span }) => {
                        return Ok((file == source).then_some(span))
                    }
                    Some(Origin::Synthetic {
                        kind:
                            SyntheticOriginKind::ContextArgument | SyntheticOriginKind::ScriptReceiver,
                        ..
                    }) => return Err(()),
                    Some(Origin::Synthetic { cause, .. }) => current = cause,
                }
            }
        };
        self.debug_lines.expressions = self
            .expressions
            .iter()
            .map(|expression| match source_span(expression.origin) {
                Ok(span) => span
                    .and_then(|span| expression_lines(file, span))
                    .unwrap_or_default(),
                Err(()) => FirExpressionDebugLines {
                    positionless: true,
                    ..FirExpressionDebugLines::default()
                },
            })
            .collect();
        self.debug_lines.statements = self
            .statements
            .iter()
            .map(|statement| {
                source_span(statement.origin)
                    .ok()
                    .flatten()
                    .and_then(|span| statement_lines(file, span))
                    .unwrap_or_default()
            })
            .collect();
        for statement in &mut self.statements {
            if let FirStatementKind::LocalFunction { body, .. } = &mut statement.kind {
                body.attach_debug_lines(source, file, origins);
            }
        }
        for expression in &mut self.expressions {
            if let FirExprKind::Lambda { body, .. } = &mut expression.kind {
                body.attach_debug_lines(source, file, origins);
            }
        }
        for body in &mut self.inline_nested_declaration_bodies {
            body.attach_debug_lines(source, file, origins);
        }
    }
}
