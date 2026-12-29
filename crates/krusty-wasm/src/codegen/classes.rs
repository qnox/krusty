//! The WasmGC form of one file's classes, built on the shared class tables
//! (`krusty::backend::class_tables`): a struct type per class, a dispatch-table type per class and
//! one instance of it, and the functions every class needs beyond its methods.
//!
//! **Objects.** A class's struct is `$Identified`'s two fields — the dispatch table, then the
//! object's identity hash — then the fields of the base no file declares: `kotlin.Enum`'s for an
//! enum class, Throwable storage for a class extending a runtime exception. The fields of its
//! superclasses in this file follow, root first, then its own: the tables' field order.
//! It is declared a subtype of its superclass's struct, so `ref.test` and `ref.cast` answer `is` and
//! `as` along the class hierarchy directly.
//!
//! **Superclasses of earlier files.** A class whose superclass an earlier file of the source module
//! laid out extends that file's record of it (`super::laid_out_classes`): its struct begins with the
//! recorded fields after the identity prefix, its table repeats the recorded slot types and holds
//! the recorded function wherever the class overrides nothing (`Slot::Inherited`). Every class this
//! file lays out is recorded in turn.
//!
//! **Tables.** A class's table is a struct with one immutable field per slot of its shared table,
//! each a typed function reference, and the interface table and the class's type information
//! record after `kotlin.Any`'s three
//! (`super::super::objects::slot_field`). It is declared a subtype of its superclass's table, or of
//! `$FunctionTable` for a root class. That common prefix adds the erased function-value entry;
//! ordinary classes leave it null, while classes implementing `FunctionN` carry a checked bridge
//! there. A slot a table does not type is `funcref` and null. A class that
//! inherits `kotlin.Any`'s own `hashCode` gets its identity hash; one that inherits `toString` gets
//! `kotlin.Enum`'s, its `name`, `kotlin.Throwable`'s for a class extending a runtime exception, or
//! otherwise `kotlin.Any`'s default rendering. Both defaults print the name Kotlin gives the source
//! class (`krusty::backend::class_names::source_class_names`). A compiler-generated class has no
//! such name, so its slot holds the trap of a member with no body, and [`FileClasses::realizes`]
//! says so.
//!
//! **Interfaces.** Interface members are numbered once for the module, from the declaration
//! headers (`class_tables::module_interfaces`), and kept out of the class tables: a call through
//! one goes to the member's stub, which the finished module writes from every class's
//! implementations (`super::super::interface_dispatch`, `super::interface_implementations`).
//!
//! **Refusals.** Anything this form does not cover declines by name: a class kind other than an
//! ordinary class, interface or `object`, a superclass declared in a file not laid out yet, and an
//! `invoke` whose function-type signature needs a bridge in a class table.
//!
//! **Bridges.** An override whose representation differs from the base member it overrides
//! (`Derived : Base<Int>` returning an `i32` where `Base<T>` returns a reference) stands in the
//! base's slot through a bridge: a function of the base's signature that converts each operand
//! and dispatches through the override's own slot (see `Slot::Bridge`). A property accessor is
//! bridged the same way (`Slot::AccessorBridge`): `override val value: String` stands in for
//! `Holder<String?>.value: T & Any`, whose getter answers a reference.

use super::laid_out_classes::PlannedLayout;
use krusty::fx_hash::HashMap;

use krusty::backend::class_names::source_class_names;
use krusty::backend::class_tables::argument_checks::{
    checked_entries, overriding_types, CheckedEntries, CheckedEntry, TablePlaces,
};
use krusty::backend::class_tables::module_classes::ModuleClasses;
use krusty::backend::class_tables::module_slots::ModuleSlotPlan;
use krusty::backend::class_tables::{
    self, AnyMember, LaidOutSuperclass, NumberedClassTables, Representation, Slot, SlotKey,
    ANY_SLOTS,
};
use krusty::backend::local_properties::RealizedLocalPropertyAccess;
use krusty::backend::BackendClassifierSource;
use krusty::fir::{CallableId, PropertyId, ResolvedPropertyOverrideTarget};
use krusty::ir::{ClassId, FunId, IrFile, IrLocalPropertyLayout};
use krusty::types::{Ty, TypeName};

use super::super::encode::{
    Code, CompositeType, FieldType, HeapType, Module, StorageType, SubType, ValType,
};
use super::super::exception_transport::ExceptionTransport;
use super::super::identity::PREFIX_FIELDS;
use super::super::interface_dispatch::{ClassRef, MemberRef};
use super::super::objects::{immutable, ObjectRoot, ITABLE_FIELD, REFERENCE};
use super::super::runtime::Runtime;
use super::laid_out_classes::{DependencyImplementation, LaidOutClass, LaidOutClasses, Placed};
use super::lower::{
    carrier, cell_reference, parameter_carrier, parameter_carrier_of, Unsupported, STRING,
};

mod constructor_prefix;
mod published_slots;
pub(super) use constructor_prefix::enclosing_field;

#[cfg(test)]
mod annotation_class_tests;
#[cfg(test)]
mod companion_construction_tests;
#[cfg(test)]
mod constructor_prefix_tests;

/// How the WasmGC form carries values, as the shared tables ask it.
pub(super) struct WasmRepresentation<'a> {
    pub(super) classifiers: &'a dyn BackendClassifierSource,
    pub(super) callables: &'a krusty::backend::CheckedBackendCallables,
}

impl Representation for WasmRepresentation<'_> {
    fn same(&self, a: Ty, b: Ty) -> bool {
        a == b
            || match (carrier(a), carrier(b)) {
                (Ok(a), Ok(b)) => a == b,
                _ => false,
            }
    }

    /// `kotlin.Enum` is a base no file declares: its `name` and `ordinal` are the `$Enum` struct's
    /// ([`ObjectRoot::enum_base`]). So is a runtime exception class: its message and cause are its
    /// runtime struct's ([`super::super::exception_transport`]).
    fn owns_base(&self, superclass: TypeName) -> bool {
        superclass == krusty::types::wk::kotlin_enum()
            || is_runtime_exception(self.classifiers, superclass)
    }

    fn runtime_exception_base(&self, superclass: TypeName) -> bool {
        is_runtime_exception(self.classifiers, superclass)
    }

    fn dependency_callable(
        &self,
        callable: krusty::fir::ExternalCallableId,
    ) -> Option<&krusty::backend::BackendCallableFact> {
        self.callables.callable(callable)
    }
}

/// Whether `classifier` is a runtime exception class: one whose authenticated declaration gives it
/// the runtime's Throwable storage.
pub(super) fn is_runtime_exception(
    classifiers: &dyn BackendClassifierSource,
    classifier: TypeName,
) -> bool {
    classifiers
        .classifier(classifier)
        .is_some_and(|fact| fact.runtime_exception.is_some())
}

/// The base no file declares that a class's struct extends, through its superclasses of this file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum OwnedBase {
    /// `kotlin.Any`: only the dispatch table.
    None,
    /// `kotlin.Enum`: `$Enum`'s `name` and `ordinal`.
    Enum,
    /// A runtime exception class, by its runtime struct: its message and cause.
    Exception(u32),
}

/// A synthesized property accessor a table slot holds: the field it reads or writes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct Accessor {
    pub(super) class: ClassId,
    pub(super) field: u32,
    pub(super) setter: bool,
}

/// A representation bridge a table slot holds (see [`Slot::Bridge`] and [`Slot::AccessorBridge`]):
/// `class` is the class that introduced it, whose table type every receiver reaching the bridge
/// has.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(super) struct OverrideBridge {
    pub(super) class: ClassId,
    pub(super) member: BridgedMember,
    /// The type each operand after the receiver is tested against before it is converted, if any.
    pub(super) tested: Vec<Option<Ty>>,
}

/// The function `bridge` stands for, of the type `ty`: declared the first time it is named, and
/// defined with the file's bodies.
pub(super) fn bridge_function(
    module: &mut Module,
    bridges: &mut Vec<(OverrideBridge, u32, u32)>,
    bridge: OverrideBridge,
    ty: u32,
) -> u32 {
    if let Some((_, function, _)) = bridges.iter().find(|(known, ..)| *known == bridge) {
        return *function;
    }
    let function = module.declare();
    bridges.push((bridge, function, ty));
    function
}

/// The member a bridge wears the base's signature of, and where it forwards.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(super) enum BridgedMember {
    /// A method: the base method `declared`, forwarded through `target_slot` (see
    /// [`Slot::Bridge`]) to `target`.
    Method {
        declared: FunId,
        target_slot: Option<u32>,
        target: FunId,
    },
    /// A method of a base no file declares, wearing the carriers the base declares (see
    /// [`Slot::DeclaredBridge`]).
    DeclaredMethod {
        parameters: Box<[Ty]>,
        result: Ty,
        target_slot: Option<u32>,
        target: FunId,
    },
    /// A dependency interface's method that `target` overrides with a parameter that erases
    /// differently (`Comparable<T>.compareTo` reaching `Enum.compareTo(E)`) or with a collection
    /// special bridge guard: the bridge wears the member's `parameters`, checks each argument
    /// against its entry of `checks`, and forwards through `target_slot`, or calls `target` where
    /// the class holds no slot for it.
    CheckedDependencyMethod {
        parameters: Box<[Ty]>,
        /// The check each operand receives, as `IrFile::override_bridge_checks` selects.
        checks: Box<[krusty::ir::function_bridge_parameters::BridgeArgumentCheck]>,
        rejection: Option<super::laid_out_classes::BridgeRejection>,
        result: Ty,
        target_slot: Option<u32>,
        target: FunId,
    },
    /// A property accessor: the property type as the base declares it and as the implementation
    /// has it, forwarded through `target_slot` (see [`Slot::AccessorBridge`]).
    Accessor {
        declared: Ty,
        implemented: Ty,
        /// The operands between the receiver and the value, on each side.
        operands: Vec<(Ty, Ty)>,
        setter: bool,
        target_slot: u32,
    },
    /// A function a table entry enters, called with the operands of `declared` converted to those
    /// of `implemented`.
    Entered {
        declared: (Box<[Ty]>, Ty),
        implemented: (Box<[Ty]>, Ty),
        function: u32,
    },
    /// The erased `FunctionN.invoke` entry, forwarded through the concrete member slot.
    Function {
        arity: usize,
        target_slot: u32,
        target: FunId,
    },
}

