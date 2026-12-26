//! JavaScript operations of a checked external declaration.

use crate::types::Ty;

/// How a declared operand crosses between the Kotlin and JavaScript representations.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum IrJsExternalType {
    Kotlin(Ty),
    Reference {
        nullable: bool,
    },
    /// A Kotlin function value the host calls as a JavaScript function. `callback` indexes the
    /// declaration's `callbacks`, which say how each parameter and the result of the function
    /// cross.
    Function {
        nullable: bool,
        callback: u32,
    },
}

/// How the parameters and the result of a Kotlin function value cross when the host calls it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct IrJsExternalCallback {
    pub parameters: Vec<IrJsExternalType>,
    pub result: IrJsExternalType,
}

impl IrJsExternalCallback {
    /// Register the checked crossing contract, using one ordinal for equal callback shapes.
    pub fn register(self, callbacks: &mut Vec<Self>, nullable: bool) -> IrJsExternalType {
        let index = callbacks
            .iter()
            .position(|known| *known == self)
            .unwrap_or_else(|| {
                callbacks.push(self);
                callbacks.len() - 1
            });
        IrJsExternalType::Function {
            nullable,
            callback: index as u32,
        }
    }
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
    GlobalGet {
        name: String,
    },
    GlobalCall {
        name: String,
    },
    /// `new Name(...arguments)` of a global JavaScript class; the result is the new instance.
    Construct {
        name: String,
    },
    Method {
        name: String,
    },
    /// A function whose whole body is `js(code)`, which kotlinc's `JsCodeCallsLowering` turns into
    /// the JavaScript function `code` spells over the function's own parameters, named as the
    /// source names them. `returns` tells whether the body returned the call.
    Code {
        parameters: Vec<String>,
        code: String,
        returns: bool,
    },
}

/// The JavaScript operation implemented by a generated static function. A member's receiver
/// is the first parameter.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct IrJsExternal {
    pub operation: IrJsExternalOperation,
    pub parameters: Vec<IrJsExternalType>,
    pub result: IrJsExternalType,
    /// The function values the operands cross as, by `Function::callback`.
    pub callbacks: Vec<IrJsExternalCallback>,
    /// The package of the external declaration, which qualifies the class kotlinc-wasm gives a
    /// function value that wraps a JavaScript function this declaration passes.
    pub package: Vec<String>,
}
