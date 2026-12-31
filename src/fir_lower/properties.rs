use crate::fir::{
    DeclarationFlags, DeclarationId, DeclarationKind, FirBody, ResolvedModuleIndex, SourceFileId,
};
use crate::fx_hash::HashMap;

use crate::ir::{
    ExprId, FunId, IrCheckedOperation, IrCheckedProperty, IrExpr, IrField, IrFile, IrFunction,
    IrLocalPropertyLayout, IrNodeOrigin, IrProperty, IrStatic, IrfFlags,
};
use crate::types::{Ty, TypeName};

use super::dependency_templates::DependencyTemplateCache;
use super::{
    body_local_ownership::{semantic_owner, SemanticOwner},
    generics::{
        attach_accessor_type_parameters, classifier_layout_type_parameter,
        declaration_type_parameters,
    },
    lower_body_with_context, FileLoweringContext, FirFileLoweringFailure,
};

pub(super) fn declaration_source_order(
    index: &ResolvedModuleIndex,
    declaration: DeclarationId,
) -> Result<u32, FirFileLoweringFailure> {
    index
        .source_order(declaration)
        .ok_or(FirFileLoweringFailure::MissingSourceOrder(declaration))
}

pub(super) fn named_context_parameters(
    index: &ResolvedModuleIndex,
    declaration: DeclarationId,
    types: &[Ty],
) -> Result<Vec<(String, crate::types::ContextParameterKind, Ty)>, FirFileLoweringFailure> {
    let property = index
        .property_for_declaration(declaration)
        .ok_or(FirFileLoweringFailure::MissingProperty(declaration))?;
    types
        .iter()
        .enumerate()
        .map(|(ordinal, ty)| {
            let parameter = index
                .property_context_parameter(property, ordinal as u32)
                .ok_or(FirFileLoweringFailure::MissingProperty(declaration))?;
            let kind = parameter.kind;
            let name = match kind {
                crate::types::ContextParameterKind::Named
                | crate::types::ContextParameterKind::Anonymous => {
                    parameter.source_name.to_string()
                }
                crate::types::ContextParameterKind::LegacyReceiver => String::new(),
                crate::types::ContextParameterKind::None => {
                    return Err(FirFileLoweringFailure::MissingProperty(declaration));
                }
            };
            Ok((name, kind, *ty))
        })
        .collect()
}

pub(super) fn set_accessor_parameter_identities(
    index: &ResolvedModuleIndex,
    property: DeclarationId,
    setter: bool,
    function: FunId,
    ir: &mut IrFile,
) -> Result<(), FirFileLoweringFailure> {
    let property_id = index
        .property_for_declaration(property)
        .ok_or(FirFileLoweringFailure::MissingProperty(property))?;
    let property_header = index
        .property(property_id)
        .ok_or(FirFileLoweringFailure::MissingProperty(property))?;
    let mut identities = index
        .property_context_parameter_identities(property_id)
        .ok_or(FirFileLoweringFailure::MissingProperty(property))?
        .iter()
        .map(super::resolved_parameter_identity)
        .collect::<Vec<_>>();
    // A companion extension's classifier receiver is a scope qualifier, not an accessor parameter.
    if index
        .property_receiver(property_header)
        .and_then(crate::fir::DeclaredReceiver::value)
        .is_some()
    {
        let source_name = index
            .declaration_name(property)
            .ok_or(FirFileLoweringFailure::MissingCallable(property))?;
        ir.facts_mut(function).source_name = Some(source_name.to_owned());
        let receiver_position = property_header.context_parameter_count as usize;
        if receiver_position > identities.len() {
            return Err(FirFileLoweringFailure::MissingProperty(property));
        }
        identities.insert(
            receiver_position,
            crate::ir::IrParameterIdentity::extension_receiver(),
        );
    }
    if setter {
        let identity = index
            .property_setter_parameter_identity(property_id)
            .ok_or(FirFileLoweringFailure::MissingProperty(property))?;
        identities.push(super::resolved_parameter_identity(identity));
    }
    if ir.functions[function as usize].params.len() != identities.len() {
        return Err(FirFileLoweringFailure::MissingProperty(property));
    }
    ir.facts_mut(function).params = Some(crate::ir::FnParamInfo::identities(identities));
    Ok(())
}

pub(super) fn predeclare_properties(
    index: &ResolvedModuleIndex,
    source: SourceFileId,
    inline_payload_declarations: &crate::fx_hash::HashSet<DeclarationId>,
    ir: &mut IrFile,
) -> Result<(), FirFileLoweringFailure> {
    for declaration in super::declarations_for_lowering(index, source, inline_payload_declarations)
    {
        let Some(anchor) = index.declaration_anchor(declaration) else {
            continue;
        };
        if anchor.kind != DeclarationKind::Property {
            continue;
        }
        let body_local = index.is_body_local_declaration(declaration);
        let Some(header) = index.declaration_header(declaration) else {
            // Multiplatform actualization preserves the declaration coordinate while excluding the
            // matched `expect` property from the finalized semantic index. Body-local declarations
            // may also still be waiting for their selected Pass-2 group to publish.
            continue;
        };
        let enclosing = match semantic_owner(index, declaration) {
            SemanticOwner::Complete(enclosing) => enclosing,
            SemanticOwner::Deferred => continue,
        };
        let property = index
            .property_for_declaration(declaration)
            .and_then(|property| index.property(property));
        let Some(property) = property else {
            if body_local {
                continue;
            }
            return Err(FirFileLoweringFailure::MissingProperty(declaration));
        };
        if ir.checked_properties.contains_key(&property.id) {
            continue;
        }
        let Some(signature) = index.signature(declaration) else {
            if body_local {
                continue;
            }
            return Err(FirFileLoweringFailure::MissingProperty(declaration));
        };
        // An enum-entry body is a stable semantic ownership boundary. Its properties belong to
        // the entry subclass skeleton predeclared from that exact owner, not to the enclosing enum
        // classifier returned by ordinary classifier ancestry.
        let entry_class = anchor
            .owner
            .and_then(|owner| ir.checked_enum_entry_classes.get(&owner).copied());
        let class = entry_class
            .map(Ok)
            .or_else(|| {
                enclosing.map(|classifier| {
                    ir.checked_classifier_classes
                        .get(&classifier.declaration)
                        .copied()
                        .ok_or(FirFileLoweringFailure::MissingClassifier(
                            classifier.declaration,
                        ))
                })
            })
            .transpose()?;
        let name = index
            .declaration_name(declaration)
            .ok_or(FirFileLoweringFailure::MissingProperty(declaration))?
            .to_owned();
        let source_order = declaration_source_order(index, declaration)?;
        let (getter_declaration, getter_inline) = accessor_disposition(index, declaration, 0);
        let (setter_declaration, setter_inline) = accessor_disposition(index, declaration, 1);
        assert!(
            ir.checked_properties
                .insert(
                    property.id,
                    IrCheckedProperty {
                        declaration,
                        declaration_source: None,
                        annotations: index
                            .declaration_annotations(declaration)
                            .to_vec()
                            .into_boxed_slice(),
                        diagnostic_span: None,
                        getter_diagnostic_span: None,
                        setter_diagnostic_span: None,
                        source_order,
                        decl_line: 0,
                        decl_start_line: 0,
                        accessor_lines: crate::ir::IrAccessorLines::default(),
                        initialization_order: header.initialization_order,
                        class,
                        name,
                        // A property always stores/returns a value. Source `Unit` therefore uses
                        // the `kotlin.Unit` singleton reference rather than a void method/field
                        // descriptor; function-return `Unit` remains the distinct effect type.
                        ty: crate::types::stored_value_ty(signature.result.get()),
                        storage_ty: None,
                        visibility: header.visibility,
                        flags: header.flags,
                        initializer: None,
                        has_constant_initializer: false,
                        script_effect: false,
                        delegate: None,
                        delegate_plan: None,
                        getter: None,
                        setter: None,
                        getter_declaration,
                        getter_inline,
                        setter_declaration,
                        setter_inline,
                    },
                )
                .is_none(),
            "a stable property has one common-IR declaration"
        );
    }
    Ok(())
}

/// A foreign inline accessor is a template in the caller's file, not a property declared there.
/// Local classes copied out of that accessor still name it as their enclosure, which is resolved
/// through the property layout. Publish the layout the template's functions already describe.
fn publish_foreign_accessor_layouts(
    index: &ResolvedModuleIndex,
    ir: &IrFile,
    realizations: &mut HashMap<crate::fir::PropertyId, IrLocalPropertyLayout>,
) -> Result<(), FirFileLoweringFailure> {
    let mut accessors: HashMap<crate::fir::PropertyId, (Option<FunId>, Option<FunId>)> =
        HashMap::default();
    for (&declaration, &function) in &ir.inline_property_access.accessor_functions {
        let Some(anchor) = index.declaration_anchor(declaration) else {
            continue;
        };
        if anchor.kind != DeclarationKind::Accessor {
            continue;
        }
        let Some(property) = anchor.owner else {
            continue;
        };
        let Some(property_id) = index.property_for_declaration(property) else {
            continue;
        };
        if realizations.contains_key(&property_id) {
            continue;
        }
        let slot = accessors.entry(property_id).or_default();
        match anchor.sibling {
            0 => slot.0 = Some(function),
            1 => slot.1 = Some(function),
            _ => return Err(FirFileLoweringFailure::MissingProperty(property)),
        }
    }
    for (property_id, (getter, setter)) in accessors {
        let Some(getter) = getter else {
            continue;
        };
        let shape = index
            .property(property_id)
            .ok_or(FirFileLoweringFailure::MissingProperty(
                DeclarationId::from_raw(property_id.raw()),
            ))?;
        let extension = index
            .property_receiver(shape)
            .and_then(crate::fir::DeclaredReceiver::value)
            .map(crate::fir::ResolvedTy::get);
        let context_parameters = index
            .signature(shape.declaration)
            .and_then(|signature| {
                signature
                    .parameters
                    .get(..shape.context_parameter_count as usize)
            })
            .ok_or(FirFileLoweringFailure::MissingProperty(shape.declaration))?
            .iter()
            .map(|parameter| parameter.get())
            .collect::<Vec<_>>();
        if index.enclosing_classifier(shape.declaration).is_some() {
            // A member template's class is realized with the member. Only a package accessor is
            // enclosed from this file, and its layout carries no storage of its own.
            continue;
        }
        realizations.insert(
            property_id,
            IrLocalPropertyLayout::TopLevelAccessor {
                getter,
                setter,
                receiver: extension,
                context_parameters,
                delegate: None,
            },
        );
    }
    Ok(())
}

