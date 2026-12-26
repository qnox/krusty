//! Source spans the parser recorded for type occurrences: the `<…>` list a classifier wrote on its
//! own segment, and the span of each segment of a qualified type name.

use super::SourceFileId;
use crate::ast::TypeSegmentSpans;
use crate::diag::Span;
use crate::fx_hash::HashMap;

#[derive(Default)]
pub(super) struct TypeOccurrenceSpans {
    /// The `<…>` list each classifier occurrence wrote on its own (last) segment, keyed by source
    /// and the occurrence's span (`File::type_argument_list_spans`).
    argument_lists: HashMap<(SourceFileId, Span), Span>,
    segments: HashMap<SourceFileId, TypeSegmentSpans>,
}

impl TypeOccurrenceSpans {
    pub(super) fn capture(&mut self, source: SourceFileId, file: &crate::ast::File) {
        self.argument_lists.extend(
            file.type_argument_list_spans
                .iter()
                .map(|(reference, list)| ((source, *reference), *list)),
        );
        self.segments
            .insert(source, file.type_segment_spans.clone());
    }

    pub(super) fn argument_list(&self, source: SourceFileId, reference: Span) -> Option<Span> {
        self.argument_lists.get(&(source, reference)).copied()
    }

    /// The span of segment `index` of the type written at `anchor`, or `anchor` for a type with a
    /// single segment.
    pub(super) fn segment(&self, source: SourceFileId, anchor: Span, index: u32) -> Span {
        self.segments
            .get(&source)
            .and_then(|segments| segments.segment(anchor, index))
            .unwrap_or(anchor)
    }
}
