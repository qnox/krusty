//! Decoding of one metadata `Type` into a semantic type, including the type-use annotations a
//! function type writes on itself, its parameters, and its result.

use super::*;

/// The type table, string table, and type-parameter bindings one metadata `Type` is decoded
/// against. Nested types share this source; each occurrence supplies its own body, table
/// nullability, and depth.
#[derive(Clone, Copy)]
pub(super) struct MetadataTypeSource<'a> {
    pub(super) type_table: Option<&'a [u8]>,
    pub(super) records: &'a [Rec],
    pub(super) d2: &'a [String],
    pub(super) tparams: &'a HashMap<u64, String>,
    pub(super) bounds: &'a HashMap<String, Ty>,
}

pub(super) fn decode_metadata_type(
    body: &[u8],
    source: &MetadataTypeSource<'_>,
    table_nullable: bool,
    depth: u32,
) -> Option<Ty> {
    let MetadataTypeSource {
        type_table,
        records,
        d2,
        tparams,
        bounds,
    } = *source;
    if depth > BUILTIN_TYPE_DEPTH_LIMIT {
        return None;
    }
    let node = parse_type_node(body)?;
    let argument_annotations = node
        .arguments
        .iter()
        .map(|argument| match argument {
            ParsedTypeArgument::Inline(body, _) => parse_type_node(body)
                .map(|argument| written_type_use_annotations(&argument.annotations, records, d2)),
            ParsedTypeArgument::Table(id, _) => {
                let (body, _) = type_table_entry(type_table?, *id as usize)?;
                parse_type_node(body).map(|argument| {
                    written_type_use_annotations(&argument.annotations, records, d2)
                })
            }
            ParsedTypeArgument::Star => Some(Vec::new()),
        })
        .collect::<Option<Vec<_>>>()?;
    let type_annotations = written_type_use_annotations(&node.annotations, records, d2);
    let mut args = node
        .arguments
        .into_iter()
        .map(|argument| match argument {
            ParsedTypeArgument::Inline(body, projection) => {
                decode_metadata_type(body, source, false, depth + 1)
                    .map(|ty| project_ty(projection, ty))
            }
            ParsedTypeArgument::Table(id, projection) => {
                let (body, nullable) = type_table_entry(type_table?, id as usize)?;
                decode_metadata_type(body, source, nullable, depth + 1)
                    .map(|ty| project_ty(projection, ty))
            }
            ParsedTypeArgument::Star => {
                Some(Ty::star_projection(Ty::nullable(Ty::obj("kotlin/Any"))))
            }
        })
        .collect::<Option<Vec<_>>>()?;
    let outer = match (node.outer_type, node.outer_type_id) {
        (Some(body), _) => Some(decode_metadata_type(body, source, false, depth + 1)?),
        (None, Some(id)) => {
            let (body, nullable) = type_table_entry(type_table?, id as usize)?;
            Some(decode_metadata_type(body, source, nullable, depth + 1)?)
        }
        (None, None) => None,
    };
    if let Some(outer) = outer {
        let TyKind::Obj(_, outer_arguments) = outer.non_null().kind() else {
            return None;
        };
        args.extend_from_slice(outer_arguments.as_slice());
    }
    let flexible_upper_bound = node.flexible_upper_bound;
    let flexible_upper_bound_id = node.flexible_upper_bound_id;
    let definitely_non_null = node.definitely_non_null;
    let nullable = node.nullable || table_nullable;
    let receiver_fun = node.annotations.iter().any(|annotation| {
        annotation
            .class_id()
            .and_then(|id| resolve_class_name(records, d2, id as usize))
            .is_some_and(|name| name == "kotlin/ExtensionFunctionType")
    });
    let context_annotation = node.annotations.iter().find(|annotation| {
        annotation
            .class_id()
            .and_then(|id| resolve_class_name(records, d2, id as usize))
            .is_some_and(|name| name == "kotlin/ContextFunctionTypeParams")
    });
    let context_count = if let Some(annotation) = context_annotation {
        let count = annotation.int_arguments().find_map(|(name_id, value)| {
            (resolve_string(records, d2, name_id as usize).as_deref() == Some("count"))
                .then_some(value)
        })?;
        usize::try_from(count).ok()?
    } else {
        0
    };
    let suspend_fun = parse_type_facts(body).suspend_fun;
    let ty = if let Some(id) = node.class_id.or(node.type_alias_id) {
        let internal = resolve_class_name(records, d2, id as usize)?;
        if is_kotlin_function_classifier(&internal) {
            let parameter_count = args.len().checked_sub(1)?;
            if context_count + usize::from(receiver_fun) > parameter_count {
                return None;
            }
        }
        let decoded = gsig_from_kotlin_class(&internal, args, receiver_fun, context_count);
        let decoded = if suspend_fun {
            source_suspend_function_type(decoded)
        } else {
            decoded
        };
        with_written_function_annotations(decoded, &type_annotations, &argument_annotations)
    } else {
        let name = node
            .type_parameter_id
            .and_then(|id| tparams.get(&id).cloned())
            .or_else(|| {
                node.type_parameter_name_id
                    .and_then(|id| resolve_string(records, d2, id as usize))
            })?;
        Ty::ty_param(
            &name,
            bounds
                .get(&name)
                .copied()
                .unwrap_or_else(|| Ty::nullable(Ty::obj("kotlin/Any"))),
        )
    };
    let ty = if definitely_non_null {
        ty.definitely_non_null()
    } else if nullable {
        Ty::nullable(ty)
    } else {
        ty
    };
    let flexible_upper = flexible_upper_bound
        .and_then(|body| decode_metadata_type(body, source, false, depth + 1))
        .or_else(|| {
            let (body, nullable) =
                type_table_entry(type_table?, flexible_upper_bound_id? as usize)?;
            decode_metadata_type(body, source, nullable, depth + 1)
        });
    Some(if flexible_upper.is_some_and(Ty::is_nullable) {
        Ty::platform_nullable(ty.non_null())
    } else {
        ty
    })
}