impl BridgedMember {
    /// The bridge `entry` stands for, or `None` for an entry that is not one this form carries.
    fn of(entry: &Slot) -> Option<Self> {
        match entry.clone() {
            Slot::DeclaredBridge {
                parameters,
                result,
                target_slot,
                target,
            } => Some(Self::DeclaredMethod {
                parameters,
                result,
                target_slot,
                target,
            }),
            Slot::Bridge {
                declared,
                target_slot,
                target,
            } => Some(Self::Method {
                declared,
                target_slot,
                target,
            }),
            Slot::AccessorBridge {
                declared,
                implemented,
                operands,
                setter,
                target_slot,
            } => Some(Self::Accessor {
                declared,
                implemented,
                operands,
                setter,
                target_slot,
            }),
            Slot::FunctionBridge {
                arity,
                target_slot,
                target,
            } => Some(Self::Function {
                arity,
                target_slot,
                target,
            }),
            _ => None,
        }
    }
}

/// The lazily constructed instance of an `object` declaration.
#[derive(Clone, Copy, Debug)]
pub(super) struct Singleton {
    /// The global holding the instance once it is constructed, null before.
    pub(super) global: u32,
    /// `() -> instance`: constructs it on first use.
    pub(super) getter: u32,
}

/// The same-file property accesses common realization turned into member reads and writes, each
/// with the checked property it selected.
pub(super) type RealizedProperties = [RealizedLocalPropertyAccess];

/// One class's WasmGC form.
#[derive(Debug, Default)]
pub(super) struct ClassForm {
    /// The struct its instances are; `None` for an interface.
    pub(super) structure: Option<u32>,
    /// Its dispatch table's type; `None` for an interface.
    pub(super) table_type: Option<u32>,
    /// The global holding its dispatch table; `None` for a class with no instances of its own.
    pub(super) table: Option<u32>,
    pub(super) constructor: Option<u32>,
    /// Parallel to `IrClass::secondary_ctors`.
    pub(super) secondaries: Vec<u32>,
    pub(super) singleton: Option<Singleton>,
    /// The class as the program's interface dispatch knows it; `None` for a class with no
    /// instances of its own. An unsigned array class's is its runtime array object's.
    pub(super) record: Option<ClassRef>,
}

/// The WasmGC form of every class of one file.
pub(super) struct FileClasses {
    pub(super) tables: NumberedClassTables,
    pub(super) forms: Vec<ClassForm>,
    /// The function type of every typed slot, by class and slot; `None` for an untyped one.
    slot_types: Vec<Vec<Option<u32>>>,
    /// The synthesized accessors the tables hold — each with its function and that function's
    /// type — to be defined with the file's bodies.
    pub(super) accessors: Vec<(Accessor, u32, u32)>,
    /// The representation bridges the tables hold, each with its function and that function's
    /// type, likewise defined with the file's bodies.
    pub(super) bridges: Vec<(OverrideBridge, u32, u32)>,
    /// The entries of each class's interface table that test their arguments, by number.
    pub(super) interface_checks: Vec<HashMap<u32, CheckedEntry>>,
    /// The `equals`, `hashCode` and `toString` bodies an annotation class's table holds, each with
    /// its function and that function's type, defined over the class's members.
    pub(super) annotation_members: Vec<(ClassId, AnyMember, u32, u32)>,
    /// The checked property each realized member read or write (by expression) selected.
    properties: HashMap<u32, PropertyId>,
    /// The base no file declares that each class extends, itself or through its superclasses,
    /// whose fields lead its struct after the identity prefix.
    bases: Vec<OwnedBase>,
    /// The record of every superclass an earlier file laid out that a class here extends.
    laid_out: HashMap<TypeName, LaidOutClass>,
    /// The function each slot of each class's table holds; empty for an interface.
    entries: Vec<Vec<Option<u32>>>,
    /// Each class's struct, then every struct it is declared a subtype of, nearest first; empty
    /// for an interface.
    ancestors: Vec<Vec<u32>>,
    /// The function each class's interface table holds at each number that no class slot fills,
    /// as interface recording placed it.
    pub(super) interface_bodies: Vec<HashMap<u32, Placed>>,
    /// How each class implements each member of a dependency's interface, as interface recording
    /// found it.
    pub(super) dependency_implementations: Vec<Vec<(MemberRef, DependencyImplementation)>>,
    /// Checked callable arities, independent of whether their method adapters were emitted.
    pub(super) function_arities: Vec<Vec<usize>>,
    pub(super) suspend_function_arities: Vec<Vec<usize>>,
    /// Why a class with no instances of its own cannot be extended by a later file: what its
    /// table or interface entries needed that this form does not provide.
    pub(super) refusals: Vec<Option<Unsupported>>,
    /// Which of `kotlin.Any`'s members each class's table has a body for, by class and slot.
    realized: Vec<[bool; ANY_SLOTS as usize]>,
}

/// The functions of a file a laid-out record names: each function's index and type by `FunId`,
/// and the activation function of each class whose initialization does anything.
#[derive(Clone, Copy)]
pub(super) struct RecordedFunctions<'a> {
    pub(super) functions: &'a [Option<u32>],
    pub(super) signatures: &'a [Option<u32>],
    pub(super) activation_of: &'a dyn Fn(ClassId) -> Option<u32>,
}

impl FileClasses {
    /// The function type a call through `slot` of `class` takes.
    pub(super) fn slot_type(&self, class: ClassId, slot: u32) -> Option<u32> {
        self.slot_types[class as usize]
            .get(slot as usize)
            .copied()
            .flatten()
    }

    /// The function the table of `class` holds at `slot`, once the table is realized.
    pub(super) fn realized_entry(&self, class: ClassId, slot: u32) -> Option<u32> {
        self.entries[class as usize]
            .get(slot as usize)
            .copied()
            .flatten()
    }

    /// The struct field holding field `index` of `class`.
    pub(super) fn field(&self, class: ClassId, index: u32) -> u32 {
        PREFIX_FIELDS + self.base_fields(class) + self.tables.table(class).first_field + index
    }

    /// Whether instances of `class` can reach a slot with no body. A declaration-only layout
    /// has no runtime dispatch record: its entries can be inherited, but are not objects a call
    /// can receive. Each concrete subclass is checked through its own record and entries.
    pub(super) fn has_bodiless_instances(&self, class: ClassId, member: AnyMember) -> bool {
        self.forms[class as usize].table.is_some()
            && !self.realized[class as usize][member.slot() as usize]
    }

    /// How many fields of `class`'s struct, after the identity prefix, a base outside this file
    /// contributes: a superclass an earlier file laid out, `kotlin.Enum`'s `name` and `ordinal`,
    /// or its runtime exception's Throwable storage.
    pub(super) fn base_fields(&self, class: ClassId) -> u32 {
        match (self.laid_out_superclass(class), self.bases[class as usize]) {
            (Some(superclass), _) => superclass.fields.len() as u32,
            (None, OwnedBase::None) => 0,
            (None, OwnedBase::Enum) => ENUM_BASE_FIELDS,
            (None, OwnedBase::Exception(_)) => ExceptionTransport::BASE_FIELD_COUNT as u32,
        }
    }

    /// Whether `class`'s struct extends `kotlin.Enum`'s.
    pub(super) fn is_enum_rooted(&self, class: ClassId) -> bool {
        self.bases[class as usize] == OwnedBase::Enum
    }

    /// The runtime exception struct `class`'s struct extends, if it extends one.
    pub(super) fn exception_base(&self, class: ClassId) -> Option<u32> {
        match self.bases[class as usize] {
            OwnedBase::Exception(structure) => Some(structure),
            OwnedBase::None | OwnedBase::Enum => None,
        }
    }

    /// The nearest superclass of `class` an earlier file laid out, if it has one.
    pub(super) fn laid_out_superclass(&self, class: ClassId) -> Option<&LaidOutClass> {
        self.tables
            .table(class)
            .laid_out_superclass
            .map(|name| &self.laid_out[&name])
    }

    /// The function and type of `callable`, a method with a body of a superclass an earlier file
    /// laid out.
    pub(super) fn laid_out_method(&self, callable: CallableId) -> Option<(u32, u32)> {
        self.laid_out
            .values()
            .find_map(|superclass| superclass.methods.get(&callable).copied())
    }

    /// What a unit lowered before this file's object exists calls its classes through: the table
    /// type and the slots, by the identity each class is published under.
    pub(super) fn planned_layouts(
        &self,
        ir: &IrFile,
        exports: &krusty::backend::DependencyExportSignatures,
        frozen: &krusty::backend::CheckedBackendCallables,
    ) -> Result<Vec<(krusty::backend::KlibClassIdentity, PlannedLayout)>, Unsupported> {
        let mut planned = Vec::new();
        for &id in &self.tables.order {
            if ir.classes[id as usize].ownership == krusty::ir::ClassOwnership::EarlierUnit {
                continue;
            }
            let (Some(_), Some(table_type), Some(identity)) = (
                self.forms[id as usize].structure,
                self.forms[id as usize].table_type,
                exports.classifier(id),
            ) else {
                continue;
            };
            planned.push((
                identity.clone(),
                PlannedLayout {
                    table_type,
                    declaration_slots: published_slots::record(
                        self.tables.table(id),
                        self.laid_out_superclass(id),
                        exports,
                        frozen,
                    )?,
                    slot_types: self.slot_types[id as usize].clone(),
                },
            ));
        }
        Ok(planned)
    }

