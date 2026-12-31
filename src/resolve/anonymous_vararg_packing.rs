//! Which vararg an anonymous object's construction site packs into one array, and which source
//! arguments are its elements.

use super::*;

impl ResolvedCtorDelegation {
    /// The vararg slot whose array an anonymous object's construction site builds and forwards as
    /// one constructor parameter: its elements, spreads, a named array (copied there, as a spread
    /// is), or the empty array of no argument at all. A defaulted vararg has no array.
    pub(crate) fn packed_vararg(&self) -> Option<usize> {
        let vararg = self.vararg?;
        (!self.omitted.contains(&vararg)).then_some(vararg)
    }

    /// Whether the source argument at `index` is one element or spread of a packed vararg.
    pub(crate) fn packs_argument(&self, index: usize) -> bool {
        self.packed_vararg()
            .is_some_and(|vararg| self.argument_slots.get(index) == Some(&vararg))
    }
}
