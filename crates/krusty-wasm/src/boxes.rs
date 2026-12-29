//! Boxes: a scalar value carried where a reference is expected.
//!
//! A value this backend carries as a scalar (a primitive, or an unsigned number, a value class
//! carried as its underlying bits) is an object wherever it is read as `Any`, as a nullable
//! value, as a type parameter's value or through a supertype that is a class (`Number`,
//! `Comparable`), as it is on every Kotlin target. Each such classifier has one box type: a
//! struct of the dispatch table every object starts with, then the value itself. Its table holds
//! that type's own `equals` and `hashCode`, which is what kotlinc's output observes, and
//! `toString`, which prints the value as the scalar's own `toString()` does. A box type and its
//! table are declared the first time a file boxes a value of that classifier. A box also implements the members of the
//! library classifiers above its classifier that a call goes through (`Number.toLong`, see
//! `super::builtin_members`).
//!
//! The box type is keyed by the classifier's identity, never by the carrier: a `Long` box never
//! equals an `Int` box holding the same number, a `UInt` box never equals an `Int` box holding the
//! same bits, and unboxing casts to exactly the type the frontend checked the value is.

use krusty::fx_hash::HashMap;
use krusty::types::{Ty, TyKind, TypeName};

use super::encode::{
    BlockType, Code, CompositeType, FieldType, Function, HeapType, Module, StorageType, SubType,
    ValType,
};
use super::interface_dispatch::ClassRef;
use super::objects::immutable;
use super::runtime::{Runtime, AND32, EQ32, EQ64, LT_U32, LT_U64, OR32, SUB32, SUB64, WRAP_I64};

/// A scalar type's box struct and the global holding its dispatch table.
#[derive(Clone, Copy)]
pub(super) struct BoxForm {
    pub(super) structure: u32,
    pub(super) table: u32,
    /// The boxed type, and the class its box is in the program's dispatch.
    pub(super) boxed: Ty,
    pub(super) class: ClassRef,
    /// The globals holding the only two `Boolean` boxes, `false` then `true`: the JVM's
    /// `Boolean.valueOf` answers one instance per value, which `===` observes.
    pub(super) booleans: Option<[u32; 2]>,
    /// A module-local boxing function shared by all uses of a cached scalar type.
    cached_box: Option<u32>,
}

/// The program-owned operations a generated bridge needs from a box, without retaining the
/// provider's semantic type or dispatch-class identity.
#[derive(Clone, Copy, Debug)]
pub(super) struct BoxAdapter {
    structure: u32,
    table: u32,
    booleans: Option<[u32; 2]>,
    cached_box: Option<u32>,
}

/// The value field of a box struct, after the dispatch table.
const BOX_VALUE_FIELD: u32 = 1;

impl BoxForm {
    /// Freeze only the module-owned pieces needed to emit a later physical adapter.
    pub(super) fn adapter(&self) -> BoxAdapter {
        BoxAdapter {
            structure: self.structure,
            table: self.table,
            booleans: self.booleans,
            cached_box: self.cached_box,
        }
    }

    /// Whether boxing needs a scratch local to allocate the object directly.
    pub(super) fn needs_scratch(&self) -> bool {
        self.adapter().needs_scratch()
    }

    /// Replace the value on the stack with its box, through `scratch` when needed.
    pub(super) fn emit_box(&self, code: &mut Code, scratch: Option<u32>) {
        self.adapter().emit_box(code, scratch);
    }

    /// The struct type of this box.
    pub(super) fn structure(&self) -> u32 {
        self.structure
    }

    /// Replace the reference on the stack with its value.
    pub(super) fn emit_unbox(&self, code: &mut Code) {
        self.adapter().emit_unbox(code);
    }
}

impl BoxAdapter {
    /// Whether boxing needs a scratch local to allocate the object directly.
    pub(super) fn needs_scratch(self) -> bool {
        self.booleans.is_none() && self.cached_box.is_none()
    }

    /// Replace the value on the stack with its box, through `scratch` when
    /// [`Self::needs_scratch`].
    pub(super) fn emit_box(self, code: &mut Code, scratch: Option<u32>) {
        if let Some([no, yes]) = self.booleans {
            code.if_(BlockType::Value(super::objects::REFERENCE))
                .global_get(yes)
                .else_()
                .global_get(no)
                .end();
            return;
        }
        if let Some(function) = self.cached_box {
            code.call(function);
            return;
        }
        let scratch = scratch.expect("a box built through a scratch local");
        code.local_set(scratch)
            .global_get(self.table)
            .local_get(scratch)
            .struct_new(self.structure);
    }

    /// Replace the reference on the stack with whether it is this box. A `null` is not.
    pub(super) fn emit_is_box(self, code: &mut Code) {
        code.ref_test(false, HeapType::Concrete(self.structure));
    }

