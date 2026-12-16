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

/// Byte offsets retained only for an actualized default copied between files. Backends can
/// choose how to interpret them without changing the preserved source origins.
#[derive(Clone, Debug, Eq, PartialEq)]
struct CopiedDefaultDebugOffsets {
    source: SourceFileId,
    target: SourceFileId,
    expressions: Vec<(usize, [Option<u32>; 3])>,
    statements: Vec<(usize, [Option<u32>; 2])>,
}

/// A body's line-only source metadata: one entry per expression and statement, the file's line
/// count, and a local callable's closing line.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(super) struct FirBodyDebugLines {
    /// Physical source-line count for debug output; it carries no source lookup capability.
    source_line_count: u32,
    expressions: Vec<FirExpressionDebugLines>,
    statements: Vec<FirStatementDebugLines>,
    copied_default: Option<Box<CopiedDefaultDebugOffsets>>,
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
            + self.copied_default.as_ref().map_or(0, |copied| {
                std::mem::size_of::<CopiedDefaultDebugOffsets>()
                    + copied.expressions.len() * std::mem::size_of::<(usize, [Option<u32>; 3])>()
                    + copied.statements.len() * std::mem::size_of::<(usize, [Option<u32>; 2])>()
            })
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

    pub(crate) fn record_copied_debug_offsets(
        &mut self,
        file: &crate::ast::File,
        source: SourceFileId,
        target: SourceFileId,
        origins: &OriginStore,
    ) {
        let written_span = |origin| {
            origins
                .source_span(origin)
                .and_then(|(owner, span)| (owner == source).then_some(span))
        };
        let mut copied = CopiedDefaultDebugOffsets {
            source,
            target,
            expressions: Vec::new(),
            statements: Vec::new(),
        };
        for (index, (expression, lines)) in self
            .expressions
            .iter()
            .zip(&self.debug_lines.expressions)
            .enumerate()
        {
            if let Some(span) = written_span(expression.origin) {
                let offsets = [
                    (lines.start != 0).then_some(span.lo),
                    (lines.source != 0).then(|| {
                        file.expression_at_span(span).map_or(span.lo, |raw| {
                            file.expression_source_span(crate::ast::ExprId(raw)).lo
                        })
                    }),
                    (lines.end != 0).then_some(span.hi),
                ];
                if offsets.iter().any(Option::is_some) {
                    copied.expressions.push((index, offsets));
                }
            }
        }
        for (index, (statement, lines)) in self
            .statements
            .iter()
            .zip(&self.debug_lines.statements)
            .enumerate()
        {
            if let Some(span) = written_span(statement.origin) {
                let source = (lines.source != 0).then_some(span.lo);
                let target = (lines.target != 0)
                    .then(|| file.statement_at_span(span))
                    .flatten()
                    .and_then(|id| file.assignment_target_spans.get(&id))
                    .map(|span| span.lo);
                if source.is_some() || target.is_some() {
                    copied.statements.push((index, [source, target]));
                }
            }
        }
        self.debug_lines.copied_default = Some(Box::new(copied));
        self.for_each_nested_debug_body(|body| {
            body.record_copied_debug_offsets(file, source, target, origins);
        });
    }

    pub(crate) fn place_copied_debug_lines(
        &mut self,
        line_at: &mut impl FnMut(SourceFileId, SourceFileId, u32) -> u32,
    ) {
        let Some(copied) = self.debug_lines.copied_default.take() else {
            return;
        };
        let CopiedDefaultDebugOffsets {
            source,
            target,
            expressions,
            statements,
        } = *copied;
        let mut place = |line: &mut u32, offset| {
            if let Some(offset) = offset {
                *line = line_at(source, target, offset);
            }
        };
        for (id, [start, source, end]) in expressions {
            let lines = &mut self.debug_lines.expressions[id];
            place(&mut lines.start, start);
            place(&mut lines.source, source);
            place(&mut lines.end, end);
        }
        for (id, [source, target]) in statements {
            let lines = &mut self.debug_lines.statements[id];
            place(&mut lines.source, source);
            place(&mut lines.target, target);
        }
        self.for_each_nested_debug_body(|body| body.place_copied_debug_lines(line_at));
    }

    fn for_each_nested_debug_body(&mut self, mut visit: impl FnMut(&mut FirBody)) {
        for expression in &mut self.expressions {
            if let FirExprKind::Lambda { body, .. } = &mut expression.kind {
                visit(body);
            }
        }
        for statement in &mut self.statements {
            if let FirStatementKind::LocalFunction { body, .. } = &mut statement.kind {
                visit(body);
            }
        }
        for body in &mut self.inline_nested_declaration_bodies {
            visit(body);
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
                            SyntheticOriginKind::ContextArgument
                            | SyntheticOriginKind::ScriptReceiver
                            | SyntheticOriginKind::DelegateNullThisRef,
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
