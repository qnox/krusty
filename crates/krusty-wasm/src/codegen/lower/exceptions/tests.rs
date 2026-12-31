use super::*;
use krusty::backend::{BackendCallableFact, BackendCompilerIntrinsic as CompilerIntrinsic};
use krusty::libraries::{
    ExternalCallableKind, InlineKind, MemberRealization, RuntimeExceptionKind,
};
use krusty::types::SemanticCallableOwner;

fn declaration() -> BackendCallableFact {
    let owner = RuntimeExceptionKind::IllegalState.classifier();
    BackendCallableFact {
        name: "<init>".into(),
        physical_name: None,
        reflection_name: None,
        multifile_facade: None,
        physical_owner: owner,
        visibility: krusty::types::Visibility::Public,
        declaration_owner: Some(SemanticCallableOwner::Classifier(owner)),
        singleton_dispatch: None,
        kind: ExternalCallableKind::Constructor,
        owner_is_interface: false,
        compiler_intrinsic: None,
        semantic_role: None,
        overridden_declarations: Box::new([]),
        overridden_interface_slots: Box::new([]),
        builtin_implementations: Box::new([]),
        member_realization: MemberRealization::Intrinsic(CompilerIntrinsic::ThrowableConstructor {
            kind: RuntimeExceptionKind::IllegalState,
        }),
        params: vec![Ty::nullable(Ty::String)],
        physical_params: vec![Ty::nullable(Ty::String)],
        parameter_identities: Box::new([]),
        physical_parameter_plan: None,
        ret: Ty::Unit,
        physical_ret: Ty::Unit,
        descriptor: String::new(),
        inline: InlineKind::None,
        source_receiver: None,
        context_count: 0,
        declared_params: None,
        declared_ret: None,
        inline_modifiers: Box::new([]),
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

/// Each of the four constructors the stdlib declares frames with exactly its own parameters, and
/// supplies the operands those parameters name.
#[test]
fn exception_constructor_frames_preserve_the_selected_owner_and_field_ordinals() {
    let kind = RuntimeExceptionKind::IllegalState;
    let message = Ty::nullable(Ty::String);
    let cause = Ty::nullable(Ty::obj("kotlin/Throwable"));
    for (params, operands) in [
        (vec![], ThrowableOperands::Nothing),
        (vec![message], ThrowableOperands::Message),
        (vec![cause], ThrowableOperands::Cause),
        (vec![message, cause], ThrowableOperands::MessageAndCause),
    ] {
        let mut fact = declaration();
        fact.params = params;
        let count = fact.params.len();
        assert_eq!(
            constructor_frame(kind.classifier(), Some(&fact.params), count, kind, &fact),
            Ok(())
        );
        assert_eq!(ThrowableOperands::of(&fact), Some(operands));
    }
}

/// A declaration that is not a runtime exception class's constructor supplies no operands, whatever
/// its parameters.
#[test]
fn an_unrecognized_declaration_supplies_no_throwable_operands() {
    let mut other_owner = declaration();
    other_owner.declaration_owner = Some(SemanticCallableOwner::Classifier(
        krusty::types::type_name("app/Failure"),
    ));
    assert_eq!(ThrowableOperands::of(&other_owner), None);
    let mut method = declaration();
    method.kind = ExternalCallableKind::Member;
    assert_eq!(ThrowableOperands::of(&method), None);
    let mut ownerless = declaration();
    ownerless.declaration_owner = None;
    assert_eq!(ThrowableOperands::of(&ownerless), None);
    let mut reordered = declaration();
    reordered.params = vec![
        Ty::nullable(Ty::obj("kotlin/Throwable")),
        Ty::nullable(Ty::String),
    ];
    assert_eq!(ThrowableOperands::of(&reordered), None);
}

#[test]
fn a_different_owner_or_incomplete_constructor_frame_declines() {
    let fact = declaration();
    let kind = RuntimeExceptionKind::IllegalState;
    let parameters = fact.params.clone();
    let expected =
        Err("an authenticated exception constructor with a mismatched declaration frame".into());
    for (internal, selected, count) in [
        (
            RuntimeExceptionKind::Throwable.classifier(),
            Some(parameters.as_slice()),
            1,
        ),
        (kind.classifier(), None, 1),
        (kind.classifier(), Some(&[][..]), 1),
        (kind.classifier(), Some(parameters.as_slice()), 0),
        (kind.classifier(), Some(parameters.as_slice()), 2),
    ] {
        assert_eq!(
            constructor_frame(internal, selected, count, kind, &fact),
            expected
        );
    }
    let non_null = [Ty::String];
    assert_eq!(
        constructor_frame(kind.classifier(), Some(&non_null), 1, kind, &fact),
        expected
    );
    type Mutation = fn(&mut BackendCallableFact);
    let mutations: &[Mutation] = &[
        |fact| fact.declaration_owner = None,
        |fact| {
            fact.declaration_owner = Some(SemanticCallableOwner::Classifier(
                RuntimeExceptionKind::Throwable.classifier(),
            ))
        },
        |fact| fact.kind = ExternalCallableKind::Member,
        |fact| fact.params = vec![Ty::String],
        |fact| fact.ret = Ty::String,
        |fact| fact.context_count = 1,
        |fact| fact.source_receiver = Some(Ty::String),
    ];
    for mutate in mutations {
        let mut wrong = fact.clone();
        mutate(&mut wrong);
        assert_eq!(
            constructor_frame(kind.classifier(), Some(&parameters), 1, kind, &wrong),
            expected
        );
    }
}

#[test]
fn finally_preflight_finds_every_control_transfer_before_emission() {
    for transfer in [
        IrExpr::Return(None),
        IrExpr::Break {
            label: None,
            inline_return: false,
        },
        IrExpr::Continue {
            label: Some("outer".into()),
        },
    ] {
        let exprs = vec![
            IrExpr::UnitInstance,
            transfer,
            IrExpr::Block {
                stmts: vec![1],
                value: Some(0),
            },
        ];
        for roots in [[2, 0, 0], [0, 2, 0], [0, 0, 2]] {
            assert!(finally_has_transfer(&exprs, roots));
        }
        assert!(!finally_has_transfer(&exprs, [0]));
    }
}

#[test]
fn finally_input_requires_the_completion_proof_for_its_actual_use() {
    use krusty::ir::IrBottomValueCompletion;
    let mut ir = IrFile::default();
    let producer = ir.add_expr(IrExpr::Const(IrConst::Int(7)));
    ir.set_logical_type(producer, Ty::Int);
    let fallthrough = ir.add_expr(IrExpr::BottomValue {
        producer,
        completion: IrBottomValueCompletion::FallThroughWhenDiscarded,
    });
    ir.set_logical_type(fallthrough, Ty::Nothing);
    let diverging = ir.add_expr(IrExpr::BottomValue {
        producer,
        completion: IrBottomValueCompletion::Diverge,
    });
    ir.set_logical_type(diverging, Ty::Nothing);
    let declared = HashMap::default();
    assert_eq!(finally_input(&ir, &declared, fallthrough, false), Ok(true));
    assert_eq!(
        finally_input(&ir, &declared, fallthrough, true),
        Err("a `finally` region without a proven completion carrier".into())
    );
    assert_eq!(finally_input(&ir, &declared, diverging, true), Ok(true));
    assert_eq!(finally_input(&ir, &declared, producer, false), Ok(false));
    assert_eq!(finally_input(&ir, &declared, producer, true), Ok(false));
}

#[test]
fn a_loop_without_an_exit_proves_a_finally_input_diverges() {
    let mut ir = IrFile::default();
    let cond = ir.add_expr(IrExpr::Const(IrConst::Boolean(true)));
    let body = ir.add_expr(IrExpr::Block {
        stmts: Vec::new(),
        value: None,
    });
    let endless = ir.add_expr(IrExpr::While {
        cond,
        body,
        update: None,
        post_test: false,
        label: None,
        inline_return_frame: false,
    });
    let declared = HashMap::default();
    for discarded in [false, true] {
        assert_eq!(finally_input(&ir, &declared, endless, discarded), Ok(true));
    }
}
