//! Object layout and virtual-dispatch tables for the classes of one IR file, as Native lays them
//! out in memory.
//!
//! Which fields precede a class's own, and which slot each member dispatches through, are the
//! shared class tables' answers (`krusty::backend::class_tables`); this module adds what is Native's
//! own: the byte offset of every field, the descriptor's reference offsets, and what realizes each
//! slot in the runtime — `kotlin.Any`'s members by runtime symbol, and the members of annotation
//! instances and value-class boxes, which Native synthesizes.
//!
//! **Layout** is the classic single-inheritance one: the object header, then the superclass's
//! fields as a prefix in the superclass's order, then this class's fields in declaration order,
//! each aligned to its size, and the whole rounded up to 8. A subclass's first field follows the
//! superclass's last one directly, not the superclass's rounded size. The same offsets feed both
//! the loads and stores the generator emits and the `reference_offsets` table in the class's
//! descriptor, so the program and the collector cannot disagree about where a reference is.
//!
//! **Refusals.** [`check_supported`] declines, by name, the two class kinds this model does not lay
//! out — an annotation's implementation class and a callable reference's class. Shared class
//! tables require the superclass layout. The emitter orders source files to supply it first.
//!
//! **A superclass an earlier file laid out** is read from its record
//! ([`crate::laid_out_classes`]): its fields end where a subclass's begin, its reference offsets
//! lead the subclass's, and every vtable slot the subclass does not override is that file's entry
//! ([`Slot::Inherited`]).
//!
//! **Interfaces** of the module are not slots of the vtable: each class also has an interface
//! table indexed by the module-wide member number ([`Dispatch::Interface`]), so a call through an
//! interface reaches the receiver's implementation from any file.

use krusty::backend::value_classes::ValueClassInventory;
use krusty::fx_hash::{HashMap, HashSet};

use krusty::backend::class_tables::module_interfaces::ModuleInterfaces;
use krusty::backend::class_tables::module_slots::{ModuleSlotPlan, PlanKey};
use krusty::backend::class_tables::planned_itable::InterfaceEntry;
use krusty::backend::class_tables::{self, ClassTable, LaidOutSuperclass, Representation};
use krusty::fir::{CallableId, PropertyId, ResolvedPropertyOverrideTarget};
use krusty::ir::{ClassId, FunId, IrClass, IrFile};
use krusty::types::{Ty, TypeName};

use super::laid_out_classes::{LaidOutClass, LaidOutClasses};

pub(super) use krusty::backend::class_tables::{
    function_key, local_property_target, member_property_access, AccessorRole, AnyMember,
    MemberPropertyAccess, SlotKey,
};

/// The construct a lowering declined, phrased for a diagnostic.
pub(super) type Unsupported = String;

/// How a Kotlin type is carried in memory, named by the runtime's `kt_*` typedef for the scalar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum CKind {
    /// Kotlin `Unit` in return position: no value.
    Void,
    /// A machine scalar, named by the runtime's `kt_*` typedef.
    Scalar(&'static str),
    /// A `KRef`: every reference, including a boxed `Int?` and an erased type parameter.
    Ref,
}

impl CKind {
    /// The carrier's size in bytes, which is also its alignment on every supported target.
    pub(super) fn size(self) -> u32 {
        match self {
            Self::Void => 0,
            Self::Scalar("kt_boolean" | "kt_byte") => 1,
            Self::Scalar("kt_short" | "kt_char") => 2,
            Self::Scalar("kt_int" | "kt_float") => 4,
            Self::Scalar(_) | Self::Ref => 8,
        }
    }
}

/// The carrier for a Kotlin type as this target carries it: a value class is its underlying value
/// wherever the representation policy projects it (see `krusty::backend::value_classes`).
pub(super) fn c_kind(values: &ValueClassInventory, ty: Ty) -> CKind {
    machine_kind(values.project(ty))
}

/// How a value of `ty` is REPRESENTED: its carrier, and the value class it is carried unboxed
/// for, if any. Two signatures agree only where both do — a value class over `Any` and `Any` share
/// a carrier, and still differ, because one is the value and the other a box of it.
pub(super) fn representation(
    values: &ValueClassInventory,
    ty: Ty,
) -> (CKind, Option<krusty::types::TypeName>) {
    (c_kind(values, ty), values.unboxed(ty))
}

/// The carrier for a type already projected. A nullable primitive is deliberately NOT a scalar:
/// `Int?` has to represent `null`, so it boxes, exactly as it does on the JVM. A type parameter
/// erases to a reference, as it does there too.
fn machine_kind(ty: Ty) -> CKind {
    match ty {
        Ty::Unit => CKind::Void,
        Ty::Boolean => CKind::Scalar("kt_boolean"),
        // An unsigned integer is a built-in value class that common lowering erases to the signed
        // machine integer of its width (`machine_carrier`), so it is carried by that scalar and
        // never as a reference; only its operations differ.
        Ty::Byte | Ty::UByte => CKind::Scalar("kt_byte"),
        Ty::Short | Ty::UShort => CKind::Scalar("kt_short"),
        Ty::Int | Ty::UInt => CKind::Scalar("kt_int"),
        Ty::Long | Ty::ULong => CKind::Scalar("kt_long"),
        Ty::Char => CKind::Scalar("kt_char"),
        Ty::Float => CKind::Scalar("kt_float"),
        Ty::Double => CKind::Scalar("kt_double"),
        _ => CKind::Ref,
    }
}

/// `kotlin.Enum`'s own storage, which every enum class carries ahead of its own fields: the
/// constant's NAME and its position among the constants. Kotlin reads both through `name` and
/// `ordinal`, and `toString` answers with the name. The enum's superclass is not a class in this
/// file — it is the language's own — so these offsets are the one place the layout of that base is
/// written down.
pub(super) const ENUM_NAME_OFFSET: u32 = HEADER_SIZE;
pub(super) const ENUM_ORDINAL_OFFSET: u32 = HEADER_SIZE + 8;
pub(super) const ENUM_FIELDS_END: u32 = HEADER_SIZE + 12;

/// The field a value class's box holds its value in: the exact backing-field coordinate common IR
/// recorded on its sole stored property. Never chosen by position or recovered from the property's
/// spelling; a declaration with no coordinate or more than one declines. The one exception is a
/// class the target carries as a value without declaring one, whose single declared field is the
/// storage.
pub(super) fn value_field(ir: &IrFile, class: ClassId) -> Result<u32, Unsupported> {
    let declaration = &ir.classes[class as usize];
    let name = declaration.fq_name();
    let mut coordinates = declaration
        .properties
        .iter()
        .filter_map(|property| property.backing_field);
    let Some(field) = coordinates.next() else {
        // A class the target carries as a value without declaring one (`NativePointed`,
        // [`krusty::backend::address_carriers`]) is its single declared field: a dependency class
        // records its fields, not a property per field, so the declaration's one field is the exact
        // storage the carrier stands for. A declared value class always records its coordinate.
        return match declaration.fields.len() {
            1 if is_carried_without_coordinate(declaration) => Ok(0),
            _ => Err(format!(
                "a value class whose property has no recorded field (`{name}`)"
            )),
        };
    };
    if coordinates.next().is_some() {
        return Err(format!(
            "a single-field value class with more than one recorded property field (`{name}`)"
        ));
    }
    declaration
        .fields
        .get(field as usize)
        .map(|_| field)
        .ok_or_else(|| format!("a value class whose property field is absent (`{name}`)"))
}

/// A class the target carries as a value without declaring one and whose library records no
/// property coordinate for its field: its declared field is stored at its own physical type.
fn is_carried_without_coordinate(declaration: &IrClass) -> bool {
    !declaration.is_value
        && declaration
            .properties
            .iter()
            .all(|property| property.backing_field.is_none())
}

/// The type a field is STORED at. A value class's box holds its value at the underlying type its
/// checked declaration states, which a generic one's IR field does not spell: `value class W<T :
/// Int>(val v: T)` holds an `Int` in a field the IR types `T`. Every other field is stored at its
/// own physical type.
pub(super) fn field_storage_ty(
    values: &ValueClassInventory,
    ir: &IrFile,
    class: ClassId,
    index: u32,
) -> Result<Ty, Unsupported> {
    let declaration = &ir.classes[class as usize];
    let storage = if values.is_value_class(declaration.fq_name)
        && !is_carried_without_coordinate(declaration)
        && value_field(ir, class)? == index
    {
        values.underlying(declaration.fq_name).ok_or_else(|| {
            format!(
                "a value class with no checked underlying type (`{}`)",
                declaration.fq_name()
            )
        })?
    } else {
        super::captures::physical_ty(ir, class, index, declaration.fields[index as usize].ty)
    };
    // A `Unit` field holds the runtime `Unit` singleton as a traced reference slot so `Unit`
    // delegates and properties store a valid reference without a zero-byte field representation.
    Ok(if storage == Ty::Unit {
        Ty::nullable(Ty::obj("kotlin/Any"))
    } else {
        storage
    })
}

