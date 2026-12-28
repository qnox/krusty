//! An allocation without its constructor: the instance a constructor expanded into its caller
//! creates before the spliced body fills its fields in.

use super::type_checks::is_runtime_constructed;
use super::*;

impl<'a, 'b, 'c> BodyLowering<'a, 'b, 'c> {
    /// A zeroed instance of `class` with its type stamped and no constructor run: what a
    /// constructor expanded into its caller allocates before the spliced body fills it in.
    pub(super) fn allocation(&mut self, class: ClassId) -> Result<Option<Value>, Unsupported> {
        let declaration = &self.file.ir.classes[class as usize];
        let classifier = declaration.fq_name;
        let name = classifier.render();
        if declaration.is_object
            || declaration.is_abstract
            || declaration.is_sealed
            || declaration.is_interface
            || declaration.is_enum
            || declaration.is_value
            || is_runtime_constructed(self.file, classifier)
            || self.file.values.is_value_class(classifier)
        {
            return Err(declined!("an allocation of `{name}`"));
        }
        let descriptor = self.file.classes[class as usize].descriptor;
        let size = self.file.model.layout(class).instance_size;
        Ok(Some(self.allocate(descriptor, size)?))
    }
}
