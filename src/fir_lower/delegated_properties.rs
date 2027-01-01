//! Lowering for a DELEGATED property (`val x: T by delegate`).
//!
//! A delegated property is two generated things: a static (or field) holding the delegate, and a
//! pair of accessors that call the delegate's `getValue`/`setValue` operators, passing the
//! property's own reference, whose storage is the backend's choice. The operator is resolved by the
//! checker; what this module owns is the handoff — which value reaches which slot, and at what
//! SEMANTIC type.
//!
//! Every value crossing into or out of the operator is adapted here, against the type the checker
//! recorded for the other side and nothing else: the delegate into the operator's receiver slot,
//! each argument into the parameter the callable DECLARES, and the operator's result into the
//! property's own type. Whether such a boundary costs a box, an unbox, a widening, a `checkcast`
//! or no instruction at all is a JVM representation question that the backend answers when it
//! emits the `ImplicitCoercion`; common lowering only states that the two semantic types differ.

use crate::fx_hash::HashMap;

use crate::fir::{
    DeclarationFlags, DeclarationId, FirCallTarget, FirCallableReferenceBinding, FirDelegateCall,
    FirDelegateDispatchReceiver, FirPropertyReferenceTarget, ResolvedModuleIndex,
};
use crate::ir::{
    Callee, ExprId, IrCheckedOperation, IrCheckedProperty, IrExpr, IrField, IrFile,
    IrLocalPropertyLayout, IrNodeOrigin, IrProperty, IrStatic,
};
use crate::types::{Ty, TypeName};

use super::dependency_templates::DependencyTemplateCache;
use super::generics::{attach_accessor_type_parameters, declaration_type_parameters};
use super::properties::{
    add_accessor_function, record_accessor_visibilities, set_accessor_parameter_identities,
    setter_visibility, stamp_generated_property_nodes, AccessorFunctionInput, AccessorResult,
};
use super::FirFileLoweringFailure;

/// The checked delegated property a materializer realizes, with the source position and identity
/// its accessors and reflected reference take.
pub(super) struct DelegatedDeclaration {
    pub(super) source_order: u32,
    pub(super) property_id: crate::fir::PropertyId,
    pub(super) property: IrCheckedProperty,
    pub(super) context_parameters: Vec<Ty>,
}

pub(super) fn materialize_top_level_delegate(
    declaration: DelegatedDeclaration,
    extension_receiver: Option<Ty>,
    index: &ResolvedModuleIndex,
    ir: &mut IrFile,
    templates: &mut DependencyTemplateCache,
    realizations: &mut HashMap<crate::fir::PropertyId, IrLocalPropertyLayout>,
) -> Result<(), FirFileLoweringFailure> {
    let DelegatedDeclaration {
        source_order,
        property_id,
        mut property,
        context_parameters,
    } = declaration;
    if !context_parameters.is_empty() {
        return Err(FirFileLoweringFailure::UnsupportedPropertyShape(
            property.declaration,
        ));
    }
    // A `companion { var a by … }` member belongs to the class that declared the block, the
    // same place a block property with its own initializer does. Leaving it on the file facade
    // gives every such `a` one `getA` on the facade.
    let block_owner = super::properties::companion_block_owner(index, property_id, &property, ir)?;
    let static_owner = block_owner.map(|class| ir.classes[class as usize].fq_name_id());
    let initializer =
        property
            .delegate
            .take()
            .ok_or(FirFileLoweringFailure::UnsupportedPropertyShape(
                property.declaration,
            ))?;
    let plan =
        property
            .delegate_plan
            .take()
            .ok_or(FirFileLoweringFailure::UnsupportedPropertyShape(
                property.declaration,
            ))?;
    let cause = ir.fir_origins.get(&initializer).map(|origin| match origin {
        IrNodeOrigin::Fir(origin) => *origin,
        IrNodeOrigin::Synthetic { cause, .. } => *cause,
    });
    let first_generated = ir.exprs.len();
    // Every operand is its own reference to the one declaration; the JVM backend decides where the
    // reflected value lives (kotlinc's per-class `$$delegatedProperties`).
    let flags = property.flags;
    // Not this lowering's to decide: the checked plan publishes the type resolution selected the
    // conventions against, and every operand built from it carries that one answer.
    let property_reference_ty = plan.property_reference_type.get();
    let metadata = MetadataReference::of(&plan);
    let (delegate_line, accessor_line) = delegated_property_lines(
        ir,
        initializer,
        property.decl_line,
        plan.provide_delegate.is_some(),
    );
    let reference =
        move |ir: &mut IrFile| delegated_property_reference(ir, property_id, flags, metadata);
    let storage_initializer = if let Some(provide) = &plan.provide_delegate {
        let owner = ir.add_expr(IrExpr::Const(crate::ir::IrConst::Null));
        let provide_first = ir.exprs.len();
        let property_reference = reference(ir);
        let call = delegated_call(
            index,
            ir,
            templates,
            property.declaration,
            provide,
            initializer,
            vec![
                (owner, Ty::Null),
                (property_reference, property_reference_ty),
            ],
        )?;
        at_property_line(ir, provide_first, call, delegate_line);
        call
    } else {
        initializer
    };
    let delegate_static = push_delegate_static(
        ir,
        format!("{}$delegate", property.name),
        plan.storage_type.get(),
        storage_initializer,
        static_owner,
        source_order,
        delegate_line,
    )?;
    if block_owner.is_some() {
        ir.companion_blocks.mark_storage(delegate_static);
    }
    let owner_ty = extension_receiver.unwrap_or(Ty::Null);
    let getter_body = ir.exprs.len();
    let receiver = delegate_storage_read(
        ir,
        IrExpr::GetStatic(delegate_static),
        plan.storage_type.get(),
    );
    let owner = if extension_receiver.is_some() {
        ir.add_expr(IrExpr::GetValue(0))
    } else {
        ir.add_expr(IrExpr::Const(crate::ir::IrConst::Null))
    };
    let property_reference = reference(ir);
    let read = delegated_call(
        index,
        ir,
        templates,
        property.declaration,
        &plan.get_value,
        receiver,
        vec![
            (owner, owner_ty),
            (property_reference, property_reference_ty),
        ],
    )?;
    let read = checked_platform_result(ir, read, plan.get_value_is_platform);
    at_property_line(ir, getter_body, read, accessor_line);
    let getter = add_accessor_function(
        ir,
        AccessorFunctionInput::getter(
            crate::names::property_getter_name(&property.name),
            extension_receiver.into_iter().collect(),
            property.ty,
            read,
            AccessorResult::Delegated(plan.get_value.result.get()),
        ),
    );
    let setter = plan
        .set_value
        .as_ref()
        .map(|set_value| {
            let setter_body = ir.exprs.len();
            let receiver = delegate_storage_read(
                ir,
                IrExpr::GetStatic(delegate_static),
                plan.storage_type.get(),
            );
            let owner = if extension_receiver.is_some() {
                ir.add_expr(IrExpr::GetValue(0))
            } else {
                ir.add_expr(IrExpr::Const(crate::ir::IrConst::Null))
            };
            let property_reference = reference(ir);
            let value = ir.add_expr(IrExpr::GetValue(u32::from(extension_receiver.is_some())));
            let write = delegated_call(
                index,
                ir,
                templates,
                property.declaration,
                set_value,
                receiver,
                vec![
                    (owner, owner_ty),
                    (property_reference, property_reference_ty),
                    (value, property.ty),
                ],
            )?;
            at_property_line(ir, setter_body, write, accessor_line);
            Ok(add_accessor_function(
                ir,
                AccessorFunctionInput::delegated_setter(
                    crate::names::property_setter_name(&property.name),
                    extension_receiver
                        .into_iter()
                        .chain(std::iter::once(property.ty))
                        .collect(),
                    write,
                ),
            ))
        })
        .transpose()?;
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
    ir.facts_mut(getter).source_order = Some(source_order);
    if let Some(setter) = setter {
        ir.facts_mut(setter).source_order = Some(source_order);
    }
    let type_params = declaration_type_parameters(index, property.declaration);
    for function in std::iter::once(getter).chain(setter) {
        attach_accessor_type_parameters(ir, function, &type_params);
    }
    realizations.insert(
        property_id,
        IrLocalPropertyLayout::TopLevelAccessor {
            getter,
            setter,
            receiver: extension_receiver,
            context_parameters: Vec::new(),
            delegate: Some(delegate_static),
        },
    );
    if let Some(owner) = block_owner {
        super::properties::place_companion_block_accessors(
            ir,
            owner,
            std::iter::once(getter).chain(setter),
        );
        super::properties::record_companion_block_property(
            index,
            ir,
            owner,
            property_id,
            &property,
            super::properties::CompanionBlockRealization {
                storage: Some(delegate_static),
                getter: Some(getter),
                setter,
                source_order,
            },
        );
    }
    stamp_generated_property_nodes(ir, first_generated, cause);
    Ok(())
}

