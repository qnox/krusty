//! Authentication of exact Kotlin/Wasm external JavaScript declarations.

use crate::ir::{IrJsExternal, IrJsExternalOperation, IrJsExternalType};
use crate::klib_libraries::KlibDeclarationBodies;
use crate::libraries::{
    ExternalCallableKind, KlibAccessorRole, KlibBodyCallable, KlibBodyClassContract,
};
use crate::metadata::klib_ir::tree::{
    KlibIrAnnotation, KlibIrArena, KlibIrFunction, KlibIrType, KlibIrTypeId,
};
use crate::metadata::klib_ir::{KlibIrSignature, KlibIrSymbol, KlibIrSymbolKind};
use crate::symbol_source::SymbolSource;
use crate::types::{Ty, TyKind};

use super::decline::KlibBodyDeclineReason;
use super::function_lowering::{
    raw_function_header, raw_function_header_with_class, HeaderPurpose,
};

#[derive(Clone, Debug)]
pub(crate) struct JsExternalDeclaration {
    pub(super) name: String,
    pub(super) operation: IrJsExternal,
    pub(super) receiver: Option<Ty>,
    pub(super) params: Vec<Ty>,
    pub(super) ret: Ty,
}

pub(crate) fn authenticate(
    source: &dyn SymbolSource,
    bodies: &KlibDeclarationBodies,
    selected: KlibBodyCallable<'_>,
) -> Result<Option<JsExternalDeclaration>, KlibBodyDeclineReason> {
    let identity = selected.identity();
    if !bodies.is_wasm_js_module(&identity.module) {
        return Ok(None);
    }
    let global_getter = selected.kind() == ExternalCallableKind::TopLevel
        && selected
            .declaration_modifiers()
            .is_some_and(|flags| flags.property_is_external)
        && selected
            .accessor()
            .is_some_and(|accessor| accessor.role == KlibAccessorRole::Getter);
    let external_method = selected.is_member()
        && selected.accessor().is_none()
        && selected
            .class_contract()
            .is_some_and(|class| class.is_external);
    let (arena, function, operation, header) = if global_getter {
        let (arena, property, setter) = bodies
            .top_level_accessor_property(identity)
            .map_err(mismatch)?
            .ok_or_else(|| mismatch("the external getter has no exact top-level property"))?;
        let getter = property
            .getter
            .filter(|_| !setter)
            .ok_or_else(|| mismatch("the external getter occupies another accessor role"))?;
        let function = arena.function(getter);
        if property.base.flags & crate::metadata::property_flags::IS_EXTERNAL == 0
            || selected
                .accessor()
                .is_none_or(|accessor| accessor.name.as_ref() != property.name.as_str())
            || (function.body.is_some()
                && function.base.origin != super::function_lowering::DEFAULT_PROPERTY_ACCESSOR)
        {
            return Err(mismatch(
                "the serialized property disagrees with the external getter",
            ));
        }
        let file = bodies
            .function_file_annotations(identity)
            .ok_or_else(|| mismatch("the external property has no ordinary serialized file"))?;
        if file.iter().any(module_annotation)
            || property
                .base
                .annotations
                .iter()
                .any(|annotation| module_annotation(&annotation.access.symbol))
            || function.base.annotations.iter().any(|annotation| {
                module_annotation(&annotation.access.symbol)
                    || js_annotation(&annotation.access.symbol, "JsName")
            })
        {
            return Err(unsupported(
                "a JavaScript external property with an explicit module, qualifier or accessor name",
            ));
        }
        let name = external_name(arena, &property.base.annotations, &property.name)?;
        let header = raw_function_header(Some(selected), HeaderPurpose::External, arena, function)?;
        (
            arena,
            function,
            IrJsExternalOperation::GlobalGet { name },
            header,
        )
    } else if external_method {
        let member = super::class_headers::authenticate(selected, bodies)?;
        authenticate_external_class(member.contract, member.class)?;
        super::class_headers::authenticate_receiver(
            member.contract,
            member.arena,
            member.function,
        )?;
        if member.function.body.is_some()
            || member.function.base.origin == "FAKE_OVERRIDE"
            || member
                .function
                .base
                .annotations
                .iter()
                .any(|annotation| module_annotation(&annotation.access.symbol))
        {
            return Err(unsupported(
                "a JavaScript external method with its own implementation, override or module",
            ));
        }
        let name = external_name(
            member.arena,
            &member.function.base.annotations,
            selected.name(),
        )?;
        let header = raw_function_header_with_class(
            Some(selected),
            HeaderPurpose::External,
            member.arena,
            member.function,
            member.types,
        )?;
        (
            member.arena,
            member.function,
            IrJsExternalOperation::Method { name },
            header,
        )
    } else {
        return Ok(None);
    };

    let (params, ret, context_count, extension, receiver) = header.linked_signature();
    if params.len() != function.regular_parameters.len()
        || receiver.is_some() != function.dispatch_receiver.is_some()
        || context_count != 0
        || extension
        || header.suspends()
        || !function.type_parameters.is_empty()
        || function.regular_parameters.iter().any(|parameter| {
            parameter.vararg_element_type.is_some() || parameter.default_value.is_some()
        })
        || (global_getter && (!params.is_empty() || receiver.is_some()))
    {
        return Err(unsupported(
            "a JavaScript external declaration with an unsupported call shape",
        ));
    }
    let mut parameters = Vec::with_capacity(params.len() + usize::from(receiver.is_some()));
    if let Some((ty, serialized)) = receiver.zip(function.dispatch_receiver.as_ref()) {
        parameters.push(crossing(source, bodies, arena, serialized.ty, ty)?);
    }
    for (parameter, &ty) in function.regular_parameters.iter().zip(params) {
        parameters.push(crossing(source, bodies, arena, parameter.ty, ty)?);
    }
    let result = crossing(source, bodies, arena, function.return_type, ret)?;
    Ok(Some(JsExternalDeclaration {
        name: selected.name().to_owned(),
        operation: IrJsExternal {
            operation,
            parameters,
            result,
        },
        receiver,
        params: params.to_vec(),
        ret,
    }))
}

