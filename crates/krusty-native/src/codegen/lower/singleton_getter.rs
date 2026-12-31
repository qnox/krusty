//! The getter of an `object`'s one instance: the static slot it lives in and the initializer that
//! fills it.

use super::*;

impl<'a> FileLowering<'a> {
    /// An `object` declaration: one lazily constructed instance in a static slot that is a
    /// registered collector root, so whatever the singleton references stays alive through every
    /// collection. The slot is assigned before the constructor runs, so the root exists before
    /// anything the constructor allocates.
    pub(super) fn define_singleton_getter(&mut self, class: ClassId) -> Result<(), Unsupported> {
        // The activation byte follows the reference in both a global and kt_thread_object_slot.
        const ACTIVITY_BYTE: i32 = 8;
        const ACTIVATING: i64 = 1;
        const FAILED: i64 = 2;
        let (slot, getter) = self.classes[class as usize]
            .singleton
            .expect("declared as an object");
        let descriptor = self.classes[class as usize].descriptor;
        let constructor = self.classes[class as usize].constructor.ok_or_else(|| {
            format!(
                "an `object` with no primary constructor (`{}`)",
                self.ir.classes[class as usize].fq_name()
            )
        })?;
        let size = self.model.layout(class).instance_size;
        let mut description = DataDescription::new();
        description.define_zeroinit(ACTIVITY_BYTE as usize + 1);
        description.set_align(8);
        self.module
            .define_data(slot, &description)
            .map_err(|error| format!("defining the singleton slot ({error})"))?;

        let owner = self
            .ir
            .classes
            .iter()
            .position(|candidate| {
                candidate.companion_class == Some(self.ir.classes[class as usize].fq_name_id())
            })
            .map(|owner| owner as ClassId);
        // An enum builds its constants first. The enum initializer then calls this getter,
        // and its own flag keeps that second call from starting the enum again.
        let enclosing_enum = owner
            .and_then(|owner| self.ir.enum_initializers().get(&owner))
            .and_then(|initializer| self.functions[initializer.function as usize]);
        let activate_owner = owner.filter(|&owner| {
            let declaration = &self.ir.classes[owner as usize];
            !model::is_enum(declaration)
                && !declaration.activation.native.before_companion.is_empty()
        });

        // A `ThreadLocal` object keeps one instance on every thread, in the slot the runtime gives
        // each thread for this declaration, which the program's own slot identifies. The runtime
        // roots every such slot for as long as its thread lives.
        let per_thread = self.ir.classes[class as usize]
            .applied_annotations
            .declares(krusty::types::wk::thread_local());
        let name = format!("{}.INSTANCE", self.ir.classes[class as usize].fq_name());
        let signature = self.signature_of(&[], any())?;
        self.emit_function(getter, signature, any(), &name, &mut |body, _| {
            let mut built_at = None;
            body.guarding_initializer(&mut |body, retry| {
                if let Some(owner) = owner {
                    body.check_failed_class_initialization(owner)?;
                }
                if let Some(initializer) = enclosing_enum {
                    let func_ref = body.func_ref(initializer);
                    body.emit_call(func_ref, &[])?;
                }
                let slot_address = body.data_address(slot);
                let slot_address = if per_thread {
                    body.runtime_call("kt_thread_object_slot", &[any()], any(), &[slot_address])?
                        .ok_or("a per-thread object slot without an address")?
                } else {
                    slot_address
                };
                built_at = Some(slot_address);
                let own_failure_state = owner
                    .is_none_or(|class| body.class_initialization_failure_flag(class).is_none());
                let state =
                    body.builder
                        .ins()
                        .load(types::I8, trusted(), slot_address, ACTIVITY_BYTE);
                if own_failure_state {
                    body.check_failed_initializer(owner.unwrap_or(class), state, FAILED)?;
                }
                let current = body
                    .builder
                    .ins()
                    .load(types::I64, trusted(), slot_address, 0);
                let mut can_construct = body.is_null(current);
                if activate_owner.is_some() {
                    let idle = body
                        .builder
                        .ins()
                        .icmp_imm_s(IntCC::NotEqual, state, ACTIVATING);
                    can_construct = body.builder.ins().band(can_construct, idle);
                }
                if let Some(ready) = owner.and_then(|owner| body.companion_statics_idle(owner)) {
                    can_construct = body.builder.ins().band(can_construct, ready);
                }
                let construct = body.builder.create_block();
                let done = body.builder.create_block();
                let key = (!per_thread).then_some(slot_address);
                body.construct_or_settle(can_construct, construct, key, done, retry)?;
                body.continue_in(construct);
                // Another thread that reads the slot while this initializer runs would see a
                // half-built object, so no thread hands over the lock until it is done.
                let mut initialize =
                    |body: &mut BodyLowering<'_, '_, '_>| -> Result<(), Unsupported> {
                        // An owner initializer can reach this getter before the slot is published.
                        // Its recursive read sees the same slot while the outer activation proceeds.
                        if let Some(owner) = activate_owner {
                            let activating = body.builder.ins().iconst(types::I8, ACTIVATING);
                            body.builder.ins().store(
                                trusted(),
                                activating,
                                slot_address,
                                ACTIVITY_BYTE,
                            );
                            let clear =
                                |body: &mut BodyLowering<'_, '_, '_>| -> Result<(), Unsupported> {
                                    let zero = body.builder.ins().iconst(types::I8, 0);
                                    body.builder.ins().store(
                                        trusted(),
                                        zero,
                                        slot_address,
                                        ACTIVITY_BYTE,
                                    );
                                    Ok(())
                                };
                            body.undone_on_failure(
                                &mut |body| {
                                    body.activate_class(owner, |triggers| {
                                        &triggers.before_companion
                                    })
                                },
                                &mut |body| {
                                    clear(body)?;
                                    body.record_class_initialization_failure(owner)
                                },
                            )?;
                            clear(body)?;
                        }
                        if !per_thread {
                            body.runtime_call(
                                "kt_gc_add_global_root",
                                &[any()],
                                Ty::Unit,
                                &[slot_address],
                            )?;
                        }
                        let instance = body.allocate(descriptor, size)?;
                        body.builder
                            .ins()
                            .store(trusted(), instance, slot_address, 0);
                        let func_ref = body.func_ref(constructor);
                        body.undone_on_failure(
                            &mut |body| body.emit_call(func_ref, &[instance]).map(drop),
                            &mut |body| {
                                let null = body.builder.ins().iconst(types::I64, 0);
                                body.builder.ins().store(trusted(), null, slot_address, 0);
                                if own_failure_state {
                                    let failed = body.builder.ins().iconst(types::I8, FAILED);
                                    body.builder.ins().store(
                                        trusted(),
                                        failed,
                                        slot_address,
                                        ACTIVITY_BYTE,
                                    );
                                    body.wrap_pending_class_initialization_failure()?;
                                } else if let Some(owner) = owner {
                                    body.record_class_initialization_failure(owner)?;
                                }
                                Ok(())
                            },
                        )?;
                        if let Some(owner) = owner {
                            body.initialize_statics_after_companion_of(owner)?;
                        }
                        Ok(())
                    };
                if per_thread {
                    initialize(body)?;
                } else {
                    body.run_locked(retry)?;
                    body.initializing_under_the_lock(slot_address, &mut initialize)?;
                }
                body.builder.ins().jump(done, &[]);

                body.continue_in(done);
                Ok(())
            })?;
            let slot_address = built_at.ok_or("an object getter without its slot")?;
            let instance = body
                .builder
                .ins()
                .load(types::I64, trusted(), slot_address, 0);
            body.builder.ins().return_(&[instance]);
            body.terminate();
            Ok(())
        })
    }
}