pub(super) fn materialize_member_delegate(
    index: &ResolvedModuleIndex,
    declaration: DelegatedDeclaration,
    class_id: crate::ir::ClassId,
    ir: &mut IrFile,
    templates: &mut DependencyTemplateCache,
    realizations: &mut HashMap<crate::fir::PropertyId, IrLocalPropertyLayout>,
    initialization: &mut HashMap<crate::ir::ClassId, Vec<(u32, ExprId)>>,
) -> Result<(), FirFileLoweringFailure> {
    let DelegatedDeclaration {
        source_order,
        property_id,
        mut property,
        context_parameters,
    } = declaration;
    if !context_parameters.is_empty() {
        return Err(FirFileLoweringFailure::UnsupportedPropertyShape(
            property.declaration,
        ));
    }
    let initializer =
        property
            .delegate
            .take()
            .ok_or(FirFileLoweringFailure::UnsupportedPropertyShape(
                property.declaration,
            ))?;
    let plan =
        property
            .delegate_plan
            .take()
            .ok_or(FirFileLoweringFailure::UnsupportedPropertyShape(
                property.declaration,
            ))?;
    let cause = ir.fir_origins.get(&initializer).map(|origin| match origin {
        IrNodeOrigin::Fir(origin) => *origin,
        IrNodeOrigin::Synthetic { cause, .. } => *cause,
    });
    let first_generated = ir.exprs.len();
    let owner_type = ir.classes[class_id as usize].fq_name;
    let delegate_field = u32::try_from(ir.classes[class_id as usize].fields.len())
        .map_err(|_| FirFileLoweringFailure::ValueIdentityOverflow)?;
    let (delegate_line, accessor_line) = delegated_property_lines(
        ir,
        initializer,
        property.decl_line,
        plan.provide_delegate.is_some(),
    );
    let mut storage = IrField::new(
        format!("{}$delegate", property.name),
        plan.storage_type.get(),
    )
    .with_is_final(true)
    .with_is_private(true)
    .with_property_delegate(true);
    storage.constructor_store_line = delegate_line;
    storage.source_order = Some(property.source_order);
    ir.classes[class_id as usize].fields.push(storage);
    let flags = property.flags;
    // A script's property has no dispatch receiver: its delegate sees `null` and a reference that
    // does not take the script, as a top-level property's does.
    let script = ir.classes[class_id as usize].is_script;
    // Not this lowering's to decide: the checked plan publishes the type resolution selected the
    // conventions against, and every operand built from it carries that one answer.
    let property_reference_ty = plan.property_reference_type.get();
    let metadata = MetadataReference::of(&plan);
    let reference =
        move |ir: &mut IrFile| delegated_property_reference(ir, property_id, flags, metadata);
    let thisref_argument = move |ir: &mut IrFile| {
        if script {
            (
                ir.add_expr(IrExpr::Const(crate::ir::IrConst::Null)),
                Ty::Null,
            )
        } else {
            (ir.add_expr(IrExpr::GetValue(0)), Ty::obj_name(owner_type))
        }
    };
    let storage_initializer = if let Some(provide) = &plan.provide_delegate {
        let script_this_ref = script.then(|| thisref_argument(ir));
        let provide_first = ir.exprs.len();
        let this_ref = script_this_ref.unwrap_or_else(|| thisref_argument(ir));
        let property_reference = reference(ir);
        if !script {
            record_reserved_reference_position(
                index,
                ir,
                property_reference,
                property.declaration,
                class_id,
                &property.name,
            )?;
        }
        let call = delegated_call(
            index,
            ir,
            templates,
            property.declaration,
            provide,
            initializer,
            vec![this_ref, (property_reference, property_reference_ty)],
        )?;
        at_property_line(ir, provide_first, call, delegate_line);
        call
    } else {
        initializer
    };
    let receiver = ir.add_expr(IrExpr::GetValue(0));
    let store = ir.add_expr(IrExpr::SetField {
        receiver,
        class: class_id,
        index: delegate_field,
        value: storage_initializer,
    });
    ir.property_initializer_stores.insert(store);
    initialization.entry(class_id).or_default().push((
        property
            .initialization_order
            .ok_or(FirFileLoweringFailure::UnsupportedPropertyShape(
                property.declaration,
            ))?,
        store,
    ));

    let getter_body = ir.exprs.len();
    let this_ref = ir.add_expr(IrExpr::GetValue(0));
    let receiver = delegate_storage_read(
        ir,
        IrExpr::GetField {
            receiver: this_ref,
            class: class_id,
            index: delegate_field,
        },
        plan.storage_type.get(),
    );
    let this_ref = thisref_argument(ir);
    let property_reference = reference(ir);
    let read = delegated_call(
        index,
        ir,
        templates,
        property.declaration,
        &plan.get_value,
        receiver,
        vec![this_ref, (property_reference, property_reference_ty)],
    )?;
    let read = checked_platform_result(ir, read, plan.get_value_is_platform);
    at_property_line(ir, getter_body, read, accessor_line);
    let getter = add_accessor_function(
        ir,
        AccessorFunctionInput::getter(
            crate::names::property_getter_name(&property.name),
            Vec::new(),
            property.ty,
            read,
            AccessorResult::Delegated(plan.get_value.result.get()),
        )
        .with_dispatch_receiver(owner_type),
    );
    let setter = plan
        .set_value
        .as_ref()
        .map(|set_value| {
            let setter_body = ir.exprs.len();
            let this_ref = ir.add_expr(IrExpr::GetValue(0));
            let receiver = delegate_storage_read(
                ir,
                IrExpr::GetField {
                    receiver: this_ref,
                    class: class_id,
                    index: delegate_field,
                },
                plan.storage_type.get(),
            );
            let this_ref = thisref_argument(ir);
            let property_reference = reference(ir);
            let value = ir.add_expr(IrExpr::GetValue(1));
            let write = delegated_call(
                index,
                ir,
                templates,
                property.declaration,
                set_value,
                receiver,
                vec![
                    this_ref,
                    (property_reference, property_reference_ty),
                    (value, property.ty),
                ],
            )?;
            at_property_line(ir, setter_body, write, accessor_line);
            Ok(add_accessor_function(
                ir,
                AccessorFunctionInput::delegated_setter(
                    crate::names::property_setter_name(&property.name),
                    vec![property.ty],
                    write,
                )
                .with_dispatch_receiver(owner_type),
            ))
        })
        .transpose()?;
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
    ir.classes[class_id as usize].methods.push(getter);
    if let Some(setter) = setter {
        ir.classes[class_id as usize].methods.push(setter);
    }
    let type_params = declaration_type_parameters(index, property.declaration);
    for function in std::iter::once(getter).chain(setter) {
        ir.facts_mut(function).source_order = Some(source_order);
        if property.flags.has(DeclarationFlags::OPEN) {
            ir.open_methods.insert(function);
        }
        // Like a concrete accessor with a backing field, a delegated accessor is synthesized from
        // the property: record its semantic shape so an enclosing class type parameter survives
        // erasure in the JVM Signature (`class C<T> { val property: T by lazy { … } }`).
        let signature = &ir.functions[function as usize];
        ir.member_semantic_sigs
            .insert(function, (signature.params.clone(), signature.ret));
        attach_accessor_type_parameters(ir, function, &type_params);
    }
    let property_index = ir.classes[class_id as usize].properties.len() as u32;
    let dispatched =
        super::properties::member_property_modifiers(property.flags, property.visibility, false)
            .dispatches(ir.classes[class_id as usize].is_value, property.visibility);
    ir.classes[class_id as usize].properties.push(IrProperty {
        origin: crate::ir::IrPropertyOrigin::Declaration,
        name: property.name.clone(),
        declaration_span: property.declaration_source.map(|source| source.declaration),
        diagnostic_span: property.diagnostic_span,
        getter_diagnostic_span: property.getter_diagnostic_span,
        setter_diagnostic_span: property.setter_diagnostic_span,
        context_params: Vec::new(),
        source_order,
        decl_line: 0,
        accessor_lines: property.accessor_lines,
        ty: property.ty,
        type_params,
        visibility: property.visibility,
        return_value_status: index.property_return_value_status(property_id),
        annotations: Box::new([]),
        initializer: None,
        storage_ty: None,
        backing_field: None,
        is_var: property.flags.has(DeclarationFlags::MUTABLE),
        is_open: property.flags.has(DeclarationFlags::OPEN),
        dispatched,
        modifiers: super::properties::member_property_modifiers(
            property.flags,
            property.visibility,
            false,
        ),
        delegate_field: Some(delegate_field),
        has_constant_initializer: false,
        is_private: property.visibility.is_private(),
        setter_visibility: setter_visibility(index, property.declaration, property.visibility),
        getter: Some(getter),
        setter,
        needs_access_bridge: false,
        accessor_annotations: ir
            .accessor_annotations
            .get(&property_id)
            .cloned()
            .unwrap_or_default(),
    });
    realizations.insert(
        property_id,
        IrLocalPropertyLayout::Member {
            class: class_id,
            owner: owner_type,
            backing_field: None,
            getter: Some(getter),
            setter,
            interface: false,
            name: property.name,
            ty: property.ty,
            mutable: property.flags.has(DeclarationFlags::MUTABLE),
            private: property.visibility.is_private(),
            context_parameters: Vec::new(),
            property: property_index,
        },
    );
    stamp_generated_property_nodes(ir, first_generated, cause);
    stamp_generated_delegate_owner(ir, first_generated, owner_type);
    Ok(())
}

