//! The cells a local can hold besides the one a declaration creates.
//!
//! A mutable local a nested declaration captures lives in a cell its declaration creates
//! ([`IrExpr::RefNew`]). A spliced lambda is handed that cell by reading it from the capture field
//! of the class whose member splices it, and binds it to a local of its own. Common IR keeps the
//! element's semantic type, so a backend decides from the initializer, never from the local's
//! type, that the local holds a cell and not the value.

use super::{ExprId, IrExpr, IrFile};
use crate::types::Ty;

pub mod holders;

impl IrFile {
    /// The element type of the cell `init` yields, when it is a cell: one a declaration creates,
    /// or the one a marked class capture field stores.
    pub fn shared_cell_element(&self, init: ExprId) -> Option<Ty> {
        match self.expr(init) {
            IrExpr::RefNew { elem, .. } => Some(*elem),
            IrExpr::GetField { class, index, .. } => self
                .shared_class_capture_fields
                .get(&(*class, *index))
                .copied(),
            _ => None,
        }
    }
}
