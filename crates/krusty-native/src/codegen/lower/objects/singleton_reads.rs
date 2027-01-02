//! Reading the instance of an `object` declaration: from the slot its getter publishes it in, and
//! through the getter only while the slot is empty.

use super::*;

impl BodyLowering<'_, '_, '_> {
    /// The instance of an `object` declaration.
    pub(in crate::codegen::lower) fn singleton(
        &mut self,
        classifier: TypeName,
    ) -> Result<Option<Value>, Unsupported> {
        // `Unit` is the runtime's, not the program's: every file that mentions it means the same
        // one value, so there is nothing per-file to declare.
        if classifier == krusty::types::wk::unit() {
            return self.runtime_call("kt_unit", &[], any(), &[]);
        }
        // The companion object of a BUILT-IN type. Its members are constants the frontend folds,
        // so the object itself is only ever an identity — and that identity is asked about:
        // `o === Int.Companion` is a corpus case, and `Int` written as a value is the same object.
        // The runtime holds one static object per companion, each with its own descriptor, and
        // one shared empty set, which a library body reads as its `EmptySet`.
        if let Some(symbol) = crate::intrinsics::builtin_companion(classifier)
            .or_else(|| crate::intrinsics::runtime_object(classifier))
        {
            return self.runtime_call(symbol, &[], any(), &[]);
        }
        // Another module's object is read through the entry its module exports.
        if !self.file.lays_out_class(classifier) {
            let instance = krusty::backend::instance_links::InstanceEntry::Object(classifier);
            if let Some(symbol) = self.file.dependency_instances.get(&instance) {
                let id = self.file.import(symbol, &[], Ty::obj_name(classifier))?;
                let slot = self
                    .file
                    .import_data(&crate::symbols::singleton_slot_symbol(symbol))?;
                return Ok(Some(self.published_or_get(slot, id)?));
            }
        }
        let class = self.file.class_of(classifier, "the object")?;
        let Some((slot, getter)) = self.file.classes[class as usize].singleton else {
            return Err(declined!(
                "a singleton value of `{}`, which is not an object declaration",
                classifier.render()
            ));
        };
        // A published instance is what the getter answers, whatever else it would check first: a
        // failed construction clears the slot, so only an absent one needs the getter. A
        // `ThreadLocal` object keeps its instances elsewhere and always asks.
        let per_thread = self.file.ir.classes[class as usize]
            .applied_annotations
            .declares(krusty::types::wk::thread_local());
        if per_thread {
            let func_ref = self.func_ref(getter);
            let call = self.emit_call(func_ref, &[])?;
            return Ok(Some(self.builder.inst_results(call)[0]));
        }
        Ok(Some(self.published_or_get(slot, getter)?))
    }

    /// The instance in `slot`, else what `getter` answers.
    ///
    /// Skip calling `getter` only when the instance pointer at offset 0 is non-null AND the
    /// activity byte at `SINGLETON_ACTIVITY_BYTE` is 0 (neither `ACTIVATING` nor `FAILED`).
    /// Reading a half-initialized object while another thread is inside `init` (and may have
    /// yielded the mutator lock in a foreign call) or reading a failed object must go through
    /// `getter` so `settled_initializer` / failure checks run.
    fn published_or_get(&mut self, slot: DataId, getter: FuncId) -> Result<Value, Unsupported> {
        let address = self.data_address(slot);
        let current = self.builder.ins().load(types::I64, trusted(), address, 0);
        let state = self.builder.ins().load(
            types::I8,
            trusted(),
            address,
            super::SINGLETON_ACTIVITY_BYTE,
        );
        let absent = self.is_null(current);
        let active = self.builder.ins().icmp_imm_u(IntCC::NotEqual, state, 0);
        let ask_getter = self.builder.ins().bor(absent, active);
        let ask = self.builder.create_block();
        let done = self.builder.create_block();
        self.builder.append_block_param(done, types::I64);
        self.builder
            .ins()
            .brif(ask_getter, ask, &[], done, &[current.into()]);
        self.continue_in(ask);
        let func_ref = self.func_ref(getter);
        let call = self.emit_call(func_ref, &[])?;
        let instance = self.builder.inst_results(call)[0];
        if !self.terminated {
            self.builder.ins().jump(done, &[instance.into()]);
        }
        self.continue_in(done);
        Ok(self.builder.block_params(done)[0])
    }
}