/// The class a member extension property belongs to and the receiver it extends.
pub(super) struct MemberExtensionOwner {
    pub(super) class_id: crate::ir::ClassId,
    pub(super) receiver: Ty,
}

pub(super) fn materialize_member_extension_delegate(
    index: &ResolvedModuleIndex,
    declaration: DelegatedDeclaration,
    owner: MemberExtensionOwner,
    ir: &mut IrFile,
    templates: &mut DependencyTemplateCache,
    realizations: &mut HashMap<crate::fir::PropertyId, IrLocalPropertyLayout>,
    initialization: &mut HashMap<crate::ir::ClassId, Vec<(u32, ExprId)>>,
) -> Result<(), FirFileLoweringFailure> {
    let MemberExtensionOwner {
        class_id,
        receiver: extension_receiver,
    } = owner;
    let DelegatedDeclaration {
        source_order,
        property_id,
        mut property,
        context_parameters,
    } = declaration;
    if !context_parameters.is_empty() || ir.classes[class_id as usize].is_interface {
        return Err(FirFileLoweringFailure::UnsupportedPropertyShape(
            property.declaration,
        ));
    }
    let initializer =
        property
            .delegate
            .take()
            .ok_or(FirFileLoweringFailure::UnsupportedPropertyShape(
                property.declaration,
            ))?;
    let plan =
        property
            .delegate_plan
            .take()
            .ok_or(FirFileLoweringFailure::UnsupportedPropertyShape(
                property.declaration,
            ))?;
    let cause = ir.fir_origins.get(&initializer).map(|origin| match origin {
        IrNodeOrigin::Fir(origin) => *origin,
        IrNodeOrigin::Synthetic { cause, .. } => *cause,
    });
    let first_generated = ir.exprs.len();
    let owner = ir.classes[class_id as usize].fq_name;
    let delegate_field = u32::try_from(ir.classes[class_id as usize].fields.len())
        .map_err(|_| FirFileLoweringFailure::ValueIdentityOverflow)?;
    let (delegate_line, accessor_line) = delegated_property_lines(
        ir,
        initializer,
        property.decl_line,
        plan.provide_delegate.is_some(),
    );
    let mut storage = IrField::new(
        format!("{}$delegate", property.name),
        plan.storage_type.get(),
    )
    .with_is_final(true)
    .with_is_private(true)
    .with_property_delegate(true);
    storage.constructor_store_line = delegate_line;
    storage.source_order = Some(property.source_order);
    ir.classes[class_id as usize].fields.push(storage);

    // A member extension property has two semantic receivers. Its declaration reference is the
    // unbound KProperty2-like value; the dispatch instance is supplied separately to
    // `provideDelegate`, while accessors supply the extension receiver to getValue/setValue.
    let flags = property.flags;
    // Not this lowering's to decide: the checked plan publishes the type resolution selected the
    // conventions against, and every operand built from it carries that one answer.
    let property_reference_ty = plan.property_reference_type.get();
    let metadata = MetadataReference::of(&plan);
    let reference =
        move |ir: &mut IrFile| delegated_property_reference(ir, property_id, flags, metadata);
    let storage_initializer = if let Some(provide) = &plan.provide_delegate {
        let provide_first = ir.exprs.len();
        let dispatch = ir.add_expr(IrExpr::GetValue(0));
        let property_reference = reference(ir);
        let call = delegated_call(
            index,
            ir,
            templates,
            property.declaration,
            provide,
            initializer,
            vec![
                (dispatch, Ty::obj_name(owner)),
                (property_reference, property_reference_ty),
            ],
        )?;
        at_property_line(ir, provide_first, call, delegate_line);
        call
    } else {
        initializer
    };
    let dispatch = ir.add_expr(IrExpr::GetValue(0));
    let store = ir.add_expr(IrExpr::SetField {
        receiver: dispatch,
        class: class_id,
        index: delegate_field,
        value: storage_initializer,
    });
    ir.property_initializer_stores.insert(store);
    initialization.entry(class_id).or_default().push((
        property
            .initialization_order
            .ok_or(FirFileLoweringFailure::UnsupportedPropertyShape(
                property.declaration,
            ))?,
        store,
    ));

    let getter_body = ir.exprs.len();
    let dispatch = ir.add_expr(IrExpr::GetValue(0));
    let delegate = delegate_storage_read(
        ir,
        IrExpr::GetField {
            receiver: dispatch,
            class: class_id,
            index: delegate_field,
        },
        plan.storage_type.get(),
    );
    let extension = ir.add_expr(IrExpr::GetValue(1));
    let property_reference = reference(ir);
    let read = delegated_call(
        index,
        ir,
        templates,
        property.declaration,
        &plan.get_value,
        delegate,
        vec![
            (extension, extension_receiver),
            (property_reference, property_reference_ty),
        ],
    )?;
    let read = checked_platform_result(ir, read, plan.get_value_is_platform);
    at_property_line(ir, getter_body, read, accessor_line);
    let getter = add_accessor_function(
        ir,
        AccessorFunctionInput::getter(
            crate::names::property_getter_name(&property.name),
            vec![extension_receiver],
            property.ty,
            read,
            AccessorResult::Delegated(plan.get_value.result.get()),
        )
        .with_dispatch_receiver(owner),
    );
    let setter = plan
        .set_value
        .as_ref()
        .map(|set_value| {
            let setter_body = ir.exprs.len();
            let dispatch = ir.add_expr(IrExpr::GetValue(0));
            let delegate = delegate_storage_read(
                ir,
                IrExpr::GetField {
                    receiver: dispatch,
                    class: class_id,
                    index: delegate_field,
                },
                plan.storage_type.get(),
            );
            let extension = ir.add_expr(IrExpr::GetValue(1));
            let property_reference = reference(ir);
            let value = ir.add_expr(IrExpr::GetValue(2));
            let write = delegated_call(
                index,
                ir,
                templates,
                property.declaration,
                set_value,
                delegate,
                vec![
                    (extension, extension_receiver),
                    (property_reference, property_reference_ty),
                    (value, property.ty),
                ],
            )?;
            at_property_line(ir, setter_body, write, accessor_line);
            Ok(add_accessor_function(
                ir,
                AccessorFunctionInput::delegated_setter(
                    crate::names::property_setter_name(&property.name),
                    vec![extension_receiver, property.ty],
                    write,
                )
                .with_dispatch_receiver(owner),
            ))
        })
        .transpose()?;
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
        if property.flags.has(DeclarationFlags::OPEN) {
            ir.open_methods.insert(function);
        }
        ir.classes[class_id as usize].methods.push(function);
        // An extension receiver may name a type parameter of the declaring class rather than one
        // owned by the property. Preserve those semantic positions independently of the property's
        // own generic declaration so JVM Signature emission can write `(TA;)...` after erasure.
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
            source_order: declaration.source_order,
            receiver: extension_receiver,
            ty: property.ty,
            // A delegated member extension with context parameters is rejected above.
            context_params: Vec::new(),
            is_var: property.flags.has(DeclarationFlags::MUTABLE),
            is_abstract: false,
            modifiers: super::properties::member_property_modifiers(
                property.flags,
                property.visibility,
                false,
            ),
            delegate_field: Some(delegate_field),
            getter,
            setter,
            visibility: property.visibility,
            setter_visibility: super::properties::setter_visibility(
                index,
                property.declaration,
                property.visibility,
            ),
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
            interface: false,
            name: property.name,
            getter,
            setter,
            receiver: extension_receiver,
            ty: property.ty,
            context_parameters,
            dispatched: super::properties::member_property_modifiers(
                property.flags,
                property.visibility,
                false,
            )
            .dispatches(ir.classes[class_id as usize].is_value, property.visibility),
        },
    );
    stamp_generated_property_nodes(ir, first_generated, cause);
    stamp_generated_delegate_owner(ir, first_generated, owner);
    Ok(())
}

