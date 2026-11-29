//! Common IR to Cranelift IR, one Kotlin file at a time.
//!
//! The shape mirrors what the retired C emitter did, minus the text: a `statement` walk for the
//! constructs that only sequence (blocks, locals, `return`), and an `expression` walk that yields a
//! Cranelift `Value`. Every runtime boundary is a call to a symbol the prebuilt runtime defines, by
//! the same names `super::super::intrinsics` maps Kotlin declarations onto — the mapping did not
//! change when the emitter did, because the symbols are the runtime's, not the emitter's.
//!
//! Kotlin scalars map onto Cranelift types by width: `Boolean`/`Byte` → `i8`, `Short`/`Char` →
//! `i16`, `Int` → `i32`, `Long` → `i64`, `Float`/`Double` → `f32`/`f64`. Every reference —
//! including a boxed `Int?` — is an `i64` pointer, exactly the `KRef` the runtime traces.

use krusty::fx_hash::HashMap;

mod arithmetic;
mod arrays;
mod boxed;
mod c_abi;
mod calls;
mod carrier;
mod classes_literal;
mod classifier_shapes;
mod compiler_intrinsics;
mod declared_capabilities;
mod dispatch;
mod entry;
mod enums;
mod exceptions;
mod expression_types;
mod frame_objects;
mod intrinsic_operations;
use arithmetic::scalar_bound;
use carrier::{box_suffix, machine_carrier, scalar_suffix, Carrier};
use declared_capabilities::{
    declares_its_own_comparable, implemented_collections, implemented_dependencies,
    overrides_a_throwable_accessor,
};
mod atomic_accesses;
mod functions;
mod implementor_dispatch;
mod imported_functions;
mod interface_descriptors;
mod interface_records;
pub(super) use imported_functions::ImportedAbis;
mod lists;
pub(super) use classifier_shapes::represents_dependency_classifier;
pub(super) use lists::realizes_dependency_getter;
mod local_delegates;
mod maps;
mod module_abi;
mod object_entries;
mod objects;
mod ranges;
mod references;
mod reified_templates;
mod representation;
mod scope;
mod statics;
mod strings;
mod type_checks;
mod type_of;
mod unsigned;

use cranelift_codegen::ir::condcodes::{FloatCC, IntCC};
use cranelift_codegen::ir::MemFlagsData;
use cranelift_codegen::ir::{
    types, Block, BlockArg, InstBuilder, Signature, StackSlotData, StackSlotKind, TrapCode,
};
use cranelift_codegen::ir::{FuncRef, Inst, Type, Value};
use cranelift_codegen::isa::CallConv;
use cranelift_codegen::settings::{self, Configurable};
use cranelift_frontend::{FunctionBuilder, FunctionBuilderContext, Variable};
use cranelift_module::{DataDescription, DataId, FuncId, Linkage, Module};
use cranelift_object::{ObjectBuilder, ObjectModule};

use krusty::ir::{
    Callee, ClassId, FunId, IrBinOp, IrCheckedOperation, IrConst, IrExpr, IrFile, IrIntrinsic,
    IrLocalPropertyLayout, IrStatic, IrTypeOp, MainEntryParameters,
};
use krusty::types::{Ty, TypeName};

use super::super::classes::{self as model, AnyMember, ClassModel, Slot};
use super::super::laid_out_classes::{
    LaidOutClass, LaidOutClasses, ObjectFunction, ValueBoxEntries,
};
use super::super::symbols::Symbols;
use super::{Entry, BOX_RESULT_FRAME, PROGRAM_ENTRY};
use crate::NativeTarget;

/// A construct the lowering declined, and the checked node it was declined at.
///
/// The phrase is presentation; the node is identity. The innermost expression or statement a
/// decline leaves through records its common-IR origin, and an outer one never replaces it, so the
/// diagnostic lands on the node that could not be lowered rather than on whatever encloses it.
#[derive(Debug)]
pub struct Unsupported {
    construct: String,
    origin: Option<krusty::fir::OriginId>,
}

impl Unsupported {
    /// The construct, phrased for a diagnostic.
    pub fn construct(&self) -> &str {
        &self.construct
    }

    /// The checked origin of the node the construct was declined at, when one recorded it.
    pub fn origin(&self) -> Option<krusty::fir::OriginId> {
        self.origin
    }

    /// Attribute this decline to `origin` unless a more deeply nested node already claimed it.
    fn at(mut self, origin: Option<krusty::fir::OriginId>) -> Self {
        if self.origin.is_none() {
            self.origin = origin;
        }
        self
    }
}

impl From<String> for Unsupported {
    fn from(construct: String) -> Self {
        Self {
            construct,
            origin: None,
        }
    }
}

impl From<&str> for Unsupported {
    fn from(construct: &str) -> Self {
        construct.to_string().into()
    }
}

impl std::fmt::Display for Unsupported {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.construct)
    }
}

/// `format!` for a decline: the phrase of an [`Unsupported`] with no origin yet.
macro_rules! declined {
    ($($argument:tt)*) => {
        $crate::codegen::lower::Unsupported::from(format!($($argument)*))
    };
}
pub(crate) use declined;

/// One lowered Kotlin file.
pub struct Lowered {
    /// A relocatable ELF object.
    pub object: Vec<u8>,
    /// Whether this file declared `main` and therefore defines [`PROGRAM_ENTRY`].
    pub defines_entry: bool,
    /// This file's contribution to the module's C header, in source order.
    pub abi: Vec<super::super::c_abi::Record>,
    /// What a later file of the module extending a class of this one reads of it.
    pub laid_out: Vec<(TypeName, LaidOutClass)>,
    /// Actual externally linkable descriptor definitions, signed by their producer class records.
    pub class_descriptors: Vec<(krusty::backend::KlibClassIdentity, String)>,
    /// The box and unbox entry points this object defines for its exported value classes, by
    /// the class's exact KLIB identity: how another source module boxes one.
    pub value_boxes: Vec<(krusty::backend::KlibClassIdentity, ValueBoxEntries)>,
}

/// Build the ISA for `target`. Non-PIC, because the output is a static executable at a fixed
/// address linked by krusty's own linker; the verifier stays on while the lowering is young.
/// Flags for a load or store through a reference the program already holds: aligned by
/// construction, and non-trapping because null receivers are checked before any access.
fn trusted() -> MemFlagsData {
    MemFlagsData::trusted()
}

fn isa_for(
    target: NativeTarget,
    verify: bool,
) -> Result<cranelift_codegen::isa::OwnedTargetIsa, Unsupported> {
    let triple: target_lexicon::Triple = target
        .triple()
        .parse()
        .map_err(|error| format!("target triple `{}` ({error})", target.triple()))?;
    let mut flags = settings::builder();
    for (name, value) in [
        ("is_pic", "false"),
        ("opt_level", "none"),
        ("enable_verifier", if verify { "true" } else { "false" }),
        ("use_colocated_libcalls", "false"),
    ] {
        flags
            .set(name, value)
            .map_err(|error| format!("Cranelift setting {name}={value} ({error})"))?;
    }
    cranelift_codegen::isa::lookup(triple)
        .map_err(|error| format!("target {target} ({error})"))?
        .finish(settings::Flags::new(flags))
        .map_err(|error| declined!("target {target} ({error})"))
}

/// What the generator is given beyond the file: the pieces a native IR pass prepared for it.
///
/// One struct rather than a growing parameter list, and BORROWED rather than owned, because the
/// pass that made them owns them for the whole lowering.
pub struct FileInput<'a> {
    #[cfg(feature = "test-support")]
    pub driver_entries: &'a [super::DriverEntry],
    pub ir: &'a IrFile,
    /// Provider-normalized facts for classifiers whose representation this file needs.
    pub classifiers: &'a dyn krusty::backend::BackendClassifierSource,
    /// Provider-normalized facts for exactly the dependency identities this checked file names.
    pub callables: &'a krusty::backend::CheckedBackendCallables,
    /// Every symbol the prebuilt runtime defines, which the program's own names must avoid. Read
    /// once per build by the backend rather than once per file.
    pub runtime_symbols: &'a krusty::fx_hash::HashSet<String>,
    /// C export symbols already claimed by earlier files in this module.
    pub abi_symbols: &'a mut krusty::fx_hash::HashSet<String>,
    /// The ABI every external function was first imported with, by any file in this emission.
    pub imported_abis: &'a mut ImportedAbis,
    /// This file's identity in the module. Its initializer is exported under it.
    pub source: krusty::fir::SourceFileId,
    /// The exact source module this file belongs to. Module-local callable and initializer symbols
    /// include it because stable callable/source ids restart for every independently analyzed
    /// module in one emission session.
    pub module_name: &'a str,
    /// Support units expose only their exact dependency exports; their internal functions are
    /// object-local and never enter the source module's C ABI.
    pub unit_kind: krusty::backend::CheckedIrUnitKind,
    /// Stable dependency symbols this file must export, keyed by its common-IR callable identity.
    pub dependency_exports: &'a HashMap<FunId, super::DependencyExportDefinition>,
    /// The KLIB identities this file publishes, among them those of its interface members.
    pub dependency_signatures: &'a krusty::backend::DependencyExportSignatures,
    /// Stable dependency exports already published by preceding source modules, keyed by the exact
    /// KLIB identity the dependency provider attaches to `Callee::External`.
    pub dependency_symbols:
        &'a HashMap<krusty::backend::KlibDependencyCallable, super::DependencyExport>,
    /// The exported entry answering each object instance and enum constant another file
    /// realizes.
    pub dependency_instances: &'a HashMap<krusty::backend::instance_links::InstanceEntry, String>,
    /// The interface member numbers beyond the module's own, shared by every file in the source
    /// module: installed interfaces' members and the dependency members its files call.
    pub dependency_interface_numbers: &'a mut ModuleInterfaceNumbers,
    /// Dependency interface members a library default implements without a lowered body, with
    /// the reason; shared by the whole emission session.
    pub unimplementable_interface_members: &'a mut HashMap<Vec<u8>, String>,
    /// What the files lowered so far declare, which a file lowered later reads beside its own: a
    /// dependency body emitted for the program calls through a type the program puts a class of
    /// its own behind exactly as the program itself would.
    pub program_declarations: &'a mut ProgramDeclarations,
    /// The accessors synthesized for each reference to a dependency property, by site; see
    /// [`crate::dependency_references`].
    pub dependency_properties:
        &'a krusty::fx_hash::HashMap<u32, super::super::dependency_references::DependencyProperty>,
    /// Which classifiers are value classes, and how this target carries each occurrence of one;
    /// see [`krusty::backend::value_classes`].
    pub value_classes: &'a krusty::backend::value_classes::ValueClassInventory,
    /// The dispatch numbering of the module's named classes, shared by every file.
    pub slot_plan: &'a krusty::backend::class_tables::module_slots::ModuleSlotPlan,
    /// The module's classifier facts, which every file reads alike.
    pub module_facts: &'a krusty::backend::BackendModuleFacts,
    /// The classes earlier files of the source module laid out, which a class of this file may
    /// extend.
    pub laid_out: &'a LaidOutClasses,
}

/// The capabilities the files of one program made unsafe for the runtime's own tables, kept across
/// every file lowered: see [`declares_its_own_comparable`] and [`implemented_dependencies`].
#[derive(Default)]
pub struct ProgramDeclarations {
    declares_its_own_comparable: bool,
    implemented_dependencies: krusty::fx_hash::HashSet<krusty::types::TypeName>,
}

/// Whether the runtime answers for its own objects of `owner`, which is the one table type checks
/// and class markers read, or `owner` is the enum base whose order the runtime owns. A program
/// object standing behind such a type has no answer in the runtime, so a call through it
/// dispatches to the object whichever unit declares its class.
fn is_runtime_provided_interface(owner: krusty::types::TypeName) -> bool {
    classifier_shapes::runtime_interface_descriptor(owner).is_some()
        || super::super::intrinsics::is_comparable_supertype(owner)
}

impl ProgramDeclarations {
    /// Take in, before any file is lowered, the runtime-provided interfaces (the one table of
    /// `classifier_shapes::runtime_interface_descriptor`) a source file of the program implements:
    /// a dependency body calling through one must reach the program's objects by dispatch, where
    /// the runtime's own answer covers only the objects it makes.
    pub(super) fn absorb_comparable(&mut self, ir: &IrFile) {
        self.declares_its_own_comparable |= declares_its_own_comparable(ir);
        self.implemented_dependencies.extend(
            implemented_dependencies(ir, |_| false)
                .into_iter()
                .filter(|&owner| is_runtime_provided_interface(owner)),
        );
    }

    /// Take in what a file of the program's own source declares. Only source files count: a
    /// library class a support unit lays out answers through its own table, whichever type
    /// reaches it.
    fn absorb(&mut self, ir: &IrFile, laid_out: impl Fn(krusty::types::TypeName) -> bool) {
        self.declares_its_own_comparable |= declares_its_own_comparable(ir);
        // Only the runtime-provided interfaces are program-wide, as in `absorb_comparable`: any
        // other interface a source unit implements stays a fact of that unit, and a file that
        // implements none of its own reaches that unit's classes through the runtime's tables.
        self.implemented_dependencies.extend(
            implemented_dependencies(ir, laid_out)
                .into_iter()
                .filter(|&owner| is_runtime_provided_interface(owner)),
        );
    }
}

