//! The emitted form of a class's activation.
//!
//! Which statics wait for their class, and what initializing each class initializes, are common
//! lowering's facts, grouped by [`ClassStaticPlan`]. Here each class with statics of its own gets
//! one function that runs them in declaration order behind a once-only `i32` global, and each
//! activation point runs the class's recorded activation steps. A step for a class another file
//! declares calls the function that file defines for it, reserved by class in the module's
//! registry; another file reaching a class of this one does the same through the class's whole
//! activation function.

use super::*;
use crate::codegen::property_registry::ClassEntry;
use krusty::backend::class_statics::{
    remembers_initialization_failure, ClassStaticPlan, ClassStaticTarget,
};
use krusty::ir::IrClassActivationStep;

const STATICS_STARTED: i32 = 1;
const STATICS_COMPLETE: i32 = 2;
const STATICS_FAILED: i32 = 3;

/// The emitted pieces of one class's static initialization.
struct ClassInitializer {
    /// Runs the class's statics at most once.
    function: u32,
    /// Zero before the phase starts, then `STATICS_STARTED` or `STATICS_COMPLETE`.
    flag: u32,
}

/// What a throwing initialization leaves behind. One that leaves nothing runs unguarded, so its
/// exception propagates and every state it wrote stays.
#[derive(Clone, Copy, Default)]
pub(super) struct FailedInitialization {
    /// The global set to `STATICS_FAILED`. The exception then leaves as the cause of an
    /// `ExceptionInInitializerError`; without the global it leaves as it is.
    pub(super) remembered_in: Option<u32>,
    /// The global of an object's published instance, cleared.
    pub(super) unpublished: Option<u32>,
    /// The global that says an object's construction started, cleared.
    pub(super) restarted: Option<u32>,
}

impl FailedInitialization {
    fn remembered_in(flag: Option<u32>) -> Self {
        Self {
            remembered_in: flag,
            ..Self::default()
        }
    }

    fn leaves_nothing(&self) -> bool {
        self.remembered_in.is_none() && self.unpublished.is_none() && self.restarted.is_none()
    }
}

/// When a file's top-level initializers run.
#[derive(Clone, Copy)]
pub(in crate::codegen) enum FileInitialization {
    /// Before the program's entry, with every other eager file's, for a file nothing else of the
    /// module reaches.
    Eager,
    /// Before the program's entry, for a file of the module that asks for it
    /// (`@EagerInitialization`). The file still defines the entry other files call.
    EagerEntry(krusty::fir::SourceFileId),
    /// When a body first touches one of the file's top-level properties or functions.
    Lazy(krusty::fir::SourceFileId),
}

/// The plan of a file's class statics, the initializer of each class it gives statics, and the
/// entries this file defines for other files and calls in them.
pub(super) struct ClassInitializers {
    plan: ClassStaticPlan,
    classes: HashMap<ClassId, ClassInitializer>,
    /// The initializers of the statics written after a class's companion object, for the classes
    /// whose activation has a step that runs them.
    after_companion: HashMap<ClassId, ClassInitializer>,
    /// The entries of this file's classes that this file defines: whole activations, companion
    /// initializations and the own-statics entries of other files.
    defined: Vec<(ClassId, ClassEntry, u32)>,
    /// The entry of another file's class each step of this file's activations calls.
    external: HashMap<(TypeName, ClassEntry), u32>,
    /// What initializes this file when it initializes lazily, on its first top-level property
    /// access as in kotlinc, and what initializes each other file whose properties it uses.
    files: Option<FileInitializations>,
}

/// The file initialization entries of one lazily initialized file.
struct FileInitializations {
    /// The function this file defines, which runs its initializers at most once.
    own: u32,
    /// Whether the entry runs them, rather than the program's start having run them already.
    lazy: bool,
    /// The function each other file defines, by the file, for the files this one's bodies reach.
    others: HashMap<krusty::fir::SourceFileId, u32>,
}

