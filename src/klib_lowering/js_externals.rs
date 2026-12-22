//! Authentication of exact Kotlin/Wasm external JavaScript declarations.

use crate::ir::{IrJsExternal, IrJsExternalCallback, IrJsExternalOperation, IrJsExternalType};
use crate::klib_libraries::KlibDeclarationBodies;
use crate::libraries::{
    ExternalCallableKind, KlibAccessorRole, KlibBodyCallable, KlibDependencyCallable,
};
use crate::metadata::id_signature::KlibDeclarationSignature;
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

/// A serialized private function has no metadata declaration. Its exact producer slot and
/// external declaration flags are its own authority, independently of other symbols in scope.
pub(crate) fn authenticate_file_private_global(
    source: &dyn SymbolSource,
    bodies: &KlibDeclarationBodies,
    identity: &KlibDependencyCallable,
) -> Result<Option<JsExternalDeclaration>, KlibBodyDeclineReason> {
    if !bodies.is_wasm_js_module(&identity.module) {
        return Ok(None);
    }
    let Some((arena, function)) = bodies.file_private_function_root(identity) else {
        return Ok(None);
    };
    if function.base.flags & crate::metadata::function_flags::IS_EXTERNAL == 0 {
        return Ok(None);
    }
    if crate::metadata::semantic::declaration_visibility(function.base.flags)
        != crate::types::Visibility::Private
        || function.body.is_some()
    {
        return Err(mismatch(
            "a file-local JavaScript external must be private and bodyless",
        ));
    }
    let name = external_global_name(
        bodies,
        identity,
        arena,
        &function.base.annotations,
        &function.name,
    )?;
    let header = raw_function_header(None, HeaderPurpose::External, arena, function)?;
    let mut declaration = external_declaration(
        source,
        bodies,
        arena,
        function,
        IrJsExternalOperation::GlobalCall { name },
        &header,
        &function.name,
    )?;
    declaration.operation.package = declaring_package(bodies, identity)?;
    Ok(Some(declaration))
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
        if function.base.annotations.iter().any(|annotation| {
            module_annotation(&annotation.access.symbol)
                || js_annotation(&annotation.access.symbol, "JsName")
        }) {
            return Err(unsupported(
                "a JavaScript external property accessor with its own JavaScript name or module",
            ));
        }
        let name = external_global_name(
            bodies,
            identity,
            arena,
            &property.base.annotations,
            &property.name,
        )?;
        let header = raw_function_header(Some(selected), HeaderPurpose::External, arena, function)?;
        (
            arena,
            function,
            IrJsExternalOperation::GlobalGet { name },
            header,
        )
    } else if global_function {
        let (arena, function) = bodies
            .function(identity)
            .ok_or(KlibBodyDeclineReason::Unjoined)?;
        // The host binds a declaration with a target annotation (`@WasmImport`, `@WasmOp`,
        // `@JsFun`) by that annotation's own contract, never as a global JavaScript function.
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
        {
            return Err(mismatch(
                "the serialized function disagrees with the external declaration",
            ));
        }
        let name = external_global_name(
            bodies,
            identity,
            arena,
            &function.base.annotations,
            selected.name(),
        )?;
        let header = raw_function_header(Some(selected), HeaderPurpose::External, arena, function)?;
        (
            arena,
            function,
            IrJsExternalOperation::GlobalCall { name },
            header,
        )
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

    let mut declaration = external_declaration(
        source,
        bodies,
        arena,
        function,
        operation,
        &header,
        selected.name(),
    )?;
    declaration.operation.package = declaring_package(bodies, identity)?;
    Ok(Some(declaration))
}

/// The package `identity` is declared in: a public signature's own, or the package of the file a
/// declaration private to its file stands in.
fn declaring_package(
    bodies: &KlibDeclarationBodies,
    identity: &KlibDependencyCallable,
) -> Result<Vec<String>, KlibBodyDeclineReason> {
    Ok(match &identity.declaration {
        KlibDeclarationSignature::Public(signature) => signature.package().segments().to_vec(),
        KlibDeclarationSignature::Accessor(signature) => {
            signature.property().package().segments().to_vec()
        }
        KlibDeclarationSignature::FileLocal { file, .. } => bodies
            .module_file_package(&identity.module, *file)
            .map(<[String]>::to_vec)
            .ok_or(KlibBodyDeclineReason::Unjoined)?,
    })
}

