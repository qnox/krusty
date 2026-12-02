//! The `equals`, `hashCode` and `toString` an annotation instance has over its members.
//!
//! Kotlin defines the three by the members rather than by identity, and the language gives no way
//! to write them, so an annotation class's table holds bodies synthesized from its declared
//! members (see `FileClasses::annotation_members`):
//!
//! * `equals` is a type test of the operand followed by each member's comparison, an array member
//!   by its contents;
//! * `hashCode` sums, over the members, `127 * name.hashCode() xor value.hashCode()`, an array
//!   member by its contents;
//! * `toString` prints `@Name(first=…, second=…)`, `Name` being the Kotlin qualified name and an
//!   array member printed by its contents.

use krusty::backend::class_tables::AnyMember;
use krusty::ir::ClassId;
use krusty::types::Ty;

use super::super::super::super::encode::{BlockType, Function, HeapType, Module};
use super::super::super::super::runtime::{Runtime, ADD32, EQZ32, XOR32};
use super::super::super::classes::FileClasses;
use super::super::generated_members::Operand;
use super::super::{carrier, Body, FileContext, Unsupported};
use super::any;

pub(super) fn define_annotation_members(
    context: &FileContext<'_>,
    classes: &FileClasses,
    module: &mut Module,
    runtime: &mut Runtime,
) -> Result<(), Unsupported> {
    for &(class, member, function, ty) in &classes.annotation_members {
        let declaration = &context.ir.classes[class as usize];
        let mut parameters = vec![Ty::obj_name(declaration.fq_name)];
        let result = match member {
            AnyMember::Equals => {
                parameters.push(any());
                Ty::Boolean
            }
            AnyMember::HashCode => Ty::Int,
            AnyMember::ToString => Ty::String,
        };
        let mut body = Body::new(
            context,
            module,
            runtime,
            &parameters,
            krusty::fx_hash::HashMap::default(),
            result,
        );
        match member {
            AnyMember::Equals => body.annotation_equals(classes, class)?,
            AnyMember::HashCode => body.annotation_hash_code(classes, class)?,
            AnyMember::ToString => body.annotation_to_string(classes, class)?,
        }
        let (code, locals) = body.finish();
        module.define(function, Function { ty, locals, code });
    }
    Ok(())
}

/// Java's `String.hashCode`, which every target gives a member's name.
fn name_hash(name: &str) -> i32 {
    name.encode_utf16().fold(0i32, |hash, unit| {
        hash.wrapping_mul(31).wrapping_add(i32::from(unit))
    })
}

impl Body<'_> {
    /// Each member of `class` as its Kotlin name, its declared type, and a local holding the value
    /// read from the instance in parameter local `instance`, which the caller has proven to be of
    /// the class's struct type.
    fn read_annotation_members(
        &mut self,
        classes: &FileClasses,
        class: ClassId,
        instance: u32,
    ) -> Result<Vec<(String, Ty, u32)>, Unsupported> {
        let ir = self.ir;
        let structure = classes.structure(class);
        let mut members = Vec::new();
        for (index, field) in ir.classes[class as usize].fields.iter().enumerate() {
            let value = carrier(field.ty)?.ok_or_else(|| {
                format!(
                    "an annotation member of `{}` (`{}`)",
                    super::super::describe(field.ty),
                    ir.classes[class as usize].fq_name()
                )
            })?;
            let local = self.local(value);
            self.code
                .local_get(instance)
                .ref_cast(false, HeapType::Concrete(structure))
                .struct_get(structure, classes.field(class, index as u32))
                .local_set(local);
            members.push((field.name.clone(), field.ty, local));
        }
        Ok(members)
    }

    fn annotation_equals(
        &mut self,
        classes: &FileClasses,
        class: ClassId,
    ) -> Result<(), Unsupported> {
        let structure = classes.structure(class);
        let ours = self.read_annotation_members(classes, class, 0)?;
        self.code
            .block(BlockType::Value(crate::encode::ValType::I32));
        self.code
            .local_get(1)
            .ref_test(false, HeapType::Concrete(structure))
            .op(EQZ32)
            .if_(BlockType::Empty)
            .i32_const(0)
            .br(1)
            .end();
        let theirs = self.read_annotation_members(classes, class, 1)?;
        for ((_, ty, ours), (_, _, theirs)) in ours.into_iter().zip(theirs) {
            if ty.non_null().is_array() {
                self.generated_array_content_equals(
                    Operand::Local(ours),
                    Operand::Local(theirs),
                    ty,
                )?;
            } else {
                self.generated_property_equals(Operand::Local(ours), Operand::Local(theirs), ty)?;
            }
            self.code
                .op(EQZ32)
                .if_(BlockType::Empty)
                .i32_const(0)
                .br(1)
                .end();
        }
        self.code.i32_const(1).end();
        Ok(())
    }

    fn annotation_hash_code(
        &mut self,
        classes: &FileClasses,
        class: ClassId,
    ) -> Result<(), Unsupported> {
        let members = self.read_annotation_members(classes, class, 0)?;
        self.code.i32_const(0);
        for (name, ty, local) in members {
            self.code.i32_const(name_hash(&name).wrapping_mul(127));
            self.generated_property_hash(Operand::Local(local), ty)?;
            self.code.op(XOR32).op(ADD32);
        }
        Ok(())
    }

    fn annotation_to_string(
        &mut self,
        classes: &FileClasses,
        class: ClassId,
    ) -> Result<(), Unsupported> {
        let members = self.read_annotation_members(classes, class, 0)?;
        let concat = self.runtime.string_concat;
        let name = self.ir.classes[class as usize]
            .fq_name_id()
            .kotlin_qualified_name();
        self.string_constant(&format!("@{name}("));
        for (index, (member, ty, local)) in members.into_iter().enumerate() {
            let separator = if index == 0 { "" } else { ", " };
            self.string_constant(&format!("{separator}{member}="));
            self.code.call(concat);
            if ty.non_null().is_array() {
                self.generated_array_to_string(Operand::Local(local), ty)?;
            } else {
                self.code.local_get(local);
                self.stacked_string_of(ty)?;
            }
            self.code.call(concat);
        }
        self.string_constant(")");
        self.code.call(concat);
        Ok(())
    }
}
