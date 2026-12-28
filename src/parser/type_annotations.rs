//! Leading annotations on a type occurrence.
//!
//! Their classifier reference is a semantic annotation occurrence, while the following type's
//! start offset owns the ordered list. An annotation argument list must also be distinguished from
//! the parameter list of an annotated function type.

use super::*;
use crate::ast::TypeAnnotationRepeatSite;

/// The types written directly inside `ty`.
fn nested_types(ty: &TypeRef) -> impl Iterator<Item = &TypeRef> {
    ty.arg
        .as_deref()
        .into_iter()
        .chain(&ty.targs)
        .chain(ty.fun_params.iter())
        .chain(
            ty.qualifier_arguments
                .iter()
                .flat_map(|segment| segment.arguments.iter()),
        )
}

impl Parser<'_> {
    pub(super) fn parse_leading_type_annotations(&mut self) -> Span {
        let mut annotations = Vec::new();
        while self.at(TokenKind::At) {
            let at = self.tok().span.lo;
            let list = annotations
                .first()
                .map_or(at, |first: &AnnotationRef| first.at);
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
            if list != at {
                self.file
                    .annotation_list_continuations
                    .insert(annotation_span.lo, list);
            }
            self.file
                .type_annotation_repeat_sites
                .insert(annotation_span.lo, TypeAnnotationRepeatSite::Unchecked);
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
        let span = self.tok().span;
        if !annotations.is_empty() {
            self.file.type_annotations.insert(span.lo, annotations);
        }
        span
    }

    /// Parse the type a declaration declares: a parameter's, property's, variable's or result
    /// type, or a type alias's target.
    pub(super) fn parse_declared_type(&mut self) -> TypeRef {
        let ty = self.parse_type();
        self.note_declared_type(&ty, true);
        ty
    }

    /// kotlinc checks a type annotation for repetition only within a declared type. `written`
    /// says whether the type's own annotations are part of it.
    pub(super) fn note_declared_type(&mut self, ty: &TypeRef, written: bool) {
        let outer = self.file.type_annotations.get(&ty.span.lo);
        let start = outer
            .and_then(|annotations| annotations.first())
            .map_or(ty.span.lo, |first| first.at);
        if written {
            self.note_type_annotation_sites(ty.span.lo, TypeAnnotationRepeatSite::Written);
        }
        let mut pending = Vec::new();
        pending.extend(nested_types(ty));
        while let Some(nested) = pending.pop() {
            // A grouping can leave a nested type starting where the whole type does.
            if nested.span.lo != ty.span.lo {
                self.note_type_annotation_sites(
                    nested.span.lo,
                    TypeAnnotationRepeatSite::Within(start),
                );
            }
            pending.extend(nested_types(nested));
        }
    }

    fn note_type_annotation_sites(&mut self, type_start: u32, site: TypeAnnotationRepeatSite) {
        let Some(annotations) = self.file.type_annotations.get(&type_start) else {
            return;
        };
        for annotation in annotations {
            self.file
                .type_annotation_repeat_sites
                .insert(annotation.span.lo, site);
        }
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
