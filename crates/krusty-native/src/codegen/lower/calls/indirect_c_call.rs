//! The lowering of a call through a C function pointer.
//!
//! The common preparation recorded the C signature the call binds
//! ([`krusty::ir::IrCheckedOperation::IndirectCCall`]). This loads the address the pointer holds
//! and calls it with that signature, entering a native state around the call as a direct C call
//! does, so no Kotlin semantics are decided here.

use super::c_calls::{is_pointer, is_values_ref, spelling};
use super::*;

impl BodyLowering<'_, '_, '_> {
    pub(in super::super) fn indirect_c_call(
        &mut self,
        operation: &krusty::ir::IrCheckedOperation,
    ) -> Result<Option<Value>, Unsupported> {
        let krusty::ir::IrCheckedOperation::IndirectCCall {
            pointer,
            arguments,
            parameters,
            result,
            ..
        } = operation
        else {
            return Err("a checked operation that is not an indirect C call".into());
        };
        if parameters.len() != arguments.len() {
            return Err("an indirect C call whose arguments disagree with its signature".into());
        }
        for ty in parameters.iter().chain([result]) {
            if is_values_ref(*ty) || (matches!(self.carrier(*ty), Carrier::Ref) && !is_pointer(*ty))
            {
                return Err(declined!(
                    "a call through a C function pointer passing `{}`, which has no C representation here",
                    spelling(*ty)
                ));
            }
        }
        let Some(pointer_type) = self.checked_type(*pointer) else {
            return Err("an indirect C call through a pointer of an unknown type".into());
        };
        let Some(address) = self.coerce(*pointer, pointer_type)? else {
            return Err("a function pointer of `Unit`".into());
        };
        if self.terminated {
            return Ok(None);
        }
        let mut values = Vec::with_capacity(arguments.len());
        for (ty, argument) in parameters.iter().zip(arguments) {
            let Some(value) = self.coerce(*argument, *ty)? else {
                return Err("a `Unit` argument".into());
            };
            if self.terminated {
                return Ok(None);
            }
            values.push(value);
        }
        let signature = self.file.signature_of(parameters, *result)?;
        self.foreign_call(true, &mut |body| {
            let signature = body.builder.import_signature(signature.clone());
            Ok(body
                .builder
                .ins()
                .call_indirect(signature, address, &values))
        })
    }
}
