//! The declaration of a class the source writes without a name: an `object` expression's class and
//! an enum entry's class body.

use super::*;

/// What an anonymous class's header says.
pub(super) struct AnonymousClass {
    pub(super) name: String,
    pub(super) name_span: Span,
    pub(super) span: Span,
    pub(super) supertypes: Vec<TypeRef>,
    pub(super) interface_delegations: Vec<InterfaceDelegation>,
    pub(super) base_class: Option<String>,
    pub(super) base_class_span: Option<Span>,
    pub(super) base_type_args: Vec<TypeRef>,
    pub(super) base_args: Vec<ExprId>,
    pub(super) lexical_type_parameter_captures: Vec<String>,
}

pub(super) fn anonymous_class(header: AnonymousClass, members: ObjectMembers) -> ClassDecl {
    let AnonymousClass {
        name,
        name_span,
        span,
        supertypes,
        interface_delegations,
        base_class,
        base_class_span,
        base_type_args,
        base_args,
        lexical_type_parameter_captures,
    } = header;
    let (methods, body_props, init_order, type_aliases) = members;
    ClassDecl {
        primary_ctor_modifiers: PrimaryConstructorModifiers::default(),
        name,
        name_span,
        visibility: Visibility::Public,
        annotations: Vec::new(),
        annotation_args: Vec::new(),
        type_parameters: crate::ast::ClassTypeParameters::default(),
        context_params: Vec::new(),
        rejected_context: None,
        lexical_type_parameter_captures,
        props: Vec::new(),
        methods,
        companion: None,
        body_props,
        init_order,
        is_data: false,
        is_value: false,
        value_modifier_span: None,
        primary_constructor_parameters_span: None,
        primary_constructor_signature_span: None,
        kind: ClassKind::Class,
        singleton: false,
        enum_entries: Vec::new(),
        is_fun_interface: false,
        is_external: false,
        modality: crate::ast::Modality::Final,
        final_modifier: false,
        inner_of: None,
        supertypes,
        interface_delegations,
        base_class,
        base_class_span,
        base_type_args,
        base_args,
        secondary_ctors: Vec::new(),
        type_aliases,
        primary_ctor_annotations: Some(Vec::new()),
        primary_ctor_annotation_args: Vec::new(),
        span,
        primary_ctor_lines: PrimaryCtorLines::default(),
        companion_block_members: Vec::new(),
        decl_line: 0,
        decl_start_line: 0,
        decl_end_line: 0,
    }
}