/// Finish the declaration-oriented property structures consumed by common lowering and backends.
/// The checked-property table is deliberately source-oriented while bodies are arriving; this step
/// publishes storage and accessor declarations once every body in the file has been consumed.
pub(super) fn finalize_properties(
    index: &ResolvedModuleIndex,
    ir: &mut IrFile,
    templates: &mut DependencyTemplateCache,
) -> Result<(), FirFileLoweringFailure> {
    let mut properties = ir
        .checked_properties
        .iter()
        .filter_map(|(id, property)| {
            let anchor = index.declaration_anchor(property.declaration)?;
            Some((anchor, *id, property.clone()))
        })
        .map(|(anchor, id, property)| {
            Ok((
                declaration_source_order(index, property.declaration)?,
                anchor,
                id,
                property,
            ))
        })
        .collect::<Result<Vec<_>, FirFileLoweringFailure>>()?;
    properties.sort_by_key(|(source_order, anchor, _, _)| (*source_order, anchor.sibling));

    let mut realizations = HashMap::default();
    let mut initialization: HashMap<crate::ir::ClassId, Vec<(u32, ExprId)>> = HashMap::default();
    for (source_order, anchor, property_id, property) in properties {
        let declaration = property.declaration;
        let decl_line = property.decl_line;
        let decl_start_line = property.decl_start_line;
        let accessor_lines = property.accessor_lines;
        let shape = index
            .property(property_id)
            .ok_or(FirFileLoweringFailure::MissingProperty(
                property.declaration,
            ))?;
        let context_parameters = index
            .signature(property.declaration)
            .and_then(|signature| {
                signature
                    .parameters
                    .get(..shape.context_parameter_count as usize)
            })
            .ok_or(FirFileLoweringFailure::UnsupportedPropertyShape(
                property.declaration,
            ))?
            .iter()
            .map(|parameter| parameter.get())
            .collect::<Vec<_>>();
        // As with companion-block functions, the classifier receiver is retained in the stable
        // property shape solely for associated lookup. Checked FIR has already erased it as a value
        // receiver, so common IR must expose a receiverless top-level realization.
        if let Some(effect) = script_effect_statement(&property)? {
            // A script that ends with an effect keeps no `$$result`: the expression is the last
            // statement of its initialization.
            initialization
                .entry(effect.class)
                .or_default()
                .push((effect.order, effect.initializer));
            ir.checked_properties.remove(&property_id);
            continue;
        }
        let extension_receiver = index
            .property_receiver(shape)
            .and_then(crate::fir::DeclaredReceiver::value)
            .map(crate::fir::ResolvedTy::get);
        match property.class {
            Some(class) if extension_receiver.is_some() => materialize_member_extension_property(
                index,
                PropertyMaterialization {
                    source_order,
                    property_id,
                    property,
                    context_parameters,
                },
                super::delegated_properties::MemberExtensionOwner {
                    class_id: class,
                    receiver: extension_receiver.expect("guarded member extension receiver"),
                },
                ir,
                templates,
                &mut realizations,
                &mut initialization,
            )?,
            Some(class_id) => materialize_member_property(
                index,
                MemberProperty {
                    anchor,
                    source_order,
                    property_id,
                    property,
                    class_id,
                    context_parameters,
                },
                ir,
                templates,
                &mut realizations,
                &mut initialization,
            )?,
            None => materialize_top_level_property(
                index,
                PropertyMaterialization {
                    source_order,
                    property_id,
                    property,
                    context_parameters,
                },
                extension_receiver,
                ir,
                templates,
                &mut realizations,
            )?,
        }
        if decl_line != 0 {
            let layout = realizations
                .get(&property_id)
                .cloned()
                .ok_or(FirFileLoweringFailure::MissingProperty(declaration))?;
            apply_property_decl_line(ir, &layout, decl_line, accessor_lines);
            // A constructor property additionally publishes where its declaration STARTS, which is
            // the line the constructor's store of it maps to. Attach the role to the exact backing
            // field selected above; emission must not rediscover it from the field's spelling.
            if decl_start_line != 0 {
                if let IrLocalPropertyLayout::Member {
                    class,
                    backing_field: Some(field),
                    ..
                } = &layout
                {
                    if let Some(field) = ir.classes[*class as usize].fields.get_mut(*field as usize)
                    {
                        field.constructor_store_line = decl_start_line;
                    }
                }
            }
        }
    }
    merge_class_initialization(ir, initialization)?;
    realize_backing_field_operations(index, ir, &realizations)?;
    publish_foreign_accessor_layouts(index, ir, &mut realizations)?;
    ir.local_property_layouts.extend(realizations);
    attach_declared_accessor_annotations(ir);
    // Accessor functions exist now, and checked reads still carry the call site's type arguments.
    // Splice `inline` accessors before a backend turns the read into a call and drops those
    // arguments: a reified `T::class` in the accessor is the call site's class.
    super::inlining::splice_inline_property_accessors(index, ir)?;
    super::inlining::publish_reified_anonymous_accessors(index, ir)?;
    Ok(())
}

/// Anchor `layout`'s storage and accessors on the property's line, and a written accessor on its
/// own header line. An accessor with a body additionally retains that body's last line.
pub(super) fn apply_property_decl_line(
    ir: &mut IrFile,
    layout: &IrLocalPropertyLayout,
    line: u32,
    accessor_lines: crate::ir::IrAccessorLines,
) {
    let (getter, setter) = match layout {
        IrLocalPropertyLayout::TopLevelStorage {
            storage,
            getter,
            setter,
            ..
        } => {
            if let Some(storage) = ir.statics.get_mut(*storage as usize) {
                storage.line = line;
                storage.accessor_lines = accessor_lines;
            }
            (*getter, *setter)
        }
        IrLocalPropertyLayout::TopLevelAccessor { getter, setter, .. }
        | IrLocalPropertyLayout::MemberExtension { getter, setter, .. } => (Some(*getter), *setter),
        IrLocalPropertyLayout::Member {
            class,
            owner,
            getter,
            setter,
            name,
            property,
            ..
        } => {
            ir.prop_decl_lines.insert((*owner, name.clone()), line);
            if let Some(property) = ir.classes[*class as usize]
                .properties
                .get_mut(*property as usize)
            {
                property.decl_line = line;
            }
            (*getter, *setter)
        }
    };
    let own = |accessor_line: u32| {
        if accessor_line == 0 {
            line
        } else {
            accessor_line
        }
    };
    for (function, accessor_line, end_line) in [
        (getter, accessor_lines.getter, accessor_lines.getter_end),
        (setter, accessor_lines.setter, accessor_lines.setter_end),
    ] {
        if let Some(function) = function {
            ir.function_position_mut(function).decl_line = Some(own(accessor_line));
            if end_line != 0 {
                ir.function_position_mut(function).end_line = Some(end_line);
            }
        }
    }
}

/// A checked property together with the source position its realization keeps.
struct PropertyMaterialization {
    source_order: u32,
    property_id: crate::fir::PropertyId,
    property: IrCheckedProperty,
    context_parameters: Vec<Ty>,
}

fn materialize_member_extension_property(
    index: &ResolvedModuleIndex,
    materialization: PropertyMaterialization,
    owner: super::delegated_properties::MemberExtensionOwner,
    ir: &mut IrFile,
    templates: &mut DependencyTemplateCache,
    realizations: &mut HashMap<crate::fir::PropertyId, IrLocalPropertyLayout>,
    initialization: &mut HashMap<crate::ir::ClassId, Vec<(u32, ExprId)>>,
) -> Result<(), FirFileLoweringFailure> {
    let super::delegated_properties::MemberExtensionOwner { class_id, receiver } = owner;
    let PropertyMaterialization {
        source_order,
        property_id,
        property,
        context_parameters,
    } = materialization;
    if property.delegate.is_some() || property.delegate_plan.is_some() {
        return super::delegated_properties::materialize_member_extension_delegate(
            index,
            super::delegated_properties::DelegatedDeclaration {
                source_order,
                property_id,
                property,
                context_parameters,
            },
            super::delegated_properties::MemberExtensionOwner { class_id, receiver },
            ir,
            templates,
            realizations,
            initialization,
        );
    }
    if property.initializer.is_some() {
        return Err(FirFileLoweringFailure::UnsupportedPropertyShape(
            property.declaration,
        ));
    }
    let owner = ir.classes[class_id as usize].fq_name;
    let interface = ir.classes[class_id as usize].is_interface;
    let is_abstract =
        property.getter.is_none() && (interface || property.flags.has(DeclarationFlags::ABSTRACT));
    let mut getter_parameters = context_parameters.clone();
    getter_parameters.push(receiver);
    let getter = match property.getter {
        Some(body) => add_accessor_function(
            ir,
            AccessorFunctionInput::getter(
                crate::names::property_getter_name(&property.name),
                getter_parameters,
                property.ty,
                body,
                AccessorResult::AsDeclared,
            )
            .with_dispatch_receiver(owner),
        ),
        None if is_abstract => add_abstract_accessor_function(
            ir,
            crate::names::property_getter_name(&property.name),
            getter_parameters,
            property.ty,
            owner,
        ),
        None => {
            return Err(FirFileLoweringFailure::UnsupportedPropertyShape(
                property.declaration,
            ));
        }
    };
    let mutable = property.flags.has(DeclarationFlags::MUTABLE);
    let setter_parameters = || {
        let mut parameters = context_parameters.clone();
        parameters.push(receiver);
        parameters.push(property.ty);
        parameters
    };
    let setter = match property.setter {
        Some(body) => Some(add_accessor_function(
            ir,
            AccessorFunctionInput::setter(
                crate::names::property_setter_name(&property.name),
                setter_parameters(),
                body,
            )
            .with_dispatch_receiver(owner),
        )),
        None if is_abstract && mutable => Some(add_abstract_accessor_function(
            ir,
            crate::names::property_setter_name(&property.name),
            setter_parameters(),
            Ty::Unit,
            owner,
        )),
        None => None,
    };
    set_accessor_parameter_identities(index, property.declaration, false, getter, ir)?;
    if let Some(setter) = setter {
        set_accessor_parameter_identities(index, property.declaration, true, setter, ir)?;
    }
    record_accessor_visibilities(
        index,
        property.declaration,
        property.visibility,
        Some(getter),
        setter,
        ir,
    );
    let type_params = declaration_type_parameters(index, property.declaration);
    for function in std::iter::once(getter).chain(setter) {
        ir.facts_mut(function).source_order = Some(source_order);
        ir.fresh_method_decls.push(function);
        if property.flags.has(DeclarationFlags::OPEN)
            || property.flags.has(DeclarationFlags::ABSTRACT)
        {
            ir.open_methods.insert(function);
        }
        ir.classes[class_id as usize].methods.push(function);
        // A member-extension accessor's JVM method parameters include its extension receiver.
        // Preserve that exact declaration shape even when only the enclosing class owns the type
        // parameter (`class C<T> { val String.x: T }`): accessor synthesis does not pass through
        // `attach_callable_generic_facts`, and erasure would otherwise lose the receiver-bearing
        // generic `Signature`.
        let signature = &ir.functions[function as usize];
        ir.member_semantic_sigs
            .insert(function, (signature.params.clone(), signature.ret));
        if !type_params.is_empty() {
            ir.signatures.insert(
                function,
                crate::ir::IrGenericSig {
                    type_params: type_params.clone(),
                    params: signature.params.clone(),
                    ret: Some(signature.ret),
                    supers: Vec::new(),
                },
            );
        }
    }
    ir.member_ext_props
        .entry(owner)
        .or_default()
        .push(crate::ir::MemberExtProp {
            name: property.name.clone(),
            declaration_span: property.declaration_source.map(|source| source.declaration),
            diagnostic_span: property.diagnostic_span,
            getter_diagnostic_span: property.getter_diagnostic_span,
            setter_diagnostic_span: property.setter_diagnostic_span,
            source_order,
            receiver,
            ty: property.ty,
            context_params: named_context_parameters(
                index,
                property.declaration,
                &context_parameters,
            )?,
            is_var: mutable,
            is_abstract,
            modifiers: member_property_modifiers(property.flags, property.visibility, interface),
            delegate_field: None,
            getter,
            setter,
            visibility: property.visibility,
            setter_visibility: setter_visibility(index, property.declaration, property.visibility),
            type_params,
            return_value_status: Default::default(),
            accessor_annotations: ir
                .accessor_annotations
                .get(&property_id)
                .cloned()
                .unwrap_or_default(),
        });
    realizations.insert(
        property_id,
        IrLocalPropertyLayout::MemberExtension {
            owner,
            interface,
            name: property.name,
            getter,
            setter,
            receiver,
            ty: property.ty,
            context_parameters,
            dispatched: member_property_modifiers(property.flags, property.visibility, interface)
                .dispatches(ir.classes[class_id as usize].is_value, property.visibility),
        },
    );
    Ok(())
}

