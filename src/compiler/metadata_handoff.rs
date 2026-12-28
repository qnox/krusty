//! Checked declaration metadata carried from the transient active source unit into common IR.
//!
//! Checked-FIR lowering owns executable semantics and intentionally never sees source spelling.
//! Kotlin metadata still needs declaration-only facts such as checked annotations, type-alias
//! abbreviations, and an explicit definitely-non-null occurrence. This handoff joins those
//! already-checked sidecars to stable declaration identities realized in common IR; it performs no
//! name lookup, overload selection, inference, or semantic fallback.

use crate::ast::File;
use crate::fir::{
    ActiveSourceDeclarations, DeclarationFlags, DeclarationId, DeclarationKind,
    ResolvedModuleIndex, SourceFileId,
};
use crate::ir::IrFile;

/// The finalized header spelling plus checker-owned publication facts for an inferred result.
/// The stable declaration is the only join key; no source expression crosses this boundary.
fn published_declaration_spellings(
    declaration: DeclarationId,
    info: &crate::resolve::TypeInfo,
    index: &ResolvedModuleIndex,
) -> Option<crate::spelling::DeclaredSpellings> {
    let declared = index.declaration_spellings(declaration);
    let inferred = info.inferred_declaration_publication(declaration);
    if declared.is_none() && inferred.is_none() {
        return None;
    }
    let mut spellings = declared.cloned().unwrap_or_default();
    if let Some(inferred) = inferred {
        spellings.ret.merge_inferred_publication(inferred);
    }
    Some(spellings)
}

fn attach_generated_declaration_lines(
    class: crate::ir::ClassId,
    functions: &[crate::ir::FunId],
    line: u32,
    ir: &mut IrFile,
) {
    ir.classes[class as usize].decl_line = line;
    ir.classes[class as usize].decl_start_line = line;
    ir.classes[class as usize].decl_end_line = line;
    for &function in functions {
        ir.function_position_mut(function).decl_line = Some(line);
        ir.function_position_mut(function).signature_line = Some(line);
    }
}

/// Attach the annotated owner's source line to the exact companion and members that the frontend
/// generated for a plugin. The stable declaration graph is the ownership contract: neither the
/// plugin nor a backend needs to rediscover these declarations by name, class-vector scan, or an
/// absent-line heuristic after bodies have been generated.
fn attach_generated_companion_debug_metadata(
    owner: DeclarationId,
    owner_start_line: u32,
    index: &ResolvedModuleIndex,
    ir: &mut IrFile,
) {
    if owner_start_line == 0 {
        return;
    }
    let Some(companion) = index.companion_declaration(owner).filter(|declaration| {
        index
            .declaration_header(*declaration)
            .is_some_and(|header| header.flags.has(DeclarationFlags::COMPILER_GENERATED))
    }) else {
        return;
    };
    let Some(class) = ir.checked_classifier_classes.get(&companion).copied() else {
        return;
    };
    let functions = index
        .owned_declarations(companion)
        .iter()
        .filter_map(|&declaration| {
            let header = index.declaration_header(declaration)?;
            if header.kind != DeclarationKind::Function
                || !header.flags.has(DeclarationFlags::COMPILER_GENERATED)
            {
                return None;
            }
            index
                .callable_for_declaration(declaration)
                .and_then(|callable| ir.checked_callable_functions.get(&callable.id))
                .copied()
        })
        .collect::<Vec<_>>();
    attach_generated_declaration_lines(class, &functions, owner_start_line, ir);
}

/// A plugin callable the frontend declared on a written classifier (a hand-written companion's
/// `serializer()`) maps to that classifier's declaration start line, as kotlinc maps it.
fn attach_plugin_callable_lines(
    classifier: DeclarationId,
    start_line: u32,
    index: &ResolvedModuleIndex,
    ir: &mut IrFile,
) {
    if start_line == 0 {
        return;
    }
    for &declaration in index.owned_declarations(classifier) {
        let Some(function) = index
            .callable_for_declaration(declaration)
            .filter(|callable| {
                index
                    .callable_behavior(callable.id)
                    .plugin_expression
                    .is_some()
            })
            .and_then(|callable| ir.checked_callable_functions.get(&callable.id))
            .copied()
        else {
            continue;
        };
        ir.function_position_mut(function).decl_line = Some(start_line);
        ir.function_position_mut(function).signature_line = Some(start_line);
    }
}