/// Generated member accessors remain lexically owned by their declaring classifier. Preserve that
/// stable identity on every synthesized expression so backend access realization can walk typed
/// containment (for example, from an inner class to the enclosing subclass that grants protected
/// access) without reconstructing ownership from JVM names or generated method shape.
/// The lines of a delegated property's delegate store and of its accessors' convention calls.
/// kotlinc maps every accessor's call to where the delegate expression starts. A delegate with a
/// `provideDelegate` convention has its store and that call there too; one without keeps the store
/// on the line its last call is on.
fn delegated_property_lines(
    ir: &IrFile,
    initializer: ExprId,
    declaration_line: u32,
    provides_delegate: bool,
) -> (u32, u32) {
    let start = ir.start_line(initializer);
    let last = ir.initializer_store_line(initializer);
    let accessor = start.or(last).unwrap_or(declaration_line);
    let store = if provides_delegate {
        accessor
    } else {
        last.unwrap_or(accessor)
    };
    (store, accessor)
}

fn stamp_generated_delegate_owner(ir: &mut IrFile, first: usize, owner: TypeName) {
    for raw in first..ir.exprs.len() {
        ir.expression_owners.insert(raw as ExprId, owner);
    }
}

/// The checked function type and exact `KPropertyN` a delegated property's metadata is.
#[derive(Clone, Copy)]
struct MetadataReference {
    function_type: Ty,
    ty: Ty,
}

impl MetadataReference {
    fn of(plan: &crate::fir::FirPropertyDelegatePlan) -> Self {
        Self {
            function_type: plan.metadata_function_type.get(),
            ty: plan.metadata_type.get(),
        }
    }
}

fn delegated_property_reference(
    ir: &mut IrFile,
    property: crate::fir::PropertyId,
    flags: DeclarationFlags,
    metadata: MetadataReference,
) -> ExprId {
    let unbound = matches!(
        metadata.function_type.kind(),
        crate::types::TyKind::Fun(signature) if !signature.params.is_empty()
    );
    let expression = ir.add_expr(IrExpr::Checked(Box::new(
        IrCheckedOperation::PropertyReference {
            target: FirPropertyReferenceTarget::Module(property),
            delegated: true,
            binding: if unbound {
                FirCallableReferenceBinding::Unbound
            } else {
                FirCallableReferenceBinding::Static
            },
            dispatch_receiver: None,
            extension_receiver: None,
            context_arguments: Vec::new(),
            mutable: flags.has(DeclarationFlags::MUTABLE),
            substitutions: Vec::new(),
            adaptation: None,
            function_type: Some(metadata.function_type),
        },
    )));
    // The node is the value passed to `getValue`/`setValue`/`provideDelegate`. A backend reads
    // that value's type from the expression; the argument list beside the call is not a second
    // copy of it.
    ir.set_logical_type(expression, metadata.ty);
    expression
}

/// Give the property reference a member's `provideDelegate` is passed the class-name position its
/// delegate reserves, the first of the property's chain. kotlinc names that reference in the
/// initializer, so a copy of the initializer takes a position for it in the copy's chain.
fn record_reserved_reference_position(
    index: &ResolvedModuleIndex,
    ir: &mut IrFile,
    reference: ExprId,
    declaration: crate::fir::DeclarationId,
    class: crate::ir::ClassId,
    property: &str,
) -> Result<(), FirFileLoweringFailure> {
    let missing = || FirFileLoweringFailure::UnsupportedPropertyShape(declaration);
    let source = index
        .declaration_anchor(declaration)
        .ok_or_else(missing)?
        .source;
    let package = index.source_package(source).ok_or_else(missing)?;
    ir.callable_reference_provenance.insert(
        reference,
        crate::ir::IrLocalClassNameProvenance::delegate_reference(
            crate::ir::IrModuleSource { source, package },
            class,
            property,
        ),
    );
    Ok(())
}

fn push_delegate_static(
    ir: &mut IrFile,
    name: String,
    ty: Ty,
    init: ExprId,
    owner: Option<TypeName>,
    source_order: u32,
    line: u32,
) -> Result<u32, FirFileLoweringFailure> {
    let index = u32::try_from(ir.statics.len())
        .map_err(|_| FirFileLoweringFailure::ValueIdentityOverflow)?;
    ir.statics.push(IrStatic {
        name,
        ty,
        init: Some(init),
        is_var: false,
        is_const: false,
        is_lateinit: false,
        owner,
        visibility: crate::types::Visibility::Private,
        erased_declared_ty: None,
        accessors: crate::ir::IrStaticAccessors::ABSENT,
        line,
        accessor_lines: crate::ir::IrAccessorLines::default(),
        source_order,
        property_delegate: true,
        deferred: false,
        phase: crate::ir::IrStaticPhases::default(),
    });
    Ok(index)
}

/// `property` is the DECLARATION this convention call belongs to. Every unsupported shape below
/// reports it: the external arms have no callable identity to name, and `property`
/// is not a spare sentinel — it is whichever declaration was allocated first, so a failure here used
/// to be attributed to an unrelated one.
/// kotlinc states a delegated accessor's convention call at the property's line, the call site an
/// inlined operator's lines are mapped against.
///
/// fir2ir builds the whole generated accessor body at the property's offsets, so every node built
/// for it from `first_generated` on takes that line.
fn at_property_line(ir: &mut IrFile, first_generated: usize, call: ExprId, line: u32) {
    if line != 0 {
        ir.set_source_line(call, line);
        let position = crate::ir::IrNodePosition {
            start_line: Some(line),
            source_line: Some(line),
            end_line: Some(line),
            ..crate::ir::IrNodePosition::default()
        };
        ir.settle_positions(first_generated..ir.exprs.len(), position);
    }
}

/// A read of a delegate's own storage, which this lowering synthesizes: its checked type is the
/// type the delegate is stored at.
fn delegate_storage_read(ir: &mut IrFile, read: IrExpr, storage: Ty) -> ExprId {
    let read = ir.add_expr(read);
    ir.set_logical_type(read, storage);
    read
}

