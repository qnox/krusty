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
use crate::codegen::struct_abi::{classify_struct, EightbyteClass, StructPassing, StructScalar};
use cranelift_codegen::ir::{AbiParam, ArgumentPurpose, MemFlagsData};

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

impl BodyLowering<'_, '_, '_> {
    /// `staticCFunction` over a function that takes or returns a `CValue`: the same entry, with
    /// the struct operands crossing as the registers or stack copies the C ABI names.
    pub(super) fn static_c_struct_entry(
        &mut self,
        operation: &krusty::ir::IrCheckedOperation,
    ) -> Result<Option<Value>, Unsupported> {
        let krusty::ir::IrCheckedOperation::StaticCStructEntry { function, .. } = operation else {
            return Err("a checked operation that is not a C struct entry".into());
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
        let entry = self
            .file
            .static_c_struct_entry(site.implementation(), operation)?;
        let entry = self.func_ref(entry);
        Ok(Some(self.builder.ins().func_addr(types::I64, entry)))
    }
}

fn eightbyte_type(class: EightbyteClass) -> Ty {
    match class {
        EightbyteClass::Integer => Ty::Long,
        EightbyteClass::Sse => Ty::Double,
    }
}

fn clif_type(class: EightbyteClass) -> types::Type {
    match class {
        EightbyteClass::Integer => types::I64,
        EightbyteClass::Sse => types::F64,
    }
}

/// How one `CValue` parameter or result of a struct entry crosses the C ABI.
struct StructCrossing {
    size: u32,
    passing: StructPassing,
}