    /// What a later file extending each class of this file reads of it. `functions` and
    /// `signatures` are the file's function indices and types, by `FunId`.
    pub(super) fn records(
        &self,
        module: &mut Module,
        ir: &IrFile,
        file: RecordedFunctions<'_>,
        exports: &krusty::backend::DependencyExportSignatures,
        frozen: &krusty::backend::CheckedBackendCallables,
    ) -> Result<Vec<(TypeName, LaidOutClass)>, Unsupported> {
        let RecordedFunctions {
            functions,
            signatures,
            activation_of,
        } = file;
        let callables: HashMap<FunId, CallableId> = ir
            .checked_callable_functions
            .iter()
            .map(|(&callable, &function)| (function, callable))
            .collect();
        let mut records = Vec::new();
        for &id in &self.tables.order {
            let class = &ir.classes[id as usize];
            if class.ownership == krusty::ir::ClassOwnership::EarlierUnit {
                continue;
            }
            let (Some(structure), Some(table_type)) = (
                self.forms[id as usize].structure,
                self.forms[id as usize].table_type,
            ) else {
                continue;
            };
            let first_own =
                PREFIX_FIELDS + self.base_fields(id) + self.tables.table(id).first_field;
            let mut fields: Vec<FieldType> =
                match (self.laid_out_superclass(id), self.bases[id as usize]) {
                    (Some(superclass), _) => superclass.fields.clone(),
                    (None, OwnedBase::None) => Vec::new(),
                    (None, OwnedBase::Enum) => vec![immutable(STRING), immutable(ValType::I32)],
                    (None, OwnedBase::Exception(_)) => {
                        ExceptionTransport::base_fields(STRING).to_vec()
                    }
                };
            let mut chain = vec![id];
            while let Some(parent) = self
                .tables
                .table(*chain.last().expect("non-empty"))
                .superclass
            {
                chain.push(parent);
            }
            for &owner in chain.iter().rev() {
                fields.extend(
                    own_fields(module, ir, owner)
                        .expect("every field was carried when the struct was declared"),
                );
            }
            debug_assert_eq!(
                fields.len() as u32,
                first_own - PREFIX_FIELDS + class.fields.len() as u32
            );
            let form = &self.forms[id as usize];
            let mut constructors = vec![form.constructor.map(|constructor| {
                (
                    constructor,
                    class.ctor_args.iter().map(|argument| argument.ty).collect(),
                )
            })];
            for (secondary, &function) in class.secondary_ctors.iter().zip(&form.secondaries) {
                let mut params = secondary.prefix_params.clone();
                params.extend(secondary.params.iter().copied());
                constructors.push(Some((function, params)));
            }
            let mut constructor_identities = vec![None; constructors.len()];
            for (exported, identity) in exports.constructor_declarations() {
                if exported.class != id {
                    continue;
                }
                let ordinal = exported.secondary.map_or(0, |secondary| secondary + 1);
                let Some(slot) = constructor_identities.get_mut(ordinal) else {
                    continue;
                };
                *slot = Some(identity.clone());
            }
            let constructor_default_ordinals = (0..constructors.len())
                .map(|ordinal| {
                    let ordinal = u32::try_from(ordinal).ok()?;
                    let target = ir.constructor_default_entries.get(&(id, ordinal))?;
                    Some(target.ordinal as usize)
                })
                .collect();
            let activation: Vec<u32> = activation_of(id).into_iter().collect();
            let mut methods = self
                .laid_out_superclass(id)
                .map(|superclass| superclass.methods.clone())
                .unwrap_or_default();
            for &owner in chain.iter().rev() {
                for &method in &ir.classes[owner as usize].methods {
                    let (Some(&callable), Some(Some(function)), Some(Some(ty)), Some(_)) = (
                        callables.get(&method),
                        functions.get(method as usize),
                        signatures.get(method as usize),
                        ir.functions[method as usize].body,
                    ) else {
                        continue;
                    };
                    methods.insert(callable, (*function, *ty));
                }
            }
            let table = self.tables.table(id);
            records.push((
                class.fq_name,
                LaidOutClass {
                    class_identity: exports.classifier(id).cloned(),
                    structure,
                    table_type,
                    declaration_slots: published_slots::record(
                        table,
                        self.laid_out_superclass(id),
                        exports,
                        frozen,
                    )?,
                    fields,
                    base: self.bases[id as usize],
                    slot_types: self.slot_types[id as usize].clone(),
                    entries: self.entries[id as usize].clone(),
                    ancestors: self.ancestors[id as usize].clone(),
                    constructors,
                    constructor_entries: std::iter::once(self.forms[id as usize].constructor)
                        .chain(
                            self.forms[id as usize]
                                .secondaries
                                .iter()
                                .copied()
                                .map(Some),
                        )
                        .map(|entry| entry.map(|function| {
                            module.defined_function_type(function)
                                .map(|signature| (function, signature))
                                .ok_or_else(|| "a published constructor without its defined physical frame".to_string())
                        }).transpose())
                        .collect::<Result<Vec<_>, Unsupported>>()?,
                    constructor_identities,
                    constructor_default_ordinals,
                    methods,
                    activation,
                    table: LaidOutSuperclass {
                        slots: table.vtable.len() as u32,
                        interfaces: self.tables.interface_tables.implemented[id as usize].clone(),
                        interface_entries: self.tables.interface_tables.members[id as usize]
                            .clone(),
                        members: self.tables.members[id as usize].clone(),
                        function_invokes: table.function_invokes.clone(),
                    },
                    interface_bodies: self.interface_bodies[id as usize].clone(),
                    dependency_implementations: self.dependency_implementations[id as usize]
                        .clone(),
                    function_arities: self.function_arities[id as usize].clone(),
                    suspend_function_arities: self.suspend_function_arities[id as usize].clone(),
                    refusal: self.refusals[id as usize].clone(),
                },
            ));
        }
        Ok(records)
    }

    /// The checked property the realized member access `operation` reads or writes.
    pub(super) fn realized_property(&self, operation: u32) -> Option<PropertyId> {
        self.properties.get(&operation).copied()
    }

    /// The struct type of `class`, which declined if it had none.
    pub(super) fn structure(&self, class: ClassId) -> u32 {
        self.forms[class as usize]
            .structure
            .expect("only an interface has no struct, and nothing reads an interface's field")
    }
}

/// `kotlin.Enum`'s `name` and `ordinal`: the fields of `$Enum` after the identity prefix.
pub(super) const ENUM_BASE_FIELDS: u32 = 2;

/// The type a method of `owner` receives its receiver at: a builtin value's own type, which it is
/// carried as, and otherwise the class's.
pub(super) fn receiver_type(owner: krusty::types::TypeName) -> Ty {
    krusty::types::builtin_semantic(owner).unwrap_or_else(|| Ty::obj_name(owner))
}

/// The wasm signature of a method of the file: the receiver, then its parameters.
pub(super) fn method_type(
    module: &mut Module,
    ir: &IrFile,
    function: FunId,
) -> Result<u32, Unsupported> {
    let declaration = &ir.functions[function as usize];
    let receiver = match declaration.dispatch_receiver {
        Some(owner) => carrier(receiver_type(owner))?.ok_or("a `Unit` receiver")?,
        None => REFERENCE,
    };
    let mut params = vec![receiver];
    for parameter in 0..declaration.params.len() {
        params.push(parameter_carrier(module, ir, function, parameter as u32)?);
    }
    let results = carrier(declaration.ret)?.into_iter().collect();
    Ok(module.func_type(params, results))
}

/// The function type of a method of a base no file declares, as its carriers are recorded: an
/// object receiver, then each operand.
fn declared_method_type(
    module: &mut Module,
    parameters: &[Ty],
    result: Ty,
) -> Result<u32, Unsupported> {
    let mut params = vec![REFERENCE];
    for parameter in parameters {
        params.push(super::lower::parameter_carrier_of(*parameter)?);
    }
    let results = carrier(result)?.into_iter().collect();
    Ok(module.func_type(params, results))
}

/// The function type of an accessor of a property of type `ty`, as a class table carries it: the
/// receiver, then the value a setter takes; a getter answers the value.
fn accessor_type(
    module: &mut Module,
    operands: impl IntoIterator<Item = Ty>,
    ty: Ty,
    setter: bool,
) -> Result<u32, Unsupported> {
    let value = carrier(ty)?.ok_or_else(|| "a `Unit` property".to_string())?;
    let mut parameters = vec![REFERENCE];
    for operand in operands {
        parameters.push(carrier(operand)?.ok_or_else(|| "a `Unit` accessor operand".to_string())?);
    }
    Ok(if setter {
        parameters.push(value);
        module.func_type(parameters, Vec::new())
    } else {
        module.func_type(parameters, vec![value])
    })
}

/// The module-wide numbering of the dispatch tables of `classes` and of their interfaces'
/// members, as every file of the module reads it: what lets a class extend one an earlier file
/// laid out.
pub(super) fn module_plan(
    classes: &ModuleClasses,
    classifiers: &dyn BackendClassifierSource,
    declarations: &krusty::backend::CheckedBackendCallables,
    published: &LaidOutClasses,
) -> ModuleSlotPlan {
    ModuleSlotPlan::build_with_published_slots(
        classes,
        &WasmRepresentation {
            classifiers,
            callables: declarations,
        },
        declarations,
        &|name| {
            let Some(identity) = classifiers
                .classifier(name)
                .and_then(|fact| fact.klib_identity.clone())
            else {
                return Ok(None);
            };
            Ok(published.published_layout(&identity)?.map(|layout| {
                krusty::backend::class_tables::module_slots::PublishedClassSlots {
                    count: layout
                        .slot_types
                        .len()
                        .try_into()
                        .expect("too many class slots"),
                    declarations: layout.declaration_slots.clone(),
                    function_invokes: layout.table.function_invokes.clone(),
                }
            }))
        },
    )
}

