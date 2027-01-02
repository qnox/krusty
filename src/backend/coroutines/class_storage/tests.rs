use super::*;

fn runtime() -> crate::ir::IrCoroutineRuntime {
    use crate::fir::{ExternalCallableId, ExternalPropertyId};

    crate::ir::IrCoroutineRuntime {
        suspended: ExternalPropertyId::from_raw(0),
        throw_on_failure: ExternalCallableId::from_raw(0),
        throw_on_failure_receiver: Ty::obj_args_name(
            crate::types::type_name("kotlin/Result"),
            &[Ty::nullable(Ty::obj_name(crate::types::wk::any()))],
        ),
        create_failure: ExternalCallableId::from_raw(3),
        result_constructor: ExternalCallableId::from_raw(4),
        result_value: ExternalPropertyId::from_raw(2),
        resume_with: ExternalCallableId::from_raw(1),
        resume_with_declared_parameter: Ty::Unit,
        resume_with_declared_result: Ty::Unit,
        context: ExternalPropertyId::from_raw(1),
        context_getter: ExternalCallableId::from_raw(2),
        context_ty: Ty::obj_name(crate::types::wk::any()),
        context_receiver_ty: Ty::obj_name(crate::types::wk::any()),
        base: None,
    }
}

#[test]
fn suspend_function_value_keeps_source_result_and_gets_one_machine_continuation() {
    let class_name = crate::types::type_name("machine/GeneratedContinuation");
    let class_ty = Ty::obj_name(class_name);
    let mut ir = IrFile::default();
    let class = ir.add_class(crate::ir::IrClass::synthetic(class_name));

    for result in [
        Ty::String,
        Ty::ty_param("T", Ty::nullable(Ty::obj_name(crate::types::wk::any()))),
    ] {
        let function = ir.add_expr(IrExpr::GetValue(1));
        let argument = ir.add_expr(IrExpr::GetValue(2));
        let source = ir.add_expr(IrExpr::InvokeFunction {
            func: function,
            args: vec![argument],
            params: vec![Ty::Int],
            ret: result,
            owner: None,

            stray_argument_end: false,
        });
        ir.suspend_calls.insert(source, result);
        let fields = ContinuationFields {
            class,
            machine_ty: class_ty,
            label: 0,
            result: 1,
            runtime: runtime(),
            suspend_functions: HashSet::default(),
        };

        let lowered = fields
            .call_with_continuation(&mut ir, source)
            .expect("a selected function-value suspension has a CPS call shape");
        let IrExpr::InvokeFunction {
            args, params, ret, ..
        } = ir.expr(lowered)
        else {
            panic!("a CPS function-value call remains an invocation")
        };
        assert_eq!(args.len(), 2);
        let continuation = continuation_passing(result).0;
        assert_eq!(params, &[Ty::Int, continuation]);
        assert!(matches!(ir.expr(args[1]), IrExpr::GetValue(0)));
        assert_eq!(ir.checked_type(args[1]), Some(continuation));
        assert_eq!(*ret, Ty::nullable(Ty::obj_name(crate::types::wk::any())));
        assert_eq!(ir.suspend_calls.get(&lowered), Some(&result));
        assert_eq!(ir.call_declared_ret.get(&lowered), Some(ret));

        // Relocation leaves the source node's operands and semantic result untouched.
        let IrExpr::InvokeFunction {
            args, params, ret, ..
        } = ir.expr(source)
        else {
            unreachable!("the source expression remains an invocation")
        };
        assert_eq!(args.len(), 1);
        assert_eq!(params, &[Ty::Int]);
        assert_eq!(*ret, result);
        assert!(!ir.suspend_calls.contains_key(&source));
    }
}

