//! Source spans of the written segments of a qualified type, and of the whole written type.

use super::File;
use crate::diag::Span;
use crate::fx_hash::HashMap;

/// The span of every segment of each multi-segment type name (`A.B.C`), keyed by the type's anchor
/// span. A diagnostic about one segment reports at that segment's own span, which the anchor does
/// not cover. A single-segment type has no entry: its anchor is its segment.
#[derive(Clone, Default)]
pub struct TypeSegmentSpans(HashMap<Span, Box<[Span]>>);

impl TypeSegmentSpans {
    pub fn record(&mut self, anchor: Span, segments: Vec<Span>) {
        if segments.len() > 1 {
            self.0.insert(anchor, segments.into_boxed_slice());
        }
    }

    /// The span of the zero-based `index`th segment of the type name anchored at `anchor`, when
    /// that name has more than one segment.
    pub fn segment(&self, anchor: Span, index: u32) -> Option<Span> {
        self.0
            .get(&anchor)
            .and_then(|segments| segments.get(usize::try_from(index).ok()?))
            .copied()
    }
}

impl File {
    /// The whole written type that begins at `anchor` (its type arguments and nullability
    /// included), or `anchor` itself when the type is written as that one token.
    pub fn written_type_span(&self, anchor: Span) -> Span {
        self.written_type_spans
            .get(&anchor)
            .copied()
            .unwrap_or(anchor)
    }

    /// The span of the zero-based `index`th segment of the type name written at `anchor`. A
    /// single-segment type (or an index past its last segment) is its anchor.
    pub fn type_segment_span(&self, anchor: Span, index: u32) -> Span {
        self.type_segment_spans
            .segment(anchor, index)
            .unwrap_or(anchor)
    }
}
