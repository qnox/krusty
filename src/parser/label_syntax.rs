//! Where a label is written, which is whitespace-sensitive in Kotlin.
//!
//! A label DEFINITION is a name immediately followed by `@` (`outer@ for (…)`, `run loop@{ … }`):
//! kotlinc requires the `@` to touch the name, so `value @Ann` and a getter body ending in a name
//! followed by an annotation on the next line are not labels. A label REFERENCE (`return@l`,
//! `break@l`, `this@Outer`) takes an `@` on the same line as its keyword.

use super::*;

impl Parser<'_> {
    /// Whether the token at `index` is a name immediately followed by `@`, defining a label.
    pub(super) fn at_label_definition_at(&self, index: usize) -> bool {
        let (Some(name), Some(at)) = (self.t.get(index), self.t.get(index + 1)) else {
            return false;
        };
        name.kind == TokenKind::Ident
            && at.kind == TokenKind::At
            && self.syntactic_ident_span(*name).hi == at.span.lo
    }

    /// Whether the current `@` continues a label reference on the line of its keyword.
    pub(super) fn at_label_reference(&self) -> bool {
        self.at(TokenKind::At) && !self.newline_before()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lexer::lex;

    /// `call<T> label@{ … }` is a generic call with a labelled trailing lambda, never the
    /// comparison `call < T > label`, for a bare callee and for a member call alike.
    #[test]
    fn explicit_type_arguments_are_followed_by_a_labelled_trailing_lambda() {
        let source = "\
fun f(r: Receiver) {
    run<Unit> l@{ return@l }
    r.run<Unit> m@{ return@m }
}
";
        let mut diagnostics = DiagSink::new();
        let tokens = lex(source, &mut diagnostics);
        let file = parse(source, &tokens, &mut diagnostics);
        assert_eq!(diagnostics.render("test.kt", source), "");
        assert_eq!(file.call_type_args.len(), 2);
    }
}
