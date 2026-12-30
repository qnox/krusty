//! Parsing of a single type: its leading annotations and modifiers, and then a function type, a
//! parenthesized type or a named type.

use super::{Parser, TokenKind};
use crate::ast::{TrFlags, TypeRef};

impl Parser<'_> {
    pub(super) fn parse_type_atom(&mut self) -> TypeRef {
        let span = self.parse_leading_type_annotations();
        // `suspend` modifier on a function type: `suspend (A) -> B` — consume and parse as function type.
        let mut fun_suspend = false;
        if self.at(TokenKind::Ident) && self.keyword_text("suspend") {
            self.bump(); // 'suspend'
            fun_suspend = true;
        }
        // Context-receiver function type (`+ContextParameters`): `context(A, B) (params) -> R`. A context
        // receiver is modeled as a LEADING function-type parameter — identical to `(A, B, params) -> R`,
        // matching how context parameters lower (and so a plain function type converts to a context one).
        // Only recognized before a `(`-started function type; `context` stays a valid ordinary type name.
        let mut context_types: Vec<TypeRef> = Vec::new();
        if self.at(TokenKind::Ident)
            && self.keyword_text("context")
            && self
                .t
                .get(self.i + 1)
                .is_some_and(|t| t.kind == TokenKind::LParen)
        {
            self.bump(); // 'context'
            self.bump(); // '('
            while !self.at(TokenKind::RParen) && !self.at(TokenKind::Eof) {
                // Optional `name: Type` — a named context receiver.
                if self.at(TokenKind::Ident)
                    && self
                        .t
                        .get(self.i + 1)
                        .is_some_and(|t| t.kind == TokenKind::Colon)
                {
                    self.bump(); // name
                    self.bump(); // ':'
                }
                context_types.push(self.parse_type());
                if !self.eat(TokenKind::Comma) {
                    break;
                }
            }
            self.expect(TokenKind::RParen, "')'");
            // A `(`-started plain function type absorbs the context receivers as leading params below. An
            // EXTENSION function type (`context(O) K.(A) -> R`) folds them in ahead of its receiver — the
            // `Ident`-started branch prepends `context_types` to `[receiver, params…]`. A context receiver
            // on a NON-function type is invalid; the guard at that branch's tail rejects it (never a
            // silently mis-arity function type).
        }
        // Function type: `(A, B) -> R` — starts with `(`.
        if self.at(TokenKind::LParen) {
            let params = self.parse_function_type_parameters();
            if self.eat(TokenKind::Arrow) {
                let ret = self.parse_type();
                let nullable = self.eat_type_nullable();
                let fun_context_count = context_types.len() as u32;
                let mut fun_params = context_types;
                fun_params.extend(params);
                TypeRef {
                    name: "<fun>".to_string(),
                    flags: TrFlags::default()
                        .with_nullable(nullable)
                        .with_definitely_non_null(false)
                        .with_fun_suspend(fun_suspend),
                    arg: Some(Box::new(ret)),
                    targs: Vec::new(),
                    span,
                    fun_params: fun_params.into_boxed_slice(),
                    fun_context_count,
                    qualifier_arguments: Default::default(),
                }
            } else if let [_] = params.as_slice() {
                // A PARENTHESIZED type used for grouping (no `->` follows the `)`), most commonly to make
                // a function type nullable: `(() -> Unit)?` ≡ `Function0<Unit>?`. The parens wrap a single
                // type; an optional trailing `?` applies to it. (Kotlin permits redundant parens around any
                // type — `(Int)`, `(String)?`.) A grouped type may be an extension function type's
                // receiver: `context(C) (String).() -> R`.
                let mut inner = params.into_iter().next().unwrap();
                if self.eat_type_nullable() {
                    inner.set_nullable(true);
                }
                // `suspend (() -> R)` is the suspending form of the grouped function type.
                let suspends_group = fun_suspend
                    && context_types.is_empty()
                    && inner.arg.is_some()
                    && inner.name == "<fun>"
                    && !inner.fun_suspend()
                    && !inner.nullable();
                if self.at_extension_function_type_tail() {
                    self.parse_extension_function_type(inner, context_types, fun_suspend, span)
                } else if suspends_group {
                    inner.flags = inner.flags.with_fun_suspend(true);
                    // The group is anchored at `suspend`, so its annotations move there.
                    self.move_leading_type_annotations(inner.span.lo, span.lo);
                    inner.span = span;
                    inner
                } else if fun_suspend || !context_types.is_empty() {
                    self.report_function_type_arrow_expected(span);
                    Self::error_type_ref(span)
                } else {
                    self.move_leading_type_annotations(span.lo, inner.span.lo);
                    inner
                }
            } else {
                // Parenthesized multi-element type (a tuple) — krusty doesn't support tuple types.
                self.report_function_type_arrow_expected(span);
                Self::error_type_ref(span)
            }
        } else if self.at(TokenKind::Ident) {
            let (name, targs, qualifier_arguments) = self.parse_qualified_type_name(span);
            let nullable = self.eat_type_nullable(); // `T?`
            let base = TypeRef {
                name,
                flags: TrFlags::default()
                    .with_nullable(nullable)
                    .with_definitely_non_null(false),
                arg: None,
                targs,
                span,
                fun_params: Box::new([]),
                fun_context_count: 0,
                qualifier_arguments: qualifier_arguments.into(),
            };
            // Receiver (extension) function type `Recv.() -> R` ≡ `Function1<Recv, R>`, and
            // `Recv.(A) -> R` ≡ `Function2<Recv, A, R>`. The receiver folds in as the first function
            // parameter, exactly how Kotlin lowers an extension-function type to `FunctionN` — so the
            // rest of the pipeline sees a plain `(Recv, …) -> R`. (The dotted-path loop above stops at
            // `.` `(` since `(` is not an `Ident`, leaving us positioned here.)
            if self.at_extension_function_type_tail() {
                return self.parse_extension_function_type(base, context_types, fun_suspend, span);
            }
            // A `context(…)` receiver must precede a FUNCTION type; on a plain type it is invalid — reject
            // rather than silently dropping the context receivers (which would mis-type the value).
            if !context_types.is_empty() {
                self.diags.error(
                    span,
                    "krusty: a context receiver is only valid on a function type".to_string(),
                );
                return Self::error_type_ref(span);
            }
            base
        } else {
            self.diags.syntax_error(span, "expected a type");
            Self::error_type_ref(span)
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::ast::Decl;
    use crate::diag::DiagSink;

    /// `suspend (@Mark () -> Unit)` is anchored at `suspend`; the annotation written inside the
    /// group belongs to that anchor.
    #[test]
    fn a_grouped_suspend_type_keeps_its_inner_annotations() {
        let source = "val handler: suspend (@Mark () -> Unit) = TODO()\n";
        let mut diags = DiagSink::new();
        let tokens = crate::lexer::lex(source, &mut diags);
        let file = crate::parser::parse(source, &tokens, &mut diags);
        assert!(!diags.has_errors());
        let Decl::Property(property) = file.decl(file.decls[0]) else {
            panic!("expected a property");
        };
        let ty = property.ty.as_ref().expect("a declared type");
        assert!(ty.fun_suspend());
        assert_eq!(ty.span.lo as usize, source.find("suspend").unwrap());
        assert_eq!(
            file.type_annotations.get(&ty.span.lo).map(Vec::len),
            Some(1)
        );
    }
}
