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
use crate::metadata::klib_ir::tree::{
    KlibIrExprId, KlibIrExprKind, KlibIrMemberAccess, KlibIrStatement,
};
use crate::metadata::klib_ir::KlibIrSymbol;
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

/// The constructor which initializes the class: the one whose delegation leaves the class, to its
/// superclass. Every other constructor reaches it through `this(...)`. Whether the source declared
/// it as the primary constructor is not part of the contract, so a class of secondary constructors
/// only is initialized by its one constructor that delegates to the superclass.
pub(in super::super) fn initializing_constructor<'a>(
    arena: &'a KlibIrArena,
    class: &'a KlibIrClass,
) -> Result<&'a KlibIrFunction, KlibBodyDeclineReason> {
    let own = constructors(arena, class)
        .map(|function| &function.base.symbol)
        .collect::<HashSet<_>>();
    let mut leaving = None;
    let mut declared = 0usize;
    for function in constructors(arena, class) {
        declared += 1;
        let delegation = super::super::constructor_calls::secondary_body(arena, function)?;
        let reaches_own = delegation.is_some_and(|(access, _)| own.contains(&access.symbol));
        if !reaches_own && leaving.replace(function).is_some() {
            return Err(unsupported(
                "a non-public class with several constructors delegating to its superclass",
            ));
        }
    }
    match (leaving, declared) {
        (_, 0) => Err(mismatch(
            "a constructor's class has no declared constructor",
        )),
        (Some(function), _) => Ok(function),
        (None, _) => Err(mismatch("every constructor of a class delegates within it")),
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
    let mut slots = HashMap::default();
    for (ordinal, function) in std::iter::once(scope.primary)
        .chain(declared.iter().copied())
        .enumerate()
    {
        let target = IrConstructorTarget {
            ordinal: u32::try_from(ordinal).expect("a constructor ordinal fits u32"),
            access: constructor_access(function),
        };
        if slots
            .insert(&function.base.symbol, (target, function))
            .is_some()
        {
            return Err(mismatch("a class declares a constructor identity twice"));
        }
    }
    let secondaries = declared
        .into_iter()
        .map(|function| prepare_secondary(arena, class, &scope, &slots, function))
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

type Slots<'a> = HashMap<&'a KlibIrSymbol, (IrConstructorTarget, &'a KlibIrFunction)>;

fn prepare_secondary<'a>(
    arena: &'a KlibIrArena,
    class: &'a KlibIrClass,
    scope: &SecondaryScope<'_>,
    slots: &Slots<'_>,
    function: &'a KlibIrFunction,
) -> Result<PreparedSecondary<'a>, KlibBodyDeclineReason> {
    validate_constructor(function, scope.outer.is_some())?;
    if semantic_type_in(arena, scope.types, function.return_type, scope.resolve)? != scope.self_type
    {
        return Err(mismatch(
            "a constructor result is not its declared class application",
        ));
    }
    if let (Some(expected), Some(outer)) = (scope.outer, &function.dispatch_receiver) {
        if semantic_type_in(arena, scope.types, outer.ty, scope.resolve)? != expected {
            return Err(mismatch(
                "an inner class constructor receives another outer instance",
            ));
        }
    }
    let receiver = class
        .this_receiver
        .as_ref()
        .ok_or_else(|| mismatch("a class initializer has no instance receiver"))?;
    let header = local_initializer_header(
        function,
        receiver,
        scope.self_type,
        scope.outer,
        arena,
        scope.types,
        scope.resolve,
    )?;
    let parameters = constructor_parameters(arena, function, scope.types, scope.resolve)?;
    let declaration = scope.declaration.with_local_parameters(
        scope.outer.into_iter().chain(parameters.params).collect(),
        std::iter::repeat_n(false, usize::from(scope.outer.is_some()))
            .chain(parameters.defaults)
            .collect(),
    );
    let (access, statements) = super::super::constructor_calls::secondary_body(arena, function)?
        .ok_or_else(|| unsupported("a secondary constructor without a block body"))?;
    let (target, target_function) = slots.get(&access.symbol).copied().ok_or_else(|| {
        mismatch("a secondary constructor does not delegate to a constructor of its class")
    })?;
    let parameters = constructor_parameters(arena, target_function, scope.types, scope.resolve)?;
    let arguments = authenticated_arguments(arena, scope, function, access, &parameters.defaults)?;
    Ok(PreparedSecondary {
        function,
        header,
        constructor: LocalConstructor {
            declaration,
            target: slots[&function.base.symbol].0,
            object: false,
        },
        target,
        target_params: parameters.params,
        arguments,
        statements,
    })
}

fn authenticated_arguments(
    arena: &KlibIrArena,
    scope: &SecondaryScope<'_>,
    function: &KlibIrFunction,
    access: &KlibIrMemberAccess,
    defaults: &[bool],
) -> Result<Vec<Option<KlibIrExprId>>, KlibBodyDeclineReason> {
    let applied = access
        .type_arguments
        .iter()
        .map(|argument| {
            let argument = argument
                .ok_or_else(|| mismatch("a delegation within the class omits a type argument"))?;
            semantic_type_in(arena, scope.types, argument, scope.resolve)
        })
        .collect::<Result<Vec<_>, _>>()?;
    if applied != scope.own_formals {
        return Err(mismatch(
            "a delegation within the class applies other type arguments than the class's own",
        ));
    }
    let arguments = constructor_arguments(access, scope.outer.is_some())?;
    let (prefix, actual) = arguments
        .split_at_checked(usize::from(scope.outer.is_some()))
        .ok_or_else(|| mismatch("an inner class's delegation passes no outer instance"))?;
    if let [argument] = prefix {
        let operand = argument.and_then(|id| match &arena.expr(id).kind {
            KlibIrExprKind::GetValue { symbol, .. } => Some(symbol),
            _ => None,
        });
        if operand
            != function
                .dispatch_receiver
                .as_ref()
                .map(|outer| &outer.base.symbol)
        {
            return Err(mismatch(
                "an inner class's delegation does not forward its own outer instance",
            ));
        }
    }
    if actual.len() != defaults.len() {
        return Err(mismatch(
            "a delegation within the class passes another number of arguments",
        ));
    }
    if actual
        .iter()
        .zip(defaults)
        .any(|(argument, default)| argument.is_none() && !*default)
    {
        return Err(mismatch(
            "a delegation within the class omits a parameter without a declared default",
        ));
    }
    Ok(arguments)
}
