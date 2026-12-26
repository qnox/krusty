//! Classes through the code generator: type descriptors, vtables, constructors, field
//! access, `object` singletons and the `is`/`as` family.
//!
//! The model — where each field lives, which vtable slot each member has — comes from
//! `super::super::super::classes`, unchanged from the C emitter's days: it was always a pure
//! function over the IR. What this file adds is the emission: a `KType` descriptor per class laid
//! out byte for byte as `src/native/runtime/krusty_rt.h` declares the struct, a vtable of function
//! addresses, a constructor that runs the superclass's first, and loads and stores at the offsets
//! the descriptor tells the collector to trace. Because one place computes the offsets and both the
//! code and the descriptor read from it, the collector and the program cannot disagree about where
//! a reference is.

use super::super::super::captures;
use super::type_checks::{is_runtime_constructed, ThrowableOperands};
use super::*;
use krusty::types::TypeName;

mod annotation_members;
#[cfg(test)]
mod layout_tests;
mod map_members;
mod walking;
pub(super) use walking::WalkMembers;

/// The `KType` struct of `krusty_rt.h`, as byte offsets. Every supported target is LP64 with
/// natural alignment, so one layout serves all three.
pub(super) mod ktype {
    pub const NAME: u32 = 0;
    pub const NAME_LENGTH: u32 = 8;
    pub const INSTANCE_SIZE: u32 = 12;
    pub const REFERENCE_COUNT: u32 = 16;
    pub const REFERENCE_OFFSETS: u32 = 24;
    pub const SUPER: u32 = 32;
    pub const VTABLE: u32 = 40;
    pub const VTABLE_LENGTH: u32 = 48;
    pub const INTERFACES: u32 = 56;
    pub const INTERFACE_COUNT: u32 = 64;
    /// Only a callable reference's descriptor has one, and only a BOUND one a non-zero one. Sits
    /// in the padding `interface_count` leaves before the pointer below, so the record is the same
    /// size it was.
    pub const REFERENCE_RECEIVER_OFFSET: u32 = 68;
    /// Only a callable reference's descriptor has one; see the note on `KType`.
    pub const REFERENCE_TARGET: u32 = 72;
    /// The three thunks through which the runtime walks an object of a class of this file; see
    /// the note on `KType`. Absent for every type but such a class.
    pub const WALK_ITERATOR: u32 = 80;
    pub const WALK_HAS_NEXT: u32 = 88;
    pub const WALK_NEXT: u32 = 96;
    pub const WALK_LENGTH: u32 = 104;
    pub const WALK_CHAR_AT: u32 = 112;
    pub const QUALIFIED_NAME: u32 = 120;
    pub const QUALIFIED_NAME_LENGTH: u32 = 128;
    pub const SIMPLE_NAME: u32 = 136;
    pub const SIMPLE_NAME_LENGTH: u32 = 144;
    pub const CLASS_NAMES: u32 = 148;
    pub const COLLECTION_SIZE: u32 = 152;
    /// The interface table; see the note on `KType`. Absent for a type implementing no interface
    /// of the program.
    pub const ITABLE: u32 = 160;
    /// The `Map` members of a class of the program implementing it; see the note on `KType`.
    pub const MAP_MEMBERS: u32 = 168;
    /// A callable reference's `uint32_t[]` of the byte offsets of its bound context values; see
    /// the note on `KType`. Absent when it binds none.
    pub const REFERENCE_CONTEXT_OFFSETS: u32 = 176;
    pub const REFERENCE_CONTEXT_COUNT: u32 = 184;
    pub const SIZE: usize = 192;
}

const CLASS_NAMES_MEMBER: u32 = 1;
const CLASS_NAMES_LOCAL: u32 = 2;
const CLASS_NAMES_ANONYMOUS: u32 = 3;

/// Where an object keeps its type: the header is one pointer.
pub(super) const TYPE_OFFSET: i32 = 0;
// The link's interface stubs read the same two fields.
const _: () = {
    assert!(TYPE_OFFSET as u32 == super::super::super::interface_calls::RECEIVER_TYPE_OFFSET);
    assert!(ktype::ITABLE == super::super::super::interface_calls::ITABLE_OFFSET);
};

/// What equality of a callable reference reads: the identity of the declaration it names, then the
/// values it binds, each as the byte offset of the field holding it.
pub(super) struct ReferenceTarget {
    pub(super) marker: DataId,
    /// The bound receiver, or 0 when the reference binds none (no field sits at offset 0).
    pub(super) receiver_offset: u32,
    /// The values bound for the declaration's context parameters, in parameter order.
    pub(super) context_offsets: Vec<u32>,
}

/// The emitted items of one class.
pub(super) struct ClassItems {
    /// Its `KType`.
    pub(super) descriptor: DataId,
    /// The classifier identity this descriptor was declared to publish, if its physical
    /// declaration is linkable from another file.
    pub(super) published_descriptor: Option<(krusty::backend::KlibClassIdentity, String)>,
    /// `kt_<class>__init(this, args…)`, absent for a class with no primary constructor: every
    /// `<init>` of one comes from its secondaries.
    pub(super) constructor: Option<FuncId>,
    /// For an `object` declaration: the static slot holding the instance, and its getter.
    pub(super) singleton: Option<(DataId, FuncId)>,
    /// One entry per `secondary_ctors` entry, in the same order.
    pub(super) secondaries: Vec<FuncId>,
}

/// `kotlin.Any`'s three members, by runtime symbol, with their signatures.
pub(super) fn any_member(symbol: &str) -> Option<(Vec<Ty>, Ty)> {
    Some(match symbol {
        "kt_any_equals" => (vec![any(), any()], Ty::Boolean),
        "kt_any_hash_code" => (vec![any()], Ty::Int),
        "kt_any_to_string" => (vec![any()], any()),
        "kt_enum_to_string" => (vec![any()], any()),
        // A callable reference's own `equals`/`hashCode`: same shapes as `kotlin.Any`'s, different
        // answers. See the note beside them in `krusty_rt.h`.
        "kt_reference_equals" => (vec![any(), any()], Ty::Boolean),
        "kt_reference_hash_code" | "kt_reference_declaration_hash_code" => (vec![any()], Ty::Int),
        // `Throwable.toString()`, which every class declared under one of the runtime's exception
        // types inherits — the qualified name, and `: message` after it when there is one.
        "kt_throwable_to_string" => (vec![any()], any()),
        // `Throwable.message` and `Throwable.cause`, the two accessors that follow `Any`'s three in
        // the table of every runtime exception class.
        "kt_throwable_message" | "kt_throwable_cause" => (vec![any()], any()),
        _ => return None,
    })
}

fn write_u32(bytes: &mut [u8], offset: u32, value: u32) {
    let offset = offset as usize;
    bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
}

/// The parameters a class's primary constructor takes, beyond `this`: its `ctor_args`.
///
/// A synthesized ENUM-ENTRY SUBCLASS (`Op.ADD { … }` is an instance of `Op$ADD`) declares none: its
/// superclass call carries the constant's arguments. This generator stores the name and ordinal
/// itself, at the layout `kotlin.Enum` contributes, so neither constructor takes them.
pub(super) fn constructor_parameters(ir: &IrFile, class: ClassId) -> Vec<Ty> {
    let declaration = &ir.classes[class as usize];
    declaration
        .ctor_args
        .iter()
        .enumerate()
        .map(|(index, argument)| {
            captures::constructor_argument_physical_ty(ir, class, index, argument.ty)
        })
        .collect()
}

/// The parameters secondary constructor `secondary` of `class` takes, beyond `this`, as they are
/// carried: the class's prefix, then its own.
///
/// The declaration keeps the prefix's SEMANTIC types, which a default-argument entry copies from
/// the primary — a captured `var n: Int` stays `Int`. What carries it is the class's choice for
/// that prefix position, so a construction, the constructor itself and a `this(…)` it forwards
/// the prefix through agree with the primary on the shared cell.
pub(super) fn secondary_constructor_parameters(
    ir: &IrFile,
    class: ClassId,
    secondary: usize,
) -> Vec<Ty> {
    let constructor = &ir.classes[class as usize].secondary_ctors[secondary];
    constructor
        .prefix_params
        .iter()
        .enumerate()
        .map(|(index, &ty)| captures::prefix_physical_ty(ir, class, index, ty))
        .chain(constructor.params.iter().copied())
        .collect()
}

/// Everything a runtime type descriptor records about one type beyond its symbol.
pub(super) struct DescriptorShape<'s> {
    /// The Kotlin name the runtime reports the type by.
    pub(super) kotlin_name: &'s str,
    pub(super) instance_size: u32,
    /// Where the collector finds this type's references.
    pub(super) reference_offsets: &'s [u32],
    pub(super) vtable: &'s [FuncId],
    /// The symbol the vtable is published under; `None` keeps it local.
    pub(super) vtable_symbol: Option<&'s str>,
    /// Indexed by interface member number; empty for a type implementing no interface of the
    /// program.
    pub(super) itable: &'s [FuncId],
    /// The function the type answers a call through a function type of each physical operand
    /// count with: what the function protocol dispatches to (`native::interface_calls`).
    pub(super) function_invokes: &'s [(usize, FuncId)],
    /// Whether objects of exactly this type are made. An interface's or an abstract class's
    /// descriptor is only ever a supertype, so the link counts none of its table's functions among
    /// a member's implementations.
    pub(super) instantiable: bool,
    pub(super) superclass: DataId,
    /// Every interface the type implements, transitively.
    pub(super) interfaces: &'s [DataId],
    /// A callable reference's declaration identity and the fields its equality reads. They travel
    /// together because only a reference has any of them.
    pub(super) reference_target: Option<ReferenceTarget>,
    /// How to reach this type's own `iterator`/`hasNext`/`next`, for a class of this file the
    /// runtime may be asked to walk. Empty for everything else, which is every type emitted here
    /// but a class.
    pub(super) walk: WalkMembers,
    /// Source reflection identity already classified from common-IR declaration facts. These are
    /// independent of `kotlin_name`: rendered physical names cannot recover source nesting or a
    /// backticked segment containing `$`/`.`.
    pub(super) qualified_name: Option<&'s str>,
    pub(super) simple_name: Option<&'s str>,
    pub(super) class_names: u32,
}

impl<'a> FileLowering<'a> {
    pub(super) fn class_base(&self, class: ClassId) -> &str {
        &self.symbols.classes[class as usize]
    }

    /// The in-file class a name denotes, or the decline for one declared elsewhere.
    /// How a call through `class` reaches the member `key` names: see [`model::ClassModel::dispatch`].
    pub(super) fn dispatch_of(
        &self,
        class: ClassId,
        key: &model::SlotKey,
    ) -> Option<model::Dispatch> {
        self.model
            .dispatch(self.ir, self.model.numbers(), class, key)
    }

    /// Whether this unit lays `internal` out itself. A class an earlier support unit laid out is
    /// in the file only to receive members, so its constructors and instance are that unit's.
    pub(super) fn lays_out_class(&self, internal: TypeName) -> bool {
        self.ir.class_id_by_name(internal).is_some_and(|class| {
            self.ir.classes[class as usize].ownership != krusty::ir::ClassOwnership::EarlierUnit
        })
    }

    pub(super) fn class_of(&self, internal: TypeName, what: &str) -> Result<ClassId, Unsupported> {
        self.ir.class_id_by_name(internal).ok_or_else(|| {
            declined!(
                "{what} `{}`, which is not declared in this file",
                internal.render()
            )
        })
    }

    pub(super) fn declare_local_data(
        &mut self,
        name: &str,
        writable: bool,
    ) -> Result<DataId, Unsupported> {
        self.module
            .declare_data(name, Linkage::Local, writable, false)
            .map_err(|error| declined!("declaring `{name}` ({error})"))
    }

    /// A function standing in a table slot: linked under its owning exported class's name when a
    /// later file's subclass inherits the slot, kept to this object otherwise.
    fn declare_slot_function(
        &mut self,
        slot: &Slot,
        owners: &HashMap<Slot, ClassId>,
        name: &str,
        params: &[Ty],
        ret: Ty,
    ) -> Result<FuncId, Unsupported> {
        match owners.get(slot) {
            Some(&owner) => {
                let qualified = format!("kt_{}__{name}", self.class_base(owner));
                self.declare_class_function(owner, &qualified, params, ret)
            }
            None => self.declare_local_function(name, params, ret),
        }
    }

    pub(super) fn declare_local_function(
        &mut self,
        name: &str,
        params: &[Ty],
        ret: Ty,
    ) -> Result<FuncId, Unsupported> {
        let signature = self.signature_of(params, ret)?;
        self.module
            .declare_function(name, Linkage::Local, &signature)
            .map_err(|error| declined!("declaring `{name}` ({error})"))
    }

