//! Authentication of exact Kotlin/Wasm external JavaScript declarations.

use crate::ir::{IrJsExternal, IrJsExternalCallback, IrJsExternalOperation, IrJsExternalType};
use crate::klib_libraries::{KlibCalleeOrigin, KlibDeclarationBodies};
use crate::libraries::{
    ExternalCallableKind, KlibAccessorRole, KlibBodyCallable, KlibDependencyCallable,
};
use crate::metadata::id_signature::KlibDeclarationSignature;
use crate::metadata::klib_ir::tree::{
    KlibIrAnnotation, KlibIrArena, KlibIrArguments, KlibIrBody, KlibIrExprId, KlibIrExprKind,
    KlibIrField, KlibIrFunction, KlibIrMember, KlibIrNullability, KlibIrStatement, KlibIrType,
    KlibIrTypeArgument, KlibIrTypeId,
};
use crate::metadata::klib_ir::{KlibIrConstant, KlibIrSignature, KlibIrSymbol, KlibIrSymbolKind};
use crate::symbol_source::SymbolSource;
use crate::types::{Ty, TyKind, TypeName};

use super::decline::KlibBodyDeclineReason;
use super::function_lowering::{
    external_class_method_header, local_member_header, raw_function_header, FunctionHeader,
    HeaderPurpose,
};
use super::klib_types::{semantic_type_in, KlibTypeParameters};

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
        // A function private to its file whose whole body is `js(…)`.
        let Ok(header) = raw_function_header(None, HeaderPurpose::External, arena, function) else {
            return Ok(None);
        };
        return js_code_declaration(source, bodies, identity, (arena, function), &header);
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
        Shape::of(&header)?,
        &function.name,
    )?;
    declaration.operation.package = declaring_package(bodies, identity)?;
    Ok(Some(declaration))
}

/// The constructor or method of a class private to its file that is `external`: the host
/// implements it, so its serialized declaration has no body. Its class is the one its own
/// serialization declares, joined by the exact producer slot, and it is never materialized.
pub(crate) fn authenticate_file_private_class_member(
    source: &dyn SymbolSource,
    bodies: &KlibDeclarationBodies,
    identity: &KlibDependencyCallable,
) -> Result<Option<JsExternalDeclaration>, KlibBodyDeclineReason> {
    if !bodies.is_wasm_js_module(&identity.module) {
        return Ok(None);
    }
    let KlibDeclarationSignature::FileLocal { file, slot } = identity.declaration else {
        return Ok(None);
    };
    let signature = KlibIrSignature::FileLocal { file, slot };
    let Some((arena, class)) = bodies.module_class_declaring(&identity.module, &signature) else {
        return Ok(None);
    };
    if !crate::metadata::semantic::class_is_external(class.base.flags) {
        return Ok(None);
    }
    // A property accessor of the class is not a function member, and stays unsupported.
    let Some(function) = class.members.iter().find_map(|member| {
        match member {
            KlibIrMember::Function(id) => Some(arena.function(*id)),
            _ => None,
        }
        .filter(|function| function.base.symbol.signature == signature)
    }) else {
        return Ok(None);
    };
    let resolve = |classifier: &KlibIrSignature| {
        super::same_library_class::classifier(bodies, &identity.module, classifier)
    };
    let Some(class_name) = resolve(&class.base.symbol.signature)? else {
        return Ok(None);
    };
    if function.body.is_some()
        || !class.type_parameters.is_empty()
        || !function.type_parameters.is_empty()
        || function.extension_receiver.is_some()
        || !function.context_parameters.is_empty()
        || function.base.flags & crate::metadata::function_flags::IS_SUSPEND != 0
        || class
            .base
            .annotations
            .iter()
            .chain(&function.base.annotations)
            .any(|annotation| module_annotation(&annotation.access.symbol))
    {
        return Err(unsupported(
            "a file-private JavaScript external class member of an unsupported shape",
        ));
    }
    let receiver_ty = Ty::obj_name(class_name);
    let types = KlibTypeParameters::default();
    if function.constructor {
        let params = function
            .regular_parameters
            .iter()
            .map(|parameter| semantic_type_in(arena, &types, parameter.ty, &resolve))
            .collect::<Result<Vec<_>, _>>()?;
        if semantic_type_in(arena, &types, function.return_type, &resolve)? != receiver_ty
            || function.dispatch_receiver.is_some()
        {
            return Err(mismatch(
                "a file-private external constructor does not construct its class",
            ));
        }
        let name = external_name(arena, &class.base.annotations, &class.name)?;
        return external_declaration(
            source,
            bodies,
            arena,
            function,
            IrJsExternalOperation::Construct { name },
            Shape {
                params: &params,
                ret: receiver_ty,
                receiver: None,
                local_class: Some(class_name),
            },
            &class.name,
        )
        .and_then(|declaration| with_declaring_package(bodies, identity, declaration))
        .map(Some);
    }
    let header = local_member_header(function, arena, &types, receiver_ty, &resolve)?;
    if header.suspends() {
        return Err(unsupported(
            "a file-private JavaScript external class member of an unsupported shape",
        ));
    }
    let (params, ret, _, _, receiver) = header.linked_signature();
    let name = external_name(arena, &function.base.annotations, &function.name)?;
    external_declaration(
        source,
        bodies,
        arena,
        function,
        IrJsExternalOperation::Method { name },
        Shape {
            params,
            ret,
            receiver,
            local_class: Some(class_name),
        },
        &function.name,
    )
    .and_then(|declaration| with_declaring_package(bodies, identity, declaration))
    .map(Some)
}

