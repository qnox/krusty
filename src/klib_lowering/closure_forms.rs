//! Serialized closure forms shared by emitted-body preparation and common lowering.

use crate::ir::IrCapturingCallable;
use crate::metadata::klib_ir::tree::KlibIrType;
use crate::metadata::klib_ir::tree::{
    KlibIrArena, KlibIrBody, KlibIrExpr, KlibIrExprKind, KlibIrFunctionId,
};
use crate::metadata::klib_ir::{KlibIrSignature, KlibIrSymbol, KlibIrSymbolKind};

pub(super) fn source_form(origin: Option<&str>) -> Option<IrCapturingCallable> {
    match origin {
        Some("LAMBDA") => Some(IrCapturingCallable::Lambda),
        Some("ANONYMOUS_FUNCTION") => Some(IrCapturingCallable::AnonymousFunction),
        // An adapted callable reference runs the function kotlinc synthesized for it: a closure
        // over the adapter's own parameters, which holds every conversion the reference applies.
        Some(ADAPTER_ORIGIN | SUSPEND_CONVERSION_ADAPTER_ORIGIN) => {
            Some(IrCapturingCallable::Lambda)
        }
        _ => None,
    }
}

/// The origin of an adapted function reference, as Kotlin 2.3 serializes it.
const ADAPTED_REFERENCE_ORIGIN: &str = "ADAPTED_FUNCTION_REFERENCE";

/// The origin of the function an adapted callable reference invokes.
const ADAPTER_ORIGIN: &str = "ADAPTER_FOR_CALLABLE_REFERENCE";

/// The origin of the function that converts a function-typed value to a suspend function type: it
/// forwards its invocation to the value, which the conversion binds.
const SUSPEND_CONVERSION_ADAPTER_ORIGIN: &str = "ADAPTER_FOR_SUSPEND_CONVERSION";

/// The conversions a function reference reports: suspend, `Unit` and `vararg`. A reference holding
/// one of them, or filling a default argument, runs a function that converts its invocation.
const REFERENCE_CONVERSIONS: u64 = 1 | 2 | 4;

/// The flag of a function reference to a lambda whose receiver restricts suspension
/// (`@RestrictsSuspension`). The restriction is the frontend's, and no target emits anything for it
/// but the JVM's choice of suspend-lambda base class, so a lambda carrying only it is unbound.
const RESTRICTED_SUSPENSION: u64 = 8;

pub(super) fn unbound_rich_reference(kind: &KlibIrExprKind) -> bool {
    matches!(kind, KlibIrExprKind::RichFunctionReference {
        bound_values, reflection_target, flags, ..
    } if bound_values.is_empty()
        && reflection_target.is_none()
        && *flags & !RESTRICTED_SUSPENSION == 0)
}

/// A reference to a declaration whose `invoke` is the inlined body of that declaration: kotlinc
/// inlined the forwarded call into the wrapper, so no forwarding call remains to authenticate. The
/// wrapper is an ordinary lambda over its own parameters.
pub(super) fn inlined_declaration_reference(arena: &KlibIrArena, expression: &KlibIrExpr) -> bool {
    let KlibIrExprKind::RichFunctionReference {
        bound_values,
        reflection_target: Some(_),
        invoke,
        flags,
        origin: None,
        ..
    } = &expression.kind
    else {
        return false;
    };
    bound_values.is_empty()
        && *flags & !RESTRICTED_SUSPENSION == 0
        && arena.function(*invoke).base.origin == INLINED_WRAPPER_ORIGIN
        && matches!(&arena.function(*invoke).body, Some(KlibIrBody::Block(statements))
            if matches!(statements.as_slice(), [crate::metadata::klib_ir::tree::KlibIrStatement::Expression(returned)]
                if matches!(&arena.expr(*returned).kind, KlibIrExprKind::Return { value, .. }
                    if matches!(arena.expr(*value).kind, KlibIrExprKind::ReturnableBlock { .. }))))
        && super::callable_references::declaration_reference(arena, expression).is_none()
}

/// The origin of the function kotlinc gives a reference's `invoke`.
const INLINED_WRAPPER_ORIGIN: &str = "LOCAL_FUNCTION_FOR_LAMBDA";

/// A reference to a declaration whose invocation kotlinc adapts to the expected function type: it
/// is a plain function value of that type, not a reflective one, and its serialized `invoke` is
/// the adapter that drops a result for `Unit`, fills defaults and collects a `vararg`. The adapter
/// is a closure that forwards to the reflected declaration.
pub(super) fn adapted_rich_reference(arena: &KlibIrArena, expression: &KlibIrExpr) -> bool {
    let KlibIrExprKind::RichFunctionReference {
        bound_values,
        reflection_target,
        invoke,
        flags,
        origin,
        ..
    } = &expression.kind
    else {
        return false;
    };
    let adapter = arena.function(*invoke).base.origin.as_str();
    // A reference to a declaration is adapted by its own adapter. A function-typed value converted
    // to a suspend function type has no declaration: its adapter forwards to the one bound value.
    let adapts = if reflection_target.is_some() {
        // Kotlin 2.3 marks the reference itself as adapted; 2.4 leaves that to its `invoke`.
        origin
            .as_deref()
            .is_none_or(|origin| origin == ADAPTED_REFERENCE_ORIGIN)
            && adapter == ADAPTER_ORIGIN
    } else {
        bound_values.len() == 1 && adapter == SUSPEND_CONVERSION_ADAPTER_ORIGIN
    };
    // At most one value is bound, as a receiver, and `invoke` takes it first.
    adapts
        && bound_values.len() <= 1
        && *flags & !(REFERENCE_CONVERSIONS | RESTRICTED_SUSPENSION) == 0
        && expression
            .ty
            .is_some_and(|ty| super::klib_types::closure_type_arity(arena, ty).is_some())
}

