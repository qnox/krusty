//! Unit tests of the lowering decisions that need no emitted module.

use super::*;

#[test]
fn module_default_decline_renders_the_complete_checked_call() {
    let target = krusty::fir::CallableId::from_raw(17);
    let provider =
        krusty::fir::ResolvedFunctionOverrideTarget::Module(krusty::fir::CallableId::from_raw(23));
    let callee = Callee::ModuleWithDefaults {
        target,
        default_provider: provider,
        name: "lookup".into(),
        params: vec![Ty::String, Ty::Int],
        ret: Ty::String,
        defaults: vec![1].into_boxed_slice(),
        dispatch_receiver_ty: Some(Ty::obj("sample/Owner")),
        extension_receiver_parameter: None,
    };
    let expected = format!(
        "the checked same-module call `lookup` (target {target:?}, default provider {provider:?}, dispatch receiver {:?}, extension receiver parameter None, parameters {:?}, result {:?}, omitted ordinals [1])",
        Some(Ty::obj("sample/Owner")),
        [Ty::String, Ty::Int],
        Ty::String,
    );
    assert_eq!(callee_kind(&callee), expected);
}

/// Lower one file with no interface or dependency classifier declarations.
pub(super) fn lower_alone(
    ir: &IrFile,
    properties: &RealizedProperties,
    started: &mut super::super::Started,
) -> Result<LoweredFile, Unsupported> {
    let module_facts = krusty::backend::BackendModuleFacts::from_classifiers([], [])
        .expect("empty classifier facts");
    let classifiers = krusty::backend::CheckedBackendClassifiers::new(
        &module_facts,
        &krusty::libraries::EmptySymbolSource,
    );
    lower_with_classifiers(ir, properties, started, &module_facts, &classifiers)
}

pub(super) fn lower_with_classifiers(
    ir: &IrFile,
    properties: &RealizedProperties,
    started: &mut super::super::Started,
    module_facts: &krusty::backend::BackendModuleFacts,
    classifiers: &dyn krusty::backend::BackendClassifierSource,
) -> Result<LoweredFile, Unsupported> {
    let input = FileInput {
        module_facts,
        array_range_checks: super::super::super::array_access::default_range_checks(
            ir.reference.release(),
        ),
        classifiers,
        ir,
        properties,
        callables: &CheckedBackendCallables::default(),
        dependency_exports: &DependencyExportSignatures::default(),
        module_name: "main",
        program_module_name: "main",
        plan: &ModuleSlotPlan::empty(),
        initialization: FileInitialization::Eager,
    };
    let planned = plan_file(
        &input,
        ModuleState {
            module: &mut started.module,
            runtime: &mut started.runtime,
            callables: &mut started.callables,
            properties: &mut started.properties,
            classes: &mut started.classes,
            tables: &mut started.tables,
        },
    )?;
    lower_file(
        input,
        planned,
        ModuleState {
            module: &mut started.module,
            runtime: &mut started.runtime,
            callables: &mut started.callables,
            properties: &mut started.properties,
            classes: &mut started.classes,
            tables: &mut started.tables,
        },
    )
}

fn lower_unit_operand(
    target: crate::target::WasmTarget,
    diverges: bool,
) -> Result<(), Unsupported> {
    let mut ir = IrFile::default();
    let seven = ir.add_expr(IrExpr::Const(IrConst::Int(7)));
    ir.set_logical_type(seven, Ty::Int);
    let statement = if diverges {
        ir.add_expr(IrExpr::Return(Some(seven)))
    } else {
        ir.add_expr(IrExpr::UnitInstance)
    };
    ir.set_logical_type(statement, if diverges { Ty::Nothing } else { Ty::Unit });
    let operand = ir.add_expr(IrExpr::Block {
        stmts: vec![statement],
        value: None,
    });
    ir.set_logical_type(operand, Ty::Unit);
    let returned = ir.add_expr(IrExpr::Return(Some(operand)));
    let body = ir.add_expr(IrExpr::Block {
        stmts: vec![returned],
        value: None,
    });
    ir.add_fun(krusty::ir::IrFunction {
        name: "nestedReturn".to_owned(),
        params: Vec::new(),
        ret: Ty::Int,
        body: Some(body),
        is_static: true,
        dispatch_receiver: None,
        param_checks: Vec::new(),
    });
    let mut started = super::super::Started::new(
        target,
        crate::codegen::library_behavior::of(krusty::kotlin_version::ReferenceProfile::default()),
    );
    let properties = krusty::backend::local_properties::realize(&mut ir).unwrap();
    lower_alone(&ir, &properties, &mut started).map(|_| ())
}