fn external_declaration(
    source: &dyn SymbolSource,
    bodies: &KlibDeclarationBodies,
    arena: &KlibIrArena,
    function: &KlibIrFunction,
    operation: IrJsExternalOperation,
    header: &FunctionHeader,
    name: &str,
) -> Result<JsExternalDeclaration, KlibBodyDeclineReason> {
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
        || match &operation {
            IrJsExternalOperation::GlobalGet { .. } => !params.is_empty() || receiver.is_some(),
            IrJsExternalOperation::GlobalCall { .. } => receiver.is_some(),
            IrJsExternalOperation::Method { .. } => receiver.is_none(),
        }
    {
        return Err(unsupported(
            "a JavaScript external declaration with an unsupported call shape",
        ));
    }
    let mut callbacks = Vec::new();
    let mut parameters = Vec::with_capacity(params.len() + usize::from(receiver.is_some()));
    if let Some((ty, serialized)) = receiver.zip(function.dispatch_receiver.as_ref()) {
        parameters.push(crossing(
            source,
            bodies,
            arena,
            &mut callbacks,
            serialized.ty,
            ty,
        )?);
    }
    for (parameter, &ty) in function.regular_parameters.iter().zip(params) {
        parameters.push(crossing(
            source,
            bodies,
            arena,
            &mut callbacks,
            parameter.ty,
            ty,
        )?);
    }
    let result = crossing(
        source,
        bodies,
        arena,
        &mut callbacks,
        function.return_type,
        ret,
    )?;
    if matches!(result, IrJsExternalType::Function { .. }) {
        return Err(unsupported(
            "a JavaScript external declaration that returns a function",
        ));
    }
    Ok(JsExternalDeclaration {
        name: name.to_owned(),
        operation: IrJsExternal {
            operation,
            parameters,
            result,
            callbacks,
            package: Vec::new(),
        },
        receiver,
        params: params.to_vec(),
        ret,
    })
}

fn crossing(
    source: &dyn SymbolSource,
    bodies: &KlibDeclarationBodies,
    arena: &KlibIrArena,
    callbacks: &mut Vec<IrJsExternalCallback>,
    raw: KlibIrTypeId,
    ty: Ty,
) -> Result<IrJsExternalType, KlibBodyDeclineReason> {
    let value = ty.non_null();
    if IrJsExternalType::crosses_by_value(ty) {
        return Ok(IrJsExternalType::Kotlin(ty));
    }
    if let TyKind::Fun(signature) = value.kind() {
        return function_crossing(source, bodies, arena, callbacks, (raw, ty), signature);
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
/// Its components cross as an external declaration's own operands do: by value, as a reference, or as
/// a function.
fn function_crossing(
    source: &dyn SymbolSource,
    bodies: &KlibDeclarationBodies,
    arena: &KlibIrArena,
    callbacks: &mut Vec<IrJsExternalCallback>,
    (raw, ty): (KlibIrTypeId, Ty),
    signature: &crate::types::FnSig,
) -> Result<IrJsExternalType, KlibBodyDeclineReason> {
    let value = ty.non_null();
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
    let mut components = Vec::with_capacity(arity + 1);
    for (argument, &component) in arguments
        .iter()
        .zip(signature.params.iter().chain([&signature.ret]))
    {
        let KlibIrTypeArgument::Type { ty: raw, .. } = argument else {
            return Err(mismatch(
                "a JavaScript external function type has a star argument",
            ));
        };
        components.push(crossing(source, bodies, arena, callbacks, *raw, component)?);
    }
    let result = components.pop().expect("a function type has a result");
    let callback = IrJsExternalCallback {
        parameters: components,
        result,
    };
    let index = callbacks
        .iter()
        .position(|existing| *existing == callback)
        .unwrap_or_else(|| {
            callbacks.push(callback);
            callbacks.len() - 1
        });
    Ok(IrJsExternalType::Function {
        nullable: value != ty,
        callback: index as u32,
    })
}

fn external_global_name(
    bodies: &KlibDeclarationBodies,
    identity: &KlibDependencyCallable,
    arena: &KlibIrArena,
    annotations: &[KlibIrAnnotation],
    declared: &str,
) -> Result<String, KlibBodyDeclineReason> {
    let file = bodies
        .function_file_annotations(identity)
        .ok_or_else(|| mismatch("the JavaScript external has no ordinary serialized file"))?;
    if file.iter().any(module_annotation)
        || annotations
            .iter()
            .any(|annotation| module_annotation(&annotation.access.symbol))
    {
        return Err(unsupported(
            "a JavaScript external with a module or qualifier",
        ));
    }
    external_name(arena, annotations, declared)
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
