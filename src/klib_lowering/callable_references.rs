//! Exact serialized declaration references and their unadapted invocation wrappers.

use crate::libraries::function_classifiers;
use crate::metadata::klib_ir::tree::{
    KlibIrArena, KlibIrArguments, KlibIrBody, KlibIrExpr, KlibIrExprId, KlibIrExprKind,
    KlibIrFunctionId, KlibIrMemberAccess, KlibIrNullability, KlibIrParameter, KlibIrStatement,
    KlibIrType, KlibIrTypeOperator,
};
use crate::metadata::klib_ir::{KlibIrSignature, KlibIrSymbolKind};
use crate::types::{Ty, TyKind};

pub(super) struct DeclarationReference<'a> {
    pub(super) invoke: KlibIrFunctionId,
    /// The serialized target: a public declaration, or a function private to its file.
    pub(super) target: &'a KlibIrSignature,
    pub(super) access: &'a KlibIrMemberAccess,
    /// The forwarding call the wrapper returns.
    pub(super) call: KlibIrExprId,
    pub(super) arity: usize,
    pub(super) receiver: Option<BoundReceiver<'a>>,
    /// Whether the forwarding call passes the wrapper's first parameter as the dispatch receiver
    /// of a member, when its layout says so. A 2.4 call lists every argument in the callee's
    /// parameter order, so only the linked declaration tells whether its first one is a receiver.
    pub(super) dispatch: Option<bool>,
    /// The wrapper's `return` of the forwarding call.
    pub(super) returned: KlibIrExprId,
}

pub(super) struct BoundReceiver<'a> {
    pub(super) operand: KlibIrExprId,
    pub(super) parameter: &'a KlibIrParameter,
}

