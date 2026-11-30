//! Reusable fixtures for tests that build common IR by hand.

use super::{DeclarationAnnotations, IrClass};

/// A minimal well-formed `IrClass` for tests that build IR by hand and only exercise fields/functions.
pub fn blank_class(fq: &str) -> IrClass {
    IrClass {
        declaration_context: None,
        fq_name: fq.into(),
        declaration_name: None,
        is_source_declared: false,
        is_compiler_generated: false,
        ownership: crate::ir::ClassOwnership::ThisUnit,
        is_anonymous_object: false,
        site_name: None,
        enclosure: None,
        is_inner_class: false,
        is_local_class: false,
        is_value: false,
        is_full_value: false,
        is_data: false,
        is_script: false,
        decl_line: 0,
        decl_start_line: 0,
        decl_end_line: 0,
        primary_ctor_lines: crate::ir::IrPrimaryCtorLines::default(),
        type_param_bounds: Vec::new(),
        type_params: Vec::new(),
        captured_type_params: Vec::new(),
        supertypes: Vec::new(),
        properties: Vec::new(),
        fields: Vec::new(),
        field_annotations: Vec::new(),
        property_annotations: Vec::new(),
        ctor_param_count: 0,
        constructor_prefix_count: 0,
        ctor_args: Vec::new(),
        ctor_param_annotations: Vec::new(),
        init_body: None,
        pre_super_param_fields: Vec::new(),
        explicit_param_stores: false,
        methods: Vec::new(),
        installed_interface_overrides: Vec::new(),
        is_interface: false,
        is_fun_interface: false,
        is_annotation: false,
        annotation_impl_of: None,
        is_sealed: false,
        sealed_subclasses: Default::default(),
        is_abstract: false,
        is_open: false,
        superclass: "kotlin/Any".into(),
        super_arg_prelude: Vec::new(),
        super_args: Vec::new(),
        super_ctor_params: Vec::new(),
        super_ctor: crate::ir::IrConstructorTarget::UNRESTRICTED_PRIMARY,
        is_enum: false,
        enum_entries: Vec::new(),
        is_enum_entry: false,
        prop_ref: None,
        func_ref: None,
        lambda: None,
        sam_wrapper: None,
        bridges: Vec::new(),
        interfaces: Default::default(),
        is_object: false,
        is_companion: false,
        companion_class: None,
        activation: Default::default(),
        published_nested_classifiers: Vec::new(),
        secondary_ctors: Vec::new(),
        has_primary_ctor: true,
        applied_annotations: DeclarationAnnotations::default(),
        primary_ctor_annotations: DeclarationAnnotations::default(),
        annotation_retention: None,
    }
}

/// A minimal generated secondary constructor delegating to the primary one, with no parameters,
/// delegation arguments or body.
#[cfg(test)]
pub(crate) fn blank_secondary_ctor() -> super::IrSecondaryCtor {
    super::IrSecondaryCtor {
        annotations: DeclarationAnnotations::default(),
        source_order: u32::MAX,
        lines: super::IrSecondaryCtorLines::default(),
        prefix_params: Vec::new(),
        params: Vec::new(),
        declared_spellings: crate::spelling::DeclaredSpellings::default(),
        named_params: Vec::new(),
        metadata_visibility: None,
        return_value_status: Default::default(),
        generated_debug: super::IrGeneratedDeclarationDebug::None,
        vararg_index: None,
        defaults: Vec::new(),
        delegate_prelude: Vec::new(),
        delegate_args: Vec::new(),
        default_parameters: Vec::new(),
        body: None,
        delegate: super::CtorDelegateTarget::This {
            target_params: Vec::new(),
            target: super::IrConstructorTarget::UNRESTRICTED_PRIMARY,
            default_masks: Vec::new(),
        },
        synthetic: false,
        platform_visible: false,
        vc_params: false,
        param_checks: Vec::new(),
    }
}

/// Copy a class-method fixture through the same fact-preserving operation common lowering uses.
pub fn clone_class_method(
    ir: &mut super::IrFile,
    source: super::FunId,
    shape: super::IrFunction,
    bindings: &crate::fx_hash::HashMap<String, crate::types::Ty>,
) -> super::FunId {
    super::clone_class_method(ir, source, shape, bindings)
}

/// A public stored-property fixture using the common dependency-declaration defaults.
pub fn stored_property(name: String, ty: crate::types::Ty, field: u32) -> super::IrProperty {
    super::IrProperty::stored_value(name, ty, field)
}

/// Forget every class's declared self type, as a lowering checkpoint restored to before any
/// class was declared would.
pub fn forget_declared_class_self_types(ir: &mut super::IrFile) {
    ir.restore_declared_class_self_type_owners(&Default::default());
}

/// A file compiled for the reference release `release`, with nothing declared.
pub fn file_for_release(release: crate::kotlin_version::KotlinVersion) -> super::IrFile {
    super::IrFile {
        reference: crate::kotlin_version::ReferenceProfile::of_release(release),
        ..super::IrFile::default()
    }
}