fn materialize_top_level_property(
    index: &ResolvedModuleIndex,
    materialization: PropertyMaterialization,
    extension_receiver: Option<Ty>,
    ir: &mut IrFile,
    templates: &mut DependencyTemplateCache,
    realizations: &mut HashMap<crate::fir::PropertyId, IrLocalPropertyLayout>,
) -> Result<(), FirFileLoweringFailure> {
    let PropertyMaterialization {
        source_order,
        property_id,
        property,
        context_parameters,
    } = materialization;
    if property.delegate.is_some() || property.delegate_plan.is_some() {
        return super::delegated_properties::materialize_top_level_delegate(
            super::delegated_properties::DelegatedDeclaration {
                source_order,
                property_id,
                property,
                context_parameters,
            },
            extension_receiver,
            index,
            ir,
            templates,
            realizations,
        );
    }
    let companion_block_owner = companion_block_owner(index, property_id, &property, ir)?;
    let has_storage = property.initializer.is_some()
        || property.flags.has(DeclarationFlags::LATEINIT)
        || property.flags.has(DeclarationFlags::EXPLICIT_BACKING_FIELD);
    if has_storage && property.delegate.is_none() {
        if !context_parameters.is_empty() {
            return Err(FirFileLoweringFailure::UnsupportedPropertyShape(
                property.declaration,
            ));
        }
        let init = match property.initializer {
            Some(initializer) => Some(initializer),
            None if property.flags.has(DeclarationFlags::LATEINIT) => None,
            None => {
                return Err(FirFileLoweringFailure::UnsupportedPropertyShape(
                    property.declaration,
                ));
            }
        };
        let storage_index = u32::try_from(ir.statics.len())
            .map_err(|_| FirFileLoweringFailure::UnsupportedPropertyShape(property.declaration))?;
        ir.statics.push(IrStatic {
            name: property.name.clone(),
            ty: property.storage_ty.unwrap_or(property.ty),
            init,
            is_var: property.flags.has(DeclarationFlags::MUTABLE),
            is_const: property.flags.has(DeclarationFlags::CONST),
            is_lateinit: property.flags.has(DeclarationFlags::LATEINIT),
            owner: companion_block_owner.map(|class| ir.classes[class as usize].fq_name_id()),
            visibility: property.visibility,
            erased_declared_ty: None,
            accessors: top_level_accessors(index, &property),
            line: 0,
            accessor_lines: crate::ir::IrAccessorLines::default(),
            source_order,
            property_delegate: false,
            deferred: false,
            phase: crate::ir::IrStaticPhases::default(),
        });
        if companion_block_owner.is_some() {
            ir.companion_blocks.mark_storage(storage_index);
        }
        let getter = property.getter.map(|body| {
            add_accessor_function(
                ir,
                AccessorFunctionInput::getter(
                    crate::names::property_getter_name(&property.name),
                    Vec::new(),
                    property.ty,
                    body,
                    AccessorResult::AsDeclared,
                ),
            )
        });
        let setter = property.setter.map(|body| {
            add_accessor_function(
                ir,
                AccessorFunctionInput::setter(
                    crate::names::property_setter_name(&property.name),
                    vec![property.ty],
                    body,
                ),
            )
        });
        for accessor in getter.into_iter().chain(setter) {
            ir.facts_mut(accessor).source_order = Some(source_order);
        }
        if let Some(getter) = getter {
            set_accessor_parameter_identities(index, property.declaration, false, getter, ir)?;
        }
        if let Some(setter) = setter {
            set_accessor_parameter_identities(index, property.declaration, true, setter, ir)?;
        }
        record_accessor_visibilities(
            index,
            property.declaration,
            property.visibility,
            getter,
            setter,
            ir,
        );
        if let Some(owner) = companion_block_owner {
            place_companion_block_accessors(ir, owner, getter.into_iter().chain(setter));
            record_companion_block_property(
                index,
                ir,
                owner,
                property_id,
                &property,
                CompanionBlockRealization {
                    storage: Some(storage_index),
                    getter,
                    setter,
                    source_order,
                },
            );
        }
        realizations.insert(
            property_id,
            IrLocalPropertyLayout::TopLevelStorage {
                storage: storage_index,
                getter,
                setter,
                qualifier: None,
            },
        );
        return Ok(());
    }
    let Some(getter_body) = property.getter else {
        return Err(FirFileLoweringFailure::UnsupportedPropertyShape(
            property.declaration,
        ));
    };
    let receiver_parameters = context_parameters
        .iter()
        .copied()
        .chain(extension_receiver)
        .collect::<Vec<_>>();
    let declaration = property.declaration;
    let getter = add_accessor_function(
        ir,
        AccessorFunctionInput::getter(
            crate::names::property_getter_name(&property.name),
            receiver_parameters.clone(),
            property.ty,
            getter_body,
            AccessorResult::AsDeclared,
        ),
    );
    let setter = property.setter.map(|body| {
        let mut parameters = receiver_parameters.clone();
        parameters.push(property.ty);
        add_accessor_function(
            ir,
            AccessorFunctionInput::setter(
                crate::names::property_setter_name(&property.name),
                parameters,
                body,
            ),
        )
    });
    let type_params = declaration_type_parameters(index, declaration);
    if !type_params.is_empty() {
        // The accessors are generic methods (`<P>getP(TP;)`), as a member extension's are.
        for function in std::iter::once(getter).chain(setter) {
            let signature = &ir.functions[function as usize];
            ir.signatures.insert(
                function,
                crate::ir::IrGenericSig {
                    type_params: type_params.clone(),
                    params: signature.params.clone(),
                    ret: Some(signature.ret),
                    supers: Vec::new(),
                },
            );
        }
        ir.record_top_level_generic_property(crate::ir::IrGenericTopLevelProperty {
            name: property.name.clone(),
            is_var: property.flags.has(DeclarationFlags::MUTABLE),
            getter,
            setter,
            type_params,
        });
    }
    for accessor in std::iter::once(getter).chain(setter) {
        ir.facts_mut(accessor).source_order = Some(source_order);
    }
    set_accessor_parameter_identities(index, declaration, false, getter, ir)?;
    if let Some(setter) = setter {
        set_accessor_parameter_identities(index, declaration, true, setter, ir)?;
    }
    record_accessor_visibilities(
        index,
        declaration,
        property.visibility,
        Some(getter),
        setter,
        ir,
    );
    if let Some(owner) = companion_block_owner {
        place_companion_block_accessors(ir, owner, std::iter::once(getter).chain(setter));
        record_companion_block_property(
            index,
            ir,
            owner,
            property_id,
            &property,
            CompanionBlockRealization {
                storage: None,
                getter: Some(getter),
                setter,
                source_order,
            },
        );
    }
    realizations.insert(
        property_id,
        IrLocalPropertyLayout::TopLevelAccessor {
            getter,
            setter,
            receiver: extension_receiver,
            context_parameters,
            delegate: None,
        },
    );
    Ok(())
}

/// The class whose `companion { … }` block declared this top-level-shaped property, if any: the
/// same-file class its [`super::companion_blocks::static_placement`] names.
pub(super) fn companion_block_owner(
    index: &ResolvedModuleIndex,
    property_id: crate::fir::PropertyId,
    property: &IrCheckedProperty,
    ir: &IrFile,
) -> Result<Option<crate::ir::ClassId>, FirFileLoweringFailure> {
    let failure = FirFileLoweringFailure::MissingProperty(property.declaration);
    let receiver = index
        .property(property_id)
        .and_then(|shape| shape.extension_receiver)
        .map(|receiver| receiver.get());
    let placement =
        super::companion_blocks::static_placement(property.flags, receiver, failure.clone())?;
    super::companion_blocks::declaring_class_in_file(ir, placement, failure)
}

/// A companion-block property's accessors are static methods of its class, like its functions.
pub(super) fn place_companion_block_accessors(
    ir: &mut IrFile,
    owner: crate::ir::ClassId,
    accessors: impl Iterator<Item = FunId>,
) {
    for accessor in accessors {
        ir.classes[owner as usize].methods.push(accessor);
        ir.companion_blocks.place_function(accessor, owner);
    }
}

/// Where a `companion { … }` block property was realized on its class: its static storage (absent
/// for an accessor-only property), its generated accessors, and its source position.
pub(super) struct CompanionBlockRealization {
    pub(super) storage: Option<u32>,
    pub(super) getter: Option<FunId>,
    pub(super) setter: Option<FunId>,
    pub(super) source_order: u32,
}

pub(super) fn record_companion_block_property(
    index: &ResolvedModuleIndex,
    ir: &mut IrFile,
    owner: crate::ir::ClassId,
    property_id: crate::fir::PropertyId,
    property: &IrCheckedProperty,
    realization: CompanionBlockRealization,
) {
    let CompanionBlockRealization {
        storage,
        getter,
        setter,
        source_order,
    } = realization;
    let class = ir.classes[owner as usize].fq_name_id();
    let has_constant = index.compile_time_constant(property.declaration).is_some()
        || ir.companion_blocks.has_constant_initializer(property_id);
    let field_annotations = ir
        .companion_block_field_annotations
        .remove(&property_id)
        .unwrap_or_default();
    ir.companion_blocks
        .record_property(crate::ir::IrCompanionBlockProperty {
            class,
            name: property.name.clone(),
            declaration_span: property.declaration_source.map(|source| source.declaration),
            diagnostic_span: property.diagnostic_span,
            getter_diagnostic_span: property.getter_diagnostic_span,
            setter_diagnostic_span: property.setter_diagnostic_span,
            field_annotations,
            annotations: index
                .declaration_annotations(property.declaration)
                .to_vec()
                .into_boxed_slice(),
            flags: property.flags,
            ty: property.ty,
            is_var: property.flags.has(DeclarationFlags::MUTABLE),
            is_const: property.flags.has(DeclarationFlags::CONST),
            has_constant,
            visibility: property.visibility,
            setter_visibility: setter_visibility(index, property.declaration, property.visibility),
            modifiers: member_property_modifiers(property.flags, property.visibility, false),
            storage,
            getter,
            setter,
            source_order,
        });
}