/// `declaration` placed in the package `identity` is declared in.
fn with_declaring_package(
    bodies: &KlibDeclarationBodies,
    identity: &KlibDependencyCallable,
    mut declaration: JsExternalDeclaration,
) -> Result<JsExternalDeclaration, KlibBodyDeclineReason> {
    declaration.operation.package = declaring_package(bodies, identity)?;
    Ok(declaration)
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
                && function.base.origin != crate::klib_libraries::DEFAULT_PROPERTY_ACCESSOR)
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
        return authenticate_js_code(source, bodies, selected);
    };

    let mut declaration = external_declaration(
        source,
        bodies,
        arena,
        function,
        operation,
        Shape::of(&header)?,
        selected.name(),
    )?;
    declaration.operation.package = declaring_package(bodies, identity)?;
    Ok(Some(declaration))
}

/// A top-level function whose whole body is `js("…")`, which kotlinc's `JsCodeCallsLowering` turns
/// into a JavaScript function over the function's own parameters, crossing as an external
/// declaration's operands do. A function whose operands all cross by value stays with the
/// backend's own realization of such a body, which also covers the file initializer a library
/// prologue runs first.
fn authenticate_js_code(
    source: &dyn SymbolSource,
    bodies: &KlibDeclarationBodies,
    selected: KlibBodyCallable<'_>,
) -> Result<Option<JsExternalDeclaration>, KlibBodyDeclineReason> {
    let identity = selected.identity();
    if selected.kind() != ExternalCallableKind::TopLevel || selected.accessor().is_some() {
        return Ok(None);
    }
    let Some((arena, function)) = bodies.function(identity) else {
        return Ok(None);
    };
    // Any operand this contract cannot carry is left to the backend, which declines it by name.
    let Ok(header) = raw_function_header(Some(selected), HeaderPurpose::External, arena, function)
    else {
        return Ok(None);
    };
    js_code_declaration(source, bodies, identity, (arena, function), &header)
}

/// The external declaration `function` is when its whole body is `js(code)` and an operand of it
/// crosses as a reference or a function value.
fn js_code_declaration(
    source: &dyn SymbolSource,
    bodies: &KlibDeclarationBodies,
    identity: &KlibDependencyCallable,
    (arena, function): (&KlibIrArena, &KlibIrFunction),
    header: &FunctionHeader,
) -> Result<Option<JsExternalDeclaration>, KlibBodyDeclineReason> {
    let Some((code, returns)) = js_code_body(source, bodies, &identity.module, arena, function)
    else {
        return Ok(None);
    };
    if function.extension_receiver.is_some() || function.dispatch_receiver.is_some() {
        return Ok(None);
    }
    let parameters = function
        .regular_parameters
        .iter()
        .map(|parameter| parameter.name.clone())
        .collect();
    let Ok(shape) = Shape::of(header) else {
        return Ok(None);
    };
    let Ok(mut declaration) = external_declaration(
        source,
        bodies,
        arena,
        function,
        IrJsExternalOperation::Code {
            parameters,
            code,
            returns,
        },
        shape,
        &function.name,
    ) else {
        return Ok(None);
    };
    let by_value = declaration
        .operation
        .parameters
        .iter()
        .chain([&declaration.operation.result])
        .all(|crossing| matches!(crossing, IrJsExternalType::Kotlin(_)));
    if by_value {
        return Ok(None);
    }
    declaration.operation.package = declaring_package(bodies, identity)?;
    Ok(Some(declaration))
}

