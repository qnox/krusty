use super::test_support::blank_class;
use super::*;
use crate::libraries::InlineKind;

#[test]
fn external_callable_reference_target_keeps_only_provider_identity() {
    let declaration = crate::fir::ExternalCallableId::from_raw(37);
    let target = IrCallableReferenceTarget::External {
        declaration,
        receiver: None,
    };

    let IrCallableReferenceTarget::External { declaration, .. } = target else {
        panic!("dependency reference must remain an opaque external target");
    };
    assert_eq!(declaration.raw(), 37);
}

#[test]
fn build_trivial_function_ir() {
    // Model `fun answer(): Int = 42` in the IR by hand (lowering comes in a later phase).
    let mut f = IrFile::default();
    let lit = f.add_expr(IrExpr::Const(IrConst::Int(42)));
    let ret = f.add_expr(IrExpr::Return(Some(lit)));
    let body = f.add_expr(IrExpr::Block {
        stmts: vec![ret],
        value: None,
    });
    let fun = f.add_fun(IrFunction {
        name: "answer".to_string(),
        params: vec![],
        ret: Ty::obj("kotlin/Int"),
        body: Some(body),
        is_static: true,
        dispatch_receiver: None,
        param_checks: Vec::new(),
    });
    assert_eq!(f.functions[fun as usize].name, "answer");
    // The return type is a Kotlin FqName, not a JVM descriptor — the backend maps it.
    match f.functions[fun as usize].ret.obj_internal() {
        Some(fq) => assert_eq!(fq, "kotlin/Int"),
        None => panic!("expected class type"),
    }
    assert!(matches!(f.expr(body), IrExpr::Block { .. }));
}

#[test]
fn expression_dag_clone_preserves_checked_return_depth() {
    let mut file = IrFile::default();
    let value = file.add_expr(IrExpr::Const(IrConst::Int(1)));
    let returned = file.add_expr(IrExpr::Return(Some(value)));
    file.checked_return_depths.insert(returned, 2);

    let (copy, identities) = clone_expression_dag(&mut file, returned);

    assert_ne!(copy, returned);
    assert_eq!(identities.get(&returned), Some(&copy));
    assert_eq!(file.checked_return_depths.get(&returned), Some(&2));
    assert_eq!(file.checked_return_depths.get(&copy), Some(&2));
}

#[test]
fn expression_dag_clone_preserves_short_circuit_operator() {
    let mut file = IrFile::default();
    let left = file.add_expr(IrExpr::GetValue(0));
    let right = file.add_expr(IrExpr::GetValue(1));
    let false_value = file.add_expr(IrExpr::Const(IrConst::Boolean(false)));
    let short_circuit = file.add_expr(IrExpr::When {
        branches: vec![(Some(left), right), (None, false_value)],
        origin: crate::ir::IrWhenOrigin::Synthesized,
    });
    file.short_circuits
        .insert(short_circuit, IrShortCircuitKind::And);

    let (copy, identities) = clone_expression_dag(&mut file, short_circuit);

    assert_ne!(copy, short_circuit);
    assert_eq!(identities.get(&short_circuit), Some(&copy));
    assert_eq!(
        file.short_circuits.get(&short_circuit),
        Some(&IrShortCircuitKind::And)
    );
    assert_eq!(
        file.short_circuits.get(&copy),
        Some(&IrShortCircuitKind::And)
    );
}

#[test]
fn expression_dag_clone_preserves_source_when_origin() {
    let mut file = IrFile::default();
    let condition = file.add_expr(IrExpr::GetValue(0));
    let one = file.add_expr(IrExpr::Const(IrConst::Int(1)));
    let two = file.add_expr(IrExpr::Const(IrConst::Int(2)));
    let when = file.add_expr(IrExpr::When {
        branches: vec![(Some(condition), one), (None, two)],
        origin: crate::ir::IrWhenOrigin::Synthesized,
    });
    file.whens.source_lines.insert(when, 7);
    file.whens.elvises.insert(when, 3);

    let (copy, _) = clone_expression_dag(&mut file, when);

    assert_ne!(copy, when);
    assert_eq!(file.whens.source_lines.get(&when), Some(&7));
    assert_eq!(file.whens.source_lines.get(&copy), Some(&7));
    assert_eq!(file.whens.elvises.get(&copy), Some(&3));
}