/// The same admission owns preparation and lowering. A reflection target alone does not prove
/// that the wrapper forwards its exact bound and invocation inputs without adaptation or effects.
pub(super) fn declaration_reference<'a>(
    arena: &'a KlibIrArena,
    expression: &'a KlibIrExpr,
) -> Option<DeclarationReference<'a>> {
    let KlibIrExprKind::RichFunctionReference {
        bound_values,
        reflection_target: Some(target),
        overridden,
        invoke,
        flags: 0,
        origin,
    } = &expression.kind
    else {
        return None;
    };
    let constructor = target.kind == KlibIrSymbolKind::Constructor;
    if bound_values.len() > 1
        || !matches!(
            target.kind,
            KlibIrSymbolKind::Function | KlibIrSymbolKind::Constructor
        )
        || constructor && (!bound_values.is_empty() || origin.is_some())
    {
        return None;
    }
    // Only a function can be private to its file: a constructor is always a public declaration.
    if !matches!(
        (&target.signature, constructor),
        (KlibIrSignature::Public(_), _) | (KlibIrSignature::FileLocal { .. }, false)
    ) {
        return None;
    }
    let KlibIrType::Simple {
        classifier,
        nullability,
        arguments,
        ..
    } = arena.ty(expression.ty?)
    else {
        return None;
    };
    let KlibIrSignature::Public(classifier_signature) = &classifier.signature else {
        return None;
    };
    if classifier.kind != KlibIrSymbolKind::Class
        || *nullability == KlibIrNullability::MarkedNullable
    {
        return None;
    }
    let classifier_name = super::klib_types::classifier_name(classifier_signature).ok()?;
    let family = function_classifiers::classifier(classifier_name)?;
    if (!family.is_reflective() && family.is_suspend()) || arguments.len() != family.arity() + 1 {
        return None;
    }
    let KlibIrSignature::Public(invocation) = &overridden.signature else {
        return None;
    };
    // A reflective type inherits the invocation of its function classifier; a plain function
    // type declares it.
    let invoked = if family.is_reflective() {
        super::klib_types::reference_invocation_arity(invocation, family.is_suspend())
    } else {
        super::klib_types::function_invocation_arity(invocation)
    };
    if overridden.kind != KlibIrSymbolKind::Function
        || super::klib_types::member_owner(invocation).ok()? != classifier_name
        || invoked != Some(family.arity())
    {
        return None;
    }
    let function = arena.function(*invoke);
    let bound_count = bound_values.len();
    // A reference to a suspend declaration is a `KSuspendFunctionN`, whose wrapper is suspend.
    if function.constructor
        || (function.base.flags & crate::metadata::function_flags::IS_SUSPEND != 0)
            != family.is_suspend()
        || !function.type_parameters.is_empty()
        || function.dispatch_receiver.is_some()
        || !function.context_parameters.is_empty()
        || function.extension_receiver.is_some()
        || function.regular_parameters.len() != family.arity() + bound_count
        || function.regular_parameters.iter().any(|parameter| {
            parameter.default_value.is_some() || parameter.vararg_element_type.is_some()
        })
    {
        return None;
    }
    let Some(KlibIrBody::Block(statements)) = &function.body else {
        return None;
    };
    let [KlibIrStatement::Expression(returned)] = statements.as_slice() else {
        return None;
    };
    let KlibIrExprKind::Return {
        target: owner,
        value,
    } = &arena.expr(*returned).kind
    else {
        return None;
    };
    if owner != &function.base.symbol {
        return None;
    }
    let call = arena.expr(*value);
    let access = match &call.kind {
        KlibIrExprKind::Call {
            access,
            super_qualifier: None,
        } if !constructor => access,
        KlibIrExprKind::ConstructorCall {
            access,
            constructor_type_arguments: 0,
        } if constructor && call.ty == Some(function.return_type) && access.origin.is_none() => {
            access
        }
        _ => return None,
    };
    // A public generic function binds provider formals this admission does not yet reflect; only
    // a function private to its file, whose formals the unit itself declares, is generic. A
    // constructor's type arguments are its class's application, which its call lowering binds.
    if &access.symbol != target
        || (!access.type_arguments.is_empty()
            && !constructor
            && matches!(target.signature, KlibIrSignature::Public(_)))
    {
        return None;
    }
    // A generic function private to its file is reflected only from the exact serialized forms:
    // every type argument written, no receiver, origin or dispatch slot.
    let private_generic = matches!(target.signature, KlibIrSignature::FileLocal { .. })
        && !access.type_arguments.is_empty();
    if private_generic
        && (!bound_values.is_empty()
            || origin.is_some()
            || access.origin.is_some()
            || access.type_arguments.iter().any(Option::is_none)
            || call.ty != Some(function.return_type))
    {
        return None;
    }
    let receiver = bound_values.first().map(|operand| BoundReceiver {
        operand: *operand,
        parameter: &function.regular_parameters[0],
    });
    let all = function.regular_parameters.as_slice();
    let (values, parameters, dispatch) = match &access.arguments {
        KlibIrArguments::Flat(values) => (values, all, None),
        KlibIrArguments::Split {
            dispatch_receiver: None,
            extension_receiver: None,
            values,
        } if receiver.is_none() => (values, all, None),
        KlibIrArguments::Split {
            dispatch_receiver: None,
            extension_receiver: Some(value),
            values,
        } if receiver
            .as_ref()
            .is_some_and(|bound| reads_parameter(arena, *value, bound.parameter)) =>
        {
            (values, &all[1..], Some(false))
        }
        // A member reference dispatches on its bound receiver or, unbound, on the wrapper's first
        // parameter, which the reference's function type takes as the receiver.
        KlibIrArguments::Split {
            dispatch_receiver: Some(value),
            extension_receiver: None,
            values,
        } if !private_generic
            && all
                .first()
                .is_some_and(|first| reads_parameter(arena, *value, first)) =>
        {
            (values, &all[1..], Some(true))
        }
        _ => return None,
    };
    if values.len() != parameters.len() || constructor && dispatch.is_some() {
        return None;
    }
    for (value, parameter) in values.iter().zip(parameters) {
        let value = (*value)?;
        if !reads_parameter(arena, value, parameter)
            || (constructor || private_generic) && arena.expr(value).ty != Some(parameter.ty)
        {
            return None;
        }
    }
    Some(DeclarationReference {
        returned: *returned,
        invoke: *invoke,
        target: &target.signature,
        access,
        call: *value,
        arity: family.arity(),
        receiver,
        dispatch,
    })
}

/// Whether `value` reads `parameter`. Kotlin 2.4 serializes the bound receiver of an inherited
/// function invocation as an implicit upcast of the parameter read to the function supertype; the
/// cast changes only the static type, never the value, so it still reads the parameter.
fn reads_parameter(arena: &KlibIrArena, value: KlibIrExprId, parameter: &KlibIrParameter) -> bool {
    match &arena.expr(value).kind {
        KlibIrExprKind::GetValue { symbol, .. } => symbol == &parameter.base.symbol,
        KlibIrExprKind::TypeOperator {
            operator: KlibIrTypeOperator::ImplicitCast,
            argument,
            ..
        } => reads_parameter(arena, *argument, parameter),
        _ => false,
    }
}

/// The declared function supertype of one exact reflective application. Nominal reflective
/// occurrences remain nominal; only this authenticated builtins-family projection is admitted.
pub(super) fn function_supertype(actual: Ty, expected: Ty) -> bool {
    matches!(expected.kind(), TyKind::Fun(signature)
        if !signature.suspend && !signature.has_receiver && signature.context_count == 0)
        && function_classifiers::function_reference_type(expected) == Some(actual)
}
