//! Expression parsing: Pratt operators, primaries, postfixes, control-flow expressions, and branch bodies.

use super::*;

/// How deep the type-argument lookahead descends before it gives up and leaves the nesting to
/// the type parser's own guard.
const TYPE_LOOKAHEAD_DEPTH_LIMIT: u32 = 64;

mod trailing_lambda_prefix;
mod value_use;

impl Parser<'_> {
    /// The source range of a `super` reference through its `<Type>` and `@label` qualifiers, as
    /// kotlinc's `KtSuperExpression` covers them. Every other name keeps its own token.
    fn super_reference_span(&self, name: &str, token: Span) -> Span {
        if !name.starts_with("super") {
            return token;
        }
        let last = self.t[self.i.saturating_sub(1)].span;
        Span::new(token.lo, last.hi.max(token.hi))
    }

    fn parse_call_type_args(&mut self) -> Option<(Vec<TypeRef>, Span)> {
        (self.at(TokenKind::Lt) && self.lookahead_is_type_args_call())
            .then(|| self.parse_type_argument_list())
    }

    /// Record a written type-argument list, with its `<…>` span, under `key`.
    fn attach_call_type_args(&mut self, key: u32, list: Option<(Vec<TypeRef>, Span)>) {
        let Some((arguments, span)) = list.filter(|(arguments, _)| !arguments.is_empty()) else {
            return;
        };
        self.file
            .call_type_args
            .insert(key, CallTypeArguments { arguments, span });
    }

    /// Lookahead: is the `<` at the current position the start of a type-argument list that is
    /// followed by a call-like token (`(`, `{`, `.`)? Used to distinguish `a<B>(c)` (generic call)
    /// from `a < b > c` (two comparisons). Returns true without advancing `self.i`.
    fn lookahead_is_type_args_call(&self) -> bool {
        // After `>`, must be followed by `(`, a trailing lambda (`{` or `label@{`), `.`, or `::` to
        // be a generic call or a callable reference on a generic type (`A<String>::foo` — the type
        // arguments erase, so it references `A::foo`). Anything else means the `<` was a less-than
        // operator.
        self.lookahead_type_argument_list_end().is_some_and(|j| {
            matches!(
                self.t.get(j).map(|t| t.kind),
                Some(TokenKind::LParen) | Some(TokenKind::Dot) | Some(TokenKind::ColonColon)
            ) || self.at_lambda_or_labelled_lambda_at(j)
        })
    }

    /// Whether the `<` at the cursor opens type arguments on a postfix operand: a generic call, or a
    /// qualifier that ends its expression (`val u = Unit<Any>`), where `>` is followed by a token no
    /// comparison operand can start with.
    fn lookahead_is_postfix_type_arguments(&self) -> bool {
        // kotlinc takes a `<…>` after an operand as type arguments whenever it parses as a type
        // list, whatever follows: `f(a < b, c > d)` passes one `a<b, c>` qualifier and an infix
        // `d`, not two comparisons.
        self.lookahead_type_list_after(self.i + 1, 0).is_some()
            || self.lookahead_is_postfix_type_arguments_by_follow()
    }

    fn lookahead_is_postfix_type_arguments_by_follow(&self) -> bool {
        self.lookahead_type_argument_list_end().is_some_and(|j| {
            let continuation = self.t.get(j).map(|token| token.kind);
            self.newline_before_at(j)
                || self.at_lambda_or_labelled_lambda_at(j)
                || matches!(
                    continuation,
                    None | Some(TokenKind::LParen)
                        | Some(TokenKind::Dot)
                        | Some(TokenKind::ColonColon)
                        | Some(TokenKind::Semicolon)
                        | Some(TokenKind::RParen)
                        | Some(TokenKind::RBrace)
                        | Some(TokenKind::RBracket)
                        | Some(TokenKind::Comma)
                        | Some(TokenKind::Eof)
                        | Some(TokenKind::EqEq)
                        | Some(TokenKind::NotEq)
                        | Some(TokenKind::RefEq)
                        | Some(TokenKind::RefNe)
                        | Some(TokenKind::AndAnd)
                        | Some(TokenKind::OrOr)
                )
                || continuation == Some(TokenKind::Question)
                    && self
                        .t
                        .get(j + 1)
                        .is_some_and(|token| token.kind == TokenKind::Colon)
        })
    }

    /// Token index just after the `>` closing a type-argument list whose first token is at `j`,
    /// when the tokens form one under the type grammar.
    fn lookahead_type_list_after(&self, mut j: usize, depth: u32) -> Option<usize> {
        loop {
            j = self.lookahead_type_projection_end(j, depth)?;
            match self.t.get(j)?.kind {
                TokenKind::Comma => {
                    j += 1;
                    if self.t.get(j)?.kind == TokenKind::Gt {
                        return Some(j + 1);
                    }
                }
                TokenKind::Gt => return Some(j + 1),
                _ => return None,
            }
        }
    }

    fn token_spells_at(&self, index: usize, spelling: &str) -> bool {
        self.t.get(index).is_some_and(|token| {
            token.kind == TokenKind::Ident
                && token.text(self.src) == spelling
                && !self.token_is_escaped_ident(*token)
        })
    }

    fn lookahead_type_projection_end(&self, mut j: usize, depth: u32) -> Option<usize> {
        match self.t.get(j)?.kind {
            TokenKind::Star => return Some(j + 1),
            TokenKind::KwIn => j += 1,
            TokenKind::Ident
                if self.token_spells_at(j, "out")
                    && matches!(
                        self.t.get(j + 1).map(|token| token.kind),
                        Some(TokenKind::Ident | TokenKind::LParen | TokenKind::At)
                    ) =>
            {
                j += 1;
            }
            _ => {}
        }
        self.lookahead_type_end(j, depth)
    }

    fn lookahead_type_end(&self, mut j: usize, depth: u32) -> Option<usize> {
        if depth > TYPE_LOOKAHEAD_DEPTH_LIMIT {
            return None;
        }
        while self.t.get(j)?.kind == TokenKind::At {
            j = self.lookahead_after_type_annotation(j)?;
        }
        if self.t.get(j)?.kind == TokenKind::Ident
            && self.token_spells_at(j, "suspend")
            && self.t.get(j + 1).map(|token| token.kind) == Some(TokenKind::LParen)
        {
            j += 1;
        }
        match self.t.get(j)?.kind {
            TokenKind::LParen => {
                j = self.lookahead_parenthesized_types_end(j, depth + 1)?;
                if self.t.get(j).map(|token| token.kind) == Some(TokenKind::Arrow) {
                    j = self.lookahead_type_end(j + 1, depth + 1)?;
                }
            }
            TokenKind::Ident => {
                j += 1;
                loop {
                    if self.t.get(j)?.kind == TokenKind::Lt {
                        j = self.lookahead_type_list_after(j + 1, depth + 1)?;
                    }
                    if self.t.get(j).map(|token| token.kind) != Some(TokenKind::Dot) {
                        break;
                    }
                    match self.t.get(j + 1)?.kind {
                        TokenKind::Ident => j += 2,
                        TokenKind::LParen => {
                            j = self.lookahead_parenthesized_types_end(j + 1, depth + 1)?;
                            if self.t.get(j)?.kind != TokenKind::Arrow {
                                return None;
                            }
                            j = self.lookahead_type_end(j + 1, depth + 1)?;
                            break;
                        }
                        _ => return None,
                    }
                }
            }
            _ => return None,
        }
        while self.t.get(j).map(|token| token.kind) == Some(TokenKind::Question) {
            j += 1;
        }
        if self.t.get(j).map(|token| token.kind) == Some(TokenKind::Amp) {
            j = self.lookahead_type_end(j + 1, depth + 1)?;
        }
        Some(j)
    }

    /// Token index after the `)` closing the parenthesized type list that opens at `j`.
    fn lookahead_parenthesized_types_end(&self, mut j: usize, depth: u32) -> Option<usize> {
        j += 1;
        loop {
            match self.t.get(j)?.kind {
                TokenKind::RParen => return Some(j + 1),
                TokenKind::Ident
                    if self.t.get(j + 1).map(|token| token.kind) == Some(TokenKind::Colon) =>
                {
                    j += 2;
                }
                _ => {}
            }
            j = self.lookahead_type_end(j, depth)?;
            match self.t.get(j)?.kind {
                TokenKind::Comma => j += 1,
                TokenKind::RParen => return Some(j + 1),
                _ => return None,
            }
        }
    }

    /// Token index just after the balanced `>` closing the `<` at the cursor, when everything
    /// between them can be a type argument list.
    fn lookahead_type_argument_list_end(&self) -> Option<usize> {
        let mut j = self.i + 1; // skip the opening `<`
        let mut depth = 1i32;
        loop {
            let k = self.t.get(j).map(|t| t.kind);
            match k {
                Some(TokenKind::Lt) => {
                    depth += 1;
                    j += 1;
                }
                Some(TokenKind::Gt) => {
                    depth -= 1;
                    j += 1;
                    if depth == 0 {
                        break;
                    }
                }
                // `>=` closes the last `<` if depth == 1 (e.g. `Foo<Bar>=` — not valid type args).
                // Treat as "not type args" to stay safe.
                Some(TokenKind::GtEq) => return None,
                // A type-use annotation may carry an arbitrary constant-expression argument list.
                // Skip that balanced list as one unit so operators or `>` inside it cannot be
                // mistaken for the surrounding generic delimiters. The real type parser consumes
                // and records the annotation after this lookahead commits the interpretation.
                Some(TokenKind::At) => {
                    j = self.lookahead_after_type_annotation(j)?;
                }
                // Tokens valid inside type argument lists — including a function-type argument
                // (`Foo<(A) -> B>`): its parens and arrow.
                Some(TokenKind::Ident)
                | Some(TokenKind::Dot)
                | Some(TokenKind::Comma)
                | Some(TokenKind::Star)
                | Some(TokenKind::Question)
                | Some(TokenKind::Colon)
                | Some(TokenKind::Amp)
                | Some(TokenKind::LParen)
                | Some(TokenKind::RParen)
                | Some(TokenKind::Semicolon)
                // `in` is the variance keyword in an argument projection (`Foo<in T>`); `out` is an
                // ordinary ident and already covered above.
                | Some(TokenKind::KwIn)
                | Some(TokenKind::Arrow) => {
                    j += 1;
                }
                _ => return None,
            }
        }
        Some(j)
    }

    /// Token index immediately after one type-use annotation starting at `@`, for generic-call
    /// lookahead. This recognizes the same qualified annotation name and optional argument group as
    /// [`Self::parse_type_atom`], without interpreting the arguments themselves.
    fn lookahead_after_type_annotation(&self, at: usize) -> Option<usize> {
        debug_assert_eq!(self.t.get(at)?.kind, TokenKind::At);
        let mut j = at + 1;
        if self.t.get(j)?.kind != TokenKind::Ident {
            return None;
        }
        j += 1;
        while self
            .t
            .get(j)
            .is_some_and(|token| token.kind == TokenKind::Dot)
            && self
                .t
                .get(j + 1)
                .is_some_and(|token| token.kind == TokenKind::Ident)
        {
            j += 2;
        }

        // `@Composable () -> Unit` and `@Composable (() -> Unit)?` annotate a function or
        // parenthesized type; their parentheses are the type, not annotation arguments. Mirror the
        // real parser's disambiguation exactly.
        if self
            .t
            .get(j)
            .is_some_and(|token| token.kind == TokenKind::LParen)
            && self.token_adjoins_previous(j)
            && !self.paren_group_precedes_arrow(j)
        {
            let mut paren_depth = 0u32;
            loop {
                match self.t.get(j)?.kind {
                    TokenKind::LParen => paren_depth += 1,
                    TokenKind::RParen => {
                        paren_depth = paren_depth.checked_sub(1)?;
                        j += 1;
                        if paren_depth == 0 {
                            break;
                        }
                        continue;
                    }
                    TokenKind::Eof => return None,
                    _ => {}
                }
                j += 1;
            }
        }
        while self
            .t
            .get(j)
            .is_some_and(|token| token.kind == TokenKind::Semicolon)
        {
            j += 1;
        }
        Some(j)
    }

    // ---- expressions (Pratt) ----
    pub(super) fn parse_expr(&mut self) -> ExprId {
        self.parse_bp(0)
    }

    /// Depth-guarded entry for the binary-expression parser. Ordinary expression recursion funnels
    /// through here — `parse_expr` → `parse_bp`, and nested operands
    /// (parenthesized/bracketed expressions, call arguments, prefix operands, branch bodies)
    /// re-enter via `parse_expr`. Annotation-value structures recurse outside `parse_bp`, so their
    /// entry explicitly selects the same [`ParserNesting::Expression`] lane. A left-leaning binary
    /// chain (`a && b && c`) iterates in `parse_bp_inner`'s loop and does not grow the depth; only
    /// genuinely nested expressions (`((((x))))`, `f(f(f(x)))`) do. Past [`EXPR_DEPTH_LIMIT`] the
    /// expression degrades to an error expression with a diagnostic — degrade, never crash —
    /// mirroring the checker's and lowering's `expr_depth` guards.
    pub(super) fn parse_bp(&mut self, min_bp: u8) -> ExprId {
        self.with_nesting_guard(
            ParserNesting::Expression,
            |parser, span| {
                parser
                    .file
                    .add_expr(Expr::Name("<error>".to_string()), span)
            },
            |parser| parser.parse_bp_inner(min_bp),
        )
    }

    /// Continue `lo` with the range operators that follow it: `lo..hi` and `lo..<hi`, whose bounds
    /// are additive expressions.
    fn parse_range_tail(&mut self, mut lo: ExprId) -> ExprId {
        loop {
            let kind = if self.at(TokenKind::DotDot) {
                RangeKind::Through
            } else if self.at(TokenKind::DotDotLt) {
                RangeKind::OpenEnd
            } else {
                return lo;
            };
            let lspan = self.file.expr_spans[lo.0 as usize];
            let operator = self.tok().span;
            self.bump(); // '..' / '..<'
            self.skip_semicolons();
            let hi = self.with_lambda_label(None, |parser| parser.parse_bp(9));
            let rspan = self.file.expr_spans[hi.0 as usize];
            lo = self.file.add_expr(
                Expr::RangeTo { lo, hi, kind },
                Span::new(lspan.lo, rspan.hi),
            );
            self.file.operator_token_spans.insert(lo.0, operator);
        }
    }

    fn parse_bp_inner(&mut self, min_bp: u8) -> ExprId {
        let label_mark = self.lambda_label_mark();
        let mut lhs = self.parse_prefix();
        loop {
            if self.interrupted_with_newline() {
                break;
            }
            // Elvis binds more tightly than equality/comparison/named checks and more loosely than
            // infix/range/additive expressions. Keeping it in the Pratt loop is essential:
            // `a ?: fail() != b` is `(a ?: fail()) != b`, not `a ?: (fail() != b)`.
            // Parsing the RHS at the same boundary makes an Elvis chain right-associative while
            // still admitting infix/range expressions on either side.
            if min_bp <= 8
                && self.at(TokenKind::Question)
                && self
                    .t
                    .get(self.i + 1)
                    .is_some_and(|token| token.kind == TokenKind::Colon)
            {
                let lspan = self.written_operand_span(lhs);
                self.bump(); // '?'
                self.bump(); // ':'
                self.skip_semicolons();
                self.relabel_left_operand(label_mark, None);
                let rhs = self.with_lambda_label(None, |parser| parser.parse_bp(8));
                let rspan = self.file.expr_spans[rhs.0 as usize];
                lhs = self
                    .file
                    .add_expr(Expr::Elvis { lhs, rhs }, Span::new(lspan.lo, rspan.hi));
                continue;
            }
            // Prefix operators bind more tightly than casts. The grammar's `NL* asOperator NL*
            // type` continues the expression across line breaks on either side of `as`/`as?`; an
            // explicit `;` still ends it.
            let cast_at = self.i;
            if min_bp <= BP_CAST
                && self
                    .t
                    .get(cast_at)
                    .is_some_and(|token| self.token_keyword_text(*token, "as"))
            {
                self.i = cast_at;
                let lspan = self.written_operand_span(lhs);
                self.bump(); // 'as'
                let nullable = self.eat_type_nullable();
                let ty = self.parse_type();
                let end = self.t[self.i.saturating_sub(1)].span;
                lhs = self.file.add_expr(
                    Expr::As {
                        operand: lhs,
                        ty,
                        nullable,
                    },
                    Span::new(lspan.lo, end.hi),
                );
                continue;
            }
            // `is` / `!is` type test — a "named check" at comparison precedence (binding power 7).
            if min_bp <= 7 {
                let negated = if self.at(TokenKind::Ident) && self.keyword_text("is") {
                    Some(false)
                } else if self.at(TokenKind::Not)
                    && self
                        .t
                        .get(self.i + 1)
                        .is_some_and(|t| self.token_keyword_text(*t, "is"))
                {
                    Some(true)
                } else {
                    None
                };
                if let Some(negated) = negated {
                    let lspan = self.written_operand_span(lhs);
                    if negated {
                        self.bump(); // '!'
                    }
                    self.bump(); // 'is'
                    let ty = self.parse_type();
                    let end = self.t[self.i.saturating_sub(1)].span;
                    lhs = self.file.add_expr(
                        Expr::Is {
                            operand: lhs,
                            ty,
                            negated,
                        },
                        Span::new(lspan.lo, end.hi),
                    );
                    continue;
                }
            }
            // `in` / `!in` membership — a "named check" at comparison precedence (bp 7). A range RHS
            // (`a..b`, `a until b`, `a downTo b`) becomes `Expr::InRange`; any other RHS becomes
            // `container.contains(value)` (`!in` wraps it in `!`).
            if min_bp <= 7 {
                let in_negated = if self.at(TokenKind::KwIn) {
                    Some(false)
                } else if self.at(TokenKind::Not)
                    && self
                        .t
                        .get(self.i + 1)
                        .is_some_and(|t| t.kind == TokenKind::KwIn)
                {
                    Some(true)
                } else {
                    None
                };
                if let Some(negated) = in_negated {
                    let lspan = self.written_operand_span(lhs);
                    let membership_start = self.tok().span.lo;
                    if negated {
                        self.bump(); // '!'
                    }
                    let membership = Span::new(membership_start, self.tok().span.hi);
                    self.bump(); // 'in'
                    self.skip_semicolons();
                    self.relabel_left_operand(label_mark, None);
                    // the range start binds tighter than `in` (and `..`)
                    let rstart = self.with_lambda_label(None, |parser| parser.parse_bp(9));
                    let range_token = self.tok().span;
                    let kind = if self.eat(TokenKind::DotDot) {
                        Some(RangeKind::Through)
                    } else if self.eat(TokenKind::DotDotLt) {
                        Some(RangeKind::OpenEnd)
                    } else if self.at(TokenKind::Ident) && self.text() == "until" {
                        self.bump();
                        Some(RangeKind::Until)
                    } else if self.at(TokenKind::Ident) && self.text() == "downTo" {
                        self.bump();
                        Some(RangeKind::DownTo)
                    } else {
                        None
                    };
                    match kind {
                        Some(kind) => {
                            let rend = self.with_lambda_label(None, |parser| parser.parse_bp(9));
                            let end = self.file.expr_spans[rend.0 as usize];
                            lhs = self.file.add_expr(
                                Expr::InRange {
                                    value: lhs,
                                    start: rstart,
                                    end: rend,
                                    kind,
                                    negated,
                                },
                                Span::new(lspan.lo, end.hi),
                            );
                            self.file.operator_token_spans.insert(lhs.0, range_token);
                            self.file.membership_token_spans.insert(lhs.0, membership);
                        }
                        None => {
                            // `value in container` → `container.contains(value)`.
                            let cspan = self.file.expr_spans[rstart.0 as usize];
                            let callee = self.file.add_expr(
                                Expr::Member {
                                    receiver: rstart,
                                    name: "contains".to_string(),
                                },
                                Span::new(lspan.lo, cspan.hi),
                            );
                            let call = self.file.add_expr(
                                Expr::Call {
                                    callee,
                                    args: vec![lhs],
                                },
                                Span::new(lspan.lo, cspan.hi),
                            );
                            self.file.operator_token_spans.insert(call.0, membership);
                            lhs = if negated {
                                let negation = self.file.add_expr(
                                    Expr::Unary {
                                        op: UnOp::Not,
                                        operand: call,
                                    },
                                    Span::new(lspan.lo, cspan.hi),
                                );
                                self.file
                                    .operator_token_spans
                                    .insert(negation.0, membership);
                                negation
                            } else {
                                call
                            };
                        }
                    }
                    continue;
                }
            }
            // Range operators `a..b` (`rangeTo`) and `a..<b` (`rangeUntil`) as a *value*. These are
            // the only true range *operators* — `until`/`downTo`/`step` are ordinary stdlib infix
            // functions and flow through the infix-function path below. Binds tighter than infix
            // functions (so `a..b step c` is `(a..b).step(c)`) and looser than additive (operands at
            // bp 9). Builds `Expr::RangeTo`; the `for`/`in` forms are handled separately above.
            if min_bp <= 8 {
                let rkind = if self.at(TokenKind::DotDot) {
                    Some(RangeKind::Through)
                } else if self.at(TokenKind::DotDotLt) {
                    Some(RangeKind::OpenEnd)
                } else {
                    None
                };
                if let Some(kind) = rkind {
                    let lspan = self.written_operand_span(lhs);
                    let operator = self.tok().span;
                    self.bump(); // '..' / '..<'
                    self.skip_semicolons();
                    self.relabel_left_operand(label_mark, None);
                    let hi = self.with_lambda_label(None, |parser| parser.parse_bp(9));
                    let rspan = self.file.expr_spans[hi.0 as usize];
                    lhs = self.file.add_expr(
                        Expr::RangeTo { lo: lhs, hi, kind },
                        Span::new(lspan.lo, rspan.hi),
                    );
                    self.file.operator_token_spans.insert(lhs.0, operator);
                    continue;
                }
            }
            // Infix function call `a foo b` → `a.foo(b)`: a simple identifier between two operands.
            // Binds tighter than comparison (bp 7) and looser than additive (bp 9) — Kotlin's
            // `infixFunctionCall`. Resolution checks `foo` is actually an `infix`/member function.
            if min_bp <= 8 && self.at(TokenKind::Ident) {
                let name = self.text();
                // Exclude the real soft keywords only. `until`/`downTo`/`step` are ordinary stdlib
                // infix functions and parse as such here (`a until b` → `a.until(b)`); the `for`/`in`
                // forms recognize them separately before reaching this point.
                let is_soft_kw = matches!(name, "is" | "as" | "in");
                // A label after an operand is no label: kotlinc reads the identifier as the
                // operation reference and reports the `@` that follows it.
                let label_follows = self.at_label_definition_at(self.i);
                let next_starts_expr = label_follows || self.infix_operand_follows();
                if !is_soft_kw && next_starts_expr {
                    let name = name.to_string();
                    let lspan = self.written_operand_span(lhs);
                    let name_span = self.tok().span;
                    self.bump(); // infix function name
                    if label_follows {
                        // `a l@ b`: the identifier is the operation reference and the `@` after it
                        // opens an annotation that names nothing.
                        let at = self.tok().span;
                        self.file.recovered_syntax_errors.push((
                            at,
                            "Syntax error: Expected annotation identifier after '@'.",
                        ));
                        self.bump(); // '@'
                    }
                    self.skip_semicolons();
                    self.relabel_left_operand(label_mark, Some(&name));
                    // operand binds at additive precedence or tighter
                    let label = Some(name.clone());
                    let rhs = self.with_lambda_label(label, |parser| parser.parse_bp(9));
                    // The operand of an infix call is a range expression: `a to b..c` is
                    // `a to (b..c)`, as the range operator binds tighter than an infix call.
                    let rhs = self.parse_range_tail(rhs);
                    let rspan = self.file.expr_spans[rhs.0 as usize];
                    let callee = self.file.add_expr(
                        Expr::Member {
                            receiver: lhs,
                            name,
                        },
                        Span::new(lspan.lo, rspan.hi),
                    );
                    self.file
                        .exact_member_name_spans
                        .insert(callee.0, name_span);
                    lhs = self.file.add_expr(
                        Expr::Call {
                            callee,
                            args: vec![rhs],
                        },
                        Span::new(lspan.lo, rspan.hi),
                    );
                    self.file.infix_calls.insert(lhs.0);
                    if matches!(self.file.expr(rhs), Expr::Lambda { .. })
                        && !self.parenthesized_expressions.contains(&rhs.0)
                    {
                        self.file.lambda_only_calls.insert(lhs.0);
                    }
                    continue;
                }
            }
            let op = match infix_op(self.kind()) {
                Some(o) => o,
                None => break,
            };
            let (lbp, rbp) = infix_bp(op);
            if lbp < min_bp {
                break;
            }
            let op_span = self.tok().span;
            self.bump();
            self.skip_semicolons();
            self.relabel_left_operand(label_mark, None);
            let rhs = self.with_lambda_label(None, |parser| parser.parse_bp(rbp));
            let lspan = self.written_operand_span(lhs);
            let rspan = self.file.expr_spans[rhs.0 as usize];
            lhs = self.file.add_expr(
                Expr::Binary {
                    op,
                    lhs,
                    rhs,
                    operator_span: op_span,
                },
                Span::new(lspan.lo, rspan.hi),
            );
        }
        lhs
    }

    fn parse_prefix(&mut self) -> ExprId {
        let start = self.tok().span;
        // Named context parameters on an anonymous function expression:
        // `context(x: C) fun () = …`. `context(...)` remains an ordinary call unless the balanced
        // parameter list is followed by `fun`.
        if self.at(TokenKind::Ident)
            && self.keyword_text("context")
            && self
                .t
                .get(self.i + 1)
                .is_some_and(|token| token.kind == TokenKind::LParen)
        {
            if let Some(mut after) = self.context_parameter_list_end_at(self.i + 1) {
                while self
                    .t
                    .get(after)
                    .is_some_and(|token| token.kind == TokenKind::Semicolon)
                {
                    after += 1;
                }
                if self
                    .t
                    .get(after)
                    .is_some_and(|token| token.kind == TokenKind::KwFun)
                {
                    self.bump(); // `context`
                    let context_params = self.parse_param_list();
                    self.skip_semicolons();
                    return self.parse_anon_fun(context_params);
                }
            }
        }
        // Expression annotations decorate the following expression and do not change its value:
        // `@Ann fun() { … }`, `@Ann { … }`, `@Ann value`. Parse their arguments through the
        // ordinary annotation grammar, then continue with the same prefix-expression parser so
        // annotations compose with labels, unary operators, and anonymous functions.
        if self.at(TokenKind::At) {
            let mut annotations = Vec::new();
            while self.at(TokenKind::At) {
                let (annotation, arguments) = self.parse_annotation();
                if let Some(annotation) = annotation {
                    annotations.push(UseSiteAnnotation {
                        annotation,
                        arguments,
                    });
                }
                self.skip_semicolons();
            }
            let expression = self.parse_prefix();
            if !annotations.is_empty() {
                self.file
                    .expression_annotations
                    .entry(expression)
                    .or_default()
                    .extend(annotations);
            }
            return expression;
        }
        // A jump operand is a full expression, including an elvis chain.
        if self.at(TokenKind::Ident) && self.keyword_text("throw") {
            self.bump(); // 'throw'
            let operand = self.parse_expr();
            let end = self.file.expr_spans[operand.0 as usize];
            return self
                .file
                .add_expr(Expr::Throw { operand }, Span::new(start.lo, end.hi));
        }
        // `break`/`continue` (with an optional `@label`) in EXPRESSION position (`m[k] ?: continue`, a
        // `when` arm). Soft keywords (Ident), like `throw`; bottom type `Nothing`. A statement-position
        // `break`/`continue` is handled earlier in `parse_stmt` (→ `Stmt::Break`/`Continue`).
        if self.at(TokenKind::Ident)
            && (self.keyword_text("break") || self.keyword_text("continue"))
        {
            let is_break = self.keyword_text("break");
            let mut end = self.tok().span; // the `break`/`continue` token
            self.bump(); // 'break' / 'continue'
            let label = if self.at_label_reference() {
                self.bump();
                if self.at(TokenKind::Ident) {
                    let l = self.text().to_string();
                    end = self.tok().span; // the label token
                    self.bump();
                    Some(l)
                } else {
                    None
                }
            } else {
                None
            };
            let sp = Span::new(start.lo, end.hi);
            let e = if is_break {
                Expr::Break { label }
            } else {
                Expr::Continue { label }
            };
            return self.file.add_expr(e, sp);
        }
        // `return`/`return@label value` in expression position (`x ?: return null`).
        if self.at(TokenKind::KwReturn) {
            return self.parse_return_expression(start);
        }
        // Labeled expression prefix: `label@ <expr>` (`l1@ "s"`, `x@ (1L + 2)`, `l@ { … }`). A label
        // names the following expression as a target for a non-local `return@label`/`break@label`; on a
        // plain expression it is a semantic no-op. Detected as `Ident` immediately followed by `@` — the
        // keyword-labels (`break@`, `continue@`, `return@`) are consumed by their handlers above, so any
        // `Ident @` reaching here is an expression label. Consume it and parse the labeled expression
        // (recurse so stacked labels `a@ b@ e` and a following unary/primary all flow through normally).
        // `this`/`super` are also `Ident`s but `this@Outer`/`super@Base` is a labeled RECEIVER, not a
        // labeled expression — leave those for `parse_primary` to bind the `@label` to the receiver.
        if self.at_label_definition_at(self.i) && !self.keyword_text_any(&["this", "super"]) {
            // Consume the WHOLE label chain (`a@ b@ e`) iteratively before the single re-entry:
            // per-label self-recursion here would be an unguarded, un-grown stack path — a long
            // machine-generated label chain must degrade like any other deep nesting, and after
            // this loop the re-entry cannot reach this branch again (the next token is no label).
            let mut labels = Vec::new();
            while self.at_label_definition_at(self.i) && !self.keyword_text_any(&["this", "super"])
            {
                labels.push(self.text().to_string());
                self.bump(); // label name
                self.bump(); // '@'
            }
            let labelled = self.parse_prefix();
            self.record_lambda_labels(labelled, labels);
            return labelled;
        }
        let unop = match self.kind() {
            TokenKind::Minus => Some(UnOp::Neg),
            TokenKind::Not => Some(UnOp::Not),
            TokenKind::Plus => Some(UnOp::Plus),
            _ => None,
        };
        if let Some(op) = unop {
            self.bump();
            // Kotlin: `-2147483648` is `Int.MIN_VALUE` (an `Int`), even though the bare literal
            // `2147483648` overflows `Int` and is otherwise a `Long`. Fold this one case so the
            // negation keeps `Int` type (a `when (x: Int)` branch / `val i: Int = -2147483648`).
            if matches!(op, UnOp::Neg)
                && self.at(TokenKind::IntLit)
                && parse_int_literal(self.text()) == 2147483648
            {
                let lit_span = self.tok().span;
                self.bump();
                return self.file.add_expr(
                    Expr::IntLit(i32::MIN as i64),
                    Span::new(start.lo, lit_span.hi),
                );
            }
            let operand = self.parse_bp(BP_PREFIX);
            // The operation ends where its operand is written to end: a parenthesized operand
            // keeps no node, so its closing parenthesis is the last token consumed.
            let end = self.file.expr_spans[operand.0 as usize]
                .hi
                .max(self.t[self.i.saturating_sub(1)].span.hi);
            return self
                .file
                .add_expr(Expr::Unary { op, operand }, Span::new(start.lo, end));
        }
        // Prefix `++target` / `--target` as a value (the new value). Statement position is intercepted
        // in `parse_stmt` before reaching here, so this fires only when used as a value.
        if self.at(TokenKind::PlusPlus) || self.at(TokenKind::MinusMinus) {
            let dec = self.at(TokenKind::MinusMinus);
            self.bump();
            let target = self.parse_bp(BP_PREFIX);
            let end = self.file.expr_spans[target.0 as usize];
            let expression = self.file.add_expr(
                Expr::IncDec {
                    target,
                    dec,
                    prefix: true,
                },
                Span::new(start.lo, end.hi),
            );
            return if matches!(self.file.expr(target), Expr::Name(_)) {
                expression
            } else if matches!(self.file.expr(target), Expr::SafeIndex { .. }) {
                self.safe_index_incdec(expression, target, dec, true)
            } else {
                self.incdec_access_value_expr(expression, target, dec, true, start)
            };
        }
        let primary = self.parse_primary();
        self.parse_postfix(primary)
    }

    fn at_lambda_or_labelled_lambda_at(&self, mut i: usize) -> bool {
        while self.at_label_definition_at(i)
            && !matches!(self.t[i].text(self.src), "this" | "super")
        {
            i += 2;
        }
        self.t.get(i).is_some_and(|t| t.kind == TokenKind::LBrace)
    }

    /// Record the explicit label of `expr` when it is a lambda literal. On any other expression a
    /// label is a semantic no-op; on a lambda it REPLACES the implicit callee-name label that a
    /// `return@…` inside the body targets. A chain (`a@ b@ { … }`) keeps the INNERMOST label — the one
    /// written closest to the lambda — since the table holds one label per lambda.
    fn record_lambda_labels(&mut self, expr: ExprId, labels: Vec<String>) {
        if labels.is_empty() || !matches!(self.file.expr(expr), Expr::Lambda { .. }) {
            return;
        }
        for label in labels {
            self.file.lambda_labels.insert(expr.0, label);
        }
    }

    fn parse_postfix(&mut self, mut lhs: ExprId) -> ExprId {
        // Explicit type arguments parsed just before a call paren (`foo<Int>(…)`), attached to the
        // call once it is built so a constructor instantiation (`ArrayList<Int>()`) keeps its args.
        let mut pending_targs: Option<(Vec<TypeRef>, Span)> = None;
        // Labels consumed just before a trailing lambda (`run outer@{ … }`), attached to the lambda
        // once it is parsed so a `return@outer` inside it finds its target.
        let mut pending_lambda_labels: Vec<String> = Vec::new();
        // Annotations written before a trailing lambda (`hold @Ann { … }`), which decorate it as
        // they do a lambda in parentheses.
        let mut pending_lambda_annotations: Vec<UseSiteAnnotation> = Vec::new();
        let mut lambda_follows_prefix = false;
        loop {
            if std::mem::take(&mut lambda_follows_prefix) {
                // fall through to the `{` the prefix leads to
            } else if self.interrupted_with_newline() {
                break;
            }
            match self.kind() {
                // Postfix `target++` / `target--` as a value (the old value). In statement position
                // `parse_stmt` re-routes the resulting `IncDec` to the statement path.
                TokenKind::PlusPlus | TokenKind::MinusMinus => {
                    let dec = self.at(TokenKind::MinusMinus);
                    let lspan = self.written_operand_span(lhs);
                    let end = self.tok().span;
                    self.bump();
                    let target = lhs;
                    let expression = self.file.add_expr(
                        Expr::IncDec {
                            target,
                            dec,
                            prefix: false,
                        },
                        Span::new(lspan.lo, end.hi),
                    );
                    lhs = if matches!(self.file.expr(target), Expr::Name(_)) {
                        expression
                    } else if matches!(self.file.expr(target), Expr::SafeIndex { .. }) {
                        self.safe_index_incdec(expression, target, dec, false)
                    } else {
                        self.incdec_access_value_expr(expression, target, dec, false, lspan)
                    };
                }
                // `!!` not-null assertion in postfix position = two consecutive `Not` tokens.
                TokenKind::Not
                    if self
                        .t
                        .get(self.i + 1)
                        .is_some_and(|t| t.kind == TokenKind::Not) =>
                {
                    let lspan = self.written_operand_span(lhs);
                    self.bump();
                    let end = self.tok().span;
                    self.bump();
                    lhs = self
                        .file
                        .add_expr(Expr::NotNull { operand: lhs }, Span::new(lspan.lo, end.hi));
                }
                // `?.` safe call: `recv?.name` or `recv?.name(args)`.
                TokenKind::Question
                    if self
                        .t
                        .get(self.i + 1)
                        .is_some_and(|t| t.kind == TokenKind::Dot) =>
                {
                    self.bump(); // '?'
                    self.bump(); // '.'
                    let name_token = self.tok();
                    let name_span = self.syntactic_ident_span(name_token);
                    let name = self.ident_or_error("member name");
                    let lspan = self.written_operand_span(lhs);
                    // kotlinc's `parseSelectorCallExpression`: a call suffix belongs to the selector
                    // only on its line; `(…)` on the next line starts a new statement.
                    let call_suffix = !self.newline_before();
                    let type_args = call_suffix.then(|| self.parse_call_type_args()).flatten();
                    let mut safe_names: Vec<Option<String>> = Vec::new();
                    let mut safe_name_spans: Vec<Option<Span>> = Vec::new();
                    let args = if call_suffix && self.at(TokenKind::LParen) {
                        self.bump();
                        let label = Some(name.clone());
                        let (args, names, name_spans) =
                            self.with_lambda_label(label, Self::parse_call_argument_list);
                        self.expect(TokenKind::RParen, "')'");
                        safe_names = names;
                        safe_name_spans = name_spans;
                        Some(args)
                    } else {
                        None
                    };
                    let end = self.t[self.i.saturating_sub(1)].span;
                    let needs_exact_name_span = name_span != name_token.span || args.is_some();
                    let safe_call = self.file.add_expr(
                        Expr::SafeCall {
                            receiver: lhs,
                            name,
                            args,
                        },
                        Span::new(lspan.lo, end.hi),
                    );
                    if needs_exact_name_span {
                        self.file
                            .exact_member_name_spans
                            .insert(safe_call.0, name_span);
                    }
                    self.attach_call_type_args(safe_call.0, type_args);
                    if safe_names.iter().any(|n| n.is_some()) {
                        self.file.call_arg_names.insert(safe_call.0, safe_names);
                        self.file
                            .call_arg_name_spans
                            .insert(safe_call.0, safe_name_spans);
                    }
                    lhs = safe_call;
                }
                // `Recv?::name` / `Recv?::class` — a callable reference / class literal on a NULLABLE
                // receiver type. The expression still names `Recv`; retain nullability sparsely on the
                // reference node so semantic selection sees `Recv?` rather than silently narrowing it.
                TokenKind::Question
                    if self
                        .t
                        .get(self.i + 1)
                        .is_some_and(|t| t.kind == TokenKind::ColonColon) =>
                {
                    let lspan = self.written_operand_span(lhs);
                    self.bump(); // '?'
                    self.bump(); // '::'
                    let class_literal = self.at(TokenKind::KwClass);
                    let name = if self.at(TokenKind::Ident) {
                        let n = self.text().to_string();
                        self.bump();
                        n
                    } else if self.at(TokenKind::KwClass) {
                        self.bump();
                        "class".to_string()
                    } else {
                        "<error>".to_string()
                    };
                    let end = self.t[self.i.saturating_sub(1)].span;
                    // Type arguments erase from the JVM owner but remain part of the semantic
                    // receiver (`Pair<String, Int>?::first` returns `String`). They belong to the
                    // receiver segment, not to the referenced member.
                    self.attach_call_type_args(lhs.0, pending_targs.take());
                    let reference = self.file.add_expr(
                        Expr::CallableRef {
                            receiver: Some(lhs),
                            name,
                        },
                        Span::new(lspan.lo, end.hi),
                    );
                    self.file
                        .nullable_callable_ref_receivers
                        .insert(reference.0);
                    if class_literal {
                        self.file.class_literal_references.insert(reference.0);
                    }
                    lhs = reference;
                }
                TokenKind::Dot => {
                    let dot_span = self.bump().span;
                    if self.eat(TokenKind::LParen) {
                        let callable = self.with_newlines_insignificant(Self::parse_expr);
                        let end = self.tok().span;
                        self.expect(TokenKind::RParen, "')'");
                        let lspan = self.written_operand_span(lhs);
                        lhs = self.file.add_expr(
                            Expr::ExtensionAccess {
                                receiver: lhs,
                                callable,
                            },
                            Span::new(lspan.lo, end.hi),
                        );
                        continue;
                    }
                    let name_token = self.tok();
                    let name_span = self.syntactic_ident_span(name_token);
                    let name = self.ident_or_error("member name");
                    let lspan = self.written_operand_span(lhs);
                    let end = self.t[self.i.saturating_sub(1)].span;
                    // In a classifier/callable-reference LHS, type arguments belong to the
                    // classifier segment immediately to their LEFT:
                    // `Outer<A>.Inner<B>::member`. Keeping them in one pending slot until the final
                    // `::` loses `Outer<A>` as soon as `<B>` is parsed. Attach each completed
                    // segment now; an ordinary generic call still consumes its pending arguments
                    // in the `(` / trailing-lambda branches below.
                    self.attach_call_type_args(lhs.0, pending_targs.take());
                    let member = self.file.add_expr(
                        Expr::Member {
                            receiver: lhs,
                            name,
                        },
                        Span::new(lspan.lo, end.hi),
                    );
                    self.file
                        .exact_member_name_spans
                        .insert(member.0, name_span);
                    if dot_span.hi != name_span.lo {
                        self.file
                            .non_adjacent_member_dot_spans
                            .push((member.0, dot_span));
                    }
                    lhs = member;
                }
                // `expr::name` or `Expr::class` — bound callable reference / class literal.
                TokenKind::ColonColon => {
                    let lspan = self.written_operand_span(lhs);
                    self.bump(); // '::'
                    let class_literal = self.at(TokenKind::KwClass);
                    let name = if self.at(TokenKind::Ident) {
                        let n = self.text().to_string();
                        self.bump();
                        n
                    } else if self.at(TokenKind::KwClass) {
                        self.bump();
                        "class".to_string()
                    } else {
                        "<error>".to_string()
                    };
                    let end = self.t[self.i.saturating_sub(1)].span;
                    // Complete the receiver classifier segment before constructing the reference.
                    // The arguments describe `A<T>` in `A<T>::member`, not the referenced member;
                    // retaining them on the receiver also preserves every applied segment in
                    // `Outer<A>.Inner<B>::member`.
                    self.attach_call_type_args(lhs.0, pending_targs.take());
                    let reference = self.file.add_expr(
                        Expr::CallableRef {
                            receiver: Some(lhs),
                            name,
                        },
                        Span::new(lspan.lo, end.hi),
                    );
                    if class_literal {
                        self.file.class_literal_references.insert(reference.0);
                    }
                    lhs = reference;
                }
                TokenKind::LParen => {
                    let open_paren = self.bump().span;
                    let label = self.lambda_label_of_callee(lhs);
                    let (args, names, name_spans) =
                        self.with_lambda_label(Some(label), Self::parse_call_argument_list);
                    let lspan = self.written_operand_span(lhs);
                    let end = self.tok().span;
                    self.expect(TokenKind::RParen, "')'");
                    let is_empty = args.is_empty();
                    let call = self.file.add_expr(
                        Expr::Call { callee: lhs, args },
                        Span::new(lspan.lo, end.hi),
                    );
                    if is_empty {
                        self.file
                            .empty_call_open_paren_spans
                            .insert(call.0, open_paren);
                    }
                    if names.iter().any(|n| n.is_some()) {
                        self.file.call_arg_names.insert(call.0, names);
                        self.file.call_arg_name_spans.insert(call.0, name_spans);
                    }
                    self.attach_call_type_args(call.0, pending_targs.take());
                    lhs = call;
                }
                // Trailing lambda: `expr { … }` / `recv.m(args) { … }` → append the lambda as the
                // last call argument (same line only, to avoid swallowing an unrelated block).
                TokenKind::LBrace if self.no_trailing_lambda => break,
                // A trailing lambda may carry an explicit LABEL (`run outer@{ … }`, `xs.sumOf s@{ … }`)
                // naming it as the target of a `return@outer` inside. Consume the label chain here so
                // the `{` still attaches to the call; without it the callee stayed a bare name and the
                // labelled block became a separate statement ("unresolved reference 'run'").
                TokenKind::Ident | TokenKind::At
                    if !self.no_trailing_lambda && self.at_trailing_lambda_prefix_at(self.i) =>
                {
                    self.parse_trailing_lambda_prefix(
                        &mut pending_lambda_labels,
                        &mut pending_lambda_annotations,
                    );
                    // The lambda may start the next line: the prefix already bound it to the call.
                    lambda_follows_prefix = true;
                    continue;
                }
                TokenKind::LBrace => {
                    let label = self.trailing_lambda_label(lhs);
                    let lambda = self.with_lambda_label(Some(label), Self::parse_lambda);
                    self.record_lambda_labels(lambda, std::mem::take(&mut pending_lambda_labels));
                    let annotations = std::mem::take(&mut pending_lambda_annotations);
                    if !annotations.is_empty() {
                        self.file
                            .expression_annotations
                            .entry(lambda)
                            .or_default()
                            .extend(annotations);
                    }
                    let lspan = self.written_operand_span(lhs);
                    let end = self.t[self.i.saturating_sub(1)].span;
                    let old = lhs;
                    // Parentheses terminate the inner call's trailing-argument eligibility. The
                    // same is true once one trailing lambda has already been attached: a following
                    // lambda invokes that call's result (`f { ... } { ... }`).
                    let append_to_existing_call = !self.parenthesized_expressions.contains(&old.0)
                        && !self.file.call_has_trailing_lambda.contains(&old.0)
                        && matches!(
                            self.file.expr(old),
                            Expr::Call { .. } | Expr::SafeCall { .. }
                        );
                    // The lambda is the whole argument list: the callee is no call yet, or a safe
                    // call `recv?.name` written without a `(…)` list.
                    let bare_trailing_lambda = !self.parenthesized_expressions.contains(&old.0)
                        && (!append_to_existing_call
                            || matches!(self.file.expr(old), Expr::SafeCall { args: None, .. }));
                    let has_named_parenthesized_args =
                        append_to_existing_call && self.file.call_arg_names.contains_key(&old.0);
                    let close_paren_end = match (self.file.expr(old), has_named_parenthesized_args)
                    {
                        (Expr::Call { .. } | Expr::SafeCall { args: Some(_), .. }, true) => {
                            Some(self.file.expr_spans[old.0 as usize].hi)
                        }
                        _ => None,
                    };
                    let rebuilt_safe_call_name_span = if append_to_existing_call {
                        if let Expr::SafeCall { name, .. } = self.file.expr(old) {
                            self.file
                                .exact_member_name_spans
                                .get(&old.0)
                                .copied()
                                .or_else(|| {
                                    let span = self.file.expr_spans[old.0 as usize];
                                    Some(Span::new(
                                        span.hi.saturating_sub(name.len() as u32),
                                        span.hi,
                                    ))
                                })
                        } else {
                            None
                        }
                    } else {
                        None
                    };
                    lhs = if append_to_existing_call {
                        match self.file.expr(old).clone() {
                            Expr::Call { callee, mut args } => {
                                args.push(lambda);
                                self.file.add_expr(
                                    Expr::Call { callee, args },
                                    Span::new(lspan.lo, end.hi),
                                )
                            }
                            // `recv?.scopeFn { … }` — the trailing lambda is the safe call's
                            // argument, not an invocation of its result. Attach it after any `(…)`
                            // arguments.
                            Expr::SafeCall {
                                receiver,
                                name,
                                args,
                            } => {
                                let mut arguments = args.unwrap_or_default();
                                arguments.push(lambda);
                                self.file.add_expr(
                                    Expr::SafeCall {
                                        receiver,
                                        name,
                                        args: Some(arguments),
                                    },
                                    Span::new(lspan.lo, end.hi),
                                )
                            }
                            _ => unreachable!("append target was checked above"),
                        }
                    } else {
                        self.file.add_expr(
                            Expr::Call {
                                callee: old,
                                args: vec![lambda],
                            },
                            Span::new(lspan.lo, end.hi),
                        )
                    };
                    if append_to_existing_call {
                        // Carry call-owned metadata only when the old call was rebuilt. For an
                        // invocation of a parenthesized result, `old` remains a live inner call and
                        // must retain its own names, spans, and explicit type arguments.
                        if let Some(mut names) = self.file.call_arg_names.remove(&old.0) {
                            names.push(None);
                            self.file.call_arg_names.insert(lhs.0, names);
                        }
                        if let Some(mut spans) = self.file.call_arg_name_spans.remove(&old.0) {
                            spans.push(None);
                            self.file.call_arg_name_spans.insert(lhs.0, spans);
                        }
                        self.file.empty_call_open_paren_spans.remove(&old.0);
                        if let Some(span) = rebuilt_safe_call_name_span {
                            self.file.exact_member_name_spans.remove(&old.0);
                            self.file.exact_member_name_spans.insert(lhs.0, span);
                        }
                        self.file.call_has_trailing_lambda.remove(&old.0);
                        if let Some(type_arguments) = self.file.call_type_args.remove(&old.0) {
                            self.file.call_type_args.insert(lhs.0, type_arguments);
                        }
                    }
                    // Mark this call as having a SYNTACTIC trailing lambda so default-omission lowering
                    // binds it to the callee's LAST parameter (preceding gaps take defaults).
                    self.file.call_has_trailing_lambda.insert(lhs.0);
                    if bare_trailing_lambda {
                        self.file.lambda_only_calls.insert(lhs.0);
                    }
                    if let Some(close_paren_end) = close_paren_end {
                        self.file
                            .trailing_call_close_paren_ends
                            .insert(lhs.0, close_paren_end);
                    }
                    // The no-parentheses `f<T>{…}` form still has pending type arguments. Type
                    // arguments already owned by a rebuilt call were moved above; an inner
                    // parenthesized call deliberately keeps its own entry.
                    self.attach_call_type_args(lhs.0, pending_targs.take());
                }
                // `array[index]` element access, or `receiver[i, j, …]` — a multi-index `get` operator.
                TokenKind::LBracket => {
                    self.bump();
                    let indices = self.with_newlines_insignificant(|parser| {
                        let mut indices = vec![parser.parse_expr()];
                        while parser.eat(TokenKind::Comma) {
                            if parser.at(TokenKind::RBracket) {
                                break; // tolerate a trailing comma
                            }
                            indices.push(parser.parse_expr());
                        }
                        indices
                    });
                    let lspan = self.written_operand_span(lhs);
                    let end = self.tok().span;
                    self.expect(TokenKind::RBracket, "']'");
                    let span = Span::new(lspan.lo, end.hi);
                    lhs = if let Some(safe_index) =
                        self.safe_index_selector(lhs, indices.clone(), span)
                    {
                        safe_index
                    } else {
                        self.file.add_expr(
                            Expr::Index {
                                array: lhs,
                                indices,
                            },
                            span,
                        )
                    };
                }
                // `expr<TypeArgs>(args)` — generic call with explicit type arguments.
                // Disambiguate from `a < b > c` (two comparisons) by checking whether a balanced
                // `>` is immediately followed by `(`, `{`, or `.` (call-like context).
                TokenKind::Lt if self.lookahead_is_postfix_type_arguments() => {
                    // Capture the explicit type arguments for the call that follows.
                    pending_targs = Some(self.parse_type_argument_list());
                }
                _ => break,
            }
        }
        // `Unit<Any>` used as a value: the arguments stay on the qualifier, for the checker to
        // reject.
        if pending_targs.is_some() {
            self.attach_call_type_args(lhs.0, pending_targs.take());
            self.file.standalone_type_argument_qualifiers.insert(lhs.0);
        }
        lhs
    }

    fn parse_primary(&mut self) -> ExprId {
        let span = self.tok().span;
        // `try { … } catch (e: T) { … }` — a soft keyword followed by a block.
        if self.at(TokenKind::Ident)
            && self.keyword_text("try")
            && self
                .t
                .get(self.i + 1)
                .is_some_and(|t| t.kind == TokenKind::LBrace)
        {
            return self.parse_try();
        }
        match self.kind() {
            // Collection-literal `[a, b, …]`. Keep the ordinary call operand layout so generic
            // expression walkers remain exhaustive; the sparse marker below tells semantic checking
            // to ignore this provisional callee and select the language-defined target factory.
            TokenKind::LBracket if self.annotation_value_context => {
                self.parse_annotation_array_literal()
            }
            TokenKind::LBracket => {
                self.bump(); // '['
                let args = self.with_newlines_insignificant(|parser| {
                    let mut args = Vec::new();
                    while !parser.at(TokenKind::RBracket) && !parser.at(TokenKind::Eof) {
                        args.push(parser.parse_expr());
                        if !parser.eat(TokenKind::Comma) {
                            break;
                        }
                    }
                    args
                });
                let end = self.tok().span;
                self.expect(TokenKind::RBracket, "']'");
                let fname = if args.is_empty() {
                    "emptyArray"
                } else {
                    "arrayOf"
                };
                let callee = self.file.add_expr(Expr::Name(fname.to_string()), span);
                let call = self
                    .file
                    .add_expr(Expr::Call { callee, args }, Span::new(span.lo, end.hi));
                self.file.collection_literal_calls.insert(call.0);
                call
            }
            TokenKind::IntLit => {
                let v = parse_int_literal(self.text());
                self.bump();
                // Values outside the i32 range are Long literals in Kotlin (no L suffix needed).
                if v > i32::MAX as i64 || v < i32::MIN as i64 {
                    self.file.add_expr(Expr::LongLit(v), span)
                } else {
                    self.file.add_expr(Expr::IntLit(v), span)
                }
            }
            TokenKind::LongLit => {
                let t = self.text();
                let v = parse_int_literal(&t[..t.len() - 1]); // strip trailing `L`
                self.bump();
                self.file.add_expr(Expr::LongLit(v), span)
            }
            TokenKind::UIntLit => {
                let v = parse_unsigned_literal_bits(self.text()); // suffix stripped inside
                self.bump();
                // A `U`-suffixed literal (no `L`) is `UInt` if it fits, else `ULong` (Kotlin's rule):
                // e.g. `0xffff_ffff_ffffU` exceeds `UInt.MAX` so it's a `ULong`.
                if v > u32::MAX as u64 {
                    self.file.add_expr(Expr::ULongLit(v as i64), span)
                } else {
                    self.file.add_expr(Expr::UIntLit(v as i64), span)
                }
            }
            TokenKind::ULongLit => {
                let v = parse_unsigned_literal_bits(self.text()) as i64;
                self.bump();
                self.file.add_expr(Expr::ULongLit(v), span)
            }
            TokenKind::DoubleLit => {
                let v = crate::lexer::without_digit_separators(self.text())
                    .parse::<f64>()
                    .unwrap_or(0.0);
                self.bump();
                self.file.add_expr(Expr::DoubleLit(v), span)
            }
            TokenKind::FloatLit => {
                // strip the trailing `f`/`F` suffix
                let t = self.text();
                let v = crate::lexer::without_digit_separators(&t[..t.len() - 1])
                    .parse::<f32>()
                    .unwrap_or(0.0);
                self.bump();
                self.file.add_expr(Expr::FloatLit(v), span)
            }
            TokenKind::StringLit => {
                let raw = self.text();
                let v = unquote(raw);
                self.bump();
                self.file.add_expr(Expr::StringLit(v), span)
            }
            TokenKind::CharLit => {
                let raw = self.text();
                let c = unquote_char(raw);
                self.bump();
                self.file.add_expr(Expr::CharLit(c), span)
            }
            TokenKind::TemplateStart | TokenKind::RawTemplateStart => self.parse_template(),
            TokenKind::KwTrue => {
                self.bump();
                self.file.add_expr(Expr::BoolLit(true), span)
            }
            TokenKind::KwFalse => {
                self.bump();
                self.file.add_expr(Expr::BoolLit(false), span)
            }
            TokenKind::KwNull => {
                self.bump();
                self.file.add_expr(Expr::NullLit, span)
            }
            // An anonymous object expression `object : Super(args)? { … }` (in value position).
            TokenKind::Ident
                if self.keyword_text("object")
                    && self.t.get(self.i + 1).is_some_and(|t| {
                        matches!(t.kind, TokenKind::Colon | TokenKind::LBrace)
                    }) =>
            {
                self.parse_anon_object(span)
            }
            // A suspending lambda literal `suspend { … }` or `suspend l@{ … }` (in value position):
            // the `suspend` modifier marks the following lambda — recorded in a side-table so the
            // checker types it as a `suspend (…) -> …` function type and the lowerer builds a
            // SuspendLambda state machine for it (otherwise it misparses as a call to `suspend`).
            TokenKind::Ident
                if self.syntax.suspend_lambda_modifier
                    && self.keyword_text("suspend")
                    && (self.at_lambda_or_labelled_lambda_at(self.i + 1)
                        || self.at_trailing_lambda_prefix_at(self.i + 1)) =>
            {
                // Labels and annotations between the modifier and the lambda (`suspend @Ann { … }`)
                // decorate it.
                self.bump();
                let mut labels = Vec::new();
                let mut annotations = Vec::new();
                self.parse_trailing_lambda_prefix(&mut labels, &mut annotations);
                let lambda = self.parse_lambda();
                self.record_lambda_labels(lambda, labels);
                self.file.suspend_lambdas.insert(lambda.0);
                if !annotations.is_empty() {
                    self.file
                        .expression_annotations
                        .entry(lambda)
                        .or_default()
                        .extend(annotations);
                }
                lambda
            }
            TokenKind::Ident => {
                let escaped = self.escaped_ident();
                let mut n = self.text().to_string();
                let reserved_underscores =
                    !n.is_empty() && n.bytes().all(|byte| byte == b'_') && !escaped;
                self.bump();
                // A TYPED super (`super<Base>.foo()`): the `<Base>` type qualifier selects WHICH
                // supertype's method to dispatch to. Encode it on the name (`super<Base>`) so the
                // checker/lowerer pick that interface's default; may be followed by a `@label`.
                if !escaped && n == "super" && self.at(TokenKind::Lt) {
                    self.bump(); // '<'
                    let ty = self.parse_qualified_name();
                    let simple = ty.rsplit('.').next().unwrap_or(&ty).to_string();
                    self.expect(TokenKind::Gt, "'>'");
                    n = format!("super<{simple}>");
                }
                // A LABELED `this`/`super` (`this@Outer`, `super@Base`): the `@label` qualifies which
                // enclosing receiver / supertype it denotes. Capture it on the name (`this@Outer`) so the
                // checker/lowerer can resolve the label; a bare `this`/`super` stays unchanged.
                if !escaped
                    && (n == "this" || n == "super" || n.starts_with("super<"))
                    && self.at_label_reference()
                    && self
                        .t
                        .get(self.i + 1)
                        .is_some_and(|t| t.kind == TokenKind::Ident)
                {
                    self.bump(); // '@'
                    let label = self.text().to_string();
                    self.bump(); // label
                    let span = self.super_reference_span(&n, span);
                    return self.file.add_expr(Expr::Name(format!("{n}@{label}")), span);
                }
                let span = self.super_reference_span(&n, span);
                let name = self.file.add_expr(Expr::Name(n), span);
                if escaped {
                    self.file.escaped_name_exprs.insert(name.0);
                }
                if reserved_underscores {
                    self.file.unescaped_underscore_names.record_reference(name);
                }
                name
            }
            TokenKind::LParen => {
                self.bump();
                let e = self.with_newlines_insignificant(Self::parse_expr);
                self.expect(TokenKind::RParen, "')'");
                let close = self.t[self.i.saturating_sub(1)].span;
                // Parentheses end a safe selector. The index becomes an ordinary subscript of the
                // nullable safe call, so a later update selects the nullable operator.
                let e = self.reopen_parenthesized_safe_index(e);
                self.parenthesized_expressions.insert(e.0);
                // An enclosing pair is recorded after this one and replaces it.
                self.file
                    .parenthesized_expression_spans
                    .insert(e.0, Span::new(span.lo, close.hi.max(span.hi)));
                e
            }
            TokenKind::KwIf => self.parse_if(),
            TokenKind::KwWhen => self.parse_when(),
            TokenKind::LBrace => self.parse_lambda(),
            // Anonymous function expression: `fun (params): T = expr` / `fun (params): T { … }`. It
            // desugars to a lambda carrying explicit parameter types; a bare `return` in the block body
            // returns from the anonymous function, exactly as it does from a lambda compiled to its own
            // `invoke`. The receiver form `fun R.(…)` is not desugared here yet.
            TokenKind::KwFun => self.parse_anon_fun(Vec::new()),
            // `::name` — top-level callable reference / class literal without a receiver.
            TokenKind::ColonColon => {
                self.bump(); // '::'
                let name_token = self.tok();
                let name_span = self.syntactic_ident_span(name_token);
                let class_literal = self.at(TokenKind::KwClass);
                let name = if self.at(TokenKind::Ident) {
                    let n = self.text().to_string();
                    self.bump();
                    n
                } else if self.at(TokenKind::KwClass) {
                    self.bump();
                    "class".to_string()
                } else {
                    "<error>".to_string()
                };
                let end = self.t[self.i.saturating_sub(1)].span;
                let reference = self.file.add_expr(
                    Expr::CallableRef {
                        receiver: None,
                        name,
                    },
                    Span::new(span.lo, end.hi),
                );
                self.file
                    .exact_member_name_spans
                    .insert(reference.0, name_span);
                if class_literal {
                    self.file.class_literal_references.insert(reference.0);
                }
                reference
            }
            _ => {
                self.diags
                    .syntax_error(span, "Syntax error: Expecting an expression.");
                self.bump();
                self.file.add_expr(Expr::Name("<error>".to_string()), span)
            }
        }
    }

    /// The span of an operand as written: a parenthesized operand starts at its opening
    /// parenthesis, where kotlinc's PSI for the enclosing operation begins.
    fn written_operand_span(&self, operand: ExprId) -> Span {
        let inner = self.file.expr_spans[operand.0 as usize];
        match self.file.parenthesized_expression_spans.get(&operand.0) {
            Some(parenthesized) if parenthesized.lo < inner.lo => {
                Span::new(parenthesized.lo, inner.hi)
            }
            _ => inner,
        }
    }

    /// The parenthesized condition of an `if`, `while` or `do`-`while`. Inside the parentheses a
    /// newline is insignificant, so the condition may start and end on a line of its own:
    /// `while (\n    true\n)`.
    pub(super) fn parse_parenthesized_condition(&mut self) -> ExprId {
        self.expect(TokenKind::LParen, "'('");
        let cond = self.with_newlines_insignificant(Self::parse_expr);
        self.expect(TokenKind::RParen, "')'");
        cond
    }

    fn parse_if(&mut self) -> ExprId {
        let start = self.tok().span;
        self.bump(); // 'if'
        let cond = self.parse_parenthesized_condition();
        // kotlinc's `parseIf`: the then-branch is missing at `else` or an explicit `;`
        // (`if (c) else x`, `if (c);`).
        let then_is_missing = self.at(TokenKind::KwElse) || self.at(TokenKind::Semicolon);
        let then_branch = if then_is_missing {
            self.empty_branch()
        } else {
            self.parse_branch(true)
        };
        // optional else (may be on the next line)
        let save = self.i;
        self.skip_semicolons();
        // An `if` used as a `when`-branch body without its own else (`when { x -> if (c) a; else -> b }`)
        // must NOT swallow the `when`'s `else` entry: an `else` immediately followed by `->` is a when
        // entry, not this `if`'s else (a real if-else branch never begins with `->`).
        let else_is_when_entry = self.at(TokenKind::KwElse) && {
            let mut j = self.i + 1;
            while self
                .t
                .get(j)
                .is_some_and(|t| t.kind == TokenKind::Semicolon)
            {
                j += 1;
            }
            self.t.get(j).is_some_and(|t| t.kind == TokenKind::Arrow)
        };
        let else_branch = if !else_is_when_entry && self.eat(TokenKind::KwElse) {
            // A `;` right after `else` leaves the else-branch missing, as no `else` at all.
            if self.at(TokenKind::Semicolon) {
                None
            } else {
                Some(self.parse_branch(true))
            }
        } else {
            self.i = save;
            None
        };
        let end = self.t[self.i.saturating_sub(1)].span;
        self.file.add_expr(
            Expr::If {
                cond,
                then_branch,
                else_branch,
                then_is_missing,
                used_as_expression: true,
            },
            Span::new(start.lo, end.hi),
        )
    }

    /// Parse a string template: `TemplateStart (StrChunk | Dollar Ident | Dollar { expr })* TemplateEnd`.
    fn parse_template(&mut self) -> ExprId {
        let start = self.tok().span;
        let unsupported = self
            .text()
            .starts_with('$')
            .then(|| self.syntax.unsupported_multi_dollar.clone())
            .flatten();
        // A raw (triple-quoted) template's chunks are verbatim — no escape processing.
        let raw = self.kind() == TokenKind::RawTemplateStart;
        self.bump(); // TemplateStart / RawTemplateStart
        let mut parts = Vec::new();
        loop {
            match self.kind() {
                TokenKind::StrChunk => {
                    let chunk_span = self.tok().span;
                    let text = self.text();
                    let piece = if raw {
                        super::raw_string_value(text)
                    } else {
                        unescape_chunk(text)
                    };
                    parts.push(TemplatePart::Str(piece, chunk_span, 0));
                    self.bump();
                }
                TokenKind::Dollar => {
                    self.bump();
                    if self.eat(TokenKind::LBrace) {
                        // `"${" NL* expression NL* "}"` — line breaks may surround the
                        // interpolated expression (a multiline lambda inside a raw template is
                        // the common shape). Plain newlines only: an explicit `;` still ends the
                        // expression and errors at the expected `}`.
                        let e = self.parse_expr();
                        self.expect(TokenKind::RBrace, "'}'");
                        parts.push(TemplatePart::Expr(e));
                    } else if self.at(TokenKind::Ident) {
                        let sp = self.tok().span;
                        let n = self.text().to_string();
                        self.bump();
                        let e = self.file.add_expr(Expr::Name(n), sp);
                        parts.push(TemplatePart::Expr(e));
                    }
                }
                TokenKind::TemplateEnd => {
                    self.bump();
                    break;
                }
                TokenKind::Eof => break,
                _ => {
                    self.bump(); // recover
                }
            }
        }
        let span = Span::new(start.lo, self.t[self.i.saturating_sub(1)].span.hi);
        if let Some(report) = unsupported {
            self.diags.report_error(span, report);
        }
        self.file.add_expr(Expr::Template(parts), span)
    }

    /// `try { … } catch (e: T) { … } …` — krusty supports one or more `catch` clauses; `finally` is
    /// rejected (it needs duplicated-block / catch-all-rethrow lowering not yet implemented).
    fn parse_try(&mut self) -> ExprId {
        let start = self.tok().span;
        self.bump(); // 'try'
        self.skip_semicolons();
        let body = self.parse_block_expr(true);
        let mut catches = Vec::new();
        let mut finally = None;
        loop {
            let save = self.i;
            self.skip_semicolons();
            if self.at(TokenKind::Ident) && self.keyword_text("catch") {
                let keyword_span = self.tok().span;
                self.bump(); // 'catch'
                self.expect(TokenKind::LParen, "'('");
                // The parameter may sit on its own line(s) inside the parens (`catch (\n e: E\n)`),
                // so skip newlines around each part exactly as an ordinary parameter list allows.
                self.skip_semicolons();
                // Annotations on the catch parameter (`catch (@Marker e: E)`): consume and discard —
                // a catch parameter is never referenced by annotation, so its markers carry no codegen.
                let param_start = self.tok().span;
                while self.at(TokenKind::At) {
                    self.parse_annotation();
                    self.skip_semicolons();
                }
                let unused =
                    self.at(TokenKind::Ident) && self.text() == "_" && !self.escaped_ident();
                let name = self.ident_or_error("catch parameter name");
                self.skip_semicolons();
                self.expect(TokenKind::Colon, "':'");
                self.skip_semicolons();
                let ty = self.parse_declared_type();
                self.skip_semicolons();
                // A trailing comma is allowed (`catch (e: E,)`), matching Kotlin's parameter lists.
                if self.eat(TokenKind::Comma) {
                    self.skip_semicolons();
                }
                self.expect(TokenKind::RParen, "')'");
                self.skip_semicolons();
                let cbody = self.parse_block_expr(true);
                let param_span = Span::new(param_start.lo, ty.span.hi);
                catches.push(CatchClause {
                    name,
                    unused,
                    ty,
                    body: cbody,
                    param_span,
                    keyword_span,
                    line: 0,
                });
            } else if self.at(TokenKind::Ident) && self.keyword_text("finally") {
                self.bump(); // 'finally'
                self.skip_semicolons();
                finally = Some(self.parse_block_expr(false));
                break; // `finally` is always last
            } else {
                self.i = save;
                break;
            }
        }
        if catches.is_empty() && finally.is_none() {
            self.diags
                .syntax_error(start, "expected 'catch' or 'finally' after try body");
        }
        let end = self.t[self.i.saturating_sub(1)].span;
        self.file.add_expr(
            Expr::Try {
                body,
                catches,
                finally,
            },
            Span::new(start.lo, end.hi),
        )
    }

    fn parse_when(&mut self) -> ExprId {
        let start = self.tok().span;
        self.bump(); // 'when'
                     // `when (val v = e) { … }` — a subject variable. Desugar to `{ val v = e; when (v) { … } }`:
                     // parse the binding here, use a `Name(v)` reference as the subject, then wrap the whole `when`
                     // in a block holding the `val` so every downstream path (smart-casts, `is` arms) sees a local.
        let mut subject_var: Option<(StmtId, ExprId)> = None;
        let subject = if self.eat(TokenKind::LParen) {
            // The subject (or subject-variable binding) may start on a fresh line: `when(\n  val v = e\n)`.
            self.skip_semicolons();
            if self.at(TokenKind::KwVal) || self.at(TokenKind::KwVar) {
                let vstart = self.tok().span;
                let is_var = self.at(TokenKind::KwVar);
                self.bump(); // 'val' / 'var'
                let name = self.ident_or_error("variable name");
                let name_span = self.declaration_name_span;
                let ty = if self.eat(TokenKind::Colon) {
                    Some(self.parse_declared_type())
                } else {
                    None
                };
                // Record the `=` the same way a statement-level local does. An explicit type
                // without that span is a deferred declaration (`val x: T` assigned later); a
                // subject binding always has an initializer.
                let operator = self.tok().span;
                self.expect(TokenKind::Eq, "'='");
                let init = self.with_newlines_insignificant(Self::parse_expr);
                self.file.value_operator_spans.insert(init.0, operator);
                self.expect(TokenKind::RParen, "')'");
                let sp = Span::new(vstart.lo, self.file.expr_spans[init.0 as usize].hi);
                let stmt = self.file.add_stmt(
                    Stmt::Local {
                        is_var,
                        name: name.clone(),
                        name_span,
                        ty,
                        init,
                    },
                    sp,
                );
                let nm = self.file.add_expr(Expr::Name(name), sp);
                subject_var = Some((stmt, nm));
                Some(nm)
            } else {
                let e = self.with_newlines_insignificant(Self::parse_expr);
                self.expect(TokenKind::RParen, "')'");
                Some(e)
            }
        } else {
            None
        };
        self.skip_semicolons();
        self.expect(TokenKind::LBrace, "'{'");
        // Only the `{…}` body restores statement-terminating line breaks; the `when` keyword and its
        // subject stay in the enclosing mode, so `f(when\n(x) { … })` reads its subject.
        let (arms, end) = self.with_newlines_significant(|parser| parser.parse_when_arms(subject));
        let span = Span::new(start.lo, end.hi);
        let when_expr = self.file.add_expr(
            Expr::When {
                subject,
                arms,
                keyword_span: start,
                used_as_expression: true,
            },
            span,
        );
        match subject_var {
            Some((stmt, _)) => {
                self.file.when_subject_variables.insert(when_expr.0);
                self.file.add_expr(
                    Expr::Block {
                        stmts: vec![stmt],
                        trailing: Some(when_expr),
                    },
                    span,
                )
            }
            None => when_expr,
        }
    }

    /// The arms of a `when` body after its `{`, through the closing `}`, and that brace's span.
    fn parse_when_arms(&mut self, subject: Option<ExprId>) -> (Vec<WhenArm>, Span) {
        let mut arms = Vec::new();
        loop {
            self.skip_semicolons();
            if self.at(TokenKind::RBrace) || self.at(TokenKind::Eof) {
                break;
            }
            let mut conditions = Vec::new();
            if self.eat(TokenKind::KwElse) {
                // else arm — no conditions
            } else {
                conditions.push(self.parse_when_condition(subject));
                while self.eat(TokenKind::Comma) {
                    self.skip_semicolons();
                    if subject.is_some() && self.at(TokenKind::Arrow) {
                        break;
                    }
                    conditions.push(self.parse_when_condition(subject));
                }
            }
            let guard = if self.eat(TokenKind::KwIf) {
                if subject.is_none() {
                    self.diags.error(
                        self.t[self.i.saturating_sub(1)].span,
                        "guard statements are only allowed in 'when' with subject.",
                    );
                } else if !self.syntax.when_guards {
                    self.diags.error(
                        self.t[self.i.saturating_sub(1)].span,
                        "when guards are disabled by the language feature set",
                    );
                }
                Some(self.parse_expr())
            } else {
                None
            };
            self.expect(TokenKind::Arrow, "'->'");
            self.skip_semicolons();
            let body = self.parse_branch(true);
            arms.push(WhenArm {
                conditions,
                guard,
                body,
            });
        }
        let end = self.tok().span;
        self.expect(TokenKind::RBrace, "'}'");
        (arms, end)
    }

    /// A single `when`-arm condition. kotlinc's `parseWhenCondition` disables newlines for the
    /// condition, so a line break inside it is whitespace (`x\n!in 1..3 ->` is one condition).
    fn parse_when_condition(&mut self, subject: Option<ExprId>) -> WhenCondition {
        self.with_newlines_insignificant(|parser| parser.parse_when_condition_operands(subject))
    }

    /// In the subject form, `is T` / `!is T` becomes a type test against the subject (`Expr::Is`
    /// whose operand is the subject expression); otherwise a value matched by `==`.
    fn parse_when_condition_operands(&mut self, subject: Option<ExprId>) -> WhenCondition {
        let negated = if self.at(TokenKind::Ident) && self.keyword_text("is") {
            Some(false)
        } else if self.at(TokenKind::Not)
            && self
                .t
                .get(self.i + 1)
                .is_some_and(|t| self.token_keyword_text(*t, "is"))
        {
            Some(true)
        } else {
            None
        };
        if let (Some(negated), Some(subj)) = (negated, subject) {
            let start = self.tok().span;
            if negated {
                self.bump(); // '!'
            }
            self.bump(); // 'is'
            let ty = self.parse_type();
            let end = self.t[self.i.saturating_sub(1)].span;
            return WhenCondition::Predicate(self.file.add_expr(
                Expr::Is {
                    operand: subj,
                    ty,
                    negated,
                },
                Span::new(start.lo, end.hi),
            ));
        }
        // `when (x) { in range -> … }` / `!in` — a membership condition on the subject (`x in range`),
        // mirroring the infix `in`/`!in` operator: a range RHS → `InRange`, any other RHS → `contains`.
        let in_negated = if self.at(TokenKind::KwIn) {
            Some(false)
        } else if self.at(TokenKind::Not)
            && self
                .t
                .get(self.i + 1)
                .is_some_and(|t| t.kind == TokenKind::KwIn)
        {
            Some(true)
        } else {
            None
        };
        if let (Some(negated), Some(subj)) = (in_negated, subject) {
            let start = self.tok().span;
            if negated {
                self.bump(); // '!'
            }
            let membership = Span::new(start.lo, self.tok().span.hi);
            let token = membership;
            self.bump(); // 'in'
            self.skip_semicolons();
            let rstart = self.parse_bp(9);
            let range_token = self.tok().span;
            let kind = if self.eat(TokenKind::DotDot) {
                Some(RangeKind::Through)
            } else if self.eat(TokenKind::DotDotLt) {
                Some(RangeKind::OpenEnd)
            } else if self.at(TokenKind::Ident) && self.text() == "until" {
                self.bump();
                Some(RangeKind::Until)
            } else if self.at(TokenKind::Ident) && self.text() == "downTo" {
                self.bump();
                Some(RangeKind::DownTo)
            } else {
                None
            };
            let expression = match kind {
                Some(kind) => {
                    let rend = self.parse_bp(9);
                    let end = self.file.expr_spans[rend.0 as usize];
                    let membership = self.file.add_expr(
                        Expr::InRange {
                            value: subj,
                            start: rstart,
                            end: rend,
                            kind,
                            negated,
                        },
                        Span::new(start.lo, end.hi),
                    );
                    self.file
                        .operator_token_spans
                        .insert(membership.0, range_token);
                    self.file.membership_token_spans.insert(membership.0, token);
                    membership
                }
                None => {
                    let cspan = self.file.expr_spans[rstart.0 as usize];
                    let callee = self.file.add_expr(
                        Expr::Member {
                            receiver: rstart,
                            name: "contains".to_string(),
                        },
                        Span::new(start.lo, cspan.hi),
                    );
                    let call = self.file.add_expr(
                        Expr::Call {
                            callee,
                            args: vec![subj],
                        },
                        Span::new(start.lo, cspan.hi),
                    );
                    self.file.operator_token_spans.insert(call.0, membership);
                    if negated {
                        let negation = self.file.add_expr(
                            Expr::Unary {
                                op: UnOp::Not,
                                operand: call,
                            },
                            Span::new(start.lo, cspan.hi),
                        );
                        self.file
                            .operator_token_spans
                            .insert(negation.0, membership);
                        negation
                    } else {
                        call
                    }
                }
            };
            return WhenCondition::Predicate(expression);
        }
        let expression = self.parse_expr();
        if subject.is_some() {
            WhenCondition::SubjectEquals(expression)
        } else {
            WhenCondition::Predicate(expression)
        }
    }

    /// A branch/body of `if`/`when`/`for`: a block, or a single statement. A bare expression keeps
    /// its value (exposed as the wrapping block's trailing value); a real statement (`return`,
    /// assignment, `s += i`, …) yields a Unit-valued block.
    /// At a `{`, whether it opens a LAMBDA (a top-level `->` precedes the matching `}`) rather than a
    /// block. Used to disambiguate a lambda branch body from a statement block.
    fn at_lambda_brace(&self) -> bool {
        self.lambda_arrow_before_close(self.i + 1)
    }

    /// Whether the supertype entry at the current position is a FUNCTION TYPE (`() -> R`, `(A) -> R`,
    /// `Recv.() -> R`, `suspend (A) -> R`) rather than a class/interface name — detected by a depth-0
    /// `->` before the entry's terminator (`,`, `{`, `by`/`where`, or end). A regular supertype (even
    /// a generic `Base<A>` or a base-class call `Base(args)`) has no top-level `->` (a lambda argument's
    /// arrow sits inside `(`/`{`, at depth > 0), so this cleanly distinguishes the two.
    pub(super) fn at_function_type_supertype(&self) -> bool {
        let mut j = self.i;
        let mut depth = 0i32;
        // Parentheses opening the entry may wrap the whole function type (`((A) -> R)`), so its
        // arrow sits as deep as they do; a type argument's arrow is below a `<` as well.
        let suspends = usize::from(self.at(TokenKind::Ident) && self.keyword_text("suspend"));
        // Annotations may stand before each of those parentheses (`(@A () -> R)`).
        let mut wrappers = 0i32;
        let mut head = self.i + suspends;
        loop {
            match self.t.get(head).map(|token| token.kind) {
                Some(TokenKind::LParen) => {
                    wrappers += 1;
                    head += 1;
                }
                Some(TokenKind::At) => match self.lookahead_after_type_annotation(head) {
                    Some(after) => head = after,
                    None => break,
                },
                _ => break,
            }
        }
        let mut brackets = 0i32;
        loop {
            // A bodyless declaration is complete at a line break that starts another declaration.
            // Do not scan into it, where its own function type or lambda may contain `->`.
            if depth == 0
                && j > self.i
                && self.newline_before_at(j)
                && self.token_starts_declaration_at(j)
            {
                return false;
            }
            match self.t.get(j).map(|t| t.kind) {
                None => return false,
                Some(TokenKind::Arrow) if depth <= wrappers && brackets == 0 => return true,
                Some(TokenKind::LBrace) if depth == 0 => return false, // class body
                // A closing `}` at depth 0 is the END of the enclosing class body — the supertype
                // clause is over. Stop here rather than decrementing into negative depth and scanning
                // on into the NEXT top-level declaration, where an unrelated `->` (a `when` arm or a
                // lambda) would be misread as this supertype's function-type arrow.
                Some(TokenKind::RBrace) if depth == 0 => return false,
                Some(TokenKind::Comma) if depth == 0 => return false, // next supertype
                Some(TokenKind::Semicolon) if depth == 0 => return false,
                // Track generic-argument brackets too (`<` is a single `Lt`, `>` a single `Gt`), so a
                // function type used as a type ARGUMENT — `Base<() -> R>` — keeps its `->` at depth > 0
                // and is NOT mistaken for a function-type supertype.
                Some(TokenKind::LParen) => depth += 1,
                Some(TokenKind::RParen) => depth -= 1,
                Some(TokenKind::LBracket | TokenKind::LBrace | TokenKind::Lt) => {
                    depth += 1;
                    brackets += 1;
                }
                Some(TokenKind::RBracket | TokenKind::RBrace | TokenKind::Gt) => {
                    depth -= 1;
                    brackets -= 1;
                }
                // `by` (delegation) / `where` (constraints) terminate a plain-name supertype entry.
                Some(TokenKind::Ident)
                    if depth == 0 && matches!(self.t[j].text(self.src), "by" | "where") =>
                {
                    return false;
                }
                _ => {}
            }
            j += 1;
        }
    }

    /// Whether the balanced parenthesized group starting at token index `at` (which must be `(`) is
    /// immediately followed by `->` — i.e. it is a function type's parameter list, not an annotation
    /// argument list. Used to disambiguate `@Ann("a") String` (annotation args) from
    /// `@Composable () -> Unit` (function type).
    pub(super) fn paren_group_precedes_arrow(&self, at: usize) -> bool {
        self.token_after_paren_group(at)
            .and_then(|after| self.t.get(after))
            .is_some_and(|token| token.kind == TokenKind::Arrow)
    }

    /// The token index following a parenthesized group beginning at `at`.
    pub(super) fn token_after_paren_group(&self, at: usize) -> Option<usize> {
        let mut j = at;
        let mut depth = 0i32;
        loop {
            match self.t.get(j).map(|t| t.kind) {
                None => return None,
                Some(TokenKind::LParen) => depth += 1,
                Some(TokenKind::RParen) => {
                    depth -= 1;
                    if depth == 0 {
                        return Some(j + 1);
                    }
                }
                _ => {}
            }
            j += 1;
        }
    }

    /// The empty block standing for a control-structure branch kotlinc's parser leaves missing.
    fn empty_branch(&mut self) -> ExprId {
        let at = self.tok().span.lo;
        self.file.add_expr(
            Expr::Block {
                stmts: Vec::new(),
                trailing: None,
            },
            Span::new(at, at),
        )
    }

    pub(super) fn parse_branch(&mut self, trailing_is_value: bool) -> ExprId {
        let branch = self.parse_branch_value(trailing_is_value);
        if !trailing_is_value {
            // A loop body evaluates for effect.
            self.mark_value_unused(branch);
        }
        branch
    }

    fn parse_branch_value(&mut self, trailing_is_value: bool) -> ExprId {
        if self.at(TokenKind::LBrace) {
            // A branch body `{ … }` is a BLOCK — unless it is a LAMBDA (`when (x) { … -> { _ -> body } }`
            // returning a function type), detected by a top-level `->` before the closing `}`.
            if self.at_lambda_brace() {
                return self.parse_lambda();
            }
            return self.parse_block_expr(trailing_is_value);
        }
        // A bare branch is an EXPRESSION position. A modifier SOFT KEYWORD that ends the line
        // (`… else value`) is a name closing the branch, and the declaration on the next line
        // belongs to the enclosing scope — but the statement parser's modifier-prefix scan looks
        // ACROSS newlines for a declaration keyword (it has to: `suspend\nfun local()` inside a
        // block is one declaration) and would swallow that next declaration into this branch.
        // The branch then had a declaration's `Unit` value, so `if (c) "s" else value` typed as
        // `Any` and the enclosing function reported a return-type mismatch pointing at a span that
        // covered the following declaration.
        if self.at_modifier() && self.newline_before_at(self.i + 1) {
            return self.parse_expr();
        }
        let start = self.tok().span;
        self.bare_branch_value = trailing_is_value;
        let s = self.parse_stmt();
        self.bare_branch_value = false;
        if let Stmt::LocalFun(function) = self.file.stmt(s) {
            if function.name != "<error>" {
                self.diags.error_named(
                    function.name_span,
                    crate::diag::names::SINGLE_ANONYMOUS_FUNCTION_WITH_NAME_ERROR,
                    "Anonymous functions with names are prohibited.",
                );
            }
        }
        // A bare expression branch stays a bare expression (its value is the branch value);
        // a real statement (`return`, assignment, `s += i`, …) becomes a Unit-valued block.
        if let Stmt::Expr(e) = self.file.stmt(s) {
            let value = *e;
            self.move_statement_annotations_to_value(s, value);
            return value;
        }
        let end = self.t[self.i.saturating_sub(1)].span;
        self.file.add_expr(
            Expr::Block {
                stmts: vec![s],
                trailing: None,
            },
            Span::new(start.lo, end.hi),
        )
    }
}