/// Whether a class is an enum: it extends `kotlin.Enum`, which no file declares.
pub(super) fn is_enum(class: &IrClass) -> bool {
    class.superclass == krusty::types::wk::kotlin_enum()
}

/// A base class no file declares, whose layout the RUNTIME owns.
///
/// `kotlin.Enum` is the same idea spelled out above, and this is the rest of the family: a source
/// class may extend `kotlin.Throwable` or any of the exceptions Kotlin declares under it, and the
/// runtime already carries a `KType` and a storage layout for each — that is what makes `catch (e:
/// Exception)` take such a subclass without anything further, since matching a clause walks the
/// `base` chain those descriptors already form.
#[derive(Clone, Copy)]
pub(super) struct ExternalBase {
    /// The runtime's `KType` for this class, by data symbol.
    pub descriptor: &'static str,
    /// The first byte after the base's own storage — where a subclass's fields begin.
    pub fields_end: u32,
    /// Reference fields the base contributes, as offsets the collector traces.
    pub reference_offsets: &'static [u32],
    /// What the base puts in `kotlin.Any`'s three slots, by runtime symbol.
    pub any_slots: [&'static str; ANY_SLOTS as usize],
}

/// `kotlin.Throwable`'s storage prefix must match the runtime's `struct KThrowable`.
const THROWABLE_MESSAGE_OFFSET: u32 = HEADER_SIZE;
pub(super) const THROWABLE_CAUSE_OFFSET: u32 = HEADER_SIZE + 8;
pub(super) const THROWABLE_SUPPRESSED_OFFSET: u32 = HEADER_SIZE + 16;
/// The `NativePtrArray` of return addresses captured at construction (`stackTrace`).
pub(super) const THROWABLE_STACK_TRACE_OFFSET: u32 = HEADER_SIZE + 24;
const THROWABLE_STACK_FRAMES_OFFSET: u32 = HEADER_SIZE + 32;
const THROWABLE_FIELDS_END: u32 = HEADER_SIZE + 40;
const THROWABLE_REFERENCE_OFFSETS: &[u32] = &[
    THROWABLE_MESSAGE_OFFSET,
    THROWABLE_CAUSE_OFFSET,
    THROWABLE_SUPPRESSED_OFFSET,
    THROWABLE_STACK_TRACE_OFFSET,
    THROWABLE_STACK_FRAMES_OFFSET,
];

/// The base `superclass` names, when it is one the runtime owns rather than one this file declares.
///
/// Which classes those are, and under which of the two providers' spellings they arrive, is
/// [`crate::intrinsics::throwable_descriptor`]'s to know — this adds only the LAYOUT, which
/// is a fact about emitting a subclass rather than about naming the base.
pub(super) fn external_base(superclass: TypeName) -> Option<ExternalBase> {
    // Each of these wears `KThrowable`'s layout and `Throwable`'s own `toString`; only the
    // descriptor — and so the position in the `catch`-matching chain — differs.
    let descriptor = super::intrinsics::throwable_descriptor(superclass)?;
    Some(ExternalBase {
        descriptor,
        fields_end: THROWABLE_FIELDS_END,
        reference_offsets: THROWABLE_REFERENCE_OFFSETS,
        any_slots: [
            "kt_any_equals",
            "kt_any_hash_code",
            "kt_throwable_to_string",
        ],
    })
}

/// Where a subclass writes the message given to its Throwable base constructor.
pub(super) const EXTERNAL_BASE_FIELD_OFFSET: u32 = THROWABLE_MESSAGE_OFFSET;

/// The size of an object header: one pointer to the type.
pub(super) const HEADER_SIZE: u32 = 8;

/// Where one of a class's OWN fields lives.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct FieldLayout {
    pub offset: u32,
    pub kind: CKind,
}

/// What a vtable slot holds: a shared table's slot as Native realizes it, plus the members Native
/// synthesizes itself. The variants shared with [`class_tables::Slot`] mean what they mean there.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(super) enum Slot {
    /// One of `kotlin.Any`'s defaults, by runtime symbol.
    Runtime(&'static str),
    /// An emitted method.
    Function(FunId),
    /// An abstract member: the runtime's loud failure, never a jump through NULL.
    Abstract,
    /// A synthesized getter for a property with a backing field and no source getter.
    FieldGetter { class: ClassId, field: u32 },
    /// A synthesized setter, likewise.
    FieldSetter { class: ClassId, field: u32 },
    /// See [`class_tables::Slot::Bridge`].
    Bridge {
        declared: FunId,
        target_slot: Option<u32>,
        target: FunId,
    },
    /// See [`class_tables::Slot::DeclaredBridge`].
    DeclaredBridge {
        parameters: Box<[Ty]>,
        result: Ty,
        target_slot: Option<u32>,
        target: FunId,
    },
    /// See [`class_tables::Slot::LaidOutBridge`].
    LaidOutBridge {
        declared: Box<[Ty]>,
        declared_result: Ty,
        implemented: Box<[Ty]>,
        implemented_result: Ty,
        target_slot: u32,
    },
    /// See [`class_tables::Slot::FunctionBridge`].
    FunctionBridge {
        arity: usize,
        target_slot: u32,
        target: FunId,
    },
    /// `kotlin.Any`'s three for an ANNOTATION instance. Kotlin defines all three over the
    /// annotation's members, and an ARRAY member is compared, hashed and rendered by CONTENT —
    /// which is what separates it from a data class, where an array member is compared by
    /// identity. `hashCode` is the contract sum of `(127 * name.hashCode()) xor value.hashCode()`,
    /// and a program can read it: the corpus computes the same sum in Kotlin and compares.
    AnnotationMember { class: ClassId, member: AnyMember },
    /// A value class's own member, reached through its BOX. The member itself takes the value as
    /// `this` — that is what a value class is — while a vtable is read off an object, so this
    /// entry takes the box, reads the value out of it, and calls the member with that.
    ValueBridge { class: ClassId, function: FunId },
    /// See [`class_tables::Slot::AccessorBridge`].
    AccessorBridge {
        declared: Ty,
        implemented: Ty,
        /// The operands between the receiver and the value, on each side.
        operands: Vec<(Ty, Ty)>,
        setter: bool,
        target_slot: u32,
    },
    /// See [`InterfaceEntry::ModuleFunction`]: an interface's body another file defines.
    ModuleFunction(CallableId),
    /// See [`InterfaceEntry::ModuleAccessor`]: an interface property accessor's body another file
    /// defines.
    ModuleAccessor { property: PropertyId, setter: bool },
    /// What the vtable of the nearest superclass an earlier file laid out holds at `slot`.
    Inherited { slot: u32 },
    /// What the interface table of the nearest superclass an earlier file laid out holds at
    /// `number`, which no class slot of it fills: a bridge.
    InheritedInterface { number: u32 },
}

impl Slot {
    /// An interface table entry as Native realizes it.
    fn interface_entry(entry: InterfaceEntry, root: Root<'_>, number: u32) -> Self {
        match entry {
            InterfaceEntry::Slot(slot) => Self::realized(slot, root),
            InterfaceEntry::ModuleFunction(callable) => Self::ModuleFunction(callable),
            InterfaceEntry::ModuleAccessor { property, setter } => {
                Self::ModuleAccessor { property, setter }
            }
            InterfaceEntry::Inherited => Self::InheritedInterface { number },
        }
    }

    /// A default body (or a bridge to one) a `fun interface` supplies to an object a lambda
    /// becomes. Such a body is never one of `kotlin.Any`'s members, the only slots `root` decides.
    pub(super) fn lambda_object_body(slot: class_tables::Slot) -> Self {
        Self::realized(slot, Root::LaidOut)
    }

