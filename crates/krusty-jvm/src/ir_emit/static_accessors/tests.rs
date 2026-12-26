use super::body_exports_private_access;
use crate::ir_emit::invariant_tests::emit_for_test;
use crate::ir_emit::EmitRun;
use krusty::fx_hash::HashSet;
use krusty::ir::{
    Callee, ExprId, FnParamInfo, IrClass, IrConst, IrExpr, IrFile, IrFunction, IrFunctionPosition,
    IrParameterIdentity,
};
use krusty::jvm::classreader::{parse_class, read_method_code};
use krusty::types::{type_name, ClassifierDeclarationName, Ty, Visibility};

fn function(ir: &mut IrFile, name: &str, body: ExprId, default: ExprId) -> u32 {
    let id = ir.add_fun(IrFunction {
        name: name.to_owned(),
        params: vec![Ty::Int],
        ret: Ty::Int,
        body: Some(body),
        is_static: true,
        dispatch_receiver: None,
        param_checks: Vec::new(),
    });
    ir.facts_mut(id).params = Some(FnParamInfo::source_defaults(
        vec!["value".to_owned()],
        vec![Some(default)],
    ));
    id
}

#[test]
fn private_access_exports_cover_only_the_selected_function_roots() {
    let mut ir = IrFile::default();
    let local_body = ir.add_expr(IrExpr::Const(IrConst::Int(1)));
    let local_default = ir.add_expr(IrExpr::Const(IrConst::Int(2)));
    let exported_body = ir.add_expr(IrExpr::Const(IrConst::Int(3)));
    let exported_default = ir.add_expr(IrExpr::Const(IrConst::Int(4)));
    function(&mut ir, "local", local_body, local_default);
    let exported = function(&mut ir, "exported", exported_body, exported_default);
    let exporting = HashSet::from_iter([exported]);

    for root in [exported_body, exported_default] {
        assert!(body_exports_private_access(&ir, &exporting, root));
    }
    for root in [local_body, local_default] {
        assert!(!body_exports_private_access(&ir, &exporting, root));
    }
    assert!(!body_exports_private_access(
        &ir,
        &HashSet::default(),
        exported_body
    ));
}

