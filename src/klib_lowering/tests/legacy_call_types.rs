//! A call serialized by a legacy producer with its callee's own type parameter as its type.
//!
//! Before Kotlin 2.4 atomicfu's Native transformation typed its field intrinsic calls by the
//! intrinsic's unsubstituted `T`, as kotlinx-coroutines' published KLIBs show. Such a call lowers
//! as the same call serialized with the type a current producer writes, its type argument.

use super::super::DependencyBodyUnit;
use super::demo_package::{demo, Demo, T};
use super::{lowered_body, validated};
use crate::metadata::klib_ir::tree::{
    KlibIrArguments, KlibIrExprKind, KlibIrMemberAccess, KlibIrNullability, KlibIrStatement,
    KlibIrType, KlibIrTypeArgument, KlibIrTypeOperator,
};
use crate::metadata::klib_ir::{KlibIrSignature, KlibIrSymbol, KlibIrSymbolKind};

/// How the call of `fun <P> id(value: P): P` in `fun caller(a: String): String = id(a)` is typed
/// (the nested forms call `fun <P> id(value: List<P>): List<P>` from a `List<String>` caller).
#[derive(Clone, Copy, Debug)]
enum CallType {
    /// The type argument, as a current producer serializes it.
    Argument,
    /// The callee's own `P`, as a producer before Kotlin 2.4 serialized it.
    CalleeTypeParameter,
    /// The type parameter of another declaration: a type that is not the callee's own is kept.
    OtherDeclarationsTypeParameter,
    /// `List<P>` of the callee's own `P`, as atomicfu's generated copies of inline functions are
    /// typed.
    ListOfCalleeTypeParameter,
    /// `List<String>`, the type argument applied to `List<P>`, as a current producer serializes it.
    ListOfArgument,
    /// The callee's own `P?`, applied to `String?`.
    MarkedCalleeTypeParameter,
    /// `String?`, the type a current producer serializes for `P?` applied to `String?`.
    NullableArgument,
    /// The callee's own `P`, which the call applies no type argument to.
    UnappliedCalleeTypeParameter,
}