    /// A shared table's slot as Native realizes it, where `kotlin.Any`'s members are those of the
    /// base the hierarchy's `root` extends.
    fn realized(slot: class_tables::Slot, root: Root<'_>) -> Self {
        match slot {
            // Above a superclass an earlier file laid out, `kotlin.Any`'s members are whatever
            // that file realized them as: a `Throwable` base renders its own way.
            class_tables::Slot::AnyMember(member) => match root {
                Root::InFile(root) => Self::Runtime(any_member_symbol(root, member)),
                Root::LaidOut => Self::Inherited {
                    slot: member.slot(),
                },
            },
            class_tables::Slot::ThrowableMember(member) => {
                Self::Runtime(throwable_member_symbol(member))
            }
            class_tables::Slot::Function(function) => Self::Function(function),
            class_tables::Slot::Abstract => Self::Abstract,
            class_tables::Slot::FieldGetter { class, field } => Self::FieldGetter { class, field },
            class_tables::Slot::FieldSetter { class, field } => Self::FieldSetter { class, field },
            class_tables::Slot::Bridge {
                declared,
                target_slot,
                target,
            } => Self::Bridge {
                declared,
                target_slot,
                target,
            },
            class_tables::Slot::DeclaredBridge {
                parameters,
                result,
                target_slot,
                target,
            } => Self::DeclaredBridge {
                parameters,
                result,
                target_slot,
                target,
            },
            class_tables::Slot::LaidOutBridge {
                declared,
                declared_result,
                implemented,
                implemented_result,
                target_slot,
            } => Self::LaidOutBridge {
                declared,
                declared_result,
                implemented,
                implemented_result,
                target_slot,
            },
            class_tables::Slot::FunctionBridge {
                arity,
                target_slot,
                target,
            } => Self::FunctionBridge {
                arity,
                target_slot,
                target,
            },
            class_tables::Slot::AccessorBridge {
                declared,
                implemented,
                operands,
                setter,
                target_slot,
            } => Self::AccessorBridge {
                declared,
                implemented,
                operands,
                setter,
                target_slot,
            },
            class_tables::Slot::Inherited { slot } => Self::Inherited { slot },
        }
    }
}

/// `kotlin.Any`'s own members, in their fixed slot order, by runtime symbol.
pub(super) const KOTLIN_ANY_SLOTS: [&str; 3] =
    ["kt_any_equals", "kt_any_hash_code", "kt_any_to_string"];

/// Where the hierarchy of a class starts, as its `kotlin.Any` members read it.
#[derive(Clone, Copy)]
enum Root<'a> {
    /// The class at the top of the hierarchy in this file, whose base is `kotlin.Any` or one the
    /// runtime owns.
    InFile(&'a IrClass),
    /// A superclass an earlier file laid out.
    LaidOut,
}

impl<'a> Root<'a> {
    fn of(ir: &'a IrFile, id: ClassId, table: &ClassTable) -> Self {
        match table.laid_out_superclass {
            Some(_) => Self::LaidOut,
            None => Self::InFile(root_class(ir, id)),
        }
    }
}

/// The runtime symbol realizing `kotlin.Any`'s `member` for objects whose hierarchy in this file
/// starts at `root`.
///
/// A base the runtime owns fills `kotlin.Any`'s three its own way — a `Throwable` renders as
/// `qualified.Name: message` rather than by identity — and Kotlin's `Enum.toString()` is the
/// constant's name, which the runtime answers because the storage it reads belongs to
/// `kotlin.Enum`, a base no file declares.
fn any_member_symbol(root: &IrClass, member: AnyMember) -> &'static str {
    if member == AnyMember::ToString && is_enum(root) {
        return "kt_enum_to_string";
    }
    let defaults = match external_base(root.superclass) {
        Some(base) => base.any_slots,
        None => KOTLIN_ANY_SLOTS,
    };
    defaults[member.slot() as usize]
}

/// The dispatch numbering of the module's named classes, as every file of the module reads it.
/// `values` must be the module-wide answer ([`ValueClassInventory::of_module_classes`]), so the
/// numbering does not depend on which file asks.
pub(super) fn module_plan(
    classes: &krusty::backend::class_tables::module_classes::ModuleClasses,
    values: &ValueClassInventory,
    declarations: &krusty::backend::CheckedBackendCallables,
    classifiers: &dyn krusty::backend::BackendClassifierSource,
    laid_out: &LaidOutClasses,
) -> ModuleSlotPlan {
    ModuleSlotPlan::build_with_published_slots(
        classes,
        &NativeRepresentation {
            values,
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
            Ok(laid_out
                .published_layout(&identity)?
                .map(|layout| layout.slots.clone()))
        },
    )
}

/// The numbering of the dependency classes `ir`'s body-local classes extend, which the module-wide
/// plan lacks because Pass 1 cannot see a local class's superclass.
pub(super) fn local_dependency_plan(
    ir: &IrFile,
    values: &ValueClassInventory,
    declarations: &krusty::backend::CheckedBackendCallables,
    classifiers: &dyn krusty::backend::BackendClassifierSource,
    laid_out: &LaidOutClasses,
) -> Option<ModuleSlotPlan> {
    class_tables::local_dependency_classes(ir)
        .map(|classes| module_plan(&classes, values, declarations, classifiers, laid_out))
}

/// Whether the runtime owns `superclass`, a base no file lays out.
fn runtime_owns_base(superclass: TypeName) -> bool {
    superclass == krusty::types::wk::kotlin_enum() || external_base(superclass).is_some()
}

/// Whether a class of `ir` extends a class no unit has laid out yet: the unit's tables wait for the
/// unit that lays that class out.
pub(super) fn extends_a_class_not_laid_out(ir: &IrFile, laid_out: &LaidOutClasses) -> bool {
    class_tables::extends_a_class_not_laid_out(&runtime_owns_base, ir, &|superclass| {
        laid_out.get(superclass).is_some()
    })
}

/// How Native carries values, as the shared tables ask it.
struct NativeRepresentation<'v> {
    values: &'v ValueClassInventory,
    callables: &'v krusty::backend::CheckedBackendCallables,
}

impl Representation for NativeRepresentation<'_> {
    fn same(&self, a: Ty, b: Ty) -> bool {
        representation(self.values, a) == representation(self.values, b)
    }

    fn owns_base(&self, superclass: TypeName) -> bool {
        runtime_owns_base(superclass)
    }

    fn runtime_exception_base(&self, superclass: TypeName) -> bool {
        super::intrinsics::throwable_descriptor(superclass).is_some()
    }

    fn dependency_callable(
        &self,
        callable: krusty::fir::ExternalCallableId,
    ) -> Option<&krusty::backend::BackendCallableFact> {
        self.callables.callable(callable)
    }
}

/// The runtime reader of one of `Throwable`'s two fields.
pub(super) fn throwable_member_symbol(member: class_tables::ThrowableMember) -> &'static str {
    match member {
        class_tables::ThrowableMember::Message => "kt_throwable_message",
        class_tables::ThrowableMember::Cause => "kt_throwable_cause",
    }
}

#[derive(Clone, Debug)]
pub(super) struct ClassLayout {
    /// The superclass in this file, or `None` for a class extending `kotlin.Any`.
    pub superclass: Option<ClassId>,
    /// The nearest superclass an earlier file laid out, whose record [`Slot::Inherited`] and
    /// [`Slot::InheritedInterface`] entries read.
    pub laid_out_superclass: Option<TypeName>,
    /// Parallel to `IrClass::fields`.
    pub fields: Vec<FieldLayout>,
    /// The first byte after the last field, before any rounding — where a subclass's own fields
    /// begin, exactly as C packs the members of a struct that spells the superclass's fields out
    /// as a prefix.
    pub fields_end: u32,
    /// Bytes including the header, rounded up to 8.
    pub instance_size: u32,
    /// Every reference field, inherited ones first — what the collector traces.
    pub reference_offsets: Vec<u32>,
    pub vtable: Vec<Slot>,
    pub slots: HashMap<SlotKey, u32>,
    /// Indexed by the module-wide interface member number; empty for a class implementing no
    /// interface of the module. An interface's own is what an implementor supplying nothing would
    /// hold: where an object a lambda becomes starts.
    pub itable: Vec<Slot>,
}

/// The layouts of every class in a file, indexed by `ClassId`, plus the order in which a
/// superclass precedes its subclasses.
#[derive(Debug)]
pub(super) struct ClassModel {
    pub layouts: Vec<ClassLayout>,
    pub order: Vec<ClassId>,
    /// Every interface of this file each class implements, transitively. Indexed by `ClassId`.
    pub interfaces: Vec<Vec<ClassId>>,
    /// Every module interface each class implements (an interface: extends), itself included —
    /// what its descriptor carries so `is` can answer for a type that is not on the
    /// single-inheritance chain. Indexed by `ClassId`.
    pub implemented: Vec<Vec<TypeName>>,
    /// The checked callable each function of this file realizes.
    callables: HashMap<FunId, CallableId>,
    /// What a later file extending each class reads of its tables. Indexed by `ClassId`.
    pub laid_out_tables: Vec<LaidOutSuperclass>,
    /// The methods of a dependency class its table does not dispatch, called directly
    /// ([`class_tables::ClassTable::direct_methods`]).
    direct_methods: HashSet<FunId>,
    /// The module's interface numbers, extended with the interfaces this file installed.
    numbers: ModuleInterfaces,
}

