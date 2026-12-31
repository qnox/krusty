//! The signature of a member a compiler plugin's frontend hook declares on a source class.
//!
//! A plugin publishes only the facts its declaration has: parameters with their names, result,
//! generic signature, whether it overrides a supertype member, and the plugin operation that
//! implements it. Every other signature fact is the one of a final public member with no source
//! declaration behind it.

use crate::plugins::{
    FrontendCallable, FrontendCallableOwner, FrontendClassContext, FrontendClassifierHeader,
    FrontendDeclaredFunction, FrontendProperty, PluginHost,
};

use super::*;

/// `member`'s name, where it is declared, and its signature.
fn frontend_plugin_member_signature(
    member: FrontendCallable,
) -> (String, FrontendCallableOwner, Signature) {
    let required = member.params.len();
    assert_eq!(
        member.param_names.len(),
        required,
        "a frontend plugin declaration publishes one identity per parameter"
    );
    let signature = Signature {
        params: member.params,
        ret: member.ret,
        generic_sig: member.generic_sig,
        projected_return_hazard: false,
        flags: SigFlags::default()
            .with_is_final(true)
            .with_is_override(member.is_override),
        annotations: Vec::new(),
        equality_bound: None,
        vararg_index: None,
        required,
        param_defaults: vec![].into(),
        exact_params: vec![].into(),
        no_infer_params: vec![].into(),
        implicit_integer_coercion: vec![].into(),
        param_default_values: Vec::new(),
        param_names: member.param_names,
        parameter_identities: Vec::new(),
        lambda_param_types: vec![],
        lambda_recv: vec![].into(),
        inline_modifiers: Vec::new(),
        visibility: Visibility::Public,
        context_count: 0,
        source_decl: None,
        stable_declaration: None,
        source_file: None,
        source_member: None,
        source_receiver: None,
        package: TypeName::ROOT,
        contract: None,
        plugin_expression: member.plugin_expression,
    };
    (member.name, member.owner, signature)
}

/// `property` as the class that the plugin declares it on records it.
fn frontend_plugin_property_signature(property: FrontendProperty) -> (String, DeclaredPropertySig) {
    let getter_name = property_getter_name(&property.name);
    let signature = DeclaredPropertySig {
        ty: property.ty,
        storage_ty: None,
        visibility: Visibility::Public,
        source_visible: true,
        is_const: false,
        annotations: Vec::new(),
        getter_name,
        setter_name: None,
        setter_parameter_name: None,
        setter_visibility: None,
        has_custom_getter: false,
        stores_backing_field: true,
        is_abstract: false,
        is_open: false,
        context_params: Vec::new(),
        context_param_names: Vec::new(),
        context_parameter_identities: Vec::new(),
        source_member: None,
        stable_declaration: None,
        plugin_declaration: Some(property.declaration),
    };
    (property.name, signature)
}

/// The functions a class declares in source, as its frontend plugins see them.
fn frontend_declared_functions(methods: &MethodMap) -> Vec<FrontendDeclaredFunction> {
    methods
        .iter()
        .flat_map(|(name, signatures)| {
            signatures.iter().map(|signature| FrontendDeclaredFunction {
                name: name.clone(),
                params: signature.params.clone(),
            })
        })
        .collect()
}

/// The class's own members that its plugins' contributions join.
pub(super) struct PluginMemberTargets<'a> {
    pub(super) declared_callable_order: &'a mut Vec<String>,
    pub(super) methods: &'a mut MethodMap,
    pub(super) props: &'a mut Vec<(String, Ty, bool)>,
    pub(super) declared_props: &'a mut HashMap<String, DeclaredPropertySig>,
}

/// Declare the functions and properties the frontend plugins add to the class `header` describes.
/// Functions they add to its companion are returned, with their names in declaration order.
pub(super) fn contribute_frontend_plugin_members(
    plugins: &PluginHost,
    header: FrontendClassifierHeader<'_>,
    type_parameters: &crate::types::TypeParameters<Vec<Ty>>,
    targets: PluginMemberTargets<'_>,
) -> (MethodMap, Vec<String>) {
    let declared_functions = frontend_declared_functions(targets.methods);
    let declared_property_names = targets.declared_props.keys().cloned().collect::<Vec<_>>();
    let context = FrontendClassContext {
        header,
        type_parameters,
        declared_functions: &declared_functions,
        declared_property_names: &declared_property_names,
    };
    let mut members = Vec::new();
    plugins.generate_frontend_declarations(&context, &mut members);
    let mut companion_methods = MethodMap::default();
    let mut companion_order = Vec::new();
    for member in members {
        let (name, owner, signature) = frontend_plugin_member_signature(member);
        match owner {
            FrontendCallableOwner::Classifier => {
                if !targets.declared_callable_order.contains(&name) {
                    targets.declared_callable_order.push(name.clone());
                }
                targets.methods.entry(name).or_default().push(signature)
            }
            FrontendCallableOwner::Companion => {
                if !companion_order.contains(&name) {
                    companion_order.push(name.clone());
                }
                companion_methods.entry(name).or_default().push(signature)
            }
        }
    }
    let mut properties = Vec::new();
    plugins.generate_frontend_properties(&context, &mut properties);
    for property in properties {
        let (name, signature) = frontend_plugin_property_signature(property);
        targets.props.push((name.clone(), signature.ty, false));
        targets.declared_props.insert(name, signature);
    }
    (companion_methods, companion_order)
}
