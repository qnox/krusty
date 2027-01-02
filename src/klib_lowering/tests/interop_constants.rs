//! A body that calls the getter of a Native interop `const val` reads the constant the provider
//! declares, as a read in source does: no library serializes a body for the getter.

use super::demo_package::T;
use super::*;
use crate::kt_string::KtString;
use crate::libraries::LibConst;
use crate::metadata::klib_ir::tree::KlibIrProperty;
use crate::metadata::semantic::{KotlinAccessorModifiers, KotlinModality, KotlinProperty};

const MODULE: &str = "interop";

fn constant(name: &str, ty: &str, value: LibConst) -> KotlinProperty {
    let default_accessor =
        || KotlinAccessorModifiers::default_for(Visibility::Public, KotlinModality::Final);
    KotlinProperty {
        name: name.to_owned(),
        receiver: None,
        context_params: Vec::new(),
        ty: kotlin_class(ty),
        formals: Vec::new(),
        visibility: Visibility::Public,
        modality: KotlinModality::Final,
        getter_modifiers: default_accessor(),
        setter_modifiers: default_accessor(),
        is_external: false,
        setter_parameter_name: None,
        is_var: false,
        is_const: true,
        is_expect: false,
        is_static: false,
        context_count: 0,
        context_param_names: Vec::new(),
        context_kinds: Vec::new(),
        constant: Some(value),
        annotations: Vec::new(),
        since_kotlin: None,
        deprecated_hidden: false,
        hidden_since: None,
        return_value_status: Default::default(),
        read_stability: Default::default(),
    }
}

/// The checked value of `read`, a function returning the constant property `name` of type `ty`.
fn lowered_constant(name: &str, ty: T, value: LibConst) -> (DependencyBodyUnit, FunId) {
    let class = ty.class();
    let libraries = KlibLibraries::from_named_packages(
        MODULE,
        vec![(
            vec!["fixture".to_owned()],
            KotlinPackage {
                properties: vec![constant(name, class, value)],
                functions: vec![super::demo_package::declaration(("read", &[], ty))],
                ..KotlinPackage::default()
            },
        )],
    )
    .unwrap();
    let symbols = libraries.symbols(SymbolNamespace::Package(type_name("fixture")), name);
    let [property] = symbols.callables.properties() else {
        panic!("one interop constant property")
    };
    let getter = libraries
        .external_callable(property.getter.external_identity.expect("getter id"))
        .expect("the provider realizes the getter");
    let getter = getter.klib_body_callable().expect("a signed getter");
    let KlibDeclarationSignature::Accessor(accessor) = getter.signature() else {
        panic!("the getter of a property is an accessor")
    };

    let mut arena = KlibIrArena::default();
    let result = arena.push_type(ty.klib());
    let getter_symbol = KlibIrSymbol {
        kind: KlibIrSymbolKind::Function,
        signature: KlibIrSignature::Accessor(accessor.clone()),
    };
    let declared_getter = arena.push_function(KlibIrFunction {
        base: base(getter_symbol.clone()),
        name: format!("<get-{name}>"),
        constructor: false,
        type_parameters: Vec::new(),
        dispatch_receiver: None,
        context_parameters: Vec::new(),
        extension_receiver: None,
        regular_parameters: Vec::new(),
        return_type: result,
        overridden: Vec::new(),
        companion_extension_class: None,
        prepared_inline_file: None,
        body: None,
    });
    let property_tree = KlibIrDeclarationTree {
        arena,
        declaration: KlibIrMember::Property(KlibIrProperty {
            base: base(public_symbol(
                KlibIrSymbolKind::Property,
                accessor.property().clone(),
            )),
            name: name.to_owned(),
            backing_field: None,
            getter: Some(declared_getter),
            setter: None,
        }),
    };

    let read = frozen_function(&libraries, "fixture", "read", None, &[]);
    let KlibDeclarationSignature::Public(signature) =
        &read.dependency_callable.as_ref().unwrap().declaration
    else {
        panic!("a public function")
    };
    let read_symbol = public_symbol(KlibIrSymbolKind::Function, signature.clone());
    let mut arena = KlibIrArena::default();
    let result = arena.push_type(ty.klib());
    let call = arena.push_expr(
        Some(result),
        KlibIrExprKind::Call {
            access: KlibIrMemberAccess {
                symbol: getter_symbol,
                arguments: KlibIrArguments::Flat(Vec::new()),
                type_arguments: Vec::new(),
                origin: None,
            },
            super_qualifier: None,
        },
    );
    let nothing = arena.push_type(T::Nothing.klib());
    let returned = arena.push_expr(
        Some(nothing),
        KlibIrExprKind::Return {
            target: read_symbol.clone(),
            value: call,
        },
    );
    let id = arena.push_function(KlibIrFunction {
        base: base(read_symbol),
        name: "read".to_owned(),
        constructor: false,
        type_parameters: Vec::new(),
        dispatch_receiver: None,
        context_parameters: Vec::new(),
        extension_receiver: None,
        regular_parameters: Vec::new(),
        return_type: result,
        overridden: Vec::new(),
        companion_extension_class: None,
        prepared_inline_file: None,
        body: Some(KlibIrBody::Block(vec![KlibIrStatement::Expression(
            returned,
        )])),
    });
    let caller_tree = KlibIrDeclarationTree {
        arena,
        declaration: KlibIrMember::Function(id),
    };
    let bodies = KlibDeclarationBodies::from_libraries(vec![(
        MODULE.to_owned(),
        KlibIrModuleTrees::from_trees(vec![property_tree, caller_tree]).unwrap(),
    )])
    .unwrap();

    let root = {
        let symbols = libraries.symbols(SymbolNamespace::Package(type_name("fixture")), "read");
        let [function] = symbols.callables.functions() else {
            panic!("one reader")
        };
        libraries
            .external_callable(function.callable.external_identity.expect("reader id"))
            .expect("the provider realizes the reader")
    };
    let root = root.klib_body_callable().expect("a signed reader");
    let mut unit = DependencyBodyUnit::default();
    let externals = crate::fx_hash::HashMap::default();
    let function = unit
        .lower_function_with_declarations(
            root,
            &bodies,
            &KlibCalleeFacts::new([getter]),
            crate::klib_libraries::KlibIntrinsicFacts::empty(),
            &externals,
            &libraries,
        )
        .unwrap_or_else(|decline| panic!("the constant read of `{name}`: {decline}"));
    validated(unit.ir());
    (unit, function)
}