pub(super) fn stamp_generated_property_nodes(
    ir: &mut IrFile,
    first: usize,
    cause: Option<crate::fir::OriginId>,
) {
    let Some(cause) = cause else {
        return;
    };
    for raw in first..ir.exprs.len() {
        ir.fir_origins
            .entry(raw as u32)
            .or_insert(IrNodeOrigin::Synthetic {
                cause,
                kind: crate::fir::SyntheticOriginKind::GeneratedAccessor,
            });
    }
}

/// One checked class member property, with where it sits in its class.
struct MemberProperty {
    anchor: crate::fir::StableDeclarationAnchor,
    source_order: u32,
    property_id: crate::fir::PropertyId,
    property: IrCheckedProperty,
    class_id: crate::ir::ClassId,
    context_parameters: Vec<Ty>,
}

/// Hand the annotations on each declared accessor to that accessor function, and those on a
/// declared setter's value parameter to its last parameter. A default accessor has no function
/// here; a backend realizes it from [`IrFile::accessor_annotations`].
fn attach_declared_accessor_annotations(ir: &mut IrFile) {
    let declared = ir
        .accessor_annotations
        .iter()
        .filter_map(|(property, annotations)| {
            let (getter, setter) = match ir.local_property_layouts.get(property)? {
                IrLocalPropertyLayout::TopLevelStorage { getter, setter, .. }
                | IrLocalPropertyLayout::Member { getter, setter, .. } => (*getter, *setter),
                IrLocalPropertyLayout::TopLevelAccessor { getter, setter, .. }
                | IrLocalPropertyLayout::MemberExtension { getter, setter, .. } => {
                    (Some(*getter), *setter)
                }
            };
            Some((getter, setter, annotations.clone()))
        })
        .collect::<Vec<_>>();
    for (getter, setter, annotations) in declared {
        if let Some(getter) = getter.filter(|_| annotations.getter.declares_annotations()) {
            ir.function_annotations.insert(getter, annotations.getter);
        }
        let Some(setter) = setter else {
            continue;
        };
        if annotations.setter.declares_annotations() {
            ir.function_annotations.insert(setter, annotations.setter);
        }
        if annotations.setter_parameter.declares_annotations() {
            let mut parameters = vec![
                crate::ir::DeclarationAnnotations::default();
                ir.functions[setter as usize].params.len()
            ];
            if let Some(value) = parameters.last_mut() {
                *value = annotations.setter_parameter;
            }
            ir.declared_parameters_mut(setter).annotations = parameters;
        }
    }
}