#[test]
fn expr_diverges_by_handles_branches_and_custom_leaves() {
    let mut f = IrFile::default();
    let condition = f.add_expr(IrExpr::Const(IrConst::Boolean(true)));
    let first = f.add_expr(IrExpr::Return(None));
    let second = f.add_expr(IrExpr::Throw { operand: condition });
    let exhaustive = f.add_expr(IrExpr::When {
        branches: vec![(Some(condition), first), (None, second)],
        origin: crate::ir::IrWhenOrigin::Synthesized,
    });
    let non_exhaustive = f.add_expr(IrExpr::When {
        branches: vec![(Some(condition), first)],
        origin: crate::ir::IrWhenOrigin::Synthesized,
    });
    let custom_leaf = f.add_expr(IrExpr::Const(IrConst::Int(1)));
    let unreachable_value = f.add_expr(IrExpr::Const(IrConst::Int(2)));
    let divergent_value_block = f.add_expr(IrExpr::Block {
        stmts: vec![second],
        value: Some(unreachable_value),
    });
    let coerced_divergent_block = f.add_expr(IrExpr::type_op(
        IrTypeOp::ImplicitCoercion,
        divergent_value_block,
        Ty::Nothing,
    ));

    assert!(f.expr_diverges_by(exhaustive, &|_, _| false));
    assert!(!f.expr_diverges_by(non_exhaustive, &|_, _| false));
    assert!(f.expr_diverges_by(custom_leaf, &|id, _| id == custom_leaf));
    assert!(f.expr_diverges_by(divergent_value_block, &|_, _| false));
    assert!(f.expr_diverges_by(coerced_divergent_block, &|_, _| false));
}

#[test]
fn zero_for_value_type_tracks_semantic_identity() {
    assert_eq!(
        IrConst::zero_for_value_type(Ty::Boolean),
        IrConst::Boolean(false)
    );
    assert_eq!(IrConst::zero_for_value_type(Ty::Int), IrConst::Int(0));
    assert_eq!(
        IrConst::zero_for_value_type(Ty::obj("kotlin/Int")),
        IrConst::Int(0)
    );
    assert_eq!(IrConst::zero_for_value_type(Ty::UByte), IrConst::UByte(0));
    assert_eq!(IrConst::zero_for_value_type(Ty::UShort), IrConst::UShort(0));
    assert_eq!(IrConst::zero_for_value_type(Ty::UInt), IrConst::UInt(0));
    assert_eq!(IrConst::zero_for_value_type(Ty::ULong), IrConst::ULong(0));
    assert_eq!(IrConst::zero_for_value_type(Ty::String), IrConst::Null);
}

#[test]
fn shift_value_indices_shifts_lambda_captures_not_inline_body() {
    // A `Lambda` whose CAPTURE references the enclosing slot 1 and whose `inline_body` references the
    // lambda's OWN slot 1. Shifting the enclosing scope (threshold 1, +2) must shift the capture
    // (1 → 3) but leave the lambda-internal `inline_body` reference (1) untouched.
    let mut f = IrFile::default();
    let cap = f.add_expr(IrExpr::GetValue(1)); // capture of enclosing value 1
    let inner = f.add_expr(IrExpr::GetValue(1)); // the lambda's OWN value 1
    let lam = f.add_expr(IrExpr::Lambda {
        impl_fn: 0,
        arity: 0,
        captures: vec![cap],
        sam: None,
        inline_body: Some(inner),
    });
    let outer = f.add_expr(IrExpr::GetValue(1)); // an enclosing value 1, sibling of the lambda
    let start = f.add_expr(IrExpr::Const(IrConst::Int(0)));
    let end = f.add_expr(IrExpr::Const(IrConst::Int(1)));
    let range = f.add_expr(IrExpr::Checked(Box::new(IrCheckedOperation::RangeLoop {
        variable: 1,
        variable_name: Some("item".into()),
        destructuring_container: false,
        variable_ty: Ty::Int,
        counter: Ty::Int,
        source: crate::ir::IrProgressionSource::Literal {
            operation: crate::fir::FirRangeOperation::Through,
            start,
            end,
        },
        unsigned_compare: None,
        body: outer,
        label: String::new(),
        with_index: None,
    })));
    let block = f.add_expr(IrExpr::Block {
        stmts: vec![lam, range],
        value: None,
    });
    shift_value_indices(&mut f, block, 1, 2);
    assert!(
        matches!(f.exprs[cap as usize], IrExpr::GetValue(3)),
        "capture must shift 1 -> 3"
    );
    assert!(
        matches!(f.exprs[outer as usize], IrExpr::GetValue(3)),
        "enclosing ref must shift 1 -> 3"
    );
    assert!(
        matches!(f.exprs[inner as usize], IrExpr::GetValue(1)),
        "lambda-internal inline_body ref must NOT shift"
    );
    assert!(
        matches!(
            f.exprs[range as usize],
            IrExpr::Checked(ref checked_op) if matches!(&**checked_op, IrCheckedOperation::RangeLoop { variable: 3, .. })
        ),
        "a checked range loop's binding must shift with its uses"
    );
}

