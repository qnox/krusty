//! Top-level properties: one global slot each, initialized at program start.
//!
//! A Kotlin top-level property is a *declaration*, and the JVM's realization of it — a private
//! static field, a public `getX`/`setX` pair, an `access$get<X>$p` bridge when a sibling class
//! reads a private one — is entirely a JVM answer to JVM visibility rules. None of it survives
//! here: a native program reads and writes the slot directly, because there is no verifier to
//! satisfy and no class boundary to cross. The IR says the same thing to both backends
//! ([`IrExpr::GetStatic`] / [`IrExpr::SetStatic`] into `IrFile::statics`); only the realization
//! differs, which is the point of the common IR.
//!
//! **Where the initializers run.** On the JVM they run in `<clinit>`, when the facade class is
//! first touched. A program touches the facade by calling its `main`, so running them at process
//! start — in declaration order, before the entry function — is observationally the same thing for
//! a program whose entry lives in the file that declares them, and when another file first calls
//! into this one. Both go through `kt_fileinit_<source>`, which runs the initializers at most once.
//!
//! **The collector has to be told.** A freestanding program cannot find its own data section, so a
//! reference-typed slot is registered with `kt_gc_add_global_root` — and registered BEFORE the
//! first initializer runs, not as each one is assigned: the second initializer may allocate, and
//! the collection that follows must already trace the first slot or it frees what that slot alone
//! holds.

use super::*;

/// Every slot is one machine word, whatever it holds. A `Boolean` occupies one byte of it and the
/// rest goes unread; keeping the stride uniform means the collector's root registration and the
/// slot's own alignment need no per-type reasoning.
const SLOT_SIZE: usize = 8;

impl<'a> FileLowering<'a> {
    /// The symbol of this file's static initializer.
    fn statics_init_symbol(&self) -> String {
        match self
            .ir
            .package
            .as_deref()
            .map(super::super::super::symbols::c_identifier)
        {
            Some(package) if !package.is_empty() => format!("kt_{package}_statics_init"),
            _ => "kt_statics_init".to_string(),
        }
    }

    /// Declare a slot per top-level property. Declared before any body is compiled, because a
    /// function may read a property declared after it.
    pub(super) fn declare_statics(&mut self) -> Result<(), Unsupported> {
        let ir = self.ir;
        for (index, declaration) in ir.statics.iter().enumerate() {
            // An owner is a PLACEMENT fact the JVM needs — a companion's `const val` becomes a
            // field of the OUTER class there. There is no facade here for a slot to be placed
            // differently from, so the owner says nothing about the slot; WHEN its initializer
            // runs is the class static plan's (`class_statics`).
            if self.carrier(declaration.ty) == Carrier::Void {
                return Err(declined!(
                    "a `Unit`-typed top-level property (`{}`)",
                    declaration.name
                ));
            }
            let name = format!(
                "kt_static_{index}_{}",
                super::super::super::symbols::c_identifier(&declaration.name)
            );
            let id = self.declare_local_data(&name, true)?;
            let mut description = DataDescription::new();
            description.define_zeroinit(SLOT_SIZE);
            description.set_align(SLOT_SIZE as u64);
            self.module
                .define_data(id, &description)
                .map_err(|error| format!("defining `{name}` ({error})"))?;
            self.statics.push(id);
        }
        Ok(())
    }

    /// Emit the function that roots every reference slot and runs every initializer in declaration
    /// order. Returns `None` when the file declares no top-level property.
    pub(super) fn define_statics_init(&mut self) -> Result<Option<FuncId>, Unsupported> {
        if self.ir.statics.is_empty() {
            return Ok(None);
        }
        let symbol = self.statics_init_symbol();
        let id = self.declare_local_function(&symbol, &[], Ty::Unit)?;
        let signature = self.signature_of(&[], Ty::Unit)?;
        // A deferred static belongs to its class: the class initializer roots and initializes it,
        // and another file can reach that initializer without ever running this one.
        let declarations: Vec<(DataId, Ty, Option<u32>)> = self
            .ir
            .statics
            .iter()
            .enumerate()
            .filter(|(index, _)| !self.class_statics.plan.is_deferred(*index as u32))
            .map(|(index, declaration)| (self.statics[index], declaration.ty, declaration.init))
            .collect();

        self.emit_function(id, signature, Ty::Unit, &symbol, &mut |body, _| {
            for (slot, ty, _) in &declarations {
                if body.carrier(*ty) != Carrier::Ref {
                    continue;
                }
                let address = body.data_address(*slot);
                body.runtime_call("kt_gc_add_global_root", &[any()], Ty::Unit, &[address])?;
            }
            for (slot, ty, init) in &declarations {
                let Some(init) = init else {
                    continue;
                };
                let value = body.coerce(*init, *ty)?;
                if body.terminated {
                    return Ok(());
                }
                let Some(value) = value else {
                    return Err("a top-level property initialized from a `Unit` value".into());
                };
                let address = body.data_address(*slot);
                body.builder.ins().store(trusted(), value, address, 0);
            }
            Ok(())
        })?;
        Ok(Some(id))
    }