pub fn lower_file(
    input: FileInput<'_>,
    target: NativeTarget,
    stem: &str,
    entry: Option<Entry>,
    verify: bool,
) -> Result<Lowered, Unsupported> {
    let FileInput {
        #[cfg(feature = "test-support")]
        driver_entries,
        ir,
        classifiers,
        callables,
        dependency_properties,
        runtime_symbols,
        abi_symbols,
        imported_abis,
        source,
        module_name,
        unit_kind,
        dependency_exports,
        dependency_signatures,
        dependency_symbols,
        dependency_instances,
        dependency_interface_numbers,
        unimplementable_interface_members,
        program_declarations,
        value_classes,
        slot_plan,
        module_facts,
        laid_out,
    } = input;
    if unit_kind == krusty::backend::CheckedIrUnitKind::Source {
        program_declarations.absorb(ir, |owner| laid_out.get(owner).is_some());
    }
    let class_model = model::build(
        ir,
        value_classes,
        slot_plan,
        &mut dependency_interface_numbers.extended,
        laid_out,
    )?;
    let extended = extended_elsewhere(
        ir,
        unit_kind,
        module_facts,
        classifiers,
        dependency_signatures,
    )?;
    let exported = module_abi::exported_classes(&class_model, &extended);
    // Another file calls a default-argument entry by the one symbol its identity names.
    if let Some(declaration) = ir.default_entries.keys().find(|&&declaration| {
        krusty::backend::default_arguments::published_identities(ir, declaration).len() > 1
    }) {
        let name = &ir.functions[*declaration as usize].name;
        return Err(declined!(
            "a default-argument entry of `{name}` under two identities"
        ));
    }

    let isa = isa_for(target, verify)?;
    let builder = ObjectBuilder::new(
        isa,
        format!("{stem}.o"),
        cranelift_module::default_libcall_names(),
    )
    .map_err(|error| format!("object builder ({error})"))?;
    let mut module = ObjectModule::new(builder);

    let inert_singleton_bindings = krusty::backend::inert_staged_singleton_bindings(
        ir,
        |expression| {
            callables
                .singleton_dispatch(expression)
                .map(|dispatch| dispatch.classifier)
        },
        |target, classifier| {
            let Some(export) = callables
                .callable(target)
                .and_then(|callable| callable.dependency_callable.as_ref())
                .and_then(|identity| dependency_symbols.get(identity))
            else {
                return false;
            };
            export.singleton_member_receiver.is_some_and(|effect| {
                effect.classifier() == classifier && !effect.evaluate_source()
            }) || export.singleton_extension_receiver.is_some_and(|effect| {
                effect.semantic_type() == Ty::obj_name(classifier) && !effect.evaluate_source()
            })
        },
    );

    let mut lowering = FileLowering {
        ir,
        source,
        classifiers,
        callables,
        inert_singleton_bindings,
        values: value_classes,
        slot_plan,
        module_facts,
        laid_out,
        extended,
        exported,
        class_descriptors: Vec::new(),
        value_boxes: Vec::new(),
        extension_entries: HashMap::default(),
        extension_tables: HashMap::default(),
        published_dependency_bridges: HashMap::default(),
        module: &mut module,
        runtime_symbols,
        symbols: super::super::symbols::symbols(ir, module_name, source, runtime_symbols.clone()),
        model: class_model,
        functions: Vec::new(),
        imports: imported_functions::ImportedFunctions::new(imported_abis),
        data_imports: HashMap::default(),
        type_of_objects: HashMap::default(),
        dependency_interface_descriptors: HashMap::default(),
        static_classes: HashMap::default(),
        comdat_objects: Vec::new(),
        strings: HashMap::default(),
        string_objects: HashMap::default(),
        classes: Vec::new(),
        accessors: HashMap::default(),
        dependency_bridges: 0,
        statics: Vec::new(),
        lambdas: HashMap::default(),
        local_delegate_helpers: HashMap::default(),
        reference_identities: HashMap::default(),
        holders: HashMap::default(),
        references: HashMap::default(),
        dependency_properties,
        dependency_property_skips: HashMap::default(),
        implemented_collections: implemented_collections(ir, classifiers),
        overrides_a_throwable_accessor: overrides_a_throwable_accessor(ir),
        // Filled once the class model can be consulted: which classes are walkable is which ones
        // a thunk could be emitted for, and only the model knows that.
        unwalkable_collections: krusty::fx_hash::HashSet::default(),
        walkable_classes: krusty::fx_hash::HashMap::default(),
        declares_its_own_comparable: declares_its_own_comparable(ir)
            || program_declarations.declares_its_own_comparable,
        implemented_dependencies: {
            let mut own = implemented_dependencies(ir, |owner| laid_out.get(owner).is_some());
            own.extend(
                program_declarations
                    .implemented_dependencies
                    .iter()
                    .copied(),
            );
            own
        },
        module_name,
        unit_kind,
        dependency_signatures,
        dependency_symbols,
        dependency_interface_calls: Vec::new(),
        dependency_interface_numbers,
        unimplementable_interface_members,
        dependency_instances,
    };
    // Before anything reads a shape: the walking members a class answers for decide both which
    // receivers have a runtime-walkable representation and which shapes still decline; both are read while
    // bodies are lowered.
    lowering.resolve_walkable_classes();
    lowering.declare_functions()?;
    lowering.declare_classes()?;
    lowering.declare_statics()?;
    lowering.declare_lambdas()?;
    lowering.declare_local_delegate_helpers()?;
    // Constructors are bodies too, so property-reference artifacts must exist before classes are
    // defined: a class initializer may itself contain `C::property`.
    lowering.declare_property_references()?;
    lowering.declare_local_property_references()?;
    lowering.define_local_delegate_helpers()?;
    lowering.define_classes()?;
    let statics_init = lowering.define_statics_init()?;
    let file_init_linkage = match unit_kind {
        krusty::backend::CheckedIrUnitKind::Source => Linkage::Hidden,
        krusty::backend::CheckedIrUnitKind::DependencySupport => Linkage::Local,
    };
    let file_init = lowering.define_file_init(source, statics_init, file_init_linkage)?;
    let selected = match unit_kind {
        krusty::backend::CheckedIrUnitKind::Source => entry.and_then(|entry| entry.selected(ir)),
        krusty::backend::CheckedIrUnitKind::DependencySupport => None,
    };
    for index in 0..ir.functions.len() {
        lowering.define_function(index)?;
        if let Some(((_, parameters), entry)) = selected
            .filter(|(function, _)| *function == index as u32)
            .zip(entry)
        {
            lowering.define_program_entry(
                index,
                entry,
                file_init,
                statics_init.is_some(),
                parameters == MainEntryParameters::Arguments,
            )?;
        }
    }
    lowering.define_property_entry_points(file_init)?;
    lowering.define_value_box_entry_points()?;
    lowering.define_extension_entries(file_init)?;
    let defines_entry = selected.is_some();
    let abi = match unit_kind {
        krusty::backend::CheckedIrUnitKind::Source => {
            super::super::c_abi::file_records(ir, abi_symbols)
        }
        krusty::backend::CheckedIrUnitKind::DependencySupport => Vec::new(),
    };
    #[cfg(feature = "test-support")]
    let abi = if unit_kind == krusty::backend::CheckedIrUnitKind::Source {
        let mut abi = abi;
        abi.extend(lowering.driver_records(driver_entries, abi_symbols)?);
        abi
    } else {
        abi
    };
    lowering.define_c_exports(file_init, &abi)?;
    lowering.define_dependency_exports(file_init, dependency_exports)?;
    lowering.define_interface_identities()?;

    let records = lowering.laid_out_records()?;
    let class_descriptors = std::mem::take(&mut lowering.class_descriptors);
    let value_boxes = std::mem::take(&mut lowering.value_boxes);
    let comdat_objects = std::mem::take(&mut lowering.comdat_objects);
    let mut product = module.finish();
    for data in comdat_objects {
        use cranelift_object::object::write::{Comdat, SymbolSection};
        let symbol = product.data_symbol(data);
        let SymbolSection::Section(section) = product.object.symbol(symbol).section else {
            return Err("a program-wide static object without its own section".into());
        };
        product.object.add_comdat(Comdat {
            kind: cranelift_object::object::ComdatKind::Any,
            symbol,
            sections: vec![section],
        });
    }
    let object = product
        .emit()
        .map_err(|error| format!("object emission ({error})"))?;
    Ok(Lowered {
        object,
        defines_entry,
        abi,
        laid_out: records,
        class_descriptors,
        value_boxes,
    })
}

/// The classes of `ir` another file of the module extends, with their superclasses in this file:
/// what a later file's subclass names by symbol, so their objects define those symbols for the
/// link to find. Of a support unit's classes, the dependency classes the module plan numbers are
/// the ones a source file extends: through a named class, or through the local class of an inline
/// template a call expands there.
fn extended_elsewhere(
    ir: &IrFile,
    unit_kind: krusty::backend::CheckedIrUnitKind,
    module_facts: &krusty::backend::BackendModuleFacts,
    classifiers: &dyn krusty::backend::BackendClassifierSource,
    signatures: &krusty::backend::DependencyExportSignatures,
) -> Result<krusty::fx_hash::HashSet<krusty::ir::ClassId>, Unsupported> {
    let mut extended = krusty::fx_hash::HashSet::default();
    let classes = module_facts.classes();
    let support = unit_kind != krusty::backend::CheckedIrUnitKind::Source;
    for (id, class) in ir.classes.iter().enumerate() {
        if class.is_interface || krusty::backend::is_declared_in_executable_code(ir, id as u32) {
            continue;
        }
        // A local class of a later file, which no header names, may extend any class open to
        // extension, so every such class is laid out for one.
        if (class.is_open || class.is_abstract)
            && !class.is_local_class
            && !class.is_anonymous_object
        {
            extended.insert(id as krusty::ir::ClassId);
        }
        if support && !classes.is_dependency_class(class.fq_name) {
            continue;
        }
        if classes
            .subclasses_of(class.fq_name)
            .any(|subclass| ir.class_id_by_name(subclass).is_none())
            || (support && classes.is_inline_template_superclass(class.fq_name))
        {
            extended.insert(id as krusty::ir::ClassId);
        }
        // A public open source classifier can be subclassed by a later KLIB consumer. Its
        // physical layout and constructor/activation entries therefore need a provider-owned
        // linkable record even when this source module has no local subclass.
        let source_identity = match classifiers
            .classifier(class.fq_name)
            .filter(|fact| !support && fact.source && fact.is_extensible)
        {
            Some(fact) => super::super::laid_out_classes::producer_class_identity(
                unit_kind,
                signatures.classifier(id as krusty::ir::ClassId),
                fact.klib_identity.as_ref(),
            )?,
            None => None,
        };
        if source_identity.is_some() {
            extended.insert(id as krusty::ir::ClassId);
        }
    }
    Ok(extended)
}

struct FileLowering<'a> {
    ir: &'a IrFile,
    /// The global symbols the linked runtime defines.
    runtime_symbols: &'a krusty::fx_hash::HashSet<String>,
    /// This file's stable module identity, used to distinguish a declaration copied into the
    /// module-reference table from one that is genuinely owned by another file.
    source: krusty::fir::SourceFileId,
    classifiers: &'a dyn krusty::backend::BackendClassifierSource,
    callables: &'a krusty::backend::CheckedBackendCallables,
    /// Staged bound singleton accesses proven inert by the exact checked call and export effect.
    inert_singleton_bindings: krusty::fx_hash::HashSet<krusty::ir::ExprId>,
    /// Which classifiers are value classes, and which occurrences travel unboxed.
    values: &'a krusty::backend::value_classes::ValueClassInventory,
    /// The module's dispatch numbering, which a call through a class of another file reads.
    slot_plan: &'a krusty::backend::class_tables::module_slots::ModuleSlotPlan,
    /// The module's classifier facts, which say what every file, not only this one, declares.
    module_facts: &'a krusty::backend::BackendModuleFacts,
    /// The classes earlier files of the source module laid out.
    laid_out: &'a LaidOutClasses,
    class_descriptors: Vec<(krusty::backend::KlibClassIdentity, String)>,
    value_boxes: Vec<(krusty::backend::KlibClassIdentity, ValueBoxEntries)>,
    /// The classes of this file another file of the module extends.
    extended: krusty::fx_hash::HashSet<krusty::ir::ClassId>,
    /// The classes of `extended` and their superclasses here, whose table entries another file
    /// links by symbol.
    exported: krusty::fx_hash::HashSet<krusty::ir::ClassId>,
    /// The entry points a later file's subclass of each class in `extended` calls.
    extension_entries: HashMap<krusty::ir::ClassId, module_abi::ExtensionEntries>,
    /// What the vtable and interface table of each class in `extended` hold.
    extension_tables: HashMap<krusty::ir::ClassId, (Vec<FuncId>, Vec<FuncId>)>,
    /// Linkable Native bridge bodies recorded by exact dependency-interface member identity.
    published_dependency_bridges: HashMap<(krusty::ir::ClassId, Vec<u8>), ObjectFunction>,
    module: &'a mut ObjectModule,
    /// Symbols of this file's classes and functions.
    symbols: Symbols,
    /// Layouts and vtables of this file's classes.
    model: ClassModel,
    /// Declared Cranelift function per IR function index; `None` for an abstract method.
    functions: Vec<Option<FuncId>>,
    /// Runtime and external functions this file imports, keyed by symbol and exact Native ABI.
    imports: imported_functions::ImportedFunctions<'a>,
    /// Runtime data this file imports (the built-in type descriptors), by symbol.
    data_imports: HashMap<String, DataId>,
    /// The static `KType` object of each distinct type a `typeOf` in this file names.
    type_of_objects: HashMap<Ty, DataId>,
    dependency_interface_descriptors: HashMap<krusty::backend::KlibClassIdentity, DataId>,
    /// The static `KClass` of each descriptor a `typeOf` classifier names.
    static_classes: HashMap<DataId, DataId>,
    /// The program-wide static objects this file emits, each the COMDAT group of its own section.
    comdat_objects: Vec<DataId>,
    /// String literal data, deduplicated by content.
    strings: HashMap<Vec<u8>, DataId>,
    /// The interned string OBJECT for each distinct literal text — one slot per text, filled on
    /// first use. Kotlin promises equal literals are the same object, so the text's bytes being
    /// shared (above) is not enough: the string built from them has to be shared too.
    string_objects: HashMap<Vec<u8>, DataId>,
    /// Per-class emitted items, parallel to `ir.classes`.
    classes: Vec<objects::ClassItems>,
    /// Synthesized field accessors the vtables reference, by slot.
    accessors: HashMap<Slot, FuncId>,
    /// How many bridges of dependency interface members this file has defined, which names the
    /// next one.
    dependency_bridges: usize,
    /// The global slot of each top-level property, parallel to `ir.statics`.
    statics: Vec<DataId>,
    /// The emitted pieces of each lambda, by the expression that creates it.
    lambdas: HashMap<u32, functions::LambdaItems>,
    /// Native-local accessor helper per checked local-delegate plan and accessor side.
    local_delegate_helpers: HashMap<(u32, bool), FuncId>,
    /// The holder type for a captured `var` of each carrier, by the carrier's spelling.
    holders: HashMap<String, DataId>,
    /// The emitted pieces of each property reference, by the expression that creates it.
    references: HashMap<u32, references::ReferenceSite>,
    /// One marker per (referenced declaration, bound-ness) this file mentions.
    reference_identities: HashMap<functions::ReferenceIdentity, DataId>,
    /// The runtime-known types this file puts a class of its OWN behind, by resolved identity.
    ///
    /// A receiver typed by one of these may be an object of the program's rather than one the
    /// runtime made, and the tables that answer a dependency member answer only for the runtime's.
    implemented_dependencies: krusty::fx_hash::HashSet<krusty::types::TypeName>,
    /// The collection SHAPES this file declares a class of its own behind.
    ///
    /// A receiver typed by one of those goes to the runtime's own dispatch, which knows only the
    /// collections this runtime MAKES — a range and a list. An object of the program's own behind
    /// that type would have its vtable read for an entry it does not have, so a receiver of a
    /// shape listed here declines by name instead of being answered wrongly. A receiver of any
    /// OTHER shape is answered as usual; see [`implemented_collections`].
    implemented_collections: krusty::fx_hash::HashSet<super::super::intrinsics::CollectionShape>,
    /// Accessors synthesized for each dependency-property reference, keyed by expression site.
    dependency_properties:
        &'a krusty::fx_hash::HashMap<u32, super::super::dependency_references::DependencyProperty>,
    /// Why a dependency-property reference was left without an object, keyed by expression site.
    dependency_property_skips: HashMap<u32, String>,
    /// Whether this file redeclares `Throwable.message` or `Throwable.cause`; see
    /// [`overrides_a_throwable_accessor`].
    overrides_a_throwable_accessor: bool,
    /// The classes of THIS FILE the runtime can walk, by their runtime collection shape.
    ///
    /// A class implementing `kotlin.collections.Iterable` or `Iterator` records where its own
    /// `iterator`/`hasNext`/`next` sit in its descriptor (`objects::WalkSlots`), which is what
    /// lets the runtime's walking entry points reach an object it did not make. This says which
    /// class that is, so a receiver typed by the class rather than by the interface plays the
    /// shape too, so its iteration-protocol members use the same descriptor dispatch as a list.
    walkable_classes: krusty::fx_hash::HashMap<
        krusty::types::TypeName,
        super::super::intrinsics::CollectionShape,
    >,
    /// The shapes among those that the runtime cannot walk an object of this file's behind; see
    /// [`unwalkable_collections`].
    unwalkable_collections: krusty::fx_hash::HashSet<super::super::intrinsics::CollectionShape>,
    /// Whether this file declares a class an object of which could stand behind a `Comparable<T>`;
    /// see [`declares_its_own_comparable`].
    declares_its_own_comparable: bool,
    /// Exact source-module identity used only for collision-free target symbol realization.
    module_name: &'a str,
    unit_kind: krusty::backend::CheckedIrUnitKind,
    /// The KLIB identities this file publishes: what its interface members are named by in the
    /// modules that implement them.
    dependency_signatures: &'a krusty::backend::DependencyExportSignatures,
    /// Exact declaration-identity join to code and retained ABI facts emitted for preceding source
    /// modules.
    dependency_symbols:
        &'a HashMap<krusty::backend::KlibDependencyCallable, super::DependencyExport>,
    /// Dependency interface members this file calls, numbered after the module's own interfaces.
    /// The identity bytes are what a dependent implementation records itself under.
    dependency_interface_calls: Vec<(u32, Vec<u8>)>,
    /// Module-wide numbers for imported interface identities and installed interfaces' members.
    /// The local vector above is only this file's emitted identity records; the shared numbering
    /// prevents a second file from reusing one stub number for another member.
    dependency_interface_numbers: &'a mut ModuleInterfaceNumbers,
    /// See [`FileInput::unimplementable_interface_members`].
    unimplementable_interface_members: &'a mut krusty::fx_hash::HashMap<Vec<u8>, String>,
    /// The exported entry answering each object instance and enum constant another file
    /// realizes.
    dependency_instances: &'a HashMap<krusty::backend::instance_links::InstanceEntry, String>,
}

