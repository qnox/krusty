//! The `kotlin.Number` conversion members a target reads an erased generic number with, selected
//! once by the handoff.
//!
//! `val x: Int = f()!!` over `fun <T> f(): T` null-checks the erased result and reads it through
//! `Number.toInt`, which dispatches to the number's own class: a builtin number box or a program's
//! own `Number` subclass. The realization runs after checking and cannot select a dependency
//! declaration, so the handoff selects the six conversions through the compilation's symbol source
//! and records their identities here.

use super::IrRuntimeFunction;
use crate::types::Ty;

/// The `Number` conversions a read of an erased number calls, as resolution selected them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct IrNumberRuntime {
    /// The member `kotlin.Number.toX(): X` of each numeric type.
    pub conversions: Vec<NumberConversion>,
}

/// One `Number` member conversion, as resolution selected it.
#[derive(Clone, Debug, PartialEq)]
pub struct NumberConversion {
    /// The numeric type the member converts to.
    pub target: Ty,
    pub function: IrRuntimeFunction,
}

impl IrNumberRuntime {
    /// Every selected conversion.
    pub(crate) fn member_callables(
        &self,
    ) -> impl Iterator<Item = crate::fir::ExternalCallableId> + '_ {
        self.conversions
            .iter()
            .map(|conversion| conversion.function.function)
    }

    /// The selected `Number` member that converts to the numeric `target`.
    pub fn conversion(&self, target: Ty) -> Option<&IrRuntimeFunction> {
        self.conversions
            .iter()
            .find(|conversion| conversion.target == target)
            .map(|conversion| &conversion.function)
    }
}
