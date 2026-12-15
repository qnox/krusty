//! Authentication of exact Kotlin/Wasm external JavaScript declarations.

use crate::ir::{IrJsExternal, IrJsExternalOperation, IrJsExternalType};
use crate::klib_libraries::KlibDeclarationBodies;
use crate::libraries::{
    ExternalCallableKind, KlibAccessorRole, KlibBodyCallable, KlibDeclarationSignature,
    KlibDependencyCallable,
};
use crate::metadata::klib_ir::tree::{
    KlibIrAnnotation, KlibIrArena, KlibIrFunction, KlibIrNullability, KlibIrType,
    KlibIrTypeArgument, KlibIrTypeId,
};
use crate::metadata::klib_ir::{KlibIrSignature, KlibIrSymbol, KlibIrSymbolKind};
use crate::symbol_source::SymbolSource;
use crate::types::{Ty, TyKind};

use super::decline::KlibBodyDeclineReason;
use super::function_lowering::{
    external_class_method_header, raw_function_header, FunctionHeader, HeaderPurpose,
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
    let global_function = selected.kind() == ExternalCallableKind::TopLevel
        && selected.accessor().is_none()
        && selected
            .declaration_modifiers()
            .is_some_and(|flags| flags.is_external);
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
    } else if global_function {
        match global_function_parts(bodies, identity, Some(selected))? {
            Some(parts) => parts,
            None => return Ok(None),
        }
    } else if external_method {
        let member = super::class_headers::authenticate(selected, bodies)?;
        if member.function.base.origin == "FAKE_OVERRIDE"
            || member
                .function
                .base
                .annotations
                .iter()
                .any(|annotation| module_annotation(&annotation.access.symbol))
        {
            return Err(unsupported(
                "a JavaScript external method with an override or module",
            ));
        }
        let name = external_name(
            member.arena,
            &member.function.base.annotations,
            selected.name(),
        )?;
        let header = external_class_method_header(selected, &member)?;
        (
            member.arena,
            member.function,
            IrJsExternalOperation::Method { name },
            header,
        )
    } else {
        return Ok(None);
    };

    declaration(
        source,
        bodies,
        (arena, function, operation, header),
        selected.name(),
        global_getter,
    )
}

/// The declaration of a file-private external function of a `wasm-js` library, which the library's
/// metadata does not publish and which so has no provider declaration, authenticated from its
/// serialized declaration alone.
pub(crate) fn authenticate_file_private(
    source: &dyn SymbolSource,
    bodies: &KlibDeclarationBodies,
    identity: &KlibDependencyCallable,
) -> Result<Option<JsExternalDeclaration>, KlibBodyDeclineReason> {
    if !bodies.is_wasm_js_module(&identity.module)
        || !matches!(
            identity.declaration,
            KlibDeclarationSignature::FileLocal { .. }
        )
        || bodies.function_has_body(identity) != Some(false)
    {
        return Ok(None);
    }
    let Some(parts) = global_function_parts(bodies, identity, None)? else {
        return Ok(None);
    };
    let name = parts.1.name.clone();
    declaration(source, bodies, parts, &name, false)
}

/// The serialized function, operation and header of a top-level `external fun`: a global call. A
/// declaration the target binds by its own annotation is no JavaScript global.
fn global_function_parts<'a>(
    bodies: &'a KlibDeclarationBodies,
    identity: &KlibDependencyCallable,
    selected: Option<KlibBodyCallable<'_>>,
) -> Result<
    Option<(
        &'a KlibIrArena,
        &'a KlibIrFunction,
        IrJsExternalOperation,
        FunctionHeader,
    )>,
    KlibBodyDeclineReason,
> {
    let (arena, function) = bodies
        .function(identity)
        .ok_or(KlibBodyDeclineReason::Unjoined)?;
    // The host binds a declaration with a target annotation (`@WasmImport`, `@WasmOp`, `@JsFun`) by
    // that annotation's own contract, never as a global JavaScript function.
    if function
        .base
        .annotations
        .iter()
        .any(|annotation| target_annotation(&annotation.access.symbol))
    {
        return Ok(None);
    }
    if function.base.flags & crate::metadata::function_flags::IS_EXTERNAL == 0
        || function.body.is_some()
        || function.extension_receiver.is_some()
        || function.dispatch_receiver.is_some()
    {
        return Err(mismatch(
            "the serialized function disagrees with the external declaration",
        ));
    }
    let file = bodies
        .function_file_annotations(identity)
        .ok_or_else(|| mismatch("the external function has no ordinary serialized file"))?;
    if file.iter().any(module_annotation)
        || function
            .base
            .annotations
            .iter()
            .any(|annotation| module_annotation(&annotation.access.symbol))
    {
        return Err(unsupported(
            "a JavaScript external function with an explicit module or qualifier",
        ));
    }
    let name = external_name(arena, &function.base.annotations, &function.name)?;
    let header = raw_function_header(selected, HeaderPurpose::External, arena, function)?;
    Ok(Some((
        arena,
        function,
        IrJsExternalOperation::GlobalCall { name },
        header,
    )))
}

