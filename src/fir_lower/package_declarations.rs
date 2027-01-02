//! Stable package-declaration headers copied into common IR.
//!
//! This is the semantic metadata handoff between finalized Pass-1 headers and target-independent
//! IR. It performs no lookup or inference: every declaration, type, flag, default marker, spelling,
//! and constant payload is already bound to a stable identity in [`ResolvedModuleIndex`].

use crate::fir::{
    DeclarationFlags, DeclarationId, DeclarationKind, DeclaredReceiver, ResolvedModuleIndex,
    SourceFileId,
};
use crate::ir::{
    IrEntryPoint, IrFile, IrPackageFunction, IrPackageProperty, IrPackageTypeParameter,
    IrTypeAlias, IrTypeAliasFormal,
};

use super::FirFileLoweringFailure;

fn package_function_signature_span<T>(
    signature_span: Option<T>,
    declaration: DeclarationId,
) -> Result<T, FirFileLoweringFailure> {
    signature_span.ok_or(FirFileLoweringFailure::MissingPackageFunctionSignatureSpan(
        declaration,
    ))
}

fn type_parameters(
    index: &ResolvedModuleIndex,
    declaration: DeclarationId,
) -> Vec<IrPackageTypeParameter> {
    let mut parameters = Vec::new();
    for ordinal in 0.. {
        let Some(parameter) = index.type_parameter(declaration, ordinal) else {
            break;
        };
        let header = index
            .type_parameter_header(parameter)
            .expect("a published type parameter must retain its semantic header");
        parameters.push(IrPackageTypeParameter {
            name: index
                .type_parameter_name(parameter)
                .expect("a published type parameter must retain its declared name")
                .to_owned(),
            semantic_name: index
                .type_parameter_semantic_name(parameter)
                .expect("a published type parameter must retain its semantic name")
                .to_owned(),
            // Metadata keeps the bounds in written order; only the JVM erasure picks a primary
            // class bound.
            bounds: header.bounds.iter().map(|bound| bound.ty.get()).collect(),
            reified: header.flags.is_reified(),
        });
    }
    parameters
}