fn materialize_member_property(
    index: &ResolvedModuleIndex,
    member: MemberProperty,
    ir: &mut IrFile,
    templates: &mut DependencyTemplateCache,
    realizations: &mut HashMap<crate::fir::PropertyId, IrLocalPropertyLayout>,
    initialization: &mut HashMap<crate::ir::ClassId, Vec<(u32, ExprId)>>,
) -> Result<(), FirFileLoweringFailure> {
    let MemberProperty {
        anchor,
        source_order,
        property_id,
        property,
        class_id,
        context_parameters,
    } = member;
    let owner = ir.classes[class_id as usize].fq_name;
    let needs_property_reference_bridge = (property.visibility.is_private()
        || setter_visibility(index, property.declaration, property.visibility).is_private())
        && ir.exprs.iter().any(|expression| {
            matches!(
                expression,
                IrExpr::Checked(checked_op) if matches!(&**checked_op, IrCheckedOperation::PropertyReference {
                    target,
                    ..
                } if target.module() == Some(property_id)))
        });
    let class_flags = anchor
        .owner
        .and_then(|owner| index.declaration_header(owner))
        .map(|header| header.flags)
        .unwrap_or_default();
    if property.delegate.is_some() || property.delegate_plan.is_some() {
        return super::delegated_properties::materialize_member_delegate(
            index,
            super::delegated_properties::DelegatedDeclaration {
                source_order,
                property_id,
                property,
                context_parameters,
            },
            class_id,
            ir,
            templates,
            realizations,
            initialization,
        );
    }
    // A checked member `const val` is necessarily declared on an object/companion. Its common-IR
    // declaration is static storage owned by that semantic classifier, not an instance property:
    // the JVM pass may subsequently move a companion constant to its outer class, while other
    // backends retain the same semantic owner. Keeping it as an `IrProperty` would manufacture an
    // instance backing field/getter and leave the backend's selected static reads without a field.
    if property.flags.has(DeclarationFlags::CONST) {
        if !class_flags.has(DeclarationFlags::SINGLETON)
            || !context_parameters.is_empty()
            || property.flags.has(DeclarationFlags::MUTABLE)
        {
            return Err(FirFileLoweringFailure::UnsupportedPropertyShape(
                property.declaration,
            ));
        }
        let initializer =
            property
                .initializer
                .ok_or(FirFileLoweringFailure::UnsupportedPropertyShape(
                    property.declaration,
                ))?;
        let static_id = u32::try_from(ir.statics.len())
            .map_err(|_| FirFileLoweringFailure::ValueIdentityOverflow)?;
        ir.statics.push(IrStatic {
            name: property.name,
            ty: property.ty,
            init: Some(initializer),
            is_var: false,
            is_const: true,
            is_lateinit: false,
            owner: Some(owner),
            visibility: property.visibility,
            erased_declared_ty: None,
            accessors: crate::ir::IrStaticAccessors::DEFAULT,
            line: 0,
            accessor_lines: crate::ir::IrAccessorLines::default(),
            source_order,
            property_delegate: false,
            deferred: false,
            phase: crate::ir::IrStaticPhases::default(),
        });
        ir.declared_class_statics
            .entry(owner)
            .or_default()
            .push(static_id);
        realizations.insert(
            property_id,
            IrLocalPropertyLayout::TopLevelStorage {
                storage: static_id,
                getter: None,
                setter: None,
                qualifier: Some(owner),
            },
        );
        return Ok(());
    }
    // A retained body's capture-storage property is the capture's constructor-prefix field. A
    // capture only constructor code reads (a super-constructor argument) is a parameter kept in no
    // field, as kotlinc keeps it, so its storage property declares no field of its own either.
    // The property's anchor addresses its capture by checked ordinal, which is the capture's
    // position in the constructor prefix.
    let fieldless_capture = if property.flags.has(DeclarationFlags::CAPTURE_STORAGE) {
        let capture = ir.classes[class_id as usize]
            .ctor_args
            .get(anchor.capture_storage_ordinal())
            .filter(|argument| argument.provenance == crate::ir::IrCtorParameterProvenance::Capture)
            .ok_or(FirFileLoweringFailure::MissingProperty(
                property.declaration,
            ))?;
        capture.field_index.is_none()
    } else {
        false
    };
    debug_assert_eq!(
        property.flags.has(DeclarationFlags::HAS_INITIALIZER),
        property.initializer.is_some(),
        "the header's initializer fact and the checked property disagree for {}",
        property.name
    );
    debug_assert_eq!(
        property.flags.has(DeclarationFlags::DELEGATED),
        property.delegate.is_some(),
        "the header's delegation fact and the checked property disagree for {}",
        property.name
    );
    let has_storage =
        crate::fir::property_stores_field(class_flags, property.flags) && !fieldless_capture;
    if has_storage && !context_parameters.is_empty() {
        return Err(FirFileLoweringFailure::UnsupportedPropertyShape(
            property.declaration,
        ));
    }
    let backing_field = if has_storage {
        let class = &ir.classes[class_id as usize];
        let has_default = if property.flags.has(DeclarationFlags::PROPERTY_PARAMETER) {
            let classifier = anchor.owner.ok_or(FirFileLoweringFailure::MissingProperty(
                property.declaration,
            ))?;
            let source_parameter_count = index
                .owned_declarations(classifier)
                .iter()
                .copied()
                .find_map(|constructor| {
                    index.declaration_anchor(constructor).and_then(|candidate| {
                        (candidate.kind == DeclarationKind::Constructor && candidate.sibling == 0)
                            .then(|| index.signature(constructor).map(|sig| sig.parameters.len()))
                            .flatten()
                    })
                })
                .ok_or(FirFileLoweringFailure::MissingProperty(
                    property.declaration,
                ))?;
            let capture_count = class
                .ctor_args
                .len()
                .checked_sub(source_parameter_count)
                .ok_or(FirFileLoweringFailure::MissingProperty(
                    property.declaration,
                ))?;
            let parameter = class
                .ctor_args
                .get(capture_count + anchor.sibling as usize)
                .ok_or(FirFileLoweringFailure::MissingProperty(
                    property.declaration,
                ))?;
            if !parameter.is_field
                || parameter.name.as_deref() != Some(property.name.as_str())
                || parameter.ty != property.ty
            {
                crate::trace_compiler!(
                    "lower",
                    "property parameter layout mismatch declaration={:?} property={} ty={:?} sibling={} source_parameters={} captures={} constructor_argument={parameter:?}",
                    property.declaration,
                    property.name,
                    property.ty,
                    anchor.sibling,
                    source_parameter_count,
                    capture_count,
                );
                return Err(FirFileLoweringFailure::MissingProperty(
                    property.declaration,
                ));
            }
            parameter.has_default
        } else {
            false
        };
        // Capture lowering has already installed the constructor-prefix field and a synthetic
        // property of the same spelling. That property is the capture: reuse its field. A second
        // field of the source spelling is never stored by the constructor, and a suspend method
        // that reads it (`collector.block()`) invokes a null `Function2`. A source property keeps
        // its own field beside the capture (`$block` and `block`); the JVM spells the capture with
        // the `$` prefix.
        let storage_ty = property.storage_ty.unwrap_or(property.ty);
        let capture_placeholder = property.initializer.is_none()
            && !property.flags.has(DeclarationFlags::CUSTOM_GETTER)
            && !property.flags.has(DeclarationFlags::PROPERTY_PARAMETER)
            && !property.flags.has(DeclarationFlags::LATEINIT)
            && !property.flags.has(DeclarationFlags::EXPLICIT_BACKING_FIELD)
            && !property
                .flags
                .has(DeclarationFlags::GETTER_READS_BACKING_FIELD)
            && !property.flags.has(DeclarationFlags::MUTABLE);
        let existing = capture_placeholder
            .then(|| {
                ir.classes[class_id as usize]
                    .fields
                    .iter()
                    .position(|field| field.name == property.name && field.ty == storage_ty)
            })
            .flatten();
        let field = u32::try_from(existing.unwrap_or(ir.classes[class_id as usize].fields.len()))
            .map_err(|_| {
            FirFileLoweringFailure::UnsupportedPropertyShape(property.declaration)
        })?;
        if existing.is_none() {
            let field_type_parameter = anchor
                .owner
                .and_then(|classifier| {
                    // An inner class's property may hold a parameter of its enclosing class.
                    classifier_layout_type_parameter(index, classifier, storage_ty)
                })
                .and_then(|parameter| index.type_parameter_name(parameter))
                .map(str::to_owned);
            ir.classes[class_id as usize].fields.push(IrField {
                name: property.name.clone(),
                ty: storage_ty,
                constructor_store_line: 0,
                source_order: Some(property.source_order),
                type_param: field_type_parameter,
                default: None,
                flags: IrfFlags::default()
                    .with_has_default(has_default)
                    .with_is_final(!property.flags.has(DeclarationFlags::MUTABLE))
                    .with_is_private(!property.flags.has(DeclarationFlags::SCRIPT_RESULT))
                    .with_is_lateinit(property.flags.has(DeclarationFlags::LATEINIT)),
            });
        }
        if property.flags.has(DeclarationFlags::PROPERTY_PARAMETER) {
            ir.classes[class_id as usize].ctor_param_count += 1;
        }
        if let Some(initializer) = property.initializer {
            let receiver = ir.add_expr(IrExpr::GetValue(0));
            let store = ir.add_expr(IrExpr::SetField {
                receiver,
                class: class_id,
                index: field,
                value: initializer,
            });
            ir.property_initializer_stores.insert(store);
            // kotlinc's initializer store sits at its initializer expression, not the declaration.
            if let Some(line) = ir.initializer_store_line(initializer) {
                ir.set_statement_line(store, line);
                ir.set_source_line(store, line);
            }
            initialization.entry(class_id).or_default().push((
                property.initialization_order.ok_or(
                    FirFileLoweringFailure::UnsupportedPropertyShape(property.declaration),
                )?,
                store,
            ));
        }
        Some(field)
    } else {
        None
    };

    let mut getter = property.getter.map(|body| {
        let function = add_accessor_function(
            ir,
            AccessorFunctionInput::getter(
                crate::names::property_getter_name(&property.name),
                context_parameters.clone(),
                property.ty,
                body,
                AccessorResult::AsDeclared,
            )
            .with_dispatch_receiver(owner),
        );
        ir.classes[class_id as usize].methods.push(function);
        function
    });
    // A virtual read is typed as the property. An explicit backing field may be narrower
    // (`override val x: Int? field = 0` stores an `Int`), and a field getter that answers with
    // that carrier returns the zero a fresh object already holds where a reference is required.
    let storage_differs = property
        .storage_ty
        .is_some_and(|storage| storage != property.ty);
    let dispatches = member_property_modifiers(
        property.flags,
        property.visibility,
        class_flags.has(DeclarationFlags::INTERFACE),
    )
    .dispatches(ir.classes[class_id as usize].is_value, property.visibility);
    if let Some(field) = backing_field.filter(|_| getter.is_none() && storage_differs && dispatches)
    {
        let receiver = ir.add_expr(IrExpr::GetValue(0));
        let read = ir.add_expr(IrExpr::GetField {
            receiver,
            class: class_id,
            index: field,
        });
        let value = ir.add_expr(IrExpr::type_op(
            crate::ir::IrTypeOp::ImplicitCoercion,
            read,
            property.ty,
        ));
        let function = add_accessor_function(
            ir,
            AccessorFunctionInput::getter(
                crate::names::property_getter_name(&property.name),
                context_parameters.clone(),
                property.ty,
                value,
                AccessorResult::AsDeclared,
            )
            .with_dispatch_receiver(owner),
        );
        ir.classes[class_id as usize].methods.push(function);
        getter = Some(function);
    }
    // An abstract property has no FIR body and no backing field, but its accessor declarations are
    // still part of the class ABI. Publish those methods explicitly in common IR so every backend
    // sees the same checked declaration shape; a backend must not infer them from a property name.
    let mut abstract_setter = None;
    if backing_field.is_none()
        && property.getter.is_none()
        && (class_flags.has(DeclarationFlags::INTERFACE)
            || property.flags.has(DeclarationFlags::ABSTRACT))
    {
        let abstract_getter = add_abstract_accessor_function(
            ir,
            crate::names::property_getter_name(&property.name),
            context_parameters.clone(),
            property.ty,
            owner,
        );
        ir.open_methods.insert(abstract_getter);
        ir.classes[class_id as usize].methods.push(abstract_getter);
        // The accessor of a property typed by an enclosing-class type parameter signs `()TT;`, the
        // same as a member function returning `T`. A declared function gets this from
        // `attach_callable_generic_facts`, which runs over CALLABLES; an accessor is synthesized
        // from the property and never reaches it, so the fact is recorded here. A type that
        // mentions no type parameter formats to the descriptor and the attribute is dropped
        // downstream, so this does not need to decide genericity itself.
        ir.member_semantic_sigs
            .insert(abstract_getter, (context_parameters.clone(), property.ty));
        getter = Some(abstract_getter);
        if property.flags.has(DeclarationFlags::MUTABLE) {
            let abstract_setter_function = add_abstract_accessor_function(
                ir,
                crate::names::property_setter_name(&property.name),
                context_parameters
                    .iter()
                    .copied()
                    .chain(std::iter::once(property.ty))
                    .collect(),
                Ty::Unit,
                owner,
            );
            ir.open_methods.insert(abstract_setter_function);
            ir.classes[class_id as usize]
                .methods
                .push(abstract_setter_function);
            ir.member_semantic_sigs.insert(
                abstract_setter_function,
                (
                    context_parameters
                        .iter()
                        .copied()
                        .chain(std::iter::once(property.ty))
                        .collect(),
                    Ty::Unit,
                ),
            );
            abstract_setter = Some(abstract_setter_function);
        }
    }
    let setter = property
        .setter
        .map(|body| {
            let function = add_accessor_function(
                ir,
                AccessorFunctionInput::setter(
                    crate::names::property_setter_name(&property.name),
                    context_parameters
                        .iter()
                        .copied()
                        .chain(std::iter::once(property.ty))
                        .collect(),
                    body,
                )
                .with_dispatch_receiver(owner),
            );
            ir.classes[class_id as usize].methods.push(function);
            function
        })
        .or(abstract_setter);
    if let Some(getter) = getter {
        set_accessor_parameter_identities(index, property.declaration, false, getter, ir)?;
    }
    if let Some(setter) = setter {
        set_accessor_parameter_identities(index, property.declaration, true, setter, ir)?;
    }
    // Accessor bodies are streamed after ordinary function declarations, but their declaration
    // position is the property's position. Publish that stable order on every concrete accessor so
    // targets can interleave properties and functions without consulting syntax or names.
    for function in getter.iter().chain(setter.iter()) {
        ir.facts_mut(*function).source_order = Some(source_order);
    }
    record_accessor_visibilities(
        index,
        property.declaration,
        property.visibility,
        getter,
        setter,
        ir,
    );
    // An open or overriding property's custom accessors stay overridable, exactly as the default
    // accessors of a backing-field property do through `IrProperty::is_open`: kotlinc emits the
    // getter of `override val size: Int get() = 2` without `final` even in a final class.
    if property.flags.has(DeclarationFlags::OPEN) {
        ir.open_methods
            .extend(getter.iter().chain(setter.iter()).copied());
    }
    let type_params = declaration_type_parameters(index, property.declaration);
    for function in getter.iter().chain(setter.iter()).copied() {
        // Concrete accessors, like abstract and member-extension accessors, are synthesized from
        // the property and never pass through callable generic-fact attachment. Preserve their
        // common-IR semantic shape so an enclosing class type parameter survives erasure in the
        // JVM Signature attribute (`class C<T> { val property: T }`).
        let signature = &ir.functions[function as usize];
        ir.member_semantic_sigs
            .insert(function, (signature.params.clone(), signature.ret));
        attach_accessor_type_parameters(ir, function, &type_params);
    }
    let property_index = ir.classes[class_id as usize].properties.len() as u32;
    let dispatched = member_property_modifiers(
        property.flags,
        property.visibility,
        class_flags.has(DeclarationFlags::INTERFACE),
    )
    .dispatches(ir.classes[class_id as usize].is_value, property.visibility);
    ir.classes[class_id as usize].properties.push(IrProperty {
        origin: if property.flags.has(DeclarationFlags::CAPTURE_STORAGE) {
            crate::ir::IrPropertyOrigin::CaptureStorage
        } else if index.property_plugin_declaration(property_id).is_some() {
            crate::ir::IrPropertyOrigin::PluginDeclaration
        } else {
            crate::ir::IrPropertyOrigin::Declaration
        },
        name: property.name.clone(),
        declaration_span: property.declaration_source.map(|source| source.declaration),
        diagnostic_span: property.diagnostic_span,
        getter_diagnostic_span: property.getter_diagnostic_span,
        setter_diagnostic_span: property.setter_diagnostic_span,
        context_params: named_context_parameters(index, property.declaration, &context_parameters)?,
        source_order,
        decl_line: 0,
        accessor_lines: property.accessor_lines,
        ty: property.ty,
        type_params,
        visibility: property.visibility,
        return_value_status: index.property_return_value_status(property_id),
        annotations: index
            .declaration_annotations(property.declaration)
            .to_vec()
            .into_boxed_slice(),
        initializer: property.initializer,
        storage_ty: property.storage_ty,
        backing_field,
        is_var: property.flags.has(DeclarationFlags::MUTABLE),
        is_open: property.flags.has(DeclarationFlags::OPEN),
        dispatched,
        modifiers: member_property_modifiers(
            property.flags,
            property.visibility,
            class_flags.has(DeclarationFlags::INTERFACE),
        ),
        delegate_field: None,
        has_constant_initializer: property.has_constant_initializer,
        is_private: property.visibility.is_private(),
        setter_visibility: setter_visibility(index, property.declaration, property.visibility),
        getter,
        setter,
        needs_access_bridge: needs_property_reference_bridge,
        accessor_annotations: ir
            .accessor_annotations
            .get(&property_id)
            .cloned()
            .unwrap_or_default(),
    });
    if let Some(plugin) = index.property_plugin_declaration(property_id) {
        ir.plugin_declarations
            .properties
            .entry(plugin)
            .or_default()
            .push((class_id, property_index));
    }
    realizations.insert(
        property_id,
        IrLocalPropertyLayout::Member {
            class: class_id,
            owner,
            backing_field,
            getter,
            setter,
            interface: class_flags.has(DeclarationFlags::INTERFACE),
            name: property.name,
            ty: property.ty,
            mutable: property.flags.has(DeclarationFlags::MUTABLE),
            private: property.visibility.is_private(),
            context_parameters,
            property: property_index,
        },
    );
    Ok(())
}

/// What an accessor RETURNS, at the boundary the accessor owns.
///
/// An accessor's return type is the property's, which is not always the type of the value it has
/// in hand. Which of the two it is, is a fact the caller holds; reading it back off the generated
/// node's shape guesses at it, and guessed wrong in both directions (a missing coercion does not
/// verify, a duplicated one wraps a coercion in a coercion).
pub(super) enum AccessorResult {
    /// The value already has the accessor's own return type: a source-written body, which the
    /// checker typed as the property's type, or a setter, which returns nothing.
    AsDeclared,
    /// A delegated read, carrying the CHECKED result of the selected operator. That is the
    /// DECLARATION's type and not the property's — `Map<K, out V>.getValue` is checked as `V`, so
    /// `val age: Int by map` has an `Object` in hand where `getAge()I` must return an `int`.
    Delegated(Ty),
}

