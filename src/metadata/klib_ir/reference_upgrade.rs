//! The rich form of a function reference serialized by a producer older than Kotlin 2.4.
//!
//! Kotlin 2.4 serializes a function reference as an `IrRichFunctionReference`: its bound values,
//! the reflected declaration, the function-type member it implements, and an `invoke` function
//! that forwards its parameters to the referenced declaration. Older producers wrote a plain
//! `IrFunctionReference` instead, and kotlinc's `UpgradeCallableReferences` turns that form into
//! the rich one when it reads such a library. The decoder does the same, so every consumer of a
//! decoded body meets one reference form whichever compiler produced the library.
//!
//! Only a plain reference is upgraded: one without an adaptation origin, whose type is a
//! non-suspend function type (`FunctionN` or `KFunctionN`) with every type argument given, and which
//! binds at most one receiver and no regular argument. A constructor also requires an exact
//! reflection symbol and one unbound slot per invocation parameter. An adapted reference of a
//! producer older than Kotlin 2.3 is a block of its adapter function and a plain reference to it;
//! it upgrades to the rich reference that invokes the adapter. Other references keep their
//! serialized form.

use crate::libraries::function_classifiers;

use super::semantic_types::classifier_name;
use super::symbols::{KlibIrSignature, KlibIrSymbol, KlibIrSymbolKind};
use super::tree::{
    KlibIrArena, KlibIrArguments, KlibIrBody, KlibIrDeclarationBase, KlibIrExpr, KlibIrExprId,
    KlibIrExprKind, KlibIrFunction, KlibIrFunctionId, KlibIrMemberAccess, KlibIrNullability,
    KlibIrParameter, KlibIrStatement, KlibIrType, KlibIrTypeArgument, KlibIrTypeId,
};

/// The origin kotlinc gives an adapted function reference and the block that declares its adapter.
const ADAPTED_ORIGIN: &str = "ADAPTED_FUNCTION_REFERENCE";

/// The origin kotlinc gives the `invoke` function of a rich reference.
const INVOKE_ORIGIN: &str = "LOCAL_FUNCTION_FOR_LAMBDA";

/// The rich form of the legacy reference `access` of type `ty`, or `None` when the reference is
/// not a plain one. `local` allocates a fresh file-local identity for each synthesized
/// declaration.
pub(super) fn upgrade(
    arena: &mut KlibIrArena,
    ty: Option<KlibIrTypeId>,
    access: &KlibIrMemberAccess,
    reflection_target: Option<&KlibIrSymbol>,
    local: &mut impl FnMut() -> KlibIrSignature,
) -> Option<KlibIrExprKind> {
    if access.origin.is_some() {
        return None;
    }
    let (overridden, parameter_types, result) = reference_type(arena, ty?)?;
    let bound = match access.symbol.kind {
        KlibIrSymbolKind::Function => {
            if matches!(access.symbol.signature, KlibIrSignature::FileLocal { .. })
                && !access.type_arguments.is_empty()
                && (reflection_target != Some(&access.symbol)
                    || !unbound_arguments(&access.arguments, parameter_types.len()))
            {
                return None;
            }
            bound_values(&access.arguments)?
        }
        KlibIrSymbolKind::Constructor
            if reflection_target == Some(&access.symbol)
                && access.type_arguments.is_empty()
                && unbound_arguments(&access.arguments, parameter_types.len()) =>
        {
            Vec::new()
        }
        _ => return None,
    };
    let mut parameters = Vec::with_capacity(bound.len() + parameter_types.len());
    for value in &bound {
        parameters.push((arena.expr(*value).ty?, "receiver".to_owned()));
    }
    parameters.extend(
        parameter_types
            .into_iter()
            .enumerate()
            .map(|(index, ty)| (ty, format!("p{index}"))),
    );
    let invoke = invoke_function(arena, access, parameters, result, local);
    Some(KlibIrExprKind::RichFunctionReference {
        bound_values: bound,
        reflection_target: Some(reflection_target.unwrap_or(&access.symbol).clone()),
        overridden,
        invoke,
        flags: 0,
        origin: None,
    })
}

