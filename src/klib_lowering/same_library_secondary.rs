//! Secondary constructors of a class private to its library.
//!
//! A class's primary constructor delegates to its superclass and initializes the instance. Each
//! secondary constructor delegates to another constructor of the same class, then runs its own
//! statements. A private class is installed with all of its constructors, and a construction
//! selects one of them by its place: 0 for the primary, `n` for the `n`th secondary.

use super::constructor_calls::{
    constructor_arguments, require_constructor_kind, ConstructorDeclaration,
};
use super::decline::KlibBodyDeclineReason;
use super::function_lowering::{local_initializer_header, FunctionHeader};
use super::klib_types::{semantic_type_in, KlibTypeParameters};
use super::same_library_class::{
    constructor_access, constructor_parameters, ConstructorParameters,
};
use crate::fx_hash::HashSet;
use crate::ir::IrConstructorAccess;
use crate::libraries::KlibBodyClassParameters;
use crate::metadata::klib_ir::tree::{
    KlibIrArena, KlibIrBody, KlibIrClass, KlibIrExprId, KlibIrExprKind, KlibIrFunction,
    KlibIrMember, KlibIrMemberAccess, KlibIrParameter, KlibIrStatement,
};
use crate::metadata::klib_ir::{KlibIrSignature, KlibIrSymbolKind};
use crate::types::{Ty, TypeName};

/// The constructors of a class: the one that delegates to its superclass, and the ones that
/// delegate to another constructor of the class.
pub(super) struct LocalConstructors<'a> {
    pub(super) primary: &'a KlibIrFunction,
    pub(super) secondaries: Vec<&'a KlibIrFunction>,
}

/// A secondary constructor, authenticated and not yet installed.
pub(super) struct PreparedLocalSecondary<'a> {
    pub(super) function: &'a KlibIrFunction,
    pub(super) declaration: ConstructorDeclaration,
    pub(super) access: IrConstructorAccess,
    /// The private function that runs the statements after the delegation. It takes the
    /// constructor's parameters, as the constructor numbers them.
    pub(super) header: FunctionHeader,
    pub(super) params: Vec<Ty>,
    /// The constructor of the same class it delegates to, and the serialized argument it passes
    /// for each of that constructor's parameters.
    pub(super) target: &'a KlibIrSignature,
    pub(super) arguments: Vec<Option<KlibIrExprId>>,
    pub(super) statements: &'a [KlibIrStatement],
}

/// What authenticating a secondary constructor reads of its class.
pub(super) struct SecondaryClass<'a, 'b> {
    pub(super) arena: &'a KlibIrArena,
    pub(super) classifier: TypeName,
    pub(super) parameters: &'b KlibBodyClassParameters,
    pub(super) receiver: &'a KlibIrParameter,
    pub(super) self_type: Ty,
    pub(super) types: &'b KlibTypeParameters,
    pub(super) resolve:
        &'b dyn Fn(&KlibIrSignature) -> Result<Option<TypeName>, KlibBodyDeclineReason>,
}

/// The constructors of `class`. A class with one constructor is built by it; with several, one
/// delegates to the superclass and every other one to a constructor of the class.
pub(super) fn constructors<'a>(
    arena: &'a KlibIrArena,
    class: &'a KlibIrClass,
) -> Result<LocalConstructors<'a>, KlibBodyDeclineReason> {
    let all = class
        .members
        .iter()
        .filter_map(|member| match member {
            KlibIrMember::Function(id) => Some(arena.function(*id)),
            _ => None,
        })
        .filter(|function| function.constructor)
        .collect::<Vec<_>>();
    if let [only] = all.as_slice() {
        return Ok(LocalConstructors {
            primary: only,
            secondaries: Vec::new(),
        });
    }
    let own = all
        .iter()
        .map(|function| &function.base.symbol.signature)
        .collect::<HashSet<_>>();
    let (secondaries, primaries): (Vec<_>, Vec<_>) = all.into_iter().partition(|function| {
        delegation(arena, function).is_some_and(|access| own.contains(&access.symbol.signature))
    });
    match primaries.as_slice() {
        [primary] => Ok(LocalConstructors {
            primary,
            secondaries,
        }),
        _ => Err(KlibBodyDeclineReason::UnsupportedOperation(
            "a non-public class without exactly one constructor that delegates to its superclass",
        )),
    }
}

/// The delegation a constructor's body starts with.
fn delegation<'a>(
    arena: &'a KlibIrArena,
    function: &'a KlibIrFunction,
) -> Option<&'a KlibIrMemberAccess> {
    let KlibIrBody::Block(statements) = function.body.as_ref()? else {
        return None;
    };
    let KlibIrStatement::Expression(first) = statements.first()? else {
        return None;
    };
    match &arena.expr(*first).kind {
        KlibIrExprKind::DelegatingConstructorCall(access) => Some(access),
        _ => None,
    }
}

/// The secondary constructor `function`: its parameters, the constructor it delegates to with the
/// arguments it passes, and the statements it runs after.
pub(super) fn prepare<'a>(
    class: &SecondaryClass<'a, '_>,
    function: &'a KlibIrFunction,
) -> Result<PreparedLocalSecondary<'a>, KlibBodyDeclineReason> {
    let arena = class.arena;
    require_constructor_kind(function)?;
    if function.dispatch_receiver.is_some() {
        return Err(KlibBodyDeclineReason::UnsupportedDeclaration(
            "a secondary constructor of an inner class",
        ));
    }
    if function.extension_receiver.is_some()
        || !function.context_parameters.is_empty()
        || !function.overridden.is_empty()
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
    let ConstructorParameters {
        params, defaults, ..
    } = constructor_parameters(arena, function, class.types, class.resolve)?;
    let header = local_initializer_header(
        function,
        class.receiver,
        class.self_type,
        None,
        arena,
        class.types,
        class.resolve,
    )?;
    let access = delegation(arena, function).ok_or_else(|| {
        mismatch("a secondary constructor does not delegate before its own statements")
    })?;
    if access.symbol.kind != KlibIrSymbolKind::Constructor {
        return Err(mismatch("a delegation's symbol is not a constructor"));
    }
    // A delegation within the class applies the class's own formals.
    let own_formals = class
        .parameters
        .formals
        .get(..class.parameters.own_count)
        .ok_or_else(|| mismatch("a class lists more own type parameters than formals"))?;
    let applied = access
        .type_arguments
        .iter()
        .map(|argument| {
            let argument = argument
                .ok_or_else(|| mismatch("a delegation within the class omits a type argument"))?;
            semantic_type_in(arena, class.types, argument, class.resolve)
        })
        .collect::<Result<Vec<_>, _>>()?;
    if applied != own_formals {
        return Err(mismatch(
            "a delegation within the class applies other type arguments than the class's own",
        ));
    }
    let Some(KlibIrBody::Block(statements)) = &function.body else {
        return Err(mismatch("a secondary constructor has no block body"));
    };
    Ok(PreparedLocalSecondary {
        function,
        declaration: ConstructorDeclaration::local(
            class.classifier,
            params.clone(),
            class.parameters.clone(),
            defaults.into_iter().collect(),
        ),
        access: constructor_access(function),
        header,
        params,
        target: &access.symbol.signature,
        arguments: constructor_arguments(access, false)?,
        statements: &statements[1..],
    })
}

fn mismatch(detail: &str) -> KlibBodyDeclineReason {
    KlibBodyDeclineReason::SignatureMismatch(detail.to_owned())
}