/// The host function a top-level property's `js(code)` initializer is: kotlinc's
/// `JsCodeCallsLowering` makes the call a JavaScript function without parameters, and the
/// initializer stores its result. The result crosses as an external declaration's does.
pub(crate) fn authenticate_js_property_initializer(
    source: &dyn SymbolSource,
    bodies: &KlibDeclarationBodies,
    (module, file): (&str, u32),
    arena: &KlibIrArena,
    (property, field): (&str, &KlibIrField),
    ty: Ty,
    initializer: KlibIrExprId,
) -> Result<Option<JsExternalDeclaration>, KlibBodyDeclineReason> {
    if !bodies.is_wasm_js_module(module) {
        return Ok(None);
    }
    let Some(code) = js_call_code(source, bodies, module, arena, initializer) else {
        return Ok(None);
    };
    let mut callbacks = Vec::new();
    // An `external` class private to its file has no public classifier: the type names it by the
    // file and slot its own library serializes.
    let local_class = match arena.ty(field.ty) {
        KlibIrType::Simple { classifier, .. }
            if matches!(classifier.signature, KlibIrSignature::FileLocal { .. }) =>
        {
            match bodies.module_local_class(module, &classifier.signature) {
                Some((_, class))
                    if crate::metadata::semantic::class_is_external(class.base.flags) =>
                {
                    super::same_library_class::classifier(bodies, module, &classifier.signature)?
                }
                _ => None,
            }
        }
        _ => None,
    };
    let result = crossing(
        source,
        bodies,
        arena,
        &mut callbacks,
        field.ty,
        ty,
        local_class,
    )?;
    let package = bodies
        .module_file_package(module, file)
        .map(<[String]>::to_vec)
        .ok_or(KlibBodyDeclineReason::Unjoined)?;
    Ok(Some(JsExternalDeclaration {
        name: property.to_owned(),
        operation: IrJsExternal {
            operation: IrJsExternalOperation::Code {
                parameters: Vec::new(),
                code,
                returns: true,
            },
            parameters: Vec::new(),
            result,
            callbacks,
            package,
        },
        receiver: None,
        params: Vec::new(),
        ret: ty,
    }))
}

/// The code of a body that is exactly `return js(code)` or `js(code)`, with a constant `code`,
/// and whether it returns the call.
fn js_code_body(
    source: &dyn SymbolSource,
    bodies: &KlibDeclarationBodies,
    module: &str,
    arena: &KlibIrArena,
    function: &KlibIrFunction,
) -> Option<(String, bool)> {
    let Some(KlibIrBody::Block(statements)) = &function.body else {
        return None;
    };
    let [KlibIrStatement::Expression(statement)] = statements.as_slice() else {
        return None;
    };
    let (call, returns) = match &arena.expr(*statement).kind {
        KlibIrExprKind::Return { value, .. } => (*value, true),
        _ => (*statement, false),
    };
    js_call_code(source, bodies, module, arena, call).map(|code| (code, returns))
}

