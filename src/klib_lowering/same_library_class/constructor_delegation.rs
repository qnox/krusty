//! The exact constructor graph of a same-library class.

use super::super::class_initialization::ConstructorDelegation;
use super::super::constructor_calls::constructor_arguments;
use super::super::klib_types::{semantic_type_in, KlibTypeParameters};
use super::{
    classify_super_access, constructor_access, constructor_parameters, local_initializer_header,
    local_superclass, mismatch, unsupported, ConstructorDeclaration, FunctionHeader,
    KlibBodyDeclineReason, KlibIrArena, KlibIrClass, KlibIrFunction, KlibIrMember, KlibIrSignature,
    LocalClassSource, LocalConstructor, LocalDelegation, LocalInitializerInstance, LocalSuperclass,
    Ty,
};
use crate::fx_hash::{HashMap, HashSet};
use crate::ir::IrConstructorTarget;
use crate::metadata::klib_ir::tree::{
    KlibIrExprId, KlibIrExprKind, KlibIrMemberAccess, KlibIrStatement,
};
use crate::metadata::klib_ir::{KlibIrSymbol, KlibIrSymbolKind};
use crate::types::TypeName;

/// Where a constructor's own delegation goes.
pub(in super::super) enum SecondaryDelegation<'a> {
    /// `this(...)`: a constructor of the same class, which runs the class's initializers.
    This {
        target: IrConstructorTarget,
        target_params: Vec<Ty>,
    },
    /// `super(...)`: the class's superclass, `None` when it is `Any`. The constructor then runs the
    /// class's initializers itself, between the delegation and its own statements.
    Super(Option<LocalSuperclass<'a>>),
}

pub(in super::super) struct PreparedSecondary<'a> {
    pub(in super::super) function: &'a KlibIrFunction,
    pub(in super::super) header: FunctionHeader,
    pub(in super::super) constructor: LocalConstructor,
    pub(in super::super) delegation: SecondaryDelegation<'a>,
    /// The temporaries that evaluate a reordered delegation's arguments, which run before it.
    pub(in super::super) temporaries: &'a [KlibIrStatement],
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

/// The primary constructor of the class, when it declares one. A class of secondary constructors
/// only has none: each of its constructors that leaves the class delegates to the superclass itself
/// and runs the class's initializers.
pub(in super::super) fn primary_constructor<'a>(
    arena: &'a KlibIrArena,
    class: &'a KlibIrClass,
) -> Result<Option<&'a KlibIrFunction>, KlibBodyDeclineReason> {
    let mut primary = None;
    for function in constructors(arena, class) {
        if function.is_primary_constructor() && primary.replace(function).is_some() {
            return Err(mismatch(
                "a class declares more than one primary constructor",
            ));
        }
    }
    Ok(primary)
}

/// The constructor that stands for the class when its declaration is read: the primary one, or the
/// first declared of a class with none.
pub(in super::super) fn initializing_constructor<'a>(
    arena: &'a KlibIrArena,
    class: &'a KlibIrClass,
) -> Result<&'a KlibIrFunction, KlibBodyDeclineReason> {
    match primary_constructor(arena, class)? {
        Some(primary) => Ok(primary),
        None => constructors(arena, class)
            .next()
            .ok_or_else(|| mismatch("a constructor's class has no declared constructor")),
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

pub(super) struct SecondaryScope<'a, 'l> {
    pub(super) source: LocalClassSource<'a, 'l>,
    /// The classifier of the class's same-library or library superclass, `None` for `Any`.
    pub(super) superclass: Option<crate::types::TypeName>,
    /// The primary constructor, if the class declares one.
    pub(super) primary: Option<&'a KlibIrFunction>,
    pub(super) declaration: &'l ConstructorDeclaration,
    pub(super) self_type: Ty,
    pub(super) outer: Option<Ty>,
    pub(super) own_formals: &'l [Ty],
    pub(super) types: &'l KlibTypeParameters,
    pub(super) resolve:
        &'l dyn Fn(&KlibIrSignature) -> Result<Option<TypeName>, KlibBodyDeclineReason>,
}

pub(super) fn prepare_secondaries<'a>(
    arena: &'a KlibIrArena,
    class: &'a KlibIrClass,
    scope: SecondaryScope<'a, '_>,
) -> Result<Vec<PreparedSecondary<'a>>, KlibBodyDeclineReason> {
    let declared = constructors(arena, class)
        .filter(|function| {
            scope
                .primary
                .is_none_or(|primary| !std::ptr::eq(*function, primary))
        })
        .collect::<Vec<_>>();
    if declared.is_empty() {
        return Ok(Vec::new());
    }
    if crate::metadata::semantic::class_kind(class.base.flags) == crate::libraries::TypeKind::Object
    {
        return Err(mismatch("an object declares a secondary constructor"));
    }
    // A primary constructor takes place 0; a class without one numbers its constructors from 1.
    let mut slots = HashMap::default();
    for (ordinal, function) in scope
        .primary
        .into_iter()
        .chain(declared.iter().copied())
        .enumerate()
        .map(|(index, function)| (index + usize::from(scope.primary.is_none()), function))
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
    // A chain of `this(...)` delegations ends at a constructor that leaves the class.
    for secondary in &secondaries {
        let mut path = HashSet::default();
        let mut current = secondary;
        while let SecondaryDelegation::This { target, .. } = &current.delegation {
            if !path.insert(target.ordinal) {
                return Err(mismatch("a secondary constructor delegation is cyclic"));
            }
            let Some(index) = target.ordinal.checked_sub(1) else {
                break;
            };
            current = &secondaries[index as usize];
        }
    }
    Ok(secondaries)
}

