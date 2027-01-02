//! krusty's own code generator: checked common IR to machine code.
//!
//! This replaces the C emitter. A Kotlin file is lowered to Cranelift IR, compiled to a relocatable
//! ELF object by Cranelift, and linked by krusty's own linker (`super::linker`) against the runtime
//! that was prebuilt when krusty itself was built. A user's build touches no C toolchain. The one
//! text artifact is the module's public C header: the names a C caller can link, not a program.
//!
//! **Why Cranelift, and what it owns.** `docs/NATIVE.md`, *Decided: Cranelift, as a
//! library*: Cranelift owns instruction selection and register allocation — and only those. The
//! lowering below, the calling convention at every runtime boundary, object layout, collector
//! integration and the linker are krusty's. The lowering sits behind this module's boundary so a
//! hand-written backend could replace Cranelift one architecture at a time without touching the
//! rest of the compiler.
//!
//! **Runnable increments.** This generator is grown one Kotlin program at a time: each addition
//! lands with a test that compiles, links, RUNS and compares output, and anything it has not been
//! taught declines with a diagnostic naming the construct — the same discipline the rest of the
//! native track keeps. Nothing is ever emitted on a guess.

use krusty::compilation_target::CompilationTarget;
mod dependency_intrinsics;
pub use dependency_intrinsics::DependencyOperations;
#[cfg(feature = "test-support")]
mod driver_entries;
mod foreign_struct_calls;
mod indirect_c_calls;
mod interop_type_of;
mod ktype_arguments;
mod values_ref_calls;
#[cfg(feature = "test-support")]
pub use driver_entries::DriverEntry;
mod lower;
mod planned_unit;
pub(crate) use lower::isa_for;
mod reference_identity;
mod struct_abi;
mod target_call_rewrites;

use planned_unit::PlannedUnit;

use reference_identity::ReferenceDeclaration;

use krusty::backend::{Artifact, Backend, CheckedIrFile};
use krusty::diag::DiagSink;

use crate::NativeTarget;

/// Target-owned realization of one exact dependency declaration.
///
/// The symbol and its exact unread extension receiver are published together so a later module
/// can supply an inert ABI value only for a matching checked singleton receiver.
#[derive(Clone, Debug, Eq, PartialEq)]
struct DependencyExport {
    symbol: String,
    /// The declaration's marker key, distinct from this export's invocation alias.
    reference_declaration: Option<ReferenceDeclaration>,
    signature: krusty::backend::DependencyFunctionSignature,
    member_receiver: Option<krusty::backend::DependencyMemberReceiver>,
    singleton_member_receiver: Option<krusty::backend::SingletonMemberReceiver>,
    singleton_extension_receiver: Option<krusty::backend::SingletonExtensionUnreadReceiver>,
    /// The entry filling this declaration's omitted defaults, when it declares any: every operand
    /// of [`Self::signature`], then one `Int` mask per 32 of them with a bit per omitted operand.
    default_entry: Option<String>,
    /// The entry an ordinary call to an overridable member goes through, which dispatches on
    /// the receiver; [`Self::symbol`] stays the member's own body.
    dispatch_entry: Option<String>,
    /// Whether the export is a forwarder of a bodyless member, which takes the member's receiver
    /// as its first parameter: its default entry numbers that receiver among the masked operands.
    forwards_receiver: bool,
}

/// One source function this target must publish for dependent source modules.
#[derive(Clone, Debug, Eq, PartialEq)]
struct DependencyExportDefinition {
    symbol: String,
    signature: krusty::backend::DependencyFunctionSignature,
    member_receiver: Option<krusty::backend::DependencyMemberReceiver>,
    default_entry: Option<String>,
    dispatch_entry: Option<String>,
    /// Whether the declaration has a body to export. A bodyless member publishes only its
    /// default-argument entry.
    defines_body: bool,
    /// Further symbols the same body is exported under: the instance link of an entry that is
    /// also a KLIB-published callable (a constructor's entry serves both).
    aliases: Vec<String>,
    /// Whether calling the export initializes the declaring file: a top-level function or
    /// accessor does, a class member, a constructor or an object or enum entry does not.
    initializes_file: bool,
}

/// The symbol every program object must define for the runtime's `_start` to call.
pub const PROGRAM_ENTRY: &str = "kt_program_entry";

pub use krusty::backend::{Entry, BOX_RESULT_FRAME};

pub struct CraneliftBackend {
    target: NativeTarget,
    entry: krusty::backend::ProgramEntry,
    verify: bool,
    /// `-Xnative-parallel`.
    parallel: bool,
    dependency_operations: DependencyOperations,
    /// Set for one session per fragment: the redeclarations kotlinc-native cannot actualize.
    separate_actualization: Option<krusty::backend::fragment_actualization::SeparateActualization>,
    /// The C functions of the program's interop libraries that never wait: a call of one keeps
    /// the mutator lock.
    non_blocking_c_functions: krusty::fx_hash::HashSet<String>,
    #[cfg(feature = "test-support")]
    driver_exports: Option<driver_entries::DriverExports>,
}

impl CraneliftBackend {
    pub fn new(target: NativeTarget) -> Self {
        Self {
            target,
            entry: krusty::backend::ProgramEntry::new(Entry::Main),
            verify: false,
            parallel: false,
            dependency_operations: DependencyOperations::default(),
            separate_actualization: None,
            non_blocking_c_functions: Default::default(),
            #[cfg(feature = "test-support")]
            driver_exports: None,
        }
    }

    /// Decline a platform fragment's class that redeclares one of a library a common fragment
    /// names, as kotlinc-native's actualization of a separately compiled unit fails on it.
    pub fn with_separate_actualization(
        mut self,
        actualization: krusty::backend::fragment_actualization::SeparateActualization,
    ) -> Self {
        self.separate_actualization = Some(actualization);
        self
    }

    /// Name the C functions whose call needs no hand-off of the mutator lock, because the
    /// function runs to its return without waiting for another thread or calling out.
    pub fn with_non_blocking_c_functions(
        mut self,
        symbols: krusty::fx_hash::HashSet<String>,
    ) -> Self {
        self.non_blocking_c_functions = symbols;
        self
    }

    /// Run Cranelift's verifier over every lowered function. It costs about a sixth of code
    /// generation, so a build leaves it off; tests turn it on, where a malformed function should
    /// fail at the lowering that produced it rather than as a miscompiled program.
    pub fn verified(mut self) -> Self {
        self.verify = true;
        self
    }

    /// Let the program's threads run on several cores, which the runtime is told at start.
    pub fn with_parallel(mut self, parallel: bool) -> Self {
        self.parallel = parallel;
        self
    }

    /// Answer these dependency operations instead of asking for the standard library's bodies.
    pub fn with_dependency_operations(mut self, operations: DependencyOperations) -> Self {
        self.dependency_operations = operations;
        self
    }

    /// Start the program in `entry` instead of `main`.
    pub fn with_entry(mut self, entry: Entry) -> Self {
        self.entry.kind = entry;
        self
    }

