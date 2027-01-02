//! Members a compiler plugin contributes to a class's companion object.
//!
//! The serialization plugin declares `serializer()` on the companion of every serializable class.
//! A hand-written companion receives the member; a class without one gets a synthesized `Companion`
//! object that holds only the contributed members.

use super::plugin_member_signatures::CompanionMembers;
use crate::resolve::*;

/// The companion members one class contributes, recorded while its declaration is collected.
pub(super) struct ContributedCompanion {
    pub(super) owner: TypeName,
    pub(super) internal: TypeName,
    pub(super) source_file: u32,
    pub(super) members: CompanionMembers,
}

/// Install every contribution once the whole source set is collected, so a hand-written companion
/// declared after its owner already has its own signature to extend.
pub(super) fn install_contributed_companions(
    table: &mut SymbolTable,
    contributions: Vec<ContributedCompanion>,
) {
    for mut contribution in contributions {
        let implemented = std::mem::take(&mut contribution.members.interfaces);
        let internal = contribution.internal;
        if let Some(companion) = table.classes.get_mut(&internal) {
            table
                .plugin_supertypes
                .add(internal, implemented, &mut companion.interfaces);
            extend_companion(companion, contribution.members);
        } else {
            let mut companion = synthesized_companion(contribution);
            table
                .plugin_supertypes
                .add(internal, implemented, &mut companion.interfaces);
            table.insert_class_sig(internal, companion);
        }
    }
}

fn extend_companion(companion: &mut ClassSig, mut contribution: CompanionMembers) {
    for name in contribution.order {
        let signatures = contribution
            .methods
            .remove(&name)
            .expect("a contributed companion name must retain its overloads");
        if !companion.declared_callable_order.contains(&name) {
            companion.declared_callable_order.push(name.clone());
        }
        companion
            .methods
            .entry(name)
            .or_default()
            .extend(signatures);
    }
}

fn synthesized_companion(contribution: ContributedCompanion) -> ClassSig {
    ClassSig {
        declaration_name: Some(crate::types::ClassifierDeclarationName::Nested {
            owner: contribution.owner,
            name: "Companion".into(),
        }),
        internal: contribution.internal,
        stable_declaration: None,
        source_file: contribution.source_file,
        source_decl: None,
        name_span: crate::diag::Span::new(0, 0),
        is_nested: true,
        visibility: Visibility::Public,
        annotations: Vec::new(),
        applied_annotations: Vec::new(),
        annotation_class_arguments: Vec::new(),
        generated_nested_classifiers: Vec::new(),
        props: Vec::new(),
        declared_props: HashMap::default(),
        redeclared_props: Vec::new(),
        contextual_props: HashMap::default(),
        constants: HashMap::default(),
        member_ext_props: HashMap::default(),
        member_ext_funs: HashMap::default(),
        has_primary_ctor: true,
        primary_constructor_implicit: true,
        primary_constructor_visibility: Visibility::Private,
        primary_constructor_declaration: None,
        primary_constructor_annotations: Vec::new(),
        ctor_params: Vec::new(),
        ctor_param_shapes: Vec::new(),
        methods: contribution.members.methods,
        declared_callable_order: contribution.members.order,
        source_methods: Vec::new(),
        flags: ClassFlags::default().with_final(true).with_object(true),
        enum_entries: Vec::new(),
        inner_of: None,
        companion_internal: None,
        lateinit_props: Default::default(),
        interfaces: Default::default(),
        interface_type_args: Vec::new(),
        delegated_interfaces: Vec::new(),
        callable_signature: None,
        callable_signatures: Vec::new(),
        super_internal: None,
        interfaces_before_superclass: 0,
        super_type_args: Vec::new(),
        super_ctor_params: Vec::new(),
        ctor_param_names: Vec::new(),
        ctor_implicit_integer_coercion: Vec::new(),
        ctor_vararg: None,
        ctor_defaults: Vec::new(),
        secondary_ctors: Vec::new(),
        secondary_ctor_shapes: Vec::new(),
        secondary_ctor_call_sigs: Vec::new(),
        secondary_constructor_declarations: Vec::new(),
        secondary_constructor_annotations: Vec::new(),
        secondary_constructor_visibilities: Vec::new(),
        type_parameters: crate::types::TypeParameters::default(),
        type_parameter_extra_bounds: Vec::new(),
        captured_type_parameters: crate::types::TypeParameters::default(),
        metadata_captured_type_parameters: Vec::new(),
        generic_props: HashMap::default(),
        nullable_tparam_props: HashMap::default(),
        generic_property_shapes: HashMap::default(),
        value_field: None,
        full_value: false,
        generic_methods: HashMap::default(),
    }
}
