//! The stdlib declarations counted-loop and range-membership realization calls on its own,
//! selected once by the handoff.
//!
//! kotlinc's `RangeContainsLowering` orders two unsigned values through the inline
//! `UInt.compareTo`/`ULong.compareTo`, whose body is the stdlib's `uintCompare`/`ulongCompare`.
//! The realization runs after checking and cannot select a dependency declaration, so the handoff
//! selects them through the compilation's symbol source and records their identities here.

use super::IrRuntimeFunction;
use crate::types::Ty;

/// The ordering functions of the unsigned counters, as resolution selected them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct IrRangeRuntime {
    /// `kotlin.uintCompare(Int, Int): Int`.
    pub uint_compare: Option<IrRuntimeFunction>,
    /// `kotlin.ulongCompare(Long, Long): Int`.
    pub ulong_compare: Option<IrRuntimeFunction>,
}

impl IrRangeRuntime {
    /// The selected ordering of the unsigned `counter`, `None` for any other counter.
    pub fn unsigned_compare(&self, counter: Ty) -> Option<&IrRuntimeFunction> {
        match counter {
            Ty::UInt => self.uint_compare.as_ref(),
            Ty::ULong => self.ulong_compare.as_ref(),
            _ => None,
        }
    }
}
