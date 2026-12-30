//! Leading annotations on a type occurrence.
//!
//! Their classifier reference is a semantic annotation occurrence, while the following type's
//! start offset owns the ordered list. An annotation argument list must also be distinguished from
//! the parameter list of an annotated function type.

use super::*;

impl Parser<'_> {
    /// Parse the modifiers leading a type: annotations and `suspend`, in either order. The
    /// annotations belong to the first token that is not one, which is also the returned span;
    /// the flag says whether `suspend` was written.
    pub(super) fn parse_type_modifiers(&mut self) -> (Span, bool) {
        let mut annotations = Vec::new();
        let mut suspend = None;
        loop {
            if suspend.is_none() && self.at(TokenKind::Ident) && self.keyword_text("suspend") {
                suspend = Some(self.tok().span);
                self.bump(); // 'suspend'
                continue;
            }
            if !self.at(TokenKind::At) {
                break;
            }
            let at = self.tok().span.lo;
            self.bump(); // '@'
            let (name, annotation_span, name_end) = self.parse_annotation_reference();
            // In a type, whitespace before `(` is significant (kotlinc's
            // `WITH_SIGNIFICANT_WHITESPACE_BEFORE_ARGUMENTS`): `@Ann("a") String` owns the
            // parentheses, while `@Composable (() -> Unit)?` and `@Composable () -> Unit` leave
            // them for the parenthesized or function type. The balanced lookahead still
            // identifies the adjacent `@Ann() -> Unit` shape.
            if self.at(TokenKind::LParen)
                && self.token_adjoins_previous(self.i)
                && !self.paren_group_precedes_arrow(self.i)
            {
                let arguments = self.parse_annotation_args();
                self.record_type_annotation_arguments(annotation_span, arguments);
            }
            if !name.is_empty() {
                let application_end = self.t[self.i.saturating_sub(1)].span.hi.max(name_end);
                annotations.push(AnnotationRef {
                    name,
                    at,
                    name_end,
                    application_end,
                    span: annotation_span,
                    property_site: None,
                });
            }
            // Physical line breaks are absent from this token view. An explicit semicolon
            // remains for the ordinary type parser to reject.
        }
        let span = suspend.unwrap_or_else(|| self.tok().span);
        if !annotations.is_empty() {
            self.file.type_annotations.insert(span.lo, annotations);
        }
        (span, suspend.is_some())
    }

    /// Extend a parsed receiver through its enclosing parentheses, keeping its annotations.
    pub(super) fn widen_receiver_type_span(&mut self, receiver: &mut super::TypeRef, start: u32) {
        let end = self.t[self.i.saturating_sub(1)].span.hi;
        self.move_leading_type_annotations(receiver.span.lo, start);
        receiver.span = Span::new(start, end);
    }

    /// Preserve annotations when grouping changes the start offset of the same type.
    pub(super) fn move_leading_type_annotations(&mut self, from: u32, to: u32) {
        if from == to {
            return;
        }
        if let Some(mut outer) = self.file.type_annotations.remove(&from) {
            let inner = self.file.type_annotations.entry(to).or_default();
            outer.append(inner);
            *inner = outer;
        }
    }

    /// Whether the token at `at` starts exactly where the previous token ends, with no whitespace
    /// or comment between them.
    pub(super) fn token_adjoins_previous(&self, at: usize) -> bool {
        at > 0 && self.t[at - 1].span.hi == self.t[at].span.lo
    }
}
