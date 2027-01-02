//! What may stand between a call and its trailing lambda: labels (`run loop@{ … }`) and
//! annotations (`hold @Ann { … }`, `hold @[A B(1)] { … }`), the labels last, even with a line break
//! before the `{` that follows them. They decorate the lambda as they do one in parentheses.

use super::*;

impl Parser<'_> {
    /// Whether token `start` begins a chain of labels and annotations that ends at a lambda's `{`.
    /// `this`/`super` are excluded from the labels: `this@Outer` is a labelled receiver.
    pub(super) fn at_trailing_lambda_prefix_at(&self, start: usize) -> bool {
        let mut i = start;
        let mut seen = false;
        let mut labelled = false;
        loop {
            if self.at_label_definition_at(i)
                && !matches!(self.t[i].text(self.src), "this" | "super")
            {
                labelled = true;
                i += 2;
            } else if self.t.get(i).is_some_and(|t| t.kind == TokenKind::At) {
                // A label may follow the annotations but not precede them: `hold l@ @A { … }` is an
                // error in kotlinc, so it is not a prefix.
                if labelled {
                    return false;
                }
                i += 1;
                if self.t.get(i).is_some_and(|t| t.kind == TokenKind::LBracket) {
                    i = self.after_balanced(i, TokenKind::LBracket, TokenKind::RBracket);
                } else {
                    if !self.t.get(i).is_some_and(|t| t.kind == TokenKind::Ident) {
                        return false;
                    }
                    i += 1;
                    while self.t.get(i).is_some_and(|t| t.kind == TokenKind::Dot)
                        && self
                            .t
                            .get(i + 1)
                            .is_some_and(|t| t.kind == TokenKind::Ident)
                    {
                        i += 2;
                    }
                    if self.t.get(i).is_some_and(|t| t.kind == TokenKind::LParen) {
                        i = self.after_balanced(i, TokenKind::LParen, TokenKind::RParen);
                    }
                }
            } else {
                break;
            }
            seen = true;
        }
        seen && self.t.get(i).is_some_and(|t| t.kind == TokenKind::LBrace)
    }

    /// The index after the group opened at `open`, which closes at its matching `close`.
    fn after_balanced(&self, open: usize, opening: TokenKind, closing: TokenKind) -> usize {
        let mut depth = 0usize;
        let mut i = open;
        while let Some(token) = self.t.get(i) {
            if token.kind == opening {
                depth += 1;
            } else if token.kind == closing {
                depth -= 1;
                if depth == 0 {
                    return i + 1;
                }
            }
            i += 1;
        }
        i
    }

    /// Consume the labels and annotations [`Self::at_trailing_lambda_prefix_at`] found.
    pub(super) fn parse_trailing_lambda_prefix(
        &mut self,
        labels: &mut Vec<String>,
        annotations: &mut Vec<UseSiteAnnotation>,
    ) {
        loop {
            if self.at_label_definition_at(self.i) {
                labels.push(self.text().to_string());
                self.bump(); // label name
                self.bump(); // '@'
            } else if self.at(TokenKind::At) {
                for (annotation, arguments) in self.parse_annotation_group() {
                    annotations.push(UseSiteAnnotation {
                        annotation,
                        arguments,
                    });
                }
            } else {
                break;
            }
        }
    }

    /// One `@Name(args)` or the bracketed list `@[A B(1)]`, each entry its own annotation.
    fn parse_annotation_group(&mut self) -> Vec<(AnnotationRef, Vec<ExprId>)> {
        if !self
            .t
            .get(self.i + 1)
            .is_some_and(|t| t.kind == TokenKind::LBracket)
        {
            return match self.parse_annotation() {
                (Some(annotation), arguments) => vec![(annotation, arguments)],
                (None, _) => Vec::new(),
            };
        }
        let at = self.tok().span.lo;
        self.bump(); // '@'
        self.bump(); // '['
        let mut group = Vec::new();
        while !self.at(TokenKind::RBracket) && !self.at(TokenKind::Eof) {
            let (name, span, name_end) = self.parse_annotation_reference();
            let arguments = self.parse_annotation_args();
            let application_end = self.t[self.i.saturating_sub(1)].span.hi.max(name_end);
            if !name.is_empty() {
                group.push((
                    AnnotationRef {
                        name,
                        at,
                        name_end,
                        application_end,
                        span,
                        property_site: None,
                    },
                    arguments,
                ));
            }
        }
        self.eat(TokenKind::RBracket);
        group
    }
}
