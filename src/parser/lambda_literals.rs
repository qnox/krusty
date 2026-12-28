//! Lambda literals: the `{ [params ->] statements }` body, and the label kotlinc gives one.
//!
//! kotlinc's raw-FIR builder names a lambda literal after the innermost call it is written in
//! (`calleeNamesForLambda`): a lambda in a call's argument list, its trailing lambda, or an infix
//! call's operand takes the call's name, and a call whose callee is not a simple name is `invoke`.
//! A property initializer, an assignment and a non-infix binary operator enter a scope with no
//! name, so a lambda there has none; `if`, `when`, `try`, parentheses, casts and a lambda's own
//! body pass the enclosing name through. A label written on the literal replaces the call's.

use super::*;

/// Where a scan stands in `parameter (, parameter)* ->`.
#[derive(Clone, Copy)]
enum ParameterList {
    /// A parameter or the arrow comes next.
    Parameter,
    /// A name or a destructuring group was just read.
    AfterParameter,
    /// Inside a parameter's declared type.
    Type,
}

/// The open naming scopes, innermost last, and each lambda literal parsed so far with the depth it
/// took its name at.
#[derive(Default)]
pub(super) struct LambdaLabelScopes {
    scopes: Vec<Option<String>>,
    lambdas: Vec<(ExprId, usize)>,
}

/// Where a binary operator's left operand began: the operator's scope covers that operand too,
/// though the parser meets the operator only after the operand.
#[derive(Clone, Copy)]
pub(super) struct LambdaLabelMark(usize);

/// A lambda whose name a binary operator already settled; an enclosing operator leaves it alone.
const SETTLED: usize = usize::MAX;

