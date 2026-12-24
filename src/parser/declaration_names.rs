//! The name a declaration introduces or a type reference names.
//!
//! A name written as underscores only (`_`, `__`) and without back-ticks is reserved. The parser
//! records that syntax fact on the name's position; the checker decides which declarations kotlinc
//! rejects with it, since a lambda's or destructuring's bare `_` is an unused binding instead.

use super::*;

impl Parser<'_> {
    pub(super) fn ident_or_error(&mut self, what: &str) -> String {
        self.declaration_name_span = self.tok().span;
        if self.at(TokenKind::Ident) {
            let n = self.text().to_string();
            if n.bytes().all(|byte| byte == b'_') && !self.escaped_ident() {
                self.file
                    .unescaped_underscore_declarations
                    .insert(self.declaration_name_span.lo);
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
                .unescaped_underscore_declarations
                .insert(self.tok().span.lo);
        }
        name
    }
}
