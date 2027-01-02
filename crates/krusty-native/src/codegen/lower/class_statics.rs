//! The emitted form of a class's own statics.
//!
//! Which statics wait for their class, and what each activation point initializes, is
//! [`krusty::backend::class_statics::ClassStaticPlan`]'s. Here each class of the plan gets
//! `kt_classinit_<class>`, which runs its statics in declaration order behind a once-only flag,
//! and each activation point the plan names calls it.

use super::super::super::symbols::{module_class_activation_symbol, ClassActivationEntry};
use super::*;
use krusty::backend::class_statics::{ClassStaticPlan, ClassStaticTarget};
use krusty::ir::IrClassActivationStep;

const STATICS_ROOTED: i64 = 1;
const STATICS_STARTED: i64 = 2;
const STATICS_COMPLETE: i64 = 3;
const STATICS_FAILED: i64 = 4;

/// A file's class static plan, and the emitted initializer of each class it gives statics.
pub(super) struct FileClassStatics {
    pub(super) plan: ClassStaticPlan,
    initializers: HashMap<(ClassId, StaticsPhase), ClassInitializer>,
}

/// Which of a class's statics an initializer runs: the ones written before its companion object,
/// or the ones written after it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum StaticsPhase {
    BeforeCompanion,
    AfterCompanion,
}

impl StaticsPhase {
    fn symbol_prefix(self) -> &'static str {
        match self {
            Self::BeforeCompanion => "kt_classinit",
            Self::AfterCompanion => "kt_classinit_after_companion",
        }
    }
}

impl FileClassStatics {
    /// Plan the file's class statics; their initializers are declared once its statics are.
    pub(super) fn plan(ir: &IrFile) -> Result<Self, Unsupported> {
        let plan = ClassStaticPlan::new(ir, ClassStaticTarget::Native).map_err(|unordered| {
            declined!(
                "a non-`const` property stored on `{}`",
                unordered.owner.render()
            )
        })?;
        Ok(Self {
            plan,
            initializers: HashMap::default(),
        })
    }
}

/// The emitted pieces of one class's static initialization.
struct ClassInitializer {
    /// `kt_classinit_<class>`: runs the class's statics at most once.
    function: FuncId,
    /// Zero before the phase starts. The first phase records `STATICS_ROOTED` before the
    /// initializers can run, then each phase records `STATICS_STARTED` and `STATICS_COMPLETE`.
    flag: DataId,
}

impl<'a> FileLowering<'a> {
    /// Declare the initializer function and flag of every class the plan gives statics.
    pub(super) fn declare_class_initializers(&mut self) -> Result<(), Unsupported> {
        let ir = self.ir;
        let groups: Vec<(ClassId, bool)> = self
            .class_statics
            .plan
            .classes()
            .iter()
            .map(|group| (group.class, group.after_companion.is_some()))
            .collect();
        for (class, has_after) in groups {
            let declaration = &ir.classes[class as usize];
            let base = super::super::super::symbols::c_identifier(&declaration.fq_name());
            let phases = [StaticsPhase::BeforeCompanion]
                .into_iter()
                .chain(has_after.then_some(StaticsPhase::AfterCompanion));
            for phase in phases {
                let prefix = phase.symbol_prefix();
                let function =
                    self.declare_local_function(&format!("{prefix}_{base}"), &[], Ty::Unit)?;
                let flag = self.declare_local_data(&format!("{prefix}_done_{base}"), true)?;
                let mut description = DataDescription::new();
                description.define(Box::new([0u8]));
                description.set_align(1);
                self.module
                    .define_data(flag, &description)
                    .map_err(|error| {
                        format!("defining the initialization flag of `{base}` ({error})")
                    })?;
                self.class_statics
                    .initializers
                    .insert((class, phase), ClassInitializer { function, flag });
            }
        }
        Ok(())
    }