#[test]
fn shared_capture_field_alias_remains_a_holder_in_the_resumed_frame() {
    let owner = crate::types::type_name("fixture/Owner");
    let machine = crate::types::type_name("fixture/Machine");
    let mut ir = IrFile::default();
    let owner_class = ir.add_class(crate::ir::IrClass::synthetic(owner));
    ir.classes[owner_class as usize]
        .fields
        .push(IrField::new("capture".to_owned(), Ty::Int));
    ir.shared_class_capture_fields
        .insert((owner_class, 0), Ty::Int);
    let machine_class = ir.add_class(crate::ir::IrClass::synthetic(machine));

    let receiver = ir.add_expr(IrExpr::GetValue(0));
    let capture = ir.add_expr(IrExpr::GetField {
        receiver,
        class: owner_class,
        index: 0,
    });
    let alias = ir.add_expr(IrExpr::Variable {
        index: 1,
        ty: Ty::Int,
        init: Some(capture),
        named: false,
    });
    let holder = ir.add_expr(IrExpr::GetValue(1));
    let read = ir.add_expr(IrExpr::RefGet {
        holder,
        elem: Ty::Int,
    });
    let body = ir.add_expr(IrExpr::Block {
        stmts: vec![alias],
        value: Some(read),
    });
    let function = ir.add_fun(crate::ir::IrFunction {
        name: "update".to_owned(),
        params: vec![Ty::obj_name(owner)],
        ret: Ty::Int,
        body: Some(body),
        is_static: true,
        dispatch_receiver: None,
        param_checks: Vec::new(),
    });

    let frame = plan_frame_values(&mut ir, function, body, machine_class);
    let field = frame.slots[&1];
    assert_eq!(
        ir.shared_class_capture_fields.get(&(machine_class, field)),
        Some(&Ty::Int)
    );
    realize_frame_values(&mut ir, &frame, machine_class, Ty::obj_name(machine));

    let IrExpr::Block { stmts, value: None } = ir.expr(alias) else {
        panic!("initializing the alias stores the original holder");
    };
    let [store] = stmts.as_slice() else {
        panic!("an alias initializer is evaluated once");
    };
    assert!(matches!(
        ir.expr(*store),
        IrExpr::SetField { class, index, value, .. }
            if (*class, *index, *value) == (machine_class, field, capture)
    ));
    assert!(matches!(
        ir.expr(holder),
        IrExpr::GetField { class, index, .. } if (*class, *index) == (machine_class, field)
    ));
}

/// `super.collect(collector)` of a dependency's suspend member takes the continuation like a
/// call of it through its receiver does: one more parameter and an `Any?` result.
#[test]
fn a_super_call_of_a_suspend_member_gets_the_machine_continuation() {
    let class_name = crate::types::type_name("machine/GeneratedContinuation");
    let class_ty = Ty::obj_name(class_name);
    let mut ir = IrFile::default();
    let class = ir.add_class(crate::ir::IrClass::synthetic(class_name));
    let receiver = ir.add_expr(IrExpr::GetValue(1));
    let source = ir.add_expr(IrExpr::Call {
        callee: Box::new(crate::ir::Callee::Super {
            qualifier: crate::types::type_name("lib/Base"),
            owner: crate::types::type_name("lib/Base"),
            dispatch_owner: crate::types::type_name("lib/Derived"),
            enclosing_dispatch: false,
            kind: crate::ir::IrSuperCallKind::Function,
            name: "collect".to_string(),
            params: vec![Ty::Int],
            ret: Ty::Unit,
            interface: false,
            realization: crate::libraries::MemberRealization::Dispatch,
            descriptor: String::new(),
            declaration: None,
            delegated_results: None,
            defaults: Vec::new(),
            source_member: None,
        }),
        dispatch_receiver: Some(receiver),
        args: Vec::new(),
    });
    ir.suspend_calls.insert(source, Ty::Unit);
    let fields = ContinuationFields {
        class,
        machine_ty: class_ty,
        label: 0,
        result: 1,
        runtime: runtime(),
        suspend_functions: HashSet::default(),
    };

    let lowered = fields
        .call_with_continuation(&mut ir, source)
        .expect("a super call of a suspend member has a CPS call shape");

    let IrExpr::Call { callee, args, .. } = ir.expr(lowered) else {
        panic!("a CPS super call remains a call");
    };
    let crate::ir::Callee::Super { params, ret, .. } = &**callee else {
        panic!("the callee stays a super call");
    };
    let continuation = continuation_passing(Ty::Unit).0;
    assert_eq!(params, &[Ty::Int, continuation]);
    assert_eq!(*ret, Ty::nullable(Ty::obj_name(crate::types::wk::any())));
    assert_eq!(args.len(), 1);
    assert!(matches!(ir.expr(args[0]), IrExpr::GetValue(0)));
    let Some(crate::ir::Callee::Super { params, ret, .. }) =
        ir.suspend_call_declarations.get(&lowered)
    else {
        panic!("the source frame of a CPS super call is recorded beside it");
    };
    assert_eq!(params, &[Ty::Int]);
    assert_eq!(*ret, Ty::Unit);
}
