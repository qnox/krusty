//! Checked value parameters of one FIR body: their bindings, retained defaults, and `vararg`.

use super::{FirBody, FirExprId, LocalValueId, OriginId, ResolvedTy};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FirValueParameter {
    pub origin: OriginId,
    pub value: LocalValueId,
    pub ty: ResolvedTy,
    pub name: FirValueParameterName,
    /// The value is a non-null Java value held as a box (`EnhancedNullability`): the parameter
    /// guards it at entry although its type is the flexible `T!` of the Java declaration.
    pub enhanced: bool,
}

/// What names a value parameter. Kotlin gives the two parameters that bind no name of their own
/// special names (`<unused var>`, `<destruct>`), which declaration metadata records.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FirValueParameterName {
    /// The name the parameter binds in its body, source-written or the implicit `it`.
    Bound,
    /// A lambda's `_` parameter.
    Unused,
    /// A lambda parameter written as a destructuring declaration `(a, b)`.
    Destructured,
    /// A script's implicit receiver with this ordinal, which a script statement reads. It has no
    /// source name.
    ScriptReceiver { ordinal: u32 },
}

impl FirValueParameter {
    /// A parameter that binds its own name in the body.
    pub fn bound(origin: OriginId, value: LocalValueId, ty: ResolvedTy) -> Self {
        Self {
            origin,
            value,
            ty,
            name: FirValueParameterName::Bound,
            enhanced: false,
        }
    }

    /// A script's implicit receiver `ordinal`.
    pub fn script_receiver(
        origin: OriginId,
        value: LocalValueId,
        ty: ResolvedTy,
        ordinal: u32,
    ) -> Self {
        Self {
            origin,
            value,
            ty,
            name: FirValueParameterName::ScriptReceiver { ordinal },
            enhanced: false,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FirDefaultValue {
    pub origin: OriginId,
    pub parameter: u32,
    /// Checked declaration-boundary type of this default's parameter. Context type receivers are
    /// not runtime value parameters, so their presence makes `parameter` unsuitable as an index
    /// into [`FirBody::parameters`]. Lowering consumes this resolved type directly.
    pub ty: ResolvedTy,
    pub value: FirExprId,
}

/// The declared `vararg` parameter of a local function body.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FirVarargParameter {
    /// Index among the declared parameters, context parameters first; receivers and captures are
    /// not counted.
    pub index: u32,
    /// No value parameter follows it.
    pub is_last: bool,
}

impl FirBody {
    pub fn set_vararg_parameter(&mut self, parameter: FirVarargParameter) {
        assert!(
            self.vararg_parameter.replace(parameter).is_none(),
            "a FIR body declares at most one vararg parameter"
        );
    }

    pub const fn vararg_parameter(&self) -> Option<FirVarargParameter> {
        self.vararg_parameter
    }
}
