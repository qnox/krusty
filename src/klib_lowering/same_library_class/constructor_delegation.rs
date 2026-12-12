//! The exact constructor graph of a same-library class.

use super::{
    constructor_access, constructor_parameters, local_initializer_header, mismatch, unsupported,
    ConstructorDeclaration, FunctionHeader, KlibBodyDeclineReason, KlibIrArena, KlibIrClass,
    KlibIrFunction, KlibIrMember, KlibIrSignature, LocalConstructor, Ty,
};
use crate::fx_hash::{HashMap, HashSet};
use crate::ir::IrConstructorTarget;
use crate::klib_lowering::constructor_calls::constructor_arguments;
use crate::klib_lowering::klib_types::{semantic_type_in, KlibTypeParameters};
use crate::metadata::klib_ir::tree::{KlibIrBody, KlibIrExprId, KlibIrExprKind, KlibIrStatement};
use crate::types::TypeName;

pub(in super::super) struct PreparedSecondary<'a> {
    pub(in super::super) function: &'a KlibIrFunction,
    pub(in super::super) header: FunctionHeader,
    pub(in super::super) constructor: LocalConstructor,
    pub(in super::super) target: IrConstructorTarget,
    pub(in super::super) target_params: Vec<Ty>,
    pub(in super::super) arguments: Vec<Option<KlibIrExprId>>,
    pub(in super::super) statements: &'a [KlibIrStatement],
}

fn constructors<'a>(
    arena: &'a KlibIrArena,
    class: &'a KlibIrClass,
) -> impl Iterator<Item = &'a KlibIrFunction> {
    class.members.iter().filter_map(|member| match member {
        KlibIrMember::Function(id) => {
            let function = arena.function(*id);
            function.constructor.then_some(function)
        }
        _ => None,
    })
}

/// The constructor which initializes the class. A sole constructor also covers a class that
/// declares one secondary constructor reaching its superclass directly.
pub(in super::super) fn initializing_constructor<'a>(
    arena: &'a KlibIrArena,
    class: &'a KlibIrClass,
) -> Result<&'a KlibIrFunction, KlibBodyDeclineReason> {
    let mut declared = constructors(arena, class);
    let first = declared
        .next()
        .ok_or_else(|| mismatch("a constructor's class has no declared constructor"))?;
    let mut primary = first.is_primary_constructor().then_some(first);
    let mut multiple = false;
    for function in declared {
        multiple = true;
        if function.is_primary_constructor() && primary.replace(function).is_some() {
            return Err(mismatch(
                "a class declares more than one primary constructor",
            ));
        }
    }
    if multiple {
        primary.ok_or_else(|| {
            unsupported("a non-public class with multiple constructors and no primary constructor")
        })
    } else {
        Ok(first)
    }
}

pub(super) fn validate_constructor(
    function: &KlibIrFunction,
    inner: bool,
) -> Result<(), KlibBodyDeclineReason> {
    super::require_constructor_kind(function)?;
    if function.extension_receiver.is_some()
        || !function.context_parameters.is_empty()
        || function.companion_extension_class.is_some()
        || !function.overridden.is_empty()
        || function.dispatch_receiver.is_some() != inner
    {
        return Err(KlibBodyDeclineReason::UnsupportedDeclaration(
            "a constructor receiver or context",
        ));
    }
    if !function.type_parameters.is_empty() {
        return Err(KlibBodyDeclineReason::UnsupportedDeclaration(
            "constructor-owned type parameters",
        ));
    }
    Ok(())
}

pub(super) struct SecondaryScope<'a> {
    pub(super) primary: &'a KlibIrFunction,
    pub(super) declaration: &'a ConstructorDeclaration,
    pub(super) self_type: Ty,
    pub(super) outer: Option<Ty>,
    pub(super) own_formals: &'a [Ty],
    pub(super) types: &'a KlibTypeParameters,
    pub(super) resolve:
        &'a dyn Fn(&KlibIrSignature) -> Result<Option<TypeName>, KlibBodyDeclineReason>,
}

