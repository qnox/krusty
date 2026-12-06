//! Authenticate Kotlin/Native's generic compiler intrinsics from the target stdlib.

use super::{KlibIntrinsicShape, exact_type, string_annotation};
use crate::libraries::{CallablePlacement, CompilerIntrinsic, ExternalCallableKind};
use crate::metadata::semantic::{KotlinFunction, KotlinFunctionTypeShape, KotlinType};
use crate::types::{Ty, type_name};

pub(super) fn authenticate(
    placement: CallablePlacement,
    declaration: &KotlinFunction,
) -> Option<KlibIntrinsicShape> {
    native_continuation(placement, declaration)
        .or_else(|| integer_conversion(placement, declaration))
}

fn integer_conversion(
    placement: CallablePlacement,
    declaration: &KotlinFunction,
) -> Option<KlibIntrinsicShape> {
    if placement != CallablePlacement::Package(type_name("kotlinx/cinterop"))
        || declaration.name != "convert"
        || !declaration.is_external
        || !declaration.is_inline
        || declaration.is_expect
        || declaration.is_suspend
        || declaration.context_count != 0
        || !declaration.context_kinds.is_empty()
        || declaration.vararg.is_some()
        || !declaration.params.is_empty()
    {
        return None;
    }
    let [formal] = declaration.formals.as_slice() else {
        return None;
    };
    if !formal.reified
        || formal
            .bounds
            .iter()
            .any(|bound| !exact_type(bound, "kotlin/Any"))
        || !matches!(&declaration.ret, KotlinType::Param { id, nullable: false, .. } if *id == formal.id)
        || string_annotation(
            &declaration.annotation_applications,
            type_name("kotlin/native/internal/TypedIntrinsic"),
            "kind",
        ) != Some("INTEROP_CONVERT")
    {
        return None;
    }
    let receiver = declaration.receiver.as_ref()?;
    let operand = [
        ("kotlin/Byte", Ty::Byte),
        ("kotlin/Short", Ty::Short),
        ("kotlin/Int", Ty::Int),
        ("kotlin/Long", Ty::Long),
        ("kotlin/UByte", Ty::UByte),
        ("kotlin/UShort", Ty::UShort),
        ("kotlin/UInt", Ty::UInt),
        ("kotlin/ULong", Ty::ULong),
    ]
    .into_iter()
    .find_map(|(classifier, ty)| exact_type(receiver, classifier).then_some(ty))?;
    Some(KlibIntrinsicShape {
        operation: CompilerIntrinsic::NativeIntegerConversion { operand },
        kind: ExternalCallableKind::Extension,
        receiver: Some(operand),
        params: vec![operand],
        ret: Ty::obj_name(crate::types::wk::any()),
    })
}

/// Native's two continuation intrinsics in `kotlin.native.internal`, which kotlinc's
/// pre-serialization inliner leaves in a KLIB body that expanded
/// `suspendCoroutineUninterceptedOrReturn<T>`: the external `getContinuation<T>(): Continuation<T>`
/// and the external suspend `returnIfSuspended<T>(argument: Any?): T`. Each has exactly one type
/// parameter, which its result states.
fn native_continuation(
    placement: CallablePlacement,
    declaration: &KotlinFunction,
) -> Option<KlibIntrinsicShape> {
    if placement != CallablePlacement::Package(type_name("kotlin/native/internal"))
        || !declaration.is_external
        || declaration.is_inline
        || declaration.is_expect
        || declaration.receiver.is_some()
        || declaration.context_count != 0
        || !declaration.context_kinds.is_empty()
        || declaration.vararg.is_some()
        || declaration
            .param_defaults
            .iter()
            .any(|defaulted| *defaulted)
    {
        return None;
    }
    let [formal] = declaration.formals.as_slice() else {
        return None;
    };
    if formal.reified {
        return None;
    }
    let names_formal = |ty: &KotlinType| matches!(ty, KotlinType::Param { id, nullable: false, .. } if *id == formal.id);
    let entry = string_annotation(
        &declaration.annotation_applications,
        type_name("kotlin/native/internal/TypedIntrinsic"),
        "kind",
    )?;
    let any = Ty::nullable(Ty::obj_name(crate::types::wk::any()));
    let (operation, params) = match entry {
        "GET_CONTINUATION"
            if !declaration.is_suspend
                && declaration.params.is_empty()
                && matches!(
                    &declaration.ret,
                    KotlinType::Class {
                        internal,
                        args,
                        nullable: false,
                        shape: KotlinFunctionTypeShape {
                            receiver: false,
                            context_count: 0,
                            suspend: false,
                        },
                    } if internal == "kotlin/coroutines/Continuation"
                        && matches!(args.as_slice(), [argument] if names_formal(argument))
                ) =>
        {
            (CompilerIntrinsic::CurrentContinuation, Vec::new())
        }
        "RETURN_IF_SUSPENDED"
            if declaration.is_suspend
                && matches!(
                    declaration.params.as_slice(),
                    [KotlinType::Class { internal, args, nullable: true, .. }]
                        if internal == "kotlin/Any" && args.is_empty()
                )
                && names_formal(&declaration.ret) =>
        {
            (CompilerIntrinsic::ReturnIfSuspended, vec![any])
        }
        _ => return None,
    };
    // The result names the declaration's own type parameter, which each call binds: the shape
    // records it as the erased reference a call's type argument substitutes.
    let ret = match operation {
        CompilerIntrinsic::CurrentContinuation => {
            Ty::obj_args("kotlin/coroutines/Continuation", &[any])
        }
        _ => any,
    };
    Some(KlibIntrinsicShape {
        operation,
        kind: ExternalCallableKind::TopLevel,
        receiver: None,
        params,
        ret,
    })
}
