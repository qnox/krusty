//! Destructuring declarations and the parser-owned syntax they retain for later phases.

use super::*;

impl Parser<'_> {
    /// Annotations written before a component of a classic destructuring declaration
    /// (`for ((@A key, value) in map)`, `val (@A a, b) = pair`). They annotate the local the
    /// component declares; they stay with the parser until the entry's name is known.
    pub(super) fn parse_destructuring_entry_annotations(&mut self) -> Vec<UseSiteAnnotation> {
        let mut annotations = Vec::new();
        while self.at(TokenKind::At) {
            let (annotation, arguments) = self.parse_annotation();
            if let Some(annotation) = annotation {
                annotations.push(UseSiteAnnotation {
                    annotation,
                    arguments,
                });
            }
        }
        annotations
    }

    /// Keep an entry's annotations until its declaration statement exists, keyed by the start of
    /// the entry's name.
    pub(super) fn hold_destructuring_entry_annotations(
        &mut self,
        name_span: Span,
        annotations: Vec<UseSiteAnnotation>,
    ) {
        if !annotations.is_empty() {
            self.held_destructure_annotations
                .insert(name_span.lo, annotations);
        }
    }

    /// Move the annotations held for the entries of destructuring statement `statement` onto the
    /// statement, where the checker resolves and validates them as annotations of a local variable.
    pub(super) fn attach_destructuring_entry_annotations(&mut self, statement: StmtId) {
        let Stmt::Destructure { entries, .. } = self.file.stmt(statement) else {
            return;
        };
        let held: Vec<UseSiteAnnotation> = entries
            .iter()
            .filter_map(|entry| {
                self.held_destructure_annotations
                    .remove(&entry.name_span.lo)
            })
            .flatten()
            .collect();
        if !held.is_empty() {
            self.file
                .statement_annotations
                .entry(statement)
                .or_default()
                .extend(held);
        }
    }

    /// A full-form destructuring statement starts with `(` or `[` immediately followed by a
    /// `val`/`var` keyword. The syntax is recognized without `NameBasedDestructuring` so a disabled
    /// feature is a language-version diagnostic, not a parse error that drops the file's signatures.
    pub(super) fn at_full_form_destructure(&self) -> bool {
        let opener = self.at(TokenKind::LParen) || self.at(TokenKind::LBracket);
        opener
            && self
                .t
                .get(self.i + 1)
                .is_some_and(|token| matches!(token.kind, TokenKind::KwVal | TokenKind::KwVar))
    }

    /// Parse a full-form destructuring declaration: `(val a, val b) = e` / `[var a, var b] = e`.
    /// Each component carries its own mutability and optional type/source-property declaration.
    pub(super) fn parse_full_form_destructure(&mut self, start: Span) -> StmtId {
        let close = if self.at(TokenKind::LParen) {
            TokenKind::RParen
        } else {
            TokenKind::RBracket
        };
        // kotlinc points a disabled bracket form at the `[`, and a disabled paren form at each
        // component's `val`/`var`. Record those spans for the frontend to report after it has
        // decided the file still joins the module.
        if !self.syntax.name_based_destructuring && close == TokenKind::RBracket {
            self.file
                .destructuring
                .ungated_bracket_spans
                .push(self.tok().span);
        }
        self.bump();
        let mut entries = Vec::new();
        let mut source_properties = Vec::new();
        let mut entry_types = Vec::new();
        loop {
            let entry_start = self.tok().span;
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
            } else {
                self.diags
                    .syntax_error(self.tok().span, "expected 'val' or 'var'".to_string());
            }
            let ignored = self.at(TokenKind::Ident) && self.text() == "_" && !self.escaped_ident();
            let name = self.ident_or_error("variable name");
            let name_span = self.declaration_name_span;
            let entry_span = if had_kw { entry_start } else { name_span };
            let mut property_span = name_span;
            let mut entry_type = self
                .eat(TokenKind::Colon)
                .then(|| self.parse_declared_type());
            let source_property = self.destructure_property(
                &name,
                close == TokenKind::RParen,
                close == TokenKind::RParen,
                true,
                &mut entry_type,
                &mut property_span,
            );
            entries.push(DestructureEntry {
                name,
                name_span,
                entry_span,
                property_span,
                entry_line: 0,
                property_line: 0,
                mutable: is_var,
                ignored,
            });
            source_properties.push(source_property);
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
        self.expect(TokenKind::Eq, "'='");
        self.skip_semicolons();
        let init = self.parse_expr();
        let statement = self.finish_stmt(Stmt::Destructure { entries, init }, start);
        self.record_destructure_syntax(statement, source_properties, entry_types);
        statement
    }

    /// Parse a local `val`/`var`, including the leading-keyword destructuring form.
    pub(super) fn parse_local_binding(&mut self, start: Span) -> StmtId {
        let is_var = self.at(TokenKind::KwVar);
        self.bump();
        let close = if self.at(TokenKind::LParen) {
            Some(TokenKind::RParen)
        } else if self.at(TokenKind::LBracket) {
            self.note_ungated_bracket_destructure();
            Some(TokenKind::RBracket)
        } else {
            None
        };
        if let Some(close) = close {
            self.bump();
            let mut entries = Vec::new();
            let mut source_properties = Vec::new();
            let mut entry_types = Vec::new();
            loop {
                let annotations = self.parse_destructuring_entry_annotations();
                let ignored =
                    self.at(TokenKind::Ident) && self.text() == "_" && !self.escaped_ident();
                let name = self.ident_or_error("variable name");
                let name_span = self.declaration_name_span;
                self.hold_destructuring_entry_annotations(name_span, annotations);
                let mut property_span = name_span;
                let mut entry_type = self
                    .eat(TokenKind::Colon)
                    .then(|| self.parse_declared_type());
                let implicit = self.syntax.short_form_destructuring && close == TokenKind::RParen;
                let source_property = self.destructure_property(
                    &name,
                    implicit,
                    close == TokenKind::RParen,
                    false,
                    &mut entry_type,
                    &mut property_span,
                );
                entries.push(DestructureEntry {
                    name,
                    name_span,
                    entry_span: name_span,
                    property_span,
                    entry_line: 0,
                    property_line: 0,
                    mutable: is_var,
                    ignored,
                });
                source_properties.push(source_property);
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
            self.expect(TokenKind::Eq, "'='");
            self.skip_semicolons();
            let init = self.parse_expr();
            let statement = self.finish_stmt(Stmt::Destructure { entries, init }, start);
            self.record_destructure_syntax(statement, source_properties, entry_types);
            self.attach_destructuring_entry_annotations(statement);
            return statement;
        }

        let unnamed = self.at(TokenKind::Ident) && self.text() == "_" && !self.escaped_ident();
        let name = self.ident_or_error("variable name");
        let name_span = self.declaration_name_span;
        if unnamed && !self.syntax.unnamed_local_variables {
            self.file
                .destructuring
                .ungated_unnamed_locals
                .push(self.declaration_name_span);
        }
        let ty = if self.eat(TokenKind::Colon) {
            Some(self.parse_declared_type())
        } else {
            None
        };
        if self.at(TokenKind::Ident) && self.keyword_text("by") {
            let by_span = self.tok().span;
            self.bump();
            self.skip_semicolons();
            let delegate = self.parse_unlabelled_expr();
            return self.finish_stmt(
                Stmt::LocalDelegate {
                    is_var,
                    name,
                    name_span,
                    ty,
                    delegate,
                    by_span,
                },
                start,
            );
        }

        let initializer = self.eat_initializer_eq();
        let deferred = ty.is_some() && initializer.is_none();
        let init_operator = (!deferred).then(|| {
            initializer.unwrap_or_else(|| {
                let operator = self.tok().span;
                self.expect(TokenKind::Eq, "'='");
                operator
            })
        });
        let init = if deferred {
            let span = self.implied_span();
            self.default_init_expr(ty.as_ref().unwrap(), span)
        } else {
            self.skip_semicolons();
            self.parse_unlabelled_expr()
        };
        if let Some(operator) = init_operator {
            self.file.value_operator_spans.insert(init.0, operator);
        }
        let statement = self.finish_stmt(
            Stmt::Local {
                is_var: is_var || deferred,
                name,
                name_span,
                ty,
                init,
            },
            start,
        );
        if deferred && !is_var {
            self.file.deferred_val_declarations.insert(statement);
        }
        statement
    }

    /// Square-bracket destructuring is parsed at every language level. The `[` span is retained so
    /// the frontend can report the language-version diagnostic after module admission.
    pub(super) fn note_ungated_bracket_destructure(&mut self) {
        if !self.syntax.name_based_destructuring {
            self.file
                .destructuring
                .ungated_bracket_spans
                .push(self.tok().span);
        }
    }

    /// `= property` is an explicit rename. A parenthesized name-based entry without `=` names the
    /// property by the entry itself. The two stay distinct even when both strings are `_`.
    ///
    /// A parenthesized rename is parsed even when its feature is off, so the file keeps its
    /// signatures. A full-form entry still names the property; the language-version diagnostic is
    /// recorded on its `val`/`var`. A keyword-less entry stays positional unless the short form is
    /// enabled, and the `=` span carries the experimental diagnostic. A bracket entry does not
    /// accept `=` while name-based destructuring is disabled: kotlinc reports a syntax error there.
    pub(super) fn destructure_property(
        &mut self,
        entry_name: &str,
        implicit: bool,
        paren: bool,
        full_form: bool,
        entry_type: &mut Option<TypeRef>,
        property_span: &mut Span,
    ) -> Option<DestructureProperty> {
        let consume = self.at(TokenKind::Eq) && (paren || self.syntax.name_based_destructuring);
        if consume {
            let operator = self.tok().span;
            self.bump();
            let source = self.ident_or_error("property name");
            let renamed_span = self.declaration_name_span;
            if self.eat(TokenKind::Colon) {
                *entry_type = Some(self.parse_declared_type());
            }
            let binds = if !paren {
                self.syntax.name_based_destructuring
            } else if full_form {
                true
            } else {
                self.syntax.short_form_destructuring
            };
            if binds {
                *property_span = renamed_span;
                Some(DestructureProperty::Renamed(source))
            } else {
                self.file
                    .destructuring
                    .ungated_short_form_spans
                    .push(operator);
                None
            }
        } else if implicit {
            Some(DestructureProperty::Implicit(entry_name.to_string()))
        } else {
            None
        }
    }

    fn record_destructure_syntax(
        &mut self,
        statement: StmtId,
        source_properties: Vec<Option<DestructureProperty>>,
        entry_types: Vec<Option<TypeRef>>,
    ) {
        if source_properties.iter().any(Option::is_some) {
            self.file
                .destructuring
                .source_properties
                .insert(statement.0, source_properties);
        }
        if entry_types.iter().any(Option::is_some) {
            self.file
                .destructuring
                .entry_types
                .insert(statement.0, entry_types);
        }
    }
}
