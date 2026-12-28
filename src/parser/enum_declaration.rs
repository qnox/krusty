//! An `enum class` declaration: its header, entries and members.

use super::*;

impl Parser<'_> {
    /// `enum class Name { A, B, C }` — v0: simple entries (no constructor args, no class body).
    pub(super) fn parse_enum_inner(&mut self) -> ClassDecl {
        let annotations = self.take_pending_annotations();
        let annotation_args = self.take_pending_annotation_args();
        let (context_params, rejected_context) = self.take_class_context_params();
        let start = self.tok().span;
        self.bump(); // 'enum'
        let class_keyword_span = self.tok().span;
        self.bump(); // 'class'
        let name = self.ident_or_error("enum name");
        let name_span = self.declaration_name_span;
        // Optional explicit `constructor` keyword and primary constructor:
        // `enum class C constructor(val rgb: Int, …)`.
        // The constructor may carry annotations and modifiers, and start on a later line.
        let primary_constructor_prefix = self.parse_primary_constructor_prefix();
        let mut ctor_open_offset = primary_constructor_prefix.open_offset;
        if self.at(TokenKind::Ident) && self.keyword_text("constructor") {
            if ctor_open_offset == 0 {
                ctor_open_offset = self.tok().span.lo;
            }
            self.bump();
        }
        // `NL* primaryConstructor`: the parameter list may start on a later line.
        if ctor_open_offset == 0 && self.at(TokenKind::LParen) {
            ctor_open_offset = self.tok().span.lo;
        }
        let has_primary_ctor = self.at(TokenKind::LParen);
        let (props, ctor_close_lo, primary_constructor_parameters_span) = if has_primary_ctor {
            let parsed = self.parse_primary_constructor_parameters(false);
            (parsed.parameters, parsed.close_lo, parsed.span)
        } else {
            (Vec::new(), 0, None)
        };
        let primary_constructor_signature_span = primary_constructor_parameters_span
            .map(|params| Span::new(ctor_open_offset.min(params.lo), params.hi));
        // Optional supertype list (`enum class E : I1, I2`): an enum may implement interfaces; the
        // abstract members are satisfied by the enum's own methods or per-entry overrides. (An enum can't
        // extend a class, so only the interface supertypes are kept.)
        // Always enter the shared optional parser. Besides avoiding a declaration-specific colon
        // branch, this lets enum headers honor the same `NL* ':'` grammar as class, interface, object,
        // companion-object, and anonymous-object headers.
        let ParsedSupertypes {
            supertypes: enum_supertypes,
            interface_delegations,
            ..
        } = self.parse_supertypes();
        let mut entries: Vec<AstEnumEntry> = Vec::new();
        let mut methods = Vec::new();
        // Enum body member properties (`enum class C { A; val x = … }`) and their initializer order.
        let mut body_props: Vec<PropDecl> = Vec::new();
        let mut init_order: Vec<ClassInit> = Vec::new();
        // `companion object { … }` and `companion { … }` in the enum body (`enum class E { A; … }`).
        let mut companions = companion_declarations::ClassifierCompanions::default();
        let mut secondary_ctors: Vec<SecondaryCtor> = Vec::new();
        let mut type_aliases = Vec::new();
        if self.eat_optional_declaration_body_open() {
            // `enum class E {; ... }` has no entries: a leading `;` ends the empty entry list.
            let members_only = self.at(TokenKind::Semicolon);
            self.skip_semicolons();
            if !members_only {
                entries = self.parse_enum_entries(&name);
            }
            // Members follow a `;` separator (lexed as a newline): `enum class C { A, B; fun f() … }`.
            loop {
                self.skip_semicolons();
                let emods = self.parse_member_decl_prefix();
                if self.parse_and_register_nested_classifier(&name, &emods, true) {
                    continue;
                }
                match self.kind() {
                    TokenKind::KwFun => {
                        let f = self.parse_fun(&emods);
                        methods.push(f);
                    }
                    // A body member property (`enum class C { A; val x = … }`): a field + accessor on
                    // the enum class, initialized in declaration order in the primary constructor.
                    TokenKind::KwVal | TokenKind::KwVar => {
                        let property = self.parse_member_property(
                            &emods,
                            true,
                            emods.iter().any(|m| m == "abstract"),
                        );
                        init_order.push(ClassInit::PropInit(body_props.len()));
                        body_props.push(property);
                    }
                    TokenKind::Ident
                        if self.keyword_text("init")
                            && self
                                .t
                                .get(self.i + 1)
                                .is_some_and(|token| token.kind == TokenKind::LBrace) =>
                    {
                        init_order.push(ClassInit::Block(self.parse_init_block()));
                    }
                    TokenKind::Ident if self.keyword_text("constructor") => {
                        secondary_ctors.push(self.parse_secondary_constructor(&emods));
                    }
                    TokenKind::Ident if self.at_companion_declaration() => {
                        self.parse_classifier_companion(&name, &emods, &mut companions);
                    }
                    TokenKind::Ident if self.keyword_text("typealias") => {
                        type_aliases.push(self.parse_type_alias_syntax(visibility_of(&emods)));
                    }
                    _ => break,
                }
            }
            self.skip_semicolons();
            if !self.at(TokenKind::RBrace) {
                self.diags
                    .syntax_error(self.tok().span, "expected an enum member declaration");
                while !self.at(TokenKind::RBrace) && !self.at(TokenKind::Eof) {
                    self.bump();
                }
            }
            self.expect(TokenKind::RBrace, "'}'");
        }
        let end = self.t[self.i.saturating_sub(1)].span;
        let has_primary_ctor = has_primary_ctor || secondary_ctors.is_empty();
        ClassDecl {
            primary_ctor_modifiers: primary_constructor_prefix.modifiers,
            name,
            name_span,
            keyword_span: class_keyword_span,
            visibility: Visibility::Public,
            annotations,
            annotation_args,
            type_parameters: crate::ast::ClassTypeParameters::new(
                Vec::new(),
                Vec::new(),
                Vec::new(),
            ),
            context_params,
            rejected_context,
            lexical_type_parameter_captures: Vec::new(),
            props,
            methods,
            companion: companions.object,
            body_props,
            init_order,
            is_data: false,
            is_value: false,
            value_modifier_span: None,
            primary_constructor_parameters_span,
            primary_constructor_signature_span,
            kind: ClassKind::Enum,
            singleton: false,
            enum_entries: entries,
            is_fun_interface: false,
            is_external: false,
            modality: crate::ast::Modality::Final,
            final_modifier: false,
            inner_of: None,
            supertypes: enum_supertypes,
            interface_delegations,
            base_class: None,
            base_class_span: None,
            base_type_args: Vec::new(),
            base_args: Vec::new(),
            secondary_ctors,
            type_aliases,
            // As for an ordinary class, an enum with no explicit secondary constructor has an
            // implicit no-arg primary constructor. An enum that declares only secondary
            // constructors has no primary constructor; normalizing that distinction here keeps
            // every later phase on the same constructor graph.
            primary_ctor_annotations: has_primary_ctor
                .then_some(primary_constructor_prefix.annotations),
            primary_ctor_annotation_args: primary_constructor_prefix.annotation_args,
            span: Span::new(start.lo, end.hi),
            primary_ctor_lines: PrimaryCtorLines {
                open_line: ctor_open_offset,
                close_line: ctor_close_lo,
                ..PrimaryCtorLines::default()
            },
            companion_block_members: companions.block_members,
            decl_line: 0,
            decl_start_line: 0,
            decl_end_line: 0,
        }
    }
}
