//! kotlinc lowering shape for fun-interface constructor references (`::MyFunInterface`).
//!
//! kotlinc's `FunctionReferenceLowering` generates the reference carrier's `invoke` taking a single
//! parameter named `function`, assigns that checked parameter into an unnamed synthetic temporary
//! on the reference's source line, and passes that temporary to the `$sam$` wrapper constructor.

use krusty::ir::{ExprId, IrExpr, IrFile};
use krusty::types::Ty;

/// Fixed parameter name kotlinc assigns to a fun-interface constructor reference's `invoke`.
pub(super) const PARAMETER_NAME: &str = "function";

/// Spill parameter slot 1 (`function`) into an unnamed temporary at the start of `body` so the
/// store carries `line` and the `$sam$` wrapper construction reads the temporary with no extra
/// line-number entry.
pub(super) fn spill_function_argument(
    ir: &mut IrFile,
    body: ExprId,
    param_ty: Ty,
    line: Option<u32>,
) {
    let reads: Vec<ExprId> = krusty::ir::value_namespace_expressions(ir, body)
        .into_iter()
        .filter(|&id| matches!(ir.expr(id), IrExpr::GetValue(1)))
        .collect();
    if reads.is_empty() {
        return;
    }

    let slot = ir.next_value_slot();
    let read_param = ir.add_expr(IrExpr::GetValue(1));
    ir.set_logical_type(read_param, param_ty);
    if let Some(line) = line {
        ir.set_source_line(read_param, line);
    }
    let declaration = ir.add_expr(IrExpr::Variable {
        index: slot,
        ty: param_ty,
        init: Some(read_param),
        named: false,
    });
    for read in reads {
        ir.exprs[read as usize] = IrExpr::GetValue(slot);
        ir.take_source_line(read);
    }
    let IrExpr::Block { stmts, .. } = &mut ir.exprs[body as usize] else {
        unreachable!("fun-interface constructor adapter has a block body");
    };
    stmts.insert(0, declaration);
}

#[cfg(test)]
mod tests {
    use super::*;
    use krusty::ir::{
        Callee, IrClass, IrClassifierCallable, IrFunction, IrGeneratedParameterRole,
        IrParameterIdentity, IrParameterRole, IrSamPlacement,
    };
    use krusty::types::{type_name, Ty};

    #[test]
    fn spill_function_argument_introduces_unnamed_local_and_moves_line_to_init() {
        let mut ir = IrFile::default();
        let param_ty = Ty::fun(Vec::new(), Ty::Unit);
        let arg = ir.add_expr(IrExpr::GetValue(1));
        ir.set_source_line(arg, 6);
        let wrapped = ir.add_expr(IrExpr::New {
            internal: type_name("demo/DemoKt$sam$KRunnable$0"),
            args: vec![arg],
            ctor_params: None,
            declared_params: None,
            ctor_desc: None,
            external_target: None,
            defaults: Box::new([]),
            default_prefix_count: 0,
        });
        let ret = ir.add_expr(IrExpr::Return(Some(wrapped)));
        let body = ir.add_expr(IrExpr::Block {
            stmts: vec![ret],
            value: None,
        });

        spill_function_argument(&mut ir, body, param_ty, Some(6));

        let IrExpr::Block { stmts, .. } = &ir.exprs[body as usize] else {
            panic!("expected block body");
        };
        assert_eq!(stmts.len(), 2);
        let IrExpr::Variable {
            index,
            ty,
            init: Some(init),
            named,
        } = ir.exprs[stmts[0] as usize]
        else {
            panic!("expected spilled variable declaration");
        };
        assert!(!named);
        assert_eq!(ty, param_ty);
        assert_eq!(index, 2);
        assert!(matches!(ir.expr(init), IrExpr::GetValue(1)));
        assert_eq!(ir.source_line(init), Some(6));
        assert!(matches!(ir.expr(arg), IrExpr::GetValue(2)));
        assert_eq!(ir.source_line(arg), None);
    }

    #[test]
    fn spill_function_argument_skips_when_parameter_is_unread() {
        let mut ir = IrFile::default();
        let unit = ir.add_expr(IrExpr::UnitInstance);
        let ret = ir.add_expr(IrExpr::Return(Some(unit)));
        let body = ir.add_expr(IrExpr::Block {
            stmts: vec![ret],
            value: None,
        });

        spill_function_argument(&mut ir, body, Ty::fun(Vec::new(), Ty::Unit), Some(6));

        let IrExpr::Block { stmts, .. } = &ir.exprs[body as usize] else {
            panic!("expected block body");
        };
        assert_eq!(stmts, &[ret]);
    }

