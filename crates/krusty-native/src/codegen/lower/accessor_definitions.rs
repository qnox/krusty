//! Defining the accessor functions a file's lowering recorded.

use super::*;

impl FileLowering<'_> {
    /// Defines every recorded accessor in declaration order: `accessors` is a hashed lookup, and
    /// iterating it would lay the functions out in an order that differs from one compilation to
    /// the next.
    pub(super) fn define_accessors(&mut self) -> Result<(), Unsupported> {
        let mut accessors: Vec<(Slot, FuncId)> = self
            .accessors
            .iter()
            .map(|(slot, id)| (slot.clone(), *id))
            .collect();
        accessors.sort_unstable_by_key(|&(_, id)| id);
        for (slot, id) in accessors {
            self.define_accessor(&slot, id)?;
        }
        Ok(())
    }
}
