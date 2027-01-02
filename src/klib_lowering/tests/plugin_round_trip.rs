//! A module function a plugin returns, lowered through the shared KLIB body lowering, is the body
//! checked FIR lowering produces for the same source.

use krusty_plugin_api::ir::{
    BodyIr, CallIr, CallOrigin, Callee, ClassName, Classifier, ExpressionIr, ExpressionKind,
    FunctionIr, Modality, ParameterIr, Span, StatementIr, TypeIdentity, ValueId, Visibility,
};

use super::super::*;
use super::body_forms::{IDENTITY_AND_CALLER, IDENTITY_AND_CALLER_SOURCE};
use super::demo_package::{demo, source_body};
use super::{lowered_body, validated};
use crate::libraries::KlibDeclarationSignature;
use crate::metadata::klib_ir::tree::{KlibIrExprKind, KlibIrMember};
use crate::metadata::klib_ir::{
    KlibIrConstant, KlibIrDeclarationTree, KlibIrModuleTrees, KlibIrSignature,
};

const SPAN: Span = Span { start: 0, end: 1 };

fn int() -> TypeIdentity {
    TypeIdentity {
        classifier: Classifier::Class {
            class: ClassName {
                package: "kotlin".to_string(),
                classes: vec!["Int".to_string()],
            },
            arguments: Vec::new(),
        },
        nullable: false,
        annotations: Vec::new(),
    }
}

fn expression(kind: ExpressionKind) -> ExpressionIr {
    ExpressionIr { span: SPAN, kind }
}

/// `fun name(a: Int): Int { return <value> }`
fn function(name: &str, value: ExpressionKind) -> FunctionIr {
    FunctionIr {
        span: SPAN,
        name: name.to_string(),
        visibility: Visibility::Public,
        modality: Modality::Final,
        is_operator: false,
        is_infix: false,
        generated_by: None,
        parameters: vec![ParameterIr {
            span: SPAN,
            name: "a".to_string(),
            ty: int(),
            annotations: Vec::new(),
            default: None,
        }],
        return_type: int(),
        annotations: Vec::new(),
        body: Some(BodyIr {
            span: SPAN,
            statements: vec![StatementIr::Expression(expression(ExpressionKind::Return(
                Box::new(expression(value)),
            )))],
        }),
    }
}

/// `fun b(a: Int): Int { return a }` and `fun a(a: Int): Int { return b(a) }`, the module's
/// functions 0 and 1 of file 0, as the plugin returns them.
fn module_returned_by_the_plugin() -> [FunctionIr; 2] {
    [
        function("b", ExpressionKind::GetValue(ValueId(0))),
        function(
            "a",
            ExpressionKind::Call(Box::new(CallIr {
                callee: Callee::Module {
                    file: 0,
                    function: 0,
                },
                origin: CallOrigin::None,
                ty: int(),
                type_arguments: Vec::new(),
                arguments: vec![Some(expression(ExpressionKind::GetValue(ValueId(0))))],
            })),
        ),
    ]
}

fn plugin_bodies(
    module: &[FunctionIr],
    provider: &super::demo_package::Demo,
) -> crate::klib_libraries::KlibDeclarationBodies {
    plugin_bodies_without(module, provider, &[], &[])
}

/// The plugin's bodies, except that the functions named in `bodiless` are declared without one
/// and those named in `defaulted` declare `1` as the default of their parameter.
fn plugin_bodies_without(
    module: &[FunctionIr],
    provider: &super::demo_package::Demo,
    bodiless: &[&str],
    defaulted: &[&str],
) -> crate::klib_libraries::KlibDeclarationBodies {
    let signatures = module
        .iter()
        .map(|function| module_function_signature("demo", function).expect("a signature"))
        .collect::<Vec<_>>();
    for (function, signature) in module.iter().zip(&signatures) {
        assert_eq!(
            provider.facts[function.name.as_str()].declaration_signature,
            Some(KlibDeclarationSignature::Public(signature.clone())),
            "{} has the signature the provider declares for it",
            function.name
        );
    }
    let trees = module
        .iter()
        .zip(&signatures)
        .enumerate()
        .map(|(index, (function, signature))| {
            let KlibFunction {
                mut arena,
                function,
            } = klib_function(
                function,
                KlibIrSignature::Public(signature.clone()),
                0,
                1 + 100 * index as u32,
                &|file, function| {
                    (file == 0)
                        .then(|| signatures.get(function as usize).cloned())
                        .flatten()
                        .map(KlibIrSignature::Public)
                },
                &ExternalCallees::none(),
            )
            .expect("lowers to KLIB IR");
            let mut function = function;
            if bodiless.contains(&function.name.as_str()) {
                function.body = None;
            }
            if defaulted.contains(&function.name.as_str()) {
                let parameter = &mut function.regular_parameters[0];
                parameter.default_value = Some(arena.push_expr(
                    Some(parameter.ty),
                    KlibIrExprKind::Const(KlibIrConstant::Int(1)),
                ));
            }
            let function = arena.push_function(function);
            KlibIrDeclarationTree {
                arena,
                declaration: KlibIrMember::Function(function),
            }
        })
        .collect();
    crate::klib_libraries::KlibDeclarationBodies::from_libraries(vec![(
        "demo".to_owned(),
        KlibIrModuleTrees::from_trees(trees).expect("one tree defines each identity once"),
    )])
    .expect("one library")
}

