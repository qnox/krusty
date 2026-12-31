//! `value in container` and `value !in container`, in an expression and as a `when` condition.

use super::*;

impl Parser<'_> {
    /// Parse the container of a membership check whose `in` has just been consumed, and build the
    /// check. The container is an elvis-level expression: an infix call, a range, an elvis chain.
    /// `x in 10 downTo 1 step 2` is `x in ((10 downTo 1) step 2)`, as the named checks bind more
    /// loosely than every one of them. A `..`, `..<`, `until` or `downTo` container is a range
    /// membership; any other is `container.contains(value)`, wrapped in `!` for `!in`.
    pub(super) fn parse_membership(
        &mut self,
        value: ExprId,
        start: u32,
        negated: bool,
        membership: Span,
    ) -> ExprId {
        let container = self.with_lambda_label(None, |parser| parser.parse_bp(8));
        let end = self.file.expr_spans[container.0 as usize].hi;
        let span = Span::new(start, end);
        if let Some((range_start, range_end, kind, token)) = self.range_operands(container) {
            let check = self.file.add_expr(
                Expr::InRange {
                    value,
                    start: range_start,
                    end: range_end,
                    kind,
                    negated,
                },
                span,
            );
            self.file.operator_token_spans.insert(check.0, token);
            self.file.membership_token_spans.insert(check.0, membership);
            return check;
        }
        let callee = self.file.add_expr(
            Expr::Member {
                receiver: container,
                name: "contains".to_string(),
            },
            span,
        );
        let call = self.file.add_expr(
            Expr::Call {
                callee,
                args: vec![value],
            },
            span,
        );
        self.file.operator_token_spans.insert(call.0, membership);
        if !negated {
            return call;
        }
        let negation = self.file.add_expr(
            Expr::Unary {
                op: UnOp::Not,
                operand: call,
            },
            span,
        );
        self.file
            .operator_token_spans
            .insert(negation.0, membership);
        negation
    }

    /// The bounds, kind and operator token of a container written as a range with `..`, `..<`,
    /// `until` or `downTo`. A parenthesized container is an ordinary expression whatever it
    /// contains, so `x in (a until b)` checks the call it holds and calls `contains` on its result.
    fn range_operands(&self, container: ExprId) -> Option<(ExprId, ExprId, RangeKind, Span)> {
        if self.parenthesized_expressions.contains(&container.0) {
            return None;
        }
        match self.file.expr(container) {
            Expr::RangeTo { lo, hi, kind } => {
                let token = *self.file.operator_token_spans.get(&container.0)?;
                Some((*lo, *hi, *kind, token))
            }
            Expr::Call { callee, args } if self.file.infix_calls.contains(&container.0) => {
                let [argument] = args.as_slice() else {
                    return None;
                };
                let Expr::Member { receiver, name } = self.file.expr(*callee) else {
                    return None;
                };
                let kind = match name.as_str() {
                    "until" => RangeKind::Until,
                    "downTo" => RangeKind::DownTo,
                    _ => return None,
                };
                let token = *self.file.exact_member_name_spans.get(&callee.0)?;
                Some((*receiver, *argument, kind, token))
            }
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lexer::lex;

    fn parse_file(source: &str) -> File {
        let mut diagnostics = DiagSink::new();
        let tokens = lex(source, &mut diagnostics);
        let file = parse(source, &tokens, &mut diagnostics);
        assert!(diagnostics.diags.is_empty(), "{:?}", diagnostics.diags);
        file
    }

    fn expressions(file: &File) -> impl Iterator<Item = &Expr> {
        (0..file.expr_spans.len() as u32).map(|index| file.expr(ExprId(index)))
    }

    fn member_call_names(file: &File) -> Vec<String> {
        expressions(file)
            .filter_map(|expression| match expression {
                Expr::Call { callee, .. } => match file.expr(*callee) {
                    Expr::Member { name, .. } => Some(name.clone()),
                    _ => None,
                },
                _ => None,
            })
            .collect()
    }

    #[test]
    fn an_infix_call_on_the_container_stays_inside_the_check() {
        let file = parse_file("fun f(x: Int) = x in 10 downTo 1 step 2");
        assert_eq!(member_call_names(&file), ["downTo", "step", "contains"]);
        assert!(!expressions(&file).any(|expr| matches!(expr, Expr::InRange { .. })));
    }

    #[test]
    fn a_bare_range_container_is_a_range_membership() {
        for source in [
            "fun f(x: Int) = x in 1..10",
            "fun f(x: Int) = x !in 1..<10",
            "fun f(x: Int) = x in 1 until 10",
            "fun f(x: Int) = x !in 10 downTo 1",
            "fun f(x: Int) = when (x) { in 1 until 10 -> 1 else -> 0 }",
        ] {
            let file = parse_file(source);
            assert_eq!(
                expressions(&file)
                    .filter(|expr| matches!(expr, Expr::InRange { .. }))
                    .count(),
                1,
                "{source}"
            );
        }
    }

    #[test]
    fn a_parenthesized_container_is_a_plain_container() {
        for source in [
            "fun f(x: Int) = x in (1 until 10)",
            "fun f(x: Int) = x in (1..10)",
        ] {
            let file = parse_file(source);
            assert!(
                !expressions(&file).any(|expr| matches!(expr, Expr::InRange { .. })),
                "{source}"
            );
            assert_eq!(
                member_call_names(&file).last().map(String::as_str),
                Some("contains")
            );
        }
    }

    #[test]
    fn a_dotted_until_call_is_a_plain_container() {
        let file = parse_file("fun f(x: Int) = x in 1.until(10)");
        assert_eq!(member_call_names(&file), ["until", "contains"]);
    }
}
