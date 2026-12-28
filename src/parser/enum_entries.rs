use super::*;

impl Parser<'_> {
    /// Parses the entry list of an enum body up to the `;` that starts its members.
    pub(super) fn parse_enum_entries(&mut self, name: &str) -> Vec<AstEnumEntry> {
        let mut entries: Vec<AstEnumEntry> = Vec::new();
        // The gap in front of an entry starts where the previous entry, with the comments that
        // trail it, ends, or after the token that opens the body.
        let mut gap_start = self
            .i
            .checked_sub(1)
            .map_or(0, |previous| self.t[previous].span.hi);
        loop {
            let entry_start = comment_binding::leading_start(
                self.src,
                gap_start,
                self.syntactic_ident_span(self.tok()).lo,
            );
            let (entry_ann_names, entry_ann_args) = self.parse_enum_entry_prefix();
            if !self.at(TokenKind::Ident) {
                break;
            }
            let entry_span = self.tok().span;
            let entry_name = self.text().to_string();
            self.bump();
            // Optional constructor arguments: `RED(0xFF0000)`, incl. named `RED(rgb = 0xFF0000)`.
            let explicit_call = self.at(TokenKind::LParen);
            let (args, arg_names) = if self.eat(TokenKind::LParen) {
                let (args, names, _) = self.parse_call_argument_list();
                self.expect(TokenKind::RParen, "')'");
                (args, names)
            } else {
                (Vec::new(), Vec::new())
            };
            // A per-entry class body (`RED { override fun m() = … }`) is an anonymous subclass.
            // Capture its method overrides and `val`/`var` properties; anything else bails cleanly.
            let mut entry_class = None;
            let mut body = Vec::new();
            let mut bprops = Vec::new();
            let mut init_order = Vec::new();
            if self.eat(TokenKind::LBrace) {
                let entry_nested_start = self.file.decls.len();
                self.skip_semicolons();
                while !self.at(TokenKind::RBrace) && !self.at(TokenKind::Eof) {
                    let bmods = self.parse_member_decl_prefix();
                    let entry_owner = format!("{name}.{entry_name}");
                    if self.parse_and_register_nested_classifier(&entry_owner, &bmods, true) {
                    } else if self.at(TokenKind::KwFun) {
                        body.push(self.parse_fun(&bmods));
                    } else if self.at(TokenKind::KwVal) || self.at(TokenKind::KwVar) {
                        let property = self.parse_member_property(
                            &bmods,
                            false,
                            bmods.iter().any(|m| m == "abstract"),
                        );
                        init_order.push(ClassInit::PropInit(bprops.len()));
                        bprops.push(property);
                    } else if self.at(TokenKind::Ident)
                        && self.keyword_text("init")
                        && self
                            .t
                            .get(self.i + 1)
                            .is_some_and(|token| token.kind == TokenKind::LBrace)
                    {
                        init_order.push(ClassInit::Block(self.parse_init_block()));
                    } else {
                        self.diags.syntax_error(
                            self.tok().span,
                            "expected an enum-entry member declaration",
                        );
                        while !self.at(TokenKind::RBrace) && !self.at(TokenKind::Eof) {
                            self.bump();
                        }
                    }
                    self.skip_semicolons();
                }
                self.expect(TokenKind::RBrace, "'}'");
                // As for kotlinc, only a body that declares something makes the entry a class of
                // its own: `A { }` is the plain entry `A`.
                let declares = !body.is_empty()
                    || !init_order.is_empty()
                    || self.file.decls.len() > entry_nested_start;
                if declares {
                    let body_end = self.t[self.i.saturating_sub(1)].span.hi;
                    let mut synth = anonymous_classes::anonymous_class(
                        anonymous_classes::AnonymousClass {
                            name: entry_name.clone(),
                            name_span: entry_span,
                            span: Span::new(entry_span.lo, body_end),
                            supertypes: Vec::new(),
                            interface_delegations: Vec::new(),
                            base_class: Some(name.to_string()),
                            base_class_span: Some(entry_span),
                            base_type_args: Vec::new(),
                            base_args: Vec::new(),
                            lexical_type_parameter_captures: Vec::new(),
                        },
                        (
                            std::mem::take(&mut body),
                            std::mem::take(&mut bprops),
                            std::mem::take(&mut init_order),
                            Vec::new(),
                        ),
                    );
                    // The entry's arguments construct it, so it declares no constructor of its own.
                    synth.primary_ctor_annotations = None;
                    // The body is a classifier nested in the enum under the entry's own name, hoisted
                    // like every other nested classifier so each phase treats it as one.
                    let declaration =
                        self.file
                            .add_hoisted_classifier(synth, name, entry_nested_start);
                    self.file.enum_entry_classes.insert(declaration);
                    self.file
                        .enum_entry_nested_classifier_owners
                        .insert(declaration, entry_span);
                    entry_class = Some(declaration);
                }
            }
            let entry_end = comment_binding::trailing_end(
                self.src,
                self.syntactic_ident_span(self.t[self.i.saturating_sub(1)])
                    .hi,
            );
            gap_start = entry_end;
            entries.push(AstEnumEntry {
                name: entry_name,
                span: entry_span,
                declaration_span: Span::new(entry_start, entry_end),
                decl_line: 0,
                annotations: entry_ann_names,
                annotation_args: entry_ann_args,
                explicit_call,
                args,
                arg_names,
                body: entry_class,
            });
            self.skip_semicolons();
            if !self.eat(TokenKind::Comma) {
                break;
            }
            // After a trailing comma, a `;` still ends the entry list: `A, ; constructor(…)`
            // declares a member, not an entry `constructor`.
            let ends_entries = self.at(TokenKind::Semicolon);
            self.skip_semicolons();
            if ends_entries {
                break;
            }
        }
        entries
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry_texts(source: &str) -> Vec<(String, String)> {
        let mut diagnostics = DiagSink::new();
        let tokens = crate::lexer::lex(source, &mut diagnostics);
        let file = parse(source, &tokens, &mut diagnostics);
        assert!(diagnostics.diags.is_empty(), "{:?}", diagnostics.diags);
        file.decls
            .iter()
            .filter_map(|&id| match file.decl(id) {
                Decl::Class(class) => Some(class),
                _ => None,
            })
            .flat_map(|class| class.enum_entries.iter())
            .map(|entry| {
                let range = entry.declaration_span;
                (
                    entry.name.clone(),
                    source[range.lo as usize..range.hi as usize].to_string(),
                )
            })
            .collect()
    }

    /// Each fixture is a source with, for every entry, the text of its PSI element as kotlinc
    /// builds it. `tools/krusty-analysis-api` checks the same files against kotlinc's parser.
    fn assert_matches_psi(source: &str, expected: &str) {
        let expected = expected
            .lines()
            .map(|line| {
                let (name, text) = line.split_once('\t').expect("a name and a text");
                (name.to_string(), unescape(text))
            })
            .collect::<Vec<_>>();
        assert_eq!(entry_texts(source), expected);
    }

    fn unescape(text: &str) -> String {
        let mut out = String::new();
        let mut chars = text.chars();
        while let Some(character) = chars.next() {
            if character != '\\' {
                out.push(character);
                continue;
            }
            match chars.next() {
                Some('n') => out.push('\n'),
                Some('t') => out.push('\t'),
                Some('r') => out.push('\r'),
                Some(other) => out.push(other),
                None => out.push('\\'),
            }
        }
        out
    }

    macro_rules! psi_fixtures {
        ($($name:ident),+ $(,)?) => {$(
            #[test]
            fn $name() {
                assert_matches_psi(
                    include_str!(concat!("../../tests/psi_ranges/enum_entries/", stringify!($name), ".kt")),
                    include_str!(concat!("../../tests/psi_ranges/enum_entries/", stringify!($name), ".expected")),
                );
            }
        )+};
    }

    #[test]
    fn an_entry_body_is_a_class_declaration_of_its_own() {
        let source = "enum class E { A { val x = 1; fun f() = x; init { f() } }, B, C {} }";
        let mut diagnostics = DiagSink::new();
        let tokens = crate::lexer::lex(source, &mut diagnostics);
        let file = parse(source, &tokens, &mut diagnostics);
        assert!(diagnostics.diags.is_empty(), "{:?}", diagnostics.diags);
        let Decl::Class(enumeration) = file.decl(file.decls[0]) else {
            panic!("expected the enum declaration");
        };
        let [a, b, c] = enumeration.enum_entries.as_slice() else {
            panic!("expected three entries");
        };
        let body = file.enum_entry_body(a).expect("A wrote a body");
        assert_eq!(body.name, "E.A");
        assert_eq!(body.base_class.as_deref(), Some("E"));
        assert_eq!(body.methods.len(), 1);
        assert_eq!(body.body_props.len(), 1);
        assert_eq!(body.init_order.len(), 2);
        assert!(b.body.is_none());
        // As for kotlinc, a body that declares nothing makes no class.
        assert!(c.body.is_none());
        assert_eq!(
            (file.decls.len(), file.enum_entry_classes.len()),
            (2, 1),
            "the enum and each entry body with a declaration are class declarations"
        );
    }

    psi_fixtures!(
        separators_and_bodies,
        comments_around_entries,
        same_line_comments,
        last_entry_trailing_line_comment,
        last_entry_trailing_block_comment,
        escaped_names,
        comment_before_blank_line,
        kdoc_after_plain_comment,
        only_comments_after_last_blank_line,
        comma_then_semicolon,
        comment_adjacent_to_brace,
        kdoc_trailing_previous_entry,
    );
}