/// The complete checked declaration consumed when materializing a concrete property accessor.
///
/// Getter and setter constructors preserve the distinct return contracts at this boundary, while
/// the optional dispatch receiver records whether the accessor belongs to a class or a file.
pub(super) struct AccessorFunctionInput {
    name: String,
    params: Vec<Ty>,
    ret: Ty,
    value: ExprId,
    result: AccessorResult,
    returns_value: bool,
    returns_at_value_line: bool,
    dispatch_receiver: Option<TypeName>,
}

impl AccessorFunctionInput {
    pub(super) fn getter(
        name: String,
        params: Vec<Ty>,
        ret: Ty,
        value: ExprId,
        result: AccessorResult,
    ) -> Self {
        Self {
            name,
            params,
            ret,
            value,
            result,
            returns_value: true,
            returns_at_value_line: true,
            dispatch_receiver: None,
        }
    }

    pub(super) fn setter(name: String, params: Vec<Ty>, value: ExprId) -> Self {
        Self {
            name,
            params,
            ret: Ty::Unit,
            value,
            result: AccessorResult::AsDeclared,
            returns_value: false,
            returns_at_value_line: false,
            dispatch_receiver: None,
        }
    }

    /// A delegated setter: kotlinc states its whole body at the property's offsets, so its return
    /// marks the line of the convention call, as a getter's does. A source-written setter returns
    /// without restating a line.
    pub(super) fn delegated_setter(name: String, params: Vec<Ty>, value: ExprId) -> Self {
        Self {
            returns_at_value_line: true,
            ..Self::setter(name, params, value)
        }
    }

    pub(super) fn with_dispatch_receiver(mut self, owner: TypeName) -> Self {
        self.dispatch_receiver = Some(owner);
        self
    }
}

pub(super) fn add_accessor_function(ir: &mut IrFile, input: AccessorFunctionInput) -> FunId {
    let AccessorFunctionInput {
        name,
        params,
        ret,
        value,
        result,
        returns_value,
        returns_at_value_line,
        dispatch_receiver,
    } = input;
    // A delegated getter returns the PROPERTY's type while the operator it calls returns the
    // declaration's. Cross that boundary here, where the accessor owns it, exactly when the two
    // CHECKED types differ — so the accessor carries one adaptation node and never one wrapping
    // another. Whether the node costs an unbox, a `checkcast` or no instruction at all is the
    // backend's to decide from the physical types.
    // A getter or delegated setter returns at the line its value or call is stated on: after an
    // inlined call there, the return marks that line again, as kotlinc's does. An expression
    // body's recorded exit (its end line) takes precedence, as a function's does.
    let line = returns_at_value_line
        .then(|| ir.source_line(value))
        .flatten();
    let crosses_boundary = match result {
        AccessorResult::Delegated(checked) => returns_value && checked != ret,
        AccessorResult::AsDeclared => false,
    };
    let value = if crosses_boundary {
        ir.add_expr(IrExpr::type_op(
            crate::ir::IrTypeOp::ImplicitCoercion,
            value,
            ret,
        ))
    } else {
        value
    };
    let returned = ir.add_expr(IrExpr::Return(returns_value.then_some(value)));
    if let Some(line) = line {
        ir.set_source_line(returned, line);
    }
    if let Some(exit) = ir.accessor_body_exit(value) {
        ir.mark_unit_body_exit(returned, exit);
    }
    let body = if returns_value {
        ir.add_expr(IrExpr::Block {
            stmts: vec![returned],
            value: None,
        })
    } else {
        ir.add_expr(IrExpr::Block {
            stmts: vec![value, returned],
            value: None,
        })
    };
    ir.callable_scopes.insert(body);
    let parameter_count = params.len();
    let function = ir.add_fun(IrFunction {
        name: name.clone(),
        params,
        ret,
        body: Some(body),
        is_static: dispatch_receiver.is_none(),
        dispatch_receiver,
        param_checks: vec![None; parameter_count],
    });
    ir.facts_mut(function).source_name = Some(name);
    ir.facts_mut(function).params = Some(crate::ir::FnParamInfo::identities(
        (0..parameter_count)
            .map(|ordinal| {
                crate::ir::IrParameterIdentity::generated(
                    crate::ir::IrGeneratedParameterRole::AccessorValue {
                        ordinal: u32::try_from(ordinal)
                            .expect("too many generated accessor parameters"),
                    },
                    None,
                )
            })
            .collect(),
    ));
    function
}

fn add_abstract_accessor_function(
    ir: &mut IrFile,
    name: String,
    params: Vec<Ty>,
    ret: Ty,
    owner: TypeName,
) -> FunId {
    let parameter_count = params.len();
    let function = ir.add_fun(IrFunction {
        name: name.clone(),
        params,
        ret,
        body: None,
        is_static: false,
        dispatch_receiver: Some(owner),
        param_checks: vec![None; parameter_count],
    });
    ir.facts_mut(function).source_name = Some(name);
    ir.facts_mut(function).params = Some(crate::ir::FnParamInfo::identities(
        (0..parameter_count)
            .map(|ordinal| {
                crate::ir::IrParameterIdentity::generated(
                    crate::ir::IrGeneratedParameterRole::AccessorValue {
                        ordinal: u32::try_from(ordinal)
                            .expect("too many generated accessor parameters"),
                    },
                    None,
                )
            })
            .collect(),
    ));
    function
}

/// What Kotlin metadata records about how a member property is declared.
pub(super) fn member_property_modifiers(
    flags: crate::fir::DeclarationFlags,
    visibility: crate::types::Visibility,
    in_interface: bool,
) -> crate::ir::IrPropertyModifiers {
    crate::ir::IrPropertyModifiers::from_declaration_flags(flags, visibility, in_interface)
}

/// The setter declaration source wrote for `declaration`, if any.
fn setter_declaration(
    index: &ResolvedModuleIndex,
    declaration: DeclarationId,
) -> Option<DeclarationId> {
    index
        .owned_declarations(declaration)
        .iter()
        .find(|accessor| {
            index.declaration_anchor(**accessor).is_some_and(|anchor| {
                anchor.kind == DeclarationKind::Accessor && anchor.sibling == 1
            })
        })
        .copied()
}

/// A property's setter visibility: the setter declaration's own, else the property's.
pub(super) fn setter_visibility(
    index: &ResolvedModuleIndex,
    declaration: DeclarationId,
    property_visibility: crate::types::Visibility,
) -> crate::types::Visibility {
    setter_declaration(index, declaration)
        .and_then(|setter| index.declaration_header(setter))
        .map_or(property_visibility, |header| header.visibility)
}

/// Record the exact language visibility of source property accessors on their method identities.
/// A getter inherits the property visibility; a setter may narrow it on its own declaration.
pub(super) fn record_accessor_visibilities(
    index: &ResolvedModuleIndex,
    declaration: DeclarationId,
    property_visibility: crate::types::Visibility,
    getter: Option<crate::ir::FunId>,
    setter: Option<crate::ir::FunId>,
    ir: &mut IrFile,
) {
    if let Some(getter) = getter {
        ir.set_method_visibility(getter, property_visibility);
    }
    if let Some(setter) = setter {
        ir.set_method_visibility(
            setter,
            setter_visibility(index, declaration, property_visibility),
        );
    }
    let inline = ir
        .checked_properties
        .values()
        .find(|property| property.declaration == declaration)
        .map(|property| {
            (
                property.getter_declaration,
                property.getter_inline,
                property.setter_declaration,
                property.setter_inline,
            )
        });
    if let Some((getter_declaration, getter_inline, setter_declaration, setter_inline)) = inline {
        publish_accessor_function(ir, getter_declaration, getter_inline, getter);
        publish_accessor_function(ir, setter_declaration, setter_inline, setter);
    }
}

fn accessor_disposition(
    index: &ResolvedModuleIndex,
    declaration: DeclarationId,
    sibling: u32,
) -> (Option<DeclarationId>, bool) {
    let Some(accessor) = index.owned_declaration(declaration, DeclarationKind::Accessor, sibling)
    else {
        return (None, false);
    };
    let inline = index
        .declaration_header(accessor)
        .is_some_and(|header| header.flags.has(DeclarationFlags::INLINE));
    (Some(accessor), inline)
}

fn publish_accessor_function(
    ir: &mut IrFile,
    declaration: Option<DeclarationId>,
    inline: bool,
    function: Option<FunId>,
) {
    let (Some(declaration), Some(function)) = (declaration, function) else {
        return;
    };
    ir.inline_property_access
        .accessor_functions
        .insert(declaration, function);
    if !inline {
        return;
    }
    ir.inline_fns.insert(function);
    let static_accessor = ir
        .functions
        .get(function as usize)
        .is_some_and(|function| function.is_static && function.dispatch_receiver.is_none());
    if static_accessor {
        ir.top_level_inline_functions.insert(function);
    }
}

/// Where each accessor of a top-level (or companion-block) stored property comes from. A bodiless
/// `private set` keeps the compiler's default setter, which is private and so never generated:
/// kotlinc writes no `setX` method and names none in the property's signature.
fn top_level_accessors(
    index: &ResolvedModuleIndex,
    property: &IrCheckedProperty,
) -> crate::ir::IrStaticAccessors {
    use crate::ir::IrStaticAccessor;
    let getter = if property.getter.is_some() {
        IrStaticAccessor::Declared
    } else {
        IrStaticAccessor::Default
    };
    let setter = if property.setter.is_some() {
        IrStaticAccessor::Declared
    } else if !property.visibility.is_private()
        && setter_visibility(index, property.declaration, property.visibility).is_private()
    {
        IrStaticAccessor::Absent
    } else {
        IrStaticAccessor::Default
    };
    crate::ir::IrStaticAccessors { getter, setter }
}

/// A script's final expression that is an effect, of type `Unit` or `Nothing`: kotlinc evaluates
/// it as the script's last statement rather than keeping it in `$$result`.
struct ScriptEffect {
    class: crate::ir::ClassId,
    order: u32,
    initializer: ExprId,
}

/// The [`ScriptEffect`] a script's `$$result` property stands for, if its value is one.
fn script_effect_statement(
    property: &IrCheckedProperty,
) -> Result<Option<ScriptEffect>, FirFileLoweringFailure> {
    if !property.script_effect {
        return Ok(None);
    }
    let failure = || FirFileLoweringFailure::UnsupportedPropertyShape(property.declaration);
    Ok(Some(ScriptEffect {
        class: property.class.ok_or_else(failure)?,
        order: property.initialization_order.ok_or_else(failure)?,
        initializer: property.initializer.ok_or_else(failure)?,
    }))
}

