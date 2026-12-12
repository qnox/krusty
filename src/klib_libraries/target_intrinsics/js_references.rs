//! Compiler-owned conversions declared by the selected Wasm JS stdlib.

use crate::libraries::{CallablePlacement, CompilerIntrinsic, ExternalCallableKind};
use crate::types::{type_name, Ty};

use super::{
    exact_type, string_annotation, KlibIntrinsicShape, SignedFunction, TargetIntrinsicPlatform,
};
use crate::metadata::semantic::KotlinType;

pub(in super::super) fn authenticate(
    platform: Option<TargetIntrinsicPlatform>,
    placement: CallablePlacement,
    signed: &SignedFunction,
) -> Option<KlibIntrinsicShape> {
    let declaration = &signed.declaration;
    let signature = &signed.signature;
    if platform != Some(TargetIntrinsicPlatform::Wasm)
        || placement != CallablePlacement::Package(type_name("kotlin/js"))
        || signature.package().segments() != ["kotlin", "js"]
        || signature.mask() != 0
        || declaration.is_external
        || declaration.is_expect
        || declaration.is_suspend
        || declaration.is_inline
        || declaration.context_count != 0
        || !declaration.context_kinds.is_empty()
        || !declaration.params.is_empty()
    {
        return None;
    }
    let [formal] = declaration.formals.as_slice() else {
        return None;
    };
    let [bound] = formal.bounds.as_slice() else {
        return None;
    };
    if formal.reified {
        return None;
    }
    let formal_type = |ty: &KotlinType| matches!(ty, KotlinType::Param { id, nullable: false, .. } if *id == formal.id);
    let reference_type = |ty: &KotlinType| {
        matches!(ty, KotlinType::Class { internal, args, nullable: false, .. }
            if internal == "kotlin/js/JsReference" && matches!(args.as_slice(), [arg] if formal_type(arg)))
    };
    let receiver = declaration.receiver.as_ref()?;
    let js_any = type_name("kotlin/js/JsAny");
    let any_value = Ty::ty_param(&formal.name, Ty::obj_name(crate::types::wk::any()));
    let reference = Ty::obj_args_name(type_name("kotlin/js/JsReference"), &[any_value]);
    let (operation, param, ret) = match signature.member_id()? {
        0xf94e622f3e8c69c7
            if signature.declaration().segments() == ["toJsReference"]
                && exact_type(bound, "kotlin/Any")
                && formal_type(receiver)
                && reference_type(&declaration.ret)
                && string_annotation(
                    &declaration.annotation_applications,
                    type_name("kotlin/wasm/internal/WasmOp"),
                    "name",
                ) == Some("EXTERN_EXTERNALIZE") =>
        {
            (CompilerIntrinsic::JsReferenceCreate, any_value, reference)
        }
        // This declaration calls the stdlib's no-arg returnArgumentIfItIsKotlinAny
        // codegen marker, which returns the converted receiver from the enclosing function.
        0xdb4d846754c95140
            if signature.declaration().segments() == ["get"]
                && exact_type(bound, "kotlin/Any")
                && reference_type(receiver)
                && formal_type(&declaration.ret) =>
        {
            (CompilerIntrinsic::JsReferenceGet, reference, any_value)
        }
        0xbd723e6e8236a5a7
            if signature.declaration().segments() == ["unsafeCast"]
                && exact_type(bound, "kotlin/js/JsAny")
                && exact_type(receiver, "kotlin/js/JsAny")
                && formal_type(&declaration.ret)
                && declaration
                    .annotations
                    .contains(&type_name("kotlin/wasm/internal/WasmNoOpCast")) =>
        {
            (
                CompilerIntrinsic::JsUncheckedCast,
                Ty::obj_name(js_any),
                Ty::ty_param(&formal.name, Ty::obj_name(js_any)),
            )
        }
        _ => return None,
    };
    Some(KlibIntrinsicShape {
        operation,
        kind: ExternalCallableKind::Extension,
        receiver: None,
        params: vec![param],
        ret,
    })
}