fn returned_constant(unit: &DependencyBodyUnit, function: FunId) -> (crate::ir::IrConst, Ty) {
    let ir = unit.ir();
    let constants = ir
        .exprs
        .iter()
        .enumerate()
        .filter_map(|(index, expression)| match expression {
            IrExpr::Const(value) => Some((
                value.clone(),
                ir.logical_type(index as ExprId).expect("a typed constant"),
            )),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert!(ir.functions[function as usize].body.is_some());
    let [constant] = constants.as_slice() else {
        panic!("one constant read: {constants:?}")
    };
    constant.clone()
}

#[test]
fn an_int_constant_getter_reads_its_value() {
    let (unit, function) = lowered_constant("MARK", T::Int, LibConst::Int(2));
    assert_eq!(
        returned_constant(&unit, function),
        (crate::ir::IrConst::Int(2), Ty::Int)
    );
}

#[test]
fn a_long_constant_getter_reads_its_value() {
    let (unit, function) = lowered_constant("BIG", T::Long, LibConst::Long(5_000_000_000));
    assert_eq!(
        returned_constant(&unit, function),
        (crate::ir::IrConst::Long(5_000_000_000), Ty::Long)
    );
}

#[test]
fn a_string_constant_getter_reads_its_value() {
    let (unit, function) = lowered_constant("TEXT", T::String, LibConst::Str(KtString::from("hi")));
    assert_eq!(
        returned_constant(&unit, function),
        (crate::ir::IrConst::String(KtString::from("hi")), Ty::String)
    );
}

#[test]
fn an_unsigned_constant_getter_reads_its_value_as_the_unsigned_type() {
    let (unit, function) = lowered_constant("UBIG", T::UInt, LibConst::Int(-294_967_296));
    assert_eq!(
        returned_constant(&unit, function),
        (crate::ir::IrConst::UInt(4_000_000_000), Ty::UInt)
    );
}