    /// Emit the synthetic program entry only for this exact declared source module. Ordinary
    /// library functions, dependency exports and initialization are still emitted.
    pub fn with_entry_module(mut self, module: impl Into<String>) -> Self {
        self.entry = self.entry.in_module(module.into());
        self
    }

    /// Owned C fixtures select declarations before emission. Only reference arguments and
    /// reference/Unit results are admitted, from the backend's actual physical frame.
    #[cfg(feature = "test-support")]
    pub fn with_driver_entries(mut self, module: &str, entries: Vec<DriverEntry>) -> Self {
        self.driver_exports = Some(driver_entries::DriverExports {
            module: module.into(),
            entries,
        });
        self
    }
}

/// What the backend accumulates across the files of one module.
#[derive(Default)]
pub struct CodegenModule {
    #[cfg(feature = "test-support")]
    driver_entries: driver_entries::PublishedEntries,
    /// The file that declared `main`, so a second one is an error rather than two entry points.
    entry_file: Option<String>,
    /// The prebuilt runtime's defined symbols, read by the first file that needs them.
    runtime_symbols: Option<krusty::fx_hash::HashSet<String>>,
    /// Public ABI lines, in file order and source order within a file.
    abi: Vec<super::c_abi::Record>,
    /// Export spellings already claimed by earlier files. The C spelling is intentionally
    /// human-readable and therefore lossy; a collision is refused rather than emitted twice.
    abi_symbols: krusty::fx_hash::HashSet<String>,
    /// The ABI each external symbol was first imported with; the linker joins every object's
    /// import of it into one definition.
    imported_abis: lower::ImportedAbis,
    /// Exact declaring KLIB module plus declaration identity to its collision-free target export.
    /// Entries survive source-module boundaries for one emission session; the module component
    /// distinguishes legal same-signature internals in unrelated dependencies.
    dependency_symbols:
        krusty::fx_hash::HashMap<krusty::backend::KlibDependencyCallable, DependencyExport>,
    /// The default-argument entry of each bodyless member a source module declares, such as an
    /// abstract interface function with defaults, by the same identity. Such a member has no
    /// export of its own: only a call leaving its arguments out reaches the entry, which
    /// evaluates the defaults and dispatches on the receiver.
    dependency_default_entries:
        krusty::fx_hash::HashMap<krusty::backend::KlibDependencyCallable, DependencyExport>,
    /// Stable imported-interface member numbers, shared by every file in each source module.
    dependency_interface_numbers: krusty::fx_hash::HashMap<String, lower::ModuleInterfaceNumbers>,
    /// The dependency interface members, by cross-module identity, that a class implements with a
    /// library default whose body lowering does not model: a call through one declines with the
    /// reason, rather than reaching an instance nothing implements it on.
    unimplementable_interface_members: krusty::fx_hash::HashMap<Vec<u8>, String>,
    /// What the files lowered so far declare; see [`lower::ProgramDeclarations`].
    program_declarations: lower::ProgramDeclarations,
    /// How many source files the program has. A class can be extended only by a file of the
    /// program, so with one file that file holds every override its members have.
    program_source_files: usize,
    /// The exported entry answering each object instance and enum constant another file reads,
    /// linked by the instance (see `krusty::backend::instance_links`).
    instances: krusty::backend::module_links::ModuleLinks<
        krusty::backend::instance_links::InstanceEntry,
        String,
    >,
    next_dependency_symbol: usize,
    next_dependency_support_object: usize,
    next_disambiguated_source_object: usize,
    used_object_stems: krusty::fx_hash::HashSet<String>,
    /// The dispatch numbering of the named classes of the module being emitted, planned from its
    /// headers by the first of its files; see `backend::class_tables::module_slots`.
    slot_plan: Option<(
        String,
        krusty::backend::class_tables::module_slots::ModuleSlotPlan,
    )>,
    /// The classes the files of the module being emitted laid out so far, which a later file's
    /// subclass extends.
    laid_out: super::laid_out_classes::LaidOutClasses,
    /// The plans of the support units whose lowering is still to come, by module name.
    planned_units: krusty::fx_hash::HashMap<String, PlannedUnit>,
}

impl CodegenModule {
    fn source_object_stem(&mut self, source_stem: String, source_stems: &[String]) -> String {
        if self.used_object_stems.insert(source_stem.clone()) {
            return source_stem;
        }
        loop {
            let stem = format!(
                "__krusty_source_object_{}",
                self.next_disambiguated_source_object
            );
            self.next_disambiguated_source_object += 1;
            if source_stems.iter().all(|source| source != &stem)
                && self.used_object_stems.insert(stem.clone())
            {
                return stem;
            }
        }
    }

    /// Allocate a compiler-private object stem without colliding with this module's source names
    /// or any object already emitted in the session.
    fn dependency_support_stem(&mut self, source_stems: &[String]) -> String {
        loop {
            let stem = format!(
                "__krusty_dependency_support_{}",
                self.next_dependency_support_object
            );
            self.next_dependency_support_object += 1;
            if source_stems.iter().all(|source| source != &stem)
                && self.used_object_stems.insert(stem.clone())
            {
                return stem;
            }
        }
    }
}