#[test]
fn inline_published_default_bridges_follow_declared_methods_with_owner_debug_info() {
    let mut ir = IrFile::default();
    let receiver_val = ir.add_expr(IrExpr::GetValue(0));
    let foo_ret = ir.add_expr(IrExpr::Return(Some(receiver_val)));
    let default_str = ir.add_expr(IrExpr::Const(IrConst::String("K".into())));
    let foo = ir.add_fun(IrFunction {
        name: "foo".into(),
        params: vec![Ty::String, Ty::String],
        ret: Ty::String,
        body: Some(foo_ret),
        is_static: true,
        dispatch_receiver: None,
        param_checks: Vec::new(),
    });
    ir.extension_receiver_fns.insert(foo);
    ir.set_method_visibility(foo, Visibility::Private);
    let mut params = FnParamInfo::identities(vec![
        IrParameterIdentity::extension_receiver(),
        IrParameterIdentity::source("x"),
    ]);
    params.defaults = Some(vec![None, Some(default_str)]);
    ir.facts_mut(foo).params = Some(params);
    ir.facts_mut(foo).source_name = Some("foo".into());
    *ir.function_position_mut(foo) = IrFunctionPosition {
        decl_line: Some(2),
        signature_line: Some(2),
        close_line: Some(2),
        ..Default::default()
    };

    let arg0 = ir.add_expr(IrExpr::Const(IrConst::String("O".into())));
    let placeholder = ir.add_expr(IrExpr::Const(IrConst::Null));
    let mask = ir.add_expr(IrExpr::Const(IrConst::Int(1)));
    let marker = ir.add_expr(IrExpr::Const(IrConst::Null));
    let call_foo = ir.add_expr(IrExpr::Call {
        callee: Box::new(Callee::LocalDefault(foo)),
        dispatch_receiver: None,
        args: vec![arg0, placeholder, mask, marker],
    });
    ir.set_source_line(call_foo, 3);
    let bar_ret = ir.add_expr(IrExpr::Return(Some(call_foo)));
    let bar = ir.add_fun(IrFunction {
        name: "bar".into(),
        params: Vec::new(),
        ret: Ty::String,
        body: Some(bar_ret),
        is_static: true,
        dispatch_receiver: None,
        param_checks: Vec::new(),
    });
    ir.inline_fns.insert(bar);
    ir.set_method_visibility(bar, Visibility::Internal);
    *ir.function_position_mut(bar) = IrFunctionPosition {
        decl_line: Some(3),
        signature_line: Some(3),
        close_line: Some(3),
        ..Default::default()
    };

    let continuations = crate::suspend::ContinuationMetadataMap::default();
    let emit_time_machines = crate::suspend::EmitTimeMachines::default();
    let suspended_result_returns = crate::suspend::SuspendedResultReturns::default();
    let intrinsic_probe_continuations = crate::suspend::IntrinsicProbeContinuations::default();
    let bridge_adaptations = crate::bridge_adaptations::BridgeAdaptations::default();
    let function_argument_arrays =
        crate::function_argument_arrays::FunctionArgumentArrays::default();
    let override_results = crate::override_results::OverrideResults::default();
    let collection_method_entry_barriers =
        crate::collection_barriers::MethodEntryBarriers::default();
    let collection_members = crate::read_only_collection_stubs::CollectionMemberPlans::default();
    let property_realizations = crate::property_realizations::PropertyRealizations::default();
    let property_reference_realizations =
        crate::property_references::PropertyReferenceRealizations::default();
    let mut default_call_operands = crate::default_call_operands::DefaultCallOperands::default();
    default_call_operands.record(
        call_foo,
        vec![
            crate::default_call_operands::DefaultCallOperand::supplied(arg0),
            crate::default_call_operands::DefaultCallOperand::synthesized_default(placeholder, 1),
            crate::default_call_operands::DefaultCallOperand::synthesized_abi(mask),
            crate::default_call_operands::DefaultCallOperand::synthesized_abi(marker),
        ],
    );
    let sam_wrapper_realizations = crate::sam_wrappers::SamWrapperRealizations::default();
    let local_delegate_access = crate::local_delegate_accessors::HelperAccess::default();
    let super_accessors = crate::module_calls::SuperAccessors::default();
    let dependency_callables = krusty::backend::CheckedBackendCallables::default();

    let generated_members = crate::generated_members::GeneratedMembers::default();
    let signature_symbols = crate::ir_emit::metadata_name_tests::DeclarationNames(&ir);
    let access_plan = crate::ir_emit::AccessPlan::compute(
        &ir,
        "DefaultBridgeFacadeKt",
        Default::default(),
        &crate::ir_emit::AccessPlanFacts {
            signature_symbols: &signature_symbols,
            property_realizations: &property_realizations,
            property_reference_realizations: &property_reference_realizations,
            local_delegate_access: &local_delegate_access,
            generated_members: &generated_members,
        },
    )
    .unwrap();
    let run = EmitRun::default();
    let classes = crate::ir_emit::emit_all_with_checked_classifiers(
        &ir,
        (type_name("DefaultBridgeFacadeKt"), "DefaultBridgeFacadeKt"),
        &crate::ir_emit::invariant_tests::NoBodies,
        crate::ir_emit::checked_facts::CheckedEmitFacts {
            metadata: crate::ir_emit::checked_facts::EmitMetadata {
                facade: None,
                continuations: &continuations,
                emit_time_machines: &emit_time_machines,
                suspended_result_returns: &suspended_result_returns,
                intrinsic_probe_continuations: &intrinsic_probe_continuations,
                bridge_adaptations: &bridge_adaptations,
                function_argument_arrays: &function_argument_arrays,
                override_results: &override_results,
                collection_method_entry_barriers: &collection_method_entry_barriers,
                collection_members: &collection_members,
            },
            signature_symbols: &signature_symbols,
            source_member_annotations: &Default::default(),
            dependency_callables: &dependency_callables,
            property_realizations: &property_realizations,
            super_accessors: &super_accessors,
            property_reference_realizations: &property_reference_realizations,
            default_call_operands: &default_call_operands,
            generated_members: &generated_members,
            access_plan: &access_plan,
            sam_wrapper_realizations: &sam_wrapper_realizations,
            local_delegate_access: &local_delegate_access,
        },
        &crate::ir_emit::EmitOptions::default(),
        &run,
    )
    .unwrap_or_else(|| panic!("emitted classes: {:?}", run.emit_error()));
    let bytes = &classes
        .iter()
        .find(|(name, _)| name == "DefaultBridgeFacadeKt")
        .expect("facade class")
        .1;
    let info = parse_class(bytes).expect("readable facade class");
    let method_names: Vec<&str> = info.methods.iter().map(|m| m.name.as_str()).collect();
    assert_eq!(
        method_names,
        ["foo", "foo$default", "bar", "access$foo$default"]
    );

    let desc = "(Ljava/lang/String;Ljava/lang/String;ILjava/lang/Object;)Ljava/lang/String;";
    let code = read_method_code(bytes, "access$foo$default", desc).expect("accessor code");
    assert_eq!(code.lines, vec![(4, 1)]);
    let locals: Vec<(&str, &str, u16)> = code
        .locals
        .iter()
        .map(|l| (l.name.as_str(), l.descriptor.as_str(), l.slot))
        .collect();
    assert_eq!(
        locals,
        [
            ("$receiver", "Ljava/lang/String;", 0),
            ("x", "Ljava/lang/String;", 1),
            ("$mask0", "I", 2),
            ("$handler", "Ljava/lang/Object;", 3),
        ]
    );
}