/// The table of `record`, a class an earlier file laid out, as a class of `ir` extending it reads
/// it. A dependency member is numbered by its declaration, which `ir` names by callable identities
/// of its own module: each external target in an override edge of `ir` (overridden or inherited
/// implementation) finds its slot through the member's declaration identity, not through the
/// identity another module's file gave it.
fn inherited_table(
    record: &LaidOutClass,
    ir: &IrFile,
    callables: &krusty::backend::CheckedBackendCallables,
) -> LaidOutSuperclass {
    use krusty::backend::class_tables::module_slots::PlanKey;
    use krusty::backend::interface_identity::{member_identity, property_member_identity};
    use krusty::fir::{ResolvedFunctionOverrideTarget, ResolvedPropertyOverrideTarget};
    let mut table = record.table.clone();
    table.members.retain(|member, _| {
        !matches!(
            member,
            PlanKey::DependencyCallable(_)
                | PlanKey::DependencyGetter(_)
                | PlanKey::DependencySetter(_)
        )
    });
    for edge in ir.function_overrides.values().flatten() {
        for target in [edge.overridden, edge.implementation] {
            let ResolvedFunctionOverrideTarget::External(target) = target else {
                continue;
            };
            let Some(declaration) = callables.declaration_identity(target) else {
                continue;
            };
            let identity = member_identity(declaration);
            if let Some(&slot) = record.declaration_slots.get(&identity) {
                table
                    .members
                    .insert(PlanKey::DependencyCallable(target), slot);
            }
        }
    }
    for edge in ir.property_overrides.values().flatten() {
        for target in [Some(edge.overridden), edge.implementation.checked()] {
            let Some(ResolvedPropertyOverrideTarget::External(target)) = target else {
                continue;
            };
            let Some(declaration) = callables.declaration_identity(target) else {
                continue;
            };
            for setter in [false, true] {
                let Some(identity) = property_member_identity(declaration, setter) else {
                    continue;
                };
                if let Some(&slot) = record.declaration_slots.get(&identity) {
                    let key = if setter {
                        PlanKey::DependencySetter(target)
                    } else {
                        PlanKey::DependencyGetter(target)
                    };
                    table.members.insert(key, slot);
                }
            }
        }
    }
    table
}

/// Reject, by name, a class this form does not lay out.
fn check_supported(ir: &IrFile, id: ClassId) -> Result<(), Unsupported> {
    let class = &ir.classes[id as usize];
    let name = class.fq_name();
    // An annotation class, applied or constructed, is an ordinary layout whose instances compare,
    // hash and print by their members (see `lower::objects::annotation_members`).
    let construct = if class.prop_ref.is_some() || class.func_ref.is_some() {
        "a callable reference"
    } else if class.lambda.is_some() || class.sam_wrapper.is_some() {
        "a function value's class"
    // A value class is its box: an ordinary object whose stored field is the underlying value.
    // A non-null unsigned number stays the scalar carrier; a nullable one, and any reference
    // array of unsigned elements, uses that value class's own runtime box.
    // An inner class's enclosing instance is already an ordinary constructor-prefix argument and
    // field in checked IR, which this object form can carry like every other reference field.
    // Anonymous superclass operands are also ordinary parameters, without capture storage.
    // Stored by-value captures use the same checked pre-super field transport.
    } else if !constructor_prefix::supported(ir, id) {
        "a class capturing its surroundings"
    } else {
        return Ok(());
    };
    Err(format!("{construct} (`{name}`)"))
}

/// A function invocation override is accepted only when its frozen owner role, source arity,
/// suspend bit, and semantic role all agree. Both arrow and nominal supertypes use this predicate.
fn has_checked_function_invoke(
    ir: &IrFile,
    classifiers: &dyn BackendClassifierSource,
    id: ClassId,
    expected_owner: Option<TypeName>,
    arity: usize,
    suspend: bool,
) -> bool {
    let class = &ir.classes[id as usize];
    let Ok(arity) = u8::try_from(arity) else {
        return false;
    };
    let expected_role = if suspend {
        krusty::types::ClassifierRole::SuspendFunctionOfArity(arity)
    } else {
        krusty::types::ClassifierRole::FunctionOfArity(arity)
    };
    ir.function_overrides
        .get(&class.fq_name_id())
        .into_iter()
        .flatten()
        .any(|edge| {
            expected_owner.is_none_or(|owner| edge.overridden_owner == owner)
                && classifiers
                    .classifier(edge.overridden_owner)
                    .is_some_and(|fact| fact.role == Some(expected_role))
                && edge.overridden_is_interface
                && matches!(
                    edge.overridden,
                    krusty::fir::ResolvedFunctionOverrideTarget::External(_)
                )
                && edge.overridden_semantic_role
                    == Some(krusty::types::SemanticCallRole::KotlinFunctionInvoke)
                && edge.declared_parameters.len() == usize::from(arity)
                && edge.suspend == suspend
        })
}

/// Require a checked invocation edge for every function-type supertype, whichever spelling the
/// source used. The checked edge authenticates the implementation; the frozen classifier role
/// authenticates the function family and its source arity.
fn check_function_invocation_support(
    ir: &IrFile,
    classifiers: &dyn BackendClassifierSource,
    id: ClassId,
) -> Result<(), Unsupported> {
    let class = &ir.classes[id as usize];
    // An interface or an abstract class has no instances to invoke: the concrete class below it
    // is the one that must carry the checked invocation, and it is checked as that class's own
    // supertype.
    if class.is_interface || class.is_abstract {
        return Ok(());
    }
    for supertype in &class.supertypes {
        if let krusty::types::TyKind::Fun(signature) = supertype.non_null().kind() {
            if !has_checked_function_invoke(
                ir,
                classifiers,
                id,
                None,
                signature.params.len(),
                signature.suspend,
            ) {
                return Err(format!(
                    "a class implementing a function type without its checked invocation (`{}`)",
                    class.fq_name()
                ));
            }
            continue;
        }
        let Some(owner) = supertype.non_null().obj_internal() else {
            continue;
        };
        let Some(fact) = classifiers.classifier(owner) else {
            continue;
        };
        let (arity, suspend) = match fact.role {
            Some(krusty::types::ClassifierRole::FunctionOfArity(arity)) => {
                (usize::from(arity), false)
            }
            Some(krusty::types::ClassifierRole::SuspendFunctionOfArity(arity)) => {
                (usize::from(arity), true)
            }
            _ => continue,
        };
        if !has_checked_function_invoke(ir, classifiers, id, Some(owner), arity, suspend) {
            return Err(format!(
                "a function classifier supertype without its checked invocation (`{}`)",
                class.fq_name()
            ));
        }
    }
    Ok(())
}

/// Lay out every class of `ir` in `module`: types, constructors' and accessors' indices, and the
/// dispatch tables, whose entries name `functions` (the file's function indices, by `FunId`). A
/// superclass no class of `ir` declares is read from `laid_out`, the classes earlier files of the
/// source module laid out.
/// What the source module says about classes beyond the file being declared.
pub(super) struct BeyondFile<'a> {
    /// The table types of the classes the module plan covers, which this file's classes take.
    pub(super) module_tables: &'a mut super::module_tables::ModuleTables,
    pub(super) classifiers: &'a dyn BackendClassifierSource,
    /// The module-wide numbering of every class's table and every interface member.
    pub(super) plan: &'a ModuleSlotPlan,
    /// The classes earlier files of the module laid out.
    pub(super) laid_out: &'a LaidOutClasses,
    /// The dependency declarations this file's callable identities stand for.
    pub(super) callables: &'a krusty::backend::CheckedBackendCallables,
}