    /// Replace the reference on the stack, which the frontend checked is this box, with its value.
    pub(super) fn emit_unbox(self, code: &mut Code) {
        code.ref_cast(false, HeapType::Concrete(self.structure))
            .struct_get(self.structure, BOX_VALUE_FIELD);
    }
}

/// The scalar class a type-parameter-typed `ty` is bounded by, among the complete bounds its
/// declaration was written with (following a bound that is itself a type parameter). A value of
/// such a type is read at that scalar, so it is not an ordinary erased reference.
pub(super) fn scalar_class_bound(ir: &krusty::ir::IrFile, ty: Ty) -> Option<Ty> {
    let mut pending = vec![ty.non_null()];
    let mut seen = Vec::new();
    while let Some(current) = pending.pop() {
        let TyKind::TyParam(name, _) = current.kind() else {
            continue;
        };
        if seen.contains(&name) {
            continue;
        }
        seen.push(name);
        let Some(declaration) = ir.type_parameter_declaration(name) else {
            continue;
        };
        for &(bound, _) in declaration.bounds {
            if is_boxed_scalar(bound.non_null()) {
                return Some(bound.non_null());
            }
            pending.push(bound.non_null());
        }
    }
    None
}

/// Whether `ty` is a scalar this backend boxes, whose box answers every member of `kotlin.Any`.
pub(super) fn is_boxed_scalar(ty: Ty) -> bool {
    matches!(
        ty.kind(),
        TyKind::BOOLEAN
            | TyKind::BYTE
            | TyKind::SHORT
            | TyKind::CHAR
            | TyKind::INT
            | TyKind::LONG
            | TyKind::FLOAT
            | TyKind::DOUBLE
            | TyKind::UBYTE
            | TyKind::USHORT
            | TyKind::UINT
            | TyKind::ULONG
    )
}

/// The box types this module has declared.
#[derive(Default)]
pub(super) struct Boxes {
    /// By the boxed classifier's identity.
    forms: HashMap<TypeName, BoxForm>,
    /// The global holding `kotlin.Unit`, once something reads it as a reference, and the struct
    /// type that global's one instance has.
    unit: Option<(u32, u32)>,
}

impl Runtime {
    /// The box of `ty`'s values, which are carried as `value`, declared on first use; `None` for a
    /// type that names no classifier or has no scalar hash, which is not boxed here. Declaring one
    /// declines when a library class member called on such values has an implementation for the
    /// classifier this generator cannot write.
    pub(super) fn box_form(
        &mut self,
        module: &mut Module,
        ty: Ty,
        value: ValType,
    ) -> Result<Option<BoxForm>, String> {
        let Some(identity) = ty.obj_internal() else {
            return Ok(None);
        };
        if let Some(form) = self.boxes.forms.get(&identity) {
            return Ok(Some(*form));
        }
        if !self.hashing.emit_scalar_hash(&mut Code::default(), ty) {
            return Ok(None);
        }
        let Some(printer) = self.scalar_printer(module, ty) else {
            return Ok(None);
        };
        let objects = &self.objects;
        let structure = module.subtype(SubType {
            composite: CompositeType::Struct(vec![
                immutable(ValType::reference(objects.any_table)),
                immutable(value),
            ]),
            supertype: Some(objects.object),
            open: false,
        });
        let [equals_ty, hash_code_ty, to_string_ty] = objects.any_slot_types;
        let equals = define(module, equals_ty, equals(value, structure));
        let hash_code = define(module, hash_code_ty, self.hash_code(ty, structure));
        let to_string = define(
            module,
            to_string_ty,
            boxed_to_string(ty, structure, printer),
        );
        let objects = &mut self.objects;
        let (class, itable) = objects
            .interfaces
            .class(module, objects.itable, vec![structure]);
        let info = objects.type_infos.global(module, identity);
        let mut init = Code::default();
        for function in [equals, hash_code, to_string] {
            module.reference_function(function);
            init.ref_func(function);
        }
        init.global_get(itable);
        objects.push_type_info(&mut init, Some(info));
        init.struct_new(objects.any_table);
        let table = module.constant_global(ValType::reference(objects.any_table), init);
        let booleans = (ty == Ty::Boolean).then(|| {
            [0, 1].map(|value| {
                let mut init = Code::default();
                init.global_get(table)
                    .i32_const(value)
                    .struct_new(structure);
                module.constant_global(ValType::reference(structure), init)
            })
        });
        let cached_box = if self.library().reuses_small_integer_boxes {
            match ty {
                Ty::Byte | Ty::Short | Ty::Int | Ty::Long => {
                    Some(small_box_cache(module, structure, table, value, -128, 256))
                }
                Ty::Char => Some(small_box_cache(module, structure, table, value, 0, 128)),
                _ => None,
            }
        } else {
            None
        };
        let form = BoxForm {
            structure,
            table,
            boxed: ty,
            class,
            booleans,
            cached_box,
        };
        self.boxes.forms.insert(identity, form);
        self.box_instances(form);
        self.implement_box_members(module, form)?;
        Ok(Some(form))
    }
}

