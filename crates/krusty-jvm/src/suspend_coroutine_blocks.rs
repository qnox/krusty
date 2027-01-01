//! The block of `kotlin.coroutines.suspendCoroutine`, which the JVM inlines in place.
//!
//! `suspendCoroutine` is an ordinary inline call, and the checker and common lowering treat it as
//! one. Its block parameter is `crossinline` only to forbid non-local returns: kotlinc's JVM
//! inliner inlines that block in place (`isCoroutineIntrinsic` in `IrInlineScopeResolver`), so its
//! code stays the calling class's own instead of being compiled as code that may move into another
//! class. That is a JVM inlining decision. It is made where dependency calls are realized, from the
//! selected declaration's exact identity (owner, name and signature), and published with the
//! operands' inline roles, which every later copy or relocation of the call carries.

use krusty::backend::BackendCallableFact;
use krusty::types::{InlineParameterModifier, SemanticCallableOwner, Ty};

/// The inline roles the JVM inliner gives the operands of a call to `callable`, whose declaration
/// publishes `declared`: the declared roles, except that the block of the builtin
/// `suspendCoroutine` is inlined in place like an ordinary inline lambda.
pub(super) fn jvm_inline_roles(
    callable: &BackendCallableFact,
    declared: Box<[InlineParameterModifier]>,
) -> Box<[InlineParameterModifier]> {
    if !is_builtin_suspend_coroutine(callable) {
        return declared;
    }
    declared
        .iter()
        .map(|&modifier| match modifier {
            InlineParameterModifier::Crossinline => InlineParameterModifier::None,
            other => other,
        })
        .collect()
}

/// Whether `callable` is the builtin `suspendCoroutine`, by its exact declaration: the top-level
/// `kotlin.coroutines.suspendCoroutine(block: (Continuation<T>) -> Unit): T`.
fn is_builtin_suspend_coroutine(callable: &BackendCallableFact) -> bool {
    matches!(
        callable.declaration_owner,
        Some(SemanticCallableOwner::Package(package)) if package.matches("kotlin/coroutines")
    ) && callable.name == "suspendCoroutine"
        && callable.source_receiver.is_none()
        && callable.context_count == 0
        && matches!(callable.params.as_slice(), [block]
            if block.fun_ret() == Some(Ty::Unit)
                && block
                    .fun_params()
                    .is_some_and(|parameters| matches!(parameters, [continuation]
                        if continuation_argument(*continuation) == Some(callable.ret))))
}

/// The `T` of a `Continuation<T>`.
fn continuation_argument(ty: Ty) -> Option<Ty> {
    let ty = ty.non_null();
    if !ty.obj_internal()?.matches("kotlin/coroutines/Continuation") {
        return None;
    }
    match ty.type_args() {
        [argument] => Some(*argument),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use krusty::libraries::{ExternalCallableKind, InlineKind, MemberRealization};

    fn suspend_coroutine() -> BackendCallableFact {
        let value = Ty::ty_param("T", Ty::nullable(Ty::obj_name(krusty::types::wk::any())));
        let owner = krusty::types::type_name("kotlin/coroutines");
        BackendCallableFact {
            name: "suspendCoroutine".into(),
            physical_name: None,
            reflection_name: None,
            multifile_facade: None,
            physical_owner: krusty::types::type_name("kotlin/coroutines/ContinuationKt"),
            visibility: krusty::types::Visibility::Public,
            declaration_owner: Some(SemanticCallableOwner::Package(owner)),
            singleton_dispatch: None,
            kind: ExternalCallableKind::TopLevel,
            owner_is_interface: false,
            compiler_intrinsic: None,
            semantic_role: None,
            overridden_declarations: Box::new([]),
            overridden_interface_slots: Box::new([]),
            builtin_implementations: Box::new([]),
            member_realization: MemberRealization::Dispatch,
            params: vec![Ty::fun(
                vec![Ty::obj_args("kotlin/coroutines/Continuation", &[value])],
                Ty::Unit,
            )],
            physical_params: Vec::new(),
            parameter_identities: Box::new([]),
            physical_parameter_plan: None,
            ret: value,
            physical_ret: Ty::obj_name(krusty::types::wk::any()),
            descriptor: String::new(),
            inline: InlineKind::None,
            source_receiver: None,
            context_count: 0,
            declared_params: None,
            declared_ret: None,
            inline_modifiers: Box::new([InlineParameterModifier::Crossinline]),
            default_realization: None,
            nonvirtual_realization: None,
            overridden_call_realizations: Box::new([]),
            generic_sig: None,
            reified_type_parameter_ordinals: Box::new([]),
            declaration_signature: None,
            dependency_callable: None,
            direct_c_function: None,
            struct_member: None,
            klib_body_companion_receiver: None,
            klib_body_type_parameters: Box::new([]),
            klib_body_declaration_modifiers: None,
            klib_body_class_contract: None,
            klib_body_accessor: None,
            klib_body_vararg_index: None,
            klib_body_parameter_defaults: None,
            declares_parameter_defaults: false,
            default_parameters: Default::default(),
            composable_parameters: Default::default(),
            synthetic_parameters: Default::default(),
            companion_extension: false,
            klib_compiled_function_parameters: None,
            target_scheme: None,
            annotations: Box::new([]),
            signature_polymorphic: false,
            contract: None,
            collection_barrier: None,
        }
    }

    #[test]
    fn only_the_exact_stdlib_declaration_runs_its_block_in_place() {
        let fact = suspend_coroutine();
        assert!(is_builtin_suspend_coroutine(&fact));
        assert_eq!(
            &*jvm_inline_roles(&fact, fact.inline_modifiers.clone()),
            [InlineParameterModifier::None]
        );

        let mut other_package = suspend_coroutine();
        other_package.declaration_owner = Some(SemanticCallableOwner::Package(
            krusty::types::type_name("fixture"),
        ));
        let mut other_name = suspend_coroutine();
        other_name.name = "suspendCancellableCoroutine".into();
        let mut other_result = suspend_coroutine();
        other_result.ret = Ty::Int;
        let mut extra_parameter = suspend_coroutine();
        extra_parameter.params.push(Ty::Int);
        for fact in [other_package, other_name, other_result, extra_parameter] {
            assert!(!is_builtin_suspend_coroutine(&fact));
            assert_eq!(
                &*jvm_inline_roles(&fact, fact.inline_modifiers.clone()),
                [InlineParameterModifier::Crossinline]
            );
        }
    }
}