impl<'a> FileLowering<'a> {
    fn signature_of(&self, params: &[Ty], ret: Ty) -> Result<Signature, Unsupported> {
        let mut signature = Signature::new(CallConv::SystemV);
        for param in params {
            match self.carrier(parameter_slot(*param)).abi_param() {
                Some(abi) => signature.params.push(abi),
                None => return Err("a `Unit` parameter".into()),
            }
        }
        if let Some(abi) = self.carrier(ret).abi_param() {
            signature.returns.push(abi);
        }
        Ok(signature)
    }

    /// The signature of an IR function: a method takes its receiver first.
    fn function_signature(&self, id: krusty::ir::FunId) -> Result<Signature, Unsupported> {
        let function = &self.ir.functions[id as usize];
        let mut params = Vec::with_capacity(function.params.len() + 1);
        if let Some(owner) = function.dispatch_receiver {
            // A value class's member takes the VALUE as `this`; its box reaches it through a
            // bridge. Every other member takes the object, as a reference.
            // An owner this file does not declare is a library classifier whose members the
            // dependency unit lowers as functions of the instance (an interface's default body),
            // so its receiver is the instance reference too.
            params.push(self.value_receiver(owner).unwrap_or_else(any));
        }
        params.extend(super::super::captures::carried_parameters(self.ir, id));
        self.signature_of(&params, function.ret)
    }

    /// The type a member of `owner` takes its receiver as, when that receiver is a VALUE rather
    /// than an object: a value class's member takes the unboxed value, and a member of a builtin
    /// scalar classifier (`Boolean.toString`, whose body a dependency unit lowers) takes the
    /// scalar itself. Both classifiers are final, so such a member has exactly one body.
    fn value_receiver(&self, owner: krusty::types::TypeName) -> Option<Ty> {
        if self.values.is_value_class(owner) {
            return Some(Ty::obj_name(owner));
        }
        krusty::types::builtin_semantic(owner).filter(|ty| ty.scalar_value_repr().is_some())
    }

    /// Whether a function declares a REIFIED type parameter.
    ///
    /// Kotlin permits one only on an `inline` function, and splices such a function at every call
    /// site precisely so that `is T` and `T::class` have a type to name. Its own body is therefore
    /// never the one that runs — which is what lets [`Self::define_function`] put a trap where a
    /// body it cannot lower would go, instead of declining the file for a declaration nothing
    /// calls.
    fn declares_a_reified_parameter(&self, id: krusty::ir::FunId) -> bool {
        self.ir.signatures.get(&id).is_some_and(|signature| {
            signature
                .type_params
                .iter()
                .any(|parameter| parameter.reified)
        })
    }

    fn declare_functions(&mut self) -> Result<(), Unsupported> {
        for (index, function) in self.ir.functions.iter().enumerate() {
            // A lambda whose body returns NON-LOCALLY is valid only spliced into the caller it
            // returns from. Emitted as a standalone function its `return` returns from itself, and
            // the enclosing call then carries on — `with(1) { return … }` ran the block, ignored
            // the return and fell through, which is a wrong answer rather than a decline. Common
            // lowering marks these; leaving one undeclared is how a call site that names it comes
            // to decline, which is the same mechanism the branch below relies on.
            if self
                .ir
                .inline_only_fns
                .contains(&(index as krusty::ir::FunId))
                || function.body.is_none()
            {
                // Nothing to emit, and therefore nothing to DECLARE: an exported symbol that is
                // never defined fails the object's own consistency check, not the link. Two shapes
                // reach here — an abstract method, whose vtable entry is the runtime's loud
                // failure, and a lambda the checked lowering spliced into an `inline` caller and
                // then cleared. Neither is called by name; a call site that somehow named one
                // finds no id and declines.
                self.functions.push(None);
                continue;
            }
            let signature = self.function_signature(index as krusty::ir::FunId)?;
            // A file-level function, and a member another file calls directly, is reached across
            // the module by its `kt_mod_` symbol, which stays hidden. The public C name, when
            // there is one, is a separate export.
            let linkage = if self
                .dependency_signatures
                .is_property_accessor_entry(index as krusty::ir::FunId)
            {
                // Only the exact KLIB trampoline exports this generated implementation. Its
                // per-file helper spelling can repeat in another file of the module.
                Linkage::Local
            } else {
                match self.unit_kind {
                    krusty::backend::CheckedIrUnitKind::DependencySupport
                        if self.exported.iter().any(|&class| {
                            let class = &self.ir.classes[class as usize];
                            class.methods.contains(&(index as krusty::ir::FunId))
                                || self
                                    .ir
                                    .function_overrides
                                    .get(&class.fq_name_id())
                                    .into_iter()
                                    .flatten()
                                    .any(|edge| {
                                        edge.implementation_function
                                            == Some(index as krusty::ir::FunId)
                                    })
                        }) =>
                    {
                        // Source subclasses inherit a materialized dependency class's methods,
                        // and the inherited interface defaults its published table names.
                        Linkage::Hidden
                    }
                    krusty::backend::CheckedIrUnitKind::DependencySupport => Linkage::Local,
                    // A member of a local or anonymous class is reachable from no other file, and
                    // an inline function that declares the class realizes it again in each file
                    // it is expanded into, under the same class name. Like the class's
                    // descriptor, its members stay inside the file.
                    krusty::backend::CheckedIrUnitKind::Source
                        if function
                            .dispatch_receiver
                            .and_then(|owner| self.ir.class_id_by_name(owner))
                            .is_some_and(|class| {
                                krusty::backend::is_declared_in_executable_code(self.ir, class)
                            }) =>
                    {
                        Linkage::Local
                    }
                    krusty::backend::CheckedIrUnitKind::Source
                        if super::super::c_abi::is_file_level(self.ir, index)
                            || self.symbols.cross_file[index] =>
                    {
                        Linkage::Hidden
                    }
                    krusty::backend::CheckedIrUnitKind::Source => Linkage::Export,
                }
            };
            let id = self
                .module
                .declare_function(&self.symbols.functions[index], linkage, &signature)
                .map_err(|error| format!("declaring `{}` ({error})", function.name))?;
            self.functions.push(Some(id));
        }
        Ok(())
    }

    /// A runtime function by symbol, declared as an import on first use.
    fn import(&mut self, symbol: &str, params: &[Ty], ret: Ty) -> Result<FuncId, Unsupported> {
        let signature = self.signature_of(params, ret)?;
        self.import_signature(symbol, signature)
    }

    /// Import `symbol` with exactly `signature`.
    fn import_signature(
        &mut self,
        symbol: &str,
        signature: Signature,
    ) -> Result<FuncId, Unsupported> {
        if let Some(id) = self.imports.existing(symbol, &signature)? {
            return Ok(id);
        }
        let id = self
            .module
            .declare_function(symbol, Linkage::Import, &signature)
            .map_err(|error| format!("importing `{symbol}` ({error})"))?;
        self.imports.insert(symbol, id, signature);
        Ok(id)
    }

    /// A string literal's UTF-8 bytes as read-only data, shared between identical literals.
    /// The slot holding the interned object for one literal text; see [`BodyLowering::string_literal`].
    fn string_object_slot(&mut self, bytes: &[u8]) -> Result<DataId, Unsupported> {
        if let Some(id) = self.string_objects.get(bytes) {
            return Ok(*id);
        }
        let name = format!("kt_str_obj_{}", self.string_objects.len());
        let id = self
            .module
            .declare_data(&name, Linkage::Local, true, false)
            .map_err(|error| format!("declaring an interned string slot ({error})"))?;
        let mut description = DataDescription::new();
        description.define(vec![0u8; 8].into_boxed_slice());
        description.set_align(8);
        self.module
            .define_data(id, &description)
            .map_err(|error| format!("defining an interned string slot ({error})"))?;
        self.string_objects.insert(bytes.to_vec(), id);
        Ok(id)
    }

    fn string_data(&mut self, bytes: &[u8]) -> Result<DataId, Unsupported> {
        if let Some(id) = self.strings.get(bytes) {
            return Ok(*id);
        }
        let name = format!("kt_str_{}", self.strings.len());
        let id = self
            .module
            .declare_data(&name, Linkage::Local, false, false)
            .map_err(|error| format!("declaring string data ({error})"))?;
        let mut description = DataDescription::new();
        // NUL-terminated so the bytes are also a C string, should the runtime ever want one.
        let mut contents = bytes.to_vec();
        contents.push(0);
        description.define(contents.into_boxed_slice());
        self.module
            .define_data(id, &description)
            .map_err(|error| format!("defining string data ({error})"))?;
        self.strings.insert(bytes.to_vec(), id);
        Ok(id)
    }

    /// Compile one function body. `fill` receives the body lowering positioned in the entry block
    /// with the function's parameters, and lowers whatever the function is; the tail is shared —
    /// a `Unit` function returns when it falls off its end, and a body that already left
    /// (its last statement was a `return`) closes its unreachable continuation with a trap.
    fn emit_function(
        &mut self,
        id: FuncId,
        signature: Signature,
        result: Ty,
        name: &str,
        fill: &mut Fill<'_>,
    ) -> Result<(), Unsupported> {
        // Both facts about the result travel into the body: the carrier decides the shape of the
        // `return`, and the TYPE decides how a value that arrives in another representation is
        // converted into it — a carrier cannot, because `Boolean` and `UByte` share one.
        let carried = self.carrier(result);
        let frontend_config = self.module.target_config();
        let mut context = self.module.make_context();
        context.func.signature = signature;
        let mut builder_context = FunctionBuilderContext::new();
        {
            let mut builder = FunctionBuilder::new(&mut context.func, &mut builder_context);
            let entry = builder.create_block();
            builder.append_block_params_for_function_params(entry);
            builder.switch_to_block(entry);
            builder.seal_block(entry);
            {
                let mut body = BodyLowering {
                    file: self,
                    builder: &mut builder,
                    values: HashMap::default(),
                    declared_value_types: HashMap::default(),
                    lowering_depth: 0,
                    result: carried,
                    result_type: result,
                    unit_values: krusty::fx_hash::HashSet::default(),
                    loops: Vec::new(),
                    terminated: false,
                    handlers: Vec::new(),
                    propagate: None,
                    finallys: Vec::new(),
                    dead: Vec::new(),
                    unresolved_reified: Vec::new(),
                    scope: krusty::ir::IrEnclosure::File,
                    frame_objects: krusty::fx_hash::HashMap::default(),
                    frame_fields: krusty::fx_hash::HashMap::default(),
                    enum_base: None,
                };
                let params = body.builder.block_params(entry).to_vec();
                fill(&mut body, &params)?;
                if body.terminated {
                    body.builder.ins().trap(TrapCode::unwrap_user(1));
                } else if carried == Carrier::Void {
                    body.builder.ins().return_(&[]);
                } else {
                    // Kotlin requires a non-`Unit` function to return on every path, and the
                    // frontend has already checked it. The one way a checked program still reaches
                    // here is a `when` the frontend proved EXHAUSTIVE whose subject matched no
                    // branch — `when (a) { A.V -> return "OK" }` over a one-constant enum falls
                    // through this generator's merge edge, because proving exhaustiveness needs a
                    // hierarchy this generator does not have. So the end of such a function is the
                    // runtime's loud failure, which is what kotlinc puts there too
                    // (`NoWhenBranchMatchedException`): a few unreachable instructions, and never
                    // a wrong answer.
                    body.runtime_call("kt_no_when_branch_matched", &[], Ty::Unit, &[])?;
                    body.builder.ins().trap(TrapCode::unwrap_user(1));
                }
                // After the body, because only the body knows whether any call was made: a frame
                // with nothing to propagate through never creates the block at all.
                body.seal_propagation();
                // Last, because the two above may still be emitting into a dead block — the final
                // `trap` just above is emitted into one whenever the body ended terminated.
                body.seal_dead_blocks();
            }
            builder.seal_all_blocks();
            builder.finalize(frontend_config);
        }
        // The emitted function, for when a compiled program answers wrongly and the IR that made it
        // reads correctly — the difference is then in this, and nothing else shows it.
        krusty::trace_compiler!("native", "{name}\n{}", context.func.display());
        if let Err(error) = self.module.define_function(id, &mut context) {
            return Err(declined!(
                "compiling `{name}` ({error:?})\n{}",
                context.func.display()
            ));
        }
        self.module.clear_context(&mut context);
        Ok(())
    }

