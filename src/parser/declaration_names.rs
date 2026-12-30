//! The name a declaration introduces or a type reference names.
//!
//! A name written as underscores only (`_`, `__`) and without back-ticks is reserved. The parser
//! records that syntax fact on the name's position; the checker decides which declarations kotlinc
//! rejects with it, since a lambda's or destructuring's bare `_` is an unused binding instead.

use super::*;

impl Parser<'_> {
    /// The span of the token just consumed as written: a node that ends with a back-ticked name
    /// ends at the closing back-tick, as kotlinc's does.
    pub(super) fn last_written_span(&self) -> Span {
        self.syntactic_ident_span(self.t[self.i.saturating_sub(1)])
    }

    pub(super) fn ident_or_error(&mut self, what: &str) -> String {
        // A back-ticked name is positioned at its back-ticks too, as kotlinc reports it.
        self.declaration_name_span = self.tok().syntactic_span(self.src);
        if self.at(TokenKind::Ident) {
            let n = self.text().to_string();
            if n.bytes().all(|byte| byte == b'_') && !self.escaped_ident() {
                self.file
                    .unescaped_underscore_names
                    .record_declaration(self.declaration_name_span.lo);
            }
            self.bump();
            n
        } else {
            self.diags
                .syntax_error(self.tok().span, format!("expected {what}"));
            "<error>".to_string()
        }
    }

    /// The first segment of the type reference under the cursor. An underscores-only one without
    /// back-ticks is recorded like a declared name; the checker decides where kotlinc reports it.
    pub(super) fn type_name_text(&mut self) -> String {
        let name = self.text().to_string();
        if name.bytes().all(|byte| byte == b'_') && !self.escaped_ident() {
            self.file
                .unescaped_underscore_names
                .record_declaration(self.tok().span.lo);
        }
        name
    }
}
