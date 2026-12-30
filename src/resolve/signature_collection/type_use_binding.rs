//! Binding of written type-use annotations to the per-file name universes.
//!
//! Function types in signatures carry their type-use annotations, and the name universe of the
//! file they are written in resolves them by the occurrence's start offset. The same universe
//! keeps the file's qualified-type segment spans for its unresolved-name diagnostics.

use super::*;

/// Record each file's bound type-use annotations on its name universe.
pub(super) fn bind(
    file_class_names: &mut [ClassNames],
    table: &SymbolTable,
    files: &[File],
    compact_headers: Option<&crate::fir::StreamedHeaderModule>,
) {
    for (file_index, names) in file_class_names.iter_mut().enumerate() {
        if let Some(file) = files.get(file_index) {
            names.record_type_segment_spans(file.type_segment_spans.clone());
            names.record_written_type_spans(file);
        }
        let bound = |span: crate::diag::Span| {
            table
                .resolved_annotations
                .get(&(file_index as u32, span.lo, span.hi))
                .map(|binding| binding.classifier)
        };
        let occurrences: Vec<(u32, Vec<TypeName>)> = if let Some(headers) = compact_headers {
            let source = crate::fir::SourceFileId::from_raw(file_index as u32);
            headers
                .type_use_annotations(source)
                .map(|(occurrence, spans)| {
                    (
                        occurrence,
                        spans.iter().filter_map(|&span| bound(span)).collect(),
                    )
                })
                .collect()
        } else {
            files[file_index]
                .type_annotations
                .iter()
                .map(|(&occurrence, annotations)| {
                    (
                        occurrence,
                        annotations
                            .iter()
                            .filter_map(|annotation| bound(annotation.span))
                            .collect(),
                    )
                })
                .collect()
        };
        names.record_type_use_annotations(occurrences);
    }
}
