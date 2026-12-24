//! The accessors a serialized property reference reads and writes its property through.
//!
//! A producer without rich callable references in KLIBs names them on the reference itself. One
//! with them serializes a getter (and, for a mutable reference, a setter) function whose body
//! forwards to the accessor; the reference reflects `reflection_target`. Both name the same
//! accessor declarations, which the dependency closure reaches and body lowering links, so one
//! reading serves both.

use crate::metadata::klib_ir::tree::{
    KlibIrArena, KlibIrBody, KlibIrExpr, KlibIrExprKind, KlibIrFunctionId, KlibIrStatement,
    KlibIrTypeOperator,
};
use crate::metadata::klib_ir::KlibIrSymbol;

/// The accessors a reference reaches its property through.
pub(crate) struct ReflectedAccessors<'a> {
    pub(crate) getter: &'a KlibIrSymbol,
    pub(crate) setter: Option<&'a KlibIrSymbol>,
}

/// The accessors `expression` reaches its property through, when it is a property reference
/// naming them: directly, or as the one call its getter and setter functions forward to.
pub(crate) fn reflected_accessors<'a>(
    arena: &'a KlibIrArena,
    expression: &'a KlibIrExpr,
) -> Option<ReflectedAccessors<'a>> {
    match &expression.kind {
        KlibIrExprKind::PropertyReference {
            getter: Some(getter),
            setter,
            ..
        } => Some(ReflectedAccessors {
            getter,
            setter: setter.as_ref(),
        }),
        KlibIrExprKind::RichPropertyReference {
            reflection_target: Some(_),
            getter,
            setter,
            ..
        } => Some(ReflectedAccessors {
            getter: forwarded(arena, *getter)?,
            setter: match setter {
                Some(setter) => Some(forwarded(arena, *setter)?),
                None => None,
            },
        }),
        _ => None,
    }
}

/// The accessor edges of [`reflected_accessors`], for the dependency closure.
pub(crate) fn reflected_accessor_symbols<'a>(
    arena: &'a KlibIrArena,
    expression: &'a KlibIrExpr,
) -> Vec<&'a KlibIrSymbol> {
    reflected_accessors(arena, expression)
        .map(|accessors| {
            std::iter::once(accessors.getter)
                .chain(accessors.setter)
                .collect()
        })
        .unwrap_or_default()
}

/// The callee of the one call `function`'s body makes, returning its value or as its only
/// statement.
fn forwarded(arena: &KlibIrArena, function: KlibIrFunctionId) -> Option<&KlibIrSymbol> {
    let Some(KlibIrBody::Block(statements)) = &arena.function(function).body else {
        return None;
    };
    let [KlibIrStatement::Expression(only)] = statements.as_slice() else {
        return None;
    };
    let mut call = match &arena.expr(*only).kind {
        KlibIrExprKind::Return { value, .. } => arena.expr(*value),
        _ => arena.expr(*only),
    };
    // A generic class's accessor returns the property at the class's type parameters, which the
    // reference's function, taking the class at star projections, casts to them implicitly: to
    // the function's own declared result, and nothing else.
    if let KlibIrExprKind::TypeOperator {
        operator: KlibIrTypeOperator::ImplicitCast,
        operand,
        argument,
    } = &call.kind
    {
        if *operand != arena.function(function).return_type {
            return None;
        }
        call = arena.expr(*argument);
    }
    match &call.kind {
        KlibIrExprKind::Call {
            access,
            super_qualifier: None,
        } => Some(&access.symbol),
        _ => None,
    }
}