pub(super) fn declare(
    ir: &IrFile,
    module: &mut Module,
    runtime: &mut Runtime,
    functions: &[Option<u32>],
    properties: &RealizedProperties,
    beyond: BeyondFile<'_>,
) -> Result<FileClasses, Unsupported> {
    let BeyondFile {
        module_tables,
        classifiers,
        plan,
        laid_out,
        callables,
    } = beyond;
    for class in 0..ir.classes.len() {
        check_supported(ir, class as ClassId)?;
        check_function_invocation_support(ir, classifiers, class as ClassId)?;
    }
    let representation = WasmRepresentation {
        classifiers,
        callables,
    };
    let tables = class_tables::build_numbered(
        &representation,
        ir,
        plan,
        &mut module_tables.extended,
        &|superclass| {
            laid_out
                .get(superclass)
                .map(|record| inherited_table(record, ir, callables))
        },
    )?;
    let superclasses: HashMap<TypeName, LaidOutClass> = tables
        .tables
        .iter()
        .filter_map(|table| table.laid_out_superclass)
        .map(|name| {
            let record = laid_out
                .get(name)
                .expect("the tables extend only a recorded class")
                .clone();
            match &record.refusal {
                Some(reason) => Err(format!("a class extending one of another file: {reason}")),
                None => Ok((name, record)),
            }
        })
        .collect::<Result<_, _>>()?;
    let laid_out_superclass = |class: ClassId| {
        tables
            .table(class)
            .laid_out_superclass
            .map(|name| &superclasses[&name])
    };
    let slot_types = slot_types(ir, module, &runtime.objects, &tables, &laid_out_superclass)?;

    let mut bases = Vec::with_capacity(ir.classes.len());
    for class in 0..ir.classes.len() {
        let mut root = class as ClassId;
        while let Some(parent) = tables.table(root).superclass {
            root = parent;
        }
        let superclass = ir.classes[root as usize].superclass;
        bases.push(match laid_out_superclass(root) {
            Some(superclass) => superclass.base,
            None if superclass == krusty::types::wk::kotlin_enum() => OwnedBase::Enum,
            None if is_runtime_exception(classifiers, superclass) => {
                OwnedBase::Exception(runtime.exception_class(module, classifiers, superclass)?)
            }
            None => OwnedBase::None,
        });
    }
    let objects = &mut runtime.objects;
    let mut forms: Vec<ClassForm> = ir.classes.iter().map(|_| ClassForm::default()).collect();
    for &id in &tables.order {
        let class = &ir.classes[id as usize];
        if class.is_interface {
            continue;
        }
        if class.ownership == krusty::ir::ClassOwnership::EarlierUnit {
            // An earlier unit laid this class out and owns its struct and table: this unit adds
            // functions over that layout and declares nothing of its own.
            let record = laid_out.get(class.fq_name).ok_or_else(|| {
                format!(
                    "a class of an earlier unit with no layout (`{}`)",
                    class.fq_name()
                )
            })?;
            let form = &mut forms[id as usize];
            form.structure = Some(record.structure);
            form.table_type = Some(record.table_type);
            continue;
        }
        let table = tables.table(id);
        let parent = table.superclass.map(|parent| &forms[parent as usize]);
        let laid_out_parent = match table.superclass {
            None => laid_out_superclass(id),
            Some(_) => None,
        };
        let mut fields = vec![
            immutable(ValType::reference(objects.any_table)),
            immutable(ValType::I32),
        ];
        match (laid_out_superclass(id), bases[id as usize]) {
            (Some(superclass), _) => fields.extend(superclass.fields.iter().copied()),
            (None, OwnedBase::None) => {}
            (None, OwnedBase::Enum) => fields.extend([immutable(STRING), immutable(ValType::I32)]),
            (None, OwnedBase::Exception(_)) => {
                fields.extend(ExceptionTransport::base_fields(STRING));
            }
        }
        if let Some(parent) = table.superclass {
            fields.extend(inherited_fields(module, ir, &tables, parent)?);
        }
        fields.extend(own_fields(module, ir, id)?);
        let root = match bases[id as usize] {
            OwnedBase::None => objects.identified,
            OwnedBase::Enum => objects.enum_base,
            OwnedBase::Exception(structure) => structure,
        };
        let supertype = match (parent, laid_out_parent) {
            (Some(parent), _) => parent.structure.expect("a superclass has a struct"),
            (None, Some(superclass)) => superclass.structure,
            (None, None) => root,
        };
        let mut declare_structure = |fields: Vec<_>| {
            module.subtype(SubType {
                composite: CompositeType::Struct(fields),
                supertype: Some(supertype),
                open: true,
            })
        };
        // A dependency class is the whole program's, whichever module lays it out next.
        let structure = if laid_out.lays_out_dependencies() {
            module_tables.dependency_structure(class.fq_name, &fields, Some(supertype), || {
                declare_structure(fields.clone())
            })?
        } else {
            declare_structure(fields)
        };
        // A class the module plan covers takes the table type every file reads from the plan,
        // so a file dispatching through it from elsewhere casts to this one type.
        let table_type = match module_tables.table(plan, class.fq_name, module, objects) {
            Some(Ok(planned)) if planned.slot_types == slot_types[id as usize] => {
                planned.table_type
            }
            Some(Ok(_)) => {
                return Err(format!(
                    "a class whose table differs from its module-wide plan (`{}`)",
                    class.fq_name()
                ))
            }
            Some(Err(_)) | None => {
                let mut declare = || {
                    module.subtype(SubType {
                        composite: table_struct(
                            &slot_types[id as usize],
                            objects.itable,
                            objects.type_infos.ty,
                        ),
                        supertype: Some(match (parent, laid_out_parent) {
                            (Some(parent), _) => {
                                parent.table_type.expect("a superclass has a table type")
                            }
                            (None, Some(superclass)) => superclass.table_type,
                            (None, None) => match bases[id as usize] {
                                OwnedBase::Exception(_) => objects.exception_table,
                                OwnedBase::None | OwnedBase::Enum => objects.any_table,
                            },
                        }),
                        open: true,
                    })
                };
                // A dependency class is the whole program's, whichever module plans it next.
                if laid_out.lays_out_dependencies() {
                    module_tables.dependency(class.fq_name, &slot_types[id as usize], declare)?
                } else {
                    declare()
                }
            }
        };
        let form = &mut forms[id as usize];
        form.structure = Some(structure);
        form.table_type = Some(table_type);
        if class.has_primary_ctor {
            form.constructor = Some(module.declare());
        }
        for _ in &class.secondary_ctors {
            form.secondaries.push(module.declare());
        }
        if class.is_object || class.is_companion {
            form.singleton = Some(Singleton {
                global: module.global(REFERENCE),
                getter: module.declare(),
            });
        }
    }

    // What every class's table holds, and one table instance per class that has instances of its
    // own. An abstract class's entries are what a later file extending it inherits.
    let mut accessors: Vec<(Accessor, u32, u32)> = Vec::new();
    let mut bridges: Vec<(OverrideBridge, u32, u32)> = Vec::new();
    let mut annotation_members: Vec<(ClassId, AnyMember, u32, u32)> = Vec::new();
    let mut realized = vec![[true; ANY_SLOTS as usize]; ir.classes.len()];
    let mut entries: Vec<Vec<Option<u32>>> = vec![Vec::new(); ir.classes.len()];
    let mut ancestry: Vec<Vec<u32>> = vec![Vec::new(); ir.classes.len()];
    let mut refusals: Vec<Option<Unsupported>> = vec![None; ir.classes.len()];
    let mut interface_checks = vec![HashMap::default(); ir.classes.len()];
    for &id in &tables.order {
        let class = &ir.classes[id as usize];
        if class.is_interface || class.ownership == krusty::ir::ClassOwnership::EarlierUnit {
            continue;
        }
        let mut ancestors = Vec::new();
        let mut ancestor = Some(id);
        let mut root = id;
        while let Some(current) = ancestor {
            ancestors.push(
                forms[current as usize]
                    .structure
                    .expect("a class has a struct"),
            );
            root = current;
            ancestor = tables.table(current).superclass;
        }
        if let Some(superclass) = laid_out_superclass(root) {
            ancestors.extend(superclass.ancestors.iter().copied());
        }
        let table = tables.table(id);
        let class_checks = class_argument_checks(&representation, classifiers, ir, &tables, id);
        let resolved = TableEntries {
            ir,
            functions,
            tables: &tables,
            slot_types: &slot_types,
            laid_out: laid_out_superclass(id),
            base: bases[id as usize],
            classifiers,
            checks: &class_checks.class,
        }
        .resolve(
            id,
            (module, runtime),
            &mut realized[id as usize],
            Synthesized {
                accessors: &mut accessors,
                bridges: &mut bridges,
                annotation_members: &mut annotation_members,
            },
        );
        // A materialized value-class storage layout is not an object this target constructs
        // when the checked declaration is carried by a runtime scalar/array representation.
        // That representation supplies its own Any members; the unused shell must not publish
        // instances whose ordinary class table lacks those bodies.
        let instantiable = !(class.is_abstract || class.is_sealed)
            && super::lower::runtime_value_declaration(class.fq_name, classifiers)?.is_none();
        let functions_here = match resolved {
            Ok(functions_here) => functions_here,
            // A class with no instances of its own needs its entries only for a later file
            // extending it, which declines with the reason then.
            Err(reason) if !instantiable => {
                refusals[id as usize] = Some(reason);
                Vec::new()
            }
            Err(reason) => return Err(reason),
        };
        if instantiable {
            let (record, itable) =
                runtime
                    .objects
                    .interfaces
                    .class(module, runtime.objects.itable, ancestors.clone());
            let info = runtime.objects.type_infos.global(module, class.fq_name);
            runtime.objects.type_infos.name(
                module,
                class.fq_name,
                &krusty::backend::class_names::declared_class(ir, id),
            );
            // The class of a value is the one its table's record names, so `x::class` of an
            // instance answers `isInstance` with the test of that class's struct.
            runtime
                .class_tokens
                .register_struct_test(module, info, ancestors[0]);
            let mut init = Code::default();
            for (slot, function) in functions_here.iter().enumerate() {
                if slot as u32 == ITABLE_FIELD {
                    init.global_get(itable).global_get(info);
                }
                match function {
                    Some(function) => {
                        module.reference_function(*function);
                        init.ref_func(*function);
                    }
                    None => {
                        init.ref_null(HeapType::Func);
                    }
                }
            }
            if table.vtable.len() as u32 <= ITABLE_FIELD {
                init.global_get(itable).global_get(info);
            }
            let table_type = forms[id as usize]
                .table_type
                .expect("a class has a table type");
            init.struct_new(table_type);
            let form = &mut forms[id as usize];
            form.table = Some(module.constant_global(ValType::reference(table_type), init));
            form.record = Some(record);
        }
        // An unsigned array class has no ordinary instances, but its runtime object is one: the
        // object's record is the class's, so the library members and interfaces the class
        // implements are recorded for the object a call through them receives.
        if !instantiable {
            let array = Ty::obj_name(class.fq_name).canonical_semantic();
            forms[id as usize].record = runtime.unsigned_array_record(module, array);
        }
        entries[id as usize] = functions_here;
        interface_checks[id as usize] = class_checks.interface;
        ancestry[id as usize] = ancestors;
    }
    let classes = ir.classes.len();
    Ok(FileClasses {
        tables,
        forms,
        slot_types,
        accessors,
        bridges,
        interface_checks,
        annotation_members,
        properties: properties
            .iter()
            .filter(|access| access.direct_member)
            .map(|access| (access.operation, access.target))
            .collect(),
        bases,
        realized,
        laid_out: superclasses,
        entries,
        ancestors: ancestry,
        interface_bodies: vec![HashMap::default(); classes],
        dependency_implementations: vec![Vec::new(); classes],
        function_arities: vec![Vec::new(); classes],
        suspend_function_arities: vec![Vec::new(); classes],
        refusals,
    })
}

/// The functions a table names that the file defines with its bodies, declared as tables first
/// name them.
struct Synthesized<'a> {
    accessors: &'a mut Vec<(Accessor, u32, u32)>,
    bridges: &'a mut Vec<(OverrideBridge, u32, u32)>,
    annotation_members: &'a mut Vec<(ClassId, AnyMember, u32, u32)>,
}