#[test]
fn shift_value_indices_rewrites_shared_children_once() {
    let mut f = IrFile::default();
    let shared = f.add_expr(IrExpr::GetValue(1));
    let block = f.add_expr(IrExpr::Block {
        stmts: vec![shared],
        value: Some(shared),
    });

    shift_value_indices(&mut f, block, 1, 1);

    assert!(matches!(f.expr(shared), IrExpr::GetValue(2)));
}

#[test]
fn ir_field_new_uses_kotlin_defaults() {
    let f = IrField::new("x".to_string(), Ty::Int);
    assert_eq!(f.name, "x");
    assert_eq!(f.ty, Ty::Int);
    assert_eq!(f.type_param, None);
    assert_eq!(f.default, None);
    // Kotlin default: private backing field, not known-final, not lateinit.
    assert!(f.is_private());
    assert!(!f.is_final());
    assert!(!f.is_lateinit());
}

#[test]
fn arena_builders_append_and_index() {
    let mut f = IrFile::default();
    let a = f.add_expr(IrExpr::Const(IrConst::Int(1)));
    let b = f.add_expr(IrExpr::Const(IrConst::Int(2)));
    assert_eq!(a, 0);
    assert_eq!(b, 1);
    assert!(matches!(f.expr(a), IrExpr::Const(IrConst::Int(1))));

    let fid = f.add_fun(IrFunction {
        name: "g".to_string(),
        params: vec![],
        ret: Ty::Unit,
        body: None,
        is_static: true,
        dispatch_receiver: None,
        param_checks: Vec::new(),
    });
    assert_eq!(fid, 0);
    let cid = f.add_class(IrClass {
        fq_name: "demo/C".into(),
        ..blank_class("demo/C")
    });
    assert_eq!(cid, 0);
    assert!(f.classes[cid as usize].fq_name_matches("demo/C"));
}

#[test]
fn for_each_child_visits_every_direct_operand() {
    let mut f = IrFile::default();
    let lhs = f.add_expr(IrExpr::Const(IrConst::Int(1)));
    let rhs = f.add_expr(IrExpr::Const(IrConst::Int(2)));
    let bin = f.add_expr(IrExpr::primitive_bin_op(IrBinOp::Add, lhs, rhs));
    let mut kids = Vec::new();
    for_each_child(&f.exprs, bin, &mut |c| kids.push(c));
    assert_eq!(kids, vec![lhs, rhs]);

    // A leaf node (Const) has no children.
    let mut none = Vec::new();
    for_each_child(&f.exprs, lhs, &mut |c| none.push(c));
    assert!(none.is_empty());

    // A block visits its statements then its value.
    let blk = f.add_expr(IrExpr::Block {
        stmts: vec![lhs, rhs],
        value: Some(bin),
    });
    let mut bk = Vec::new();
    for_each_child(&f.exprs, blk, &mut |c| bk.push(c));
    assert_eq!(bk, vec![lhs, rhs, bin]);
}

fn add_toplevel_fn(f: &mut IrFile, name: &str, param: Ty) -> u32 {
    f.add_fun(IrFunction {
        name: name.to_string(),
        params: vec![param],
        ret: Ty::Unit,
        body: None,
        is_static: true,
        dispatch_receiver: None,
        param_checks: Vec::new(),
    })
}

#[test]
fn toplevel_default_stub_safe_accepts_a_simple_constant_default() {
    let mut f = IrFile::default();
    let fid = add_toplevel_fn(&mut f, "greet", Ty::Int);
    let def = f.add_expr(IrExpr::Const(IrConst::Int(5)));
    f.facts_mut(fid).params = Some(FnParamInfo::source_defaults(Vec::new(), vec![Some(def)]));
    assert!(toplevel_default_stub_safe(&f, fid));
}

