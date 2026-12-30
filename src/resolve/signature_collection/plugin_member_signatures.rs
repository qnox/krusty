//! The signature of a member a compiler plugin's frontend hook declares on a source class.
//!
//! A plugin publishes only the facts its declaration has: parameters with their names, result,
//! generic signature, whether it overrides a supertype member, and the plugin operation that
//! implements it. Every other signature fact is the one of a final public member with no source
//! declaration behind it.

use crate::plugins::{FrontendCallable, FrontendCallableOwner, FrontendDeclaredFunction};

use super::*;

/// `member`'s name, where it is declared, and its signature.
pub(super) fn frontend_plugin_member_signature(
    member: FrontendCallable,
) -> (String, FrontendCallableOwner, Signature) {
    let vararg_index = member.vararg_index;
    // A trailing `vararg` may be given no argument.
    let required = vararg_index.unwrap_or(member.params.len());
    assert_eq!(
        member.param_names.len(),
        member.params.len(),
        "a frontend plugin declaration publishes one identity per parameter"
    );
    let signature = Signature {
        params: member.params,
        ret: member.ret,
        generic_sig: member.generic_sig,
        projected_return_hazard: false,
        flags: SigFlags::default()
            .with_is_final(true)
            .with_vararg(vararg_index.is_some())
            .with_is_override(member.is_override),
        annotations: Vec::new(),
        equality_bound: None,
        vararg_index,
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

/// The members one class's frontend plugins contribute to its companion object, and the
/// interfaces those members implement.
#[derive(Default)]
pub(super) struct CompanionMembers {
    pub(super) order: Vec<String>,
    pub(super) methods: MethodMap,
    pub(super) interfaces: Vec<TypeName>,
}

/// Ask `plugins` for one class's members. The class's own are appended to its `methods`, and the
/// interfaces they implement are returned beside what belongs to the companion.
pub(super) fn contributed_members(
    plugins: &crate::plugins::PluginHost,
    ctx: &crate::plugins::FrontendClassContext<'_>,
    methods: &mut MethodMap,
    declared_callable_order: &mut Vec<String>,
) -> (Vec<TypeName>, CompanionMembers) {
    let mut members = Vec::new();
    plugins.generate_frontend_declarations(ctx, &mut members);
    let mut interfaces = Vec::new();
    let mut companion = CompanionMembers::default();
    for member in members {
        let implements = member.implements;
        let (name, owner, signature) = frontend_plugin_member_signature(member);
        let (order, methods, implemented) = match owner {
            FrontendCallableOwner::Classifier => (
                &mut *declared_callable_order,
                &mut *methods,
                &mut interfaces,
            ),
            FrontendCallableOwner::Companion => (
                &mut companion.order,
                &mut companion.methods,
                &mut companion.interfaces,
            ),
        };
        if !order.contains(&name) {
            order.push(name.clone());
        }
        methods.entry(name).or_default().push(signature);
        implemented.extend(implements);
    }
    (interfaces, companion)
}

/// The functions a class declares in source, as its frontend plugins see them.
pub(super) fn frontend_declared_functions(methods: &MethodMap) -> Vec<FrontendDeclaredFunction> {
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