    /// Declare every class's descriptor, constructor and singleton, and the field accessors the
    /// vtables synthesize — everything a body may reference, before any body is compiled.
    pub(super) fn declare_classes(&mut self) -> Result<(), Unsupported> {
        for class in 0..self.ir.classes.len() as ClassId {
            if self.ir.classes[class as usize].ownership == krusty::ir::ClassOwnership::EarlierUnit
            {
                // An earlier unit owns the class's descriptor, constructors and tables: this unit
                // adds final members over its layout and reads the descriptor it published.
                let descriptor = self.earlier_unit_descriptor(class)?;
                self.classes.push(ClassItems {
                    descriptor,
                    published_descriptor: None,
                    constructor: None,
                    singleton: None,
                    secondaries: Vec::new(),
                });
                continue;
            }
            let base = self.class_base(class).to_string();
            let (descriptor, linkable_symbol) = self.declare_descriptor(class, &base)?;
            let published_descriptor =
                linkable_symbol.zip(self.dependency_signatures.classifier(class).cloned());
            let published_descriptor =
                published_descriptor.map(|(symbol, identity)| (identity, symbol));
            // A value class's constructor runs on the value it constructs, as its members do.
            let this = if self.constructs_on_its_value(class) {
                Ty::obj_name(self.ir.classes[class as usize].fq_name)
            } else {
                any()
            };
            let params: Vec<Ty> = std::iter::once(this)
                .chain(constructor_parameters(self.ir, class))
                .collect();
            for argument in &params[1..] {
                if self.carrier(*argument) == Carrier::Void {
                    return Err(declined!(
                        "a `Unit` constructor parameter of `{}`",
                        self.ir.classes[class as usize].fq_name()
                    ));
                }
            }
            let constructor = self.ir.classes[class as usize]
                .has_primary_ctor
                .then(|| {
                    self.declare_local_function(&format!("kt_{base}__init"), &params, Ty::Unit)
                })
                .transpose()?;
            // Each `constructor(…)` beyond the primary is its own entry point: it delegates to
            // another constructor and then runs its own body.
            let mut secondaries = Vec::new();
            for ordinal in 0..self.ir.classes[class as usize].secondary_ctors.len() {
                let mut params = vec![any()];
                params.extend(secondary_constructor_parameters(self.ir, class, ordinal));
                secondaries.push(self.declare_local_function(
                    &format!("kt_{base}__init_{ordinal}"),
                    &params,
                    Ty::Unit,
                )?);
            }
            let singleton = if self.ir.classes[class as usize].is_object {
                let slot = self.declare_local_data(&format!("kt_singleton_{base}"), true)?;
                let getter =
                    self.declare_local_function(&format!("kt_singleton_{base}_get"), &[], any())?;
                Some((slot, getter))
            } else {
                None
            };
            self.classes.push(ClassItems {
                descriptor,
                published_descriptor,
                constructor,
                singleton,
                secondaries,
            });
        }

        let synthesized: Vec<Slot> = self
            .model
            .layouts
            .iter()
            .flat_map(|layout| layout.vtable.iter().chain(&layout.itable).cloned())
            .filter(|slot| {
                matches!(
                    slot,
                    Slot::FieldGetter { .. }
                        | Slot::FieldSetter { .. }
                        | Slot::AnnotationMember { .. }
                        | Slot::ValueBridge { .. }
                        | Slot::Bridge { .. }
                        | Slot::DeclaredBridge { .. }
                        | Slot::LaidOutBridge { .. }
                        | Slot::FunctionBridge { .. }
                        | Slot::AccessorBridge { .. }
                )
            })
            .collect();
        // A bridge a vtable of an exported class holds is inherited by a later file's subclass
        // by symbol, so it is linked under a name its owner makes unique; any other stays local.
        let mut owners: HashMap<Slot, ClassId> = HashMap::default();
        for (class, layout) in self.model.layouts.iter().enumerate() {
            let class = class as ClassId;
            if !self.exported.contains(&class) {
                continue;
            }
            for slot in layout.vtable.iter().chain(&layout.itable) {
                owners.entry(slot.clone()).or_insert(class);
            }
        }
        for slot in synthesized {
            if self.accessors.contains_key(&slot) {
                continue;
            }
            if let Slot::Bridge {
                declared,
                target_slot,
                target,
            } = &slot
            {
                // The BASE's signature, which is the whole point of the entry: a caller reading
                // this slot through the base reads what the base declares.
                let base = &self.ir.functions[*declared as usize];
                let mut params = vec![any()];
                params.extend(super::super::super::captures::carried_parameters(
                    self.ir, *declared,
                ));
                let ret = base.ret;
                let id = self.declare_slot_function(
                    &slot,
                    &owners,
                    &match target_slot {
                        Some(slot) => format!("kt_bridge_{declared}_{target}_{slot}"),
                        None => format!("kt_bridge_{declared}_{target}_direct"),
                    },
                    &params,
                    ret,
                )?;
                self.accessors.insert(slot, id);
                continue;
            }
            if let Slot::DeclaredBridge {
                parameters,
                result,
                target_slot,
                target,
            } = &slot
            {
                // The BASE's signature, as the plan recorded it for a base no file declares.
                let mut params = vec![any()];
                params.extend(parameters.iter().copied());
                let id = self.declare_slot_function(
                    &slot,
                    &owners,
                    &match target_slot {
                        Some(slot) => format!("kt_declared_bridge_{target}_{slot}"),
                        None => format!("kt_declared_bridge_{target}_direct"),
                    },
                    &params,
                    *result,
                )?;
                self.accessors.insert(slot, id);
                continue;
            }
            if let Slot::LaidOutBridge {
                declared,
                declared_result,
                ..
            } = &slot
            {
                // The INTERFACE's signature, which is what a caller through its table passes and
                // reads.
                let mut params = vec![any()];
                params.extend(declared.iter().copied());
                let id = self.declare_slot_function(
                    &slot,
                    &owners,
                    &format!("kt_laid_out_bridge_{}", self.accessors.len()),
                    &params,
                    *declared_result,
                )?;
                self.accessors.insert(slot, id);
                continue;
            }
            if let Slot::FunctionBridge { arity, .. } = &slot {
                // `kotlin.Function{N}.invoke`'s own signature, which is what a caller through the
                // function type passes and reads: the receiver and every operand a reference, and
                // a reference back.
                let params = vec![any(); arity + 1];
                let id = self.declare_slot_function(
                    &slot,
                    &owners,
                    &format!("kt_function_bridge_{}", self.accessors.len()),
                    &params,
                    any(),
                )?;
                self.accessors.insert(slot, id);
                continue;
            }
            if let Slot::AccessorBridge {
                declared,
                operands,
                setter,
                ..
            } = &slot
            {
                // The INTERFACE's accessor signature, which is the point of the entry: a caller
                // reading this number through the interface reads what the interface declares.
                let (params, ret) = super::object_entries::accessor_signature(
                    *declared,
                    operands.iter().map(|&(declared, _)| declared),
                    *setter,
                );
                // Named by position rather than by what it bridges: neither end need be a source
                // accessor, so there is no declaration id to name it after, and two classes may
                // need one for the same slot number.
                let id = self.declare_slot_function(
                    &slot,
                    &owners,
                    &format!("kt_accessor_bridge_{}", self.accessors.len()),
                    &params,
                    ret,
                )?;
                self.accessors.insert(slot, id);
                continue;
            }
            if let Slot::ValueBridge { class, function } = &slot {
                // The member's own signature with the BOX where `this` goes: that is what a caller
                // reading the slot off an object passes.
                let base = self.class_base(*class).to_string();
                let mut params = vec![any()];
                params.extend(super::super::super::captures::carried_parameters(
                    self.ir, *function,
                ));
                let ret = self.ir.functions[*function as usize].ret;
                let id = self.declare_slot_function(
                    &slot,
                    &owners,
                    &format!("kt_{base}__boxed_{function}"),
                    &params,
                    ret,
                )?;
                self.accessors.insert(slot, id);
                continue;
            }
            if let Slot::AnnotationMember { class, member } = &slot {
                let prefix = "value";
                let base = self.class_base(*class).to_string();
                let (suffix, params, ret) = match member {
                    AnyMember::Equals => ("equals", vec![any(), any()], Ty::Boolean),
                    AnyMember::HashCode => ("hash_code", vec![any()], Ty::Int),
                    AnyMember::ToString => ("to_string", vec![any()], any()),
                };
                let id = self.declare_slot_function(
                    &slot,
                    &owners,
                    &format!("kt_{base}__{prefix}_{suffix}"),
                    &params,
                    ret,
                )?;
                self.accessors.insert(slot, id);
                continue;
            }
            let (Slot::FieldGetter { class, field } | Slot::FieldSetter { class, field }) = &slot
            else {
                unreachable!("filtered to accessors");
            };
            let ty = captures::physical_ty(
                self.ir,
                *class,
                *field,
                self.ir.classes[*class as usize].fields[*field as usize].ty,
            );
            let base = self.class_base(*class).to_string();
            // A later file's subclass inherits the accessors of a class it extends by symbol.
            let id = if matches!(slot, Slot::FieldGetter { .. }) {
                self.declare_class_function(
                    *class,
                    &format!("kt_{base}__get_f{field}"),
                    &[any()],
                    ty,
                )?
            } else {
                self.declare_class_function(
                    *class,
                    &format!("kt_{base}__set_f{field}"),
                    &[any(), ty],
                    Ty::Unit,
                )?
            };
            self.accessors.insert(slot, id);
        }
        Ok(())
    }

    /// The descriptor of `class`, which an earlier support unit defined and published under the
    /// class's KLIB identity.
    fn earlier_unit_descriptor(&mut self, class: ClassId) -> Result<DataId, Unsupported> {
        let name = self.ir.classes[class as usize].fq_name;
        let identity = self
            .classifiers
            .classifier(name)
            .and_then(|fact| fact.klib_identity.clone())
            .ok_or_else(|| {
                declined!(
                    "a class of an earlier unit with no KLIB identity (`{}`)",
                    name.render()
                )
            })?;
        let symbol = self
            .laid_out
            .published_descriptor(&identity)?
            .ok_or_else(|| {
                declined!(
                    "a class of an earlier unit with no published descriptor (`{}`)",
                    name.render()
                )
            })?;
        self.import_data(symbol)
    }

    /// Define what `declare_classes` declared.
    pub(super) fn define_classes(&mut self) -> Result<(), Unsupported> {
        for &class in &self.model.order.clone() {
            if self.ir.classes[class as usize].ownership == krusty::ir::ClassOwnership::EarlierUnit
            {
                continue;
            }
            self.define_descriptor(class)?;
        }
        let accessors: Vec<(Slot, FuncId)> = self
            .accessors
            .iter()
            .map(|(slot, id)| (slot.clone(), *id))
            .collect();
        for (slot, id) in accessors {
            self.define_accessor(&slot, id)?;
        }
        for class in 0..self.ir.classes.len() as ClassId {
            if self.classes[class as usize].constructor.is_some() {
                self.define_constructor(class)?;
            }
            for ordinal in 0..self.classes[class as usize].secondaries.len() {
                self.define_secondary_constructor(class, ordinal)?;
            }
            if self.classes[class as usize].singleton.is_some() {
                self.define_singleton_getter(class)?;
            }
        }
        Ok(())
    }

    /// The Kotlin-facing qualified name of a class: what its default `toString` prints and what a
    /// failed cast reports.
    ///
    /// Only the PACKAGE separator becomes a dot. A `$` is Kotlin's own nesting separator and stays
    /// one — `box$MyLocalObject` is the name Kotlin/Native gives a class local to `box`, and
    /// flattening it to `box.MyLocalObject` reads as a package that does not exist. That name is
    /// already this target's: `lower_ir_file` realized every local classifier from its provenance.
    pub(super) fn kotlin_name(&self, class: ClassId) -> String {
        self.ir.classes[class as usize].fq_name().replace('/', ".")
    }