    /// Define every class initializer [`Self::declare_class_initializers`] declared.
    pub(super) fn define_class_initializers(&mut self) -> Result<(), Unsupported> {
        let ir = self.ir;
        let mut work = Vec::new();
        for group in self.class_statics.plan.classes() {
            work.push((
                group.class,
                StaticsPhase::BeforeCompanion,
                group.statics.to_vec(),
            ));
            if let Some(after) = &group.after_companion {
                work.push((group.class, StaticsPhase::AfterCompanion, after.to_vec()));
            }
        }
        for (class, phase, statics) in work {
            let declarations: Vec<_> = statics
                .iter()
                .map(|&index| {
                    let declaration = &ir.statics[index as usize];
                    (
                        self.statics[index as usize],
                        declaration.ty,
                        declaration.init,
                    )
                })
                .collect();
            let initializer = &self.class_statics.initializers[&(class, phase)];
            let (function, flag) = (initializer.function, initializer.flag);
            let before_flag = (phase == StaticsPhase::AfterCompanion).then(|| {
                self.class_statics.initializers[&(class, StaticsPhase::BeforeCompanion)].flag
            });
            let name = match phase {
                StaticsPhase::BeforeCompanion => {
                    format!("{}.<clinit>", ir.classes[class as usize].fq_name())
                }
                StaticsPhase::AfterCompanion => format!(
                    "{}.<clinit after companion>",
                    ir.classes[class as usize].fq_name()
                ),
            };
            let signature = self.signature_of(&[], Ty::Unit)?;
            self.emit_function(function, signature, Ty::Unit, &name, &mut |body, _| {
                let retry = body.retry_point();
                body.check_failed_class_initialization(class)?;
                let flag_address = body.data_address(flag);
                let state = body
                    .builder
                    .ins()
                    .load(types::I8, trusted(), flag_address, 0);
                let run = body.builder.create_block();
                let done = body.builder.create_block();
                let skip = if let Some(before_flag) = before_flag {
                    // A read during the first phase can re-enter the class activation sequence.
                    // Let the outer activation finish that phase before running later statics.
                    let address = body.data_address(before_flag);
                    let before = body.builder.ins().load(types::I8, trusted(), address, 0);
                    let unfinished =
                        body.builder
                            .ins()
                            .icmp_imm_s(IntCC::NotEqual, before, STATICS_COMPLETE);
                    let started = body.builder.ins().icmp_imm_s(IntCC::NotEqual, state, 0);
                    body.builder.ins().bor(started, unfinished)
                } else {
                    body.builder.ins().icmp_imm_s(
                        IntCC::UnsignedGreaterThanOrEqual,
                        state,
                        STATICS_STARTED,
                    )
                };
                let settled = body.builder.create_block();
                body.builder.ins().brif(skip, settled, &[], run, &[]);
                body.continue_in(settled);
                let key = body.data_address(flag);
                body.settled_initializer(key, done, retry)?;

                body.continue_in(run);
                if phase == StaticsPhase::BeforeCompanion {
                    body.root_class_static_storage(class)?;
                }
                let flag_address = body.data_address(flag);
                let started = body.builder.ins().iconst(types::I8, STATICS_STARTED);
                body.builder
                    .ins()
                    .store(trusted(), started, flag_address, 0);
                body.guard_class_initialization(class, flag_address, &mut |body| {
                    for &(slot, ty, init) in &declarations {
                        let Some(init) = init else {
                            continue;
                        };
                        if body.terminated {
                            break;
                        }
                        let value = body.coerce(init, ty)?;
                        if body.terminated {
                            break;
                        }
                        let Some(value) = value else {
                            return Err("a class property initialized from a `Unit` value".into());
                        };
                        let address = body.data_address(slot);
                        body.builder.ins().store(trusted(), value, address, 0);
                    }
                    Ok(())
                })?;
                if !body.terminated {
                    let complete = body.builder.ins().iconst(types::I8, STATICS_COMPLETE);
                    body.builder
                        .ins()
                        .store(trusted(), complete, flag_address, 0);
                    body.builder.ins().jump(done, &[]);
                }
                body.continue_in(done);
                Ok(())
            })?;
        }
        Ok(())
    }
}