/// Box an integer through a cache allocated on its first in-range use. Each cache owns the
/// instances of one classifier, so equal payloads in different scalar types keep separate boxes.
fn small_box_cache(
    module: &mut Module,
    structure: u32,
    table: u32,
    carrier: ValType,
    minimum: i32,
    length: i32,
) -> u32 {
    let result = ValType::reference(structure);
    let slot = ValType::Ref {
        nullable: true,
        heap: HeapType::Concrete(structure),
    };
    let storage = module.ty(CompositeType::Array(FieldType {
        storage: StorageType::Val(slot),
        mutable: true,
    }));
    let cache = module.global(ValType::Ref {
        nullable: true,
        heap: HeapType::Concrete(storage),
    });
    let signature = module.func_type(vec![carrier], vec![result]);
    let mut code = Code::default();
    let index = 1;
    let boxed = 2;

    // Checking the biased index as unsigned also rejects values below the lower bound.
    code.local_get(0);
    if carrier == ValType::I64 {
        code.i64_const(i64::from(minimum))
            .op(SUB64)
            .local_tee(index)
            .i64_const(i64::from(length))
            .op(LT_U64);
    } else {
        code.i32_const(minimum)
            .op(SUB32)
            .local_tee(index)
            .i32_const(length)
            .op(LT_U32);
    }
    let push_index = |code: &mut Code| {
        code.local_get(index);
        if carrier == ValType::I64 {
            code.op(WRAP_I64);
        }
    };
    code.if_(BlockType::Value(result))
        .global_get(cache)
        .ref_is_null()
        .if_(BlockType::Empty)
        .i32_const(length)
        .array_new_default(storage)
        .global_set(cache)
        .end()
        .global_get(cache);
    push_index(&mut code);
    code.array_get(storage)
        .local_tee(boxed)
        .ref_is_null()
        .if_(BlockType::Empty)
        .global_get(table)
        .local_get(0)
        .struct_new(structure)
        .local_set(boxed)
        .global_get(cache);
    push_index(&mut code);
    code.local_get(boxed)
        .array_set(storage)
        .end()
        .local_get(boxed)
        .ref_as_non_null()
        .else_()
        .global_get(table)
        .local_get(0)
        .struct_new(structure)
        .end();
    define(module, signature, (vec![carrier, slot], code))
}

impl Runtime {
    /// Every box declared so far, in declaration order, so what is written for them is the same on
    /// every run.
    pub(super) fn box_forms(&self) -> Vec<BoxForm> {
        let mut forms = self.boxes.forms.values().copied().collect::<Vec<_>>();
        forms.sort_unstable_by_key(|form| form.structure);
        forms
    }

    /// The global holding `kotlin.Unit`: what a `Unit` expression is where a reference is expected
    /// (a lambda's result, a type parameter's value). `Unit` has no carrier of its own, so it is
    /// boxed like a primitive is, into the one instance it has.
    pub(super) fn unit_object(&mut self, module: &mut Module) -> u32 {
        self.unit_instance(module).0
    }

    /// The struct type of `kotlin.Unit`'s one instance: what a test of a reference against
    /// `Unit` asks for, as every other class's instances are tested against their own type.
    pub(super) fn unit_structure(&mut self, module: &mut Module) -> u32 {
        self.unit_instance(module).1
    }

    /// `kotlin.Unit`'s global and its instance's struct type, declared on first use.
    fn unit_instance(&mut self, module: &mut Module) -> (u32, u32) {
        if let Some(unit) = self.boxes.unit {
            return unit;
        }
        let structure = module.subtype(SubType {
            composite: CompositeType::Struct(vec![immutable(ValType::reference(
                self.objects.any_table,
            ))]),
            supertype: Some(self.objects.object),
            open: false,
        });
        let hash_code = self.hashing.unit_hash_code;
        // Boundary conversion: `Unit`'s one instance prints its qualified name.
        let to_string = self.constant_to_string(
            module,
            &krusty::backend::class_names::member_class_names(krusty::types::wk::unit()).qualified,
        );
        let objects = &mut self.objects;
        let (_, itable) = objects
            .interfaces
            .class(module, objects.itable, vec![structure]);
        let info = objects.type_infos.global(module, krusty::types::wk::unit());
        let mut init = Code::default();
        for function in [objects.identity_equals, hash_code, to_string] {
            module.reference_function(function);
            init.ref_func(function);
        }
        init.global_get(itable);
        objects.push_type_info(&mut init, Some(info));
        init.struct_new(objects.any_table);
        let table = module.constant_global(ValType::reference(objects.any_table), init);
        let mut init = Code::default();
        init.global_get(table).struct_new(structure);
        let unit = module.constant_global(ValType::reference(structure), init);
        self.boxes.unit = Some((unit, structure));
        (unit, structure)
    }
}