fn merge_class_initialization(
    ir: &mut IrFile,
    mut initialization: HashMap<crate::ir::ClassId, Vec<(u32, ExprId)>>,
) -> Result<(), FirFileLoweringFailure> {
    let initializers = ir.checked_class_initializers.clone();
    for initializer in &initializers {
        initialization
            .entry(initializer.class)
            .or_default()
            .push((initializer.initialization_order, initializer.body));
    }
    for (class_id, mut steps) in initialization {
        let mut primary_header = None;
        if let Some(body) = ir.classes[class_id as usize].init_body.take() {
            let checked_primary = ir.checked_constructor_bodies.values().any(|constructor| {
                constructor.class == class_id
                    && constructor.ordinal == 0
                    && constructor.body_attached
                    && constructor.body == Some(body)
            });
            if checked_primary {
                // Checked primary bodies contain header initialization, after the selected
                // superclass delegation was removed. They precede source property/init steps.
                primary_header = Some(body);
            } else {
                // Generated bodies keep their existing position after source initializers.
                steps.push((u32::MAX, body));
            }
        }
        steps.sort_by_key(|(order, _)| *order);
        if ir.classes[class_id as usize].has_primary_ctor {
            separate_initializer_step_values(
                ir,
                class_id,
                primary_header
                    .into_iter()
                    .chain(steps.iter().map(|(_, step)| *step)),
            )?;
        }
        let initialization = ir.add_expr(IrExpr::Block {
            stmts: primary_header
                .into_iter()
                .chain(steps.into_iter().map(|(_, expression)| expression))
                .collect(),
            value: None,
        });
        ir.classes[class_id as usize].init_body = Some(initialization);

        // With no primary constructor, Kotlin runs property initializers and `init` blocks in the
        // secondary constructor that delegates directly to `super`, before that constructor's own
        // body. A `this(...)` secondary must not repeat them: its eventual direct-super target owns
        // the single execution. Encode that ordering into the common constructor bodies instead of
        // asking a backend to rediscover it from constructor shape. A compiler-generated
        // constructor (no-arg's) runs none: kotlinc builds its body without the class initializer.
        if !ir.classes[class_id as usize].has_primary_ctor {
            let owner = ir.classes[class_id as usize].fq_name_id();
            let constructor_value_count = ir.classes[class_id as usize]
                .secondary_ctors
                .iter()
                .map(|constructor| constructor.prefix_params.len() + constructor.params.len())
                .max()
                .unwrap_or(0);
            let constructor_value_count = u32::try_from(constructor_value_count)
                .map_err(|_| FirFileLoweringFailure::ValueIdentityOverflow)?;
            let prefix = ir.classes[class_id as usize].constructor_prefix_count;
            rebase_initializer_values(ir, initialization, prefix, constructor_value_count)?;
            let base = prefix
                .checked_add(constructor_value_count)
                .ok_or(FirFileLoweringFailure::ValueIdentityOverflow)?;
            ir.secondary_initializer_value_bases.insert(class_id, base);
            let direct_super_bodies = ir.classes[class_id as usize]
                .secondary_ctors
                .iter()
                .enumerate()
                .filter(|(ordinal, _)| {
                    !ir.is_generated_secondary_constructor(owner, *ordinal as u32)
                })
                .filter_map(|(ordinal, constructor)| {
                    matches!(
                        constructor.delegate,
                        crate::ir::CtorDelegateTarget::Super { .. }
                            | crate::ir::CtorDelegateTarget::ImplicitEnumBase
                    )
                    .then_some((ordinal, constructor.body))
                })
                .collect::<Vec<_>>();
            for (ordinal, body) in direct_super_bodies {
                let body = ir.add_expr(IrExpr::Block {
                    stmts: std::iter::once(initialization).chain(body).collect(),
                    value: None,
                });
                ir.classes[class_id as usize].secondary_ctors[ordinal].body = Some(body);
            }
        }
    }
    Ok(())
}

/// The steps of a primary constructor's initialization (the header, each property initializer and
/// each `init` block) are lowered one by one, so each numbers its own locals from the first value
/// above the constructor's parameters. They then run as one function body, where a slot is declared
/// once with one type: a step whose local reuses a slot an earlier step declared with another type
/// moves its locals above every earlier one. Steps that never disagree keep their numbering.
fn separate_initializer_step_values(
    ir: &mut IrFile,
    class_id: crate::ir::ClassId,
    steps: impl Iterator<Item = ExprId>,
) -> Result<(), FirFileLoweringFailure> {
    let class = &ir.classes[class_id as usize];
    let prefix = u32::try_from(class.ctor_args.len())
        .map_err(|_| FirFileLoweringFailure::ValueIdentityOverflow)?
        .max(class.ctor_param_count);
    let mut declared: HashMap<u32, Ty> = HashMap::default();
    for step in steps {
        let locals = ir.declared_value_slot_types(step);
        let conflicts = locals
            .iter()
            .any(|(slot, ty)| declared.get(slot).is_some_and(|earlier| earlier != ty));
        let locals = if conflicts {
            let highest = declared.keys().copied().max().unwrap_or(prefix).max(prefix);
            rebase_initializer_values(ir, step, prefix, highest - prefix)?;
            ir.declared_value_slot_types(step)
        } else {
            locals
        };
        declared.extend(locals);
    }
    Ok(())
}

/// Body-local value identities restart in each streamed FIR unit. Once a class initializer is
/// composed into a secondary constructor, reserve the constructor's parameter prefix (`this` stays
/// value 0) and move every initializer-local identity above it. A read of the constructor prefix
/// (`1..=prefix`, a capture constructor code reads from its parameter) already names the
/// constructor's own parameter and stays.
fn rebase_initializer_values(
    ir: &mut IrFile,
    root: ExprId,
    prefix: u32,
    offset: u32,
) -> Result<(), FirFileLoweringFailure> {
    if offset == 0 {
        return Ok(());
    }
    // A nested lambda's captures read this namespace; its `inline_body` numbers its own slots.
    let expressions = crate::ir::value_namespace_expressions(ir, root);
    let rebase = |value: &mut u32| -> Result<(), FirFileLoweringFailure> {
        if *value > prefix {
            *value = value
                .checked_add(offset)
                .ok_or(FirFileLoweringFailure::ValueIdentityOverflow)?;
        }
        Ok(())
    };
    for expression in expressions {
        match &mut ir.exprs[expression as usize] {
            IrExpr::Variable { index, .. } | IrExpr::GetValue(index) => rebase(index)?,
            IrExpr::SetValue { var, .. } => rebase(var)?,
            IrExpr::Try { catches, .. } => {
                for catch in catches {
                    rebase(&mut catch.var)?;
                }
            }
            IrExpr::Checked(checked_op) => {
                if let crate::ir::IrCheckedOperation::RangeLoop { variable, .. } = &mut **checked_op
                {
                    rebase(variable)?;
                }
            }
            IrExpr::When {
                origin: crate::ir::IrWhenOrigin::SafeCallGuard { guarded_local },
                ..
            } => rebase(guarded_local)?,
            _ => {}
        }
    }
    Ok(())
}

fn realize_backing_field_operations(
    index: &ResolvedModuleIndex,
    ir: &mut IrFile,
    realizations: &HashMap<crate::fir::PropertyId, IrLocalPropertyLayout>,
) -> Result<(), FirFileLoweringFailure> {
    for raw in 0..ir.exprs.len() {
        let operation = match ir.exprs[raw].clone() {
            IrExpr::Checked(operation) => operation,
            _ => continue,
        };
        let replacement = match *operation {
            IrCheckedOperation::LateinitFieldRead {
                target,
                dispatch_receiver,
            } => {
                let read = lateinit_field_read(
                    ir,
                    realizations.get(&target),
                    dispatch_receiver,
                    index,
                    target,
                )?;
                let id = u32::try_from(raw)
                    .map_err(|_| FirFileLoweringFailure::ValueIdentityOverflow)?;
                ir.lateinit_initialization_probes.insert(id);
                read
            }
            IrCheckedOperation::BackingFieldRead {
                target,
                dispatch_receiver,
            } => backing_field_read(
                ir,
                realizations.get(&target),
                dispatch_receiver,
                index,
                target,
            )?,
            IrCheckedOperation::BackingFieldWrite {
                target,
                dispatch_receiver,
                value,
            } => backing_field_write(
                ir,
                realizations.get(&target),
                dispatch_receiver,
                value,
                index,
                target,
            )?,
            _ => continue,
        };
        ir.exprs[raw] = replacement;
    }
    Ok(())
}

fn backing_field_read(
    _ir: &mut IrFile,
    realization: Option<&IrLocalPropertyLayout>,
    dispatch_receiver: Option<ExprId>,
    index: &ResolvedModuleIndex,
    target: crate::fir::PropertyId,
) -> Result<IrExpr, FirFileLoweringFailure> {
    match realization {
        Some(IrLocalPropertyLayout::TopLevelStorage { storage, .. })
            if dispatch_receiver.is_none() =>
        {
            Ok(IrExpr::GetStatic(*storage))
        }
        Some(IrLocalPropertyLayout::Member {
            class,
            backing_field: Some(field),
            ..
        }) => {
            let receiver = dispatch_receiver.ok_or_else(|| property_failure(index, target))?;
            Ok(IrExpr::GetField {
                receiver,
                class: *class,
                index: *field,
            })
        }
        _ => Err(property_failure(index, target)),
    }
}

/// The RAW field read behind `::v.isInitialized`. `IrExpr::LateinitInitialized` is the existing
/// primitive the old lowering used for exactly this: it reads the field without the
/// uninitialized-access guard that an ordinary `lateinit` read carries.
fn lateinit_field_read(
    _ir: &mut IrFile,
    realization: Option<&IrLocalPropertyLayout>,
    dispatch_receiver: Option<ExprId>,
    index: &ResolvedModuleIndex,
    target: crate::fir::PropertyId,
) -> Result<IrExpr, FirFileLoweringFailure> {
    match realization {
        Some(IrLocalPropertyLayout::TopLevelStorage { storage, .. })
            if dispatch_receiver.is_none() =>
        {
            Ok(IrExpr::GetStatic(*storage))
        }
        Some(IrLocalPropertyLayout::Member {
            class,
            backing_field: Some(field),
            ..
        }) => {
            let receiver = dispatch_receiver.ok_or_else(|| property_failure(index, target))?;
            Ok(IrExpr::LateinitInitialized {
                receiver,
                class: *class,
                index: *field,
            })
        }
        _ => Err(property_failure(index, target)),
    }
}

fn backing_field_write(
    _ir: &mut IrFile,
    realization: Option<&IrLocalPropertyLayout>,
    dispatch_receiver: Option<ExprId>,
    value: ExprId,
    index: &ResolvedModuleIndex,
    target: crate::fir::PropertyId,
) -> Result<IrExpr, FirFileLoweringFailure> {
    match realization {
        Some(IrLocalPropertyLayout::TopLevelStorage { storage, .. })
            if dispatch_receiver.is_none() =>
        {
            Ok(IrExpr::SetStatic {
                index: *storage,
                value,
            })
        }
        Some(IrLocalPropertyLayout::Member {
            class,
            backing_field: Some(field),
            ..
        }) => {
            let receiver = dispatch_receiver.ok_or_else(|| property_failure(index, target))?;
            Ok(IrExpr::SetField {
                receiver,
                class: *class,
                index: *field,
                value,
            })
        }
        _ => Err(property_failure(index, target)),
    }
}

fn property_failure(
    index: &ResolvedModuleIndex,
    property: crate::fir::PropertyId,
) -> FirFileLoweringFailure {
    FirFileLoweringFailure::UnsupportedPropertyShape(
        index
            .property(property)
            .map_or(DeclarationId::from_raw(property.raw()), |header| {
                header.declaration
            }),
    )
}