pub(super) fn prepare_secondaries<'a>(
    arena: &'a KlibIrArena,
    class: &'a KlibIrClass,
    scope: SecondaryScope<'_>,
) -> Result<Vec<PreparedSecondary<'a>>, KlibBodyDeclineReason> {
    let declared = constructors(arena, class)
        .filter(|function| !std::ptr::eq(*function, scope.primary))
        .collect::<Vec<_>>();
    if declared.is_empty() {
        return Ok(Vec::new());
    }
    if crate::metadata::semantic::class_kind(class.base.flags) == crate::libraries::TypeKind::Object
    {
        return Err(mismatch("an object declares a secondary constructor"));
    }
    let receiver = class
        .this_receiver
        .as_ref()
        .ok_or_else(|| mismatch("a class initializer has no instance receiver"))?;
    let mut slots = HashMap::default();
    for (ordinal, function) in std::iter::once(scope.primary)
        .chain(declared.iter().copied())
        .enumerate()
    {
        let ordinal = u32::try_from(ordinal).expect("a constructor ordinal fits u32");
        if slots
            .insert(&function.base.symbol, (ordinal, function))
            .is_some()
        {
            return Err(mismatch("a class declares a constructor identity twice"));
        }
    }
    let secondaries = declared
        .into_iter()
        .enumerate()
        .map(|(index, function)| {
            validate_constructor(function, scope.outer.is_some())?;
            if semantic_type_in(arena, scope.types, function.return_type, scope.resolve)?
                != scope.self_type
            {
                return Err(mismatch("a constructor result is not its declared class application"));
            }
            if let (Some(expected), Some(outer)) = (scope.outer, &function.dispatch_receiver) {
                if semantic_type_in(arena, scope.types, outer.ty, scope.resolve)? != expected {
                    return Err(mismatch("an inner class constructor receives another outer instance"));
                }
            }
            let header = local_initializer_header(
                function, receiver, scope.self_type, scope.outer, arena, scope.types, scope.resolve,
            )?;
            let parameters = constructor_parameters(arena, function, scope.types, scope.resolve)?;
            let declaration = scope.declaration.with_local_parameters(
                scope.outer.into_iter().chain(parameters.params).collect(),
                std::iter::repeat_n(false, usize::from(scope.outer.is_some()))
                    .chain(parameters.defaults)
                    .collect(),
            );
            let Some(KlibIrBody::Block(statements)) = &function.body else {
                return Err(unsupported("a secondary constructor without a block body"));
            };
            let Some((KlibIrStatement::Expression(delegate), statements)) = statements.split_first() else {
                return Err(mismatch("a secondary constructor does not delegate"));
            };
            let KlibIrExprKind::DelegatingConstructorCall(access) = &arena.expr(*delegate).kind else {
                return Err(mismatch("a secondary constructor does not delegate before its own statements"));
            };
            let (ordinal, target) = slots.get(&access.symbol).copied().ok_or_else(|| {
                mismatch("a secondary constructor does not delegate to a constructor of its class")
            })?;
            let applied = access.type_arguments.iter().map(|argument| {
                let argument = argument
                    .ok_or_else(|| mismatch("a delegation within the class omits a type argument"))?;
                semantic_type_in(arena, scope.types, argument, scope.resolve)
            }).collect::<Result<Vec<_>, _>>()?;
            if applied != scope.own_formals {
                return Err(mismatch("a delegation within the class applies other type arguments than the class's own"));
            }
            let arguments = constructor_arguments(access, scope.outer.is_some())?;
            let params = constructor_parameters(arena, target, scope.types, scope.resolve)?;
            let (prefix, actual) = arguments.split_at_checked(usize::from(scope.outer.is_some()))
                .ok_or_else(|| mismatch("an inner class's delegation passes no outer instance"))?;
            if let [argument] = prefix {
                let operand = argument.and_then(|id| match &arena.expr(id).kind {
                    KlibIrExprKind::GetValue { symbol, .. } => Some(symbol),
                    _ => None,
                });
                if operand != function.dispatch_receiver.as_ref().map(|outer| &outer.base.symbol) {
                    return Err(mismatch("an inner class's delegation does not forward its own outer instance"));
                }
            }
            if actual.len() != params.params.len()
                || actual.iter().zip(params.defaults).any(|(argument, default)| argument.is_none() && !default)
            {
                return Err(mismatch("a delegation within the class omits a parameter without a declared default"));
            }
            Ok(PreparedSecondary {
                function,
                header,
                constructor: LocalConstructor {
                    declaration,
                    target: IrConstructorTarget {
                        ordinal: u32::try_from(index + 1).expect("a constructor ordinal fits u32"),
                        access: constructor_access(function),
                    },
                    object: false,
                },
                target: IrConstructorTarget { ordinal, access: constructor_access(target) },
                target_params: params.params,
                arguments,
                statements,
            })
        })
        .collect::<Result<Vec<_>, _>>()?;
    for secondary in &secondaries {
        let mut path = HashSet::default();
        let mut target = secondary.constructor.target.ordinal;
        while let Some(index) = target.checked_sub(1) {
            if !path.insert(target) {
                return Err(mismatch("a secondary constructor delegation is cyclic"));
            }
            target = secondaries[index as usize].target.ordinal;
        }
    }
    Ok(secondaries)
}