    fn define_function(&mut self, index: usize) -> Result<(), Unsupported> {
        let function = &self.ir.functions[index];
        let Some(id) = self.functions[index] else {
            return Ok(());
        };
        let Some(body) = function.body else {
            // Declared as nothing above, so there is nothing to define either.
            return Ok(());
        };
        // A `tailrec` Kotlin loops and the checked lowering does not still recurses, and this
        // generator emits an ordinary call for that recursion. The source wrote `tailrec` because
        // it recurses to a depth no stack survives, so accepting the function means emitting a
        // program that segfaults where it should print its answer. Decline instead: how deep a
        // native stack goes is the machine's business, and a gate must not depend on it.
        //
        // This is NOT every `tailrec` whose body still holds a self-call. A non-tail self-call is
        // one kotlinc leaves recursive too — it reports NON_TAIL_RECURSIVE_CALL and emits the
        // call — so declining those refused programs kotlinc compiles, and compiles the same way.
        if self.ir.unlooped_tailrec.contains(&(index as u32)) {
            return Err(declined!(
                "a `tailrec` function `{}` common lowering leaves recursive",
                function.name
            ));
        }
        let signature = self.function_signature(index as krusty::ir::FunId)?;
        // `this`, when there is one, is value slot 0 and the parameters follow it.
        let mut slots: Vec<Ty> = Vec::with_capacity(function.params.len() + 1);
        if let Some(owner) = function.dispatch_receiver {
            slots.push(self.value_receiver(owner).unwrap_or(Ty::obj_name(owner)));
        }
        slots.extend(super::super::captures::carried_parameters(
            self.ir,
            index as krusty::ir::FunId,
        ));
        // Semantic parameter declarations use the same slots: `this` is zero when present and
        // source parameters follow it. Keep them separate from `slots`, whose shared-capture
        // entries can deliberately be the holder's physical reference type.
        let mut semantic_slots = Vec::with_capacity(function.params.len() + 1);
        if let Some(owner) = function.dispatch_receiver {
            semantic_slots.push(Ty::obj_name(owner));
        }
        semantic_slots.extend(function.params.iter().copied());
        let name = function.name.clone();
        let ret = function.ret;
        let attempt = self.emit_function(
            id,
            signature.clone(),
            ret,
            &name,
            &mut |lowering, params| {
                lowering.scope = krusty::ir::IrEnclosure::Function(index as krusty::ir::FunId);
                lowering.record_semantic_slots(&semantic_slots);
                for (slot, (value, ty)) in params.iter().zip(&slots).enumerate() {
                    lowering.bind_parameter(slot as u32, *value, *ty)?;
                }
                lowering.frame_objects = lowering.frame_constructions(body);
                lowering.statement(body)
            },
        );
        // A REIFIED declaration whose body this generator cannot lower gets a TRAP for a body.
        //
        // Such a function is `inline` by Kotlin's own rule and is spliced at every call site, so
        // the body emitted here is never the one that runs — and lowering it asks what `T` is
        // where nothing has said, which is how `inline fun <reified T> Any?.isTOrNull() = this is
        // T?` came to decline a whole file from its DECLARATION rather than from any use.
        // Emitting the trap instead keeps the symbol, which a vtable slot and a linker both need,
        // and says so loudly if a call ever did arrive. The body is still lowered FIRST and kept
        // when it lowers: `inline fun <reified T, U> keep(value: U): U = value` touches `T`
        // nowhere, and a call to it is dispatched through the class's own table like any other.
        // Nothing of the failed attempt is committed — `emit_function` defines the function in the
        // module only once the body is whole.
        match attempt {
            Ok(()) => Ok(()),
            Err(_) if self.declares_a_reified_parameter(index as krusty::ir::FunId) => self
                .emit_function(id, signature, ret, &name, &mut |lowering, _| {
                    // Nothing but the TRAP `emit_function` puts after a terminated body, in the
                    // entry block — `terminate` would open a dead block for it instead and leave
                    // the entry without a terminator at all. The flag is set directly for that
                    // reason.
                    lowering.terminated = true;
                    Ok(())
                }),
            Err(reason) => Err(reason),
        }
    }
}

/// What fills a function body: given the body lowering in the entry block and the function's
/// parameter values, lowers whatever the function is.
type Fill<'f> = dyn FnMut(&mut BodyLowering<'_, '_, '_>, &[Value]) -> Result<(), Unsupported> + 'f;

/// One enclosing loop, for `break`/`continue` to target.
struct LoopFrame {
    label: Option<String>,
    break_block: Block,
    continue_block: Block,
    /// Whether a `break` inside the body took the exit. A loop whose condition is never false and
    /// whose exit nothing jumps to is not left, which is what makes `while (true) { }` a `Nothing`.
    broken: bool,
}

struct BodyLowering<'a, 'b, 'c> {
    file: &'b mut FileLowering<'a>,
    builder: &'b mut FunctionBuilder<'c>,
    /// Kotlin value slot → Cranelift variable and its declared type.
    values: HashMap<u32, (Variable, Ty)>,
    /// Kotlin value slot → its common-IR declaration's semantic type.
    ///
    /// Locals are inventoried from a lowering root before that root emits anything. Parameters
    /// have no `Variable` node, so each common-IR frame records its semantic declarations before
    /// binding their physical values. This table never describes a backend carrier.
    declared_value_types: HashMap<u32, Ty>,
    /// Nesting of the statement/expression walkers. A root inventories all of its declarations;
    /// recursive walks are already covered and do not rescan their subtrees.
    lowering_depth: usize,
    /// Slots of locals whose type is `Unit`. They hold no machine value — there is one `Unit` and
    /// the runtime owns it — so there is no variable to declare, but the local is still READABLE:
    /// `val u = println("x"); u.toString()` is "kotlin.Unit". The slot is remembered so a read
    /// answers the `Unit` value rather than a missing declaration.
    unit_values: krusty::fx_hash::HashSet<u32>,
    result: Carrier,
    /// The declared result TYPE behind [`Self::result`]. A `return` whose value arrives in another
    /// representation is converted into this, which the carrier alone cannot name.
    result_type: Ty,
    /// Loops the current position is inside, innermost last.
    loops: Vec<LoopFrame>,
    /// Whether control has left the current block for good — a `return`, `break` or `continue`
    /// was emitted and the builder now sits in a fresh block nothing jumps to. Statement walkers
    /// stop at the first terminated statement; whatever a dead block does receive is harmless.
    terminated: bool,
    /// The `try` blocks the current position is inside, innermost last: each is the dispatch block
    /// that decides which of that `try`'s clauses, if any, matches the exception in flight.
    handlers: Vec<Block>,
    /// The block that leaves this frame with the exception still pending — created on first use,
    /// because a function whose body makes no call cannot observe one.
    propagate: Option<Block>,
    /// The `finally` blocks the current position sits inside, innermost last. Every way out of a
    /// `try` runs them, so `return`, `break` and `continue` consult this before jumping.
    finallys: Vec<PendingFinally>,
    /// Every block [`Self::terminate`] opened for the unreachable code after a jump. Most receive
    /// that code and end in a terminator of their own; one whose statement walker stopped instead,
    /// or that a construct switched away from, stays EMPTY — and an empty block is not a block
    /// Cranelift will accept. They are swept at the end of the body, where what is still empty is
    /// finally known.
    dead: Vec<Block>,
    /// Exact semantic identities of reified parameters belonging to an erased helper currently
    /// being emitted. A runtime type operation naming one executes Kotlin's direct-call failure;
    /// ordinary functions and specialized inline copies leave this empty.
    unresolved_reified: Vec<String>,
    /// The common-IR scope whose body this frame lowers. A type operation against a reified
    /// parameter the scope's own declaration introduces is that declaration's template, which
    /// [`krusty::ir::IrFile::is_reified_template_operation`] identifies for every backend.
    scope: krusty::ir::IrEnclosure,
    /// The constructions of this body whose object lives in this frame, each with the local it
    /// initializes; see `frame_objects`.
    frame_objects: krusty::fx_hash::HashMap<u32, u32>,
    /// The field variables of each local that holds a frame object.
    frame_fields: krusty::fx_hash::HashMap<u32, Vec<Variable>>,
    /// The enum constant whose construction is being lowered, taken by that construction: its
    /// object, and the `kotlin.Enum` storage filled on it before any constructor runs.
    enum_base: Option<enums::EnumBase>,
}

/// One `finally` the current position is inside.
pub(super) struct PendingFinally {
    /// The block's body, re-lowered at each exit rather than shared. That is what kotlinc emits
    /// too: the paths are disjoint, so a copy on each runs exactly once.
    pub(super) body: u32,
    /// How many loops were open when its `try` was entered. A `break` runs the finallys entered
    /// INSIDE the loop it leaves and no others, and this is what tells them apart.
    pub(super) loops_at_entry: usize,
    /// How many handlers were open when its `try` was entered. Running the block restores this
    /// depth first, because an exception raised INSIDE a `finally` leaves the `try` that finally
    /// belongs to: it does not reach that `try`'s own `catch` clauses, and it must not re-enter
    /// the same `finally`.
    pub(super) handlers_at_entry: usize,
}

impl<'a, 'b, 'c> BodyLowering<'a, 'b, 'c> {
    /// How a semantic type is carried in this file; see [`FileLowering::carrier`].
    fn carrier(&self, ty: Ty) -> Carrier {
        self.file.carrier(ty)
    }

    fn record_semantic_slots(&mut self, types: &[Ty]) {
        for (slot, ty) in types.iter().copied().enumerate() {
            let slot = slot as u32;
            let previous = self.declared_value_types.insert(slot, ty);
            debug_assert!(
                previous.is_none_or(|previous| previous == ty),
                "common-IR value slot {slot} has two semantic declaration types"
            );
        }
    }

    /// Bind an entry parameter to its slot. A `Unit` parameter arrives as the `Unit` instance;
    /// reading it answers `Unit` exactly as a `Unit`-typed local does, so nothing is stored.
    pub(super) fn bind_parameter(
        &mut self,
        slot: u32,
        value: Value,
        ty: Ty,
    ) -> Result<(), Unsupported> {
        if ty == Ty::Unit {
            self.unit_values.insert(slot);
            return Ok(());
        }
        let variable = self.declare_value(slot, ty)?;
        self.builder.def_var(variable, value);
        Ok(())
    }

    fn declare_value(&mut self, slot: u32, ty: Ty) -> Result<Variable, Unsupported> {
        let Some(clif) = self.carrier(ty).clif() else {
            return Err("a `Unit`-typed local".into());
        };
        let variable = self.builder.declare_var(clif);
        self.values.insert(slot, (variable, ty));
        Ok(variable)
    }

    /// `value == null`, as a Boolean.
    pub(super) fn is_null(&mut self, value: Value) -> Value {
        let zero = self.builder.ins().iconst(types::I64, 0);
        self.builder.ins().icmp(IntCC::Equal, value, zero)
    }

    /// The address of a data item.
    pub(super) fn data_address(&mut self, data: DataId) -> Value {
        let global = self
            .file
            .module
            .declare_data_in_func(data, self.builder.func);
        self.builder.ins().symbol_value(types::I64, global)
    }

    fn func_ref(&mut self, id: FuncId) -> FuncRef {
        self.file.module.declare_func_in_func(id, self.builder.func)
    }

    /// Call a runtime function by symbol.
    fn runtime_call(
        &mut self,
        symbol: &str,
        params: &[Ty],
        ret: Ty,
        arguments: &[Value],
    ) -> Result<Option<Value>, Unsupported> {
        let id = self.file.import(symbol, params, ret)?;
        let func_ref = self.func_ref(id);
        let call = self.emit_call(func_ref, arguments)?;
        Ok(self.builder.inst_results(call).first().copied())
    }

    /// The current block has been terminated: move to a block nothing reaches, so that anything
    /// the IR still puts after the terminator has somewhere to go without tripping the builder.
    fn terminate(&mut self) {
        self.terminated = true;
        let dead = self.builder.create_block();
        // Sealed at birth. Nothing ever branches here — the block exists only to absorb whatever
        // an abandoned expression is still emitting — and "sealed with no predecessors" is how the
        // builder RECOGNIZES unreachable code. Without it, leaving this block half-built (which is
        // exactly what `x + break` does) trips the builder's own "fill your block before
        // switching" invariant, checked in the one CI run that keeps `debug_assert!` on.
        self.builder.seal_block(dead);
        self.dead.push(dead);
        self.builder.switch_to_block(dead);
    }

    /// Give every block opened for unreachable code a terminator of its own.
    ///
    /// `break` and `continue` inside an EXPRESSION are what leave one without: `x = x + break`
    /// jumps out of the loop while the concatenation is still being built, so the store and the
    /// loop's own back edge are skipped and the block opened to hold them ends in whatever the
    /// abandoned expression had already materialized — a bare constant, in that case. The loop
    /// then switches to its exit and the unfinished one is orphaned.
    ///
    /// What matters is the TERMINATOR, not emptiness: a block nothing reached still holds the
    /// operands evaluated before the jump. Unreachable by construction, so a trap is the honest
    /// end — nothing branches there, and a `return` would need a value this has no way to make.
    fn seal_dead_blocks(&mut self) {
        for block in std::mem::take(&mut self.dead) {
            let ends = self
                .builder
                .func
                .layout
                .last_inst(block)
                .is_some_and(|inst| self.builder.func.dfg.insts[inst].opcode().is_terminator());
            if ends {
                continue;
            }
            self.builder.switch_to_block(block);
            self.builder.ins().trap(TrapCode::unwrap_user(1));
        }
    }

    /// A checked bottom value: a producer whose Kotlin type is `Nothing` but which still has a
    /// physical fallthrough, which the target has to say something about.
    ///
    /// Common lowering decided WHAT once, by reading the producer rather than its spelling, and
    /// this realizes that decision in both positions rather than re-deciding by position. A call
    /// that genuinely answers `Nothing` has no honest continuation, so a path that reaches past it
    /// is a callee that lied and fails loudly. A generic result SUBSTITUTED to `Nothing` is a
    /// different thing wearing the same type: the call really did produce a value, kotlinc erases
    /// the result and lets execution carry on, and the value it carries on with is that one — so
    /// it is handed to whatever asked, and to nothing at all in statement position.
    fn bottom_value(&mut self, producer: u32, diverge: bool) -> Result<Option<Value>, Unsupported> {
        let value = self.expression(producer)?;
        if self.terminated || !diverge {
            return Ok(value);
        }
        self.runtime_call("kt_nothing_value_returned", &[], Ty::Unit, &[])?;
        self.builder.ins().trap(TrapCode::unwrap_user(3));
        self.terminate();
        Ok(None)
    }

    /// Enter `block` as a reachable position.
    fn continue_in(&mut self, block: Block) {
        self.builder.switch_to_block(block);
        self.terminated = false;
    }

    /// Whether this exact declaration-initializer store writes the bits already present in a
    /// freshly allocated native field. The expression identity comes from common lowering; the
    /// all-zero carrier decision belongs to this backend's representation.
    fn is_elided_initializer_store(&self, id: u32) -> bool {
        fn is_null(ir: &IrFile, expression: u32) -> bool {
            match ir.expr(expression) {
                IrExpr::Const(IrConst::Null) => true,
                IrExpr::TypeOp {
                    op: IrTypeOp::ImplicitCoercion,
                    arg,
                    ..
                } => is_null(ir, *arg),
                _ => false,
            }
        }

        fn is_scalar_zero(ir: &IrFile, expression: u32) -> bool {
            match ir.expr(expression) {
                IrExpr::Const(IrConst::Boolean(false))
                | IrExpr::Const(IrConst::Byte(0))
                | IrExpr::Const(IrConst::Short(0))
                | IrExpr::Const(IrConst::Int(0))
                | IrExpr::Const(IrConst::Long(0))
                | IrExpr::Const(IrConst::Char(0))
                | IrExpr::Const(IrConst::UByte(0))
                | IrExpr::Const(IrConst::UShort(0))
                | IrExpr::Const(IrConst::UInt(0))
                | IrExpr::Const(IrConst::ULong(0)) => true,
                IrExpr::Const(IrConst::Float(value)) => value.to_bits() == 0,
                IrExpr::Const(IrConst::Double(value)) => value.to_bits() == 0,
                IrExpr::TypeOp {
                    op: IrTypeOp::ImplicitCoercion,
                    arg,
                    ..
                } => is_scalar_zero(ir, *arg),
                _ => false,
            }
        }

        if !self.file.ir.property_initializer_stores.contains(&id) {
            return false;
        }
        let IrExpr::SetField {
            class,
            index,
            value,
            ..
        } = self.file.ir.expr(id)
        else {
            return false;
        };
        let slot = self.file.ir.classes[*class as usize].fields[*index as usize].ty;
        match self.carrier(slot) {
            Carrier::Scalar(_, _) => is_scalar_zero(self.file.ir, *value),
            Carrier::Ref => is_null(self.file.ir, *value),
            Carrier::Void => false,
        }
    }