pub(super) fn accept_property_body(
    declaration: DeclarationId,
    body: FirBody,
    index: &ResolvedModuleIndex,
    ir: &mut IrFile,
    local_callables: &mut FileLoweringContext,
) -> Result<(), FirFileLoweringFailure> {
    let anchor = index
        .declaration_anchor(declaration)
        .ok_or(FirFileLoweringFailure::MissingProperty(declaration))?;
    let property_declaration = if anchor.kind == DeclarationKind::Accessor {
        anchor
            .owner
            .ok_or(FirFileLoweringFailure::MissingProperty(declaration))?
    } else {
        declaration
    };
    let property_id = index.property_for_declaration(property_declaration).ok_or(
        FirFileLoweringFailure::MissingProperty(property_declaration),
    )?;
    let origin = body
        .roots()
        .first()
        .and_then(|root| body.statement(*root))
        .map(|statement| statement.origin);
    let is_setter = anchor.kind == DeclarationKind::Accessor && anchor.sibling == 1;
    let setter_exit = is_setter.then(|| setter_exit_line(&body)).flatten();
    let expression_getter = anchor.kind == DeclarationKind::Accessor
        && anchor.sibling == 0
        && body.has_implicit_return();
    let declared_ty = ir
        .checked_properties
        .get(&property_id)
        .ok_or(FirFileLoweringFailure::MissingProperty(
            property_declaration,
        ))?
        .ty;
    // A delegated property's body is its delegate, not an initializer: `val x: Int by 7` has no
    // constant value of its own, and kotlinc never records `HAS_CONSTANT` for it.
    let delegated = index
        .declaration_header(property_declaration)
        .is_some_and(|header| header.flags.has(DeclarationFlags::DELEGATED));
    let has_constant_initializer = anchor.kind == DeclarationKind::Property
        && !delegated
        && index
            .property(property_id)
            .is_some_and(|property| !property.mutable)
        && super::metadata_constants::has_constant_initializer(&body, index, declared_ty);
    let script_effect = anchor.kind == DeclarationKind::Property
        && index
            .declaration_header(property_declaration)
            .is_some_and(|header| header.flags.has(DeclarationFlags::SCRIPT_RESULT))
        && body_result_is_effect(&body);
    let is_accessor = anchor.kind == DeclarationKind::Accessor;
    let lowered = lower_body_with_context(body, index, ir, local_callables)
        .map_err(FirFileLoweringFailure::Body)?;
    if !lowered.defaults.is_empty() {
        return Err(FirFileLoweringFailure::MissingProperty(
            property_declaration,
        ));
    }
    if is_accessor {
        ir.callable_scopes.extend(lowered.root_block);
    }
    let value = body_value(lowered.roots.into_vec(), origin, ir, is_accessor)?;
    let setter_exit = setter_exit.and_then(|exit| match exit {
        super::UnitReturnLine::ClosingBrace(line) => {
            Some(crate::ir::UnitBodyExit::ClosingBrace(line))
        }
        super::UnitReturnLine::ExpressionEnd => {
            super::unit_expression_end(ir, value).map(crate::ir::UnitBodyExit::ExpressionEnd)
        }
    });
    // A getter's expression body returns at the expression's end, as a function's does.
    let getter_exit = expression_getter
        .then(|| super::implicit_return_end(ir, value))
        .flatten()
        .map(crate::ir::UnitBodyExit::ExpressionEnd);
    if let Some(exit) = setter_exit.or(getter_exit) {
        ir.record_accessor_body_exit(value, exit);
    }
    let companion_block_member = index
        .declaration_header(property_declaration)
        .is_some_and(|header| header.flags.has(DeclarationFlags::COMPANION_BLOCK_MEMBER));
    let package_member = anchor.owner.is_none();
    if has_constant_initializer && package_member && companion_block_member {
        // Recorded on its classifier's property record instead of the package's.
        ir.companion_blocks.mark_constant_initializer(property_id);
    } else if has_constant_initializer && package_member {
        let package_property = ir
            .package_properties
            .iter_mut()
            .find(|property| property.property == property_id)
            .ok_or(FirFileLoweringFailure::MissingProperty(
                property_declaration,
            ))?;
        package_property.has_constant = true;
    }
    let property = ir.checked_properties.get_mut(&property_id).ok_or(
        FirFileLoweringFailure::MissingProperty(property_declaration),
    )?;
    if has_constant_initializer {
        property.has_constant_initializer = true;
    }
    property.script_effect |= script_effect;
    if let Some(storage) = lowered.property_storage_type {
        if property.storage_ty.replace(storage).is_some() {
            return Err(FirFileLoweringFailure::MissingProperty(declaration));
        }
    }
    if property.flags.has(DeclarationFlags::DELEGATED) {
        let plan =
            lowered
                .property_delegate
                .ok_or(FirFileLoweringFailure::UnsupportedPropertyShape(
                    property_declaration,
                ))?;
        if property.delegate_plan.replace(plan).is_some() {
            return Err(FirFileLoweringFailure::MissingProperty(declaration));
        }
    } else if lowered.property_delegate.is_some() {
        return Err(FirFileLoweringFailure::UnsupportedPropertyShape(
            property_declaration,
        ));
    }
    let slot = if anchor.kind == DeclarationKind::Accessor {
        if anchor.sibling == 0 {
            &mut property.getter
        } else if anchor.sibling == 1 {
            &mut property.setter
        } else {
            return Err(FirFileLoweringFailure::MissingProperty(declaration));
        }
    } else if property.flags.has(DeclarationFlags::DELEGATED) {
        &mut property.delegate
    } else {
        &mut property.initializer
    };
    if slot.replace(value).is_some() {
        return Err(FirFileLoweringFailure::MissingProperty(declaration));
    }
    Ok(())
}

/// Where a setter body's appended `return` takes its line: the end of an expression body, or the
/// closing `}` a block body falls off.
fn setter_exit_line(body: &FirBody) -> Option<super::UnitReturnLine> {
    if body.has_implicit_return() {
        return Some(super::UnitReturnLine::ExpressionEnd);
    }
    (body.close_line() != 0).then(|| super::UnitReturnLine::ClosingBrace(body.close_line()))
}

/// Attach a retained accessor body to the inline-only function predeclared in a caller's file.
/// The foreign property itself is not imported into that file: it is only the lexical owner of
/// this checked template, while the selected accessor identity is the splice boundary.
pub(super) fn accept_inline_accessor_template(
    declaration: DeclarationId,
    body: FirBody,
    index: &ResolvedModuleIndex,
    ir: &mut IrFile,
    local_callables: &mut FileLoweringContext,
    function: FunId,
) -> Result<(), FirFileLoweringFailure> {
    let anchor = index
        .declaration_anchor(declaration)
        .filter(|anchor| anchor.kind == DeclarationKind::Accessor)
        .ok_or(FirFileLoweringFailure::MissingProperty(declaration))?;
    let property_declaration = anchor
        .owner
        .ok_or(FirFileLoweringFailure::MissingProperty(declaration))?;
    let property_visibility = index
        .declaration_header(property_declaration)
        .ok_or(FirFileLoweringFailure::MissingProperty(declaration))?
        .visibility;
    let returns_value = match anchor.sibling {
        0 => true,
        1 => false,
        _ => return Err(FirFileLoweringFailure::MissingProperty(declaration)),
    };
    let visibility = if returns_value {
        property_visibility
    } else {
        setter_visibility(index, property_declaration, property_visibility)
    };
    ir.set_method_visibility(function, visibility);
    if ir.functions[function as usize].body.is_some() {
        let callable = index
            .callable_for_declaration(declaration)
            .ok_or(FirFileLoweringFailure::MissingCallable(declaration))?;
        return Err(FirFileLoweringFailure::DuplicateBody(callable.id));
    }
    let origin = body
        .roots()
        .first()
        .and_then(|root| body.statement(*root))
        .map_or(crate::fir::OriginId::from_raw(0), |statement| {
            statement.origin
        });
    let lowered = lower_body_with_context(body, index, ir, local_callables)
        .map_err(FirFileLoweringFailure::Body)?;
    if !lowered.defaults.is_empty() {
        return Err(FirFileLoweringFailure::MissingProperty(declaration));
    }
    let result = lowered
        .result_type
        .ok_or(FirFileLoweringFailure::MissingResultType(declaration))?;
    if result != ir.functions[function as usize].ret {
        return Err(FirFileLoweringFailure::ResultTypeMismatch(declaration));
    }
    ir.callable_scopes.extend(lowered.root_block);
    let value = body_value(lowered.roots.into_vec(), Some(origin), ir, true)?;
    let line = returns_value.then(|| ir.source_line(value)).flatten();
    let returned = ir.add_expr(IrExpr::Return(returns_value.then_some(value)));
    if let Some(line) = line {
        ir.set_source_line(returned, line);
    }
    if let Some(exit) = (!returns_value)
        .then(|| ir.accessor_body_exit(value))
        .flatten()
    {
        ir.mark_unit_body_exit(returned, exit);
    }
    let body = if returns_value {
        ir.add_expr(IrExpr::Block {
            stmts: vec![returned],
            value: None,
        })
    } else {
        ir.add_expr(IrExpr::Block {
            stmts: vec![value, returned],
            value: None,
        })
    };
    ir.callable_scopes.insert(body);
    ir.callable_scopes.insert(body);
    ir.functions[function as usize].body = Some(body);
    if ir
        .inline_property_access
        .accessor_functions
        .insert(declaration, function)
        .is_some()
    {
        return Err(FirFileLoweringFailure::DuplicateBody(
            index
                .callable_for_declaration(declaration)
                .ok_or(FirFileLoweringFailure::MissingCallable(declaration))?
                .id,
        ));
    }
    Ok(())
}

/// Whether a body's checked value is an effect: of type `Unit`, or `Nothing` (or `Nothing?`).
fn body_result_is_effect(body: &FirBody) -> bool {
    let value = body
        .roots()
        .last()
        .and_then(|root| body.statement(*root))
        .and_then(|statement| match statement.kind {
            crate::fir::FirStatementKind::Expression(expression) => body.expr(expression),
            _ => None,
        })
        .map(|expression| expression.ty.get());
    value.is_some_and(|ty| {
        matches!(ty, Ty::Unit | Ty::Nothing | Ty::Null) || ty == Ty::nullable(Ty::Nothing)
    })
}

fn body_value(
    mut roots: Vec<crate::ir::ExprId>,
    origin: Option<crate::fir::OriginId>,
    ir: &mut IrFile,
    callable_scope: bool,
) -> Result<crate::ir::ExprId, FirFileLoweringFailure> {
    let value = roots.pop().ok_or(FirFileLoweringFailure::Body(
        super::FirLoweringFailure::MissingBodyResult {
            origin: origin.unwrap_or(crate::fir::OriginId::from_raw(0)),
        },
    ))?;
    if roots.is_empty() {
        return Ok(value);
    }
    let first = ir.exprs.len();
    let block = ir.add_expr(IrExpr::Block {
        stmts: roots,
        value: Some(value),
    });
    if callable_scope {
        ir.callable_scopes.insert(block);
    }
    if let Some(cause) = origin {
        for raw in first..ir.exprs.len() {
            ir.fir_origins.insert(
                raw as u32,
                IrNodeOrigin::Synthetic {
                    cause,
                    kind: crate::fir::SyntheticOriginKind::GeneratedControlFlow,
                },
            );
        }
    }
    Ok(block)
}