/// Transfer line-only output metadata while one bounded Pass-2 parser unit is live. This belongs
/// to the stable metadata boundary rather than checked-FIR lowering: the lowerer never observes
/// source syntax.
pub(super) fn accept_active_debug_metadata(
    index: &ResolvedModuleIndex,
    file: &File,
    active: &ActiveSourceDeclarations,
    ir: &mut IrFile,
) {
    ir.package_keyword_span = file.package_keyword_span;
    for declaration in active.stable_declarations() {
        if let Some((_, classifier)) = active.class(file, declaration) {
            if let Some(class) = ir.checked_classifier_classes.get(&declaration).copied() {
                let declaration_span = file
                    .declaration_prefixes
                    .at(classifier.span.lo)
                    .map(|prefix| crate::diag::Span::new(prefix.start.lo, classifier.span.hi))
                    .unwrap_or(classifier.span);
                ir.record_class_diagnostic_spans(
                    class,
                    declaration_span,
                    classifier.name_span,
                    classifier.primary_constructor_signature_span,
                );
                for (entry, source) in ir.classes[class as usize]
                    .enum_entries
                    .iter_mut()
                    .zip(&classifier.enum_entries)
                {
                    entry.diagnostic_span = Some(source.span);
                }
                ir.classes[class as usize].decl_line = classifier.decl_line;
                ir.classes[class as usize].decl_start_line = classifier.decl_start_line;
                ir.classes[class as usize].decl_end_line = classifier.decl_end_line;
                ir.classes[class as usize].primary_ctor_lines.decl_line =
                    classifier.primary_ctor_lines.decl_line;
                ir.classes[class as usize]
                    .primary_ctor_lines
                    .super_call_line = classifier.primary_ctor_lines.super_call_line;
                if classifier.primary_ctor_lines.open_line != 0 {
                    ir.ctor_open_lines.insert(
                        ir.classes[class as usize].fq_name_id(),
                        classifier.primary_ctor_lines.open_line,
                    );
                }
                if classifier.primary_ctor_lines.close_line != 0 {
                    ir.ctor_close_lines.insert(
                        ir.classes[class as usize].fq_name_id(),
                        classifier.primary_ctor_lines.close_line,
                    );
                }
                attach_generated_companion_debug_metadata(
                    declaration,
                    classifier.decl_start_line,
                    index,
                    ir,
                );
                attach_plugin_callable_lines(declaration, classifier.decl_start_line, index, ir);
            }
        }

        if let Some(function) = active.function(file, declaration) {
            if let Some(ir_function) = index
                .callable_for_declaration(declaration)
                .and_then(|callable| ir.checked_callable_functions.get(&callable.id).copied())
            {
                ir.function_position_mut(ir_function).decl_line = Some(function.decl_line);
                ir.function_position_mut(ir_function).signature_line = Some(function.sig_line);
                let position = ir.function_position_mut(ir_function);
                position.signature_offset = Some(function.span.lo);
                position.name_offset = Some(function.name_span.lo);
                position.declaration_offset = file
                    .declaration_prefixes
                    .at(function.span.lo)
                    .map(|prefix| prefix.declaration_start);
                if function.body_lines.end != 0 {
                    ir.function_position_mut(ir_function).end_line = Some(function.body_lines.end);
                }
            }
        }

        // A secondary constructor's own declaration line. Lowering never sees source syntax, and
        // the constructor's body carries three different source facts (its defaults, its delegation
        // arguments, its block) on three possible lines — so the declaration line has to arrive
        // here, joined on the stable source order the lowered constructor already records.
        // A secondary constructor's own declaration line. Lowering never sees source syntax, and
        // the constructor's body carries three different source facts — its defaults, its
        // delegation arguments, its block — on three possible lines, so a backend that reads the
        // line off whichever descendant happens to carry provenance gets a different declaration's.
        // The constructor itself may be lowered after this unit's syntax is gone, so the line is
        // recorded against its stable declaration and copied onto the constructor when it is built.
        if let Some((_, _, Some(secondary))) = active.constructor(file, declaration) {
            if secondary.decl_line != 0 {
                ir.secondary_ctor_lines.insert(
                    declaration,
                    crate::ir::IrSecondaryCtorLines {
                        decl_line: secondary.decl_line,
                        delegation_line: secondary.delegation_line,
                        decl_end_line: secondary.decl_end_line,
                        signature_span: Some(secondary.signature_span),
                    },
                );
            }
        }

        // A constructor parameter carries a second line: where its declaration STARTS, annotations
        // included. Only it does — a body property's initializer store stays on its own `val` line,
        // measured against kotlinc — so the start line is accepted from that arm alone.
        let constructor_parameter = active.constructor_parameter(file, declaration);
        let body_property = active.property(file, declaration);
        let property_line = body_property
            .map(|property| property.decl_line)
            .or_else(|| constructor_parameter.map(|property| property.decl_line));
        let accessor_lines = body_property.map(|property| property.accessor_lines);
        if let Some(property) = index.property_for_declaration(declaration) {
            if let Some(property) = ir.checked_properties.get_mut(&property) {
                property.declaration_source = body_property
                    .map(|source| (source.span, source.name_span))
                    .or_else(|| {
                        constructor_parameter.map(|source| (source.declaration_span, source.span))
                    })
                    // A script result is a compiler-created property, not a written declaration.
                    .filter(|_| !property.flags.has(DeclarationFlags::SCRIPT_RESULT))
                    .map(|(declaration, name)| {
                        let prefix = file
                            .declaration_prefixes
                            .at(declaration.lo)
                            .expect("a written property retains its declaration prefix");
                        let visibility_modifier =
                            file.declaration_prefixes.keywords(prefix).iter().find_map(
                                |&(keyword, span)| {
                                    matches!(
                                        keyword,
                                        crate::ast::ModifierKeyword::Public
                                            | crate::ast::ModifierKeyword::Private
                                            | crate::ast::ModifierKeyword::Internal
                                            | crate::ast::ModifierKeyword::Protected
                                    )
                                    .then_some(span)
                                },
                            );
                        crate::ir::IrPropertyDeclarationSource {
                            declaration: crate::diag::Span::new(
                                prefix.declaration_start,
                                declaration.hi,
                            ),
                            name,
                            keyword: prefix.keyword,
                            visibility_modifier,
                        }
                    });
                property.diagnostic_span = body_property
                    .map(|property| property.span)
                    .or_else(|| constructor_parameter.map(|property| property.span));
                property.getter_diagnostic_span = body_property.and_then(|property| {
                    let mut span = property.getter_span?;
                    if let Some(annotation) = property.getter_annotations.first() {
                        span.lo = annotation.at;
                    }
                    Some(span)
                });
                property.setter_diagnostic_span = body_property.and_then(|property| {
                    let setter = property.setter.as_ref()?;
                    let mut span = setter.span;
                    if let Some(annotation) = setter.annotations.first() {
                        span.lo = annotation.at;
                    }
                    Some(span)
                });
                if let Some(line) = property_line.filter(|line| *line != 0) {
                    property.decl_line = line;
                    let accessor_lines = accessor_lines.unwrap_or_default();
                    property.accessor_lines = crate::ir::IrAccessorLines {
                        getter: accessor_lines.getter,
                        setter: accessor_lines.setter,
                        getter_end: accessor_lines.getter_end,
                        setter_end: accessor_lines.setter_end,
                        declaration_end: accessor_lines.declaration_end,
                    };
                    property.decl_start_line = constructor_parameter
                        .map(|parameter| parameter.decl_start_line)
                        .unwrap_or(0);
                }
            }
        }

        if let Some(entry) = active.enum_entry(file, declaration) {
            if let Some(owner) = index
                .declaration_anchor(declaration)
                .and_then(|anchor| anchor.owner)
                .and_then(|owner| ir.checked_classifier_classes.get(&owner))
                .copied()
            {
                if let Some(ir_entry) = ir.classes[owner as usize]
                    .enum_entries
                    .iter_mut()
                    .find(|candidate| candidate.name == entry.name)
                {
                    ir_entry.decl_line = entry.decl_line;
                }
            }
        }
    }
    attach_specialized_copy_lines(ir);
    attach_specialized_copy_annotations(ir);
}

