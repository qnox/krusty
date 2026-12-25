//! `kotlinx.cinterop.staticCFunction(function)`: the address of a C-callable entry for a function
//! that captures nothing; the checker rejects any other argument with kotlinc's diagnostic.
//!
//! kotlinc lowers the lambda or function reference to a top-level function with a C signature and
//! takes its address. A lambda that captures nothing already is that function: its implementation
//! function takes exactly the lambda's own parameters. The entry here forwards C's operands to it
//! and, because no Kotlin frame stands above a C caller to receive an exception, ends the process
//! with what kotlinc-native reports when one escapes. Which function it wraps is the
//! lambda's identity, so one entry serves every use of it.
//!
//! C calls the entry on whatever thread it likes, so the entry is also where Kotlin starts again:
//! it takes the runtime's mutator lock (`kt_callback_enter`), which attaches a thread the runtime
//! has not seen, and gives it back (`kt_callback_leave`) before C continues.

use super::*;

/// The room a callback keeps on its frame for the runtime's `KThreadEntry`; the runtime asserts
/// its record fits (`KT_THREAD_ENTRY_BYTES`).
const THREAD_ENTRY_BYTES: u32 = 192;

impl BodyLowering<'_, '_, '_> {
    pub(super) fn static_c_function(&mut self, args: &[u32]) -> Result<Option<Value>, Unsupported> {
        let [function] = args else {
            return Err("a `staticCFunction` call with malformed operands".into());
        };
        let mut function = *function;
        while let IrExpr::TypeOp {
            op: IrTypeOp::ImplicitCoercion,
            arg,
            ..
        } = self.file.ir.expr(function)
        {
            function = *arg;
        }
        let Some(site) = functions::closure_site(self.file, self.file.ir.expr(function)) else {
            return Err(declined!(
                "a `staticCFunction` argument that is no function literal or unbound reference, which the checker rejects"
            ));
        };
        let site = site?;
        if !site.captures().is_empty() {
            return Err(declined!(
                "a capturing `staticCFunction` argument, which the checker rejects"
            ));
        }
        let entry = self.file.static_c_entry(site.implementation())?;
        let entry = self.func_ref(entry);
        Ok(Some(self.builder.ins().func_addr(types::I64, entry)))
    }
}

impl FileLowering<'_> {
    /// The C-callable entry of the implementation function `function`, defined on first use.
    fn static_c_entry(&mut self, function: u32) -> Result<FuncId, Unsupported> {
        if let Some(&entry) = self.static_c_entries.get(&function) {
            return Ok(entry);
        }
        let Some(target) = self.functions[function as usize] else {
            return Err(declined!("a `staticCFunction` target with no body"));
        };
        let params = super::super::super::captures::carried_parameters(self.ir, function);
        let ret = self.ir.functions[function as usize].ret;
        for ty in params.iter().chain([&ret]) {
            if matches!(self.carrier(*ty), Carrier::Ref)
                // A function returning `Unit` is a C function returning `void`.
                && !(*ty == ret
                    && ty
                        .non_null()
                        .nominal_classifier()
                        .is_some_and(|name| name.matches("kotlin/Unit")))
                && !ty
                    .non_null()
                    .nominal_classifier()
                    .is_some_and(|name| name.matches("kotlinx/cinterop/CPointer"))
            {
                return Err(declined!(
                    "a `staticCFunction` over a function crossing `{}`, which has no C representation here",
                    format!("{ty:?}")
                ));
            }
        }
        let signature = self.signature_of(&params, ret)?;
        let name = format!("kt_static_c_function_{function}");
        let entry = self
            .module
            .declare_function(&name, Linkage::Local, &signature)
            .map_err(|error| format!("declaring `{name}` ({error})"))?;
        self.static_c_entries.insert(function, entry);
        let uncaught = self.import("kt_end_on_uncaught_callback", &[], Ty::Unit)?;
        let enter = self.import("kt_callback_enter", &[any(), any()], Ty::Unit)?;
        let leave = self.import("kt_callback_leave", &[any()], Ty::Unit)?;
        self.emit_function(entry, signature, ret, &name, &mut |body, arguments| {
            // An exception leaving the function ends the process: nothing above a C frame can
            // catch it.
            let slot = body.builder.create_sized_stack_slot(StackSlotData::new(
                StackSlotKind::ExplicitSlot,
                THREAD_ENTRY_BYTES,
                4,
            ));
            let record = body.builder.ins().stack_addr(types::I64, slot, 0);
            // Above every frame the callback runs: the end of the record.
            let bottom = body
                .builder
                .ins()
                .stack_addr(types::I64, slot, THREAD_ENTRY_BYTES as i32);
            let enter = body.func_ref(enter);
            body.builder.ins().call(enter, &[record, bottom]);
            let fatal = body.builder.create_block();
            body.handlers.push(fatal);
            let target = body.func_ref(target);
            let call = body.emit_call(target, arguments)?;
            body.handlers.pop();
            let result = body.builder.inst_results(call).first().copied();
            let leave = body.func_ref(leave);
            body.builder.ins().call(leave, &[record]);
            match result {
                Some(result) if body.carrier(ret) != Carrier::Void => {
                    body.builder.ins().return_(&[result]);
                }
                _ => {
                    body.builder.ins().return_(&[]);
                }
            }
            body.continue_in(fatal);
            body.builder.seal_block(fatal);
            let uncaught = body.func_ref(uncaught);
            body.builder.ins().call(uncaught, &[]);
            body.builder.ins().trap(TrapCode::unwrap_user(1));
            body.terminate();
            Ok(())
        })?;
        Ok(entry)
    }
}
