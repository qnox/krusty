//! The selected KLIB accessors for the nullable list stored by the target's Throwable layout.

use super::DependencyCallableSignature;
use crate::libraries::{ExternalCallableKind, KlibDeclarationSignature};
use crate::types::{type_name, SemanticCallableOwner, Ty};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum SuppressionAccessor {
    Getter,
    Setter,
}

pub fn suppression_list_type() -> Ty {
    Ty::nullable(Ty::obj_args_name(
        type_name("kotlin/collections/MutableList"),
        &[Ty::obj("kotlin/Throwable")],
    ))
}

/// The selected member must be a serialized accessor of the exact property and have its declared
/// receiver, parameters and result. Dependency planning also authenticates its raw KLIB header.
impl SuppressionAccessor {
    pub fn from_declaration(signature: DependencyCallableSignature<'_>) -> Option<Self> {
        let name = throwable_accessor_name(signature, "suppressedExceptionsList")?;
        let list = suppression_list_type();
        match (name, signature.parameters, signature.result) {
            ("<get-suppressedExceptionsList>", [], result) if result == list => Some(Self::Getter),
            ("<set-suppressedExceptionsList>", [value], Ty::Unit) if *value == list => {
                Some(Self::Setter)
            }
            _ => None,
        }
    }
}

/// The private storage of the Kotlin/Native stdlib's `Throwable` that holds the stack captured when
/// it was constructed: the native array of return addresses, and the frame descriptions the array
/// decodes to on first use. A target that lays out `Throwable` itself realizes both getters.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum StackAccessor {
    /// `private val stackTrace: NativePtrArray`.
    Addresses,
    /// `private val stackTraceStrings: Array<String> by lazy { … }`.
    Frames,
}

impl StackAccessor {
    /// The selected member must be the serialized getter of the exact property and have its
    /// declared receiver, parameters and result. Dependency planning also authenticates its raw
    /// KLIB header.
    pub fn from_declaration(signature: DependencyCallableSignature<'_>) -> Option<Self> {
        if !signature.parameters.is_empty() {
            return None;
        }
        if throwable_accessor_name(signature, "stackTrace") == Some("<get-stackTrace>")
            && signature.result == stack_addresses_type()
        {
            return Some(Self::Addresses);
        }
        (throwable_accessor_name(signature, "stackTraceStrings") == Some("<get-stackTraceStrings>")
            && signature.result == stack_frames_type())
        .then_some(Self::Frames)
    }
}

pub fn stack_addresses_type() -> Ty {
    Ty::obj("kotlin/native/internal/NativePtrArray")
}

pub fn stack_frames_type() -> Ty {
    Ty::array(Ty::String)
}

/// The Wasm stdlib's internal getter of the host stack captured with a Throwable.
pub fn is_stack_getter(signature: DependencyCallableSignature<'_>) -> bool {
    throwable_accessor_name(signature, "stack") == Some("<get-stack>")
        && signature.parameters.is_empty()
        && signature.result == Ty::String
}

fn throwable_accessor_name<'a>(
    signature: DependencyCallableSignature<'a>,
    property_name: &str,
) -> Option<&'a str> {
    let Some(KlibDeclarationSignature::Accessor(accessor)) = signature.declaration else {
        return None;
    };
    let property = accessor.property();
    (signature.owner == SemanticCallableOwner::Classifier(type_name("kotlin/Throwable"))
        && signature.kind == ExternalCallableKind::Member
        && property.package().segments() == ["kotlin"]
        && property.declaration().segments() == ["Throwable", property_name]
        && accessor.name() == signature.name)
        .then_some(signature.name)
}
