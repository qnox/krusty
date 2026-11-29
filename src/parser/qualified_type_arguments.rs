//! Qualified classifier segments and their written type-argument lists.

use super::*;

impl Parser<'_> {
    /// Consume the classifier reference (and optional type arguments) shared by declaration, type-use,
    /// and type-parameter annotations. The source spelling is retained only until the common classifier
    /// resolver commits the exact annotation identity for this occurrence.
    pub(super) fn parse_annotation_reference(&mut self) -> (String, Span, u32) {
        let annotation_span = self.tok().span;
        let (qname, arguments, qualifier_arguments) = self.parse_annotation_name();
        let name_end = self.t[self.i.saturating_sub(1)]
            .span
            .hi
            .max(annotation_span.hi);
        if !qname.is_empty() {
            let mut reference = simple_type_ref(&qname, annotation_span);
            reference.flags = reference.flags.with_annotation(true);
            reference.targs = arguments;
            reference.qualifier_arguments = qualifier_arguments.into();
            self.file
                .annotation_type_references
                .insert(annotation_span.lo, reference.clone());
            self.file.detached_type_refs.push(reference);
            let suppressions = self
                .pending_annotations
                .iter()
                .zip(&self.pending_annotation_args)
                .filter(|(annotation, _)| {
                    annotation
                        .name
                        .rsplit('.')
                        .next()
                        .is_some_and(|name| name == "Suppress")
                })
                .flat_map(|(_, arguments)| arguments)
                .filter_map(|argument| self.file.const_string_value(*argument))
                .map(|value| value.to_lossy().to_owned())
                .collect::<Vec<_>>();
            if !suppressions.is_empty() {
                self.file
                    .detached_type_ref_suppressions
                    .insert(annotation_span.lo, suppressions);
            }
        }
        (qname, annotation_span, name_end)
    }

    pub(super) fn parse_annotation_name(
        &mut self,
    ) -> (String, Vec<TypeRef>, Vec<QualifierSegmentArguments>) {
        let mut segments = Vec::new();
        let mut lists = Vec::new();
        if self.at(TokenKind::Ident) {
            segments.push(self.text().to_string());
            self.bump();
            loop {
                let segment = segments.len() as u32 - 1;
                self.parse_segment_type_arguments(segment, &mut lists);
                if !self.at(TokenKind::Dot) {
                    break;
                }
                self.bump();
                if self.at(TokenKind::Ident) {
                    segments.push(self.text().to_string());
                    self.bump();
                }
            }
        } else {
            self.parse_type_args();
        }
        let arguments = lists
            .iter()
            .rev()
            .flat_map(|list| list.arguments.iter().cloned())
            .collect();
        let last = segments.len().saturating_sub(1) as u32;
        lists.retain(|list| list.segment != last);
        (segments.join("."), arguments, lists)
    }

    pub(super) fn parse_segment_type_arguments(
        &mut self,
        segment: u32,
        lists: &mut Vec<QualifierSegmentArguments>,
    ) -> Vec<TypeRef> {
        if !self.at(TokenKind::Lt) {
            return Vec::new();
        }
        let (arguments, span) = self.parse_type_argument_list();
        if !arguments.is_empty() {
            lists.push(QualifierSegmentArguments {
                segment,
                span,
                arguments: arguments.clone().into_boxed_slice(),
            });
        }
        arguments
    }

    pub(super) fn parse_type_args(&mut self) -> Vec<TypeRef> {
        self.parse_type_argument_list().0
    }

    pub(super) fn parse_type_argument_list(&mut self) -> (Vec<TypeRef>, Span) {
        let open = self.tok().span;
        let args = self.parse_type_argument_list_contents();
        let close = self.t[self.i.saturating_sub(1)].span;
        (args, Span::new(open.lo, close.hi.max(open.hi)))
    }

    fn parse_type_argument_list_contents(&mut self) -> Vec<TypeRef> {
        let mut args = Vec::new();
        if !self.eat(TokenKind::Lt) {
            return args;
        }
        self.skip_semicolons();
        while !self.at(TokenKind::Gt) && !self.at(TokenKind::Eof) {
            let (in_projection, out_projection, projection_span) = self.skip_variance();
            if self.at(TokenKind::Star) {
                let span = self.tok().span;
                self.bump();
                args.push(TypeRef {
                    name: "Any".to_string(),
                    flags: TrFlags::default()
                        .with_nullable(true)
                        .with_definitely_non_null(false)
                        .with_star_projection(true),
                    arg: None,
                    targs: Vec::new(),
                    span,
                    fun_params: Box::new([]),
                    fun_context_count: 0,
                    qualifier_arguments: Default::default(),
                });
            } else {
                let mut argument = self.parse_type();
                argument.set_projection(in_projection, out_projection);
                if let Some(projection_span) = projection_span {
                    self.file
                        .type_projection_spans
                        .insert(argument.span, projection_span);
                }
                args.push(argument);
            }
            self.skip_semicolons();
            if !self.eat(TokenKind::Comma) {
                break;
            }
            self.skip_semicolons();
        }
        self.expect(TokenKind::Gt, "'>'");
        args
    }
}