    /// Declare `kt_fileinit_<source>`, which [`Self::define_file_init`] defines once the file's
    /// statics initializer exists.
    pub(super) fn declare_file_init(
        &mut self,
        source: krusty::fir::SourceFileId,
        linkage: Linkage,
    ) -> Result<(), Unsupported> {
        let void = self.module.make_signature();
        let symbol = super::super::super::symbols::file_init_symbol(self.module_name, source);
        let id = self
            .module
            .declare_function(&symbol, linkage, &void)
            .map_err(|error| format!("declaring `{symbol}` ({error})"))?;
        self.file_init = Some(id);
        let flag_name = format!("kt_fileinit_done_{}", source.raw());
        let flag = self
            .module
            .declare_data(&flag_name, Linkage::Local, true, false)
            .map_err(|error| format!("declaring `{flag_name}` ({error})"))?;
        self.file_init_flag = Some(flag);
        Ok(())
    }

    /// `kt_fileinit_<source>`: this file's top-level initializers, run at most once.
    ///
    /// The entry calls it before `main` or `box`. A call into this file from another file calls it
    /// first, so a property defined here has its value even when this file is not the entry. The
    /// flag is set before the initializers run: a property initializer that reaches back into this
    /// file sees the default, which is what Kotlin does, and does not recurse.
    pub(super) fn define_file_init(
        &mut self,
        source: krusty::fir::SourceFileId,
        statics: Option<FuncId>,
    ) -> Result<FuncId, Unsupported> {
        let void = self.module.make_signature();
        let id = self
            .file_init
            .ok_or_else(|| "a file initializer defined before it was declared".to_string())?;
        let flag = self
            .file_init_flag
            .ok_or_else(|| "a file initializer defined before it was declared".to_string())?;
        let flag_name = format!("kt_fileinit_done_{}", source.raw());
        let mut description = DataDescription::new();
        description.define(Box::new([0u8]));
        description.set_align(1);
        self.module
            .define_data(flag, &description)
            .map_err(|error| format!("defining `{flag_name}` ({error})"))?;

        let name = super::super::super::symbols::file_init_symbol(self.module_name, source);
        self.emit_function(id, void, Ty::Unit, &name, &mut |body, _| {
            const INITIALIZING: i64 = 1;
            const FAILED: i64 = 2;
            body.guarding_initializer(&mut |body, retry| {
                let address = body.data_address(flag);
                let state = body.builder.ins().load(types::I8, trusted(), address, 0);
                if statics.is_some() {
                    let failed = body.builder.ins().icmp_imm_s(IntCC::Equal, state, FAILED);
                    let fail = body.builder.create_block();
                    let proceed = body.builder.create_block();
                    body.builder.ins().brif(failed, fail, &[], proceed, &[]);
                    body.continue_in(fail);
                    body.throw_failed_initialization("Could not initialize file")?;
                    body.continue_in(proceed);
                }
                let run = body.builder.create_block();
                let done = body.builder.create_block();
                let already = body.builder.ins().icmp_imm_u(IntCC::NotEqual, state, 0);
                let settled = body.builder.create_block();
                body.builder.ins().brif(already, settled, &[], run, &[]);
                body.continue_in(settled);
                let key = body.data_address(flag);
                body.settled_initializer(key, done, retry)?;
                body.continue_in(run);
                body.run_locked(retry)?;
                let address = body.data_address(flag);
                let started = body.builder.ins().iconst(types::I8, INITIALIZING);
                if let Some(statics) = statics {
                    let call = &mut |body: &mut BodyLowering<'_, '_, '_>| {
                        let statics = body.func_ref(statics);
                        body.emit_call(statics, &[]).map(drop)
                    };
                    // The flag says "under way" before the initializers have run, so no other thread
                    // may take the lock and read a property that is not set yet.
                    body.initializing_under_the_lock(address, &mut |body| {
                        body.builder.ins().store(trusted(), started, address, 0);
                        body.undone_on_failure(call, &mut |body| {
                            let address = body.data_address(flag);
                            let failed = body.builder.ins().iconst(types::I8, FAILED);
                            body.builder.ins().store(trusted(), failed, address, 0);
                            body.wrap_pending_file_initialization_failure()
                        })
                    })?;
                } else {
                    body.builder.ins().store(trusted(), started, address, 0);
                }
                body.builder.ins().jump(done, &[]);
                body.continue_in(done);
                Ok(())
            })?;
            Ok(())
        })?;
        Ok(id)
    }
}