    /// Define a `KType` and the tables it points at, byte for byte as `krusty_rt.h` declares the
    /// struct, except its interface table, which the link writes from the implementation records
    /// (see `native::interface_calls`). Every emitted type goes through here — a class, a lambda, a captured-variable
    /// holder — so the descriptor the collector reads and the layout the code uses are written by
    /// one piece of code.
    pub(super) fn define_type_descriptor(
        &mut self,
        descriptor: DataId,
        base: &str,
        shape: DescriptorShape<'_>,
    ) -> Result<(), Unsupported> {
        let DescriptorShape {
            kotlin_name,
            instance_size,
            reference_offsets,
            vtable,
            vtable_symbol,
            itable,
            function_invokes,
            instantiable,
            superclass,
            interfaces,
            reference_target,
            walk,
            qualified_name,
            simple_name,
            class_names,
        } = shape;
        let references = if reference_offsets.is_empty() {
            None
        } else {
            let id = self.declare_local_data(&format!("kt_refs_{base}"), false)?;
            let mut description = DataDescription::new();
            let bytes: Vec<u8> = reference_offsets
                .iter()
                .flat_map(|offset| offset.to_le_bytes())
                .collect();
            description.define(bytes.into_boxed_slice());
            description.set_align(4);
            self.module
                .define_data(id, &description)
                .map_err(|error| format!("defining `kt_refs_{base}` ({error})"))?;
            Some(id)
        };

        let table = self.declare_vtable_data(vtable_symbol, base)?;
        let mut description = DataDescription::new();
        description.define(vec![0; vtable.len() * 8].into_boxed_slice());
        description.set_align(8);
        for (index, function) in vtable.iter().enumerate() {
            let func_ref = self
                .module
                .declare_func_in_data(*function, &mut description);
            description.write_function_addr(index as u32 * 8, func_ref);
        }
        self.module
            .define_data(table, &description)
            .map_err(|error| format!("defining `kt_vtable_{base}` ({error})"))?;

        if instantiable {
            self.record_interface_implementations(descriptor, base, itable)?;
            self.record_function_implementations(descriptor, base, function_invokes)?;
        }

        // The interfaces this type implements, transitively. An interface is not on the super
        // chain — that chain is single inheritance — so `is` finds it here instead.
        let implemented = if interfaces.is_empty() {
            None
        } else {
            let id = self.declare_local_data(&format!("kt_ifaces_{base}"), false)?;
            let mut description = DataDescription::new();
            description.define(vec![0; interfaces.len() * 8].into_boxed_slice());
            description.set_align(8);
            for (index, interface) in interfaces.iter().enumerate() {
                let global = self
                    .module
                    .declare_data_in_data(*interface, &mut description);
                description.write_data_addr(index as u32 * 8, global, 0);
            }
            self.module
                .define_data(id, &description)
                .map_err(|error| format!("defining `kt_ifaces_{base}` ({error})"))?;
            Some(id)
        };

        let name_data = self.string_data(kotlin_name.as_bytes())?;
        let mut bytes = vec![0u8; ktype::SIZE];
        write_u32(&mut bytes, ktype::NAME_LENGTH, kotlin_name.len() as u32);
        write_u32(&mut bytes, ktype::INSTANCE_SIZE, instance_size);
        write_u32(
            &mut bytes,
            ktype::REFERENCE_COUNT,
            reference_offsets.len() as u32,
        );
        write_u32(&mut bytes, ktype::VTABLE_LENGTH, vtable.len() as u32);
        write_u32(&mut bytes, ktype::INTERFACE_COUNT, interfaces.len() as u32);
        write_u32(
            &mut bytes,
            ktype::REFERENCE_RECEIVER_OFFSET,
            reference_target
                .as_ref()
                .map_or(0, |target| target.receiver_offset),
        );
        write_u32(
            &mut bytes,
            ktype::REFERENCE_CONTEXT_COUNT,
            reference_target
                .as_ref()
                .map_or(0, |target| target.context_offsets.len() as u32),
        );
        let context_offsets = match reference_target
            .as_ref()
            .filter(|target| !target.context_offsets.is_empty())
        {
            Some(target) => {
                let id = self.declare_local_data(&format!("kt_ctx_{base}"), false)?;
                let mut description = DataDescription::new();
                let bytes: Vec<u8> = target
                    .context_offsets
                    .iter()
                    .flat_map(|offset| offset.to_le_bytes())
                    .collect();
                description.define(bytes.into_boxed_slice());
                description.set_align(4);
                self.module
                    .define_data(id, &description)
                    .map_err(|error| format!("defining `kt_ctx_{base}` ({error})"))?;
                Some(id)
            }
            None => None,
        };
        write_u32(
            &mut bytes,
            ktype::QUALIFIED_NAME_LENGTH,
            qualified_name.map_or(0, str::len) as u32,
        );
        write_u32(
            &mut bytes,
            ktype::SIMPLE_NAME_LENGTH,
            simple_name.map_or(0, str::len) as u32,
        );
        write_u32(&mut bytes, ktype::CLASS_NAMES, class_names);

        let qualified_name_data = qualified_name
            .map(|name| self.string_data(name.as_bytes()))
            .transpose()?;
        let simple_name_data = simple_name
            .map(|name| self.string_data(name.as_bytes()))
            .transpose()?;

        let mut description = DataDescription::new();
        description.define(bytes.into_boxed_slice());
        description.set_align(8);
        for (offset, thunk) in [
            (ktype::WALK_ITERATOR, walk.iterator),
            (ktype::WALK_HAS_NEXT, walk.has_next),
            (ktype::WALK_NEXT, walk.next),
            (ktype::WALK_LENGTH, walk.length),
            (ktype::WALK_CHAR_AT, walk.char_at),
            (ktype::COLLECTION_SIZE, walk.collection_size),
        ] {
            let Some(thunk) = thunk else {
                continue;
            };
            let func_ref = self.module.declare_func_in_data(thunk, &mut description);
            description.write_function_addr(offset, func_ref);
        }
        for (offset, data) in [
            (ktype::NAME, Some(name_data)),
            (ktype::REFERENCE_OFFSETS, references),
            (ktype::SUPER, Some(superclass)),
            (ktype::VTABLE, Some(table)),
            (ktype::INTERFACES, implemented),
            (
                ktype::REFERENCE_TARGET,
                reference_target.as_ref().map(|target| target.marker),
            ),
            (ktype::REFERENCE_CONTEXT_OFFSETS, context_offsets),
            (ktype::QUALIFIED_NAME, qualified_name_data),
            (ktype::SIMPLE_NAME, simple_name_data),
            (ktype::MAP_MEMBERS, walk.map_members),
        ] {
            let Some(data) = data else {
                continue;
            };
            let global = self.module.declare_data_in_data(data, &mut description);
            description.write_data_addr(offset, global, 0);
        }
        self.module
            .define_data(descriptor, &description)
            .map_err(|error| format!("defining `kt_type_{base}` ({error})"))?;
        Ok(())
    }

    /// `kotlin.Any`'s three vtable entries, the prefix of every table.
    /// One of `kotlin.Any`'s defaults, imported by its runtime symbol.
    pub(super) fn runtime_member_import(&mut self, symbol: &str) -> Result<FuncId, Unsupported> {
        let (params, ret) = any_member(symbol).ok_or_else(|| {
            format!("a vtable entry naming the unknown runtime symbol `{symbol}`")
        })?;
        self.import(symbol, &params, ret)
    }

    pub(super) fn any_vtable(&mut self) -> Result<Vec<FuncId>, Unsupported> {
        let mut entries = Vec::with_capacity(3);
        for symbol in model::KOTLIN_ANY_SLOTS {
            let (params, ret) = any_member(symbol).expect("a kotlin.Any member");
            entries.push(self.import(symbol, &params, ret)?);
        }
        Ok(entries)
    }

    /// What realizes each entry of a class or interface table, whose inherited entries are those
    /// of `laid_out`, the superclass an earlier file laid out.
    pub(super) fn table_functions(
        &mut self,
        table: &[Slot],
        laid_out: Option<TypeName>,
    ) -> Result<Vec<FuncId>, Unsupported> {
        let mut functions = Vec::with_capacity(table.len());
        for slot in table {
            functions.push(match slot {
                Slot::Runtime(symbol) => {
                    let (params, ret) = any_member(symbol).expect("a kotlin.Any member");
                    self.import(symbol, &params, ret)?
                }
                Slot::Function(fid) => match self.functions[*fid as usize] {
                    Some(id) => id,
                    // A member this file emits no body for — one common lowering spliced into an
                    // `inline` caller and then cleared, or one it marked inline-only. A table
                    // cannot decline per entry the way a call site can, and there is no symbol to
                    // name, so the FILE declines. A reified declaration never arrives here: it
                    // keeps its symbol, with a trap for a body where the body could not be
                    // lowered; see `FileLowering::define_function`.
                    None => {
                        return Err(declined!(
                            "a vtable entry for `{}`, which this file emits no body for",
                            self.ir.functions[*fid as usize].name
                        ));
                    }
                },
                Slot::Abstract => self.import("kt_abstract_method_called", &[], Ty::Unit)?,
                Slot::ModuleFunction(callable) => self.interface_default_import(*callable)?,
                Slot::ModuleAccessor { property, setter } => {
                    self.interface_accessor_import(*property, *setter)?
                }
                Slot::Inherited { slot } => self.inherited_entry(laid_out, Some(*slot), None)?,
                Slot::InheritedInterface { number } => {
                    self.inherited_entry(laid_out, None, Some(*number))?
                }
                Slot::FieldGetter { .. }
                | Slot::FieldSetter { .. }
                | Slot::AnnotationMember { .. }
                | Slot::ValueBridge { .. }
                | Slot::Bridge { .. }
                | Slot::DeclaredBridge { .. }
                | Slot::LaidOutBridge { .. }
                | Slot::FunctionBridge { .. }
                | Slot::AccessorBridge { .. } => self.accessors[slot],
            });
        }
        Ok(functions)
    }

    /// The body an interface another file of the module declares, under the member's module
    /// symbol, which that file exports: it takes the receiver as an object and the member's
    /// declared carriers.
    fn interface_default_import(
        &mut self,
        callable: krusty::fir::CallableId,
    ) -> Result<FuncId, Unsupported> {
        let (parameters, result) = self
            .slot_plan
            .interfaces()
            .function_carriers(
                krusty::backend::class_tables::module_slots::PlanKey::Callable(callable),
            )
            .ok_or("an interface default with no module-wide carriers")?;
        let mut params = vec![any()];
        params.extend_from_slice(parameters);
        let symbol = super::super::super::symbols::module_function_symbol(
            self.program_module_name,
            callable,
        );
        self.import(&symbol, &params, result)
    }

    /// The body of an interface property accessor another file of the module declares, under the
    /// accessor's module symbol, which that file exports: it takes the receiver as an object and
    /// the member's accessor operands, then (for a setter) the value.
    fn interface_accessor_import(
        &mut self,
        property: krusty::fir::PropertyId,
        setter: bool,
    ) -> Result<FuncId, Unsupported> {
        use krusty::backend::class_tables::module_slots::PlanKey;
        let (operands, value) = self
            .slot_plan
            .interfaces()
            .property_carriers(if setter {
                PlanKey::Setter(property)
            } else {
                PlanKey::Getter(property)
            })
            .ok_or("an interface property default with no module-wide carriers")?;
        let mut params = vec![any()];
        params.extend_from_slice(operands);
        let result = if setter {
            params.push(value);
            Ty::Unit
        } else {
            value
        };
        let symbol = super::super::super::symbols::module_property_accessor_symbol(
            self.module_name,
            property,
            setter,
        );
        self.import(&symbol, &params, result)
    }

    /// The reference-offset table, the vtable and the `KType` of one class.
    fn define_descriptor(&mut self, class: ClassId) -> Result<(), Unsupported> {
        let layout = self.model.layout(class).clone();
        let base = self.class_base(class).to_string();

        let vtable = self.table_functions(&layout.vtable, layout.laid_out_superclass)?;
        let declared = &self.ir.classes[class as usize];
        let instantiable = !(declared.is_interface || declared.is_abstract || declared.is_sealed);
        let itable = if self.ir.classes[class as usize].is_interface {
            // An interface has no instances; its own table is the template a lambda converted to
            // it starts from, and is read there rather than through this descriptor.
            Vec::new()
        } else {
            self.table_functions(&layout.itable, layout.laid_out_superclass)?
        };
        if self.extended.contains(&class) {
            self.extension_tables
                .insert(class, (vtable.clone(), itable.clone()));
        }
        let name = self.kotlin_name(class);
        let descriptor = self.classes[class as usize].descriptor;
        // A class's `super` is its superclass where it has one, because `is` walks that chain.
        // With no superclass in this file it may still have one the RUNTIME owns — `class C :
        // Exception(…)` — and pointing at that descriptor is the whole of what makes `catch (e:
        // Exception)` take `C`: matching a clause walks exactly this chain.
        let superclass = match (layout.superclass, layout.laid_out_superclass) {
            (Some(parent), _) => self.classes[parent as usize].descriptor,
            (None, Some(laid_out)) => {
                let symbol = self
                    .laid_out
                    .get(laid_out)
                    .expect("the class model extends only a recorded class")
                    .descriptor
                    .clone();
                self.import_data(&symbol)?
            }
            // An enum's storage is the language's, and its descriptor is what marks the class an
            // enum for the runtime's own orders.
            (None, None)
                if super::super::super::classes::is_enum(&self.ir.classes[class as usize]) =>
            {
                self.import_data("kt_type_enum")?
            }
            (None, None)
                if super::classifier_shapes::is_number(self.ir.classes[class as usize].fq_name) =>
            {
                self.import_data("kt_type_number")?
            }
            (None, None) => {
                let parent = self.ir.classes[class as usize].superclass;
                match model::external_base(parent) {
                    Some(base) => self.import_data(base.descriptor)?,
                    // A library superclass the runtime does not name (`kotlin.Enum` below an enum)
                    // is still on this class's chain, by its declared identity.
                    None => {
                        if let Some(symbol) =
                            super::classifier_shapes::runtime_provided_descriptor(parent)
                        {
                            self.import_data(symbol)?
                        } else {
                            match self.nominal_descriptor(Ty::obj_name(parent))? {
                                Some(descriptor) => descriptor,
                                None => self.import_data("kt_type_any")?,
                            }
                        }
                    }
                }
            }
        };
        let local_interfaces = self.model.interfaces[class as usize].clone();
        let mut interfaces: Vec<DataId> = local_interfaces
            .clone()
            .into_iter()
            .map(|interface| self.classes[interface as usize].descriptor)
            .collect();
        // An interface another file declares is named by the module symbol its file defines.
        let own = self.ir.classes[class as usize].fq_name;
        for name in self.model.implemented[class as usize].clone() {
            if name == own || self.ir.class_id_by_name(name).is_some() {
                continue;
            }
            let descriptor = self
                .type_descriptor(Ty::obj_name(name))?
                .ok_or("an interface of the module with no descriptor")?;
            if !interfaces.contains(&descriptor) {
                interfaces.push(descriptor);
            }
        }
        for descriptor in self.dependency_interface_memberships(class, &local_interfaces)? {
            if !interfaces.contains(&descriptor) {
                interfaces.push(descriptor);
            }
        }
        let runtime_markers = super::classifier_shapes::class_runtime_interface_descriptors(
            self.ir,
            self.classifiers,
            class,
            &local_interfaces,
        );
        for marker in runtime_markers {
            let descriptor = self.import_data(marker)?;
            if !interfaces.contains(&descriptor) {
                interfaces.push(descriptor);
            }
        }
        let function_invokes = self
            .model
            .function_invokes(class)
            .iter()
            .map(|invoke| {
                vtable
                    .get(invoke.slot as usize)
                    .map(|&function| (invoke.operands, function))
                    .ok_or_else(|| "a function bridge slot outside the class table".to_string())
            })
            .collect::<Result<Vec<_>, _>>()?;
        let walk = self.define_walk_members(class, &base)?;
        let (qualified_name, simple_name, class_names) = self.reflection_names(class);
        if instantiable {
            self.record_dependency_implementations(descriptor, &base, class, (&vtable, &itable))?;
        } else if self.exported.contains(&class) {
            self.publish_dependency_bridges(class)?;
        }
        self.define_type_descriptor(
            descriptor,
            &base,
            DescriptorShape {
                kotlin_name: &name,
                instance_size: layout.instance_size,
                reference_offsets: &layout.reference_offsets,
                vtable: &vtable,
                vtable_symbol: self.carried_pointed_vtable_symbol(class).as_deref(),
                itable: &itable,
                function_invokes: &function_invokes,
                instantiable,
                superclass,
                interfaces: &interfaces,
                reference_target: None,
                walk,
                qualified_name: qualified_name.as_deref(),
                simple_name: simple_name.as_deref(),
                class_names,
            },
        )?;
        let publication = self.classes[class as usize].published_descriptor.clone();
        self.record_published_descriptor(class, descriptor, publication)
    }