impl FileLowering<'_> {
    fn struct_crossing(&self, ty: Ty) -> Result<Option<StructCrossing>, Unsupported> {
        let Some(class) = ty
            .non_null()
            .nominal_classifier()
            .filter(|class| class.matches("kotlinx/cinterop/CValue"))
            .and_then(|_| ty.non_null().type_args().first().copied())
            .and_then(|class| class.non_null().nominal_classifier())
        else {
            return Ok(None);
        };
        let layout = self
            .classifiers
            .c_struct_layout(class)
            .ok_or_else(|| declined!("`{}` has no C struct layout here", class.render()))?;
        let scalars: Vec<StructScalar> = layout
            .scalars
            .iter()
            .map(|scalar| StructScalar {
                offset: scalar.offset,
                size: scalar.size,
                float: scalar.float,
            })
            .collect();
        Ok(Some(StructCrossing {
            size: layout.size,
            passing: classify_struct(layout.size, &scalars),
        }))
    }

    /// The C-callable entry of `function` when it takes or returns a `CValue`, defined on first
    /// use. It enters Kotlin as [`Self::static_c_entry`] does, builds each `CValue` parameter from
    /// the bytes C passed, and writes a `CValue` result to where the C ABI expects it.
    fn static_c_struct_entry(
        &mut self,
        function: u32,
        operation: &krusty::ir::IrCheckedOperation,
    ) -> Result<FuncId, Unsupported> {
        if let Some(&entry) = self.static_c_entries.get(&function) {
            return Ok(entry);
        }
        let krusty::ir::IrCheckedOperation::StaticCStructEntry {
            reads, returned, ..
        } = operation
        else {
            return Err("a checked operation that is not a C struct entry".into());
        };
        let Some(target) = self.functions[function as usize] else {
            return Err(declined!("a `staticCFunction` target with no body"));
        };
        let params = super::super::super::captures::carried_parameters(self.ir, function);
        let ret = self.ir.functions[function as usize].ret;
        // The C signature: one operand per eightbyte of a struct that fits registers, a stack
        // copy for one that does not, and a hidden result pointer for a result in memory.
        let mut carried: Vec<Ty> = Vec::new();
        let mut copies: Vec<(usize, u32)> = Vec::new();
        let mut crossings = Vec::with_capacity(params.len());
        for ty in &params {
            let crossing = self.struct_crossing(*ty)?;
            match &crossing {
                None => {
                    if matches!(self.carrier(*ty), Carrier::Ref)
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
                    carried.push(*ty);
                }
                Some(StructCrossing {
                    passing: StructPassing::Registers(classes),
                    ..
                }) => carried.extend(classes.iter().map(|class| eightbyte_type(*class))),
                Some(StructCrossing {
                    size,
                    passing: StructPassing::Memory,
                }) => {
                    copies.push((carried.len(), *size));
                    carried.push(Ty::Long);
                }
            }
            crossings.push(crossing);
        }
        let result_crossing = self.struct_crossing(ret)?;
        let mut returned_classes: Vec<EightbyteClass> = Vec::new();
        let mut returns_through_pointer = false;
        let mut returned_ty = ret;
        match &result_crossing {
            None => {
                if matches!(self.carrier(ret), Carrier::Ref)
                    && !ret
                        .non_null()
                        .nominal_classifier()
                        .is_some_and(|name| name.matches("kotlinx/cinterop/CPointer"))
                {
                    return Err(declined!(
                        "a `staticCFunction` over a function crossing `{}`, which has no C representation here",
                        format!("{ret:?}")
                    ));
                }
            }
            Some(StructCrossing {
                passing: StructPassing::Registers(classes),
                ..
            }) => {
                returned_ty = eightbyte_type(classes[0]);
                returned_classes = classes.clone();
            }
            Some(StructCrossing {
                passing: StructPassing::Memory,
                ..
            }) => {
                returns_through_pointer = true;
                returned_ty = Ty::Unit;
                carried.insert(0, Ty::Long);
                for (position, _) in &mut copies {
                    *position += 1;
                }
            }
        }
        let mut signature = self.signature_of(&carried, returned_ty)?;
        for (position, size) in &copies {
            signature.params[*position] =
                AbiParam::special(types::I64, ArgumentPurpose::StructArgument(*size));
        }
        if let Some(second) = returned_classes.get(1) {
            signature.returns.push(AbiParam::new(clif_type(*second)));
        }
        let name = format!("kt_static_c_function_{function}");
        let entry = self
            .module
            .declare_function(&name, Linkage::Local, &signature)
            .map_err(|error| format!("declaring `{name}` ({error})"))?;
        self.static_c_entries.insert(function, entry);
        let uncaught = self.import("kt_end_on_uncaught_callback", &[], Ty::Unit)?;
        let enter = self.import("kt_callback_enter", &[any(), any()], Ty::Unit)?;
        let leave = self.import("kt_callback_leave", &[any()], Ty::Unit)?;
        let reads = reads.clone();
        let returned = returned.clone();
        let param_types = params.clone();
        self.emit_function(entry, signature, Ty::Unit, &name, &mut |body, arguments| {
            let slot = body.builder.create_sized_stack_slot(StackSlotData::new(
                StackSlotKind::ExplicitSlot,
                THREAD_ENTRY_BYTES,
                4,
            ));
            let record = body.builder.ins().stack_addr(types::I64, slot, 0);
            let bottom = body
                .builder
                .ins()
                .stack_addr(types::I64, slot, THREAD_ENTRY_BYTES as i32);
            let enter = body.func_ref(enter);
            body.builder.ins().call(enter, &[record, bottom]);
            let fatal = body.builder.create_block();
            body.handlers.push(fatal);
            // The hidden result pointer comes first; every other operand follows in order.
            let mut incoming = arguments.iter().copied();
            let result_pointer = returns_through_pointer.then(|| incoming.next()).flatten();
            let mut kotlin_arguments: Vec<Value> = Vec::new();
            for (index, ty) in param_types.iter().enumerate() {
                match (&crossings[index], &reads[index]) {
                    (Some(crossing), Some(receive)) => {
                        let address = match &crossing.passing {
                            StructPassing::Registers(classes) => {
                                let data = StackSlotData::new(
                                    StackSlotKind::ExplicitSlot,
                                    crossing.size.next_multiple_of(8),
                                    4,
                                );
                                let copy = body.builder.create_sized_stack_slot(data);
                                let address = body.builder.ins().stack_addr(types::I64, copy, 0);
                                for (eightbyte, _) in classes.iter().enumerate() {
                                    let value = incoming.next().expect("an eightbyte operand");
                                    body.builder.ins().store(
                                        MemFlagsData::new(),
                                        value,
                                        address,
                                        (eightbyte * 8) as i32,
                                    );
                                }
                                address
                            }
                            StructPassing::Memory => incoming.next().expect("a struct copy"),
                        };
                        let struct_type = ty.non_null().type_args()[0];
                        let variable = body.declare_value(receive.local, struct_type)?;
                        body.builder.def_var(variable, address);
                        let Some(value) = body.coerce(receive.read, *ty)? else {
                            return Err("a `Unit` struct operand".into());
                        };
                        kotlin_arguments.push(value);
                    }
                    _ => kotlin_arguments.push(incoming.next().expect("a scalar operand")),
                }
            }
            let target = body.func_ref(target);
            let call = body.emit_call(target, &kotlin_arguments)?;
            let result = body.builder.inst_results(call).first().copied();
            let mut returned_registers: Vec<Value> = Vec::new();
            if let (Some(returned), Some(crossing), Some(object)) =
                (&returned, &result_crossing, result)
            {
                let variable = body.declare_value(returned.object_local, ret)?;
                body.builder.def_var(variable, object);
                let (address, registers) = match &crossing.passing {
                    StructPassing::Registers(classes) => {
                        let data = StackSlotData::new(
                            StackSlotKind::ExplicitSlot,
                            crossing.size.next_multiple_of(8),
                            4,
                        );
                        let copy = body.builder.create_sized_stack_slot(data);
                        (
                            body.builder.ins().stack_addr(types::I64, copy, 0),
                            Some(classes.clone()),
                        )
                    }
                    StructPassing::Memory => {
                        (result_pointer.expect("a hidden result pointer"), None)
                    }
                };
                let pointer_type = match body.file.ir.expr(returned.write) {
                    krusty::ir::IrExpr::Call { args, .. } => args
                        .first()
                        .and_then(|pointer| body.checked_type(*pointer))
                        .unwrap_or(Ty::Long),
                    _ => Ty::Long,
                };
                let variable = body.declare_value(returned.pointer_local, pointer_type)?;
                body.builder.def_var(variable, address);
                body.statement(returned.write)?;
                if let Some(classes) = registers {
                    for (eightbyte, class) in classes.iter().enumerate() {
                        returned_registers.push(body.builder.ins().load(
                            clif_type(*class),
                            MemFlagsData::new(),
                            address,
                            (eightbyte * 8) as i32,
                        ));
                    }
                }
            }
            body.handlers.pop();
            let leave = body.func_ref(leave);
            body.builder.ins().call(leave, &[record]);
            if result_crossing.is_some() {
                body.builder.ins().return_(&returned_registers);
            } else {
                match result {
                    Some(result) if body.carrier(ret) != Carrier::Void => {
                        body.builder.ins().return_(&[result]);
                    }
                    _ => {
                        body.builder.ins().return_(&[]);
                    }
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
        // A `Unit` result is C's `void`: nothing crosses.
        let returns_unit = ret == Ty::Unit
            || ret
                .nominal_classifier()
                .is_some_and(|name| name.matches("kotlin/Unit"));
        let crossing = params.iter().chain((!returns_unit).then_some(&ret));
        for ty in crossing {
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
