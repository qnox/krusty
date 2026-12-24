//! Appending nodes to a [`KlibIrArena`] a producer builds, as the decoder appends the nodes it reads.

use super::tree::{
    KlibIrArena, KlibIrExpr, KlibIrExprId, KlibIrExprKind, KlibIrType, KlibIrTypeId,
    KlibIrVariable, KlibIrVariableId,
};

fn next_id(length: usize) -> u32 {
    u32::try_from(length).expect("an arena fits u32")
}

impl KlibIrArena {
    pub(crate) fn push_type(&mut self, ty: KlibIrType) -> KlibIrTypeId {
        self.types.push(ty);
        KlibIrTypeId(next_id(self.types.len() - 1))
    }

    pub(crate) fn push_expr(
        &mut self,
        ty: Option<KlibIrTypeId>,
        kind: KlibIrExprKind,
    ) -> KlibIrExprId {
        self.exprs.push(KlibIrExpr { ty, kind });
        KlibIrExprId(next_id(self.exprs.len() - 1))
    }

    pub(crate) fn push_variable(&mut self, variable: KlibIrVariable) -> KlibIrVariableId {
        self.variables.push(variable);
        KlibIrVariableId(next_id(self.variables.len() - 1))
    }
}