impl Parser<'_> {
    /// Parse under a naming scope: `name` for a call, `None` for a scope that names nothing.
    pub(super) fn with_lambda_label<T>(
        &mut self,
        name: Option<String>,
        parse: impl FnOnce(&mut Self) -> T,
    ) -> T {
        self.lambda_label_scopes.scopes.push(name);
        let parsed = parse(self);
        self.lambda_label_scopes.scopes.pop();
        parsed
    }

    /// An initializer or assigned value: a lambda written there has no name.
    pub(super) fn parse_unlabelled_expr(&mut self) -> ExprId {
        self.with_lambda_label(None, Self::parse_expr)
    }

    /// The name a call gives the lambdas in its arguments.
    pub(super) fn lambda_label_of_callee(&self, callee: ExprId) -> String {
        if self.parenthesized_expressions.contains(&callee.0) {
            return "invoke".to_string();
        }
        match self.file.expr(callee) {
            Expr::Name(name)
            | Expr::Member { name, .. }
            | Expr::SafeCall {
                name, args: None, ..
            } => name.clone(),
            _ => "invoke".to_string(),
        }
    }

    /// The name a trailing lambda takes: the call it completes, or `invoke` when it calls the
    /// value of a finished call (`(f()) { … }`, `f { … } { … }`).
    pub(super) fn trailing_lambda_label(&self, callee: ExprId) -> String {
        let completes = !self.parenthesized_expressions.contains(&callee.0)
            && !self.file.call_has_trailing_lambda.contains(&callee.0);
        match self.file.expr(callee) {
            Expr::Call { callee: inner, .. } if completes => self.lambda_label_of_callee(*inner),
            Expr::SafeCall { name, .. } if completes => name.clone(),
            Expr::Call { .. } | Expr::SafeCall { .. } => "invoke".to_string(),
            _ => self.lambda_label_of_callee(callee),
        }
    }

    pub(super) fn lambda_label_mark(&self) -> LambdaLabelMark {
        LambdaLabelMark(self.lambda_label_scopes.lambdas.len())
    }

    /// Give the lambdas of a binary operator's already-parsed left operand the operator's name.
    pub(super) fn relabel_left_operand(&mut self, mark: LambdaLabelMark, name: Option<&str>) {
        let depth = self.lambda_label_scopes.scopes.len();
        for (lambda, taken_at) in &mut self.lambda_label_scopes.lambdas[mark.0..] {
            if *taken_at != depth {
                continue;
            }
            *taken_at = SETTLED;
            match name {
                Some(name) => self
                    .file
                    .lambda_call_labels
                    .insert(lambda.0, name.to_owned()),
                None => self.file.lambda_call_labels.remove(&lambda.0),
            };
        }
    }

    /// Whether the tokens from index `from` are a lambda's parameter list and its `->`, as
    /// opposed to statements. Only a parameter list may precede the arrow, so an arrow that
    /// belongs to a function type a statement writes (`{ it as () -> String }`,
    /// `{ provide<() -> R>() }`) does not make the braces a parameterised lambda.
    pub(super) fn lambda_arrow_before_close(&self, from: usize) -> bool {
        use ParameterList::{AfterParameter, Parameter, Type};
        let mut at = Parameter;
        // Open `(`/`[`/`{` groups, and the `<` of a type outside them. Inside a group `<` and
        // `>` are not tracked: an annotation argument writes them as comparisons.
        let (mut groups, mut angles) = (0usize, 0usize);
        for (index, token) in self.t.iter().enumerate().skip(from) {
            let kind = token.kind;
            if groups > 0 {
                match kind {
                    TokenKind::LParen | TokenKind::LBracket | TokenKind::LBrace => groups += 1,
                    TokenKind::RParen | TokenKind::RBracket | TokenKind::RBrace => groups -= 1,
                    TokenKind::Eof => return false,
                    _ => {}
                }
                continue;
            }
            if angles > 0 {
                match kind {
                    TokenKind::Lt => angles += 1,
                    TokenKind::Gt => angles -= 1,
                    TokenKind::LParen | TokenKind::LBracket => groups += 1,
                    TokenKind::RBrace | TokenKind::Eof => return false,
                    _ => {}
                }
                continue;
            }
            at = match (at, kind) {
                (_, TokenKind::Arrow) => return true,
                (_, TokenKind::Semicolon | TokenKind::Newline) => at,
                // `object` opens an object expression; it is never a parameter's name.
                (Parameter, TokenKind::Ident) if self.t[index].text(self.src) != "object" => {
                    AfterParameter
                }
                (Parameter, TokenKind::LParen | TokenKind::LBracket) => {
                    groups = 1;
                    AfterParameter
                }
                (AfterParameter | Type, TokenKind::Comma) => Parameter,
                (AfterParameter, TokenKind::Colon) => Type,
                (Type, TokenKind::LParen) => {
                    groups = 1;
                    Type
                }
                (Type, TokenKind::Lt) => {
                    angles = 1;
                    Type
                }
                (
                    Type,
                    TokenKind::Ident
                    | TokenKind::Dot
                    | TokenKind::Question
                    | TokenKind::Amp
                    | TokenKind::At,
                ) => Type,
                _ => return false,
            };
        }
        false
    }

    pub(super) fn parse_lambda(&mut self) -> ExprId {
        let lambda = self.with_newlines_significant(Self::parse_lambda_literal);
        let scopes = &self.lambda_label_scopes.scopes;
        if let Some(Some(name)) = scopes.last() {
            self.file.lambda_call_labels.insert(lambda.0, name.clone());
        }
        let depth = scopes.len();
        self.lambda_label_scopes.lambdas.push((lambda, depth));
        lambda
    }

    /// Parse a lambda literal `{ [param ->] stmts }` (single optional parameter; the body is a block).
    fn parse_lambda_literal(&mut self) -> ExprId {
        let start = self.tok().span;
        self.expect(TokenKind::LBrace, "'{'");
        self.skip_semicolons();
        // Optional parameter list ending in `->`: `it ->`, `x: T ->`, `a, b ->` (types discarded; the
        // parameter types come from the declared function type via `check_lambda_with_types`). Detect
        // by scanning for a top-level `->` before the lambda's closing `}`.
        let has_params = self.lambda_arrow_before_close(self.i);
        // Parameter type annotations, parallel to `params` — kept (in a side-table) so a bare-value
        // lambda `{ x: Int -> … }` types its own parameters even without an expected function type.
        let mut param_types: Vec<Option<TypeRef>> = Vec::new();
        let mut param_spans: Vec<Span> = Vec::new();
        // A destructured lambda parameter `{ (a, b) -> … }` binds ONE (synthetic) parameter, then
        // `val (a, b) = <synthetic>` is prepended to the body — reusing the `Stmt::Destructure`
        // machinery. Collected here, spliced after the body statements are parsed.
        // (synthetic param name, destructured entries `(name, is_var)`, span) per `(a, b)` param.
        type LambdaDestructure = (
            String,
            Vec<DestructureEntry>,
            Vec<Option<DestructureProperty>>,
            Vec<Option<TypeRef>>,
            Span,
        );
        let mut destructures: Vec<LambdaDestructure> = Vec::new();
        // How each parameter was written, parallel to `params`.
        let mut roles: Vec<LambdaParameterRole> = Vec::new();
        let params = if has_params {
            let mut ps = Vec::new();
            loop {
                self.skip_semicolons();
                if self.at(TokenKind::LParen) {
                    let sp = self.tok().span;
                    self.bump();
                    let mut entries = Vec::new();
                    let mut source_props: Vec<Option<DestructureProperty>> = Vec::new();
                    let mut entry_types: Vec<Option<TypeRef>> = Vec::new();
                    loop {
                        // Full form (`{ (val a, val b) -> … }`): each component carries its own
                        // `val`/`var` and binds by property name. Keyword-less short form is positional
                        // unless the short-form flag is on.
                        let kw_span = self.tok().span;
                        let is_var = self.at(TokenKind::KwVar);
                        let had_kw = is_var || self.at(TokenKind::KwVal);
                        if had_kw {
                            if !self.syntax.name_based_destructuring {
                                self.file
                                    .destructuring
                                    .ungated_full_form_spans
                                    .push(self.tok().span);
                            }
                            self.bump();
                        }
                        let annotations = self.parse_destructuring_entry_annotations();
                        let ignored = self.at(TokenKind::Ident)
                            && self.text() == "_"
                            && !self.escaped_ident();
                        let n = self.ident_or_error("variable name");
                        let name_span = self.declaration_name_span;
                        self.hold_destructuring_entry_annotations(name_span, annotations);
                        let entry_span = if had_kw { kw_span } else { name_span };
                        let mut property_span = name_span;
                        let mut entry_type = self.eat(TokenKind::Colon).then(|| self.parse_type());
                        // By-name entry (`(a = prop) ->`) or short-form (`(a, b) ->` binds by own name).
                        let implicit = self.syntax.short_form_destructuring || had_kw;
                        let source = self.destructure_property(
                            &n,
                            implicit,
                            true,
                            had_kw,
                            &mut entry_type,
                            &mut property_span,
                        );
                        entries.push(DestructureEntry {
                            name: n,
                            name_span,
                            entry_span,
                            property_span,
                            entry_line: 0,
                            property_line: 0,
                            mutable: is_var,
                            ignored,
                        });
                        source_props.push(source);
                        entry_types.push(entry_type);
                        if !self.eat(TokenKind::Comma) {
                            break;
                        }
                        if self.at(TokenKind::RParen) {
                            break; // trailing comma
                        }
                    }
                    self.expect(TokenKind::RParen, "')'");
                    // `(a, b): T ->` declares the destructured parameter's own type.
                    let synth = format!("$dstr{}", destructures.len());
                    ps.push(synth.clone());
                    param_spans.push(sp);
                    param_types.push(self.eat(TokenKind::Colon).then(|| self.parse_type()));
                    roles.push(LambdaParameterRole::Destructured);
                    destructures.push((synth, entries, source_props, entry_types, sp));
                } else if self.at(TokenKind::LBracket) {
                    self.note_ungated_bracket_destructure();
                    // The short-form bracket destructuring `{ [a, b] -> … }` (NameBasedDestructuring) —
                    // identical to the `(a, b)` form, just with `[ ]`.
                    let sp = self.tok().span;
                    self.bump();
                    let mut entries = Vec::new();
                    let mut entry_types: Vec<Option<TypeRef>> = Vec::new();
                    loop {
                        // Full-form bracket (`{ [val a, val b] -> … }`) — component keyword optional,
                        // positional either way.
                        let kw_span = self.tok().span;
                        let is_var = self.at(TokenKind::KwVar);
                        let had_kw = is_var || self.at(TokenKind::KwVal);
                        if had_kw {
                            self.bump();
                        }
                        let annotations = self.parse_destructuring_entry_annotations();
                        let ignored = self.at(TokenKind::Ident)
                            && self.text() == "_"
                            && !self.escaped_ident();
                        let n = self.ident_or_error("variable name");
                        let name_span = self.declaration_name_span;
                        self.hold_destructuring_entry_annotations(name_span, annotations);
                        let entry_span = if had_kw { kw_span } else { name_span };
                        let entry_type = self.eat(TokenKind::Colon).then(|| self.parse_type());
                        entries.push(DestructureEntry {
                            name: n,
                            name_span,
                            entry_span,
                            property_span: name_span,
                            entry_line: 0,
                            property_line: 0,
                            mutable: is_var,
                            ignored,
                        });
                        entry_types.push(entry_type);
                        if !self.eat(TokenKind::Comma) {
                            break;
                        }
                        if self.at(TokenKind::RBracket) {
                            break; // trailing comma
                        }
                    }
                    self.expect(TokenKind::RBracket, "']'");
                    let synth = format!("$dstr{}", destructures.len());
                    ps.push(synth.clone());
                    param_spans.push(sp);
                    param_types.push(self.eat(TokenKind::Colon).then(|| self.parse_type()));
                    roles.push(LambdaParameterRole::Destructured);
                    // The `[a, b]` bracket form is positional (`componentN`), never by-name.
                    let source_props = vec![None; entries.len()];
                    destructures.push((synth, entries, source_props, entry_types, sp));
                } else if self.at(TokenKind::Ident) {
                    let parameter_span = self.tok().span;
                    roles.push(if self.text() == "_" && !self.escaped_ident() {
                        LambdaParameterRole::Unused
                    } else {
                        LambdaParameterRole::Named
                    });
                    ps.push(self.text().to_string());
                    param_spans.push(parameter_span);
                    self.bump();
                    if self.at(TokenKind::Colon) {
                        self.bump();
                        param_types.push(Some(self.parse_type()));
                    } else {
                        param_types.push(None);
                    }
                }
                if self.at(TokenKind::Comma) {
                    self.bump();
                    continue;
                }
                break;
            }
            self.expect(TokenKind::Arrow, "'->'");
            ps
        } else {
            Vec::new()
        };
        let mut stmts = Vec::new();
        let saved_block_value = self.block_trailing_is_value;
        self.block_trailing_is_value = true;
        loop {
            self.skip_semicolons();
            if self.at(TokenKind::RBrace) || self.at(TokenKind::Eof) {
                break;
            }
            stmts.push(self.parse_stmt());
        }
        self.block_trailing_is_value = saved_block_value;
        // kotlinc declares a destructured parameter's components ahead of the written body, which
        // stays a block of its own: its locals end where the body's value is complete, before the
        // lambda's return.
        if !destructures.is_empty() {
            let body_span = Span::new(start.lo, self.tok().span.hi);
            let written = self.block_with_trailing_value(std::mem::take(&mut stmts), body_span);
            stmts.push(self.file.add_stmt(Stmt::Expr(written), body_span));
        }
        // Prepend `val (a, b) = <synthetic-param>` for each destructured parameter (reversed so the
        // first parameter's binding ends up first).
        for (synth, entries, source_props, entry_types, sp) in destructures.into_iter().rev() {
            let init = self.file.add_expr(Expr::Name(synth), sp);
            let d = self.file.add_stmt(Stmt::Destructure { entries, init }, sp);
            self.file.destructuring.lambda_parameters.insert(d);
            self.attach_destructuring_entry_annotations(d);
            if source_props.iter().any(|s| s.is_some()) {
                self.file
                    .destructuring
                    .source_properties
                    .insert(d.0, source_props);
            }
            if entry_types.iter().any(Option::is_some) {
                self.file.destructuring.entry_types.insert(d.0, entry_types);
            }
            stmts.insert(0, d);
        }
        let end = self.tok().span;
        self.expect(TokenKind::RBrace, "'}'");
        let body = self.block_with_trailing_value(stmts, Span::new(start.lo, end.hi));
        self.mark_value_unused(body);
        let lam = self
            .file
            .add_expr(Expr::Lambda { params, body }, Span::new(start.lo, end.hi));
        if has_params {
            self.file.lambda_explicit_arrows.insert(lam.0);
        }
        if param_types.iter().any(|t| t.is_some()) {
            self.file.lambda_param_types.insert(lam.0, param_types);
        }
        if !param_spans.is_empty() {
            self.file.lambda_param_spans.insert(lam.0, param_spans);
        }
        if roles.iter().any(|role| *role != LambdaParameterRole::Named) {
            self.file.lambda_parameter_roles.insert(lam.0, roles);
        }
        lam
    }
}