/// A reached closure implementation whose serialized form common lowering emits. This checks the
/// outer function class without binding its arguments: enclosing generic parameters remain valid.
/// Capture mutability and complete header/type agreement are still checked in the enclosing frame
/// by body lowering. This edge grants no intrinsic authority or admission of those later checks.
pub(crate) fn emitted_closure_function(
    arena: &KlibIrArena,
    expression: &KlibIrExpr,
) -> Option<KlibIrFunctionId> {
    if let Some(reference) = super::callable_references::declaration_reference(arena, expression) {
        return Some(reference.invoke);
    }
    if !matches!(
        expression.kind,
        KlibIrExprKind::FunctionExpression { .. } | KlibIrExprKind::RichFunctionReference { .. }
    ) {
        return None;
    }
    // A lambda converted to a functional interface has the interface's class type, and
    // implements the interface method its reference overrides rather than a function invocation.
    let shape = super::klib_types::closure_type_arity(arena, expression.ty?);
    let suspend = shape.is_some_and(|(_, suspend)| suspend);
    let (function, origin) = match &expression.kind {
        KlibIrExprKind::FunctionExpression { function, origin } if shape.is_some() => {
            (*function, origin.as_deref())
        }
        KlibIrExprKind::RichFunctionReference {
            invoke,
            overridden,
            origin,
            ..
        } if unbound_rich_reference(&expression.kind)
            || adapted_rich_reference(arena, expression)
            || inlined_declaration_reference(arena, expression) =>
        {
            let KlibIrSignature::Public(signature) = &overridden.signature else {
                return None;
            };
            // A function-typed reference overrides its function class's invocation at the type's
            // arity. A lambda converted to an interface overrides a member of no function class.
            let implements = match shape {
                Some((arity, suspend)) => {
                    let invocation = if suspend {
                        super::klib_types::suspend_function_invocation_arity(signature)
                    } else {
                        super::klib_types::function_invocation_arity(signature)
                    };
                    invocation == Some(arity)
                }
                None => !super::klib_types::is_function_classifier_member(signature),
            };
            if overridden.kind != KlibIrSymbolKind::Function || !implements {
                return None;
            }
            (*invoke, closure_origin(arena, expression, origin))
        }
        _ => return None,
    };
    source_form(origin)?;
    let declaration = arena.function(function);
    // A suspend closure is a suspend function exactly when its type is a suspend function type.
    (!declaration.constructor
        && (declaration.base.flags & crate::metadata::function_flags::IS_SUSPEND != 0) == suspend
        && matches!(declaration.body, Some(KlibIrBody::Block(_))))
    .then_some(function)
}

/// The serialized form that owns the closure `expression` is: its own origin, or the adapter's for
/// an adapted reference.
pub(super) fn closure_origin<'a>(
    arena: &'a KlibIrArena,
    expression: &KlibIrExpr,
    origin: &'a Option<String>,
) -> Option<&'a str> {
    match (&expression.kind, origin) {
        (KlibIrExprKind::RichFunctionReference { invoke, .. }, _)
            if adapted_rich_reference(arena, expression) =>
        {
            Some(arena.function(*invoke).base.origin.as_str())
        }
        // The wrapper of an inlined declaration reference is an ordinary lambda.
        (KlibIrExprKind::RichFunctionReference { .. }, _)
            if inlined_declaration_reference(arena, expression) =>
        {
            Some("LAMBDA")
        }
        _ => origin.as_deref(),
    }
}

/// The functional interface an emitted closure is converted to: a lambda of the interface's class
/// type, which implements the interface method its reference overrides. Its checked SAM
/// declaration is frozen with the conversions of function values.
pub(crate) fn converted_closure<'a>(
    arena: &'a KlibIrArena,
    expression: &KlibIrExpr,
) -> Option<&'a KlibIrSymbol> {
    if !matches!(
        expression.kind,
        KlibIrExprKind::RichFunctionReference { .. }
    ) || super::callable_references::declaration_reference(arena, expression).is_some()
    {
        return None;
    }
    let ty = expression.ty?;
    if super::klib_types::closure_type_arity(arena, ty).is_some() {
        return None;
    }
    emitted_closure_function(arena, expression)?;
    match arena.ty(ty) {
        KlibIrType::Simple { classifier, .. } => Some(classifier),
        _ => None,
    }
}