impl CraneliftBackend {
    /// Plan one unit's classes: the common realizations its lowering reads, the exports and
    /// instance links it defines, and the layouts, slots and interface numbers of its classes.
    /// Made once per unit; a support unit's plan is published before the units its bodies select
    /// are lowered, and its own lowering consumes it.
    fn plan_unit(
        &self,
        file: &mut CheckedIrFile<'_>,
        state: &mut CodegenModule,
        diags: &mut DiagSink,
    ) -> Option<PlannedUnit> {
        krusty::backend::construction_entries::publish_constructors(
            &mut file.ir,
            (file.module_name, file.classifiers.module()),
            &mut file.dependency_exports,
        );
        krusty::backend::construction_entries::realize(&mut file.ir, &mut file.dependency_exports);
        if let Err(error) =
            krusty::backend::property_entries::realize(&mut file.ir, &mut file.dependency_exports)
        {
            report_decline(&lower::Unsupported::from(error), file, diags);
            return None;
        }
        krusty::backend::dispatch_entries::realize(&mut file.ir, &file.dependency_exports);
        if let Err(target) = krusty::backend::local_properties::realize_with(
            &mut file.ir,
            krusty::backend::local_properties::MemberAccess::Resolved,
        ) {
            report_decline(
                &lower::Unsupported::from(format!("a malformed property access of {target:?}")),
                file,
                diags,
            );
            return None;
        }
        // Every body now says which accesses it makes; record how each function uses its
        // parameters for the lowering to read.
        // With one source file in the program, that file holds every override of its members. A
        // library's unit does not: the program may override what it declares.
        file.ir.compute_function_flows(
            state.program_source_files == 1
                && file.kind == krusty::backend::CheckedIrUnitKind::Source,
        );
        // The common realizations above add type operations; record what each KLIB platform
        // checks on them.
        file.ir.record_klib_checks();
        // A local or anonymous classifier arrives with an opaque identity; this target names it
        // from its provenance as Kotlin/Native does. There is no facade class here, so a
        // classifier local to a top-level function starts in the package: `box$MyLocalObject`,
        // `box$1`. Everything below, the name a failed cast reports included, reads that name.
        file.ir.realize_local_class_names_in_packages();
        // The accessors a reference to a DEPENDENCY property is reached through, which the
        // generator's own object is built from; see `native::dependency_references`.
        let properties =
            super::dependency_references::realize_properties(&mut file.ir, &file.callables);
        if state.runtime_symbols.is_none() {
            match super::linker::runtime_symbols(self.target) {
                Ok(symbols) => {
                    // A public top-level function's C spelling shares the final image's global
                    // namespace with the prebuilt runtime. Reserve those definitions before the
                    // first file records its human-readable exports, just as target symbol
                    // allocation already does below.
                    state.abi_symbols.extend(symbols.iter().cloned());
                    state.runtime_symbols = Some(symbols);
                }
                Err(error) => {
                    diags.error(
                        krusty::diag::Span::new(0, 0),
                        format!(
                            "krusty: the native backend does not support a prebuilt runtime it \
                             cannot read ({error}) yet"
                        ),
                    );
                    return None;
                }
            }
        }
        // Which classifiers are value classes, read from the checked declarations: a file's own
        // and its dependencies' alike. See `krusty::backend::value_classes`.
        let value_classes =
            match krusty::backend::value_classes::ValueClassInventory::inventory_carrying(
                &file.ir,
                &file.classifiers,
                &|classifier| {
                    krusty::backend::address_carriers::native_pointed_class(
                        &file.classifiers,
                        classifier,
                    )
                },
            ) {
                Ok(inventory) => inventory
                    .carrying(krusty::backend::address_carriers::declarations(
                        &file.classifiers,
                    ))
                    .declared_in_module(
                        file.classifiers
                            .module()
                            .source_value_classes()
                            .keys()
                            .copied(),
                    ),
                Err(unsupported) => {
                    diags.error(
                        krusty::diag::Span::new(0, 0),
                        format!("krusty: the native backend does not support {unsupported} yet"),
                    );
                    return None;
                }
            };
        if state
            .slot_plan
            .as_ref()
            .is_none_or(|(module, _)| module != file.module_name)
        {
            let classes = file.classifiers.module().classes();
            let plan = match krusty::backend::value_classes::ValueClassInventory::of_module_classes(
                classes.iter().map(|(name, _)| name),
                classes.carried_types(),
                &file.classifiers,
                &|classifier| {
                    krusty::backend::address_carriers::native_pointed_class(
                        &file.classifiers,
                        classifier,
                    )
                },
            ) {
                Ok(values) => super::classes::module_plan(
                    classes,
                    &values.carrying(krusty::backend::address_carriers::declarations(
                        &file.classifiers,
                    )),
                    &file.callables,
                    &file.classifiers,
                    &state.laid_out,
                ),
                Err(unsupported) => {
                    diags.error(
                        krusty::diag::Span::new(0, 0),
                        format!("krusty: the native backend does not support {unsupported} yet"),
                    );
                    return None;
                }
            };
            state.slot_plan = Some((file.module_name.to_owned(), plan));
        }
        let slot_plan = &state.slot_plan.as_ref().expect("planned just above").1;
        state.laid_out.enter_source_module(
            file.module_name,
            file.kind != krusty::backend::CheckedIrUnitKind::Source,
        );
        state.laid_out.bind_published_layouts(
            file.classifiers
                .module()
                .classes()
                .classifier_names()
                .chain(file.callables.declaring_classifiers()),
            &file.classifiers,
            slot_plan,
            &file.ir,
            &file.dependency_exports,
            &file.callables,
        );
        // Ordered by function: the object defines the exports in this order, and a hashed
        // collection's order differs from one compilation to the next.
        let mut dependency_exports: std::collections::BTreeMap<_, DependencyExportDefinition> =
            std::collections::BTreeMap::new();
        let mut exports = file.dependency_exports.callables().collect::<Vec<_>>();
        // `DependencyExportSignatures` is a lookup map; target symbol allocation must not inherit
        // its randomized iteration order or identical inputs would produce different objects.
        exports.sort_unstable_by_key(|(callable, _)| *callable);
        for (callable, identity) in exports {
            let signature = match krusty::backend::DependencyFunctionSignature::from_ir(
                &file.ir,
                callable,
                file.dependency_exports.member_receiver(callable),
            ) {
                Ok(signature) => signature,
                Err(error) => {
                    diags.error(
                        krusty::diag::Span::new(0, 0),
                        format!("internal error: {error}"),
                    );
                    return None;
                }
            };
            let symbol = format!("kt_klib_export_{}", state.next_dependency_symbol);
            state.next_dependency_symbol += 1;
            // A later module calling this declaration with arguments left out reaches the
            // declaring file's default entry through an export of its own.
            let default_entry =
                krusty::backend::default_arguments::published_entry(&file.ir, callable)
                    .map(|_| format!("{symbol}__defaults"));
            // A later module's ordinary call to an overridable member dispatches on its receiver.
            let dispatch_entry = file
                .ir
                .dispatch_entries()
                .contains_key(&callable)
                .then(|| format!("{symbol}__dispatch"));
            let reference_declaration = match file.kind {
                krusty::backend::CheckedIrUnitKind::Source => {
                    match ReferenceDeclaration::source_export(
                        &file.ir,
                        file.module_name,
                        callable,
                        &file.dependency_exports,
                        identity,
                    ) {
                        Ok(identity) => identity,
                        Err(error) => {
                            diags.error(krusty::diag::Span::new(0, 0), error);
                            return None;
                        }
                    }
                }
                krusty::backend::CheckedIrUnitKind::DependencySupport => {
                    Some(ReferenceDeclaration::dependency(identity))
                }
            };
            let export = DependencyExport {
                symbol: symbol.clone(),
                reference_declaration,
                signature: signature.clone(),
                member_receiver: file.dependency_exports.member_receiver(callable),
                singleton_member_receiver: file
                    .dependency_exports
                    .singleton_member_receiver(callable),
                singleton_extension_receiver: file
                    .dependency_exports
                    .singleton_extension_unread_receiver(callable),
                default_entry: default_entry.clone(),
                dispatch_entry: dispatch_entry.clone(),
                forwards_receiver: file.ir.facts(callable).forwards_receiver,
            };
            if state
                .dependency_symbols
                .insert(identity.clone(), export)
                .is_some()
            {
                diags.error(
                    krusty::diag::Span::new(0, 0),
                    "internal error: two source declarations export one module-qualified KLIB identity",
                );
                return None;
            }
            dependency_exports.insert(
                callable,
                DependencyExportDefinition {
                    symbol,
                    signature,
                    member_receiver: file.dependency_exports.member_receiver(callable),
                    default_entry,
                    dispatch_entry,
                    defines_body: true,
                    aliases: Vec::new(),
                    initializes_file: !file.dependency_exports.is_class_member(callable),
                },
            );
        }
        // A bodyless member exports no code, but a later module's call leaving an argument out
        // needs its default entry: the entry-only fact the klib backend recorded names it.
        let mut entry_only = file
            .dependency_exports
            .entry_only_callables()
            .collect::<Vec<_>>();
        entry_only.sort_unstable_by_key(|(callable, _)| *callable);
        for (callable, identity) in entry_only {
            let signature = match krusty::backend::DependencyFunctionSignature::from_ir(
                &file.ir,
                callable,
                file.dependency_exports.member_receiver(callable),
            ) {
                Ok(signature) => signature,
                Err(error) => {
                    diags.error(
                        krusty::diag::Span::new(0, 0),
                        format!("internal error: {error}"),
                    );
                    return None;
                }
            };
            let symbol = format!("kt_klib_export_{}", state.next_dependency_symbol);
            state.next_dependency_symbol += 1;
            let default_entry = format!("{symbol}__defaults");
            state.dependency_default_entries.insert(
                identity.clone(),
                DependencyExport {
                    symbol: symbol.clone(),
                    reference_declaration: None,
                    signature: signature.clone(),
                    member_receiver: file.dependency_exports.member_receiver(callable),
                    singleton_member_receiver: None,
                    singleton_extension_receiver: None,
                    default_entry: Some(default_entry.clone()),
                    dispatch_entry: None,
                    forwards_receiver: false,
                },
            );
            dependency_exports.insert(
                callable,
                DependencyExportDefinition {
                    symbol,
                    signature,
                    member_receiver: file.dependency_exports.member_receiver(callable),
                    default_entry: Some(default_entry),
                    dispatch_entry: None,
                    defines_body: false,
                    aliases: Vec::new(),
                    initializes_file: !file.dependency_exports.is_class_member(callable),
                },
            );
        }
        let instances = match krusty::backend::instance_links::link_entries(
            &file.dependency_exports,
            &mut state.instances,
            || {
                let symbol = format!("kt_klib_instance_{}", state.next_dependency_symbol);
                state.next_dependency_symbol += 1;
                symbol
            },
        ) {
            Ok(instances) => instances,
            Err(error) => {
                diags.error(
                    krusty::diag::Span::new(0, 0),
                    format!("internal error: {error}"),
                );
                return None;
            }
        };
        let singleton_slot_exports =
            crate::symbols::singleton_slot_exports(&file.dependency_exports, &instances);
        for (entry, symbol) in instances {
            let signature = match krusty::backend::DependencyFunctionSignature::from_ir(
                &file.ir, entry, None,
            ) {
                Ok(signature) => signature,
                Err(error) => {
                    diags.error(
                        krusty::diag::Span::new(0, 0),
                        format!("internal error: {error}"),
                    );
                    return None;
                }
            };
            match dependency_exports.entry(entry) {
                std::collections::btree_map::Entry::Occupied(mut exported) => {
                    let exported = exported.get_mut();
                    exported.aliases.push(symbol);
                    exported.initializes_file = false;
                }
                std::collections::btree_map::Entry::Vacant(vacant) => {
                    vacant.insert(DependencyExportDefinition {
                        symbol,
                        signature,
                        member_receiver: None,
                        default_entry: None,
                        dispatch_entry: None,
                        defines_body: true,
                        aliases: Vec::new(),
                        initializes_file: false,
                    });
                }
            }
        }
        let mut instance_reads = krusty::backend::instance_links::link_reads(
            &file.ir,
            file.classifiers.module(),
            &mut state.instances,
            || {
                let symbol = format!("kt_klib_instance_{}", state.next_dependency_symbol);
                state.next_dependency_symbol += 1;
                symbol
            },
        );
        instance_reads.extend(krusty::backend::instance_links::link_constructor_reads(
            &file.ir,
            file.program_module_name,
            file.classifiers.module(),
            &mut state.instances,
            || {
                let symbol = format!("kt_klib_instance_{}", state.next_dependency_symbol);
                state.next_dependency_symbol += 1;
                symbol
            },
        ));
        let mut dependency_interface_numbers = std::mem::take(
            state
                .dependency_interface_numbers
                .entry(file.module_name.to_owned())
                .or_default(),
        );
        let class_model = {
            let slot_plan = &state.slot_plan.as_ref().expect("planned above").1;
            let local_plan = super::classes::local_dependency_plan(
                &file.ir,
                &value_classes,
                &file.callables,
                &file.classifiers,
                &state.laid_out,
            );
            match super::classes::build(
                &file.ir,
                &value_classes,
                slot_plan,
                &mut dependency_interface_numbers.extended,
                &state.laid_out,
                &file.callables,
                local_plan.as_ref(),
            ) {
                Ok(model) => model,
                Err(declined) => {
                    report_decline(&lower::Unsupported::from(declined), file, diags);
                    return None;
                }
            }
        };
        let extended = match lower::extended_elsewhere(
            &file.ir,
            file.kind,
            file.classifiers.module(),
            &file.classifiers,
            &file.dependency_exports,
        ) {
            Ok(extended) => extended,
            Err(declined) => {
                report_decline(&declined, file, diags);
                return None;
            }
        };
        let mut class_slots = krusty::fx_hash::HashMap::default();
        let mut classes = extended.iter().copied().collect::<Vec<_>>();
        classes.sort_unstable();
        for class in classes {
            let slots = match lower::planned_class_slots(
                &class_model,
                class,
                &file.dependency_exports,
                &file.callables,
            ) {
                Ok(slots) => slots,
                Err(reason) => {
                    diags.error(
                        krusty::diag::Span::new(0, 0),
                        format!("internal error: {reason}"),
                    );
                    return None;
                }
            };
            let classifier_fact = krusty::backend::BackendClassifierSource::classifier(
                &file.classifiers,
                file.ir.classes[class as usize].fq_name,
            );
            match super::laid_out_classes::producer_class_identity(
                file.kind,
                file.dependency_exports.classifier(class),
                classifier_fact
                    .as_deref()
                    .and_then(|fact| fact.klib_identity.as_ref()),
            ) {
                Ok(Some(identity)) => state
                    .laid_out
                    .publish_planned_slots(identity, slots.clone()),
                Ok(None) => {}
                Err(reason) => {
                    diags.error(
                        krusty::diag::Span::new(0, 0),
                        format!("internal error: {reason}"),
                    );
                    return None;
                }
            }
            class_slots.insert(class, slots);
        }
        Some(PlannedUnit {
            properties,
            value_classes,
            dependency_exports,
            instance_reads,
            singleton_slot_exports,
            dependency_interface_numbers,
            class_model,
            class_slots,
            extended,
            parked_slot_plan: None,
        })
    }
}