    #[test]
    fn realize_own_invoke_records_function_parameter_name_and_spills_argument() {
        let mut ir = IrFile::default();
        let fn_ty = Ty::fun(Vec::new(), Ty::Unit);
        let sam_ty = Ty::obj("demo/KRunnable");
        let invoke_ty = Ty::fun(vec![fn_ty], sam_ty);

        let arg = ir.add_expr(IrExpr::GetValue(0));
        let wrapped = ir.add_expr(IrExpr::Call {
            callee: Box::new(Callee::Static {
                owner: type_name("demo/SamWrapper"),
                name: "wrap".to_string(),
                descriptor: "()V".to_string(),
                inline: krusty::libraries::InlineKind::None,
            }),
            dispatch_receiver: None,
            args: vec![arg],
        });
        let ret = ir.add_expr(IrExpr::Return(Some(wrapped)));
        let body = ir.add_expr(IrExpr::Block {
            stmts: vec![ret],
            value: None,
        });
        let adapter = ir.add_fun(IrFunction {
            name: "adapter".to_string(),
            params: vec![fn_ty],
            ret: sam_ty,
            body: Some(body),
            is_static: true,
            dispatch_receiver: None,
            param_checks: vec![None],
        });
        let reference_expr = ir.add_expr(IrExpr::CallableReference(Box::new(
            krusty::ir::IrCallableReference {
                lifting: None,
                target: krusty::ir::IrCallableReferenceTarget::Classifier {
                    classifier: type_name("demo/KRunnable"),
                    operation: IrClassifierCallable::SamConstructor,
                },
                adapter,
                captures: Vec::new(),
                bound_contexts: 0,
                bound_receiver: None,
                function_type: invoke_ty,
                adapter_input_types: Vec::new().into(),
                declaration_parameters: Box::new([fn_ty]),
                declaration_result: sam_ty,
                declaration_suspend: false,
                adaptation: None,
                reflection_owner: None,
                reflective_classifiers: None,
            },
        )));
        ir.set_source_line(reference_expr, 8);

        let mut class = IrClass::synthetic(type_name("demo/DemoKt$kr$1"));
        class.func_ref = Some(krusty::ir::FuncRef {
            adapted: false,
            fun_interface_constructor: true,
            bound: false,
            bound_contexts: 0,
            field_capture_count: 0,
            capture_fields: Vec::new(),
            capture_parameters: Vec::new(),
            arity: 1,
            is_suspend: false,
            declaration_suspend: false,
            module_target: None,
            local_target: Some(adapter),
            owner_class: Some(type_name("demo/KRunnable")),
            fn_name: "<init>".to_string(),
            flags: 0,
            dispatch: krusty::ir::FrDispatch::Static,
            call_owner: None,
            call_name: "adapter".to_string(),
            reflection_name: None,
            reflection_receiver_parameter: false,
            reflection_target_ret_ty: Some(sam_ty),
            reflection_target_param_tys: Some(vec![fn_ty]),
            call_interface: false,
            param_tys: vec![fn_ty],
            ret_ty: sam_ty,
            target_param_tys: vec![fn_ty],
            target_ret_ty: sam_ty,
            unbox_params: vec![None],
            unbox_param_nullable: vec![false],
            box_ret: None,
            staticbound_recv_unbox: None,
            bound_context_unbox: Vec::new(),
            invoke: None,
            function_type: invoke_ty,
            reflection_signature: None,
            reflected: krusty::ir::ReflectedCallable::Source,
            reflected_function: None,
            invoke_renamed: false,
        });
        let class_id = ir.add_generated_class(class);

        let krusty::types::TyKind::Fun(signature) = invoke_ty.kind() else {
            unreachable!("invoke_ty is a function type");
        };
        let reference = match ir.expr(reference_expr) {
            IrExpr::CallableReference(reference) => reference.clone(),
            _ => unreachable!(),
        };
        let parameters = super::super::OwnInvokeParameters::new(&ir, &reference, signature)
            .expect("valid fun-interface constructor parameters");
        super::super::realize_own_invoke(
            &mut ir,
            reference_expr as usize,
            class_id,
            adapter,
            signature,
            parameters,
        );

        let identities = &ir
            .facts(adapter)
            .params
            .as_ref()
            .expect("adapter parameter identities")
            .identities;
        assert_eq!(
            identities.as_slice(),
            &[IrParameterIdentity {
                source_name: Some("function".to_string()),
                role: IrParameterRole::Generated(IrGeneratedParameterRole::ReferenceInvokeValue {
                    ordinal: 0,
                }),
                provenance: krusty::ir::IrParameterProvenance::CompilerGenerated,
            }]
        );
        let IrExpr::Block { stmts, .. } = &ir.exprs[body as usize] else {
            panic!("expected block body");
        };
        assert_eq!(stmts.len(), 2);
        let _ = IrSamPlacement::ThisFile;
    }
}