#[test]
fn toplevel_default_stub_safe_accepts_mangled_suspend_and_rejects_missing_defaults() {
    // A value-class-MANGLED name (the post-pass view of a VC-param function) emits the mangled
    // `foo-<hash>$default` stub, kotlinc's shape — accepted since the erased params carry no
    // extra carve-out evidence.
    let mut f = IrFile::default();
    let fid = add_toplevel_fn(&mut f, "greet-abc123", Ty::Int);
    let def = f.add_expr(IrExpr::Const(IrConst::Int(5)));
    f.facts_mut(fid).params = Some(FnParamInfo::source_defaults(Vec::new(), vec![Some(def)]));
    assert!(toplevel_default_stub_safe(&f, fid));

    // A mangled SUSPEND function stays accepted: the CPS-appended Continuation is just another
    // loaded stub parameter (kotlinc's pick-<hash>$default shape), and the constant-only
    // default restriction already excludes anything that could suspend.
    f.suspend_funs.push(fid);
    assert!(toplevel_default_stub_safe(&f, fid));

    let mut g = IrFile::default();
    let gid = add_toplevel_fn(&mut g, "hello", Ty::Int);
    assert!(!toplevel_default_stub_safe(&g, gid));
}

#[test]
fn toplevel_default_stub_safe_allows_overloaded_and_rejects_unsafe_default() {
    let mut f = IrFile::default();
    let fid = add_toplevel_fn(&mut f, "over", Ty::Int);
    add_toplevel_fn(&mut f, "over", Ty::String);
    let def = f.add_expr(IrExpr::Const(IrConst::Int(0)));
    f.facts_mut(fid).params = Some(FnParamInfo::source_defaults(Vec::new(), vec![Some(def)]));
    assert!(toplevel_default_stub_safe(&f, fid));

    let mut g = IrFile::default();
    let gid = add_toplevel_fn(&mut g, "spill", Ty::Int);
    let bad = g.add_expr(IrExpr::GetValue(3));
    g.facts_mut(gid).params = Some(FnParamInfo::source_defaults(Vec::new(), vec![Some(bad)]));
    assert!(!toplevel_default_stub_safe(&g, gid));
}

#[test]
fn toplevel_default_stub_safe_accepts_a_lambda_capturing_only_parameters() {
    // `fun foo(base: Int, f: () -> Int = { base })` — the default lambda captures a PARAMETER
    // (value 0, in scope inside the stub), so the stub can re-emit the closure construction.
    let mut f = IrFile::default();
    let fid = f.add_fun(IrFunction {
        name: "foo".to_string(),
        params: vec![Ty::Int, Ty::obj("kotlin/jvm/functions/Function0")],
        ret: Ty::Int,
        body: None,
        is_static: true,
        dispatch_receiver: None,
        param_checks: Vec::new(),
    });
    let cap = f.add_expr(IrExpr::GetValue(0));
    let lam = f.add_expr(IrExpr::Lambda {
        impl_fn: 0,
        arity: 0,
        captures: vec![cap],
        sam: None,
        inline_body: None,
    });
    f.facts_mut(fid).params = Some(FnParamInfo::source_defaults(
        Vec::new(),
        vec![None, Some(lam)],
    ));
    assert!(toplevel_default_stub_safe(&f, fid));
}