/// Which table a member dispatches through, and at which index.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Dispatch {
    /// The receiver's class table, by class slot.
    Class(u32),
    /// The receiver's interface table, by module-wide member number.
    Interface(u32),
    /// A function type's `invoke`, by the physical operand count of the call: the function
    /// protocol, which no module numbers (`native::interface_calls`).
    Function(usize),
}

impl ClassModel {
    /// The function types `class`'s instances implement, each with the slot of the bridge a call
    /// through that function type reaches ([`class_tables::ClassTable::function_invokes`]).
    pub(super) fn function_invokes(&self, class: ClassId) -> &[class_tables::FunctionInvoke] {
        &self.laid_out_tables[class as usize].function_invokes
    }

    /// Whether `function` is a method its class's table does not dispatch, which a call reaches
    /// directly.
    pub(super) fn is_direct(&self, function: FunId) -> bool {
        self.direct_methods.contains(&function)
    }

    /// The interface numbers of this file: the module's, then those of the interfaces the file
    /// installed.
    pub(super) fn numbers(&self) -> &ModuleInterfaces {
        &self.numbers
    }

    pub(super) fn layout(&self, class: ClassId) -> &ClassLayout {
        &self.layouts[class as usize]
    }

    /// The class slot a member dispatches through, looked up on the class the call names. An
    /// interface has no class slots of its own beyond `kotlin.Any`'s; see [`Self::dispatch`].
    pub(super) fn slot(&self, class: ClassId, key: &SlotKey) -> Option<u32> {
        self.layout(class).slots.get(key).copied()
    }

    /// The method `class` runs for the member `key` names; see [`class_tables::supplied_method`].
    pub(super) fn method(
        &self,
        class: ClassId,
        key: &SlotKey,
    ) -> Result<Option<krusty::ir::FunId>, &'static str> {
        let layout = self.layout(class);
        class_tables::supplied_method(&layout.vtable, &layout.slots, key, |slot| match slot {
            Slot::Function(method)
            | Slot::Bridge { target: method, .. }
            | Slot::DeclaredBridge { target: method, .. } => {
                class_tables::SuppliedSlot::Method(*method)
            }
            Slot::AccessorBridge { target_slot, .. } => {
                class_tables::SuppliedSlot::Through(*target_slot)
            }
            _ => class_tables::SuppliedSlot::Other,
        })
    }

    /// How a call through `class`, which `ir` declares, reaches the member `key` names: by its
    /// class slot, or for an interface by the member's module-wide number.
    pub(super) fn dispatch(
        &self,
        ir: &IrFile,
        numbers: &ModuleInterfaces,
        class: ClassId,
        key: &SlotKey,
    ) -> Option<Dispatch> {
        if !ir.classes[class as usize].is_interface {
            return self.slot(class, key).map(Dispatch::Class);
        }
        if let Some(slot) = self.slot(class, key) {
            return Some(Dispatch::Class(slot));
        }
        let plan_key = match key {
            SlotKey::Function(fid) => match self.callables.get(fid) {
                Some(&callable) => PlanKey::Callable(callable),
                // An interface a KLIB unit installed has no checked callable: its numbers are
                // the file's own.
                None => PlanKey::Installed(*fid),
            },
            SlotKey::Getter(ResolvedPropertyOverrideTarget::Module(property)) => {
                PlanKey::Getter(*property)
            }
            SlotKey::Setter(ResolvedPropertyOverrideTarget::Module(property)) => {
                PlanKey::Setter(*property)
            }
            SlotKey::Getter(ResolvedPropertyOverrideTarget::External(_))
            | SlotKey::Setter(ResolvedPropertyOverrideTarget::External(_))
            | SlotKey::LexicalGetter { .. }
            | SlotKey::LexicalSetter { .. }
            | SlotKey::Any(_) => return None,
        };
        numbers.number(plan_key).map(Dispatch::Interface)
    }
}

/// Reject, by name, a class this step does not lower.
pub(super) fn check_supported(class: &IrClass) -> Result<(), Unsupported> {
    let name = class.fq_name();
    let construct = if class.annotation_impl_of.is_some() {
        "an annotation implementation class"
    } else if class.prop_ref.is_some() || class.func_ref.is_some() {
        "a callable reference"
    } else {
        return Ok(());
    };
    Err(format!("{construct} (`{name}`)"))
}

/// How many slots `kotlin.Any` occupies at the front of every vtable.
const ANY_SLOTS: u32 = class_tables::ANY_SLOTS;

/// Build the layout and vtable of every class in `ir`, superclasses first.
pub(super) fn build(
    ir: &IrFile,
    values: &ValueClassInventory,
    plan: &ModuleSlotPlan,
    extended: &mut class_tables::module_interfaces::ExtendedNumbers,
    laid_out: &LaidOutClasses,
    callables: &krusty::backend::CheckedBackendCallables,
    local_plan: Option<&ModuleSlotPlan>,
) -> Result<ClassModel, Unsupported> {
    for class in &ir.classes {
        check_supported(class)?;
    }
    let numbered = class_tables::build_numbered(
        &NativeRepresentation { values, callables },
        ir,
        plan,
        local_plan,
        extended,
        &|superclass| laid_out.get(superclass).map(|record| record.table.clone()),
    )?;
    let mut layouts: Vec<Option<ClassLayout>> = vec![None; ir.classes.len()];
    for &id in &numbered.order {
        let table = &numbered.tables[id as usize];
        let layout = {
            let parent = table.superclass.map(|parent| {
                layouts[parent as usize]
                    .as_ref()
                    .expect("superclasses are laid out first")
            });
            let laid_out_parent = match table.superclass {
                Some(_) => None,
                None => table.laid_out_superclass.map(|name| {
                    laid_out
                        .get(name)
                        .expect("the tables extend a recorded class")
                }),
            };
            let mut layout = layout_class(values, ir, id, table, (parent, laid_out_parent))?;
            let root = Root::of(ir, id, table);
            layout.itable = numbered.interface_tables.tables[id as usize]
                .iter()
                .enumerate()
                .map(|(number, entry)| Slot::interface_entry(entry.clone(), root, number as u32))
                .collect();
            layout
        };
        layouts[id as usize] = Some(layout);
    }
    let mut layouts: Vec<ClassLayout> = layouts
        .into_iter()
        .map(|layout| layout.expect("every class was laid out"))
        .collect();
    // A value class's own members take the VALUE as `this`, and a vtable is read off its box, so
    // every entry naming one of them reaches it through a bridge that unboxes first.
    for (id, class) in ir.classes.iter().enumerate() {
        if !values.is_value_class(class.fq_name) {
            continue;
        }
        let layout = &mut layouts[id];
        for slot in layout.vtable.iter_mut().chain(layout.itable.iter_mut()) {
            if let Slot::Function(function) = *slot {
                if class.methods.contains(&function) {
                    *slot = Slot::ValueBridge {
                        class: id as ClassId,
                        function,
                    };
                }
            }
        }
    }
    let laid_out_tables = (0..ir.classes.len())
        .map(|id| LaidOutSuperclass {
            slots: layouts[id].vtable.len() as u32,
            interfaces: numbered.interface_tables.implemented[id].clone(),
            interface_entries: numbered.interface_tables.members[id].clone(),
            members: numbered.members[id].clone(),
            function_invokes: numbered.tables[id].function_invokes.clone(),
        })
        .collect();
    let direct_methods = numbered
        .tables
        .iter()
        .flat_map(|table| table.direct_methods.iter().copied())
        .collect();
    Ok(ClassModel {
        direct_methods,
        laid_out_tables,
        layouts,
        order: numbered.order,
        interfaces: numbered.interfaces,
        implemented: numbered.interface_tables.implemented,
        numbers: numbered.numbers,
        callables: ir
            .checked_callable_functions
            .iter()
            .map(|(callable, function)| (*function, *callable))
            .collect(),
    })
}

fn round_up(value: u32, alignment: u32) -> u32 {
    value.div_ceil(alignment) * alignment
}

/// The class at the top of `id`'s hierarchy in this file.
fn root_class(ir: &IrFile, mut id: ClassId) -> &IrClass {
    while let Some(parent) = ir.class_id_by_name(ir.classes[id as usize].superclass) {
        id = parent;
    }
    &ir.classes[id as usize]
}