impl ClassInitializers {
    /// Plan the file's class statics and reserve each class's initializer and entries.
    pub(super) fn declare(
        ir: &IrFile,
        file: FileInitialization,
        module: &mut Module,
        properties: &mut PropertyRegistry,
    ) -> Result<Self, Unsupported> {
        let plan = ClassStaticPlan::new(ir, ClassStaticTarget::Wasm)
            .map_err(|unordered| format!("a static property of `{}`", unordered.owner.render()))?;
        let mut classes = HashMap::default();
        let mut after_companion = HashMap::default();
        for group in plan.classes() {
            let owner = ir.classes[group.class as usize].fq_name;
            // The initializer is the entry another file calls for this class's statics.
            let initializer = ClassInitializer {
                function: properties
                    .class_entry(owner, ClassEntry::OwnStatics, || module.declare()),
                flag: module.global(ValType::I32),
            };
            classes.insert(group.class, initializer);
            if group.after_companion.is_some() {
                let initializer = ClassInitializer {
                    function: properties.class_entry(
                        owner,
                        ClassEntry::OwnStaticsAfterCompanion,
                        || module.declare(),
                    ),
                    flag: module.global(ValType::I32),
                };
                after_companion.insert(group.class, initializer);
            }
        }
        let mut defined = Vec::new();
        let mut external = HashMap::default();
        for (position, declaration) in ir.classes.iter().enumerate() {
            let class = position as ClassId;
            // A local or anonymous class still runs the steps of its superclasses in other
            // files, so it calls their entries.
            for &step in declaration.activation.steps.iter() {
                let (owner, entry) = match step {
                    IrClassActivationStep::OwnStatics(owner) => (owner, ClassEntry::OwnStatics),
                    IrClassActivationStep::OwnStaticsAfterCompanion(owner) => {
                        (owner, ClassEntry::OwnStaticsAfterCompanion)
                    }
                    IrClassActivationStep::Companion(owner) => (owner, ClassEntry::Companion),
                    IrClassActivationStep::Dependency(_)
                    | IrClassActivationStep::CheckFailure(_) => continue,
                };
                if ir.class_id_by_name(owner).is_none() {
                    let function = properties.class_entry(owner, entry, || module.declare());
                    external.insert((owner, entry), function);
                }
            }
            // No other file can name a class declared in executable code.
            if declaration.activation.is_empty()
                || krusty::backend::is_declared_in_executable_code(ir, class)
            {
                continue;
            }
            let owner = declaration.fq_name;
            // Every other class whose initialization does anything can be reached from another
            // file: through a block property or a subclass there.
            for entry in [ClassEntry::Activation, ClassEntry::StaticUse] {
                let function = properties.class_entry(owner, entry, || module.declare());
                defined.push((class, entry, function));
            }
            if declaration
                .activation
                .steps
                .contains(&IrClassActivationStep::Companion(owner))
            {
                let companion =
                    properties.class_entry(owner, ClassEntry::Companion, || module.declare());
                defined.push((class, ClassEntry::Companion, companion));
            }
        }
        // A file lowered before this one may have reserved an entry of a class of this one that
        // the loop above did not define.
        let reserved: Vec<(ClassId, ClassEntry, u32)> = properties
            .reserved_class_entries()
            .filter_map(|(owner, entry, function)| {
                Some((ir.class_id_by_name(owner)?, entry, function))
            })
            .filter(|&(class, entry, _)| match entry {
                ClassEntry::OwnStatics => !classes.contains_key(&class),
                ClassEntry::OwnStaticsAfterCompanion => !after_companion.contains_key(&class),
                _ => true,
            })
            .filter(|reserved| !defined.contains(reserved))
            .collect();
        defined.extend(reserved);
        let files = match file {
            FileInitialization::Eager => None,
            FileInitialization::Lazy(source) | FileInitialization::EagerEntry(source) => {
                let lazy = matches!(file, FileInitialization::Lazy(_));
                let own = properties.file_entry(source, || module.declare());
                let mut others = HashMap::default();
                let referenced = ir
                    .referenced_module_properties
                    .values()
                    .map(|property| property.source.source)
                    .chain(
                        ir.referenced_module_callables
                            .values()
                            .filter(|callable| callable.owner.is_none())
                            .map(|callable| callable.source.source),
                    );
                for other in referenced {
                    if other != source {
                        let entry = properties.file_entry(other, || module.declare());
                        others.insert(other, entry);
                    }
                }
                Some(FileInitializations { own, lazy, others })
            }
        };
        Ok(Self {
            plan,
            classes,
            after_companion,
            defined,
            external,
            files,
        })
    }

    /// The function that initializes this file, when the file initializes lazily.
    pub(super) fn file_initialization(&self) -> Option<u32> {
        self.files
            .as_ref()
            .filter(|files| files.lazy)
            .map(|files| files.own)
    }

    pub(super) fn plan(&self) -> &ClassStaticPlan {
        &self.plan
    }