/// A call-site copy of an anonymous object can be taken before its declaration's members receive
/// their lines, when the caller is lowered in the same declaration unit. Its methods are the
/// declaration's methods regenerated for that call and keep their source lines, as kotlinc's do:
/// each copy takes the lines its source method has now. A copy of a copy follows its source, so
/// the copies are visited in the order they were taken.
fn attach_specialized_copy_lines(ir: &mut IrFile) {
    let mut copies = ir
        .specialized_anonymous_classes
        .iter()
        .map(|(&class, specialization)| {
            let mut methods = specialization
                .method_clones
                .iter()
                .map(|(&source, &copy)| (source, copy))
                .collect::<Vec<_>>();
            methods.sort_unstable();
            (class, methods)
        })
        .collect::<Vec<_>>();
    copies.sort_unstable_by_key(|(class, _)| *class);
    for (source, copy) in copies.into_iter().flat_map(|(_, methods)| methods) {
        let original = ir.function_position(source);
        let taken = ir.function_position_mut(copy);
        for (copied, line) in [
            (&mut taken.decl_line, original.decl_line),
            (&mut taken.signature_line, original.signature_line),
            (&mut taken.close_line, original.close_line),
            (&mut taken.end_line, original.end_line),
            (&mut taken.signature_offset, original.signature_offset),
            (&mut taken.name_offset, original.name_offset),
        ] {
            if copied.is_none() {
                *copied = line;
            }
        }
    }
}

