//! The expected result a call's widening reads.

use super::*;

/// What a call's expected result asks of its formals: the bindings the expected type spells for
/// them, and that type.
pub(crate) struct ExpectedResult<'a> {
    pub(super) bindings: &'a GSigBinds,
    pub(super) ty: Ty,
    /// Variables an argument fixes exactly. The expectation does not widen them: the result is
    /// checked against it afterwards.
    pub(super) argument_fixed: &'a crate::fx_hash::HashSet<String>,
}

impl<'a> ExpectedResult<'a> {
    pub(crate) fn new(
        bindings: &'a GSigBinds,
        ty: Ty,
        argument_fixed: &'a crate::fx_hash::HashSet<String>,
    ) -> Self {
        Self {
            bindings,
            ty,
            argument_fixed,
        }
    }
}