    /// The function that initializes `class` the way constructing it does, when its
    /// initialization does anything.
    pub(super) fn activation_function(&self, class: ClassId) -> Option<u32> {
        self.defined
            .iter()
            .find(|&&(owner, entry, _)| owner == class && entry == ClassEntry::Activation)
            .map(|&(_, _, function)| function)
    }

    /// Emit the file's eager statics. The class initializers own the deferred ones.
    pub(super) fn define_file_initializer(
        &self,
        context: &FileContext<'_>,
        module: &mut Module,
        runtime: &mut Runtime,
    ) -> Result<Option<u32>, Unsupported> {
        let ir = context.ir;
        let file_statics = || {
            ir.statics
                .iter()
                .zip(context.globals)
                .enumerate()
                .filter(|(index, _)| !self.plan.is_deferred(*index as u32))
                .map(|(_, static_global)| static_global)
        };
        let initializer = if file_statics().any(|(property, _)| property.init.is_some()) {
            let index = module.declare();
            let ty = module.func_type(Vec::new(), Vec::new());
            let mut body = Body::new(
                context,
                module,
                runtime,
                &[],
                file_statics()
                    .filter_map(|(property, _)| property.init)
                    .flat_map(|init| ir.declared_value_slot_types(init))
                    .collect(),
                Ty::Unit,
            );
            // A lazy entry owns the complete file's failure state. An eager file still wraps
            // the first exception, which aborts the program's start.
            let eager = !self.files.as_ref().is_some_and(|files| files.lazy);
            let failure_flag = (eager && remembers_initialization_failure(body.ir))
                .then(|| body.module.global(ValType::I32));
            body.guard_initialization(FailedInitialization::remembered_in(failure_flag), |body| {
                for (property, global) in file_statics() {
                    if let Some(init) = property.init {
                        body.value(init, property.ty)?;
                        body.code.global_set(*global);
                    }
                }
                Ok(())
            })?;
            let Body { code, locals, .. } = body;
            module.define(index, Function { ty, locals, code });
            Some(index)
        } else {
            None
        };
        // A lazily initialized file defines the function its first property access calls; every
        // file that lazily initializes defines one, since another may have reserved it.
        let Some(files) = &self.files else {
            return Ok(initializer);
        };
        if !files.lazy {
            // Another file may call the entry; the program's start has run the initializers.
            let ty = module.func_type(Vec::new(), Vec::new());
            module.define(
                files.own,
                Function {
                    ty,
                    locals: Vec::new(),
                    code: Code::default(),
                },
            );
            return Ok(initializer);
        }
        let ty = module.func_type(Vec::new(), Vec::new());
        let flag = module.global(ValType::I32);
        let mut body = Body::new(context, module, runtime, &[], Default::default(), Ty::Unit);
        let failure_flag = remembers_initialization_failure(body.ir).then_some(flag);
        if let Some(flag) = failure_flag {
            body.check_failed_initialization(flag, "Could not initialize file")?;
        }
        body.code
            .global_get(flag)
            .if_(BlockType::Empty)
            .return_()
            .end()
            .i32_const(STATICS_STARTED)
            .global_set(flag);
        if let Some(initializer) = initializer {
            body.guard_initialization(FailedInitialization::remembered_in(failure_flag), |body| {
                body.code.call(initializer);
                Ok(())
            })?;
        }
        let Body { code, locals, .. } = body;
        module.define(files.own, Function { ty, locals, code });
        Ok(None)
    }