/// What one class's table entries are resolved against.
struct TableEntries<'a> {
    ir: &'a IrFile,
    /// The file's function indices, by `FunId`.
    functions: &'a [Option<u32>],
    tables: &'a NumberedClassTables,
    slot_types: &'a [Vec<Option<u32>>],
    /// The nearest superclass an earlier file laid out, if the class has one.
    laid_out: Option<&'a LaidOutClass>,
    /// The base no file declares that the class extends.
    base: OwnedBase,
    classifiers: &'a dyn BackendClassifierSource,
    /// The entries that test their arguments, by slot.
    checks: &'a HashMap<u32, CheckedEntry>,
}

impl TableEntries<'_> {
    /// The function each slot of `id`'s table holds, declaring the accessors and bridges the
    /// file defines with its bodies; `None` for an untyped slot. `realized` learns which of
    /// `kotlin.Any`'s members have no body here and trap.
    fn resolve(
        &self,
        id: ClassId,
        (module, runtime): (&mut Module, &mut Runtime),
        realized: &mut [bool; ANY_SLOTS as usize],
        synthesized: Synthesized<'_>,
    ) -> Result<Vec<Option<u32>>, Unsupported> {
        let TableEntries {
            ir,
            functions,
            tables,
            slot_types,
            laid_out,
            base,
            classifiers,
            checks,
        } = *self;
        let Synthesized {
            accessors,
            bridges,
            annotation_members,
        } = synthesized;
        let class = &ir.classes[id as usize];
        let table = tables.table(id);
        let mut resolved = Vec::with_capacity(table.vtable.len());
        for (slot, entry) in table.vtable.iter().enumerate() {
            let ty = match slot_types[id as usize][slot] {
                Some(ty) => ty,
                None => match entry {
                    Slot::FunctionBridge { arity, .. } => {
                        runtime.function_shape(module, *arity).invoke
                    }
                    // A function type's bridge the superclass of another file introduced: typed by
                    // the physical `invoke` of its operand count, and the producer's adapter.
                    Slot::Inherited { slot }
                        if laid_out.is_some_and(|superclass| {
                            superclass
                                .table
                                .function_invokes
                                .iter()
                                .any(|invoke| invoke.slot == *slot)
                        }) =>
                    {
                        let superclass = laid_out.expect("matched above");
                        let invoke = superclass
                            .table
                            .function_invokes
                            .iter()
                            .find(|invoke| invoke.slot == *slot)
                            .expect("matched above");
                        let signature = runtime.function_shape(module, invoke.operands).invoke;
                        match superclass.entries.get(*slot as usize).copied().flatten() {
                            Some(function)
                                if module.defined_function_type(function) == Some(signature) =>
                            {
                                resolved.push(Some(function));
                            }
                            _ => {
                                return Err(
                                    "an inherited function slot without its defined producer adapter"
                                        .into(),
                                );
                            }
                        }
                        continue;
                    }
                    _ => {
                        resolved.push(None);
                        continue;
                    }
                },
            };
            let check = checks.get(&(slot as u32));
            let function = match entry {
                // An annotation instance equals, hashes and prints by its members, which no class
                // body declares: the table holds the body synthesized over the class's members.
                Slot::AnyMember(member) if class.is_annotation => {
                    let function = module.declare();
                    annotation_members.push((id, *member, function, ty));
                    function
                }
                Slot::AnyMember(member) => {
                    match inherited_any_member(ir, runtime, module, id, *member, base) {
                        Some(function) => function,
                        None => {
                            realized[slot] = false;
                            runtime.objects.trap(module, ty)
                        }
                    }
                }
                Slot::ThrowableMember(member) => runtime.exceptions.reader(*member),
                Slot::Abstract => runtime.objects.trap(module, ty),
                Slot::Function(function) => {
                    let function = functions
                        .get(*function as usize)
                        .copied()
                        .ok_or_else(|| "an invalid function in a class dispatch table".to_string())?
                        .ok_or_else(|| {
                            "an inline-only function that remained in a class dispatch table"
                                .to_string()
                        })?;
                    checked_function(module, bridges, id, function, check, ty)
                }
                Slot::FieldGetter { class, field } | Slot::FieldSetter { class, field } => {
                    let accessor = Accessor {
                        class: *class,
                        field: *field,
                        setter: matches!(entry, Slot::FieldSetter { .. }),
                    };
                    let function = accessor_function(module, accessors, accessor, ty);
                    checked_function(module, bridges, id, function, check, ty)
                }
                Slot::LaidOutBridge { .. } => {
                    return Err(format!(
                        "an interface bridge in a class dispatch table (`{}`)",
                        class.fq_name()
                    ))
                }
                Slot::Bridge { .. }
                | Slot::DeclaredBridge { .. }
                | Slot::AccessorBridge { .. }
                | Slot::FunctionBridge { .. } => {
                    let tested =
                        tested_operands(ir, classifiers, bridged_operands(ir, entry), check);
                    let member = BridgedMember::of(entry).ok_or_else(|| {
                        format!(
                            "an override carried differently from the member it overrides (`{}`)",
                            class.fq_name()
                        )
                    })?;
                    // The class that introduced the bridge: every receiver reaching this entry
                    // is an instance of it, so its table type is the one to cast to, whichever
                    // subclass's table this happens to be built for first. It is part of the
                    // bridge's identity, because two unrelated hierarchies can bridge accessors
                    // of the same types at the same slot.
                    let mut introducer = id;
                    while let Some(parent) = tables.table(introducer).superclass {
                        if tables.table(parent).vtable.get(slot) != Some(entry) {
                            break;
                        }
                        introducer = parent;
                    }
                    let bridge = OverrideBridge {
                        class: introducer,
                        member,
                        tested,
                    };
                    bridge_function(module, bridges, bridge, ty)
                }
                // The superclass's entry tests what its body takes.
                Slot::Inherited { slot } => laid_out
                    .and_then(|superclass| {
                        superclass.entries.get(*slot as usize).copied().flatten()
                    })
                    .ok_or_else(|| {
                        format!(
                            "an inherited slot the superclass of another file holds nothing at \
                             (`{}`)",
                            class.fq_name()
                        )
                    })?,
            };
            resolved.push(Some(function));
        }
        Ok(resolved)
    }
}

/// `function`, which an entry of `class`'s tables of the type `ty` holds, behind the tests `check`
/// asks of its arguments.
pub(super) fn checked_function(
    module: &mut Module,
    bridges: &mut Vec<(OverrideBridge, u32, u32)>,
    class: ClassId,
    function: u32,
    check: Option<&CheckedEntry>,
    ty: u32,
) -> u32 {
    let Some(check) = check else {
        return function;
    };
    let declared = (check.parameters.clone().into_boxed_slice(), check.result);
    let bridge = OverrideBridge {
        class,
        member: BridgedMember::Entered {
            declared: declared.clone(),
            implemented: declared,
            function,
        },
        tested: check.tested.clone(),
    };
    bridge_function(module, bridges, bridge, ty)
}

/// The operands a bridge converts, as the member it stands for declares them and as the function it
/// enters takes them, and that function where this file holds it.
pub(super) type BridgedOperands = (Option<FunId>, Vec<(Ty, Ty)>);

/// The operands the bridge `entry` converts; none for the erased `invoke` of a function type, whose
/// target tests them.
fn bridged_operands(ir: &IrFile, entry: &Slot) -> BridgedOperands {
    let method = |declared: &[Ty], target: FunId| {
        let taken = &ir.functions[target as usize].params;
        let operands = declared.iter().copied().zip(taken.iter().copied());
        (Some(target), operands.collect())
    };
    match entry {
        Slot::Bridge {
            declared, target, ..
        } => method(&ir.functions[*declared as usize].params, *target),
        Slot::DeclaredBridge {
            parameters, target, ..
        } => method(parameters, *target),
        Slot::AccessorBridge {
            declared,
            implemented,
            operands,
            setter,
            ..
        } => {
            let value = setter.then_some((*declared, *implemented));
            (None, operands.iter().copied().chain(value).collect())
        }
        _ => (None, Vec::new()),
    }
}

/// What a bridge tests each of its operands against before it converts it: a narrowing conversion
/// traps on a value of another type, which no program can catch. `check` is what its entry tests of
/// the operands the two carry alike. Empty when it tests nothing.
pub(super) fn tested_operands(
    ir: &IrFile,
    classifiers: &dyn BackendClassifierSource,
    (function, operands): BridgedOperands,
    check: Option<&CheckedEntry>,
) -> Vec<Option<Ty>> {
    let tested: Vec<Option<Ty>> = operands
        .into_iter()
        .enumerate()
        .map(|(index, (declared, taken))| {
            let asked = check.and_then(|check| check.tested.get(index).copied().flatten());
            let reference = matches!(parameter_carrier_of(declared), Ok(ValType::Ref { .. }));
            asked.or_else(|| {
                reference
                    .then(|| ir.narrowed_operand(classifiers, function, declared, taken))
                    .flatten()
            })
        })
        .collect();
    if tested.iter().all(Option::is_none) {
        return Vec::new();
    }
    tested
}

/// The entries of `class`'s tables that test their arguments.
fn class_argument_checks(
    representation: &WasmRepresentation<'_>,
    classifiers: &dyn BackendClassifierSource,
    ir: &IrFile,
    tables: &NumberedClassTables,
    class: ClassId,
) -> CheckedEntries {
    checked_entries(
        representation,
        krusty::ir::function_bridge_parameters::OverrideOperandTests { ir, classifiers },
        &TablePlaces {
            numbers: &tables.numbers,
            slots: Some(&tables.table(class).slots),
            members: Some(&tables.members[class as usize]),
        },
        overriding_types(
            ir,
            &tables.interface_tables.implemented[class as usize],
            class,
            |class| tables.table(class).superclass,
        ),
    )
}

