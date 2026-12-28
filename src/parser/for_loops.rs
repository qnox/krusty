//! `for` statements: the loop header, its range or iterable, and the destructuring a
//! `for ((a, b) in xs)` loop prepends to its body.

use super::*;

impl Parser<'_> {
    pub(super) fn parse_for(&mut self, start: Span, label: Option<String>) -> StmtId {
        self.bump(); // 'for'
        self.expect(TokenKind::LParen, "'('");
        // A destructuring loop variable — `for ((a, b) in pairs)` or `for ([a, b] in pairs)` —
        // desugars to a synthetic temp plus `val (a, b) = temp` prepended to the body (reusing the
        // `Stmt::Destructure` machinery; both forms lower to the same positional `componentN` calls,
        // so the bytecode matches kotlinc's either way).
        let close = if self.at(TokenKind::LParen) {
            Some(TokenKind::RParen)
        } else if self.at(TokenKind::LBracket) {
            // Always parse the brackets. Without the feature this is kotlinc's language-version
            // error, and the rest of the file — including declarations after the loop — stays bound.
            self.note_ungated_bracket_destructure();
            Some(TokenKind::RBracket)
        } else {
            None
        };
        let destructure: Option<DestructureEntries> = if let Some(close) = close {
            self.bump();
            let mut entries = Vec::new();
            // Parallel by-name source properties (`for ((a = prop) in …)`); `None` for a positional entry.
            let mut source_props: Vec<Option<DestructureProperty>> = Vec::new();
            let mut entry_types: Vec<Option<TypeRef>> = Vec::new();
            loop {
                // Full form (`for ([val a, val b] in …)`): each component carries its own
                // `val`/`var`. A full-form PAREN component binds by property name; the classic
                // keyword-less short form stays positional (unless the short-form flag is on).
                let kw_span = self.tok().span;
                let is_var = self.at(TokenKind::KwVar);
                let had_kw = is_var || self.at(TokenKind::KwVal);
                if had_kw {
                    if !self.syntax.name_based_destructuring && close == TokenKind::RParen {
                        self.file
                            .destructuring
                            .ungated_full_form_spans
                            .push(self.tok().span);
                    }
                    self.bump();
                }
                let annotations = self.parse_destructuring_entry_annotations();
                let ignored =
                    self.at(TokenKind::Ident) && self.text() == "_" && !self.escaped_ident();
                let n = self.ident_or_error("variable name");
                let name_span = self.declaration_name_span;
                self.hold_destructuring_entry_annotations(name_span, annotations);
                let entry_span = if had_kw { kw_span } else { name_span };
                let mut property_span = name_span;
                let mut entry_type = self
                    .eat(TokenKind::Colon)
                    .then(|| self.parse_declared_type());
                let implicit =
                    close == TokenKind::RParen && (self.syntax.short_form_destructuring || had_kw);
                let source = self.destructure_property(
                    &n,
                    implicit,
                    close == TokenKind::RParen,
                    had_kw,
                    &mut entry_type,
                    &mut property_span,
                );
                entries.push(DestructureEntry {
                    name: n,
                    name_span,
                    entry_span,
                    property_span,
                    entry_line: 0,
                    property_line: 0,
                    mutable: is_var,
                    ignored,
                });
                source_props.push(source);
                entry_types.push(entry_type);
                if !self.eat(TokenKind::Comma) {
                    break;
                }
                if self.at(close) {
                    break;
                }
            }
            self.expect(
                close,
                if close == TokenKind::RParen {
                    "')'"
                } else {
                    "']'"
                },
            );
            Some((entries, source_props, entry_types))
        } else {
            None
        };
        let (name, name_span, ty) = match &destructure {
            Some(_) => (format!("$dest${}", start.lo), start, None),
            None => {
                let n = self.ident_or_error("loop variable");
                let name_span = self.declaration_name_span;
                let ty = self
                    .eat(TokenKind::Colon)
                    .then(|| self.parse_declared_type());
                (n, name_span, ty)
            }
        };
        self.expect(TokenKind::KwIn, "'in'");
        // Parse the iterable / range start at additive precedence so the `..`/`until`/`downTo`
        // operator is left for the `for`-specific range handling below (not swallowed into a
        // `RangeTo` value expression).
        let rstart = self.parse_bp(9);
        // A parenthesized or control-flow range bound may end on its own line before the range
        // operator. Physical newlines are allowed here; an explicit semicolon still terminates the
        // iterable expression and is deliberately left visible.
        let operator_span = self.tok().span;
        let kind = if self.eat(TokenKind::DotDot) {
            RangeKind::Through
        } else if self.eat(TokenKind::DotDotLt) {
            RangeKind::OpenEnd
        } else if self.at(TokenKind::Ident) && self.text() == "until" {
            self.bump();
            RangeKind::Until
        } else if self.at(TokenKind::Ident) && self.text() == "downTo" {
            self.bump();
            RangeKind::DownTo
        } else {
            // No range operator: a plain iterable. It may still carry trailing infix calls that the
            // bp-9 start didn't consume (`for (x in progression step 2)`, `… step 2 step 0`) — continue
            // them so the whole expression (e.g. `progression.step(2)`) becomes the ForEach iterable.
            let mut rstart = self.parse_for_trailing_infix(rstart);
            // The iterable start was parsed at additive precedence (bp 9) so the range operators above
            // stay visible. When it is a plain iterable (no range), lower-precedence operators the bp-9
            // start left behind still belong to it — notably an elvis `?:` (`for (v in foo() ?: continue)`).
            // Fold the Elvis chain here so the whole expression becomes the ForEach iterable. The
            // bp-9 range probe intentionally stopped just above the Elvis/infix boundary; the RHS
            // re-enters that boundary so chains stay right-associative and ranges bind tighter.
            while self.at(TokenKind::Question)
                && self
                    .t
                    .get(self.i + 1)
                    .is_some_and(|t| t.kind == TokenKind::Colon)
            {
                self.bump(); // '?'
                self.bump(); // ':'
                self.skip_semicolons();
                let rhs = self.parse_bp(8);
                let lspan = self.file.expr_spans[rstart.0 as usize];
                let rspan = self.file.expr_spans[rhs.0 as usize];
                rstart = self.file.add_expr(
                    Expr::Elvis { lhs: rstart, rhs },
                    Span::new(lspan.lo, rspan.hi),
                );
            }
            self.expect(TokenKind::RParen, "')'");
            let body = self.parse_loop_body();
            let (body, destructured) = self.desugar_destructure_body(&name, destructure, body);
            // Iterate over `rstart`: the checker decides whether it is a counted progression.
            return self.finish_loop(
                Stmt::ForEach {
                    name,
                    name_span,
                    ty,
                    iterable: rstart,
                    body,
                    label,
                },
                start,
                destructured,
            );
        };
        // `rangeExpression`/`infixFunctionCall` allow `NL*` after the operator.
        let rend = self.parse_bp(9);
        // A `..`/`until`/`downTo` range may be followed by ordinary infix calls (`step`, or any user
        // infix), possibly chained (`a..b step 2 step 3`). These are NOT special syntax — recognizing
        // them here by name would be the hardcode kotlinc avoids. Build the base range value and apply
        // any trailing infix generically; the result's TYPE (e.g. `IntProgression` from `step`) drives
        // the loop lowering. A bare range (no trailing infix) keeps the optimized counted `Stmt::For`.
        if self.at(TokenKind::Ident) && {
            let next = self.infix_operand_follows();
            !self.keyword_text_any(&["is", "as", "in"]) && next
        } {
            let lspan = self.file.expr_spans[rstart.0 as usize];
            let rspan = self.file.expr_spans[rend.0 as usize];
            let base_span = Span::new(lspan.lo, rspan.hi);
            // Preserve the source declaration kind: only `..`/`..<` are operators. `until` and
            // `downTo` are ordinary infix calls and must enter normal callable resolution.
            let base = match kind {
                RangeKind::Until | RangeKind::DownTo => {
                    let name = match kind {
                        RangeKind::Until => "until",
                        RangeKind::DownTo => "downTo",
                        _ => unreachable!(),
                    };
                    let callee = self.file.add_expr(
                        Expr::Member {
                            receiver: rstart,
                            name: name.to_string(),
                        },
                        base_span,
                    );
                    self.file
                        .exact_member_name_spans
                        .insert(callee.0, operator_span);
                    self.file.add_expr(
                        Expr::Call {
                            callee,
                            args: vec![rend],
                        },
                        base_span,
                    )
                }
                k => {
                    let range = self.file.add_expr(
                        Expr::RangeTo {
                            lo: rstart,
                            hi: rend,
                            kind: k,
                        },
                        base_span,
                    );
                    self.file
                        .operator_token_spans
                        .insert(range.0, operator_span);
                    range
                }
            };
            let iterable = self.parse_for_trailing_infix(base);
            self.expect(TokenKind::RParen, "')'");
            let body = self.parse_loop_body();
            let (body, destructured) = self.desugar_destructure_body(&name, destructure, body);
            return self.finish_loop(
                Stmt::ForEach {
                    name,
                    name_span,
                    ty,
                    iterable,
                    body,
                    label,
                },
                start,
                destructured,
            );
        }
        self.expect(TokenKind::RParen, "')'");
        let body = self.parse_loop_body();
        let (body, destructured) = self.desugar_destructure_body(&name, destructure, body);
        self.finish_loop(
            Stmt::For {
                name,
                name_span,
                ty,
                range: ForRange {
                    start: rstart,
                    end: rend,
                    kind,
                    operator_span,
                },
                body,
                label,
            },
            start,
            destructured,
        )
    }

    /// Finish a `for` statement, recording the destructuring statement its body opens with when
    /// its variable is a destructuring pattern.
    fn finish_loop(
        &mut self,
        statement: Stmt,
        start: Span,
        destructured: Option<StmtId>,
    ) -> StmtId {
        let statement = self.finish_stmt(statement, start);
        if let Some(destructure) = destructured {
            self.file.destructuring.loops.insert(statement, destructure);
        }
        statement
    }

    /// For a destructuring `for ((a, b) in …)`, wrap `body` in an outer block starting with
    /// `val (a, b) = <temp>` so the component names are bound from the synthetic loop variable while
    /// `{ ... }` keeps its own inner lexical scope (so body locals close before the header bindings
    /// and may shadow them, matching `kotlinc`). Returns that statement with the body, or a no-op
    /// when not destructuring.
    fn desugar_destructure_body(
        &mut self,
        temp: &str,
        destructure: Option<DestructureEntries>,
        body: ExprId,
    ) -> (ExprId, Option<StmtId>) {
        let Some((entries, source_props, entry_types)) = destructure else {
            return (body, None);
        };
        let sp = self.file.expr_spans[body.0 as usize];
        let temp_expr = self.file.add_expr(Expr::Name(temp.to_string()), sp);
        let dstmt = self.file.add_stmt(
            Stmt::Destructure {
                entries,
                init: temp_expr,
            },
            sp,
        );
        self.attach_destructuring_entry_annotations(dstmt);
        if source_props.iter().any(|s| s.is_some()) {
            self.file
                .destructuring
                .source_properties
                .insert(dstmt.0, source_props);
        }
        if entry_types.iter().any(Option::is_some) {
            self.file
                .destructuring
                .entry_types
                .insert(dstmt.0, entry_types);
        }
        let body = self.file.add_expr(
            Expr::Block {
                stmts: vec![dstmt],
                trailing: Some(body),
            },
            sp,
        );
        (body, Some(dstmt))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lexer::lex;

    #[test]
    fn destructuring_for_loop_keeps_body_block_nested() {
        let source = "\
fun sum(xs: List<Pair<Int, Int>>): Int {
    var total = 0
    for ((x, y) in xs) {
        val z = x + y
        total += z
    }
    return total
}
";
        let mut diagnostics = DiagSink::new();
        let tokens = lex(source, &mut diagnostics);
        let file = parse(source, &tokens, &mut diagnostics);
        assert_eq!(diagnostics.render("test.kt", source), "");

        let for_body = file
            .stmt_arena
            .iter()
            .find_map(|stmt| match stmt {
                Stmt::ForEach { body, .. } => Some(*body),
                _ => None,
            })
            .expect("parsed destructuring for-each loop");
        let Expr::Block { stmts, trailing } = file.expr(for_body) else {
            panic!("destructuring loop body must be an outer block");
        };
        assert_eq!(stmts.len(), 1);
        assert!(matches!(file.stmt(stmts[0]), Stmt::Destructure { .. }));
        let inner = trailing.expect("inner loop body expression");
        let Expr::Block {
            stmts: inner_stmts, ..
        } = file.expr(inner)
        else {
            panic!("braced loop body must remain an inner block");
        };
        assert!(
            matches!(file.stmt(inner_stmts[0]), Stmt::Local { name, .. } if name == "z"),
            "inner block must retain `val z` inside its own scope"
        );
    }
}
