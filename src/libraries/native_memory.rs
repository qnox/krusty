//! Native memory accesses a Kotlin/Native stdlib declares as its own implementation.
//!
//! `kotlinx.cinterop.nativeMemUtils` reads and writes one scalar at the address a `NativePointed`
//! carries through externals annotated `@TypedIntrinsic(INTEROP_READ_PRIMITIVE)` and
//! `@TypedIntrinsic(INTEROP_WRITE_PRIMITIVE)`. The provider authenticates the exact declaration;
//! only the target emitter replaces a call of it with the load or store.

use crate::types::Ty;

/// The scalar a memory access moves.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum NativeMemoryScalar {
    Byte,
    Short,
    Int,
    Long,
    Float,
    Double,
    /// A `NativePtr`, one machine word.
    Pointer,
}

impl NativeMemoryScalar {
    /// The scalar a declared Kotlin type is: a builtin number type or `NativePtr`.
    pub fn of_ty(ty: Ty) -> Option<Self> {
        Some(match ty {
            Ty::Byte => Self::Byte,
            Ty::Short => Self::Short,
            Ty::Int => Self::Int,
            Ty::Long => Self::Long,
            Ty::Float => Self::Float,
            Ty::Double => Self::Double,
            _ if !ty.is_nullable()
                && ty
                    .nominal_classifier()
                    .is_some_and(|name| name.matches(NATIVE_PTR)) =>
            {
                Self::Pointer
            }
            _ => return None,
        })
    }

    /// The Kotlin type of a value of this scalar, `pointer` being the `NativePtr` type.
    pub fn ty(self, pointer: Ty) -> Ty {
        match self {
            Self::Byte => Ty::Byte,
            Self::Short => Ty::Short,
            Self::Int => Ty::Int,
            Self::Long => Ty::Long,
            Self::Float => Ty::Float,
            Self::Double => Ty::Double,
            Self::Pointer => pointer,
        }
    }

    /// The width of the access in bytes on a 64-bit target.
    pub fn bytes(self) -> u8 {
        match self {
            Self::Byte => 1,
            Self::Short => 2,
            Self::Int | Self::Float => 4,
            Self::Long | Self::Double | Self::Pointer => 8,
        }
    }
}

/// One scalar read from, or written to, the address of a `NativePointed` operand.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum NativeMemoryAccess {
    Read(NativeMemoryScalar),
    Write(NativeMemoryScalar),
}

/// A declared type as the memory-access recognizer sees it. Each view of a declaration (the
/// provider's metadata types and the serialized IR's) maps its own types onto this.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NativeMemoryType {
    /// Exactly `kotlinx.cinterop.NativePointed`.
    Pointed,
    Unit,
    Scalar(NativeMemoryScalar),
    Other,
}

/// The one authority on which `kotlinx.cinterop.nativeMemUtils` member is a scalar load or store:
/// by declared shape, `(NativePointed): Scalar` reads and `(NativePointed, Scalar): Unit` writes
/// that scalar. The callee's own name and its annotation play no part.
impl NativeMemoryAccess {
    pub fn of_shape(params: &[NativeMemoryType], ret: NativeMemoryType) -> Option<Self> {
        use NativeMemoryType::{Pointed, Scalar, Unit};
        match (params, ret) {
            ([Pointed], Scalar(scalar)) => Some(Self::Read(scalar)),
            ([Pointed, Scalar(value)], Unit) => Some(Self::Write(*value)),
            _ => None,
        }
    }
}

pub const NATIVE_PTR: &str = "kotlin/native/internal/NativePtr";

#[cfg(test)]
mod tests {
    use super::*;
    use NativeMemoryType::{Other, Pointed, Scalar, Unit};

    #[test]
    fn a_declared_shape_names_one_access_of_a_fixed_width() {
        let int = NativeMemoryScalar::Int;
        assert_eq!(
            NativeMemoryAccess::of_shape(&[Pointed], Scalar(int)),
            Some(NativeMemoryAccess::Read(int))
        );
        assert_eq!(
            NativeMemoryAccess::of_shape(&[Pointed, Scalar(int)], Unit),
            Some(NativeMemoryAccess::Write(int))
        );
        assert_eq!(NativeMemoryAccess::of_shape(&[Pointed], Other), None);
        assert_eq!(NativeMemoryAccess::of_shape(&[Pointed, Other], Unit), None);
        assert_eq!(NativeMemoryScalar::Pointer.bytes(), 8);
        assert_eq!(
            NativeMemoryScalar::of_ty(Ty::Int).map(NativeMemoryScalar::bytes),
            Some(4)
        );
    }
}