#[test]
fn a_plugin_module_function_calling_another_lowers_as_its_source_does() {
    let provider = demo(&IDENTITY_AND_CALLER, |_, _| None);
    let bodies = plugin_bodies(&module_returned_by_the_plugin(), &provider);
    let mut unit = DependencyBodyUnit::default();
    let callees = provider.callees(&["a", "b"]);
    let a = unit
        .lower_function(provider.callable("a"), &bodies, &callees)
        .unwrap_or_else(|decline| panic!("{decline}"));
    validated(unit.ir());
    assert_eq!(
        lowered_body(&unit, a),
        source_body(IDENTITY_AND_CALLER_SOURCE, "a", 1)
    );
}

/// The module as compiled from source, where `a` does not call `b` yet.
const SOURCE_BEFORE_THE_PLUGIN: &str = "fun b(a: Int): Int {\n return a\n}\n\
     fun a(a: Int): Int {\n return 0\n}\n";

fn function_named(ir: &crate::ir::IrFile, name: &str) -> crate::ir::FunId {
    let named = ir
        .source_named_functions()
        .filter(|(_, source_name)| source_name.as_str() == name)
        .map(|(function, _)| function)
        .collect::<Vec<_>>();
    let [function] = named.as_slice() else {
        panic!("expected one `{name}`, found {}", named.len());
    };
    *function
}

#[test]
fn a_plugin_function_replaces_the_body_of_the_source_function_it_transforms() {
    let provider = demo(&IDENTITY_AND_CALLER, |_, _| None);
    let bodies = plugin_bodies(&module_returned_by_the_plugin(), &provider);
    let ir = crate::fir_lower::tests::lower_single_source_with_platform(
        SOURCE_BEFORE_THE_PLUGIN,
        "KlibBodyEquivalent",
        Box::new(crate::libraries::EmptySymbolSource),
    );
    let (a, b) = (function_named(&ir, "a"), function_named(&ir, "b"));
    let functions = ir.functions.len();
    let mut unit = DependencyBodyUnit::over(ir);
    // The module's own `b` is the callee, not a second lowering of the plugin's copy of it.
    unit.adopt_function(provider.callable("b").identity().clone(), b);
    let callees = provider.callees(&["a", "b"]);
    unit.replace_body(
        provider.callable("a"),
        a,
        &bodies,
        &callees,
        crate::klib_libraries::KlibIntrinsicFacts::empty(),
    )
    .unwrap_or_else(|decline| panic!("{decline}"));
    validated(unit.ir());
    assert_eq!(
        unit.ir().functions.len(),
        functions,
        "no function was added"
    );
    assert_eq!(
        lowered_body(&unit, a),
        source_body(IDENTITY_AND_CALLER_SOURCE, "a", 1)
    );
    assert_eq!(
        lowered_body(&unit, b),
        source_body(IDENTITY_AND_CALLER_SOURCE, "b", 1)
    );
}

#[test]
fn a_declined_replacement_leaves_the_source_function_as_it_was() {
    let provider = demo(&IDENTITY_AND_CALLER, |_, _| None);
    // The plugin's `a` declares a default for its parameter, which its lowering publishes before
    // the callee declines.
    let bodiless =
        plugin_bodies_without(&module_returned_by_the_plugin(), &provider, &["b"], &["a"]);
    let bodies = plugin_bodies(&module_returned_by_the_plugin(), &provider);
    let ir = crate::fir_lower::tests::lower_single_source_with_platform(
        SOURCE_BEFORE_THE_PLUGIN,
        "KlibBodyEquivalent",
        Box::new(crate::libraries::EmptySymbolSource),
    );
    let a = function_named(&ir, "a");
    let mut unit = DependencyBodyUnit::over(ir);
    // The plugin's `a` lowers, then the `b` it calls has no body and declines.
    let callees = provider.callees(&["a", "b"]);
    let defaults_before = unit.ir().param_defaults(a).cloned();
    let declined = unit
        .replace_body(
            provider.callable("a"),
            a,
            &bodiless,
            &callees,
            crate::klib_libraries::KlibIntrinsicFacts::empty(),
        )
        .expect_err("the callee has no body");
    assert_eq!(declined.reason(), &KlibBodyDeclineReason::NoBody);
    assert_eq!(
        Some(declined.declaration()),
        provider.facts["b"].declaration_signature.as_ref(),
        "the callee `b` is the declaration without a body"
    );
    assert_eq!(
        unit.ir().param_defaults(a).cloned(),
        defaults_before,
        "the defaults the declined body published are gone"
    );
    validated(unit.ir());
    assert_eq!(
        lowered_body(&unit, a),
        source_body(SOURCE_BEFORE_THE_PLUGIN, "a", 1)
    );
    // Nothing of the declined attempt is left behind: the replacement still succeeds once the
    // callee is the module's own.
    unit.adopt_function(
        provider.callable("b").identity().clone(),
        function_named(unit.ir(), "b"),
    );
    let callees = provider.callees(&["a", "b"]);
    unit.replace_body(
        provider.callable("a"),
        a,
        &bodies,
        &callees,
        crate::klib_libraries::KlibIntrinsicFacts::empty(),
    )
    .unwrap_or_else(|decline| panic!("{decline}"));
    assert_eq!(
        lowered_body(&unit, a),
        source_body(IDENTITY_AND_CALLER_SOURCE, "a", 1)
    );
}