/// Call-site copies of an anonymous object taken before the source class's metadata group ran
/// miss the annotations later attached to the source class and its methods. Propagate them in
/// ascending specialization order so copies-of-copies inherit transitively too.
pub(super) fn attach_specialized_copy_annotations(ir: &mut IrFile) {
    let mut copies = ir
        .specialized_anonymous_classes
        .iter()
        .map(|(&class, specialization)| {
            let mut methods = specialization
                .method_clones
                .iter()
                .map(|(&source, &copy)| (source, copy))
                .collect::<Vec<_>>();
            methods.sort_unstable();
            (class, specialization.source, methods)
        })
        .collect::<Vec<_>>();
    copies.sort_unstable_by_key(|(class, _, _)| *class);
    for (copy_class, source_class, methods) in copies {
        let source_applied = ir.classes[source_class as usize]
            .applied_annotations
            .clone();
        if source_applied.declares_annotations() {
            ir.classes[copy_class as usize].applied_annotations = source_applied;
        }
        let source_primary_ctor = ir.classes[source_class as usize]
            .primary_ctor_annotations
            .clone();
        if source_primary_ctor.declares_annotations() {
            ir.classes[copy_class as usize].primary_ctor_annotations = source_primary_ctor;
        }
        let source_fields = ir.classes[source_class as usize].field_annotations.clone();
        if !source_fields.is_empty() {
            ir.classes[copy_class as usize].field_annotations = source_fields;
        }
        let source_properties = ir.classes[source_class as usize]
            .property_annotations
            .clone();
        if !source_properties.is_empty() {
            ir.classes[copy_class as usize].property_annotations = source_properties;
        }
        let source_ctor_params = ir.classes[source_class as usize]
            .ctor_param_annotations
            .clone();
        if !source_ctor_params.is_empty() {
            let source_prefix = ir.classes[source_class as usize].constructor_prefix_count as usize;
            let copy_prefix = ir.classes[copy_class as usize].constructor_prefix_count as usize;
            assert!(
                source_prefix <= source_ctor_params.len(),
                "source class {source_class} constructor_prefix_count ({source_prefix}) exceeds ctor_param_annotations length ({})",
                source_ctor_params.len(),
            );
            let user_params = &source_ctor_params[source_prefix..];
            let mut shifted = Vec::with_capacity(copy_prefix + user_params.len());
            shifted.resize_with(copy_prefix, crate::ir::DeclarationAnnotations::default);
            shifted.extend_from_slice(user_params);
            ir.classes[copy_class as usize].ctor_param_annotations = shifted;
        }

        for (source_method, copy_method) in methods {
            if let Some(annotations) = ir.function_annotations.get(&source_method).cloned() {
                ir.function_annotations.insert(copy_method, annotations);
            }
            if let Some(annotations) = ir.function_source_annotations.get(&source_method).cloned() {
                ir.function_source_annotations
                    .insert(copy_method, annotations);
            }
            let source_param_annotations =
                ir.declared_parameters(source_method).annotations.clone();
            if !source_param_annotations.is_empty() {
                ir.declared_parameters_mut(copy_method).annotations = source_param_annotations;
            }
        }
    }
}