impl FileLowering<'_> {
    /// The singleton getter of `class`'s companion object, which this file declares with it.
    fn companion_getter(&self, class: ClassId) -> Result<FuncId, Unsupported> {
        let declaration = &self.ir.classes[class as usize];
        declaration
            .companion_class
            .and_then(|companion| self.ir.class_id_by_name(companion))
            .and_then(|companion| self.classes[companion as usize].singleton)
            .map(|(_, getter)| getter)
            .ok_or_else(|| {
                declined!(
                    "the companion object of `{}` outside its file",
                    declaration.fq_name()
                )
            })
    }

    /// Define the entries another file of the module calls for a step of initializing a class of
    /// this one: its own statics, and its companion. Initializing a class does not initialize its
    /// file: an access to a top-level property of the file does that itself.
    pub(super) fn define_class_activation_entries(&mut self) -> Result<(), Unsupported> {
        if self.unit_kind != krusty::backend::CheckedIrUnitKind::Source {
            return Ok(());
        }
        let ir = self.ir;
        for class in 0..ir.classes.len() {
            let class = class as ClassId;
            if krusty::backend::is_declared_in_executable_code(ir, class) {
                continue;
            }
            let declaration = &ir.classes[class as usize];
            for &step in declaration.activation.native_steps.iter() {
                let (entry, target) = match step {
                    IrClassActivationStep::OwnStatics(owner) if owner == declaration.fq_name => {
                        let initializer = self
                            .class_statics
                            .initializers
                            .get(&(class, StaticsPhase::BeforeCompanion))
                            .ok_or_else(|| {
                                declined!(
                                    "the statics of `{}` without an initializer",
                                    declaration.fq_name()
                                )
                            })?;
                        (ClassActivationEntry::Statics, initializer.function)
                    }
                    IrClassActivationStep::OwnStaticsAfterCompanion(owner)
                        if owner == declaration.fq_name =>
                    {
                        let initializer = self
                            .class_statics
                            .initializers
                            .get(&(class, StaticsPhase::AfterCompanion))
                            .ok_or_else(|| {
                                declined!(
                                    "the statics of `{}` after its companion without an initializer",
                                    declaration.fq_name()
                                )
                            })?;
                        (
                            ClassActivationEntry::StaticsAfterCompanion,
                            initializer.function,
                        )
                    }
                    IrClassActivationStep::Companion(owner) if owner == declaration.fq_name => (
                        ClassActivationEntry::Companion,
                        self.companion_getter(class)?,
                    ),
                    _ => continue,
                };
                let symbol =
                    module_class_activation_symbol(self.module_name, declaration.fq_name, entry);
                let signature = self.signature_of(&[], Ty::Unit)?;
                let function = self
                    .module
                    .declare_function(&symbol, Linkage::Hidden, &signature)
                    .map_err(|error| declined!("declaring `{symbol}` ({error})"))?;
                self.emit_function(function, signature, Ty::Unit, &symbol, &mut |body, _| {
                    let target = body.func_ref(target);
                    body.emit_call(target, &[])?;
                    Ok(())
                })?;
            }
        }
        Ok(())
    }
}