type Slots<'a> = HashMap<&'a KlibIrSymbol, (IrConstructorTarget, &'a KlibIrFunction)>;

fn prepare_secondary<'a>(
    arena: &'a KlibIrArena,
    class: &'a KlibIrClass,
    scope: &SecondaryScope<'a, '_>,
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
        true,
        LocalInitializerInstance {
            receiver,
            receiver_ty: scope.self_type,
            outer: scope.outer,
        },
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
    let ConstructorDelegation {
        prefix,
        access,
        statements,
    } = super::super::constructor_calls::secondary_body(arena, function)?
        .ok_or_else(|| unsupported("a secondary constructor without a block body"))?;
    let constructor = LocalConstructor {
        declaration,
        target: slots[&function.base.symbol].0,
        object: false,
    };
    let Some(&(target, target_function)) = slots.get(&access.symbol) else {
        let base = SecondaryBase {
            function,
            header,
            constructor,
        };
        return prepare_superclass_delegating(
            arena,
            class,
            scope,
            base,
            (prefix, access),
            statements,
        );
    };
    let parameters = constructor_parameters(arena, target_function, scope.types, scope.resolve)?;
    let arguments = authenticated_arguments(arena, scope, function, access, &parameters.defaults)?;
    Ok(PreparedSecondary {
        function,
        header,
        constructor,
        delegation: SecondaryDelegation::This {
            target,
            target_params: parameters.params,
        },
        temporaries: prefix,
        arguments,
        statements,
    })
}

struct SecondaryBase<'a> {
    function: &'a KlibIrFunction,
    header: FunctionHeader,
    constructor: LocalConstructor,
}

/// A constructor that leaves the class: it delegates to the superclass, then runs the class's
/// instance initializer, then its own statements.
fn prepare_superclass_delegating<'a>(
    arena: &'a KlibIrArena,
    class: &'a KlibIrClass,
    scope: &SecondaryScope<'a, '_>,
    base: SecondaryBase<'a>,
    (temporaries, access): (&'a [KlibIrStatement], &'a KlibIrMemberAccess),
    statements: &'a [KlibIrStatement],
) -> Result<PreparedSecondary<'a>, KlibBodyDeclineReason> {
    if access.symbol.kind != KlibIrSymbolKind::Constructor {
        return Err(mismatch(
            "a secondary constructor does not delegate to a constructor of its class",
        ));
    }
    let [KlibIrStatement::Expression(initialize), rest @ ..] = statements else {
        return Err(mismatch(
            "a constructor leaving its class does not initialize its own instance",
        ));
    };
    if !matches!(
        &arena.expr(*initialize).kind,
        KlibIrExprKind::InstanceInitializerCall(initialized) if *initialized == class.base.symbol
    ) {
        return Err(mismatch(
            "a constructor leaving its class does not initialize its own instance",
        ));
    }
    let delegation = classify_super_access(access, scope.source.validate_root)?;
    let superclass = local_superclass(
        scope.source,
        LocalDelegation {
            delegation,
            superclass: scope.superclass,
        },
    )?;
    let arguments = superclass
        .as_ref()
        .map(|superclass| superclass.arguments.clone())
        .unwrap_or_default();
    let SecondaryBase {
        function,
        header,
        constructor,
    } = base;
    Ok(PreparedSecondary {
        function,
        header,
        constructor,
        delegation: SecondaryDelegation::Super(superclass),
        temporaries,
        arguments,
        statements: rest,
    })
}

fn authenticated_arguments(
    arena: &KlibIrArena,
    scope: &SecondaryScope<'_, '_>,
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
