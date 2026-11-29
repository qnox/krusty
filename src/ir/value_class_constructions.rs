//! The value class an erased construction expression belongs to.

use super::{ExprId, IrFile};
use crate::types::{Ty, TypeName};

impl IrFile {
    /// Preserve the source meaning of a value-class construction after the JVM pass replaces its
    /// generic `New` node with a target helper call. The safety gate uses this pass-produced fact instead
    /// of trusting generated method names, which are neither semantic identities nor reserved names.
    pub fn record_erased_value_construction(
        &mut self,
        expression: ExprId,
        owner: TypeName,
        underlying: Ty,
    ) {
        self.erased_value_constructions
            .insert(expression, (owner, underlying));
    }

    /// The value class a construction expression erased to its underlying value, which is the
    /// class the expression's unboxed result belongs to whatever type its `constructor-impl`
    /// function declares (`Level(val id: Id)` constructs a `Level` through a function returning
    /// `Id`).
    pub fn erased_value_construction(&self, expression: ExprId) -> Option<TypeName> {
        self.erased_value_constructions
            .get(&expression)
            .map(|(owner, _)| *owner)
    }
}