impl Backend for CraneliftBackend {
    /// A value boxed for a supertype is the cost this target pays for a call through it.
    fn calls_members_of_exact_receivers(&self) -> bool {
        true
    }

    type State = CodegenModule;

    fn compilation_target(&self) -> krusty::compilation_target::CompilationTarget {
        CompilationTarget::Native
    }

    fn emits_dependency_support(&self) -> bool {
        true
    }

    fn capability_decline(&self, construct: &str) -> String {
        format!("krusty: the native backend does not support {construct} yet")
    }

    fn observe_program_sources(&self, state: &mut Self::State, sources: &[&CheckedIrFile<'_>]) {
        state.program_source_files = sources.len();
        for file in sources {
            state
                .program_declarations
                .absorb_comparable(&file.ir, &file.classifiers);
        }
    }

    fn common_ir_preparation(&self) -> Option<krusty::backend::CommonIrPreparation> {
        Some(krusty::backend::CommonIrPreparation {
            counted_loops: COUNTED_LOOPS,
            enums: krusty::backend::enums::Contract::KotlinNative,
            property_reference_values: false,
            // kotlinc-native starts no program in a `suspend fun main`.
            launches_suspend_entry: false,
            number_reads: krusty::backend::number_reads::NumberReads::NonNullAlways,
            target_calls: Some(krusty::backend::target_calls::TargetCalls {
                realize: target_call_rewrites::realize_target_calls,
                bound_objects: Some(interop_type_of::companions),
                added_constructors: Some(ktype_arguments::ADDED_CONSTRUCTORS),
            }),
        })
    }

    fn numbers_slots(&self) -> bool {
        true
    }

    fn realizes_bodyless_dependency_support(&self) -> bool {
        true
    }

    fn adds_members_to_realized_classes(&self) -> bool {
        true
    }

    fn presets_constant_top_level_initializers(&self) -> bool {
        true
    }

    fn realizes_dependency_intrinsic(
        &self,
        operation: krusty::backend::BackendCompilerIntrinsic,
    ) -> bool {
        self.dependency_operations.realize(operation)
    }

    fn realizes_dependency_callable(
        &self,
        declaration: krusty::backend::DependencyCallableSignature<'_>,
    ) -> bool {
        krusty::backend::throwable_storage::SuppressionAccessor::from_declaration(declaration)
            .is_some()
            || krusty::backend::throwable_storage::StackAccessor::from_declaration(declaration)
                .is_some()
            || declaration.native_c_integer_conversion().is_some()
            || declaration.native_memory_access().is_some()
            || declaration.is_native_pointer_size()
            || declaration.is_native_cpointer_raw_value()
            // The common preparation replaces each bound call by its companion; the stdlib body
            // only throws, so no unit emits it.
            || declaration.is_cvariable_type_of()
            || declaration.is_static_c_function()
            || declaration.is_associated_object_lookup()
    }

    fn realizes_dependency_getter(
        &self,
        signature: krusty::backend::DependencyGetterSignature<'_>,
    ) -> bool {
        lower::realizes_dependency_getter(signature)
    }

    fn leaves_represented_member_to_library(
        &self,
        declaration: krusty::backend::DependencyCallableSignature<'_>,
    ) -> bool {
        lower::leaves_represented_member_to_library(declaration)
    }

    fn represents_dependency_classifier(
        &self,
        classifier: krusty::backend::DependencyClassifier,
    ) -> bool {
        lower::represents_dependency_classifier(classifier)
    }

    fn dependency_classifier_representation(
        &self,
    ) -> std::sync::Arc<dyn Fn(krusty::backend::DependencyClassifier) -> bool + Send + Sync> {
        std::sync::Arc::new(lower::represents_dependency_classifier)
    }

    fn plan_dependency_unit(
        &self,
        file: &mut CheckedIrFile<'_>,
        state: &mut Self::State,
        diags: &mut DiagSink,
    ) {
        if file.kind != krusty::backend::CheckedIrUnitKind::DependencySupport {
            return;
        }
        // A class extending one that a unit this one selects lays out has no tables to plan until
        // that unit is lowered: this unit is planned when it is lowered.
        if super::classes::extends_a_class_not_laid_out(&file.ir, &state.laid_out) {
            return;
        }
        if let Some(mut plan) = self.plan_unit(file, state, diags) {
            plan.parked_slot_plan = state.slot_plan.take();
            state
                .planned_units
                .insert(file.module_name.to_owned(), plan);
        }
    }

    fn lower_ir_file(
        &self,
        mut file: CheckedIrFile<'_>,
        state: &mut Self::State,
        diags: &mut DiagSink,
    ) -> Vec<Artifact> {
        let source_stem = file.stems[file.source.raw() as usize].clone();
        let object_stem = match file.kind {
            krusty::backend::CheckedIrUnitKind::Source => {
                state.source_object_stem(source_stem.clone(), file.stems)
            }
            krusty::backend::CheckedIrUnitKind::DependencySupport => {
                state.dependency_support_stem(file.stems)
            }
        };
        if let (Some(actualization), krusty::backend::CheckedIrUnitKind::Source) =
            (&self.separate_actualization, file.kind)
        {
            if let Err(redeclared) =
                actualization.check_file(file.source.raw(), &file.ir, &file.classifiers)
            {
                diags.error_kind(
                    redeclared.span,
                    krusty::diag::DiagnosticKind::Actualization,
                    redeclared.message(file.module_name),
                );
                return Vec::new();
            }
        }
        if let Some(message) = krusty::backend::kotlinc_crashes::failed_lowering(
            &file.ir,
            krusty::backend::kotlinc_crashes::KlibCompiler::Native,
        ) {
            diags.error(krusty::diag::Span::new(0, 0), message.to_string());
            return Vec::new();
        }
        if file.kind == krusty::backend::CheckedIrUnitKind::Source
            && self
                .entry
                .for_module(file.module_name)
                .is_some_and(|entry| entry.selects_suspend_function(&file.ir))
        {
            // kotlinc-native has no launcher that could start a coroutine for the program.
            diags.module_error("entry point can not be a suspend function.");
            return Vec::new();
        }
        let plan = match state.planned_units.remove(file.module_name) {
            Some(plan) => plan,
            None => match self.plan_unit(&mut file, state, diags) {
                Some(plan) => plan,
                None => return Vec::new(),
            },
        };
        let PlannedUnit {
            properties,
            value_classes,
            dependency_exports,
            instance_reads,
            singleton_slot_exports,
            mut dependency_interface_numbers,
            class_model,
            class_slots,
            extended,
            parked_slot_plan,
        } = plan;
        if let Some(parked) = parked_slot_plan {
            // The units this one selected were lowered after its plan; they replaced the module
            // plan and the layouts bound to their names.
            state.slot_plan = Some(parked);
            let slot_plan = &state.slot_plan.as_ref().expect("restored just above").1;
            state.laid_out.enter_source_module(file.module_name, true);
            state.laid_out.bind_published_layouts(
                file.classifiers
                    .module()
                    .classes()
                    .classifier_names()
                    .chain(file.callables.declaring_classifiers()),
                &file.classifiers,
                slot_plan,
                &file.ir,
                &file.dependency_exports,
                &file.callables,
            );
        }
        let runtime_symbols = state
            .runtime_symbols
            .as_ref()
            .expect("planned with the unit");
        let slot_plan = &state.slot_plan.as_ref().expect("planned with the unit").1;
        let lowered = lower::lower_file(
            lower::FileInput {
                ir: &file.ir,
                classifiers: &file.classifiers,
                callables: &file.callables,
                runtime_symbols,
                abi_symbols: &mut state.abi_symbols,
                imported_abis: &mut state.imported_abis,
                dependency_properties: &properties,
                value_classes: &value_classes,
                slot_plan,
                module_facts: file.classifiers.module(),
                source: file.source,
                module_name: file.module_name,
                program_module_name: file.program_module_name,
                unit_kind: file.kind,
                dependency_exports: &dependency_exports,
                dependency_signatures: &file.dependency_exports,
                dependency_symbols: &state.dependency_symbols,
                dependency_default_entries: &state.dependency_default_entries,
                dependency_instances: &instance_reads,
                singleton_slot_exports: &singleton_slot_exports,
                dependency_interface_numbers: &mut dependency_interface_numbers,
                unimplementable_interface_members: &mut state.unimplementable_interface_members,
                program_declarations: &mut state.program_declarations,
                laid_out: &state.laid_out,
                class_model,
                class_slots,
                extended,
                non_blocking_c_functions: &self.non_blocking_c_functions,
                #[cfg(feature = "test-support")]
                driver_entries: self
                    .driver_exports
                    .as_ref()
                    .filter(|exports| exports.module == file.module_name)
                    .map(|exports| exports.entries.as_slice())
                    .unwrap_or_default(),
            },
            self.target,
            &object_stem,
            self.entry.for_module(file.module_name),
            self.verify,
            self.parallel,
        );
        state
            .dependency_interface_numbers
            .insert(file.module_name.to_owned(), dependency_interface_numbers);
        let lowered = match lowered {
            Ok(lowered) => lowered,
            Err(declined) => {
                report_decline(&declined, &file, diags);
                return Vec::new();
            }
        };
        if lowered.defines_entry {
            if let Some(first) = &state.entry_file {
                diags.error(
                    krusty::diag::Span::new(0, 0),
                    format!(
                        "krusty: this module declares the entry point in both {first} and {source_stem}"
                    ),
                );
                return Vec::new();
            }
            state.entry_file = Some(source_stem);
        }
        for (identity, symbol) in lowered.class_descriptors {
            match state.laid_out.published_descriptor(&identity) {
                Ok(Some(previous)) if previous != symbol => {
                    diags.error(
                        krusty::diag::Span::new(0, 0),
                        "krusty: conflicting physical descriptors for one selected KLIB classifier",
                    );
                    return Vec::new();
                }
                Err(error) => {
                    diags.error(krusty::diag::Span::new(0, 0), error);
                    return Vec::new();
                }
                _ => {}
            }
            state.laid_out.publish_descriptor(identity, symbol);
        }
        for (identity, entries) in lowered.value_boxes {
            state.laid_out.publish_value_boxes(identity, entries);
        }
        state.abi.extend(lowered.abi);
        #[cfg(feature = "test-support")]
        if file.kind == krusty::backend::CheckedIrUnitKind::Source {
            if let Some(exports) = self
                .driver_exports
                .as_ref()
                .filter(|exports| exports.module == file.module_name)
            {
                // lower_file succeeded, so every selected id present here produced its validated
                // driver record and trampoline. Do not authenticate a missing id by C spelling.
                state.driver_entries.extend(
                    exports
                        .entries
                        .iter()
                        .filter(|entry| {
                            file.ir
                                .checked_callable_functions
                                .contains_key(&entry.callable)
                        })
                        .map(|entry| entry.callable),
                );
            }
        }
        for (class, record) in lowered.laid_out {
            state.laid_out.insert(class, record);
        }
        for (interface, defaults) in lowered.interface_defaults {
            state
                .laid_out
                .insert_interface_defaults(interface, defaults);
        }
        vec![(format!("{object_stem}.o"), lowered.object)]
    }

    fn emitted_constructor_initializer(
        &self,
        state: &mut Self::State,
        declaration: &krusty::backend::ConstructorInitializerDeclaration,
    ) -> bool {
        // The entry takes the allocated object, then the declared frame, and returns nothing.
        state
            .laid_out
            .published_constructor(&declaration.class, &declaration.constructor)
            .is_some_and(|signature| {
                signature.params.len() == declaration.parameters.len() + 1
                    && signature.returns.is_empty()
            })
    }

    fn check_module(&self, state: &Self::State, diags: &mut DiagSink) {
        // A file that declined may be the one that would have defined the link; its own
        // diagnostic already explains why the module is not emitted.
        if diags.error_count() > 0 {
            return;
        }
        #[cfg(feature = "test-support")]
        if let Some(exports) = &self.driver_exports {
            for entry in &exports.entries {
                let count = state.abi.iter().filter(|record| matches!(record,
                    super::c_abi::Record::Declaration { symbol, .. } if symbol == &entry.symbol
                )).count();
                if count != 1 || !state.driver_entries.contains(&entry.callable) {
                    diags.error(
                        krusty::diag::Span::new(0, 0),
                        "a selected driver entry was not emitted exactly once",
                    );
                }
            }
        }
        if let Some(instance) = state.instances.undefined().next() {
            // Boundary conversion for a diagnostic.
            let missing = match instance {
                krusty::backend::instance_links::InstanceEntry::Object(classifier) => {
                    format!("an object (`{}`)", classifier.render().replace('/', "."))
                }
                krusty::backend::instance_links::InstanceEntry::Constructor { .. } => {
                    "a constructor".to_owned()
                }
                krusty::backend::instance_links::InstanceEntry::ConstructorDefaults { .. } => {
                    "a constructor's default-argument entry".to_owned()
                }
                krusty::backend::instance_links::InstanceEntry::TypeTest(classifier) => {
                    format!(
                        "a type test against `{}`",
                        classifier.render().replace('/', ".")
                    )
                }
                krusty::backend::instance_links::InstanceEntry::EnumMember {
                    classifier,
                    member,
                } => format!(
                    "the {} of an enum (`{}`)",
                    member.source_name(),
                    classifier.render().replace('/', ".")
                ),
                krusty::backend::instance_links::InstanceEntry::EnumConstant(constant) => {
                    format!(
                        "an enum constant (`{}.{}`)",
                        constant.classifier.render().replace('/', "."),
                        constant.name
                    )
                }
                krusty::backend::instance_links::InstanceEntry::DependencySupport(_) => {
                    "a dependency support entry".to_owned()
                }
            };
            diags.error(
                krusty::diag::Span::new(0, 0),
                format!("internal error: {missing} without its declaring file's entry"),
            );
        }
    }

    fn finalize(&self, state: Self::State, module_name: &str) -> Vec<Artifact> {
        // The runtime is not an artifact of a user's build: it was prebuilt with krusty and the
        // linker supplies it. The header is the module's public C ABI, not a program to compile.
        let header = super::c_abi::header(module_name, &state.abi);
        vec![(format!("{module_name}.h"), header.into_bytes())]
    }
}

/// Report a decline at the source span of the node it was declined at: in the file that node was
/// written in, which an inlined body can make another file of the module. A decline no checked node
/// claimed is a fact about the whole file and is reported at its start.
fn report_decline(declined: &lower::Unsupported, file: &CheckedIrFile<'_>, diags: &mut DiagSink) {
    let message = format!(
        "krusty: the native backend does not support {} yet",
        declined.construct()
    );
    match declined
        .origin()
        .and_then(|origin| file.origin_span(origin))
    {
        Some((source, span)) => {
            let current = diags.current_file();
            diags.set_file(source);
            diags.error(span, message);
            diags.set_file(current);
        }
        None => diags.error(krusty::diag::Span::new(0, 0), message),
    }
}

/// Native keeps the entry test at the top and carries unsigned counters in their own machine
/// representation. The common backend-boundary realizer therefore needs no JVM-style inline-call
/// provenance or Java loop shape.
pub const COUNTED_LOOPS: krusty::backend::counted_loops::CountedLoopPolicy =
    krusty::backend::counted_loops::CountedLoopPolicy {
        style: krusty::backend::counted_loops::CounterLoopStyle::PreTested,
        inlining: krusty::backend::counted_loops::HeaderInlining::None,
        until_steps: krusty::backend::counted_loops::UntilSteps::Counted,
    };

#[cfg(test)]
mod tests {
    use super::CodegenModule;