    /// Define every class initializer and entry [`Self::declare`] reserved.
    pub(super) fn define(
        &self,
        context: &FileContext<'_>,
        module: &mut Module,
        runtime: &mut Runtime,
    ) -> Result<(), Unsupported> {
        let ir = context.ir;
        for group in self.plan.classes() {
            let before = &self.classes[&group.class];
            let phases = [
                (Some(&group.statics), Some(before), None),
                (
                    group.after_companion.as_ref(),
                    self.after_companion.get(&group.class),
                    Some(before.flag),
                ),
            ];
            for (statics, initializer, before_flag) in phases {
                let (Some(statics), Some(initializer)) = (statics, initializer) else {
                    continue;
                };
                let declared = statics
                    .iter()
                    .filter_map(|&index| ir.statics[index as usize].init)
                    .flat_map(|init| ir.declared_value_slot_types(init))
                    .collect();
                let ty = module.func_type(Vec::new(), Vec::new());
                let mut body = Body::new(context, module, runtime, &[], declared, Ty::Unit);
                body.check_failed_class_initialization(group.class)?;
                body.code.global_get(initializer.flag);
                if let Some(before_flag) = before_flag {
                    // A read during the first phase can re-enter the activation sequence. Leave
                    // the later phase for the outer activation once the earlier statics are set.
                    body.code.global_get(before_flag);
                    body.code.i32_const(STATICS_COMPLETE);
                    body.code.op(NE32);
                    body.code.op(OR32);
                }
                body.code.if_(BlockType::Empty);
                body.code.return_();
                body.code.end();
                body.code.i32_const(STATICS_STARTED);
                body.code.global_set(initializer.flag);
                let failure = FailedInitialization::remembered_in(
                    body.class_initialization_failure_flag(group.class),
                );
                body.guard_initialization(failure, |body| {
                    for &index in statics.iter() {
                        let property = &ir.statics[index as usize];
                        if let Some(init) = property.init {
                            body.value(init, property.ty)?;
                            body.code.global_set(context.globals[index as usize]);
                        }
                    }
                    Ok(())
                })?;
                body.code.i32_const(STATICS_COMPLETE);
                body.code.global_set(initializer.flag);
                let Body { code, locals, .. } = body;
                module.define(initializer.function, Function { ty, locals, code });
            }
        }
        for &(class, entry, function) in &self.defined {
            let ty = module.func_type(Vec::new(), Vec::new());
            let mut body = Body::new(context, module, runtime, &[], Default::default(), Ty::Unit);
            match entry {
                ClassEntry::Activation => body.activate_class_fully(class, None)?,
                ClassEntry::StaticUse => {
                    body.activate_class(class, |triggers| &triggers.on_static_use)?;
                }
                ClassEntry::Companion => body.initialize_companion(class)?,
                // Another file expected statics this class does not run: nothing to do.
                ClassEntry::OwnStatics | ClassEntry::OwnStaticsAfterCompanion => {}
            }
            let Body { code, locals, .. } = body;
            module.define(function, Function { ty, locals, code });
        }
        Ok(())
    }
}