impl BodyLowering<'_, '_, '_> {
    /// Register the static reference slots of both phases before any initializer can write them.
    /// Enum entries can reenter their owner's activation before either phase executes.
    pub(super) fn root_class_static_storage(&mut self, class: ClassId) -> Result<(), Unsupported> {
        let statics = &self.file.class_statics;
        let groups = statics.plan.classes();
        let Ok(group) = groups.binary_search_by_key(&class, |group| group.class) else {
            return Ok(());
        };
        let group = &groups[group];
        let slots: Vec<_> = group
            .statics
            .iter()
            .chain(group.after_companion.as_deref().into_iter().flatten())
            .filter_map(|&index| {
                let index = index as usize;
                (self.carrier(self.file.ir.statics[index].ty) == Carrier::Ref)
                    .then_some(self.file.statics[index])
            })
            .collect();
        if slots.is_empty() {
            return Ok(());
        }

        let flag = statics.initializers[&(class, StaticsPhase::BeforeCompanion)].flag;
        let address = self.data_address(flag);
        let state = self.builder.ins().load(types::I8, trusted(), address, 0);
        let registered = self.builder.ins().icmp_imm_u(IntCC::NotEqual, state, 0);
        let register = self.builder.create_block();
        let done = self.builder.create_block();
        self.builder
            .ins()
            .brif(registered, done, &[], register, &[]);

        self.continue_in(register);
        for slot in slots {
            let address = self.data_address(slot);
            self.runtime_call("kt_gc_add_global_root", &[any()], Ty::Unit, &[address])?;
        }
        let address = self.data_address(flag);
        let rooted = self.builder.ins().iconst(types::I8, STATICS_ROOTED);
        self.builder.ins().store(trusted(), rooted, address, 0);
        self.builder.ins().jump(done, &[]);
        self.continue_in(done);
        Ok(())
    }

    pub(super) fn class_initialization_failure_flag(&self, class: ClassId) -> Option<DataId> {
        self.file
            .class_statics
            .initializers
            .get(&(class, StaticsPhase::BeforeCompanion))
            .map(|initializer| initializer.flag)
    }

    pub(super) fn check_failed_class_initialization(
        &mut self,
        class: ClassId,
    ) -> Result<(), Unsupported> {
        let Some(flag) = self.class_initialization_failure_flag(class) else {
            return Ok(());
        };
        let address = self.data_address(flag);
        let state = self.builder.ins().load(types::I8, trusted(), address, 0);
        self.check_failed_initializer(class, state, STATICS_FAILED)
    }

    pub(super) fn check_failed_initializer(
        &mut self,
        class: ClassId,
        state: Value,
        failed_state: i64,
    ) -> Result<(), Unsupported> {
        let failed = self
            .builder
            .ins()
            .icmp_imm_s(IntCC::Equal, state, failed_state);
        let fail = self.builder.create_block();
        let proceed = self.builder.create_block();
        self.builder.ins().brif(failed, fail, &[], proceed, &[]);

        self.continue_in(fail);
        let owner = self.file.ir.classes[class as usize]
            .fq_name()
            .replace('/', ".");
        self.throw_failed_class_initialization(&owner)?;
        self.continue_in(proceed);
        Ok(())
    }

    fn guard_class_initialization(
        &mut self,
        class: ClassId,
        key: Value,
        initialize: &mut dyn FnMut(&mut Self) -> Result<(), Unsupported>,
    ) -> Result<(), Unsupported> {
        // A class's statics are published as they are built, so a thread that reads them while
        // another is away inside them waits for it.
        self.initializing_under_the_lock(key, &mut |body| {
            if body.class_initialization_failure_flag(class).is_none() {
                return initialize(body);
            }
            body.undone_on_failure(initialize, &mut |body| {
                body.record_class_initialization_failure(class)
            })
        })
    }

    pub(super) fn record_class_initialization_failure(
        &mut self,
        class: ClassId,
    ) -> Result<(), Unsupported> {
        if let Some(flag) = self.class_initialization_failure_flag(class) {
            let address = self.data_address(flag);
            let state = self.builder.ins().load(types::I8, trusted(), address, 0);
            let recorded = self
                .builder
                .ins()
                .icmp_imm_s(IntCC::Equal, state, STATICS_FAILED);
            let record = self.builder.create_block();
            let done = self.builder.create_block();
            self.builder.ins().brif(recorded, done, &[], record, &[]);
            self.continue_in(record);
            let failed = self.builder.ins().iconst(types::I8, STATICS_FAILED);
            self.builder.ins().store(trusted(), failed, address, 0);
            // A companion built before this failure stays published in its slot, and a read
            // takes the slot as the instance: unpublish it, so the next read reaches the getter,
            // which reports the failed owner.
            let companion = self.file.ir.classes[class as usize]
                .companion_class
                .and_then(|name| self.file.ir.class_id_by_name(name))
                .and_then(|companion| self.file.classes[companion as usize].singleton);
            if let Some((slot, _)) = companion {
                let slot = self.data_address(slot);
                let none = self.builder.ins().iconst(types::I64, 0);
                self.builder.ins().store(trusted(), none, slot, 0);
            }
            self.wrap_pending_class_initialization_failure()?;
            self.builder.ins().jump(done, &[]);
            self.continue_in(done);
        }
        Ok(())
    }

    /// Initialize `class` for a use of it: the steps its recorded activation runs for that use
    /// on Kotlin/Native ([`krusty::ir::IrActivationTriggers`]).
    ///
    /// A companion is initialized through its singleton getter, which publishes the instance
    /// before the companion constructor, so a companion that constructs its holder does not
    /// re-enter.
    pub(super) fn activate_class(
        &mut self,
        class: ClassId,
        steps: fn(&krusty::ir::IrActivationTriggers) -> &[IrClassActivationStep],
    ) -> Result<(), Unsupported> {
        if let Some(initializer) = self.file.ir.enum_initializers().get(&class) {
            let function = self.file.functions[initializer.function as usize]
                .ok_or("an enum initializer without an emitted body")?;
            let function = self.func_ref(function);
            self.emit_call(function, &[])?;
            return Ok(());
        }
        let steps = steps(&self.file.ir.classes[class as usize].activation.native).to_vec();
        self.run_activation_steps(&steps)
    }

    pub(super) fn run_activation_steps(
        &mut self,
        steps: &[IrClassActivationStep],
    ) -> Result<(), Unsupported> {
        for &step in steps {
            match step {
                IrClassActivationStep::OwnStatics(owner) => {
                    self.run_class_statics(owner, StaticsPhase::BeforeCompanion)?
                }
                IrClassActivationStep::OwnStaticsAfterCompanion(owner) => {
                    self.run_class_statics(owner, StaticsPhase::AfterCompanion)?
                }
                IrClassActivationStep::Companion(owner) => self.initialize_companion(owner)?,
                IrClassActivationStep::CheckFailure(owner) => {
                    if let Some(class) = self.file.ir.class_id_by_name(owner) {
                        self.check_failed_class_initialization(class)?;
                    }
                }
                IrClassActivationStep::Dependency(superclass) => {
                    self.activate_dependency_superclass(superclass)?;
                }
            }
            if self.terminated {
                return Ok(());
            }
        }
        Ok(())
    }

    /// Run `owner`'s own statics: this file's initializer of it, or the entry the file that
    /// declares it defines.
    fn run_class_statics(
        &mut self,
        owner: TypeName,
        phase: StaticsPhase,
    ) -> Result<(), Unsupported> {
        match self.file.ir.class_id_by_name(owner) {
            Some(class) => self.initialize_own_statics(class, phase),
            None => self.call_activation_entry(
                owner,
                match phase {
                    StaticsPhase::BeforeCompanion => ClassActivationEntry::Statics,
                    StaticsPhase::AfterCompanion => ClassActivationEntry::StaticsAfterCompanion,
                },
            ),
        }
    }

    /// Complete the owner's remaining statics after the companion body returns, including when
    /// the companion getter itself was the class's first use.
    pub(super) fn initialize_statics_after_companion_of(
        &mut self,
        class: ClassId,
    ) -> Result<(), Unsupported> {
        let phase = StaticsPhase::AfterCompanion;
        if !self.file.ir.classes[class as usize].is_enum
            && self
                .file
                .class_statics
                .initializers
                .contains_key(&(class, phase))
        {
            self.initialize_own_statics(class, phase)?;
        }
        Ok(())
    }

    /// Initialize `owner`'s companion object: through its singleton getter when this file
    /// declares it, else through the entry the declaring file defines.
    fn initialize_companion(&mut self, owner: TypeName) -> Result<(), Unsupported> {
        let Some(class) = self.file.ir.class_id_by_name(owner) else {
            return self.call_activation_entry(owner, ClassActivationEntry::Companion);
        };
        let getter = self.file.companion_getter(class)?;
        let func_ref = self.func_ref(getter);
        self.emit_call(func_ref, &[])?;
        Ok(())
    }

    fn call_activation_entry(
        &mut self,
        owner: TypeName,
        entry: ClassActivationEntry,
    ) -> Result<(), Unsupported> {
        let symbol = module_class_activation_symbol(self.file.program_module_name, owner, entry);
        let function = self.file.import(&symbol, &[], Ty::Unit)?;
        let func_ref = self.func_ref(function);
        self.emit_call(func_ref, &[])?;
        Ok(())
    }

    /// Run `class`'s own statics here unless they already ran.
    fn initialize_own_statics(
        &mut self,
        class: ClassId,
        phase: StaticsPhase,
    ) -> Result<(), Unsupported> {
        let function = self
            .file
            .class_statics
            .initializers
            .get(&(class, phase))
            .ok_or_else(|| declined!("class statics without an initializer"))?
            .function;
        let func_ref = self.func_ref(function);
        self.emit_call(func_ref, &[])?;
        Ok(())
    }

    /// A read during the earlier static phase observes the existing companion slot. Let the
    /// outer activation finish that phase before the getter constructs the companion.
    pub(super) fn companion_statics_idle(&mut self, owner: ClassId) -> Option<Value> {
        let statics = &self.file.class_statics;
        if !statics.plan.own_statics_precede_companion(
            self.file.ir,
            owner,
            ClassStaticTarget::Native,
        ) {
            return None;
        }
        let flag = statics.initializers[&(owner, StaticsPhase::BeforeCompanion)].flag;
        let address = self.data_address(flag);
        let state = self.builder.ins().load(types::I8, trusted(), address, 0);
        Some(
            self.builder
                .ins()
                .icmp_imm_s(IntCC::NotEqual, state, STATICS_STARTED),
        )
    }

    /// The constructor entry of `class`, which a subclass reaches through `super(…)` even when it
    /// was laid out in another file.
    pub(super) fn enter_constructor(&mut self, class: ClassId) -> Result<(), Unsupported> {
        self.activate_class(class, |triggers| &triggers.on_constructor_entry)
    }

    /// Initialize what owns static `index`, before that static is read or written: the class
    /// that declares it, or else its file, whose initialization is first triggered by an access
    /// to one of its top-level properties wherever the access is written.
    pub(super) fn initialize_static_owner(&mut self, index: u32) -> Result<(), Unsupported> {
        match self.file.class_statics.plan.access_activation(index) {
            Some(class) => self.activate_class(class, |triggers| &triggers.on_static_use),
            None => self.initialize_own_file(),
        }
    }

    /// Run this file's initialization, which does nothing once it has run.
    pub(super) fn initialize_own_file(&mut self) -> Result<(), Unsupported> {
        let init = self.file.file_init.ok_or_else(|| {
            "a top-level access before its file's initializer is declared".to_string()
        })?;
        let flag = self.file.file_init_flag.ok_or_else(|| {
            "a top-level access before its file's initializer flag is declared".to_string()
        })?;
        // Once the initializer has started (state 1) the call does nothing, so the test is
        // made here and only the first access, or a failed one that rethrows, pays for the call.
        let address = self.data_address(flag);
        let state = self.builder.ins().load(types::I8, trusted(), address, 0);
        let started = self.builder.ins().icmp_imm_u(IntCC::Equal, state, 1);
        let call = self.builder.create_block();
        let done = self.builder.create_block();
        self.builder.ins().brif(started, done, &[], call, &[]);
        self.continue_in(call);
        let init = self.func_ref(init);
        self.emit_call(init, &[])?;
        self.builder.ins().jump(done, &[]);
        self.continue_in(done);
        Ok(())
    }

    /// A block function or accessor is a static member of its class: entering one initializes
    /// the class. Entering a top-level function initializes its file, however it was reached.
    pub(super) fn enter_block_function(&mut self, function: FunId) -> Result<(), Unsupported> {
        if self.file.file_initialization.function_initializes(function) {
            self.initialize_own_file()?;
        }
        match self
            .file
            .class_statics
            .plan
            .function_activation(self.file.ir, function)
        {
            Some(class) => self.activate_class(class, |triggers| &triggers.on_static_use),
            None => Ok(()),
        }
    }
}
