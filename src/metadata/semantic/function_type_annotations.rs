//! Type-use annotations on normalized function types.

use crate::types::{FnAnnotation, FnAnnotationSite, Ty, TyKind, TypeName};

/// Attach type-use annotations to the normalized function's source-level sites.
pub(crate) fn with_written_function_annotations<'a>(
    decoded: Ty,
    type_annotations: &[TypeName],
    parameter_annotations: impl Iterator<Item = &'a [TypeName]>,
    result_annotations: &[TypeName],
) -> Ty {
    let TyKind::Fun(signature) = decoded.kind() else {
        return decoded;
    };
    let mut written = type_annotations
        .iter()
        .map(|&annotation| FnAnnotation {
            site: FnAnnotationSite::Type,
            annotation,
        })
        .collect::<Vec<_>>();
    for (index, annotations) in parameter_annotations
        .take(signature.params.len())
        .enumerate()
    {
        let site = FnAnnotationSite::Parameter(index as u32);
        written.extend(
            annotations
                .iter()
                .map(|&annotation| FnAnnotation { site, annotation }),
        );
    }
    written.extend(result_annotations.iter().map(|&annotation| FnAnnotation {
        site: FnAnnotationSite::Result,
        annotation,
    }));
    if written.is_empty() {
        return decoded;
    }
    Ty::fun_annotated(
        signature.params.clone(),
        signature.ret,
        signature.context_count,
        signature.has_receiver,
        signature.suspend,
        written,
    )
}