    fn statement(&mut self, id: u32) -> Result<(), Unsupported> {
        if self.lowering_depth == 0 {
            self.declared_value_types
                .extend(self.file.ir.declared_value_slot_types(id));
        }
        self.lowering_depth += 1;
        let result = self.statement_effect(id);
        self.lowering_depth -= 1;
        result.map_err(|declined| declined.at(self.file.ir.node_origin(id)))
    }

    fn statement_effect(&mut self, id: u32) -> Result<(), Unsupported> {
        // `var x = 0` in a class body stores NOTHING. The rule is Kotlin's, it is observable
        // rather than an optimization, and the IR is what knows which store is a declaration's —
        // see `property_initializer_stores`. A fresh object's storage is already zero here, as it
        // is on every target krusty emits for.
        if self.is_elided_initializer_store(id) {
            return Ok(());
        }
        match self.file.ir.expr(id).clone() {
            IrExpr::Block { stmts, value } => {
                for statement in stmts {
                    self.statement(statement)?;
                    if self.terminated {
                        return Ok(());
                    }
                }
                if let Some(value) = value {
                    self.statement(value)?;
                }
            }
            IrExpr::Return(value) => {
                match (value, self.result) {
                    (Some(value), Carrier::Void) => {
                        self.expression(value)?;
                        if self.terminated {
                            return Ok(());
                        }
                        self.run_finallys_for_return()?;
                        if self.terminated {
                            return Ok(());
                        }
                        self.builder.ins().return_(&[]);
                    }
                    (Some(value), Carrier::Ref) => {
                        // A function whose result is a reference can still be handed `Unit` — a
                        // `Unit`-returning lambda's body returns the `Unit` OBJECT, because
                        // `FunctionN.invoke` answers with a reference whatever the lambda does.
                        // `coerce` materializes the runtime's singleton for exactly that. It coerces
                        // to the DECLARED result, not to `Any`: a value class carried as its value
                        // is returned as that value, never boxed on the way out.
                        let declared = self.result_type;
                        let value = match self.coerce(value, declared)? {
                            Some(value) => value,
                            None => self.builder.ins().iconst(types::I64, 0),
                        };
                        if self.terminated {
                            return Ok(());
                        }
                        self.run_finallys_for_return()?;
                        if self.terminated {
                            return Ok(());
                        }
                        self.builder.ins().return_(&[value]);
                    }
                    (Some(value), _) => {
                        let lowered = self.expression(value)?;
                        if self.terminated {
                            return Ok(());
                        }
                        let source = self.physical_type(value);
                        let Some(lowered) = lowered else {
                            return Err("a `return` of no value from a non-`Unit` function".into());
                        };
                        // The expression need not already be in the result's representation: a
                        // body whose value is typed by a type PARAMETER carries a reference, and
                        // `fun <T : Int> foo(x: T): Int = x` returns exactly that where an `Int`
                        // is declared. Unboxing is the conversion, and the declared result type is
                        // what names it.
                        let declared = self.result_type;
                        let Some(value) = self.convert(lowered, source, declared)? else {
                            return Err(
                                "a `return` whose value does not reach the declared result".into(),
                            );
                        };
                        if self.terminated {
                            return Ok(());
                        }
                        self.run_finallys_for_return()?;
                        if self.terminated {
                            return Ok(());
                        }
                        self.builder.ins().return_(&[value]);
                    }
                    (None, _) => {
                        self.run_finallys_for_return()?;
                        if self.terminated {
                            return Ok(());
                        }
                        self.builder.ins().return_(&[]);
                    }
                }
                self.terminate();
            }
            IrExpr::Variable {
                index, ty, init, ..
            } => {
                let ty = match init.map(|init| self.file.ir.expr(init)) {
                    Some(IrExpr::RefNew { .. }) => any(),
                    _ => ty,
                };
                if self.carrier(ty) == Carrier::Void {
                    if let Some(init) = init {
                        self.expression(init)?;
                    }
                    // Nothing to declare and something to remember: the local exists, and reading
                    // it must answer `Unit` rather than report a slot that was never declared.
                    self.unit_values.insert(index);
                    return Ok(());
                }
                let variable = self.declare_value(index, ty)?;
                let deferred_zero = self.file.ir.deferred_local_types.contains_key(&id)
                    && init.is_some_and(|initializer| {
                        matches!(self.file.ir.expr(initializer), IrExpr::Const(_))
                    });
                if deferred_zero {
                    // Common IR keeps the parser's synthetic declaration initializer and the
                    // original generic type as separate provenance. JVM needs the original type's
                    // erased zero; Native stores the specialized value directly, so seed the SSA
                    // variable with this target's zero instead of trying to unbox the placeholder
                    // `null` into a specialized primitive.
                    let zero = self.zero_of(ty);
                    self.builder.def_var(variable, zero);
                } else if self.file.inert_singleton_bindings.contains(&id) {
                    // Every read is erased by an authenticated dependency-export call and the
                    // exact singleton access has no initialization effect, so no source value is
                    // needed in this SSA slot.
                    let zero = self.zero_of(ty);
                    self.builder.def_var(variable, zero);
                } else if let Some(init) = init {
                    let value = self.coerce(init, ty)?;
                    if self.terminated {
                        return Ok(());
                    }
                    let Some(value) = value else {
                        return Err("a local initialized from a `Unit` value".into());
                    };
                    self.builder.def_var(variable, value);
                } else {
                    // Kotlin forbids reading an unassigned local, so any definition will do; zero
                    // keeps the SSA construction total.
                    let zero = self.zero_of(ty);
                    self.builder.def_var(variable, zero);
                }
            }
            IrExpr::SetValue { var, value } => {
                if self.unit_values.contains(&var) {
                    // A `Unit`-typed local stores nothing, so the assignment is its right-hand
                    // side's effect and no more.
                    self.expression(value)?;
                    return Ok(());
                }
                let Some(&(variable, ty)) = self.values.get(&var) else {
                    return Err("an assignment to an undeclared local".into());
                };
                let value = self.coerce(value, ty)?;
                if self.terminated {
                    return Ok(());
                }
                let Some(value) = value else {
                    return Err("an assignment of a `Unit` value".into());
                };
                self.builder.def_var(variable, value);
            }
            // A debug-frame boundary has no native machine effect. This backend does not emit a
            // debug-local table yet, so it consumes the marker exactly as the JavaScript backend
            // does instead of rejecting an otherwise ordinary inline expansion.
            IrExpr::InlineFrameMarker => {}
            IrExpr::When { branches } => {
                self.when(&branches, None)?;
            }
            IrExpr::While {
                cond,
                body,
                update,
                post_test,
                label,
            } => self.loop_statement(cond, body, update, post_test, label)?,
            IrExpr::BottomValue {
                producer,
                completion,
            } => {
                self.bottom_value(producer, completion.diverges_when_discarded())?;
            }
            IrExpr::Break { label } => {
                let index = self.loop_index(label.as_deref(), "break")?;
                let target = self.loops[index].break_block;
                self.run_finallys_for_jump(index)?;
                if self.terminated {
                    // A `finally` on the way out diverged — it returned or threw — so this `break`
                    // never arrives. The loop is NOT broken by it: marking it so would make the
                    // exit reachable, and the position after a `while (true)` nothing leaves is
                    // exactly the `Nothing` that lets a function end there.
                    return Ok(());
                }
                self.loops[index].broken = true;
                self.builder.ins().jump(target, &[]);
                self.terminate();
            }
            IrExpr::Continue { label } => {
                let index = self.loop_index(label.as_deref(), "continue")?;
                let target = self.loops[index].continue_block;
                self.run_finallys_for_jump(index)?;
                if self.terminated {
                    return Ok(());
                }
                self.builder.ins().jump(target, &[]);
                self.terminate();
            }
            IrExpr::SetField {
                receiver,
                class,
                index,
                value,
            } => self.field_write(receiver, class, index, value)?,
            IrExpr::SetStatic { index, value } => self.static_write(index, value)?,
            IrExpr::Checked(ref checked_op)
                if let IrCheckedOperation::PropertyWrite {
                    target,
                    dispatch_receiver,
                    extension_receiver,
                    context_arguments,
                    value,
                    ..
                } = &**checked_op =>
            {
                if extension_receiver.is_some() || !context_arguments.is_empty() {
                    self.receiver_property(
                        target,
                        *dispatch_receiver,
                        *extension_receiver,
                        context_arguments,
                        Some(*value),
                    )?;
                    return Ok(());
                }
                // A property declared in another file of the module has no layout here; its
                // declaring file exports the entry points of one shared plan. A copy of its
                // class this file realizes keeps the property's layout, and its own storage.
                if self.file.is_imported_property(target)
                    && !self.has_property_layout_at(id, target)
                {
                    return self.module_property_write(target, *dispatch_receiver, &[], *value);
                }
                match self.checked_property_at(id, target) {
                    Ok(objects::CheckedProperty::Member(class, index)) => {
                        self.property_write(class, index, *dispatch_receiver, *value)?
                    }
                    Ok(objects::CheckedProperty::TopLevel) => {
                        self.top_level_write(target, *value)?;
                    }
                    Err(reason) => return Err(reason),
                }
            }
            _ => {
                self.expression(id)?;
            }
        }
        Ok(())
    }

    /// Which loop a `break`/`continue` names, as an index. The index is what decides how many
    /// `finally` blocks the jump has to run through: those entered INSIDE this loop, and no more.
    fn loop_index(&self, label: Option<&str>, keyword: &str) -> Result<usize, Unsupported> {
        let found = match label {
            Some(label) => self
                .loops
                .iter()
                .rposition(|frame| frame.label.as_deref() == Some(label)),
            None => self.loops.len().checked_sub(1),
        };
        found.ok_or_else(|| declined!("a `{keyword}` outside the loop it names"))
    }

    /// `while`, `do…while`, and the shape a lowered `for` takes: a loop whose `update` runs after
    /// the body at the `continue` target. Every jump is a real edge here — the `goto` scaffolding
    /// the C emitter needed for labels and updates is just what a control-flow graph is.
    /// A loop's test, emitted into the block the current position is in: go round again or leave.
    /// A condition that is never false takes no test at all, which is what keeps the exit of a
    /// `while (true)` out of the graph.
    fn loop_test(
        &mut self,
        cond: u32,
        always: bool,
        body_block: Block,
        exit: Block,
    ) -> Result<(), Unsupported> {
        if always {
            self.builder.ins().jump(body_block, &[]);
            return Ok(());
        }
        let condition = self.expression(cond)?;
        if self.terminated {
            return Ok(());
        }
        let Some(condition) = condition else {
            return Err("a loop condition of no value".into());
        };
        self.builder
            .ins()
            .brif(condition, body_block, &[], exit, &[]);
        Ok(())
    }

    fn loop_statement(
        &mut self,
        cond: u32,
        body: u32,
        update: Option<u32>,
        post_test: bool,
        label: Option<String>,
    ) -> Result<(), Unsupported> {
        let header = self.builder.create_block();
        let body_block = self.builder.create_block();
        let exit = self.builder.create_block();
        let update_block = update.map(|_| self.builder.create_block());
        // A condition that is never false takes the exit OUT of the graph rather than leaving it
        // unreachable in it: nothing branches there, so a loop no `break` leaves keeps the exit
        // pristine and it is dropped. Kotlin reads `while (true)` the same way, which is why a
        // body written like this types as `Nothing` and a function may declare it.
        let always = matches!(
            self.file.ir.expr(cond),
            IrExpr::Const(IrConst::Boolean(true))
        );

        self.builder
            .ins()
            .jump(if post_test { body_block } else { header }, &[]);

        // A PRE-test loop asks its condition before the body runs, so the condition is lowered
        // first. A POST-test one asks it after — and Kotlin scopes a `do`-block's locals into the
        // `while`, so the condition may READ what the body declares. Lowering it here would look
        // for a slot the body has not reached yet, which is why it waits until below. The BLOCK is
        // the same either way; only when it is filled differs.
        if !post_test {
            self.continue_in(header);
            self.loop_test(cond, always, body_block, exit)?;
        }

        self.loops.push(LoopFrame {
            label,
            break_block: exit,
            continue_block: update_block.unwrap_or(header),
            broken: false,
        });
        self.continue_in(body_block);
        self.statement(body)?;
        if !self.terminated {
            self.builder.ins().jump(update_block.unwrap_or(header), &[]);
        }
        // The frame stays for the update: a lowered `for` puts its overflow guard's `break` there.
        if let (Some(update), Some(update_block)) = (update, update_block) {
            self.continue_in(update_block);
            self.statement(update)?;
            if !self.terminated {
                self.builder.ins().jump(header, &[]);
            }
        }
        // Popped BEFORE the post-test condition for the same reason the pre-test one is lowered
        // before the push: a jump written in a condition leaves the enclosing loop, not this one.
        let broken = self.loops.pop().is_some_and(|frame| frame.broken);
        if post_test {
            self.continue_in(header);
            self.loop_test(cond, always, body_block, exit)?;
        }

        // Nothing branches to the exit of a loop that is never false and never broken, so there is
        // no position after it to continue in.
        if always && !broken {
            self.terminate();
            return Ok(());
        }
        self.continue_in(exit);
        Ok(())
    }