    /// The names Kotlin reflection publishes for one declared classifier, from the declaration
    /// facts common IR recorded (`krusty::backend::class_names`).
    fn reflection_names(&self, class: ClassId) -> (Option<String>, Option<String>, u32) {
        use krusty::backend::class_names::{declared_class, ReflectionNameKind};
        let names = declared_class(self.ir, class);
        let kind = match names.kind() {
            ReflectionNameKind::Member => CLASS_NAMES_MEMBER,
            ReflectionNameKind::Local => CLASS_NAMES_LOCAL,
            ReflectionNameKind::Anonymous => CLASS_NAMES_ANONYMOUS,
        };
        (names.qualified, names.simple, kind)
    }

    /// The slot a class's own `name` of this ARITY takes, with the parameter types it declares and
    /// the type it answers.
    ///
    /// The arity is the only thing matched on beyond the name. Kotlin admits overloads that differ
    /// in parameter TYPES at one arity, and this would pick whichever came first — so a class with
    /// two of them is refused by the caller, which counts the candidates rather than trusting this.
    pub(super) fn member_slot(
        &self,
        class: ClassId,
        name: &str,
        arity: usize,
    ) -> Option<(u32, Vec<Ty>, Ty)> {
        let ir = self.ir;
        let mut matching = ir.classes[class as usize]
            .methods
            .iter()
            .copied()
            .filter(|&fid| {
                let function = &ir.functions[fid as usize];
                function.name == name
                    && function.params.len() == arity
                    && function.dispatch_receiver.is_some()
            });
        let fid = matching.next()?;
        if matching.next().is_some() {
            return None;
        }
        let key = model::function_key(ir, class, fid);
        let slot = self.model.slot(class, &key)?;
        let function = &ir.functions[fid as usize];
        Some((slot, function.params.clone(), function.ret))
    }

    /// A `constructor(…)` other than the primary: delegate, then run this constructor's body.
    ///
    /// Kotlin's order is the one being realized. A `this(…)` delegation reaches another constructor
    /// of the same class, which runs the class's initializers; a `super(…)` delegation reaches the
    /// superclass and then runs THIS class's initializers here, because a class with no primary
    /// constructor has nowhere else to run them. Either way this constructor's own body runs last.
    fn define_secondary_constructor(
        &mut self,
        class: ClassId,
        ordinal: usize,
    ) -> Result<(), Unsupported> {
        let declaration = self.ir.classes[class as usize].clone();
        let secondary = declaration.secondary_ctors[ordinal].clone();
        let id = self.classes[class as usize].secondaries[ordinal];
        // The shared default-argument lowering rewrites every delegation with omitted arguments it
        // can realize to reach its target's entry; one it left still carries placeholders.
        if !secondary.default_parameters.is_empty() {
            return Err(declined!(
                "a secondary constructor delegating with omitted arguments (`{}`)",
                declaration.fq_name()
            ));
        }
        let mut slots = vec![self.object_type(class)];
        slots.extend(secondary_constructor_parameters(self.ir, class, ordinal));
        let mut semantic_slots = vec![Ty::obj_name(declaration.fq_name)];
        semantic_slots.extend(secondary.prefix_params.iter().copied());
        semantic_slots.extend(secondary.params.iter().copied());
        let signature = self.signature_of(&slots, Ty::Unit)?;

        // Which constructor the delegation reaches. The class's own initializers are not run from
        // here in either case: a `this(…)` delegation reaches a constructor that runs them, and a
        // `super(…)` one belongs to a class with no primary constructor, whose initializers common
        // lowering has already folded into this constructor's body.
        // How many of this constructor's own PREFIX operands the delegation passes on. An inner
        // class's constructors all take the outer instance first, and a `this(…)` delegation
        // reaches one of them — so the prefix this constructor was handed goes to it. A `super(…)`
        // delegation passes none: the parent's prefix is the parent's own outer instance, which
        // this constructor does not have.
        let mut prefix_operands = 0usize;
        // Whether the `super(…)` this constructor writes reaches a `Throwable` the RUNTIME owns.
        // There is no constructor to call then, so the two fields are written here instead.
        let mut throwable_base = None;
        // Whether this constructor writes its own prefix into the fields those parameters back.
        let mut stores_its_prefix = false;
        let (target, target_params): (Option<FuncId>, Vec<Ty>) = match &secondary.delegate {
            krusty::ir::CtorDelegateTarget::This {
                target_params,
                target,
                ..
            } => {
                // By its exact place: a default-argument entry's parameter list may be one the
                // class also declares.
                let target = match target.ordinal.checked_sub(1) {
                    None => self.classes[class as usize].constructor.ok_or_else(|| {
                        format!(
                            "a delegation to a primary constructor the class does not have (`{}`)",
                            declaration.fq_name()
                        )
                    })?,
                    Some(sibling) => self.classes[class as usize]
                        .secondaries
                        .get(sibling as usize)
                        .copied()
                        .ok_or_else(|| {
                            format!(
                                "a secondary constructor delegating to no known sibling (`{}`)",
                                declaration.fq_name()
                            )
                        })?,
                };
                prefix_operands = secondary.prefix_params.len();
                (Some(target), target_params.clone())
            }
            krusty::ir::CtorDelegateTarget::Super {
                owner,
                target_params,
                target,
                ..
            } => {
                // A `super(…)` delegation does not reach a primary constructor, so the PREFIX
                // this one was handed — an inner class's outer instance, a local class's captures
                // — is stored here. A `this(…)` delegation needs none of this: the constructor it
                // reaches stores them.
                stores_its_prefix = true;
                match self.ir.class_id_by_name(*owner) {
                    Some(parent) => {
                        // The checker selected an EXACT constructor, and it may be a SECONDARY one:
                        // `class E : A { constructor() : super() }` where `A`'s no-argument
                        // constructor is secondary. It is reached by its place among `A`'s
                        // constructors: a default-argument entry's parameter list may be one `A`
                        // also declares.
                        let sibling = target
                            .ordinal
                            .checked_sub(1)
                            .map(|sibling| sibling as usize);
                        let target = match sibling {
                            Some(sibling) => {
                                let Some(constructor) = self.ir.classes[parent as usize]
                                    .secondary_ctors
                                    .get(sibling)
                                else {
                                    return Err(declined!(
                                        "a delegation to a superclass constructor `{}` does not \
                                         declare",
                                        owner.render()
                                    ));
                                };
                                // A secondary carrying a PREFIX — an inner class's outer instance, or
                                // a local class's captures — takes operands this delegation has no
                                // way to supply, so it declines rather than calling it one short.
                                if !constructor.prefix_params.is_empty() {
                                    return Err(declined!(
                                        "a delegation to a superclass secondary constructor with \
                                     compiler-supplied parameters (`{}`)",
                                        owner.render()
                                    ));
                                }
                                self.classes[parent as usize].secondaries[sibling]
                            }
                            None => {
                                // A parent whose own constructor carries a PREFIX — an inner parent's
                                // outer instance — wants an operand this constructor was never handed.
                                if constructor_parameters(self.ir, parent).len()
                                    != target_params.len()
                                {
                                    return Err(declined!(
                                        "a delegation to a superclass constructor with \
                                     compiler-supplied parameters (`{}`)",
                                        owner.render()
                                    ));
                                }
                                self.classes[parent as usize].constructor.ok_or_else(|| {
                                    format!(
                                        "a delegation to a superclass with no primary constructor \
                                     (`{}`)",
                                        owner.render()
                                    )
                                })?
                            }
                        };
                        (Some(target), target_params.clone())
                    }
                    // `kotlin.Any` is the root and declares no state, so `super()` reaching it has
                    // nothing to run — the same reason `define_constructor` calls no parent for a class
                    // whose only supertype is `Any`. Any OTHER superclass outside this file is a
                    // constructor this generator cannot see, and still declines.
                    None if super::super::super::intrinsics::is_any(*owner)
                        && target_params.is_empty() =>
                    {
                        (None, Vec::new())
                    }
                    // A `Throwable` base. It has no constructor here to call — the class is the
                    // runtime's — so its storage is written in place, exactly as the PRIMARY
                    // constructor path writes it for a class whose only supertype is one of these.
                    // The operands are read from the delegation's own arguments, so all four of
                    // Kotlin's forms reach the same two fields.
                    None if model::external_base(*owner).is_some() => {
                        throwable_base = Some(*owner);
                        (None, target_params.clone())
                    }
                    // A superclass an earlier file laid out, through the entry its file exports
                    // for the selected constructor.
                    None if self.model.layout(class).laid_out_superclass == Some(*owner) => {
                        let source = self
                            .classifiers
                            .classifier(*owner)
                            .is_some_and(|fact| fact.source);
                        let (constructor, parameters) = if source {
                            let (constructor, parameters) =
                                self.laid_out_super_constructor(class, target.ordinal)?;
                            if parameters.len() != target_params.len() {
                                return Err(declined!(
                                    "a same-module superclass constructor with a different selected frame (`{}`)",
                                    owner.render()
                                ));
                            }
                            (constructor, parameters)
                        } else {
                            let selected = self
                                .ir
                                .external_secondary_super_constructors
                                .get(&(declaration.fq_name, ordinal as u32))
                                .map(|target| target.declaration)
                                .ok_or_else(|| declined!(
                                    "a delegation to a dependency superclass without its exact selected constructor (`{}`)",
                                    owner.render()
                                ))?;
                            self.dependency_super_constructor(class, selected, target_params)?
                        };
                        (Some(constructor), parameters)
                    }
                    None => {
                        return Err(declined!(
                    "a secondary constructor delegating to a superclass outside this file (`{}`)",
                    owner.render()
                ))
                    }
                }
            }
            // An enum secondary constructor with no written `this(…)`: Kotlin initializes the
            // language enum base with the compiler-supplied entry name and ordinal, which this
            // generator has no base to initialize and no prefix storage to put them in. It is the
            // same shape the constructor SELECTION path already declines a line at a time
            // ("a secondary constructor with compiler-supplied parameters"), so it declines by
            // name here rather than emitting a constructor that leaves `name` and `ordinal`
            // unwritten.
            krusty::ir::CtorDelegateTarget::ImplicitEnumBase => {
                return Err(declined!(
                    "an enum secondary constructor initializing the implicit enum base (`{}`)",
                    declaration.fq_name()
                ))
            }
        };
        // A delegation argument may call a companion member (`constructor() : this(foo() + prop)`),
        // and those run before the primary constructor this delegates to would have created the
        // companion. So this constructor asks for it too; the getter is idempotent. An ENUM's
        // companion comes after every constant, as `define_constructor` keeps it.
        let companion = (!model::is_enum(&declaration))
            .then_some(declaration.companion_class)
            .flatten()
            .and_then(|companion| self.ir.class_id_by_name(companion))
            .and_then(|companion| self.classes[companion as usize].singleton)
            .map(|(_, getter)| getter);
        let name = format!("{}.<init>#{ordinal}", declaration.fq_name());
        // Where each prefix parameter's field sits, or `None` for one that backs no field or was
        // already written before the delegation.
        let prefix_fields: Vec<Option<i32>> = if stores_its_prefix {
            let layout = self.model.layout(class).clone();
            declaration
                .ctor_args
                .iter()
                .take(secondary.prefix_params.len())
                .enumerate()
                .map(|(parameter, argument)| {
                    let written_early = declaration
                        .pre_super_param_fields
                        .iter()
                        .any(|(pre, _)| *pre as usize == parameter);
                    // The field the parameter names: a capture kept in its parameter alone
                    // fills none, so parameter and field positions need not agree.
                    argument
                        .field_index
                        .filter(|_| argument.is_field && !written_early)
                        .and_then(|field| layout.fields.get(field as usize))
                        .map(|field| field.offset as i32)
                })
                .collect()
        } else {
            Vec::new()
        };
        // An `inner` class stores its outer reference BEFORE the base's constructor runs, which is
        // Kotlin's own order and observable: a base `init` calling an overridden method that reads
        // the outer instance sees it set. A class with no PRIMARY constructor has only these, so
        // leaving them out left the field null and every read through it faulted.
        let pre_super_stores: Vec<(usize, i32)> = if stores_its_prefix {
            let layout = self.model.layout(class).clone();
            declaration
                .pre_super_param_fields
                .iter()
                .filter_map(|&(parameter, field)| {
                    Some((
                        parameter as usize + 1,
                        layout.fields.get(field as usize)?.offset as i32,
                    ))
                })
                .collect()
        } else {
            Vec::new()
        };
        let arguments = secondary.delegate_args.clone();
        let prelude = secondary.delegate_prelude.clone();
        let body_expression = secondary.body;
        self.emit_function(id, signature, Ty::Unit, &name, &mut |body, params| {
            body.scope = krusty::ir::IrEnclosure::Constructor {
                class,
                ordinal: ordinal as u32 + 1,
            };
            body.record_semantic_slots(&semantic_slots);
            body.enter_constructor(class)?;
            for (slot, (value, ty)) in params.iter().zip(&slots).enumerate() {
                body.bind_parameter(slot as u32, *value, *ty)?;
            }
            let this = params[0];
            if let Some(getter) = companion {
                let func_ref = body.func_ref(getter);
                body.emit_call(func_ref, &[])?;
            }
            for &statement in &prelude {
                body.statement(statement)?;
            }
            if arguments.len() != target_params.len() {
                return Err("a constructor delegation of a different arity".into());
            }
            for &(slot, offset) in &pre_super_stores {
                body.builder
                    .ins()
                    .store(trusted(), params[slot], this, offset);
            }
            if let Some(target) = target {
                let mut operands = vec![this];
                // The prefix this constructor was handed, passed on unchanged: a sibling of an inner
                // class's constructor takes the same outer instance.
                for index in 0..prefix_operands {
                    operands.push(params[index + 1]);
                }
                for (&argument, ty) in arguments.iter().zip(&target_params) {
                    let Some(value) = body.coerce(argument, *ty)? else {
                        return Err("a `Unit` constructor delegation argument".into());
                    };
                    operands.push(value);
                }
                let func_ref = body.func_ref(target);
                body.emit_call(func_ref, &operands)?;
            } else if let Some(owner) = throwable_base {
                // The base's storage, written in the place and order its constructor would have
                // run. The operands are the delegation's own arguments, read the same way a direct
                // `Exception(…)` reads them, so all four of Kotlin's forms land here.
                let Some(written) =
                    body.throwable_operands(owner, &name, &arguments, Some(&target_params))?
                else {
                    return Ok(());
                };
                if body.terminated {
                    return Ok(());
                }
                let (message, cause) = match written {
                    ThrowableOperands::Message(message) => {
                        (message, body.builder.ins().iconst(types::I64, 0))
                    }
                    ThrowableOperands::MessageAndCause { message, cause } => (message, cause),
                    ThrowableOperands::Cause(cause) => {
                        let rendered = body.runtime_call(
                            "kt_throwable_render_message",
                            &[any()],
                            any(),
                            &[cause],
                        )?;
                        if body.terminated {
                            return Ok(());
                        }
                        let Some(rendered) = rendered else {
                            return Ok(());
                        };
                        (rendered, cause)
                    }
                };
                // BOTH are written, the `null` cause included: an unwritten field is whatever the
                // allocation left there, and the collector traces this one.
                body.builder.ins().store(
                    trusted(),
                    message,
                    this,
                    model::EXTERNAL_BASE_FIELD_OFFSET as i32,
                );
                body.builder.ins().store(
                    trusted(),
                    cause,
                    this,
                    model::THROWABLE_CAUSE_OFFSET as i32,
                );
            }
            // The prefix parameters that BACK a field, written after the base's constructor has
            // run — the same place the primary writes its own parameter-backed fields. A field
            // already written before the delegation is not written again.
            for (parameter, offsets) in prefix_fields.iter().enumerate() {
                let Some(offset) = offsets else {
                    continue;
                };
                body.builder
                    .ins()
                    .store(trusted(), params[parameter + 1], this, *offset);
            }
            if let Some(own) = body_expression {
                body.statement(own)?;
            }
            Ok(())
        })
    }