#[test]
fn toplevel_default_stub_safe_accepts_an_invoked_lambda_and_rejects_a_spilled_capture() {
    // `x: Int = { 1 }()` — the default is an invocation of a non-capturing lambda. The stub
    // builds the closure and calls it; nothing outside the parameter frame is read.
    let mut f = IrFile::default();
    let fid = add_toplevel_fn(&mut f, "foo", Ty::Int);
    let lam = f.add_expr(IrExpr::Lambda {
        impl_fn: 0,
        arity: 0,
        captures: vec![],
        sam: None,
        inline_body: None,
    });
    let invoke = f.add_expr(IrExpr::InvokeFunction {
        func: lam,
        args: vec![],
        params: vec![],
        ret: Ty::Int,
        owner: None,

        stray_argument_end: false,
    });
    f.facts_mut(fid).params = Some(FnParamInfo::source_defaults(Vec::new(), vec![Some(invoke)]));
    assert!(toplevel_default_stub_safe(&f, fid));

    // The same invocation capturing a spilled temp is still outside the stub frame.
    let mut g = IrFile::default();
    let gid = add_toplevel_fn(&mut g, "bar", Ty::Int);
    let cap = g.add_expr(IrExpr::GetValue(7));
    let captured = g.add_expr(IrExpr::Lambda {
        impl_fn: 0,
        arity: 0,
        captures: vec![cap],
        sam: None,
        inline_body: None,
    });
    let bad_invoke = g.add_expr(IrExpr::InvokeFunction {
        func: captured,
        args: vec![],
        params: vec![],
        ret: Ty::Int,
        owner: None,

        stray_argument_end: false,
    });
    g.facts_mut(gid).params = Some(FnParamInfo::source_defaults(
        Vec::new(),
        vec![Some(bad_invoke)],
    ));
    assert!(!toplevel_default_stub_safe(&g, gid));

    let mut h = IrFile::default();
    let hid = add_toplevel_fn(&mut h, "cell", Ty::Int);
    let boxed = h.add_expr(IrExpr::RefNew {
        elem: Ty::Int,
        init: None,
    });
    h.facts_mut(hid).params = Some(FnParamInfo::source_defaults(Vec::new(), vec![Some(boxed)]));
    assert!(!toplevel_default_stub_safe(&h, hid));
}

#[test]
fn toplevel_default_stub_safe_rejects_a_lambda_capturing_a_spilled_temp() {
    // A capture beyond the parameter range (a spilled temp / enclosing local) is not in scope in
    // the static stub frame — rejected.
    let mut f = IrFile::default();
    let fid = add_toplevel_fn(&mut f, "foo", Ty::Int);
    let cap = f.add_expr(IrExpr::GetValue(7));
    let lam = f.add_expr(IrExpr::Lambda {
        impl_fn: 0,
        arity: 0,
        captures: vec![cap],
        sam: None,
        inline_body: None,
    });
    f.facts_mut(fid).params = Some(FnParamInfo::source_defaults(Vec::new(), vec![Some(lam)]));
    assert!(!toplevel_default_stub_safe(&f, fid));
}

#[test]
fn toplevel_default_stub_safe_accepts_locals_declared_inside_the_default() {
    let mut f = IrFile::default();
    let fid = add_toplevel_fn(&mut f, "foo", Ty::obj("kotlin/String"));
    let init = f.add_expr(IrExpr::Const(IrConst::String("x".to_string().into())));
    let declaration = f.add_expr(IrExpr::Variable {
        index: 1,
        ty: Ty::obj("kotlin/String"),
        init: Some(init),
        named: false,
    });
    let value = f.add_expr(IrExpr::GetValue(1));
    let block = f.add_expr(IrExpr::Block {
        stmts: vec![declaration],
        value: Some(value),
    });
    f.facts_mut(fid).params = Some(FnParamInfo::source_defaults(Vec::new(), vec![Some(block)]));

    assert!(toplevel_default_stub_safe(&f, fid));
}

#[test]
fn toplevel_default_stub_safe_value_class_param_pre_mangling() {
    // The PRE-pass view of a VC-param function: plain name, value-class-typed param. A plain
    // non-nullable underlying routes through the (soon-mangled) stub; a NULLABLE underlying stays
    // boxed in kotlinc's stub signature and the JVM realization records that physical distinction.
    let mut f = IrFile::default();
    let mut c = blank_class("X");
    c.is_value = true;
    c.fields.push(IrField {
        name: "s".to_string(),
        ty: Ty::String,
        constructor_store_line: 0,
        source_order: None,
        type_param: None,
        default: None,
        flags: IrfFlags::default().with_is_final(true),
    });
    f.add_class(c);
    let fid = add_toplevel_fn(&mut f, "foo", Ty::obj("X"));
    let def = f.add_expr(IrExpr::Const(IrConst::Int(5)));
    f.facts_mut(fid).params = Some(FnParamInfo::source_defaults(Vec::new(), vec![Some(def)]));
    assert!(toplevel_default_stub_safe(&f, fid));

    f.classes[0].fields[0].ty = Ty::nullable(Ty::String);
    assert!(toplevel_default_stub_safe(&f, fid));
}