    /// `if`/`when`: a chain of conditional branches into one merge block. With `result` the merge
    /// block carries the value as a block parameter and every arm passes its own; without, arm
    /// values are discarded. An arm that leaves (a `return`, a `break`) simply contributes no edge.
    fn when(
        &mut self,
        branches: &[(Option<u32>, u32)],
        result: Option<Ty>,
    ) -> Result<Option<Value>, Unsupported> {
        let merge = self.builder.create_block();
        // A `when` every arm of which leaves (`Nothing`) merges no value.
        let result = result.filter(|ty| *ty != Ty::Nothing && self.carrier(*ty) != Carrier::Void);
        if let Some(ty) = result {
            let clif = self.carrier(ty).clif().expect("non-void carrier");
            self.builder.append_block_param(merge, clif);
        }

        let mut reaches_merge = false;
        let mut has_else = false;
        for (condition, body) in branches {
            match condition {
                Some(condition) => {
                    let condition = self.expression(*condition)?;
                    if self.terminated {
                        break;
                    }
                    let Some(condition) = condition else {
                        return Err("a condition of no value".into());
                    };
                    let then_block = self.builder.create_block();
                    let else_block = self.builder.create_block();
                    self.builder
                        .ins()
                        .brif(condition, then_block, &[], else_block, &[]);
                    self.continue_in(then_block);
                    self.arm(*body, result, merge, &mut reaches_merge)?;
                    self.continue_in(else_block);
                }
                None => {
                    has_else = true;
                    self.arm(*body, result, merge, &mut reaches_merge)?;
                    break;
                }
            }
        }
        if !has_else && !self.terminated {
            match result {
                // An exhaustive `when` over an enum or a sealed hierarchy has no `else`: the
                // frontend proved one is unreachable. The proof is not repeated here — this
                // generator does not know the hierarchy — so the fall-through is the runtime's
                // loud failure, which is what Kotlin puts there too (`NoWhenBranchMatched`). It
                // costs a few unreachable instructions and never a wrong answer.
                Some(ty) => {
                    self.runtime_call("kt_no_when_branch_matched", &[], Ty::Unit, &[])?;
                    let clif = self.carrier(ty).clif().expect("non-void carrier");
                    let unreachable = match clif {
                        types::F32 => self.builder.ins().f32const(0.0),
                        types::F64 => self.builder.ins().f64const(0.0),
                        integer => self.builder.ins().iconst(integer, 0),
                    };
                    self.builder
                        .ins()
                        .jump(merge, &[BlockArg::Value(unreachable)]);
                }
                None => {
                    self.builder.ins().jump(merge, &[]);
                }
            }
            reaches_merge = true;
        }

        if !reaches_merge {
            // Every arm left. The merge block stays unused, and so does whatever follows.
            self.terminated = true;
            return Ok(None);
        }
        self.continue_in(merge);
        Ok(result.map(|_| self.builder.block_params(merge)[0]))
    }

    /// One arm of a `when`: its body, then the edge into `merge` unless the body left.
    fn arm(
        &mut self,
        body: u32,
        result: Option<Ty>,
        merge: Block,
        reaches_merge: &mut bool,
    ) -> Result<(), Unsupported> {
        let value = match result {
            Some(ty) => self.coerce(body, ty)?,
            None => {
                self.statement(body)?;
                None
            }
        };
        if self.terminated {
            return Ok(());
        }
        match (result, value) {
            (Some(_), Some(value)) => {
                self.builder.ins().jump(merge, &[BlockArg::Value(value)]);
            }
            (Some(_), None) => return Err("a `when` arm of no value where one is needed".into()),
            (None, _) => {
                self.builder.ins().jump(merge, &[]);
            }
        }
        *reaches_merge = true;
        Ok(())
    }

    fn zero_of(&mut self, ty: Ty) -> Value {
        match self.carrier(ty) {
            Carrier::Scalar(t, _) if t == types::F32 => self.builder.ins().f32const(0.0),
            Carrier::Scalar(t, _) if t == types::F64 => self.builder.ins().f64const(0.0),
            Carrier::Scalar(t, _) => self.builder.ins().iconst(t, 0),
            _ => self.builder.ins().iconst(types::I64, 0),
        }
    }

    /// Lower an expression; `None` is Kotlin `Unit`.
    ///
    /// The checked SEMANTIC type sits beside every expression in common IR, and this is the one
    /// point every carried value passes through — so the two things that need saying about a type
    /// rather than about a node are said here, and cover every route in rather than the routes
    /// thought of one at a time.
    fn expression(&mut self, id: u32) -> Result<Option<Value>, Unsupported> {
        if self.lowering_depth == 0 {
            self.declared_value_types
                .extend(self.file.ir.declared_value_slot_types(id));
        }
        self.lowering_depth += 1;
        let result = self.expression_value(id);
        self.lowering_depth -= 1;
        result.map_err(|declined| declined.at(self.file.ir.node_origin(id)))
    }

    fn expression_value(&mut self, id: u32) -> Result<Option<Value>, Unsupported> {
        let logical = self.file.ir.checked_type(id);
        let value = self.lowered_expression(id)?;
        let (Some(value), Some(logical)) = (value, logical) else {
            return Ok(value);
        };
        // A `UByte` or `UShort` arrives already widened into an `Int` — the erasure's doing — with
        // the checked type saying how narrow it really is. Narrowing it back here is what keeps the
        // value and its type agreeing from this point on, and reading a `UShort` out of an `Int` is
        // exactly what makes `UShort.MAX_VALUE` print `-1`.
        //
        // Only where the value is a SCALAR. A boxed one is a pointer, which is an `I64` like a
        // `Long` and would be truncated by the very narrowing that fixes the unboxed case: `val any:
        // Any = 7u` carries a reference whose checked type is still `UInt`.
        if !logical.is_unsigned() || !self.carried_as_scalar(id) {
            return Ok(Some(value));
        }
        let Some(narrow) = self.carrier(logical).clif() else {
            return Ok(Some(value));
        };
        let actual = self.builder.func.dfg.value_type(value);
        if actual.is_int() && narrow.is_int() && actual.bits() > narrow.bits() {
            return Ok(Some(self.builder.ins().ireduce(narrow, value)));
        }
        Ok(Some(value))
    }

    /// Does this expression's machine shape hold the value itself rather than a pointer to it?
    fn carried_as_scalar(&self, id: u32) -> bool {
        self.physical_type(id)
            .is_some_and(|ty| matches!(self.carrier(ty), Carrier::Scalar(..)))
    }

    fn lowered_expression(&mut self, id: u32) -> Result<Option<Value>, Unsupported> {
        if let Some(result) = match self.file.ir.expr(id) {
            IrExpr::Checked(operation) => self.emitted_dependency_property(id, operation),
            _ => None,
        } {
            return result;
        }
        match self.file.ir.expr(id).clone() {
            IrExpr::Const(constant) => self.constant(&constant).map(Some),
            IrExpr::UnitInstance => Ok(None),
            // The default-argument entry overwrites the operand before anything reads it, so the
            // zero of its carrier serves, a value class's carrier included.
            IrExpr::AbsentArgument { ty } => Ok(Some(self.zero_of(ty))),
            IrExpr::GetValue(slot) => {
                if self.unit_values.contains(&slot) {
                    // `Unit` in value position: no machine value, exactly as a `Unit`-returning
                    // call produces none. A position that wants a reference gets the runtime's
                    // singleton from `coerce`, which is where every other `Unit` value comes from.
                    return Ok(None);
                }
                let Some(&(variable, _)) = self.values.get(&slot) else {
                    return Err("a read of an undeclared local".into());
                };
                Ok(Some(self.builder.use_var(variable)))
            }
            IrExpr::Block { stmts, value } => {
                for statement in stmts {
                    self.statement(statement)?;
                    if self.terminated {
                        return Ok(None);
                    }
                }
                match value {
                    Some(value) => self.expression(value),
                    None => Ok(None),
                }
            }
            IrExpr::When { branches } => {
                let result = self.checked_type(id);
                self.when(&branches, result)
            }
            IrExpr::Call {
                callee,
                dispatch_receiver,
                args,
            } => self.call(id, &callee, dispatch_receiver, &args),
            IrExpr::TypeOp {
                op,
                arg,
                type_operand,
                ..
            } => {
                if matches!(
                    op,
                    IrTypeOp::InstanceOf
                        | IrTypeOp::NotInstanceOf
                        | IrTypeOp::Cast
                        | IrTypeOp::CastNonNull
                ) && self.is_unresolved_reified_operation(id, type_operand)
                {
                    // The operand precedes kotlinc's reified-operation marker and therefore keeps
                    // any side effect or exception it produces before the marker's own failure.
                    let _ = self.expression(arg)?;
                    if self.terminated {
                        return Ok(None);
                    }
                    self.reified_direct_call_failure()
                } else {
                    self.type_operation(
                        op,
                        arg,
                        type_operand,
                        self.file.ir.declaration_result_coercions.contains(&id),
                    )
                }
            }
            IrExpr::PrimitiveBinOp { op, lhs, rhs, .. } => self.binary(id, op, lhs, rhs),
            IrExpr::Equality { op, mode, lhs, rhs } => self.equality(op, mode, lhs, rhs),
            IrExpr::PrimitiveNeg { operand, ty } => self.negate(operand, ty),
            IrExpr::StringConcat(parts) => self.concat(&parts),
            IrExpr::BottomValue {
                producer,
                completion,
            } => self.bottom_value(producer, completion.diverges_when_discarded()),
            IrExpr::NotNullAssert { operand, .. } => self.not_null_assert(operand),
            IrExpr::New {
                internal,
                args,
                ctor_params,
                external_target,
                defaults,
                default_prefix_count,
                ..
            } => {
                if let Some(constructed) = external_target.and_then(|target| {
                    self.dependency_construction(
                        target,
                        internal,
                        &args,
                        &defaults,
                        default_prefix_count,
                    )
                }) {
                    return constructed;
                }
                // A construction's `defaults` name SOURCE-value ordinals, which begin after the
                // compiler's leading operands; the generator works in the constructor's physical
                // frame, so they are shifted once, here, rather than at each use.
                let omitted: Vec<u32> = defaults
                    .iter()
                    .map(|ordinal| ordinal + default_prefix_count)
                    .collect();
                let placement = match self.frame_objects.get(&id) {
                    Some(&local) => frame_objects::Placement::Frame { local },
                    None => frame_objects::Placement::Heap,
                };
                self.construction(
                    id,
                    internal,
                    &args,
                    ctor_params.as_deref(),
                    (!omitted.is_empty()).then_some(omitted.as_slice()),
                    placement,
                )
            }
            IrExpr::MethodCall {
                class,
                index,
                receiver,
                args,
            } => self.method_call(class, index, receiver, &args),
            IrExpr::GetField {
                receiver,
                class,
                index,
            } => self.field_read(receiver, class, index),
            IrExpr::LateinitInitialized {
                receiver,
                class,
                index,
            } => self.lateinit_initialized(receiver, class, index),
            IrExpr::SingletonValue { classifier } => self.singleton(classifier),
            IrExpr::GetStatic(index) => self.static_read(index),
            IrExpr::NewArray { array_type, size } => self.new_array(array_type, size),
            IrExpr::Vararg {
                array_type,
                spreads,
                elements,
            } => self.vararg(array_type, &spreads, &elements),
            IrExpr::Lambda { .. } | IrExpr::CallableReference(_) => self.lambda(id),
            IrExpr::InvokeFunction {
                func,
                args,
                params,
                ret,
            } => self.invoke_function(func, &args, &params, ret),
            IrExpr::RefNew { elem, init } => self.ref_new(elem, init),
            IrExpr::RefGet { holder, elem } => self.ref_get(holder, elem),
            IrExpr::RefSet {
                holder,
                elem,
                value,
            } => self.ref_set(holder, elem, value),
            // The shared enum lowering realized every enum this file declares; what is left names
            // an enum another file declares, whose constants live there. A constant, `values()`,
            // `valueOf` and `entries` are each reached through the entry the declaring file
            // exports.
            IrExpr::EnumEntry { classifier, name } => {
                self.dependency_enum_constant(classifier, &name)
            }
            IrExpr::EnumValues { classifier } => self.dependency_enum_member(
                classifier,
                krusty::backend::enums::StaticMember::Values,
                None,
            ),
            IrExpr::EnumValueOf {
                classifier, arg, ..
            } => self.dependency_enum_member(
                classifier,
                krusty::backend::enums::StaticMember::ValueOf,
                Some(arg),
            ),
            IrExpr::EnumEntries { classifier } => self.dependency_enum_member(
                classifier,
                krusty::backend::enums::StaticMember::Entries,
                None,
            ),
            IrExpr::EnumConstant {
                name,
                ordinal,
                construction,
                published,
                ..
            } => self.enum_constant(&name, ordinal, construction, published),
            IrExpr::EnumAllocation { instance, .. } => self.enum_allocation(instance),
            IrExpr::EnumEntriesList { values, .. } => self.enum_entries_list(values),
            IrExpr::NoSuchEnumConstant { name, .. } => self.no_such_enum_constant(name),
            IrExpr::EnclosingInstance {
                receiver, inner, ..
            } => self.enclosing_instance(receiver, inner),
            // `name` and `ordinal` are `kotlin.Enum`'s, and an enum constant answers both from the
            // storage that base contributes.
            IrExpr::Checked(ref checked_op)
                if let IrCheckedOperation::ExternalPropertyRead {
                    target,
                    receiver: Some(receiver),
                    ..
                } = &**checked_op
                    && let Some(member) =
                        krusty::backend::enums::base_member(self.file.callables, *target) =>
            {
                self.enum_member(member, *receiver)
            }
            IrExpr::Checked(ref checked_op)
                if let IrCheckedOperation::ExternalPropertyRead {
                    target,
                    receiver: Some(receiver),
                    ..
                } = &**checked_op
                    && self.reads_reference_slot(*target) =>
            {
                self.reference_property(*target, *receiver)
                    .expect("the selected getter role was checked by the guard")
            }
            // `k.simpleName` / `k.qualifiedName`: the descriptor's own Kotlin name.
            IrExpr::Checked(ref checked_op)
                if let IrCheckedOperation::ExternalPropertyRead {
                    target,
                    receiver: Some(receiver),
                    ..
                } = &**checked_op
                    && self.class_name_accessor(*target).is_some() =>
            {
                let symbol = self
                    .class_name_accessor(*target)
                    .expect("checked by the guard");
                self.class_name(symbol, *receiver)
            }
            // `t.classifier` / `t.isMarkedNullable`: read off a `typeOf` object.
            IrExpr::Checked(ref checked_op)
                if let IrCheckedOperation::ExternalPropertyRead {
                    target,
                    receiver: Some(receiver),
                    ..
                } = &**checked_op
                    && self.type_of_member_of(*target).is_some() =>
            {
                let member = self
                    .type_of_member_of(*target)
                    .expect("checked by the guard");
                self.type_of_member(member, *target, *receiver)
            }
            // `e.message`: the one field a runtime `Throwable` carries.
            IrExpr::Checked(ref checked_op)
                if let IrCheckedOperation::ExternalPropertyRead {
                    target,
                    receiver: Some(receiver),
                    ..
                } = &**checked_op
                    && self.throwable_field(*target).is_some() =>
            {
                let symbol = self.throwable_field(*target).expect("just matched");
                if self.file.overrides_a_throwable_accessor {
                    return Err(declined!(
                        "a read of `Throwable.{}` in a file that overrides one",
                        if symbol == "kt_throwable_cause" {
                            "cause"
                        } else {
                            "message"
                        }
                    ));
                }
                self.throwable_field_read(symbol, *receiver)
            }
            // A getter the provider realizes as an exact operation reads as its call does.
            IrExpr::Checked(ref checked_op)
                if let IrCheckedOperation::ExternalPropertyRead {
                    target,
                    receiver: Some(receiver),
                    result,
                    ..
                } = &**checked_op
                    && let Some(getter) = self.operation_getter(*target) =>
            {
                self.realized_operation_call(id, getter, Some(*receiver), &[], None, *result)
                    .expect("the guard selected a getter with an exact operation")
            }
            // `array.size` read through its getter, as an expanded library body reads it.
            IrExpr::Checked(ref checked_op)
                if let IrCheckedOperation::ExternalPropertyRead {
                    target,
                    receiver: Some(receiver),
                    result,
                    ..
                } = &**checked_op
                    && self.is_array_size(*target) =>
            {
                self.intrinsic(IrIntrinsic::ArraySize, *result, Some(*receiver), &[])
            }
            IrExpr::Checked(ref checked_op)
                if let IrCheckedOperation::ExternalPropertyRead {
                    target,
                    receiver: Some(receiver),
                    result,
                    ..
                } = &**checked_op
                    && self.is_unsigned_storage_read(*target) =>
            {
                self.unsigned_storage_read(*receiver, *result)
            }
            // `cs.length` where the receiver is typed `CharSequence`: a string, on this target.
            IrExpr::Checked(ref checked_op)
                if let IrCheckedOperation::ExternalPropertyRead {
                    target,
                    receiver: Some(receiver),
                    ..
                } = &**checked_op
                    && self.is_text_length(*target) =>
            {
                self.text_length(*receiver)
            }
            IrExpr::Checked(ref checked_op)
                if let IrCheckedOperation::ExternalPropertyRead {
                    target,
                    receiver: Some(receiver),
                    ..
                } = &**checked_op
                    && self.external_getter_is_indices(*target) =>
            {
                self.indices(*receiver)
            }
            IrExpr::Checked(ref checked_op)
                if let IrCheckedOperation::ExternalPropertyRead {
                    target,
                    receiver: Some(receiver),
                    result,
                    ..
                } = &**checked_op
                    && self.range_getter(*target, *receiver).is_some() =>
            {
                let (owner, name) = self
                    .range_getter(*target, *receiver)
                    .expect("checked by the guard");
                self.range_property_through_implementors(*target, owner, &name, *receiver, *result)
            }
            IrExpr::Checked(ref checked_op)
                if let IrCheckedOperation::ExternalPropertyRead {
                    target,
                    receiver: Some(receiver),
                    ..
                } = &**checked_op
                    && (self.lazy_getter(*target, *receiver).is_some()
                        || self.pair_getter(*target, *receiver).is_some()) =>
            {
                let name = self
                    .lazy_getter(*target, *receiver)
                    .or_else(|| self.pair_getter(*target, *receiver))
                    .expect("checked by the guard");
                match self.list_property_member(&name, *receiver, any()) {
                    Some(realized) => realized,
                    None => Err(declined!("`{name}` of a receiver that answers none of it")),
                }
            }
            IrExpr::Checked(ref checked_op)
                if let IrCheckedOperation::ExternalPropertyRead {
                    target,
                    receiver: Some(receiver),
                    ..
                } = &**checked_op
                    && self.indexed_value_getter(*target, *receiver).is_some() =>
            {
                let name = self
                    .indexed_value_getter(*target, *receiver)
                    .expect("checked by the guard");
                let answer = lists::indexed_value_getter_ty(&name);
                match self.list_property_member(&name, *receiver, answer) {
                    Some(realized) => realized,
                    None => Err(declined!(
                        "`{name}` of a receiver that is not an indexed value"
                    )),
                }
            }
            IrExpr::Checked(ref checked_op)
                if let IrCheckedOperation::ExternalPropertyRead {
                    target,
                    receiver: Some(receiver),
                    ..
                } = &**checked_op
                    && self.list_getter(*target, *receiver).is_some() =>
            {
                let name = self
                    .list_getter(*target, *receiver)
                    .expect("checked by the guard");
                match self.list_property_member(&name, *receiver, Ty::Int) {
                    Some(realized) => realized,
                    None => Err(declined!("`{name}` of a receiver that is not a collection")),
                }
            }
            IrExpr::Checked(ref checked_op)
                if let IrCheckedOperation::ExternalPropertyRead {
                    target,
                    receiver: Some(receiver),
                    ..
                } = &**checked_op
                    && self.map_getter(*target, *receiver).is_some() =>
            {
                let property = self
                    .map_getter(*target, *receiver)
                    .expect("checked by the guard");
                match self.map_property_member(property, *receiver, property.answer()) {
                    Some(realized) => realized,
                    None => Err(declined!(
                        "`{}` of a receiver that is not a map",
                        property.name()
                    )),
                }
            }
            IrExpr::Checked(ref checked_op)
                if matches!(
                    &**checked_op,
                    IrCheckedOperation::ExternalPropertyRead { .. }
                        | IrCheckedOperation::ExternalPropertyWrite { .. }
                ) =>
            {
                self.dependency_interface_property(checked_op)
                    .unwrap_or_else(|| Err(self.describe_declined(self.file.ir.expr(id)).into()))
            }
            IrExpr::Checked(ref checked_op)
                if let IrCheckedOperation::PropertyRead {
                    target,
                    dispatch_receiver,
                    extension_receiver,
                    context_arguments,
                    ..
                } = &**checked_op =>
            {
                if extension_receiver.is_some() || !context_arguments.is_empty() {
                    return self.receiver_property(
                        target,
                        *dispatch_receiver,
                        *extension_receiver,
                        context_arguments,
                        None,
                    );
                }
                if self.file.is_imported_property(target)
                    && !self.has_property_layout_at(id, target)
                {
                    return self.module_property_read(target, *dispatch_receiver, &[]);
                }
                match self.checked_property_at(id, target) {
                    Ok(objects::CheckedProperty::Member(class, index)) => {
                        self.property_read(class, index, *dispatch_receiver)
                    }
                    Ok(objects::CheckedProperty::TopLevel) => self.top_level_read(target),
                    Err(reason) => Err(reason),
                }
            }
            IrExpr::Checked(ref checked_op)
                if let IrCheckedOperation::PropertyReference { .. } = &**checked_op =>
            {
                self.property_reference(id)
            }
            IrExpr::LocalDelegateAccess(access) => self.local_delegate_access(access),
            IrExpr::LocalPropertyReference(_) => self.local_property_reference(id),
            IrExpr::KClassLiteral {
                classifier, value, ..
            } => self.class_literal(id, classifier, value),
            IrExpr::Checked(ref checked_op)
                if let IrCheckedOperation::RangeConstruction {
                    operation,
                    start,
                    start_type,
                    end,
                    end_type,
                    result,
                    ..
                } = &**checked_op =>
            {
                self.range_construction(*operation, *start, *start_type, *end, *end_type, *result)
            }
            IrExpr::Checked(ref checked_op)
                if let IrCheckedOperation::IllegalProgressionStep { step } = &**checked_op =>
            {
                self.illegal_progression_step(*step)
            }
            IrExpr::LateinitCheck { operand, name } => self.lateinit_check(operand, &name),
            IrExpr::Throw { operand } => self.throw(operand),
            IrExpr::Try {
                body,
                catches,
                finally,
                result,
            } => self.try_catch(body, &catches, finally, result),
            IrExpr::Checked(ref checked_op)
                if let IrCheckedOperation::AtomicField {
                    operation,
                    receiver,
                    class,
                    index,
                    operands,
                } = &**checked_op =>
            {
                self.atomic_field(*operation, *receiver, *class, *index, operands)
            }
            IrExpr::Checked(ref checked_op)
                if let IrCheckedOperation::AtomicArrayElement {
                    operation,
                    array,
                    index,
                    operands,
                } = &**checked_op =>
            {
                self.atomic_array_element(*operation, *array, *index, operands)
            }
            IrExpr::Return(_)
            | IrExpr::Variable { .. }
            | IrExpr::SetValue { .. }
            | IrExpr::While { .. }
            | IrExpr::Break { .. }
            | IrExpr::Continue { .. }
            | IrExpr::SetField { .. }
            | IrExpr::SetStatic { .. } => {
                self.statement(id)?;
                Ok(None)
            }
            IrExpr::Checked(ref checked_op)
                if matches!(&**checked_op, IrCheckedOperation::PropertyWrite { .. }) =>
            {
                self.statement(id)?;
                Ok(None)
            }
            IrExpr::Checked(ref checked_op)
                if let Some(read) = self.dependency_interface_getter(checked_op) =>
            {
                read
            }
            other => Err(self.describe_declined(&other).into()),
        }
    }