fn fixture(call_type: CallType) -> Demo {
    let nested = matches!(
        call_type,
        CallType::ListOfCalleeTypeParameter | CallType::ListOfArgument
    );
    let nullable = matches!(
        call_type,
        CallType::MarkedCalleeTypeParameter | CallType::NullableArgument
    );
    let declarations: &'static [(&str, &[T], T)] = if nullable {
        &[
            ("id", &[T::P], T::P),
            ("caller", &[T::NullableString], T::NullableString),
        ]
    } else if nested {
        &[
            ("id", &[T::ListP], T::ListP),
            ("caller", &[T::ListString], T::ListString),
        ]
    } else {
        &[("id", &[T::P], T::P), ("caller", &[T::String], T::String)]
    };
    demo(declarations, move |name, body| {
        let argument = body.param(0);
        let value = match name {
            "caller" => {
                let signature = body.signatures["id"].clone();
                let owner = match call_type {
                    CallType::OtherDeclarationsTypeParameter => body.signatures["caller"].clone(),
                    _ => signature.clone(),
                };
                let ty = match call_type {
                    CallType::Argument => body.ty(T::String),
                    CallType::ListOfArgument => body.ty(T::ListString),
                    CallType::NullableArgument => body.ty(T::NullableString),
                    CallType::MarkedCalleeTypeParameter => {
                        body.arena.push_type(KlibIrType::Simple {
                            classifier: KlibIrSymbol {
                                kind: KlibIrSymbolKind::TypeParameter,
                                signature: KlibIrSignature::TypeParameter {
                                    owner: signature.clone(),
                                    index: 0,
                                },
                            },
                            nullability: KlibIrNullability::MarkedNullable,
                            arguments: Vec::new(),
                            annotations: Vec::new(),
                            abbreviation: None,
                        })
                    }
                    CallType::ListOfCalleeTypeParameter => {
                        let formal = body.arena.push_type(KlibIrType::Simple {
                            classifier: KlibIrSymbol {
                                kind: KlibIrSymbolKind::TypeParameter,
                                signature: KlibIrSignature::TypeParameter {
                                    owner: signature.clone(),
                                    index: 0,
                                },
                            },
                            nullability: KlibIrNullability::NotSpecified,
                            arguments: Vec::new(),
                            annotations: Vec::new(),
                            abbreviation: None,
                        });
                        body.arena.push_type(T::ListP.klib_applied(vec![
                            KlibIrTypeArgument::Type {
                                variance: T::ListP.variance(),
                                ty: formal,
                            },
                        ]))
                    }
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
                let type_argument = match call_type {
                    CallType::UnappliedCalleeTypeParameter => None,
                    CallType::MarkedCalleeTypeParameter | CallType::NullableArgument => {
                        Some(body.ty(T::NullableString))
                    }
                    _ => Some(body.ty(T::String)),
                };
                body.arena.push_expr(
                    Some(ty),
                    KlibIrExprKind::Call {
                        access: KlibIrMemberAccess {
                            symbol: KlibIrSymbol {
                                kind: KlibIrSymbolKind::Function,
                                signature: KlibIrSignature::Public(signature),
                            },
                            arguments: KlibIrArguments::Flat(vec![Some(argument)]),
                            type_arguments: vec![type_argument],
                            origin: None,
                        },
                        super_qualifier: None,
                    },
                )
            }
            _ => argument,
        };
        Some(vec![body.ret(value)])
    })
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

#[test]
fn a_call_typed_through_its_callees_own_type_parameter_lowers_as_one_typed_by_its_argument() {
    let current = lowered(CallType::ListOfArgument).expect("the current form lowers");
    assert_eq!(lowered(CallType::ListOfCalleeTypeParameter), Ok(current));
}

#[test]
fn a_marked_callee_type_parameter_is_read_as_the_nullable_argument() {
    let current = lowered(CallType::NullableArgument).expect("the current form lowers");
    assert_eq!(lowered(CallType::MarkedCalleeTypeParameter), Ok(current));
}

#[test]
fn a_callee_type_parameter_the_call_does_not_apply_declines() {
    assert_eq!(
        lowered(CallType::UnappliedCalleeTypeParameter),
        Err("the KLIB body of `demo.caller` \
             (it uses a type parameter its declaration does not bind)"
            .to_owned())
    );
}

/// `fun <P> again(value: Any?): List<P>` calling itself as `again<List<P>>(value)`, serialized as a
/// current producer writes it: typed `List<List<P>>`, the callee's result with `P` substituted.
/// The call names the body's own `P`, which the argument already speaks in.
fn self_call() -> Demo {
    demo(&[("again", &[T::NullableAny], T::ListP)], |_, body| {
        let argument = body.param(0);
        let signature = body.signatures["again"].clone();
        let list = body.ty(T::ListP);
        let result = body
            .arena
            .push_type(T::ListP.klib_applied(vec![KlibIrTypeArgument::Type {
                variance: T::ListP.variance(),
                ty: list,
            }]));
        let call = body.arena.push_expr(
            Some(result),
            KlibIrExprKind::Call {
                access: KlibIrMemberAccess {
                    symbol: KlibIrSymbol {
                        kind: KlibIrSymbolKind::Function,
                        signature: KlibIrSignature::Public(signature),
                    },
                    arguments: KlibIrArguments::Flat(vec![Some(argument)]),
                    type_arguments: vec![Some(list)],
                    origin: None,
                },
                super_qualifier: None,
            },
        );
        let argument = body.param(0);
        let value = body.type_operator(KlibIrTypeOperator::Cast, argument, T::ListP);
        Some(vec![KlibIrStatement::Expression(call), body.ret(value)])
    })
}

#[test]
fn a_call_of_the_body_itself_keeps_its_own_type_parameter() {
    let demo = self_call();
    let mut unit = DependencyBodyUnit::default();
    let function = demo
        .lower(&mut unit, "again", &["again"])
        .unwrap_or_else(|_| panic!("{}", demo.declined("again", &["again"])));
    validated(unit.ir());
    // The formal's identity is minted from a process-wide counter, so its number is not pinned.
    let lowered = lowered_body(&unit, function);
    let (_, tail) = lowered
        .split_once("metadata-tp:")
        .expect("the formal is named");
    let digits = tail.chars().take_while(char::is_ascii_digit).count();
    let formal = &tail[..digits];
    assert_eq!(
        lowered.replace(&format!("metadata-tp:{formal}"), "metadata-tp:N"),
        "scope {scope {ImplicitCoercion<Obj(TypeName(\"kotlin/collections/List\"), [Obj(TypeName(\"kotlin/collections/List\"), [TyParam(\"\\0metadata-tp:N\", Nullable(Obj(TypeName(\"kotlin/Any\"), [])))])])>(call again(v0!: kotlin/Any?)): Obj(TypeName(\"kotlin/collections/List\"), [Obj(TypeName(\"kotlin/collections/List\"), [TyParam(\"\\0metadata-tp:N\", Nullable(Obj(TypeName(\"kotlin/Any\"), [])))])]); return@Some(0) written CastNonNull<Obj(TypeName(\"kotlin/collections/List\"), [TyParam(\"\\0metadata-tp:N\", Nullable(Obj(TypeName(\"kotlin/Any\"), [])))])>(v0!: kotlin/Any?): Obj(TypeName(\"kotlin/collections/List\"), [TyParam(\"\\0metadata-tp:N\", Nullable(Obj(TypeName(\"kotlin/Any\"), [])))]): Nothing}: Nothing}"
    );
}