fn crossing(
    source: &dyn SymbolSource,
    bodies: &KlibDeclarationBodies,
    arena: &KlibIrArena,
    raw: KlibIrTypeId,
    ty: Ty,
) -> Result<IrJsExternalType, KlibBodyDeclineReason> {
    let value = ty.non_null();
    if value == Ty::String
        || matches!(
            ty,
            Ty::Unit | Ty::Boolean | Ty::Byte | Ty::Short | Ty::Int | Ty::Float | Ty::Double
        )
    {
        return Ok(IrJsExternalType::Kotlin(ty));
    }
    let class = match value.kind() {
        TyKind::Obj(owner, arguments) if arguments.is_empty() => {
            source.klib_body_class_contract(owner)
        }
        _ => None,
    }
    .filter(|class| class.is_external)
    .ok_or_else(|| unsupported("a JavaScript external declaration with a non-interop type"))?;
    if !matches!(arena.ty(raw), KlibIrType::Simple { classifier, arguments, .. }
        if classifier.kind == KlibIrSymbolKind::Class
            && classifier.signature == KlibIrSignature::Public(class.signature.clone())
            && arguments.is_empty())
    {
        return Err(mismatch(
            "a JavaScript external type has a different serialized classifier identity",
        ));
    }
    let (_, serialized) = bodies
        .class_header(&class.module, &class.signature)
        .map_err(mismatch)?
        .ok_or_else(|| {
            mismatch("a JavaScript external type has no matching serialized classifier")
        })?;
    authenticate_external_class(&class, serialized)?;
    Ok(IrJsExternalType::Reference {
        nullable: value != ty,
    })
}

fn authenticate_external_class(
    class: &KlibBodyClassContract,
    serialized: &crate::metadata::klib_ir::tree::KlibIrClass,
) -> Result<(), KlibBodyDeclineReason> {
    if !class.is_external
        || !crate::metadata::semantic::class_is_external(serialized.base.flags)
        || serialized.base.symbol.kind != KlibIrSymbolKind::Class
        || serialized.base.symbol.signature != KlibIrSignature::Public(class.signature.clone())
    {
        return Err(mismatch(
            "the serialized JavaScript classifier disagrees with its external metadata",
        ));
    }
    Ok(())
}

fn external_name(
    arena: &KlibIrArena,
    annotations: &[KlibIrAnnotation],
    declared: &str,
) -> Result<String, KlibBodyDeclineReason> {
    let explicit = annotations
        .iter()
        .any(|annotation| js_annotation(&annotation.access.symbol, "JsName"));
    if !explicit {
        return Ok(declared.to_owned());
    }
    crate::klib_libraries::ir_string_annotation(
        arena,
        annotations,
        &["kotlin", "js"],
        &["JsName", "<init>"],
    )
    .filter(|name| !name.is_empty())
    .map(str::to_owned)
    .ok_or_else(|| mismatch("a JavaScript name annotation has no single constant name"))
}

fn module_annotation(symbol: &KlibIrSymbol) -> bool {
    ["JsModule", "JsQualifier", "JsNonModule"]
        .iter()
        .any(|name| js_annotation(symbol, name))
}

fn js_annotation(symbol: &KlibIrSymbol, name: &str) -> bool {
    symbol.kind == KlibIrSymbolKind::Constructor
        && matches!(&symbol.signature, KlibIrSignature::Public(signature)
        if signature.package().segments() == ["kotlin", "js"]
            && signature.declaration().segments() == [name, "<init>"])
}

fn mismatch(detail: &str) -> KlibBodyDeclineReason {
    KlibBodyDeclineReason::SignatureMismatch(detail.to_owned())
}

fn unsupported(detail: &'static str) -> KlibBodyDeclineReason {
    KlibBodyDeclineReason::UnsupportedOperation(detail)
}

#[cfg(test)]
mod tests;
