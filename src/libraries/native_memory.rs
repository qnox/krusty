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
    /// The scalar a `get<Name>`/`put<Name>` member spells.
    pub fn of_member_suffix(suffix: &str) -> Option<Self> {
        Some(match suffix {
            "Byte" => Self::Byte,
            "Short" => Self::Short,
            "Int" => Self::Int,
            "Long" => Self::Long,
            "Float" => Self::Float,
            "Double" => Self::Double,
            "NativePtr" => Self::Pointer,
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_member_suffix_names_one_scalar_of_a_fixed_width() {
        assert_eq!(
            NativeMemoryScalar::of_member_suffix("Int").map(NativeMemoryScalar::bytes),
            Some(4)
        );
        assert_eq!(
            NativeMemoryScalar::of_member_suffix("NativePtr").map(NativeMemoryScalar::bytes),
            Some(8)
        );
        assert_eq!(NativeMemoryScalar::of_member_suffix("Vector"), None);
    }
}