/// The rich form of the adapted reference a producer older than Kotlin 2.3 serialized as a block:
/// the local adapter function that converts the invocation, then a plain reference to that adapter
/// which reflects the declaration it adapts. The adapter becomes the rich reference's `invoke`.
/// Only a reference that binds nothing, of a non-suspend function type with every type argument
/// given, is upgraded.
pub(super) fn upgrade_adapted_block(
    arena: &KlibIrArena,
    ty: Option<KlibIrTypeId>,
    kind: &KlibIrExprKind,
) -> Option<KlibIrExprKind> {
    let KlibIrExprKind::Block {
        statements,
        origin: Some(origin),
    } = kind
    else {
        return None;
    };
    let [KlibIrStatement::Function(adapter), KlibIrStatement::Expression(reference)] =
        statements.as_slice()
    else {
        return None;
    };
    let reference = arena.expr(*reference);
    let KlibIrExprKind::FunctionReference {
        access,
        reflection_target: Some(reflection_target),
    } = &reference.kind
    else {
        return None;
    };
    if origin != ADAPTED_ORIGIN
        || access.origin.as_deref() != Some(ADAPTED_ORIGIN)
        || access.symbol != arena.function(*adapter).base.symbol
        || !bound_values(&access.arguments)?.is_empty()
    {
        return None;
    }
    Some(KlibIrExprKind::RichFunctionReference {
        bound_values: Vec::new(),
        reflection_target: Some(reflection_target.clone()),
        overridden: function_invocation(arena, ty?)?,
        invoke: *adapter,
        flags: 0,
        origin: Some(ADAPTED_ORIGIN.to_owned()),
    })
}

/// The `invoke` member of the non-suspend function type `ty`, which every type argument gives.
fn function_invocation(arena: &KlibIrArena, ty: KlibIrTypeId) -> Option<KlibIrSymbol> {
    let KlibIrType::Simple {
        classifier,
        nullability,
        arguments,
        ..
    } = arena.ty(ty)
    else {
        return None;
    };
    let KlibIrSignature::Public(class) = &classifier.signature else {
        return None;
    };
    if classifier.kind != KlibIrSymbolKind::Class
        || *nullability == KlibIrNullability::MarkedNullable
    {
        return None;
    }
    let family = function_classifiers::classifier(classifier_name(class).ok()?)?;
    if family.is_reflective()
        || family.is_suspend()
        || arguments.len() != family.arity() + 1
        || arguments
            .iter()
            .any(|argument| matches!(argument, KlibIrTypeArgument::Star))
    {
        return None;
    }
    let operands = (0..family.arity())
        .map(|index| format!("1:{index}"))
        .collect::<Vec<_>>()
        .join(";");
    Some(KlibIrSymbol {
        kind: KlibIrSymbolKind::Function,
        signature: KlibIrSignature::Public(
            class.member_function("invoke", &format!("invoke({operands}){{}}")),
        ),
    })
}

/// The `invoke` member the reference type implements, its invocation parameter types and its
/// result type, for a non-null, non-suspend `FunctionN` or `KFunctionN` with every type argument
/// given. A producer that retypes a reference as the plain function type, as the Compose compiler
/// does for a composable function value, leaves the member of that very class as the one the
/// reference implements.
fn reference_type(
    arena: &KlibIrArena,
    ty: KlibIrTypeId,
) -> Option<(KlibIrSymbol, Vec<KlibIrTypeId>, KlibIrTypeId)> {
    let KlibIrType::Simple {
        classifier,
        nullability,
        arguments,
        ..
    } = arena.ty(ty)
    else {
        return None;
    };
    let KlibIrSignature::Public(class) = &classifier.signature else {
        return None;
    };
    if classifier.kind != KlibIrSymbolKind::Class
        || *nullability == KlibIrNullability::MarkedNullable
    {
        return None;
    }
    let family = function_classifiers::classifier(classifier_name(class).ok()?)?;
    if family.is_suspend() || arguments.len() != family.arity() + 1 {
        return None;
    }
    let mut types = arguments
        .iter()
        .map(|argument| match argument {
            KlibIrTypeArgument::Type { ty, .. } => Some(*ty),
            KlibIrTypeArgument::Star => None,
        })
        .collect::<Option<Vec<_>>>()?;
    let result = types.pop()?;
    let operands = (0..family.arity())
        .map(|index| format!("1:{index}"))
        .collect::<Vec<_>>()
        .join(";");
    let overridden = KlibIrSymbol {
        kind: KlibIrSymbolKind::Function,
        signature: KlibIrSignature::Public(
            class.member_function("invoke", &format!("invoke({operands}){{}}")),
        ),
    };
    Some((overridden, types, result))
}

/// The receiver a legacy reference binds, if any. A reference that binds two receivers or a
/// regular argument has no plain rich form.
fn bound_values(arguments: &KlibIrArguments) -> Option<Vec<KlibIrExprId>> {
    match arguments {
        KlibIrArguments::Split {
            dispatch_receiver,
            extension_receiver,
            values,
        } => {
            if values.iter().any(Option::is_some) {
                return None;
            }
            match (dispatch_receiver, extension_receiver) {
                (Some(_), Some(_)) => None,
                (receiver, None) | (None, receiver) => Some(receiver.iter().copied().collect()),
            }
        }
        KlibIrArguments::Flat(values) => {
            let bound = values.iter().take_while(|value| value.is_some()).count();
            if bound > 1 || values[bound..].iter().any(Option::is_some) {
                return None;
            }
            Some(values.iter().flatten().copied().collect())
        }
    }
}