fn delegated_call(
    index: &ResolvedModuleIndex,
    ir: &mut IrFile,
    templates: &mut DependencyTemplateCache,
    property: DeclarationId,
    call: &FirDelegateCall,
    receiver: ExprId,
    arguments: Vec<(ExprId, Ty)>,
) -> Result<ExprId, FirFileLoweringFailure> {
    delegated_call_with_dispatch(
        index,
        ir,
        templates,
        DelegatedUse {
            property,
            call,
            receiver,
            selected_dispatch: None,
            arguments,
        },
    )
}

/// One delegate convention call at a delegated property's use.
pub(super) struct DelegatedUse<'a> {
    pub(super) property: DeclarationId,
    pub(super) call: &'a FirDelegateCall,
    pub(super) receiver: ExprId,
    pub(super) selected_dispatch: Option<ExprId>,
    pub(super) arguments: Vec<(ExprId, Ty)>,
}

pub(super) fn delegated_call_with_dispatch(
    index: &ResolvedModuleIndex,
    ir: &mut IrFile,
    templates: &mut DependencyTemplateCache,
    delegated: DelegatedUse<'_>,
) -> Result<ExprId, FirFileLoweringFailure> {
    let DelegatedUse {
        property,
        call,
        receiver,
        selected_dispatch,
        arguments,
    } = delegated;
    match &call.target {
        FirCallTarget::Module(target) => {
            let target = &super::expect_realization::realized_callable(index, *target);
            let callable =
                index
                    .callable(*target)
                    .ok_or(FirFileLoweringFailure::MissingCallable(
                        DeclarationId::from_raw(target.raw()),
                    ))?;
            let signature = index.signature(callable.declaration).ok_or(
                FirFileLoweringFailure::MissingCallable(callable.declaration),
            )?;
            if callable.is_inline() {
                let dispatch = convention_dispatch(ir, call, selected_dispatch, property)?;
                let body =
                    crate::fir::FirBody::new(crate::fir::BodyOwnerId::from_raw(property.raw()));
                let next_temporary = crate::inline_expansion::fresh_value_base(ir);
                let mut lowering = super::BodyLowering::new(
                    &body,
                    index,
                    ir,
                    false,
                    super::BodyScopes {
                        capture_slots: Default::default(),
                        local_callable_scopes: vec![Default::default()],
                        published_local_callables: Default::default(),
                    },
                    templates,
                );
                lowering.next_temporary = next_temporary;
                let expression = lowering
                    .inline_module_delegate_call(
                        *target, call, receiver, dispatch, &arguments, None,
                    )
                    .map_err(|_| FirFileLoweringFailure::UnsupportedPropertyShape(property))?;
                if lowering.ir.inline_regions.contains(&expression) {
                    return Ok(lowering.declaration_result(
                        expression,
                        Some(signature.result.get()),
                        call.result.get(),
                        0,
                    ));
                }
                return Ok(materialize_delegated_result(
                    ir,
                    expression,
                    signature.result.get(),
                    call.result.get(),
                ));
            }
            let arguments =
                materialize_delegated_arguments(ir, arguments, &call.declared_parameters)?;
            let owner = index.enclosing_classifier(callable.declaration);
            if let Some(dispatch) =
                convention_dispatch(ir, call, selected_dispatch, callable.declaration)?
            {
                let owner = owner.ok_or(FirFileLoweringFailure::MissingCallable(
                    callable.declaration,
                ))?;
                let class = ir
                    .checked_classifier_classes
                    .get(&owner.declaration)
                    .copied()
                    .ok_or(FirFileLoweringFailure::MissingClassifier(owner.declaration))?;
                let function = ir.checked_callable_functions.get(target).copied().ok_or(
                    FirFileLoweringFailure::MissingCallable(callable.declaration),
                )?;
                let method = ir.classes[class as usize]
                    .methods
                    .iter()
                    .position(|candidate| *candidate == function)
                    .ok_or(FirFileLoweringFailure::MissingCallable(
                        callable.declaration,
                    ))? as u32;
                let mut arguments = arguments;
                arguments.insert(callable.shape.context_parameter_count as usize, receiver);
                let type_arguments = super::source_calls::checked_local_call_type_arguments(
                    ir,
                    index,
                    function,
                    &call.substitutions,
                )
                .map_err(FirFileLoweringFailure::Body)?;
                let expression = ir.add_expr(IrExpr::MethodCall {
                    class,
                    index: method,
                    receiver: dispatch,
                    args: arguments.into_iter().map(Some).collect(),
                    type_arguments,
                });
                let mut selected_parameters = call
                    .parameters
                    .iter()
                    .map(|parameter| parameter.get())
                    .collect::<Vec<_>>();
                selected_parameters.insert(
                    callable.shape.context_parameter_count as usize,
                    call.receiver.get(),
                );
                record_delegated_member_access(ir, expression, call, *target, selected_parameters);
                return Ok(materialize_delegated_result(
                    ir,
                    expression,
                    signature.result.get(),
                    call.result.get(),
                ));
            }
            if !call.extension {
                if let Some(owner) = owner {
                    if let (Some(class), Some(function)) = (
                        ir.checked_classifier_classes
                            .get(&owner.declaration)
                            .copied(),
                        ir.checked_callable_functions.get(target).copied(),
                    ) {
                        let method = ir.classes[class as usize]
                            .methods
                            .iter()
                            .position(|candidate| *candidate == function)
                            .ok_or(FirFileLoweringFailure::MissingCallable(
                                callable.declaration,
                            ))? as u32;
                        let type_arguments =
                            super::source_calls::checked_local_call_type_arguments(
                                ir,
                                index,
                                function,
                                &call.substitutions,
                            )
                            .map_err(FirFileLoweringFailure::Body)?;
                        let expression = ir.add_expr(IrExpr::MethodCall {
                            class,
                            index: method,
                            receiver,
                            args: arguments.into_iter().map(Some).collect(),
                            type_arguments,
                        });
                        record_delegated_member_access(
                            ir,
                            expression,
                            call,
                            *target,
                            call.parameters
                                .iter()
                                .map(|parameter| parameter.get())
                                .collect(),
                        );
                        return Ok(materialize_delegated_result(
                            ir,
                            expression,
                            signature.result.get(),
                            call.result.get(),
                        ));
                    }
                    let expression = ir.add_expr(IrExpr::Call {
                        callee: Box::new(Callee::Virtual {
                            owner: owner.classifier,
                            name: index
                                .callable_name(*target)
                                .ok_or(FirFileLoweringFailure::MissingCallable(
                                    callable.declaration,
                                ))?
                                .to_owned(),
                            descriptor: String::new(),
                            params: Some((
                                signature.parameters.iter().map(|ty| ty.get()).collect(),
                                signature.result.get(),
                            )),
                            interface: index.declaration_header(owner.declaration).is_some_and(
                                |header| header.flags.has(DeclarationFlags::INTERFACE),
                            ),
                            module_target: Some(*target),
                            target: Some(crate::ir::IrVirtualTarget::Function(
                                crate::fir::ResolvedFunctionOverrideTarget::Module(*target),
                            )),
                        }),
                        dispatch_receiver: Some(receiver),
                        args: arguments,
                    });
                    ir.call_declared_params.insert(
                        expression,
                        signature
                            .parameters
                            .iter()
                            .map(|ty| ty.get())
                            .collect::<Vec<_>>()
                            .into_boxed_slice(),
                    );
                    record_delegated_member_access(
                        ir,
                        expression,
                        call,
                        *target,
                        call.parameters
                            .iter()
                            .map(|parameter| parameter.get())
                            .collect(),
                    );
                    return Ok(materialize_delegated_result(
                        ir,
                        expression,
                        signature.result.get(),
                        call.result.get(),
                    ));
                }
            }
            let mut arguments = arguments;
            let mut parameters = signature
                .parameters
                .iter()
                .map(|ty| ty.get())
                .collect::<Vec<_>>();
            if call.extension {
                let position = callable.shape.context_parameter_count as usize;
                let extension_receiver = callable.shape.extension_receiver.ok_or(
                    FirFileLoweringFailure::MissingCallable(callable.declaration),
                )?;
                if position > arguments.len() || position > parameters.len() {
                    let expected = u32::try_from(parameters.len() + 1)
                        .map_err(|_| FirFileLoweringFailure::ValueIdentityOverflow)?;
                    let actual = u32::try_from(arguments.len() + 1)
                        .map_err(|_| FirFileLoweringFailure::ValueIdentityOverflow)?;
                    return Err(FirFileLoweringFailure::InvalidDelegatedCallShape {
                        expected,
                        actual,
                    });
                }
                // Both sides of the boundary come from the CHECKED call: its own receiver type
                // and the receiver the selected callable declares. Asking the caller for the
                // former left `provideDelegate` with nothing to compare, so a `by 42` receiver
                // reached an erased `Object` slot as an `int`.
                let receiver = materialize_delegated_receiver(
                    ir,
                    receiver,
                    call.receiver.get(),
                    call.declared_receiver
                        .map_or_else(|| extension_receiver.get(), |declared| declared.get()),
                );
                arguments.insert(position, receiver);
                parameters.insert(position, extension_receiver.get());
            }
            let function = ir.checked_callable_functions.get(target).copied();
            let declared_parameters = parameters.clone().into_boxed_slice();
            let callee = match function {
                Some(function) => Callee::Local {
                    function,
                    type_arguments: super::source_calls::checked_local_call_type_arguments(
                        ir,
                        index,
                        function,
                        &call.substitutions,
                    )
                    .map_err(FirFileLoweringFailure::Body)?,
                },
                None => Callee::Module {
                    target: *target,
                    name: index
                        .callable_name(*target)
                        .ok_or(FirFileLoweringFailure::MissingCallable(
                            callable.declaration,
                        ))?
                        .to_owned(),
                    params: parameters,
                    ret: signature.result.get(),
                },
            };
            let expression = ir.add_expr(IrExpr::Call {
                callee: Box::new(callee),
                dispatch_receiver: None,
                args: arguments,
            });
            ir.call_declared_params
                .insert(expression, declared_parameters);
            Ok(materialize_delegated_result(
                ir,
                expression,
                signature.result.get(),
                call.result.get(),
            ))
        }
        // A dependency convention is the ordinary external call the checker selected, lowered
        // through the one external-call path, which expands an inline declaration from its
        // template exactly as at an ordinary call site.
        FirCallTarget::External { .. } => {
            let dispatch = convention_dispatch(ir, call, selected_dispatch, property)?;
            let arguments = arguments
                .into_iter()
                .map(|(argument, _)| argument)
                .collect::<Vec<_>>();
            super::external_delegate_calls::generated_external_delegate_call(
                index,
                templates,
                ir,
                property,
                call,
                super::external_delegate_calls::DelegateOperands {
                    delegate: receiver,
                    dispatch,
                    arguments: &arguments,
                },
            )
        }
        FirCallTarget::Intrinsic { .. }
        | FirCallTarget::Classifier { .. }
        | FirCallTarget::Super { .. } => {
            Err(FirFileLoweringFailure::UnsupportedPropertyShape(property))
        }
    }
}

