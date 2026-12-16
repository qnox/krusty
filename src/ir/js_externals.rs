//! JavaScript operations of a checked external declaration.

use crate::types::Ty;

/// How a declared operand crosses between the Kotlin and JavaScript representations.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum IrJsExternalType {
    Kotlin(Ty),
    /// A Kotlin function value invoked by the JavaScript host.
    Callback(Ty),
    Reference {
        nullable: bool,
    },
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