/// How an access to a top-level property is realized.
///
/// The rule is the source's own shape, not a convention: **common lowering emits an accessor
/// function exactly when the source wrote one** (`val doubled get() = …` becomes `getDoubled`),
/// and a property with no written accessor appears only as an entry in `IrFile::statics`. So an
/// accessor, where one exists, is the realization — it is the code the programmer wrote, and its
/// `field` reads lower to the slot anyway — and everything else is the slot itself. None of the
/// JVM's synthesized `getX`/`setX` ABI is involved; that is a separate realization pass over the
/// same IR.
pub(super) enum TopLevel {
    /// The backing slot, by index into `IrFile::statics`.
    Slot(u32),
    /// A source-written accessor, by index into `IrFile::functions`.
    Accessor(u32),
}

impl<'a, 'b, 'c> BodyLowering<'a, 'b, 'c> {
    /// Resolve a checked top-level property to what realizes it.
    pub(super) fn top_level(
        &self,
        target: &krusty::fir::PropertyId,
        setter: bool,
    ) -> Result<TopLevel, Unsupported> {
        match self.file.ir.local_property_layouts.get(target) {
            Some(IrLocalPropertyLayout::TopLevelStorage {
                storage,
                getter,
                setter: property_setter,
                ..
            }) => Ok(match if setter { *property_setter } else { *getter } {
                Some(accessor) => TopLevel::Accessor(accessor),
                None => TopLevel::Slot(*storage),
            }),
            Some(IrLocalPropertyLayout::TopLevelAccessor {
                getter,
                setter: property_setter,
                ..
            }) => {
                let accessor = if setter {
                    property_setter
                        .ok_or_else(|| "a read-only top-level property was written".to_string())?
                } else {
                    *getter
                };
                Ok(TopLevel::Accessor(accessor))
            }
            Some(
                IrLocalPropertyLayout::Member { .. }
                | IrLocalPropertyLayout::MemberExtension { .. },
            ) => Err("a member property reached top-level realization".into()),
            None => Err("a top-level property with no recorded realization".into()),
        }
    }

    /// Call a source-written top-level accessor.
    pub(super) fn accessor_call(
        &mut self,
        function: u32,
        arguments: &[Value],
    ) -> Result<Option<Value>, Unsupported> {
        let id = self.file.functions[function as usize]
            .ok_or_else(|| "an accessor with no body".to_string())?;
        let func_ref = self.func_ref(id);
        let call = self.emit_call(func_ref, arguments)?;
        Ok(self.builder.inst_results(call).first().copied())
    }

    pub(super) fn top_level_read(
        &mut self,
        target: &krusty::fir::PropertyId,
    ) -> Result<Option<Value>, Unsupported> {
        Ok(self.top_level_read_typed(target)?.map(|(value, _)| value))
    }

    /// [`Self::top_level_read`], with the type the produced value is carried at: the slot's
    /// storage type, or the accessor's result.
    pub(super) fn top_level_read_typed(
        &mut self,
        target: &krusty::fir::PropertyId,
    ) -> Result<Option<(Value, Ty)>, Unsupported> {
        match self.top_level(target, false)? {
            TopLevel::Slot(index) => {
                let declaration = &self.file.ir.statics[index as usize];
                let guarded = declaration.is_lateinit;
                let name = declaration.name.clone();
                let ty = declaration.ty;
                let value = self.static_read(index)?;
                if guarded {
                    let value = value.expect("a `lateinit` property has a reference carrier");
                    self.lateinit_guard(value, &name)?;
                }
                Ok(value.map(|value| (value, ty)))
            }
            TopLevel::Accessor(function) => {
                let ty = self.file.ir.functions[function as usize].ret;
                Ok(self.accessor_call(function, &[])?.map(|value| (value, ty)))
            }
        }
    }