/// The implicit receiver owning a member-extension convention: the one the caller already
/// evaluated, or the current instance or singleton the checker selected.
fn convention_dispatch(
    ir: &mut IrFile,
    call: &FirDelegateCall,
    selected: Option<ExprId>,
    property: DeclarationId,
) -> Result<Option<ExprId>, FirFileLoweringFailure> {
    let Some(dispatch) = &call.dispatch_receiver else {
        return Ok(None);
    };
    if let Some(selected) = selected {
        return Ok(Some(selected));
    }
    match dispatch {
        FirDelegateDispatchReceiver::Scoped {
            current: true,
            depth: 0,
            ..
        } => Ok(Some(ir.add_expr(IrExpr::GetValue(0)))),
        FirDelegateDispatchReceiver::Singleton { classifier, .. } => {
            Ok(Some(ir.add_expr(IrExpr::SingletonValue {
                classifier: *classifier,
            })))
        }
        FirDelegateDispatchReceiver::Scoped { .. }
        | FirDelegateDispatchReceiver::ContextBinding { .. } => {
            Err(FirFileLoweringFailure::UnsupportedPropertyShape(property))
        }
    }
}

/// Static classifier of the dispatch receiver for a delegated convention call, matching
/// [`super::member_dispatch::static_class`]: only a direct classifier type, never a type
/// parameter's upper bound.
pub(super) fn delegate_dispatch_class(call: &FirDelegateCall) -> Option<TypeName> {
    let ty = if call.extension {
        match call.dispatch_receiver.as_ref()? {
            FirDelegateDispatchReceiver::Scoped { ty, .. }
            | FirDelegateDispatchReceiver::ContextBinding { ty, .. } => *ty,
            FirDelegateDispatchReceiver::Singleton { classifier, .. } => return Some(*classifier),
        }
    } else {
        call.receiver
    };
    super::member_dispatch::static_class(Some(ty))
}

/// Publish a generated delegate convention through the same selected-member boundary as an
/// ordinary checked call. The backend needs the stable declaration identity and its applied
/// parameter shape to realize representation and access bridges; reconstructing either from the
/// generated accessor's JVM owner/name would make delegated properties a parallel call path.
fn record_delegated_member_access(
    ir: &mut IrFile,
    expression: ExprId,
    call: &FirDelegateCall,
    target: crate::fir::CallableId,
    selected_parameters: Vec<Ty>,
) {
    if let Some(class) = delegate_dispatch_class(call) {
        ir.member_dispatch.classes.insert(expression, class);
    }
    ir.module_member_accesses.insert(
        expression,
        crate::ir::IrModuleMemberAccess::Callable {
            target,
            selected_parameters: selected_parameters.into_boxed_slice(),
        },
    );
}

/// Preserve the selected call-site result separately from the declaration's erased result slot.
/// This is the same mechanical boundary used by ordinary checked calls: the frontend has already
/// specialized `result`, while the declaration signature remains authoritative for the physical
/// value produced by the call.
/// Adapt a delegate value to the receiver slot the operator DECLARES.
///
/// A delegate is stored at its own type. `val s: String by impl`, where `impl` is an `Int`, reaches
/// an operator whose receiver is `Any?`, and the call pushed a raw `int` where the descriptor says
/// `Object`, which does not verify. The comparison is against the DECLARED slot, so an operator
/// declared on the scalar itself (`operator fun Int.getValue(…)`) states no boundary and the value
/// stays as it is.
fn materialize_delegated_receiver(
    ir: &mut IrFile,
    receiver: ExprId,
    actual: Ty,
    declared: Ty,
) -> ExprId {
    materialize_delegated_slot(ir, receiver, actual, declared)
}

/// Adapt the operator's VALUE arguments to the slots the CHECKED PLAN says they reach.
///
/// This is the same boundary as the receiver, one position over: `var x: Long by pvar` hands the
/// written `long` to `setValue(thisRef, prop, newValue: T)`, whose third slot is the declaration's
/// `T`. The written value is the argument that usually differs, but an extension operator on a
/// scalar owner (`val Int.x by …`) puts one in the `thisRef` slot too, so every argument is
/// compared against its own declared slot.
///
/// The declared slots are [`FirDelegateCall::declared_parameters`] — the slots the CHECKER
/// published for this exact call, un-erased and in the same order as the applied `parameters`
/// beside them, with the extension receiver already taken out. Lowering does not re-derive them
/// from a signature and does not infer which prefix is a context parameter: reading a declaration
/// list back and aligning it by length is a second, silently divergent answer to a question the
/// checker has already answered. A plan whose length disagrees with the arguments the caller built
/// is a broken contract, not something to pass an argument through unadapted, so it fails here
/// rather than emitting a call.
fn materialize_delegated_arguments(
    ir: &mut IrFile,
    arguments: Vec<(ExprId, Ty)>,
    declared: &[crate::fir::ResolvedTy],
) -> Result<Vec<ExprId>, FirFileLoweringFailure> {
    if declared.len() != arguments.len() {
        let expected = u32::try_from(declared.len())
            .map_err(|_| FirFileLoweringFailure::ValueIdentityOverflow)?;
        let actual = u32::try_from(arguments.len())
            .map_err(|_| FirFileLoweringFailure::ValueIdentityOverflow)?;
        return Err(FirFileLoweringFailure::InvalidDelegatedCallShape { expected, actual });
    }
    Ok(arguments
        .into_iter()
        .zip(declared.iter())
        .map(|((argument, actual), declared)| {
            materialize_delegated_slot(ir, argument, actual, declared.get())
        })
        .collect())
}