pub(super) fn publish(
    index: &ResolvedModuleIndex,
    source: SourceFileId,
    ir: &mut IrFile,
) -> Result<(), FirFileLoweringFailure> {
    assert!(
        ir.package_functions.is_empty()
            && ir.package_properties.is_empty()
            && ir.package_type_aliases.is_empty(),
        "package declaration metadata may be published once per common-IR file"
    );

    for &declaration in index.source_inventory(source) {
        let Some(anchor) = index.declaration_anchor(declaration) else {
            continue;
        };
        if anchor.owner.is_some() {
            continue;
        }
        let Some(header) = index.declaration_header(declaration) else {
            continue;
        };
        // A `companion { … }` member belongs to its classifier's declarations, not the package's.
        // An `expect` an `actual` replaces is realized as that `actual`.
        if header.flags.has(DeclarationFlags::COMPANION_BLOCK_MEMBER)
            || index
                .source_fragments()
                .replacing_actual(declaration)
                .is_some()
        {
            continue;
        }
        let source_order = index
            .source_order(declaration)
            .ok_or(FirFileLoweringFailure::MissingSourceOrder(declaration))?;
        match anchor.kind {
            DeclarationKind::Function => {
                let callable = index
                    .callable_for_declaration(declaration)
                    .ok_or(FirFileLoweringFailure::MissingCallable(declaration))?;
                let signature = index
                    .signature(declaration)
                    .ok_or(FirFileLoweringFailure::MissingCallable(declaration))?;
                let function = ir
                    .checked_callable_functions
                    .get(&callable.id)
                    .copied()
                    .ok_or(FirFileLoweringFailure::MissingCallable(declaration))?;
                let parameter_count = index.callable_parameter_name_count(callable.id);
                if parameter_count != signature.parameters.len() {
                    return Err(FirFileLoweringFailure::MissingCallable(declaration));
                }
                let params = signature
                    .parameters
                    .iter()
                    .enumerate()
                    .map(|(ordinal, parameter)| {
                        (
                            index
                                .callable_parameter_name(callable.id, ordinal as u32)
                                .expect("validated parameter count must retain every name")
                                .to_owned(),
                            parameter.get(),
                        )
                    })
                    .collect::<Vec<_>>();
                let param_defaults = (0..parameter_count)
                    .map(|ordinal| {
                        index
                            .callable_parameter(callable.id, ordinal as u32)
                            .expect("validated parameter count must retain every parameter")
                            .flags()
                            .has_default()
                    })
                    .collect();
                let vararg_index = (0..parameter_count).find(|ordinal| {
                    index
                        .callable_parameter(callable.id, *ordinal as u32)
                        .expect("validated parameter count must retain every parameter")
                        .flags()
                        .is_vararg()
                });
                crate::trace_compiler!(
                    "signature",
                    "publish package function declaration={declaration:?} name={:?} params={:?} result={:?}",
                    index.callable_name(callable.id),
                    signature
                        .parameters
                        .iter()
                        .map(|parameter| parameter.get())
                        .collect::<Vec<_>>(),
                    signature.result.get(),
                );
                ir.package_functions.push(IrPackageFunction {
                    function,
                    name: index
                        .callable_name(callable.id)
                        .expect("a package function must retain its name")
                        .to_owned(),
                    params,
                    ret: signature.result.get(),
                    receiver: index
                        .callable_receiver(callable)
                        .map(|receiver| match receiver {
                            DeclaredReceiver::Value(receiver) => receiver.get(),
                            DeclaredReceiver::AssociatedClassifier(classifier) => {
                                crate::types::Ty::obj_name(classifier)
                            }
                        }),
                    param_defaults,
                    suspend: header.flags.has(DeclarationFlags::SUSPEND),
                    inline: header.flags.has(DeclarationFlags::INLINE),
                    operator: header.flags.has(DeclarationFlags::OPERATOR),
                    infix: header.flags.has(DeclarationFlags::INFIX),
                    tailrec: header.flags.has(DeclarationFlags::TAILREC),
                    has_function_typed_parameter: index.has_function_typed_parameter(callable.id),
                    companion: header.flags.has(DeclarationFlags::COMPANION),
                    contract: index.contract(declaration).cloned(),
                    type_params: type_parameters(index, declaration),
                    context_count: callable.shape.context_parameter_count as usize,
                    vararg_index,
                    visibility: header.visibility,
                    spellings: index
                        .declaration_spellings(declaration)
                        .cloned()
                        .unwrap_or_default(),
                    source_order,
                    signature_span: package_function_signature_span(
                        index.callable_signature_span(declaration),
                        declaration,
                    )?,
                    external: header.flags.has(DeclarationFlags::EXTERNAL).then(|| {
                        crate::ir::IrExternalDeclaration {
                            annotations: super::module_declarations::header_annotations(
                                index,
                                declaration,
                            ),
                            file_annotations: index
                                .file_applied_annotations(source)
                                .iter()
                                .map(|annotation| annotation.annotation)
                                .collect(),
                        }
                    }),
                    parameter_spans: index
                        .callable_parameter_spans(declaration)
                        .map(Box::from)
                        .unwrap_or_default(),
                });
            }
            DeclarationKind::Property => {
                let property_id = index
                    .property_for_declaration(declaration)
                    .ok_or(FirFileLoweringFailure::MissingProperty(declaration))?;
                let property_header = index
                    .property(property_id)
                    .ok_or(FirFileLoweringFailure::MissingProperty(declaration))?;
                let signature = index
                    .signature(declaration)
                    .ok_or(FirFileLoweringFailure::MissingProperty(declaration))?;
                let property = ir
                    .checked_properties
                    .get(&property_id)
                    .ok_or(FirFileLoweringFailure::MissingProperty(declaration))?;
                let context_count = property_header.context_parameter_count as usize;
                let context_parameters = signature
                    .parameters
                    .get(..context_count)
                    .ok_or(FirFileLoweringFailure::UnsupportedPropertyShape(
                        declaration,
                    ))?
                    .iter()
                    .map(|parameter| parameter.get())
                    .collect::<Vec<_>>();
                let context_parameters_facts = (0..context_count)
                    .map(|ordinal| {
                        index
                            .property_context_parameter(property_id, ordinal as u32)
                            .ok_or(FirFileLoweringFailure::UnsupportedPropertyShape(
                                declaration,
                            ))
                    })
                    .collect::<Result<Vec<_>, _>>()?;
                let context_parameter_names = context_parameters_facts
                    .iter()
                    .map(|parameter| parameter.source_name.to_string())
                    .collect();
                let context_parameter_kinds = context_parameters_facts
                    .iter()
                    .map(|parameter| parameter.kind)
                    .collect();
                let receiver = property_header
                    .extension_receiver
                    .map(crate::fir::ResolvedTy::get);
                // A companion extension's receiver is a lookup coordinate: like a plain top-level
                // property it may own a backing field and has default accessors.
                let value_receiver = index
                    .property_receiver(property_header)
                    .and_then(DeclaredReceiver::value);
                ir.package_properties.push(IrPackageProperty {
                    property: property_id,
                    name: property.name.clone(),
                    ty: signature.result.get(),
                    mutable: property_header.mutable,
                    type_params: type_parameters(index, declaration),
                    receiver,
                    context_parameters,
                    context_parameter_names,
                    context_parameter_kinds,
                    is_const: header.flags.has(DeclarationFlags::CONST),
                    has_constant: index.compile_time_constant(declaration).is_some(),
                    visibility: header.visibility,
                    annotations: index
                        .declaration_annotations(declaration)
                        .to_vec()
                        .into_boxed_slice(),
                    flags: header.flags,
                    spellings: index
                        .declaration_spellings(declaration)
                        .cloned()
                        .unwrap_or_default(),
                    has_backing_field: value_receiver.is_none()
                        && (!header.flags.has(DeclarationFlags::CUSTOM_GETTER)
                            || header
                                .flags
                                .has(DeclarationFlags::GETTER_READS_BACKING_FIELD)),
                    modifiers: {
                        let mut modifiers = super::properties::member_property_modifiers(
                            header.flags,
                            header.visibility,
                            false,
                        );
                        // An extension property's getter is always declared.
                        modifiers.declared_getter |= value_receiver.is_some();
                        modifiers.getter_inline = property.getter_inline;
                        modifiers.setter_inline = property.setter_inline;
                        modifiers
                    },
                    setter_visibility: super::properties::setter_visibility(
                        index,
                        declaration,
                        header.visibility,
                    ),
                    source_order,
                });
            }
            DeclarationKind::TypeAlias => {
                let alias = index.type_alias_header(declaration).ok_or(
                    FirFileLoweringFailure::UnsupportedCallableOwner(declaration),
                )?;
                ir.package_type_aliases.push(IrTypeAlias {
                    name: index
                        .declaration_name(declaration)
                        .ok_or(FirFileLoweringFailure::UnsupportedCallableOwner(
                            declaration,
                        ))?
                        .to_owned(),
                    formals: type_parameters(index, declaration)
                        .into_iter()
                        .map(|parameter| IrTypeAliasFormal {
                            source_name: parameter.name,
                            semantic_name: parameter.semantic_name,
                        })
                        .collect(),
                    expansion: alias.expansion.get(),
                    visibility: header.visibility,
                    expansion_spelling: alias.expansion_spelling.clone(),
                    source_order,
                    annotations: crate::ir::DeclarationAnnotations::from_resolved(
                        index
                            .declaration_applied_annotations(declaration)
                            .iter()
                            .map(|application| {
                                let retention = index
                                    .checked_annotation_retention(application.annotation)
                                    .expect("a checked alias annotation has retention");
                                (application, retention)
                            }),
                    ),
                });
            }
            DeclarationKind::Classifier
            | DeclarationKind::EnumEntry
            | DeclarationKind::Constructor
            | DeclarationKind::Accessor
            | DeclarationKind::Initializer => {}
        }
    }
    ir.package_functions
        .sort_by_key(|declaration| declaration.source_order);
    ir.package_properties
        .sort_by_key(|declaration| declaration.source_order);
    ir.package_type_aliases
        .sort_by_key(|declaration| declaration.source_order);
    ir.entry_point = index
        .source_entry_point(source)
        .map(|entry| {
            let function = ir
                .checked_callable_functions
                .get(&entry.callable)
                .copied()
                .ok_or(FirFileLoweringFailure::UnmappedEntryPoint(entry.callable))?;
            Ok(IrEntryPoint {
                function,
                parameters: entry.parameters,
            })
        })
        .transpose()?;
    ir.box_entry = index
        .source_box_entry(source)
        .map(|callable| {
            ir.checked_callable_functions
                .get(&callable)
                .copied()
                .ok_or(FirFileLoweringFailure::UnmappedEntryPoint(callable))
        })
        .transpose()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_package_function_signature_origin_fails_closed() {
        let declaration = DeclarationId::from_raw(23);
        assert_eq!(
            package_function_signature_span(None::<()>, declaration),
            Err(FirFileLoweringFailure::MissingPackageFunctionSignatureSpan(
                declaration
            ))
        );
    }
}