/// Attach declaration-only metadata for one already-bound source function. The stable declaration
/// is the join key for top-level functions, class members, and enum-entry members alike; source
/// ownership changes where the function is realized, not how its checked annotation payload is
/// transferred.
fn attach_function_metadata(
    function: &crate::ast::FunDecl,
    declaration: DeclarationId,
    info: &crate::resolve::TypeInfo,
    index: &ResolvedModuleIndex,
    ir: &mut IrFile,
) {
    let Some(callable) = index.callable_for_declaration(declaration) else {
        return;
    };
    let Some(&function_id) = ir.checked_callable_functions.get(&callable.id) else {
        return;
    };
    let annotations =
        super::declaration_metadata::declaration_annotations(&function.annotations, info);
    if annotations.declares_annotations() {
        ir.function_annotations.insert(function_id, annotations);
    }
    let source_retained =
        super::declaration_metadata::source_retained_annotations(&function.annotations, info);
    if !source_retained.is_empty() {
        ir.function_source_annotations
            .insert(function_id, source_retained);
    }
    let mut parameter_annotations = function
        .params
        .iter()
        .map(|parameter| {
            super::declaration_metadata::value_parameter_annotations(&parameter.annotations, info)
        })
        .collect::<Vec<_>>();
    if ir.extension_receiver_fns.contains(&function_id) {
        parameter_annotations.insert(
            (callable.shape.context_parameter_count as usize).min(parameter_annotations.len()),
            crate::ir::DeclarationAnnotations::default(),
        );
    }
    if parameter_annotations
        .iter()
        .any(crate::ir::DeclarationAnnotations::declares_annotations)
    {
        ir.declared_parameters_mut(function_id).annotations = parameter_annotations;
    }
    if let Some(spelling) = published_declaration_spellings(declaration, info, index) {
        ir.facts_mut(function_id).declared_spellings = Some(spelling.clone());
        if let Some(published) = ir
            .package_functions
            .iter_mut()
            .find(|published| published.function == function_id)
        {
            published.spellings = spelling;
        }
    }
}

/// Project declaration-owned inference policy for every function realized in one source file.
/// Unlike annotations that still migrate from active syntax, this fact is already part of the
/// finalized stable header and therefore also covers retained inline bodies that Pass 2 never
/// reparses as ordinary body work.
pub(super) fn attach_stable_function_inference_metadata(
    source: SourceFileId,
    index: &ResolvedModuleIndex,
    ir: &mut IrFile,
) {
    let functions = ir
        .checked_callable_functions
        .iter()
        .map(|(&callable, &function)| (callable, function))
        .collect::<Vec<_>>();
    for (callable, function) in functions {
        let Some(header) = index.callable(callable) else {
            continue;
        };
        if index
            .declaration_anchor(header.declaration)
            .is_none_or(|anchor| anchor.source != source)
        {
            continue;
        }
        let mut no_infer = (0..index.callable_parameter_name_count(callable))
            .map(|ordinal| {
                index
                    .callable_parameter(callable, ordinal as u32)
                    .is_some_and(|parameter| parameter.flags().is_no_infer())
            })
            .collect::<Vec<_>>();
        if ir.extension_receiver_fns.contains(&function) {
            no_infer.insert(
                (header.shape.context_parameter_count as usize).min(no_infer.len()),
                false,
            );
        }
        if no_infer.iter().any(|flag| *flag) {
            ir.declared_parameters_mut(function).no_infer = no_infer;
        }
    }
}