/// State that a value crosses into a slot the callable declares at a DIFFERENT semantic type.
/// Shared by the receiver and the value arguments, which cross the same boundary one position
/// apart.
///
/// The comparison is semantic and nothing else: two identical types have no boundary to cross, and
/// what a differing pair costs — a box, an unbox, a widening, a `checkcast`, or no instruction —
/// is read off the physical types by the backend when it emits the coercion. Deciding that here,
/// by asking whether the actual type is a JVM scalar, would put a representation choice in common
/// lowering and would still be the backend's to re-derive.
fn materialize_delegated_slot(ir: &mut IrFile, value: ExprId, actual: Ty, declared: Ty) -> ExprId {
    if actual == declared {
        return value;
    }
    ir.add_expr(IrExpr::type_op(
        crate::ir::IrTypeOp::ImplicitCoercion,
        value,
        declared,
    ))
}

fn materialize_delegated_result(
    ir: &mut IrFile,
    expression: ExprId,
    declared: Ty,
    result: Ty,
) -> ExprId {
    if declared == result {
        // The call is the accessor's value. Its checked type is that result; a backend does not
        // recover it from the callee.
        ir.set_logical_type(expression, result);
        return expression;
    }
    ir.call_declared_ret.insert(expression, declared);
    ir.set_physical_type(expression, declared.erased_recv());
    ir.add_expr(IrExpr::type_op(
        crate::ir::IrTypeOp::ImplicitCoercion,
        expression,
        result,
    ))
}

