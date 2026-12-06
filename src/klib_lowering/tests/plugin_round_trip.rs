//! A module function a plugin returns, lowered through the shared KLIB body lowering, is the body
//! checked FIR lowering produces for the same source.

use krusty_plugin_api::ir::{
    BodyIr, CallIr, Callee, ClassName, Classifier, ExpressionIr, ExpressionKind, FunctionIr,
    ParameterIr, Span, StatementIr, TypeIdentity, ValueId, Visibility,
};

use super::super::*;
use super::body_forms::{IDENTITY_AND_CALLER, IDENTITY_AND_CALLER_SOURCE};
use super::demo_package::{demo, source_body};
use super::{lowered_body, validated};
use crate::libraries::KlibDeclarationSignature;
use crate::metadata::klib_ir::tree::KlibIrMember;
use crate::metadata::klib_ir::{KlibIrDeclarationTree, KlibIrModuleTrees, KlibIrSignature};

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
        parameters: vec![ParameterIr {
            span: SPAN,
            name: "a".to_string(),
            ty: int(),
        }],
        return_type: int(),
        body: BodyIr {
            span: SPAN,
            statements: vec![StatementIr::Expression(expression(ExpressionKind::Return(
                Box::new(expression(value)),
            )))],
        },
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
    plugin_bodies_without(module, provider, &[])
}

/// The plugin's bodies, except that the functions named in `bodiless` are declared without one.
fn plugin_bodies_without(
    module: &[FunctionIr],
    provider: &super::demo_package::Demo,
    bodiless: &[&str],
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
        .fn_source_names
        .iter()
        .filter(|(_, source_name)| source_name.as_str() == name)
        .map(|(function, _)| *function)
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
    let (expressions, module_expressions) = (ir.exprs.len(), format!("{:?}", ir.exprs));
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
    // The replacement appends its body: the module's own expressions are as checked lowering left
    // them.
    assert_eq!(
        format!("{:?}", &unit.ir().exprs[..expressions]),
        module_expressions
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
    let bodiless = plugin_bodies_without(&module_returned_by_the_plugin(), &provider, &["b"]);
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
    let declined = unit.replace_body(
        provider.callable("a"),
        a,
        &bodiless,
        &callees,
        crate::klib_libraries::KlibIntrinsicFacts::empty(),
    );
    assert_eq!(
        declined.map_err(|decline| decline.to_string()),
        Err(DECLINED_WITHOUT_B.to_owned())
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

/// The decline of the plugin's `a` when the `b` it calls has no body.
const DECLINED_WITHOUT_B: &str = "the KLIB body of `demo.b` (its library serializes none)";

#[test]
fn a_declined_replacement_leaves_the_source_function_parameters_as_they_were() {
    // The plugin's `fun a(a: Int = 7): Int = b(a)`, whose `b` declines by its own body only once
    // `a`'s body and defaults are lowered.
    let provider = demo(&IDENTITY_AND_CALLER, |name, body| {
        let argument = body.param(0);
        let value = if name == "a" {
            let seven = body.int(7);
            body.default(0, seven);
            body.call("b", vec![argument], super::demo_package::T::Int)
        } else {
            body.type_operator(
                crate::metadata::klib_ir::tree::KlibIrTypeOperator::ImplicitNotNull,
                argument,
                super::demo_package::T::Int,
            )
        };
        Some(vec![body.ret(value)])
    });
    let ir = crate::fir_lower::tests::lower_single_source_with_platform(
        SOURCE_BEFORE_THE_PLUGIN,
        "KlibBodyEquivalent",
        Box::new(crate::libraries::EmptySymbolSource),
    );
    let a = function_named(&ir, "a");
    assert_eq!(
        ir.param_defaults(a),
        None,
        "the source `a` declares no default"
    );
    let mut unit = DependencyBodyUnit::over(ir);
    let callees = provider.callees(&["a", "b"]);
    let declined = unit.replace_body(
        provider.callable("a"),
        a,
        &provider.bodies,
        &callees,
        crate::klib_libraries::KlibIntrinsicFacts::empty(),
    );
    assert_eq!(
        declined.map_err(|decline| decline.to_string()),
        Err("the KLIB body of `demo.b` (it uses an implicit non-null assertion)".to_owned())
    );
    validated(unit.ir());
    assert_eq!(unit.ir().param_defaults(a), None);
    assert_eq!(
        lowered_body(&unit, a),
        source_body(SOURCE_BEFORE_THE_PLUGIN, "a", 1)
    );
}