#[test]
fn default_stub_re_emits_a_call_whatever_its_callee_is_named() {
    // A dependency function with a value-class parameter has a mangled JVM name. kotlinc writes the
    // `$default` wrapper of a default calling it like any other, so the spelling gates nothing.
    let mut f = IrFile::default();
    let fid = add_toplevel_fn(&mut f, "consume", Ty::Int);
    let call = f.add_expr(IrExpr::Call {
        callee: Box::new(Callee::Static {
            owner: crate::types::type_name("example/LibKt"),
            name: "make-abc123".to_string(),
            descriptor: "(I)I".to_string(),
            inline: InlineKind::None,
        }),
        dispatch_receiver: None,
        args: Vec::new(),
    });
    f.facts_mut(fid).params = Some(FnParamInfo::source_defaults(Vec::new(), vec![Some(call)]));

    assert!(toplevel_default_stub_safe(&f, fid));
}

#[test]
fn default_stub_uses_external_value_class_metadata_without_a_source_class() {
    // Dependency metadata and same-file declarations must enter the representation checks through
    // one query. No synthetic `IrClass` is added here: the external semantic record alone identifies
    // the value class and its primitive underlying slot.
    let mut f = IrFile::default();
    let wrapper = crate::types::type_name("dependency/Wrapper");
    f.insert_external_value_class_name(wrapper, Ty::Int);
    let fid = add_toplevel_fn(&mut f, "consume", Ty::obj_name(wrapper));
    let argument = f.add_expr(IrExpr::Const(IrConst::Int(7)));
    let construction = f.add_expr(IrExpr::New {
        internal: wrapper,
        args: vec![argument],
        ctor_params: Some(vec![Ty::Int]),
        declared_params: None,
        ctor_desc: None,
        external_target: None,
        defaults: Box::new([]),
        default_prefix_count: 0,
    });
    f.facts_mut(fid).params = Some(FnParamInfo::source_defaults(
        Vec::new(),
        vec![Some(construction)],
    ));

    assert!(toplevel_default_stub_safe(&f, fid));
}

#[test]
#[should_panic(expected = "generated parameter identities exactly match semantic function arity")]
fn generated_publication_rejects_parameter_name_arity_drift() {
    let mut ir = IrFile::default();
    let function = ir.add_fun(IrFunction {
        name: "generated".to_string(),
        params: vec![Ty::Int],
        ret: Ty::Unit,
        body: None,
        is_static: false,
        dispatch_receiver: None,
        param_checks: vec![None],
    });
    ir.publish_generated_members(
        crate::types::type_name("sample/Owner"),
        IrGeneratedMemberPublication {
            metadata_scope: IrGeneratedFunctionMetadataScope::Exclusive,
            functions: vec![IrGeneratedFunctionPublication {
                function,
                parameter_identities: Vec::new(),
                metadata: Some(IrGeneratedFunctionMetadata {
                    source_name: "generated".to_string(),
                    visibility: crate::types::Visibility::Public,
                }),
                debug: IrGeneratedDeclarationDebug::declaration_line(1),
            }],
        },
    );
}

#[test]
fn a_checked_range_declaration_reserves_its_value_slot() {
    let mut ir = IrFile::default();
    let start = ir.add_expr(IrExpr::Const(IrConst::UInt(0)));
    let end = ir.add_expr(IrExpr::Const(IrConst::UInt(1)));
    let body = ir.add_expr(IrExpr::UnitInstance);
    ir.add_expr(IrExpr::Checked(Box::new(IrCheckedOperation::RangeLoop {
        variable: 7,
        variable_name: None,
        destructuring_container: false,
        variable_ty: crate::types::Ty::UInt,
        counter: crate::types::Ty::UInt,
        source: IrProgressionSource::Literal {
            operation: crate::fir::FirRangeOperation::Through,
            start,
            end,
        },
        unsigned_compare: None,
        body,
        label: "loop".to_string(),
        with_index: None,
    })));

    assert_eq!(ir.next_value_slot(), 8);
}

/// An arena node is as large as its largest variant, so every constant or local read would pay
/// for a call's callee or a lambda's SAM record if they were inline. Those payloads are boxed.
#[test]
fn expression_node_does_not_carry_its_largest_payloads_inline() {
    assert_eq!(std::mem::size_of::<IrExpr>(), 112);
}