/// The constant code of `call` when it is a `js(code)` call: a call whose callee the provider
/// authenticates as the wasm-js `JsCode` intrinsic, by the exact declaration the producer graph
/// links the symbol to and not by its spelling.
fn js_call_code(
    source: &dyn SymbolSource,
    bodies: &KlibDeclarationBodies,
    module: &str,
    arena: &KlibIrArena,
    call: KlibIrExprId,
) -> Option<String> {
    let KlibIrExprKind::Call { access, .. } = &arena.expr(call).kind else {
        return None;
    };
    let KlibIrSignature::Public(signature) = &access.symbol.signature else {
        return None;
    };
    let KlibCalleeOrigin::Exact(callee) =
        bodies.linked_origin(module, &KlibDeclarationSignature::Public(signature.clone()))
    else {
        return None;
    };
    let (_, realization) = source.external_callable_by_dependency(&callee)?;
    if realization.klib_body_callable()?.compiler_intrinsic()
        != Some(crate::libraries::CompilerIntrinsic::JsCode)
    {
        return None;
    }
    let values = match &access.arguments {
        KlibIrArguments::Flat(values) => values,
        KlibIrArguments::Split {
            dispatch_receiver: None,
            extension_receiver: None,
            values,
        } => values,
        KlibIrArguments::Split { .. } => return None,
    };
    let [Some(code)] = values.as_slice() else {
        return None;
    };
    let KlibIrExprKind::Const(KlibIrConstant::String(code)) = &arena.expr(*code).kind else {
        return None;
    };
    Some(code.clone())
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

/// The operands of an external declaration as Kotlin types them.
struct Shape<'a> {
    params: &'a [Ty],
    ret: Ty,
    receiver: Option<Ty>,
    /// The class of the same library, private to its file, that the declaration belongs to.
    local_class: Option<TypeName>,
}

impl<'a> Shape<'a> {
    fn of(header: &'a FunctionHeader) -> Result<Self, KlibBodyDeclineReason> {
        let (params, ret, context_count, extension, receiver) = header.linked_signature();
        if context_count != 0 || extension || header.suspends() {
            return Err(unsupported(
                "a JavaScript external declaration with an unsupported call shape",
            ));
        }
        Ok(Self {
            params,
            ret,
            receiver,
            local_class: None,
        })
    }
}

/// `local_class` is the class of the same library, private to its file, that the declaration's
/// receiver and result may name: it crosses as the host object it stands for.
fn external_declaration(
    source: &dyn SymbolSource,
    bodies: &KlibDeclarationBodies,
    arena: &KlibIrArena,
    function: &KlibIrFunction,
    operation: IrJsExternalOperation,
    shape: Shape<'_>,
    name: &str,
) -> Result<JsExternalDeclaration, KlibBodyDeclineReason> {
    let Shape {
        params,
        ret,
        receiver,
        local_class,
    } = shape;
    if params.len() != function.regular_parameters.len()
        || receiver.is_some() != function.dispatch_receiver.is_some()
        || !function.type_parameters.is_empty()
        || function.regular_parameters.iter().any(|parameter| {
            parameter.vararg_element_type.is_some() || parameter.default_value.is_some()
        })
        || match &operation {
            IrJsExternalOperation::GlobalGet { .. } => !params.is_empty() || receiver.is_some(),
            IrJsExternalOperation::GlobalCall { .. }
            | IrJsExternalOperation::Construct { .. }
            | IrJsExternalOperation::Code { .. } => receiver.is_some(),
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
            local_class,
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
            local_class,
        )?);
    }
    let result = crossing(
        source,
        bodies,
        arena,
        &mut callbacks,
        function.return_type,
        ret,
        local_class,
    )?;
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
    local_class: Option<TypeName>,
) -> Result<IrJsExternalType, KlibBodyDeclineReason> {
    let value = ty.non_null();
    if IrJsExternalType::crosses_by_value(ty) {
        return Ok(IrJsExternalType::Kotlin(ty));
    }
    // The external class of this library that the declaration belongs to has no public
    // classifier; its type was resolved from the serialized one, so it names that class.
    if local_class.is_some_and(
        |local| matches!(value.kind(), TyKind::Obj(owner, arguments) if arguments.is_empty() && owner == local),
    ) {
        return Ok(IrJsExternalType::Reference {
            nullable: value != ty,
        });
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
        components.push(crossing(
            source, bodies, arena, callbacks, *raw, component, None,
        )?);
    }
    let result = components.pop().expect("a function type has a result");
    let callback = IrJsExternalCallback {
        parameters: components,
        result,
    };
    Ok(callback.register(callbacks, value != ty))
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
            || ((signature.package().segments() == ["kotlin"]
                || signature.package().segments() == ["kotlin", "js"])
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