#[test]
fn inline_member_default_call_emits_only_default_accessor_not_plain_member_bridge() {
    let mut ir = IrFile::default();
    let owner = type_name("fixture/Box");
    let mut class = IrClass::synthetic(owner);
    class.decl_line = 2;
    class.declaration_name = Some(ClassifierDeclarationName::TopLevel {
        package: type_name("fixture"),
        name: "Box".into(),
    });
    let class_id = ir.classes.len() as u32;

    let arg_val = ir.add_expr(IrExpr::GetValue(1));
    let foo_ret = ir.add_expr(IrExpr::Return(Some(arg_val)));
    let default_val = ir.add_expr(IrExpr::Const(IrConst::String("OK".into())));
    let foo = ir.add_fun(IrFunction {
        name: "foo".into(),
        params: vec![Ty::String],
        ret: Ty::String,
        body: Some(foo_ret),
        is_static: false,
        dispatch_receiver: Some(owner),
        param_checks: Vec::new(),
    });
    ir.set_method_visibility(foo, Visibility::Private);
    ir.facts_mut(foo).params = Some(FnParamInfo::source_defaults(
        vec!["x".into()],
        vec![Some(default_val)],
    ));
    *ir.function_position_mut(foo) = IrFunctionPosition {
        decl_line: Some(3),
        signature_line: Some(3),
        close_line: Some(3),
        ..Default::default()
    };

    let this_recv = ir.add_expr(IrExpr::GetValue(0));
    let call_foo = ir.add_expr(IrExpr::MethodCall {
        receiver: this_recv,
        class: class_id,
        index: 0,
        args: vec![None],
        type_arguments: Box::default(),
    });
    ir.set_source_line(call_foo, 4);
    let bar_ret = ir.add_expr(IrExpr::Return(Some(call_foo)));
    let bar = ir.add_fun(IrFunction {
        name: "bar".into(),
        params: Vec::new(),
        ret: Ty::String,
        body: Some(bar_ret),
        is_static: false,
        dispatch_receiver: Some(owner),
        param_checks: Vec::new(),
    });
    ir.inline_fns.insert(bar);
    ir.set_method_visibility(bar, Visibility::Internal);
    *ir.function_position_mut(bar) = IrFunctionPosition {
        decl_line: Some(4),
        signature_line: Some(4),
        close_line: Some(4),
        ..Default::default()
    };

    class.methods = vec![foo, bar];
    ir.add_class(class);
    krusty::metadata::class_declarations::record_all(&mut ir);

    let run = EmitRun::default();
    let classes = emit_for_test(&ir, "FixtureKt", &run)
        .unwrap_or_else(|| panic!("emitted classes: {:?}", run.emit_error()));
    let bytes = &classes
        .iter()
        .find(|(name, _)| name == "fixture/Box")
        .expect("class fixture/Box")
        .1;
    let info = parse_class(bytes).expect("readable Box class");
    let method_names: Vec<&str> = info.methods.iter().map(|m| m.name.as_str()).collect();
    assert_eq!(
        method_names,
        ["<init>", "foo", "foo$default", "bar", "access$foo$default"]
    );
    assert!(!method_names.contains(&"access$foo"));

    let desc = "(Lfixture/Box;Ljava/lang/String;ILjava/lang/Object;)Ljava/lang/String;";
    let code = read_method_code(bytes, "access$foo$default", desc).expect("accessor code");
    assert_eq!(code.lines, vec![(4, 2)]);
    let locals: Vec<(&str, &str, u16)> = code
        .locals
        .iter()
        .map(|l| (l.name.as_str(), l.descriptor.as_str(), l.slot))
        .collect();
    assert_eq!(
        locals,
        [
            ("$this", "Lfixture/Box;", 0),
            ("x", "Ljava/lang/String;", 1),
            ("$mask0", "I", 2),
            ("$handler", "Ljava/lang/Object;", 3),
        ]
    );
}
