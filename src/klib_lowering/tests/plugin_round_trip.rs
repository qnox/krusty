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