    /// The carrier a write of a top-level property must produce.
    pub(super) fn top_level_written_ty(
        &mut self,
        target: &krusty::fir::PropertyId,
    ) -> Result<Ty, Unsupported> {
        Ok(match self.top_level(target, true)? {
            TopLevel::Slot(index) => self.file.ir.statics[index as usize].ty,
            TopLevel::Accessor(function) => self.file.ir.functions[function as usize].params[0],
        })
    }

    /// [`Self::top_level_write`] with the value already evaluated at that carrier.
    pub(super) fn top_level_write_value(
        &mut self,
        target: &krusty::fir::PropertyId,
        value: Value,
    ) -> Result<(), Unsupported> {
        match self.top_level(target, true)? {
            TopLevel::Slot(index) => {
                self.initialize_static_owner(index)?;
                let slot = self.file.statics[index as usize];
                let address = self.data_address(slot);
                self.builder.ins().store(trusted(), value, address, 0);
                Ok(())
            }
            TopLevel::Accessor(function) => {
                self.accessor_call(function, &[value])?;
                Ok(())
            }
        }
    }

    pub(super) fn static_read(&mut self, index: u32) -> Result<Option<Value>, Unsupported> {
        self.initialize_static_owner(index)?;
        let ty = self.file.ir.statics[index as usize].ty;
        let slot = self.file.statics[index as usize];
        let clif = self.carrier(ty).clif().expect("declined at declaration");
        let address = self.data_address(slot);
        Ok(Some(self.builder.ins().load(clif, trusted(), address, 0)))
    }

    pub(super) fn static_write(&mut self, index: u32, value: u32) -> Result<(), Unsupported> {
        let ty = self.file.ir.statics[index as usize].ty;
        let slot = self.file.statics[index as usize];
        let value = self.coerce(value, ty)?;
        if self.terminated {
            return Ok(());
        }
        let Some(value) = value else {
            return Err("a `Unit` value assigned to a top-level property".into());
        };
        self.initialize_static_owner(index)?;
        let address = self.data_address(slot);
        self.builder.ins().store(trusted(), value, address, 0);
        Ok(())
    }
}

impl BodyLowering<'_, '_, '_> {
    /// Read (`value: None`) or write a property another file of the module declares, through the
    /// entry points that file exports. Every property this file declares was realized as an
    /// accessor call or a storage access before lowering.
    pub(super) fn imported_property(
        &mut self,
        target: &krusty::fir::PropertyId,
        dispatch_receiver: Option<u32>,
        extension_receiver: Option<u32>,
        context_arguments: &[u32],
        value: Option<u32>,
    ) -> Result<Option<Value>, Unsupported> {
        if !self.file.is_imported_property(target) {
            return Err("a property access with no realization".into());
        }
        let declared = context_arguments
            .iter()
            .copied()
            .chain(extension_receiver)
            .collect::<Vec<_>>();
        match value {
            None => self.module_property_read(target, dispatch_receiver, &declared),
            Some(value) => self
                .module_property_write(target, dispatch_receiver, &declared, value)
                .map(|()| None),
        }
    }

    /// Call `function`, the accessor of a property with a receiver or context parameters, with its
    /// operands already converted to the types it declares: through its owner's dispatch slot when
    /// it is a member's, directly when it is a top-level property's.
    pub(super) fn call_receiver_accessor(
        &mut self,
        function: FunId,
        dispatch: Option<(TypeName, Value)>,
        arguments: &[Value],
    ) -> Result<Option<Value>, Unsupported> {
        let parameters = self.file.ir.functions[function as usize].params.clone();
        let Some((owner, object)) = dispatch else {
            let id = self.file.functions[function as usize]
                .ok_or_else(|| "a property accessor with no body".to_string())?;
            let func_ref = self.func_ref(id);
            let call = self.emit_call(func_ref, arguments)?;
            return Ok(self.builder.inst_results(call).first().copied());
        };
        let class = self.file.class_of(owner, "a property accessor of")?;
        let key = model::function_key(self.file.ir, class, function);
        let Some(slot) = self.file.dispatch_of(class, &key) else {
            return Err("a member accessor with no dispatch slot".into());
        };
        let ret = self.file.ir.functions[function as usize].ret;
        self.dispatch_through(object, slot, &parameters, ret, arguments)
    }
}