/// The type-use annotations a `Type` records, without the ones metadata uses for the function-type
/// shape (`@ExtensionFunctionType`, `@ContextFunctionTypeParams`) and parameter names.
fn written_type_use_annotations(
    annotations: &[crate::metadata::decode::TypeAnnotation],
    records: &[Rec],
    d2: &[String],
) -> Vec<TypeName> {
    annotations
        .iter()
        .filter_map(|annotation| resolve_class_name(records, d2, annotation.class_id()? as usize))
        .filter(|name| {
            !matches!(
                name.as_str(),
                "kotlin/ExtensionFunctionType"
                    | "kotlin/ContextFunctionTypeParams"
                    | "kotlin/ParameterName"
            )
        })
        .map(|name| type_name(&name))
        .collect()
}

/// Attach the annotations written on a decoded function type and on its arguments. A `Function`
/// type's arguments are its parameters then its result, so argument `i` annotates parameter `i`
/// and the last annotates the result; a suspend function's result argument is the continuation,
/// whose annotations are not the result's.
fn with_written_function_annotations(
    decoded: Ty,
    type_annotations: &[TypeName],
    argument_annotations: &[Vec<TypeName>],
) -> Ty {
    let TyKind::Fun(signature) = decoded.kind() else {
        return decoded;
    };
    use crate::types::{FnAnnotation, FnAnnotationSite};
    let mut written = type_annotations
        .iter()
        .map(|&annotation| FnAnnotation {
            site: FnAnnotationSite::Type,
            annotation,
        })
        .collect::<Vec<_>>();
    for (index, annotations) in argument_annotations.iter().enumerate() {
        let site = if index < signature.params.len() {
            FnAnnotationSite::Parameter(index as u32)
        } else if index + 1 == argument_annotations.len() && !signature.suspend {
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