fn declaration(
    source: &dyn SymbolSource,
    bodies: &KlibDeclarationBodies,
    (arena, function, operation, header): (
        &KlibIrArena,
        &KlibIrFunction,
        IrJsExternalOperation,
        FunctionHeader,
    ),
    kotlin_name: &str,
    global_getter: bool,
) -> Result<Option<JsExternalDeclaration>, KlibBodyDeclineReason> {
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
    if matches!(result, IrJsExternalType::Function { .. }) {
        return Err(unsupported(
            "a JavaScript external declaration that returns a function",
        ));
    }
    Ok(Some(JsExternalDeclaration {
        name: kotlin_name.to_owned(),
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
    if IrJsExternalType::crosses_by_value(ty) {
        return Ok(IrJsExternalType::Kotlin(ty));
    }
    if let TyKind::Fun(signature) = value.kind() {
        return function_crossing(source, bodies, arena, raw, ty, value, signature);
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
    super::class_headers::authenticate_external_classifier(&class, serialized)?;
    Ok(IrJsExternalType::Reference {
        nullable: value != ty,
    })
}

/// A plain function type crosses as a JavaScript function that calls the Kotlin function value.
/// Its components cross by value, as an external declaration's own operands of Kotlin types do.
fn function_crossing(
    source: &dyn SymbolSource,
    bodies: &KlibDeclarationBodies,
    arena: &KlibIrArena,
    raw: KlibIrTypeId,
    ty: Ty,
    value: Ty,
    signature: &crate::types::FnSig,
) -> Result<IrJsExternalType, KlibBodyDeclineReason> {
    if signature.suspend || signature.has_receiver || signature.context_count != 0 {
        return Err(unsupported(
            "a JavaScript external declaration with a suspend, receiver or context function type",
        ));
    }
    let KlibIrType::Simple {
        classifier,
        nullability,
        arguments,
        ..
    } = arena.ty(raw)
    else {
        return Err(mismatch(
            "a JavaScript external function type has a different serialized form",
        ));
    };
    let arity = signature.params.len();
    let function = format!("Function{arity}");
    if classifier.kind != KlibIrSymbolKind::Class
        || !matches!(&classifier.signature, KlibIrSignature::Public(class)
            if class.package().segments() == ["kotlin"]
                && class.declaration().segments() == [function.as_str()])
        || arguments.len() != arity + 1
        || (*nullability == KlibIrNullability::MarkedNullable) != (value != ty)
    {
        return Err(mismatch(
            "a JavaScript external function type has a different serialized classifier identity",
        ));
    }
    for (argument, &component) in arguments
        .iter()
        .zip(signature.params.iter().chain([&signature.ret]))
    {
        let KlibIrTypeArgument::Type { ty: raw, .. } = argument else {
            return Err(mismatch(
                "a JavaScript external function type has a star argument",
            ));
        };
        if !matches!(
            crossing(source, bodies, arena, *raw, component)?,
            IrJsExternalType::Kotlin(_)
        ) {
            return Err(unsupported(
                "a JavaScript external function type with a non-value component",
            ));
        }
    }
    Ok(IrJsExternalType::Function {
        nullable: value != ty,
    })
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

/// An annotation of the Kotlin/Wasm target itself, whose bearer the target realizes.
fn target_annotation(symbol: &KlibIrSymbol) -> bool {
    symbol.kind == KlibIrSymbolKind::Constructor
        && matches!(&symbol.signature, KlibIrSignature::Public(signature)
        if matches!(signature.package().segments(), [first, second, ..]
                if first == "kotlin" && second == "wasm")
            || (signature.package().segments() == ["kotlin", "js"]
                && signature.declaration().segments() == ["JsFun", "<init>"]))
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
