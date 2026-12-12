//! Type-use annotations on normalized function types.

use crate::types::{FnAnnotation, FnAnnotationSite, Ty, TyKind, TypeName};

/// Attach the annotations written on a decoded function type and on its arguments. A `Function`
/// type's arguments are its parameters then its result, so argument `i` annotates parameter `i`
/// and the last annotates the result; a suspend function's result argument is the continuation,
/// whose annotations are not the result's.
pub(crate) fn with_written_function_annotations<'a>(
    decoded: Ty,
    type_annotations: &[TypeName],
    argument_annotations: impl ExactSizeIterator<Item = &'a [TypeName]>,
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
    let argument_count = argument_annotations.len();
    for (index, annotations) in argument_annotations.enumerate() {
        let site = if index < signature.params.len() {
            FnAnnotationSite::Parameter(index as u32)
        } else if index + 1 == argument_count && !signature.suspend {
            FnAnnotationSite::Result
        } else {
            continue;
        };
        written.extend(
            annotations
                .iter()
                .map(|&annotation| FnAnnotation { site, annotation }),
        );
    }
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