fn unbound_arguments(arguments: &KlibIrArguments, arity: usize) -> bool {
    let values = match arguments {
        KlibIrArguments::Flat(values)
        | KlibIrArguments::Split {
            dispatch_receiver: None,
            extension_receiver: None,
            values,
        } => values,
        _ => return false,
    };
    values.len() == arity && values.iter().all(Option::is_none)
}

/// `fun <name>(parameters): result = target(parameters)`: the function the rich reference
/// invokes, forwarding every parameter in order (in Kotlin 2.4's one-argument-per-parameter
/// layout, which places a receiver first).
fn invoke_function(
    arena: &mut KlibIrArena,
    access: &KlibIrMemberAccess,
    parameters: Vec<(KlibIrTypeId, String)>,
    result: KlibIrTypeId,
    local: &mut impl FnMut() -> KlibIrSignature,
) -> KlibIrFunctionId {
    let symbol = KlibIrSymbol {
        kind: KlibIrSymbolKind::Function,
        signature: local(),
    };
    let parameters = parameters
        .into_iter()
        .map(|(ty, name)| KlibIrParameter {
            base: base(
                KlibIrSymbol {
                    kind: KlibIrSymbolKind::ValueParameter,
                    signature: local(),
                },
                "DEFINED",
            ),
            name,
            ty,
            vararg_element_type: None,
            default_value: None,
        })
        .collect::<Vec<_>>();
    let forwarded = parameters
        .iter()
        .map(|parameter| {
            Some(push(
                arena,
                Some(parameter.ty),
                KlibIrExprKind::GetValue {
                    symbol: parameter.base.symbol.clone(),
                    origin: None,
                },
            ))
        })
        .collect();
    let forwarding = KlibIrMemberAccess {
        symbol: access.symbol.clone(),
        arguments: KlibIrArguments::Flat(forwarded),
        type_arguments: access.type_arguments.clone(),
        origin: None,
    };
    let kind = if access.symbol.kind == KlibIrSymbolKind::Constructor {
        KlibIrExprKind::ConstructorCall {
            access: forwarding,
            constructor_type_arguments: 0,
        }
    } else {
        KlibIrExprKind::Call {
            access: forwarding,
            super_qualifier: None,
        }
    };
    let call = push(arena, Some(result), kind);
    let nothing = nothing_type(arena);
    let returned = push(
        arena,
        Some(nothing),
        KlibIrExprKind::Return {
            target: symbol.clone(),
            value: call,
        },
    );
    let name = match (&access.symbol.kind, &access.symbol.signature) {
        (KlibIrSymbolKind::Constructor, _) => Some("invoke".to_owned()),
        (_, KlibIrSignature::Public(signature)) => {
            signature.declaration().segments().last().cloned()
        }
        _ => None,
    };
    let id = KlibIrFunctionId(u32::try_from(arena.functions.len()).expect("arena fits u32"));
    arena.functions.push(KlibIrFunction {
        base: base(symbol, INVOKE_ORIGIN),
        name: name.unwrap_or_else(|| "<anonymous>".to_owned()),
        constructor: false,
        type_parameters: Vec::new(),
        dispatch_receiver: None,
        context_parameters: Vec::new(),
        extension_receiver: None,
        regular_parameters: parameters,
        return_type: result,
        overridden: Vec::new(),
        companion_extension_class: None,
        prepared_inline_file: None,
        body: Some(KlibIrBody::Block(vec![KlibIrStatement::Expression(
            returned,
        )])),
    });
    id
}

fn base(symbol: KlibIrSymbol, origin: &str) -> KlibIrDeclarationBase {
    KlibIrDeclarationBase {
        symbol,
        origin: origin.to_owned(),
        flags: 0,
        annotations: Vec::new(),
    }
}

fn push(arena: &mut KlibIrArena, ty: Option<KlibIrTypeId>, kind: KlibIrExprKind) -> KlibIrExprId {
    let id = KlibIrExprId(u32::try_from(arena.exprs.len()).expect("arena fits u32"));
    arena.exprs.push(KlibIrExpr { ty, kind });
    id
}

/// `kotlin.Nothing`, the type of a `return`.
fn nothing_type(arena: &mut KlibIrArena) -> KlibIrTypeId {
    let id = KlibIrTypeId(u32::try_from(arena.types.len()).expect("arena fits u32"));
    arena.types.push(KlibIrType::Simple {
        classifier: KlibIrSymbol {
            kind: KlibIrSymbolKind::Class,
            signature: KlibIrSignature::Public(
                crate::metadata::id_signature::KlibPublicIdSignature::classifier(
                    crate::types::KOTLIN_NOTHING,
                ),
            ),
        },
        nullability: KlibIrNullability::NotSpecified,
        arguments: Vec::new(),
        annotations: Vec::new(),
        abbreviation: None,
    });
    id
}

#[cfg(test)]
#[path = "reference_upgrade/tests.rs"]
mod tests;
