//! The declared semantic signature of a dependency function a target may realize itself.

use super::{
    ExternalCallableKind, KlibDeclarationSignature, NativeMemoryAccess, NativeMemoryScalar,
    NativeMemoryType,
};
use crate::types::{type_name, SemanticCallableOwner, Ty, TyKind};

/// The declared semantic signature of a dependency function: the namespace that declares it, its
/// name, its kind, its declared parameters (an extension's receiver first) and its result. It
/// carries no physical ABI or implementation choice. A target recognizes the exact declarations
/// of its own runtime by this shape, as it recognizes a getter by `DependencyGetterSignature`;
/// the provider authenticates the declaration's serialized header before the target realizes it.
#[derive(Clone, Copy, Debug)]
pub struct DependencyCallableSignature<'a> {
    pub owner: SemanticCallableOwner,
    pub name: &'a str,
    pub kind: ExternalCallableKind,
    pub parameters: &'a [Ty],
    pub result: Ty,
    /// Serialized declaration selected by the KLIB provider, when the callable has one.
    pub declaration: Option<&'a super::KlibDeclarationSignature>,
}

impl DependencyCallableSignature<'_> {
    /// Kotlin/Native's reified `kotlinx.cinterop.convert` extensions are realized at the call,
    /// with the integer receiver stated by the declaration and the result bound by the caller.
    pub fn native_c_integer_conversion(self) -> Option<Ty> {
        let Some(KlibDeclarationSignature::Public(signature)) = self.declaration else {
            return None;
        };
        let [receiver] = self.parameters else {
            return None;
        };
        (self.owner == SemanticCallableOwner::Package(type_name("kotlinx/cinterop"))
            && self.name == "convert"
            && self.kind == ExternalCallableKind::Extension
            && signature.package().segments() == ["kotlinx", "cinterop"]
            && signature.declaration().segments() == ["convert"]
            && !self.result.is_nullable()
            && matches!(self.result.kind(), TyKind::TyParam(_, _))
            && matches!(
                *receiver,
                Ty::Byte
                    | Ty::Short
                    | Ty::Int
                    | Ty::Long
                    | Ty::UByte
                    | Ty::UShort
                    | Ty::UInt
                    | Ty::ULong
            ))
        .then_some(*receiver)
    }

    /// `kotlinx.cinterop.nativeMemUtils`' scalar load or store: a member of that exact object
    /// whose declared shape is `(NativePointed): Scalar` or `(NativePointed, Scalar): Unit`.
    pub fn native_memory_access(self) -> Option<NativeMemoryAccess> {
        let Some(KlibDeclarationSignature::Public(signature)) = self.declaration else {
            return None;
        };
        if self.owner
            != SemanticCallableOwner::Classifier(type_name("kotlinx/cinterop/nativeMemUtils"))
            || self.kind != ExternalCallableKind::Member
            || signature.package().segments() != ["kotlinx", "cinterop"]
            || !matches!(signature.declaration().segments(),
                [object, name] if object == "nativeMemUtils" && name == self.name)
        {
            return None;
        }
        let pointed = Ty::obj_name(type_name("kotlinx/cinterop/NativePointed"));
        let shape = |ty: Ty| match NativeMemoryScalar::of_ty(ty) {
            _ if ty == pointed => NativeMemoryType::Pointed,
            _ if ty == Ty::Unit => NativeMemoryType::Unit,
            Some(scalar) => NativeMemoryType::Scalar(scalar),
            None => NativeMemoryType::Other,
        };
        let parameters: Vec<_> = self.parameters.iter().map(|ty| shape(*ty)).collect();
        NativeMemoryAccess::of_shape(&parameters, shape(self.result))
    }

    /// `kotlinx.cinterop.getRawValue`, the `@TypedIntrinsic("IDENTITY")` extension of a non-null
    /// `CPointer<*>` that answers the `NativePtr` the pointer is.
    pub fn is_native_cpointer_raw_value(self) -> bool {
        let Some(KlibDeclarationSignature::Public(signature)) = self.declaration else {
            return false;
        };
        let exactly = |ty: Ty, classifier: &str| {
            !ty.is_nullable()
                && ty
                    .nominal_classifier()
                    .is_some_and(|name| name.matches(classifier))
        };
        self.owner == SemanticCallableOwner::Package(type_name("kotlinx/cinterop"))
            && self.name == "getRawValue"
            && self.kind == ExternalCallableKind::Extension
            && matches!(
                self.parameters,
                [receiver] if exactly(*receiver, "kotlinx/cinterop/CPointer")
            )
            && exactly(self.result, "kotlin/native/internal/NativePtr")
            && signature.package().segments() == ["kotlinx", "cinterop"]
            && signature.declaration().segments() == ["getRawValue"]
    }

    /// `kotlinx.cinterop.getPointerSize(): Int`, the byte width of the target's pointers.
    pub fn is_native_pointer_size(self) -> bool {
        let Some(KlibDeclarationSignature::Public(signature)) = self.declaration else {
            return false;
        };
        self.owner == SemanticCallableOwner::Package(type_name("kotlinx/cinterop"))
            && self.name == "getPointerSize"
            && self.kind == ExternalCallableKind::TopLevel
            && self.parameters.is_empty()
            && self.result == Ty::Int
            && signature.package().segments() == ["kotlinx", "cinterop"]
            && signature.declaration().segments() == ["getPointerSize"]
    }

    /// `kotlinx.cinterop.staticCFunction(function: FunctionN<…>): CPointer<CFunction<FunctionN<…>>>`,
    /// which a Kotlin/Native build answers with the address of a C-callable entry for `function`.
    /// Every arity is its own declaration; each takes exactly the one function.
    pub fn is_static_c_function(self) -> bool {
        matches!(self.declaration, Some(KlibDeclarationSignature::Public(signature))
            if signature.package().segments() == ["kotlinx", "cinterop"]
                && signature.declaration().segments() == ["staticCFunction"])
            && self.has_static_c_function_shape()
    }

    /// The declared shape of `staticCFunction`, without its serialized identity. The frontend
    /// checks the argument by this shape; a target authenticates the identity
    /// ([`Self::is_static_c_function`]) before it realizes the call.
    pub fn has_static_c_function_shape(self) -> bool {
        let [function] = self.parameters else {
            return false;
        };
        self.owner == SemanticCallableOwner::Package(type_name("kotlinx/cinterop"))
            && self.name == "staticCFunction"
            && self.kind == ExternalCallableKind::TopLevel
            && !function.is_nullable()
            && matches!(
                function.kind(),
                TyKind::Fun(signature) if !signature.suspend && !signature.has_receiver
            )
            && !self.result.is_nullable()
            && self
                .result
                .nominal_classifier()
                .is_some_and(|class| class.matches("kotlinx/cinterop/CPointer"))
    }

    /// `kotlin.native.internal.findAssociatedObject`, which `KClass.findAssociatedObject` of the
    /// stdlib calls: `internal fun KClass<*>.findAssociatedObject(keyClass: KClass<*>): Any?`. The
    /// stdlib body reads a class's type information through its own `KClass` implementation, so a
    /// target that builds its classes differently answers the lookup itself.
    pub fn is_associated_object_lookup(self) -> bool {
        let Some(KlibDeclarationSignature::Public(signature)) = self.declaration else {
            return false;
        };
        self.owner == SemanticCallableOwner::Package(type_name("kotlin/native/internal"))
            && self.name == "findAssociatedObject"
            && self.kind == ExternalCallableKind::Extension
            && matches!(self.parameters, [receiver, key] if is_kclass(receiver) && is_kclass(key))
            && self.result == Ty::nullable(Ty::obj_name(crate::types::wk::any()))
            && signature.package().segments() == ["kotlin", "native", "internal"]
            && signature.declaration().segments() == ["findAssociatedObject"]
    }

    /// `kotlin.wasm.internal.findAssociatedObject`, which `KClass.findAssociatedObject` of the
    /// Wasm stdlib calls: `internal fun findAssociatedObject(klass: KClass<*>, key: KClass<*>):
    /// Any?`. The stdlib body reads a class's type id through its own `KClass` implementation and
    /// asks a getter function a module descriptor registers, so a target that builds its classes
    /// and its module differently answers the lookup itself.
    pub fn is_wasm_associated_object_lookup(self) -> bool {
        let Some(KlibDeclarationSignature::Public(signature)) = self.declaration else {
            return false;
        };
        self.owner == SemanticCallableOwner::Package(type_name("kotlin/wasm/internal"))
            && self.name == "findAssociatedObject"
            && self.kind == ExternalCallableKind::TopLevel
            && matches!(self.parameters, [klass, key] if is_kclass(klass) && is_kclass(key))
            && self.result == Ty::nullable(Ty::obj_name(crate::types::wk::any()))
            && signature.package().segments() == ["kotlin", "wasm", "internal"]
            && signature.declaration().segments() == ["findAssociatedObject"]
    }

    /// `kotlin.native.concurrent.Worker.execute(mode, producer, job): Future<T2>`, which a
    /// Kotlin/Native build realizes itself: the stdlib body only throws.
    pub fn is_worker_execute(self) -> bool {
        let Some(KlibDeclarationSignature::Public(signature)) = self.declaration else {
            return false;
        };
        let [mode, producer, job] = self.parameters else {
            return false;
        };
        let function = |ty: &Ty| matches!(ty.kind(), TyKind::Fun(shape) if !shape.suspend && !shape.has_receiver);
        self.owner
            == SemanticCallableOwner::Classifier(type_name("kotlin/native/concurrent/Worker"))
            && self.name == "execute"
            && self.kind == ExternalCallableKind::Member
            && mode
                .nominal_classifier()
                .is_some_and(|class| class.matches("kotlin/native/concurrent/TransferMode"))
            && function(producer)
            && function(job)
            && self
                .result
                .nominal_classifier()
                .is_some_and(|class| class.matches("kotlin/native/concurrent/Future"))
            && signature.package().segments() == ["kotlin", "native", "concurrent"]
            && matches!(signature.declaration().segments(),
                [class, name] if class == "Worker" && name == "execute")
    }

    /// `operator fun <P1, …, R> CPointer<CFunction<(P1, …) -> R>>.invoke(…): R`, which a
    /// Kotlin/Native build answers with an indirect C call through the pointer's address. Every
    /// arity is its own declaration; each takes the pointer as its extension receiver.
    pub fn is_c_function_invoke(self) -> bool {
        let Some(KlibDeclarationSignature::Public(signature)) = self.declaration else {
            return false;
        };
        self.owner == SemanticCallableOwner::Package(type_name("kotlinx/cinterop"))
            && self.name == "invoke"
            && self.kind == ExternalCallableKind::Extension
            && self.parameters.first().is_some_and(|receiver| {
                !receiver.is_nullable()
                    && receiver
                        .nominal_classifier()
                        .is_some_and(|class| class.matches("kotlinx/cinterop/CPointer"))
            })
            && signature.package().segments() == ["kotlinx", "cinterop"]
            && signature.declaration().segments() == ["invoke"]
    }

    /// `kotlinx.cinterop.typeOf<T>(): CVariable.Type`, which a Kotlin/Native build answers with
    /// the companion object of `T`.
    pub fn is_cvariable_type_of(self) -> bool {
        let Some(KlibDeclarationSignature::Public(signature)) = self.declaration else {
            return false;
        };
        self.owner == SemanticCallableOwner::Package(type_name("kotlinx/cinterop"))
            && self.name == "typeOf"
            && self.kind == ExternalCallableKind::TopLevel
            && self.parameters.is_empty()
            && !self.result.is_nullable()
            && self
                .result
                .nominal_classifier()
                .is_some_and(|class| class.matches("kotlinx/cinterop/CVariable$Type"))
            && signature.package().segments() == ["kotlinx", "cinterop"]
            && signature.declaration().segments() == ["typeOf"]
    }
}

/// A non-null `kotlin.reflect.KClass<*>`.
fn is_kclass(ty: &Ty) -> bool {
    !ty.is_nullable()
        && ty
            .nominal_classifier()
            .is_some_and(|class| class.matches("kotlin/reflect/KClass"))
}
