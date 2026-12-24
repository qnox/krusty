use crate::ir_emit::invariant_tests::emit_for_test;
use crate::ir_emit::EmitRun;
use krusty::ir::{
    FnParamInfo, IrClass, IrConst, IrConstructorTarget, IrEnumEntry, IrExpr, IrField, IrFile,
    IrFunction, IrFunctionPosition,
};
use krusty::jvm::class_node::ClassNode;
use krusty::jvm::classreader::{parse_class, JavaNullability};
use krusty::jvm::method_node::Node;
use krusty::types::{type_name, ClassifierDeclarationName, Ty};

#[test]
fn entry_fields_and_accessors_use_their_declared_types_and_source_positions() {
    let mut ir = IrFile::default();
    let owner = type_name("fixture/ScheduledEnum");
    let entry = owner.nested_child("ENTRY");
    let mut enumeration = IrClass::synthetic(owner);
    enumeration.is_enum = true;
    enumeration.declaration_name = Some(ClassifierDeclarationName::TopLevel {
        package: type_name("fixture"),
        name: "ScheduledEnum".into(),
    });
    enumeration.enum_entries = vec![IrEnumEntry {
        name: "ENTRY".into(),
        diagnostic_span: None,
        argument_prelude: Vec::new(),
        args: Vec::new(),
        constructor_parameter_types: Vec::new(),
        constructor: IrConstructorTarget::UNRESTRICTED_PRIMARY,
        default_parameters: Vec::new(),
        decl_line: 3,
        source_order: 0,
        subclass: Some(entry),
    }];
    ir.add_class(enumeration);

    let value = ir.add_expr(IrExpr::Const(IrConst::String("OK".into())));
    let returned = ir.add_expr(IrExpr::Return(Some(value)));
    ir.set_source_line(value, 4);
    let mut method = |name: &str, order, line| {
        let function = ir.add_fun(IrFunction {
            name: name.into(),
            params: Vec::new(),
            ret: Ty::String,
            body: Some(returned),
            is_static: false,
            dispatch_receiver: Some(entry),
            param_checks: Vec::new(),
        });
        *ir.function_position_mut(function) = IrFunctionPosition {
            decl_line: Some(line),
            signature_line: Some(line),
            close_line: Some(line),
            ..Default::default()
        };
        ir.facts_mut(function).source_order = Some(order);
        function
    };
    let getter = method("getFirst", 10, 4);
    let middle = method("middle", 20, 5);
    let setter_body = ir.add_expr(IrExpr::Return(None));
    let setter = ir.add_fun(IrFunction {
        name: "setFirst".into(),
        params: vec![Ty::String],
        ret: Ty::Unit,
        body: Some(setter_body),
        is_static: false,
        dispatch_receiver: Some(entry),
        param_checks: Vec::new(),
    });
    ir.facts_mut(setter).params = Some(FnParamInfo::source_names(vec!["value".into()]));
    ir.facts_mut(setter).source_order = Some(10);
    let optional_ty = Ty::nullable(Ty::fun(Vec::new(), Ty::String));
    let subclass_id = ir.classes.len() as u32;
    let mut subclass = IrClass::synthetic(entry);
    subclass.is_enum_entry = true;
    subclass.decl_line = 3;
    subclass.declaration_name = Some(ClassifierDeclarationName::Nested {
        owner,
        name: "ENTRY".into(),
    });
    subclass.superclass = owner;
    let init_this = ir.add_expr(IrExpr::GetValue(0));
    let init_lit = ir.add_expr(IrExpr::Const(IrConst::String("a".into())));
    let init_put = ir.add_expr(IrExpr::SetField {
        receiver: init_this,
        class: subclass_id,
        index: 0,
        value: init_lit,
    });
    ir.set_source_line(init_put, 4);
    subclass.init_body = Some(ir.add_expr(IrExpr::Block {
        stmts: vec![init_put],
        value: None,
    }));
    subclass.fields = vec![
        IrField::new("first".into(), Ty::String),
        IrField::new("optional".into(), optional_ty),
    ];
    let mut first = krusty::ir::test_support::stored_property("first".into(), Ty::String, 0);
    first.decl_line = 4;
    first.source_order = 10;
    first.getter = Some(getter);
    first.setter = Some(setter);
    first.is_var = true;
    let mut optional = krusty::ir::test_support::stored_property("optional".into(), optional_ty, 1);
    optional.decl_line = 6;
    optional.source_order = 30;
    subclass.properties = vec![first, optional];
    subclass.methods = vec![getter, setter, middle];
    ir.add_class(subclass);

    krusty::metadata::class_declarations::record_all(&mut ir);

    let run = EmitRun::default();
    let classes = emit_for_test(&ir, "EnumScheduleFixture", &run)
        .unwrap_or_else(|| panic!("emitted enum classes: {:?}", run.emit_error()));
    let bytes = &classes
        .iter()
        .find(|(name, _)| name == "fixture/ScheduledEnum$ENTRY")
        .expect("entry subclass")
        .1;
    let info = parse_class(bytes).expect("readable entry class");
    assert_eq!(
        info.fields
            .into_iter()
            .map(|field| (
                field.name,
                field.descriptor,
                field.signature,
                field.nullability
            ))
            .collect::<Vec<_>>(),
        vec![
            (
                "first".into(),
                "Ljava/lang/String;".into(),
                None,
                Some(JavaNullability::NotNull),
            ),
            (
                "optional".into(),
                "Lkotlin/jvm/functions/Function0;".into(),
                Some("Lkotlin/jvm/functions/Function0<Ljava/lang/String;>;".into()),
                Some(JavaNullability::Nullable),
            ),
        ]
    );
    assert_eq!(
        info.methods
            .into_iter()
            .map(|method| (method.name, method.descriptor))
            .collect::<Vec<_>>(),
        vec![
            ("<init>".into(), "(Ljava/lang/String;I)V".into()),
            ("getFirst".into(), "()Ljava/lang/String;".into()),
            ("setFirst".into(), "(Ljava/lang/String;)V".into()),
            ("middle".into(), "()Ljava/lang/String;".into()),
            (
                "getOptional".into(),
                "()Lkotlin/jvm/functions/Function0;".into()
            ),
        ]
    );

    let class_node = ClassNode::read(bytes).expect("readable entry ClassNode");
    let lines_of = |name: &str| -> Vec<u16> {
        class_node
            .methods
            .iter()
            .find(|method| method.name == name)
            .expect(name)
            .code
            .as_ref()
            .expect("code")
            .nodes
            .iter()
            .filter_map(|node| match node {
                Node::Line { line, .. } => Some(*line),
                _ => None,
            })
            .collect()
    };
    let locals_of = |name: &str| -> Vec<String> {
        class_node
            .methods
            .iter()
            .find(|method| method.name == name)
            .expect(name)
            .code
            .as_ref()
            .expect("code")
            .local_variables
            .iter()
            .map(|local| local.name.clone())
            .collect()
    };
    assert_eq!(lines_of("<init>"), vec![3, 4, 3]);
    assert_eq!(lines_of("getOptional"), vec![6]);
    assert_eq!(locals_of("getOptional"), vec!["this"]);
    assert_eq!(locals_of("middle"), vec!["this"]);
}