/// Record the annotations on `property`'s accessors for the accessor declarations lowering
/// materializes from it.
fn attach_property_metadata(
    property: &crate::ast::PropDecl,
    declaration: DeclarationId,
    info: &crate::resolve::TypeInfo,
    index: &ResolvedModuleIndex,
    ir: &mut IrFile,
) {
    let annotations = super::declaration_metadata::accessor_annotations(property, info);
    attach_accessor_annotations(annotations, declaration, index, ir);
    let Some(property_id) = index.property_for_declaration(declaration) else {
        return;
    };
    let header = index
        .declaration_header(declaration)
        .expect("a checked property retains its declaration header");
    if header.flags.has(DeclarationFlags::COMPANION_BLOCK_MEMBER) {
        let property_annotations =
            super::declaration_metadata::property_declaration_annotations(property, info);
        let field_annotations =
            super::declaration_metadata::property_field_annotations(property, info);
        if field_annotations.declares_annotations() {
            ir.companion_block_field_annotations
                .insert(property_id, field_annotations);
        }
        if property_annotations.declares_annotations() {
            let declaring_classifier = index
                .property(property_id)
                .and_then(|property| property.extension_receiver)
                .and_then(|receiver| receiver.get().non_null().obj_internal())
                .expect("a companion-block property retains its declaring classifier identity");
            let source_order = index
                .source_order(declaration)
                .expect("a companion-block property retains its stable source order");
            let declaring_class = index
                .classifier_declaration(declaring_classifier)
                .and_then(|classifier| ir.checked_classifier_classes.get(&classifier))
                .copied()
                .expect("a companion-block property retains its declaring classifier");
            let owner = &mut ir.classes[declaring_class as usize];
            assert!(
                !owner
                    .property_annotations
                    .iter()
                    .any(|existing| existing.source_order == source_order),
                "one property declaration publishes its annotations once"
            );
            owner
                .property_annotations
                .push(crate::ir::PropertyAnnotations {
                    source_order,
                    property: property.name.clone(),
                    annotations: property_annotations,
                });
        }
    }
    if let Some(package_property) = ir
        .package_properties
        .iter_mut()
        .find(|package_property| package_property.property == property_id)
    {
        if let Some(spelling) = published_declaration_spellings(declaration, info, index) {
            package_property.spellings = spelling;
        }
        let property_annotations =
            super::declaration_metadata::property_declaration_annotations(property, info);
        let field_annotations =
            super::declaration_metadata::property_field_annotations(property, info);
        ir.package_property_annotations.insert(
            property_id,
            crate::ir::PackagePropertyAnnotations {
                declares_metadata_annotations: property_annotations.declares_metadata_annotations()
                    || field_annotations.declares_metadata_annotations(),
                property: property_annotations,
                field: field_annotations,
            },
        );
    }
}

/// Record checked accessor annotations on the stable property declaration lowering consumes.
fn attach_accessor_annotations(
    annotations: crate::ir::AccessorAnnotations,
    declaration: DeclarationId,
    index: &ResolvedModuleIndex,
    ir: &mut IrFile,
) {
    if !annotations.declares_annotations() {
        return;
    }
    let Some(property_id) = index.property_for_declaration(declaration) else {
        return;
    };
    ir.accessor_annotations.insert(property_id, annotations);
}

/// Record the checked annotations of each top-level typealias on the alias the file publishes.
fn attach_type_alias_annotations(
    source: crate::fir::SourceFileId,
    index: &ResolvedModuleIndex,
    ir: &mut IrFile,
) {
    for &declaration in index.source_inventory(source) {
        let is_package_alias = index.declaration_anchor(declaration).is_some_and(|anchor| {
            anchor.kind == DeclarationKind::TypeAlias && anchor.owner.is_none()
        });
        let applications = index.declaration_applied_annotations(declaration);
        if !is_package_alias || applications.is_empty() {
            continue;
        }
        let Some(source_order) = index.source_order(declaration) else {
            continue;
        };
        let annotations = crate::ir::DeclarationAnnotations::from_resolved(
            applications.iter().map(|application| {
                let retention = index
                    .checked_annotation_retention(application.annotation)
                    .expect("a checked alias annotation has retention");
                (application, retention)
            }),
        );
        if let Some(alias) = ir
            .package_type_aliases
            .iter_mut()
            .find(|alias| alias.source_order == source_order)
        {
            alias.annotations = annotations;
        }
    }
}

