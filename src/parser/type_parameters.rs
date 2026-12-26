//! Type-parameter declarations and `where` constraints.

use super::{Parser, TokenKind};
use crate::ast::{AnnotatedTypeParameter, TypeRef};
use crate::diag::Span;

type ParsedTypeParameters = (
    Vec<String>,
    crate::fx_hash::HashSet<String>,
    crate::fx_hash::HashSet<String>,
    Vec<(String, TypeRef)>,
    Vec<crate::types::TypeVariance>,
);

impl Parser<'_> {
    /// Parse an optional `where T : Bound, U : Bound2` clause and retain each bound's owner.
    pub(super) fn parse_where_clause(
        &mut self,
        declared_type_params: &[String],
        declaration_name: &str,
    ) -> Vec<(String, TypeRef)> {
        let mut bounds = Vec::new();
        let save = self.i;
        self.skip_semicolons();
        if !(self.at(TokenKind::Ident) && self.keyword_text("where")) {
            self.i = save;
            return bounds;
        }
        self.bump();
        loop {
            self.skip_semicolons();
            let mut name = String::new();
            let name_span = self.tok().span;
            if self.at(TokenKind::Ident) {
                name = self.text().to_string();
                self.bump();
            }
            if !name.is_empty()
                && !declared_type_params
                    .iter()
                    .any(|declared| declared == &name)
            {
                self.diags.error(
                    name_span,
                    format!("'{name}' does not refer to a type parameter of '{declaration_name}'."),
                );
            }
            if self.eat(TokenKind::Colon) {
                let bound = self.parse_type();
                if let Some((_, parameter)) = self
                    .type_parameter_spans
                    .iter()
                    .find(|(declared, _)| *declared == name)
                {
                    self.file
                        .type_parameter_bound_owners
                        .insert(bound.span.lo, *parameter);
                }
                if !name.is_empty() {
                    bounds.push((name.clone(), bound));
                }
            }
            if !self.eat(TokenKind::Comma) {
                break;
            }
        }
        bounds
    }

    /// Parse a function's optional type-parameter list and retain its whole source range.
    pub(super) fn parse_optional_type_parameter_list(
        &mut self,
        declaration_start: u32,
    ) -> (ParsedTypeParameters, Option<Span>) {
        if !self.at(TokenKind::Lt) {
            return (Default::default(), None);
        }
        let start = self.tok().span.lo;
        let parameters = self.parse_type_params(declaration_start);
        let end = self.t[self.i.saturating_sub(1)].span.hi;
        (parameters, Some(Span::new(start, end)))
    }

    /// Parse `<T, reified U : Bound, out V>` and preserve semantic bounds plus source ownership.
    pub(super) fn parse_type_params(&mut self, declaration_start: u32) -> ParsedTypeParameters {
        let mut names = Vec::new();
        let mut non_null = crate::fx_hash::HashSet::default();
        let mut reified = crate::fx_hash::HashSet::default();
        let mut bounds = Vec::new();
        let mut variances = Vec::new();
        self.type_parameter_spans.clear();
        self.type_parameter_bound_spans.clear();
        if !self.eat(TokenKind::Lt) {
            return (names, non_null, reified, bounds, variances);
        }
        loop {
            let parameter_start = self.tok().span.lo;
            let mut is_reified = false;
            let mut variance = crate::types::TypeVariance::Invariant;
            let mut annotations = Vec::new();
            let mut annotation_args = Vec::new();
            loop {
                if self.at(TokenKind::At) {
                    let (annotation, args) = self.parse_annotation();
                    if let Some(annotation) = annotation {
                        annotations.push(annotation);
                        annotation_args.push(args);
                    }
                } else if self.at(TokenKind::Ident) && self.keyword_text("reified") {
                    is_reified = true;
                    self.bump();
                } else if self.at(TokenKind::Ident) && self.keyword_text("out") {
                    variance = crate::types::TypeVariance::Out;
                    self.bump();
                } else if self.at(TokenKind::KwIn) {
                    variance = crate::types::TypeVariance::In;
                    self.bump();
                } else {
                    break;
                }
            }
            let (name, name_span) = if self.at(TokenKind::Ident) {
                let span = self.tok().span;
                let name = self.text().to_string();
                if name.bytes().all(|byte| byte == b'_') && !self.escaped_ident() {
                    self.file
                        .unescaped_underscore_names
                        .record_type_parameter(span);
                }
                self.bump();
                (name, span)
            } else {
                (String::new(), self.tok().span)
            };
            if !name.is_empty() {
                self.file
                    .type_parameter_name_spans
                    .entry(declaration_start)
                    .or_default()
                    .push(name_span);
                names.push(name.clone());
                variances.push(variance);
                if is_reified {
                    reified.insert(name.clone());
                }
                if !annotations.is_empty() {
                    self.file
                        .declaration_type_parameter_annotations
                        .entry(declaration_start)
                        .or_default()
                        .push(AnnotatedTypeParameter {
                            name: name.clone(),
                            span: name_span,
                            annotations,
                            annotation_args,
                        });
                }
            }
            let mut inline_bound = None;
            if self.eat(TokenKind::Colon) {
                let bound_start = self.tok().span.lo;
                let bound = self.parse_type();
                self.type_parameter_bound_spans
                    .push(crate::diag::Span::new(bound_start, bound.span.hi));
                if bound.name == "Any" && !bound.nullable() && !name.is_empty() {
                    non_null.insert(name.clone());
                }
                inline_bound = Some(bound.span);
                if !name.is_empty() {
                    bounds.push((name.clone(), bound));
                }
            }
            if !name.is_empty() {
                let end = inline_bound.map_or(name_span.hi, |bound| bound.hi);
                let span = crate::diag::Span::new(parameter_start, end);
                if let Some(bound) = inline_bound {
                    self.file.type_parameter_bound_owners.insert(bound.lo, span);
                }
                self.type_parameter_spans.push((name.clone(), span));
            }
            if !self.eat(TokenKind::Comma) {
                break;
            }
        }
        self.expect(TokenKind::Gt, "'>'");
        (names, non_null, reified, bounds, variances)
    }
}