/// A class named `name` with one member that has a body and one that has none.
fn class_with_a_bodied_and_a_bodiless_member(
    ir: &mut IrFile,
    name: &str,
) -> (ClassId, FunId, FunId) {
    let class = ir.classes.len() as ClassId;
    ir.classes.push(blank_class(name));
    let body = ir.add_expr(IrExpr::UnitInstance);
    let member = |ir: &mut IrFile, name: &str, body: Option<ExprId>| {
        let function = ir.add_fun(IrFunction {
            name: name.to_string(),
            params: Vec::new(),
            ret: Ty::Unit,
            body,
            is_static: false,
            dispatch_receiver: Some(crate::types::type_name(name)),
            param_checks: Vec::new(),
        });
        ir.classes[class as usize].methods.push(function);
        function
    };
    let bodied = member(ir, "bodied", Some(body));
    let bodiless = member(ir, "bodiless", None);
    (class, bodied, bodiless)
}

#[test]
fn only_a_bodied_member_of_a_class_that_admits_no_subclass_is_final() {
    let mut ir = IrFile::default();
    let (class, bodied, bodiless) = class_with_a_bodied_and_a_bodiless_member(&mut ir, "p/Final");
    let (other, foreign, _) = class_with_a_bodied_and_a_bodiless_member(&mut ir, "p/Other");

    assert!(ir.class_admits_no_subclass(class));
    assert!(ir.is_final_class_member(class, bodied));
    // A member with no body has nothing a direct call could run.
    assert!(!ir.is_final_class_member(class, bodiless));
    // A member another class declares is reached through the receiver's own table.
    assert!(!ir.is_final_class_member(class, foreign));
    assert!(ir.is_final_class_member(other, foreign));

    type Mark = fn(&mut IrClass);
    let subclassable: [(&str, Mark); 4] = [
        ("open", |class| class.is_open = true),
        ("abstract", |class| class.is_abstract = true),
        ("sealed", |class| class.is_sealed = true),
        ("interface", |class| class.is_interface = true),
    ];
    for (kind, mark) in subclassable {
        let unmarked = ir.classes[class as usize].clone();
        mark(&mut ir.classes[class as usize]);
        assert!(!ir.class_admits_no_subclass(class), "{kind}");
        assert!(!ir.is_final_class_member(class, bodied), "{kind}");
        ir.classes[class as usize] = unmarked;
    }

    // An enum is final until one of its entries has a body, which is a subclass of it.
    ir.classes[class as usize].is_enum = true;
    assert!(ir.is_final_class_member(class, bodied));
    ir.classes[other as usize].is_enum_entry = true;
    assert!(ir.is_final_class_member(class, bodied));
    ir.classes[other as usize].superclass = ir.classes[class as usize].fq_name;
    assert!(!ir.class_admits_no_subclass(class));
    assert!(!ir.is_final_class_member(class, bodied));
    // The entry itself is final.
    assert!(ir.is_final_class_member(other, foreign));
    ir.classes[other as usize] = blank_class("p/Other");
    ir.classes[other as usize].methods.push(foreign);
    ir.classes[class as usize].is_enum = false;

    // An object, a companion and an enum entry are final classes.
    for mark in [
        (|class| class.is_object = true) as Mark,
        |class| class.is_companion = true,
        |class| class.is_enum_entry = true,
    ] {
        mark(&mut ir.classes[class as usize]);
        assert!(ir.is_final_class_member(class, bodied));
    }
}

#[test]
fn a_value_namespace_walk_visits_a_shared_child_once_and_leaves_no_trace() {
    let mut file = IrFile::default();
    let shared = file.add_expr(IrExpr::Const(IrConst::Int(1)));
    let first = file.add_expr(IrExpr::Return(Some(shared)));
    let second = file.add_expr(IrExpr::Return(Some(shared)));
    let body = file.add_expr(IrExpr::Block {
        stmts: vec![first, second],
        value: None,
    });
    let other = file.add_expr(IrExpr::Return(Some(shared)));

    let mut walked = value_namespace_expressions(&file, body);
    walked.sort_unstable();
    assert_eq!(walked, vec![shared, first, second, body]);
    // The same walk again, and a walk of another body reaching the same child, see no leftover
    // mark of the one before.
    let mut again = value_namespace_expressions(&file, body);
    again.sort_unstable();
    assert_eq!(again, walked);
    let mut beside = value_namespace_expressions(&file, other);
    beside.sort_unstable();
    assert_eq!(beside, vec![shared, other]);
}
