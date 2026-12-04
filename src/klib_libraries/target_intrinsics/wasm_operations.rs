//! Authentication of Wasm operations in KLIB IR and publication of file-private operations.

use crate::libraries::{KlibDeclarationSignature, KlibDependencyCallable};
use crate::metadata::klib_ir::tree::{KlibIrArena, KlibIrFunction};
use crate::metadata::klib_ir::{KlibIrModuleTrees, KlibIrSignature, KlibIrSymbolKind};
use crate::metadata::semantic::KotlinFunction;
use crate::types::type_name;

use super::{
    ir_semantic_type, ir_string_annotation, wasm_shape, KlibIntrinsicCallable, KlibIntrinsicFacts,
    KlibIntrinsicShape, TargetIntrinsicPlatform, WASM_OPERATION_PACKAGES,
};

impl KlibIntrinsicFacts {
    /// A top-level function private to its file that the stdlib spells as one compiler operation.
    /// Its file-local identity names the declaration in body linking; the package that owns the
    /// operation is the one its `Composite(File, Public)` signature scopes to the file.
    pub(super) fn insert_file_private_ir(
        &mut self,
        module: &str,
        platform: Option<TargetIntrinsicPlatform>,
        trees: &KlibIrModuleTrees,
        arena: &KlibIrArena,
        function: &KlibIrFunction,
        (file, slot): (u32, u32),
    ) {
        let signature = &function.base.symbol.signature;
        if trees.file_private_function(signature).is_none() {
            return;
        }
        let Some(KlibDeclarationSignature::Public(public)) = trees.file_private_identity(signature)
        else {
            return;
        };
        let Some(shape) = authenticate_declared_ir(platform, public, arena, function) else {
            return;
        };
        let identity = KlibDependencyCallable {
            module: module.to_owned(),
            declaration: KlibDeclarationSignature::FileLocal { file, slot },
        };
        self.file_private.insert(
            identity.clone(),
            KlibDependencyCallable {
                module: module.to_owned(),
                declaration: KlibDeclarationSignature::Public(public.clone()),
            },
        );
        self.callables.insert(
            identity.clone(),
            KlibIntrinsicCallable {
                identity,
                operation: shape.operation,
                kind: shape.kind,
                receiver: shape.receiver,
                params: shape.params,
                ret: shape.ret,
            },
        );
    }

    /// The public identity the metadata publishes for the file-private intrinsic `identity`
    /// names, which is how a provider reaches its external handle.
    pub(crate) fn file_private_public_identity(
        &self,
        identity: &KlibDependencyCallable,
    ) -> Option<&KlibDependencyCallable> {
        self.file_private.get(identity)
    }

    /// Each file-private intrinsic's file-local identity with the public identity its metadata
    /// declares it under.
    pub(in crate::klib_libraries) fn file_private_identities(
        &self,
    ) -> impl Iterator<Item = (&KlibDependencyCallable, &KlibDependencyCallable)> {
        self.file_private.iter()
    }
}

pub(super) fn authenticate_ir(
    platform: Option<TargetIntrinsicPlatform>,
    arena: &KlibIrArena,
    function: &KlibIrFunction,
) -> Option<KlibIntrinsicShape> {
    // The Wasm stdlib spells these declarations as ordinary bodyful functions whose body returns
    // `implementedAsIntrinsic`; the compiler contract is the trusted WasmOp annotation plus the
    // complete semantic shape below, not the absence of serialized IR.
    let KlibIrSignature::Public(signature) = &function.base.symbol.signature else {
        // A file-local signature carries no package identity of its own; a top-level function
        // private to its file is authenticated by `insert_file_private_ir` under the public
        // identity its composite signature records.
        return None;
    };
    authenticate_declared_ir(platform, signature, arena, function)
}

/// [`authenticate_ir`] for a declaration whose package-scoped identity is `signature`.
fn authenticate_declared_ir(
    platform: Option<TargetIntrinsicPlatform>,
    signature: &crate::metadata::id_signature::KlibPublicIdSignature,
    arena: &KlibIrArena,
    function: &KlibIrFunction,
) -> Option<KlibIntrinsicShape> {
    if platform != Some(TargetIntrinsicPlatform::Wasm)
        || !WASM_OPERATION_PACKAGES
            .iter()
            .any(|package| signature.package().segments().iter().eq(package.iter()))
        || signature.declaration().segments().len() != 1
        || signature.member_id().is_none()
        || function.base.symbol.kind != KlibIrSymbolKind::Function
        || function.constructor
        || !function.type_parameters.is_empty()
        || function.dispatch_receiver.is_some()
        || !function.context_parameters.is_empty()
    {
        return None;
    }
    let operation = ir_string_annotation(
        arena,
        &function.base.annotations,
        &["kotlin", "wasm", "internal"],
        &["WasmOp", "<init>"],
    )?;
    let operands = function
        .extension_receiver
        .iter()
        .chain(&function.regular_parameters)
        .map(|parameter| ir_semantic_type(arena, parameter.ty))
        .collect::<Option<Vec<_>>>()?;
    wasm_shape(
        operation,
        function.extension_receiver.is_some(),
        operands,
        ir_semantic_type(arena, function.return_type)?,
    )
}

/// Whether `declaration` carries the stdlib's Wasm instruction annotation, the evidence a
/// private top-level function is a compiler operation worth signing for publication.
pub(in crate::klib_libraries) fn is_wasm_operation(declaration: &KotlinFunction) -> bool {
    declaration
        .annotation_applications
        .iter()
        .any(|annotation| annotation.identity == type_name("kotlin/wasm/internal/WasmOp"))
}