/// The records of the module's own functions, built from the checked IR of the module and the
/// signatures of the plugin's functions, stand for the provider the module does not have: the
/// replacement lowers as it does with the provider's.
#[test]
fn the_records_of_source_functions_stand_for_a_provider_the_module_does_not_have() {
    let provider = demo(&IDENTITY_AND_CALLER, |_, _| None);
    let plugin = module_returned_by_the_plugin();
    let bodies = plugin_bodies(&plugin, &provider);
    let ir = crate::fir_lower::tests::lower_single_source_with_platform(
        SOURCE_BEFORE_THE_PLUGIN,
        "KlibBodyEquivalent",
        Box::new(crate::libraries::EmptySymbolSource),
    );
    let facts = plugin
        .iter()
        .map(|function| {
            let signature = module_function_signature("demo", function).expect("a signature");
            crate::backend::BackendCallableFact::source_function(
                "demo",
                KlibDeclarationSignature::Public(signature),
                &ir,
                function_named(&ir, &function.name),
                crate::types::Visibility::Public,
            )
            .unwrap_or_else(|refusal| panic!("{refusal}"))
        })
        .collect::<Vec<_>>();
    let record = |name: &str| {
        let position = plugin
            .iter()
            .position(|function| function.name == name)
            .expect("the plugin declares it");
        facts[position]
            .klib_body_callable()
            .expect("a source function is signed")
    };
    let (a, b) = (function_named(&ir, "a"), function_named(&ir, "b"));
    let mut unit = DependencyBodyUnit::over(ir);
    unit.adopt_function(record("b").identity().clone(), b);
    let callees = KlibCalleeFacts::new([record("a"), record("b")]);
    unit.replace_body(
        record("a"),
        a,
        &bodies,
        &callees,
        crate::klib_libraries::KlibIntrinsicFacts::empty(),
    )
    .unwrap_or_else(|decline| panic!("{decline}"));
    validated(unit.ir());
    assert_eq!(
        lowered_body(&unit, a),
        source_body(IDENTITY_AND_CALLER_SOURCE, "a", 1)
    );
    assert_eq!(
        record("a").identity(),
        provider.callable("a").identity(),
        "a source function is the declaration the plugin's serialized copy names"
    );
}

fn source_function_refusal(function: crate::ir::IrFunction) -> String {
    let mut ir = crate::ir::IrFile::default();
    ir.functions.push(function);
    let signature = KlibDeclarationSignature::Public(
        crate::metadata::id_signature::KlibPublicIdSignature::classifier(crate::types::type_name(
            "sample/Owner",
        )),
    );
    crate::backend::BackendCallableFact::source_function(
        "m",
        signature,
        &ir,
        0,
        crate::types::Visibility::Public,
    )
    .expect_err("the function has no record")
}

fn ir_function(dispatch_receiver: Option<crate::types::TypeName>) -> crate::ir::IrFunction {
    crate::ir::IrFunction {
        name: "f".to_string(),
        params: vec![crate::types::Ty::Int],
        ret: crate::types::Ty::Int,
        body: None,
        is_static: dispatch_receiver.is_none(),
        dispatch_receiver,
        param_checks: Vec::new(),
    }
}

#[test]
fn a_member_function_has_no_source_function_record() {
    assert_eq!(
        source_function_refusal(ir_function(Some(crate::types::type_name("sample/Owner")))),
        "the member function `f`"
    );
}

#[test]
fn a_function_whose_parameters_are_unnamed_has_no_source_function_record() {
    assert_eq!(
        source_function_refusal(ir_function(None)),
        "the function `f`, which does not name each parameter"
    );
}
