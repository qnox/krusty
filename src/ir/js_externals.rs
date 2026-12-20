//! JavaScript operations of a checked external declaration.

use crate::types::Ty;

/// How a declared operand crosses between the Kotlin and JavaScript representations.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum IrJsExternalType {
    Kotlin(Ty),
    Reference {
        nullable: bool,
    },
    /// A Kotlin function value the host calls as a JavaScript function. The declared Kotlin
    /// function type of the operand names its parameter and result types, each of which crosses
    /// as `Kotlin`.
    Function {
        nullable: bool,
    },
}

impl IrJsExternalType {
    /// Whether a value of `ty` crosses by value, as Kotlin/Wasm's JavaScript interop passes it: a
    /// number, `Char` (its code), `Long` (a `BigInt`), the unsigned integers (their unsigned value),
    /// `Boolean`, `String`, or a `Unit` result. Each but `Unit` also crosses when nullable, as its
    /// value or `null`.
    pub fn crosses_by_value(ty: Ty) -> bool {
        ty == Ty::Unit
            || matches!(
                ty.non_null(),
                Ty::String
                    | Ty::Boolean
                    | Ty::Byte
                    | Ty::Short
                    | Ty::Char
                    | Ty::Int
                    | Ty::Long
                    | Ty::Float
                    | Ty::Double
                    | Ty::UByte
                    | Ty::UShort
                    | Ty::UInt
                    | Ty::ULong
            )
    }

    /// Whether `ty` is a nullable scalar, which crosses as a presence flag and its value.
    pub fn is_nullable_scalar(ty: Ty) -> bool {
        ty.is_nullable() && ty.non_null() != Ty::String && Self::crosses_by_value(ty)
    }
}

/// The operation the JavaScript host implements for an external Kotlin declaration.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum IrJsExternalOperation {
    GlobalGet { name: String },
    GlobalCall { name: String },
    Method { name: String },
}

/// The JavaScript operation implemented by a generated static function. A member's receiver
/// is the first parameter.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct IrJsExternal {
    pub operation: IrJsExternalOperation,
    pub parameters: Vec<IrJsExternalType>,
    pub result: IrJsExternalType,
}