impl Body<'_> {
    pub(super) fn class_initialization_failure_flag(&self, class: ClassId) -> Option<u32> {
        self.class_initializers
            .classes
            .get(&class)
            .filter(|_| remembers_initialization_failure(self.ir))
            .map(|initializer| initializer.flag)
    }

    pub(super) fn check_failed_class_initialization(
        &mut self,
        class: ClassId,
    ) -> Result<(), Unsupported> {
        let Some(flag) = self.class_initialization_failure_flag(class) else {
            return Ok(());
        };
        self.check_failed_class_initialization_in(flag, class)
    }

    /// Throw when `flag` remembers that initializing `class` failed.
    pub(super) fn check_failed_class_initialization_in(
        &mut self,
        flag: u32,
        class: ClassId,
    ) -> Result<(), Unsupported> {
        let owner = self.ir.classes[class as usize].fq_name().replace('/', ".");
        self.check_failed_initialization(flag, &format!("Could not initialize class {owner}"))
    }

    fn check_failed_initialization(&mut self, flag: u32, message: &str) -> Result<(), Unsupported> {
        self.code
            .global_get(flag)
            .i32_const(STATICS_FAILED)
            .op(EQ32)
            .if_(BlockType::Empty);
        self.throw_failed_initialization(message)?;
        self.code.end();
        Ok(())
    }

    /// Run `initialize`, leaving `failure` behind when it throws.
    pub(super) fn guard_initialization(
        &mut self,
        failure: FailedInitialization,
        initialize: impl FnOnce(&mut Self) -> Result<(), Unsupported>,
    ) -> Result<(), Unsupported> {
        if failure.leaves_nothing() {
            return initialize(self);
        }
        self.code.block(BlockType::Empty);
        let done = self.open();
        self.code.block(BlockType::Value(REFERENCE));
        let handler = self.open();
        self.code.try_table(
            BlockType::Empty,
            self.runtime.exceptions.tag,
            self.relative(handler),
        );
        self.open();
        initialize(self)?;
        self.code.br(self.relative(done));
        self.close();
        self.code.unreachable();
        self.close();

        let caught = self.local(REFERENCE);
        self.code.local_set(caught);
        if let Some(instance) = failure.unpublished {
            self.code.ref_null(HeapType::Eq).global_set(instance);
        }
        if let Some(started) = failure.restarted {
            self.code.i32_const(0).global_set(started);
        }
        if let Some(flag) = failure.remembered_in {
            self.code.i32_const(STATICS_FAILED).global_set(flag);
            self.throw_class_initializer_cause(caught)?;
        } else {
            self.code
                .local_get(caught)
                .throw(self.runtime.exceptions.tag);
        }
        self.close();
        Ok(())
    }

    /// Initialize `class` for a use of it: the steps its recorded activation runs for that use
    /// on Kotlin/Wasm ([`krusty::ir::IrActivationTriggers`]).
    ///
    /// Each class's companion goes through the singleton getter, which publishes the instance
    /// before the companion constructor, so a companion that constructs its holder does not
    /// re-enter.
    pub(super) fn activate_class(
        &mut self,
        class: ClassId,
        steps: fn(&krusty::ir::IrActivationTriggers) -> &[IrClassActivationStep],
    ) -> Result<(), Unsupported> {
        if self.run_enum_initializer(class)? {
            return Ok(());
        }
        let steps = steps(&self.ir.classes[class as usize].activation.wasm).to_vec();
        self.run_activation_steps(&steps, None)
    }

    /// Initialize `class` with every step of its recorded activation, for a reference to its
    /// companion object and for a subclass in another module. `initializing` is a class whose
    /// companion's initialization is already in progress, so activation does not start it again.
    pub(super) fn activate_class_fully(
        &mut self,
        class: ClassId,
        initializing: Option<ClassId>,
    ) -> Result<(), Unsupported> {
        if self.run_enum_initializer(class)? {
            return Ok(());
        }
        let steps = self.ir.classes[class as usize].activation.steps.clone();
        // The owner's statics written after its companion object run when the companion has been
        // constructed, not before it: the companion's getter runs them itself.
        let steps: Vec<_> = steps
            .iter()
            .copied()
            .filter(|step| match (step, initializing) {
                (IrClassActivationStep::OwnStaticsAfterCompanion(owner), Some(initializing)) => {
                    self.ir.class_id_by_name(*owner) != Some(initializing)
                }
                _ => true,
            })
            .collect();
        self.run_activation_steps(&steps, initializing)
    }

    /// A read during the earlier static phase observes the existing companion slot. Let the
    /// outer activation finish that phase before the getter constructs the companion.
    pub(super) fn return_current_companion_during_statics(&mut self, owner: ClassId, slot: u32) {
        let statics = self.class_initializers;
        if !statics
            .plan
            .own_statics_precede_companion(self.ir, owner, ClassStaticTarget::Wasm)
        {
            return;
        }
        let flag = statics.classes[&owner].flag;
        self.code
            .global_get(flag)
            .i32_const(STATICS_STARTED)
            .op(EQ32)
            .if_(BlockType::Empty)
            .global_get(slot)
            .return_()
            .end();
    }

    /// Run the statics of `class` written after its companion object, when its recorded
    /// activation has any: the companion's getter calls this once the companion is constructed.
    pub(super) fn initialize_statics_after_companion_of(
        &mut self,
        class: ClassId,
    ) -> Result<(), Unsupported> {
        let step = IrClassActivationStep::OwnStaticsAfterCompanion(
            self.ir.classes[class as usize].fq_name,
        );
        if self.ir.classes[class as usize]
            .activation
            .steps
            .contains(&step)
        {
            self.initialize_own_statics_after_companion(class)?;
        }
        Ok(())
    }

    /// Run the shared initializer when a use reaches an enum.
    pub(super) fn run_enum_initializer(&mut self, class: ClassId) -> Result<bool, Unsupported> {
        let Some(initializer) = self.ir.enum_initializers().get(&class) else {
            return Ok(false);
        };
        let function = self.functions[initializer.function as usize]
            .ok_or("an enum initializer without an emitted body")?;
        self.code.call(function);
        Ok(true)
    }

    pub(super) fn run_activation_steps(
        &mut self,
        steps: &[IrClassActivationStep],
        initializing: Option<ClassId>,
    ) -> Result<(), Unsupported> {
        for &step in steps {
            match step {
                IrClassActivationStep::OwnStatics(owner) => match self.ir.class_id_by_name(owner) {
                    Some(owner) => self.initialize_own_statics(owner)?,
                    None => self.call_external(owner, ClassEntry::OwnStatics)?,
                },
                IrClassActivationStep::OwnStaticsAfterCompanion(owner) => {
                    match self.ir.class_id_by_name(owner) {
                        Some(owner) => self.initialize_own_statics_after_companion(owner)?,
                        None => self.call_external(owner, ClassEntry::OwnStaticsAfterCompanion)?,
                    }
                }
                IrClassActivationStep::Companion(owner) => match self.ir.class_id_by_name(owner) {
                    Some(owner) if Some(owner) == initializing => {}
                    Some(owner) => self.initialize_companion(owner)?,
                    None => self.call_external(owner, ClassEntry::Companion)?,
                },
                IrClassActivationStep::CheckFailure(owner) => {
                    if let Some(class) = self.ir.class_id_by_name(owner) {
                        self.check_failed_class_initialization(class)?;
                    }
                }
                IrClassActivationStep::Dependency(superclass) => {
                    self.activate_dependency_superclass(superclass)?;
                }
            }
        }
        Ok(())
    }

    fn call_external(&mut self, owner: TypeName, entry: ClassEntry) -> Result<(), Unsupported> {
        let function = self
            .class_initializers
            .external
            .get(&(owner, entry))
            .copied()
            .ok_or_else(|| format!("an unreserved initialization entry of `{}`", owner.render()))?;
        self.code.call(function);
        Ok(())
    }

    /// Run `class`'s own statics here unless they already ran.
    pub(super) fn initialize_own_statics(&mut self, class: ClassId) -> Result<(), Unsupported> {
        let initializer = self
            .class_initializers
            .classes
            .get(&class)
            .ok_or("class statics without an initializer")?;
        self.code.call(initializer.function);
        Ok(())
    }

    /// Run `class`'s own statics written after its companion object here unless they already ran.
    fn initialize_own_statics_after_companion(
        &mut self,
        class: ClassId,
    ) -> Result<(), Unsupported> {
        let initializer = self
            .class_initializers
            .after_companion
            .get(&class)
            .ok_or("class statics after the companion without an initializer")?;
        self.code.call(initializer.function);
        Ok(())
    }

    /// The constructor entry of `class`, which a subclass reaches through `super(…)`.
    pub(super) fn enter_constructor(&mut self, class: ClassId) -> Result<(), Unsupported> {
        self.activate_class(class, |triggers| &triggers.on_constructor_entry)
    }

    /// Initialize the class that owns this file's storage of `target`, before it is read or
    /// written through the property rather than through `GetStatic`/`SetStatic`.
    pub(super) fn initialize_storage_owner(
        &mut self,
        target: krusty::fir::PropertyId,
    ) -> Result<(), Unsupported> {
        match self.ir.local_property_layouts.get(&target) {
            Some(krusty::ir::IrLocalPropertyLayout::TopLevelStorage { storage, .. }) => {
                self.initialize_static_owner(*storage)
            }
            // A `companion { }` block property of another file: its owner's static-use entry,
            // which that file defines, initializes the owner as an access there would.
            _ => {
                let owner =
                    self.ir
                        .referenced_module_properties
                        .get(&target)
                        .and_then(|reference| match reference.placement {
                            krusty::ir::IrStaticPlacement::CompanionBlock { declaring_class } => {
                                Some(declaring_class)
                            }
                            krusty::ir::IrStaticPlacement::Package => None,
                        });
                if let Some(function) = owner.and_then(|owner| {
                    self.properties
                        .reserved_class_entry(owner, ClassEntry::StaticUse)
                }) {
                    self.code.call(function);
                }
                if let Some(file) =
                    self.ir
                        .referenced_module_properties
                        .get(&target)
                        .and_then(|property| {
                            self.class_initializers
                                .files
                                .as_ref()?
                                .others
                                .get(&property.source.source)
                        })
                {
                    self.code.call(*file);
                }
                Ok(())
            }
        }
    }

    /// Run this file's initializer here unless it already ran, when the file initializes lazily.
    pub(super) fn initialize_own_file(&mut self) {
        if let Some(files) = self
            .class_initializers
            .files
            .as_ref()
            .filter(|files| files.lazy)
        {
            self.code.call(files.own);
        }
    }

    /// Initialize the class that owns static `index`, before that static is read or written.
    pub(super) fn initialize_static_owner(&mut self, index: u32) -> Result<(), Unsupported> {
        match self.class_initializers.plan.access_activation(index) {
            Some(class) => self.activate_class(class, |triggers| &triggers.on_static_use),
            None => {
                self.initialize_own_file();
                Ok(())
            }
        }
    }
}
