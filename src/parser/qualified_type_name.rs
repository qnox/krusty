//! A written classifier path (`A.B<X>.C<Y>`): its dotted name, type arguments and segment spans.

use super::*;

impl Parser<'_> {
    /// Consume the dotted classifier path of a type, starting on its first identifier. The path is a
    /// nested class `Outer.Inner` (registered as `Outer.Inner`) or a package-qualified type
    /// (`kotlin.reflect.KClass`). Returns the dotted name, the classifier's type arguments and the
    /// argument lists written before its last segment. Every segment's own span is recorded for
    /// `anchor`, so a diagnostic about one segment reports at it.
    pub(super) fn parse_qualified_type_name(
        &mut self,
        anchor: Span,
    ) -> (String, Vec<TypeRef>, Vec<QualifierSegmentArguments>) {
        let mut name = self.text().to_string();
        let mut segment = 0;
        let mut segment_spans = vec![self.tok().span];
        self.bump();
        while self.at_qualified_type_segment() {
            self.bump(); // '.'
            name.push('.');
            name.push_str(self.text());
            segment_spans.push(self.tok().span);
            self.bump();
            segment += 1;
        }
        // Every classifier uses the same type-argument structure. Projection semantics belong to
        // resolution; the parser retains exactly what was written.
        let mut qualifier_arguments = Vec::new();
        let mut targs = self.parse_segment_type_arguments(segment, &mut qualifier_arguments);
        // A generic-qualified nested type `Outer<A>.Inner<B>.Innermost<C>`: the dotted-path loop
        // above stops at the `<` after `Outer`, so continue consuming `.Nested` segments. The
        // final classifier's semantic application is ordered own arguments then captured
        // arguments, nearest owner first: `[C, B, A]`. Descriptors erase these, but resolution
        // must retain them so an inner classifier/property is specialized before FIR.
        while self.at_qualified_type_segment() {
            self.bump(); // '.'
            name.push('.');
            name.push_str(self.text());
            segment_spans.push(self.tok().span);
            self.bump(); // nested type name
            segment += 1;
            let mut segment_targs =
                self.parse_segment_type_arguments(segment, &mut qualifier_arguments);
            segment_targs.extend(targs);
            targs = segment_targs;
        }
        // The last segment's list is the classifier's own.
        if let Some(own) = qualifier_arguments
            .iter()
            .find(|list: &&QualifierSegmentArguments| list.segment == segment)
        {
            self.file.type_argument_list_spans.insert(anchor, own.span);
        }
        qualifier_arguments.retain(|list: &QualifierSegmentArguments| list.segment != segment);
        self.file.type_segment_spans.record(anchor, segment_spans);
        (name, targs, qualifier_arguments)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lexer::lex;

    #[test]
    fn every_segment_of_a_qualified_type_keeps_its_own_span() {
        let source = "val x: A . Q<Int>.C? = null\nval y: Single = null\n";
        let mut diagnostics = DiagSink::new();
        let tokens = lex(source, &mut diagnostics);
        let file = parse(source, &tokens, &mut diagnostics);
        let types = file
            .decls
            .iter()
            .filter_map(|&declaration| match file.decl(declaration) {
                Decl::Property(property) => property.ty.as_ref(),
                _ => None,
            })
            .collect::<Vec<_>>();
        let text = |span: Span| &source[span.lo as usize..span.hi as usize];
        let qualified = types[0];
        assert_eq!(
            (0..3)
                .map(|index| text(file.type_segment_span(qualified.span, index)))
                .collect::<Vec<_>>(),
            ["A", "Q", "C"]
        );
        // A single-segment type, and an index past the last segment, are the anchor itself.
        assert_eq!(file.type_segment_span(types[1].span, 0), types[1].span);
        assert_eq!(file.type_segment_span(qualified.span, 3), qualified.span);
    }
}