/// Lay out class `id` in memory over its shared `table`, whose superclass is either in this file
/// (already laid out) or one an earlier file laid out.
fn layout_class(
    values: &ValueClassInventory,
    ir: &IrFile,
    id: ClassId,
    table: &ClassTable,
    superclass: (Option<&ClassLayout>, Option<&LaidOutClass>),
) -> Result<ClassLayout, Unsupported> {
    let class = &ir.classes[id as usize];

    // ---- fields ----
    let external = external_base(class.superclass);
    let (mut end, mut reference_offsets) = match superclass {
        (Some(parent), _) => (parent.fields_end, parent.reference_offsets.clone()),
        (None, Some(laid_out)) => (laid_out.fields_end, laid_out.reference_offsets.clone()),
        // The constant's name is a reference the collector traces like any other, and so is a
        // `Throwable`'s message: what the base stores is traced through the subclass.
        (None, None) if is_enum(class) => (ENUM_FIELDS_END, vec![ENUM_NAME_OFFSET]),
        (None, None) => external.map_or((HEADER_SIZE, Vec::new()), |base| {
            (base.fields_end, base.reference_offsets.to_vec())
        }),
    };
    let mut fields = Vec::with_capacity(class.fields.len());
    for (index, field) in class.fields.iter().enumerate() {
        // A field carrying a mutable local this class captured holds the shared cell, not a copy
        // of the value the source declared — so it is a reference whatever the declaration says.
        let kind = c_kind(values, field_storage_ty(values, ir, id, index as u32)?);
        if kind == CKind::Void {
            return Err(format!(
                "a `Unit`-typed field (`{}.{}`)",
                class.fq_name(),
                field.name
            ));
        }
        let offset = round_up(end, kind.size());
        if kind == CKind::Ref {
            reference_offsets.push(offset);
        }
        fields.push(FieldLayout { offset, kind });
        end = offset + kind.size();
    }
    let instance_size = round_up(end, 8);
    // ---- vtable ----
    let root = Root::of(ir, id, table);
    let mut vtable: Vec<Slot> = table
        .vtable
        .iter()
        .map(|slot| Slot::realized(slot.clone(), root))
        .collect();

    // An annotation INSTANCE is a value whose three `kotlin.Any` members Kotlin defines over its
    // members rather than by identity. A declaration that carries none of them is still one — the
    // language gives no way to write them — so there is nothing to preserve.
    if class.is_annotation {
        for (slot, member) in [
            (0, AnyMember::Equals),
            (1, AnyMember::HashCode),
            (2, AnyMember::ToString),
        ] {
            vtable[slot] = Slot::AnnotationMember { class: id, member };
        }
    }
    Ok(ClassLayout {
        superclass: table.superclass,
        laid_out_superclass: table.laid_out_superclass,
        fields,
        fields_end: end,
        instance_size,
        reference_offsets,
        vtable,
        slots: table.slots.clone(),
        itable: Vec::new(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use krusty::backend::class_tables::fixtures::{
        add_method, class, field, function, record_any_override, record_override, stored_property,
    };
    use krusty::backend::class_tables::ANY_SLOTS;
    /// The first table number a method of a class takes: right after `kotlin.Any`'s.
    const FIRST: u32 = ANY_SLOTS;
    use krusty::fir::{ResolvedFunctionOverrideTarget, ResolvedPropertyOverrideTarget};
    use krusty::ir::IrProperty;

    fn build(ir: &IrFile) -> Result<ClassModel, Unsupported> {
        super::build(
            ir,
            &ValueClassInventory::default(),
            &ModuleSlotPlan::empty(),
            &mut Default::default(),
            &LaidOutClasses::default(),
            &krusty::backend::CheckedBackendCallables::default(),
            None,
        )
    }

    #[test]
    fn a_value_box_uses_the_recorded_property_field_coordinate() {
        let mut ir = IrFile::default();
        let mut value = IrClass::synthetic(krusty::types::type_name("app/Token"));
        value.is_value = true;
        value.ctor_param_count = 1;
        // The decoy has the property's spelling and occupies field zero. Only the common-IR
        // coordinate distinguishes the actual storage field from both guesses.
        value.fields = vec![field("payload", Ty::String), field("storage", Ty::Int)];
        value.properties = vec![stored_property("payload", Ty::Int, 1)];
        let class = ir.add_class(value);

        assert_eq!(value_field(&ir, class), Ok(1));
    }

    #[test]
    fn a_carried_class_that_is_no_value_class_stores_its_one_declared_field() {
        let mut ir = IrFile::default();
        let mut pointed = IrClass::synthetic(krusty::types::type_name("app/Pointed"));
        pointed.fields = vec![field("rawPtr", Ty::Long)];
        let class = ir.add_class(pointed);

        assert_eq!(value_field(&ir, class), Ok(0));
    }

    #[test]
    fn a_value_class_without_a_recorded_coordinate_declines() {
        let mut ir = IrFile::default();
        let mut value = IrClass::synthetic(krusty::types::type_name("app/Token"));
        value.is_value = true;
        value.ctor_param_count = 1;
        value.fields = vec![field("payload", Ty::Int)];
        let class = ir.add_class(value);

        assert_eq!(
            value_field(&ir, class),
            Err("a value class whose property has no recorded field (`app/Token`)".to_string())
        );
    }

    #[test]
    fn a_class_of_several_fields_without_a_coordinate_declines() {
        let mut ir = IrFile::default();
        let mut pointed = IrClass::synthetic(krusty::types::type_name("app/Pair"));
        pointed.fields = vec![field("a", Ty::Long), field("b", Ty::Long)];
        let class = ir.add_class(pointed);

        assert_eq!(
            value_field(&ir, class),
            Err("a value class whose property has no recorded field (`app/Pair`)".to_string())
        );
    }

    #[test]
    fn every_vtable_begins_with_kotlin_any_in_the_fixed_order() {
        let mut ir = IrFile::default();
        let point = class(&mut ir, "Point", "kotlin/Any", 0);
        let model = build(&ir).expect("layout");
        let layout = model.layout(point);
        assert_eq!(
            layout.vtable,
            [
                Slot::Runtime("kt_any_equals"),
                Slot::Runtime("kt_any_hash_code"),
                Slot::Runtime("kt_any_to_string"),
            ]
            .into_iter()
            .collect::<Vec<_>>()
        );
        assert_eq!(layout.instance_size, HEADER_SIZE);
    }

    #[test]
    fn a_new_method_appends_and_an_override_replaces_the_slot() {
        let mut ir = IrFile::default();
        let a = class(&mut ir, "A", "kotlin/Any", 0);
        let b = class(&mut ir, "B", "A", 1);
        let a_name = add_method(&mut ir, a, function("name", "A", vec![], Ty::String, false));
        let a_other = add_method(&mut ir, a, function("other", "A", vec![], Ty::Int, false));
        let b_name = add_method(&mut ir, b, function("name", "B", vec![], Ty::String, false));
        let b_extra = add_method(&mut ir, b, function("extra", "B", vec![], Ty::Int, false));
        record_override(&mut ir, b, b_name, a_name);

        let model = build(&ir).expect("layout");
        assert_eq!(model.slot(a, &SlotKey::Function(a_name)), Some(FIRST));
        assert_eq!(model.slot(a, &SlotKey::Function(a_other)), Some(FIRST + 1));
        assert_eq!(
            model.layout(a).vtable[FIRST as usize],
            Slot::Function(a_name)
        );

        let b_layout = model.layout(b);
        assert_eq!(
            b_layout.vtable[FIRST as usize],
            Slot::Function(b_name),
            "the override takes the slot its base assigned"
        );
        assert_eq!(
            b_layout.vtable[FIRST as usize + 1],
            Slot::Function(a_other),
            "inherited unchanged"
        );
        assert_eq!(
            b_layout.vtable[FIRST as usize + 2],
            Slot::Function(b_extra),
            "new members append"
        );
        assert_eq!(
            model.slot(b, &SlotKey::Function(a_name)),
            Some(FIRST),
            "a call naming the base method finds the same slot on the subclass"
        );
        assert_eq!(model.slot(b, &SlotKey::Function(b_name)), Some(FIRST));
    }

    #[test]
    fn a_three_level_chain_keeps_slot_numbers_stable() {
        let mut ir = IrFile::default();
        let a = class(&mut ir, "A", "kotlin/Any", 0);
        let b = class(&mut ir, "B", "A", 1);
        let c = class(&mut ir, "C", "B", 2);
        let a_f = add_method(&mut ir, a, function("f", "A", vec![], Ty::Int, true));
        let b_g = add_method(&mut ir, b, function("g", "B", vec![], Ty::Int, false));
        let c_f = add_method(&mut ir, c, function("f", "C", vec![], Ty::Int, false));
        record_override(&mut ir, c, c_f, a_f);

        let model = build(&ir).expect("layout");
        assert_eq!(model.layout(a).vtable[FIRST as usize], Slot::Abstract);
        assert_eq!(model.layout(b).vtable[FIRST as usize], Slot::Abstract);
        assert_eq!(
            model.layout(b).vtable[FIRST as usize + 1],
            Slot::Function(b_g)
        );
        assert_eq!(
            model.layout(c).vtable[FIRST as usize],
            Slot::Function(c_f),
            "an override two levels down replaces the slot the root declared"
        );
        assert_eq!(
            model.layout(c).vtable[FIRST as usize + 1],
            Slot::Function(b_g)
        );
        assert_eq!(model.layout(c).vtable.len(), FIRST as usize + 2);
        assert_eq!(model.order, vec![a, b, c]);
    }

    #[test]
    fn kotlin_any_slots_follow_the_declared_signature() {
        let mut ir = IrFile::default();
        let p = class(&mut ir, "P", "kotlin/Any", 0);
        let to_string = add_method(
            &mut ir,
            p,
            function("toString", "P", vec![], Ty::String, false),
        );
        record_any_override(&mut ir, p, to_string, vec![], Ty::String);
        // A familiar spelling whose declared signature is not `kotlin.Any`'s is an unrelated member.
        let overload = add_method(
            &mut ir,
            p,
            function("toString", "P", vec![Ty::Int], Ty::String, false),
        );
        let model = build(&ir).expect("layout");
        assert_eq!(model.layout(p).vtable[2], Slot::Function(to_string));
        assert_eq!(
            model.layout(p).vtable[FIRST as usize],
            Slot::Function(overload)
        );
    }

    #[test]
    fn fields_follow_the_superclass_prefix_and_align_to_their_size() {
        let mut ir = IrFile::default();
        let a = class(&mut ir, "A", "kotlin/Any", 0);
        ir.classes[a as usize].fields = vec![field("flag", Ty::Boolean), field("count", Ty::Int)];
        let b = class(&mut ir, "B", "A", 1);
        ir.classes[b as usize].fields = vec![
            field("next", Ty::nullable(Ty::obj("B"))),
            field("small", Ty::Short),
            field("wide", Ty::Long),
            field("text", Ty::String),
        ];

        let model = build(&ir).expect("layout");
        let a_layout = model.layout(a);
        assert_eq!(a_layout.fields[0].offset, 8);
        assert_eq!(
            a_layout.fields[1].offset, 12,
            "an Int after a Boolean aligns to 4"
        );
        assert_eq!(a_layout.instance_size, 16, "rounded up to 8");
        assert!(a_layout.reference_offsets.is_empty());

        let b_layout = model.layout(b);
        assert_eq!(
            b_layout.fields[0].offset, 16,
            "own fields start after the superclass"
        );
        assert_eq!(b_layout.fields[1].offset, 24);
        assert_eq!(
            b_layout.fields[2].offset, 32,
            "a Long after a Short aligns to 8"
        );
        assert_eq!(b_layout.fields[3].offset, 40);
        assert_eq!(b_layout.instance_size, 48);
        assert_eq!(
            b_layout.reference_offsets,
            vec![16, 40],
            "exactly the reference fields, in layout order — what the collector traces"
        );
    }

    #[test]
    fn an_inherited_reference_field_stays_in_the_subclass_trace_list() {
        let mut ir = IrFile::default();
        let a = class(&mut ir, "A", "kotlin/Any", 0);
        ir.classes[a as usize].fields = vec![field("label", Ty::String)];
        let b = class(&mut ir, "B", "A", 1);
        ir.classes[b as usize].fields = vec![field("n", Ty::Int)];
        let model = build(&ir).expect("layout");
        assert_eq!(model.layout(b).reference_offsets, vec![8]);
        assert_eq!(model.layout(b).fields[0].offset, 16);
        assert_eq!(model.layout(b).instance_size, 24);
    }

    #[test]
    fn a_subclass_field_packs_after_the_superclass_field_not_after_its_rounded_size() {
        // `A { a: Int }` ends at 12 and is 16 bytes; `B : A { b: Int }` puts `b` at 12, where C
        // puts the next member of the flattened struct, not at 16. The generated `_Static_assert`
        // is what caught the difference.
        let mut ir = IrFile::default();
        let a = class(&mut ir, "A", "kotlin/Any", 0);
        ir.classes[a as usize].fields = vec![field("a", Ty::Int)];
        let b = class(&mut ir, "B", "A", 1);
        ir.classes[b as usize].fields = vec![field("b", Ty::Int)];
        let model = build(&ir).expect("layout");
        assert_eq!(model.layout(a).instance_size, 16);
        assert_eq!(model.layout(b).fields[0].offset, 12);
        assert_eq!(model.layout(b).instance_size, 16);
    }

    #[test]
    fn a_superclass_from_another_file_is_declined() {
        let mut ir = IrFile::default();
        class(&mut ir, "B", "other/A", 1);
        let error = build(&ir).expect_err("declined");
        assert!(
            error.contains("superclass declared outside this file"),
            "{error}"
        );
    }

    #[test]
    fn a_final_member_added_to_a_class_of_an_earlier_unit_is_called_directly() {
        // The unit that owns the class laid out its table, which holds none of the members a later
        // unit adds: a call reaches the added member by its own symbol, never through a slot.
        let mut ir = IrFile::default();
        let owned = class(&mut ir, "Owned", "kotlin/Any", 0);
        ir.classes[owned as usize].fields = vec![field("value", Ty::Int)];
        ir.classes[owned as usize].ownership = krusty::ir::ClassOwnership::EarlierUnit;
        ir.classes[owned as usize].is_open = false;
        let added = add_method(
            &mut ir,
            owned,
            function("added", "Owned", vec![Ty::Int], Ty::Unit, false),
        );
        let model = build(&ir).expect("an earlier unit's class is laid out");
        assert!(model.is_direct(added));
        assert_eq!(model.layout(owned).fields[0].offset, 8);
        assert_eq!(model.layout(owned).instance_size, 16);
    }

    #[test]
    fn a_member_added_to_an_open_class_of_an_earlier_unit_is_not_called_directly() {
        // A subclass may override the added member, so a call through the class's type must keep
        // reaching it through a slot: only the members of a final class skip the earlier unit's
        // table.
        let mut ir = IrFile::default();
        let owned = class(&mut ir, "Owned", "kotlin/Any", 0);
        ir.classes[owned as usize].ownership = krusty::ir::ClassOwnership::EarlierUnit;
        ir.classes[owned as usize].is_open = true;
        let added = add_method(
            &mut ir,
            owned,
            function("added", "Owned", vec![Ty::Int], Ty::Unit, false),
        );
        let model = build(&ir).expect("an open earlier-unit class keeps its slot path");
        assert!(!model.is_direct(added));
    }

    #[test]
    fn an_override_that_changes_representation_takes_a_bridge_and_a_slot_of_its_own() {
        // `A.f(Any?)` takes a reference and `B.f(Int)` an unboxed integer, so `A`'s slot cannot
        // hold `B`'s body. It holds a bridge that forwards to the slot `B`'s own body took, which
        // is what lets a call through `B` read `B`'s signature and pay for no conversion.
        let mut ir = IrFile::default();
        let a = class(&mut ir, "A", "kotlin/Any", 0);
        let b = class(&mut ir, "B", "A", 1);
        let erased = Ty::nullable(Ty::obj("kotlin/Any"));
        let a_f = add_method(
            &mut ir,
            a,
            function("f", "A", vec![erased], Ty::Unit, false),
        );
        let b_f = add_method(
            &mut ir,
            b,
            function("f", "B", vec![Ty::Int], Ty::Unit, false),
        );
        record_override(&mut ir, b, b_f, a_f);
        let model = build(&ir).expect("a representation change is bridged");
        let base_slot = model.layouts[a as usize].slots[&SlotKey::Function(a_f)];
        let own_slot = model.layouts[b as usize].slots[&SlotKey::Function(b_f)];
        assert_ne!(
            base_slot, own_slot,
            "the override keeps a slot of its own, with its own signature"
        );
        assert_eq!(
            model.layouts[b as usize].vtable[base_slot as usize],
            Slot::Bridge {
                declared: a_f,
                target_slot: Some(own_slot),
                target: b_f,
            },
            "the base's slot holds a bridge forwarding to the override's slot"
        );
        assert_eq!(
            model.layouts[b as usize].vtable[own_slot as usize],
            Slot::Function(b_f)
        );
    }

    #[test]
    fn an_open_property_without_a_source_getter_gets_a_synthesized_slot() {
        let mut ir = IrFile::default();
        let a = class(&mut ir, "A", "kotlin/Any", 0);
        ir.classes[a as usize].fields = vec![field("v", Ty::Int)];
        ir.classes[a as usize].properties = vec![IrProperty {
            origin: krusty::ir::IrPropertyOrigin::Declaration,
            name: "v".to_string(),
            declaration_span: None,
            diagnostic_span: None,
            getter_diagnostic_span: None,
            setter_diagnostic_span: None,
            context_params: Vec::new(),
            source_order: 0,
            decl_line: 1,
            accessor_lines: krusty::ir::IrAccessorLines::default(),
            ty: Ty::Int,
            type_params: Vec::new(),
            visibility: krusty::types::Visibility::Public,
            return_value_status: Default::default(),
            annotations: Box::new([]),
            initializer: None,
            storage_ty: None,
            backing_field: Some(0),
            is_var: false,
            is_open: true,
            dispatched: true,
            modifiers: Default::default(),
            delegate_field: None,
            has_constant_initializer: false,
            is_private: false,
            setter_visibility: krusty::types::Visibility::Public,
            getter: None,
            setter: None,
            needs_access_bridge: false,
            accessor_annotations: Default::default(),
        }];
        let property = krusty::fir::PropertyId::from_raw(0);
        ir.local_property_layouts.insert(
            property,
            krusty::ir::IrLocalPropertyLayout::Member {
                class: a,
                owner: krusty::types::type_name("A"),
                backing_field: Some(0),
                getter: None,
                setter: None,
                interface: false,
                name: "v".to_string(),
                ty: Ty::Int,
                mutable: false,
                private: false,
                context_parameters: Vec::new(),
                property: 0,
            },
        );
        let model = build(&ir).expect("layout");
        assert_eq!(
            model.layout(a).vtable[FIRST as usize],
            Slot::FieldGetter { class: a, field: 0 }
        );
        assert_eq!(
            model.slot(
                a,
                &SlotKey::Getter(ResolvedPropertyOverrideTarget::Module(property))
            ),
            Some(FIRST)
        );
    }

    #[test]
    fn out_of_scope_classes_are_declined_by_name() {
        let mut ir = IrFile::default();
        let id = class(&mut ir, "D", "kotlin/Any", 0);
        // A data class, an interface, a value class, an `inner` class, an ANNOTATION class and now
        // a VARARG constructor parameter are deliberately absent from this list: each lowers like
        // the thing it is. A vararg parameter is PHYSICALLY an array, and the IR records it as one
        // — so a constructor taking it takes a reference, like any other array parameter, and
        // there was nothing for the refusal to protect.
        ir.classes[id as usize]
            .ctor_args
            .push(krusty::ir::IrCtorArg {
                name: Some("rest".to_string()),
                context_kind: krusty::types::ContextParameterKind::None,
                ty: Ty::obj_args("kotlin/Array", &[Ty::Int]),
                declared_ty: None,
                is_field: false,
                field_index: None,
                has_default: false,
                is_vararg: true,
                type_param: None,
                check: None,
                anonymous_super_forward: None,
                capture: None,
                provenance: krusty::ir::IrCtorParameterProvenance::Value,
                capture_identity: None,
            });
        build(&ir).expect("a vararg constructor parameter is an array parameter");

        ir.classes[id as usize].annotation_impl_of = Some(TypeName::from("D"));
        assert!(build(&ir)
            .expect_err("declined")
            .contains("an annotation implementation class"));
    }

    #[test]
    fn an_annotation_class_is_laid_out_and_its_implementation_class_is_not() {
        // The declaration is metadata and lowers like the class it is; what this target cannot
        // give an annotation is a VALUE, and the refusal for that lives at the construction rather
        // than here. The implementation class is the JVM backend's own synthesis and reaches this
        // model only by mistake, so it is named separately.
        let mut ir = IrFile::default();
        let id = class(&mut ir, "D", "kotlin/Any", 0);
        ir.classes[id as usize].is_annotation = true;
        build(&ir).expect("an annotation declaration lays out like any other class");

        ir.classes[id as usize].annotation_impl_of = Some(TypeName::from("D"));
        assert!(build(&ir)
            .expect_err("declined")
            .contains("an annotation implementation class"));
    }

    /// Record that `implementation` is a function classifier's `invoke`, as the frontend does: an
    /// edge to an external declaration whose provider publishes the exact classifier role.
    fn record_invoke(ir: &mut IrFile, class: ClassId, implementation: FunId, arity: usize) {
        use krusty::fir::{CallableId, ExternalCallableId};
        let owner = ir.classes[class as usize].fq_name_id();
        let function_owner = krusty::types::type_name(&format!("fixture/Callable{arity}"));
        ir.function_overrides
            .entry(owner)
            .or_default()
            .push(krusty::ir::IrFunctionOverride {
                implementation: ResolvedFunctionOverrideTarget::Module(CallableId::from_raw(
                    2000 + implementation,
                )),
                implementation_function: Some(implementation),
                implementation_owner: owner,
                overridden: ResolvedFunctionOverrideTarget::External(ExternalCallableId::from_raw(
                    1,
                )),
                overridden_owner: function_owner,
                overridden_semantic_role: Some(
                    krusty::types::SemanticCallRole::KotlinFunctionInvoke,
                ),
                collection_barrier: None,
                overridden_is_interface: true,
                name: "invoke".to_string(),
                declared_parameters: Vec::new(),
                declared_result: Ty::Unit,
                applied_parameters: Vec::new(),
                applied_result: Ty::Unit,
                implementation_parameters: Vec::new(),
                implementation_parameter_identities: Vec::new(),
                overridden_parameter_identities: Vec::new(),
                implementation_result: Ty::Unit,
                suspend: false,
                has_kotlin_superclass_override: false,
                depth: 1,
            });
    }

    #[test]
    fn a_function_class_answers_through_a_bridge_after_the_members_it_inherits() {
        // `open class A { open fun foo(): String }` and `class B : A(), () -> String`: `A.foo` is
        // still where every call through `A` looks for it, `invoke` takes a slot after it, and the
        // function type's bridge a slot after that, found by the operand count.
        let mut ir = IrFile::default();
        let a = class(&mut ir, "A", "kotlin/Any", 0);
        let b = class(&mut ir, "B", "A", 1);
        let foo = add_method(&mut ir, a, function("foo", "A", vec![], Ty::String, false));
        let invoke = add_method(
            &mut ir,
            b,
            function("invoke", "B", vec![], Ty::String, false),
        );
        record_invoke(&mut ir, b, invoke, 0);

        let model = super::build(
            &ir,
            &ValueClassInventory::default(),
            &ModuleSlotPlan::empty(),
            &mut Default::default(),
            &LaidOutClasses::default(),
            &krusty::backend::CheckedBackendCallables::default(),
            None,
        )
        .expect("layout");
        let foo_slot = model.slot(b, &SlotKey::Function(foo)).expect("foo's slot");
        assert_eq!(foo_slot, FIRST);
        assert_eq!(
            model.layout(b).vtable[foo_slot as usize],
            Slot::Function(foo)
        );
        let invoke_slot = model
            .slot(b, &SlotKey::Function(invoke))
            .expect("invoke's slot");
        assert_eq!(invoke_slot, FIRST + 1);
        let [bridge] = model.function_invokes(b) else {
            panic!("one function type implemented");
        };
        assert_eq!(bridge.operands, 0);
        assert_eq!(bridge.slot, FIRST + 2);
        assert_eq!(
            model.layout(b).vtable[bridge.slot as usize],
            Slot::FunctionBridge {
                arity: 0,
                target_slot: invoke_slot,
                target: invoke
            }
        );
    }

    #[test]
    fn an_overload_or_a_private_base_member_is_not_overridden_by_name() {
        let mut ir = IrFile::default();
        let a = class(&mut ir, "A", "kotlin/Any", 0);
        let b = class(&mut ir, "B", "A", 1);
        // `open fun take(x: Any)` in A and `fun take(x: String)` in B share a machine signature,
        // but B's is an overload.
        let a_take = add_method(
            &mut ir,
            a,
            function(
                "take",
                "A",
                vec![Ty::nullable(Ty::obj("kotlin/Any"))],
                Ty::Int,
                false,
            ),
        );
        ir.open_methods.insert(a_take);
        let b_take = add_method(
            &mut ir,
            b,
            function("take", "B", vec![Ty::String], Ty::Int, false),
        );
        // `private fun hidden()` in A is invisible to B, whose `hidden()` is a new member.
        let a_hidden = add_method(&mut ir, a, function("hidden", "A", vec![], Ty::Int, false));
        ir.open_methods.insert(a_hidden);
        ir.set_method_visibility(a_hidden, krusty::types::Visibility::Private);
        let b_hidden = add_method(&mut ir, b, function("hidden", "B", vec![], Ty::Int, false));

        let model = build(&ir).expect("layout");
        for (base, own) in [(a_take, b_take), (a_hidden, b_hidden)] {
            let base_slot = model.slot(b, &SlotKey::Function(base)).expect("base slot");
            assert_eq!(
                model.layout(b).vtable[base_slot as usize],
                Slot::Function(base)
            );
            assert_ne!(model.slot(b, &SlotKey::Function(own)), Some(base_slot));
        }
    }

    #[test]
    fn an_any_like_spelling_does_not_replace_a_slot_without_the_declared_signature() {
        let mut ir = IrFile::default();
        let p = class(&mut ir, "P", "kotlin/Any", 0);
        add_method(
            &mut ir,
            p,
            function(
                "equals",
                "P",
                vec![Ty::nullable(Ty::obj("fixture/Value"))],
                Ty::Boolean,
                false,
            ),
        );
        let q = class(&mut ir, "Q", "kotlin/Any", 0);
        let equals = add_method(
            &mut ir,
            q,
            function(
                "equals",
                "Q",
                vec![Ty::nullable(Ty::obj_name(krusty::types::wk::any()))],
                Ty::Boolean,
                false,
            ),
        );
        record_any_override(
            &mut ir,
            q,
            equals,
            vec![Ty::nullable(Ty::obj_name(krusty::types::wk::any()))],
            Ty::Boolean,
        );
        let model = build(&ir).expect("layout");
        assert_eq!(
            model.layout(p).vtable[0],
            Slot::Runtime("kt_any_equals"),
            "spelling alone is not an override identity"
        );
        assert_eq!(model.layout(q).vtable[0], Slot::Function(equals));
    }

    #[test]
    fn synthesized_data_class_members_follow_their_exact_recorded_roles() {
        let mut ir = IrFile::default();
        let record = class(&mut ir, "Record", "kotlin/Any", 0);
        let owner = ir.classes[record as usize].fq_name_id();
        let generated = add_method(
            &mut ir,
            record,
            function(
                "physically-renamed",
                "Record",
                vec![Ty::nullable(Ty::obj("kotlin/Any"))],
                Ty::Boolean,
                false,
            ),
        );
        ir.record_data_class_member(owner, krusty::ir::IrDataClassMemberRole::Equals, generated);
        let unrelated = add_method(
            &mut ir,
            record,
            function(
                "equals",
                "Record",
                vec![Ty::nullable(Ty::obj("fixture/Other"))],
                Ty::Boolean,
                false,
            ),
        );

        let model = build(&ir).expect("layout");

        assert_eq!(model.layout(record).vtable[0], Slot::Function(generated));
        assert_ne!(
            model.slot(record, &SlotKey::Function(unrelated)),
            Some(0),
            "a familiar spelling without the recorded role remains an ordinary overload"
        );
    }

    #[test]
    fn unsigned_fields_lay_out_as_untraced_scalars_of_their_width() {
        let mut ir = IrFile::default();
        let mut holder = IrClass::synthetic(krusty::types::type_name("app/Unsigned"));
        holder.fields = vec![field("u", Ty::UInt), field("l", Ty::ULong)];
        let class = ir.add_class(holder);

        let layout = build(&ir).expect("layout").layout(class).clone();
        assert_eq!(layout.fields[0].kind, CKind::Scalar("kt_int"));
        assert_eq!(layout.fields[1].kind, CKind::Scalar("kt_long"));
        assert!(layout.reference_offsets.is_empty());
    }

    #[test]
    fn an_unsigned_result_and_a_reference_result_are_carried_differently() {
        let values = ValueClassInventory::default();
        assert_ne!(
            representation(&values, Ty::UInt),
            representation(&values, Ty::obj("kotlin/Comparable")),
        );
        assert_eq!(
            representation(&values, Ty::UInt).0,
            representation(&values, Ty::Int).0
        );
    }

    #[test]
    fn unit_typed_field_lays_out_as_traced_reference_slot() {
        let mut ir = IrFile::default();
        let mut holder = IrClass::synthetic(krusty::types::type_name("app/ByUnit"));
        holder.fields = vec![field("s$delegate", Ty::Unit)];
        let class = ir.add_class(holder);

        let model = build(&ir).expect("layout");
        let layout = model.layout(class);
        assert_eq!(layout.fields.len(), 1);
        assert_eq!(layout.fields[0].kind, CKind::Ref);
        assert_eq!(layout.reference_offsets, vec![layout.fields[0].offset]);
    }

    #[test]
    fn a_laid_out_char_iterator_override_returning_nothing_preserves_char_slot_with_declared_bridge(
    ) {
        use krusty::backend::class_tables::module_slots::PlanKey;
        use krusty::backend::class_tables::LaidOutSuperclass;
        use krusty::fir::ExternalCallableId;

        let mut ir = IrFile::default();
        let custom = class(
            &mut ir,
            "CustomCharIterator",
            "kotlin/collections/CharIterator",
            1,
        );
        let owner = ir.classes[custom as usize].fq_name_id();
        let next_char = add_method(
            &mut ir,
            custom,
            function("nextChar", "CustomCharIterator", vec![], Ty::Nothing, false),
        );
        let base_next_char = ExternalCallableId::from_raw(88);
        ir.function_overrides
            .entry(owner)
            .or_default()
            .push(krusty::ir::IrFunctionOverride {
                implementation: ResolvedFunctionOverrideTarget::Module(
                    krusty::fir::CallableId::from_raw(1088),
                ),
                implementation_function: Some(next_char),
                implementation_owner: owner,
                overridden: ResolvedFunctionOverrideTarget::External(base_next_char),
                overridden_owner: krusty::types::type_name("kotlin/collections/CharIterator"),
                overridden_semantic_role: None,
                collection_barrier: None,
                overridden_is_interface: false,
                name: "nextChar".to_string(),
                declared_parameters: Vec::new(),
                declared_result: Ty::Char,
                applied_parameters: Vec::new(),
                applied_result: Ty::Char,
                implementation_parameters: Vec::new(),
                implementation_parameter_identities: Vec::new(),
                overridden_parameter_identities: Vec::new(),
                implementation_result: Ty::Nothing,
                suspend: false,
                has_kotlin_superclass_override: false,
                depth: 1,
            });
        let mut members = HashMap::default();
        members.insert(PlanKey::DependencyCallable(base_next_char), FIRST);
        let mut laid_out = LaidOutClasses::default();
        laid_out.insert(
            krusty::types::type_name("kotlin/collections/CharIterator"),
            crate::laid_out_classes::LaidOutClass {
                class_identity: None,
                published_layout: None,
                table: LaidOutSuperclass {
                    slots: FIRST + 1,
                    members,
                    ..Default::default()
                },
                descriptor: "kt_type_CharIterator".to_string(),
                fields_end: HEADER_SIZE,
                reference_offsets: Vec::new(),
                vtable: Vec::new(),
                interface_bodies: HashMap::default(),
                constructors: Vec::new(),
                methods: HashMap::default(),
                activation: crate::laid_out_classes::ObjectFunction::Local(String::new()),
                dependency_implementations: Vec::new(),
                published_constructors: HashMap::default(),
                published_constructor_defaults: HashMap::default(),
                published_methods: HashMap::default(),
            },
        );
        let model = super::build(
            &ir,
            &ValueClassInventory::default(),
            &ModuleSlotPlan::empty(),
            &mut Default::default(),
            &laid_out,
            &krusty::backend::CheckedBackendCallables::default(),
            None,
        )
        .expect("layout");
        assert_eq!(
            model.layout(custom).vtable[FIRST as usize],
            Slot::DeclaredBridge {
                parameters: Box::new([]),
                result: Ty::Char,
                target_slot: Some(FIRST + 1),
                target: next_char,
            }
        );
        assert_eq!(
            model.layout(custom).vtable[(FIRST + 1) as usize],
            Slot::Function(next_char)
        );
    }
}