#[test]
fn only_a_proven_nonreturning_unit_operand_can_satisfy_a_value_use() {
    for target in crate::target::WasmTarget::ALL {
        assert_eq!(lower_unit_operand(target, true), Ok(()));
        assert_eq!(
            lower_unit_operand(target, false),
            Err("a `Unit` value where a value is expected".to_owned())
        );
    }
}

#[test]
fn an_untyped_call_uses_only_its_published_declared_result() {
    let mut ir = IrFile::default();
    let formal = Ty::ty_param("declaration-owned-T", Ty::nullable(Ty::obj("kotlin/Any")));
    let function = ir.add_fun(krusty::ir::IrFunction {
        name: "sample".to_owned(),
        params: Vec::new(),
        ret: formal,
        param_checks: Vec::new(),
        body: None,
        is_static: true,
        dispatch_receiver: None,
    });
    let call = ir.add_expr(IrExpr::Call {
        callee: Box::new(Callee::local(function)),
        dispatch_receiver: None,
        args: Vec::new(),
    });
    let coercion = ir.add_expr(IrExpr::type_op(
        krusty::ir::IrTypeOp::ImplicitCoercion,
        call,
        Ty::String,
    ));
    ir.call_declared_ret.insert(call, formal);
    ir.set_logical_type(coercion, Ty::String);
    assert_eq!(ir.checked_type(call), None);
    assert_eq!(
        expression_type(&ir, &HashMap::default(), call),
        Ok(Some(formal))
    );
    assert_eq!(
        expression_type(&ir, &HashMap::default(), coercion),
        Ok(Some(Ty::String))
    );

    ir.call_declared_ret.remove(&call);
    assert_eq!(
        expression_type(&ir, &HashMap::default(), call),
        Err("the expression `Call` without a checked type".to_owned())
    );
}

#[test]
fn a_checked_call_keeps_its_checked_type_over_declared_provenance() {
    let mut ir = IrFile::default();
    let declared = Ty::nullable(Ty::obj("kotlin/Any"));
    let function = ir.add_fun(krusty::ir::IrFunction {
        name: "sample".to_owned(),
        params: Vec::new(),
        ret: declared,
        param_checks: Vec::new(),
        body: None,
        is_static: true,
        dispatch_receiver: None,
    });
    let call = ir.add_expr(IrExpr::Call {
        callee: Box::new(Callee::local(function)),
        dispatch_receiver: None,
        args: Vec::new(),
    });
    ir.call_declared_ret.insert(call, declared);
    ir.set_logical_type(call, Ty::String);
    assert_eq!(
        expression_type(&ir, &HashMap::default(), call),
        Ok(Some(Ty::String))
    );
}

#[test]
fn an_untyped_sequencing_block_retains_its_final_child_type() {
    let mut ir = IrFile::default();
    let value = ir.add_expr(IrExpr::GetValue(7));
    let inner = ir.add_expr(IrExpr::Block {
        stmts: Vec::new(),
        value: Some(value),
    });
    let outer = ir.add_expr(IrExpr::Block {
        stmts: Vec::new(),
        value: Some(inner),
    });
    let declared = HashMap::from_iter([(7, Ty::Float)]);

    assert_eq!(expression_type(&ir, &declared, outer), Ok(Some(Ty::Float)));
}

#[test]
fn a_block_checked_at_a_narrower_type_keeps_that_checked_type() {
    let mut ir = IrFile::default();
    let value = ir.add_expr(IrExpr::GetValue(7));
    let block = ir.add_expr(IrExpr::Block {
        stmts: Vec::new(),
        value: Some(value),
    });
    ir.set_logical_type(block, Ty::Byte);
    let declared = HashMap::from_iter([(7, Ty::Int)]);

    assert_eq!(expression_type(&ir, &declared, block), Ok(Some(Ty::Byte)));
}
