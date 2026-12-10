//! A call serialized by a legacy producer with its callee's own type parameter as its type.
//!
//! Before Kotlin 2.4 atomicfu's Native transformation typed its field intrinsic calls by the
//! intrinsic's unsubstituted `T`, as kotlinx-coroutines' published KLIBs show. Such a call lowers
//! as the same call serialized with the type a current producer writes, its type argument.

use super::super::DependencyBodyUnit;
use super::demo_package::{demo, Demo, T};
use super::{lowered_body, validated};
use crate::metadata::klib_ir::tree::{
    KlibIrArguments, KlibIrExprKind, KlibIrMemberAccess, KlibIrNullability, KlibIrType,
};
use crate::metadata::klib_ir::{KlibIrSignature, KlibIrSymbol, KlibIrSymbolKind};

/// How the call of `fun <P> id(value: P): P` in `fun caller(a: String): String = id(a)` is typed.
#[derive(Clone, Copy, Debug)]
enum CallType {
    /// The type argument, as a current producer serializes it.
    Argument,
    /// The callee's own `P`, as a producer before Kotlin 2.4 serialized it.
    CalleeTypeParameter,
    /// The type parameter of another declaration: a type that is not the callee's own is kept.
    OtherDeclarationsTypeParameter,
}

fn fixture(call_type: CallType) -> Demo {
    demo(
        &[("id", &[T::P], T::P), ("caller", &[T::String], T::String)],
        move |name, body| {
            let argument = body.param(0);
            let value = match name {
                "caller" => {
                    let signature = body.signatures["id"].clone();
                    let owner = match call_type {
                        CallType::OtherDeclarationsTypeParameter => {
                            body.signatures["caller"].clone()
                        }
                        _ => signature.clone(),
                    };
                    let ty = match call_type {
                        CallType::Argument => body.ty(T::String),
                        _ => body.arena.push_type(KlibIrType::Simple {
                            classifier: KlibIrSymbol {
                                kind: KlibIrSymbolKind::TypeParameter,
                                signature: KlibIrSignature::TypeParameter { owner, index: 0 },
                            },
                            nullability: KlibIrNullability::NotSpecified,
                            arguments: Vec::new(),
                            annotations: Vec::new(),
                            abbreviation: None,
                        }),
                    };
                    let type_argument = body.ty(T::String);
                    body.arena.push_expr(
                        Some(ty),
                        KlibIrExprKind::Call {
                            access: KlibIrMemberAccess {
                                symbol: KlibIrSymbol {
                                    kind: KlibIrSymbolKind::Function,
                                    signature: KlibIrSignature::Public(signature),
                                },
                                arguments: KlibIrArguments::Flat(vec![Some(argument)]),
                                type_arguments: vec![Some(type_argument)],
                                origin: None,
                            },
                            super_qualifier: None,
                        },
                    )
                }
                _ => argument,
            };
            Some(vec![body.ret(value)])
        },
    )
}

fn lowered(call_type: CallType) -> Result<String, String> {
    let demo = fixture(call_type);
    let mut unit = DependencyBodyUnit::default();
    match demo.lower(&mut unit, "caller", &["caller", "id"]) {
        Ok(function) => {
            validated(unit.ir());
            Ok(lowered_body(&unit, function))
        }
        Err(_) => Err(demo.declined("caller", &["caller", "id"])),
    }
}

#[test]
fn a_call_typed_by_its_callees_own_type_parameter_lowers_as_one_typed_by_its_argument() {
    let current = lowered(CallType::Argument).expect("the current form lowers");
    assert_eq!(lowered(CallType::CalleeTypeParameter), Ok(current));
}

#[test]
fn a_call_typed_by_another_declarations_type_parameter_is_read_as_serialized() {
    let current = lowered(CallType::Argument).expect("the current form lowers");
    assert_ne!(
        lowered(CallType::OtherDeclarationsTypeParameter),
        Ok(current)
    );
}