    /// The declining phrase for a node this generator does not lower.
    ///
    /// `describe` reads the node's shape and nothing else, which is right for most of them. A
    /// dependency PROPERTY is the exception: every one arrives as the same
    /// `Checked(ExternalPropertyRead)`, so the backlog lumped eighteen unrelated properties —
    /// `Double.Companion.MAX_VALUE`, `System.out`, `UIntArray.indices` — under one row and could
    /// not be worked from, which is exactly what `describe`'s own comment warns against. The
    /// frozen selected-declaration facts know the owner and the name, so they are stated the way a
    /// declining CALL already states its callee.
    fn describe_declined(&self, node: &IrExpr) -> String {
        let named = match node {
            IrExpr::Checked(checked_op)
                if let IrCheckedOperation::ExternalPropertyRead { target, .. } = &**checked_op =>
            {
                self.external_property_name(*target)
                    .map(|name| ("read", name))
            }
            IrExpr::Checked(checked_op)
                if let IrCheckedOperation::ExternalPropertyWrite { target, .. } = &**checked_op =>
            {
                self.external_property_name(*target)
                    .map(|name| ("write", name))
            }
            _ => None,
        };
        match named {
            Some((access, name)) => format!("a {access} of the property `{name}`"),
            // A target absent from the checked file's frozen facts is a different gap from an
            // unimplemented property, so it keeps the shape-only phrasing rather than borrowing a
            // name it does not have.
            None => describe(node),
        }
    }

    /// `owner.name` for a dependency property, from the frozen selected-declaration facts.
    fn external_property_name(&self, target: krusty::fir::ExternalPropertyId) -> Option<String> {
        let property = self.file.callables.property(target)?;
        let getter = self.file.callables.callable(property.getter)?;
        Some(format!(
            "{}.{}",
            getter.physical_owner.render(),
            property.name
        ))
    }

    fn constant(&mut self, constant: &IrConst) -> Result<Value, Unsupported> {
        Ok(match constant {
            IrConst::Boolean(value) => self.builder.ins().iconst(types::I8, i64::from(*value)),
            // Common IR hands over the unsigned VALUE and its checked type; the carrier is this
            // backend's to choose, and it carries an unsigned value as the machine integer its
            // value class wraps. So 200u is the 8-bit pattern that reads as -56 signed, which is
            // what every comparison, widening and `toString` in `unsigned.rs` already expects.
            IrConst::UByte(value) => self
                .builder
                .ins()
                .iconst(types::I8, i64::from(*value as i8)),
            IrConst::UShort(value) => self
                .builder
                .ins()
                .iconst(types::I16, i64::from(*value as i16)),
            IrConst::UInt(value) => self
                .builder
                .ins()
                .iconst(types::I32, i64::from(*value as i32)),
            IrConst::ULong(value) => self.builder.ins().iconst(types::I64, *value as i64),
            IrConst::Byte(value) => self.builder.ins().iconst(types::I8, i64::from(*value)),
            IrConst::Short(value) => self.builder.ins().iconst(types::I16, i64::from(*value)),
            IrConst::Char(value) => self.builder.ins().iconst(types::I16, i64::from(*value)),
            IrConst::Int(value) => self.builder.ins().iconst(types::I32, i64::from(*value)),
            IrConst::Long(value) => self.builder.ins().iconst(types::I64, *value),
            IrConst::Float(value) => self.builder.ins().f32const(*value),
            IrConst::Double(value) => self.builder.ins().f64const(*value),
            IrConst::Null => self.builder.ins().iconst(types::I64, 0),
            IrConst::String(value) => {
                // Kotlin admits unpaired surrogates; UTF-8 does not encode them and the runtime is
                // UTF-8, so such a literal is declined rather than mangled.
                let Some(text) = value.as_str() else {
                    return Err("a string constant containing an unpaired surrogate".into());
                };
                self.string_literal(text.as_bytes())?
            }
        })
    }

    /// A string object for a literal's bytes.
    /// One of `kotlin.test`'s assertions; see `intrinsics::assertion_call`.
    ///
    /// The message is a `String?` the caller may leave out, and the runtime takes `null` for the
    /// form without one — so the shape is fixed and only its last operand varies.
    fn assertion(
        &mut self,
        symbol: &str,
        compared: usize,
        args: &[u32],
    ) -> Result<Option<Value>, Unsupported> {
        // `assertTrue`/`assertFalse` ask about a `Boolean` and take it as one; every other
        // assertion compares its operands STRUCTURALLY and takes them boxed.
        //
        // The SYMBOL is what decides, not the parameter type. `assertEquals` is generic, so
        // `assertEquals(true, true)` has `Boolean` as its first parameter after substitution —
        // and reading that handed two raw machine values to an entry point that reads them as
        // references, which dereferenced 1 as a pointer.
        let value = if matches!(symbol, "kt_assert_true" | "kt_assert_false") {
            Ty::Boolean
        } else {
            Ty::nullable(Ty::obj("kotlin/Any"))
        };
        // Whether a message was WRITTEN, which the declaration cannot say: `message` is defaulted,
        // so a call that leaves it out still names the declaration that has it.
        let has_message = args.len() > compared;
        if args.len() < compared {
            return Err(declined!(
                "a `kotlin.test` assertion missing an operand (`{symbol}`)"
            ));
        }
        let mut operands = Vec::with_capacity(compared + 1);
        let mut carried = Vec::with_capacity(compared + 1);
        for argument in &args[..compared] {
            let Some(operand) = self.coerce(*argument, value)? else {
                return Ok(None);
            };
            operands.push(operand);
            carried.push(value);
        }
        let message = if has_message {
            match self.coerce(args[compared], Ty::nullable(Ty::String))? {
                Some(text) => text,
                None => return Ok(None),
            }
        } else {
            // Kotlin's `null` message: the form written without one.
            self.builder.ins().iconst(types::I64, 0)
        };
        if self.terminated {
            return Ok(None);
        }
        operands.push(message);
        carried.push(any());
        self.runtime_call(symbol, &carried, Ty::Unit, &operands)
    }

    /// A string literal, INTERNED: equal literals are one object, which is Kotlin's promise and
    /// observable through `===`. Building one where it is written would answer `false` for
    /// `"a" === "a"`, and would answer it for a function returning a literal too — every call
    /// allocating a new string.
    ///
    /// So the bytes get a slot alongside them, one per distinct text, and the runtime fills it on
    /// first use. The slot is the interning table: there is no lookup, because the generator
    /// already knows which literals are the same text.
    fn string_literal(&mut self, bytes: &[u8]) -> Result<Value, Unsupported> {
        let data = self.file.string_data(bytes)?;
        let slot = self.file.string_object_slot(bytes)?;
        let global = self
            .file
            .module
            .declare_data_in_func(data, self.builder.func);
        let pointer = self.builder.ins().symbol_value(types::I64, global);
        let length = self.builder.ins().iconst(types::I32, bytes.len() as i64);
        let slot = self
            .file
            .module
            .declare_data_in_func(slot, self.builder.func);
        let slot = self.builder.ins().symbol_value(types::I64, slot);
        let string = self.runtime_call(
            "kt_string_literal",
            &[Ty::obj("kotlin/Any"), Ty::Int, Ty::obj("kotlin/Any")],
            Ty::String,
            &[pointer, length, slot],
        )?;
        Ok(string.expect("`kt_string_literal` returns a string"))
    }

