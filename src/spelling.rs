//! Source spelling of declared types. The model lives in `krusty-core`; the parts that read parser
//! types stay with the frontend.

pub use krusty_core::spelled::*;

/// The type-use annotations of one declaration type occurrence tree: the file's function-type
/// parameter names, then the already-checked `facts` re-keyed onto `reference` when the type
/// carries them. `None` when those facts do not fit `reference`'s shape.
pub(crate) fn declaration_type_annotations(
    function_type_parameter_names: &crate::fx_hash::HashMap<u32, String>,
    reference: &crate::ast::TypeRef,
    facts: Option<&Spelled>,
) -> Option<RecordedTypeAnnotations> {
    let mut annotations = RecordedTypeAnnotations::default();
    for (&occurrence, name) in function_type_parameter_names {
        annotations.record_parameter_name(occurrence, name);
    }
    let fits =
        facts.is_none_or(|facts| record_checked_source_facts(&mut annotations, reference, facts));
    fits.then_some(annotations)
}

/// Re-key an already-checked, source-shaped occurrence tree onto one active parser type.
/// The tree contains no names or semantic types; it is only the structural handoff for
/// annotation applications whose arguments were folded before temporary source coordinates
/// were released.
fn record_checked_source_facts(
    annotations: &mut RecordedTypeAnnotations,
    reference: &crate::ast::TypeRef,
    facts: &Spelled,
) -> bool {
    if facts
        .annotations
        .iter()
        .any(|annotation| matches!(annotation, TypeUseAnnotation::Bound(_)))
    {
        return false;
    }
    annotations.record(reference.span.lo, facts.annotations.clone());
    if facts.unsafe_variance {
        annotations.record_unsafe_variance(reference.span.lo);
    }
    if let Some(name) = facts.parameter_name.as_deref() {
        annotations.record_parameter_name(reference.span.lo, name);
    }
    let children: Vec<(&crate::ast::TypeRef, &Spelled)> =
        if !reference.fun_params.is_empty() || reference.name == "<fun>" {
            let parameters = reference.fun_params.len();
            let Some(result) = reference.arg.as_deref() else {
                return false;
            };
            if facts.args.len() != parameters + 1 {
                return false;
            }
            let result_facts = facts.function_result(parameters, reference.fun_suspend());
            reference
                .fun_params
                .iter()
                .zip(&facts.args)
                .chain(std::iter::once((result, result_facts)))
                .collect()
        } else {
            if reference.targs.len() != facts.args.len() {
                return false;
            }
            reference.targs.iter().zip(&facts.args).collect()
        };
    children
        .into_iter()
        .all(|(child, facts)| record_checked_source_facts(annotations, child, facts))
}

/// What one source file says about its type occurrences beyond their resolved types: the alias
/// spellings the parse seam parked when it expanded the file's own aliases away, and the
/// annotations `@Metadata` records on each occurrence.
#[derive(Clone, Copy)]
pub(crate) struct SourceSpellings<'a> {
    pub aliases: &'a crate::fx_hash::HashMap<crate::diag::Span, crate::ast::TypeRef>,
    pub annotations: &'a RecordedTypeAnnotations,
}