fn define(module: &mut Module, ty: u32, (locals, code): (Vec<ValType>, Code)) -> u32 {
    let function = module.declare();
    module.define(function, Function { ty, locals, code });
    function
}

/// `equals(this, other)`: whether `other` is a box of the same classifier holding the same value,
/// a floating value compared by its bits with every NaN equal to every other (the JVM's
/// `Double.equals`).
fn equals(value: ValType, structure: u32) -> (Vec<ValType>, Code) {
    let heap = HeapType::Concrete(structure);
    let mut code = Code::default();
    code.local_get(1)
        .ref_test(false, heap)
        .if_(BlockType::Value(ValType::I32));
    for local in [0, 1] {
        code.local_get(local)
            .ref_cast(false, heap)
            .struct_get(structure, BOX_VALUE_FIELD)
            .local_set(local + 2);
    }
    match value {
        ValType::I32 => {
            code.local_get(2).local_get(3).op(EQ32);
        }
        ValType::I64 => {
            code.local_get(2).local_get(3).op(EQ64);
        }
        _ => {
            total_order_equality(&mut code, value, 2, 3);
        }
    }
    code.else_().i32_const(0).end();
    (vec![value, value], code)
}

/// `toString(this)`: the scalar the box holds, printed by `printer`.
fn boxed_to_string(ty: Ty, structure: u32, printer: u32) -> (Vec<ValType>, Code) {
    let mut code = Code::default();
    code.local_get(0)
        .ref_cast(false, HeapType::Concrete(structure))
        .struct_get(structure, BOX_VALUE_FIELD);
    if let Some(mask) = ty.unsigned_widen_mask() {
        code.i32_const(mask).op(super::runtime::AND32);
    }
    code.call(printer);
    (Vec::new(), code)
}

impl Runtime {
    /// The runtime function printing a `ty` scalar as Kotlin does; `None` for a type this backend
    /// does not box.
    fn scalar_printer(&mut self, module: &mut Module, ty: Ty) -> Option<u32> {
        Some(match ty.kind() {
            TyKind::BOOLEAN => self.string_of_boolean,
            TyKind::BYTE | TyKind::SHORT | TyKind::INT => self.string_of_i32,
            TyKind::LONG => self.string_of_i64,
            TyKind::CHAR => self.string_of_char,
            TyKind::FLOAT => self.string_of_float(module),
            TyKind::DOUBLE => self.string_of_double(module),
            // An unsigned box prints its bits as the unsigned number: a narrow one is widened
            // without its sign first.
            TyKind::UBYTE | TyKind::USHORT | TyKind::UINT => self.string_of_u32,
            TyKind::ULONG => self.string_of_u64,
            _ => return None,
        })
    }

    /// `hashCode(this)`: the hash of the `ty` value the box holds.
    fn hash_code(&self, ty: Ty, structure: u32) -> (Vec<ValType>, Code) {
        let mut code = Code::default();
        code.local_get(0)
            .ref_cast(false, HeapType::Concrete(structure))
            .struct_get(structure, BOX_VALUE_FIELD);
        let hashed = self.hashing.emit_scalar_hash(&mut code, ty);
        debug_assert!(
            hashed,
            "a box is declared only for a type with a scalar hash"
        );
        (Vec::new(), code)
    }
}

/// Leaves whether the floating locals `left` and `right` are the JVM's `Double.equals` equal: both
/// NaN, or the same bits, so `0.0` differs from `-0.0` and every NaN equals every other.
pub(super) fn total_order_equality(code: &mut Code, value: ValType, left: u32, right: u32) {
    let (ne, bits, bits_eq) = floating(value);
    code.local_get(left).local_get(left).op(ne);
    code.local_get(right).local_get(right).op(ne);
    code.op(AND32);
    code.local_get(left)
        .op(bits)
        .local_get(right)
        .op(bits)
        .op(bits_eq);
    code.op(OR32);
}

/// The NaN test, the reinterpretation as bits and the bits' equality of a floating carrier.
fn floating(value: ValType) -> (u8, u8, u8) {
    match value {
        ValType::F32 => (0x5c, 0xbc, EQ32),
        _ => (0x62, 0xbd, EQ64),
    }
}