    /// A synthesized accessor: the field load or store an open property without a source
    /// accessor dispatches to.
    fn define_accessor(&mut self, slot: &Slot, id: FuncId) -> Result<(), Unsupported> {
        if let Slot::Bridge {
            declared,
            target_slot,
            target,
        } = slot
        {
            return self.define_bridge(*declared, *target_slot, *target, id);
        }
        if let Slot::DeclaredBridge {
            parameters,
            result,
            target_slot,
            target,
        } = slot
        {
            let forwarded = super::super::super::captures::carried_parameters(self.ir, *target);
            let forwarded_ret = self.ir.functions[*target as usize].ret;
            let bridge_target = match *target_slot {
                Some(slot) => super::object_entries::BridgeTarget::Slot(slot),
                None => super::object_entries::BridgeTarget::Function(*target),
            };
            return self.define_converting_bridge(
                (parameters, *result),
                (&forwarded, forwarded_ret),
                bridge_target,
                &[],
                &format!("bridge to `{}`", self.ir.functions[*target as usize].name),
                id,
            );
        }
        if let Slot::LaidOutBridge {
            declared,
            declared_result,
            implemented,
            implemented_result,
            target_slot,
        } = slot
        {
            return self.define_converting_bridge(
                (declared, *declared_result),
                (implemented, *implemented_result),
                super::object_entries::BridgeTarget::Slot(*target_slot),
                &[],
                "bridge to a member of a superclass of another file",
                id,
            );
        }
        if let Slot::FunctionBridge {
            arity,
            target_slot,
            target,
        } = slot
        {
            return self.define_function_bridge(*arity, *target_slot, *target, id);
        }
        if let Slot::AccessorBridge {
            declared,
            implemented,
            operands,
            setter,
            target_slot,
        } = slot
        {
            return self.define_accessor_bridge(
                *declared,
                *implemented,
                operands,
                *setter,
                *target_slot,
                id,
            );
        }
        if let Slot::AnnotationMember { class, member } = slot {
            return self.define_annotation_member(*class, *member, id);
        }
        if let Slot::ValueBridge { class, function } = slot {
            return self.define_value_bridge(*class, *function, id);
        }
        let (Slot::FieldGetter { class, field } | Slot::FieldSetter { class, field }) = slot else {
            unreachable!("only field accessors are synthesized");
        };
        let offset = self.model.layout(*class).fields[*field as usize].offset as i32;
        let ty = captures::physical_ty(
            self.ir,
            *class,
            *field,
            self.ir.classes[*class as usize].fields[*field as usize].ty,
        );
        let name = format!(
            "{}.{}",
            self.ir.classes[*class as usize].fq_name(),
            self.ir.classes[*class as usize].fields[*field as usize].name
        );
        if matches!(slot, Slot::FieldGetter { .. }) {
            let signature = self.signature_of(&[any()], ty)?;
            let class = *class;
            let field = *field;
            self.emit_function(id, signature, ty, &name, &mut |body, params| {
                // Through `load_field` and not a bare load, because this is the FOURTH path that
                // reads a field and a `lateinit` one is guarded on all of them. It is the path a
                // property that OVERRIDES another reaches: the read goes through a vtable slot, so
                // it arrives at this synthesized getter rather than at the field.
                let value = body.load_field(params[0], class, field, ty)?;
                if body.terminated {
                    return Ok(());
                }
                match value {
                    Some(value) => {
                        body.builder.ins().return_(&[value]);
                    }
                    None => {
                        body.builder.ins().return_(&[]);
                    }
                }
                body.terminate();
                Ok(())
            })
        } else {
            let signature = self.signature_of(&[any(), ty], Ty::Unit)?;
            self.emit_function(id, signature, Ty::Unit, &name, &mut |body, params| {
                body.builder
                    .ins()
                    .store(trusted(), params[1], params[0], offset);
                Ok(())
            })
        }
    }

    /// Which constructor of its superclass `class`'s `super(…)` delegation calls: `None` for the
    /// primary, the secondary's index otherwise, as the checker recorded it or as the shared
    /// default-argument lowering redirected it to an entry. `Err` when the recorded ordinal names
    /// no constructor this file declares for the superclass.
    fn super_constructor(&self, class: ClassId) -> Result<Option<usize>, Unsupported> {
        let declaration = &self.ir.classes[class as usize];
        let Some(secondary) = declaration.super_ctor.ordinal.checked_sub(1) else {
            return Ok(None);
        };
        let parent = self
            .ir
            .class_id_by_name(declaration.superclass)
            .map(|parent| &self.ir.classes[parent as usize]);
        match parent.and_then(|parent| parent.secondary_ctors.get(secondary as usize)) {
            Some(_) => Ok(Some(secondary as usize)),
            None => Err(declined!(
                "a superclass call of `{}` to a constructor its superclass does not declare here",
                declaration.fq_name()
            )),
        }
    }

    /// The constructor: the superclass constructor first, then this class's parameter stores,
    /// then its initializers in source order — Kotlin's order, which a base-class `init` that
    /// prints can observe.
    fn define_constructor(&mut self, class: ClassId) -> Result<(), Unsupported> {
        let declaration = self.ir.classes[class as usize].clone();
        let layout = self.model.layout(class).clone();
        let id = self.classes[class as usize]
            .constructor
            .expect("a primary constructor is defined only where one was declared");
        let on_its_value = self.constructs_on_its_value(class);
        let mut slots = vec![if on_its_value {
            Ty::obj_name(declaration.fq_name)
        } else {
            self.object_type(class)
        }];
        slots.extend(constructor_parameters(self.ir, class));
        let mut semantic_slots = vec![Ty::obj_name(declaration.fq_name)];
        semantic_slots.extend(declaration.ctor_args.iter().map(|argument| argument.ty));
        let signature = self.signature_of(&slots, Ty::Unit)?;
        let parent = match layout.superclass {
            Some(parent) => {
                let parent_declaration = &self.ir.classes[parent as usize];
                // `class B : A(4)` calls the constructor the checker selected, which may be a
                // SECONDARY one — `sealed class A() { constructor(i: Int) : this() }` is that
                // shape — and an enum constant's subclass calls the one its constant selected.
                let sibling = self.super_constructor(class)?;
                // The operands lead with the superclass's prefix — an inner superclass's outer
                // instance — whichever of its constructors is called.
                let params: Vec<Ty> = match sibling {
                    Some(sibling) => secondary_constructor_parameters(self.ir, parent, sibling),
                    None => constructor_parameters(self.ir, parent),
                };
                if declaration.super_args.len() != params.len() {
                    return Err(declined!(
                        "a superclass constructor call of a different arity (`{}`)",
                        declaration.fq_name()
                    ));
                }
                // The shared default-argument lowering rewrites every `super(…)` with omitted
                // arguments it can realize to call its constructor's entry; one it left still
                // carries a placeholder where the default belongs.
                if self
                    .ir
                    .super_constructor_default_arguments
                    .contains_key(&declaration.fq_name_id())
                {
                    return Err(declined!(
                        "a superclass constructor call with omitted arguments (`{}`)",
                        declaration.fq_name()
                    ));
                }
                let parent_constructor = match sibling {
                    Some(sibling) => self.classes[parent as usize].secondaries[sibling],
                    None => self.classes[parent as usize].constructor.ok_or_else(|| {
                        format!(
                            "a superclass with no primary constructor (`{}`)",
                            parent_declaration.fq_name()
                        )
                    })?,
                };
                Some((parent_constructor, params))
            }
            // A superclass an earlier file laid out is constructed through the entry its file
            // exports for the constructor the checker selected.
            None if layout.laid_out_superclass.is_some() => {
                let source = self
                    .classifiers
                    .classifier(declaration.superclass)
                    .is_some_and(|fact| fact.source);
                let (constructor, params) = if source {
                    let (constructor, parameters) =
                        self.laid_out_super_constructor(class, declaration.super_ctor.ordinal)?;
                    if parameters.len() != declaration.super_ctor_params.len() {
                        return Err(declined!(
                            "a same-module superclass constructor with a different selected frame (`{}`)",
                            declaration.fq_name()
                        ));
                    }
                    (constructor, parameters)
                } else {
                    let selected = self
                        .ir
                        .external_super_constructors
                        .get(&declaration.fq_name_id())
                        .map(|target| target.declaration)
                        .ok_or_else(|| {
                            declined!(
                                "a dependency superclass without its exact selected constructor (`{}`)",
                                declaration.fq_name()
                            )
                        })?;
                    self.dependency_super_constructor(
                        class,
                        selected,
                        &declaration.super_ctor_params,
                    )?
                };
                if declaration.super_args.len() != params.len()
                    || self
                        .ir
                        .super_constructor_default_arguments
                        .contains_key(&declaration.fq_name_id())
                {
                    return Err(declined!(
                        "a superclass constructor call of another arity or with omitted \
                         arguments (`{}`)",
                        declaration.fq_name()
                    ));
                }
                Some((constructor, params))
            }
            // A base the runtime owns has no constructor to call: the object is already
            // allocated, and what the base's constructor would have done is store what it was
            // given. Which argument shapes that covers is the same question a direct
            // `Exception(…)` asks, and it is asked in the same place — see
            // `throwable_message_operand`, which declines a `cause` this storage cannot hold.
            None if model::external_base(declaration.superclass).is_some() => None,
            None if !declaration.super_args.is_empty() => {
                return Err(declined!(
                    "a superclass constructor call to `{}`",
                    declaration.superclass.render()
                ));
            }
            None => None,
        };

        // Construction initialized what its recorded activation runs before the arguments;
        // entering the constructor runs what it runs there, then this companion. Asking again is
        // idempotent, and a constructor reached from its own companion still finds the
        // instance the getter published. A class-static call, the JVM's other initialization
        // trigger, is declined by name.
        // An ENUM's companion is not created here: Kotlin builds every constant first and the
        // companion after, and the enum's own initializer keeps that order. Triggering it from the
        // constructor would run the companion's `init` in the middle of the first constant.
        let companion = (!model::is_enum(&declaration))
            .then_some(declaration.companion_class)
            .flatten()
            .and_then(|companion| self.ir.class_id_by_name(companion))
            .and_then(|companion| self.classes[companion as usize].singleton)
            .map(|(_, getter)| getter);

        let name = format!("{}.<init>", declaration.fq_name());
        self.emit_function(id, signature, Ty::Unit, &name, &mut |body, params| {
            body.scope = krusty::ir::IrEnclosure::Constructor { class, ordinal: 0 };
            body.record_semantic_slots(&semantic_slots);
            body.enter_constructor(class)?;
            for (slot, (value, ty)) in params.iter().zip(&slots).enumerate() {
                body.bind_parameter(slot as u32, *value, *ty)?;
            }
            let this = params[0];
            if let Some(getter) = companion {
                let func_ref = body.func_ref(getter);
                body.emit_call(func_ref, &[])?;
            }
            for &statement in &declaration.super_arg_prelude {
                body.statement(statement)?;
            }
            // An `inner` class stores its outer reference BEFORE the superclass constructor runs.
            // The JVM needs that order to satisfy its verifier; here it is kept because it is
            // Kotlin's own order and a superclass constructor can observe it — an `init` in the
            // base calling an overridden method that reads the outer instance sees it set.
            for &(parameter, field) in &declaration.pre_super_param_fields {
                let Some(&(variable, _)) = body.values.get(&(parameter + 1)) else {
                    return Err(declined!(
                        "a pre-super store from an unknown parameter (`{}`)",
                        declaration.fq_name()
                    ));
                };
                let value = body.builder.use_var(variable);
                let offset = body.file.model.layout(class).fields[field as usize].offset as i32;
                body.builder.ins().store(trusted(), value, this, offset);
            }
            if let Some((constructor, parent_params)) = &parent {
                let mut arguments = vec![this];
                for (&argument, ty) in declaration.super_args.iter().zip(parent_params) {
                    let Some(value) = body.coerce(argument, *ty)? else {
                        return Err("a `Unit` superclass constructor argument".into());
                    };
                    arguments.push(value);
                }
                let func_ref = body.func_ref(*constructor);
                body.emit_call(func_ref, &arguments)?;
            }
            // The runtime-owned base has no constructor to call; its storage is written here
            // instead, in the same place and order the call would have run. The operands are
            // computed exactly as a direct `Exception(…)` computes them, so `Exception()` leaves
            // Kotlin's `null` message and a `null` cause.
            if parent.is_none() && model::external_base(declaration.superclass).is_some() {
                let Some(operands) = body.throwable_operands(
                    declaration.superclass,
                    &declaration.fq_name(),
                    &declaration.super_args,
                    Some(&declaration.super_ctor_params),
                )?
                else {
                    return Ok(());
                };
                if body.terminated {
                    return Ok(());
                }
                // `Throwable(cause)` renders its message from the cause, and that rendering is the
                // runtime's. Asking the runtime for a throwable only to copy two fields out of it
                // would allocate one to throw away, so the entry point answering the pair is asked
                // for the MESSAGE and the cause is stored beside it.
                let (message, cause) = match operands {
                    ThrowableOperands::Message(message) => {
                        (message, body.builder.ins().iconst(types::I64, 0))
                    }
                    ThrowableOperands::MessageAndCause { message, cause } => (message, cause),
                    ThrowableOperands::Cause(cause) => {
                        let rendered = body.runtime_call(
                            "kt_throwable_render_message",
                            &[any()],
                            any(),
                            &[cause],
                        )?;
                        if body.terminated {
                            return Ok(());
                        }
                        let Some(rendered) = rendered else {
                            return Ok(());
                        };
                        (rendered, cause)
                    }
                };
                // BOTH are written, the `null` cause included: an unwritten field is whatever the
                // allocation left there, and the collector traces this one.
                body.builder.ins().store(
                    trusted(),
                    message,
                    this,
                    model::EXTERNAL_BASE_FIELD_OFFSET as i32,
                );
                body.builder.ins().store(
                    trusted(),
                    cause,
                    this,
                    model::THROWABLE_CAUSE_OFFSET as i32,
                );
            }
            if !declaration.explicit_param_stores && !on_its_value {
                let mut next_field = 0;
                for (index, argument) in declaration.ctor_args.iter().enumerate() {
                    if !argument.is_field {
                        continue;
                    }
                    let field = argument.field_index.unwrap_or(next_field);
                    next_field = field + 1;
                    let field_type =
                        model::field_storage_ty(body.file.values, body.file.ir, class, field)?;
                    let argument_type = captures::constructor_argument_physical_ty(
                        body.file.ir,
                        class,
                        index,
                        argument.ty,
                    );
                    let Some(value) = body.convert(
                        params[index + 1],
                        Some(super::parameter_slot(argument_type)),
                        field_type,
                    )?
                    else {
                        return Err("a `Unit` field".into());
                    };
                    let offset = layout.fields[field as usize].offset as i32;
                    body.builder.ins().store(trusted(), value, this, offset);
                }
            }
            if let Some(init) = declaration.init_body {
                body.statement(init)?;
            }
            Ok(())
        })
    }

