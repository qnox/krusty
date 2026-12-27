//! A C global an interop library reads through the address a C function returns.
//!
//! A macro such as `errno` expands to `*f()`. Its getter's provider authenticated the function
//! ([`krusty::libraries::DirectCFunction::is_dereferenced`]), so this backend only maps the
//! representation: call the function for the address and load the value's carrier from it. The
//! load follows the call at once, so nothing this backend emits in between can disturb a value
//! such as the calling thread's `errno`.

use cranelift_codegen::ir::MemFlagsData;
use krusty::fir::ExternalPropertyId;
use krusty::libraries::DirectCFunction;

use super::*;

impl BodyLowering<'_, '_, '_> {
    /// The C function whose result the getter of `target` dereferences, when its provider
    /// authenticated one.
    pub(super) fn dereferencing_getter(
        &self,
        target: ExternalPropertyId,
    ) -> Option<DirectCFunction> {
        let property = self.file.callables.property(target)?;
        self.file
            .callables
            .callable(property.getter)?
            .direct_c_function
            .clone()
            .filter(|function| {
                function.is_dereferenced()
                    || function.is_global()
                    || function.constant_address().is_some()
            })
    }

    /// The value a call of `function` points to, as `result`.
    pub(super) fn dereferenced_c_read(
        &mut self,
        function: &DirectCFunction,
        result: Ty,
    ) -> Result<Option<Value>, Unsupported> {
        if let Some(address) = function.constant_address() {
            let Some(clif) = self.carrier(result).clif() else {
                return Err(declined!(
                    "a pointer constant read as `{result:?}`, which has no value"
                ));
            };
            return Ok(Some(self.builder.ins().iconst(clif, address)));
        }
        let symbol = function.symbol();
        let Some(clif) = self.carrier(result).clif() else {
            return Err(declined!(
                "a read of the C global behind `{symbol}` as `{result:?}`, which has no value"
            ));
        };
        let address = if function.is_global() {
            let data = self.file.import_data(symbol)?;
            self.data_address(data)
        } else {
            let Some(address) = self.runtime_call(symbol, &[], Ty::Long, &[])? else {
                return Err(declined!("the address `{symbol}` returns is not a value"));
            };
            address
        };
        Ok(Some(self.builder.ins().load(
            clif,
            MemFlagsData::new(),
            address,
            0,
        )))
    }
}
