//! Calls of a member itself, with no table read: the member no table dispatches, and the member
//! of a class that is final by declaration.

use super::*;

/// Whether a call of a member itself tests its receiver for `null` first.
#[derive(Clone, Copy, PartialEq, Eq)]
enum NullReceiver {
    /// As a call through the class's table tests it.
    Checked,
    /// The member is reached only with an instance: a constructor's initializer, a dependency
    /// class's own final member.
    Unchecked,
}

impl BodyLowering<'_, '_, '_> {
    /// A call of a method its class's table does not dispatch: a member of a dependency class
    /// that no subclass can override, such as its constructor initializer or a final member.
    pub(super) fn direct_method_call(
        &mut self,
        fid: FunId,
        receiver: u32,
        args: &[u32],
    ) -> Result<Option<Value>, Unsupported> {
        self.call_member_itself(fid, receiver, args, NullReceiver::Unchecked)
    }

    /// A call of a member of a class that is final by declaration: no table can hold another
    /// function for it, so the call names the member itself. The receiver is checked for null
    /// exactly as a call through the table checks it.
    pub(super) fn final_class_member_call(
        &mut self,
        fid: FunId,
        receiver: u32,
        args: &[u32],
    ) -> Result<Option<Value>, Unsupported> {
        self.call_member_itself(fid, receiver, args, NullReceiver::Checked)
    }

    /// `receiver.fid(args)` as a call of `fid` itself, with no table read.
    fn call_member_itself(
        &mut self,
        fid: FunId,
        receiver: u32,
        args: &[u32],
        null_receiver: NullReceiver,
    ) -> Result<Option<Value>, Unsupported> {
        let Some(id) = self.file.functions[fid as usize] else {
            return Err(declined!(
                "a direct call of the abstract method `{}`",
                self.file.ir.functions[fid as usize].name
            ));
        };
        let params = super::super::super::captures::carried_parameters(self.file.ir, fid);
        let Some(object) = self.receiver(receiver)? else {
            return Ok(None);
        };
        let mut arguments = vec![object];
        arguments.extend(self.arguments(args, &params)?);
        if self.terminated {
            return Ok(None);
        }
        // After the arguments, where a call through the table checks its receiver.
        if null_receiver == NullReceiver::Checked {
            self.null_check(object)?;
        }
        let func_ref = self.func_ref(id);
        let call = self.emit_call(func_ref, &arguments)?;
        Ok(self.builder.inst_results(call).first().copied())
    }
}