/// The body the table of `class` holds for `kotlin.Any`'s `member`, which the class inherits
/// through `base`; `None` when this backend has none (see the module documentation).
fn inherited_any_member(
    ir: &IrFile,
    runtime: &mut Runtime,
    module: &mut Module,
    class: ClassId,
    member: AnyMember,
    base: OwnedBase,
) -> Option<u32> {
    Some(match (member, base) {
        (AnyMember::Equals, _) => runtime.objects.identity_equals,
        (AnyMember::HashCode, _) => runtime.identity.hash_code,
        (AnyMember::ToString, OwnedBase::Enum) => runtime.object_strings.enum_name,
        (AnyMember::ToString, OwnedBase::None) => {
            let names = source_class_names(ir, class)?;
            runtime.identity_to_string(module, &names)
        }
        (AnyMember::ToString, OwnedBase::Exception(_)) => {
            let names = source_class_names(ir, class)?;
            runtime.throwable_to_string(module, &names)
        }
    })
}

/// The function standing for `accessor`, carried as `ty`: declared the first time a table names
/// it, and defined with the file's bodies.
pub(super) fn accessor_function(
    module: &mut Module,
    accessors: &mut Vec<(Accessor, u32, u32)>,
    accessor: Accessor,
    ty: u32,
) -> u32 {
    match accessors.iter().find(|(known, ..)| *known == accessor) {
        Some((_, function, _)) => *function,
        None => {
            let function = module.declare();
            accessors.push((accessor, function, ty));
            function
        }
    }
}

/// A table struct: one immutable typed function reference per typed slot, `funcref` elsewhere,
/// and the interface table and the type information after `kotlin.Any`'s slots.
pub(super) fn table_struct(slots: &[Option<u32>], itable: u32, type_info: u32) -> CompositeType {
    let mut fields = Vec::with_capacity(slots.len() + 2);
    for (slot, ty) in slots.iter().enumerate() {
        if slot as u32 == ITABLE_FIELD {
            fields.push(immutable(ValType::nullable(itable)));
            fields.push(immutable(ValType::nullable(type_info)));
        }
        fields.push(immutable(match ty {
            Some(ty) => ValType::reference(*ty),
            None => ValType::Ref {
                nullable: true,
                heap: HeapType::Func,
            },
        }));
    }
    if slots.len() as u32 <= ITABLE_FIELD {
        fields.push(immutable(ValType::nullable(itable)));
        fields.push(immutable(ValType::nullable(type_info)));
    }
    CompositeType::Struct(fields)
}

/// The struct fields `class` declares, each mutable: a field is written by the constructor after
/// the object exists. A shared capture is the cell reference, not the element's carrier.
fn own_fields(
    module: &mut Module,
    ir: &IrFile,
    class: ClassId,
) -> Result<Vec<FieldType>, Unsupported> {
    let declared = ir.classes[class as usize]
        .fields
        .iter()
        .enumerate()
        .map(|(index, field)| (u32::try_from(index).expect("too many fields"), field.ty))
        .collect::<Vec<_>>();
    declared
        .into_iter()
        .map(|(index, ty)| {
            let value = field_storage(module, ir, class, index, ty)?.ok_or_else(|| {
                let declaration = &ir.classes[class as usize];
                format!(
                    "a `Unit`-typed field (`{}.{}`)",
                    declaration.fq_name(),
                    declaration.fields[index as usize].name
                )
            })?;
            Ok(FieldType {
                storage: StorageType::Val(value),
                mutable: true,
            })
        })
        .collect()
}

/// Every field of `class` and its superclasses in this file, root first.
fn inherited_fields(
    module: &mut Module,
    ir: &IrFile,
    tables: &NumberedClassTables,
    class: ClassId,
) -> Result<Vec<FieldType>, Unsupported> {
    let mut fields = match tables.table(class).superclass {
        Some(parent) => inherited_fields(module, ir, tables, parent)?,
        None => Vec::new(),
    };
    fields.extend(own_fields(module, ir, class)?);
    Ok(fields)
}

/// The function type of every typed slot of every class's table.
///
/// A slot is typed by what introduced it: `kotlin.Any`'s member, the method or synthesized
/// accessor standing in it, or — for an abstract one — the member its key names. Every class
/// repeats its superclass's types, which is what makes its table type a subtype of the
/// superclass's; a disagreement is an override this form cannot carry, and declines. A superclass
/// an earlier file laid out (`laid_out_superclass`) contributes its recorded types.
fn slot_types<'r>(
    ir: &IrFile,
    module: &mut Module,
    objects: &ObjectRoot,
    tables: &NumberedClassTables,
    laid_out_superclass: &dyn Fn(ClassId) -> Option<&'r LaidOutClass>,
) -> Result<Vec<Vec<Option<u32>>>, Unsupported> {
    let mut types: Vec<Vec<Option<u32>>> = vec![Vec::new(); ir.classes.len()];
    for &id in &tables.order {
        let table = tables.table(id);
        let mut keys: HashMap<u32, &SlotKey> = HashMap::default();
        for (key, slot) in &table.slots {
            keys.entry(*slot)
                .and_modify(|known| {
                    if key_order(ir, key) < key_order(ir, known) {
                        *known = key;
                    }
                })
                .or_insert(key);
        }
        let mut own = vec![None; table.vtable.len()];
        for (slot, entry) in table.vtable.iter().enumerate() {
            let ty = match entry {
                Slot::AnyMember(member) => Some(objects.any_slot_types[member.slot() as usize]),
                Slot::ThrowableMember(member) => {
                    Some(objects.throwable_slot_types[(member.slot() - ANY_SLOTS) as usize])
                }
                Slot::Function(function) => Some(method_type(module, ir, *function)?),
                Slot::FieldGetter { class, field } => {
                    let results = field_getter_results(module, ir, *class, *field)?;
                    Some(module.func_type(vec![REFERENCE], results))
                }
                Slot::FieldSetter { class, field } => {
                    let value = field_carrier(module, ir, *class, *field)?;
                    Some(module.func_type(vec![REFERENCE, value], Vec::new()))
                }
                Slot::Abstract => match keys.get(&(slot as u32)) {
                    Some(key) => Some(key_type(ir, module, objects, key)?),
                    None => None,
                },
                Slot::Bridge { declared, .. } => Some(method_type(module, ir, *declared)?),
                Slot::DeclaredBridge {
                    parameters, result, ..
                } => Some(declared_method_type(module, parameters, *result)?),
                Slot::AccessorBridge {
                    declared,
                    operands,
                    setter,
                    ..
                } => Some(accessor_type(
                    module,
                    operands.iter().map(|&(declared, _)| declared),
                    *declared,
                    *setter,
                )?),
                Slot::FunctionBridge { .. } | Slot::Inherited { .. } => None,
                Slot::LaidOutBridge { .. } => {
                    return Err(format!(
                        "an interface bridge in a class dispatch table (`{}`)",
                        ir.classes[id as usize].fq_name()
                    ))
                }
            };
            own[slot] = ty;
        }
        let inherited = match table.superclass {
            Some(parent) => Some(&types[parent as usize]),
            None => laid_out_superclass(id).map(|superclass| &superclass.slot_types),
        };
        if let Some(inherited) = inherited {
            for (slot, inherited) in inherited.iter().enumerate() {
                match (inherited, own[slot]) {
                    (Some(inherited), Some(mine)) if *inherited != mine => {
                        return Err(format!(
                            "an override whose signature differs from the member it overrides \
                             (`{}`)",
                            ir.classes[id as usize].fq_name()
                        ));
                    }
                    (Some(inherited), None) => own[slot] = Some(*inherited),
                    _ => {}
                }
            }
        }
        types[id as usize] = own;
    }
    Ok(types)
}

/// A total order over the keys naming one slot, so the one a slot's type is read from does not
/// depend on a map's iteration order.
fn key_order(ir: &IrFile, key: &SlotKey) -> (u8, u32, u32) {
    match key {
        SlotKey::Any(slot) => (0, *slot, 0),
        SlotKey::Function(function) => (1, *function, 0),
        SlotKey::Getter(target) => (2, property_order(*target), 0),
        SlotKey::Setter(target) => (3, property_order(*target), 0),
        SlotKey::LexicalGetter { owner, property } => (
            4,
            ir.class_id_by_name(*owner).unwrap_or(u32::MAX),
            *property,
        ),
        SlotKey::LexicalSetter { owner, property } => (
            5,
            ir.class_id_by_name(*owner).unwrap_or(u32::MAX),
            *property,
        ),
    }
}

fn property_order(target: ResolvedPropertyOverrideTarget) -> u32 {
    match target {
        ResolvedPropertyOverrideTarget::Module(property) => property.raw(),
        ResolvedPropertyOverrideTarget::External(property) => property.raw(),
    }
}

/// The function type of the member `key` names.
fn key_type(
    ir: &IrFile,
    module: &mut Module,
    objects: &ObjectRoot,
    key: &SlotKey,
) -> Result<u32, Unsupported> {
    match key {
        SlotKey::Any(slot) => Ok(objects.any_slot_types[*slot as usize % ANY_SLOTS as usize]),
        SlotKey::Function(function) => method_type(module, ir, *function),
        SlotKey::Getter(target) => property_key_type(ir, module, target, false),
        SlotKey::Setter(target) => property_key_type(ir, module, target, true),
        SlotKey::LexicalGetter { owner, property } | SlotKey::LexicalSetter { owner, property } => {
            let class = ir
                .class_id_by_name(*owner)
                .ok_or("a lexical property with no declaring class")?;
            let declaration = ir.classes[class as usize]
                .properties
                .get(*property as usize)
                .ok_or("a lexical property with no declared property slot")?;
            let function = if matches!(key, SlotKey::LexicalSetter { .. }) {
                declaration.setter
            } else {
                declaration.getter
            };
            method_type(
                module,
                ir,
                function.ok_or("a lexical property with no declared accessor")?,
            )
        }
    }
}