    #[test]
    fn dependency_support_object_stems_skip_source_collisions() {
        let mut module = CodegenModule::default();
        let first_module_stems = vec!["__krusty_dependency_support_0".to_string()];
        assert_eq!(
            module.source_object_stem(
                "__krusty_dependency_support_0".to_string(),
                &first_module_stems
            ),
            "__krusty_dependency_support_0"
        );

        assert_eq!(
            module.dependency_support_stem(&["Main".to_string()]),
            "__krusty_dependency_support_1"
        );
        assert_eq!(
            module.dependency_support_stem(&["Other".to_string()]),
            "__krusty_dependency_support_2"
        );
        assert_eq!(
            module.source_object_stem(
                "__krusty_dependency_support_2".to_string(),
                &["__krusty_dependency_support_2".to_string()]
            ),
            "__krusty_source_object_0"
        );
    }

    #[test]
    fn dependency_support_entries_link_across_native_support_units() {
        use krusty::backend::{
            instance_links::InstanceEntry, Backend, BackendModuleFacts, CheckedBackendClassifiers,
            CheckedIrFile, CheckedIrUnitKind, TestSupportUnit,
        };
        use krusty::diag::DiagSink;
        use krusty::fir::OriginStore;
        use krusty::ir::{
            Callee, DependencySupportEntry, IrConst, IrExpr, IrFile, IrFunction, IrStatic,
            IrStaticAccessor, IrStaticAccessors, IrStaticPhases,
        };
        use krusty::libraries::EmptySymbolSource;
        use krusty::plugins::registry::NativePlugins;
        use krusty::types::{Ty, Visibility};

        let module_facts =
            BackendModuleFacts::from_classifiers(std::iter::empty(), std::iter::empty())
                .expect("empty facts");
        let symbols = EmptySymbolSource;
        let plugins = NativePlugins::default();
        let origins = OriginStore::default();
        let stems = vec!["Support".to_owned()];

        let mut unit1_ir = IrFile::default();
        let init_val = unit1_ir.add_expr(IrExpr::Const(IrConst::Int(10)));
        unit1_ir.set_logical_type(init_val, Ty::Int);
        unit1_ir.statics.push(IrStatic {
            name: "counter".to_owned(),
            ty: Ty::Int,
            init: Some(init_val),
            is_var: true,
            is_const: false,
            is_lateinit: false,
            owner: None,
            visibility: Visibility::Public,
            erased_declared_ty: None,
            accessors: IrStaticAccessors {
                getter: IrStaticAccessor::Absent,
                setter: IrStaticAccessor::Absent,
            },
            line: 0,
            accessor_lines: Default::default(),
            source_order: u32::MAX,
            property_delegate: false,
            deferred: false,
            phase: IrStaticPhases::default(),
        });

        // The shape common lowering gives a library file initializer: a flag read, the flag set, then
        // the initializers.
        let unset = unit1_ir.add_expr(IrExpr::Const(IrConst::Boolean(false)));
        unit1_ir.set_logical_type(unset, Ty::Boolean);
        unit1_ir.statics.push(IrStatic {
            name: "fileInitialized".to_owned(),
            ty: Ty::Boolean,
            init: Some(unset),
            is_var: true,
            is_const: false,
            is_lateinit: false,
            owner: None,
            visibility: Visibility::Private,
            erased_declared_ty: None,
            accessors: IrStaticAccessors {
                getter: IrStaticAccessor::Absent,
                setter: IrStaticAccessor::Absent,
            },
            line: 0,
            accessor_lines: Default::default(),
            source_order: u32::MAX,
            property_delegate: false,
            deferred: false,
            phase: IrStaticPhases::default(),
        });
        let flag_read = unit1_ir.add_expr(IrExpr::GetStatic(1));
        unit1_ir.set_logical_type(flag_read, Ty::Boolean);
        let flag_return = unit1_ir.add_expr(IrExpr::Return(None));
        unit1_ir.set_logical_type(flag_return, Ty::Nothing);
        let flag_check = unit1_ir.add_expr(IrExpr::When {
            branches: vec![(Some(flag_read), flag_return)],
            origin: krusty::ir::IrWhenOrigin::Synthesized,
        });
        unit1_ir.set_logical_type(flag_check, Ty::Unit);
        let flag_true = unit1_ir.add_expr(IrExpr::Const(IrConst::Boolean(true)));
        unit1_ir.set_logical_type(flag_true, Ty::Boolean);
        let flag_mark = unit1_ir.add_expr(IrExpr::SetStatic {
            index: 1,
            value: flag_true,
        });
        unit1_ir.set_logical_type(flag_mark, Ty::Unit);

        let init_seed = unit1_ir.add_expr(IrExpr::Const(IrConst::Int(11)));
        unit1_ir.set_logical_type(init_seed, Ty::Int);
        let init_store = unit1_ir.add_expr(IrExpr::SetStatic {
            index: 0,
            value: init_seed,
        });
        unit1_ir.set_logical_type(init_store, Ty::Unit);
        let init_body = unit1_ir.add_expr(IrExpr::Block {
            stmts: vec![flag_check, flag_mark, init_store],
            value: None,
        });
        unit1_ir.callable_scopes.insert(init_body);
        unit1_ir.set_logical_type(init_body, Ty::Unit);
        let init_fn = unit1_ir.functions.len() as u32;
        unit1_ir.functions.push(IrFunction {
            name: "initializeFile".to_owned(),
            params: Vec::new(),
            ret: Ty::Unit,
            body: Some(init_body),
            is_static: true,
            dispatch_receiver: None,
            param_checks: Vec::new(),
        });
        unit1_ir.dependency_file_initializers.insert(init_fn);

        let read_expr = unit1_ir.add_expr(IrExpr::GetStatic(0));
        unit1_ir.set_logical_type(read_expr, Ty::Int);
        let read_ret = unit1_ir.add_expr(IrExpr::Return(Some(read_expr)));
        unit1_ir.checked_return_depths.insert(read_ret, 0);
        unit1_ir.set_logical_type(read_ret, Ty::Nothing);
        let read_body = unit1_ir.add_expr(IrExpr::Block {
            stmts: vec![read_ret],
            value: None,
        });
        unit1_ir.callable_scopes.insert(read_body);
        unit1_ir.set_logical_type(read_body, Ty::Unit);
        let read_fn = unit1_ir.functions.len() as u32;
        unit1_ir.functions.push(IrFunction {
            name: "readStaticcounter".to_owned(),
            params: Vec::new(),
            ret: Ty::Int,
            body: Some(read_body),
            is_static: true,
            dispatch_receiver: None,
            param_checks: Vec::new(),
        });

        let arg = unit1_ir.add_expr(IrExpr::GetValue(0));
        unit1_ir.set_logical_type(arg, Ty::Int);
        let set_expr = unit1_ir.add_expr(IrExpr::SetStatic {
            index: 0,
            value: arg,
        });
        unit1_ir.set_logical_type(set_expr, Ty::Unit);
        let write_body = unit1_ir.add_expr(IrExpr::Block {
            stmts: vec![set_expr],
            value: None,
        });
        unit1_ir.callable_scopes.insert(write_body);
        unit1_ir.set_logical_type(write_body, Ty::Unit);
        let write_fn = unit1_ir.functions.len() as u32;
        unit1_ir.functions.push(IrFunction {
            name: "writeStaticcounter".to_owned(),
            params: vec![Ty::Int],
            ret: Ty::Unit,
            body: Some(write_body),
            is_static: true,
            dispatch_receiver: None,
            param_checks: vec![None],
        });

        let exports = vec![
            (
                InstanceEntry::DependencySupport(DependencySupportEntry::FileInitializer {
                    module: "demo".into(),
                    file: 0,
                }),
                init_fn,
            ),
            (
                InstanceEntry::DependencySupport(DependencySupportEntry::StaticRead {
                    module: "demo".into(),
                    file: 0,
                    slot: 1,
                }),
                read_fn,
            ),
            (
                InstanceEntry::DependencySupport(DependencySupportEntry::StaticWrite {
                    module: "demo".into(),
                    file: 0,
                    slot: 1,
                }),
                write_fn,
            ),
        ];

        let mut unit2_ir = IrFile::default();
        let call_init = unit2_ir.add_expr(IrExpr::Call {
            callee: Box::new(Callee::DependencySupportEntry {
                entry: DependencySupportEntry::FileInitializer {
                    module: "demo".into(),
                    file: 0,
                },
                params: Vec::new(),
                ret: Ty::Unit,
            }),
            dispatch_receiver: None,
            args: Vec::new(),
        });
        unit2_ir.set_logical_type(call_init, Ty::Unit);
        let val = unit2_ir.add_expr(IrExpr::Const(IrConst::Int(42)));
        unit2_ir.set_logical_type(val, Ty::Int);
        let call_write = unit2_ir.add_expr(IrExpr::Call {
            callee: Box::new(Callee::DependencySupportEntry {
                entry: DependencySupportEntry::StaticWrite {
                    module: "demo".into(),
                    file: 0,
                    slot: 1,
                },
                params: vec![Ty::Int],
                ret: Ty::Unit,
            }),
            dispatch_receiver: None,
            args: vec![val],
        });
        unit2_ir.set_logical_type(call_write, Ty::Unit);
        let call_read = unit2_ir.add_expr(IrExpr::Call {
            callee: Box::new(Callee::DependencySupportEntry {
                entry: DependencySupportEntry::StaticRead {
                    module: "demo".into(),
                    file: 0,
                    slot: 1,
                },
                params: Vec::new(),
                ret: Ty::Int,
            }),
            dispatch_receiver: None,
            args: Vec::new(),
        });
        unit2_ir.set_logical_type(call_read, Ty::Int);
        let consumer_ret = unit2_ir.add_expr(IrExpr::Return(Some(call_read)));
        unit2_ir.checked_return_depths.insert(consumer_ret, 0);
        unit2_ir.set_logical_type(consumer_ret, Ty::Nothing);
        let consumer_body = unit2_ir.add_expr(IrExpr::Block {
            stmts: vec![call_init, call_write, consumer_ret],
            value: None,
        });
        unit2_ir.callable_scopes.insert(consumer_body);
        unit2_ir.set_logical_type(consumer_body, Ty::Unit);
        unit2_ir.functions.push(IrFunction {
            name: "consume".to_owned(),
            params: Vec::new(),
            ret: Ty::Int,
            body: Some(consumer_body),
            is_static: true,
            dispatch_receiver: None,
            param_checks: Vec::new(),
        });

        let unit1 = CheckedIrFile::dependency_support_for_test(
            unit1_ir,
            CheckedIrUnitKind::DependencySupport,
            CheckedBackendClassifiers::new(&module_facts, &symbols),
            exports,
            TestSupportUnit {
                native_plugins: &plugins,
                module_name: "demo$klib_body$0$0",
                stems: &stems,
                origins: &origins,
            },
        );
        let unit2 = CheckedIrFile::dependency_support_for_test(
            unit2_ir,
            CheckedIrUnitKind::DependencySupport,
            CheckedBackendClassifiers::new(&module_facts, &symbols),
            Vec::new(),
            TestSupportUnit {
                native_plugins: &plugins,
                module_name: "demo$klib_body$0$1",
                stems: &stems,
                origins: &origins,
            },
        );

        let target = crate::NativeTarget::new(crate::Arch::Aarch64, crate::Os::Linux);
        let backend = super::CraneliftBackend::new(target).verified();
        let mut state = Default::default();
        let mut diags = DiagSink::new();
        let unit1_artifacts = backend.lower_ir_file(unit1, &mut state, &mut diags);
        assert!(diags.diags.is_empty(), "{:?}", diags.diags);
        assert!(unit1_artifacts.iter().any(|(name, _)| name.ends_with(".o")));
        let unit2_artifacts = backend.lower_ir_file(unit2, &mut state, &mut diags);
        assert!(diags.diags.is_empty(), "{:?}", diags.diags);
        assert!(unit2_artifacts.iter().any(|(name, _)| name.ends_with(".o")));
        backend.check_module(&state, &mut diags);
        assert!(diags.diags.is_empty(), "{:?}", diags.diags);
    }
}