    /// An `object` declaration: one lazily constructed instance in a static slot that is a
    /// registered collector root, so whatever the singleton references stays alive through every
    /// collection. The slot is assigned before the constructor runs, so the root exists before
    /// anything the constructor allocates.
    fn define_singleton_getter(&mut self, class: ClassId) -> Result<(), Unsupported> {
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
            .and_then(|&initializer| self.functions[initializer as usize]);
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
            let own_failure_state =
                owner.is_none_or(|class| body.class_initialization_failure_flag(class).is_none());
            let state = body
                .builder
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
            body.builder
                .ins()
                .brif(can_construct, construct, &[], done, &[]);

            body.continue_in(construct);
            // An owner initializer can reach this getter before the slot is published.
            // Its recursive read sees the same slot while the outer activation proceeds.
            if let Some(owner) = activate_owner {
                let activating = body.builder.ins().iconst(types::I8, ACTIVATING);
                body.builder
                    .ins()
                    .store(trusted(), activating, slot_address, ACTIVITY_BYTE);
                let clear = |body: &mut BodyLowering<'_, '_, '_>| -> Result<(), Unsupported> {
                    let zero = body.builder.ins().iconst(types::I8, 0);
                    body.builder
                        .ins()
                        .store(trusted(), zero, slot_address, ACTIVITY_BYTE);
                    Ok(())
                };
                body.undone_on_failure(
                    &mut |body| body.activate_class(owner, |triggers| &triggers.before_companion),
                    &mut |body| {
                        clear(body)?;
                        body.record_class_initialization_failure(owner)
                    },
                )?;
                clear(body)?;
            }
            if !per_thread {
                body.runtime_call("kt_gc_add_global_root", &[any()], Ty::Unit, &[slot_address])?;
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
                        body.builder
                            .ins()
                            .store(trusted(), failed, slot_address, ACTIVITY_BYTE);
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
            body.builder.ins().jump(done, &[]);

            body.continue_in(done);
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

impl<'a, 'b, 'c> BodyLowering<'a, 'b, 'c> {
    /// A fresh, zeroed instance of the class `descriptor` describes.
    pub(super) fn allocate(&mut self, descriptor: DataId, size: u32) -> Result<Value, Unsupported> {
        let descriptor = self.data_address(descriptor);
        let size = self.builder.ins().iconst(types::I32, i64::from(size));
        let object = self.runtime_call(
            "kt_gc_allocate",
            &[any(), Ty::Int],
            any(),
            &[descriptor, size],
        )?;
        Ok(object.expect("`kt_gc_allocate` returns the object"))
    }

    pub(super) fn field_read(
        &mut self,
        receiver: u32,
        class: ClassId,
        index: u32,
    ) -> Result<Option<Value>, Unsupported> {
        // A value class's own property, read off an occurrence carried as the value, IS that
        // value: there is no object to load it from, and none is needed.
        let classifier = self.file.ir.classes[class as usize].fq_name;
        if self.unboxed_value_receiver(receiver, classifier)
            && model::value_field(self.file.ir, class)? == index
        {
            let Some(value) = self.coerce(receiver, Ty::obj_name(classifier))? else {
                return Ok(None);
            };
            // The value is held at the declared underlying type; the node reads the field at the
            // type the IR gives it, which a generic value class spells as its type parameter.
            let stored = model::field_storage_ty(self.file.values, self.file.ir, class, index)?;
            let field = captures::physical_ty(
                self.file.ir,
                class,
                index,
                self.file.ir.classes[class as usize].fields[index as usize].ty,
            );
            return self.convert(value, Some(stored), field);
        }
        let ty = captures::physical_ty(
            self.file.ir,
            class,
            index,
            self.file.ir.classes[class as usize].fields[index as usize].ty,
        );
        // An unsigned array's one value is the signed array its runtime view retains, which the
        // view holds apart from the layout this class declares for it.
        if self.unsigned_array_carrier(classifier).is_some()
            && model::value_field(self.file.ir, class)? == index
        {
            return self.unsigned_storage_read(receiver, ty);
        }
        if let Some(value) = self.frame_field_read(receiver, class, index, ty)? {
            return Ok(value);
        }
        let Some(object) = self.receiver(receiver)? else {
            return Ok(None);
        };
        self.load_field(object, class, index, ty)
    }

    /// Whether `receiver` is the unboxed occurrence of the selected value class.
    ///
    /// Common IR keeps both facts needed here: the node shape gives the physical carrier and the
    /// checked logical type says whose carrier it is. A constructor is the deliberate exception:
    /// its `this` is a box being filled and `object_type` records that slot as physical `Any`, so
    /// it must continue through object storage even when the checked expression names the class.
    fn unboxed_value_receiver(&self, receiver: u32, classifier: TypeName) -> bool {
        if !self.file.values.is_value_class(classifier) {
            return false;
        }
        if self.physical_type(receiver) == Some(any()) {
            return false;
        }
        self.checked_type(receiver)
            .and_then(|ty| self.file.values.unboxed(ty))
            == Some(classifier)
    }

    /// Load a field, with the throw-if-null a `lateinit` one carries.
    ///
    /// Every path that reads a field goes through here, and there are three: the `GetField` node,
    /// the property read that finds storage rather than a getter, and the `super` read that does.
    /// The guard being on the LOAD rather than on the node is what makes that true — a `lateinit`
    /// property read from outside its class reaches the second of those, and reading it before
    /// anything assigned it answered null quietly until it did.
    pub(super) fn load_field(
        &mut self,
        object: Value,
        class: ClassId,
        index: u32,
        ty: Ty,
    ) -> Result<Option<Value>, Unsupported> {
        let offset = self.file.model.layout(class).fields[index as usize].offset as i32;
        let stored = model::field_storage_ty(self.file.values, self.file.ir, class, index)?;
        let clif = self
            .carrier(stored)
            .clif()
            .expect("fields are never `Unit`");
        let value = if self.file.ir.classes[class as usize].fields[index as usize].is_atomic() {
            let address = self.builder.ins().iadd_imm_s(object, i64::from(offset));
            self.builder.ins().atomic_load(clif, trusted(), address)
        } else {
            self.builder.ins().load(clif, trusted(), object, offset)
        };
        self.field_value(value, class, index, ty)
    }

    /// A field's stored `value` read at `ty`, with the throw-if-null a `lateinit` one carries.
    pub(super) fn field_value(
        &mut self,
        value: Value,
        class: ClassId,
        index: u32,
        ty: Ty,
    ) -> Result<Option<Value>, Unsupported> {
        let stored = model::field_storage_ty(self.file.values, self.file.ir, class, index)?;
        let field = &self.file.ir.classes[class as usize].fields[index as usize];
        if field.is_lateinit() {
            let name = field.name.clone();
            self.lateinit_guard(value, &name)?;
        }
        if stored == ty {
            return Ok(Some(value));
        }
        self.convert(value, Some(stored), ty)
    }

    /// The RAW value of a `lateinit` field, behind `::prop.isInitialized`.
    ///
    /// The one read of such a field that must NOT carry the throw-if-null guard: the guard answers
    /// this question by throwing, and the caller answers it with a comparison instead. Null IS the
    /// evidence — that is why `lateinit` is only allowed on a type with a null to be distinguished
    /// by. The comparison is NOT built here: common lowering wraps this node in the ordinary
    /// null-comparison node, so this answers the field and building a `Boolean` here would be
    /// compared against null a second time.
    pub(super) fn lateinit_initialized(
        &mut self,
        receiver: u32,
        class: ClassId,
        index: u32,
    ) -> Result<Option<Value>, Unsupported> {
        let Some(object) = self.receiver(receiver)? else {
            return Ok(None);
        };
        if self.terminated {
            return Ok(None);
        }
        let offset = self.file.model.layout(class).fields[index as usize].offset as i32;
        let ty = model::field_storage_ty(self.file.values, self.file.ir, class, index)?;
        let clif = self.carrier(ty).clif().expect("fields are never `Unit`");
        // The RAW load, not `load_field`: that one carries the guard this is asking about.
        Ok(Some(self.builder.ins().load(
            clif,
            trusted(),
            object,
            offset,
        )))
    }

    /// A `lateinit` read whose storage is not an instance field — a local slot or a top-level
    /// property — where common lowering names the guard as its own node instead of leaving it to
    /// be inferred from the field. The guard is the field read's, because it is the same guard:
    /// null is the evidence either way.
    pub(super) fn lateinit_check(
        &mut self,
        operand: u32,
        name: &str,
    ) -> Result<Option<Value>, Unsupported> {
        let value = self.expression(operand)?;
        if self.terminated {
            return Ok(None);
        }
        let Some(value) = value else {
            return Err("a `lateinit` read of a `Unit` value".into());
        };
        self.lateinit_guard(value, name)?;
        Ok(Some(value))
    }

    /// The throw-if-null every read of a `lateinit` property carries.
    ///
    /// Kotlin puts the guard at the READ rather than tracking initialization, because the field
    /// being null IS the evidence — and it is why `lateinit` is only allowed on a type that has a
    /// null to be distinguishable by. `LateinitInitialized` is the one read that must NOT carry
    /// it: `::prop.isInitialized` asks the question this guard answers by throwing.
    pub(super) fn lateinit_guard(&mut self, value: Value, name: &str) -> Result<(), Unsupported> {
        let initialized = self.builder.create_block();
        let missing = self.builder.create_block();
        self.builder
            .ins()
            .brif(value, initialized, &[], missing, &[]);

        self.builder.switch_to_block(missing);
        self.builder.seal_block(missing);
        let name = self.string_literal(name.as_bytes())?;
        self.runtime_call("kt_uninitialized_property", &[any()], Ty::Unit, &[name])?;
        // The call's own check sees the exception this just raised and leaves; the jump is the
        // terminator that block still needs, and nothing reaches it.
        if !self.terminated {
            self.builder.ins().jump(initialized, &[]);
        }

        self.continue_in(initialized);
        self.builder.seal_block(initialized);
        Ok(())
    }

    pub(super) fn field_write(
        &mut self,
        receiver: u32,
        class: ClassId,
        index: u32,
        value: u32,
    ) -> Result<(), Unsupported> {
        // A constructor running on the value it constructs keeps the argument as that value: the
        // store of the one stored parameter has no object to go to, and the value is already it.
        let classifier = self.file.ir.classes[class as usize].fq_name;
        if self.unboxed_value_receiver(receiver, classifier)
            && model::value_field(self.file.ir, class)? == index
        {
            let ty = model::field_storage_ty(self.file.values, self.file.ir, class, index)?;
            self.coerce(value, ty)?;
            return Ok(());
        }
        let Some(object) = self.receiver(receiver)? else {
            return Ok(());
        };
        let ty = model::field_storage_ty(self.file.values, self.file.ir, class, index)?;
        let offset = self.file.model.layout(class).fields[index as usize].offset as i32;
        let value = self.coerce(value, ty)?;
        if self.terminated {
            return Ok(());
        }
        let Some(value) = value else {
            return Err("a `Unit` value stored to a field".into());
        };
        if self.file.ir.classes[class as usize].fields[index as usize].is_atomic() {
            let address = self.builder.ins().iadd_imm_s(object, i64::from(offset));
            self.builder.ins().atomic_store(trusted(), value, address);
        } else {
            self.builder.ins().store(trusted(), value, object, offset);
        }
        Ok(())
    }

    pub(super) fn construction(
        &mut self,
        site: u32,
        internal: TypeName,
        args: &[u32],
        constructor: ConstructorParams<'_>,
        defaulted: Option<&[u32]>,
        placement: super::frame_objects::Placement,
    ) -> Result<Option<Value>, Unsupported> {
        let ConstructorParams { selected, declared } = constructor;
        // A class another file declares is constructed through the entry its declaring file
        // realizes for the selected constructor (see `krusty::backend::instance_links`); its
        // layout and constructor are that file's.
        if self.file.ir.class_id_by_name(internal).is_none() {
            if let Some(constructor) = self.file.ir.module_constructions.selected.get(&site) {
                return self.module_construction(*constructor, internal, args, defaulted.is_some());
            }
        }
        let name = internal.render();
        if defaulted.is_some() {
            // A runtime throwable's declared defaults are the runtime's: it implements the class.
            if let Some(descriptor) =
                super::super::super::intrinsics::throwable_descriptor(internal)
                    .filter(|_| args.is_empty())
            {
                let descriptor = self.file.import_data(descriptor)?;
                let descriptor = self.data_address(descriptor);
                return self.runtime_call(
                    "kt_throwable_new_defaulted",
                    &[any()],
                    any(),
                    &[descriptor],
                );
            }
            // The shared default-argument lowering rewrites every construction with omitted
            // arguments it can realize to construct through its constructor's entry.
            return Err(declined!(
                "a constructor call with omitted arguments (`{name}`)"
            ));
        }
        // An enum constant's `kotlin.Enum` storage, taken before the arguments are lowered: an
        // argument's own construction is not the constant.
        let enum_base = self.enum_base.take();
        // `Any()` is declared in no file and needs none: the root has no state and no constructor,
        // so the whole of constructing one is an object with its type and nothing after the
        // header. `kt_type_any` is the runtime's, the same descriptor every other type points at
        // as its super.
        if super::super::super::intrinsics::is_any(internal) && args.is_empty() {
            let descriptor = self.file.import_data("kt_type_any")?;
            return Ok(Some(self.allocate(descriptor, model::HEADER_SIZE)?));
        }
        if is_runtime_constructed(self.file, internal) {
            return self.runtime_construction(internal, args, selected);
        }
        if let Some(constructed) = self.value_construction(internal, args) {
            return constructed;
        }
        if let Some(constructed) =
            // A construction a phase synthesized from the declaration may record only the
            // declaration's own parameters, which name the constructor it selected.
            self.unsigned_array_carrier_construction(internal, args, selected.or(declared))
        {
            return constructed;
        }
        if let Some(constructed) = self.range_class_construction(internal, args) {
            return constructed;
        }
        let class = self.file.class_of(internal, "construction of")?;
        let declaration = &self.file.ir.classes[class as usize];
        if declaration.is_object {
            return Err(declined!("construction of the object declaration `{name}`"));
        }
        if declaration.is_abstract || declaration.is_sealed {
            return Err(declined!("construction of the abstract class `{name}`"));
        }
        // A recorded selection wins, including a default-argument entry whose list is the
        // constructor's parameters plus mask words. A construction with no selection and no
        // secondary — a KLIB class, whose parameter list is not an identity once a type parameter
        // is carried — runs the primary. A class that declares secondaries and names none is not
        // guessed.
        let ordinal =
            match krusty::backend::selected_constructor(self.file.ir, site, class, selected) {
                Some(ordinal) => ordinal,
                None if declaration.secondary_ctors.is_empty()
                    && self.file.ir.construction_target(site).is_none() =>
                {
                    0
                }
                None => return Err(declined!("a call to an unknown constructor (`{name}`)")),
            };
        let (constructor, params) = match ordinal.checked_sub(1) {
            // The primary's frame reads each parameter's PHYSICAL type, which a captured `var`'s
            // holder differs from.
            None => (
                self.file.classes[class as usize]
                    .constructor
                    .ok_or_else(|| format!("a call to a primary constructor `{name}` lacks"))?,
                constructor_parameters(self.file.ir, class),
            ),
            // A PREFIX is what an inner class's constructors all lead with — the outer instance —
            // and the construction supplies it as an ordinary argument, the same way the
            // primary's is supplied. So the physical list is the prefix and then the
            // declaration's own; the arity check below is what says whether the call really
            // carries one.
            Some(index) => (
                self.file.classes[class as usize].secondaries[index as usize],
                secondary_constructor_parameters(self.file.ir, class, index as usize),
            ),
        };
        if args.len() != params.len() {
            return Err(declined!(
                "a constructor call with omitted arguments (`{name}`)"
            ));
        }
        let descriptor = self.file.classes[class as usize].descriptor;
        let size = self.file.model.layout(class).instance_size;

        // What the construction initializes before the arguments, which does not allocate this
        // instance. Arguments still run before the allocation: an argument that allocates cannot
        // then leave a half-built object for the collector to find with a stale field.
        self.activate_class(class, |triggers| &triggers.before_arguments)?;
        if self.terminated {
            return Ok(None);
        }
        let mut arguments = self.arguments(args, &params)?;
        if self.terminated {
            return Ok(None);
        }
        // A value class constructs on its value: the constructor runs on the argument, which is
        // the instance, so nothing is allocated and nothing is read back.
        if ordinal == 0 && enum_base.is_none() && self.file.constructs_on_its_value(class) {
            let field_type = model::field_storage_ty(self.file.values, self.file.ir, class, 0)?;
            let [argument] = arguments[..] else {
                return Err(declined!("a value class construction of `{name}`"));
            };
            let Some(value) = self.convert(argument, Some(params[0]), field_type)? else {
                return Err("a `Unit` value class argument".into());
            };
            let func_ref = self.func_ref(constructor);
            self.emit_call(func_ref, &[value, argument])?;
            return Ok(Some(value));
        }
        // A value class whose constructor only stores its argument is that argument: there is no
        // object to build and read back.
        if ordinal == 0
            && enum_base.is_none()
            && self.file.ir.value_constructor_only_stores(class)
            && self
                .file
                .values
                .is_value_class(self.file.ir.classes[class as usize].fq_name)
        {
            let field_type = model::field_storage_ty(self.file.values, self.file.ir, class, 0)?;
            let [argument] = arguments[..] else {
                return Err(declined!("a value class construction of `{name}`"));
            };
            return self.convert(argument, Some(params[0]), field_type);
        }
        let object = match (&enum_base, placement) {
            // A constant published before its construction is constructed in place.
            (
                Some(super::enums::EnumBase {
                    published: Some(slot),
                    ..
                }),
                _,
            ) => self.published_enum_constant(*slot)?,
            (_, super::frame_objects::Placement::Heap) => self.allocate(descriptor, size)?,
            (_, super::frame_objects::Placement::Frame { local }) => {
                return self.frame_object(class, local, &arguments, &params);
            }
        };
        self.store_enum_base(enum_base, object)?;
        arguments.insert(0, object);
        let func_ref = self.func_ref(constructor);
        self.emit_call(func_ref, &arguments)?;
        self.constructed(object, class)
    }

    pub(super) fn method_call(
        &mut self,
        class: ClassId,
        index: u32,
        receiver: u32,
        args: &[Option<u32>],
    ) -> Result<Option<Value>, Unsupported> {
        let fid = self.file.ir.classes[class as usize].methods[index as usize];
        let function = &self.file.ir.functions[fid as usize];
        let arguments: Option<Vec<u32>> = args.iter().copied().collect();
        let Some(arguments) = arguments else {
            // The shared default-argument lowering rewrites every member call with omitted
            // arguments it can realize to call the member's entry.
            return Err(declined!(
                "a call of `{}` with omitted arguments",
                function.name
            ));
        };
        if function.dispatch_receiver.is_none() {
            return Err(declined!("a class-static call (`{}`)", function.name));
        }
        // A value class is final and its receiver may be a runtime view that carries no table of
        // the class: its members are called directly, never through a table.
        if self.file.ir.classes[class as usize].is_value {
            return self.value_method_call(class, fid, receiver, &arguments);
        }
        if let Some(realized) =
            self.class_or_runtime_member(class, class, fid, receiver, &arguments)
        {
            return realized;
        }
        // A private interface member reaches no implementor's table: it is the member itself
        // that runs.
        if self.file.model.is_direct(fid)
            || (self.file.ir.classes[class as usize].is_interface
                && self.file.ir.method_visibility(fid) == krusty::types::Visibility::Private)
        {
            return self.direct_method_call(fid, receiver, &arguments);
        }
        let key = model::function_key(self.file.ir, class, fid);
        let Some(slot) = self.file.dispatch_of(class, &key) else {
            return Err(declined!(
                "a method with no dispatch slot (`{}`)",
                function.name
            ));
        };
        let params = super::super::super::captures::carried_parameters(self.file.ir, fid);
        let ret = function.ret;
        let Some(object) = self.receiver(receiver)? else {
            return Ok(None);
        };
        let arguments = self.arguments(&arguments, &params)?;
        if self.terminated {
            return Ok(None);
        }
        self.dispatch_through(object, slot, &params, ret, &arguments)
    }

    /// A call of a member of a value class: the member takes the VALUE as its receiver, and the
    /// receiver operand, a reference, is the class's box, whose value is read back out of it.
    fn value_method_call(
        &mut self,
        class: ClassId,
        fid: FunId,
        receiver: u32,
        args: &[u32],
    ) -> Result<Option<Value>, Unsupported> {
        let Some(id) = self.file.functions[fid as usize] else {
            return Err(declined!(
                "a direct call of the abstract method `{}`",
                self.file.ir.functions[fid as usize].name
            ));
        };
        let params = super::super::super::captures::carried_parameters(self.file.ir, fid);
        let classifier = self.file.ir.classes[class as usize].fq_name;
        // A receiver already carried as the class's value is the value itself: boxing it to read
        // the value back out of the box would allocate for nothing.
        let value = if matches!(
            self.physical_type(receiver).map(|ty| self.carrier(ty)),
            Some(Carrier::Scalar(_, _))
        ) && self.physical_type(receiver) == Some(Ty::obj_name(classifier))
        {
            let Some(value) = self.expression(receiver)? else {
                return Ok(None);
            };
            value
        } else {
            let Some(object) = self.receiver(receiver)? else {
                return Ok(None);
            };
            self.unbox_value(object, classifier)?
        };
        let mut arguments = vec![value];
        arguments.extend(self.arguments(args, &params)?);
        if self.terminated {
            return Ok(None);
        }
        let func_ref = self.func_ref(id);
        let call = self.emit_call(func_ref, &arguments)?;
        Ok(self.builder.inst_results(call).first().copied())
    }

    /// A call of a method its class's table does not dispatch: a member of a dependency class
    /// that no subclass can override, such as its constructor initializer or a final member.
    pub(super) fn direct_method_call(
        &mut self,
        fid: FunId,
        receiver: u32,
        args: &[u32],
    ) -> Result<Option<Value>, Unsupported> {
        let Some(id) = self.file.functions[fid as usize] else {
            return Err(declined!(
                "a direct call of the abstract method `{}`",
                self.file.ir.functions[fid as usize].name
            ));
        };
        let params = super::super::super::captures::carried_parameters(self.file.ir, fid);
        let Some(object) = self.receiver(receiver)? else {
            return Ok(None);
        };
        let mut arguments = vec![object];
        arguments.extend(self.arguments(args, &params)?);
        if self.terminated {
            return Ok(None);
        }
        let func_ref = self.func_ref(id);
        let call = self.emit_call(func_ref, &arguments)?;
        Ok(self.builder.inst_results(call).first().copied())
    }

    /// The member or top-level realization a checked property operation names.
    /// Follow one enclosing-instance edge: `this@Outer` from inside an `inner` class.
    ///
    /// An `inner` class carries its outer instance in a field, written before the superclass
    /// constructor runs — the same store the JVM spells `this$0`. Which field it is, the IR says:
    /// the pre-super store from the constructor's leading prefix parameter is that field, and the
    /// node is one EDGE, so a nested `inner` class follows one node per level rather than needing a
    /// path here.
    pub(super) fn enclosing_instance(
        &mut self,
        receiver: u32,
        inner: TypeName,
    ) -> Result<Option<Value>, Unsupported> {
        let (class, field) = self.enclosing_field(inner)?;
        // At the field's own type: the outer instance of a value class's `inner` class is that
        // class's value, not an object.
        let ty = self.file.ir.classes[class as usize].fields[field as usize].ty;
        let Some(object) = self.receiver(receiver)? else {
            return Ok(None);
        };
        self.null_check(object)?;
        self.load_field(object, class, field, ty)
    }

    /// The class an enclosing-instance edge leaves and the field holding its outer instance.
    pub(super) fn enclosing_field(&self, inner: TypeName) -> Result<(ClassId, u32), Unsupported> {
        let class = self.file.class_of(inner, "the enclosing instance of")?;
        let declaration = &self.file.ir.classes[class as usize];
        let Some(&(_, field)) = declaration
            .pre_super_param_fields
            .iter()
            .find(|(parameter, _)| *parameter == 0)
        else {
            return Err(declined!(
                "an enclosing instance with no stored field (`{}`)",
                declaration.fq_name()
            ));
        };
        Ok((class, field))
    }

    pub(super) fn checked_property(
        &self,
        target: &krusty::fir::PropertyId,
    ) -> Result<CheckedProperty, Unsupported> {
        self.checked_property_layout(self.file.ir.local_property_layouts.get(target))
    }

    fn checked_property_layout(
        &self,
        layout: Option<&krusty::ir::IrLocalPropertyLayout>,
    ) -> Result<CheckedProperty, Unsupported> {
        match layout {
            Some(krusty::ir::IrLocalPropertyLayout::Member {
                class, property, ..
            }) => Ok(CheckedProperty::Member(*class, *property as usize)),
            Some(
                krusty::ir::IrLocalPropertyLayout::TopLevelStorage { .. }
                | krusty::ir::IrLocalPropertyLayout::TopLevelAccessor { .. },
            ) => Ok(CheckedProperty::TopLevel),
            Some(krusty::ir::IrLocalPropertyLayout::MemberExtension { .. }) => {
                Err("a member-extension property reached ordinary member storage".into())
            }
            None => Err("a property with no recorded realization".into()),
        }
    }

    /// [`Self::value_property_read_of`], with the type the produced value is carried at.
    pub(super) fn value_property_read_typed(
        &mut self,
        class: ClassId,
        index: usize,
        value: Value,
    ) -> Result<Option<(Value, Ty)>, Unsupported> {
        let property = self.file.ir.classes[class as usize].properties[index].clone();
        if let Some(getter) = property.getter {
            let id = self.file.functions[getter as usize].expect("a getter has a body");
            let produced = self.file.ir.functions[getter as usize].ret;
            let func_ref = self.func_ref(id);
            let call = self.emit_call(func_ref, &[value])?;
            return Ok(self
                .builder
                .inst_results(call)
                .first()
                .map(|value| (*value, produced)));
        }
        let Some(field) = property.backing_field else {
            return Err(declined!(
                "a value-class property with neither storage nor a getter (`{}`)",
                property.name
            ));
        };
        if model::value_field(self.file.ir, class)? != field {
            return Err(declined!(
                "a value-class property backed by a non-value field (`{}`)",
                property.name
            ));
        }
        let stored = model::field_storage_ty(self.file.values, self.file.ir, class, field)?;
        Ok(self
            .convert(value, Some(stored), property.ty)?
            .map(|value| (value, property.ty)))
    }

    /// Write a property of a value class through its declared setter. The receiver is the carrier,
    /// which that setter takes directly exactly as the getter does; a value class has no dispatch
    /// slot or object header to write through.
    pub(super) fn value_property_write_of(
        &mut self,
        class: ClassId,
        index: usize,
        carrier: Value,
        value: Value,
    ) -> Result<(), Unsupported> {
        let property = self.file.ir.classes[class as usize].properties[index].clone();
        let Some(setter) = property.setter else {
            return Err(declined!(
                "a value-class property written without a setter (`{}`)",
                property.name
            ));
        };
        let id = self.file.functions[setter as usize].expect("a setter has a body");
        let func_ref = self.func_ref(id);
        self.emit_call(func_ref, &[carrier, value])?;
        Ok(())
    }

    /// [`Self::property_read`] with the receiver already evaluated — what a synthesized body has.
    pub(super) fn property_read_of(
        &mut self,
        class: ClassId,
        index: usize,
        object: Value,
    ) -> Result<Option<Value>, Unsupported> {
        Ok(self
            .property_read_typed(class, index, object)?
            .map(|(value, _)| value))
    }

    /// How an access to property `index` of `class` is carried out, through this file's model.
    pub(super) fn member_access(
        &self,
        class: ClassId,
        index: usize,
        role: model::AccessorRole,
    ) -> Option<model::MemberPropertyAccess<model::Dispatch>> {
        model::member_property_access(self.file.ir, class, index, role, |key| {
            self.file.dispatch_of(class, key)
        })
    }

    /// [`Self::property_read_of`], with the type the produced value is carried at: the property's
    /// own type through a dispatch slot, the getter's result, or the backing field's type.
    pub(super) fn property_read_typed(
        &mut self,
        class: ClassId,
        index: usize,
        object: Value,
    ) -> Result<Option<(Value, Ty)>, Unsupported> {
        let property = self.file.ir.classes[class as usize].properties[index].clone();
        let access = self.member_access(class, index, model::AccessorRole::Getter);
        if let Some(model::MemberPropertyAccess::Dispatch(slot)) = access {
            return Ok(self
                .dispatch_through(object, slot, &[], property.ty, &[])?
                .map(|value| (value, property.ty)));
        }
        if let Some(model::MemberPropertyAccess::Accessor(getter)) = access {
            // A value class's getter is its own member and takes the VALUE as `this`; what is in
            // hand here is the object, so the value is read out of it first.
            let classifier = self.file.ir.classes[class as usize].fq_name;
            let this = if self.file.values.is_value_class(classifier) {
                self.unbox_value(object, classifier)?
            } else {
                object
            };
            let id = self.file.functions[getter as usize].expect("a getter has a body");
            let produced = self.file.ir.functions[getter as usize].ret;
            let func_ref = self.func_ref(id);
            let call = self.emit_call(func_ref, &[this])?;
            return Ok(self
                .builder
                .inst_results(call)
                .first()
                .map(|value| (*value, produced)));
        }
        let Some(model::MemberPropertyAccess::Field(field)) = access else {
            return Err(declined!(
                "a property with neither storage nor a getter (`{}`)",
                property.name
            ));
        };
        // The checker lowers a read of an explicit backing field as a field access; a property
        // read that remains is the default getter, which answers the property's public type.
        let ty = match property.storage_ty {
            Some(_) => property.ty,
            None => self.file.ir.classes[class as usize].fields[field as usize].ty,
        };
        Ok(self
            .load_field(object, class, field, ty)?
            .map(|value| (value, ty)))
    }

    /// The carrier a write of one of a class's properties must produce: the property's own type
    /// when a setter or a dispatch slot takes it, and the FIELD's when the store is direct.
    pub(super) fn written_property_ty(
        &mut self,
        class: ClassId,
        index: usize,
    ) -> Result<Ty, Unsupported> {
        let property = &self.file.ir.classes[class as usize].properties[index];
        match self.member_access(class, index, model::AccessorRole::Setter) {
            Some(
                model::MemberPropertyAccess::Dispatch(_) | model::MemberPropertyAccess::Accessor(_),
            ) => Ok(property.ty),
            Some(model::MemberPropertyAccess::Field(field)) => {
                Ok(self.file.ir.classes[class as usize].fields[field as usize].ty)
            }
            None => Err(declined!(
                "a property with neither storage nor a setter (`{}`)",
                property.name
            )),
        }
    }

    /// [`Self::property_write`] with the receiver and the value already evaluated.
    pub(super) fn property_write_of(
        &mut self,
        class: ClassId,
        index: usize,
        object: Value,
        value: Value,
    ) -> Result<(), Unsupported> {
        let property = self.file.ir.classes[class as usize].properties[index].clone();
        let field = match self.member_access(class, index, model::AccessorRole::Setter) {
            Some(model::MemberPropertyAccess::Dispatch(slot)) => {
                self.dispatch_through(object, slot, &[property.ty], Ty::Unit, &[value])?;
                return Ok(());
            }
            Some(model::MemberPropertyAccess::Accessor(setter)) => {
                // As for the getter: a value class's setter takes the VALUE as `this`, and what is
                // in hand here is the object.
                let classifier = self.file.ir.classes[class as usize].fq_name;
                let this = if self.file.values.is_value_class(classifier) {
                    self.unbox_value(object, classifier)?
                } else {
                    object
                };
                let id = self.file.functions[setter as usize].expect("a setter has a body");
                let func_ref = self.func_ref(id);
                self.emit_call(func_ref, &[this, value])?;
                return Ok(());
            }
            Some(model::MemberPropertyAccess::Field(field)) => field,
            None => {
                return Err(declined!(
                    "a property with neither storage nor a setter (`{}`)",
                    property.name
                ))
            }
        };
        let offset = self.file.model.layout(class).fields[field as usize].offset as i32;
        self.builder.ins().store(trusted(), value, object, offset);
        Ok(())
    }

    /// The instance of an `object` declaration.
    pub(super) fn singleton(&mut self, classifier: TypeName) -> Result<Option<Value>, Unsupported> {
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
        if let Some(symbol) = super::super::super::intrinsics::builtin_companion(classifier)
            .or_else(|| super::super::super::intrinsics::runtime_object(classifier))
        {
            return self.runtime_call(symbol, &[], any(), &[]);
        }
        // Another module's object is read through the entry its module exports.
        if !self.file.lays_out_class(classifier) {
            let instance = krusty::backend::instance_links::InstanceEntry::Object(classifier);
            if let Some(symbol) = self.file.dependency_instances.get(&instance) {
                let id = self.file.import(symbol, &[], Ty::obj_name(classifier))?;
                let func_ref = self.func_ref(id);
                let call = self.emit_call(func_ref, &[])?;
                return Ok(Some(self.builder.inst_results(call)[0]));
            }
        }
        let class = self.file.class_of(classifier, "the object")?;
        let Some((_, getter)) = self.file.classes[class as usize].singleton else {
            return Err(declined!(
                "a singleton value of `{}`, which is not an object declaration",
                classifier.render()
            ));
        };
        let func_ref = self.func_ref(getter);
        let call = self.emit_call(func_ref, &[])?;
        Ok(Some(self.builder.inst_results(call)[0]))
    }
}

/// The realization selected for an ordinary checked property operation.
pub(super) enum CheckedProperty {
    Member(ClassId, usize),
    TopLevel,
}

impl BodyLowering<'_, '_, '_> {
    /// Construct a class another file of this module declares, through the entry its declaring
    /// file realizes for the constructor the checker selected: the enclosing instance of an inner
    /// class first, then the declared parameters.
    fn module_construction(
        &mut self,
        constructor: krusty::fir::DeclarationId,
        internal: TypeName,
        args: &[u32],
        defaulted: bool,
    ) -> Result<Option<Value>, Unsupported> {
        let name = internal.render();
        let record = self
            .file
            .ir
            .module_constructions
            .records
            .get(&constructor)
            .ok_or_else(|| {
                format!("internal: a cross-file constructor of `{name}` with no module record")
            })?;
        if record.owner != internal {
            return Err(format!(
                "internal: a construction of `{name}` selected another class's constructor"
            )
            .into());
        }
        if defaulted {
            return Err(
                format!("a cross-file constructor with a default argument (`{name}`)").into(),
            );
        }
        let instance = krusty::backend::instance_links::InstanceEntry::Constructor {
            module: self.file.program_module_name.into(),
            declaration: constructor,
        };
        let Some(symbol) = self.file.dependency_instances.get(&instance) else {
            return Err(format!(
                "a cross-file construction of `{name}` through a constructor its file does not expose"
            )
            .into());
        };
        let parameters: Vec<Ty> = record
            .outer
            .map(Ty::obj_name)
            .into_iter()
            .chain(record.parameters.iter().copied())
            .collect();
        if args.len() != parameters.len() {
            return Err(format!(
                "internal: a construction of `{name}` passes {} arguments to a constructor of {}",
                args.len(),
                parameters.len()
            )
            .into());
        }
        let result = Ty::obj_name(internal);
        let id = self.file.import(symbol, &parameters, result)?;
        let arguments = self.arguments(args, &parameters)?;
        if self.terminated {
            return Ok(None);
        }
        let func_ref = self.func_ref(id);
        let call = self.emit_call(func_ref, &arguments)?;
        if self.terminated {
            return Ok(None);
        }
        Ok(self.builder.inst_results(call).first().copied())
    }
}

/// The constructor parameter types a construction records: those of the selected constructor at
/// the call site and those of the declaration's own constructor. A construction a phase
/// synthesized may record only one of them (`krusty::ir::IrExpr::New`).
#[derive(Clone, Copy)]
pub(super) struct ConstructorParams<'a> {
    pub(super) selected: Option<&'a [Ty]>,
    pub(super) declared: Option<&'a [Ty]>,
}