    /// A string template: each part rendered by the runtime and joined left to right.
    fn concat(&mut self, parts: &[u32]) -> Result<Option<Value>, Unsupported> {
        let Some((first, rest)) = parts.split_first() else {
            return self.string_literal(b"").map(Some);
        };
        let mut joined = self.reference(*first)?;
        if rest.is_empty() {
            // A lone `"$x"` is `x.toString()`.
            return self.runtime_call("kt_to_string", &[any()], Ty::String, &[joined]);
        }
        for part in rest {
            let part = self.reference(*part)?;
            if self.terminated {
                return Ok(None);
            }
            joined = self
                .runtime_call(
                    "kt_string_plus",
                    &[any(), any()],
                    Ty::String,
                    &[joined, part],
                )?
                .expect("`kt_string_plus` returns a string");
        }
        Ok(Some(joined))
    }

    /// One field's contribution to a data class's `hashCode`, which is the field's own `hashCode`,
    /// except that an ARRAY field contributes its contents' hash, as kotlinc's does.
    ///
    /// Kotlin's answer for each primitive is fixed, and these are those answers rather than
    /// anything this generator is free to choose: a program can print a hash, and two programs
    /// that agree on everything else must agree on it. `Boolean` is 1231 or 1237 — arbitrary, and
    /// arbitrary in the same way everywhere. `Long` folds its halves together so the high word is
    /// not lost in the truncation to `Int`, and `Double` does the same to its bits. A `Float` is
    /// its bits. The smaller integers are themselves, widened.
    fn field_hash(&mut self, value: u32, ty: Ty) -> Result<Option<Value>, Unsupported> {
        if self.carrier(ty) == Carrier::Ref {
            // Including a nullable primitive, which is a box and hashes through its own type.
            let value = self.reference(value)?;
            if self.terminated {
                return Ok(None);
            }
            return self.generated_property_hash(value, ty).map(Some);
        }
        let Some(operand) = self.coerce(value, ty)? else {
            return Err("a `Unit` data-class field".into());
        };
        if self.terminated {
            return Ok(None);
        }
        self.value_hash(operand, ty).map(Some)
    }

    /// The hash a generated `hashCode` takes of a property value already in hand. An array
    /// property hashes by its CONTENTS (`Arrays.hashCode`, which is `contentHashCode()`), not by
    /// the array's own identity `hashCode`; every other property hashes as [`Self::value_hash`]
    /// says. Equality of the same property stays the array's identity.
    pub(super) fn generated_property_hash(
        &mut self,
        operand: Value,
        ty: Ty,
    ) -> Result<Value, Unsupported> {
        if !ty.non_null().is_array() {
            return self.value_hash(operand, ty);
        }
        Ok(self
            .runtime_call("kt_array_content_hash_code", &[any()], Ty::Int, &[operand])?
            .expect("`kt_array_content_hash_code` returns an Int"))
    }

    /// The hash of a value already in hand, by the same rules.
    pub(super) fn value_hash(&mut self, operand: Value, ty: Ty) -> Result<Value, Unsupported> {
        // A value class hashes as the value it holds, by the rule for THAT value's type.
        let ty = self.file.values.project(ty);
        if self.carrier(ty) == Carrier::Ref {
            return Ok(self
                .runtime_call("kt_hash_code", &[any()], Ty::Int, &[operand])?
                .expect("`kt_hash_code` returns an Int"));
        }
        let hash = match ty.non_null() {
            Ty::Boolean => {
                let yes = self.builder.ins().iconst(types::I32, 1231);
                let no = self.builder.ins().iconst(types::I32, 1237);
                let zero = self.builder.ins().iconst(types::I8, 0);
                let set = self.builder.ins().icmp(IntCC::NotEqual, operand, zero);
                self.builder.ins().select(set, yes, no)
            }
            // An unsigned integer hashes as the SIGNED value it wraps, because that is what
            // Kotlin declares: `UByte` and `UShort` answer `data.toInt()` on their `Byte`/`Short`,
            // which sign-extends, `UInt` answers its `Int` unchanged, and `ULong` folds its `Long`
            // exactly as `Long` does. Nothing here may choose differently — a program can print a
            // hash, and two programs that agree on everything else must agree on it.
            Ty::Byte | Ty::Short | Ty::UByte | Ty::UShort => {
                self.builder.ins().sextend(types::I32, operand)
            }
            Ty::Char => self.builder.ins().uextend(types::I32, operand),
            Ty::Int | Ty::UInt => operand,
            Ty::Long | Ty::ULong => self.fold_to_int(operand),
            // A floating-point value hashes by `toBits()`, which is what makes `NaN`'s hash a
            // number at all: `Float` gives its 32 directly, and `Double` folds its 64 exactly as
            // `Long` does. Reading the bits is a reinterpretation, not a conversion, but
            // `toBits()` answers every `NaN` with the one canonical pattern, so the hash does too.
            Ty::Float => self.canonical_bits_of(operand, types::I32),
            Ty::Double => {
                let bits = self.canonical_bits_of(operand, types::I64);
                self.fold_to_int(bits)
            }
            other => return Err(declined!("a data-class field of type `{other:?}`")),
        };
        Ok(hash)
    }

    /// A floating-point value's BITS as an integer of the same width.
    ///
    /// A reinterpretation, not a conversion: a conversion would round, and rounding `NaN` loses the
    /// very distinction the rules that ask for these bits exist to preserve. Cranelift's `bitcast`
    /// takes an endianness rather than the ordinary memory flags — the two widths are the same
    /// register here, so `little` names a reinterpretation with no swap on every target krusty
    /// emits for.
    fn bits_of(&mut self, value: Value, clif: Type) -> Value {
        // ONLY the endianness: `bitcast` rejects every other flag, and the alignment and
        // non-trapping bits `trusted` carries are a memory access's business, which this is not.
        let flags = cranelift_codegen::ir::MemFlagsData::new()
            .with_endianness(cranelift_codegen::ir::Endianness::Little);
        self.builder.ins().bitcast(clif, flags, value)
    }

    /// `toBits()`: the value's bits, except that every `NaN` answers the canonical quiet `NaN`
    /// pattern (`0x7fc00000` for a `Float`, `0x7ff8000000000000` for a `Double`).
    fn canonical_bits_of(&mut self, value: Value, clif: Type) -> Value {
        let bits = self.bits_of(value, clif);
        let canonical = if clif == types::I32 {
            self.builder.ins().iconst(types::I32, 0x7fc0_0000)
        } else {
            self.builder.ins().iconst(types::I64, 0x7ff8_0000_0000_0000)
        };
        let is_nan = self.builder.ins().fcmp(FloatCC::Unordered, value, value);
        self.builder.ins().select(is_nan, canonical, bits)
    }

    /// `(value xor (value ushr 32)).toInt()` — how Kotlin folds 64 bits into a hash.
    fn fold_to_int(&mut self, value: Value) -> Value {
        let shift = self.builder.ins().iconst(types::I64, 32);
        let high = self.builder.ins().ushr(value, shift);
        let folded = self.builder.ins().bxor(value, high);
        self.builder.ins().ireduce(types::I32, folded)
    }

    /// Whether two data-class fields are equal, which is `equals`, not `==` on the machine.
    ///
    /// A reference field is the runtime's null-safe `equals`, which is Kotlin's. A floating-point
    /// field compares by its BITS, which is the opposite of what the comparison instruction
    /// answers in both directions: `NaN` equals `NaN`, and `0.0` does not equal `-0.0`.
    fn field_equals(
        &mut self,
        left: u32,
        right: u32,
        ty: Ty,
    ) -> Result<Option<Value>, Unsupported> {
        if self.carrier(ty) != Carrier::Ref {
            let left = self.coerce(left, ty)?;
            let right = self.coerce(right, ty)?;
            if self.terminated {
                return Ok(None);
            }
            let (Some(left), Some(right)) = (left, right) else {
                return Err("a `Unit` data-class field".into());
            };
            return self.values_equal(left, right, ty).map(Some);
        }
        let left = self.reference(left)?;
        let right = self.reference(right)?;
        if self.terminated {
            return Ok(None);
        }
        self.values_equal(left, right, ty).map(Some)
    }

    /// Whether two values already in hand are `equals`, by the same rules.
    /// Two strings, concatenated.
    pub(super) fn join(&mut self, left: Value, right: Value) -> Result<Value, Unsupported> {
        Ok(self
            .runtime_call("kt_string_plus", &[any(), any()], any(), &[left, right])?
            .expect("`kt_string_plus` returns a string"))
    }

    pub(super) fn values_equal(
        &mut self,
        left: Value,
        right: Value,
        ty: Ty,
    ) -> Result<Value, Unsupported> {
        // A value class compares by the value it holds, by the rule for THAT value's type.
        let ty = self.file.values.project(ty);
        if self.carrier(ty) != Carrier::Ref {
            // `Double.equals` is not `==`: it reads the bits, so `NaN` equals itself and the two
            // zeroes are distinct. Comparing the reinterpreted integers is exactly that rule, and
            // it is the rule Kotlin's own `equals` states — `==` on the machine answers the other
            // way round on both of those values.
            if matches!(ty.non_null(), Ty::Float | Ty::Double) {
                let clif = if ty.non_null() == Ty::Float {
                    types::I32
                } else {
                    types::I64
                };
                let left = self.bits_of(left, clif);
                let right = self.bits_of(right, clif);
                return Ok(self.builder.ins().icmp(IntCC::Equal, left, right));
            }
            return Ok(self.builder.ins().icmp(IntCC::Equal, left, right));
        }
        Ok(self
            .runtime_call("kt_equals", &[any(), any()], Ty::Boolean, &[left, right])?
            .expect("`kt_equals` returns a Boolean"))
    }

    /// Arguments coerced to the parameter carriers they are passed as.
    fn arguments(&mut self, args: &[u32], parameters: &[Ty]) -> Result<Vec<Value>, Unsupported> {
        let mut values = Vec::with_capacity(args.len());
        for (index, argument) in args.iter().enumerate() {
            let value = match parameters.get(index) {
                Some(ty) => self.coerce(*argument, parameter_slot(*ty))?,
                None => self.expression(*argument)?,
            };
            if self.terminated {
                return Ok(values);
            }
            let Some(value) = value else {
                return Err("a `Unit` argument".into());
            };
            values.push(value);
        }
        Ok(values)
    }
}

/// `Any?`: the type every runtime reference parameter is declared as.
fn any() -> Ty {
    Ty::nullable(Ty::obj("kotlin/Any"))
}

/// The type a parameter declared `ty` is passed as. A `Unit` parameter is passed the `Unit`
/// instance in a reference slot, as kotlinc passes it: the argument is evaluated, and the callee
/// receives the singleton.
fn parameter_slot(ty: Ty) -> Ty {
    if ty == Ty::Unit {
        any()
    } else {
        ty
    }
}

fn callee_kind(callee: &Callee) -> &'static str {
    match callee {
        Callee::Local(_) => "local",
        Callee::ClassStatic { .. }
        | Callee::ClassStaticWithDefaults { .. }
        | Callee::ClassStaticDefault { .. } => "class-static",
        Callee::LocalDefault(_) | Callee::LocalWithDefaults { .. } => "defaulted",
        Callee::Intrinsic { .. } => "intrinsic",
        Callee::CrossFile { .. } => "cross-file",
        Callee::Module { .. }
        | Callee::ModuleWithDefaults { .. }
        | Callee::ModuleDefaultEntry { .. }
        | Callee::ModuleConstructorDefaultEntry { .. } => "same-module",
        Callee::External { .. } => "dependency",
        Callee::Static { .. } => "static",
        Callee::Virtual { .. } => "virtual",
        Callee::Super { .. } => "super",
        Callee::ValueClassAdapter { .. } => "value-class adapter",
        Callee::Special { .. } => "special",
    }
}

/// A short phrase naming the construct, for the declining diagnostic.
fn describe(node: &IrExpr) -> String {
    // A CHECKED callable reference is one whose invocation common lowering did not turn into an
    // adapter, so the target is what says which piece of work it is. Reporting the node alone put
    // every one of them under one line of the backlog, which cannot be worked from.
    if let IrExpr::CallableReference(reference) = node {
        use krusty::ir::IrCallableReferenceTarget as Target;
        return match &reference.target {
            Target::Module(_) => {
                "a reference to a declaration of this file, kept as a reflection value".to_string()
            }
            Target::Constructor { .. } => "a reference to a CONSTRUCTOR".to_string(),
            Target::External { .. } => "a reference to a DEPENDENCY declaration".to_string(),
            Target::Classifier { .. } => {
                "a reference to a classifier's implicit member".to_string()
            }
            Target::Local { .. } => "a reference to a local declaration".to_string(),
            Target::FunctionValueConversion { .. } => {
                "a reference adapting another function value".to_string()
            }
            Target::FunctionInvoke => {
                "a reference to a function value's `invoke` declaration".to_string()
            }
            Target::Property(_) => "a property reference read as a function value".to_string(),
        };
    }
    // The first two identifiers, not one: `Checked(Call { … })` and `Checked(PropertyRead { … })`
    // are different pieces of work, and a backlog that lumps them together cannot be worked from.
    let debug = format!("{node:?}");
    let mut identifiers = debug
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|piece| !piece.is_empty());
    let head = identifiers.next().unwrap_or("expression");
    match (head, identifiers.next()) {
        ("Checked", Some(operation)) => format!("`Checked({operation})`"),
        _ => format!("`{head}`"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cranelift_codegen::ir::ArgumentExtension;

    #[test]
    fn a_nullable_primitive_is_carried_as_a_reference() {
        assert_eq!(machine_carrier(Ty::Int), Carrier::Scalar(types::I32, true));
        assert_eq!(
            machine_carrier(Ty::nullable(Ty::Int)),
            Carrier::Ref,
            "`Int?` must represent `null`, so it boxes exactly as it does on the JVM"
        );
        assert_eq!(machine_carrier(Ty::Unit), Carrier::Void);
        assert_eq!(machine_carrier(Ty::String), Carrier::Ref);
    }

    #[test]
    fn narrow_scalars_extend_to_the_c_abi_by_their_kotlin_signedness() {
        // `Byte` is signed and `Char` is not; passing either to the runtime in a 32-bit register
        // must extend it the way the C prototype's type does, or `kt_println_char('é')` prints a
        // negative code point.
        assert!(
            machine_carrier(Ty::Byte).abi_param().unwrap().extension == ArgumentExtension::Sext
        );
        assert!(
            machine_carrier(Ty::Char).abi_param().unwrap().extension == ArgumentExtension::Uext
        );
        assert!(
            machine_carrier(Ty::Boolean).abi_param().unwrap().extension == ArgumentExtension::Uext
        );
        assert!(machine_carrier(Ty::Int).abi_param().unwrap().extension == ArgumentExtension::None);
    }

    #[test]
    fn only_a_verified_build_runs_the_cranelift_verifier() {
        let target = NativeTarget::host().expect("a supported host");
        assert!(!isa_for(target, false).unwrap().flags().enable_verifier());
        assert!(isa_for(target, true).unwrap().flags().enable_verifier());
    }
}

/// The interface member numbers one source module's files take beyond the module's own, shared
/// by every file of it: what keeps one stub number naming one member module-wide.
#[derive(Debug, Default)]
pub(crate) struct ModuleInterfaceNumbers {
    /// The numbers installed interfaces' members and dependency members draw from.
    pub(crate) extended: krusty::backend::class_tables::module_interfaces::ExtendedNumbers,
    /// The number of each dependency interface member a file calls, by its interface identity.
    pub(crate) dependency: HashMap<Vec<u8>, u32>,
}
