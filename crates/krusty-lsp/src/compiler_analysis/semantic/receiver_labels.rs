//! Receiver keyword and `@label` semantic token classification.

use krusty::diag::Span;
use krusty::frontend::FrontendNameTokenKind;

use super::{HighlightKind, SemanticClassifier};

impl SemanticClassifier<'_> {
    pub(super) fn mark_parsed_label(&mut self, owner: Span, label: &str, return_label: bool) {
        let Some(index) = self.parsed_label_index(owner, label) else {
            return;
        };
        if return_label {
            let span = Span::new(self.tokens[index - 1].span.lo, self.tokens[index].span.hi);
            self.mark_index_span(index, span, HighlightKind::Function, 0);
        } else {
            self.classified[index] = None;
        }
    }

    pub(super) fn parsed_label_index(&self, owner: Span, label: &str) -> Option<usize> {
        self.tokens.iter().enumerate().find_map(|(index, token)| {
            let name = self.tokens.get(index + 1)?;
            (token.kind == FrontendNameTokenKind::At
                && token.span.lo >= owner.lo
                && name.span.hi <= owner.hi
                && token.span.hi == name.span.lo
                && name.kind == FrontendNameTokenKind::Ident
                && name.text(self.source) == label)
                .then_some(index + 1)
        })
    }

    pub(super) fn mark_receiver_label(&mut self, receiver_span: Span, receiver: &str, label: &str) {
        let owner = self.receiver_name_span(receiver_span.lo);
        let supertype = receiver
            .strip_prefix("super<")
            .and_then(|receiver| receiver.strip_suffix('>'));
        let (receiver_kind, receiver_modifiers) = if let Some(supertype) = supertype {
            let (kind, modifiers) = self.type_token(supertype, receiver_span.lo);
            self.mark_named_in_span(owner, supertype, kind, modifiers, false);
            (kind, modifiers)
        } else {
            self.type_token(label, receiver_span.lo)
        };
        // The expression spans its `<Type>` and `@label` qualifiers; the receiver token is only
        // the `this`/`super` keyword.
        let keyword_len = if receiver.starts_with("super") {
            "super"
        } else {
            "this"
        }
        .len() as u32;
        let keyword = Span::new(receiver_span.lo, receiver_span.lo + keyword_len);
        self.mark_exact(keyword, receiver_kind, receiver_modifiers);
        if let Some(index) = self.parsed_label_index(owner, label) {
            let (kind, modifiers) = self.type_token(label, self.tokens[index].span.lo);
            let span = Span::new(self.tokens[index - 1].span.lo, self.tokens[index].span.hi);
            self.mark_index_span(index, span, kind, modifiers);
        }
    }

    pub(super) fn has_expression_label_before(&self, span: Span) -> bool {
        let Some(index) = self.tokens.iter().position(|token| token.span == span) else {
            return false;
        };
        index >= 2
            && self.tokens[index - 1].kind == FrontendNameTokenKind::At
            && self.tokens[index - 2].kind == FrontendNameTokenKind::Ident
            && self.tokens[index - 2].span.hi == self.tokens[index - 1].span.lo
            && self.tokens[index - 1].span.hi < span.lo
    }

    pub(super) fn receiver_name_span(&self, start: u32) -> Span {
        let rest = &self.source[start as usize..];
        let len = rest
            .char_indices()
            .find_map(|(offset, character)| {
                (offset > 0
                    && (character.is_whitespace()
                        || matches!(
                            character,
                            '.' | '(' | ')' | '[' | ']' | '{' | '}' | ',' | ';'
                        )))
                .then_some(offset)
            })
            .unwrap_or(rest.len());
        Span::new(start, start + len as u32)
    }
}