/// kotlinc's getter checks a platform `getValue` result where it returns it, naming the operator
/// call (`getValue(...)`), before the cast to the property's type.
fn checked_platform_result(ir: &mut IrFile, read: ExprId, platform: bool) -> ExprId {
    if !platform {
        return read;
    }
    ir.add_expr(IrExpr::NotNullAssert {
        operand: read,
        check: crate::ir::NullCheck::Named {
            message: "getValue(...)".to_owned(),
            kotlin_property: None,
            site: crate::ir::NullCheckSite::Value,
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fir_lower::tests::{
        lower_single_source, lower_source_from_set, lower_source_from_set_with_inlining,
    };
    use crate::ir::IrTypeOp;

    #[test]
    fn a_delegated_property_reference_keeps_its_checked_type() {
        let ir = lower_single_source(
            include_str!("../../tests/box_regressions/delegateCaptureDiscovery.kt"),
            "DelegateCaptureDiscovery",
        );
        let mut found = false;
        for (index, expression) in ir.exprs.iter().enumerate() {
            let IrExpr::Checked(operation) = expression else {
                continue;
            };
            if !matches!(
                operation.as_ref(),
                crate::ir::IrCheckedOperation::PropertyReference {
                    delegated: true,
                    ..
                }
            ) {
                continue;
            }
            found = true;
            let id = u32::try_from(index).expect("expression id");
            assert!(
                ir.checked_type(id).is_some(),
                "delegated property reference {id} has no checked type"
            );
        }
        assert!(
            found,
            "the capture-discovery fixture must lower a delegated property reference"
        );
    }

    #[test]
    fn local_delegate_storage_name_survives_checked_fir_lowering() {
        let ir = lower_single_source(
            "class Delegate { operator fun getValue(owner: Any?, property: Any?): Int = 1 }\n\
             fun read(): Int { val value: Int by Delegate(); return value }\n",
            "LocalDelegateName",
        );
        assert!(
            ir.value_names.values().any(|name| name == "value$delegate"),
            "common IR must retain the checked delegate-storage debug identity: {:?}",
            ir.value_names
        );
    }

    #[test]
    fn generic_member_delegate_result_keeps_its_erased_call_boundary() {
        let ir = lower_single_source(
            "class Delegate<T>(val value: T) {\n\
                 operator fun getValue(owner: Any?, property: Any?): T = value\n\
             }\n\
             class Owner { val number: Int by Delegate(1) }\n",
            "GenericDelegateResult",
        );
        let getter = ir
            .functions
            .iter()
            .find(|function| function.name == "getNumber")
            .expect("generated delegated-property getter");
        let IrExpr::Block { stmts, value: None } =
            ir.expr(getter.body.expect("concrete getter body"))
        else {
            panic!("getter body must be a statement block");
        };
        let [returned] = stmts.as_slice() else {
            panic!("getter body must contain one return");
        };
        let IrExpr::Return(Some(converted)) = ir.expr(*returned) else {
            panic!("getter must return its delegated call");
        };
        let IrExpr::TypeOp {
            op: IrTypeOp::ImplicitCoercion,
            arg: call,
            type_operand: Ty::Int,
            ..
        } = ir.expr(*converted)
        else {
            panic!("generic getValue result must cross an explicit Int coercion");
        };
        assert!(matches!(ir.expr(*call), IrExpr::MethodCall { .. }));
        assert_eq!(
            ir.physical_type(*call),
            Some(Ty::obj("kotlin/Any")),
            "the declaration returns its erased T slot before the selected Int result"
        );
    }

    /// A delegated accessor's result crosses EXACTLY ONE coercion, and only when the boundary is real.
    ///
    /// `add_accessor_function` is shared by ordinary, custom and delegated accessors, so the coercion it
    /// adds has to be idempotent in both directions: a generic operator result must be narrowed to the
    /// property's own type once, and an operator that already returns that type must gain nothing. An
    /// earlier revision wrapped unconditionally and produced a coercion on top of a coercion.
    #[test]
    fn a_delegated_accessor_result_crosses_exactly_one_coercion() {
        fn returned_shape(ir: &crate::ir::IrFile, name: &str) -> (bool, Ty) {
            let getter = ir
                .functions
                .iter()
                .find(|function| function.name == name)
                .unwrap_or_else(|| panic!("generated accessor {name}"));
            let IrExpr::Block { stmts, value: None } =
                ir.expr(getter.body.expect("concrete accessor body"))
            else {
                panic!("{name} body must be a statement block");
            };
            let [returned] = stmts.as_slice() else {
                panic!("{name} body must contain one return");
            };
            let IrExpr::Return(Some(value)) = ir.expr(*returned) else {
                panic!("{name} must return its delegated call");
            };
            match ir.expr(*value) {
                IrExpr::TypeOp {
                    op: IrTypeOp::ImplicitCoercion,
                    arg,
                    type_operand,
                    ..
                } => {
                    assert!(
                        !matches!(
                            ir.expr(*arg),
                            IrExpr::TypeOp {
                                op: IrTypeOp::ImplicitCoercion,
                                ..
                            }
                        ),
                        "{name}: a coercion on top of a coercion"
                    );
                    (true, *type_operand)
                }
                _ => (false, Ty::Error),
            }
        }

        let ir = lower_single_source(
            "class Generic<T>(val value: T) {\n\
             \x20   operator fun getValue(owner: Any?, property: Any?): T = value\n\
             }\n\
             class Exact {\n\
             \x20   operator fun getValue(owner: Any?, property: Any?): Int = 1\n\
             }\n\
             class Owner {\n\
             \x20   val erased: Int by Generic(1)\n\
             \x20   val exact: Int by Exact()\n\
             }\n",
            "DelegateAccessorCoercion",
        );
        assert_eq!(
            returned_shape(&ir, "getErased"),
            (true, Ty::Int),
            "a generic operator result is narrowed to the property's own type, once"
        );
        assert!(
            !returned_shape(&ir, "getExact").0,
            "an operator that already returns the property's type gains no coercion"
        );
    }

    #[test]
    fn sibling_extension_provide_delegate_keeps_receiver_in_module_call_shape() {
        let ir = lower_source_from_set_with_inlining(
            &[
                (
                    "inline operator fun String.provideDelegate(owner: Any?, property: Any): String = this",
                    "Delegate",
                ),
                (
                    "operator fun String.getValue(owner: Any?, property: Any): String = this\n\
                     val value by \"OK\"",
                    "Consumer",
                ),
            ],
            1,
            crate::ir::SameModuleInlining::CompiledBodies,
        );

        let (parameters, arguments) = ir
            .exprs
            .iter()
            .find_map(|expression| match expression {
                IrExpr::Call {
                    callee: call_callee,
                    args,
                    ..
                } if let Callee::Module { name, params, .. } = &**call_callee
                    && name == "provideDelegate" =>
                {
                    Some((params, args))
                }
                _ => None,
            })
            .expect("sibling provideDelegate call");
        assert_eq!(
            parameters,
            &[
                Ty::String,
                Ty::nullable(Ty::obj("kotlin/Any")),
                Ty::obj("kotlin/Any"),
            ]
        );
        assert_eq!(arguments.len(), parameters.len());
    }

    #[test]
    fn sibling_extension_inline_provide_delegate_expands_under_ir_inlining() {
        let ir = lower_source_from_set(
            &[
                (
                    "inline operator fun String.provideDelegate(owner: Any?, property: Any): String = this",
                    "Delegate",
                ),
                (
                    "operator fun String.getValue(owner: Any?, property: Any): String = this\n\
                     val value by \"OK\"",
                    "Consumer",
                ),
            ],
            1,
        );

        assert!(
            !ir.inline_regions.is_empty(),
            "IR inlining expands sibling inline provideDelegate into the property initializer"
        );
    }

    #[test]
    fn inline_member_get_value_coerces_expanded_generic_result_under_ir_inlining() {
        let ir = lower_single_source(
            "class BoxDelegate<T>(val value: T) {\n\
                 inline operator fun getValue(thisRef: Any?, prop: Any): T = value\n\
             }\n\
             val text by BoxDelegate(\"OK\")",
            "InlineMemberGetValue",
        );

        assert!(
            !ir.declaration_result_coercions.is_empty(),
            "IR inlining wraps expanded generic getValue() result in a declaration result coercion"
        );
    }

    fn resolved(ty: Ty) -> crate::fir::ResolvedTy {
        crate::fir::ResolvedTy::new(ty).expect("publishable type")
    }

    /// The boundary adapts an argument against the slot the checked plan says it reaches. A plan
    /// whose slot list does not line up with the arguments the caller built is a broken contract
    /// between two phases, and the one thing it must not do is let an argument through unadapted —
    /// that is how a raw `long` reached an `Object` slot and produced a class that does not verify.
    #[test]
    fn a_plan_that_does_not_line_up_is_refused_rather_than_passed_through() {
        let mut ir = IrFile::default();
        let owner = ir.add_expr(IrExpr::Const(crate::ir::IrConst::Null));
        let property = ir.add_expr(IrExpr::Const(crate::ir::IrConst::Null));
        let value = ir.add_expr(IrExpr::Const(crate::ir::IrConst::Long(1)));
        let property_token = Ty::obj("fixture/PropertyToken");
        let arguments = vec![
            (owner, Ty::Null),
            (property, property_token),
            (value, Ty::Long),
        ];
        let before = ir.exprs.len();

        // One slot short: the shape a context prefix would produce if a context-prefixed operator
        // could be selected as a convention.
        let short = [
            resolved(Ty::nullable(Ty::obj("kotlin/Any"))),
            resolved(Ty::nullable(Ty::obj("kotlin/Any"))),
        ];
        assert!(
            matches!(
                materialize_delegated_arguments(&mut ir, arguments.clone(), &short),
                Err(FirFileLoweringFailure::InvalidDelegatedCallShape {
                    expected: 2,
                    actual: 3
                })
            ),
            "a shorter plan is refused, naming both lengths"
        );
        assert_eq!(
            ir.exprs.len(),
            before,
            "a refused plan adapts nothing and leaves the arena untouched"
        );

        // One slot too many.
        let long = [
            resolved(Ty::nullable(Ty::obj("kotlin/Any"))),
            resolved(Ty::nullable(Ty::obj("kotlin/Any"))),
            resolved(Ty::nullable(Ty::obj("kotlin/Any"))),
            resolved(Ty::nullable(Ty::obj("kotlin/Any"))),
        ];
        assert!(
            matches!(
                materialize_delegated_arguments(&mut ir, arguments.clone(), &long),
                Err(FirFileLoweringFailure::InvalidDelegatedCallShape {
                    expected: 4,
                    actual: 3
                })
            ),
            "a longer plan is refused too"
        );
    }

    /// The matching case, for contrast: each argument is compared against its OWN slot, and only
    /// the one that differs gains a coercion. A rule that adapted by position offset, or that
    /// adapted everything, would not produce this.
    #[test]
    fn a_matching_plan_adapts_exactly_the_slots_that_differ() {
        let mut ir = IrFile::default();
        let owner = ir.add_expr(IrExpr::Const(crate::ir::IrConst::Null));
        let property = ir.add_expr(IrExpr::Const(crate::ir::IrConst::Null));
        let value = ir.add_expr(IrExpr::Const(crate::ir::IrConst::Long(1)));
        let property_token = Ty::obj("fixture/PropertyToken");
        let arguments = vec![
            (owner, Ty::Null),
            (property, property_token),
            (value, Ty::Long),
        ];
        // A setter-shaped three-argument call: only the written value crosses.
        let declared = [
            resolved(Ty::Null),
            resolved(property_token),
            resolved(Ty::nullable(Ty::obj("kotlin/Any"))),
        ];
        let mapped = materialize_delegated_arguments(&mut ir, arguments, &declared)
            .expect("a plan that lines up");
        assert_eq!(mapped[0], owner, "an identical slot is left alone");
        assert_eq!(mapped[1], property, "an identical slot is left alone");
        assert!(
            matches!(
                ir.expr(mapped[2]),
                IrExpr::TypeOp {
                    op: crate::ir::IrTypeOp::ImplicitCoercion,
                    arg,
                    type_operand, .. } if *arg == value && *type_operand == Ty::nullable(Ty::obj("kotlin/Any"))
            ),
            "the written value crosses into the slot the operator declares"
        );
    }

    #[test]
    fn delegate_conventions_record_static_dispatch_class() {
        let ir = lower_single_source(
            "interface PropDel {\n\
                 operator fun getValue(thisRef: Any?, prop: Any?): Int = 1\n\
                 operator fun setValue(thisRef: Any?, prop: Any?, value: Int) {}\n\
             }\n\
             class ImplDel : PropDel\n\
             open class BaseHost {\n\
                 operator fun String.getValue(thisRef: Any?, prop: Any?): String = this\n\
             }\n\
             class SubHost : BaseHost() {\n\
                 var member: Int by ImplDel()\n\
                 val anon: Int by object : PropDel {}\n\
                 val ext: String by \"OK\"\n\
             }\n\
             class ParamDel<T : PropDel>(val d: T) {\n\
                 val v: Int by d\n\
             }\n",
            "DelegateDispatchClasses",
        );

        let recorded = |name: &str| -> Option<TypeName> {
            let function = ir
                .functions
                .iter()
                .find(|function| function.name == name)
                .unwrap_or_else(|| panic!("expected function {name}"));
            let mut pending = vec![function.body.expect("body")];
            while let Some(current) = pending.pop() {
                if let Some(&class) = ir.member_dispatch.classes.get(&current) {
                    return Some(class);
                }
                crate::ir::for_each_child(&ir.exprs, current, &mut |child| pending.push(child));
            }
            None
        };

        assert_eq!(
            recorded("getMember"),
            Some(crate::types::type_name("ImplDel"))
        );
        assert_eq!(
            recorded("setMember"),
            Some(crate::types::type_name("ImplDel"))
        );
        let anon_class = recorded("getAnon").expect("expected dispatch class in getAnon");
        assert!(
            ir.classes
                .iter()
                .any(|c| c.fq_name == anon_class && c.is_anonymous_object),
            "anonymous delegate should record its anonymous IrClass, got {anon_class}"
        );
        assert_eq!(recorded("getExt"), Some(crate::types::type_name("SubHost")));
        assert_eq!(
            recorded("getV"),
            None,
            "type-parameter delegate must not record its bound as dispatch class"
        );
    }
}