pub(super) fn attach_checked_declaration_metadata(
    file: &File,
    active: &ActiveSourceDeclarations,
    info: &crate::resolve::TypeInfo,
    source: SourceFileId,
    selected_root: DeclarationId,
    index: &ResolvedModuleIndex,
    ir: &mut IrFile,
) {
    if !ir.file_annotations_attached {
        let annotations = file
            .file_annotations
            .iter()
            .map(|(annotation, _)| annotation.clone())
            .collect::<Vec<_>>();
        ir.file_annotations =
            super::declaration_metadata::declaration_annotations(&annotations, info);
        ir.file_annotations_attached = true;
        attach_type_alias_annotations(source, index, ir);
    }
    if let Some(function) = active.function(file, selected_root) {
        attach_function_metadata(function, selected_root, info, index, ir);
    }
    if let Some(property) = active.property(file, selected_root) {
        attach_property_metadata(property, selected_root, info, index, ir);
    }
    let Some((source_class, class)) = active.class(file, selected_root) else {
        return;
    };
    let stable_class = selected_root;
    let Some(class_id) = ir.checked_classifier_classes.get(&stable_class).copied() else {
        return;
    };
    let property_source_orders = class
        .props
        .iter()
        .enumerate()
        .filter(|(_, property)| property.is_property)
        .map(|(property_index, _)| {
            active
                .constructor_property_declaration(
                    source_class,
                    u32::try_from(property_index).expect("too many constructor properties"),
                )
                .and_then(|declaration| index.source_order(declaration))
        })
        .chain((0..class.body_props.len()).map(|property_index| {
            active
                .class_body_property_declaration(
                    source_class,
                    u32::try_from(property_index).expect("too many class properties"),
                )
                .and_then(|declaration| index.source_order(declaration))
        }))
        .collect::<Vec<_>>();
    let classifier = ir.classes[class_id as usize].fq_name_id();
    let ir_class = &mut ir.classes[class_id as usize];
    ir_class.applied_annotations =
        super::declaration_metadata::declaration_annotations(&class.annotations, info);
    ir_class.field_annotations = super::declaration_metadata::class_field_annotations(class, info);
    ir_class.property_annotations = super::declaration_metadata::class_property_annotations(
        class,
        info,
        &property_source_orders,
    );
    ir_class.primary_ctor_annotations = super::declaration_metadata::declaration_annotations(
        class
            .primary_ctor_annotations
            .as_deref()
            .unwrap_or_default(),
        info,
    );
    ir_class.ctor_param_annotations =
        super::declaration_metadata::primary_constructor_parameter_annotations(
            class,
            info,
            ir_class.constructor_prefix_count as usize,
        );

    for (ordinal, constructor) in class.secondary_ctors.iter().enumerate() {
        let Some(declaration) = index.owned_declaration(
            stable_class,
            DeclarationKind::Constructor,
            u32::try_from(ordinal + 1).expect("too many source secondary constructors"),
        ) else {
            continue;
        };
        let Some(checked) = ir.checked_constructor_bodies.get_mut(&declaration) else {
            continue;
        };
        checked.annotations =
            super::declaration_metadata::declaration_annotations(&constructor.annotations, info);
        // Parameter applications belong to the checked constructor signature. The active
        // class-body check need not revisit ordinary annotations on those parameters.
        let parameter_annotations = (0..constructor.params.len())
            .map(|position| {
                let position = u32::try_from(position).expect("too many constructor parameters");
                let applications = index.parameter_applied_annotations(declaration, position);
                crate::ir::DeclarationAnnotations::from_resolved(applications.iter().map(
                    |application| {
                        let retention = index
                            .checked_annotation_retention(application.annotation)
                            .expect("checked constructor parameter annotation has retention");
                        (application, retention)
                    },
                ))
            })
            .collect::<Vec<_>>();
        if parameter_annotations
            .iter()
            .any(crate::ir::DeclarationAnnotations::declares_annotations)
        {
            checked.parameter_annotations = parameter_annotations;
        }
    }

    // The superclass's slot among the declared supertypes, as resolution recorded it.
    if let Some(header) = index.classifier_header(stable_class) {
        let position = header.interfaces_written_before_superclass().len();
        if header.superclass.is_some() && position > 0 {
            ir.class_superclass_positions.insert(
                classifier,
                u32::try_from(position).expect("too many source supertypes"),
            );
        }
    }

    if let Some(header) = index.declaration_spellings(stable_class) {
        ir.class_declared_spellings
            .insert(classifier, header.clone());
    }

    let mut attach_property_spelling = |property: Option<DeclarationId>| {
        if let Some((source_order, spelling)) = property.and_then(|property| {
            Some((
                index.source_order(property)?,
                published_declaration_spellings(property, info, index)?,
            ))
        }) {
            ir.prop_declared_spellings
                .insert((classifier, source_order), spelling);
        }
    };
    let constructor_property_declaration = |property_index: usize| {
        active.constructor_property_declaration(
            source_class,
            u32::try_from(property_index).expect("too many constructor properties"),
        )
    };
    for (property_index, property) in class.props.iter().enumerate() {
        if property.is_property {
            attach_property_spelling(constructor_property_declaration(property_index));
        }
    }
    let body_property_declaration = |property_index: usize| {
        active.class_body_property_declaration(
            source_class,
            u32::try_from(property_index).expect("too many class properties"),
        )
    };
    for property_index in 0..class.body_props.len() {
        attach_property_spelling(body_property_declaration(property_index));
    }
    for (property_index, property) in class.props.iter().enumerate() {
        if !property.is_property {
            continue;
        }
        let Some(declaration) = constructor_property_declaration(property_index) else {
            continue;
        };
        let annotations =
            super::declaration_metadata::constructor_property_accessor_annotations(property, info);
        attach_accessor_annotations(annotations, declaration, index, ir);
    }
    for (property_index, property) in class.body_props.iter().enumerate() {
        if let Some(declaration) = body_property_declaration(property_index) {
            attach_property_metadata(property, declaration, info, index, ir);
        }
    }

    for (method, source_method) in class.methods.iter().enumerate() {
        let Some(stable_method) =
            index.owned_declaration(stable_class, DeclarationKind::Function, method as u32)
        else {
            continue;
        };
        attach_function_metadata(source_method, stable_method, info, index, ir);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ir::{IrClass, IrFunction};
    use crate::types::{type_name, Ty};

    #[test]
    fn generated_lines_update_only_the_selected_ir_identities() {
        let mut ir = IrFile::default();
        let selected_class = ir.add_class(IrClass::synthetic(type_name("x/Arbitrary")));
        let untouched_class = ir.add_class(IrClass::synthetic(type_name("x/Unrelated")));
        let function = || IrFunction {
            name: "generated".to_owned(),
            params: Vec::new(),
            ret: Ty::Unit,
            body: None,
            is_static: false,
            dispatch_receiver: None,
            param_checks: Vec::new(),
        };
        let selected_function = ir.add_fun(function());
        let untouched_function = ir.add_fun(function());

        attach_generated_declaration_lines(selected_class, &[selected_function], 7, &mut ir);

        assert_eq!(ir.classes[selected_class as usize].decl_line, 7);
        assert_eq!(ir.classes[selected_class as usize].decl_start_line, 7);
        assert_eq!(ir.classes[untouched_class as usize].decl_line, 0);
        assert_eq!(ir.classes[untouched_class as usize].decl_start_line, 0);
        assert_eq!(ir.function_position(selected_function).decl_line, Some(7));
        assert_eq!(
            ir.function_position(selected_function).signature_line,
            Some(7)
        );
        assert_eq!(ir.function_position(untouched_function).decl_line, None);
        assert_eq!(
            ir.function_position(untouched_function).signature_line,
            None
        );
    }
}
