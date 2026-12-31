//! A read of a property the compiler declared on a class it generated.

use super::*;

impl<'a, 'b, 'c> BodyLowering<'a, 'b, 'c> {
    /// A read of a property the compiler declared on a generated class of this file, which has no
    /// checked property: the read names the declaration itself.
    pub(super) fn generated_property_read(
        &mut self,
        owner: TypeName,
        declaration: u32,
        receiver: u32,
    ) -> Result<Option<Value>, Unsupported> {
        let class = self.file.class_of(owner, "a generated property read on")?;
        let Some(object) = self.receiver(receiver)? else {
            return Ok(None);
        };
        self.property_read_of(class, declaration as usize, object)
    }
}