/// The type of one property-accessor slot. A materialized accessor is authoritative for its
/// complete parameter list; only a plain field accessor has no function and uses the property's
/// checked value type to choose its representation signature.
fn property_key_type(
    ir: &IrFile,
    module: &mut Module,
    target: &ResolvedPropertyOverrideTarget,
    setter: bool,
) -> Result<u32, Unsupported> {
    let ResolvedPropertyOverrideTarget::Module(property) = target else {
        return Err("a member overriding a library property".to_string());
    };
    let function = match ir.local_property_layouts.get(property) {
        Some(IrLocalPropertyLayout::Member {
            getter,
            setter: property_setter,
            ty,
            ..
        }) => {
            let function = if setter { *property_setter } else { *getter };
            if let Some(function) = function {
                return method_type(module, ir, function);
            }
            return accessor_type(module, [], *ty, setter);
        }
        Some(IrLocalPropertyLayout::MemberExtension {
            getter,
            setter: property_setter,
            ..
        }) => {
            if setter {
                *property_setter
            } else {
                Some(*getter)
            }
        }
        _ => None,
    }
    .ok_or_else(|| "a property table slot with no recorded accessor".to_string())?;
    method_type(module, ir, function)
}

/// How field `field` of `class` is carried. A shared capture is the cell, not its element.
pub(super) fn field_carrier(
    module: &mut Module,
    ir: &IrFile,
    class: ClassId,
    field: u32,
) -> Result<ValType, Unsupported> {
    let declaration = &ir.classes[class as usize];
    let declared = &declaration.fields[field as usize];
    field_storage(module, ir, class, field, declared.ty)?.ok_or_else(|| {
        format!(
            "a `Unit`-typed field (`{}.{}`)",
            declaration.fq_name(),
            declared.name
        )
    })
}

/// The carrier of constructor argument `index`, a cell when that argument fills a shared capture.
pub(super) fn constructor_argument_carrier(
    module: &mut Module,
    ir: &IrFile,
    class: ClassId,
    index: usize,
    declared: Ty,
) -> Result<ValType, Unsupported> {
    match ir.constructor_shared_cell_element(class, index) {
        Some(element) => cell_reference(module, element),
        None => carrier(declared)?.ok_or_else(|| "a `Unit` constructor parameter".to_string()),
    }
}

/// Whether `field` of `class` stores Kotlin `Unit` as the singleton reference directly (not a
/// shared capture cell).
pub(super) fn is_unit_field(ir: &IrFile, class: ClassId, field: u32) -> bool {
    !ir.shared_class_capture_fields.contains_key(&(class, field))
        && ir.classes[class as usize].fields[field as usize].ty == Ty::Unit
}

/// Wasm result types of a synthesized getter for `field` of `class`: empty when the field holds
/// Kotlin `Unit`, otherwise the single field carrier.
pub(super) fn field_getter_results(
    module: &mut Module,
    ir: &IrFile,
    class: ClassId,
    field: u32,
) -> Result<Vec<ValType>, Unsupported> {
    if is_unit_field(ir, class, field) {
        return Ok(Vec::new());
    }
    Ok(vec![field_carrier(module, ir, class, field)?])
}

/// A shared capture field stores the cell. Every other field stores its declared carrier, except
/// `Unit`, which is carried as the runtime `Unit` singleton reference (`REFERENCE`).
fn field_storage(
    module: &mut Module,
    ir: &IrFile,
    class: ClassId,
    field: u32,
    declared: Ty,
) -> Result<Option<ValType>, Unsupported> {
    match ir.shared_class_capture_fields.get(&(class, field)) {
        Some(&element) => cell_reference(module, element).map(Some),
        None if declared == Ty::Unit => Ok(Some(REFERENCE)),
        None => carrier(declared),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use krusty::backend::class_tables::module_slots::PlanKey;
    use krusty::backend::interface_identity::member_identity;
    use krusty::backend::CheckedBackendCallables;
    use krusty::fir::{CallableId, ExternalCallableId, ResolvedFunctionOverrideTarget};
    use krusty::ir::IrFunctionOverride;
    use krusty::libraries::{
        ExternalCallableKind, ExternalCallableRealization, KlibDeclarationSignature,
        KlibDependencyCallable, LibraryCallable,
    };
    use krusty::metadata::id_signature::{
        callable_signature, CallableShape, ClassScope, DeclarationContainer, Placement,
    };
    use krusty::types::{type_name, SemanticCallableOwner};

    struct SingleCallableProvider {
        identity: ExternalCallableId,
        realization: ExternalCallableRealization,
    }

    impl krusty::symbol_source::SymbolSource for SingleCallableProvider {
        fn external_callable(
            &self,
            identity: ExternalCallableId,
        ) -> Option<ExternalCallableRealization> {
            (identity == self.identity).then(|| self.realization.clone())
        }
    }

    #[test]
    fn inherited_table_rebinds_external_implementation_of_module_interface_member() {
        let package = ["fixture".to_string()];
        let base_owner = type_name("fixture/OpenBase");
        let iface_owner = type_name("fixture/LocalIface");
        let derived_owner = type_name("fixture/Derived");
        let signature = callable_signature(
            DeclarationContainer::<krusty::metadata::semantic::KotlinType> {
                package: &package,
                classes: &[ClassScope {
                    name: "OpenBase",
                    type_parameters: Vec::new(),
                    expect: false,
                }],
                native_interop_library: false,
            },
            &CallableShape {
                name: "produce",
                contexts: Vec::new(),
                receiver: None,
                params: Vec::new(),
                vararg: None,
                type_parameters: Vec::new(),
                expect: false,
                placement: Placement::Ordinary,
            },
        )
        .expect("declaration signature");
        let declaration = KlibDependencyCallable {
            module: "library".into(),
            declaration: KlibDeclarationSignature::Public(signature),
        };
        let identity_bytes = member_identity(&declaration);
        let producer_slot = 5;
        let stale_id = ExternalCallableId::from_raw(1);
        let consumer_id = ExternalCallableId::from_raw(7);

        let mut producer_table = LaidOutSuperclass::default();
        producer_table
            .members
            .insert(PlanKey::DependencyCallable(stale_id), producer_slot);
        let mut declaration_slots = HashMap::default();
        declaration_slots.insert(identity_bytes, producer_slot);
        let record = LaidOutClass {
            class_identity: None,
            structure: 0,
            table_type: 0,
            declaration_slots,
            fields: Vec::new(),
            base: OwnedBase::None,
            slot_types: Vec::new(),
            entries: Vec::new(),
            ancestors: Vec::new(),
            constructors: Vec::new(),
            constructor_entries: Vec::new(),
            constructor_identities: Vec::new(),
            constructor_default_ordinals: Vec::new(),
            methods: HashMap::default(),
            activation: Vec::new(),
            table: producer_table,
            interface_bodies: HashMap::default(),
            dependency_implementations: Vec::new(),
            function_arities: Vec::new(),
            suspend_function_arities: Vec::new(),
            refusal: None,
        };

        let mut ir = IrFile::default();
        ir.function_overrides.insert(
            derived_owner,
            vec![IrFunctionOverride {
                implementation: ResolvedFunctionOverrideTarget::External(consumer_id),
                implementation_function: None,
                implementation_owner: base_owner,
                overridden: ResolvedFunctionOverrideTarget::Module(CallableId::from_raw(0)),
                overridden_owner: iface_owner,
                overridden_semantic_role: None,
                collection_barrier: None,
                overridden_is_interface: true,
                name: "produce".into(),
                declared_parameters: Vec::new(),
                declared_result: Ty::String,
                applied_parameters: Vec::new(),
                applied_result: Ty::String,
                implementation_parameters: Vec::new(),
                implementation_parameter_identities: Vec::new(),
                overridden_parameter_identities: Vec::new(),
                implementation_result: Ty::String,
                suspend: true,
                has_kotlin_superclass_override: false,
                depth: 1,
            }],
        );

        let mut callable = LibraryCallable::library(
            "fixture/OpenBase",
            "produce",
            vec![],
            Ty::String,
            Ty::String,
            "",
        );
        callable.external_identity = Some(consumer_id);
        let provider = SingleCallableProvider {
            identity: consumer_id,
            realization: ExternalCallableRealization {
                callable,
                kind: ExternalCallableKind::Member,
                declaration_owner: Some(SemanticCallableOwner::Classifier(base_owner)),
                parameter_identities: Box::new([]),
                declaration_signature: Some(declaration.declaration.clone()),
                dependency_callable: Some(declaration),
                direct_c_function: None,
                struct_member: None,
                klib_body_companion_receiver: None,
                klib_body_type_parameters: Box::new([]),
                klib_body_declaration_modifiers: None,
                klib_body_class_contract: None,
                klib_body_accessor: None,
                klib_body_vararg_index: None,
                klib_body_parameter_defaults: None,
                declares_parameter_defaults: false,
                default_parameters: Default::default(),
                composable_parameters: Default::default(),
                synthetic_parameters: Default::default(),
                target_scheme: None,
                companion_extension: false,
                klib_compiled_function_parameters: None,
            },
        };
        let callables = CheckedBackendCallables::freeze(&ir, &provider).expect("freeze override");
        let rebound = inherited_table(&record, &ir, &callables);
        assert_eq!(
            rebound
                .members
                .get(&PlanKey::DependencyCallable(consumer_id)),
            Some(&producer_slot),
        );
        assert!(!rebound
            .members
            .contains_key(&PlanKey::DependencyCallable(stale_id)));
    }

    use krusty::ir::{IrClass, IrField};

    #[test]
    fn unit_typed_field_lays_out_as_reference_carrier_and_void_getter() {
        let mut ir = IrFile::default();
        let mut holder = IrClass::synthetic(krusty::types::type_name("app/ByUnit"));
        holder
            .fields
            .push(IrField::new("s$delegate".to_owned(), Ty::Unit));
        let class = ir.add_class(holder);
        let mut module = Module::default();

        assert_eq!(field_carrier(&mut module, &ir, class, 0), Ok(REFERENCE));
        assert_eq!(
            field_getter_results(&mut module, &ir, class, 0),
            Ok(Vec::new())
        );
        let fields = own_fields(&mut module, &ir, class).expect("Unit field layout");
        assert_eq!(
            fields,
            vec![FieldType {
                storage: StorageType::Val(REFERENCE),
                mutable: true,
            }]
        );
    }
}
