//! Whether a class can be extended, and which classes extend a sealed one.

use super::IrClass;
use crate::types::TypeName;

impl IrClass {
    /// Whether this class cannot be extended, so a receiver whose static class it is has exactly
    /// this class: a call to one of its members reaches the member its own table names, whatever
    /// the receiver is. An enum is excluded because an entry with a body is a subclass of it.
    pub fn has_no_subclasses(&self) -> bool {
        !(self.is_interface
            || self.is_open
            || self.is_abstract
            || self.is_sealed
            || self.is_enum
            || self.is_annotation)
    }

    /// A sealed classifier's direct subclasses in kotlinc's order: lexicographical by Kotlin FQ name.
    pub fn sorted_sealed_subclasses(&self) -> Vec<TypeName> {
        let mut subclasses: Vec<TypeName> = self.sealed_subclasses.iter_ids().collect();
        subclasses.sort_by(|a, b| a.fq_name_cmp(*b));
        subclasses
    }
}
