//! Value classes the Native backend carries as their underlying value: building one, and calling
//! a member of one.

use super::*;

impl BodyLowering<'_, '_, '_> {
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
        let Some(value) = self.value_receiver_value(receiver, classifier)? else {
            return Ok(None);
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
