//! Value classes the Native backend carries as their underlying value: building one, and calling
//! a member of one.

use super::*;

impl BodyLowering<'_, '_, '_> {
    /// Whether a construction is the class's own value: a value class whose constructor only
    /// stores its argument, with no object to build and read back.
    pub(super) fn constructs_as_its_value(
        &self,
        class: ClassId,
        ordinal: u32,
        has_enum_base: bool,
    ) -> bool {
        ordinal == 0
            && !has_enum_base
            && self.file.ir.value_constructor_only_stores(class)
            && self
                .file
                .values
                .is_value_class(self.file.ir.classes[class as usize].fq_name)
    }

    /// The value a construction of `class` stands for: its one argument, in the field's type.
    pub(super) fn value_of_construction(
        &mut self,
        class: ClassId,
        arguments: &[Value],
        parameter: Ty,
        name: &str,
    ) -> Result<Option<Value>, Unsupported> {
        let field_type = model::field_storage_ty(self.file.values, self.file.ir, class, 0)?;
        let [argument] = arguments[..] else {
            return Err(declined!("a value class construction of `{name}`"));
        };
        self.convert(argument, Some(parameter), field_type)
    }

    /// A call of a member of a value class: the member takes the VALUE as its receiver, and the
    /// receiver operand, a reference, is the class's box, whose value is read back out of it.
    pub(super) fn value_method_call(
        &mut self,
        class: ClassId,
        fid: FunId,
        receiver: u32,
        args: &[u32],
    ) -> Result<Option<Value>, Unsupported> {
        let Some(id) = self.file.functions[fid as usize] else {
            return Err(declined!(
                "a direct call of the abstract method `{}`",
                self.file.ir.functions[fid as usize].name
            ));
        };
        let params = super::super::super::captures::carried_parameters(self.file.ir, fid);
        let classifier = self.file.ir.classes[class as usize].fq_name;
        // A receiver already carried as the class's value is the value itself: boxing it to read
        // the value back out of the box would allocate for nothing.
        let value = if matches!(
            self.physical_type(receiver).map(|ty| self.carrier(ty)),
            Some(Carrier::Scalar(_, _))
        ) && self.physical_type(receiver) == Some(Ty::obj_name(classifier))
        {
            let Some(value) = self.expression(receiver)? else {
                return Ok(None);
            };
            value
        } else {
            let Some(object) = self.receiver(receiver)? else {
                return Ok(None);
            };
            self.unbox_value(object, classifier)?
        };
        let mut arguments = vec![value];
        arguments.extend(self.arguments(args, &params)?);
        if self.terminated {
            return Ok(None);
        }
        let func_ref = self.func_ref(id);
        let call = self.emit_call(func_ref, &arguments)?;
        Ok(self.builder.inst_results(call).first().copied())
    }
}
